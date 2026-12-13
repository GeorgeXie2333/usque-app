# Desktop per-app routing / 桌面分应用代理

**Status: prototype.** The desktop settings entry stays hidden. No Windows,
Linux or macOS application receives a physical-network exception from a saved
selection. Existing [routing rules](ROUTING.md), DNS, Kill Switch, proxy
frontends and Android per-app behavior continue to apply.

**当前为原型阶段。** 桌面设置入口暂不显示。保存列表只生成本机草稿，不会让应用绕过隧道。
现有分流、DNS、Kill Switch、代理输出和 Android 分应用设置保持原行为。

## Storage and compatibility

The authenticated Control API separates draft support (capability 66) from
enforcement (67). The current Engine reports enforcement as false. The
desktop editor requires both capabilities. Legacy capability 65 is false,
and requests 55 and 56 return `PER_APP_UPGRADE_REQUIRED`. A v1 list is at
most a draft. It is never loaded on the connection or resume path.

1. Read the draft with request 58. A missing file produces Off with an opaque
   revision. Malformed or unreadable data produces an error. The editor must
   not replace a failed read with an empty selection.
2. Save with request 59, the revision just read and a fresh UUID v4 operation
   ID. Response 33 confirms storage only. Within the same Engine epoch the
   latest identical save can be retried. Conflicting edits require a reread.
   Unconfirmed replies never count as a successful save.
3. Clear All Data invalidates the old revision epoch and removes the draft.
   An earlier write cannot recreate the file through an old revision in
   the same Engine. Restarting the Engine also requires a fresh read.

The per-user draft is shared across accounts. Lists are separate, each has a
512-entry limit, paths have a 4,096-byte UTF-8 limit, and the document has a
256 KiB cap. Path syntax is checked without resolving network shares. The
Windows catalog (request 57, response 32) is an on-demand, bounded listing of
local candidates, with at most 64 entries per page. Its results are display
hints only. A path, launcher, process ID, socket table row or cached UDP tuple
cannot establish ingress ownership. Keep path lists out of logs and exports.

## Proposed enforcement contract

These rules apply to the decision model and tests. They do not alter the
ordinary router. Before activation a future client must disclose conflicts
with LAN exceptions, existing DIRECT rules, DNS and proxy outputs.

| Situation | Required result in the strict policy |
| --- | --- |
| Ordinary ingress A, including unattributable traffic | VPN or reject. A destination hint alone cannot grant direct access. |
| Exclude mode | Only a positively verified listed application can enter the restricted ingress B. |
| Include mode | Only confirmed eligible applications outside the protected and reserved sets may enter B. Newly installed, shared and unknown owners stay protected. |
| IP REJECT, stale admission, retired queue or protection outage | Drop before allocating a socket or consulting a previous NAT authorization. |
| DNS and UDP/443 | Keep internal DNS in the protected resolver. Reject external 53/853 and enforce an enabled application UDP/443 block on both lanes. |
| Explicit PROXY on B | Reject if safe forwarding to the intended tunnel cannot be established. |
| Other eligible traffic on B | Require the current protected egress lease. No MASQUE fallback on setup failure. |

Each authorization domain needs an isolated gateway, return path and
generation. After every asynchronous preparation, recheck the service epoch,
owner, operation, session, network, policy, routing and ingress versions.
The model also checks mapping ID, grant and both endpoints before reuse.
A successful Control write is never evidence that an ingress is active.
An authenticated disconnect that releases protection is distinct from a
tunnel failure or a late packet on a retired ingress.

## What has to be proved on each platform

- **Windows.** The read-only Agent preflight probes the exports of
  [Connection Policy](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmconnectionpolicyadd0).
  Export availability is insufficient. The first trial has one user and one
  Win32 image. Independently confirm the image cannot be replaced by an
  untrusted user. Verify that outbound TCP, connected and unconnected UDP,
  IPv6 and mapped addresses reach the intended interface without a global
  default route for B. Prove that a different user or explicitly bound
  application cannot enter B. Exclude all virtual interfaces from physical
  selection. Require actual policy readback, safe revocation and recovery.
- **Linux.** Verify a controlled launch scope before the first socket is
  created, including single-instance apps, inherited sockets, cgroup identity
  changes, nftables readback and final egress after policy routing. A desktop
  launcher path cannot grant its interpreter or shared host a bypass.
- **macOS.** Establish verifiable flow identity, signing and distribution,
  extension approval, protection on loss of permissions, compatibility with
  the [existing Agent](MACOS_TUN_AGENT.md), and behavior of shared helpers.
- **All platforms.** Exercise both directions, existing UDP tuple reuse,
  delayed replies, DNS, explicit rules, address-family loss, sleep, interface
  changes, Engine and Agent faults, upgrade and cleanup. Confirm support
  separately for CONNECT-IP, L4 and every final chain frontend. Never infer
  platform support from a successful save or a loopback test.

The workstation tests use synthetic observations and loopback sockets.
They install no selection rule, additional TUN, WFP session or physical
route. The offline Windows trial keeps rule readback separate from delivery.
For each address family it checks TCP, connected UDP and unconnected UDP
from the selected image and a control image. Missing samples, a repeated
family, stale scope or an unexpected interface require cleanup. A delivery
match in this model cannot enable the backend.

### Windows feasibility finding

The initial Windows 11 x64 experiment on the design at
`431c63a78a8845d007bec66174929ab8e86dea21` saw ordinary delivery despite
successful policy readback. That run omitted the global policy-routing
state. Its IPv4 variants with extra address settings also used the wrong
byte order. Do not infer that Windows cannot steer application traffic.

