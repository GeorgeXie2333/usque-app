# Chain proxy / 链式代理

Open **Proxy → Chain proxy**. The page switch comes first, then **Current
connection**, then the source selector. Its seven choices are grouped by who
provides the exit and always use this order:

- **Your configurations**: **OpenVPN**, **WireGuard**, **HTTP**, **SOCKS5**
- **Services**: **Proton VPN**, **WARP® via WireGuard**, **VPN Gate**

The source names remain English in every locale; the group names are
translated. On phones and other layouts with less than 600 logical pixels of
content width, the source heading stays above a compact selector showing the
current source. Tap it to open a bottom sheet with the same groups, then choose
a source to close the sheet and show its configuration. The selector keeps the
existing selected choice's size. Wider layouts show each group on its own row,
with the group names in one column, wrapping normally and stacking at large
text. A source the running engine cannot provide is shown disabled with its
reason. Each source has its own icon; HTTP and SOCKS5 no longer share VPN
Gate's globe. One exit is enabled at a time:
`Application → WARP → selected chain exit → Internet`. System VPN, SOCKS5 and
HTTP share the final exit while retaining their own protocol capabilities;
HTTP CONNECT does not gain UDP support. Explicit direct rules still apply.

打开 **代理 → 链式代理**，总开关在最上方，其下依次为“当前连接”和出口来源。
七个来源按提供方分为两组，顺序固定：**自有配置**（**OpenVPN**、**WireGuard**、
**HTTP**、**SOCKS5**）和**服务**（**Proton VPN**、**WARP via WireGuard**、
**VPN Gate**）。来源名称保持英文，分组名称随语言翻译。手机和内容宽度小于
600 逻辑像素的窄屏上，“出口来源”标题独占一行，下方选择框显示当前来源，大小与
原来的选中标签一致。点击选择框打开按同样分组排列的底部列表，选中来源后列表
自动收起并显示对应配置。宽屏每组一行，组名对齐在同一列，选项通常横向排列并
自动换行，大字号时竖排；不可用的来源会禁用并说明原因。每个来源都有独立图标，
HTTP 和 SOCKS5 不再与 VPN Gate 共用地球图标。每次启用一个出口，系统 VPN、SOCKS5 和 HTTP 共用最终出口，
各入口保留自身协议能力，显式直连规则继续生效。

All sources share the page heading, enable switch, **Current connection** section
and apply bar. The current connection sits directly under the switch and always
describes the running exit, even while browsing a different source. Below the
source selector, custom sources provide import and paste actions with saved
configurations; VPN Gate provides refresh, country and favorite filters with
public nodes. Selection rows use the same radio controls and markers: the
configuration used by the running session shows its state (**Current
connection**, **Connecting** or **Connection failed**), and **Saved selection**
appears unless that session is connected or connecting with it. A failed
session never reads as connected. VPN Gate observations remain labeled as
remote data. The apply bar appears with the first edit, while saving, or when a
result or unconfirmed status needs reporting; otherwise it stays hidden.

七种来源共用页头、总开关、“当前连接”和底部应用栏。“当前连接”紧跟总开关，
切换来源浏览时仍显示正在使用的出口。来源选择下方的内容随来源变化：
OpenVPN／WireGuard 提供导入、粘贴和已保存配置，VPN Gate 提供刷新、国家／地区
筛选、收藏和公共节点。两类列表使用相同的单选控件和标记：运行中会话使用的配置
显示其状态（“当前连接”“连接中”或“连接失败”），会话已连接或正在连接时不再
重复显示“已保存的选择”；连接失败不会显示为已连接。VPN Gate 的远端观测说明
保持可见。底栏在首次修改、保存中或需要报告结果／未确认状态时出现，其余时间
隐藏。

The **Current connection** section describes what the running session covers,
based on its actual state. Proxy-only sessions cover only apps that use the
local proxies, even after a failure; VPN sessions still honor explicit direct
and per-app rules. If a VPN session fails while the Kill Switch is off, the
section warns that apps may use the normal network. Saved changes and drafts
appear only after they are applied, and anything Usque cannot confirm is shown
as unknown. Android advice about system blocking is conditional, because Usque
cannot always tell whether Lockdown is on. A SOCKS5 server accepting a UDP
association does not mean UDP works end to end.

On **Home**, the exit row under the connection status names the chain exit and
opens a picker with saved configurations and VPN Gate countries. Choosing one
turns the chain on; choosing a WARP exit turns it off and keeps its settings.
The connection heading identifies the current step during startup
and recovery. **WARP connection failed** means Usque could not establish or
restore WARP. Check the network and WARP endpoint. **Proxy node connection
failed** means WARP was established for that attempt. Check the selected node
and any authentication or certificate advice in the banner. The session may
already have closed. If the failed step is unknown, Home shows **Connection
failed** and you can start diagnostics from the banner.

链式代理编辑页的“当前连接”根据实际运行状态说明当前会话的覆盖范围：仅代理会话
（包括失败后）只接管使用本地代理的应用；VPN 会话继续遵守显式直连与分应用规则。
VPN 会话失败且 Kill Switch 未开启时，会提示应用可能改走普通网络。已保存的修改和
草稿在应用后才会显示；无法确认的状态显示为未知。Usque 无法总是判断 Lockdown 是否
开启，因此 Android 系统阻断建议使用条件式说明。SOCKS5 服务器接受 UDP 关联，不代表
端到端 UDP 可用。

**首页**连接状态下的出口行显示当前链式出口，点开后可直接选择已保存的配置或
VPN Gate 国家。选择后即启用链式代理；改选 WARP 出口会关闭链式代理并保留其设置。
连接和重连时，标题显示正在处理的步骤。若显示 **WARP 连接失败**，请检查
网络和 WARP 端点。若显示**代理节点连接失败**，说明本次尝试已成功建立 WARP，
请检查所选节点，并按提示核对登录信息或证书。此时整条连接可能已经关闭。
无法确定失败环节时，首页显示**连接失败**，可从错误提示启动诊断。

WARP via WireGuard supports generated/imported configurations and editable
endpoints. See [WARP via WireGuard](WARP_WIREGUARD.md).

WARP via WireGuard 支持生成／导入配置和编辑端点，详见
[使用指南](WARP_WIREGUARD.md)。

Proton VPN provides guest/account setup, a manual official verification window,
searchable logical-server selection, account removal and encrypted session storage. See the
[Proton VPN guide](PROTON_VPN.md) for setup, renewal and current validation limits.
Account management and the verification WebView follow the system network and
applicable VPN without starting WARP. Connection preparation and its runtime
certificate/session recovery use the already established WARP stack, including
DNS, while application traffic waits for Proton authorization. Live native
authentication and the complete Proton tunnel have not been validated.

Proton VPN 提供游客／账号准备、官方窗口人工验证、可搜索的逻辑节点选择、账号移除和加密会话存储，
详见 [Proton VPN 指南](PROTON_VPN.md)。账号管理和验证码 WebView 遵循系统网络及
适用的 VPN，不自行启动 WARP。连接准备及运行中的证书／会话恢复通过已建立的
WARP 内部栈，DNS 也经由 WARP；应用流量仍等待 Proton 授权。
原生实网认证和完整 Proton 隧道仍未完成验证。

