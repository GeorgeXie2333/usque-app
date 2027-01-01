# WARP exit region / WARP 出口地区

## How it works

A WARP exit region keeps the connection on Cloudflare WARP and changes only the
country it exits in. It is not a chain proxy:

1. A temporary server (built-in IPv6, Proton VPN, VPN Gate or Firefox IP
   Protection) opens the WARP connection, so Cloudflare assigns an exit in that
   country. Proton VPN and VPN Gate servers are reached through a private WARP
   (MASQUE) connection unless **Connect directly to this server** is on.
   Firefox IP Protection reaches Mozilla's Fastly `CONNECT-UDP` relay directly
   over the physical network (protected sockets and physical-network DNS during
   VPN startup), so Fastly can see your IP and the WARP endpoint during setup
   but never carries your application traffic.
2. The same WARP connection then moves back to your network and talks to
   Cloudflare's official endpoint directly.
3. By default, the temporary server is disconnected and WARP starts carrying traffic. Usque
   then checks the exit country, and reconnects through another server if it is
   not the one you chose.

| | WARP exit region | [Chain proxy](CHAIN_PROXY.md) |
| --- | --- | --- |
| Traffic path | Application → WARP → Internet | Application → WARP → chain exit → Internet |
| Speed and latency | No relay after setup | Every packet also crosses the third-party server |
| Who handles your traffic | Cloudflare, as with ordinary WARP | Cloudflare and the third-party server |
| Exit IP | Cloudflare WARP, in the chosen country | The third-party server |

The countries on the **WARP** side of the Home picker start with a short summary
that expands to the steps and this comparison under **How it works**. The editor shows the same explanation,
expanded until a region is saved. The first confirmation of a country exit,
including through a scene, always shows all of it. Server counts and source
names in the country lists describe the temporary servers available for setup,
not where traffic goes.

## Get started

1. On **Home**, select the exit location under the connection status, or open
   **Proxy → WARP exit region**. If prompted, set up a [Proton VPN](PROTON_VPN.md)
   account, sign in to **Firefox IP Protection**, or choose **Download server list**
   for [VPN Gate](VPN_GATE.md). Connecting to ordinary WARP first can help if
   registration or the download is blocked. One ready source is enough. A local
   Proton server list, a signed-in Firefox IP Protection source, or a verified
   public VPN Gate server lets you skip setup. An IPv6 preset alone cannot
   complete it.
2. On Home, pick a country. In the full editor, the **Exit** control offers
   **Default**, **Country** to request a country or region, and **Server** to
   use a specific helper. Open **Server sources** to manage accounts or refresh
   the list.
3. Apply. Usque explains any temporary adjustments when enabling a region.
   The first time you choose a country, including through a scene, the
   confirmation also explains how the exit works and which helper sources may
   be contacted. Using a manual server leaves this prompt for later. An upgrade
   from a version that used a shared acknowledgment can show it once more.
   After confirmation, changing only the country skips this prompt. Cancel
   keeps the current settings and connection. If connected, changing the
   active selection rebuilds WARP. Otherwise, choose **Connect** when ready.
4. To restore saved transport settings, choose **Default**. You can
   then enable a long-lived [chain proxy](CHAIN_PROXY.md).

### Home

The exit location under the connection status is also the quickest way to
change the exit. It reads:

| State | Home shows |
| --- | --- |
| Disconnected | The exit you have chosen: the requested country, the selected server, the chain exit with its source, or **Default exit**. |
| Connecting or reconnecting to a country | **Finding an exit in** the country, the server number out of the round's limit and the time left. After a change while connected, it names the newly chosen country, not the session being replaced. |
| Connected to a country | **Verifying exit** and the requested country until the check succeeds, then the verified country marked **WARP**. An inconclusive check shows **Exit location not confirmed**. If the exit is elsewhere, Usque reconnects through another server. |
| Connected through the default exit | The detected exit, marked **WARP**. |
| Connected through a chosen server | The detected exit, marked **Manual**, above **Direct to Cloudflare WARP**. |
| Chain proxy | The exit's country or configuration name, marked with its source, such as **VPN Gate**. Proton VPN shows the flag and city of its server, or **Automatic** until one is chosen. Connected, the measured exit IP follows, or **Exit location not confirmed** if it could not be measured. |

