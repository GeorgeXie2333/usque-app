# H3 path ownership and validation contract

The H3 actor owns one `PathSocketSet` and advertises build support through
`quic_migration=true`. A same-endpoint, same-outer-family network-generation
change first attempts validation and migration of the existing QUIC connection.
Unsupported or failed attempts use the existing complete reconnect path.
There is never a second data-bearing CONNECT-IP session or multipath fan-out.
The internal `PRODUCTION_NETWORK_FEATURES.quic_migration` build switch controls both capability
advertisement and netstack dispatch. Setting it false retains active socket
ownership while restoring complete reconnect, without a second socket path.

## Regional WARP admission

The [exit-region setup](WARP_EXIT_REGION.md) temporarily carries the target
session's datagrams over a helper. Its real protected UDP socket, endpoint and
generation are established before dialing. Candidates outside the helper's
address families or WireGuard routes are skipped individually. The helper
carries QUIC datagrams up to 1200 bytes. After an authenticated CONNECT-IP
response, a barrier stops relay sends and receives before switching the same
QUIC connection to the protected socket. This initial rebinding does not
require an additional path ID. PMTU discovery and the minimum CONNECT-IP
capacity check run on that socket before the candidate can win.
The helper and any bootstrap MASQUE session are torn down before the HTTPS
exit check. Smart gives each source its own temporary path. Within one round,
successive VPN Gate nodes can reuse that source's private WARP connection
after the prior node has stopped. A failed or changed path cannot be reused.
The connection is never shared with another country, source or round. The
target endpoint lookup and socket budget cover concurrent attempts. The
IPv6 helper's volatile authorization has its own namespace, even when the
target has the same preset hostname. Only the first region-verified target
can carry application data, after the other attempts have closed. Its H3
driver outlives the cancellation of the startup race. Manual mode measures
the helper once per attempt before rebinding and requires a working WARP
path afterward, with no country constraint.

The outer QUIC probe measures the path to the WARP peer. A regional IPv6
return path can lose full-size TCP segments even after that probe succeeds.
The regional packet pump and its private HTTPS check cap TCP MSS on SYN and
SYN-ACK to fit a 1120-byte IPv6 packet (1060 bytes of MSS with standard
headers). This leaves the interface MTU, UDP, IPv4 and ordinary WARP unchanged.

On a physical network change the packet pump suspends application delivery.
If the platform reports a gap between networks, Usque waits for a usable
network to settle before attempting migration or spending a helper attempt.
Delivery resumes only after promotion and a fresh exit check on the current
network. A failed migration or check triggers full regional setup. A new
network can supersede a round after the previous helper has shut down.
Authentication, socket protection and cleanup failures still stop the round.

## Ownership and resource bounds

- The set has one slot each for active, candidate, and retiring paths: at most
  three sockets and three receive tasks, with only one active role.
- A path keeps its exact-egress lease until its socket is closed. Receiver
  tasks retain the socket and lease together; explicit shutdown cancels,
  aborts/joins, drains the channel, closes the socket, and releases the lease.
- Candidate supersession releases the old task, channel, socket, and lease
  before preparing the replacement.
- Each receiver channel holds at most four batches. All paths must share one
  192-buffer receive budget, including buffers in flight and queued batches.
  A separately allocated pool is rejected when inserting a path. Exhaustion
  waits cancellably without allocating more storage or clearing socket
  readiness. The portable truncation sentinel makes the actual storage budget
  `192 * 2049` bytes.

`SendInfo.from` must match a socket's local address exactly and `SendInfo.to`
must match that path's peer. Missing or mismatched routing is an error, never an
implicit send on active. Receive events carry their path identifier and local
destination into the same quiche connection. Decrypted application DATAGRAMs
remain connection-scoped; their origin is not guessed from the receive socket.

## Exact-generation setup

Initial and candidate sockets use the target-aware
`protect_for_target_generation` contract. The factory checks generation before
creation, after platform protection, and immediately before returning. A stale
result closes the unexposed socket and releases its lease; initial setup makes
at most two attempts (one retry) before returning `UnderlyingNetworkChanged` to
the scheduler.

Android retains only the current and adjacent previous generation entries,
including an explicit absent-network entry. Out-of-order records cannot bring
back an expired generation. JNI requests the exact generation, and Kotlin
checks its authoritative generation around `VpnService.protect` and
`Network.bindSocket`; it never substitutes the latest network. The descriptor
duplicate used for binding is always closed. Service destruction rejects new
binding and clears retained network entries. JNI reports stale generation
separately from protection/binding rejection, even if the Rust notification is
still in transit.

