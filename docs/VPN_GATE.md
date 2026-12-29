# WARP® → VPN Gate

VPN Gate is one of the seven sources in [Chain proxy](CHAIN_PROXY.md), listed under **Services** after **Proton VPN** and **WARP® via WireGuard** (following the four **Your configurations** sources). This reference describes
the VPN Gate catalogue, trust restrictions and shared OpenVPN driver. The
current interface uses this source inside the shared chain-proxy editor; there
is no separate VPN Gate settings page. Refresh, filters and favorites remain
available in that editor.

VPN Gate lets you use a volunteer server as the final Internet exit on
Windows, Linux, macOS, Android and Android TV. Choose a country and let Usque
find a working server, or pick one server yourself. Usque reaches that server through the WARP tunnel.

On macOS, release DMGs support VPN Gate in both local proxy mode and (starting
in v0.4.0, after installing the bundled background service) system-wide TUN
mode. You can use **Refresh list** before connecting. If macOS still has VPN
protection or proxy cleanup pending, retry **Disconnect** first. You can still
browse the cached list and prepare or favorite cached configurations. See
[macOS TUN Agent](MACOS_TUN_AGENT.md) and the
[macOS follow-up notes](MACOS_VPN_GATE_TUN_FOLLOWUP.md).

## Temporary use for regional WARP

For [WARP exit region](WARP_EXIT_REGION.md), VPN Gate carries only the setup of
a separate HTTP/3 session. Each volunteer tunnel closes after migration.
The shared private MASQUE session closes after all workers have stopped,
before any application traffic uses the winner. **Smart** requires the requested
region and races available sources. Manual mode shows the volunteer server's
observed country at setup. Download the first list from **Server sources**.
Smart reads the public pool without favorite ordering. The region picker
counts distinct public IPs with supported servers and a passing test for the current
configuration in the past 24 hours. The most recent upstream list affects
priority only. A server can remain in the public pool and pass its tunnel test
even when it is missing from that list.

After the first-use notice has been accepted, choosing a Smart country while
connected can start downloading the first eligible OpenVPN configuration over
the existing WARP session. Applying a selection can also start this work.
A speculative download never contacts volunteers or refreshes the directory.
After confirmation on Android, a country offered only by VPN Gate can also
check the first downloaded TCP endpoint through the outgoing WARP session.
This sends no credentials and does not establish OpenVPN. If that check fails
for a single candidate, cancel to keep the current connection or continue
to try the actual switch. UDP candidates need the real tunnel test. A change of
target replaces the pending request. The result is private to this account
and country, stays in memory and is eligible for reuse for up to two minutes.
Before reuse, Usque checks the selected node, configuration digest and current
test result again. A miss falls back to normal preparation. Proton and VPN Gate
can still start in parallel.

For an initial Smart selection with multiple eligible servers and a free attempt
slot, two workers take distinct servers from the same ranked list. They share a
private WARP connection. Each worker loads its own pinned configuration in memory,
checks the current public pool again before connecting and owns its own OpenVPN
and QUIC sessions. After a failure the free worker takes the next unused server.
The first migrated session to meet the selected verification policy wins. The
other worker is cancelled and joined before handoff. Cleanup, socket protection
and endpoint pin errors can still veto the winner. The five-candidate limit
covers all sources and both workers together.

For Smart VPN Gate only, an unanswered OpenVPN startup gets four seconds.
After the first forwarded QUIC datagram, all WARP endpoints on that server
share a 2.5-second window for a QUIC reply. Retransmission does not reset it.
A reply gives the handshake more time. A silent attempt stops and joins its
workers before its slot is reused. Silence alone cannot distinguish a
UDP restriction from packet loss or a remote outage.

The client ranks recent local successes first and moves recent failures down
before applying the five-server limit. The bounded in-memory history expires
after 15 minutes for successes and three minutes for failures. Within each
tier, prefer advertised servers, newer two-hour probe windows, then latency.
A single eligible server remains selectable for an explicit retry.

The long-lived chain behavior described below applies when **Chain proxy** is on.

## Set up an exit

