package main

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/netip"
	"strings"
	"sync"
	"time"

	"github.com/cloudflare/cloudflared/connection"
	cfdflow "github.com/cloudflare/cloudflared/flow"
	"github.com/cloudflare/cloudflared/tracing"
	"github.com/cloudflare/cloudflared/tunnelrpc/pogs"
)

// Remote configuration can enable only the exact mode selected locally.
// This implementation never constructs an upstream ingress service, shell,
// management endpoint, local DNS resolver, or a general-purpose origin dialer.
type gate struct {
	b         *broker
	cfg       settings
	limit     cfdflow.Limiter
	mu        sync.RWMutex
	version   int32
	blocked   bool
	connected map[uint8]connection.Protocol
}

func newGate(b *broker, cfg settings) *gate {
	return &gate{b: b, cfg: cfg, limit: cfdflow.NewLimiter(96), version: -1, connected: make(map[uint8]connection.Protocol)}
}

func (g *gate) OnTunnelEvent(e connection.Event) {
	g.mu.Lock()
	defer g.mu.Unlock()
	switch e.EventType {
	case connection.Connected:
		g.connected[e.Index] = e.Protocol
	case connection.Disconnected, connection.Unregistering, connection.Reconnecting:
		delete(g.connected, e.Index)
	default:
		return
	}
	if len(g.connected) == 0 {
		g.b.emit(status{State: "disconnected"})
		return
	}
	// A group with even one HTTP/2 edge has only partial UDP service.
	protocol := "quic"
	for _, p := range g.connected {
		if p == connection.HTTP2 {
			protocol = "http2"
		}
	}
	g.b.emit(status{State: "connected", Protocol: protocol})
}

func (g *gate) GetFlowLimiter() cfdflow.Limiter                 { return g.limit }
func (g *gate) GetConfigJSON() ([]byte, error)                  { return nil, errDenied }
func (g *gate) GetOriginProxy() (connection.OriginProxy, error) { return g, nil }

func (g *gate) UpdateConfig(version int32, raw []byte) *pogs.UpdateConfigurationResponse {
	g.mu.Lock()
	defer g.mu.Unlock()
	reply := &pogs.UpdateConfigurationResponse{LastAppliedVersion: g.version}
	if g.blocked {
		reply.Err = errDenied
		return reply
	}
	if version >= 0 && version < g.version {
		return reply
	}
	if version < 0 || !allowedConfig(g.cfg, raw) {
		g.blocked = true
		reply.Err = errDenied
		g.b.emit(status{State: "error", Code: "configuration_rejected"})
		g.b.cancel() // Fence already-open streams as well as future OPEN requests.
		return reply
	}
	g.version = version
	reply.LastAppliedVersion = version
	g.b.emit(status{State: "configured"})
	return reply
}

// Reject ambiguous JSON before using the standard decoder's last-key-wins
// representation for the small, locally permitted configuration subset.
func uniqueJSON(d *json.Decoder, depth int) bool {
	if depth > 16 {
		return false
	}
	t, err := d.Token()
	if err != nil {
		return false
	}
	delim, ok := t.(json.Delim)
	if !ok {
		return true
	}
	names := make(map[string]bool)
	for d.More() {
		if delim == '{' {
			key, err := d.Token()
			name, ok := key.(string)
			if err != nil || !ok || names[name] {
				return false
			}
			names[name] = true
		}
		if !uniqueJSON(d, depth+1) {
			return false
		}
	}
	_, err = d.Token()
	return err == nil
}