## Import, select and apply / 导入、选用与应用

Choose a custom source, then **Import file** or **Paste configuration**. Use
UTF-8 text up to 128 KiB. Windows opens its native multi-file picker; Android uses the
system multi-document provider. Select up to 128 files from the current source
at once; the library still holds at most 128 configurations. Android TV devices without a document provider can
use pasted text. Usque reads the document once and does not retain a dependency
on its path or document-provider permissions. An imported file is checked as
soon as the dialog opens; pasted text is checked automatically once typing
pauses, and **Check configuration** remains available. Editing the text during a
check discards that result and checks the new text.
For multiple files, a batch list automatically checks every file offline and
shows ready, incomplete, failed and saved counts. Expand an entry to review its
details, change its name or supply its individual credentials. File imports default
to the filename without its final extension. Incorrect encoding, empty
or oversized files, unsupported configurations and source mismatches are reported
per file; validation does not test connectivity. **Import valid items** saves
only entries that passed validation and have the required name and credentials.
You can complete remaining entries and save them afterward. Already imported
entries are not submitted again. Canceling the initial check saves nothing.

Saving keeps successful entries even if another fails. If communication is
interrupted, further saves stop: close the dialog and inspect the library before
importing again, because the interrupted entry may already have been saved.
Files with identical names or content create separate entries; they do not
replace existing configurations.
Text that structurally belongs to the other source is reported before the
engine runs. **Switch to WireGuard** (or **OpenVPN**) moves the same text, or
the same file, to the matching source and checks it there.

The check displays the endpoint, transport, IP version, addresses, DNS,
AllowedIPs and MTU where available. OpenVPN addresses and DNS may be negotiated
by the server. Single-file imports also default to the filename without its final
extension; pasted configurations default to the endpoint host. Supply the requested
username, password or encrypted private-key password and **Save configuration**.
Errors identify a field and line without reproducing configuration values.
**Save configuration** only adds it to the library. **Save and select** also
selects it as an unapplied draft and turns on the page switch in that draft;
neither starts a connection.

Select a saved configuration, then apply from the action bar. Selecting while
the page switch is off also turns the switch on in the draft. The list marks
the saved selection, the configuration used by the current connection, and
configurations marked **Not available with L4**. Each configuration's menu opens
its **Technical details**; the selected configuration's menu also offers
**Clear selection**. The action bar names the pending
selection and states why a draft cannot be applied yet; while connected, its
button reads **Apply and reconnect**. A disconnected connection stays
disconnected; an active connection applies the new exit using the existing
connection workflow. Switching sources is browsing, not editing: it never asks
to discard anything, and a selection made under one source is still there when
you return to it until settings are applied. Navigating away asks before
discarding an unapplied draft. **Current connection** shows the live state,
the endpoint being tried and the connected endpoint, and explains failures and
missing DNS inline.

Use the configuration's menu to rename it or update OpenVPN credentials. Import
again to replace configuration content. Credential changes are used on the next
connection; they do not silently reconnect the current one. A configuration that
is selected, saved, or used by the current connection cannot be deleted; its
menu keeps **Delete** visible but disabled, with the reason beneath it. Imports are device-wide, independent
of the selected WARP account.

选择自定义来源后，可导入文件或粘贴配置。两种入口共用 Rust 校验流程，限制为
每个文件 128 KiB UTF-8 文本。Windows 和 Android 均支持多选，每次最多选择
128 个当前来源的文件，配置库总量仍限制为 128 条。TV 没有系统文件选择器时请粘贴文本。
单文件沿用原有对话框；多文件自动逐项离线预检，显示可导入、待补充、失败和已保存数量。
展开项目可检查详情、修改名称并逐项填写凭据，默认名称为去掉最后一个后缀的文件名。
空文件、超限、编码错误、来源不符或不受支持的配置逐项报错，不进行连通性探测。
点击**导入合格项**仅保存校验通过且名称与凭据齐全的项目；其余项目可补充后继续保存，
已导入项目不会再次提交。预检期间取消不会保存配置。
保存失败不回滚其他成功项；通信中断则停止后续提交，请关闭并核对配置库后再导入，
因为中断的项目可能已经保存。同名或相同内容仍作为独立新配置导入，不覆盖已有配置。
导入文件后立即检查；
粘贴文本在停止输入后自动检查，也可点击**检查配置**；检查期间继续修改会丢弃旧结果并
重新检查。粘贴到错误来源的配置会在调用引擎前得到提示，点击“切换到 WireGuard”
（或 OpenVPN）即可把同一段文本或文件带到对应来源并重新检查。
检查后补充认证信息、命名（单文件导入默认使用不含后缀的文件名，粘贴导入默认使用
服务器主机名）。**保存配置**只加入配置库；**保存并选用**还会把它设为待应用的
选择并在草稿中打开总开关，两者都不会自动连接。选择配置后在底栏应用；总开关
关闭时选择配置也会在草稿中打开总开关。列表会标记已保存的选择、
当前连接使用的配置以及标记为**不支持 L4** 的配置；配置菜单中的“技术详情”
显示详细信息，所选配置的菜单还提供“清除选择”。
底栏说明待应用的选择及暂时不能应用的原因；已连接时按钮为**应用并重新连接**。
切换出口来源只是浏览，不会弹出“放弃未应用的修改”提示；在某个来源下做出的
选择会保留到切回时，直到应用为止。只有离开页面才会询问是否放弃未应用的修改。
重命名和更新认证信息使用配置菜单；内容变化请重新导入。被选中、已保存或
当前连接使用的配置不能删除，菜单中的“删除”保持可见但不可用，并在下方说明原因。
切换 WARP 账号不会丢失导入配置库。

VPN Gate uses the same **Apply changes** and **Apply and reconnect** actions.
Preparing a node configuration shows progress and **Cancel** in the apply bar;
failed preparation or application keeps the requested selection available for
review and retry. Refresh sits beside the available-server heading, above the
list's collection time.

VPN Gate 同样使用“应用修改”和“应用并重新连接”。准备节点配置时，应用栏显示
进度及“取消”；准备或应用失败后，保留待应用的选择供检查和重试。刷新操作位于
“可选服务器”标题旁，下方显示列表采集时间。

## HTTP and SOCKS5 exits / HTTP 与 SOCKS5 出口

Choose **HTTP** or **SOCKS5**, then **Add proxy**. Enter a name, server hostname
or IPv4/IPv6 address and port (HTTP defaults to 8080, SOCKS5 to 1080). Enable
username/password authentication when required. HTTP uses Basic authentication;
SOCKS5 uses RFC 1929. The server field accepts an address, not a URL or embedded
credentials. Expand **DNS** to choose its transport. Optional TCP DNS entries are
numeric IP addresses, separated by spaces, commas or newlines. Blank entries use
the automatic or inherited resolver policy described below.

