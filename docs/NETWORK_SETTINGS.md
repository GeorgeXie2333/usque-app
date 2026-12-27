# Saving and applying network settings

Settings can be saved without changing the current connection. The API reports
saving and application separately, so the GUI can show whether a change is saved,
active, waiting for a later connection, or awaiting confirmation.

The apply button stops saving as soon as a live Engine reply or event durably
acknowledges that operation, including a recent-operation receipt. An unrelated
operation, stale event, stored-only read, or runtime application status cannot
confirm the save. The original request still drains in submission order before
later writes or queued connection operations proceed. A late reply cannot undo
the acknowledged save or replace a newer settings snapshot. Runtime application
continues to have its own status.

GEO validation retains one immutable parsed classifier in memory. Every save
still reads the selected rule files and compares SHA-256 content fingerprints,
including country selection, file format, and optional/global catalog presence.
Unchanged inputs reuse the classifier; changed inputs must parse successfully,
and missing or unreadable required files still fail validation. Global GeoSite
validation and country selection share one protobuf decode. Current DNS and
profile checks run for every save. Configuration file locking, temporary-file
synchronization, and atomic replacement remain required before acknowledgement.

收到本次操作的持久化成功回复、事件或近期保存回执后，应用按钮立即结束保存提示；
旧事件、其他操作、只读磁盘配置和运行时状态不能代替保存确认。原始请求仍按提交
顺序收尾，后续写入和排队的连接操作继续等待它完成。实际应用设置有独立状态。
GEO 校验在内存中保留一份已解析规则，每次保存仍读取规则并核对内容指纹；内容
未变时复用，规则变化、损坏或缺失时重新校验或拒绝保存。当前 DNS 防绕过检查、
配置锁、临时文件同步及原子替换保持不变。

## WARP exit IP version / WARP 出口 IP 版本

Open **Settings → Advanced network settings → WARP exit IP version**. Choose
**Dual stack (IPv4 and IPv6)**, the default, or **IPv4 only**, then select
**Apply changes**. An active standalone WARP session reconnects. Resetting
Advanced settings stages dual stack. Accounts and scenes share this setting.

IPv4 only applies to the WARP exit for device traffic and local HTTP and
SOCKS5 proxies. An IPv6 endpoint can still carry the connection. The VPN
continues to capture both families. After routing, WARP rejects IPv6 traffic
and the built-in DNS service returns an empty answer for tunnel-only AAAA
queries. Use a DNS server reachable over IPv4. IPv6-only destinations are
unavailable through WARP. Direct rules and chain exits keep their own routing.

打开**设置 → 高级网络设置 → WARP 出口 IP 版本**，选择**双栈（IPv4 和 IPv6）**
（默认）或**仅 IPv4**，然后点击**应用修改**。已连接的独立 WARP 会话会重新连接。
恢复默认会将选项改回双栈，应用后生效。所有账号和场景共用此设置。

选择仅 IPv4 后，虚拟网卡和本地 HTTP、SOCKS5 代理经 WARP 出口访问目标时只使用
IPv4，连接 WARP 的端点仍可使用 IPv6。VPN 继续接管双栈流量，分流后拦截原本会走
WARP 的 IPv6 流量。内置 DNS 对仅走 WARP 的 AAAA 查询返回空结果。请确保 DNS
服务器可通过 IPv4 访问。仅支持 IPv6 的目标无法通过 WARP 访问。直连规则和链式代理
出口不受影响。

## WARP exit region / WARP 出口地区

[WARP exit region](WARP_EXIT_REGION.md) saves a **Smart** target country or a
manual helper reference. Scenes use the same settings. Smart verifies the final
WARP country. A manual selection shows the temporary server's location at setup.
Changing the active requirement, helper or access method requires
a reconnect. The engine derives one H3 CONNECT-IP connection from the saved
profile and temporarily uses remote proxy DNS when edge resolution requires L4.
The confirmation covers these overrides and turning off a long-lived chain.
Switching the region off restores the saved preferences. Failure to apply a
regional exit cannot trigger automatic rollback to another exit.

[WARP 出口地区](WARP_EXIT_REGION.md)可按场景保存 Smart 目标地区或手动辅助节点引用。
Smart 核验最终 WARP 出口地区，手动模式显示建连时的辅助节点地区。更改生效中的地区、辅助节点或接入方式时需要重连。
确认后临时使用单条 H3 CONNECT-IP，必要时切换代理 DNS，并停用长期链式代理。
关闭地区模式会恢复已保存的偏好，核验失败不会自动回到其他出口。

## Parallel MASQUE connections

Open **Advanced network settings → MASQUE multiplexed connections**, enter **1–8** (default
**1**), then **Apply changes**. Changing the count uses the existing reconnect
transaction. Reset stages `1` in the draft. This is a shared advanced setting;
changing accounts or applying a scene retains it. HTTP/2/HTTP/3 CONNECT-IP and
L4 TCP CONNECT use the same count.
Older native components without the capability leave the input read-only and
ask the user to update Usque.

Each HTTP/2 or HTTP/3 CONNECT-IP member has its own outer connection and
congestion state. Auto selects the first member's transport and builds all
remaining members with that transport. The complete set must connect before
startup succeeds. A member failure closes the set and the supervisor reconnects
it; H3 recovery probes also build a complete set. Physical network changes
replace the set together rather than migrating only one member.

A shared packet stack hashes each TCP/UDP flow (or ICMP identifier) to one
member. It does not stripe a single flow. First-fragment associations keep later
IPv4/IPv6 fragments on the same member; unknown or expired fragments are dropped.
The fragment table is bounded to 1,024 entries with a 60-second lifetime.
Receive paths merge into a bounded batch queue. IPv4/IPv6 availability is the
intersection of member permissions, and H3 packet size uses the smallest member
budget. Traffic counters cover the set; RTT, loss and transport-quality details
describe the primary member. Increasing the count can increase memory and socket
use; throughput depends on concurrent flows and the network.

L4 builds the requested number of independent HTTP/3 sessions before initial
startup succeeds. New TCP CONNECT streams rotate across available members and
remain owned by their selected member. Global stream, pending-dial and application
buffer budgets do not grow with the count. QUIC receive windows are divided by
`count + 1` before advertisement, reserving one slot for a draining/replacement
session. GOAWAY preserves accepted streams for the existing bounded drain period;
member failure replaces that member without replaying data or closing healthy
streams. A pool generation stays stable during partial replacement and changes
after all admitting members are lost. Recovery can serve new flows through the
remaining ready members while rebuilding the requested count. A physical network
change replaces all members together when the count is greater than one; count
one retains the existing H3 migration behavior. Quality and UDP socket observations
describe one representative active member; traffic and application counters cover
the pool.

Schema 28 adds `masque_connections` to shared settings. Configurations from
versions before schema 28 migrate to `1`; missing JSON fields also default to `1`.
Core validation rejects values outside `1–8`. Profile protobuf field 27 is optional,
so absent means `1` and explicit `0` is rejected. Capability field 56 advertises
`max_masque_connections = 8`; capability field 57, `l4_masque_connections`, separately
gates L4 editing. Older native components that advertise a lower maximum retain
that limit in the input and its help text. Missing capabilities mean unsupported.
Android JSON uses the same names and validation. No packet addresses, flow keys or credentials
are added to logs. Socket protection, endpoint authorization and native cleanup
remain owned by the existing platform interfaces.
Windows bounds automatic/preset MASQUE endpoint permits at four times the maximum
connection count (32), accommodating pools and bounded recovery/racing work.
Permits remain scoped to exact authorized endpoints, operations and network
generations, with reference-counted release and the existing global target cap.

