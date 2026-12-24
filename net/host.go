package cometnet

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/netip"
	"net/url"
	"path"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"tailscale.com/client/tailscale/apitype"
	"tailscale.com/tsnet"
)

// HostPort is where the computer app listens on the tailnet.
const HostPort = 7443

// relayIdle closes a picture relay that has carried nothing for this long.
const relayIdle = 60 * time.Second

// Host makes a TailRemote that only listens on this computer reachable from
// paired phones on the tailnet. Signalling is proxied over HTTP. The picture
// is UDP to a port TailRemote picks per session, so each answer is rewritten
// to point at a relay that belongs to the phone that asked for it.
type Host struct {
	// Server is the embedded Tailscale node.
	Server *tsnet.Server
	// Backend is TailRemote's direct listener, such as 127.0.0.1:7444.
	Backend string
	// Token signs in to Backend. It never leaves this computer.
	Token string
	// Allow decides whether a device on the tailnet is paired. Nil refuses
	// everyone.
	Allow func(*apitype.WhoIsResponse) bool

	mu     sync.Mutex
	relays map[relayKey]*relay
	closed bool
}

type relayKey struct {
	peer netip.Addr
	port uint16
}

type peerKey struct{}

// allowed lists the TailRemote calls the phone needs for the screen and for
// control. Files, updates and waking other machines stay out of reach.
func allowed(u *url.URL) bool {
	// Refuse anything the backend could read differently than this check does.
	if u.RawPath != "" || path.Clean(u.Path) != u.Path {
		return false
	}
	switch u.Path {
	case "/api/status", "/api/offer", "/api/control-state", "/api/clipboard", "/api/displays":
		return true
	}
	return strings.HasPrefix(u.Path, "/api/displays/") || strings.HasPrefix(u.Path, "/api/sessions/")
}

// Serve accepts phones until ctx ends.
func (h *Host) Serve(ctx context.Context) error {
	ln, err := h.Server.Listen("tcp", fmt.Sprintf(":%d", HostPort))
	if err != nil {
		return err
	}
	srv := &http.Server{Handler: h.handler(), ReadHeaderTimeout: 10 * time.Second}
	stop := context.AfterFunc(ctx, func() { srv.Close() })
	defer stop()
	defer h.closeRelays()
	err = srv.Serve(ln)
	if ctx.Err() != nil {
		return ctx.Err()
	}
	return err
}

func (h *Host) handler() http.Handler {
	origin := "http://" + h.Backend
	proxy := &httputil.ReverseProxy{
		Rewrite: func(r *httputil.ProxyRequest) {
			r.SetURL(&url.URL{Scheme: "http", Host: h.Backend})
			r.Out.Host = h.Backend
			r.Out.Header.Del("Cookie")
			r.Out.Header.Set("Origin", origin)
			r.Out.Header.Set("Cookie", "tr_direct="+h.Token)
			// The answer is rewritten below, so it has to arrive as plain text.
			r.Out.Header.Del("Accept-Encoding")
		},
		ModifyResponse: func(r *http.Response) error {
			r.Header.Del("Set-Cookie")
			if r.Request.URL.Path == "/api/offer" && r.StatusCode == http.StatusOK {
				return h.rewriteAnswer(r)
			}
			return nil
		},
		ErrorHandler: func(w http.ResponseWriter, r *http.Request, err error) {
			log.Printf("comet: %s: %v", r.URL.Path, err)
			http.Error(w, "screen sharing is not running", http.StatusBadGateway)
		},
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		peer, err := netip.ParseAddrPort(r.RemoteAddr)
		if err != nil || !h.paired(r) {
			http.Error(w, "this phone is not paired", http.StatusForbidden)
			return
		}
		if !allowed(r.URL) {
			http.NotFound(w, r)
			return
		}
		proxy.ServeHTTP(w, r.WithContext(context.WithValue(r.Context(), peerKey{}, peer.Addr().Unmap())))
	})
}

func (h *Host) paired(r *http.Request) bool {
	if h.Allow == nil {
		return false
	}
	lc, err := h.Server.LocalClient()
	if err != nil {
		return false
	}
	who, err := lc.WhoIs(r.Context(), r.RemoteAddr)
	return err == nil && h.Allow(who)
}

func (h *Host) rewriteAnswer(r *http.Response) error {
	peer, ok := r.Request.Context().Value(peerKey{}).(netip.Addr)
	if !ok {
		return errors.New("no peer for this answer")
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, 1<<20))
	r.Body.Close()
	if err != nil {
		return err
	}
	var answer map[string]json.RawMessage
	var sdp string
	if err := json.Unmarshal(body, &answer); err != nil {
		return err
	}
	if err := json.Unmarshal(answer["sdp"], &sdp); err != nil {
		return fmt.Errorf("answer has no sdp: %w", err)
	}
	port, err := candidatePort(sdp)
	if err != nil {
		return err
	}
	at, err := h.relay(peer, port)
	if err != nil {
		return err
	}
	if answer["sdp"], err = json.Marshal(replaceCandidates(sdp, at)); err != nil {
		return err
	}
	if body, err = json.Marshal(answer); err != nil {
		return err
	}
	r.Body = io.NopCloser(bytes.NewReader(body))
	r.ContentLength = int64(len(body))
	r.Header.Set("Content-Length", strconv.Itoa(len(body)))
	return nil
}