Use **Save and select**, or save and then select the configuration, and apply.
Saving alone does not select or connect. Rename and credential changes retain the existing
selection; credentials take effect on the next connection. Add a replacement
configuration to change the server, DNS or authentication mode.

HTTP means HTTP/1.1 CONNECT, not a TLS connection to the proxy. HTTPS application
traffic retains its own end-to-end TLS. HTTP Basic and SOCKS5 passwords are not
encrypted by those proxy protocols on the WARP-to-proxy leg. Credentials remain
encrypted at rest and are excluded from settings, summaries and diagnostics.

Applications using the local HTTP proxy can also target IPv6 literals. Keep
the brackets in CONNECT authorities and URLs, for example `[2001:db8::1]:443`
and `http://[2001:db8::1]/`.

Some proxies accept an IPv6 CONNECT but cannot deliver the traffic. In VPN
mode, Usque therefore forwards only IPv4 through HTTP and SOCKS5 exits. Split
DNS returns an empty successful AAAA answer (NODATA) when no IPv6 destination
is usable. Address-based DIRECT rules can still match a resolved IPv6 address.
The TUN rejects IPv6 TCP and UDP traffic bound for the proxy with rate-limited
TCP resets and ICMPv6 unreachable replies.

Android assigns only IPv4 to the VPN and retains both capture routes. Desktop
systems keep the IPv6 interface address so DIRECT traffic can reach the routing
rules. Local HTTP and SOCKS5 clients can still request IPv6 literals.

HTTP and SOCKS5 exits automatically prefer TCP for web traffic by blocking
application UDP/443 on the proxy path. The existing QUIC control shows that it
is managed by the current connection; the saved manual preference is retained
and takes effect again after leaving these exits. Direct traffic, DNS conversion,
other UDP ports and Usque's own HTTP/3 transport keep their existing behavior.
TUN clients receive rate-limited ICMP errors for rejected datagrams and definite
relay failures. Local SOCKS5 clients retain DNS-only associations and use their
own fallback behavior; SOCKS5 has no per-datagram error reply.

Both exits carry TCP with H3, H2 and L4. SOCKS5 additionally uses UDP ASSOCIATE
with H3/H2 when the server accepts it. L4 remains TCP-only for these exits.
HTTP CONNECT does not carry ordinary UDP. Unsupported proxied UDP is rejected;
there is no WARP-only or physical-network fallback. Existing explicit direct
rules remain applicable. SOCKS fragmentation is unsupported; relay packets,
including the SOCKS header, are limited to 16336 bytes. TUN replies must fit its
MTU; IP options, IP fragments, IPv6 extension headers and remote ICMP Echo retain
the stream bridge's existing restrictions.

While connected, **Current connection** lists **TCP forwarding** and **UDP**.
**Connected** confirms proxy endpoint reachability (and SOCKS authentication).
**TCP forwarding: Verified** requires a successful real CONNECT. **UDP:
Association accepted** confirms the final SOCKS5 server's acceptance of UDP
ASSOCIATE, not end-to-end delivery. A local DNS-only association does not change that status. Individual
target failures affect that flow; authentication failure closes the chain.

An ASSOCIATE timeout leaves UDP capability unknown, and a server that accepts
the association can still silently drop datagrams. Neither case triggers a
direct or WARP-only fallback. Explicit GEO, LAN/CIDR and Android app
bypasses remain intentional exceptions. In proxy-only mode, only traffic sent
to Usque's local listeners is covered; applications that bypass those listeners
are outside the proxy's protection.

VPN protection covers captured traffic from the moment native blocking is
installed, throughout the HTTP/SOCKS session and its protected handoffs.
Explicit direct and app-exclusion rules remain outside that scope. Usque does
not change the local interface addresses that WebRTC and similar browser APIs
can expose to websites, so a page may still see addresses other than the
proxy's.

HTTP/SOCKS5 exits resolve names through the final proxy. With **Automatic**,
apps using Usque's local HTTP or SOCKS5 listener pass their hostnames straight
to the final proxy as the CONNECT authority or SOCKS5 domain address, and the
proxy resolves them, as other proxy clients do. Some proxies accept only named
targets, and this also avoids several nested round trips before each
connection. IP-based routing rules still resolve the name first. TUN traffic,
the queries listed below and explicit DNS choices use the method in
**Add proxy → DNS**:

| Choice | What it does |
| --- | --- |
| **Automatic (DoH by default)** | Local proxy clients' hostnames go to the final proxy. Other lookups use Cloudflare® DoH at `cloudflare-dns.com/dns-query` through the final proxy, with verified TLS and fixed bootstrap IPs. Custom chain DNS or non-default inherited DNS makes it use TCP DNS instead. |
| **Encrypted DNS · Cloudflare** | Always resolves locally with that Cloudflare DoH resolver, including names from local proxy clients. |
| **DNS over TCP** | Always resolves locally, sending DNS over TCP to the numeric servers you enter, or to the inherited servers when the list is empty. |

Usque chooses the DNS transport before filtering server addresses. The default
DoH resolver uses IPv4 bootstrap addresses through the proxy. DoH failure never
switches to plaintext DNS or another exit. Switching choices keeps your custom
server list as a draft. Saving DoH does not submit it.

With the built-in IPv4 and IPv6 pair in the inherited settings, **Automatic**
still selects DoH. Choose **DNS over TCP** explicitly to use TCP with those
servers. Other exits keep their own DNS settings. Older Engines support TCP only.

For TCP DNS, Usque uses the IPv4 servers in the chain settings. If the list is
empty or contains only IPv6 servers, it uses the profile's IPv4 DNS servers
through the same proxy. If neither list has an IPv4 server, resolution fails.

The proxy server's own hostname is resolved separately inside WARP. Usque can
start dialing as soon as one address family is usable. If IPv6 arrives first
and IPv4 is still pending, Usque allows up to 25 ms for an IPv4 answer when
the deadline permits. A late IPv4 answer can race a pending IPv6 connection
immediately. A WARP reconnect discards unfinished lookups and dials. Numeric
server addresses skip DNS.

When an app chooses its own DNS server, Usque sends permitted UDP/53 queries
from the TUN or local SOCKS5 listener over TCP to that server through the final
proxy. The TUN requires an IPv4 server. This works even when the proxy cannot
carry ordinary UDP. If the proxy refuses port 53, the query fails without
switching to DoH or physical DNS.

The Proxy page no longer offers a DNS mode. Older configurations that already
send hostnames to the final proxy keep doing so for local HTTP/SOCKS clients,
including with an explicit chain DNS choice; older Local or System modes keep
their behavior. TUN traffic arrives as IP packets, so it cannot use that method. If a later exit
or connection-mode change no longer supports it, applying that change switches
proxy DNS to remote resolution through the current exit and keeps the other
saved DNS values.

Timing details: configured TCP DNS and DoH race at most two complete queries,
starting the backup after 250 ms, within a four-second total deadline. Each DoH
attempt may use that whole deadline, because it includes the proxy's TCP
handshake, authentication and CONNECT before TLS/HTTP setup. SERVFAIL and REFUSED try the
backup; a valid NXDOMAIN/NODATA answer is final. An expired TCP query counts as
a timeout even if the race cancels it first; a loser cancelled before its
deadline does not. Session or network changes cancel outstanding queries and
clear pooled connections. Upstream UDP association starts only when ordinary
UDP arrives, so its refusal or timeout never blocks the DNS relay.