打开 **高级网络设置 → MASQUE 多路复用连接数**，填写 **1–8**（默认 **1**），点击
**应用修改** 后，连接数变化会通过现有事务重新连接。重置只将 `1` 放入草稿。
不支持自定义连接数的旧版本升级后默认使用 `1`，已支持该设置的版本保留有效的已保存值。
此项是全局高级设置，切换账号或应用场景会保留它。不同流可分配到
不同连接，同一条流及其分片固定使用同一连接。任一成员失败会关闭整组并由现有监督器
重连。并行数增加会使用更多内存和套接字，实际吞吐取决于并发流和网络条件。
L4 使用同一连接数配置，按新 TCP 流轮流分配；成员失败时只补建该成员，健康流继续
使用原连接。总应用缓冲和流数量上限保持不变，并预留一个排空／替换会话名额。

## Unconfirmed settings / 设置结果未确认

“Unable to confirm whether network settings have taken effect” concerns local
settings confirmation. It can appear when the local Engine status query fails,
a save reply is lost or lacks durable acknowledgement, or the Engine reports an
unknown commit or runtime result. An ordinary website connection failure does
not directly set this warning.

Use **Refresh status** on Home or the affected settings page. The app also
makes up to three automatic read-only checks, waiting 1, 2 and
4 seconds between checks. Overlapping refresh requests share one read. Android
backgrounding pauses retries; returning starts a fresh check. A hidden Windows
window retains settings confirmation and tray control. Reset and disposal cancel
scheduled checks. These reads never repeat a save or reconnect the VPN.
An Engine without settings-query support instead shows the restart/update
instructions and is not polled repeatedly.

If confirmation remains unavailable, the warning asks you to fully quit and
reopen Usque, then check the network settings. This is recovery guidance, not
proof that the earlier change was saved or applied. A successful read of an
unrelated operation, including after an Engine restart, cannot acknowledge a
lost save. Drafts and the warning remain until there is sufficient evidence.

“暂时无法确认网络设置是否已生效”表示本地设置状态未确认：可能是本地引擎查询
失败、保存回复丢失或缺少持久化确认，也可能是引擎无法确认磁盘提交或运行状态。
普通网站连接失败不会直接触发此提示。

可在首页或相关设置页点击 **刷新状态**。应用也会按 1、2、4 秒间隔最多
补查三次；并发刷新共用一次查询。Android 进入后台会暂停，返回后重新检查；
Windows 隐藏窗口仍保留设置确认和托盘控制。重置或退出
会取消待执行的补查。这些查询不会重复保存或重新连接 VPN。不支持状态查询的
旧引擎会直接提示重启或更新，不会反复查询。

若仍无法确认，界面会提示退出并重新打开 Usque 后核对设置。这不代表先前修改
已经保存或生效；引擎重启后的新状态、其他操作的成功结果，都不能充当旧保存
操作的成功确认。缺少证据时继续保留草稿和警示。

## MASQUE TLS fingerprint / MASQUE TLS 指纹

Open **Settings → Advanced network settings → Transport → TLS fingerprint**,
choose **Chrome 155** (the default) or **unsafe**, then **Apply changes**. The
selection is a shared network preference. **unsafe** preserves the existing
handshake; Chrome 155 uses a fixed ClientHello profile with the required QUIC
adaptation for H3.
Changing it is a cold change, subject to the application rules below. New
configurations and missing values use Chrome 155; restoring network defaults
stages Chrome 155. Existing explicit selections are preserved. Authentication
and endpoint public-key pin checks remain enforced. See the
[fingerprint guide](TLS_FINGERPRINT.md) for instructions, scope and compatibility
limits.

The `tls_fingerprint` field was introduced in schema 25. Profile protobuf
field 26 accepts `default` (unsafe, 1), `chrome155` (3), `default_pq` (4) and
`chrome155_pq` (5). The last two require X25519MLKEM768. An absent value or 0
selects Chrome 155 without the requirement. Value 2 (`chrome131`) is retired.
Both controls share the same setting so older readers reject unknown strict
presets instead of losing the requirement during a settings update. Capability
field 48 (`tls_fingerprints`) advertises supported values. The settings mask is
`tls_fingerprint`. Unknown explicit values are rejected. The GUI disables the
picker for an older engine and does not silently connect a saved Chrome profile
using unsafe.

在 **设置 → 高级网络设置 → 传输协议 → TLS 指纹** 中选择 **Chrome 155**（默认）或 **unsafe**，
再点击 **应用修改**。此选项由所有账号共享；连接稳定时应用会重新连接，其他状态
遵循下述应用规则。新配置、缺省值及恢复默认值使用 Chrome 155，已保存的显式选择保持不变；
原“默认”选项显示为 unsafe，客户端认证和端点公钥校验不变。
**强制后量子密钥交换** 默认关闭。开启后只允许 X25519MLKEM768，详见[指纹设置](TLS_FINGERPRINT.md)。

## Zero Trust endpoint editing / Zero Trust 端点编辑

Built-in presets use the separate preset picker below and do not show the
manual-endpoint warning. The warning still applies to manually entered Zero
Trust addresses, including a running session using a manually overridden IPv4
fallback. Saving a preset does not erase those retained manual addresses.

Open **Settings → Advanced network settings → Edit Zero Trust endpoints**.
Each page visit starts locked. Read the red fullscreen warning, acknowledge the
risks and your authorization, then edit IPv4/IPv6 and choose **Apply changes**.
Cancel, Escape and Back do not unlock the fields. Reset stages the latest
registered pair without risky-edit confirmation; applying that pair clears the
override. Signing in again also clears the override after successful registration.
Port and SNI stay shared; ZT has no Automatic picker. A failed save retains drafts.
Home shows a risk banner that cannot be dismissed while the selected account
uses custom ZT addresses, or a running ZT session still uses them. Only a
different numeric address triggers it; another spelling of the same IPv6
address, port/SNI changes and unapplied drafts do not. If restoring the
registered addresses is deferred to a later connection, the banner stays until
the running session uses them or disconnects.

在 **设置 → 高级网络设置 → 编辑 Zero Trust 端点** 中阅读红色全屏警告并勾选风险
及授权声明后编辑，点击 **应用修改** 保存。每次进入页面都需重新确认，取消、
Esc 或返回不会解锁。恢复默认暂存注册地址，应用后清除覆盖；重新登录成功也会
清除覆盖。端口和 SNI 继续共享，ZT 不提供自动选择。保存失败保留草稿。

内置预设可直接选择，无需手动端点风险确认；手动填写地址仍需确认。实际回退到
手动覆盖的 Zero Trust IPv4 时仍显示风险提示。预设不会删除保留的手动地址。

Implementation notes: capability field 45, `zero_trust_endpoint_editing`, gates this editor. Missing
support keeps the old read-only behavior. Registered addresses are read-only
catalog metadata: `ProfileIdentityStatus` fields 8 and 9
(`registered_endpoint_ipv4`, `registered_endpoint_ipv6`), mirrored in Android
JSON. Missing registration requires sign-in, never a Consumer-default substitute.
Saving addresses retains TLS and endpoint public-key pin checks and uses the
existing controlled cold reconnect when the active session can apply the change.

## Endpoints from an imported config.json / 导入 config.json 的端点

Importing a [config.json](CONFIG_IMPORT_EXPORT.md) uses its `endpoint_v4` and
`endpoint_v6` as follows:

- A Consumer file never changes the shared endpoint. A custom pair is saved, in
  the same save as the identity, as a new [scene](SCENARIOS.md) bound to the
  imported account, with the endpoint set to **Custom**; a family missing from
  the file keeps the shared value. The scene is added but not used. No scene is
  created for a file with neither address, for one with only the upstream
  default addresses, or when the scene library is full.