// candidatePort finds the one UDP port an answer offers.
func candidatePort(sdp string) (uint16, error) {
	for line := range strings.Lines(sdp) {
		// a=candidate:<id> 1 udp <priority> <ip> <port> typ host …
		f := strings.Fields(line)
		if len(f) >= 8 && strings.HasPrefix(f[0], "a=candidate:") && strings.EqualFold(f[2], "udp") {
			p, err := strconv.ParseUint(f[5], 10, 16)
			if err != nil || p == 0 {
				return 0, fmt.Errorf("bad candidate port %q", f[5])
			}
			return uint16(p), nil
		}
	}
	return 0, errors.New("answer has no UDP candidate")
}

// replaceCandidates points every media section at the relay and drops the
// computer's own addresses.
func replaceCandidates(sdp string, at netip.AddrPort) string {
	var out strings.Builder
	written := false
	for line := range strings.Lines(sdp) {
		if !strings.HasPrefix(line, "a=candidate:") {
			if strings.HasPrefix(line, "m=") {
				written = false
			}
			out.WriteString(line)
			continue
		}
		if !written {
			written = true
			fmt.Fprintf(&out, "a=candidate:1 1 udp 2122260223 %s %d typ host generation 0\r\n", at.Addr(), at.Port())
		}
	}
	return out.String()
}

// relay carries UDP between one phone and one local port.
type relay struct {
	at    netip.AddrPort
	tail  net.PacketConn
	local *net.UDPConn
	phone atomic.Pointer[net.UDPAddr]
	last  atomic.Int64
}

// relay returns the tailnet address that reaches the local port for peer. A
// renegotiated session keeps its port, so it keeps its relay as well.
func (h *Host) relay(peer netip.Addr, port uint16) (netip.AddrPort, error) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.closed {
		return netip.AddrPort{}, net.ErrClosed
	}
	key := relayKey{peer, port}
	if r := h.relays[key]; r != nil {
		r.last.Store(time.Now().UnixNano())
		return r.at, nil
	}
	ip4, _ := h.Server.TailscaleIPs()
	tail, err := h.Server.ListenPacket("udp4", netip.AddrPortFrom(ip4, 0).String())
	if err != nil {
		return netip.AddrPort{}, err
	}
	at, err := netip.ParseAddrPort(tail.LocalAddr().String())
	if err != nil {
		tail.Close()
		return netip.AddrPort{}, err
	}
	local, err := net.DialUDP("udp4", nil, &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1), Port: int(port)})
	if err != nil {
		tail.Close()
		return netip.AddrPort{}, err
	}
	// A key frame arrives as one burst of a few hundred packets.
	local.SetReadBuffer(4 << 20)
	r := &relay{at: at, tail: tail, local: local}
	r.last.Store(time.Now().UnixNano())
	if h.relays == nil {
		h.relays = map[relayKey]*relay{}
	}
	h.relays[key] = r
	go r.fromPhone(peer)
	go r.toPhone()
	go h.reap(key, r)
	return at, nil
}

func (r *relay) fromPhone(peer netip.Addr) {
	buf := make([]byte, 2048)
	for {
		n, from, err := r.tail.ReadFrom(buf)
		if err != nil {
			return
		}
		addr, ok := from.(*net.UDPAddr)
		if !ok || addr.AddrPort().Addr().Unmap() != peer {
			continue
		}
		if old := r.phone.Load(); old == nil || old.Port != addr.Port {
			r.phone.Store(addr)
		}
		r.last.Store(time.Now().UnixNano())
		r.local.Write(buf[:n])
	}
}

func (r *relay) toPhone() {
	buf := make([]byte, 2048)
	for {
		n, err := r.local.Read(buf)
		if errors.Is(err, net.ErrClosed) {
			return
		}
		if err != nil { // the session's port is gone; reap ends the relay
			time.Sleep(20 * time.Millisecond)
			continue
		}
		if to := r.phone.Load(); to != nil {
			r.tail.WriteTo(buf[:n], to)
		}
	}
}

// reap ends a relay once the phone has gone quiet.
func (h *Host) reap(key relayKey, r *relay) {
	for {
		idle := time.Since(time.Unix(0, r.last.Load()))
		if idle >= relayIdle {
			break
		}
		time.Sleep(relayIdle - idle)
		h.mu.Lock()
		closed := h.closed
		h.mu.Unlock()
		if closed {
			return
		}
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.relays[key] == r {
		delete(h.relays, key)
		r.close()
	}
}

func (r *relay) close() {
	r.tail.Close()
	r.local.Close()
}

func (h *Host) closeRelays() {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.closed = true
	for _, r := range h.relays {
		r.close()
	}
	h.relays = nil
}
