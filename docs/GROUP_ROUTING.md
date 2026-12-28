# Split routing and group exits / 分组分流与多出口

This guide describes the development tree with configuration schema 33. Use
the guide shipped with your installed build if it has an older Engine.

## Send a service through a separate exit

1. Open **Settings → Split routing** and enable group routing. A fresh
   installation suggests the full DustinWin list for selective Fake-IP.
   Choose Full, Lite, off or **Skip**. Review the source and automatic
   updates before applying. The initial suggestion makes no request.
2. Under **My routing**, open **Rule library** and choose a service such
   as YouTube. Choose an existing group or create one. To route a personal
   site instead, open **Custom destinations** and enter a host, a domain
   with subdomains, an IP address or a subnet.
3. Choose a country for WARP, a saved chain or a VPN Gate selection. Other
   choices are Home, Block and Direct. Choose backups in your preferred
   order. **Continue** returns to the draft.
4. Open **Review impact**. Check the changed exits, known overlaps, address
   pools and any new network permissions. **Check a match** uses local data.
   Supply a domain and a real address to test both kinds of rule. A domain
   alone cannot establish an IP match.
5. Apply and confirm. Turning all groups on or off during a session reconnects
   Usque and interrupts its active connections. Cancel to retain the current
   settings. Open **Group exits** on Home to inspect or change one group.
   A country selection may need the temporary-server directory after a
   restore. If the list is missing, choose the VPN Gate download action.
   New downloads require a user action.

For example, select Singapore on Home, Japan for video and Germany for work.
An unavailable video exit blocks that group's requests and DNS until it meets
the policy. The other groups can keep working. If Home cannot find a suitable
server, it retries independently, including during the first connection.
Shared protection, credential or cleanup failures can still stop the entire
session. No country is selected based on the interface language, SIM or
device location.

**Direct** sends traffic outside the tunnel and can expose the device's public
address. A remote list assigned to Direct can change which sites see that
address. **Block** denies traffic. Losing a verified path does not grant Direct
or authorize a new provider.

## Manage groups and custom destinations

- Open a group to pin it on Home, pause it, choose a preferred exit and
  backups, require working UDP, or block UDP on port 443 for this group.
  Pausing keeps the match and refuses traffic and DNS. Disabling a set or
  group lets later rules match. Pausing **updates** keeps the active rules.
- In **Exit policies → Share an exit**, select groups and the group whose
  preferred exit and ordered backups to use. Group-specific UDP and DNS
  choices stay separate. Editing the shared selection affects every listed
  member. A shortcut change detaches just that group. Recheck authorized
  backups when changing its country.
- Under **Custom destinations**, use an exact host for one site or a suffix
  for its root and subdomains. For instance, `portal.example.org` as a host
  does not include `cdn.portal.example.org`. Check the normalized value
  when pasting a URL. Credentials in a URL are rejected.
- If an existing [custom rule](ROUTING.md) already controls a destination,
  use **My routing → Custom routing rules** to move a Direct or Through Usque
  entry into a selected group. Both changes are saved together. This keeps
  the domain suffix or CIDR scope. Existing Block entries stay locked here.
  Cancel to leave the original rule in place.
- During a session, **Rule library → Live routing decisions** shows the last
  64 decisions for up to 60 seconds after you enable it. The in-memory
  records use rule references and reason codes. They omit names of visited
  sites, addresses, subscription URLs and request content. Leaving the page
  ends the view.

## Understand the status

- **Prepared · Not connected** means the app has started outbound work. Until
  you connect, group routing does not capture applications, serve local proxy
  clients or install a system VPN. Network providers can observe the setup
  connections. Preconnection uses bandwidth and power.
- **Verifying exit** means the path has no forwarding permission yet. For a
  specified country the final exit is checked independently for IPv4 and IPv6,
  including on an authorized backup. A server label is insufficient. A family
  without a matching observation is withheld. A chain chosen directly has no
  implicit country requirement. **Last observed** shows the measured country
  for each available family on the selected path. The app can use an
  unrestricted chain even when its location is unknown. A location shown
  for that chain never authorizes a group with a country requirement.
