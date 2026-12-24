package cometnet

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"os/exec"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/pion/webrtc/v4"
	"tailscale.com/client/tailscale/apitype"
	"tailscale.com/net/netns"
	"tailscale.com/tailcfg"
	"tailscale.com/tsnet"
	"tailscale.com/tstest/integration"
	"tailscale.com/tstest/integration/testcontrol"
	"tailscale.com/types/logger"
)

func TestMain(m *testing.M) {
	os.Setenv("TS_NO_LOGS_NO_SUPPORT", "true")
	netns.SetEnabled(false)
	os.Exit(m.Run())
}

// tailnet starts a private control server and two nodes that know each other.
func tailnet(t *testing.T) (computer, phone *tsnet.Server) {
	t.Helper()
	control := &testcontrol.Server{
		DERPMap:        integration.RunDERPAndSTUN(t, logger.Discard, "127.0.0.1"),
		DNSConfig:      &tailcfg.DNSConfig{Proxied: true},
		MagicDNSDomain: "tail-scale.ts.net",
		Logf:           logger.Discard,
	}
	control.HTTPTestServer = httptest.NewUnstartedServer(control)
	control.HTTPTestServer.Start()
	t.Cleanup(control.HTTPTestServer.Close)
	ctx, cancel := context.WithTimeout(t.Context(), 30*time.Second)
	defer cancel()
	up := func(name string) *tsnet.Server {
		s := &tsnet.Server{Dir: t.TempDir(), ControlURL: control.HTTPTestServer.URL, Hostname: name, Ephemeral: true, Logf: logger.Discard}
		t.Cleanup(func() { s.Close() })
		if _, err := s.Up(ctx); err != nil {
			t.Fatal(err)
		}
		return s
	}
	return up("computer"), up("phone")
}

func serve(t *testing.T, h *Host) {
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { h.Serve(ctx); close(done) }()
	t.Cleanup(func() { cancel(); <-done })
}

func everyone(*apitype.WhoIsResponse) bool { return true }

func TestCandidates(t *testing.T) {
	sdp := "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=candidate:1 1 udp 2122260223 192.168.1.5 50123 typ host generation 0\r\na=candidate:2 1 udp 2122259967 10.0.0.2 50123 typ host generation 0\r\na=end-of-candidates\r\n"
	port, err := candidatePort(sdp)
	if err != nil || port != 50123 {
		t.Fatal(port, err)
	}
	got := replaceCandidates(sdp, netip.MustParseAddrPort("100.64.0.1:4000"))
	if strings.Contains(got, "192.168") || strings.Contains(got, "10.0.0.2") || strings.Count(got, "a=candidate:") != 1 || !strings.Contains(got, " 100.64.0.1 4000 typ host") {
		t.Fatal(got)
	}
	if _, err := candidatePort("v=0\r\n"); err == nil {
		t.Fatal("accepted an answer without a candidate")
	}
}

func TestAccess(t *testing.T) {
	computer, phone := tailnet(t)
	var seen atomic.Pointer[http.Request]
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen.Store(r)
		w.Header().Set("Set-Cookie", "tr_direct=secret")
	}))
	defer backend.Close()
	var ok atomic.Bool
	addr := backend.Listener.Addr().String()
	serve(t, &Host{Server: computer, Backend: addr, Token: "secret", Allow: func(*apitype.WhoIsResponse) bool { return ok.Load() }})
	client := phone.HTTPClient()
	get := func(path string) *http.Response {
		req, _ := http.NewRequest("GET", "http://computer:7443"+path, nil)
		req.Header.Set("Cookie", "tr_direct=guess")
		var r *http.Response
		var err error
		for range 50 { // the listener starts in the background
			if r, err = client.Do(req); err == nil {
				r.Body.Close()
				return r
			}
			time.Sleep(100 * time.Millisecond)
		}
		t.Fatal(err)
		return nil
	}
	if r := get("/api/status"); r.StatusCode != 403 || seen.Load() != nil {
		t.Fatal("an unpaired phone got through", r.Status)
	}
	ok.Store(true)
	for _, p := range []string{"/", "/api/files/download", "/api/update/install", "/api/direct", "/api/sessions/../files/download", "/api/sessions/%2e%2e/files/download", "/api/sessions/a%2fb", "/api/sessions//x"} {
		if r := get(p); r.StatusCode == 200 || seen.Load() != nil {
			t.Fatal(p, "got through", r.Status)
		}
	}
	r := get("/api/status")
	if r.StatusCode != 200 || r.Header.Get("Set-Cookie") != "" {
		t.Fatal(r.Status, r.Header)
	}
	if s := seen.Load(); s.Header.Get("Cookie") != "tr_direct=secret" || s.Header.Get("Origin") != "http://"+addr || s.Host != addr {
		t.Fatal(s.Header, s.Host)
	}
}

