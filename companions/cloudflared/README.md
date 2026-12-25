# Restricted Cloudflare Tunnel companion

This optional executable runs one remotely managed tunnel. The Engine selects
the local policy, owns all network sockets and starts a fresh sandboxed
process with private stdin and stdout. The companion runs the upstream
Cloudflare Tunnel registration, retry, TLS, HTTP/2 and QUIC code. It has no
CLI, daemon, updater, credential files, embedded HTTP listener, CLI
configuration loader, system DNS discovery, ICMP forwarding or management API.

## Build and test

Use Python 3.10+ and Go 1.27.5. From the workspace root run

```sh
python companions/cloudflared/build.py test
python companions/cloudflared/build.py fuzz
python companions/cloudflared/build.py vet
python companions/cloudflared/build.py build
python companions/cloudflared/build.py audit
python companions/cloudflared/build.py notices
python companions/cloudflared/check.py companions/cloudflared/.build/usque-cloudflared
python -m unittest discover -s companions/cloudflared -p 'test_*.py'
```

The builder downloads a SHA-256-pinned source archive and CA file to
`.build/` and uses the upstream Go module locks. It applies reviewed hooks to
a temporary tree and compiles only `cmd/usque-cloudflared`. A missing hook or
digest mismatch stops the build. Set `GOOS` and `GOARCH` for cross-compilation
and supply `--output` for the destination. Subsequent invocations can use
`--offline` when the toolchain, modules and verified inputs are cached.
`test --race` additionally needs a suitable C compiler. The default binary
lands in `companions/cloudflared/.build/`. Local outputs are unsigned.

`notices` rewrites the [license text](../../apps/usque_gui/assets/licenses/cloudflared.txt)
the app shows for the Go modules in all six targets. Run it after changing the
source pin or toolchain. CI rejects a stale copy. `audit` runs the pinned
[govulncheck](https://pkg.go.dev/golang.org/x/vuln/cmd/govulncheck) on a build
for `GOOS` and `GOARCH`, and fails when a known vulnerable function is linked in.
It downloads the scanner and the Go vulnerability database. `check.py` starts a connector
built for the current machine and waits for its ready event. It uses no
credentials or network. To start the same connector inside the Engine's
sandbox, run:

```sh
USQUE_TUNNEL_HOST_IMAGE="$PWD/companions/cloudflared/.build/usque-cloudflared" \
  cargo test --locked -p usque-engine --lib a_real_connector_starts -- --ignored
```

Tests simulate both sides of a private pipe. They exercise the real pinned
supervisor through its first TLS or QUIC flight, remote configuration
validation and local relay behavior. They do not register a tunnel, modify
a VPN, or establish real network compatibility.

## Package contract

Use the platform-signed image for platforms requiring a code signature.
`bundle.py manifest IMAGE` creates a canonical header for that exact image
using the workspace version and the executable's target architecture.
The [release workflow](../../docs/RELEASE.md#artifact-flow) supplies a raw
64-byte Ed25519 signature over the header bytes. The tool cannot produce signatures.

```sh
python companions/cloudflared/bundle.py manifest IMAGE
python companions/cloudflared/bundle.py bundle IMAGE --manifest HEADER --signature SIGNATURE
python companions/cloudflared/bundle.py verify PACKAGE.utb
python companions/cloudflared/bundle.py extract PACKAGE.utb --output IMAGE
```

Manifest creation and assembly accept `--output` and refuse to overwrite
existing files. Verification requires OpenSSL 3 on PATH and checks the
repository public key, canonical header, name, target, source, version, size
and payload digest. The binary layout is a four-byte big-endian header
length, raw signature, exact JSON header and executable. The complete file
is limited to 96 MiB. The Engine independently checks the signature,
identity, target and process handshake at installation.

## Wire contract

Each frame begins with a four-byte big-endian length including the one-byte
type and four-byte big-endian ID. Payloads are at most 65,536 bytes. ID 0 is
reserved for process control. A new process is a new ID space. Flow IDs are
monotonic and never reused.

| Type | Direction | Payload |
| --- | --- | --- |
| 1 INIT | Engine to child | One JSON configuration or `{"version":1,"check":true}` |
| 2 STOP | Engine to child | Empty |
| 3 EVENT | Child to Engine | JSON state and optional protocol or fixed error code |
| 4 OPEN | Child to Engine | JSON kind, target and optional Access assertion |
| 5 OPENED | Engine to child | Empty or numeric local address and port |
| 6 REJECT | Engine to child | Empty |
| 7 DATA | Either | Stream bytes or exactly one datagram |
| 8 CLOSE | Either | Empty |
| 9 FIN | Either | Empty, TCP write half-close |

The one-shot check returns `{"state":"ready"}` and exits without a credential.
Normal INIT carries `version`, `token`, `mode`, `protocol`, `edges`, `hostname`,
`origin` and `public`. The token and all frame bodies must stay out of logs
and diagnostic reports. The Engine supplies an alternating list of numeric
addresses from two edge regions and independently checks each destination.
The companion never performs SRV, TXT or address lookups. Default feature
selection follows the upstream no-TXT path with datagram v2 and static SNI.
Optional `bootstrap` and `datagram_v3` flags select the corresponding upstream
features. Bootstrap can request only `api.cftunnel.com:443` through the Engine
and preserves TLS validation, the response limit and redirect rejection.

Data remains blocked until a permitted remote configuration arrives.
The Engine additionally requires a registered edge. Private mode permits
numeric private IPv4 and IPv6 origins, subject to Engine CIDR, port and
protocol rules. It rejects public ingress. Web mode requires exactly the
locally selected hostname and service followed by a 404 catch-all. Remote
origin settings do not control dialing, TLS, header rewriting or authorization.
Every HTTP request and WebSocket handshake opens its own authorized stream.
The Engine verifies the original Access assertion before opening the origin.
Only an explicit local `public:true` on a web profile permits an anonymous
request. Origin TLS, if selected, terminates in the Engine. A disallowed
remote update cancels the session and fences existing streams.

The IPC datagram adapter intentionally omits native socket interfaces.
QUIC uses single-packet reads and writes without ECN, GSO or path MTU
discovery. Oversized inner UDP payloads may be dropped. Successful tunnel
registration does not establish a usable UDP payload ceiling. HTTP/2 carries
TCP and HTTP only. Validate packet sizes and failover separately on an
isolated network before claiming compatibility.

## Source and attribution

The builder adapts [cloudflared 2026.12.1](https://github.com/cloudflare/cloudflared/tree/95a2e917c062e198555acd6c3f541636cbf0010a)
under the [Apache License 2.0](LICENSE-cloudflared). The Usque integration
changes supervisor injection, edge selection, HTTP/2 and QUIC dialers,
bootstrap transport, configuration size handling and registration checks.
The unmodified project CLI and its command handlers are excluded.
The upstream module lock includes Cloudflare's
[quic-go fork](https://github.com/cloudflare/quic-go/tree/3d60640f24e2a25dc595e0e3e5061c32b72e3ec2).

The executable embeds the [2026-12-03 Mozilla CA bundle](https://curl.se/ca/cacert-2026-12-03.pem)
from [curl](https://curl.se/docs/caextract.html) under the
[Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/).
Retain upstream attribution, dependency license notices and the CA source
reference with any distribution. Refresh the pinned roots and reviewed source
together with compatibility and trust tests. No official Cloudflare
endorsement is implied.
