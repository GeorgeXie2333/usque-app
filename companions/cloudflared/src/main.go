package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	_ "embed"
	"encoding/base64"
	"encoding/json"
	"io"
	"log"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"os"
	"runtime"
	"runtime/debug"
	"strings"
	"time"

	"github.com/cloudflare/cloudflared/client"
	"github.com/cloudflare/cloudflared/connection"
	"github.com/cloudflare/cloudflared/edgediscovery"
	"github.com/cloudflare/cloudflared/edgediscovery/allregions"
	"github.com/cloudflare/cloudflared/features"
	"github.com/cloudflare/cloudflared/ingress"
	"github.com/cloudflare/cloudflared/signal"
	"github.com/cloudflare/cloudflared/supervisor"
	"github.com/cloudflare/cloudflared/tlsconfig"
	"github.com/google/uuid"
	"github.com/rs/zerolog"
)

//go:embed roots.pem
var publicCAs []byte

const version = "2026.12.1"

type settings struct {
	Version    int      `json:"version"`
	Check      bool     `json:"check,omitempty"`
	Public     bool     `json:"public,omitempty"`
	Token      string   `json:"token"`
	Mode       string   `json:"mode"`
	Protocol   string   `json:"protocol"`
	Edges      []string `json:"edges"`
	Hostname   string   `json:"hostname,omitempty"`
	Origin     string   `json:"origin,omitempty"`
	Bootstrap  bool     `json:"bootstrap,omitempty"`
	DatagramV3 bool     `json:"datagram_v3,omitempty"`
}

func (s settings) Snapshot() features.FeatureSnapshot {
	f := features.FeatureSnapshot{SkipPrechecks: true, PostQuantum: features.PostQuantumPrefer, DatagramVersion: features.DatagramV2}
	if s.DatagramV3 {
		f.DatagramVersion = features.DatagramV3
		f.FeaturesList = append(f.FeaturesList, features.FeatureDatagramV3_2)
	}
	if s.Bootstrap {
		f.FeaturesList = append(f.FeaturesList, features.FeatureTunnelBootstrap)
	}
	return f
}

func (s settings) valid() bool {
	if s.Version != 1 || s.Check || len(s.Edges) < 2 || len(s.Edges) > 128 {
		return false
	}
	if s.Protocol != "http2" && s.Protocol != "quic" && s.Protocol != "auto" {
		return false
	}
	switch s.Mode {
	case "lan":
		return !s.Public && s.Hostname == "" && s.Origin == ""
	case "web":
		if !validHostname(s.Hostname) {
			return false
		}
		u, err := url.Parse(s.Origin)
		if err != nil || (u.Scheme != "http" && u.Scheme != "https") || s.Origin != u.Scheme+"://"+u.Host {
			return false
		}
		a, err := netip.ParseAddrPort(u.Host)
		return err == nil && a.Port() != 0 && a.Addr().Zone() == "" && !a.Addr().Is4In6() &&
			(a.Addr().IsLoopback() || a.Addr().IsPrivate())
	}
	return false
}

func validHostname(host string) bool {
	if len(host) > 253 || !strings.Contains(host, ".") {
		return false
	}
	if _, err := netip.ParseAddr(host); err == nil {
		return false
	}
	for _, label := range strings.Split(host, ".") {
		if len(label) == 0 || len(label) > 63 || label[0] == '-' || label[len(label)-1] == '-' {
			return false
		}
		for _, ch := range label {
			if !(ch >= 'a' && ch <= 'z' || ch >= '0' && ch <= '9' || ch == '-') {
				return false
			}
		}
	}
	return true
}

func credentials(raw string) (connection.Credentials, error) {
	var t connection.TunnelToken
	v, err := base64.StdEncoding.Strict().DecodeString(raw)
	if err != nil {
		return connection.Credentials{}, errDenied
	}
	defer clear(v)
	if json.Unmarshal(v, &t) != nil || t.Endpoint != "" || t.AccountTag == "" || t.TunnelID == uuid.Nil || len(t.TunnelSecret) == 0 {
		return connection.Credentials{}, errDenied
	}
	return t.Credentials(), nil
}

// The Engine supplies addresses alternating between the two edge regions.
// Never invoke the system resolver, even for an unexpected host in a token.
func edgePool(addresses []string, l *zerolog.Logger) (*edgediscovery.Edge, error) {
	var addrs []*allregions.EdgeAddr
	seen := make(map[netip.AddrPort]bool)
	for _, s := range addresses {
		a, err := netip.ParseAddrPort(s)
		ip := a.Addr()
		if err != nil || a.Port() != 7844 || !ip.IsGlobalUnicast() || ip.IsPrivate() || ip.Is4In6() || ip.Zone() != "" || seen[a] {
			return nil, errDenied
		}
		seen[a] = true
		family := allregions.V4
		if ip.Is6() {
			family = allregions.V6
		}
		addrs = append(addrs, &allregions.EdgeAddr{TCP: net.TCPAddrFromAddrPort(a), UDP: net.UDPAddrFromAddrPort(a), IPVersion: family})
	}
	if len(addrs) < 2 {
		return nil, errDenied
	}
	return edgediscovery.BrokerEdge(l, addrs), nil
}

