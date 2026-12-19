package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"strings"
	"testing"
	"time"

	"github.com/cloudflare/cloudflared/connection"
	"github.com/cloudflare/cloudflared/tracing"
	"github.com/rs/zerolog"
)

const (
	lanConfig    = `{"warp-routing":{"enabled":true},"ingress":[{"service":"http_status:404"}]}`
	accessConfig = `{"warp-routing":{"enabled":false},"ingress":[{"hostname":"app.example.com","service":"http://127.0.0.1:8080","originRequest":{"access":{"required":true,"teamName":"test","audTag":["fake"]}}},{"service":"http_status:404"}]}`
	publicConfig = `{"warp-routing":{"enabled":false},"ingress":[{"hostname":"app.example.com","service":"http://127.0.0.1:8080"},{"service":"http_status:404"}]}`
)

func webSettings() settings {
	return settings{Version: 1, Mode: "web", Protocol: "auto", Hostname: "app.example.com", Origin: "http://127.0.0.1:8080", Edges: []string{"192.0.2.1:7844", "192.0.2.2:7844"}}
}

func TestConfigurationFence(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	cfg := webSettings()
	g := newGate(b, cfg)
	if _, err := g.GetOriginProxy(); err != nil || g.active("web") {
		t.Fatal("control must work while data is denied")
	}
	if _, err := g.GetConfigJSON(); err == nil {
		t.Fatal("local configuration export")
	}
	if reply := g.UpdateConfig(1, []byte(accessConfig)); reply.Err != nil || reply.LastAppliedVersion != 1 || !g.active("web") {
		t.Fatal("access config")
	}
	if _, err := g.DialUDP(netip.MustParseAddrPort("10.0.0.1:443")); err == nil {
		t.Fatal("web configuration permitted UDP")
	}
	next(t, b, eventFrame)
	c := fakeOpen(t, b, &net.TCPAddr{})
	if reply := g.UpdateConfig(2, []byte(lanConfig)); reply.Err == nil || reply.LastAppliedVersion != 1 {
		t.Fatal("privilege expansion")
	}
	if g.active("web") || b.ctx.Err() == nil {
		t.Fatal("did not revoke broker")
	}
	if _, err := c.Write([]byte("denied")); err == nil {
		t.Fatal("existing stream still usable")
	}
	for _, raw := range []string{
		`null`, `{}`, `{"ingress":[],"ingress":[]}`,
		strings.Replace(accessConfig, "app.example.com", "*.example.com", 1),
		strings.Replace(accessConfig, "8080", "9000", 1),
		strings.Replace(accessConfig, "http_status:404", "hello_world", 1),
		strings.Replace(accessConfig, `"hostname"`, `"path":"/foo","hostname"`, 1),
		strings.Replace(accessConfig, `"ingress"`, `"ingress":[],"ingress"`, 1),
		strings.Replace(accessConfig, `"ingress"`, `"ingress":[],"Ingress"`, 1),
	} {
		if allowedConfig(cfg, []byte(raw)) {
			t.Fatal("accepted unsafe remote configuration")
		}
	}
	cfg.Public = true
	if !cfg.valid() || !allowedConfig(cfg, []byte(publicConfig)) {
		t.Fatal("explicit public mode")
	}
	cfg.Mode = "lan"
	cfg.Origin = ""
	cfg.Hostname = ""
	if cfg.valid() || allowedConfig(cfg, []byte(publicConfig)) {
		t.Fatal("unexpected LAN configuration")
	}
}

func TestLANAddressGate(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	g := newGate(b, settings{Mode: "lan"})
	if _, err := g.DialUDP(netip.MustParseAddrPort("192.168.1.1:9999")); err == nil {
		t.Fatal("unconfigured UDP")
	}
	if g.UpdateConfig(1, []byte(lanConfig)).Err != nil {
		t.Fatal("LAN config")
	}
	next(t, b, eventFrame)
	for _, target := range []string{"127.0.0.1:80", "8.8.8.8:53", "10.1.2.3:0", "[::1]:443", "[::ffff:10.0.0.1]:80", "[fd00::1%loop]:80", "[2606:4700:cf1:2000::1]:53", "169.254.169.254:80"} {
		a := netip.MustParseAddrPort(target)
		if _, err := g.DialTCP(t.Context(), a); err == nil {
			t.Fatal("unsafe TCP")
		}
		if _, err := g.DialUDP(a); err == nil {
			t.Fatal("unsafe UDP")
		}
	}
	done := make(chan net.Conn, 1)
	go func() { c, _ := g.DialUDP(netip.MustParseAddrPort("192.168.0.1:1234")); done <- c }()
	f := next(t, b, openFrame)
	if string(f.data) != `{"kind":"origin_udp","target":"192.168.0.1:1234"}` {
		t.Fatal("open schema")
	}
	inject(t, b, openedFrame, f.id, "")
	c := <-done
	defer c.Close()
	inject(t, b, dataFrame, f.id, "udp")
	buf := make([]byte, 16)
	if n, err := c.Read(buf); n != 3 || err != nil {
		t.Fatal("UDP response")
	}
}