- A Zero Trust file stores the pair as that account's registered pair, without
  checking that it belongs to Cloudflare, and clears any custom override and
  subscription for the account. Other accounts and the shared Consumer endpoint
  are untouched. Because the pair is stored as the registered pair, **Reset**
  restores it, and the Home risk banner for hand-typed addresses does not
  appear.
- `endpoint_h2_*` is ignored: Custom mode uses one pair for HTTP/3 and HTTP/2.

导入 config.json 时按以下方式使用其中的 `endpoint_v4`／`endpoint_v6`：个人版文件
不会修改共享端点，自定义地址对在保存身份的同一次提交中另存为绑定该账号的新场景
（端点为自定义），缺少的地址族沿用共享值；场景只加入场景库，不会被使用。文件中
两族都缺、只有上游默认地址或场景库已满时不生成场景。Zero Trust 文件只作为该
账号的登记地址保存，不检查地址范围，并清除该账号的自定义覆盖与订阅，其他账号不受
影响；该地址对按登记地址保存，因此首页不会显示手动地址的风险提示。文件中的
`endpoint_h2_*` 不会被应用。

## Automatic endpoints / 自动选择端点

Open **Settings → Advanced network settings → Endpoint**, choose
**Automatic** or **Custom**, then **Apply changes**. New installations and staged
network resets use Automatic selection. Upgrading keeps existing addresses in
Custom mode. Switching the picker keeps custom drafts; automatic saves retain
the previously saved address pair. Save new address drafts while Custom is
selected. Port and SNI remain editable in both modes; L4 retains its
identity-derived SNI. Custom → Subscription greys out the port: subscription
entries supply their own port, and entries without one fall back to the saved
account port shown there. Zero Trust uses the
registered addresses or a locally confirmed account override and has no Consumer pool picker.

Custom accepts numeric IPv4/IPv6 addresses without a Consumer or organization
prefix restriction. Only the active Custom pair is checked for VPN DNS conflicts;
Automatic ignores the saved custom pair, including organization-range addresses.
Turning on the VPN output during an Automatic proxy-only connection reconnects
once, so the connection's sockets are protected by the new VPN.
Startup retries temporary capability-query failures before automatic connection.
The endpoint picker refreshes when capabilities arrive without replacing drafts.

打开 **设置 → 高级网络设置 → 端点**，选择 **自动选择** 或 **自定义**，再点击
**应用修改**。新安装和恢复默认使用自动选择；升级保留已有自定义端点。切换模式
会保留手动地址草稿；自动模式应用修改时保留原来已保存的地址。要保存新的手动
地址，请在自定义模式应用。端口和 SNI 在两种模式都可修改，组织账号使用注册地址或经风险确认的自定义地址。
选择自定义 → 端点订阅时端口输入项变灰不可修改：订阅条目自带端口，未写端口的条目
沿用此处显示的账号已保存端口。

自定义端点可填写任意合法 IPv4/IPv6 地址，不限制所属网段。自动模式忽略已保存的
自定义地址；仅对当前生效的自定义端点检查 VPN DNS 冲突。
从自动端点的代理连接开启系统 VPN 时会重新连接，以取得新 VPN 会话的端点保护。
启动时能力查询暂时失败会自动重试。
能力信息返回后端点选择控件立即刷新，并保留未应用的草稿。

Automatic connection and reconnection continuously traverse the full pool.
Auto transport starts H3 immediately and H2 after 250 ms, sharing 14 candidates
(H3 up to eight, H2 up to ten). Failed rounds retry every second. The previous
winner remains a normal candidate. Keepalive stays at 30 seconds for H3.
See [continuous connection](CONTINUOUS_CONNECTION.md) for request waiting and
control-protocol compatibility.

自动模式在首次连接和重连时持续遍历完整候选池。Auto 立即尝试 H3，250ms 后加入
H2；总并发 14，H3 最多 8，H2 最多 10。失败后每秒继续恢复，上一次成功端点作为
普通候选参与选择。H3 保活保持 30 秒。恢复期间本地代理保持运行，需要 WARP 的
新请求等待恢复；用户可随时取消。

### Built-in IPv6 presets / 内置 IPv6 预设

Open **Settings → Advanced network settings → Endpoint → Custom → Built-in
presets**, choose a country, and **Apply changes**. Zero Trust can open the
built-in picker directly. The country is shared across accounts; the native
engine matches the preset to the authenticated account. The available countries
are the United States, Germany, Finland, the Netherlands, the United Kingdom
and Malaysia. The picker shows the country and a short
IPv6-only hint. An unverified account must be verified before using a preset.

Selecting a preset guides incompatible IP policies to **IPv6 endpoint only**
(recommended) or **Prefer IPv6 endpoint**. Cancel leaves the draft unchanged.
IPv6-only stops on failure. Prefer IPv6 tries the preset first, then the retained
IPv4 endpoint after retryable failures; the fallback may be in another country.
Zero Trust uses its account-specific registered or saved manual IPv4 address.
Authentication, endpoint-pin and socket-protection failures retain their
existing terminal/limited-refresh behavior and cannot trigger a bypass.

Each new connection or reconnect resolves AAAA records on the physical network,
retaining at most 16 unique usable IPv6 candidates for that attempt and network
generation. DNS failure can use IPv4 only under Prefer IPv6. Resolved IPs are
never saved in place of the country selection. Port and SNI keep their existing
values; preset resolution only selects the endpoint address. The normal
observed exit region remains authoritative, including with a chain exit.

Schema 26 introduced the optional `endpoint.preset_region` field. Supported
codes are `us`, `de`, `fi`, `nl`, `gb` and `my`. Older
configurations default to no preset. Saving Automatic or Manual entry and
restoring defaults clear the active preset while retaining numeric custom
addresses. Reauthentication keeps the shared country and clears the manual ZT
override as before. Public endpoint field 6, capability field 49 and connection
source field 24 are append-only. Missing Engine or Windows Agent support is an
explicit upgrade error. Windows uses separate exact DNS/data leases and
volatile candidate authorization scoped to the operation and physical-network
generation; retained observation anchors grant no preset data authorization.
Physical DNS servers share one four-second resolution budget, reserving time
for backup resolvers. Windows verifies each DNS server's owning interface and
constrained route, including on-link DNS whose family has no Internet anchor.
Diagnostic handshakes retain the discovery generation through socket admission;
their fallback check distinguishes IPv6-to-IPv4 attempts from H3-to-H2 fallback.

进入 **设置 → 高级网络设置 → 端点 → 自定义 → 内置预设**，选择国家后点击
**应用修改**。可选择美国、德国、芬兰、荷兰、英国、马来西亚，国家由所有账号共享，按已验证的账号自动匹配。
界面显示国家和“仅使用 IPv6 端点”简短说明。
选择时按需引导至“仅使用 IPv6 端点”或“优先 IPv6 端点”；取消不改变草稿。
优先 IPv6 失败后可使用原 IPv4，界面会提示地区可能变化。每次连接或重连重新
解析，不保存解析得到的 IP；端口、SNI 和真实出口地区显示沿用现有设置及观测。
前端仅显示短标签和必要的状态说明，完整行为以本节为准。

| Transport | Free IPv4 | Plus IPv4 | Free IPv6 | Plus IPv6 |
| --- | --- | --- | --- | --- |
| H3 | `162.159.198.1`, `.2`; `162.159.199.1`, `.2` | `162.159.199.1`, `.2` | `2606:4700:103::1`, `::2`; `2606:4700:104::1`, `::2` | `2606:4700:104::1`, `::2` |
| H2 | `162.159.198.0/24`, `162.159.199.0/24`, excluding each `.1` | `162.159.199.0/24`, excluding `.1` | `2606:4700:103::/48`, `2606:4700:104::/48`, excluding each `::1` | `2606:4700:104::/48`, excluding `::1` |