Windows monitors physical generation in every VPN mode, independently of
Geo routing or physical DNS availability. The Agent reads a bounded current
route/interface snapshot, excluding the TUN and its owned stale endpoint
bypass routes, without modifying routes or DNS. It uses the selected interface
with the documented [GetBestRoute2 source selection](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getbestroute2).
The Engine binds only its socket's outgoing interface with
[IP_UNICAST_IF](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ip-socket-options)
or [IPV6_UNICAST_IF](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ipv6-socket-options)
and retains the existing exact-target transactional permit. No global bypass
is added. A fresh Agent snapshot after binding must still match the expected
generation and selected interface; otherwise both socket and lease are
discarded. Route/source fingerprints remain Agent-local. Route and interface
metrics rank candidate selection without advancing generation when the selected
interface, source address, prefix, next hop, MTU, and DNS are unchanged. A
stale direct-egress rejection refreshes the cached Windows snapshot without
authorizing the rejected socket.

Dynamic permit keys include generation. Delayed old-lease release and delayed
snapshot invalidation cannot remove a permit for a newer generation. The
physical monitor owns only a weak reference and is canceled with its
protector. HTTP/2 full reconnect also obtains a target-aware generation lease
and retains it through TLS and driver teardown; the stream closes before the
authorization is released. Desktop proxy mode without authoritative physical
generation does not claim current migration readiness.

When a VPN-created runtime is detached into proxy mode, its protection policy
changes only after the Agent acknowledges a Clean transaction with no active
packet session. The old physical monitor is canceled and stale VPN-generation
setup is rejected. Local proxy listeners remain open; one internal reconnect
may release the old transport's transaction-bound sockets. Subsequent proxy
connections use ordinary host networking and do not query the released Agent
operation. A failed or incomplete rollback never authorizes this transition.

## Android UDP rebinding

On Android a CONNECT-IP network change can preserve the local UDP port.
The packet pump suspends application delivery and drains outgoing TUN traffic
while it waits for a usable network. The H3 actor stops old-path I/O, joins
the old receiver, discards queued wire packets and outgoing QUIC DATAGRAMs,
and closes the socket before releasing its lease. It binds a new socket to
the same local address and port and obtains protection and an exact-generation
binding for the same peer. The two sockets never share the port.

The kernel can report an unreachable route before Android selects a network
or finishes updating the VPN underlay. On an established tunnel the actor
can pause I/O for up to three seconds on route or address loss. Only a
published generation change allows handover. Without one, the original
error propagates. Cancellation and any earlier migration deadline take
precedence.

The local address pair still identifies the active quiche path. The actor
resets its PMTU and asks quiche to revalidate reachability without allocating
a candidate or consuming spare connection IDs. A delayed response to an old
challenge cannot validate the new binding. The actor requires a fresh
response to a challenge of at least 1200 bytes and checks the generation
again before publishing success. A newer generation supersedes outstanding
checks, including any regional exit check, and keeps application traffic
suspended until the latest checks succeed.

The same local port can recover a previous NAT mapping when returning to a
network. The upstream NAT can assign a different port, especially after an
idle interval. Neither the public mapping nor the peer's acceptance of a
new path is guaranteed. If binding or validation fails, the client
re-establishes the tunnel with the selected profile. A regional connection
must repeat helper setup and exit verification.

## Candidate migration transmit barrier

`MigrationTxBarrier` pauses new application DATAGRAM injection only during a
validation send cycle. Active output must reach quiche `Done` within 50 ms and
64 generated packets before candidate probing is allowed. An incomplete drain
releases the barrier without purging or dropping application data. Candidate
validation then uses its exact path, and normal active injection resumes when
the cycle ends. The same bounded drain runs before promotion so no pending
old-path wire output can be sent after that socket becomes retiring. Normal
wire generation explicitly selects active; only the barrier drive selects
candidate, and the socket router rejects all retiring sends.

The locked quiche 0.30.2 contract test creates a real pinned-TLS client/server
pair entirely in memory, exchanges spare connection IDs, queues an encoded
CONNECT-IP HTTP DATAGRAM, drains active, probes candidate, and delivers each
wire packet to the peer. The application DATAGRAM arrives during active drain;
no application DATAGRAM arrives during the candidate cycle before promotion.
This test remains a prerequisite for migration activation. A full H3 loopback
test also establishes CONNECT-IP, echoes application packets before and after
migration, verifies one CONNECT request and an unchanged connection instance,
and confirms all socket leases are released on actor close.

