# WARP exit region / WARP 出口地区

## Get started

1. On **Home**, select the exit location under the connection status, or open
   **Proxy → WARP exit region**. If prompted, set up a [Proton VPN](PROTON_VPN.md)
   account or choose **Download server list** for [VPN Gate](VPN_GATE.md). Connecting
   to ordinary WARP first can help if registration or the download is blocked.
   One ready source is enough. A local Proton server list or a verified public
   VPN Gate server lets you skip setup. An IPv6 preset alone cannot complete it.
2. On Home, pick a country. In the full editor, choose **Country or region (Smart)**
   to request a country or region, or **Choose a server (advanced)** to use a
   specific helper. Open **Server sources** to manage accounts or refresh the list.
3. Apply. Usque explains any temporary adjustments when enabling a region.
   The first time you choose Smart, including through a scene, it also explains
   which helper sources Smart may contact. Using a manual server leaves this
   prompt for later. An upgrade from a version that used a shared acknowledgment
   can show the Smart explanation once more. After confirmation, changing only
   the country skips this prompt. Cancel keeps the current settings and
   connection. If connected, changing the active selection rebuilds WARP.
   Otherwise, choose **Connect** when ready.
4. To restore saved transport settings, choose **Default (no region)**. You can
   then enable a long-lived [chain proxy](CHAIN_PROXY.md).

### Home

The exit location under the connection status is also the quickest way to
change the exit. It reads:

| State | Home shows |
| --- | --- |
| Disconnected | **Next connection** and the requested country, the selected server, the chain proxy, or **Default exit**. |
| Smart round in progress | **Finding an exit in** the country, the server number out of the round's limit and the time left. |
| Connected through Smart | **Verified** appears only when the current connection reports a verified match for the requested country. A second line notes any GeoIP disagreement. A GeoIP lookup alone does not verify the exit. |
| Connected through a chosen server or chain | The detected exit, marked **Manual** or **Chain**. |

Select it, or press Ctrl+L (⌘L on macOS) on desktop, to open the picker: a sheet
on phones and a dialog elsewhere. It lists **Default (no region)**, up to five
**Recent** countries whose exit was verified, and every country with eligible
servers, most servers first, with a search field for long lists. Choosing a
country saves it at once. While disconnected it applies to the next connection;
while connected it rebuilds the session. The picker states the cost first: WARP
traffic pauses for up to 2 minutes and the connection stops if the region cannot
be verified. Changes are unavailable while a connection is starting or
reconnecting. To choose a specific server or manage sources, select
**More options**.

Choosing a country while the chain proxy is on asks before turning the chain off;
its settings are kept. The chain proxy switch on desktop Home does the same for an
active region. When a region cannot be reached or verified, the Home error offers
**Choose another region** and **Use default exit and reconnect** next to
**Start diagnostics**. Usque never falls back to another country on its own.
The recent list stays on the device, is cleared with app data and is not exported.

### Smart

Search by local name, English name or two-letter code. Regions are sorted by
their combined number of eligible servers, including servers beyond the first
page or connection budget. Each source counts its own distinct servers.

| Source | What counts |
| --- | --- |
| Built-in IPv6 | One per supported region when the physical network has IPv6 and the WARP account has a matching preset. Available for the US, Germany, Finland, the Netherlands, the UK and Malaysia. |
| Proton VPN | Each logical server once across all ready accounts. Usque checks the selected account's permissions again when connecting. |
| VPN Gate | Each public IP once for supported configurations verified within 24 hours and still in the public pool. A server can qualify even if it is absent from the latest upstream list. |

The first VPN Gate download is manual. Once a list exists, opening the editor
refreshes it if it is over an hour old. During setup of a connection, a missing
eligible server in the target region can also trigger a refresh via WARP.

Usque starts available sources together. Multiple services, including volunteer
servers, may be contacted even when another source wins. Home and the editor show
the round's progress and, after admission, the kind of source that won, such as
**Connected through Proton VPN**. Only source kinds and country codes leave the
connection: never a server address, name, identifier or account. Each source tries one
candidate at a time. The round allows up to five candidates in 120 seconds,
with up to 40 seconds per attempt. Ties and simultaneous requests for remaining
slots favor IPv6, then Proton VPN, then VPN Gate. Each IPv6 preset is used only
for a temporary WARP session. The configured long-term endpoint stays unchanged.

For example, selecting Japan requires a fresh HTTPS response through the
migrated WARP session with WARP active, a public IP and `loc=JP`. The check
uses IPv4 if available, otherwise IPv6. Usque closes each helper before checking
its target, cancels the other attempts on the first match and waits for cleanup
before forwarding WARP traffic. If no candidate passes, the connection stops.
The public IP can change on reconnection. Websites may locate that IP differently:
Home shows the verified country and notes when a GeoIP database disagrees.