- **Using backup** identifies the selected backup by position. Candidates are
  tried in user order. Moving a backup ahead of the active one makes Usque
  recheck that order immediately. Editing only later choices keeps the
  current backup. The preferred path continues to recover. Once it has
  stayed usable for 30 seconds the group returns when its own traffic is idle.
  A manual change, revoked authorization or failed active path ends affected
  streams immediately. Queued data is never replayed through a replacement.
- **Require UDP** checks an actual STUN exchange through that exit using
  [Cloudflare STUN](https://developers.cloudflare.com/realtime/sfu/get-started/connection-patterns/).
  It sends no application payload and discards the returned address.
  A bind or SOCKS association alone cannot satisfy the requirement. A timeout
  can also indicate a blocked test server. With this option off, an explicit UDP
  refusal leaves working TCP and DNS available. QUIC policy and the absence of
  a UDP ingress on an HTTP listener do not trigger failover.

The same account can maintain several exit sessions. An exact match with
another group or with the Home selection can share a session. Country counts
are distinct from group counts, [parallel MASQUE connections](NETWORK_SETTINGS.md)
and the number of temporary helper servers. Country availability depends on
the carrier and available helpers. A routing limit is not a guarantee of a
specific number of simultaneous countries.

The transport setting on Home applies to its own connection. A WARP country
group uses HTTP/3 even when Home uses HTTP/2. In group mode the desktop VPN
can authorize UDP to the configured WARP endpoints for these paths. This
allows you to add the first country without replacing the VPN. A network
that blocks HTTP/3 can leave a country group unavailable while Home works.
On desktop VPNs, Smart can try the temporary IPv6 preset only when the
physical network supports it and the active VPN transaction covers that
preset's hostname and port. Other countries can still use eligible temporary
helpers. The selected country is verified independently on each path.
The group's **Require UDP** setting tests traffic through the exit separately.

**Prepare exits at startup** starts the default and enabled preferred paths.
Backup-only paths are started as needed. The app retains a desktop preparation
while minimized. Android releases a background preparation after a 30-second
grace, with a separate service timeout if the owner disappears. Returning to
the foreground prepares again. An explicit disconnect suppresses preparation
until a new connection intent or app session. These timers do not disconnect
an active VPN. Disabling group routing suspends preparation and preserves
your startup preference for the next time you enable group routing.

On Android, [Always-on VPN](https://developer.android.com/develop/connectivity/vpn#always-on)
can ask Usque to restore a previously authorized VPN. Restoration requires
the VPN permission, a saved VPN session and a compatible active account and
group plan. A different rule order or backup order invalidates the old
authorization. Manual disconnection revokes the recovery request. A
proxy-only session cannot satisfy an Android VPN startup request.

Reuse requires matching credentials, settings and physical network. When you
click Connect on Windows or Linux, the system VPN asks its Agent to authorize
each prepared WARP socket. Preparation alone never grants VPN access. A changed
network, an incomplete authorization, or a connection that needs new hostname
or preset permissions can require a fresh start. In that case a country group
may return to verification while other ready groups start forwarding.
Proxy-only sessions can also reuse a matching preparation.

On Windows and Linux, a VPN retry that replaces a protected session builds
fresh group paths. The previous paths cannot forward traffic for the new
session. The shortcut follows the replacement once the platform accepts it.
Each country still has to pass its own checks.

## Manage rule sources

| Source | What changes |
| --- | --- |
| Included services | 36 offline service sets from [V2Fly](https://github.com/v2fly/domain-list-community/tree/2c22408bf551d648cad456c14499ca7a508e8952). The installed snapshot includes supported keyword and regular-expression supplements from the same source revision. |
| Import .mrs file | The file picker reads a bounded binary file once. The app retains a verified copy and does not watch the original path. |
| IP ranges by region or service | Pick a destination list published by [Loyalsoldier](https://github.com/Loyalsoldier/geoip/tree/release/mrs). Review the HTTPS source and subscribe. Choose the exit separately. The additional XK entry is a destination data key and does not add an exit country. |
| Online services | Search the optional MetaCubeX GeoSite selection. Review and authorize each download. |
| Add HTTPS subscription | Supply a public HTTPS URL returning a single MRS file. Avoid redirects. Each subscription is authorized once, and valid changes apply automatically. |

External MRS files use the domain or IP CIDR semantics encoded in MRS v1.
Missing keywords and regular expressions cannot be recovered from the file.
Each included service is verified against the [embedded index](../crates/usque-geo/data/services/index.tsv).
Its [source license](../crates/usque-geo/data/services/V2Fly-LICENSE.txt) and
[rebuild recipe](../crates/usque-geo/tests/fixtures/catalog.go) accompany the data.

The separate text importer accepts one destination per line, a restricted
YAML `payload` list and classical `DOMAIN`, `DOMAIN-SUFFIX`, `DOMAIN-KEYWORD`,
`IP-CIDR` and `IP-CIDR6` entries. A CIDR with `no-resolve` uses only an
address already known to the router. Template mode previews a limited
`rules` list with one destination label. It does not execute a full Mihomo
configuration or import proxy credentials. Fix line-numbered problems such
as process rules, external references, ports, catch-all actions and
order-dependent mixes before applying. For example, paste the following
in the classical importer and choose a group.

```text
DOMAIN,portal.example.org
DOMAIN-SUFFIX,media.example.org
IP-CIDR,192.0.2.0/24,no-resolve
```

A subscription is checked on a protected WARP path. When no path is available,
connect first or enable preparation. The app does not switch to physical DNS
or a direct fetch. Only the encrypted source record holds the URL. Profiles
and status messages contain opaque identifiers and digests. The digest checks stored bytes. You still decide whether to trust the publisher.

In **Rule library → Subscriptions and updates**, compare the saved and
running revisions. A downloaded file can be waiting for publication. A saved
plan can be waiting for the next connection. Open a row to see its SHA-256
and the last successful and next scheduled automatic checks. A manual refresh
shows its own result and leaves the automatic schedule in place. Return to
the draft and apply changes to pause or resume updates. **Link updates**
combines two to eight compatible subscriptions. The linked total counts
entries across those files, including any overlaps. Pausing updates affects
all members. Files advance or roll back together.
This only guarantees local consistency. Publishers can generate files at
different times.

Automatic checks share a persistent queue ordered independently of routing
priority. Unchanged files normally wait 24 hours. A failed check starts near
15 minutes with bounded backoff and jitter. An unavailable protected path
waits for service. Closing the service or releasing idle mobile preparation
can delay checks. A saved update gets a follow-up check after about 15
minutes. A staged candidate can be retried without downloading again.
A rollback skips the withdrawn content until a different update arrives or
you explicitly allow the skipped version. Invalid downloads and redirects
leave the last verified version intact. Reimport or reauthorize a missing
required rule file before activating the plan.

A subscription changes set membership only. It cannot select a different
group, reorder sets, enable Direct by itself, edit backups or change country
checks. An applied update can still cause a destination to match a different
group. Connections losing their exit or authority close when the policy is
published. Unaffected streams continue.

## Priority and DNS

The domain list and the IP list each have an independent order. Drag a rule,
use the move buttons, or open the compact row menu. The first matching active
entry wins within a list. New specific services are placed before known parent categories,
including YouTube before Google, Copilot before GitHub and Microsoft,
iCloud before Apple, Instagram before Meta, and LINE before NAVER. Existing
manual ordering stays in place. Service IP lists precede regional lists
when first added. Unclassified external sets are appended. Moving groups
changes display order only.

**Review impact** distinguishes full coverage, partial overlap and uncertain
coverage. For example, if Google is first and covers YouTube, move YouTube
above Google to give it a different exit. The comparison is bounded.
Non-enumerable patterns, supplements and large inputs can leave uncertainty.
An empty set of proven overlaps does not guarantee every possible host was
checked.

Existing [custom rules and Ads](ROUTING.md) remain in force. Explicit address
blocks and protected private-network restrictions apply to real destinations.
Custom domain rules and ad blocking are checked before domain sets. Domain
rules within groups try the exact host, then the longest matching suffix,
then keywords and ordered domain sets. IP targets prefer longer prefixes
before ordered IP sets. The winning domain takes priority over ordinary
IP sets and regional bypass. A conflicting explicit address
instruction can exclude a real address. Without a domain decision, custom
address rules precede ordered IP sets, then LAN or region defaults. Home is
the default protected route. The optional strict setting blocks unmatched
public addresses with no known domain. Applications that resolve privately
can present only an address.

For VPN traffic, selective Fake-IP separates matching domain services with
local aliases. DNS traffic for a group waits for that group. In group mode,
captured TCP and UDP port 53 questions use the selected path's DNS settings
even if an application supplies a different resolver. This prevents a
client-selected server from writing address associations for other apps.
When a domain matches a Reject or paused group, the active router answers
locally with no records and no negative cache lifetime. This lets the system
resolver ask again after a rule change. A failed or unverified path still
blocks the connection. Applications may keep their own DNS cache.
Encrypted application DNS can still hide names from the router. Aliases recover
a name only. The router resolves it on the current exit, checks real address
restrictions and never sends the alias upstream. Reserved addresses without
a mapping are rejected. The alias ranges are `198.18.128.0/17` and
`2001:2:0:7573:7175:6500::/96`. An address stays with one name for the
session. To protect cached answers across a restart, Usque reserves blocks
of 128 addresses and quarantines the old session's blocks for 210 seconds
from the next open. A 2 KiB file under `routing-mrs` records block occupancy
and expiry only. Names and real addresses stay in memory. If reservation
fails, a new synthetic answer is refused. When turning off group routing,
the following session also rejects addresses in recently used blocks during
the grace period. It does not create a reservation on a fresh installation.

Use **Real IP exceptions** for individual domains,
or **Use real IPs for compatibility** for all services. If two names share a
real IP with conflicting exits, a connection with no trustworthy name can
be refused. The app cannot flush another application's DNS cache.

### Choose the DNS answer without changing the exit

Under **My routing → Fake-IP compatibility**, choose at most one general
compatibility list and opt in to the private lists separately. All use the
original URL shown before approval.

| List | Effect |
| --- | --- |
| [DustinWin Full](https://testingcf.jsdelivr.net/gh/DustinWin/ruleset_geodata@mihomo-ruleset/fakeip-filter.mrs) or [Lite](https://testingcf.jsdelivr.net/gh/DustinWin/ruleset_geodata@mihomo-ruleset/fakeip-filter-lite.mrs) | Requests a real address for matching names that would otherwise receive an alias. The default recommendation is Full on fresh installations. |
| [MetaCubeX private domains](https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/private.mrs) | Additional real-address exceptions. Enabling this does not grant LAN access. |
| [MetaCubeX special addresses](https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/private.mrs) | Classifies real addresses in the preview. An external classification alone cannot bypass a block, authorize Direct, or consume alias space. |

A new optional list can wait for its first verified download. The previous
general list remains in use while switching. An unavailable optional list
does not relax a country's validation. The digest identifies the actual file.
A mirror or a same-named upload may have different contents.

Usque keeps single-label names, [link-local names](https://www.rfc-editor.org/rfc/rfc6762#section-3),
[home.arpa](https://www.rfc-editor.org/rfc/rfc8375#section-3) and
[local reverse zones](https://www.rfc-editor.org/rfc/rfc6303#section-4)
away from public upstreams in group mode. A matching private DNS configuration
can serve internal names. [Localhost](https://www.rfc-editor.org/rfc/rfc6761#section-6.3)
is reserved. A public name cannot grant access to loopback or a private
address without an applicable local or enterprise authorization.

For example, route a video service through Japan. A matching exception can
change the application's answer from a virtual to a real address while the
DNS request and connection still use the Japanese exit. Check an actual
name in the preview. To keep aliases for that service, choose its virtual
override. The service setting affects only matches it wins.

Global real-IP mode and destinations ineligible for an alias come first.
For eligible names an explicit DNS exception takes priority, with exact
hosts before the longest matching suffix. The winning service's override
comes next, then enabled external domain lists. Older exceptions keep their
root-and-subdomain behavior. Only eligible, verified answers can receive
an alias. TTLs are capped at 30 seconds and shorter upstream TTLs are kept.
Avoid using a private-address list as a normal route if it covers the
reserved pools. Review the contributing rules, narrow their scope or switch
to real addresses. Converting an ordinary list to a DNS classification
removes its routing action. Check that authorization separately.

The local SOCKS5, HTTP and VPN frontends use the same route decisions. HTTP
supports forwarding and CONNECT. SOCKS5 UDP maps each target independently.
An application outside platform capture never reaches this policy. See
[Android per-app validation](ANDROID_PER_APP_VALIDATION.md) and
[desktop per-app routing](DESKTOP_PER_APP.md) for those boundaries.

## Upgrade and operating limits

Schema 33 keeps the existing accounts, scenes, Home choice, manual rules, Ads
and DNS settings. Upgrading does not enable groups, add subscriptions, prepare
connections or switch DNS modes. Only reviewed geographical categories may
contribute to automatic domain bypass. PT, HM, SB and ST used to collide with
unrelated categories. Their valid IP ranges and explicit rules remain. If a
previously affected selection is still enabled, Home can explain the change
without blocking unattended connection.

Upgrading from schema 32 preserves groups, order, sources, rollback digests,
DNS exceptions, preconnection and disabled settings. Older configurations
cannot activate group extensions. The first backup and the earlier
`.json.before-groups.bak` remain separate from the immutable
`.json.before-routing-v2.bak` and its manifest. The engine rejects a stale
revision or an older client dropping the new options. Compatible background
downloads can be merged into a draft. Review any conflicting change.

### Prepare for an offline recovery

Keep an independent protected backup including credentials. An
[account export](CONFIG_IMPORT_EXPORT.md) alone cannot restore routing.
Schema 32 engines cannot read schema 33. On an installation upgraded from a
verified schema 32 file, use **Rule library → Prepare a schema 32 recovery
copy** with a clean draft. Review the old groups and confirm. No live file
is replaced. Usque creates these files in private app storage.

- `*.json.routing-current-33.bak` preserves the current configuration.
- `*.json.routing-compatible-32.bak` combines today's accounts and network
  settings with the original groups. Automatic connection and preconnection
  are off. Later group changes and new options are absent.
- `*.json.routing-recovery.manifest` records both digests and retained objects.

Preparation requires the original active account, valid rule objects and
compatible grants. Restore missing dependencies through their normal
authorization flow. Existing copies cannot be overwritten. Stop the app and
service and use the [platform recovery procedure](INSTALLATION.md#configuration-compatibility-when-upgrading)
with the matching credentials and rule cache. Keep the prepared files intact.
An explicit return from the compatible configuration preserves the returned
file separately. This feature never installs an old build, changes Windows
installer policy or recovers revoked credentials. Clearing app data also
clears these local copies.

| Limit | Scope |
| --- | --- |
| 32 groups, 8 backups per group, 128 rule bindings | Original shared plan budget of 96 KiB |
| 640 custom destinations, 16 compatibility lists, 128 additional DNS exceptions | Extensions up to 96 KiB, total plan up to 192 KiB. Size limits can apply before item counts. |
| 16 MiB input, 32 MiB decoded | Per MRS file, with additional structural and complexity limits |
| 24 MiB on 32-bit, 64 MiB on 64-bit | Aggregate compiled external indexes |
| 256 MiB | Stored MRS objects. Collection preserves active, disabled, pending, recovery and rollback references, with a 24-hour grace for recent drafts. |
| 8,192 aliases and 8,192 address hints | Per routing session. Exhaustion refuses new ambiguous mappings. |
| 48 MiB Android 32-bit, 128 MiB Android 64-bit, 256 MiB desktop | Shared userspace TCP socket buffer limits, separate from L4 buffers and total process memory |

## 中文操作指南

### 先给一个服务选择出口

1. 在 **设置 → 分组分流** 开启分组。新装用户首次启用时预选 DustinWin 完整版。
   可以改选 Lite、关闭或跳过。仅在确认来源和自动更新后才订阅。升级用户不会自动订阅。
2. 进入 **我的分流 → 规则库**，搜索内置的 36 个服务之一或选择在线服务。也可以
   从 **手写目标** 输入精确主机、包含根域名和子域名的后缀、关键词、IP 或网段。
   粘贴网址后核对提取的主机名。
3. 选择已有分组或新建分组。点国家默认走 WARP，选链式代理只绑定该代理。
   例如，把葡萄牙的目标 IP 分到韩国组。目的地和出口可以不同。Loyalsoldier 的
   XK 是目标数据条目，不能由此推断有对应的 WARP 出口。
4. 按顺序添加备用出口。指定国家时每条路径都核验实际出口，IPv4 和 IPv6 分开验证。
   默认保留可用的 TCP。开启 **必须支持 UDP** 后，需要通过该出口完成真实的
   Cloudflare STUN 收发。组内还可以单独拦截 UDP 443。
5. 使用 **查看影响** 和 **匹配预览**，确认后应用。只输入域名不会联网查询地址。
   开关整个分组功能会重新连接，当前全部连接将中断。仅改派一组时立即停止它的
   旧连接，等新出口验证完成后放行。未改变路径和授权的其他连接继续使用。
6. 从首页 **分组出口** 查看验证进度、备用接管和当前地址族。迁移后如果缺少临时
   服务器目录，可以在提示处手动下载 VPN Gate 列表。临时服务器只用于准备 WARP。
   作为链式代理选择的 VPN Gate 则会转发实际流量。

组内可以置顶、暂停、恢复和排序。暂停分组会保留命中并拦截业务和 DNS。
分组主动拒绝域名或暂停时，本地解析只返回空记录，便于调整顺序后重新查询。
应用仍可能缓存先前的地址。出口不可用或尚未通过验证时仍会阻断连接。
停用分组或绑定会继续匹配下一条规则。暂停更新则继续使用现有快照。
在 **出口策略 → 共享出口** 选择多个组并指定来源组，复用首选和备用顺序。
首页快捷切换只改本组并解除共享。共享编辑会影响列出的所有成员。
首选连续稳定 30 秒后，仅在本组空闲时从备用切回。

开启 **启动时准备出口** 后，应用打开时就会联系首页和启用组的首选出口。
备用按需准备。预连期间不接管设备流量。连接时已验证的出口分别放行，
无需等所有组就绪。Android 在后台约 30 秒释放闲置预连，桌面最小化时保留。
手动断开后不会马上预连。活动 VPN 不受闲置回收影响。
Windows 和 Linux 的系统 VPN 会在点击连接后，由 Agent 逐一授权预连的
WARP 套接字。账号、设置或物理网络变化、授权不完整，或需要重新申请域名和
预设端点授权时，会重新建立连接。国家组可能回到验证中，其他已就绪的组
可以先用。仅代理模式也可以复用符合条件的预连接。

Windows 和 Linux 在受保护的 VPN 会话中重试并替换连接时，会重新建立分组出口。
旧出口不能代替新会话转发流量。系统确认替换成功后，首页显示新会话的分组状态。
每个指定国家仍需单独通过验证。

首页选用 HTTP/2 时，指定国家的 WARP 分组仍使用 HTTP/3。桌面 VPN 的分组模式
允许这些连接向配置的 WARP 端点申请 UDP 授权，添加第一个国家时无需重建整个
VPN。如果当前网络阻止 HTTP/3，首页可以正常连接，但指定国家的组可能不可用。
桌面 VPN 只有在物理网络支持 IPv6 且当前授权匹配主机名和端口时，
才会尝试该地区的临时 IPv6 预设。其他国家仍可用符合条件的临时节点准备
WARP，每条路径都需通过出口验证。
分组中的「必须支持 UDP」另行验证出口能否转发应用的 UDP 流量。

### 处理冲突和导入

原有规则、广告拦截和地区直连仍在 **设置 → 分流设置** 中管理。原手写域名优先于
分组域名。可以从 **我的分流** 选择一条旧直连或“通过 Usque”规则移入分组。
查看原动作、后缀或网段，再确认新组。移除旧条目与新增分组目标一并保存。
显式拦截只能在原编辑器修改。地址拦截、企业私网限制和国家校验始终有效。

在分组内，域名依次匹配精确主机、最长后缀、关键词和有序域名集。普通 IP 目标
按最长前缀匹配，再查有序 IP 集。域名结论优先于普通 IP 集。无法识别域名且没有
命中规则的公网地址默认走首页，也可以严格阻断。两个规则集列表可分别调整顺序。
新增 YouTube、Copilot、iCloud 等具体服务时会优先放在已知综合类别前。
如果手动把 Google 移到 YouTube 前面，请在 **查看影响** 检查覆盖关系。
完全覆盖、部分重叠、无法确定会分别提示，分组排列顺序不决定命中优先级。

本地 MRS 按原文件的域名或 IP CIDR 数据匹配。内置数据另外包含同版的关键词和
正则补充。文本导入支持逐行目标、受限 YAML `payload`、classical 域名和网段规则。
可从离线模板提取同一目标标签下的简单规则。遇到多目标交错、进程、端口、外部依赖
或兜底动作等无法等价转换的内容，请按行号修正。模板不会执行脚本或导入节点凭据。

### 选择性 Fake-IP 和例外

打开 **我的分流 → Fake-IP 兼容**。DustinWin 完整版和 Lite 二选一，也可关闭。
由轻量版切到完整版时，等新文件验证通过后再替换。首次下载失败时显示等待状态，
自动重试期间仍按原有 DNS 决策处理。MetaCubeX 私有域名和特殊地址分别授权。
前者用于真实地址例外，后者为实际 IP 提供分类信息。两者都不能开启 LAN、
授权直连或放宽出口要求。来源和用途见[上方列表](#choose-the-dns-answer-without-changing-the-exit)。

例如，视频服务分到日本。命中真实地址例外时，应用拿到真实地址，DNS 和业务仍走
已核验的日本出口。可以让单个服务保留虚拟地址。全局真实模式及不具备合成资格的
请求优先，再依次考虑手动精确主机、最长后缀、获胜服务偏好和外部域名列表。
不同镜像的同名文件可能不同，请查看实际 SHA-256 和匹配结果。

接管的 TCP 和 UDP 53 使用所选出口的 DNS。应用内加密 DNS 可能隐藏域名。
单标签名、`.local`、`home.arpa` 和本地反查不会发给公共 DNS。匹配企业专用
解析器的内部名称仍可通过专用通道查询。公网名称不能自行授权访问本机或局域网。
合法应答最长缓存 30 秒，较短的上游 TTL 会保留。同一真实地址对应多个互斥授权时
可能拒绝连接。虚拟地址在同一会话内不会转给其他域名。重启后旧地址段隔离
210 秒，关闭分组后也拒绝孤立虚拟地址。普通路由规则占满保留地址池时，
请缩小范围、核对是否应改作特殊地址分类，或显式改用真实地址。

### 订阅、回退与升级

**规则库 → 订阅与更新** 分别显示已保存和正在运行的版本。选择条目可查看摘要、
上次自动检查成功的时间、下次自动检查时间和失败原因。手动刷新会单独显示结果，
不会重置自动检查时间。暂停和恢复自动更新要在应用草稿后才生效。
在线更新只使用获准的 WARP 通道。
没有可用通道时等待。队列在重启后保留。通常每 24 小时检查一次，失败后从约
15 分钟起退避。应用和服务退出时不保证继续检查。下载完成仍可能等待发布。

**关联更新** 可让 2 至 8 个适用的订阅在本地一起发布或回退。关联订阅总条数
是各文件的条数之和，包含重叠条目。暂停更新会同时暂停所有成员。某个成员校验失败时，
整组继续沿用上次完整版本。手动选择 **回退到上一版** 并应用可跳过撤回的版本。
仍会检查后续版本。需要排查时，在活动会话中开启 **实时匹配记录**，最多 60 秒、
64 条，仅保存在内存，不记录访问域名、IP 或订阅地址。

配置版本 33 保留版本 32 的分组、顺序、预连、订阅摘要、回退记录和真实地址例外。
更早版本中的 PT、HM、SB、ST 同名分类不会误触域名直连，保留有效地区 IP 和
明确规则。升级不会添加新授权。自动下载只改变内容时可以保留兼容的编辑草稿，
出现冲突时先核对再重新加载。

若需要为版本 32 准备恢复副本，先独立备份配置、凭据和规则缓存。来自版本 32
且通过完整性核验的安装可在 **规则库 → 准备配置版本 32 的恢复副本** 查看旧分组。
确认后，应用在私有目录保存当前配置和兼容副本，当前运行配置不变。
兼容副本使用现有账号和升级前的分组，关闭自动连接和预连，不包含新增分组设置。
缺少授权或文件时请先修复。只在应用和服务完全退出后按
[平台升级与恢复说明](INSTALLATION.md#configuration-compatibility-when-upgrading)
使用核验过的副本。保留原文件和完整性清单。清除数据会删除这些本地副本。
