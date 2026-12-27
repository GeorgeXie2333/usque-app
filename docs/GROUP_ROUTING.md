# Split routing and group exits / 分组分流与多出口

This guide describes the development tree with configuration schema 32. Use
the guide shipped with your installed build if it has an older Engine.

## Send a service through a separate exit

1. Open **Settings → Split routing**. Turn on **Enable group routing**.
2. Choose **Rule library**, then a service such as **YouTube**. Create a new
   group or choose an existing one. Several services can share a group.
3. Choose the preferred exit. Selecting a country requests WARP there. Selecting
   a chain binds a saved configuration or VPN Gate selection. You can also
   follow Home, block matching traffic or explicitly send it directly.
4. Add and order backups if needed. Choose **Continue**. Use **Check a match**
   with a domain, an address, or both to see which rules win. This test uses
   local data only. Supplying a domain alone does not check address rules.
5. Choose **Apply changes**. Turning group routing on or off during a session
   reconnects Usque and interrupts all connections through it. You can cancel
   the prompt to keep using the current settings. Connect from Home and open
   **Group exits** to see each path or change a single group's exit.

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
  tried in user order. The preferred path continues to recover. Once it has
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

Reuse requires the same identity, settings, physical generation and protection
authority. A platform that must recreate Agent-owned sockets establishes a fresh
connection. Windows VPN adoption also requires live authorization for each
inherited physical connection. Nothing prepared in advance is a VPN grant.

## Manage rule sources