### Choose server

Pick a helper without choosing a country. Usque measures the helper's location
through its own connection. If the lookup fails, **Region unknown** is shown
and migration continues. After disconnecting the helper, Usque still requires
a working WARP session with a public address. **Home** shows the detected WARP
exit country and flag, just as it does for direct WARP and Smart. The helper's
location can differ. To check it, open **Proxy → WARP exit region** and look
for **Server region at setup**.

| Selection | What happens |
| --- | --- |
| VPN Gate | Choose one server from the directory or favorites. Usque reaches it through temporary MASQUE. |
| Proton VPN | Choose one account and a server, or select **Automatic** across all countries available to that account. The temporary MASQUE connection keeps the long-lived chain's server preference intact. |
| OpenVPN or WireGuard | Use an imported profile that can carry UDP to the WARP endpoint. WireGuard's allowed IPs must include that endpoint. |
| SOCKS5 | Requires UDP ASSOCIATE and a working TCP control channel. If the proxy rejects TCP CONNECT for the lookup, its region can remain unknown. Username and password authentication sends credentials in cleartext on the SOCKS link. |

Within 120 seconds Usque retries only the selected helper, at most once.
If it has been removed or changed, check the profile and choose it again.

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
- In **Profiles**, edit [a scene](SCENARIOS.md) to save the Smart country
  or manual helper reference and applicable direct option. Observations and
  the Smart winner are ephemeral. Applying a scene keeps the global entry switches.
- On a network change, forwarding pauses. If Wi-Fi disconnects before mobile
  data is ready, Usque waits for a usable network without consuming helper
  attempts. It then tries to move the current H3 session and checks WARP
  again. Smart rechecks the region. Manual keeps the original helper observation
  and updates the WARP exit country. A check without a country clears the old
  exit observation. A failed migration or check, or loss of the session, starts
  a new round. Manual then measures the same helper again. **Disconnect** cancels
  recovery. After exhaustion choose **Connect** to retry.

## 开始使用

1. 在**首页**点连接状态下方的出口位置，或进入 **代理 → WARP 出口地区**。如果看到引导，可以先连接普通 WARP，方便注册或下载。
   设置 [Proton VPN](PROTON_VPN.md) 账号，或在 [VPN Gate](VPN_GATE.md) 下选择**下载服务器列表**。
   已有无需重新登录且有可选服务器的 Proton 账号，或本地已有合格的 VPN Gate 公开节点，就可以直接进入。仅有内置 IPv6 端点时仍需完成引导。
2. 在首页直接选择国家。在完整设置页中，需要指定国家或地区时选择**指定国家或地区（Smart）**，需要固定辅助节点时选择**手动指定辅助节点（高级）**。
   可随时在**辅助节点来源**管理账号或刷新列表。
3. 应用更改。开启地区时，Usque 会说明临时调整的设置。第一次选择 Smart 时（包括通过场景启用），
   还会说明 Smart 可能联系的辅助节点来源。先用手动节点不会跳过这条提示。从共用确认记录的旧版本
   升级后，可能会再次看到这条说明。确认后只换国家不再询问。
   取消会保留原设置和连接。已连接时，更改生效中的选项会重建会话。未连接时，按需点击**连接**。
4. 选择**默认（不指定地区）**即可恢复已保存的传输偏好。需要长期使用其他出口时，可另行启用[链式代理](CHAIN_PROXY.md)。

### 首页

连接状态下方的出口位置同时是切换出口的最快入口：

| 状态 | 首页显示 |
| --- | --- |
| 未连接 | **下次连接**及目标国家、指定的辅助节点、链式代理，或**默认出口**。 |
| Smart 正在选点 | **正在寻找**某国家**出口**、第几个节点（共几个）以及剩余时间。 |
| 已通过 Smart 连接 | 只有当前连接的核验结果与目标国家一致时，才会显示**已核验**。若 IP 库的结果与核验结果不同，会在第二行说明。仅凭 IP 库定位无法核验出口。 |
| 已通过指定辅助节点或链式代理连接 | 实测出口，并标记**手动**或**链式**。 |

点这一行，或在桌面端按 Ctrl+L（macOS 为 ⌘L），即可打开选择面板：手机上为底部面板，其他设备为对话框。
面板列出**默认（不指定地区）**、最多 5 个曾核验通过的**最近使用**国家，以及所有有合格节点的国家（按节点数排序，列表较长时可搜索）。
选择国家后立即保存：未连接时用于下次连接，已连接时重建会话。面板会先说明代价：WARP 流量最多暂停约 2 分钟，无法核验地区时会断开连接。
连接建立或重连期间不能更改。需要指定辅助节点或管理来源时，选择**更多选项**。

