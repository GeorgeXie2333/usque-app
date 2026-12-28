# Continuous connection and proxy recovery

The Connect action creates a cancellable connection intent. Local preparation
starts once; transport recovery continues until a connection succeeds, the user
stops, or a credential/configuration/protection failure requires user action.

| Default | Value |
| --- | --- |
| Retry after a failed WARP round | 1 second, indefinitely |
| Retries of a chosen chain node in a new connection | 1 second apart, started within 15 seconds |
| Physical event settling | 100 ms |
| Auto H2 start after H3 | 250 ms |
| Candidate limits | 14 total; H3 8; H2 10 |
| Candidate timeout | H3 8 seconds; H2 2 seconds |
| Alternate address family delay | 250 ms |
| H3 idle keepalive | 30 seconds |
| H2 PING interval | 5 seconds |
| ACK/PONG deadline | 4 × RTT, clamped to 3–10 seconds |
| Scheduling-pause grace | 5 seconds |
| HTTP/SOCKS remote connect budget | 10 seconds of ready time |

Automatic selection retains the full configured Consumer pool, port, SNI and
IP-family policy. H2 excludes the HTTPS-only `.1` hosts, reshuffles IPv4 and
resamples IPv6 after a completed round. There is no persistent winning-endpoint
cache or blacklist. A newer network generation retires old candidates before
selecting another winner. Candidate slots remain occupied until cleanup completes.

Smart country selection can race addresses twice for each helper. When using
automatic endpoints, the first eligible H3 address of each family keeps its
normal start time. Further addresses of the same family start 500 ms apart
on the temporary WARP connection (250 ms for a single family) and one second
apart on the relayed connection. This reduces simultaneous handshakes across
groups. Per-attempt timeouts, candidate limits and verification still apply.

Recovery waits on a monotonic timer and network observations. Missing physical
interfaces keep the same intent active. Windows proxy observation reads source
addresses and default routes; VPN mode uses existing Agent observations and
exact endpoint authorizations. Android retains its TUN and updates underlying
network bindings. Android still reconciles the full network list and capabilities
once per second to catch missed callbacks. Selection skips restricted networks
and, on Android 9 and later, standby paths until Android makes them available
to apps. Internet validation affects ranking only. The monitor examines links
in selection order until it finds a usable path, using the same link properties
for routes and DNS.
Linux checks its Agent's physical snapshot every second;
transient missing snapshots and routes preserve the session. Windows automatic
candidate authorization waits for the Agent to release a retiring lease before
retrying the same exact endpoint and generation.

Linux proxy observation compares source addresses and route snapshots. Its IPv6
route fingerprint excludes reference/use counters and enumeration order, while
retaining prefixes, gateways, metrics, flags and interfaces. Unknown snapshot
formats retain their raw change detection; missing and empty snapshots remain
distinct. These observations stay process-local and do not change host routing.

HTTP and SOCKS listeners remain bound during recovery. Requests wait through a
shared health subscription before sending application bytes. DNS/TCP work
interrupted by a new outage returns to waiting, carrying its remaining ready-time
budget. Request bodies use backpressure. Existing relays keep their normal
EOF/RST semantics and CONNECT-IP retains its local TCP state. DIRECT and REJECT
routes are evaluated before WARP readiness. UDP associations retain their local
port and control connection; idle expiration pauses and outage datagrams are
dropped. A failed chained SOCKS UDP upstream is replaced on the next datagram.
UDP DNS/send tasks are bounded and cancelled when their tunnel generation ends.

During normal operation, the UDP idle timer (60 seconds by default) retires
outbound sockets, route decisions, pending replies and workers. The TCP control
connection keeps its own local UDP relay port and client address binding.
A new datagram can resume forwarding without another UDP ASSOCIATE. A zero
client port is learned from the first accepted datagram. A second connection
from the same IP receives a separate relay. The tunnel uses the assigned
address for each available IP version and rejects a missing version locally.
Closing the TCP connection or stopping the session also closes an idle relay.
HTTP and encrypted-DNS pools retire entries from previous generations.

Packet-based chain exits activate local HTTP/SOCKS protocol handling while
waiting for the final network. DIRECT requests can run immediately. The final
stack adopts those listeners and wakes existing waiting requests. OpenVPN and
WireGuard recovery keep packet channels alive; a new Proton WireGuard generation
creates a new local-agent authorization session before business traffic resumes.
Pipelined SOCKS bytes remain bounded and survive a client write-half-close.