1. Open **Proxy → Chain proxy**, select **VPN Gate**, and turn on the shared **Enable chain proxy**
   switch. It is off by default.
2. Use **Refresh list** beside the available-server heading. **Country** lists the
   countries that have servers with a passing test and selects one of them;
   **Server** filters the list and selects one server. Server rows name the
   OpenVPN transport, TCP or UDP. With the L4 data plane, UDP servers remain
   listed but cannot be selected, and their rows say why.
3. Use **Apply changes** or **Apply and reconnect** in the shared bottom bar. Selecting a row alone only
   edits a draft; it does not reconnect.
4. Check the live connection status to see which server is actually in use.

On Android a first download can finish while the VPN is disconnected. If
refresh fails, check **List update details** for the last successful download.
The previous verified list remains usable. If no list is saved, check your
connection and choose **Refresh list**. Connecting to WARP first can help when
the directory sources are unreachable on your network.

On **Home**, select the exit under the connection status and choose **Chain
proxy** to switch between VPN Gate countries and saved configurations directly.
The first time you choose a chain exit there, Usque explains that the server's
operator can see the addresses you visit and any unencrypted content.

## Country instead of a server

Volunteer servers disappear without notice, so a server that worked yesterday
may be gone today. With a country selected, every connection chooses from the
current list:

- Servers that passed a tunnel test within 24 hours come first, newest success
  first. Tests run in half-hourly batches; order inside a batch is random, so
  users spread over its servers. Servers without a usable result follow.
  Servers whose latest test failed are not used.
- Each public IP is used once. The L4 data plane skips UDP servers.
- A server gets one attempt of up to 15 seconds, or 10 if it never answers. If
  it cannot connect, or rejects authentication, the next server is tried without
  repeating the first.
  A round tries up to eight servers.
- Once WARP is connected, a list older than three hours, or one without a usable
  server, is refreshed through WARP first, for up to 20 seconds. If that fails,
  the saved list is used. When every server of a round failed, the list is
  refreshed once more and only newly listed servers are tried.
- Servers that failed are skipped for 30 minutes unless the list reports a newer
  success. Usque keeps this in memory only and never writes the addresses to logs.
- Reconnecting within the same connection returns to the server that worked, so
  the exit IP stays stable. A new connection chooses again.
- Usque never switches to another country. When a refreshed list has no server
  left in the country, the connection stops and asks for another exit.

If a round finds no server, a continuous connection starts another one at least
30 seconds after the last. A WARP failure never counts against a server: a list
or configuration download that was cut off with WARP is repeated once WARP is
back. If the primary source stalls, the mirrors take over after four seconds and
stay in use for the rest of the round.

When an established server drops while WARP still works, Usque switches to the
next server inside the running session. Proxied traffic stays blocked in the
meantime. A full round of servers that fail, or drop again right away, ends the
connection as a terminal failure. A selected server is never replaced by
another one.

A system VPN does not switch in place on every platform:

- macOS: its packet session ends together with the server, so the existing
  recovery applies.
- Android: session recovery reconnects and then chooses the next server.
- Linux with the Kill Switch: the connection keeps retrying behind that
  protection. Without it, the connection ends and ordinary networking returns,
  because switching would block the whole device until a server connects.
  Connecting again skips the server that was lost.