## Migration orchestration

The command channel has capacity one. Each request carries a three-second
deadline covering command delivery, exact-generation preparation and path
validation. Only a newer generation can supersede an attempt; older/equal
requests return `StaleRequest`. Preparation is one actor-polled future, not an
unbounded task queue. Dropped callers, timeout and supersession cancel that
future and close the candidate before replying or starting another attempt.

Ordinary sessions using separate candidate sockets keep pumping the old
active path while the migration reply is pending. On Android, an active
CONNECT-IP tunnel checks the physical generation
immediately after subscribing and whenever the socket protector signals a
change. The signal carries no authorization. The pump reads the current
generation even when several changes arrive together. Platforms without this
subscription retain the 100 ms check. A closed subscription triggers an
immediate check and restores that same interval across busy packet polling.
H2 and a withdrawn outer family immediately use complete reconnect. Missing
platform family metadata is resolved by exact protected socket preparation
and QUIC validation; it never permits an unprotected send.

For separate candidate sockets, promotion requires an explicit validation
event, `is_path_validated` and a fresh generation, connection and lease check.
In one non-awaiting actor
section, `migrate_source`, the full socket/lease/generation role swap, and PMTU
invalidation occur together. PMTU is revalidated once. An unexpected mismatch
between quiche's active path and the socket binding fails the connection rather
than performing a partial reverse migration.

After candidate promotion the old socket remains receive-only for at most
two seconds. A path closure or a new generation removes it sooner.
A packet sent before promotion may
arrive afterward; tests distinguish delayed arrival from a new retiring-path
send. The latter is always forbidden.

## Connection IDs and failure behavior

Both the configured active-CID limit and the local target are four (one active
plus at most three spare SCIDs). SCIDs are 20 CSPRNG bytes and reset tokens are
16 CSPRNG bytes. Retired SCIDs are drained and replenished within the negotiated
limit. `IdLimit`/`OutOfIdentifiers` produce the stable local-CID-unavailable
reason; missing peer spares produce peer-CID-unavailable. Neither is a
connection failure by itself. If a migration needs an unavailable CID, its
bounded request fails and netstack reconnects. quiche's own path table is
bounded by the negotiated limit; it is not expanded to evade CID exhaustion.

No CID, reset token, descriptor, or endpoint address is added to logs, IPC, or
diagnostic exports. Routing failures use fixed text; quality uses allowlisted
reason enums only.

## Validation boundary

A failed system-proxy cleanup during VPN-to-proxy detach must not activate
ordinary host egress, even if Agent rollback subsequently reaches Clean. The
runtime keeps the strict VPN protector, rejects new hot frontend/system-proxy
mutations on the closed transaction, and queries the Agent for a fresh Clean
state on a detach retry. A historical Clean response is never authority for
later host egress. Host policy activates only when every detach cleanup step
succeeds and a MASQUE session is available for handoff.

Android refreshes its cached generation from the authoritative Java counter
while holding the runtime-install lock and before starting a worker. A stale
bind also refreshes that cache without authorizing the rejected socket; the
next bounded attempt must still bind the exact current generation. Notifications
and refreshes publish monotonically, so a delayed callback cannot restore an
older generation. This closes the pre-install lost-notification window without
weakening protection or creating a device session for validation.

Workstation unit tests cover capacity, active uniqueness, candidate
supersession, socket-before-lease teardown, exact routing, shared-buffer
backpressure, generation races, CID replenishment, and the wire-level barrier
contract. Kotlin host tests cover G0/G1/G2 retention, absent networks,
out-of-order notifications, and history clearing. Pure Windows route-selector
tests cover TUN/owned-bypass exclusion, disconnected links, preexisting route
preservation and hard route/interface bounds; lease tests cover late release,
late invalidation, generation rejection and monitor cancellation. None of
these tests calls native route/WFP mutation APIs on the workstation.

Actual Android bind/protect instrumentation, device/service lifecycle,
external leak observation, and controlled performance measurements require
the protected environments from [Contributing](../CONTRIBUTING.md#development-machines). Without those environments they
are `not_run`, not passes, and the infrastructure tests do not replace them.