The shared frontend admission limits bound connections before protocol parsing.
Connection diagnostics expose `waiting_requests` and `peak_waiting_requests`.
Candidate IDs, protocol readiness, retry scheduling and network changes retain
the existing bounded connection timeline. Repeated recovery reasons share a row
with a repetition count. No addresses or credentials are added
to these counters.

## Regional WARP recovery

[WARP exit region](WARP_EXIT_REGION.md) owns a bounded connection round. A
successful session can attempt migration on a new physical network. Once
migration succeeds, forwarding resumes and Smart checks the requested
country. Manual mode retains the original helper observation until a full
rebuild measures the same selection again. A failed migration or a lost
session starts a complete round using the original selection. The ordinary
one-second retry loop and H2 fallback do not extend a regional round. Initial
startup and manual helpers retain their bounded attempts.

After a Smart session has carried traffic, temporary failures leave the original
supervisor in Reconnecting. It retries the same country immediately on loss,
then after 5, 10, 20, 30 and up to 60 seconds. An empty pool waits 60 seconds.
A usable new network can advance the timer. Missing physical connectivity
does not spend helper slots. A manual disconnect cancels the timer, candidate
work and directory requests. Cleanup must finish before a new owner can start.

The local TUN mux, protected DIRECT sockets, split DNS and rejection policy
stay active during these rounds. Traffic intended for WARP cannot switch to
physical egress. Tunnel-only DNS fails locally during the outage so stalled
queries cannot occupy all permits. Authentication, identity, socket protection,
invalid settings and unconfirmed helper cleanup still end the attempt safely.
The platform retains its existing protection policy on terminal failure.

## Chosen chain node

A new connection does not wait for a chain node forever. Once WARP is ready, a
node that sends nothing back for 10 seconds ends the attempt; one that answers
keeps its 35-second negotiation budget. Another attempt starts only within 15
seconds of the first, so a silent node fails after about 21 seconds and one
that refuses connections after about 15. An OpenVPN configuration with several
endpoints still tries each of them once, and WARP via WireGuard keeps its own
27-second handshake schedule. The connection then ends with a terminal
failure (`GateFailure::Unreachable`, or the Proton cause) that names the node, and
the next attempt is the user's. The same limit applies when a connected session
switches to another node.

Time without WARP never counts: an interruption restarts the window. A node
that already worked in this connection has no such limit when the session is
recovered, because it may come back. This covers Android service recovery and
protected Linux and macOS sessions with the Kill Switch
(`VpnGateStart::recovering`). HTTP and SOCKS5 servers follow the same rule: only
their first successful check removes the limit.

## VPN Gate country recovery

A chain that names a [VPN Gate country](VPN_GATE.md#country-instead-of-a-server)
dials each server once. A round of failed servers is not a terminal failure: the
next round starts at least 30 seconds after the previous one began, until a
server connects or the user stops. A WARP interruption during a round uses the
ordinary recovery and does not consume servers. A refreshed list without any
server in the country is terminal, because repeating the round cannot help.

## Control protocol

`Capabilities.continuous_connection` uses field 51. A capable client sends
`ConnectRequest.continuous` (field 2) or `RetryRequest.continuous` (field 1).
The response acknowledges Preparing; status subscriptions deliver later progress.
The desktop client uses a five-second acknowledgement deadline. On timeout it
queries status without resubmitting the command. Missing flags retain bounded
legacy startup. Android carries the flag as runtime MethodChannel/Binder metadata;
the saved Profile schema is unchanged. Reconfiguration inherits the running
continuous flag unless the caller explicitly supplies another value. Android
completes service recovery and account handoff after the current native snapshot
is ready and, in VPN mode, its TUN is attached.

Diagnostics append `ConnectionMetrics.waiting_requests` (67),
`peak_waiting_requests` (68) and `ConnectionEvent.repetitions` (13).

Duplicate requests wake the existing recovery task. Stop cancels the intent and
all pending candidate/request work. Shutdown and data removal join an unpublished
startup worker before completing platform cleanup. Continuous network startup releases the
desktop mutation lock while awaiting transport work. The UI retains its Cancel
action throughout Connecting and Reconnecting, with existing localized labels.

## Validation

Deterministic coverage includes two hours of fixed retry intervals, offline
periodic recovery, 100 ms network settling, H3 blackholes with H2 admission at
250 ms, full H2 pool traversal, shared candidate limits, long request waits,
POST body delivery, client cancellation, and old/new protobuf defaults.

Workstation gates and isolated measurements are recorded in
[the validation record](CONTINUOUS_CONNECTION_VALIDATION.md).
