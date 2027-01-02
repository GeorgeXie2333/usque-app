# Windows installer and service lifecycle

This is the maintainer reference for installation, Agent recovery, upgrades and
uninstall. User steps are in [Installation and removal](INSTALLATION.md).
Development-machine limits and isolated test requirements remain in
[Contributing](../CONTRIBUTING.md#development-machines).

Windows release binaries use the static MSVC runtime. This includes the
Agent invoked during installation, the standalone staged uninstaller, the
Flutter runner and its plugins. The build and release jobs check the staged PE
imports for external Visual C++ runtime dependencies. Service runtime fixes
by rebuilding and redistributing the affected binaries with updated MSVC
tools. A system-wide redistributable update cannot update a static copy.

Ordinary recovery journals use schema 7. Schemas 2–6 migrate conservatively.
Agents reject unsupported newer schemas. Agent protocol remains 3 and requires an
explicit capability for protected tunnel replacement. During HTTP/SOCKS VPN
settings or account replacement, the Agent journals a separate persistent WFP
guard before restoring the old operation and retains it until the successor
commits. An uncertain cleanup or RPC reply cannot authorize an unprotected
replacement. Explicit disconnect uses the authenticated abort path. Read the
[protected replacement contract](NETWORK_SETTINGS.md#protected-windows-operation-replacement)
for direct exceptions, failure handling and validation limits.

## Restricted device recovery

The [Windows application session](DESKTOP_PER_APP.md) uses schema 9 while an
application ingress is preparing, published or retiring. The record binds
the operation, managed device generation, packet session, network generation,
number of direct executables and a fresh nonce. The count and nonce identify
every address to check. It contains no paths, credentials, PIDs beyond the primary
owner, packet handles or application lists. It cannot reauthorize traffic.
The primary journal stays on schema 7 when no additional resources are owned.

Before publishing, the Agent writes the intent, reserves a separate queue,
installs the dynamic guard, assigns one IPv4 and one IPv6 host address per
direct executable and verifies readback. The Engine acknowledges a ready
consumer before selection. On
retirement the Agent first revokes the queue and its exact socket leases,
then removes only addresses it created and verifies WFP object removal.
An Agent restart requires absence of the old addresses on the recorded
adapter. A surprise power loss can leave a non-present Wintun device with
a Windows-assigned alias. Only a previous Agent's retiring app record can
use the offline cleanup path. The GUID, LUID and interface index must be
unambiguous. The virtual interface must report NotPresent, administrative
down, unknown media state, zero MTU and none of the app addresses. The
exact Wintun software device must be listed by Plug and Play and absent
from its present-device set. The Agent removes only that enumerated node.
It never reopens the device or writes addresses through a stale LUID.
Both Plug and Play and IP Helper must confirm removal. An ambiguous
identity or unverified app cleanup retains the recovery record. Once
all network effects are gone, the [device-only retirement rules](#agent-startup-device-reuse-and-recovery)
below still apply.
A failed app cleanup retries only its matching retiring ingress. The
same rule applies to a staged secondary adapter. Neither owner can request
a full tunnel rollback by failing to retire. Finish cleanup with the
matching Agent before downgrading.

The independent, unexposed secondary-adapter staging path uses schema 8
only while a secondary device record exists. Schema 8 requires the record,
and older schemas reject it. The record binds a fresh device GUID to the
operation, primary device generation and packet session. Creation intent
precedes the native call. Attachment adds the verified LUID and index.
Neither number alone proves ownership.

An interrupted operation may only retire that adapter. Recovery cannot
resume it, pool it as an idle primary or replace a protected tunnel while
it is present. Unconfirmed removal retains recovery evidence and protection
for a retry. After confirmed removal the Agent saves schema 7 without the
secondary record. An older Agent that supports only schema 7 cannot recover
an outstanding schema 8 record. Use the matching Agent to finish cleanup.
Schemas 8 and 9 are mutually exclusive. Neither permits replacement or
reattachment while an additional resource remains.

## Installer language and contents

The EXE has a native C++ setup window backed by WiX 5.0.2 Burn and the existing
MSI transaction. It initially selects the current Windows UI language and lets
the user change it before applying the transaction. It
ships Arabic, German, Spanish, Persian, French, Indonesian, Italian, Japanese,
Korean, Dutch, Polish, Brazilian Portuguese, Russian, Thai, Turkish, Ukrainian,
Vietnamese, Simplified Chinese, Hong Kong Chinese, and Taiwan Chinese
transforms, with English as the base and fallback. This choice affects the
installer interface only; Usque's language remains independently selectable in
the app.

The interactive installer:

- asks for administrator approval to install the Agent service (`usque-agent.exe`,
  service name `UsqueAgent`, display name "Usque Agent");
- lets you choose the install directory;
- installs the GUI, unprivileged engine, Agent, official Wintun DLL, and Start Menu shortcut;
- keeps that directory on a major upgrade;
- installs the Agent as a demand-start service and does not leave it running;
- does not start a VPN during install.

The setup and uninstall windows share the 21-language catalog in
`packaging/windows/setup/strings.json`. The MSI's existing custom UI remains
available for direct MSI deployments; the EXE suppresses that inner UI and
receives Burn progress, cancellation and files-in-use callbacks instead. The
outer window never substitutes successful progress for a successful final
transaction result. A same-version package with a different ProductCode still
uses the existing major-replacement policy, not MSI repair.

### Agent installation check

The deferred MSI action `ValidateAgentStartup` runs the installed Agent with
`--validate-only` as LocalSystem. A temporary sharing or lock violation on
Wintun, or a busy or access-denied first pipe instance, triggers up to five
retries after 50, 100, 200, 400 and 800 ms. Each attempt repeats the full
affected check. A persistent failure still rolls back the transaction. The
check never deletes a journal, takes over a pipe or starts a tunnel.

For this action the EXE keeps MSI error 1721 (could not run) or 1722 (failed)
separate from the final transaction result. For 1722 it looks for the Agent
exit code in at most the last MiB of new data in the current local Burn MSI
log. This optional hint has no effect on rollback or the process result.
If the log is unavailable or the exit code is unrecognized, the details
still identify the action and MSI error. No raw log text is exported.

| Agent exit (decimal) | Failed check |
| --- | --- |
| 41 | Initialization or path resolution |
| 42 | Recovery directory or file security |
| 43 / 44 / 45 | Wintun path or read / pinned hash / DLL load or exports |
| 46 | Recovery journal read or validation |
| 47 | Engine path or signer policy |
| 48 | Secure named pipe creation |

Details can also identify a Windows loader failure or illegal instruction
before the Agent can report its own result. For older builds, only share
the number from `CustomAction ValidateAgentStartup returned actual error code`
in the verbose MSI log. Exit 1 on those builds does not identify a substep.

### Setup completion

Burn also finalizes registration after an ordinary installation. The window
keeps installation wording when retaining those records, shows cleanup wording
when removing records, and preserves rollback wording after rollback starts.
Cancellation stays disabled throughout this finalization stage; its callback
does not establish installation success.

After successful installation, desktop-shortcut creation and login startup
are current-user operations outside the completed MSI transaction. The native
setup links the same shell-operation implementation as the Windows runner and
uses its in-process query/apply entry point, passing only the completed MSI's
known installation target. It never needs to launch the installed GUI to apply
these choices, including when a restart leaves an older GUI awaiting replacement.
The installed runner also handles `--query-setup-options` and `--setup-options` before
creating Flutter or starting the Engine. The latter accepts exactly one
`--desktop-shortcut=create|keep` and one
`--start-on-login=enable|disable|keep`. Its versioned JSON response reports each
option independently; retry does not repeat successful operations. Neither runner
command accepts an executable or filesystem target argument. New setup operations
reject elevated and service identities; they do not guess the original user
from an administrator token. The existing MSI `--remove-startup` path retains
its impersonation contract and removes only an owned desktop link with the
matching target and product marker. Unknown links and startup entries remain.
Desktop-link cleanup is best effort: an unavailable Desktop or a locked link
does not fail uninstall or add a user prompt. Startup-entry cleanup is still
attempted independently, including when COM initialization prevents link
cleanup, but the MSI action ignores its result: a leftover value only points at
the removed executable.

Successful installation that requires a restart still offers desktop and
login-startup choices. Opening the app is disabled until after restart. The
chosen shell operations complete before leaving or requesting restart; failed
items remain separately retryable. A retry after a failed restart-bound
completion returns to the restart choice instead of unexpectedly restarting.

Native setup links the hash-locked WiX API and DUtil libraries. The lock,
upstream provenance and license are under `packaging/windows/setup`; the
bundle includes the complete WiX license and notices. The release signs the
native setup EXE before embedding it, using the same identity as the MSI and
other first-party Windows executables. Installer EXE inventories include these
two native dependencies.

## Agent startup, device reuse and recovery

After installation, an interactive Windows user can start the Agent through
Usque without another UAC prompt. The service ACL grants that user only start
and status-query access; stopping, deleting, or reconfiguring the service still
requires an administrator. The Agent starts when the Engine first needs a
privileged operation. Without a managed device, it exits after 10 clean idle
seconds with no clients or recovery jobs. After the first TUN use, Engine holds
an independent device lease until the application fully exits. Normal
disconnect/reconnect reuses that device; it does not keep network configuration
or a packet session active while disconnected.

The service temporarily changes itself to automatic start before Usque records
or applies privileged network state. This lets the next boot recover an
interrupted VPN or system-proxy transaction. At startup it verifies the exact
adapter identity and the network resources needed for reattachment. A surviving
tunnel, or a lost Engine lease, gets a 30-second reattachment window.
When a live Engine lease ends unexpectedly, the Agent stops the packet
pump and withdraws application access. An incomplete detach or journal
write cannot shorten the protection window. The delayed cleanup checks
the operation and lease epoch. If the pump could not be stopped, a retry on
an attached pump also requires the exact journal generation at failure.
Opening or resuming a pump advances that generation.

When the Agent itself restarts, loss of its adapter is insufficient evidence
that a protected session ended. The Agent checks the recorded Engine PID,
process creation time against the pre-reconciliation journal timestamp, user
SID, installed image path and exit state. A live or unreadable owner delays
orphan cleanup and is checked again after each grace interval. This grants no
access. The authenticated pipe still enforces signer and ownership checks.
On unexpected Agent pipe loss, the Engine revokes the current grouped session
before reporting protection as unverified. This also stops its HTTP and SOCKS
flows, which can otherwise continue independently of the packet ring. A
verified successor has a separate session. Resume checks the
native adapter, network configuration and policy before exporting new handles.
Missing resources require protected replacement or explicit disconnect. When
no Engine remains, normal recovery restores network state, changes back to
demand start and exits.

Each packet session also owns dynamic WFP filters for TCP and UDP port 53,
including when Kill Switch is off. Loopback, the exact Wintun interface
and validated per-socket Engine grants take priority over the physical DNS
block. LAN exclusions cannot override it. Both physical families are covered
even with a single-family exit. Startup requires the Base Filtering Engine.
The dynamic session closes after packet shutdown or on Agent process death.
It does not turn on a persistent Kill Switch or classify encrypted web traffic.

The ordinary and replacement WFP providers identify the same Windows
service that owns the recovery journal. A provider or sublayer already
using a reserved key must match the expected ownership and attributes.
Before reattachment or relying on the source policy during replacement,
the Agent reads the provider, sublayer and each journaled filter in one
read-only transaction. Disabled rules cannot prove protection. Each
required Application Layer Enforcement (ALE) connection authorization layer
must have an unconditional block. Replacement and chain protection
require both address families.

Windows can assign a different sublayer weight when another provider already
uses the requested weight. The Agent selects a free weight in the same
write transaction that creates the provider. It tries up to 32 even weights
starting at `0x7ffe` for the primary sublayer and 32 odd weights starting at
`0x7ffd` for replacement, in descending order. It stores that choice in the
persistent provider and verifies the actual sublayer weight before commit.
Automatic endpoint preparation, tunnel commit and later reattachment all
use the same recorded weight, even if a higher weight becomes available.
Older providers without this record still require the original exact weight.
An invalid record, a mismatch or no available slot fails the operation.
Cleanup still removes the owned objects when they are disabled.

### Confirming Kill Switch removal

After stopping forwarding and revoking volatile grants, ordinary rollback
checks the provider, sublayer and filter identities in the deletion transaction.
It accepts the service-less provider from v0.4.0 for removal only. After commit,
the Agent verifies metadata removal and reads both ALE authorization layers in
a new transaction. Even one persistent permit or disabled filter prevents a
clean result. Dynamic DNS, LAN and socket filters have separate lifetimes.
During a protected switch, the replacement guard remains in its own namespace
until commit or authenticated abort.

The Agent checks again before discarding receipts. A failed check keeps the
operation available for recovery. A recorded deletion with residual rules
can retry the original keys under the same recovery operation after all
leases have ended. Ownership conflicts and unreadable policy never authorize
broader deletion. The Engine applies the same cleanup checks to hot TUN
detach and ordinary disconnect. It can retain an idle managed adapter.

Startup, admission and idle exit also check for policy without a matching
transaction. A missing or clean journal alone cannot authorize deletion.
If the Agent cannot establish absence, it withholds a clean reply and normal
idle exit, preserves the service start mode and reports blocked recovery.
An administrator must use the existing maintenance path for unowned rules.
Keep the journal. A later state request can verify that repair completed
without changing any filters. A pure proxy session does not start the Agent
for inspection.

Deep diagnostics use only a running Agent. They distinguish residual policy
from disabled rules and unknown state. A verified residual takes priority
over a saved proxy-only preference. No raw WFP records, addresses, executable
paths or filter identifiers are included in these observations.

Windows distinguishes [persistent and boot-time filters](https://learn.microsoft.com/en-us/windows/win32/fwp/object-management).
Persistent policy is loaded by the Base Filtering Engine (BFE). Usque
does not install boot-time filters or promise protection before BFE
initialization. An application grant never survives a reboot.

On confirmed shutdown/restart the Agent stops admitting operations, stops packet
forwarding, and restores network state within a 30-second service preshutdown
budget. Ordinary service stops retain the existing maintenance/reattachment
behavior. Interrupted or failed cleanup keeps its journal for the next start.

Unrestored connection effects keep the Agent available and automatic. When
only final device retirement remains, one bounded attempt can save a pending
device record and stop normally; the next Agent startup must recover it before
creating another device. Failed network cleanup or journal persistence cannot
use this exit exception. Starting a connection
first makes at most one authenticated, operation- and generation-checked recovery
attempt, before DNS or VPN startup. It never recovers an active session or another
user's transaction. Failed or timed-out recovery does not start a new tunnel;
the journal is retained and the app displays a recovery-specific error. Older
Agents without device-reuse capability require a matching application/Agent
update. New TUN requests cannot fall back to the old per-connection device
path. Do not delete the recovery journal to bypass an error.

### Wintun retirement after a long session

One worker owns the Wintun session. It validates the IP version and declared
length before allocating a send record, checks for shutdown within a batch
and stops the application return queue before closing the session. If a
packet was just injected, the worker holds the inactive session for the
remainder of a 100 ms quiet interval. The Agent joins it before reusing the
device or dropping the packet policy. This short interval limits overlap
with asynchronous network buffer returns. Wintun exposes no completion
barrier for those returns, so elapsed time cannot establish driver health.

Windows can finish removing the Wintun PnP instance while the exact
interface remains in `GetIfTable2`. On Windows 11 build 26300.9457 this
also occurred with a bare adapter after the Windows Network Setup Service
(`NetSetupSvc`) stopped on idle. Starting that service on demand cleared the
rows without opening another adapter. A successful device uninstall, absent
IPv4 and IPv6 bindings, or a down interface with unknown media state cannot
establish that retirement is complete.

During removal and recovery the Agent first allows two seconds for normal
cleanup. If the exact PnP instance is absent and the journaled interface
still matches, the Agent checks the local `NetSetupSvc` status. It can request
one [demand start](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-startservicew)
per pass when the service is stopped. It never stops the service, changes
its configuration or reopens Wintun. Service startup alone cannot clear a
receipt. Both the interface and the PnP instance must disappear within the
existing confirmation process. If Windows cannot finish cleanup, the Agent
retains the receipt for recovery. Passive diagnostics never start the service.

The active tunnel pipe can close before an intentional disconnect completes.
Its 30-second reattachment timer ends early only when the Agent has verified
network cleanup and durably recorded device retirement or a pending device
removal that permits service exit. The next startup checks any pending device
before accepting a new session. Pipe traffic alone cannot shorten or extend
the timer. Unconfirmed network cleanup retains the normal recovery rules.

Established CONNECT-IP reconnects reuse the physical-network observer described in
[connection recovery](h3-client-reliability.md#continuous-connect-ip-recovery).
The observer distinguishes confirmed `AGENT_PHYSICAL_NETWORK_OFFLINE` from failed
queries and older Agents' generic errors. This does not relax the Agent's startup,
exact-egress, cleanup or automatic-recovery checks.

When a verified physical network supports only one address family, a DIRECT
request for the other family returns `AGENT_DIRECT_FAMILY_UNAVAILABLE`.
The Engine rejects that request and keeps the current network generation
and existing leases. Offline, unreadable and stale network observations
still trigger their normal recovery paths. DNS selection still requires a
route through the interface that owns the DNS server.

The physical-network observer keeps a separate authenticated read-only pipe
instead of creating one for every 500 ms sample. Complete offline/unavailable
observations retain that pipe; cancellation, malformed frames, mismatched reply
IDs and connection failures close it. A replacement connection goes through the
normal caller authentication again. Each DIRECT socket still owns its own
egress-lease pipe. Its binding is verified through that same pipe before the
lease is handed to the socket lifetime; target, interface, operation ownership
and both network-generation checks remain enforced.

During application startup, a stopping service or a service with durable,
device-only retirement pending is a bounded admission transition. The Engine
closes each read pipe before waiting, allowing the old service to exit, then
reconnects and rechecks its negotiated capabilities. Capability changes,
missing device metadata, persistent recovery errors and owner conflicts remain
terminal. Only capability/state reads are retried; recovery mutations are not
replayed. The startup preflight retains one 30-second deadline and cancellation
releases the actual pending read. This behavior does not prove a successful
native restart or device retirement without snapshot-VM validation.

## System-proxy ownership and recovery

The system-proxy output points at an explicit loopback HTTP listener. Turning it
off restores the captured user settings: an originally disabled manual proxy
returns to disabled, while an originally enabled proxy returns to its previous
configuration. When the current server differs from both the captured and
applied addresses, cleanup preserves that replacement and its related settings,
including its PAC configuration. Captured/applied intermediate values remain
eligible for interrupted-operation recovery.

The Agent checks the resolved identity of the opened registry object before
reading or changing proxy values and uses that same handle throughout the
operation. A valid caller SID alone does not authorize a different resolved
object. Recovery retains its ownership marker until settings are flushed and
the change notification succeeds. Retrying after marker removal still flushes
and notifies, so an interrupted final step cannot become a false success.

The Engine observes the proxy lease independently of transport health. A lost
lease invalidates the reported system-proxy runtime state. Reattaching an active
tunnel closes the previous lease and restores any retained proxy receipt before
applying the replacement, without discarding the tunnel's persistent protection.
Failed frontend or tunnel-attachment changes restore the previous runtime when
possible; if that compensation fails, the connection stops and reports failure.

An unsuccessful proxy shutdown retains its recovery owner and operation ID even
after the lease pipe closes. A later explicit Disconnect or exit cleanup retries
that same operation over a new authenticated pipe, within one 30-second budget.
It never restores a successor transaction. The owner is released only after a
successful Restore reply confirms cleanup or a state query confirms fully Clean
platform state. An Active tunnel with an inactive proxy flag alone is not proof:
an unfinished proxy receipt may still need restoration. Fully Clean state also
confirms cleanup when the entire tunnel was rolled back after a sidecar failure.
Timeouts, cancellations and repeated failures retain the error and owner; they
do not permit a new connection or schedule an automatic Engine retry.

These ownership and failure paths have deterministic memory and named-pipe
tests. Those tests do not prove Windows Settings UI synchronization, connection
flags, WinINet notification across user/service contexts, or actual installed
Agent crash recovery. Those behaviors require snapshot-VM validation, including
the case where the Windows proxy was disabled before Usque enabled it.

### Review validation, 2026-09-30

The tested executable source is
`cfe17f53aa671f285fa465f9904e06ddc30c3585`, based on
`f29077a4d45d1c4dd6bc167eb644f4bcf32b5451`. The subsequent documentation-only
commit does not change that executable source. The four code batches are
`9799b8a` (frontend classification), `afeb24b` (Agent ownership/recovery),
`4628bca` (Engine leases/compensation), and `cfe17f5` (settings application).

| Review finding | Recheck and evidence |
| --- | --- |
| HTTP shutdown rebuilds unrelated outputs | Confirmed in the planner; fixed with hot classification and dependency tests. The real GUI request also exposed an earlier validation rejection, now covered by wire-input tests. |
| A saved proxy-off switch is never applied behind a busy executor | Confirmed with the fake Engine. Coalescing, runtime/state contention, HTTP-dependent shutdown, timeout, cancellation and failure tests cover the fix. |
| Expired proxy lease remains Active | Confirmed from ownership/health flow; fake pipe EOF and drop tests cover invalidation and pipe release. Existing-session Connect refreshes runtime health. |
| Reattachment duplicates a retained proxy step | Confirmed for retained applied and intended receipts. Capability/protocol, request-order and journal tests cover idempotent cleanup before replacement. |
| Failed hot changes lose previous listeners/proxy | Confirmed with injected runtime failures; compensation-success and compensation-failure tests cover restore or explicit stop. |
| Cleanup disables an externally selected replacement proxy | Confirmed with production recovery flow on memory settings; replacement configuration is preserved. |
| Failed final flush/notification is retried as success | Confirmed with production recovery fault injection; unfinished durability/notification remains retryable. |
| Caller SID validation does not constrain the resolved registry object | Confirmed from the registry API contract. Resolved-path rejection tests and a read-only real key-name query verify the new check; an attack was not executed. |

The workstation checks below completed successfully from the repository root
using Rust 1.97.1 and PowerShell 7. `python` denotes the verified Python 3.12.14
runtime executable used for the policy check.

```powershell
cargo fmt --all --check
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2
& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy
python tool/check_repository_policy.py
git diff --check
```

The x64-v2 Rust release compile-only check also completed successfully. No
package is part of this validation. The native resolved-key query was read-only and did
not read proxy values, create links, or change registry state.

Actual Windows proxy apply/restore and Settings UI readback, installed Agent
restart/crash recovery, VPN/platform restoration, registry-link attack
execution, and external leak observation are `not_run`. The specific reported
black-box UI failure has not been reproduced in a snapshot VM. Connection-level
flags and user/service WinINet notification remain unconfirmed causes; no raw
connection-blob or notification-architecture change was made on that assumption.

## Upgrade ordering and payload replacement

The newer-Agent-first ordering below was introduced in v0.2.5. It is retained
in v0.2.7; the original v0.2.4 package does not have these fixes. Compile-only
and MSI table checks do not prove a successful installed upgrade or recovery.

A running Usque process is asked to disconnect and exit through Windows Restart
Manager before any installed files are replaced. Usque treats that maintenance
request differently from an ordinary window close, so the close-to-tray setting
does not keep the process alive. If an older or unresponsive build cannot honor
the request, Windows Installer uses its bounded force-shutdown fallback; it does
not restart that process during the upgrade.

A major upgrade stops the Agent, installs the newer recovery-compatible Agent
inside the Windows Installer transaction, and then removes the older product.
The older package's recovery action therefore runs the fixed Agent from the
stable installation path while it restores Usque-owned WFP, route, DNS,
system-proxy, and Wintun state. Component reference counting keeps the new
files and service registration in place when the older product is removed. The
upgrade keeps user profiles, settings, logs, caches, Credential Manager
identities, and the recovery journal the new version needs.

Same-version replacements use an explicit payload overwrite policy
(`REINSTALLMODE=amus`) before file costing. This replaces equal-version and
unversioned application files together, instead of leaving an older Agent or
GUI beside a new Engine. All installed files must remain under the private
Usque installation directory; user data is not part of that payload. Product
downgrades are still rejected, and repair/modify/patch operations remain
unsupported. The setting is not a request to run an MSI repair.

This ordering is also the supported bridge from `v0.2.4`, whose Agent could
mistake asynchronous Wintun device removal for a permanent cleanup failure. A
user whose `v0.2.4` uninstall failed should use a verified official Windows
package from `v0.2.5` or later containing this bridge, then uninstall the newer version if
removal was the original goal. If cleanup still remains, report it with
sanitized diagnostics; development artifacts are not substitutes for the
official package.
Do not work around the failure by deleting the Agent, its recovery journal, or
Windows network objects manually.

Removing Usque's WFP objects is the only recovery step that can stop an
upgrade: a leftover block filter could leave the machine offline. If that
cleanup fails, the upgrade stops with an error. Every other journaled step is
still attempted, but its failure never rolls the upgrade back. Routes, DNS and addresses
on the Usque adapter disappear with it, a requested adapter removal finishes in
Plug and Play (at the latest after a restart), and any unfinished receipt stays
in the recovery journal. The newer Agent resumes bounded automatic recovery of
that journal when it next starts. If the Base Filtering Engine service is
disabled, no persistent filter can be loaded, so an unopenable engine does not
stop the upgrade; a stopped but enabled service still does.

## Uninstall and administrator automation

Confirming Uninstall keeps the original-user Rust/Win32 window open. A worker
thread installs an external MSI record callback and uses
`MsiConfigureProductExW` with `INSTALLSTATE_ABSENT`. Internal MSI UI uses
`INSTALLUILEVEL_NONE | INSTALLUILEVEL_UACONLY | INSTALLUILEVEL_SOURCERESONLY`,
preserving system UAC and source-location dialogs while the outer window handles
other transaction prompts. MSI can request a matching original package when its
cached source is unavailable. Rejecting this UI configuration stops before the
uninstall transaction. Quiet automation retains its silent launcher. After a
confirmed exit request, the Windows app stops sending connection notices while
the Engine closes. A cancelled shutdown query leaves notices active.

The uninstall transaction performs the following steps.

1. asks the GUI and Engine to disconnect and exit, with a bounded force fallback for an unresponsive older build;
2. stops the Agent;
3. removes Usque WFP Kill Switch objects;
4. restores journaled routes, DNS, and system-proxy state;
5. removes the Usque-owned Wintun adapter;
6. removes the service, program files, shortcut, and machine recovery state.

Only an Agent that cannot be stopped (step 2) or failed WFP removal (step 3)
can stop the uninstall. Steps 4 and 5 are best effort for the same
reasons as during an upgrade: adapter-bound settings disappear with the
adapter, a requested adapter removal finishes in Plug and Play, and a leftover
system-proxy value fails closed instead of leaking traffic. A clean journal
removes the whole `%ProgramData%\Usque\agent` directory, including leftover
temporary or backup files. An unfinished or unreadable journal and its
evidence files are kept instead, so a later reinstall's Agent can finish the
cleanup and the state remains available for a report.

The shared Wintun driver package stays, because another application may use it.

After a successful MSI removal, the helper also deletes the current user's
saved window position (`HKCU\Software\io.github.georgexie2333\Usque`); it is
interface geometry, not account data. The helper's temporary copy cannot
delete its own running image. Each later helper run removes copies left by
earlier runs that are older than ten minutes and no longer in use.

The callback copies only known action names, numeric progress and error codes,
and transient files-in-use display names. It does not retain MSI record handles
or export arbitrary MSI records. Cancellation is enabled only when MSI allows
it, before user-data deletion, and outside rollback or Burn cleanup. A request
returns through the MSI callback and waits for the transaction to finish; it
never kills the worker or implies that deleted data has been restored.

Locating the hidden Burn registration never blocks MSI removal. If the
registration is incomplete, its cached EXE is missing (for example after disk
cleanup removed `Package Cache`), more than one variant is registered, or the
cache does not have Usque's signer, the helper does not run it. The product is
still removed and the result reports success; the saved details include
`Installer record cleanup: skipped (n)`. Burn treats a related bundle without
its cache as non-plannable, so this hidden record does not block a later
installation. In-app updates install the MSI directly, so the registration
belongs to whichever EXE first installed Usque.

Before running a verified cached bundle, the helper allows the hidden Burn
process to bring its administrator prompt to the foreground; whether Windows
then shows it in front has not been validated on every version.

MSI removal and hidden Burn registration cleanup are separate results. Both
must finish before the window reports success; reboot-required status is
retained across both phases. Only failed Burn cleanup can be retried directly
in the current window. MSI failures recheck installed state and reset the data
deletion choice before a new confirmation. Once deletion may have started,
failure copy states that some data may already be gone. Save-details exports
only the version, stage and result codes, without paths, accounts,
network addresses, raw logs or automatic upload.

A registration retry clears the previous failure from the running page but
retains the completed MSI result, user-data choice and trusted bundle path.
Successful retry preserves any required restart and the data-removal result.
If the cleanup worker ends without a result, the saved context still permits
only registration cleanup; it cannot return to an MSI or data-deletion retry.
The inert preview follows the same result-combination rules.

Restart-required results offer later or immediate restart. Immediate restart
first displays a save-work confirmation; only its explicit confirmation
temporarily enables the current token's existing shutdown privilege and calls
the non-forcing Windows restart API. Preview builds never call that API. A
failed or cancelled restart request remains visible and does not change the
uninstall transaction result.

The data-deletion option cannot be undone and does not affect other Windows
users. Both deferred user actions run through the installed helper with MSI
impersonation enabled. The helper compares the MSI user SID with the actual
process token before touching user state. Windows can supply another
administrator's primary token after a credential prompt. In this case the
confirmed interactive client performs the user action in its original session.
The deferred program never selects another user's directory or registry hive.

The staged client makes a fresh transaction ID and separate one-use events
for each permitted operation. The deletion channel exists only after explicit
opt-in. The deferred helper verifies the kernel owner of the session-local
events against the MSI user SID. The client checks the live MSI stage, the
cancellation state and the registered product before running a signed sibling.
The events carry no paths, credentials or commands. Missing acknowledgement
fails the checked deletion action. Closing the transaction retires the events
before registration cleanup. Direct MSI invocations without a matching user
token or interactive client cannot delete another user's data.

Both paths resolve the registered installation, lock and check the sibling
signer, and wait for that program to finish.
Opted-in deletion uses the token's local and roaming known folders. No public
MSI property supplies a filesystem target. The Engine retains its exact-path
and credential namespace checks. Startup removal uses the runner's existing
owned-command and shortcut checks.

Folder deletion retries briefly while an antivirus scanner or the search
indexer holds a file; a credential or folder that still cannot be deleted
stops the uninstall as before. Leave it unchecked to keep local data for a later reinstall. The
registered `QuietUninstallString` uses a hidden system PowerShell host to stage
and verify the helper, then runs its temporary copy with `--quiet`. It keeps
user data and waits for both Windows Installer and hidden Burn cleanup before
returning the final failure or reboot-required exit code. Interactive and
quiet copies require a fresh staging directory. The worker resolves both
the image and the temporary root to account for DOS short names and rejects
redirected copies and nested staging directories. Use this registered
command for automation, not `usque-uninstall.exe --quiet` in the install folder.
Because Windows Installer and Burn retain separate per-machine trust
boundaries, Windows may request administrator approval for each phase.
Administrators of an MSI-only deployment may instead use
`msiexec /x {ProductCode} /qn /norestart`; do not use that direct command for
an EXE-bundle installation because it cannot remove Burn's cached registration.
Upgrades never show the confirmation dialog and never purge user data.
Re-running the installer EXE while Usque is installed still offers the same
default-off deletion checkbox on the maintenance remove path.

MSI Repair, Modify, and Patch are not supported, and the Start Menu shortcut is
non-advertised so launching it cannot trigger MSI self-repair. Repair could stop
the Agent or overwrite the crash-recovery start mode while privileged network
state is active. The native installer has no Repair entry. The direct MSI
interface explains this if Repair is selected, and command-line maintenance is
rejected before `StopServices`. Use the supported
major-upgrade path, or uninstall and reinstall while leaving the data-deletion
checkbox off.

If Windows Settings started the interactive helper under another administrator's
credentials, it asks the current desktop's Explorer to open the verified
installed helper for that desktop user. Only a new confirmation is requested.
No removal choice, target, path argument or credentials cross the handoff.
A second identity mismatch stops the operation. MSI and Burn still request
their own Windows approvals.

The interactive helper pins the process handles from a Restart Manager
files-in-use prompt. After the user accepts automatic closure, if MSI reports
1611 it waits once for up to 15 seconds for those exact processes to exit.
Only confirmed closure allows the operation to continue. An unverified
holder is reported as a file-in-use failure, distinct from a UAC refusal.

During uninstall the helper answers Windows Installer prompts itself. A
service that cannot be stopped (error 1921) is retried three times and then
aborted, because the recovery actions must not run beside a live Agent. Any
other Abort/Retry/Ignore prompt is answered Ignore, leaving that file, registry
value or shortcut behind instead of rolling the removal back.

Opening the installer EXE again and choosing **Uninstall** hands off to the
same helper. That hand-off is accepted from an unelevated token or from a full
token without a linked token (UAC disabled or the built-in Administrator); an
elevated token obtained through a UAC prompt may belong to another
administrator, so that case still asks the user to use Settings.

If WFP cleanup fails, uninstall stops rather than risking leaving the machine
offline. Windows install, recovery, upgrade, connected-uninstall, and
platform-state restoration tests belong on a snapshot VM. Externally observed
IPv4, IPv6, DNS, Kill Switch, and route leak tests belong on the independent
controlled-network observer. Neither belongs on a daily-driver machine.
Development-machine limits are in [CONTRIBUTING.md](../CONTRIBUTING.md).
