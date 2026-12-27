package cometnet

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"sync"
	"sync/atomic"

	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tsnet"
)

// widest is the largest datagram the tailnet takes whole: its 1280 bytes less
// the headers of IPv6 and UDP. Larger ones are dropped, as a network would, so
// QUIC finds the size that fits instead of having each one cut in pieces.
const widest = 1280 - 40 - 8

// Phone is the phone's place on the tailnet. The app's own connection stays
// as it is: it speaks to a port of this phone, and Phone carries that to the
// computer.
type Phone struct {
	Node *tsnet.Server

	mu    sync.Mutex
	roads map[netip.AddrPort]*road
}

// road joins a port of this phone with one computer.
type road struct {
	near *net.UDPConn
	far  net.PacketConn
	to   *net.UDPAddr
	// Where the app sends from; it changes as the app moves to a new socket.
	app atomic.Pointer[netip.AddrPort]
}

// State says how far the node is, where to log in if it has to, and its
// address on the tailnet.
func (p *Phone) State(ctx context.Context) (state, login string, own netip.Addr, err error) {
	client, err := p.Node.LocalClient()
	if err != nil {
		return "", "", own, err
	}
	status, err := client.StatusWithoutPeers(ctx)
	if err != nil {
		return "", "", own, err
	}
	if status.BackendState == ipn.Running.String() && len(status.TailscaleIPs) > 0 {
		own = status.TailscaleIPs[0]
	}
	return status.BackendState, status.AuthURL, own, nil
}

// Way says whether packets to a computer go straight to it or by a relay of
// Tailscale's. Empty while that is not known.
func (p *Phone) Way(ctx context.Context, to netip.Addr) string {
	client, err := p.Node.LocalClient()
	if err != nil {
		return ""
	}
	status, err := client.Status(ctx)
	if err != nil {
		return ""
	}
	return way(status, to)
}

func way(status *ipnstate.Status, to netip.Addr) string {
	for _, peer := range status.Peer {
		for _, ip := range peer.TailscaleIPs {
			switch {
			case ip != to:
			case peer.CurAddr != "":
				return "direct"
			case peer.Relay != "":
				return "relay"
			}
		}
	}
	return ""
}

// Road returns the port of this phone that reaches a computer.
func (p *Phone) Road(ctx context.Context, to netip.AddrPort) (uint16, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if r := p.roads[to]; r != nil {
		return r.port(), nil
	}
	_, _, own, err := p.State(ctx)
	if err != nil {
		return 0, err
	}
	if !own.IsValid() {
		return 0, errors.New("not on the tailnet")
	}
	far, err := p.Node.ListenPacket("udp", netip.AddrPortFrom(own, 0).String())
	if err != nil {
		return 0, err
	}
	near, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		far.Close()
		return 0, err
	}
	// A picture comes in bursts.
	near.SetReadBuffer(1 << 20)
	near.SetWriteBuffer(1 << 20)
	r := &road{near: near, far: far, to: net.UDPAddrFromAddrPort(to)}
	if p.roads == nil {
		p.roads = map[netip.AddrPort]*road{}
	}
	p.roads[to] = r
	drop := func() {
		near.Close()
		far.Close()
		p.mu.Lock()
		defer p.mu.Unlock()
		if p.roads[to] == r {
			delete(p.roads, to)
		}
	}
	go func() { defer drop(); r.out() }()
	go func() { defer drop(); r.in() }()
	return r.port(), nil
}

// Wake looks at the network anew.
func (p *Phone) Wake() {
	sys := p.Node.Sys()
	if m, ok := sys.NetMon.GetOK(); ok {
		m.InjectEvent()
	}
	if c, ok := sys.MagicSock.GetOK(); ok {
		c.Rebind()
		c.ReSTUN("wake")
	}
}

// Close leaves the tailnet until the next start.
func (p *Phone) Close() {
	p.mu.Lock()
	all := p.roads
	p.roads = nil
	p.mu.Unlock()
	for _, r := range all {
		r.near.Close()
		r.far.Close()
	}
	p.Node.Close()
}

func (r *road) port() uint16 { return uint16(r.near.LocalAddr().(*net.UDPAddr).Port) }

func (r *road) out() {
	buf := make([]byte, 64<<10)
	for {
		n, from, err := r.near.ReadFromUDPAddrPort(buf)
		if err != nil {
			return
		}
		if at := r.app.Load(); at == nil || *at != from {
			r.app.Store(&from)
		}
		if n <= widest {
			r.far.WriteTo(buf[:n], r.to)
		}
	}
}

func (r *road) in() {
	buf := make([]byte, 64<<10)
	for {
		n, from, err := r.far.ReadFrom(buf)
		if err != nil {
			return
		}
		at := r.app.Load()
		if at == nil || from.String() != r.to.String() {
			continue
		}
		r.near.WriteToUDPAddrPort(buf[:n], *at)
	}
}
