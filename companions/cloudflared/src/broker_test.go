package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/netip"
	"os"
	"testing"
	"time"

	"github.com/cloudflare/cloudflared/connection"
	"github.com/google/uuid"
	"github.com/prometheus/client_golang/prometheus"
)

func next(t *testing.T, b *broker, kind byte) frame {
	t.Helper()
	select {
	case f := <-b.out:
		if f.kind != kind {
			t.Fatalf("frame type %d, expected %d", f.kind, kind)
		}
		return f
	case <-time.After(3 * time.Second):
		t.Fatal("missing frame")
	}
	return frame{}
}

func inject(t *testing.T, b *broker, kind byte, id uint32, p string) {
	t.Helper()
	if err := b.receive(frame{kind, id, []byte(p)}); err != nil {
		t.Fatal(err)
	}
}

func fakeOpen(t *testing.T, b *broker, remote net.Addr) *flow {
	t.Helper()
	result := make(chan *flow, 1)
	go func() {
		c, _ := b.open(t.Context(), request{Kind: "origin_tcp", Target: remote.String()}, remote)
		result <- c
	}()
	f := next(t, b, openFrame)
	inject(t, b, openedFrame, f.id, "10.0.0.5:32100")
	c := <-result
	if c == nil || c.LocalAddr().String() != "10.0.0.5:32100" {
		t.Fatal("open failed")
	}
	t.Cleanup(func() { c.Close() })
	return c
}

func TestCheckUsesOnlyFramedStdio(t *testing.T) {
	var in, out bytes.Buffer
	if err := (frame{kind: initFrame, data: []byte(`{"version":1,"check":true}`)}).write(&in); err != nil {
		t.Fatal(err)
	}
	if err := start(&in, &out); err != nil {
		t.Fatal(err)
	}
	f, err := readFrame(&out)
	if err != nil || f.kind != eventFrame || f.id != 0 || string(f.data) != `{"state":"ready"}` || out.Len() != 0 {
		t.Fatal("self-check protocol")
	}
	for _, cfg := range []string{`{"version":2,"check":true}`, `{"version":1,"check":true,"token":"test"}`, `{"version":1,"check":true,"exec":"denied"}`} {
		if err := (frame{kind: initFrame, data: []byte(cfg)}).write(&in); err != nil {
			t.Fatal(err)
		}
		if start(&in, &out) == nil || out.Len() != 0 {
			t.Fatal("unexpected check acceptance or output")
		}
	}
}

func TestMalformedFrame(t *testing.T) {
	for _, p := range [][]byte{{0, 0, 0, 4, 1, 0, 0, 0, 0}, {0, 1, 0, 6, 1, 0, 0, 0, 0}, {0, 0, 0, 6, 1, 0, 0, 0, 0}} {
		if _, err := readFrame(bytes.NewReader(p)); err == nil {
			t.Fatal("accepted invalid length")
		}
	}
	b := newBroker(t.Context())
	defer b.cancel()
	if b.receive(frame{kind: dataFrame, id: 1}) == nil || b.receive(frame{kind: openFrame, id: 1}) == nil {
		t.Fatal("accepted unsolicited flow")
	}
}

func FuzzWire(f *testing.F) {
	for _, payload := range []string{"", lanConfig, accessConfig, publicConfig, "{", `{"ingress":[null]}`} {
		var buf bytes.Buffer
		if err := (frame{kind: dataFrame, id: 1, data: []byte(payload)}).write(&buf); err != nil {
			f.Fatal(err)
		}
		f.Add(buf.Bytes())
	}
	f.Add([]byte{0xff, 0xff, 0xff, 0xff})
	f.Fuzz(func(t *testing.T, data []byte) {
		parsed, err := readFrame(bytes.NewReader(data))
		if err != nil {
			return
		}
		var out bytes.Buffer
		if err := parsed.write(&out); err != nil || !bytes.HasPrefix(data, out.Bytes()) {
			t.Fatal("unstable frame encoding")
		}
		web := allowedConfig(webSettings(), parsed.data)
		lan := allowedConfig(settings{Mode: "lan"}, parsed.data)
		if (web && lan) || ((web || lan) && !json.Valid(parsed.data)) {
			t.Fatal("ambiguous mode admission")
		}
	})
}

