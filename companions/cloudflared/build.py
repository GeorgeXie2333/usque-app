"""Build the isolated Usque connector from verified inputs in a fresh directory."""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CACHE = HERE / ".build"
COMMIT = "95a2e917c062e198555acd6c3f541636cbf0010a"  # cloudflared 2026.12.1
TOOLCHAIN = "go1.27.5"
SCANNER = "golang.org/x/vuln/cmd/govulncheck@v1.11.0"
PACKAGE = "./cmd/usque-cloudflared"
NOTICES = HERE.parents[1] / "apps/usque_gui/assets/licenses/cloudflared.txt"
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


def linked_packages(root: Path, env: dict[str, str]):
    """Yield each module name, module directory and package directory in the six executables."""
    command = ["go", "list", "-mod=readonly", "-deps", "-json=Dir,Standard,Module", PACKAGE]
    decoder = json.JSONDecoder()
    for os_name in ("linux", "windows", "darwin"):
        for arch in ("amd64", "arm64"):
            output = subprocess.run(  # noqa: S603 - fixed arguments and constant targets
                command,
                cwd=root,
                env={**env, "GOOS": os_name, "GOARCH": arch},
                check=True,
                stdout=subprocess.PIPE,
                text=True,
                encoding="utf-8",
            ).stdout.rstrip()
            position = 0
            while position < len(output):
                package, end = decoder.raw_decode(output, position)
                position = end + 1
                if package.get("Standard"):
                    continue
                module = package["Module"]
                # Name the source that was compiled, which a replacement can change.
                module = module.get("Replace", module)
                name = f"{module['Path']} {module.get('Version', '')}"
                if module.get("Main"):
                    name = "cloudflared 2026.12.1"
                yield name, Path(module["Dir"]), Path(package["Dir"])


def notices(root: Path, env: dict[str, str]) -> str:
    """Collect the license of everything linked into any of the six executables."""
    texts: dict[str, set[str]] = {}
    names: set[str] = set()
    for name, base, directory in linked_packages(root, env):
        names.add(name)
        # A package can have its own license below the one of its module.
        while True:
            for path in sorted(directory.iterdir()):
                if re.match(r"(licen[cs]e|copying|notice)\b", path.name, re.I) and path.is_file():
                    text = path.read_text(encoding="utf-8").replace("\r\n", "\n").strip()
                    texts.setdefault(text, set()).add(name)
            if directory == base:
                break
            directory = directory.parent
    unlicensed = names.difference(*texts.values())
    if unlicensed:
        raise ValueError(f"no license file: {sorted(unlicensed)}")
    # The Go runtime and standard library are linked in as well.
    goroot = subprocess.run(
        ["go", "env", "GOROOT"],  # noqa: S607 - the same compiler that builds the connector
        cwd=root,
        env=env,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout.strip()
    text = (Path(goroot) / "LICENSE").read_text(encoding="utf-8").strip()
    texts.setdefault(text, set()).add(f"Go {TOOLCHAIN.removeprefix('go')}")
    parts = [
        "Usque's Cloudflare Tunnel connector is a modified build of cloudflared.\n"
        "It is a separate download and is not made or endorsed by Cloudflare.\n"
        f"Source: https://github.com/cloudflare/cloudflared/tree/{COMMIT}\n"
        "Changes: https://github.com/GeorgeXie2333/usque-app/tree/main/companions/cloudflared\n\n"
        f"It contains the Mozilla CA certificates from {INPUTS['roots.pem'][0]}\n"
        "under the Mozilla Public License 2.0, https://www.mozilla.org/MPL/2.0/."
    ]
    sections = sorted((sorted(users), text) for text, users in texts.items())
    parts.extend("\n".join(users) + "\n\n" + text for users, text in sections)
    lines = ("\n\n" + "-" * 72 + "\n\n").join(parts).splitlines()
    return "\n".join(line.rstrip() for line in lines) + "\n"


def audit(root: Path, env: dict[str, str]) -> None:
    """Fail when a known vulnerable function is linked into the connector."""
    tools = root / ".tools"
    image = tools / "connector"
    # The scanner runs here, whatever GOOS and GOARCH select for the connector.
    host = {name: value for name, value in env.items() if name not in ("GOOS", "GOARCH")}
    # Fixed arguments. The Go checksum database verifies the pinned scanner.
    for command, environment in (
        (["go", "install", SCANNER], {**host, "GOBIN": str(tools)}),
        # Unlike the shipped build, keep the symbol table that the scanner reads.
        (["go", "build", "-mod=readonly", "-trimpath", "-o", str(image), PACKAGE], env),
        ([str(tools / "govulncheck"), "-mode=binary", str(image)], host),
    ):
        subprocess.run(command, cwd=root, env=environment, check=True)  # noqa: S603


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "test", "vet", "fuzz", "notices", "audit"))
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
        if args.action == "notices":
            output = args.output or NOTICES
            output.write_text(notices(root, env), encoding="utf-8", newline="\n")
            return
        if args.action == "audit":
            audit(root, env)
            return
        action = "test" if args.action == "fuzz" else args.action
        flags = ["go", action, "-mod=readonly", "-trimpath", "-buildvcs=false"]
        if args.action == "build":
            # Symbols and DWARF are a third of the download. Panics keep function names.
            flags.append("-ldflags=-s -w")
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