Pool eligibility uses authenticated Consumer entitlement, not the raw API
`warp_plus` boolean. Unknown legacy entitlement uses the Plus-compatible common
pool. Custom mode permits manual overrides. Automatic candidates exclude tunnel
DNS addresses and unavailable endpoint families. The correct IPv6 prefix is
`2606:4700`; H2 range support is based on
[published experimental samples](https://github.com/vernette/warpscout/blob/master/masque.go#L65-L82),
not a guarantee that every address accepts every account.

H3 races all admitted addresses, preserving the preferred-family 250 ms head
start and existing 8-second startup timeout/compatibility retry. The Auto IP
policy retains its existing IPv6 preference; IPv4/IPv6-only policies strictly
filter the other family. H2 enumerates
255 IPv4 addresses per admitted /24, excluding `.1`, and samples 256 unique
IPv6 addresses per /48, including `::2` and excluding `::1`. The exclusion is
the exact first host of each prefix, not every IPv6 address ending in `:1`.
The `.1` TCP endpoints can present an ordinary HTTPS certificate instead of
the enrolled MASQUE public key. H2 Automatic excludes these hosts and their
IPv6 counterparts from both selection and endpoint authorization; H3 keeps
its existing host set. 后缀 `.1` 与各前缀的 `::1` 已从 H2 自动端点中排除。
Subsequent rounds resample IPv6. Known `.2` / `::2` hosts
come first; remaining addresses are shuffled. Each H2 batch admits at most ten
attempts, normally five per family, with one absolute two-second deadline from
batch start. In dual-stack batches the preferred family starts immediately and
the other starts after 250 ms, or sooner if the preferred attempts all fail.
Early failures advance immediately. A fully exhausted Free
dual-stack round has 103 batches, about 206 seconds before cleanup overhead.

The first authenticated, pinned, accepted CONNECT-IP connection wins and is
reused. L4 instead requires authenticated QUIC, H3 ALPN and peer SETTINGS;
business CONNECT requests start only after winner promotion. Losers close their
sockets before releasing protection leases.

In Automatic mode, a candidate whose endpoint pin is rejected is closed without
disqualifying independently verified candidates. This also applies when a loser
reports its pin rejection during cleanup. Protection failures, invalid identities
and client-authentication rejection still stop the entire race and close any
ready winner. Custom, managed Zero Trust and built-in preset selection retain
their strict pin-failure handling.

Under Auto transport, exhausted H3 candidates can be followed by independently
pinned and authenticated H2 candidates, including after an H3 candidate pin
rejection. Forced H2/H3 policies retain their carrier restriction; L4 remains
H3-only. The enrollment pin and TLS fingerprint never change to obtain a winner.
After the entire permitted candidate round fails, pin-rejection evidence permits
one authenticated enrollment refresh and one complete retry. Ordinary network
failures alone do not trigger a pin refresh. The refresh has a 60-second ceiling;
the original overall startup deadline also bounds refresh and retry. A full
failed round can therefore take longer than the former first-pin-error stop.

自动端点模式下，某个候选的 pin 校验失败仅淘汰该候选；其他独立通过公钥校验、
客户端认证和协议就绪检查的连接仍可获胜。清理失败候选时收到 pin 拒绝也不会
关闭已验证的获胜连接。保护、身份或客户端认证失败仍会终止整批竞速。
Auto 传输可在 H3 候选耗尽后继续严格验证 H2；强制传输和 L4 的协议范围保持不变。
完整候选轮次耗尽且出现过 pin 拒绝后，才执行一次认证刷新和一次完整重试，
刷新与重试均受原有总期限约束。Custom、Zero Trust 固定入口和地区预设保留严格策略。

Automatic startup shares a profile-derived bounded deadline across transport,
Engine, Android and IPC. The maximum underlay budget is 520 seconds; chaining
adds 180 seconds, and response delivery adds 15 seconds. Ordinary save and
status acknowledgements retain their shorter limits. Disconnect cancels startup
without replaying a timed-out mutation.

Endpoint selection uses appended EndpointSettings field 5, capability field 42
and field mask `endpoint.selection`. Absent legacy wire fields mean Custom;
unknown explicit values are rejected. Selection changes use controlled cold
reconnect. Managed-account writes preserve the shared Consumer selection.

Windows journals a canonical pool descriptor and authorizes each candidate
through an exact Engine/process/interface/generation-scoped lease. Prefixes are
validation data only: no prefix route or firewall permit is installed. Two
representative host routes retain physical-network observation. Prepared WFP
metadata is journal-owned; rollback releases dynamic leases before restoring
that metadata. Endpoint leases cannot fall through to generic direct egress.

L4 retains its two admitted/draining session slots, with at most eight startup
actors sharing one reserved slot. Each unpromoted actor admits at most 256 KiB
of cumulative UDP input before QUIC parsing. This bounds admitted startup input,
not total heap usage; existing bounded UDP queues and parser overhead remain.
Only the winner is promoted after loser shutdown and generation revalidation.

Native VPN cleanup, leaks and IPv6 protocol measurements need the protected
environments and are reported separately from workstation tests.

## Entry points and ownership

- Flutter owns form drafts. NetworkSettingsController serializes submissions,
  accepts confirmed saved values, and filters replies by process epoch and
  sequence. Account writes share this submission order.
- Rust owns field validation, normalization, the durable configuration, and
  application planning. The planner compares against the session profile.
- Desktop and Android hosts own execution, session identity, cancellation,
  runtime confirmation, and platform cleanup.

The [control protocol](../proto/usque/v1/control.proto) appends request fields
41 (save) and 42 (state), response field 22, event field 24, and capability
field 25. Old fields retain their wire numbers and shapes. An engine without
the new capability cannot accept saves from the new GUI.

Each save carries an operation UUID, account UUID, non-secret profile values,
and an explicit field mask. The account must be the current edit context.
The command cannot create or rename accounts, change identity, or write
credentials. Unknown fields and Zero Trust endpoint-selection edits are rejected. ZT IPv4/IPv6 masks update only the current account's override, preserving the registration-owned pair and shared Consumer addresses/selection. A pair matching registration clears the override.
Rust disables system proxy when HTTP is disabled.

Proxy listener lists retain every address and port through desktop protobuf,
Android JSON, edit-mask comparison and unrelated settings changes. Configurations
that do not fit one IPv4 and one IPv6 address with a shared port use a multiline
editor. Each line is an IP socket address; IPv6 uses brackets. The same native
limits and duplicate checks still apply. **Reset network defaults** in Advanced
settings stages the listener and DNS defaults as well as the visible transport
fields; **Apply changes** submits the complete changed-field mask and preserves
listener credentials.

代理页会完整保留每个监听地址及其端口。已有的多地址或不同端口配置按行显示，
IPv6 地址使用方括号，例如 `[::1]:1080`。高级设置的“恢复网络默认值”会暂存
监听和 DNS 默认值，点击“应用修改”后才保存；该操作保留已设置的代理用户名和密码。

Per-app policy saves return an operation-specific persistence result. The picker
keeps its draft on failure and prevents edits or duplicate submission while the
save is pending. A saved policy alone is not a runtime acknowledgement from the
Android VPN service.

Shared listener credentials use their own native transaction, negotiated by
capability field 33 (`shared_proxy_auth_application`). The GUI never follows
that transaction with a full-profile write. The native owner saves the password
before enabling the username, applies only the credential change to a running
session, and waits for the listener result. An application failure returns
`PROXY_AUTH_APPLY_FAILED` and stops the old listeners. A disconnected session
stays disconnected. A persistence error across the vault and configuration is
not a success: the connection is retired and the user must save again.

Android stores one encrypted shared password and serializes its migration,
write and runtime read with a stable file lock. Account deletion retains the
shared record; clearing credentials or all data removes it. Legacy passwords
are migrated only when they agree. Conflicts retain the old records and require
an explicit replacement. JNI reconfigure and TUN attachment receive a fresh
secret buffer, clear it after use, and never substitute the previous password.

代理凭据的“保存用户名和密码”操作会等待原生监听更新。若凭据已保存但未能生效，
应用会显示错误并停止旧连接；重新连接会读取已保存的凭据。清空用户名和密码会
移除共享凭据，删除单个账户不会移除它。

The result includes process epoch, sequence, operation ID, session ID, saved
profile, optional confirmed session profile, deferred fields, a sanitized error
code, and runtime status. The deferred-field wire budget is 64 entries, covering
the complete settings catalogue when no runtime profile is confirmed. The
optional persisted flag means:

| persisted | Meaning |
| --- | --- |
| true | The save was acknowledged independently of runtime application. |
| absent | No durable acknowledgement is available for this operation. |

A structured rejection is a failed save. The GUI retains the draft. An
uncertain commit or lost reply is queried, never automatically replayed. If
the operation cannot be confirmed, the draft remains dirty. Applied, failed,
deferred, and unknown runtime states do not undo an acknowledged save.

The GUI tracks a failed status query separately from an unconfirmed save.
A valid query or event restores status visibility, including a query returning
the same epoch and sequence. Older observation sequences and retired epochs
cannot clear the warning or replace state. An uncertain save remains unknown until its
own operation ID receives a durable acknowledgement; an unrelated successful
save does not confirm it. A query failure arriving after a newer authoritative
reply cannot put the interface back into an unknown state.

Further explicit saves remain available while earlier operations are unknown.
The GUI tracks each operation independently: starting or rejecting another
save does not clear earlier warnings. State replies and events append
`persisted_operation_ids` (protobuf field 12), containing the Engine's most
recent 64 successful durable saves in the current process. The GUI confirms
only the matching operation IDs. This recovers lost save replies even after
a later save replaces the current operation, without changing the latest
configuration or treating persistence as runtime application. The receipt
history contains random operation IDs only, is bounded and kept in memory,
and is cleared with the Engine epoch; it adds no credentials, endpoints,
disk history or logging. Failed and uncertain commits produce no receipt.
Reading receipts never repeats a save, reconnects, or changes platform state.
Reset retires the receipt history with its source epoch; stale observations
cannot restore it. Both JSON and protobuf readers reject oversized histories.
Missing receipts, including legacy engines, evicted operations and Engine
restarts, remain unconfirmed. The latest save may therefore succeed while
the global warning remains. An
accepted durable acknowledgement is retained for its in-flight request even
if another snapshot arrives before that request times out.
A direct reply matching the submitted operation ID and acknowledging persistence
also confirms that save when its snapshot has already been superseded by a newer
sequence or Engine epoch. That reply does not replace the newer observed state.

## Account metadata and shared confirmations

Account renames use the appended RenameProfile request (46), advertised by
account_metadata_mutations (32). Identity provisioning for an existing account
does not upsert a network snapshot. Older engines without the rename capability
are rejected instead of falling back to a full-profile write.

ProfileList field 4 and NetworkSettingsState field 11 carry a non-secret shared
network profile without registration-owned endpoint overlays. Account removal
does not invalidate an already acknowledged shared-network save. Account mutation
arguments remain immutable while queued; readback reapplies later optimistic
metadata operations instead of overwriting them. Product creation defaults do not
override proto3 false values during decoding.

## Application rules

A hot change can update the running connection. A cold change requires a
controlled reconnect. A deferred change is saved for a later manual connection.
The shared planner decides which category each submitted field belongs to.

Schema 15 adds `data_plane` independently of the saved CONNECT-IP transport
policy. [Experimental L4](L4_PROXY.md) always uses HTTP/3, preserves the saved
H3/H2 preference and SNI, and is excluded from Auto. Data-plane switches and
L4 TUN toggles are cold changes. Old configurations remain CONNECT-IP; unknown
explicit modes are rejected. L4 capability fields are appended, never inferred
from generic HTTP/3 support.

| Situation | Result |
| --- | --- |
| Disconnected, connecting, reconnecting, disconnecting, error, or ordinary executor-busy saves | Save; wait for a manual connection. |
| Confirmed Windows session; system-proxy switch or HTTP-off proxy cleanup while its executor is busy | Save; coalesce the latest proxy switch into one bounded, session-scoped follow-up. |
| Stable; congestion control only | Save; keep the session algorithm. |
| Stable; auto-connect only | Save; no runtime action. |
| Stable; hot fields | Save; run the existing frontend/platform operation. |
| Stable; cold fields | Save; one controlled reconnect. |
| Mixed congestion control and runtime edits | Apply the requested runtime fields; keep congestion control deferred. |
| Previously deferred settings exist | Leave them deferred unless explicitly submitted or required by a dependency. |
| Partial platform failure | Retain saved settings; invalidate unconfirmed runtime configuration. |
| Platform restoration pending | Report applying; never infer applied from request acceptance. |

The [shared planner](../crates/usque-core/src/network_settings.rs) owns these
rules. The [desktop adapter](../crates/usque-engine/src/network_settings.rs)
reserves an immediately available lifecycle executor before the short save
transaction. Ordinary busy-executor saves do not acquire an application queue
entry. The Windows system-proxy switch is a narrow exception: one worker waits
up to 30 seconds for the executor and applies only the latest proxy flag to the
same confirmed account and session. It never pulls in unrelated deferred
settings. Closing HTTP also prevents a pending switch from enabling the proxy;
when the executor is busy, this follow-up applies only the dependent proxy
cleanup while the HTTP setting remains subject to the normal deferred rule.
If a short runtime/state read is busy, the captured confirmed session permits
reservation, but execution must recheck its connection phase and identity.
Disconnect intent, account/session replacement, failed runtime confirmation,
or unhealthy transport cancels this follow-up. A timeout remains deferred;
an application failure remains a failure. Runtime execution rechecks session
identity and disconnect intent.

Disabling HTTP clears its dependent system-proxy flag through the frontend hot
update, preserving the other outputs and their underlying session. Combining
that edit with a cold transport, country or LAN change still requires reconnecting.
Custom `routing.rules` edits are hot for new flows during a stable session;
combining them with a TUN output change remains cold. Each request captures one
immutable revision. Existing TCP/CONNECT and active UDP targets retain their
path, and HTTP idle pools and DNS hints cannot cross revisions. See
[routing behavior](ROUTING.md) for flow lifetime and apply-failure semantics.

Automatic recovery uses the captured session profile. Manual connect and Retry
read saved settings. A cold application failure can attempt one runtime
restoration using the previous session, without changing the durable file.
Android keeps the confirmed recovery profile separate from an in-progress
settings target and confirms the target after native and platform completion.
Changing the active region, helper or access path, or revoking Mesh inbound,
retires the old automatic recovery target. A restarted Android service checks
the persisted selection again before admitting a saved recovery profile.
The previous owner remains protected from deletion until cleanup completes.

Android startup preferences, recovery records and per-app policy use separate
versioned files. Every read and field patch takes the same stable file lock;
writers sync a temporary file and atomically replace the data file. Old
preferences are imported once, and clearing persists an empty record to prevent
re-import. The per-app record keeps the legacy include flag and list beside
the mode, the bypass list and a fingerprint of the legacy fields. Older versions
read a bypass record as off; when a later legacy write changes those fields, the
stored mode is ignored instead of restoring a stale bypass. An unknown mode
fails closed. Per-app notifications retain the latest revision across service
binding. Boot reads the current active account and its current auto-connect
flag from the native catalogue after unlock, within a bounded receiver task.
The last connected profile remains exclusively a recovery input.

Connection and retry requests retain the intent that queued them. A later
disconnect invalidates unsent requests, including those waiting for process
startup, profile validation or Android service binding. Transport failures may
replay read-only queries, but never a mutation whose reply could have been lost.
Automatic startup waits for the saved catalogue, status and required capability
information; a failed catalogue load is retried. Identity completion reconnects
only while the original account and user intent still match, and closing its
dialog cancels that continuation. Windows event-pipe EOF is reported to Dart so
status polling remains available even when quality sampling is paused.

Clear All Data retires pending GUI reads and mutations before the native wipe.
It resets shared network settings, diagnostics, timeline, quality history and
update state, then opens a fresh event subscription. A failed wipe reloads
authoritative state and remains a failure. Windows resets the settings source
epoch and diagnostic session; a diagnostic worker is bound to its original
session ID so it cannot finish a later session. Android drains older settings
writes before acknowledging the stop, resets native settings and diagnostic
state, and releases the service binding after the local wipe.

Desktop reset checks the host catalogue and outstanding cloud operations
before stopping the session. It waits for platform recovery before replacing
the configuration or deleting credentials. A storage failure can leave
partial work after the configuration has been replaced. The Engine records
the affected account IDs before replacement and keeps the host index until
its tokens are removed. To finish interrupted cleanup, confirm Clear All Data
again. Startup and read-only receipt queries do not resume deletion. Each
Engine instance remembers up to 1,024 successful reset IDs. At capacity,
restart the Engine before issuing another reset with a new ID.

For a custom desktop configuration, the Engine keeps auxiliary files under
`<config>.usque-data` and downloaded rules under `<config>.usque-cache`.
When upgrading, keep the old directory accessible. The Engine imports only
referenced chain profiles, matching provider records, selected subscriptions
and applicable rule data. Check the imported subscription URLs before
re-enabling automatic refresh. Unrelated files and original shared copies
remain in place. Review any old copies before removing them manually.
`--validate-only` checks migrations in memory and never writes a backup.

On Linux and macOS, new encrypted profile records use an OS vault key for
the canonical data directory. Keep the directory at its original path.
Clearing one store retires its key and preserves the older per-user key
needed for legacy records and proxy recovery. A locked vault or an
authentication failure never triggers creation of a replacement key.

The updater holds file ownership through download, verification, publication
and cleanup. A late publication after reset is discarded before a later download
can reuse the same path. Stream, HTTP and file cleanup run independently; cleanup
errors cannot keep the operation busy or replace the primary failure. Native
package path, size, digest and signature validation are unchanged.

Android reserves a fresh application token and session generation before
dispatching persistence. Its lifecycle is idle, persisting, reconfiguring,
awaiting observation, then idle. Snapshots cannot finish an application while
persistence or the runtime reply is pending. Terminal paths release the whole
reservation, and late or duplicate callbacks cannot finish a newer save. Only
that application's controlled cold reconnect carries its token into the new
generation; unrelated session changes, disconnect, and destruction retire it.
Cancelling application does not withdraw an already durable save acknowledgement.

## Persistence and safety

[ConfigStore](../crates/usque-core/src/storage.rs) provides a short
read/modify/validate/atomic-save transaction under a stable sidecar file lock.
The lock is on the sidecar inode, not on the replaced JSON inode. Android's
legacy profile commands also use that lock; GEO downloads run outside it.
Desktop account commits preserve the latest network settings. Credential I/O,
network requests, runtime shutdown, and TUN operations stay outside the store
transaction.

Settings operation tracking does not add a configuration schema version. The
current [configuration schema](../crates/usque-core/src/config/mod.rs) is 32.
Schemas 19–23 retain bypass, endpoint, initial-identity, WARP DNS and Zero Trust
migration; schema 24 converts custom targets to routing rules; schema 25 adds
the shared TLS fingerprint (using Chrome 155 for missing settings and migration
from schema 24 while preserving explicit choices); schema 26 initializes older
settings without an IPv6 preset; schema 27 adds local connection scenes;
schema 28 adds the shared MASQUE connection count; schema 29 raises custom
routing limits to 4096 rules per kind / 384 KiB total; schema 30 adds
endpoint subscriptions and per-tier bindings. Schema 31 lets VPN Gate name a
country instead of a server. Schema 32 adds an optional device-wide
[group routing policy](GROUP_ROUTING.md) with its own monotonic revision.
Entering or leaving this mode changes the owner of the ingress and requires a
reconnect. Replacing rules or group exits while enabled uses an atomic traffic
policy update. See the
[migration implementation](../crates/usque-core/src/storage.rs).
Epochs, sequences, operation IDs, and network-settings application
state are in memory and do not create a durable operation log. Passwords are
removed from published profiles. This change does not relax Kill Switch, TUN retention,
Agent journal, privileged cleanup, or isolated-runner requirements.

## Verification

Shared policy cases are exercised in the core planner, desktop adapter, and
Android adapter tests. They cover transitional/busy saves, mixed deferred
fields, invalid masks, dependency normalization, concurrent persistence, and
partial runtime failure. Flutter and Binder tests cover acknowledgement
ordering, duplicate replies, lost replies, draft retention, and capability
gating. IPC tests pin the appended wire numbers and reject malformed framing.

Run the applicable matrix in [CONTRIBUTING](../CONTRIBUTING.md). The two
congestion-control visual fixtures use a confirmed saved/applied state pair;
their save bar now displays the unified deferred message in English and
Simplified Chinese, including the 200% TV text fixture. Existing failure
artifacts are not baseline inputs.

Real VPN lifecycle, WFP, route/DNS/system-proxy restoration, connected
uninstall, crash recovery, Android device lifecycle, and leak observation
require the isolated environments in [Contributing](../CONTRIBUTING.md#development-machines).
No MSI or release APK is part of this change.

### Review-fix validation, 2026-09-11

The operation-tracking fixes add Flutter cases for consecutive unknown saves,
independent acknowledgement, query warnings, stale replies, and an early
acknowledgement surviving a newer snapshot. Pure Kotlin tracker cases cover
snapshot interleaving, terminal cleanup, duplicate callbacks, cancellation,
and controlled session migration without starting JNI or a VPN service.
Test execution and protected-environment validation for these fixes were
recorded as `not_run` at the time. The historical results below do not validate these fixes.

### Workstation validation, 2026-09-08

The following commands completed successfully on Windows using Rust 1.97.1,
Flutter 3.44.7 (84fc5cbb223bc12f83d65b647ff8a56caf779ffd), the pinned Android
NDK/CMake, and Buf 1.72.0. Commands shown as `flutter` and `dart` used the SDK
resolved from Android local.properties, not a global installation.

From the repository root:

```powershell
cargo fmt --all --check
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2
& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy
buf lint
buf format --exit-code --diff
buf breaking --against '.git#ref=5a03d1b91528c1556f5160fe74b976f9fcf0f0ca' --against-config buf.yaml
```

The Buf reference is the inspected origin/main baseline for this worktree;
CI must still check the eventual PR target SHA. An intermediate Rust run
failed when an existing DNS loopback test could not bind a TCP port (Windows
10013); the complete helper test rerun passed without changing that test.

From apps/usque_gui:

```powershell
flutter pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test
flutter analyze --no-pub
flutter test --no-pub --reporter expanded
flutter build apk --debug --config-only --no-pub
& ../../tool/prepare_windows_plugin_junctions.ps1 -FlutterProject .
flutter build windows --release --no-pub
```

All 405 Flutter tests passed, including exact Windows bitmap comparisons.
The six review-fix regressions cover query/event recovery, stale replies,
out-of-order query failures, operation-specific durable confirmation, and a
confirmation event arriving before the save response times out.
The Windows GUI release build completed successfully without launching it.
The changed phone-light and TV-dark congestion fixtures were rendered and
visually reviewed in English and Chinese. The new save bar interaction test
covers both themes, both languages, 200% text, and keyboard focus/activation.

From apps/usque_gui/android:

```powershell
.\gradlew.bat --no-daemon :app:ktlintCheck :app:testDebugUnitTest :app:lintDebug
```

The Gradle checks also compiled debug JNI libraries for all three configured
ABIs. Those generated files remain outside version control. No release APK
was built or installed.

The frozen oracle passed `go mod verify` and `go test ./...` from oracle/go,
and `python tool/verify_oracle_archive.py` from the root (verified Python
3.12.14). The archived source was unchanged.
`python tool/check_repository_policy.py` and `git diff --check` also passed.

| Protected environment | Result |
| --- | --- |
| usque-snapshot-vm | not_run: no isolated snapshot/management channel supplied |
| usque-android-device | not_run: no dedicated device or isolated emulator supplied |
| usque-network-observer | not_run: no isolated observer supplied |
| usque-performance-lab | not_run: no controlled performance runner supplied |

These missing environments provide no lifecycle, cleanup, leak, or performance
pass. They do not block the compile-only workstation checks or change the
repository's optional protected-runner publication policy.

## Disable application QUIC / 禁用应用 QUIC

Open **Settings → Advanced network settings → Routing & protection**, change **Disable QUIC**,
then choose **Apply changes**. The default is off and the setting is shared by
all accounts. Resetting advanced settings turns it off in the draft. Older
engines without the capability disable the control and show an update notice.

打开 **设置 → 高级网络设置 → 路由与保护**，调整 **禁用 QUIC** 后点击 **应用修改**。
默认关闭，所有账号共用；重置高级设置会在草稿中关闭它。旧引擎不支持时，开关
不可操作并提示更新。稳定连接中单独应用此设置无需重连，现有 GEO 直连连接保持
可用；连接中、断开或执行器忙时，界面会显示已保存并延后生效。

HTTP/SOCKS5 chain exits apply this policy automatically at the final frontend.
While either exit is enabled, the control displays the effective enabled state
and is read-only with **Managed by this connection**. This does not overwrite
the manual preference or a pending manual draft; leaving these exits restores
the preference. Other chain protocols retain the manual policy.

HTTP/SOCKS5 链式出口会自动在最终出口启用此策略。启用这两类出口时，开关显示
已启用并只读，说明为“由当前连接自动管理”。原有手动偏好及未保存草稿均保留，
退出这两类出口后恢复；其他链式协议继续遵循手动设置。

The rule uses the same UDP destination-port 443 match as
[Bettbox](https://github.com/appshubcc/Bettbox/blob/deef948c7291aca75a5bc59bfc00badcb3907630/lib/state.dart#L972),
with Usque's GEO direct routing taking precedence. Direct UDP/443 remains
available for every configured GEO country. If a direct attempt falls back to
the tunnel, that fallback is filtered. Non-QUIC UDP on port 443 is also blocked;
QUIC on other ports is outside this setting. TCP/443, other UDP, and Usque's
own HTTP/3 transport are unaffected. Traffic excluded from Usque's capture is
outside the setting's scope.

此功能按 UDP 目标端口 443 匹配，并优先保留 GEO 直连。所有已配置地区的直连
QUIC 均不受拦截；直连失败后回退到隧道的 UDP/443 会被拦截。同端口的其他 UDP
协议也会受影响，其他端口的 QUIC 不在范围内。Usque 自身的 HTTP/3 传输不受影响。

Schema 16 adds `disable_quic`, defaulting to false when absent. The control
protocol appends `Profile.disable_quic` at field 21 and
`Capabilities.application_quic_blocking` at field 31. Android carries the same
fields over its existing JSON/Binder boundary.

`HotTrafficPolicy` changes a shared atomic policy in the current application
runtime. Existing TUN flows and SOCKS5 associations read it for subsequent
tunnel UDP/443 packets in both directions; direct replies are explicitly
exempt. Fragment associations retain their port classification, and unknown
non-initial fragments remain unattributed and are dropped. This does not
retract packets already handed to the transport before the update.

The pure policy update preserves session identity, listeners, TUN attachment,
GEO sockets, and platform leases. Other edits in the same submission keep
their existing application classification. Only successful application updates
the confirmed recovery profile. VPN Gate applies the policy at the final
application frontend; L4 retains its existing UDP limitations. There are no
new packet logs, DNS probes, firewall rules, or persistent traffic records.

The stream TUN bridge shares one 32-errors-per-second ICMP budget across its
packet pump and all UDP workers. Rejections, unsupported associations and
definite relay failures can provide feedback without waiting for a silent UDP
timeout. Error quotes are bounded and charged to the existing admission budget;
normal cancellation discards them without generating errors. A blocked QUIC
source does not allocate a UDP worker or consume a shared TCP slot, and blocked
destinations do not consume UDP target slots. This does not infer end-to-end UDP
availability from a successful send or add a blackhole probe.

Regression tests use fake engines, in-memory packet channels, and loopback
UDP endpoints. Real VPN lifecycle and external leak validation still require
the isolated environments described above.

### QUIC workstation validation, 2026-09-17

These results describe the uncommitted QUIC working tree based on
`a89caa1b7b3085594995f0c8481258cf8e0a7870`; they do not identify an immutable
release candidate. Rust 1.97.1, Flutter 3.44.7 at the CI-pinned commit, Buf
1.72.0, and the pinned Android NDK/CMake were used. The local Flutter SDK
selection was temporarily changed for validation and restored afterward.

From the repository root:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | 1,140 passed; 5 existing ignored tests |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | passed; compile only |
| `& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | passed |
| `buf lint` | passed |
| `buf format --exit-code --diff` | passed |
| `buf breaking --against '.git#ref=a89caa1b7b3085594995f0c8481258cf8e0a7870' --against-config buf.yaml` | passed; CI still checks its PR target |
| `python tool/check_repository_policy.py` | passed |
| `git diff --check` | passed |
| `pwsh -NoProfile -File tool/check_source.ps1` | failed: local software restriction policy blocked PSScriptAnalyzer 1.25.0 format-data import |

The aggregate ran in the helper-initialized native environment. Its Rust,
Dart, Flutter, Kotlin and Ruff stages passed before the module-import failure.
PSScriptAnalyzer did not run; no local policy or check was weakened. Buf was
run separately and passed.

From `apps/usque_gui`, using the verified SDK's `flutter` and `dart`:

| Command | Result |
| --- | --- |
| `flutter pub get --enforce-lockfile` | passed |
| `dart format --output=none --set-exit-if-changed lib test` | passed |
| `flutter analyze --no-pub` | passed |
| `flutter test --no-pub` | 524 passed |
| `flutter test --no-pub --tags golden` | 42 passed, including the final QUIC phone/TV fixtures |
| `& ../../tool/prepare_windows_plugin_junctions.ps1 -FlutterProject .` | passed |
| `flutter build windows --release --no-pub` | passed; compile only |
| `flutter build apk --debug --config-only --no-pub` | passed; configuration only |

The two new QUIC goldens were generated on Windows with the pinned SDK and
visually reviewed, including Chinese dark mode at 200% text. Existing screenshot
baselines were not regenerated. The widget cases cover Enter/Space activation,
the exact `disable_quic` edit mask, failed-save draft retention and unsupported
engines. Transport cases cover both address families, live GEO sockets,
fallback filtering, existing tunnel flows, and reused fragment identifiers.

From `apps/usque_gui/android`:

| Command | Result |
| --- | --- |
| `.\gradlew.bat --no-daemon :app:ktlintCheck` | passed |
| `.\gradlew.bat --no-daemon :app:testDebugUnitTest :app:lintDebug` | 200 unit tests passed; lint passed; debug JNI compiled for all three ABIs |

Snapshot-VM, dedicated Android-device, external network-observer and
performance-lab validation: **not_run** (no isolated environments supplied).
No MSI, release APK, installation, live VPN session, or publication was part
of this validation.

## Custom VPN bypass settings

`bypass_domains` is a shared network field, defaults to an empty list, and uses
canonical IDNA domain suffixes. Schema 19 preserves earlier CIDRs and country
selections. Profile protobuf field 23 carries domains; capability field 41
(`custom_bypass`) gates custom target editing in Flutter. Existing CIDRs retain
field 10 (`split_exclusions`) and Android JSON key `bypass_cidrs`.

The page patches country selection, address exclusions and domains together;
validation failure saves none of them. Core validates domain syntax and bounds,
normalizes domain/network duplicates and retains VPN DNS exclusion checks.

Domain names may contain up to 253 Unicode code points before IDNA normalization,
excluding one optional trailing dot. Core also enforces the normalized ASCII DNS
name and label bounds. Android checks the same input length separately from its
CIDR parser, so valid long names, Unicode names and trailing-dot input can reach
the shared validator during connection and reconfiguration. Its early parser
does not implement a separate IDNA policy or change the existing CIDR limit.

Legacy bypass-field changes require the existing cold-reconfigure path. Current
custom rules use the hot revision mechanism described under [Routing and Ads](#routing-and-ads) below. Internal Split DNS is prepared
for TUN sessions independently of the GEO cache. The direct
policy also evaluates explicit address rules at HTTP/SOCKS5 IP targets. The
Windows exact-target leases and Android protected sockets are unchanged; failed
GEO loading cannot be masked by a custom-rule hit. DNS hints remain bounded,
non-persistent, TTL-limited and scoped to the current network and rule revision.

No new logs contain custom domains or target addresses. VPN cleanup and leak
prevention are tested in the isolated environments in CONTRIBUTING.md.

## Protected Windows operation replacement

The internal Agent capability `protected_tunnel_replacement` supports changing
an operation while its applied Kill Switch is enabled. `ReplaceTunnel` checks
the authenticated owner, device lease and journal generation, then installs a
persistent WFP guard before restoring the old operation and preparing the new
one. The guard has its own provider and sublayer. Ordinary journals use schema
7 and retain the replacement record introduced in schema 5 outside ordinary
cleanup steps. A [staged secondary adapter](windows-lifecycle.md#restricted-device-recovery)
requires schema 8. A [Windows application session](DESKTOP_PER_APP.md)
uses schema 9 on the primary adapter. Either blocks replacement until
retirement. Lists and session consent are separate from network settings.
Compatible schemas 2–6 migrate conservatively without inventing replacement or
preset authorization; older Agents reject newer journal schemas.

The bridge preserves the intersection of the old and requested static LAN/CIDR
bypasses. Retargeting a failed replacement can only narrow that bridge's existing
exceptions. Exact Engine bootstrap targets remain available, including bounded
automatic endpoint leases mirrored into both WFP sublayers. A standalone
WARP target keeps its known address assignment under the bridge. Region
helpers use the same scoped grants as at first connection. Only a long-lived
chain defers network configuration to negotiate its final assignment. The bridge grants
no general application, business-flow or TUN-interface exemption. Saved bypass
and Kill Switch preferences are unchanged; the complete requested policy takes
effect after the target is committed.

`CommitTunnel` verifies target packet attachment and native network protection
before removing the bridge. Failed preparation and ordinary rollback, recovery
or lease expiry cannot remove it. The Engine must keep new business admission
closed until commit succeeds or an authenticated state query confirms completion.
`AbortReplacement` is the explicit-disconnect path. Both commit and abort retain
enough journal state to recover a crash between native guard removal and the
completion write. A changed retry uses a fresh target operation and an exact
current generation; a matching retry accepts refreshed process/device ownership.

Malformed or unsupported journals never trigger automatic WFP removal: the old
operation may still be the only protection before the bridge installation.
Explicit elevated recovery and emergency removal remain the release boundary.
An older Agent must reject the new capability/schema rather than silently use
an unprotected disconnect/reconnect sequence.

Fake-backend lifecycle and pure WFP-rule tests exercise ordering, ownership,
retargeting, readback and persistence failures without changing host networking.
Native filter arbitration, retaining an automatic endpoint's normal permit while
commit removes its guard mirror, atomic retarget rollback, and independently
observed IPv4/IPv6 traffic require isolated Windows and network-observer runners;
these checks are **not_run** on the development machine.

The Engine retains a failed HTTP/SOCKS VPN owner while its applied Kill Switch
is on. It stops final admission and packet forwarding without calling ordinary
disconnect or dropping the Agent lease. Retry rebuilds a stopped WARP® runtime;
changing accounts or settings that need a new transaction uses the protected
replacement capability. Live HTTP/SOCKS VPN sessions also use this handoff with
Kill Switch off: that preference controls terminal-failure cleanup, not a gap
between two running connections. A saved preference alone cannot release the old policy.
Explicit Disconnect remains the release action, and terminal failures with an
applied disabled Kill Switch may restore ordinary networking after safe cleanup.
Selecting a proxy-only account explicitly removes VPN capture; its owned native
cleanup must finish before that account's local proxy startup can proceed.

Protected startup reuses verified numeric registration API candidates, or
refreshes the fixed control host through a still-running WARP network. It never
temporarily enables system DNS to make a guarded retry succeed. Unknown RPC
outcomes are reconciled against the authenticated Agent replacement status;
older Agents without this capability keep their existing protection and return
an update-required error rather than disconnecting first.

Explicit Disconnect keeps its exact runtime cleanup owner until native cleanup
is confirmed. A failed cleanup remains retryable through Disconnect and prevents
a new session from bypassing unfinished restoration. A lost replacement-abort
reply is accepted as complete only after the authenticated Agent reports that
same target aborted and all ordinary state clean; unrelated operations and
unknown state never authorize removal of another session's protection.

## Routing and Ads

Schema 24 stores custom DIRECT/REJECT/PROXY rules and the Ads preference in the
shared `routing` field. Rule-only changes apply to new flows in the current
stable session without replacing the transport; Ads switches and validated Ads
updates also apply to new requests. Legacy `split_exclusions` and `bypass_domains`
are import-only compatibility fields and cannot be edited by settings patches.
See [routing and Ads](ROUTING.md) for priority, migration and visibility limits.

## Endpoint subscriptions and Schema 30

Schema 30 adds append-only `endpoint.subscription_id` (`EndpointSettings` protobuf
field `7`, mutually exclusive with `endpoint.preset_region`) alongside separate
per-tier references (`network.consumer_tier_subscriptions.{free,plus}` and
`account.zero_trust_subscription_id`), keeping full endpoint inventories in a locked
sidecar file (`endpoint_subscriptions.json`). Switching accounts preserves each
tier's active subscription without leaking endpoints across tiers, and unverified
Consumer accounts fail closed without activating Free or WARP+ subscriptions.

Capabilities flags `60..63` (`endpoint_subscriptions`,
`endpoint_subscription_domain_endpoints`, `endpoint_subscription_probe`, and
`endpoint_subscription_connected_tun_probe`), control RPC tags `54`/`30`, and probe
progress event tag `26` gate UI controls and operations. On desktop TUN, domain
candidates and bounded in-memory MASQUE probe leases require Agent capabilities
`23..24` (`dynamic_hostname_endpoint_leases` and `connected_endpoint_probe_leases`);
missing capabilities fail closed instead of opening unguarded traffic. See
[Endpoint subscriptions](ENDPOINT_SUBSCRIPTIONS.md) for parser, probe, and
isolated-validation contracts.

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