func allowedConfig(cfg settings, raw []byte) bool {
	if len(raw) > maxPayload || !uniqueJSON(json.NewDecoder(bytes.NewReader(raw)), 0) {
		return false
	}
	var v map[string]any
	if json.Unmarshal(raw, &v) != nil || v == nil {
		return false
	}
	for k := range v {
		switch k {
		case "ingress", "warp-routing", "originRequest", "configurationFlags", "disablePathNormalization":
		default:
			return false
		}
	}
	if w, exists := v["warp-routing"]; exists {
		obj, ok := w.(map[string]any)
		if !ok {
			return false
		}
		if enabled, present := obj["enabled"]; present && cfg.Mode == "lan" && enabled != true {
			return false
		}
	}
	rules, ok := v["ingress"].([]any)
	if !ok && v["ingress"] != nil {
		return false
	}
	matches := func(index int, host, service string) bool {
		r, ok := rules[index].(map[string]any)
		if !ok || r["service"] != service {
			return false
		}
		for key := range r {
			switch key {
			case "hostname", "service", "originRequest", "path":
			default:
				return false
			}
		}
		if path, exists := r["path"]; exists && path != "" {
			return false
		}
		h, exists := r["hostname"]
		return h == host || !exists && host == ""
	}
	// originRequest and routing overrides are never applied. In particular
	// remote TLS, header and DNS knobs cannot redirect an approved origin.
	if cfg.Mode == "lan" {
		return len(rules) == 0 || len(rules) == 1 && matches(0, "", "http_status:404")
	}
	return cfg.Mode == "web" && len(rules) == 2 && matches(0, cfg.Hostname, cfg.Origin) && matches(1, "", "http_status:404")
}

func (g *gate) active(mode string) bool {
	g.mu.RLock()
	defer g.mu.RUnlock()
	return g.version >= 0 && !g.blocked && g.cfg.Mode == mode && g.b.ctx.Err() == nil
}

func allowedLAN(a netip.AddrPort) bool {
	ip := a.Addr()
	return a.Port() != 0 && ip.IsPrivate() && !ip.Is4In6() && ip.Zone() == ""
}

func (g *gate) DialTCP(ctx context.Context, a netip.AddrPort) (net.Conn, error) {
	if !g.active("lan") || !allowedLAN(a) {
		return nil, errDenied
	}
	return g.b.open(ctx, request{Kind: "origin_tcp", Target: a.String()}, net.TCPAddrFromAddrPort(a))
}
func (g *gate) DialUDP(a netip.AddrPort) (net.Conn, error) {
	if !g.active("lan") || !allowedLAN(a) {
		return nil, errDenied
	}
	return g.b.open(g.b.ctx, request{Kind: "origin_udp", Target: a.String()}, net.UDPAddrFromAddrPort(a))
}

// Copy on the request goroutine towards the edge. Returning closes the
// upstream request stream, which wakes any outstanding body read.
func relay(ctx context.Context, dst io.Writer, src io.Reader, origin io.ReadWriteCloser) {
	stop := context.AfterFunc(ctx, func() { origin.Close() })
	defer stop()
	go func() {
		_, err := io.Copy(origin, src)
		if half, ok := origin.(interface{ CloseWrite() error }); ok && err == nil {
			if half.CloseWrite() == nil {
				return
			}
		}
		origin.Close()
	}()
	_, _ = io.Copy(dst, origin)
}

func (g *gate) ProxyTCP(ctx context.Context, rw connection.ReadWriteAcker, r *connection.TCPRequest) error {
	a, err := netip.ParseAddrPort(r.Dest)
	if err != nil || g.limit.Acquire("tcp") != nil {
		return errDenied
	}
	defer g.limit.Release()
	c, err := g.DialTCP(ctx, a)
	if err != nil {
		return errDenied
	}
	defer c.Close()
	if err = rw.AckConnection(""); err != nil {
		return errDenied
	}
	relay(ctx, rw, rw, c)
	return nil
}

func stripHop(h http.Header) {
	for _, line := range h.Values("Connection") {
		for _, k := range strings.Split(line, ",") {
			h.Del(strings.TrimSpace(k))
		}
	}
	for _, name := range []string{"Connection", "Keep-Alive", "Proxy-Authenticate", "Proxy-Authorization", "Proxy-Connection", "TE", "Trailer", "Transfer-Encoding", "Upgrade"} {
		h.Del(name)
	}
}

// Check compact JWS framing before crossing IPC. The Engine verifies the
// signature, time window, issuer, audience and local identity policy.
func compactAssertion(s string) bool {
	if len(s) > 16384 || strings.Count(s, ".") != 2 {
		return false
	}
	for part := range strings.SplitSeq(s, ".") {
		if part == "" {
			return false
		}
		for _, ch := range part {
			if !(ch >= 'a' && ch <= 'z' || ch >= 'A' && ch <= 'Z' || ch >= '0' && ch <= '9' || ch == '-' || ch == '_') {
				return false
			}
		}
	}
	return true
}