选择 **HTTP** 或 **SOCKS5**，点击**添加代理**，填写名称、服务器域名或 IPv4/IPv6
地址和端口；默认端口分别为 8080、1080。按需启用用户名／密码认证。地址栏不接受
URL 或嵌入凭据。展开 **DNS** 可选择传输方式；可选的 TCP DNS 填写数值 IP，以空格、
逗号或换行分隔，留空时按下述自动或继承策略解析。点击**保存并选用**（或保存后
再选择）并应用；仅保存不会选用或连接。修改凭据在下次连接
生效；修改服务器、DNS 或认证模式时新增替代配置。

使用本地 HTTP 代理的应用也可访问 IPv6 地址；CONNECT 目标及网址保留方括号，
例如 `[2001:db8::1]:443` 和 `http://[2001:db8::1]/`。

有些代理会接受 IPv6 CONNECT，却无法转发 IPv6 流量。因此在 VPN 模式下，
Usque 仅通过 HTTP 和 SOCKS5 出口转发 IPv4。分流 DNS 在没有可用 IPv6
目标时，为 AAAA 查询返回成功的空应答（NODATA）。解析出的 IPv6 地址仍可
匹配直连规则。TUN 对需要经代理转发的 IPv6 TCP 和 UDP 流量分别返回
TCP 重置和 ICMPv6 不可达应答，并限制应答速率。

Android 只为 VPN 分配 IPv4 地址，同时保留双栈捕获路由。桌面系统保留 IPv6
接口地址，让直连流量仍能进入分流逻辑。本地 HTTP 与 SOCKS5 客户端仍可
请求 IPv6 字面量。

HTTP 与 SOCKS5 出口会自动让网页优先使用 TCP，拦截代理路径上的应用 UDP/443。
现有开关显示“由当前连接自动管理”，保留原手动设置，退出这两类出口后恢复原设置。
直连流量、DNS 转换、其他 UDP 端口及 Usque 自身的 HTTP/3 传输保持原有行为。
TUN 会对拒绝的数据报和明确的转发失败返回限速的 ICMP 错误；本地 SOCKS5 仍保留
仅供 DNS 的关联，由客户端自行决定回退方式，SOCKS5 无法逐数据报回复错误。

两种出口在 H3/H2/L4 下均支持 TCP；SOCKS5 在 H3/H2 下可按需使用服务器提供的 UDP
关联。HTTP 及 L4 下的普通代理 UDP 不可用，失败不会退回仅 WARP 或物理直连。
连接后“当前连接”分别列出“TCP 转发”和 UDP 状态。“已连接”不代表目标转发已验证；
实际 CONNECT 成功后“TCP 转发”才显示“已验证”。
最终 SOCKS5 服务器接受 UDP 关联不等于已验证端到端数据可达；本地仅供 DNS 的关联
不会改变出口 UDP 状态。仅支持 FRAG=0，含 SOCKS 头的 relay 包
上限为 16336 字节；TUN 回包须符合 MTU，原有 IP 包限制继续适用。

UDP 关联超时后，能力状态仍为未知；服务器接受关联后也可能静默丢包。这两种情况
都不会触发直连或仅 WARP 回退。
显式 GEO、LAN/CIDR 及 Android 应用旁路仍是用户指定的例外。仅代理模式只覆盖
发送到 Usque 本地监听器的流量，未使用这些监听器的应用流量不在代理保护范围内。

VPN 防护从原生阻断成功安装开始，覆盖 HTTP/SOCKS 会话及其受保护交接期间接管的
流量。显式直连和应用排除不属于这一范围。Usque 不会修改浏览器通过 WebRTC 等接口
暴露给网页的本机网卡地址，因此网页仍可能看到代理出口以外的地址。

HTTP/SOCKS5 出口通过最终代理解析域名。选择**自动**时，使用 Usque 本地 HTTP 或
SOCKS5 监听器的应用会把域名直接交给最终代理（CONNECT 目标或 SOCKS5 域名地址），
由代理解析，与其他代理客户端一致。部分代理只接受域名目标，这样也省去每次建连前的
多次嵌套往返。存在按 IP 匹配的路由规则时仍先解析域名。TUN 流量、下述查询及明确
选择的 DNS 方式按**添加代理 → DNS** 的设置执行：

| 选项 | 作用 |
| --- | --- |
| **自动（默认 DoH）** | 本地代理客户端的域名交给最终代理解析；其他查询经最终代理使用 Cloudflare 的 `cloudflare-dns.com/dns-query`，校验 TLS 证书并使用固定引导 IP。设置了链专属 DNS 或非默认继承 DNS 时改用 TCP DNS。 |
| **加密 DNS · Cloudflare** | 始终在本地使用上述 Cloudflare DoH 解析，本地代理客户端的域名也不例外。 |
| **TCP DNS** | 始终在本地解析，通过 TCP 查询填写的数字地址；留空时使用继承的服务器。 |

Usque 先选择 DNS 传输方式，再过滤服务器地址。默认 DoH 经代理使用 IPv4
引导地址。DoH 失败不会改用明文 DNS 或其他出口。切换选项时保留自定义
服务器草稿，保存 DoH 时不提交该列表。

继承的设置使用内置 IPv4 和 IPv6 地址组合时，**自动**仍选择 DoH。如需通过
TCP 查询这组服务器，请明确选择 **TCP DNS**。其他出口保持自身 DNS 设置。
旧引擎仅支持 TCP。

使用 TCP DNS 时，Usque 优先使用代理链中配置的 IPv4 服务器。若列表为空或
仅含 IPv6 地址，则经同一代理查询配置文件中的 IPv4 DNS 服务器。两个列表
都没有 IPv4 服务器时，解析失败。

代理服务器自身的域名由 WARP 会话单独解析。只要有一个地址族可用，Usque 就能
开始连接。若先收到 IPv6 地址而 IPv4 查询仍在进行，剩余时间充足时最多等 25 ms
以优先使用 IPv4。若 IPv6 连接还未完成，此时返回的 IPv4 地址可立即参与竞速。
WARP 重连会取消未完成的查询和连接尝试。服务器填数字地址时跳过 DNS。

应用自行指定 DNS 服务器时，Usque 将 TUN 或本地 SOCKS5 收到的、符合规则的
UDP/53 查询经最终代理以 TCP 发往原服务器。TUN 要求该服务器使用 IPv4 地址。
即使代理不支持普通 UDP，这些查询仍可使用。若代理拒绝连接 53 端口，查询失败，
不会切换到 DoH 或本机 DNS。

代理页不再提供 DNS 方式选择。旧配置若已设为把域名交给最终代理解析，本地 HTTP/SOCKS
客户端会继续这样做（明确选择了链 DNS 时也一样）；旧的本地或系统解析方式保持原行为。
TUN 流量只有 IP 包，无法使用该方式。之后若更换出口或连接模式
导致该方式不可用，应用修改时会改为经当前出口远程解析，其他已保存的 DNS 设置不变。

