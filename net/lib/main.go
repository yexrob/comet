// The phone's place on the tailnet as a library, which net/ios.sh builds and
// the iPhone app is linked with. Every string it returns is freed with
// comet_net_free.
package main

/*
#include <stdint.h>
#include <stdlib.h>
*/
import "C"

import (
	"context"
	"encoding/json"
	"net/netip"
	"os"
	"sync"
	"time"
	"unsafe"

	"comet/net"

	"tailscale.com/net/netns"
	"tailscale.com/tsnet"
)

var (
	mu    sync.Mutex
	phone *cometnet.Phone
)

func now() *cometnet.Phone {
	mu.Lock()
	defer mu.Unlock()
	return phone
}

// comet_net_start joins the tailnet under a name and keeps the node's key in
// dir. It does not wait. Zero when it could.
//
//export comet_net_start
func comet_net_start(dir, name *C.char) C.int {
	mu.Lock()
	defer mu.Unlock()
	if phone != nil {
		return 0
	}
	// Nothing about this phone goes to Tailscale's log server.
	os.Setenv("TS_NO_LOGS_NO_SUPPORT", "true")
	// The system picks the way out, also through a VPN that is on: this is no
	// VPN itself, so nothing goes around in a circle.
	netns.SetEnabled(false)
	quiet := func(string, ...any) {}
	node := &tsnet.Server{Dir: C.GoString(dir), Hostname: C.GoString(name), Logf: quiet, UserLogf: quiet}
	if err := node.Start(); err != nil {
		return -1
	}
	phone = &cometnet.Phone{Node: node}
	return 0
}

//export comet_net_stop
func comet_net_stop() {
	mu.Lock()
	defer mu.Unlock()
	if phone != nil {
		phone.Close()
		phone = nil
	}
}

// comet_net_wake looks at the network anew: a phone that slept may be on
// another one, and its sockets may be gone.
//
//export comet_net_wake
func comet_net_wake() {
	if p := now(); p != nil {
		p.Wake()
	}
}

// comet_net_state is JSON: state, login, address.
//
//export comet_net_state
func comet_net_state() *C.char {
	said := map[string]string{"state": "Off"}
	if p := now(); p != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		state, login, own, err := p.State(ctx)
		said["state"], said["login"] = state, login
		if own.IsValid() {
			said["address"] = own.String()
		}
		if err != nil {
			said["state"] = "Unknown"
		}
	}
	out, _ := json.Marshal(said)
	return C.CString(string(out))
}

// comet_net_road is the port of this phone that reaches a computer, or zero.
//
//export comet_net_road
func comet_net_road(to *C.char, port C.uint16_t) C.uint16_t {
	addr, err := netip.ParseAddr(C.GoString(to))
	p := now()
	if err != nil || p == nil {
		return 0
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	near, err := p.Road(ctx, netip.AddrPortFrom(addr, uint16(port)))
	if err != nil {
		return 0
	}
	return C.uint16_t(near)
}

// comet_net_way is "direct", "relay" or empty.
//
//export comet_net_way
func comet_net_way(to *C.char) *C.char {
	addr, err := netip.ParseAddr(C.GoString(to))
	p := now()
	if err != nil || p == nil {
		return C.CString("")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	return C.CString(p.Way(ctx, addr))
}

//export comet_net_free
func comet_net_free(s *C.char) { C.free(unsafe.Pointer(s)) }

func main() {}
