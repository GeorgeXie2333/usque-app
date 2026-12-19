# Network quality metrics

Usque's transport layer maintains one process-local, non-persistent network
quality source per managed tunnel. It is sampled at most once per second and is
cancelled with the tunnel runtime. This internal model does not itself emit IPC,
write a log, persist history, or upload data.

Each connection attempt has private transport state, UDP/allocation counters,
and H3 queue metrics. Only selection by the transport supervisor promotes an
attempt into the sampled source; losing Happy Eyeballs attempts and non-bearing
recovery probes cannot reset or overwrite the active connection. Runtime queues,
direct DNS state, and runtime allocation counters remain shared across reconnects.
One snapshot captures one selected attempt, and a promotion resets interval-loss
and classification baselines without replacing the runtime's sampler.

HTTP and SOCKS5 chain exits combine their own application traffic counters with
the selected WARP® transport's quality observations. Proxy handshakes and WARP
overhead are not counted again as application traffic. RTT, loss, congestion,
PMTU and socket observations describe the WARP path, not an end-to-end probe of
the final proxy or destination. Unsupported H2 and L4 metrics remain unavailable.
Replacing either the final exit or the selected WARP connection starts a new
sample history; changing only local listeners preserves the existing history.
Stopping a final exit closes its sampler without ending a reusable WARP source.

## Availability

Every metric carries one of four states:

- `Available`: a real observation is present.
- `Unsupported`: the active transport or locked dependency cannot provide it.
- `NotReady`: the transport supports it but has no valid interval/sample yet.
- `Stale`: the last valid observation is retained but the transport has marked
  it stale. H3 uses the three-second sample age; H2 uses an actual PING timeout.

A numeric zero is therefore never used as a substitute for unsupported,
not-ready, or stale data. H2 loss, congestion window, bytes in flight, and PMTU
are `Unsupported`. H2 PING RTT is `NotReady` before the first PONG, `Available`
after a valid PONG, and `Stale` after its adaptive soft deadline. If the locked
h2 build cannot provide `PingPong`, H2 RTT is explicitly `Unsupported` while the
tunnel remains usable. The locked quiche 0.30.2 `PathStats` exposes smoothed RTT,
minimum RTT, variance, loss, congestion window, delivery rate, and PMTU, but not
latest RTT or current bytes in flight. Those two fields are explicitly
`Unsupported`; smoothed RTT is never relabeled as a latest RTT sample.

For H3, PMTU remains `NotReady` while quiche is probing and becomes available
only when `Connection::pmtu()` reports a completed result. The effective
CONNECT-IP payload is the smaller of the Profile MTU and quiche's real
DATAGRAM writable length after the encoded quarter-stream/context prefix. A
result below the IPv6 1280-byte minimum is `Degraded`; it is never advertised
as a usable IPv6 MTU.

Interval H3 loss uses monotonic deltas:

```text
delta_lost_packets * 10,000 / delta_sent_packets
```

The first interval, an interval with no sent packets, and a counter reset are
`NotReady`. A new connection instance clears the delta baseline and short-term
quality history.