type capture struct{ *httptest.ResponseRecorder }

func (w capture) Write(p []byte) (int, error) {
	// cloudflared switches to a writable tunnel after a 101. A standard
	// httptest.ResponseRecorder rejects any body for informational statuses.
	if w.Code == http.StatusSwitchingProtocols {
		return w.Body.Write(p)
	}
	return w.ResponseRecorder.Write(p)
}

func (w capture) WriteRespHeaders(code int, h http.Header) error {
	for k, v := range h {
		w.Header()[k] = v
	}
	w.WriteHeader(code)
	return nil
}
func (w capture) AddTrailer(k, v string)                       { w.Header().Add(k, v) }
func (w capture) Hijack() (net.Conn, *bufio.ReadWriter, error) { return nil, nil, errDenied }

func TestWebRequestNeedsBrokerAndNoCredentialLeak(t *testing.T) {
	for _, public := range []bool{false, true} {
		b := newBroker(t.Context())
		cfg := webSettings()
		cfg.Public = public
		g := newGate(b, cfg)
		raw := accessConfig
		if public {
			raw = publicConfig
		}
		if g.UpdateConfig(1, []byte(raw)).Err != nil {
			t.Fatal("config")
		}
		next(t, b, eventFrame)
		w := capture{httptest.NewRecorder()}
		r := httptest.NewRequest("GET", "http://localhost:8080/a?b=1", nil)
		r.Host = cfg.Hostname
		if !public {
			r.Header.Set("Cf-Access-Jwt-Assertion", "fake.jwt.assertion")
		}
		r.Header.Set("Cf-Access-Authenticated-User-Email", "hidden@example.com")
		r.Header.Set("Cookie", "CF_Authorization=credential; app=allowed")
		r.Header.Set("X-Forwarded-Host", "blocked")
		done := make(chan error, 1)
		go func() { done <- g.ProxyHTTP(w, &tracing.TracedHTTPRequest{Request: r}, false) }()
		f := next(t, b, openFrame)
		var req request
		if json.Unmarshal(f.data, &req) != nil || req.Target != cfg.Hostname || req.Kind != "web" || (!public && req.JWT != "fake.jwt.assertion") || (public && req.JWT != "") {
			t.Fatal("web authorization missing")
		}
		inject(t, b, openedFrame, f.id, "")
		var body bytes.Buffer
		for !strings.Contains(body.String(), "\r\n\r\n") {
			body.Write(next(t, b, dataFrame).data)
		}
		s := body.String()
		if strings.Contains(s, "hidden") || strings.Contains(s, "credential") || strings.Contains(s, "assertion") || strings.Contains(s, "blocked") || !strings.Contains(s, "Host: app.example.com") || !strings.Contains(s, "Cookie: app=allowed") || !strings.HasPrefix(s, "GET /a?b=1 HTTP/1.1") {
			t.Fatal("upstream request not sanitized")
		}
		inject(t, b, dataFrame, f.id, "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
		select {
		case err := <-done:
			if err != nil || w.Code != 200 || w.Body.String() != "hello" {
				t.Fatal("origin response")
			}
		case <-time.After(2 * time.Second):
			t.Fatal("response blocked")
		}
		b.cancel()
	}
}

func TestAccessChecksBeforeDial(t *testing.T) {
	cfg := webSettings()
	r := httptest.NewRequest("GET", "https://app.example.com/", nil)
	if _, _, err := prepareWeb(r, cfg, false); err == nil {
		t.Fatal("missing JWT")
	}
	for _, bad := range []string{"prefix..suffix", "prefix.\".suffix", "no-assertion", "a.b.c d"} {
		r.Header.Set("Cf-Access-Jwt-Assertion", bad)
		if _, _, err := prepareWeb(r, cfg, false); err == nil {
			t.Fatal("malformed JWT")
		}
	}
	r.Header.Set("Cf-Access-Jwt-Assertion", "fake.jwt.assertion")
	r.Header.Add("Cf-Access-Jwt-Assertion", "duplicate")
	if _, _, err := prepareWeb(r, cfg, false); err == nil {
		t.Fatal("duplicate JWT")
	}
	r.Header.Set("Cf-Access-Jwt-Assertion", "fake.jwt.assertion")
	r.Host = "unexpected.example.com"
	if _, _, err := prepareWeb(r, cfg, false); err == nil {
		t.Fatal("bad hostname")
	}
	r.Host = cfg.Hostname
	r.Method = http.MethodConnect
	if _, _, err := prepareWeb(r, cfg, false); err == nil {
		t.Fatal("CONNECT")
	}
	r.Method = http.MethodGet
	r.Header.Set("Sec-WebSocket-Key", "fake")
	r.Header.Set("Sec-WebSocket-Version", "13")
	if out, jwt, err := prepareWeb(r, cfg, true); err != nil || jwt != "fake.jwt.assertion" || out.Body != http.NoBody || out.Header.Get("Upgrade") != "websocket" {
		t.Fatal("WebSocket negotiation")
	}
}

type privateStream struct {
	input  io.Reader
	output bytes.Buffer
	ack    bool
}

func (s *privateStream) AckConnection(string) error  { s.ack = true; return nil }
func (s *privateStream) Read(p []byte) (int, error)  { return s.input.Read(p) }
func (s *privateStream) Write(p []byte) (int, error) { return s.output.Write(p) }

func TestTCPRelayAcknowledgesOnlyAfterOpen(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	g := newGate(b, settings{Mode: "lan"})
	g.UpdateConfig(2, []byte(lanConfig))
	next(t, b, eventFrame)
	for _, allow := range []bool{false, true} {
		stream := &privateStream{input: strings.NewReader("input")}
		done := make(chan error, 1)
		go func() { done <- g.ProxyTCP(t.Context(), stream, &connection.TCPRequest{Dest: "10.1.2.3:22"}) }()
		f := next(t, b, openFrame)
		if string(f.data) != `{"kind":"origin_tcp","target":"10.1.2.3:22"}` {
			t.Fatal("TCP open payload")
		}
		if !allow {
			inject(t, b, rejectFrame, f.id, "")
			if <-done == nil || stream.ack {
				t.Fatal("TCP acknowledged a rejection")
			}
			continue
		}
		inject(t, b, openedFrame, f.id, "")
		if data := next(t, b, dataFrame); string(data.data) != "input" {
			t.Fatal("upstream bytes")
		}
		next(t, b, finFrame)
		inject(t, b, dataFrame, f.id, "output")
		inject(t, b, finFrame, f.id, "")
		if err := <-done; err != nil || !stream.ack || stream.output.String() != "output" {
			t.Fatal("downstream bytes")
		}
		next(t, b, closeFrame)
	}
}

func TestWebsocketExchange(t *testing.T) {
	b := newBroker(t.Context())
	defer b.cancel()
	cfg := webSettings()
	g := newGate(b, cfg)
	g.UpdateConfig(1, []byte(accessConfig))
	next(t, b, eventFrame)
	read, write := io.Pipe()
	defer read.Close()
	defer write.Close()
	r := httptest.NewRequest("GET", "https://app.example.com/events", read)
	r.Header.Set("Cf-Access-Jwt-Assertion", "fake.jwt.assertion")
	r.Header.Set("Sec-WebSocket-Key", "fake")
	r.Header.Set("Sec-WebSocket-Version", "13")
	w := capture{httptest.NewRecorder()}
	done := make(chan error, 1)
	go func() { done <- g.ProxyHTTP(w, &tracing.TracedHTTPRequest{Request: r}, true) }()
	f := next(t, b, openFrame)
	inject(t, b, openedFrame, f.id, "")
	var body bytes.Buffer
	for !strings.Contains(body.String(), "\r\n\r\n") {
		body.Write(next(t, b, dataFrame).data)
	}
	if !strings.Contains(body.String(), "Upgrade: websocket") {
		t.Fatal("websocket handshake")
	}
	inject(t, b, dataFrame, f.id, "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\nfrom-origin")
	go func() { _, _ = write.Write([]byte("from-client")) }()
	select {
	case data := <-b.out:
		if data.kind != dataFrame || string(data.data) != "from-client" {
			select {
			case err := <-done:
				t.Fatalf("websocket closed, response %d, error %v", w.Code, err)
			case <-time.After(time.Second):
				t.Fatalf("websocket unexpected frame %d", data.kind)
			}
		}
	case <-time.After(time.Second):
		t.Fatal("websocket client relay blocked")
	}
	inject(t, b, closeFrame, f.id, "")
	select {
	case err := <-done:
		if err != nil || w.Code != 101 || w.Body.String() != "from-origin" {
			t.Fatal("websocket response")
		}
	case <-time.After(time.Second):
		t.Fatal("websocket relay blocked")
	}
}

func TestEdgePoolAndStatus(t *testing.T) {
	l := zerolog.Nop()
	for _, s := range []string{"localhost:7844", "10.0.0.1:7844", "192.0.2.1:443", "[fd00::1]:7844", "192.0.2.2:7844"} {
		if _, err := edgePool([]string{s, "192.0.2.2:7844"}, &l); err == nil {
			t.Fatal("invalid edge")
		}
	}
	b := newBroker(t.Context())
	defer b.cancel()
	g := newGate(b, webSettings())
	for _, e := range []connection.Event{
		{Index: 1, EventType: connection.Connected, Protocol: connection.QUIC},
		{Index: 2, EventType: connection.Connected, Protocol: connection.HTTP2},
		{Index: 2, EventType: connection.Disconnected},
		{Index: 1, EventType: connection.Disconnected},
	} {
		g.OnTunnelEvent(e)
	}
	for _, want := range []string{"quic", "http2", "quic", "disconnected"} {
		f := next(t, b, eventFrame)
		if !bytes.Contains(f.data, []byte(want)) {
			t.Fatal("connection event mismatch")
		}
	}
	if _, err := b.bootstrap(nil).DialContext(t.Context(), "tcp", "unexpected:443"); err == nil {
		t.Fatal("bootstrap open allowed")
	}
	if b.receive(frame{kind: stopFrame}) != io.EOF {
		t.Fatal("stop handling")
	}
}