// TestPicture sends video from TailRTC, the engine inside TailRemote, to a
// WebRTC phone through two embedded Tailscale nodes. COMET_TAILRTC names the
// probe program: it reads an offer on stdin, prints its answer as JSON and
// then sends 60 frames a second.
func TestPicture(t *testing.T) {
	probe := os.Getenv("COMET_TAILRTC")
	if probe == "" {
		t.Skip("COMET_TAILRTC is not set")
	}
	computer, phone := tailnet(t)
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var offer struct{ SDP string }
		json.NewDecoder(r.Body).Decode(&offer)
		cmd := exec.Command(probe)
		cmd.Stderr = os.Stderr
		in, _ := cmd.StdinPipe()
		out, _ := cmd.StdoutPipe()
		if err := cmd.Start(); err != nil {
			t.Error(err)
			return
		}
		t.Cleanup(func() { cmd.Process.Kill(); cmd.Wait() })
		io.WriteString(in, offer.SDP)
		in.Close()
		sdp, _ := bufio.NewReader(out).ReadString(0)
		json.NewEncoder(w).Encode(map[string]string{"sessionID": "s", "sdp": strings.TrimRight(sdp, "\x00")})
	}))
	defer backend.Close()
	serve(t, &Host{Server: computer, Backend: backend.Listener.Addr().String(), Allow: everyone})

	ip, _ := phone.TailscaleIPs()
	udp, err := phone.ListenPacket("udp4", netip.AddrPortFrom(ip, 0).String())
	if err != nil {
		t.Fatal(err)
	}
	defer udp.Close()
	var engine webrtc.SettingEngine
	engine.SetICEUDPMux(webrtc.NewICEUDPMux(nil, udp))
	engine.SetNetworkTypes([]webrtc.NetworkType{webrtc.NetworkTypeUDP4})
	pc, err := webrtc.NewAPI(webrtc.WithSettingEngine(engine), webrtc.WithMediaEngine(media(t))).NewPeerConnection(webrtc.Configuration{})
	if err != nil {
		t.Fatal(err)
	}
	defer pc.Close()
	var frames, packets, lost atomic.Int64
	pc.OnTrack(func(tr *webrtc.TrackRemote, _ *webrtc.RTPReceiver) {
		var last uint16
		first := true
		for {
			p, _, err := tr.ReadRTP()
			if err != nil {
				return
			}
			if !first {
				lost.Add(int64(p.SequenceNumber - last - 1))
			}
			first, last = false, p.SequenceNumber
			packets.Add(1)
			if p.Marker {
				frames.Add(1)
			}
		}
	})
	if _, err := pc.AddTransceiverFromKind(webrtc.RTPCodecTypeVideo, webrtc.RTPTransceiverInit{Direction: webrtc.RTPTransceiverDirectionRecvonly}); err != nil {
		t.Fatal(err)
	}
	pong := make(chan string, 1)
	dc, _ := pc.CreateDataChannel("input", nil)
	dc.OnMessage(func(m webrtc.DataChannelMessage) {
		select {
		case pong <- string(m.Data):
		default:
		}
	})
	dc.OnOpen(func() { dc.SendText("ping") })
	offer, err := pc.CreateOffer(nil)
	if err != nil {
		t.Fatal(err)
	}
	gathered := webrtc.GatheringCompletePromise(pc)
	pc.SetLocalDescription(offer)
	<-gathered
	body, _ := json.Marshal(map[string]string{"sdp": pc.LocalDescription().SDP})
	var res *http.Response
	for range 50 {
		if res, err = phone.HTTPClient().Post("http://computer:7443/api/offer", "application/json", bytes.NewReader(body)); err == nil {
			break
		}
		time.Sleep(100 * time.Millisecond)
	}
	if err != nil {
		t.Fatal(err)
	}
	var answer struct{ SDP string }
	json.NewDecoder(res.Body).Decode(&answer)
	res.Body.Close()
	if err := pc.SetRemoteDescription(webrtc.SessionDescription{Type: webrtc.SDPTypeAnswer, SDP: answer.SDP}); err != nil {
		t.Fatal(err, answer.SDP)
	}
	select {
	case s := <-pong:
		if s != "pong" {
			t.Fatal(s)
		}
	case <-time.After(15 * time.Second):
		t.Fatal("the input channel never answered; state ", pc.ConnectionState())
	}
	if pair, err := pc.SCTP().Transport().ICETransport().GetSelectedCandidatePair(); err != nil || !strings.HasPrefix(pair.Remote.Address, "100.") {
		t.Fatal("not on the tailnet: ", pair, err)
	}
	time.Sleep(time.Second)
	f0, p0, l0 := frames.Load(), packets.Load(), lost.Load()
	time.Sleep(5 * time.Second)
	f, p, l := frames.Load()-f0, packets.Load()-p0, lost.Load()-l0
	t.Logf("5 s: %d frames, %d packets, %d lost", f, p, l)
	if f < 285 {
		t.Fatalf("only %d frames in 5 s", f)
	}
}

func media(t *testing.T) *webrtc.MediaEngine {
	m := &webrtc.MediaEngine{}
	fb := []webrtc.RTCPFeedback{{Type: "nack"}, {Type: "nack", Parameter: "pli"}, {Type: "transport-cc"}}
	if err := m.RegisterCodec(webrtc.RTPCodecParameters{RTPCodecCapability: webrtc.RTPCodecCapability{MimeType: webrtc.MimeTypeH264, ClockRate: 90000, SDPFmtpLine: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e034", RTCPFeedback: fb}, PayloadType: 102}, webrtc.RTPCodecTypeVideo); err != nil {
		t.Fatal(err)
	}
	return m
}
