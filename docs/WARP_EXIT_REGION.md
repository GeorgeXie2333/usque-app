# WARP exit region / WARP 出口地区

## Choose a region

1. Open **Proxy → WARP exit region**, turn it on and pick a country or region.
   The list shows only regions with eligible public VPN Gate servers and
   the number of verified servers in each region. Use **Refresh list** to
   update it. Search by local name, English name or a code such as **JP**.
2. Use **Automatic** or **Choose server**. Review the temporary transport
   settings and apply. Cancel keeps the current configuration and connection.
3. If disconnected, connect when ready. If already connected, applying a changed
   region rebuilds the WARP session. Wait for the exit check before using WARP.
4. To return to your previously saved transport preferences, turn the feature off
   and apply. A long-lived [chain proxy](CHAIN_PROXY.md) can be selected separately.

A Japanese exit, for example, requires a fresh request through WARP to report
`loc=JP` after the temporary server has disconnected. The public IP can change
when the connection is rebuilt. A region code does not identify a city or
guarantee a particular site's location result.

### Choose a temporary server

| Selection | What happens |
| --- | --- |
| Automatic | Usque tries up to five different verified public [VPN Gate](VPN_GATE.md) servers in that region within one 120-second round. Favorites receive no preference. An empty eligible list stops the connection. |
| VPN Gate | Choose one server from the directory or your favorites. Usque contacts it through a temporary MASQUE tunnel. |
| [Proton VPN](PROTON_VPN.md) | Choose a saved Proton account and a specific server, or use **Automatic** within Proton to select from that account's available servers in the target country. Usque connects to Proton through temporary MASQUE only. |
| OpenVPN or WireGuard | Choose an imported profile. Its tunnel must carry UDP to the WARP endpoint. WireGuard's allowed IPs must include that endpoint. |
| SOCKS5 | Choose a proxy that supports UDP ASSOCIATE. Its TCP control channel and UDP relay must both work. Username and password authentication sends the credentials in cleartext on the SOCKS link. |

For a manual selection, Usque retries the same server at most once within the
same 120 seconds. Check the profile or choose a new server if it has been removed
or no longer works. A VPN Gate verification covers the volunteer's own service.
The WARP exit is checked separately.

The top-level **Automatic** option uses VPN Gate only. To use Proton, select
**Choose server → Proton VPN**. The helper keeps its own server choice
without overwriting the long-lived chain. A manual server is never silently
replaced. Exit verification still applies after Proton disconnects.

Custom servers use MASQUE by default. **Connect directly to this server** exposes
your local network's source address to that server. For a LAN device, enter
its literal IP address. For another program's local SOCKS5 server, use
`localhost`, its listening port and the direct option. Give that program an
independent upstream. Usque rejects its own listening ports and adds no
application bypass to fix a loop. A failed MASQUE attempt never switches to direct.

### Scope and recovery

- Each enabled VPN/TUN, SOCKS5 and HTTP entry uses the same verified WARP
  session. The system proxy continues to use the HTTP entry. Existing DIRECT,
  geographic bypass, app exclusions, LAN and REJECT rules keep their effect.
  Only traffic that should use WARP waits for the check. System-wide blocking
  still depends on the platform and Kill Switch settings.
- WARP Free, WARP+ and Zero Trust use the selected account and its own endpoints.
  An organization can restrict the exit or prevent verification. Only the
  target session handles private routes, private DNS and Mesh inbound traffic.
- The runtime uses one MASQUE HTTP/3 CONNECT-IP connection. The confirmation
  shows the temporary changes, including remote resolution if the saved proxy
  DNS mode needs L4. Stored preferences remain available when the mode is off.
  If CONNECT-IP needs the saved proxy for edge DNS, switching off the region
  asks you to confirm returning to that proxy.
- In **Profiles**, edit [a scene](SCENARIOS.md) to save its region and server
  choice. Only a reference to the selected helper is stored. Applying a scene
  keeps the global entry switches. Older scenes have no region requirement.
- On a network change, WARP forwarding pauses while Usque tries to move the
  current H3 session and checks the region again. If that fails, or if the
  session is lost, Usque repeats the whole setup. After the retry budget is
  exhausted, choose **Connect** to try again. **Disconnect** cancels recovery.

## 选择出口地区

1. 进入 **代理 → WARP 出口地区**，打开开关并选择国家或地区。列表仅显示有合格 VPN Gate 公开节点的地区及已验证数量。可用**刷新列表**更新，也可以搜索本地名称、英文名或两位地区码，例如 **JP**。
2. 选择 **自动** 或 **手动指定**，检查临时调整的传输设置并应用。取消会保留原设置和当前连接。
3. 断开时保存不会自动连接。已连接时，应用新的地区要求会重建会话。请等出口核验完成后再使用 WARP。
4. 关闭地区模式并应用即可恢复已保存的传输偏好。需要长期使用其他出口时，可另行启用[链式代理](CHAIN_PROXY.md)。

以日本为例，只有断开辅助节点后，经 WARP 发起的新请求仍返回 `loc=JP`，才会放行 WARP 流量。
重建会话后公网 IP 可能变化。地区码不能指定城市，也不能保证其他网站使用相同的地理位置判断。

### 辅助节点

