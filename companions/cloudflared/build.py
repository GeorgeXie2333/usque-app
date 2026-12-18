"""Build the isolated Usque connector from verified inputs in a fresh directory."""

import argparse
import hashlib
import os
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CACHE = HERE / ".build"
COMMIT = "95a2e917c062e198555acd6c3f541636cbf0010a"  # cloudflared 2026.12.1
TOOLCHAIN = "go1.27.4"
PACKAGE = "./cmd/usque-cloudflared"
INPUTS = {
    "cloudflared.tar.gz": (
        f"https://codeload.github.com/cloudflare/cloudflared/tar.gz/{COMMIT}",
        "101a3be9fd83667fc3068f39233087c98a89cfb7df788dc16a05066f6321ba76",
    ),
    "roots.pem": (
        "https://curl.se/ca/cacert-2026-12-03.pem",
        "e356a5219f234da64b8589947e3a6f1ed9fc0906358c8d354d804bf3c0ff2f12",
    ),
}


def verified_input(name: str, offline: bool) -> bytes:
    url, digest = INPUTS[name]
    local = CACHE / name
    if local.is_file():
        data = local.read_bytes()
    elif offline:
        raise FileNotFoundError(local)
    else:
        # URLs and expected SHA-256 digests are compile-time constants.
        with urllib.request.urlopen(url, timeout=90) as response:  # noqa: S310
            data = response.read(32 << 20)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"unexpected SHA-256 for {name}")
    return data


def stage(directory: Path, offline: bool) -> Path:
    import io

    data = verified_input("cloudflared.tar.gz", offline)
    roots = verified_input("roots.pem", offline)
    for name, content in (("cloudflared.tar.gz", data), ("roots.pem", roots)):
        if not (CACHE / name).exists():
            (CACHE / name).write_bytes(content)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for item in archive:
            if not item.isfile():
                continue
            path = (directory / item.name).resolve()
            if not path.is_relative_to(directory):
                raise ValueError("unsafe archive path")
            path.parent.mkdir(exist_ok=True, parents=True)
            with archive.extractfile(item) as source:
                path.write_bytes(source.read())
    root = directory / f"cloudflared-{COMMIT}"
    cmd = root / PACKAGE
    cmd.mkdir()
    for source in (HERE / "src").glob("*.go"):
        shutil.copyfile(source, cmd / source.name)
    (cmd / "roots.pem").write_bytes(roots)
    adapt(root)
    return root