func (b *broker) edgeTCP(ctx context.Context, target string) (net.Conn, error) {
	a, err := netip.ParseAddrPort(target)
	if err != nil || a.Port() != 7844 {
		return nil, errDenied
	}
	return b.open(ctx, request{Kind: "edge_tcp", Target: a.String()}, net.TCPAddrFromAddrPort(a))
}
func (b *broker) edgeUDP(ctx context.Context, a netip.AddrPort) (net.PacketConn, error) {
	if a.Port() != 7844 {
		return nil, errDenied
	}
	return b.open(ctx, request{Kind: "edge_udp", Target: a.String()}, net.UDPAddrFromAddrPort(a))
}

func (b *broker) bootstrap(roots *x509.CertPool) *http.Transport {
	return &http.Transport{
		Proxy: nil, DisableKeepAlives: true,
		TLSClientConfig: &tls.Config{RootCAs: roots, MinVersion: tls.VersionTLS12},
		DialContext: func(ctx context.Context, network, target string) (net.Conn, error) {
			if network != "tcp" || target != "api.cftunnel.com:443" {
				return nil, errDenied
			}
			return b.open(ctx, request{Kind: "bootstrap_tcp", Target: target}, &net.TCPAddr{Port: 443})
		},
	}
}

func (b *broker) run(cfg settings) error {
	if !cfg.valid() {
		return errDenied
	}
	creds, err := credentials(cfg.Token)
	if err != nil {
		return err
	}
	cfg.Token = ""
	defer clear(creds.TunnelSecret)
	logger := zerolog.Nop()
	edges, err := edgePool(cfg.Edges, &logger)
	if err != nil {
		return err
	}
	info, err := client.NewConfig(version, runtime.GOOS+"_"+runtime.GOARCH, cfg)
	if err != nil {
		return err
	}
	proto, err := connection.NewProtocolSelector(cfg.Protocol, &logger)
	if err != nil {
		return err
	}
	public := x509.NewCertPool()
	if !public.AppendCertsFromPEM(publicCAs) {
		return errDenied
	}
	roots := public.Clone()
	extras, err := tlsconfig.GetCloudflareRootCA()
	if err != nil {
		return err
	}
	for _, cert := range extras {
		roots.AddCert(cert)
	}
	edgeTLS := make(map[connection.Protocol]*tls.Config)
	for _, p := range connection.ProtocolList {
		t := p.TLSSettings()
		edgeTLS[p] = &tls.Config{RootCAs: roots, MinVersion: tls.VersionTLS12, ServerName: t.ServerName, NextProtos: t.NextProtos}
	}
	observer := connection.NewObserver(&logger)
	gate := newGate(b, cfg)
	observer.RegisterSink(gate)
	origins := ingress.NewOriginDialer(ingress.OriginConfig{DefaultDialer: gate, TCPWriteTimeout: 30 * time.Second}, &logger)
	config := &supervisor.TunnelConfig{
		ClientConfig: info, Log: &logger, Observer: observer, ReportedVersion: version,
		BrokerEdge: edges, BrokerTCP: b.edgeTCP, BrokerUDP: b.edgeUDP, BootstrapTransport: b.bootstrap(public),
		NoPrechecks: true, OriginDialerService: origins, NamedTunnel: &connection.TunnelProperties{Credentials: creds},
		HAConnections: min(4, len(cfg.Edges)), GracePeriod: 5 * time.Second, Retries: 5, MaxEdgeAddrRetries: 2,
		BootstrapBackoffRetries: 3, ProtocolSelector: proto, EdgeTLSConfigs: edgeTLS,
		RPCTimeout: 5 * time.Second, WriteStreamTimeout: 30 * time.Second, DisableQUICPathMTUDiscovery: true,
	}
	sup, err := supervisor.NewSupervisor(config, gate, b.ctx.Done())
	if err != nil {
		return err
	}
	b.emit(status{State: "starting"})
	return sup.Run(b.ctx, signal.New(make(chan struct{})))
}

func start(r io.Reader, w io.Writer) error {
	f, err := readFrame(r)
	if err != nil || f.kind != initFrame || f.id != 0 {
		return errProtocol
	}
	var cfg settings
	decoder := json.NewDecoder(bytes.NewReader(f.data))
	decoder.DisallowUnknownFields()
	if !uniqueJSON(json.NewDecoder(bytes.NewReader(f.data)), 0) || decoder.Decode(&cfg) != nil || decoder.Decode(new(any)) != io.EOF || cfg.Version != 1 {
		return errProtocol
	}
	clear(f.data)
	if cfg.Check {
		if cfg.Public || cfg.Token != "" || len(cfg.Edges) > 0 || cfg.Mode != "" || cfg.Protocol != "" || cfg.Origin != "" || cfg.Hostname != "" || cfg.Bootstrap || cfg.DatagramV3 {
			return errProtocol
		}
		return (frame{kind: eventFrame, data: []byte(`{"state":"ready"}`)}).write(w)
	}
	b := newBroker(context.Background())
	defer b.cancel()
	b.serve(r, w)
	err = b.run(cfg)
	if b.ctx.Err() != nil {
		return nil
	}
	if err != nil {
		b.emit(status{State: "error", Code: "tunnel_failed"})
	}
	return err
}

func main() {
	log.SetOutput(io.Discard)
	debug.SetTraceback("none")
	if len(os.Args) != 1 || start(os.Stdin, os.Stdout) != nil {
		os.Exit(1)
	}
}