时间细节：配置的 TCP DNS 和 DoH 最多并发两个完整查询，250 ms 后启动备用，总期限
4 秒；每次 DoH 尝试可使用整个期限，因为其中包含代理的 TCP 握手、认证和 CONNECT，
之后才是 TLS/HTTP 建连。SERVFAIL/REFUSED 尝试备用，
有效的 NXDOMAIN/NODATA 为最终结果。已到期的 TCP 查询即使先被竞速取消仍计为超时，
截止前被取消的落败查询不计。会话或网络变化会取消未完成查询并清理连接池。上游 UDP
关联在普通 UDP 数据到来时才建立，拒绝或超时不会阻塞 DNS 中继。

HTTP 出口未使用到代理服务器的 TLS；HTTP Basic 和 SOCKS5 认证在 WARP 到代理
这一段不提供额外加密，应用自身的 HTTPS 加密继续有效。凭据仅在设备加密库保存，
不会进入设置、摘要或诊断。

## Compatibility / 兼容范围

| Source and transport | CONNECT-IP H3/H2 | L4 |
| --- | --- | --- |
| OpenVPN, TCP | Supported | Supported |
| OpenVPN, UDP | Supported | Cannot enable |
| WireGuard, UDP | Supported | Cannot enable |
| WARP via WireGuard, UDP | Supported | Cannot enable |
| VPN Gate, TCP node | Supported | Supported |
| VPN Gate, UDP node | Supported | Cannot select |
| HTTP CONNECT | TCP | TCP |
| SOCKS5 | TCP; UDP when accepted by server, except proxied UDP/443 | TCP |

L4 can store UDP and WireGuard imports. Enabling them requires the explicit
**Turn off L4 and apply** action, which replaces the action bar's
button while the conflict exists. Capability discovery prevents enabling
WireGuard when the native binary was compiled without it. Such a binary rejects
an existing enabled WireGuard selection; it never ignores that selection.

OpenVPN supports up to 16 distinct `remote` endpoints, domains or IPs, with
one TCP or UDP transport shared by every candidate. Family qualifiers such as
`tcp4` and `udp6` remain specific to each endpoint. Startup tries file order,
or a fresh permutation when `remote-random` is present. The saved endpoint is
always the first file candidate; connection details separately identify the
current attempt and actual connected endpoint. Multi-endpoint imports require
the engine's advertised capability.