Known limitation after the 2026-09-24 transport rollback: the pinned recovery
backends again leave per-path `lost_bytes` at zero even when packet loss is
reported. Treat byte-loss observations from this candidate as unavailable for
comparisons; a displayed zero does not establish absence of loss. Packet-loss
counting is separate. The withdrawn accumulation fix and candidate scope are
recorded in [MASQUE performance validation](MASQUE_PERFORMANCE_VALIDATION.md#device-regression-and-baseline-restoration-2026-09-24).

## Bounded queue map

Queue payloads are never copied for measurement. Tokio queues use tracked items
plus an item capacity and byte semaphore. Actor-owned queues use the same atomic
entry accounting. Enqueue/dequeue/drop counts, item/byte high-water marks,
oldest age, close, and cancellation state are process-local numeric data.

| Queue kind | Actual boundary | Bound and accounting |
| --- | --- | --- |
| `TunToTransport` | Platform TUN attach to the packet mux | 1,024 packets; explicit 67,107,840-byte ceiling, which does not tighten the existing valid-IP size bound |
| `ProxyToTransport` | smoltcp proxy pipe drained by the single packet mux actor | The pipe holds 1,024 packets. Accounting starts when the mux removes a packet for routing. |
| `TransportOutgoingPackets` | Managed runtime into the reconnecting transport supervisor | 1,024 packets and 67,107,840 bytes |
| `H3DatagramSend` | quiche DATAGRAM send queue | 1,024 datagrams and a family-specific bound: 1,507,328 bytes for IPv4 or 1,486,848 for IPv6; a bounded metadata shadow is reconciled to quiche's public queue length |
| `H3WireSend` | Pacing-aware QUIC wire deque | 64 datagrams and a family-specific bound: 94,208 bytes for IPv4 or 92,928 for IPv6; entries complete only after a full UDP send |
| `TransportToTun` | Managed/final TUN batch sink | 1,024 logical packets and 4 MiB, independent of batch grouping; a re-attach atomically replaces the old tracked sink |
| `TransportToProxy` | Packet mux into the smoltcp proxy pipe | The pipe holds 1,024 packets. Accounting covers delivery from the mux to the pipe. |
| `DirectDnsRequests` | Active GeoSite direct DNS queries | System mode: 512 requests and 33,553,920 bytes (512 × 65,535). DoH/DoT: 64 requests and 4,194,240 bytes (64 × 65,535). Semaphore rejection is a queue drop and returns SERVFAIL |
| `FinalDnsRequests` | Active encrypted WARP / final-exit DNS queries (`final_dns`) | DoH/DoT: 64 requests and 4,194,240 bytes (64 × 65,535). Semaphore rejection is a queue drop and fails the query without plaintext fallback |

Packet queues keep the oldest timestamp in their FIFO head metadata and do not
take a mutex in the packet path. Direct and final-exit DNS requests can complete out of order,
so those low-rate control paths keep a bounded timestamp multiset under a local
mutex; snapshots still read only the published atomic oldest timestamp.

The proxy receive pipe transfers an already-owned packet into its reserved
queue slot without copying the payload. Borrowed callers retain a copying
convenience path. Both interfaces preserve queue capacity, cancellation and
the device's per-TxToken reservation; this does not remove QUIC or kernel copies.

On CONNECT-IP upload, the TUN attachment and the mux can reserve channel
slots, packet permits and byte permits together for a ready group of 2–64
validated packets. Each published packet gets its own entry and permits.
The sender releases any unused reservation, including on attachment
cancellation. If the group cannot be reserved immediately, the normal
cancellable per-packet path runs in order. The unsuccessful reservation
itself adds neither a wait nor a drop. A receiver that prefetches a packet
keeps its permits until consumption or disposal.

Other pre-existing bounded structures are deliberately not separate quality
queues:

| Structure | Why it is not another quality queue |
| --- | --- |
| H2 writer channel | Capacity is one encoded batch, and `TransportOutgoingPackets` measures the owning supervisor boundary; each `PacketBatch` is already capped at 64 packets and 256 KiB. |
| H3 actor outgoing/incoming channels | One outgoing batch. The 1,024-packet inbound budget covers 13 queued batches, one batch each in the actor and receive half, and 64 quiche DATAGRAMs. A blocked actor retains its batch until it reserves a delivery slot. |
| Direct-gateway inbound channel | It carries explicitly bypassed direct traffic rather than the managed transport path and remains bounded at 1,024 packets. |
| Local SOCKS5 UDP workers and replies | The [frontend limits](L4_PROXY.md#resource-and-recovery-contract) apply per association. The reply channel has 16 slots when stream DNS is configured and 128 otherwise. |
| Split-DNS UDP response channel | It is a bounded delivery queue after the measured `DirectDnsRequests` operation; counting it again would double-count one DNS request. |
| Supervisor ICMP return queue | Up to 32 synthetic replies including the one in delivery. [Packet Too Big feedback](h3-client-reliability.md#pmtu-and-fragmentation) has its own drop accounting. |

Android reads TUN packets into eight-slot slabs and transfers disjoint
`BytesMut` views through `TunPacketIo::start_send_mut_batch`. CONNECT-IP keeps
these views mutable across the TUN queue, mux/NAT edits and supervisor queue.
It freezes each view only after validation, TTL/Hop Limit decrement and checksum
repair, so live neighboring slab packets do not force a whole-packet copy.
The existing `Bytes` entry points remain available and copy only when a shared
allocation needs mutation. L4 still receives its existing immutable packet
representation. The VPN Gate external boundary freezes for native delivery
without adding another TTL decrement.

The Android and Unix TUN pumps stage up to 2,048 packets or 4 MiB before
admission, whichever comes first. They can continue reading while one batch
of up to 64 packets waits for admission. These staging limits are separate
from `TunToTransport`. The Windows shared-memory pump uses its own ring.

Memory-only regressions compile the actual Android slab producer and check
pointer identity across 130 packets, batching, both IP families, NAT collisions,
MTU changes, cancellation, backpressure and reattachment. These tests establish
ownership and packet correctness; throughput, CPU/RSS and device lifecycle
measurements require their separate isolated environments. MTU, buffer presets,
configuration, JNI, IPC and protobuf formats are unchanged.

The H2 ADDRESS_REQUEST rejection path is no longer unbounded. Both its pending
control deque and writer channel are capped at 64 capsules, with a 256 KiB byte
budget. Saturation fails closed with `SendQueueFull`.

Linux and Android reserve up to 32 receive buffers per `recvmmsg` call
from a pool of 192 slots shared by the active, candidate and retiring paths.
A short reservation can proceed immediately. Each delivered datagram holds
one permit until its buffer returns. Unused slots, including those skipped
after truncation or a `WouldBlock` result, return to the pool on exit from
the call. A short or failed reservation counts one pool miss. Each fresh
allocation also counts a miss. A pool miss alone does not indicate packet
loss. The [OS socket buffers](UDP_RECEIVE_BUFFER.md) have separate limits.

UDP receive truncation is a per-datagram drop, not a connection failure. Both
receive backends discard and count payloads above the 2048-byte bound while
preserving valid datagrams in the same drain. Discarded datagrams count toward
the 64-datagram actor budget; an all-discarded drain yields before retrying so
cancellation and other tasks remain responsive. Prefetched channel entries
retain both item and byte permits until actual consumption.

## Parallel CONNECT-IP sends

The supervisor admits one pending batch on a single connection. For
[parallel connections](NETWORK_SETTINGS.md#parallel-masque-connections)
it can have four batches in flight across the set, up to 256 packets or
1 MiB of input. Each member has at most one active send. A blocked member
keeps its place in order while other members can progress within that limit.
Delayed sends recheck the address families still permitted by all members.
Member failure still closes the set and cleanup waits for the drivers.

Flow hashing keeps a single flow on one member. The parallel sender records
up to 1,024 fragment associations for 60 seconds from the first fragment.
Later pieces cannot extend that deadline. A new first fragment triggers
expiry checks only when the earliest recorded deadline can have passed.
The sender drops later fragments without a live association. It uses the
same coverage rule as the mux below to recycle slots under pressure. Each
table is independent of [chain reassembly](CHAIN_PROXY.md).

## Packet mux mapping bounds

CONNECT-IP's TUN/proxy attribution table admits at most 65,536 main flows on
every platform, plus 8,192 outgoing and 8,192 incoming fragment mappings.
Paired reverse indexes share their forward entry's lifetime. A full flow
table rejects new flows. Each fragment table can reuse a slot at capacity
when it has seen all byte ranges of an ordinary UDP datagram. A tail alone
cannot establish coverage. The tracker stores up to four disjoint ranges
per ID and merges adjacent ranges. Gaps, overlapping ranges during tracking
or an unrecognized layout prevent early recycling. If no slot qualifies,
the table rejects a new ID. A conflicting first fragment makes the association
ambiguous and blocks later pieces until expiry. Rejections do not refresh it.

Coverage describes routing state only. Validation takes place during reassembly.
When a new UDP header is already present, a late tail with a different end
offset cannot override the UDP length. If a complete datagram fails its UDP
checksum, smoltcp IPv4 and the private IPv6 receiver may retain the contiguous,
non-overlapping prefix for one more tail. The retry expires within one second
and never extends the original lifetime. It requires the routing association
to remain available. Checksums cannot identify every stale fragment, and
IPv4 UDP permits an omitted checksum. Ordinary capacity and expiry drops
remain possible.

The mux schedules maintenance once per second, checking at most 4,096 entries
or slots per table per pass. The flow scan uses one queue entry per flow.
Fragment tables scan stable slots and use a bit per slot to find completed
groups under pressure. Activity refreshes timestamps without appending scan
work. Maintenance discovers entries idle for over five minutes on a bounded
pass. Tables grow on demand and release backing storage when empty. Capacity
logs contain only reason codes and cumulative counts and are emitted at most
once per thirty seconds. No traffic identifiers are added.

## Chain TCP buffers

Each CONNECT-IP proxy stack has a preferred TCP budget and a total TCP budget.
The respective limits are 32 and 48 MiB on 32-bit Android, 96 and 128 MiB on
64-bit Android, and 192 and 256 MiB on desktop. The stack selects the first
eligible tier at socket creation. Each pair below lists receive then transmit
capacity for that socket.

| Connection | Preferred tiers in order | Fallback |
| --- | --- | --- |
| Ordinary outbound TCP, including proxy DNS | 4 MiB / 1 MiB | 1 MiB / 256 KiB |
| OpenVPN TCP carrier, including VPN Gate | 4 MiB / 4 MiB, then 4 MiB / 1 MiB | 1 MiB / 256 KiB |
| SOCKS5 UDP ASSOCIATE control stream | Skips the preferred tier | 64 KiB / 64 KiB |

The larger transmit buffer applies to the single stream carrying many inner
flows. Preferred allocations must fit both budgets. A control socket counts
against the total and the fallback socket counter. When even the last tier
cannot fit, the stack rejects the new socket without evicting established
ones. Cancelling a pending connect releases its reservation. These figures
exclude the application relay, UDP storage and L4's separate stream budgets.
Process RSS also depends on actual use and other allocations.

## Chain read-ahead and batches

HTTP CONNECT reads in chunks of at most 4 KiB. Each response header is
limited to 16 KiB and 128 fields, with at most eight responses including
informational replies. On success, unread target bytes retain their own
admission reservation until released. Both ordinary and owned reads check
cancellation and deliver this prefix first. Only bytes handed to the caller
enter the final-exit receive counter. Eligible L4 relays can then pass an
owned receive chunk to the local stack without copying it into a second
relay buffer.

OpenVPN and WireGuard send only ready packets from one generation, up to 16
packets or 16 KiB per batch. OpenVPN TCP counts frame prefixes and flushes at
the end of each batch. Control traffic ends a batch and a larger legal frame
travels alone. The reader can hold one lookahead event. No timer delays an
isolated packet. The private UDP socket accepts up to 16 ready datagrams per
receive command. Its batched send command has a separate 64 KiB ceiling and
returns only the unsent suffix on partial acceptance. IPv6 fragmentation
uses ordered individual submissions. Raw IPv6 fragments and ordinary UDP
use separate sockets, so delivery across the two can be reordered. These
commands operate inside the private stack, separately from the physical
UDP receive pool above. The transport close log counts completed send
batches. If a batch is interrupted after partial acceptance, its prefix
may be missing from that diagnostic count. Application traffic counters
are collected separately.

Local regression checks cover call counts, byte ordering, cancellation and
budget release. Fewer stack commands need not reduce packet count or improve
end-to-end latency. The WARP RTT and queue metrics do not establish a change
in chain throughput.

## Direct gateway TCP memory

The direct TUN gateway charges ordinary DNS listeners, half-open sockets and
accepted TCP sockets to its existing platform TCP budget: 48 MiB on Android32,
128 MiB on Android64 and 256 MiB on desktop. These buffers face the local
application only; the physical connection uses the operating system's socket
buffers, so the round-trip time to the remote server does not size them.
`receive` carries upload data and `transmit` carries download data.

Sockets use two tiers. A socket takes 1 MiB receive and 1 MiB transmit buffers
while preferred sockets still fit within half of the budget. After that it takes
64 KiB receive and 256 KiB transmit buffers, and it keeps the tier it was
created with. The budget therefore admits about 88 simultaneous TCP flows on
Android32, 236 on Android64 and 473 on desktop, against 24, 64 and 128 with
symmetric 1 MiB buffers. Business flows use the shared one-shot adapter, which
does not reserve a spare accept socket. A failed admission releases its NAT
reservation, counts as `fallback_flow_capacity` and follows the existing
routing fallback. Established flows keep their allocations. The direct gateway
has a separate budget from the [chain TCP buffers](#chain-tcp-buffers).

## Proxy DNS resolution

Remote and configured proxy DNS share a four-second absolute deadline across
A/AAAA lookups, socket admission, bind/send/receive and resolver retries. System
lookup awaits are also bounded; late system results are discarded. Validated
NODATA and NXDOMAIN end that query type's retry chain, while temporary failures
may use the remaining deadline at another configured server. Question and
record validation precedes negative-answer classification. No DNS mode falls
back to a different mode.

The internal candidate interface owns unfinished query futures and yields each
address family as it completes. Dropping it cancels owned work. The aggregate
resolver remains available to UDP callers, preserving IPv4-first ordering for
remote/configured results and OS ordering for System mode.

HTTP and SOCKS5 share one target connector with a ten-second deadline covering
both resolution and dialing. It starts with the first available address, spaces
additional attempts by 250 ms, and admits at most two simultaneous attempts and
16 unique candidates. The second slot is reserved for the other family until
that lookup finishes; once only one family remains, both slots can use it.
Fast failures refill immediately. Resource-budget rejection stops new attempts
while allowing an existing attempt to finish. Authentication rejection and
cancellation stop the group; a winner cancels the remaining lookups and dials.
Direct-route policy and server-side name resolution keep their existing paths.

The hostname of the HTTP or SOCKS5 exit server has its own race inside the
current WARP session. A usable A answer can launch immediately. When AAAA
arrives first and A is pending, the dialer allows up to 25 ms for A if the
deadline permits. A late usable A answer can race a pending IPv6 dial without
waiting for the normal 250 ms stagger. Each response is filtered before
dialing. At most two simultaneous attempts and 16 unique addresses participate. DNS
queries for the final exit retain their reserved class on every attempt.
Changing the WARP session cancels pending resolution and dials. A numeric
server address skips DNS.

Stack creation retains ownership until its response is consumed. Cancellation
before allocation, during a TCP handshake, or with a queued response reclaims
the socket and TCP reservation. A cancellation wake also works with an idle
stack; a full command queue is drained before the normal cleanup pass. DNS UDP
owners retry close admission when that queue is full. These are in-memory
resource guarantees, not measured throughput or device lifecycle results.

## HTTP/2 flow control and PING

CONNECT-IP uses an explicit h2 client Builder with a 4 MiB stream receive
window, an 8 MiB connection receive window, and server push disabled. These
settings affect only the peer-to-client CONNECT-IP data path. The registration
control client keeps h2's small default Builder. The DoH direct-DNS client uses
its own explicit Builder: a 65,535-byte stream window, a 256 KiB connection
window, a 16 KiB header-list limit, and server push disabled. The send-buffer
limit is unchanged.

H2 receive batches span already-ready DATA frames, up to the common 64-packet
or 256 KiB limit. After the first packet, a batch polls at most 64 additional
DATA frames and returns immediately when no more data is ready. This also
bounds lookahead through empty or control-only frames. A peer that flushes one
DATAGRAM per DATA frame therefore does not force every buffered packet to use
its own downstream batch slot. Protocol handoffs retain their existing
memory limits; batches are not delayed to fill them. Partial capsules remain
owned by the receiver across cancellation, receive capacity is returned once
per consumed frame, and a lookahead failure is reported on the next receive
after delivering the already-completed batch.

For a one-byte DATAGRAM capsule type, the framer can return a slice of a
single DATA frame containing the complete payload even when the header
crosses frames. The assembly-copy counter then covers only the header bytes
copied during parsing. Split payloads still require assembly. Length checks
and IP validation apply on both paths.

One protocol PING may be outstanding at a time. The interval is five seconds.
The PONG deadline is three seconds before the first sample, then four times
smoothed RTT clamped to three through ten seconds. RTT and variance retain their
integer EWMA with alpha 1/8. Halfway through the deadline, the observation marks
RTT stale and increments the timeout counter while continuing to poll the same
PONG. If it
expires, the PING task records an error and the H2 driver fails with
`H2LivenessTimeout`, reported as `PACKET_RECEIVE_STALLED`; see
[HTTP/2 liveness](h3-client-reliability.md#http2-liveness). A usable RTT sample
resets the consecutive-failure counter. The classifier returns `Poor` when that
counter reaches three, but a blackholed PING normally counts only its soft
timeout and terminal error before the driver fails, so this rule is rarely
reached.

Each `reserve_capacity`/`poll_capacity` wait is measured with an actor-local
monotonic timestamp. A successful wait longer than one millisecond increments
the unified `capacity_wait` stall count and total/max duration. Errors and task
cancellation have separate counters and are never counted as successful stalls.

## H3 DPLPMTUD

H3 configures quiche 0.30.2 DPLPMTUD with three attempts per probe size. The
outer UDP payload ceiling is 1472 bytes for IPv4 and 1452 for IPv6. quiche's
locked implementation keeps ordinary data at its conservative 1200-byte QUIC
floor until a probe succeeds; the ceiling is used only as the optimistic probe
bound. Each active address pair has independent publication and revalidation
state.

An `EMSGSIZE` increments `pmtu_send_too_large_count`. If quiche confirms the
rejected packet is an outstanding [discovery probe](h3-client-reliability.md#pmtu-and-fragmentation)
above the ordinary send limit, the actor keeps the unsent tail and can
continue sending smaller datagrams. Other rejections clear the generated
wire queue and suppress sends for one second during automatic discovery.
If quiche has a completed PMTU result, the controller starts one
`revalidate_pmtu()` round. Three invalidated completed results inside ten
seconds terminate the H3 path. A separate 30-error budget
covers the locked search's ten bounded sizes with three attempts each, then
terminates with `PMTU_REVALIDATION_EXHAUSTED`. The typed reason survives startup
as well as an established driver failure and permits the existing safe fallback.
No inner or outer datagram is truncated.

During discovery and revalidation both published PMTU numbers are `NotReady`.
quiche's conservative data-send cap is not exported as a measurement. The last
validated value is retained only to count real changes when a new completed
result arrives; newly promoted paths never inherit it.

## Snapshot and quality label

The sampler keeps at most 30 one-second classification signals. It returns
`LimitedData` until five samples exist. H3 requires available RTT and interval
loss; H2 requires its real RTT and does not become poor merely because QUIC-only
metrics are unsupported.

- `Good`: RTT below 75 ms, H3 loss below 0.5%, every registered queue below
  50%, and no queue drop in the retained window.
- `Fair`: RTT below 150 ms, H3 loss below 2%, every registered queue below 80%,
  and no sustained drop.
- `Poor`: a threshold is exceeded, drops are sustained, PMTU is degraded, a new
  migration failure is observed, or the H2 consecutive PING-failure counter
  (soft timeouts plus PING errors) reaches three.
- `Disconnected`: there is no current connection instance.

## Privacy

The UI retains at most sixty one-second slots and 300 raw points per local
connection instance. Missing/stale/disconnected samples are gaps, not zero;
counter baselines reset on a new instance. H2 loss/congestion/PMTU/migration
are Unsupported, pending H2 PING is NotReady, and a soft PING timeout retains
the last measured RTT as Stale. Metrics are not persistence or upload inputs.
The internal metrics rollback stops quality publication and its capability,
not transport work or safety counters. See [rollback](network-quality-rollback.md).

Snapshot types contain only enums, integers, durations, booleans, and a
process-local random connection instance UUID. They do not contain socket addresses,
endpoint names, QNAMEs, DNS server names or bootstrap IPs, SSID/BSSID, QUIC
connection IDs, tokens, packet payloads, or free-form errors. Direct DNS and
migration failures use closed reason-code enums.

## MASQUE performance and capacity waits

Optional `QueueQuality.backpressure` starts a wait at the first capacity-blocked
poll of an async admission. Tokio can also return Pending solely because the
task exhausted its cooperative execution budget, even when all queue permits
are available. Those yields retain their normal scheduling behavior but do not
start a capacity wait. A later capacity-blocked poll starts its own timestamp.
Only channels with measured async admission publish this group; manually
accounted proxy/QUIC queue depth does not imply measured zero waits.
`waits` and `active` count started and ongoing waits;
`completed`, `cancelled`, `closed`, and `errors` count exactly one terminal
outcome each. Dropping a waiting future settles cancellation through RAII.
Immediately admitted packets contribute no wait sample. `total_us`, `max_us`
and the fixed 32-bin histogram measure completed waits in monotonic microseconds.
Bin 0 contains zero microseconds; bin n covers [2^(n-1), 2^n), with the final
bin including all larger durations. Queue drop counters retain their existing
meaning; waiting by itself is not a dropped packet.

The sampled `QueueBackpressured` timeline event carries the queue enum and the
actual completed admission wait in milliseconds, without a transport failure.
Sub-millisecond waits truncate to `0 ms` in the timeline; the microsecond
counters and histogram retain finer resolution. `transport_outgoing` identifies
the application-to-transport queue, not a particular QUIC stop reason.
Successful waits are sampled at counts 1, 2, 4, 8, etc. across a telemetry
lifetime, so increasing intervals between displayed events do not establish a
falling wait rate. In-progress/cancelled/failed waits remain visible in the
counters.
Real rejected admissions retain their existing failure semantics. The event
never clears or overwrites the most recent failure.

Optional `transport_performance` carries H2 DATA frames/bytes, delivered batch
packets/bytes, assembly-copy bytes, inbound mux copy bytes, and send timeouts.
H3 adds application batches/packets/bytes and stop observations: encoding pool
exhausted, DATAGRAM queue full, PMTU deferred, wire queue full, quantum reached,
QUIC Done with queued DATAGRAMs, UDP WouldBlock, partial sends, and EMSGSIZE.
A stop count is an observation, not a packet loss or a duration. In particular,
QUIC Done with backlog does not establish congestion-window exhaustion;
bytes-in-flight remains unavailable. Batch histograms have seven bins:
1, 2–3, 4–7, 8–15, 16–31, 32–63, and 64 packets.

Transport counters belong to the selected connection attempt. Queue counters
belong to the registered queue lifetime, and mux copies/timeouts to the shared
runtime telemetry lifetime; hot attachment changes can retain those counters.
Use deltas from the same published connection instance; discard the comparison
baseline on any instance change. Snapshots are relaxed atomic observations,
not transactions across counters. Missing groups in older peers are unknown,
not measured zero. H2 and H3 groups are only present for the corresponding
active transport. Detailed fields are exported locally through existing
diagnostics, with fixed numeric allowlists and bounded histograms on Android.
No packet data, destinations, credentials, or automatic upload are added.

## DIRECT gateway diagnostics

The shared TUN sink charges each batch for its packet count and bytes.
A single-packet DIRECT return and a 64-packet tunnel batch draw from the
same 1,024-packet and 4 MiB budget. Each batch holds at most 64 packets
and 256 KiB. If only a prefix fits, the mux offers that prefix in FIFO
order and counts the discarded tail in `drop_items` and `drop_bytes`.
If the first packet cannot fit, the mux attempts the normal nonblocking
send and counts the entire batch on capacity rejection. It never skips a
large packet to admit a smaller one behind it. If the receiver closes
during a reattach, cleanup removes only the matching sink. A replacement
sink stays active.

For an admitted DIRECT UDP flow, the gateway keeps separate upload and
download operations alive. A physical reply can progress while a userspace
receive is pending, even if the stack has already removed that datagram
from its queue. Cancellation or a terminal I/O error retires both directions
and the egress lease. If the stack command queue is full, socket cleanup
retries the close when space returns.

During CONNECT-IP upload, the packet mux keeps one active transport send. If
that send waits for capacity, the mux can still classify TUN packets in order
and send DIRECT traffic to its gateway. Tunnel packets and DIRECT fallbacks
wait in the next FIFO batch. The mux reserves room for the largest valid IP
packet before each read, up to 64 packets and 256 KiB per batch. This bound
includes the packet awaiting a DIRECT decision or an ordered retry. Staging
occurs after dequeue from `TunToTransport` and before transport admission.
It leaves the capacities of both measured queues unchanged.

A full batch stops read-ahead. Fragments and a SYN that would replace a
TCP mapping also wait for earlier admissions to protect their identifiers.
The proxy and a prepared TUN batch compete for the next send. The mux skips
cancelled attachments before admission and pauses mapping expiry while
either batch owns routed packets. Prolonged congestion can still delay DIRECT.

The packet mux keeps at most one pending DIRECT setup. Physical authorization
does not block DIRECT or tunnel return delivery, proxy traffic or maintenance.
Further TUN ingress waits in the existing bounded FIFO until that setup finishes;
this does not provide concurrent setup for all TUN flows. Attachment cancellation
retires the pending setup and its uncommitted mapping without discarding the
runtime's established DIRECT flows.

The Windows shared-memory pump keeps at most one pending upload batch and
one pending download packet.
A full ring defers that direction while the other can progress. Published batches
stop at 64 packets or one quarter of the ring, and any completed prefix signals
its consumer before a blocked suffix is retried. These bounds and deterministic
fairness tests do not establish real-time jitter or throughput on a native VPN.

Desktop diagnostic exports add an optional `direct_gateway` section to
`transport-performance.json`. It is separate from the H2/H3 attempt counters
and the existing nine quality queues. Android also carries the ten fixed numeric
counters through its allowlisted JNI quality snapshot and exports them as
`direct_gateway` in `network-quality.json`. Android saturates these counters at
the signed 64-bit maximum before JSON encoding and rejects non-integer, negative
or out-of-range values at its bridge. Unknown keys and destination/error text
are excluded. The quality label, desktop protobuf schema and visible UI remain
unchanged.

An absent gateway registration is `null`, not a measurement of zero. A new
gateway starts a new counter lifetime, and retired gateway tasks cannot
increment the replacement's counters. Android exports the currently captured
runtime quality; these counters are not added to its retained terminal
connection timeline. Capture diagnostics while that runtime is active. Existing
runtime shutdown/reset clears the quality rather than carrying old DIRECT
counters into a new session. This addition uses the existing sampling and
capture paths and does not install a tracing subscriber or add a polling loop.

`fallback_total` counts TUN TCP/UDP packets selected for DIRECT that instead return to
the tunnel path. Fixed reason counters distinguish `fallback_unavailable`,
`fallback_worker_failed`, `fallback_flow_capacity`, `fallback_setup_failed`,
`fallback_unsupported_target` and `fallback_rewrite_failed`.
`fallback_flow_capacity` covers a full flow table and an exhausted direct TCP
buffer budget; `fallback_setup_failed` covers every other failure to create the
flow. They count packet decisions, not unique destinations or flows. Ordinary
PROXY traffic, internally handled DNS and packets consumed by REJECT or
unavailable-family handling do not
count as fallback. `flow_failures` separately counts asynchronous failures after
a mapping was created; it does not claim that those packets were retransmitted
through the tunnel.

`return_queue_drop_packets` and `return_queue_drop_bytes` count packets rejected
by the gateway's full 1,024-packet return channel, including internal DNS and
local refusal replies using that channel. They do not include the later shared
TUN sink's drops. Counters saturate and are independent of log suppression.
Default WARN summaries contain only fixed reason codes and numbers. Each reason
has one bounded suppression gate: its first event logs immediately, and a later
event after 15 seconds reports cumulative and suppressed counts. There is no
per-address limiter or periodic task; use the export for exact totals when no
further event arrives. These are local observations, not external leak or
performance measurements.

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