func TestDeadlineAndHalfClose(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	c := fakeOpen(t, b, &net.TCPAddr{Port: 8888})
	done := make(chan error, 1)
	go func() { _, err := c.Read(make([]byte, 1)); done <- err }()
	c.SetReadDeadline(time.Now())
	select {
	case err := <-done:
		if !errors.Is(err, os.ErrDeadlineExceeded) {
			t.Fatal("deadline did not wake reader")
		}
	case <-time.After(time.Second):
		t.Fatal("blocked reader")
	}
	c.SetReadDeadline(time.Time{})
	inject(t, b, dataFrame, c.id, "abc")
	inject(t, b, finFrame, c.id, "")
	p := make([]byte, 2)
	if n, _ := c.Read(p); n != 2 || string(p) != "ab" {
		t.Fatal("first read")
	}
	if n, _ := c.Read(p); n != 1 || p[0] != 'c' {
		t.Fatal("second read")
	}
	if _, err := c.Read(p); err != io.EOF {
		t.Fatal("missing half-close")
	}
	if _, err := c.Write([]byte("reply")); err != nil {
		t.Fatal(err)
	}
	if string(next(t, b, dataFrame).data) != "reply" {
		t.Fatal("response mismatch")
	}
	if err := c.CloseWrite(); err != nil {
		t.Fatal(err)
	}
	next(t, b, finFrame)
	if _, err := c.Write(p); err == nil {
		t.Fatal("write after half-close")
	}
	c.Close()
	next(t, b, closeFrame)
	inject(t, b, closeFrame, c.id, "")
}

func TestFixedPeerPacketConn(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	remote := net.UDPAddrFromAddrPort(netip.MustParseAddrPort("[2001:db8::1]:7844"))
	c := fakeOpen(t, b, remote)
	if _, err := c.WriteTo([]byte{1}, &net.UDPAddr{Port: 53}); err == nil {
		t.Fatal("peer change")
	}
	if _, err := c.WriteTo([]byte("ok"), remote); err != nil {
		t.Fatal(err)
	}
	next(t, b, dataFrame)
	inject(t, b, dataFrame, c.id, "abc")
	inject(t, b, dataFrame, c.id, "d")
	inject(t, b, dataFrame, c.id, "")
	p := make([]byte, 2)
	if _, _, err := c.ReadFrom(p); !errors.Is(err, io.ErrShortBuffer) {
		t.Fatal("truncated datagram")
	}
	if n, a, err := c.ReadFrom(p); err != nil || n != 1 || p[0] != 'd' || a != remote {
		t.Fatal("coalesced datagrams")
	}
	if n, _, err := c.ReadFrom(p); err != nil || n != 0 {
		t.Fatal("lost zero-length datagram")
	}
}

func TestOpenDenialAndCancellation(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	errs := make(chan error, 1)
	open := func() { _, err := b.open(t.Context(), request{Kind: "edge_tcp"}, &net.TCPAddr{}); errs <- err }
	go open()
	f := next(t, b, openFrame)
	inject(t, b, rejectFrame, f.id, "")
	if !errors.Is(<-errs, errDenied) {
		t.Fatal("expected denial")
	}
	go open()
	next(t, b, openFrame)
	b.cancel()
	if !errors.Is(<-errs, net.ErrClosed) {
		t.Fatal("cancellation did not close pending flow")
	}
}

// Exercise the actual pinned supervisor through the first TLS ClientHello or
// QUIC Initial over a fake Engine. No network or credentials are needed.
func TestSupervisorHandshakeUsesBroker(t *testing.T) {
	for _, proto := range []string{"http2", "quic", "bootstrap"} {
		t.Run(proto, func(t *testing.T) {
			old := prometheus.DefaultRegisterer
			prometheus.DefaultRegisterer = prometheus.NewRegistry()
			defer func() { prometheus.DefaultRegisterer = old }()
			tok, err := (connection.TunnelToken{AccountTag: "fixture", TunnelID: uuid.New(), TunnelSecret: make([]byte, 32)}).Encode()
			if err != nil {
				t.Fatal(err)
			}
			b := newBroker(context.Background())
			defer b.cancel()
			cfg := settings{Version: 1, Mode: "lan", Token: tok, Edges: []string{"192.0.2.1:7844", "192.0.2.2:7844"}, Protocol: proto}
			if proto == "bootstrap" {
				cfg.Protocol = "auto"
				cfg.Bootstrap = true
			}
			done := make(chan error, 1)
			go func() { done <- b.run(cfg) }()
			next(t, b, eventFrame)
			f := next(t, b, openFrame)
			var req request
			if json.Unmarshal(f.data, &req) != nil || req.Kind != map[string]string{"http2": "edge_tcp", "quic": "edge_udp", "bootstrap": "bootstrap_tcp"}[proto] {
				t.Fatal("unexpected initial dial")
			}
			inject(t, b, openedFrame, f.id, "192.0.2.4:40000")
			first := next(t, b, dataFrame)
			if first.id != f.id || len(first.data) == 0 {
				t.Fatal("missing handshake")
			}
			if proto == "quic" {
				if len(first.data) < 1200 || first.data[0]&0x80 == 0 {
					t.Fatal("missing QUIC Initial")
				}
			} else if first.data[0] != 22 {
				t.Fatal("missing TLS handshake")
			}
			if bytes.Contains(first.data, []byte(tok)) {
				t.Fatal("plaintext token leaked")
			}
			b.cancel()
			select {
			case <-done:
			case <-time.After(5 * time.Second):
				t.Fatal("supervisor did not stop")
			}
		})
	}
}