def adapt(root: Path) -> None:
    # These are the only changes applied to Cloudflare's Apache-2.0 source.
    # Never fall back to an unmodified executable if an anchor drifts.
    def edit(path: str, old: str, new: str, count: int = 1) -> None:
        target = root / path
        data = target.read_text(encoding="utf-8")
        if data.count(old) != count:
            raise ValueError(f"upstream hook changed in {path}")
        target.write_text(data.replace(old, new), encoding="utf-8", newline="\n")

    def region(path: str, start: str, end: str, replacement: str) -> None:
        data = (root / path).read_text(encoding="utf-8")
        a = data.index(start)
        edit(path, data[a : data.index(end, a)], replacement)

    tunnel = "supervisor/tunnel.go"
    supervisor = "supervisor/supervisor.go"
    for path in (supervisor, tunnel):
        edit(path, "*orchestration.Orchestrator", "BrokerOrchestrator", 2)
        edit(path, '"github.com/cloudflare/cloudflared/orchestration"', "")
    edit(tunnel, '"github.com/getsentry/sentry-go"', '"net/http"')
    edit(
        tunnel,
        '"github.com/cloudflare/cloudflared/connection/dialopts"',
        'cfdflow "github.com/cloudflare/cloudflared/flow"',
    )
    edit(
        tunnel,
        "type TunnelConfig struct {",
        """type BrokerOrchestrator interface {
        connection.Orchestrator
        GetFlowLimiter() cfdflow.Limiter
    }
    type TunnelConfig struct {
        BrokerEdge *edgediscovery.Edge
        BootstrapTransport http.RoundTripper
        BrokerTCP func(context.Context, string) (net.Conn, error)
        BrokerUDP func(context.Context, netip.AddrPort) (net.PacketConn, error)
    """,
    )
    region(
        supervisor,
        "isStaticEdge :=",
        "// Cap the group size",
        """edgeIPs := config.BrokerEdge
    if edgeIPs == nil || config.BrokerTCP == nil || config.BrokerUDP == nil || config.BootstrapTransport == nil {
        return nil, errors.New("missing broker")
    }
    """,
    )
    edit(supervisor, "go s.config.OriginDNSService.StartRefreshLoop(ctx)", "// No local resolver.")
    edit(
        supervisor,
        "bootstrap.NewClient(credentialEndpoint, config.BootstrapBackoffRetries, log.Logger())",
        "bootstrap.NewBrokerClient(credentialEndpoint, config.BootstrapBackoffRetries, log.Logger(), config.BootstrapTransport)",
    )
    edit(
        "bootstrap/client.go",
        "// newClient creates",
        """func NewBrokerClient(endpoint string, retries uint, log *zerolog.Logger, transport http.RoundTripper) *Client {
        client := NewClient(endpoint, retries, log)
        client.httpClient.Transport = transport
        return client
    }

    // newClient creates""",
    )
    edit(
        "edgediscovery/edgediscovery.go",
        "// ResolveEdge runs",
        """func BrokerEdge(log *zerolog.Logger, addresses []*allregions.EdgeAddr) *Edge {
        return &Edge{log: log, regions: allregions.NewNoResolve(addresses)}
    }

    // ResolveEdge runs""",
    )
    edit(tunnel, "tlsConfig, addr.TCP, e.edgeBindAddr)", "tlsConfig, addr.TCP, e.config.BrokerTCP)")
    dial = "edgediscovery/dial.go"
    edit(dial, "localIP net.IP,", "open func(context.Context, string) (net.Conn, error),")
    region(
        dial,
        "dialer := net.Dialer{}",
        "if err != nil {",
        "edgeConn, err := open(dialCtx, edgeTCPAddr.String())\n\t",
    )
    edit(
        dial,
        "if err = tlsEdgeConn.Handshake(); err != nil {",
        "if err = tlsEdgeConn.HandshakeContext(dialCtx); err != nil {\n\t\t_ = edgeConn.Close()",
    )
    region(
        tunnel,
        "conn, err := connection.DialQuic(",
        "if err != nil {",
        "conn, err := connection.DialQuic(ctx, quicConfig, config, edgeAddr, e.config.BrokerUDP)\n\t",
    )
    edit(tunnel, "e.reportErrorToSentry(err, connOptions.FeatureSnapshot.PostQuantum)", "")
    region(tunnel, "// The reportErrorToSentry", "type connectedFuse struct", "")
    quic = "connection/quic.go"
    region(
        quic,
        '"fmt"',
        "func DialQuic(",
        """"net"
        "net/netip"

        "github.com/quic-go/quic-go"
        cfdquic "github.com/cloudflare/cloudflared/quic"
    )

    """,
    )
    region(
        quic,
        "localAddr net.IP,",
        "if err != nil {",
        """open func(context.Context, netip.AddrPort) (net.PacketConn, error),
    ) (cfdquic.QUICConnection, error) {
        udpConn, err := open(ctx, edgeAddr)
        """,
    )
    content = (root / quic).read_text(encoding="utf-8")
    edit(quic, content[content.index("func createUDPConnForConnIndex") :], "")
    edit(
        "connection/control.go",
        "c.observer.metrics.regSuccess",
        """if !registrationDetails.TunnelIsRemotelyManaged {
        registrationClient.Close()
        return errors.New("requires remote management")
    }
    c.observer.metrics.regSuccess""",
    )
    edit(
        "connection/http2.go",
        "json.NewDecoder(r.Body).Decode(&configBody)",
        "json.NewDecoder(http.MaxBytesReader(nil, r.Body, 65536)).Decode(&configBody)",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "test", "vet", "fuzz"))
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--race", action="store_true")
    args = parser.parse_args()
    CACHE.mkdir(exist_ok=True)
    env = dict(
        os.environ,
        GOTOOLCHAIN=TOOLCHAIN,
        GOENV="off",
        GOFLAGS="",
        GOWORK="off",
        CGO_ENABLED="1" if args.race else "0",
        GOCACHE=str(CACHE / "go-cache"),
    )
    if args.offline:
        env.update(GOPROXY="off")
    if args.race and args.action != "test":
        parser.error("--race only applies to test")
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        root = stage(Path(tmp), args.offline)
        action = "test" if args.action == "fuzz" else args.action
        flags = ["go", action, "-mod=readonly", "-trimpath", "-buildvcs=false"]
        if args.action == "fuzz":
            flags.extend(["-run=^$", "-fuzz=FuzzWire", "-fuzztime=10s", "-parallel=2"])
        if args.action == "build":
            output = args.output or CACHE / (
                "usque-cloudflared.exe" if os.name == "nt" else "usque-cloudflared"
            )
            flags.extend(["-o", str(output.resolve())])
        elif args.action == "test":
            flags.extend(["-count=1", "-timeout=60s"])
            if args.race:
                flags.append("-race")
        # The command and package are fixed, and args.action is an enum.
        subprocess.run([*flags, PACKAGE], cwd=root, env=env, check=True)  # noqa: S603


if __name__ == "__main__":
    main()