func prepareWeb(r *http.Request, cfg settings, ws bool) (*http.Request, string, error) {
	host := cfg.Hostname
	if r.Host != host || strings.EqualFold(r.Method, http.MethodConnect) || r.URL == nil || r.URL.Opaque != "" || r.URL.User != nil ||
		len(r.Header.Values("Host")) != 0 || strings.HasPrefix(r.URL.Path, "//") || (r.URL.Path != "" && !strings.HasPrefix(r.URL.Path, "/")) {
		return nil, "", errDenied
	}
	var jwt string
	if !cfg.Public {
		assertions := r.Header.Values("Cf-Access-Jwt-Assertion")
		if len(assertions) != 1 || !compactAssertion(assertions[0]) {
			return nil, "", errDenied
		}
		jwt = assertions[0]
	}
	// One request, one independently authorized stream. Never let the URL,
	// a forwarded host header, or a connection pool select another target.
	out := r.Clone(r.Context())
	out.RequestURI = ""
	out.URL.Scheme = "http"
	out.URL.Host = host
	out.URL.Fragment = ""
	out.Host = host
	out.Close = !ws
	out.Trailer = nil
	out.TransferEncoding = nil
	stripHop(out.Header)
	out.Header.Del("Content-Length")
	for k := range out.Header {
		if strings.HasPrefix(strings.ToLower(k), "cf-access-") {
			out.Header.Del(k)
		}
	}
	for _, h := range []string{"X-Forwarded-Host", "Forwarded", "X-Original-URL", "X-Rewrite-URL"} {
		out.Header.Del(h)
	}
	if len(out.Header.Values("Cookie")) > 0 {
		all := out.Cookies()
		out.Header.Del("Cookie")
		for _, cookie := range all {
			if cookie.Name != "CF_Authorization" {
				out.AddCookie(cookie)
			}
		}
	}
	if ws {
		if r.Method != http.MethodGet || r.Header.Get("Sec-WebSocket-Key") == "" || r.Header.Get("Sec-WebSocket-Version") != "13" {
			return nil, "", errDenied
		}
		out.Body = http.NoBody
		out.ContentLength = 0
		out.Header.Set("Connection", "Upgrade")
		out.Header.Set("Upgrade", "websocket")
	}
	return out, jwt, nil
}

func (g *gate) ProxyHTTP(w connection.ResponseWriter, tr *tracing.TracedHTTPRequest, ws bool) error {
	deny := func() error { return w.WriteRespHeaders(http.StatusForbidden, make(http.Header)) }
	if !g.active("web") || g.limit.Acquire("http") != nil {
		return deny()
	}
	defer g.limit.Release()
	r, jwt, err := prepareWeb(tr.Request, g.cfg, ws)
	if err != nil {
		return deny()
	}
	transport := http.Transport{
		Proxy: nil, DisableKeepAlives: true, MaxResponseHeaderBytes: 64 << 10, ResponseHeaderTimeout: 30 * time.Second,
		DialContext: func(ctx context.Context, network, target string) (net.Conn, error) {
			if network != "tcp" || target != g.cfg.Hostname+":80" || !g.active("web") {
				return nil, errDenied
			}
			return g.b.open(ctx, request{Kind: "web", Target: g.cfg.Hostname, JWT: jwt}, &net.TCPAddr{})
		},
	}
	defer transport.CloseIdleConnections()
	resp, err := transport.RoundTrip(r)
	if err != nil {
		return deny()
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusSwitchingProtocols {
		rwc, ok := resp.Body.(io.ReadWriteCloser)
		if !ws || !ok || !strings.EqualFold(resp.Header.Get("Upgrade"), "websocket") {
			return deny()
		}
		if err := w.WriteRespHeaders(resp.StatusCode, resp.Header); err != nil {
			return errDenied
		}
		relay(r.Context(), w, tr.Body, rwc)
		return nil
	}
	stripHop(resp.Header)
	if err := w.WriteRespHeaders(resp.StatusCode, resp.Header); err != nil {
		return errDenied
	}
	if _, err = io.Copy(w, resp.Body); err != nil {
		return errDenied
	}
	return nil
}