| Source | What changes |
| --- | --- |
| Included services | 22 offline service sets from [V2Fly](https://github.com/v2fly/domain-list-community/tree/2c22408bf551d648cad456c14499ca7a508e8952). The installed snapshot includes supported keyword and regular-expression supplements from the same source revision. |
| Import .mrs file | The file picker reads a bounded binary file once. The app retains a verified copy and does not watch the original path. |
| IP ranges by region or service | Pick a destination list published by [Loyalsoldier](https://github.com/Loyalsoldier/geoip/tree/release/mrs). Review the HTTPS source and subscribe. Choose the exit separately. This does not replace existing country bypass data. |
| Add HTTPS subscription | Supply a public HTTPS URL returning a single MRS file. Avoid redirects. Each subscription is authorized once, and valid changes apply automatically. |

External files are interpreted literally. MRS v1 domain and IP CIDR sets are
supported. Classical, YAML, text and omitted keyword or regex rules are not
inferred. Each included service is verified against the [embedded index](../crates/usque-geo/data/services/index.tsv).
Its [source license](../crates/usque-geo/data/services/V2Fly-LICENSE.txt) and
[rebuild recipe](../crates/usque-geo/tests/fixtures/catalog.go) accompany the data.

A subscription is checked on a protected WARP path. When no path is available,
connect first or enable preparation. The app does not switch to physical DNS
or a direct fetch. Only the encrypted source record holds the URL. Profiles
and status messages contain opaque identifiers and digests. A digest verifies
the stored content, not the trustworthiness of a publisher.

Updates are staggered. The running service checks an unchanged source again
after 24 hours. It retries a failed check, or confirms a new download, after
15 minutes. A restarted service can check sooner. Select a saved list to
update now or restore its previous valid version, then apply the change.
An automatic check skips the exact reverted digest until the source changes.
Malformed, oversized, truncated or type-changing files leave the live snapshot
intact. A missing required file prevents activation. Reimport a valid file or
explicitly change the binding.

A subscription changes set membership only. It cannot select a different
group, reorder sets, enable Direct by itself, edit backups or change country
checks. An applied update can still cause a destination to match a different
group. Connections losing their exit or authority close when the policy is
published. Unaffected streams continue.

## Priority and DNS

The domain list and the IP list each have an independent order. Drag a rule,
use the move buttons, or open the compact row menu. The first matching active
entry wins within a list. New LINE entries are inserted before NAVER and
curated service IP lists before geographical IP lists. Opaque external sets
are appended. Reordering the groups only changes how they are displayed.

Existing [custom rules and Ads](ROUTING.md) remain in force. Explicit address
blocks and protected private-network restrictions apply to real destinations.
Custom domain rules and ad blocking are checked before domain sets. Domain
sets precede normal IP sets and regional bypass. A conflicting explicit address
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

The local SOCKS5, HTTP and VPN frontends use the same route decisions. HTTP
supports forwarding and CONNECT. SOCKS5 UDP maps each target independently.
An application outside platform capture never reaches this policy. See
[Android per-app validation](ANDROID_PER_APP_VALIDATION.md) and
[desktop per-app routing](DESKTOP_PER_APP.md) for those boundaries.

## Upgrade and operating limits

Schema 32 keeps the existing accounts, scenes, Home choice, manual rules, Ads
and DNS settings. Upgrading does not enable groups, add subscriptions, prepare
connections or switch DNS modes. Only reviewed geographical categories may
contribute to automatic domain bypass. PT, HM, SB and ST used to collide with
unrelated categories. Their valid IP ranges and explicit rules remain. If a
previously affected selection is still enabled, Home can explain the change
without blocking unattended connection.

The configuration store preserves its first backup and a separate
`.json.before-groups.bak` migration copy. Keep a protected backup before
updating. Older engines cannot open schema 32. Legacy clients cannot overwrite
a group plan by submitting an incomplete profile. A stale edit must be reloaded.
An [account export](CONFIG_IMPORT_EXPORT.md) is not a backup of routing data.

| Limit | Scope |
| --- | --- |
| 32 groups, 8 backups per group, 128 rule bindings | Per shared plan, up to 96 KiB serialized |
| 16 MiB input, 32 MiB decoded | Per MRS file, with additional structural and complexity limits |
| 24 MiB on 32-bit, 64 MiB on 64-bit | Aggregate compiled external indexes |
| 256 MiB | Stored MRS objects. Collection preserves active, disabled and rollback references, with a 24-hour grace for recent drafts. |
| 8,192 aliases and 8,192 address hints | Per routing session. Exhaustion refuses new ambiguous mappings. |
| 48 MiB Android 32-bit, 128 MiB Android 64-bit, 256 MiB desktop | Shared userspace TCP socket buffer limits, separate from L4 buffers and total process memory |

## 中文操作指南

1. 进入 **设置 → 分组分流**，开启 **启用分组分流**。打开 **规则库**，选择内置服务、导入本地
   `.mrs`，或授权一个返回 MRS 的 HTTPS 地址。地区与服务 IP 库按需下载 Loyalsoldier
   的列表，不会按语言或地理位置自动添加。
2. 选择现有分组或新建分组。选择国家默认走 WARP，选择链式代理只绑定该配置。
   例如，可以把葡萄牙的目标 IP 交给韩国组处理。目的地和出口分别设置。
3. 按顺序添加备用出口。指定国家的分组会核验每条候选路径的实际出口，包括备用。
   有语音或游戏需求时可开启 **必须支持 UDP**，验证会通过所选出口访问 Cloudflare STUN。
4. 在域名和 IP 两份列表中分别调序。用 **匹配预览** 查看命中来源、优先级和出口。
   只填域名不会联网查询 IP。连接中开启或关闭整个分组功能会让 Usque 重新连接，
   中断所有经 Usque 的连接。取消确认即可继续使用当前配置。
5. 从首页 **分组出口** 查看各组状态或切换单组。主动改选、撤销授权、更新订阅或调整
   规则导致实际出口变化时，受影响的旧连接会结束。其他组可以继续使用。
6. 开启 **启动时准备出口** 后，应用会提前联系所需服务器。预连期间应用尚未接管流量。
   点击连接后，各出口分别验证和放行。Android 进入后台 30 秒后释放闲置预连，
   桌面最小化时保留。关闭分组会停用预连，下次开启分组时会恢复之前的预连偏好。
   连接速度受网络、地区和服务器状况影响。

原有手写规则、广告拦截和地区直连仍在 **设置 → 分流设置** 中管理。升级不会自动
启用分组。旧版 PT、HM、SB、ST 的同名分类不再自动触发域名直连，仍保留有效地区 IP
和明确规则。历史手写域名迁移时统一大小写和末尾根点，保留规则标识和动作。
遇到共享 IP 的应用可优先使用选择性 Fake-IP，需要真实地址时可添加例外。
分组模式接管的 TCP 和 UDP 53 端口查询使用所选出口的 DNS。应用内的加密 DNS 可能
隐藏域名。虚拟地址在同一会话内不会转给其他域名，重启后旧地址段会隔离 210 秒。
关闭分组后，普通模式在保护期内也拒绝使用这些旧地址。本地占用记录只保存地址段
的使用状态和到期时间，不保存域名或实际访问地址。
