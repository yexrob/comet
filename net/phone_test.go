package cometnet

import (
	"encoding/binary"
	"fmt"
	"net"
	"net/netip"
	"testing"
	"time"
)

// TestRoad sends what a picture of some 20 Mbps takes from the computer to
// the phone's own port, from a program that knows nothing of the tailnet.
func TestRoad(t *testing.T) {
	computer, node := tailnet(t)
	at, _ := computer.TailscaleIPs()
	far, err := computer.ListenPacket("udp", netip.AddrPortFrom(at, 0).String())
	if err != nil {
		t.Fatal(err)
	}
	defer far.Close()
	to := netip.MustParseAddrPort(far.LocalAddr().String())

	phone := &Phone{Node: node}
	port, err := phone.Road(t.Context(), to)
	if err != nil {
		t.Fatal(err)
	}
	if again, _ := phone.Road(t.Context(), to); again != port {
		t.Fatalf("a second road: %d, %d", port, again)
	}
	dial := func() net.Conn {
		app, err := net.Dial("udp", fmt.Sprintf("127.0.0.1:%d", port))
		if err != nil {
			t.Fatal(err)
		}
		return app
	}
	buf := make([]byte, 2048)
	// It is found again after the app moves to another socket.
	var back net.Addr
	app := dial()
	for range 2 {
		app.Close()
		app = dial()
		app.Write(make([]byte, widest+1))
		app.Write([]byte("hello"))
		far.SetReadDeadline(time.Now().Add(10 * time.Second))
		n, from, err := far.ReadFrom(buf)
		if err != nil || string(buf[:n]) != "hello" {
			t.Fatalf("%q %v", buf[:min(n, 9)], err)
		}
		back = from
	}
	defer app.Close()

	const packets = 10000
	go func() {
		out := make([]byte, 1200)
		start := time.Now()
		for n := range packets {
			binary.BigEndian.PutUint32(out, uint32(n))
			far.WriteTo(out, back)
			time.Sleep(time.Until(start.Add(time.Duration(n) * 480 * time.Microsecond)))
		}
	}()
	came := 0
	for came < packets {
		app.SetReadDeadline(time.Now().Add(2 * time.Second))
		if n, err := app.Read(buf); err != nil {
			break
		} else if n == 1200 {
			came++
		}
	}
	t.Logf("%d of %d came", came, packets)
	if came < packets*99/100 {
		t.Fail()
	}
	// Which of the two it is depends on the machine the test runs on.
	if way := phone.Way(t.Context(), to.Addr()); way == "" {
		t.Error("the way is not known")
	}
}