The [Microsoft SDK source](https://github.com/MicrosoftDocs/sdk-api/blob/656e9656bfaef34dd29cd7ee9e1146aec17e924c/sdk-api-src/content/fwpmu/nf-fwpmu-fwpmconnectionpolicyadd0.md#L115-L125)
requires policy routing for each address family. Optional source and
next-hop addresses use network byte order. The
[global settings](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/netsh-interface)
are shared with other applications. Closing a dynamic WFP session does
not restore them. The current client leaves them unchanged. A backend
depending on these settings must fail closed if their active state is
unknown.

A follow-up on the design at `928911375df09b55b68da4d8a0c09a020f469cae`
used disposable SDK probes and an independent VM observing two private
links. The test VM initially had both settings disabled. Only the active
settings were varied. With the same application, protocol, user and
interface selection, TCP, connected UDP and unconnected UDP followed the
requested link for each enabled family. Disabled families and the control
application used the ordinary link. With a less preferred route to the
test destination, a separate Wintun adapter also received TCP and UDP for
both families. This tested specific destinations without a default route
on the restricted interface.

**Removing the policy did not revoke an existing UDP socket.** After the
policy owner exited, independent readback confirmed that the object was
gone. A fresh socket used the ordinary link. The original socket still
reached the other link. In a separate run a temporary block interrupted
that traffic, then the same socket resumed sending on the restricted link
after removal of the block.

Keep enforcement disabled. Retire forwarding authority before removing
rules, drain the old device and prove that existing sockets cannot use a
successor. Verify other users, explicit binds and changes by other network
software independently. These experiments did not exercise an integrated
VPN client or a signed release candidate. Public network leak checks and
protected release runs remain `not_run`.
Follow the existing
[reliability evidence rules](RELIABILITY_TESTING.md). Protected runs remain
supplemental to the project's publication process.

## Current implementation boundary

Capability 67 stays disabled. The Windows Agent library can stage a separate
unconfigured Wintun adapter. No preference, command-line option, IPC request
or catalog entry calls this path. The Engine still has no production provider
for the restricted packet ring. There is no automatic selection rule.

### Windows prerequisites and ownership

1. The read-only preflight rechecks the authenticated Engine process object,
   pins a Win32 image and its ancestors on a local fixed volume, verifies
   ownership and write access, and compares the SDK App ID with the NT
   path. These checks cannot identify the origin of a shared host's traffic.
2. The Agent queries the active IPv4 and IPv6 stores through the protected
   system copy of `netsh.exe`. Both must report enabled. The parser requires
   an active-store header with a matching English or UTF-8 Simplified Chinese
   field label. A hidden process may use a different language from a console
   on the same machine. Unsupported, missing, conflicting, oversized or late
   output fails closed. The Agent never changes either global setting.
3. Staging requires the active operation, matching journal generation,
   managed primary device and live packet and tunnel leases. It refuses
   outstanding egress permits, probes and endpoint candidate sets. Keeping
   a connected primary endpoint authorized across a topology change still
   needs integration and testing.
4. The Agent records a fresh GUID before native creation. It verifies the
   device and excludes both managed adapters from physical route and DNS
   selection. The staged device has no assigned tunnel addresses, application
   policy, routes or packet session. Its receipt grants no forwarding rights.
5. Cancellation, explicit retirement and primary shutdown all retire the
   same device. A changed device record invalidates physical grants inside
   the service mutation lock. The old lease cannot retire a successor even
   if Windows reuses numeric interface identifiers. See the
   [recovery journal contract](windows-lifecycle.md#restricted-device-recovery).

To check the actual read-only preflight, build the Windows tests with the
[Windows Rust helper](../CONTRIBUTING.md#windows-rust-and-msi-authoring).
Run the Agent library test executable printed by that command with
`--ignored --exact windows::server::tests::pipe_reuse_tests::authenticated_preflight_matches_both_active_stores`.
It uses a local test pipe and the system `where.exe` as a file fixture. It
does not execute that image or require enabling policy routing. Avoid running
the entire ignored suite on a workstation. Other fixtures require isolation.

### Transport and revocation

The transport exposes `run_restricted_ingress` for a verified Exclude device.
The `run_restricted_ingress_with_ready` variant acknowledges the expected
binding after stack initialization and a fresh authority check. The caller
must still verify the binding against the live operation and monitor the
pump. Dropping the future does not confirm shutdown.

The pump owns its own userspace stack and NAT table. It accepts CONNECT-IP
with tunnel DNS and no LAN, domain routing, Ads, proxy listeners, chain or
DIRECT exceptions. Unsupported combinations are refused. IP REJECT and
explicit PROXY cannot reach a physical socket. TCP and UDP each need a live
endpoint lease issued for the exact network generation. There is no tunnel
fallback on this ingress. Queue closure, lost authority or network changes
end the pump. After 16,383 allocations the next new flow requires a fresh
device epoch so delayed packets cannot be matched to recycled gateway ports.
The backend must handle that replacement before advertising support.

Restricted sockets require independently monitored leases. On Windows the
Engine reuses the dedicated authorization pipe for its final physical-network
check. Pipe closure, errors or unexpected bytes during forwarding invalidate
the lease. A disconnect during setup permits a bounded read-only refresh.
The rejected socket never gains authorization from that refresh. A delayed
pipe close can release only the original registry entry.

Before any live integration, bind the real device and application admission
to one authority. On withdrawal, invalidate that authority, wait for socket
workers and the stack, drain the ring, and independently confirm release of
permits and removal of OS policy. Verify exclusive delivery, coverage beyond
the fixed lab destinations, late UDP, other users, explicit binds, network
changes and crash recovery against the integrated build. A pipe EOF alone
cannot prove those properties.
