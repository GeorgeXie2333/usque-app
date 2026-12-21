# Desktop per-app routing / 桌面分应用代理

Windows can send selected desktop applications through a separate, guarded
direct path while the rest of the computer uses a VPN tunnel. Direct traffic
can expose the physical network's public IP even with Kill Switch enabled.
Review every program path before enabling it. The exception ends with the
connection. Saving the list alone leaves routing unchanged.

Windows 可以在 VPN 连接期间让指定程序直连。即使启用 Kill Switch，直连程序访问的网站
也能看到物理网络的出口 IP。启用前请核对每个程序的完整路径。仅保存名单不会改变流量
走向。断开后需要重新确认才能启用。

## Using the Windows feature

1. Connect a dual-stack CONNECT-IP tunnel with tunnel DNS and Kill Switch.
   Disable local HTTP and SOCKS5 listeners, the system proxy, LAN access,
   chains, ad blocking, private network rules, Mesh inbound, domain rules and
   other direct routes. The active settings and the actual routing table must
   agree. The built-in DNS listener can stay active on the tunnel.
2. In **Settings → Per-app proxy**, choose a program or enter its full
   executable path. Prefer installed, standalone programs in Program Files.
   The list searches both Program Files folders to a depth of three
   subfolders. If a program is missing, choose the folder icon to pick its
   file, or type the path and select **Add app**.
   A browser and its updater, launcher or helper can have separate identities.
   One executable can serve several profiles. A selection covers all of that
   user's instances of the executable, including new connections in existing
   instances.
3. Choose **Direct** to allow only the saved Direct list. Choose **Through
   Usque** to give the protected list priority. Under **Edit**, select the
   programs to protect first, then switch to **Direct** in the same editor
   and pick the other programs you want to allow. An overlapping entry
   stays protected. The Direct count and the editable list exclude it.
   With no eligible direct programs, the VPN already protects the whole
   list and no exception can start. In either mode, unlisted programs and
   new installations stay on the protected path.
4. Save, then choose **Use for this connection**. Confirm the exact direct
   programs shown. If the saved selection changes before confirmation,
   refresh the list, review the paths again and confirm the new selection.
   The active count tells you how many programs have permission. Reopen
   the apps to start new flows. Existing connections can keep their
   earlier path or close.
5. Choose **Stop app routing** before editing. A network change, sleep,
   hibernation, reconnection or loss of verified protection can interrupt
   app routing. Refresh the status and review the lists again.
   If retirement cannot be confirmed, disconnect the VPN and let the matching
   Agent finish recovery before retrying.

A direct app can still use system DNS. Its new TCP and UDP queries to
port 53 also follow the VPN by default, even if the app chooses its own
resolver. The resolver can therefore return a different address than it
would on the physical network. The direct path blocks port 853. DNS over
HTTPS can follow a direct app's ordinary HTTPS traffic.

If the Engine stops unexpectedly, application routing ends. The running
Agent keeps the tunnel's protection during a 30-second reattachment
window. If the Engine does not return, the Agent restores the previous
network settings. Once restoration finishes, apps can use the regular
network again. Disconnecting the VPN intentionally also ends protection.
Restarting Windows clears app routing. Wait for the VPN to reconnect
before opening apps that must use it. The connection's Kill Switch does
not cover early system startup.

The Windows session accepts up to 16 direct and 16 protected executables,
with 48 KiB of paths in total. Use classic Win32 programs with unambiguous
ASCII paths on fixed local volumes. Remove paths containing `~` and duplicate
entries that differ only in letter case. You can save a list for later
editing even if these checks prevent activation. Paths with short names,
links, reparse points, writable program locations or case-sensitive directory
components can be refused. Windows components and known shared runtimes are
excluded. A path picker or catalog entry does not guarantee eligibility.
Stop the session before updating selected programs because their files and
parent directories are held open during verification and use.

### Windows route policies