A terminal VPN Gate failure disconnects the whole chain. On Android, ordinary
network access resumes after the VPN ends unless system blocking is enabled.
To keep apps blocked, enable both **Always-on VPN** and **Block connections
without VPN** as described in [Android setup](INSTALLATION.md#keep-apps-blocked-when-the-vpn-ends).
Your explicit direct-routing exceptions continue to apply.
Selecting a server while **Enable chain proxy** is off also turns the switch on
in the draft; nothing changes until you apply. The directory remains browsable
and existing selections are retained.

## Saved selection and current connection

The current connected server and the draft are separate. An enabled selection
is device-wide and shared across WARP accounts. A failed apply retains the
requested target and its error. A node disappearing from the directory does
not change its saved configuration or disconnect an existing session.

On wide layouts, VPN Gate stays inside the Proxy content area and the side
navigation remains available. Selecting Proxy again returns to its overview;
selecting another section leaves the subpage after its unsaved-change guard.
The chain page shares its heading, enable switch, current connection and apply
bar with the OpenVPN, WireGuard, WARP via WireGuard, Proton VPN, HTTP and SOCKS5 sources. Refresh sits
beside the available-server heading with the list's collection time below it;
filtering lives with the public-node list. Collection and cache details and the
licenses are collapsed under **List update details** after the list. Saved and currently connected nodes use
the same markers as imported configurations; the current connection remains
visible when another source is being browsed.

Compact layouts keep the full-screen subpage and system Back behavior. Resizing
preserves the subpage, draft, filters and scroll position. Connection status
describes the live session; the bottom bar, shown while a selection is pending,
being prepared or saved, or a result needs reporting, describes the saved or
pending selection and provides apply and configuration-preparation controls.
Home names the exit in one row under the connection status: the country and
**VPN Gate**, with the server's position in the round while connecting and the
measured exit IP afterwards. If the exit was not measured, the row shows the
country the directory lists and **Exit location not confirmed**. The row opens
the exit picker, whose **Manage chain proxy** opens this settings subpage with
Proxy selected. Opening them does not save a selection or change the connection.

## Connection behavior

```mermaid
flowchart LR
    F["System TUN / SOCKS5 / HTTP"] --> R["Existing direct rules"]
    R -->|Proxy| O["OpenVPN memory TUN + final IP stack"]
    O --> W["Private WARP TCP dialer or UDP socket"]
    W --> G["Selected VPN Gate TCP or UDP remote"]
    G --> I["Internet"]
    R -->|Explicit direct exception| D["Existing direct network"]
```

OpenVPN is an additional exit setting. WARP CONNECT-IP/L4 and HTTP/3/HTTP/2
remain independent choices, except that a UDP node needs CONNECT-IP. The
selected node's OpenVPN connection always runs inside WARP, without Geo
matching: a TCP node uses the WARP internal TCP dialer, and a UDP node uses a
WARP internal UDP socket with the same inner TCP MSS budget as an imported
OpenVPN UDP configuration. There is no second OS VPN interface, OpenVPN
process, physical OpenVPN socket or public bootstrap proxy. Business UDP uses
IP packets inside the OpenVPN connection; HTTP retains its existing
HTTP/CONNECT semantics. TCP encapsulation can increase latency under loss.

L4 has no UDP chain transport. Every platform refuses to start an enabled UDP
node with L4 before any connection attempt, and the desktop Engine also refuses
to save that combination, as it does for imported UDP configurations. The
editor shows such nodes as unavailable in L4 mode. TCP nodes work with both
data planes.

The final IP addresses, DNS and MTU come from OpenVPN. WARP assignments stay
inside the underlay. Unsupported proxy address families are refused in the
final stack and TUN path. Explicit Geo, CIDR, LAN, system-proxy bypass and
Android application exceptions retain their direct behavior. User-configured
local/direct DNS is preserved; remote DNS and exit diagnostics use the final
session and never substitute the node's advertised IP for a measured exit.
In remote DNS mode, the OS uses the existing internal DNS listener and its host
route. This keeps a VPN-pushed private resolver inside the final channel even
when LAN bypass is enabled; Geo direct DNS exceptions still follow their rules.
With VPN Gate and tunnel DNS enabled, toggling the system VPN frontend rebuilds
the runtime so the internal DNS service matches the new platform configuration.
It reconnects the same saved Gate node; ordinary WARP and explicit local DNS
keep their existing frontend-switch behavior.

Traffic samples count packets entering and leaving the final VPN Gate channel.
RTT, loss, congestion and HTTP/QUIC diagnostics describe the underlying WARP
connection to the Cloudflare® service; they do not measure the complete path through the
volunteer server. The network quality page labels this scope. Replacing either
the VPN Gate session or the active WARP transport starts a new sample history,
so counters from different sessions cannot form a traffic-rate interval.
WARP connection events remain available while VPN Gate is active.

A connected VPN Gate node providing only IPv4 shows connected when IPv4 is
available; unsupported proxied IPv6 stays blocked. Losing IPv6 from a dual-stack
assignment still shows limited connectivity, as does reduced family support
without VPN Gate.
Exit location and public addresses still depend on a successful final-channel
probe and may be unavailable during network fluctuations.
Across all WARP modes, with or without VPN Gate, the exit IP and its country come
from Cloudflare's trace endpoint at `1.1.1.1` and `2606:4700:4700::1111`, asked
over the session itself. Each failed lookup is retried once after one second. A
successful lookup is retained; a second failure leaves that information
unavailable. Disconnecting or replacing
the probe cancels pending requests and retries for the old session.

## Directory and saved configuration

The mirror's [cumulative pool contract](https://github.com/GeorgeXie2333/vpngate-list-mirror/blob/main/docs/pool.md)
is validated in `usque-core::vpngate`. Through an active session or a temporary
WARP connection, the index, directory files and OpenVPN configurations all
use `cdn.jsdelivr.net`. Only the index uses `@latest/pool/latest.json`.
The other files use the commit specified in that index.

The chosen index pins the complete data commit. Both `pool/servers.json` and
`pool/countries.json` must match their byte lengths, SHA-256 and schema, and
agree on countries, counts and source acquisition time before an atomic cache
switch. A refresh whose index describes the saved files downloads nothing else,
and only a changed file is fetched otherwise. Compact and indented JSON parse identically; only the verified bytes
matter. Country filters derive from that node snapshot. Older indexes cannot
replace a newer valid cache. A corrupt downloadable cache can be repaired by
a completely validated refresh without deleting favorites.

For direct HTTPS while disconnected, Usque tries GitHub Raw first. If that
fails, it races five jsDelivr hosts (`cdn`, `fastly`, `gcore`, `testingcf` and
`quantil`). Only a complete, validated response can win. A Raw timeout also
skips Raw for the rest of the direct acquisition and subsequent configuration
downloads for that snapshot. A new direct refresh tries Raw again. Other Raw
errors affect only the current request. If the primary acquisition fails,
WARP retries once via `cdn.jsdelivr.net`, retaining the selected index and
completed files. Failures preserve the previous cache.

On all platforms, manual refreshes and downloads of missing server
configurations use the current exit first while connected. A retry uses the
same session's WARP underlay. Neither step switches to the physical network.
When disconnected and platform protection permits it, Usque tries direct
HTTPS first. The directory hosts can then see your network's public IP.
Only if that attempt fails does Usque open a temporary WARP session with the
active account. It creates no user listener, TUN or system proxy and closes
on success, failure or cancellation. Jobs cancel on
account/lifecycle changes. Each request has a five-second connection deadline
and a fifteen-second complete-response deadline. Redirects and system proxies
are disabled.

Direct and tunneled VPN Gate requests send `Accept-Encoding: br, gzip;q=0.8`
for the index, directory files and node configurations. Mirrors can return
Brotli (preferred), gzip or uncompressed data in the same request. Usque
decodes a single standard Brotli stream or gzip member as it arrives. It
rejects invalid or truncated streams, trailing bytes, stacked encodings and
unsupported encodings such as zstd. A decoding failure follows the usual
mirror fallback rules and cannot replace a valid cache.
The same limits apply separately to the HTTP body and to the decompressed
JSON. Each index can be up to 64 KiB, each directory file up to 16 MiB and
each configuration JSON up to 256 KiB. Usque checks the original JSON bytes
against the pinned lengths and hashes after decompression. The pool still
allows up to 5,000 nodes and each decoded OpenVPN configuration up to 128 KiB.

Configuration is fetched for explicit save, favorite or favorite-update
operations, and for the servers a country connection is about to try. The configuration JSON and its decoded original Base64 content
have separate byte lengths and hashes. Both are checked before applying the
existing OpenVPN profile allowlist. The pool's TCP or UDP classification only
labels the list; the fetched configuration's `proto` decides the transport, and
favorites store it with the node. Neither is a promise of native compatibility
or a successful VPN connection. Node jobs acknowledge
immediately and query in-memory progress without repeatedly parsing the pool;
neither IPC nor Kotlin sends
configuration bodies to Flutter. Saving settings only pins a prepared local
reference. The UI also checks account and connection intent before applying a
completed preparation, so a late result cannot undo Disconnect.

**All servers** and **Favorites** share the country filter and local flags.
All servers adds **Sort by**. **Test result**, the default, lists nodes whose
current configuration passed a tunnel test first, newest success first, then
untested or inconclusive nodes, then confirmed failures; the last two groups
follow the source rating. **Tested latency** orders passing nodes by measured
HTTPS time. **Rating** and **Speed** use the VPN Gate values. Favorites keep
descending saved time and omit the field. The controls share a row when the
content area is wide enough and stack with explicit spacing at narrow widths or
large text sizes.

Source ratings, ping and speed come from VPN Gate, not from your device. Tunnel
tests also run remotely: the mirror's scheduled test (`vpn_probe`) and batch
scan (`local_vpn_probe`) open an OpenVPN tunnel through WARP and complete a
certificate-validated HTTPS request. A pass does not mean OpenVPN will connect
from your device. The newest decisive result wins, so a newer confirmed failure
outranks an older success. Untested and inconclusive nodes are shown as unknown,
not offline. The client no longer reads the mirror's historical `tcp_probe`.
Manual selection does not require a passing test. Results from another
source, configuration or transport, and malformed results, are discarded
without rejecting the entire directory. The page marks test results older than twenty-four hours (two
twelve-hour test rounds) and source data older than three or twenty-four hours. It shows when your device fetched the list and when the mirror fetched it
from VPN Gate, which can lag behind even with hourly refreshes.

Server rows show relative observation times, updated once a minute while the
page is active. Absence from the latest source list has no separate label;
favorites removed from the server pool retain their listing-status label.
**Details** exposes the first/last source appearance, the deciding tunnel test,
the last success and each test's status, failure stage, HTTPS time and scan pass
count with full local timestamps; hover hints are optional shortcuts, not the
only way to read them. Summaries wrap at narrow widths and large text sizes.
A passing, failing or unknown mark repeats the status text, and test results
older than twenty-four hours are marked expired.
Details and favorite actions remain available when server selection is disabled
and do not change the pending selection.

Favorites are device-local and shared across WARP accounts. Each stable node ID
has one saved configuration snapshot, stored beside application configuration
(Android uses `noBackupFilesDir`), separately from the downloadable pool cache.
Configurations are deduplicated by content hash. Refresh, node disappearance
and ordinary cache cleanup do not delete favorites or replace their bytes.
New configurations are explicitly updated with an expected-old-hash check.
Membership revision checks prevent a removed favorite from being resurrected
by an old update. Limits are 5,000 favorites and 64 MiB of referenced local
configuration objects; favorites are never automatically evicted.

Removing a favorite does not disconnect or change the saved selection. Current
and prepared selections retain independent references. Updating or removing a
favorite also retains any pending local draft until it is saved or discarded.
Each configuration operation holds a separate temporary reference. Completing,
failing or cancelling a favorite operation releases only that reference; a
successful Prepare publishes the draft reference independently. Cancelling a
completed Prepare releases its draft, whereas cancelling a completed favorite
does not release a draft belonging to another operation.
Unreferenced objects are collected after membership/settings changes; startup
clears abandoned preparation references. Legacy inline saved selections remain
readable and migrate on demand; they are not automatically added to favorites.
Selecting a server while the master switch is off also turns the switch on in
the draft (nothing changes until applied), and favorite management remains
available with the switch off. Current, saved and pending selections retain
their own node metadata and configuration hashes.

## Native implementation and verification

`usque-openvpn` embeds OpenVPN 3 Core 3.11.8 at
`4f3bdef73245d4ee9e8216c5d65baccc9568f6ef`, C++17 and Mbed TLS 3.6.7. Its C ABI
exchanges bounded packets and typed events with a dedicated core thread.
Transport generation checks reject old callbacks. Native input and output are
each limited to 256 entries / 4 MiB; Rust IP channels have independent byte
budgets. TCP lengths are two-byte network-order frames, read/written with
partial-I/O handling. Cancellation stops producers and joins the core.

Cancellation includes awaits inside event handlers and the final transport
failure notification. Stop is signalled to the native core before joining the
transport task, and it wakes backpressured input writers. Native shutdown waits
at most five seconds. A timeout is reported as a pending worker: the worker
retains its native allocation until it exits, while its caller-owned transport
and final traffic admission are closed. This does not claim the native thread
was forcibly terminated. Each connection attempt has a 35-second negotiation
deadline, separate from the bounded shutdown wait, and ends after 10 seconds if
the server never answers.

After the desktop service finishes platform cleanup or records its recovery
failure, Engine runtime shutdown waits at most another five seconds for pending
blocking workers. This avoids Tokio's default unlimited shutdown wait. The UI
process monitor uses cancellable 100-millisecond waits and closes its process
handle when another shutdown trigger wins. These limits do not bypass Agent
cleanup or turn an incomplete recovery journal into Clean.

The profile allowlist permits only numeric TCP or UDP remotes matching the
directory IP and preserves the advertised port and transport; neither is
rewritten into the other. Scripts,
plugins, external file references, nested proxies, compression and peer
verification bypasses are rejected. The minimum TLS version is 1.2. CBC/SHA1
refers to the data channel; it does not disable TLS certificate verification.
The native TUN builder captures assignments and never executes pushed OS routes.

Mbed TLS authenticates the OpenVPN CA chain and configured OpenVPN certificate
constraints, rather than assuming an HTTPS DNS SAN for a numeric VPN remote.
Compatibility patches explicitly select CBC PKCS#7 padding and enforce TLS
version limits. The complete patch rationale is in
[the upstream patch record](../third_party/openvpn3-3.11.8/USQUE-PATCH.md).

## Lifecycle, cleanup and privacy

Final traffic is admitted only after negotiation and platform attachment.
When explicitly disabling VPN Gate, WARP frontend settings remain staged
through Android's replacement TUN handoff. Reconfiguration updates that pending
profile without admitting traffic; final activation starts its listeners only
after platform attachment. Cancellation discards the pending profile.
Android exit IP and Location probes always use the current final internal
network, including after disabling VPN Gate: Gate while enabled, WARP otherwise.
They do not rely on system TUN routing or local proxy listeners. Failed lookups
retain the existing single retry and never retry over the physical network;
session cancellation and Gate generation checks still reject obsolete results.
Switching closes old final flows, retains a usable WARP session, builds a new
OpenVPN session and applies its final assignment. No failure path intentionally
selects WARP or physical egress as the final fallback. A terminal VPN Gate
failure (during startup, a node switch, or an established session) disconnects
the whole chain, including WARP. With a country selected, a lost server leads to
the next one [as described above](#country-instead-of-a-server) before the
failure becomes terminal. The error and saved selection remain visible;
the next explicit connection starts a new WARP session. Protocol negotiation
may retry before reporting failure, but a failed session is never kept alive
for an in-place retry.

During connection setup to a selected server, OpenVPN `AUTH_FAILED` gets one
immediate internal retry (two attempts total) against the same saved node and
configuration. A country connection moves on to the next server instead.
The existing WARP session is reused. Each rejected OpenVPN worker and its WARP
stream or socket must finish stopping before the next attempt starts; a pending worker
prevents a retry. The UI keeps showing connection setup without an intermediate
authentication error, retry indicator or reconnect count. Cancelling setup
also cancels these attempts. A server that cannot be reached is dialed again only
[for a short time](CONTINUOUS_CONNECTION.md#chosen-chain-node) before the
connection fails. A second authentication failure, any certificate or
configuration failure, or an established-session authentication failure follows
the normal terminal disconnect path. Diagnostic logs retain only the internal
retry number and library event labels, not authentication contents.

Windows Agent owns the sole Wintun, route, DNS and WFP journal. Chain protection
is installed before final negotiation, including when the persistent Kill
Switch setting is off. Finalization changes only address/DNS/MTU fields; it
cannot change bootstrap endpoints or direct exceptions. The transition guard
is retained during ordinary node switches, and failure cleanup restores it
through the disconnect journal, including removal of this transaction's WFP
Kill Switch filters. Incomplete cleanup remains RecoveryRequired; it must not
claim that system networking has been fully restored.

An explicit cancellation during Prepared startup drops the headless startup
future (closing its producer guards) before releasing the startup pipe. A full
disconnect closes final admission and packet producers before releasing either
startup or active leases, then performs asynchronous teardown and rollback.
Terminal negotiation failures use the same disconnect cleanup. Finalization
also observes cancellation, so a stopped request cannot admit a late connection.
The Agent's existing EOF grace, operation/owner checks and lease epoch remain
authoritative; Prepared alone never authorizes recovery of a live transaction.

Windows retains the Agent-managed device across disconnects and node/account
switches, while each replacement session restores its own network receipts.
The independent device lease belongs to the Engine application lifetime;
startup/active packet leases still protect cancellation and reattachment.
Final device retirement happens after full application exit, and still requires
both interface and PnP absence. Failed or unknown probes remain pending.
See [device lifetime and recovery](RELIABILITY_TESTING.md#windows-wintun-device-and-connection-lifetimes)
for persistence, ownership and diagnostic limits.

Android uses its existing VpnService and a blocking interface during setup.
A new final interface is established and attached before retiring the old Java
descriptor. A rejected handoff closes final admission and stops WARP. A terminal
failure with VPN Gate enabled uses the complete disconnect path, including
startup, handoff and established-session failures. It invalidates old tasks,
removes the active recovery record, cancels the native runtime, closes Java's
TUN and ends this connection's Kill Switch protection. Native duplicate-FD and
worker cleanup remain tracked; an unconfirmed stop cannot claim completion.
The original error and selected node remain available for an explicit retry.
Outside Android Lockdown, ending the VPN restores ordinary network access.
Only WARP outer sockets and explicit direct traffic receive physical
socket protection. Always-on/Lockdown and process-death guarantees retain their
existing Android boundaries. In-process admission is not an independent OS
Kill Switch.

Directory hosts learn directory requests; the WARP provider carries the
OpenVPN connection; the selected volunteer provides final egress. Configurations
and public client key material stay in engine storage, not Flutter status,
free-form logs or diagnostics. Native logging and hardware identifiers are
suppressed. No new automatic telemetry or diagnostic upload is introduced.

## Sources, licenses and validation

OpenVPN Core is offered under AGPL-3.0-only or MPL-2.0 and is used under
MPL-2.0; Mbed TLS is offered under Apache-2.0 or GPL-2.0-or-later and is used
under Apache-2.0; Asio uses BSL-1.0; LZ4 and xxHash use BSD-2-Clause. The
selected sources and original license texts are vendored.
[The source lock](../tool/openvpn_sources.json) pins archives, original file
hashes and reviewed patch hashes. Run
`python tool/check_openvpn_sources.py`; it also verifies the license asset
available from the VPN Gate page. Release SPDX generation includes these native
packages, which Cargo/Gradle inventories alone do not discover.

Use the complete [change-scoped checks](../CONTRIBUTING.md). Native protocol
tests additionally run with `cargo test -p usque-openvpn --features interop-test
--locked` after initializing the supported Windows build environment. The
memory peer uses public test identities, TLS 1.2, CBC/SHA1, UDP-shaped IP packets,
rekeying and terminal authentication failures; it opens no OS sockets or TUN.
It tests OpenVPN 3 Core against itself, not against OpenVPN 2 servers or
public volunteers. The feature is excluded from production builds.

The [local implementation validation record](VPN_GATE_VALIDATION.md) lists
completed commands, the blocked PowerShell check and isolated checks not run.

Real TUN, WFP, routes, leaks, crash recovery and Android device lifecycle are
tested only in the isolated environments defined by
[the development safety rules](../CONTRIBUTING.md#development-machines). The
controlled exit matrix compares TUN/SOCKS5/HTTP traffic against the same
selected VPN Gate session, then separately exercises direct exceptions,
unsupported IPv6, changed assignments, WARP loss, Gate loss, node switching and
explicit disconnect.

---

Cloudflare and WARP are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions.
