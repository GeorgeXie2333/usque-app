# Desktop Cloudflare Tunnel hosting

**Experimental.** Host sharing is off by default. The desktop editor can save
a host without starting it. Starting and automatic provisioning require a
signed connector matching the installed Usque version, OS and CPU. It is a
separate download of about 25 MB, published with each release after v0.4.0.
Download it again after updating Usque. Development builds between releases
have no matching package, so their download fails. An unsigned development
binary or a stock cloudflared executable cannot be imported.

桌面端在 **设置 → Cloudflare Tunnel** 管理共享，目前属于实验性功能。可先保存
配置，保存不会启动。要启动或自动创建云端资源，需先下载与应用版本、系统和架构
匹配的签名连接器，大小约 25 MB。v0.4.0 之后发布的每个版本都会提供，更新 Usque
后需重新下载。两次发布之间的开发版没有对应的连接器，下载会失败。本地编译的
未签名文件无法导入。关闭窗口并保留
托盘会维持共享，退出应用会停止共享。停止共享会保留云端配置。删除云端资源
是单独的操作。通过 Cloudflare 转发流量，设备之间没有直接建立点对点连接。

## Choose the host and access boundary

Open **Settings → Cloudflare Tunnel → New host**. Host records are
independent of your WARP profile and your Zero Trust organization. Cloudflare
relays each connection. A host can serve a private network and separate
websites at the same time using different tunnels. The limit is four running
connectors and 32 saved hosts.

| Choice | What to enter | Who could reach it |
| --- | --- | --- |
| Private network | Directly attached RFC 1918 or IPv6 ULA addresses and explicit TCP or UDP ports | Devices routed through your Cloudflare organization, subject to Gateway policies |
| Website with Cloudflare Access | Exact public hostname, IP and port, team slug and individual allowed emails. Supply the Access application AUD for an existing tunnel | Authenticated users whose signed application token matches the configured team, audience and email list |
| Public website | Exact hostname and IP and port | Anyone on the Internet, without a Cloudflare Access login |

For HTTP origins type an address such as `127.0.0.1:8080` or
`[::1]:8080`. For HTTPS the origin certificate must chain to a trusted
public root and cover the **website hostname**. WebSocket upgrades use the
same authorization. Do not publish unauthenticated administration endpoints,
open proxies or credential services. Stop sharing immediately if the origin
or its audience changes. An existing connection may outlive a cloud-side
policy change. Restarting requires a fresh review.

Enter one private rule per line. An address without a prefix selects a single
host. Include the protocol and one port or an inclusive range. For example,

```text
192.168.20.10 TCP 443
192.168.20.0/24 UDP 5000-5005
192.168.20.53 UDP 53
192.168.20.53 TCP 53
```

The DNS rules must name one host and both protocols. UDP requires QUIC.
Only on-link destinations can be dialed. Keep advertised prefixes as narrow
as possible because a Cloudflare CIDR route selects the whole prefix even
when this host only forwards selected ports. Web and private traffic cannot
share a tunnel. ICMP, wildcard hostnames, arbitrary DNS names as origins,
public upstream IP addresses and general-purpose proxy services are outside
the supported configuration.

On the **receiving client**, follow the [private routing and DNS
guide](ZERO_TRUST_EXPERIMENTAL.md). For the example above, add the private
route and a suitable rule such as `home.arpa 192.168.20.53` on that Zero
Trust account. Configure routing and Gateway access in Cloudflare as needed.
Do not enable mesh inbound solely to use a private Tunnel. Usque does not
rewrite organization-wide split tunnels, resolver or Gateway policies.

## Choose a connection path

* **Physical network** authorizes an explicit physical path to the global
  [Cloudflare edge destinations](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/)
  on port 7844. With VPN protection the Agent mediates the individual
  sockets. The connector receives no general process exemption.
* **Through WARP only** requires an eligible active internal CONNECT-IP
  network. Edge TCP and UDP use that session. No physical fallback is
  attempted. Locally approved LAN and loopback destinations still need a
  local connection.

Control requests use the Engine's WARP network while connected. Disconnected
physical activity requires the existing platform recovery checks to pass.
A change of network, connection ownership or session can retire the host.
Check the new network and start again. Real same-machine coexistence,
path MTU, cross-platform sandbox behavior and LAN routing require isolated
verification. The generic QUIC packet transport does not guarantee that
large UDP replies fit, particularly inside another tunnel.