| 选项 | 使用条件 |
| --- | --- |
| 自动 | 只使用目标地区的 [VPN Gate 公开目录](VPN_GATE.md)中近期验证通过的节点。每轮最多 5 个不同节点，共用 120 秒。收藏不改变排名，没有合格节点时停止。 |
| VPN Gate | 从公开目录或收藏中指定一个节点。通过临时 MASQUE 连接该节点。 |
| [Proton VPN](PROTON_VPN.md) | 选择已保存的 Proton 账号和指定服务器。也可以在 Proton 内选“自动”，从该账号可用的目标地区服务器中选择。Proton 仅通过临时 MASQUE 连接。 |
| OpenVPN 或 WireGuard | 选择已导入的配置。隧道要能承载到 WARP 端点的 UDP 流量。WireGuard 的允许地址范围需要覆盖该端点。 |
| SOCKS5 | 需要支持 UDP ASSOCIATE，TCP 控制连接和 UDP 中继都须可用。SOCKS5 用户名和密码认证会在 SOCKS 链路上明文发送凭据。 |

手动指定时，120 秒内最多对原节点重试一次。节点已删除、配置已变化或无法连接时，请检查并重新选择。
VPN Gate 节点通过验证只说明志愿服务曾经可用，WARP 出口要在换路后单独核验。

地区页面的**自动**模式只使用 VPN Gate。使用 Proton 时，请选 **手动指定 → 辅助节点 → Proton VPN**。
这里的服务器选择单独保存，不会改写长期链式代理的偏好。断开 Proton 后仍要核验 WARP 出口地区。

自定义节点默认通过 MASQUE 连接。选择 **直连此节点** 后，对方能看到本机网络的来源地址。
局域网设备请填写具体 IP。本机其他程序提供的 SOCKS5 请填写 `localhost` 和监听端口，并开启直连。
该程序需有独立可用的上游。Usque 会拒绝指向自身监听端口的连接，也不会为此增加应用绕过规则。
通过 MASQUE 连接失败时不会自动改成直连。

### 生效范围与恢复

- 已启用的 VPN/TUN、SOCKS5、HTTP 共用同一条已核验的 WARP 会话。系统代理继续使用 HTTP 入口。
  原有直连、按地区直连、分应用绕过、局域网访问和拒绝规则继续生效。只有应走 WARP 的流量需要等待核验。
  整机断网保护取决于系统和断网保护设置。
- WARP Free、WARP+ 和 Zero Trust 均沿用当前账号及其端点。组织策略可能限制出口或阻止核验。
  组织私网、私有 DNS 和 Mesh 入站仅交给目标会话。
- 运行时临时使用单条 MASQUE HTTP/3 CONNECT-IP。若已保存的代理端解析仅适用于 L4，确认页会同时提示临时改用隧道内远程解析。
  若原来的 CONNECT-IP 设置依赖链式代理提供解析，关闭地区模式时会询问是否恢复该代理。
- 在 **配置** 中编辑[场景](SCENARIOS.md)可分别保存地区和选点方式。手动节点只保存引用。使用场景不改变全局入口开关，旧场景没有地区要求。
- 换网时暂停 WARP 转发，优先迁移原 H3 会话并复核地区。迁移或复核失败、原会话丢失时，会重新执行完整流程。
  本轮耗尽后停止，需手动重新连接。主动断开会取消恢复。

## Implementation and verification

The shared Rust path starts a private MASQUE session A when needed. A carries
the helper's transport and any required public directory downloads. A selected
custom direct helper skips A. The target H3 session B initially sends QUIC
datagrams through that helper. Once CONNECT-IP is accepted, the same QUIC
connection uses its protected socket directly. The helper and A are closed
before a separate in-tunnel HTTPS request to Cloudflare's `/cdn-cgi/trace`.
This first switch uses UDP rebinding. A later physical network change uses
[H3 path migration](h3-path-infrastructure.md) where available.

The gate checks a successful HTTPS response with one public IP, `warp=on` or
`warp=plus` and a matching `loc`. It uses IPv4 when available and otherwise
IPv6. One valid family admits both available families. Independent diagnostics
may still measure both. A stale network generation or failed check invalidates
admission. No ordinary WARP, H2, different region or unselected helper is used
as a fallback.

Automatic selection filters the latest public pool snapshot by country, membership,
supported configuration and a successful VPN probe for the current revision
within 24 hours. The upstream CSV is a partial snapshot. Usque prefers
servers it still advertises, then fills any remaining slots with verified
servers in the cumulative public pool. Each group is ranked by measured
HTTPS latency. Duplicate IPs are removed before applying the five-server
limit. The picker counts eligible servers before pagination and dial limits.
A directory download error is reported separately from an empty result. The
directory revision and eligibility are rechecked after staging each configuration.
All attempts in a round share one monotonic deadline. Only mandatory teardown
may continue after expiry.

The local transport tests exercise H3, SOCKS5, WireGuard, user-space TCP/UDP
and HTTPS with a test CA. They cover direct and MASQUE-assisted setup, IPv6-only
admission, an exit in the wrong country and a network change during validation.
The tunnel driver must signal that packet delivery is ready before B can start.
These tests do not establish public server availability, long-term IP stability,
DPI behavior or system VPN restoration. Platform lifecycle and leak checks need
the isolated environments in [Reliability testing](RELIABILITY_TESTING.md).