Only DNS, dial, transport-close and connection-timeout failures can advance to
the next candidate. Authentication, certificate, configuration and unknown fatal
protocol errors stop immediately. Failed cleanup also stops further attempts.
The candidate phase has a 120-second budget; each attempt gets at most 35 seconds
and no more than its share of the remaining budget. An endpoint that sends
nothing back within 10 seconds is given up at once. A new connection reports a
node it cannot reach [instead of retrying it forever](CONTINUOUS_CONNECTION.md#chosen-chain-node). Connection and final platform
admission share a 180-second absolute deadline. An established connection never
switches endpoints automatically after a terminal failure.

Inline CA/client certificates/keys, `tls-auth`/`tls-crypt`, username/password and
encrypted private-key passwords are supported. A password-only profile does not
require a client certificate. `setenv CLIENT_CERT 0` explicitly selects that mode;
`CLIENT_CERT 1` requires an inline certificate and key. Contradictory modes are
rejected. Other `setenv` options are unsupported. `mssfix 0` disables OpenVPN
Core's MSS rewriting; positive values 576–65535 support an optional `mtu` or
`fixed` modifier. Zero does not accept a modifier. For OpenVPN UDP over
CONNECT-IP H2 or H3, Usque independently caps TCP MSS to allow for nested
encapsulation, including when `mssfix 0` is present.

TUN, TLS 1.2 or newer and server-certificate verification are required. TAP,
external certificate/key/credential files, scripts, plugins, compression,
verification bypasses and interactive MFA/SSO are rejected during preview.
VPN Gate retains its stricter directory/IP validation and its own
[retry and server-switching rules](VPN_GATE.md#country-instead-of-a-server).

WireGuard accepts a standard single `[Interface]` and single `[Peer]`:
`PrivateKey`, `Address`, `DNS`, `MTU`, `PublicKey`, `PresharedKey`, `Endpoint`,
`AllowedIPs`, `PersistentKeepalive`. Keys must be nonzero 32-byte Base64 values;
DNS entries must be IP addresses. One address per family is supported. Hooks,
multiple peers and platform-specific `wg-quick` routing directives are rejected.

Partial `AllowedIPs` is supported. Outbound destinations and authenticated inbound
sources are both checked. Uncovered proxy traffic is refused; explicit direct
rules retain their existing behavior. External exit-IP probes can be unavailable
for a valid private-network tunnel without failing the connection. Idle
WireGuard key expiry alone does not disconnect a healthy idle session.

L4 可以保存 OpenVPN UDP 和 WireGuard 配置，但不能直接启用。存在冲突时底栏
按钮直接变为**关闭 L4 并应用**。OpenVPN 支持最多 16 个同为 TCP 或同为 UDP 的
remote 候选；保留各端点的地址族限制。默认按文件顺序尝试，`remote-random`
为每次连接生成一次随机顺序。只在建立连接时切换候选；认证、证书、配置及未知
致命协议错误立即停止，错误密码不会在备用端点重复尝试。候选阶段总计最多
120 秒，每个候选最多 35 秒且受剩余预算分摊限制；连接及平台应用共用 180 秒
绝对截止时间。已经连接后的终止性故障会停止整条链的数据通道；Android 保留
用于阻断流量的 VPN 接口，直到用户主动断开。

纯用户名/密码配置可以不带客户端证书；支持精确的 `setenv CLIENT_CERT 0/1`，
与证书矛盾时拒绝。`mssfix 0` 关闭 OpenVPN Core 自身的 MSS 修改；正数范围为
576–65535，支持可选的 `mtu` 或 `fixed` 修饰符。OpenVPN UDP 通过 CONNECT-IP H2
或 H3 连接时，Usque 另按嵌套封装开销限制 TCP MSS，此上限也适用于 `mssfix 0`。
仍不支持 TAP、外部文件、脚本、插件或 MFA/SSO。
WireGuard 首版支持标准单 Peer 和部分 AllowedIPs；范围之外的代理流量被拒绝，
显式直连规则仍生效。局部网络配置不能访问公网探测服务时，出口信息可能不可用，
这不等同于连接失败。

## DNS, MTU and failures / DNS、MTU 与故障

WARP recovers internally after physical-network changes. HTTP/SOCKS chain exits
retain their local listeners and check the selected exit again after WARP becomes
ready. Packet chains retain local channels through native reconnects when their
final network assignment stays unchanged. Android service recovery takes over
when the native worker exits, after cleanup is confirmed. It retains the TUN and
retries immediately, then every second, including while the physical network is
unavailable. Disconnect cancels recovery.
Authentication, certificate, configuration and unconfirmed-cleanup failures stop
automatic attempts and preserve the error evidence. For HTTP/SOCKS chains,
terminal failure retains the blocking interface with Kill Switch on; with it off,
the interface is released only after native cleanup is confirmed and only by its
current owner. Unconfirmed cleanup always keeps it blocking. Other chain sources
retain their existing interface behavior. Retry or disconnect remains explicit.
Rebuilding an applied HTTP/SOCKS VPN session for a configuration change or
activating another account starts a protected replacement, including when
Kill Switch is off. For account changes, Android rereads the latest saved
account in the VPN process. It retains the old interface until the
replacement is running, and ignores superseded callbacks. Terminal failure
retains the interface when the inherited applied source or the incoming target
has Kill Switch on; when both are off, confirmed native cleanup releases it.
An unknown inherited preference is retained conservatively. The selected new
account remains available for Retry; explicit Disconnect still releases it.
Qualification follows the profile actually established on the owned TUN,
including initial startup or failure before a first
successful connection; saved pending settings cannot supply that proof. Other
account selections retain their prior behavior.
HTTP/SOCKS cold startup establishes the VPN interface before waiting for a physical
network; explicit LAN, CIDR, GEO, domain and per-app bypasses remain unchanged.
Underlay security failures keep
their original classification. Ordinary WARP mode keeps its existing native
migration/reconnect behavior.

物理网络变化后，WARP 在原生运行时内持续恢复。HTTP/SOCKS 链式出口保留本地
监听器，WARP 就绪后重新检查所选出口；数据包链在最终网络地址不变时保留本地
通道。Android 服务仅在原生任务退出且清理完成后接管，保留 TUN 并立即重试，
之后固定每秒尝试一次，物理网络暂时不可用时也持续执行。主动断开取消恢复。
认证、证书、配置错误或清理未确认会停止自动尝试并保留错误证据。
HTTP/SOCKS 链式终止失败时，开启 Kill Switch 会保留阻断接口；关闭时仅在确认
原生实例停止后，由当前代次释放仍属自己的接口。清理未确认时始终保持阻断。
其他链式来源保留原有接口行为，重试和主动断开仍由用户决定。已应用的 HTTP/SOCKS
VPN 会话因配置变化重建或切换账号时，会自动交接，包括关闭 Kill Switch 时。
切换账号会由 VPN 进程重新读取最新选择。新会话成功运行前保留旧接口和保护，
忽略过期回调；终止失败时，原来
已应用的来源或新目标任一开启 Kill Switch 都会保留接口，二者均关闭则在确认原生
停止后释放。来源偏好不明时保守保留，新选择仍供重试，不能按尚未生效的新偏好
提前解除已开启的阻断。是否接管以当前接口实际建立时应用的配置为依据，包含
首次连接成功前的启动和失败阶段，不能借用尚未应用的保存值。
主动断开仍会释放接口，其他模式的账号选择行为不变。HTTP/SOCKS 冷启动
先建立 VPN 接口再等待物理网络；显式 LAN、CIDR、GEO、域名及分应用绕过规则不变。
底层安全错误保留原始分类；普通 WARP
模式保留原有原生迁移和重连行为。

Endpoint names resolve inside the current WARP session. Protocol UDP uses the
private WARP network stack, bypassing the business-traffic “disable QUIC” filter.
Neither protocol opens a physical socket to its VPN server.

Custom exits use the final tunnel for remote DNS. WireGuard prefers its configured
DNS IPs, otherwise the existing tunnel DNS; AllowedIPs applies to DNS too. A
candidate is filtered by the final address families and AllowedIPs before it is
used. Explicitly configured DNS is never replaced merely because all of it was
filtered out. With no usable DNS, the private tunnel and IP destinations remain
available; the system VPN uses the in-app synthetic DNS service to return failure.
It never leaves platform DNS unspecified to obtain physical fallback.

VPN-protocol final-exit queries start with UDP and add an alternative after 250 ms. Configured
servers receive their first UDP attempt before TCP alternatives; a single DNS
server gets its TCP alternative after 250 ms. Servers and protocols share at most
two concurrent attempts and one four-second question deadline. Each attempt has
at most one second, shortened when necessary to reserve time for later candidates.
Truncated UDP responses retry TCP immediately. TCP connections are reused within
the same final session; cancelled or invalid exchanges are never returned to the
pool. Valid NXDOMAIN/NODATA answers are terminal. Direct-rule DNS retains its
separate policy. Endpoint resolution through the WARP tunnel is also separate.

WireGuard defaults to inner MTU 1280, with explicit MTU in the project's 1280–9000
range. Its imported MTU controls the final interface; it is not capped by the WARP
interface's MTU. The WARP stack for a chain uses MTU 1280 separately from the final interface.
Android sizes each TUN read from the network bound to that attachment, including
after an exit change. CONNECT-IP discards a malformed local packet individually
and continues with the remaining packets in device order. See
[Android packet diagnostics](diagnostics-observability.md) for the retained counters.

For OpenVPN UDP and WireGuard, CONNECT-IP H2 and H3 apply the same TCP MSS
ceiling to SYN and SYN-ACK packets in both directions. With an IPv4 or IPv6 exit
endpoint, respectively, WireGuard allows 1,216 or 1,200 bytes for the complete
inner IP packet, accounting for padding to a 16-byte boundary. OpenVPN allows
1,124 or 1,104 bytes, reserving 128 bytes for data-channel overhead. The TCP
payload limit also subtracts the inner IP and TCP headers. Smaller segments
can avoid outer fragmentation but may increase the number of TCP segments.

Usque preserves smaller MSS values and skips authenticated or fragmented SYN
packets. Existing connections keep their negotiated MSS. This leaves the final
interface MTU, saved settings, direct rules, TCP exits and ordinary UDP unchanged.

OpenVPN UDP 和 WireGuard 在 CONNECT-IP H2、H3 下采用相同的 TCP MSS 上限，
双向处理 SYN 和 SYN-ACK。出口服务器使用 IPv4 或 IPv6 时，WireGuard 为完整
内层 IP 包分别保留 1,216 或 1,200 字节，已考虑按 16 字节对齐的填充。OpenVPN
为数据通道开销预留 128 字节，完整内层 IP 包上限分别为 1,124 或 1,104 字节。
TCP 载荷还需扣除内层 IP 和 TCP 头。较小的分段能减少外层分片，也可能增加 TCP 段数。

Usque 保留更小的 MSS，跳过带 TCP 认证选项或已分片的 SYN。已建立的连接继续采用
协商好的 MSS。最终接口 MTU、保存的设置、直连规则、TCP 出口及普通 UDP 均不受影响。

When a protocol UDP datagram exceeds the private WARP MTU, IPv4 uses smoltcp
fragmentation and IPv6 uses Usque's private UDP fragmentation path. Enabling
a chain reconnects an existing WARP session if its MTU differs.

| Resource | Limit and behavior |
| --- | --- |
| IPv4 reassembly | Each userspace stack has eight slots with a 60-second lifetime. One 16 KiB transmit buffer serves one fragmented datagram at a time. Small packets from other sockets can still progress. |
| Private IPv6 UDP reassembly | Each receiver can track 32 IDs for up to 10 seconds, with at most 64 chunks per ID. All IDs share a limit of 1,024 chunks and 1,048,560 payload bytes. Overlapping chunks invalidate the group. |
| WireGuard packet queues | Each input direction holds 24 packets. IP output has 23 queued packets and one pending packet. Network output has 22 queued packets, one pending send and one reserved protocol reply. |
| OpenVPN over TCP, including VPN Gate TCP nodes | Each connection has a 16 KiB reader and a 16 KiB writer. Frame decoding reuses up to 16 KiB of scratch space. Larger records use temporary storage up to the 65,535-byte payload limit. |

When a fragment ID is reused, a delayed tail can arrive after the new first
fragment. If a reassembled UDP checksum fails, the IPv4 stack and the private
IPv6 receiver can keep the non-overlapping prefix for one replacement tail,
for at most one second within the original lifetime. This cannot resolve every
ambiguous ID reuse, especially IPv4 UDP with the checksum omitted.

WireGuard can continue delivering decrypted IP packets while an upload
waits for the network. If decryption generates a reply, that reply waits
behind the pending upload. The session pauses further decryption until it
can drain the reply. Restart discards pending outputs from the old generation.
The [packet mux](network-quality-metrics.md#packet-mux-mapping-bounds) and
[parallel sender](network-quality-metrics.md#parallel-connect-ip-sends) also
track fragment ownership independently. At capacity they can recycle fully
covered UDP mappings. New IDs can still be dropped if no slot is eligible.

协议 UDP 数据报超过 WARP 私有网络栈的 MTU 时，IPv4 使用 smoltcp 分片，
IPv6 使用应用内的 UDP 分片与重组。启用链式出口时，如果已有 WARP 会话的
MTU 不同，应用会重新连接。

| 资源 | 限制与行为 |
| --- | --- |
| IPv4 重组 | 每个用户态网络栈有 8 个重组槽，有效期为 60 秒。16 KiB 发送缓冲区一次服务一组分片，其他套接字的小包仍可发送。 |
| 私有 IPv6 UDP 重组 | 每个接收器最多跟踪 32 个标识，每组保留至多 10 秒、最多 64 片。所有组共用 1,024 片和 1,048,560 字节的载荷上限。分片重叠会使整组失效。 |
| WireGuard 包队列 | 两个输入方向各容纳 24 个包。IP 输出可排队 23 个包，另有 1 个待交付包。网络输出可排队 22 个包，另有 1 个待发送包和 1 个协议回复预留槽。 |
| OpenVPN TCP，包括 VPN Gate TCP 节点 | 每个连接的读、写缓冲区各为 16 KiB。解帧时最多复用 16 KiB 临时空间，较大帧单独分配，用后释放。单帧载荷上限仍为 65,535 字节。 |

分片标识重复使用时，旧尾片可能在新首片之后到达。若重组后 UDP 校验和有误，
IPv4 栈和私有 IPv6 接收器可在原有期限内保留互不重叠的前段，最多等 1 秒，
允许替换尾片一次。这无法消除标识复用的所有歧义，尤其是省略校验和的 IPv4 UDP。

WireGuard 上行等待发送时仍可向应用交付解密后的 IP 包。如果解密产生协议
回复，回复会排在待发送包之后，后续解密暂停到回复送入队列。重启时丢弃
旧代次尚未入队的输出。分流器与并行发送器各自记录分片归属。表满时可以回收
已覆盖全部字节的 UDP 映射，找不到可回收槽位时仍可能丢弃新标识的分片。

### Read-ahead and batching / 预读与批量收发

HTTP CONNECT reads up to 4 KiB at a time. If the final response and application
data arrive together, Usque delivers the extra bytes first and counts them once.
OpenVPN and WireGuard send up to 16 ready packets or 16 KiB from one connection
generation at a time. OpenVPN TCP includes the two-byte length per frame in
that budget and flushes after each batch. A larger legal frame travels alone.
Control frames end the batch. A single frame never waits for a second one.
These limits reduce repeated work when data is already queued. Actual throughput
and latency depend on the path, peer and backpressure. See the
[TCP buffer tiers](network-quality-metrics.md#chain-tcp-buffers) for memory costs.

HTTP CONNECT 每次最多读取 4 KiB。最终响应与应用数据一同到达时，Usque 会先交付
多读的应用字节，且只计入流量一次。OpenVPN 与 WireGuard 每批只发送同一连接代次
已经就绪的数据，最多 16 包或 16 KiB。OpenVPN TCP 的每帧两字节长度也计入上限，
每批结束立即刷新，超过批次上限的合法大帧单独发送。控制帧会结束当前批次，单帧
不会等待下一帧。这些措施可减少已有积压时的重复操作，实际吞吐和延迟仍取决于
网络路径、对端和背压。内存占用见 [TCP 缓冲区档位](network-quality-metrics.md#chain-tcp-buffers)。

### Connection and failure handling / 连接与故障处理

VPN protocol sources use WARP connection, authenticated protocol negotiation, final
platform-network configuration, then traffic admission. Applying another exit
closes old final traffic and destroys its protocol session first. Terminal
failures stop the entire chain and retain the requested selection and error.
There is no automatic WARP-only fallback. Windows keeps the existing single
Agent-owned Wintun; Android keeps VpnService and its interface handoff. Android
process termination still requires system Always-on/Lockdown for system-level
blocking; an app-level blocker is not a system guarantee.
For HTTP/SOCKS terminal failures, retaining the blocking interface follows the
applied Kill Switch and handoff rules described above, rather than unconditional
retention for every failure.

Home names the exit and its source; details remain visible in the chain page. Traffic counters and exit IP describe the final exit. WARP RTT continues
to describe only the WARP leg.

服务器域名解析及协议 UDP 均通过当前 WARP 会话。远程 DNS 必须通过最终出口，
不会回退到物理 DNS；DNS 地址在使用前按最终地址族和 AllowedIPs 过滤。没有可用
DNS 时仍可使用 IP 访问局部网络，系统 VPN 的应用内 DNS 返回明确失败。第一个
DNS 候选立即以 UDP 查询，250 ms 后启用备用候选；只有一个 DNS 时，该备用为 TCP。
多个 DNS 优先完成各服务器的 UDP 首试，再安排 TCP 备用。两种协议共用最多两个
并发与整轮 4 秒预算；每次最多 1 秒，候选较多时缩短，避免后面的服务器没有机会。
UDP 截断回复立即改用 TCP；TCP 连接在同一链式会话内复用。有效的 NXDOMAIN/NODATA
不会重复向其他候选查询。默认 WireGuard 内层 MTU 为
1280。切换出口先停止旧出口流量并清理旧协议会话；终止性错误会停止整条链的数据
通道，保留配置与错误，不会自动退化为仅 WARP。Android 的 OpenVPN/WireGuard
来源保留原有阻断接口行为；HTTP/SOCKS 终止失败按上文的 Kill Switch 和交接策略
决定是否继续保留接口。Windows/Android 复用现有平台接口和
清理机制。Android 应用进程结束后的系统级阻断仍依赖系统 Always-on/Lockdown。

## Configuration examples / 配置结构示例

These placeholders are not usable credentials. Obtain matching keys/certificates
and an endpoint from the server administrator. Keep CA verification enabled.

```ini
# OpenVPN: replace the inline PEM with the administrator's CA.
client
dev tun
proto tcp-client
remote vpn.example.org 443
auth-user-pass
remote-cert-tls server
tls-version-min 1.2
<ca>
... administrator-provided PEM certificate ...
</ca>
```

```ini
# WireGuard: replace every key placeholder with the real Base64 key.
[Interface]
PrivateKey = <client-private-key>
Address = 10.8.0.2/32
DNS = 10.8.0.1
MTU = 1280
[Peer]
PublicKey = <server-public-key>
Endpoint = vpn.example.org:51820
AllowedIPs = 10.8.0.0/24
PersistentKeepalive = 25
```

示例只展示结构。请替换为管理员提供的服务器地址、证书和密钥，保留证书验证。
请勿将实际配置、私钥、密码或原始诊断抓包提交到仓库。

## Storage, compatibility and dependencies

Schema 17 migrates the previous VPN Gate switch and reference without changing
favorites, cached configurations or pinned snapshots. Schema 18 appends an
optional endpoint override, an IP address and port accepted only with a selected
**WARP via WireGuard** configuration. Failed validation keeps the original
settings file. Shared settings contain only the source, immutable configuration
ID/revision and that optional override. Older clients cannot replace a selected
imported exit. IPC fields are appended; none of the old field numbers is
reordered or reused.

Each imported record, including credentials and metadata, is separately encrypted
in `chain-profiles`: current-user DPAPI on Windows, Secret Service keyring on Linux,
Keychain on macOS, and AES-256-GCM with Android Keystore on Android. Configuration ID is authenticated as encryption context.
Records are atomically replaced under a file lock. An edit revision protects
rename, delete and credential updates from stale concurrent writes. Temporary
objects are encrypted; orphan temporary files are collected under the same lock.
Public status/IPC/diagnostics contain only references and allowlisted metadata.
The explicit clear-all-data workflow removes these objects after disconnecting.

| Component | Pin / purpose | License |
| --- | --- | --- |
| [BoringTun](https://docs.rs/crate/boringtun/0.7.1) | `=0.7.1`, Rust protocol API, default features disabled | BSD-3-Clause |
| [X25519 Dalek](../third_party/x25519-dalek-2.0.1/USQUE-PATCH.md) | `2.0.1` wrapper with a manifest-only override to resolve `curve25519-dalek =5.1.0` | BSD-3-Clause |
| OpenVPN 3 Core + Mbed TLS | Existing embedded native bridge; TCP and UDP | OpenVPN 3 Core used under MPL-2.0 (offered as AGPL-3.0-only or MPL-2.0); Mbed TLS used under Apache-2.0; see [native source notices](VPN_GATE.md#sources-licenses-and-validation) |
| [flutter_svg](https://pub.dev/packages/flutter_svg/versions/2.5.1) | `2.5.1`, local SVG assets | MIT |
| smoltcp | `=0.14.0`, 16 KiB transmit fragmentation buffer and eight IPv4 reassembly slots | 0BSD |

Cargo and Flutter lockfiles contain transitive versions and checksums. BoringTun's
CLI, OS tunnel/device layer, JNI and C FFI features are not enabled. The
`wireguard` feature defaults on in both desktop and Android crates and can be
disabled for native size comparison. The editable monochrome SVGs in
`apps/usque_gui/assets/icons/` were supplied by the project maintainer:
`openvpn.svg` and `wireguard.svg` use a 24×24 viewBox, and `warp-wireguard.svg`
keeps its original `viewBox="120 80 250 330"`. OpenVPN's 32×32 path is scaled
proportionally by 0.75. `proton-vpn.svg`, also supplied by the maintainer, uses
a 24×24 viewBox. All four use the current theme color without altering their
silhouettes; VPN Gate retains its globe, and HTTP and SOCKS5 use Lucide's
server and cable icons. The repository does not record an
upstream source or license for these icon paths. The OpenVPN, WireGuard, WARP and Proton
names and marks belong to their respective owners and identify the exit source
only. BoringTun attribution is bundled in the app's license registry; Flutter
handles its Dart-package notices.

Read the original [validation and size evidence](CHAIN_PROXY_VALIDATION.md) and
the later [fix validation record](CHAIN_PROXY_FIX_VALIDATION.md) for candidate-specific
build results and unavailable checks. Real VPN lifecycle and external leak
testing use the isolated runners described in [Contributing](../CONTRIBUTING.md).

## Imported record compatibility / 导入记录兼容

The [shared configuration](../crates/usque-core/src/config/mod.rs) stores chain
configuration references, plus the
optional **WARP via WireGuard** endpoint override (`ChainExitSettings` IPC fields
5/6). HTTP/SOCKS5 records use version 5, appending `dns_transport` (`auto`, `doh`, `tcp`);
version 4 reads reconstruct only the appended metadata without rewriting credentials,
IDs or revisions. Older clients reject v5. DNS-mode edits require a replacement
proxy configuration; shared DNS policy edits reconnect the session. VPN records are written as version 3, which records the exit source
explicitly, with a 192 KiB serialized plaintext limit and 256 KiB ciphertext
limit. Versions 1 and 2 are read without changing IDs, revisions or saved
selections; their source is recovered from the stored protocol, and a later edit
rewrites the record as version 3. Historical version 1 records between 192 and
256 KiB plaintext remain readable and deletable; a later edit must meet the new
write limit and otherwise leaves the original record intact. Legacy incomplete
authentication records can be listed/deleted but must be reimported with a valid
authentication mode before connecting. No automatic rewrite or batch deletion
occurs. Windows selection commits and deletion hold the configuration transaction
before the library lock, so concurrent operations cannot leave a dangling reference.

共享配置保存链式配置引用，以及 **WARP via WireGuard** 可选的端点
覆盖（IPC `ChainExitSettings` 字段 5/6）。HTTP/SOCKS5 加密对象写入版本 5，新增 `dns_transport`（`auto`、`doh`、`tcp`）；
读取版本 4 只补齐新元数据，不重写凭据、ID 或版本引用。旧客户端拒绝 v5。
修改链 DNS 模式需添加替代配置，共享 DNS 策略变更会重建会话。VPN 对象仍写入
版本 3，明确记录出口来源；
序列化明文最多 192 KiB、密文最多 256 KiB。兼容读取版本 1 和 2，按保存的协议
恢复来源，不改变 ID、版本引用或已保存选择；再次修改时改写为版本 3。
历史较大记录可读取、删除，再次修改超限时保留原对象。旧版缺少认证方式的记录
可管理，但必须重新导入有效配置后才能连接。Windows 删除与选用共用配置事务，
避免并发操作留下失效引用。

---

Cloudflare and WARP are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions.