## Provide credentials and start

1. Use **Download signed connector** or **Import signed connector** with
   the absolute local path of the corresponding `.utb` package. Verification
   covers the signed header, source pin, size, binary digest, OS, CPU, protocol
   and app version. Windows also checks the Engine signer. macOS checks the
   macOS release certificate. A failed verification or offline process
   handshake leaves the previous package in place.
2. For an existing remotely managed tunnel, paste its [Tunnel
   Token](https://developers.cloudflare.com/tunnel/reference/tunnel-tokens/).
   Use a dedicated tunnel with private routing and an empty ingress or a
   single 404 rule for LAN. For a website configure one exact matching
   hostname and service URL followed by `http_status:404`. Set up DNS,
   routes, policies and Access in Cloudflare yourself. Token mode cannot
   inspect the complete account configuration or delete those resources.
3. Alternatively select **Create dedicated Cloudflare resources**. Supply
   the account ID and, for a website, the active zone ID. Save, install
   the companion and review the creation request. The temporary Cloudflare
   API token must authorize the requested operations. Scope it to the one
   account and zone. Allow dedicated tunnel configuration and token retrieval,
   network route reads, and private route creation for LAN. Websites also
   need zone reads, DNS management and Access application conflict checks.
   Access mode needs organization reads and application/policy management.
   Existing resources are never adopted. Managed startup requires another
   temporary token to recheck the cloud configuration. A global API key
   or a WARP enrollment credential is unsuitable.
4. Choose **Start sharing**. Check the audience, addresses, ports, outbound
   path, tunnel UUID and component digest. Acknowledge the review. A review
   expires after two minutes, including the time spent checking cloud resources
   and loading credentials before startup. Changing the host or network requires a new
   review. The connector never starts on application launch.
5. **Connector online** confirms registration and an accepted configuration.
   **Local service reached** means the host successfully opened an origin
   connection. External reachability remains unverified. Check from a second
   authorized device. For an Access website test signed-out and unauthorized
   requests first, then a permitted user. Confirm that denied requests never
   reached the origin. Test other ports as negative controls.

## Stop, recover and delete

Use **Stop sharing** on a host or **Stop all sharing** in Settings or the
desktop tray. Hiding the window leaves the process running when close-to-tray
is enabled. Quitting ends local forwarding. Cloud resources survive local
shutdown. Other connectors on a reused tunnel may keep serving it.

For managed hosts, first stop, then select **Delete cloud resources** and
review the account and targets. The Engine records pending writes and
resource identifiers before continuing. Recovery rechecks ownership and
configuration. DNS and routing are removed before Access protection.
If ownership is ambiguous, keep the record and reconcile it in Cloudflare
before trying cleanup again. Never repeat creation after a lost response
without checking its journal. Local deletion is blocked while the journal
exists. Deleting a local host removes its saved tunnel credential. Rotate
an exposed token through Cloudflare.

Host metadata under `tunnel-hosts` can include local IPs, account IDs,
hostnames and email addresses. Treat it as private. Tunnel credentials use
dedicated system vault records. API tokens are not persisted. Neither
credential is passed to a command line or process environment. The connector
uses inherited pipes and its stderr is discarded. On Windows the first start
registers an empty AppContainer named `Usque.TunnelHost.v1` for your user.
Uninstalling with user-data removal deletes it. No public diagnostics
should include raw IPC, the host directory, request data or credentials.

## Developer verification

See the [restricted companion](../companions/cloudflared/README.md) for
the source pin, build tools, test modes, package and wire format. CI runs the
[connector workflow](../.github/workflows/tunnel-host.yml), which checks the six
desktop targets without signing or uploading artifacts. Native Linux, macOS and
x64 Windows jobs also start an unsigned connector inside the Engine's sandbox.
The [release workflow](RELEASE.md#artifact-flow) signs and publishes all six
packages. Use the [contribution checks](../CONTRIBUTING.md) before merging.

Run live tests only on isolated systems. Cover both egress modes, loss
of WARP, Kill Switch retention, network changes, unapproved LAN targets,
denied Access identities, UDP sizes around 1178, 1198, 1200, 1232 and
1280 bytes at different path MTUs, credential rotation, child crashes,
restart, upgrade, uninstall and restoration. Record unavailable tests as
`not_run`. The [reliability requirements](RELIABILITY_TESTING.md) apply to
any evidence. Never include live cloud credentials or captures in public
artifacts.