Select it, or press Ctrl+L (⌘L on macOS) on desktop, to open the picker: a sheet
on phones and a dialog elsewhere. It has two sides, **WARP** and **Chain proxy**,
opens on the one in use, and starts with a note on what a choice does now. While
disconnected, the choice is saved at once and used when you connect. While
connected, choosing reconnects right away: for a country, WARP traffic pauses
for up to 2 minutes while an exit is found, and the connection stops if no
server leads to that country. Changes are unavailable while a connection is
starting or reconnecting, and the picker then says so.

- **WARP** starts with **Default** on a card of its own: WARP assigns the exit
  from your network location, without temporary servers. **Choose a country or
  region** below it has the summary from [How it works](#how-it-works), a search
  field for long lists, up to five **Recent** countries whose exit was verified,
  and every country with eligible servers, most servers first. To choose a
  specific server or manage sources, select **More options**.
- **Chain proxy** lists saved configurations and the [VPN Gate](VPN_GATE.md)
  countries. **Manage chain proxy** opens the full editor.

Exactly one exit is in effect. Choosing one switches the others off and keeps
their settings, including a configuration's own endpoint or Proton VPN server;
**Default** never turns a retained chain proxy back on. If the
saved proxy DNS mode works only with a chain proxy, choosing **Default** changes it to
DNS through WARP, which the confirmation states. When an exit cannot be reached
or none leads to the chosen country, the Home error offers **Choose another exit** next to **Start
diagnostics**, and for a region also **Use default exit and reconnect**. Usque never falls back to another country on its own.
The recent list stays on the device, is cleared with app data and is not exported.

### Country

Choosing a country uses Smart selection. Search by local name, English name or two-letter code. Regions are sorted by
their combined number of eligible servers, including servers beyond the first
page or connection budget. Each source counts its own distinct servers.

| Source | What counts |
| --- | --- |
| Built-in IPv6 | One per supported region when the physical network has IPv6 and the WARP account has a matching preset. Available for the US, Germany, Finland, the Netherlands, the UK and Malaysia. |
| Proton VPN | Each logical server once across all ready accounts. Usque checks the selected account's permissions again when connecting. |
| VPN Gate | Each public IP once for supported configurations verified within 24 hours and still in the public pool. A server can qualify even if it is absent from the latest upstream list. |
| Firefox IP Protection | Each eligible Mozilla/Fastly relay node once per country after signing in. Available for Smart country selection on desktop and Android. |

Firefox IP Protection contributes eligible servers after a single opt-in at sign-in via the native in-app WebView WebChannel sign-in (WebView2 on Windows, system `WKWebView` on macOS, system WebKitGTK on Linux, and system Android WebView on Android). The OAuth refresh token is stored encrypted locally per WARP account, automatically refreshes expired access tokens, activates free IP Protection entitlement on Guardian when needed, and stays active across restarts until you remove the source or clear app data. Each node attempt issues at most one short-lived Guardian ProxyPass for a permitted Fastly UDP port (`80`, `443`, `3478`, `8080`, `8443`, `49152–65534`), resolves and dials Guardian and Fastly over protected physical-network sockets/DNS during VPN startup, and prevents staggered sibling WARP endpoints from spending a second pass or aborting an in-flight relay handshake. When a transient relay or migration failure happens on an automatic endpoint, Smart retries the Firefox node up to two more times within the round budget while rotating away from the failed IPv6 family or IPv4 WARP endpoint.

The first VPN Gate download is manual. Once a list exists, opening the editor
refreshes it if it is over an hour old. During setup of a connection, a missing
eligible server in the target region can also trigger a refresh via WARP.

Smart starts available sources together. Multiple services, including volunteer
servers, may be contacted even when another source wins. Home and the editor show
the round's progress and, once connected, the kind of source that won, such as
**Connected through Proton VPN**. Only source kinds and country codes leave the
connection: never a server address, name, identifier or account. In a new Smart
round with multiple eligible VPN Gate servers, up to two can prepare configurations,
open OpenVPN and migrate a WARP session at the same time. The counter shows how
many candidates have started. It does not identify the eventual winner.
Recovery rounds that may refresh the list and all other sources try one candidate
per source at a time. The round allows up to five candidates in 120 seconds,
with up to 40 seconds per attempt. IPv6, Proton VPN, VPN Gate and then Firefox IP
Protection get their first slots before a second VPN Gate candidate. Each IPv6 preset is used only
for a temporary WARP session. The configured long-term endpoint stays unchanged.

In **Proxy → WARP exit region → Country**, turn on **Verify the country before allowing WARP traffic**
to require a positive WARP trace for each usable IP family before the carrier
is admitted. Verification uses a private stack over the migrated session.
An unknown or different country rejects that candidate. A physical network
change starts a fresh admission instead of reusing an unchecked path.
The setting stays with the country selection when switching countries from Home.
Direct rules are unaffected. A separate tunnel DNS check retries after one
and three seconds and reports a DNS failure without changing the country.
On Android 11 and later, a second check asks Android to resolve the same
name on Usque’s own VPN after verification. It skips private DNS, custom
domain routing, and networks whose VPN owner or split DNS cannot be confirmed.
An Android-specific failure is labeled **Android**. Neither check switches
to the physical resolver.

With only VPN Gate available, Android can precheck a downloaded TCP endpoint
over the current WARP session. Cancel a single-server warning to keep the
old connection, or continue to attempt the switch. See [VPN Gate](VPN_GATE.md#temporary-use-for-regional-warp)
for timing and selection. In the phone picker, an exact two-letter code sorts
first. Press Enter to choose it with the keyboard open.

By default, the first session that completes its migration wins. Completed means that
Cloudflare has acknowledged a full-sized packet sent directly from your network.
Usque stops that helper, cancels the other attempts, waits for their cleanup and
then forwards WARP traffic at once.

In this default mode the country is checked over the running session. Selecting Japan, for example,
expects `loc=JP` with WARP active from Cloudflare's trace endpoint at `1.1.1.1`,
or at `2606:4700:4700::1111` when WARP has no IPv4. A failed lookup is repeated
twice within a few seconds. Then:

- **The country matches.** It is added to **Recent**.
- **It is another country.** Traffic pauses, as in any reconnect, and a new round
  starts without that server. Until the answer arrives, usually within a second
  or two, traffic can leave through the WARP exit of another country. It never
  leaves outside WARP.
- **No answer, or no country in it.** The session keeps running.

Servers that led to another country count towards the five candidates. After
an established Smart connection loses its carrier, exhaustion ends that round.
Usque keeps trying the selected country. The public IP can change on
reconnection. Home shows the country Cloudflare reports.

### Server

Pick a helper without choosing a country. Usque measures the helper's location
through its own connection. If the lookup fails, **Region unknown** is shown
and migration continues. The session carries traffic as soon as its migration
completes, whatever country it exits in. **Home** shows the detected WARP
exit country and flag, just as it does for direct WARP and a country exit. The helper's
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

### Restricted networks and optimization

Expand **Restricted network & optimization** in **Proxy → WARP exit region** to
adjust how the regional session behaves on networks that throttle, inspect, or
block UDP:

- **Connection carrier**:
  - **Direct UDP** (default): The temporary setup underlay uses `Auto`
    (HTTP/3 with automatic HTTP/2 TCP/443 fallback), and the admitted WARP
    session migrates onto direct OS UDP after setup.
  - **Auto HTTP/2 fallback**: Prefers direct UDP. If the setup underlay already
    had to fall back to HTTP/2, or if direct-UDP migration fails, Usque
    automatically switches to the 5-tuple-pinned HTTP/2-carried WARP path.
  - **HTTP/2 relay**: Never binds or sends direct OS UDP. Usque establishes an
    HTTP/2 CONNECT-IP underlay (MTU 1420), probes an internal `H2 → H3` UDP
    socket to pin the exact Cloudflare edge `(colo_id, metal_number)` and keep
    its 5-tuple open, completes the target QUIC handshake through the temporary
    helper using that encoded `CfConnectionId`, shuts down the helper, and
    returns the regional WARP session over that exact pinned socket (1350 B
    outer UDP / 1280 B inner MTU). Built-in IPv6 presets are skipped in this
    mode. The regional H3 tunnel owns the HTTP/2 underlay and fails closed
    immediately if the underlay disconnects or reconnects. Home and the editor
    show **Cloudflare WARP via HTTP/2** while this path is active.
- **Near-edge routing acceleration** (enabled by default for direct UDP):
  Passively reads the nearest Cloudflare `colo_id` from the setup underlay's
  HTTP/3 SCID or HTTP/2 `cf-warp-metal` header and encodes a custom client
  initial DCID (`metal_number = 0`) so direct UDP returns through your nearest
  Cloudflare edge while preserving the chosen exit country. If rejected or
  unsupported, Usque automatically retries with a standard random DCID.
- **Pre-migration warm-up** (direct UDP only, off by default):
  - **Pre-migration GREASE probes** (`0–16`): Sends 1200-byte RFC 9000 Long
    Header packets with GREASE version `0x1a2a3a4a` on the bound direct UDP
    4-tuple right before migration and drains Version Negotiation replies.
  - **Pre-migration cover packet file** (`.hex` / `.bin`): Imports a bounded
    packet replay sequence through the native file picker without storing host
    paths in profiles. Files are validated (≤ 64 KiB, ≤ 64 packets, ≤ 1500 B per
    packet, `repeat` 1–10, `quic_probes` 0–16, single delay ≤ 2 s, total replay
    ≤ 5 s, UTF-8 or UTF-16LE `.hex`, or single-packet `.bin`), stored as opaque
    UUID entries under the app data directory (`region-cover/`), never logged,
    and removed when deleting the entry or clearing all app data.

### Scope and recovery

- Each enabled VPN/TUN, SOCKS5 and HTTP entry uses the same WARP
  session. The system proxy continues to use the HTTP entry. Existing DIRECT,
  geographic bypass, app exclusions, LAN and REJECT rules keep their effect.
  Only traffic that should use WARP waits for a new session. System-wide blocking
  still depends on the platform and Kill Switch settings.
- WARP Free, WARP+ and Zero Trust use the selected account and its own endpoints.
  An organization can restrict the exit or prevent the country check. Only the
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
  attempts. It then moves the current H3 session, resumes traffic and looks up
  the exit again. Smart starts a new round if it is now in another country.
  Manual keeps the original helper observation and updates the WARP exit country.
  A lookup without a country clears the old exit observation. A failed migration,
  or loss of the session, starts a new round. Manual then measures the same helper
  again. **Disconnect** cancels recovery. First startup and a manual helper
  stop when their attempts are exhausted.
- After Smart has carried traffic, temporary failures start another bounded
  round. Delays grow from 5 to 60 seconds. No available servers means a
  60-second wait. Recently failed helpers have lower priority for 90 seconds.
  Recovery can refresh an existing VPN Gate list and conditionally recheck a
  Proton directory over temporary WARP, at most once per source per minute
  for these extra refreshes. The first VPN Gate download still needs your
  action. DIRECT and its DNS continue on a usable physical network. WARP-only
  DNS fails locally during the outage. No other country is selected automatically.

## 工作原理

WARP 出口地区仍然连接 Cloudflare WARP，只改变出口所在的国家，并不是链式代理：

1. 先借助辅助节点（内置 IPv6、Proton VPN、VPN Gate 或 Firefox IP Protection）建立 WARP 连接，使 Cloudflare 分配该国家的出口。
   除非开启**直连此节点**，Proton VPN 和 VPN Gate 节点都经一条私有 WARP（MASQUE）连接访问。
   Firefox IP Protection 通过受保护的物理网络套接字和物理网络 DNS 直连 Mozilla 的 Fastly `CONNECT-UDP` 中继，因此 Fastly 在建连阶段能看到你的 IP 与 WARP 端点，但不会转发你的应用流量。
2. 随后同一条 WARP 连接迁回你的网络，直连 Cloudflare 官方端点。
3. 默认情况下，辅助节点断开，WARP 开始承载流量。随后核验出口国家，不是所选国家时自动切换到其他辅助节点并重新连接。

| | WARP 出口地区 | [链式代理](CHAIN_PROXY.md) |
| --- | --- | --- |
| 流量路径 | 应用 → WARP → 互联网 | 应用 → WARP → 链式出口 → 互联网 |
| 速度与延迟 | 建连后不经任何中转 | 每个数据包都要再经过第三方节点 |
| 谁经手你的流量 | Cloudflare，与普通 WARP 相同 | Cloudflare 和第三方节点 |
| 出口 IP | Cloudflare WARP，位于所选国家 | 第三方节点 |

首页选择面板 **WARP** 一侧的国家列表上方有一段摘要，展开**工作原理**可查看上述步骤和对比。设置页显示同样的说明，保存地区前默认展开。
第一次选择国家出口（包括通过场景）时，确认框始终完整显示这些内容。国家列表中的节点数量和来源名称指可用于建连的辅助节点，
并非流量去向。

## 开始使用

1. 在**首页**点连接状态下方的出口位置，或进入 **代理 → WARP 出口地区**。如果看到引导，可以先连接普通 WARP，方便注册或下载。
   设置 [Proton VPN](PROTON_VPN.md) 账号、登录 **Firefox IP Protection**，或在 [VPN Gate](VPN_GATE.md) 下选择**下载服务器列表**。
   已有无需重新登录且有可选服务器的 Proton 账号、已登录的 Firefox IP Protection 来源，或本地已有合格的 VPN Gate 公开节点，就可以直接进入。仅有内置 IPv6 端点时仍需完成引导。
2. 在首页直接选择国家。在完整设置页的**出口**选项中，**默认**使用 WARP 分配的出口，需要指定国家或地区时选择**按国家**，
   需要固定辅助节点时选择**指定节点**。可随时在**辅助节点来源**管理账号或刷新列表。
3. 应用更改。开启地区时，Usque 会说明临时调整的设置。第一次选择国家时（包括通过场景启用），
   确认框还会说明工作原理以及可能联系的辅助节点来源。先用手动节点不会跳过这条提示。从共用确认记录的旧版本
   升级后，可能会再次看到这条说明。确认后只换国家不再询问。
   取消会保留原设置和连接。已连接时，更改生效中的选项会重建会话。未连接时，按需点击**连接**。
4. 选择**默认**即可恢复已保存的传输偏好。需要长期使用其他出口时，可另行启用[链式代理](CHAIN_PROXY.md)。

### 首页

连接状态下方的出口位置同时是切换出口的最快入口：

| 状态 | 首页显示 |
| --- | --- |
| 未连接 | 已选的出口：目标国家、指定的辅助节点，或链式出口及其来源；未指定时为**默认出口**。 |
| 正在连接或重连到某国家 | **正在寻找**某国家**出口**、第几个节点（共几个）以及剩余时间。已连接时换国家，重连期间显示新选的国家，而非被替换的会话。 |
| 已连接到指定国家 | 先显示**正在验证出口**和目标国家，确认后显示实测国家和 **WARP**。无法确认时显示**出口位置未确认**，错区时切换辅助节点。 |
| 已通过默认出口连接 | 实测出口，并标记 **WARP**。 |
| 已通过指定辅助节点连接 | 实测出口，并标记**手动**，下方显示**直连 Cloudflare WARP**。 |
| 链式代理 | 出口国家或配置名称，并标记来源，例如 **VPN Gate**。Proton VPN 显示所选服务器的国旗和城市，尚未确定服务器时显示**自动选择**。连接后显示实测出口 IP，无法测得时显示**出口位置未确认**。 |

点这一行，或在桌面端按 Ctrl+L（macOS 为 ⌘L），即可打开选择面板：手机上为底部面板，其他设备为对话框。
面板分为 **WARP** 和**链式代理**两侧，打开时停在当前使用的一侧，并说明选择后会发生什么：未连接时立即保存，连接时使用；
已连接时立即重新连接，指定国家时寻找出口最长约 2 分钟，期间暂停 WARP 流量，没有节点能到达该国家时断开连接。
连接建立或重连期间不能更改，面板会说明原因。

- **WARP** 最上方是单独一张**默认**卡片：WARP 按你的网络位置分配出口，不使用辅助节点。下方的**选择国家或地区**
  包含[工作原理](#工作原理)的摘要、最多 5 个曾核验通过的**最近使用**国家，以及所有有合格节点的国家
  （按节点数排序，列表较长时可搜索）。需要指定辅助节点或管理来源时，选择**更多选项**。
- **链式代理**列出已保存的配置和 [VPN Gate](VPN_GATE.md) 国家。**管理链式代理**可打开完整设置页。

同一时间只有一个出口生效。选择一个出口会关闭其他出口，并保留它们的设置，包括配置各自的端点或 Proton VPN 服务器；选择**默认**不会重新启用保留的链式代理。
如果已保存的代理 DNS 方式只适用于链式代理，选择**默认**会改为通过 WARP 解析，确认框会说明这一点。
出口无法连接，或没有节点能到达所选国家时，首页错误提示在**开始诊断**旁提供**更换出口**，地区失败时还提供**改用默认出口并重连**。
Usque 不会自行改用其他国家。
最近使用记录只保存在本机，清除应用数据时一并清除，也不会导出。

### 按国家

选择国家时使用 Smart 选点。可以搜索本地名称、英文名或两位地区码。列表合并所有可用来源，按各来源独立去重后的节点总数从高到低排列。计数覆盖全部合格节点，不受分页和每轮尝试次数影响。

| 来源 | 计数方式 |
| --- | --- |
| 内置 IPv6 | 本地物理网络有 IPv6 且账号支持时，美国、德国、芬兰、荷兰、英国和马来西亚各计 1 个。 |
| Proton VPN | 合并所有就绪账号，按逻辑服务器 ID 去重。建连时重新检查所用账号的权限。 |
| VPN Gate | 仍在公开池中、配置受支持且过去 24 小时内验证通过的节点，按公网 IP 去重。最新一批上游列表缺少某个节点，不影响其在公开池中的有效验证。 |
| Firefox IP Protection | 登录后按国家计入每个合格的 Mozilla/Fastly 中继节点，支持桌面端和 Android 的 Smart 按国家选点。 |

Firefox IP Protection 在用户同意并通过原生应用内 WebView WebChannel 网页登录后（Windows 使用 WebView2、macOS 使用系统 `WKWebView`、Linux 使用系统 WebKitGTK、Android 使用系统 WebView），将合格节点按国家加入列表。OAuth 刷新令牌按 WARP 账号加密保存在本机，自动刷新访问令牌并在首次使用时自动激活免费 IP Protection 资格，重启后保持有效，移除来源或清除应用数据后立即撤销并删除。每个节点尝试仅签发一次短时 Guardian ProxyPass，仅针对 Fastly 允许的 UDP 端口（`80`、`443`、`3478`、`8080`、`8443`、`49152–65534`），在 VPN 启动期通过物理网络 DNS 与受保护套接字访问 Guardian 和 Fastly，且自动多端点错峰竞速中的后续候选不会重复消耗通行证或中止在途握手。在自动端点模式下遇到临时中继或迁移故障时，Smart 会在本轮预算内对该 Firefox 节点额外重试最多两次，并自动避开刚失败的 IPv6 地址族或 IPv4 WARP 端点。

VPN Gate 列表首次由用户手动下载。已有目录后，打开地区页时若缓存超过 1 小时就会自动刷新。连接时若目标地区没有合格节点，也会尝试通过 WARP 刷新已有目录。

Smart 同时启动所有可用来源。即使最后由其他来源胜出，也可能已联系 Proton VPN 和 VPN Gate 志愿者节点。
首页和设置页会显示本轮进度，建连后显示胜出来源的类型，例如**经 Proton VPN 建立**。对外只提供来源类型和国家代码，不包含节点地址、名称、标识或账号。
首次按国家连接时，VPN Gate 最多同时尝试两个不同节点，并行准备配置、建立 OpenVPN 连接及迁移 WARP 会话。
进度中的节点数表示已启动尝试的数量，不能据此判断哪个节点胜出。可能刷新目录的恢复轮次及其他来源仍各自逐个尝试。
整轮最多 5 个候选、120 秒，每次最多 40 秒。内置 IPv6、Proton VPN、VPN Gate 和已启用的 Firefox IP Protection
依次获得首个尝试名额，有剩余名额才启动第二个 VPN Gate 候选。
内置 IPv6 仅供 Smart 建立临时 WARP 会话，原有长期端点设置保持不变。

在**代理 → WARP 出口地区 → 按国家**中开启**核验国家或地区后才放行 WARP 流量**，每条候选会话迁移后先在独立协议栈内核验可用的 IP 类型。
未确认、国家不符均拒绝该候选。换网时重新建连并核验。从首页切换国家保留此选项。直连规则保持不变。
应用另行检查隧道内 DNS，失败后间隔 1 秒、3 秒重试，仍有问题时单独提示，不因此切换国家。
Android 11 及以上还会在地区核验通过后，请系统通过 Usque 自己的 VPN 解析同一域名。
启用了私人 DNS、自定义域名分流，或无法确认 VPN 归属及分流 DNS 时跳过该项。
系统解析失败时提示会标明 **Android**。两项检查均不会改用物理网络解析。

只有 VPN Gate 提供目标地区时，Android 可在确认后通过现有 WARP 预检下载的 TCP 配置。仅有一个节点且预检失败时，可取消保留当前连接或继续尝试。
Smart 优先尝试本机近期核验成功的节点，暂时降低失败节点的优先级，再按最新上游列表、两小时一档的验证时间和延迟排序。
VPN Gate 辅助节点的 OpenVPN 首次响应最多等待 4 秒。经该节点首次发出 QUIC 数据后，所有 WARP 端点共用 2.5 秒首包回应窗口。
超时会清理该节点并尝试下一候选，重传不延长等待。无响应也可能是丢包，不能仅凭超时判断节点屏蔽 QUIC。
手机上搜索两位地区码时精确匹配置顶，可以按回车直接选择。

默认情况下，最先完成迁移的会话胜出。完成迁移是指 Cloudflare 已确认收到从你的网络直接发出的完整大小数据包。
Usque 断开该辅助节点，取消其余尝试并等待清理完成，随后立即放行 WARP 流量。

默认模式在会话运行期间核验国家。以日本为例，Cloudflare 的 trace 接口需返回 WARP 已启用且 `loc=JP`。
查询地址为 `1.1.1.1`，WARP 没有 IPv4 时改用 `2606:4700:4700::1111`。查询失败时，几秒内再重复两次。结果分三种：

- **国家相符：**记入**最近使用**。
- **是其他国家：**与普通重连一样暂停流量，跳过该节点开始新一轮。得到结果前（通常一两秒内），流量可能从其他国家的 WARP 出口离开，
  但不会离开 WARP。
- **没有结果，或结果不含国家：**会话继续运行。

出口不符的节点计入当轮 5 个候选名额。已经承载流量的 Smart 会话在本轮耗尽后仍会重试所选地区。重连后公网 IP 可能变化，不同网站对地区的判断也可能不同：首页显示 Cloudflare 报告的国家。

### 指定节点

直接选择辅助节点，无需选择国家。Usque 通过辅助链查询该节点的实际出口地区。查询失败时显示**地区未知**，继续迁移。
迁移完成后会话立即承载流量，不限制出口国家。**首页**与 WARP 直连和 Smart 模式一样，显示实测的 WARP 出口国家和国旗。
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

### 受限网络与连接优化

在**代理 → WARP 出口地区**中展开**受限网络与连接优化**，可针对限速、检测或封锁 UDP 的网络环境调整以下行为：

- **连接承载方式**：
  - **直连 UDP**（默认）：临时引导隧道使用 `Auto`（支持 UDP 受阻时自动回退至 HTTP/2 TCP/443），目标会话建立后迁移至直连系统 UDP。
  - **自动回退 HTTP/2**：优先直连 UDP；若引导隧道在启动时即已回退到 HTTP/2，或直连 UDP 迁移失败，则自动切换至同 5 元组锚定的 HTTP/2 承载路径。
  - **始终 HTTP/2 中继**：全程不绑定也不发送任何直连系统 UDP。Usque 先建立 HTTP/2 CONNECT-IP 底层隧道（MTU 1420），在其内部通过专用 `probe_udp` 探测 `H2 → H3` 获取精确的 Cloudflare `(colo_id, metal_number)` 并保持该 5 元组打开；经辅助节点使用对应的自定义 `CfConnectionId` 完成握手后关闭辅助节点，将目标会话直接切回同一个 `probe_udp`（外层 UDP 1350 B / 内层 MTU 1280 B，兼容 IPv4 与 IPv6）。此模式跳过需直连 UDP 的内置 IPv6 预设；目标 H3 会话独占托管 HTTP/2 底层，一旦底层断开或重连即立刻 fail-closed 重建。运行期间首页与设置页会显示**经 HTTP/2 连接 Cloudflare WARP**。
- **就近边缘接入加速**（直连 UDP 默认开启）：从引导隧道的 HTTP/3 SCID 或 HTTP/2 `cf-warp-metal` 响应头零额外探测提取本机就近 `colo_id`，用 `metal_number = 0` 编码自定义初始 DCID，在保持目标国出口的前提下由就近 Cloudflare 边缘接入。遇不支持或握手失败时自动降级为标准随机 DCID 重试。
- **迁移前预热**（仅适用于直连 UDP，默认关闭）：
  - **迁移前 GREASE 探测**（`0–16`）：切换直连 UDP 前，在已绑定的目标 4 元组上发送 1200 字节 RFC 9000 长包头 GREASE 版本号 `0x1a2a3a4a` 探测包并排空版本协商回复。
  - **迁移前掩护数据包**（`.hex` / `.bin`）：通过各平台原生文件选择器仅读入内存字节，不在配置中保存宿主机路径。文件经严格校验（≤ 64 KiB、≤ 64 个包、单包 ≤ 1500 B、`repeat` 1–10、`quic_probes` 0–16、单步间隔 ≤ 2 秒、总重放时长 ≤ 5 秒，支持 UTF-8 / UTF-16LE `.hex` 及单包 `.bin`），以不透明 UUID 存入应用私有目录（`region-cover/`），永不写入日志，并在移除或「清除所有数据」时一并销毁。

### 生效范围与恢复

- 已启用的 VPN/TUN、SOCKS5、HTTP 共用同一条 WARP 会话。系统代理继续使用 HTTP 入口。
  原有直连、按地区直连、分应用绕过、局域网访问和拒绝规则继续生效。只有应走 WARP 的流量需要等待新会话。
  整机断网保护取决于系统和断网保护设置。
- WARP Free、WARP+ 和 Zero Trust 均沿用当前账号及其端点。组织策略可能限制出口或阻止核验。
  组织私网、私有 DNS 和 Mesh 入站仅交给目标会话。
- 运行时临时使用单条 MASQUE HTTP/3 CONNECT-IP。若已保存的代理端解析仅适用于 L4，确认页会同时提示临时改用隧道内远程解析。
  若原来的 CONNECT-IP 设置依赖链式代理提供解析，关闭地区模式时会改为通过 WARP 解析，不会恢复该代理。
- 在**配置**中编辑[场景](SCENARIOS.md)，可保存 Smart 的目标地区，或手动辅助节点引用和适用的直连选项。
  场景不保存实测地区或 Smart 自动选中的节点，应用场景保留全局入口开关。
- 换网时暂停 WARP 转发。如果 Wi-Fi 已断开而蜂窝网络尚未就绪，Usque 会等待网络恢复，期间不消耗辅助节点尝试次数。
  未开启严格核验时，网络就绪后优先迁移原 H3 会话，恢复流量后重新查询出口。Smart 发现出口已在其他国家时开始新一轮。
  手动模式保留建连时的辅助节点位置，并更新 WARP 出口国家。查询结果不含国家时，清除旧的出口观测值。
  迁移失败、原会话丢失时重新执行完整流程，手动模式重新测量同一辅助节点。主动断开会取消恢复。首次建连和手动指定节点仍有尝试上限。
- Smart 已经承载流量后，临时故障会触发新一轮尝试。重试间隔从 5 秒逐步增加到 60 秒，无可用节点时等待 60 秒。
  近期失败的节点在 90 秒内降低优先级。恢复时可经临时 WARP 刷新已有 VPN Gate 列表、按需重新检查 Proton 目录，
  每个来源每分钟最多额外刷新一次。首次下载 VPN Gate 列表仍需手动操作。
  物理网络可用时直连规则和直连 DNS 继续生效。仅应走 WARP 的 DNS 查询在本地返回失败。不会自动改选其他国家。