链式代理开启时选择国家，会先确认再关闭链式代理，其设置保留。桌面首页的链式代理开关在地区开启时同样会先确认。
地区无法连接或核验失败时，首页错误提示在**开始诊断**旁提供**换个地区**和**改用默认出口并重连**。Usque 不会自行改用其他国家。
最近使用记录只保存在本机，清除应用数据时一并清除，也不会导出。

### Smart

可以搜索本地名称、英文名或两位地区码。列表合并所有可用来源，按各来源独立去重后的节点总数从高到低排列。计数覆盖全部合格节点，不受分页和每轮尝试次数影响。

| 来源 | 计数方式 |
| --- | --- |
| 内置 IPv6 | 本地物理网络有 IPv6 且账号支持时，美国、德国、芬兰、荷兰、英国和马来西亚各计 1 个。 |
| Proton VPN | 合并所有就绪账号，按逻辑服务器 ID 去重。建连时重新检查所用账号的权限。 |
| VPN Gate | 仍在公开池中、配置受支持且过去 24 小时内验证通过的节点，按公网 IP 去重。最新一批上游列表缺少某个节点，不影响其在公开池中的有效验证。 |

VPN Gate 列表首次由用户手动下载。已有目录后，打开地区页时若缓存超过 1 小时就会自动刷新。连接时若目标地区没有合格节点，也会尝试通过 WARP 刷新已有目录。

Smart 同时启动所有可用来源。即使最后由其他来源胜出，也可能已联系 Proton VPN 和 VPN Gate 志愿者节点。
首页和设置页会显示本轮进度，建连后显示胜出来源的类型，例如**经 Proton VPN 建立**。对外只提供来源类型和国家代码，不包含节点地址、名称、标识或账号。
每个来源同时最多尝试一个节点。整轮最多 5 个候选、120 秒，每次最多 40 秒。
同一时刻通过或争用剩余名额时，按内置 IPv6、Proton VPN、VPN Gate 的顺序处理。
内置 IPv6 仅供 Smart 建立临时 WARP 会话，原有长期端点设置保持不变。

以日本为例，断开辅助线路后，经迁移后的目标会话发起新的 HTTPS 请求。必须确认 WARP 已启用、返回有效公网地址且地区码为 `JP`。
优先使用 IPv4 核验，不可用时使用 IPv6，只核验一次。首条符合条件的会话胜出，等其余尝试取消并清理完成后再放行。
全部失败时停止连接。重连后公网 IP 可能变化，不同网站对地区的判断也可能不同：首页显示核验的国家，并在 IP 库定位不一致时提示。

### 手动指定

直接选择辅助节点，无需选择国家。Usque 通过辅助链查询该节点的实际出口地区。查询失败时显示**地区未知**，继续迁移。
断开辅助链后仍须确认 WARP 已启用且公网地址有效。**首页**与 WARP 直连和 Smart 模式一样，显示实测的 WARP 出口国家和国旗。
辅助节点的地区可能与最终出口不同，可在**代理 → WARP 出口地区**页面查看**辅助节点地区（建连时）**。

| 来源 | 使用条件 |
| --- | --- |
| VPN Gate | 从公开目录或收藏中指定一个节点。通过临时 MASQUE 连接该节点。 |
| Proton VPN | 选择一个账号并指定服务器，或选“自动”在该账号可用的所有国家中选服。仅通过临时 MASQUE 连接，保留长期链式代理的选服偏好。 |
| OpenVPN 或 WireGuard | 选择已导入的配置。隧道要能承载到 WARP 端点的 UDP 流量。WireGuard 的允许地址范围需要覆盖该端点。 |
| SOCKS5 | 要求支持 UDP ASSOCIATE，且 TCP 控制连接可用。如果代理拒绝地区查询所需的 TCP CONNECT，可能显示地区未知。SOCKS5 用户名和密码认证会在 SOCKS 链路上明文发送凭据。 |

120 秒内最多对原选择重试一次。节点已删除、配置已变化或无法连接时，请检查并重新选择。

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
- 在**配置**中编辑[场景](SCENARIOS.md)，可保存 Smart 的目标地区，或手动辅助节点引用和适用的直连选项。
  场景不保存实测地区或 Smart 自动选中的节点，应用场景保留全局入口开关。
- 换网时暂停 WARP 转发。如果 Wi-Fi 已断开而蜂窝网络尚未就绪，Usque 会等待网络恢复，期间不消耗辅助节点尝试次数。
  网络就绪后优先迁移原 H3 会话并复核 WARP 连通性。Smart 同时复核目标地区。手动模式保留建连时的辅助节点位置，
  并更新 WARP 出口国家。新探测未返回国家时，清除旧的出口观测值。
  迁移或复核失败、原会话丢失时重新执行完整流程，手动模式重新测量同一辅助节点。主动断开会取消恢复。本轮耗尽后需手动重新连接。