The [Windows Connection Policy API](https://github.com/MicrosoftDocs/sdk-api/blob/656e9656bfaef34dd29cd7ee9e1146aec17e924c/sdk-api-src/content/fwpmu/nf-fwpmu-fwpmconnectionpolicyadd0.md#L115-L125)
requires routing policies for each IP version. These are machine-wide
settings. Usque only reads the active stores and leaves them unchanged.
The checks require recognizable English, Simplified Chinese or Traditional
Chinese text in UTF-8 from the protected system copy of `netsh.exe`.
The active-store heading must match the language of the route policy label.
A disabled, unknown, conflicting or timed-out result prevents activation.
The rest of the VPN can still run.
When the operating system lacks the required exports or the connected
Agent lacks application support, the editor still lets you save lists.

An administrator can inspect the current settings with these read-only
commands.

```powershell
netsh interface ipv4 show global store=active
netsh interface ipv6 show global store=active
```

Look for **Route Policies**, **路由策略** or **路由原則** for each IP version.
If both values already say `enabled`, leave the settings alone.
A different output format or a failed query can also prevent verification.
On a managed PC, ask the administrator to check compatibility with other
VPNs and network policies.
Only the administrator responsible for the machine should decide whether
to enable these [global settings](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/netsh-interface).
Before changing a managed configuration, record both original states and
obtain approval from the administrator. For a temporary session, use an
elevated terminal and enable only a disabled family in the active store.
Check both values again before starting app routing. After disconnect,
restore each changed family to its original state and verify both values.

```powershell
netsh interface ipv4 set global routepolicies=enabled store=active
netsh interface ipv6 set global routepolicies=enabled store=active
```

Use `routepolicies=disabled` with the same family and store to restore an
originally disabled family. A reboot can also reset active settings. Never
use these commands as a development workstation check.

## Windows 使用说明

1. 使用双栈 CONNECT-IP 隧道，选择隧道 DNS，并开启 Kill Switch。关闭本地和系统代理、
   局域网访问、链式代理、广告拦截、私网规则、Mesh 入站、域名规则和其他直连规则。
   隧道上的内置 DNS 监听可以保持开启。
2. 在**设置 → 分应用代理**中选择本机安装的程序，或输入完整的 `.exe` 路径。
   列表在两个 Program Files 目录下最多查找三层子目录。找不到程序时，请点按
   输入框里的文件夹图标选择文件，或输入路径后选择**添加应用**。
   “直连”模式只允许直连名单中的程序直连。“代理”模式下，两份名单重叠时优先走隧道。
   在“编辑”处先选需要保护的程序，再切换到同一编辑区的“直连”名单，勾选允许直连的
   其他程序。两份名单重叠的程序不会出现在这里的直连候选或计数中。没有可直连程序时，
   所有程序已经受隧道保护，无需启用例外。两种模式下，未列出的程序、新安装的程序
   和未知流量仍受保护。启动器、更新程序和子进程按各自的可执行文件判断。
3. 保存后选择**为本次连接启用**，核对完整路径并确认。等到页面显示已允许直连的应用数量，
   再重新打开相关程序。既有连接可能保持原路径或断开。同一用户使用同一可执行文件的
   多个实例共享相同规则。若确认前保存的名单已变更，请重新读取，核对新名单后再确认。
4. 编辑名单或更新所选程序前，请先**停用分应用代理**。切换网络、唤醒或重连后请检查状态，
   重新确认要直连的应用。计数表示获准的程序数，程序是否正在联网取决于它自己的行为。
   若无法确认停用，请先断开 VPN，让与当前版本配套的后台服务完成清理。

直连程序仍可使用系统 DNS。程序自行选择解析器时，发往 53 端口的新 TCP 和 UDP
查询默认也走隧道，因此解析结果可能与本地网络不同。直连路径会拦截 853 端口。
通过 HTTPS 发送的 DNS 查询可能随该程序的普通 HTTPS 流量直连。

Engine 意外退出会结束分应用代理。只要 Agent 仍在运行，它会在 30 秒的重新接管期内
保留主隧道的网络保护。若 Engine 未能重新接管，Agent 将恢复原网络设置。
恢复完成后，应用可以再次使用常规网络。主动断开 VPN 也会解除连接期间的保护。
重启 Windows 会结束分应用代理。连接期间的 Kill Switch 不覆盖系统引导早期。
请等 VPN 重新连通后，再打开必须走隧道的应用。

每次最多确认 16 个直连程序和 16 个受保护程序，路径合计不超过 48 KiB。
支持固定本地磁盘上的传统 Win32 程序。当前要求 ASCII 路径，优先选择安装在
Program Files 中的程序。请移除包含 `~` 的路径，以及仅大小写不同的重复路径。
这类名单仍可保存和修改。共享运行环境、系统组件、短路径、重解析点、用户可改写的
目录和无法核验的程序可能无法启用。

Windows 必须为 IPv4 和 IPv6 同时启用路由策略。上方的 `show global` 命令可只读查询。
这是整台计算机共用的设置，由管理员决定是否调整。Usque 不会自动修改。
临时启用时，管理员应先记录两项原值，核对其他 VPN 和组织策略。仅在提升权限的终端中
为原本关闭的地址族执行上方的启用命令。断开后按原值恢复，并再次查询确认。
当前可识别英文、简体中文和繁体中文的 UTF-8 输出。请分别查看“路由策略”、
“路由原則”或“Route Policies”。若两项已是 `enabled`，请保留原值。查询失败、
格式无法识别或超时也会阻止启用。

## Control and Agent contracts

The authenticated Control API separates storage, capability and activation.

| Operation | Wire contract | Guarantee |
| --- | --- | --- |
| Read or save | 58 / 59 → 33, capability 66 | A revision and a UUID v4 operation ID protect updates. A receipt confirms storage only. |
| Discover apps | 57 → 32 | Bounded, on-demand listing of local candidates. Pages contain at most 64 entries. |
| Observe a session | 60 → 34, capabilities 67 and 68 | Ready, active and interrupted are distinct. An interrupted session reports zero direct apps. |
| Enable or stop | 61 → 34 | A fresh token and operation ID fence the current connection. Activation also requires the saved revision and the reviewed scope. Stop never needs the file. |
| Agent preparation | 40 → 21, Agent capability 25 | One authenticated pipe owns preparation, publication and retirement. Only preparation returns duplicated handles. |
| Application socket | 41 → 15 | Each numeric target, protocol, interface and network generation must match the current published ingress. |

Control capability 65 stays false. Legacy calls 55 and 56 return
`PER_APP_UPGRADE_REQUIRED`. Version 1 selections are never activated on
startup or resume. The draft is local to a user and shared across accounts.
Storage allows 512 entries per list, 4,096 UTF-8 bytes per path and a
256 KiB document. Clearing data invalidates old revisions. Local details
such as executable paths, local application catalogs, tokens and packet
handles stay out of diagnostic JSON and debug representations.

Each version 2 write stores a fresh random nonce. The revision returned
to the editor binds the normalized mode, both lists and the receipt fields.
Changing a program or the mode invalidates an earlier review even when
the stored UUIDs stay the same.
The Engine checks it on activation and the store compares it under the
write lock. The revision detects changed content. The authenticated session
and the platform checks still determine whether a grant can start.

Each Windows catalog request has a three-second deadline and inspects
at most 16,384 directory entries. Breadth-first discovery limits the queue
to 1,024 directories. It skips reparse points and offline files, and uses
the Agent's shared list of reserved executable names. Discovery is best
effort. A missing application can still be selected with the file picker.

## Admission, routing and recovery

The Windows Agent pins the authenticated process object, selected executables
and protected ancestors, verifies file ownership, volume and file IDs, and
checks each SDK App ID against the NT path. Some installed browsers use
[conditional permission entries](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-dtyp/a7a7c600-5a5f-4391-b6fe-d073ce8e8a77).
For images and their ancestors, the Agent treats a conditional allow as
always applicable and accepts only a read and execute mask. Private drafts
keep their stricter access checks. The Agent rejects collisions across both
lists. The privilege boundary uses an application ID and the authenticated
user SID at WFP classification time. No process table, PID guess or cached
UDP tuple grants direct access.

The active primary Wintun keeps its ordinary routes and DNS. Every approved
direct executable gets its own IPv4 and IPv6 host addresses with
`SkipAsSource` on that adapter. Each permit matches only the corresponding
executable and user. Two programs contacting the same peer from the same UDP
port therefore occupy separate mappings. The Agent reserves the full group
before preparation. A retired address cannot be assigned again during that
Agent process. The Engine checks the image count on both replies.
The Agent checks for route conflicts and verifies the device GUID, interface
index and LUID, strong-host behavior and forwarding state. It stages deny
filters before adding addresses. A second transaction selects the source
and next hop for admitted TCP and UDP connections only after the Engine
acknowledges a separate packet ring and stack. No new system default route
or physical-interface exception is granted to the selected executable.

A policy change can cause the first reply on an outbound flow to be
reauthorized at the outbound ALE layer. The
[Microsoft reauthorization contract](https://learn.microsoft.com/en-us/windows/win32/fwp/ale-re-authorization)
allows missing next-hop fields on such replies. Their separate permit
requires reauthorization and the exact tunnel arrival interface, in addition
to the same user, executable, local address, protocol and local interface.
Normal authorization still requires the intended next hop.

The primary pump isolates both directions. Retired sources cannot fall
through to the main queue. An ordinary return cannot target a restricted
address. The restricted stack checks the actual routing revision, physical
network, app grant and socket lease. IP REJECT, unsupported explicit PROXY,
external DNS on 53/853 and a configured UDP/443 block prevent direct access.
The [Windows connection policy](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmconnectionpolicyadd0)
excludes loopback destinations and remote port 53 from source selection
for both address families. The Agent verifies the port, its 16-bit type
and the comparison operator on readback. A browser resolving a name before
the system cache is warm can send the query through the primary tunnel.
The restricted queue still denies DNS on either port, including traffic on
a previously selected socket. Explicit physical binds remain guarded.

A gateway port can recur. Each reservation also carries a never-repeated
client endpoint inside the private stack. Both endpoints and the protocol
must match on return. The original addresses are restored before injection.
A late packet for a retired mapping cannot match a new reservation that
uses the same gateway port. A network change, socket authorization loss or
unavailable protection revokes the ingress. Unverified cleanup remains in
the [recovery journal](windows-lifecycle.md#restricted-device-recovery).

Network availability alone does not establish that the user's chosen path
is unchanged. Consent binds the current tunnel operation, reconnection
count, Engine and Agent network generations, routing revision and awake
period. A delayed confirmation cannot start a grant on a later connection.
Changing the ad blocking switch invalidates consent even if the ordered
rule list and its revision stay the same. A new grant requires both the
applied profile and the live ad blocking switch to have blocking off.

The Agent arms [IP Helper route notifications](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-notifyroutechange2)
before the first address write. Windows can deliver events in batches
several seconds after the corresponding change. A host route addition must
match a planned address, interface index, LUID, host prefix and on-link
next hop. A delayed deletion must match the same fields for an address
that this packet pump already retired. Only complete groups whose address
deletions succeeded and whose routes were confirmed absent qualify. The pump
remembers at most eight such groups for ten seconds. A notification can
match only once, even across successive grants. Current address deletions,
duplicates, incomplete keys and unexpected changes signal the active app
queue's shutdown event. Cancellation precedes address removal.

While an offer or grant is live, each Windows process shares a
[suspend and resume subscription](https://learn.microsoft.com/en-us/windows/win32/api/powerbase/nf-powerbase-powerregistersuspendresumenotification).
A suspend notification invalidates outstanding offers and wakes an idle
supervisor to retire the grant. A resume notification also changes the
generation, even if Windows omitted the suspend notification. The callback
does no network or filesystem work. The last observer unregisters.
Unconfirmed unregistration prevents new grants in that process.

A power notification can be late. Queue and socket checks independently
compare two Windows interrupt clocks. [Unbiased interrupt time](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryunbiasedinterrupttime)
excludes sleep and hibernation, unlike [interrupt time](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryinterrupttime).
An unreadable or changed difference retires the exception. Wall clock
adjustments do not grant access.

An Agent-initiated withdrawal fences the queue and releases socket
permissions before waiting for the Engine's final request. The original
authenticated pipe stays open briefly to acknowledge verified cleanup.
A closed pipe, a timeout or an unreadable record never confirms retirement.
An interrupted session with an applied revision still has a grant to stop.
An interrupted session without an applied revision means the Engine has no
remaining grant and cannot verify cleanup. Disconnect the VPN in this case.
The editor reloads after it observes the disconnect.

### Earlier Windows experiments

The initial Windows 11 x64 experiment on the design at
`431c63a78a8845d007bec66174929ab8e86dea21` observed ordinary delivery despite
successful policy readback. That run omitted global policy routing and used
the wrong byte order in IPv4 address settings. Source and next-hop addresses
require network byte order.

A follow-up on the design at `928911375df09b55b68da4d8a0c09a020f469cae`
used disposable SDK probes and an independent VM observing two private links.
Both active stores initially had routing policies disabled. For each enabled
family TCP and both forms of UDP followed the selected interface. The control
application and disabled families kept their ordinary path. A separate
Wintun adapter also received TCP and UDP for specific test destinations
with less preferred routes and no default route.

In that experiment an existing UDP socket kept its path after policy
removal. An independent query confirmed that the rule was gone. Blocking
the flow temporarily stopped delivery, which resumed after block removal.
The integrated design therefore retires the forwarding queue and its socket
leases before releasing the guard. Those earlier probes did not exercise
an integrated VPN client or a signed release. Public network checks and
protected runs for both experiments remain `not_run`. Their design revisions
do not identify all of the disposable test code.

## Validation boundaries

An isolated Windows 11 Enterprise evaluation guest and a separate Linux
observer exercised the native Agent and Engine over private links with a
local TLS-pinned HTTP/2 and HTTP/3 CONNECT-IP peer. Tests compared identical
program bytes under different paths and the same path under different
users. They also exercised an installed browser and system name resolution.
Tests covered TCP, connected and unconnected UDP, IPv4, IPv6, mapped
addresses, first replies after WFP changes, explicit binds, stale commands,
late replies between executables sharing a UDP port, active-store changes,
physical DNS changes, IPv6 and dual-stack default route loss, S3 standby,
S4 hibernation and separate Agent and Engine crashes. On a Windows 11 x64
guest, six consecutive S3 cycles with a power-aware build blocked the old
direct sockets, kept new probes on the primary tunnel and restored the
network configuration on disconnect. Other virtual CPU configurations
stalled during wake, including a control with no Wintun driver or Usque
process. The successful runs cover only the tested configurations.

A separate run used a standard Windows account, Flutter pointer events
and the native Windows pipe client with a development Engine endpoint.
The Service Control Manager started a development Agent from the stopped
state. Both list modes were tested through confirmation, cancellation,
activation and stop. The test clients checked the observed paths before,
during and after the exception. The service returned to demand start after restoration.

A Windows 11 Enterprise guest that had completed first-run setup loaded
all 15 expected persistent filters after an abrupt power loss. The
Windows startup audit and a read before Agent recovery agreed. An
installation in Windows Audit Mode did not retain those filters in
separate trials. The app grant was never adopted after a reboot. In
one run, IP Helper still reported a device after Plug and Play removed
it. The next service start confirmed its absence. See
[Agent recovery](windows-lifecycle.md#agent-startup-device-reuse-and-recovery)
for the limits of this protection.

These checks used different development snapshots, test fixtures, synthetic
accounts and private endpoints. Signed packages, public WARP egress and
other OS builds remain unverified in this lab.

Linux and macOS have no active exception from a desktop draft. Linux
requires a verified launch and socket ownership scope. macOS requires a
verified flow identity and an approved distribution path. Android keeps
its existing package-based controls. Do not infer support for these
platforms, L4, chain exits, arbitrary helpers or shared processes from
Windows results.

Follow the [isolation rules](../CONTRIBUTING.md#development-machines)
for native tests. The optional protected-runner jobs and any unobserved
platform or release-candidate combinations remain `not_run`. No packet
captures, raw guest logs, private identities or release artifacts belong
in this repository.
