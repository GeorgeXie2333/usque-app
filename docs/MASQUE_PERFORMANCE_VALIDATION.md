# MASQUE performance candidates

Base: `d00dafb9f9d4e2e86ecd2ffb89d4d9b91f446543`. Started 2026-09-24.
The candidate sequence is A (measurement), B (duplex progress), C1 (H2
ownership/framing), C2 (Android ready writes), D (H3 bounded sending).
Each candidate is a separate commit; the complete commit containing a stage's
record identifies its tested source. Later records list previous full SHAs.

Status update: after the Android regression reported on 2026-09-24, `b33d59f`
withdrew the three post-`b5eb520` transport commits as a group: `1122daa`
(DATAGRAM window growth and loss accounting), `add8b68` (H2 split-capsule
payload retention) and `197b1f2` (portable UDP nested readiness). Later records
add separately tested changes: `52ebb9d` (PTO correction), `4f40385` (H3
receive-burst fairness) and `9957329`, which reintroduces the portable UDP
sender change from `197b1f2` as its own candidate. `9957329` was compared only
with Windows physical-interface H3 SOCKS pairs; its Android device comparison
is `not_run`. The workstation retention decision below is historical,
superseded by the [device regression record](#device-regression-and-baseline-restoration-2026-09-24).

## A — measurement baseline

Changes: append-only queue wait/performance metrics, typed non-failure timeline
event, bounded Windows/Android bridges and local diagnostic export. The original
packet scheduling and copying behavior is retained. MTU, windows, queue/pool
capacities, congestion algorithms, and send quantum are unchanged.

Correctness coverage includes actual-Pending detection, repeated polling,
immediate admission, cancellation/drop/receiver close, permit release,
exponential event sampling, old/unknown wire fields, missing groups, and
bounded numeric-only JSON export. Wait cleanup is RAII and does not mutate
network settings. No destination, payload, credential, or free-form error is
added to performance export.

Validation on Windows x64, pinned Rust 1.97.1, Flutter 3.44.7
(`84fc5cbb223bc12f83d65b647ff8a56caf779ffd`), NDK 29.0.14206865:

| Command (repository root unless noted) | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,263 passed, 8 ignored, 0 failed in the full workspace |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `buf lint` | exit 0 |
| `buf format --exit-code --diff` | exit 0 |
| `buf breaking --against '.git#ref=d00dafb9f9d4e2e86ecd2ffb89d4d9b91f446543'` | exit 0 |
| `flutter pub get --enforce-lockfile` in `apps/usque_gui` | exit 0 |
| `dart format --output=none --set-exit-if-changed lib test` in GUI | exit 0 |
| `flutter analyze --no-pub` in GUI | exit 0 |
| `flutter test --no-pub` in GUI | exit 0; 657 tests including goldens |
| `& ../../tool/prepare_windows_plugin_junctions.ps1 -FlutterProject .` in GUI | exit 0 |
| `flutter build windows --release --no-pub` in GUI | exit 0; compile only |
| `flutter build apk --debug --config-only --no-pub` in GUI | exit 0; configuration only |
| `.\gradlew.bat --no-daemon :app:ktlintCheck` in GUI/android | exit 0 |
| `.\gradlew.bat --no-daemon :app:testDebugUnitTest :app:lintDebug` in GUI/android | exit 0 |
| `pwsh -NoProfile -File tool/check_source.ps1` after Windows helper in same session | exit 0 |
| `python tool/check_repository_policy.py` using the verified executable below | exit 0 |
| `git diff --check` | exit 0 |

Python uses a verified Python 3.12.14 executable; its workstation path is
omitted, and later records write it as `<python>`.
SDK paths resolve from uncommitted `local.properties`; Flutter commands use that
SDK explicitly. Logs stay in the local temporary directory. Initial failures
(an exception-type test expectation and Kotlin line length) were fixed and the
full affected suites rerun. Vendor linker/Gradle deprecation notices remain;
no check or warning policy was weakened.

## B — duplex queue admission

A source: `e43493e47bb081faa351090bdb532d7d5687d1d1`.
The mux retains one pinned outgoing admission future, pauses both input queues
until it resolves, and continues tunnel/direct replies and priority cancellation.
Routing and NAT complete before the future is created. Queue accounting is
owned by the future and released on error/cancellation. Flow expiry scans pause
while an admission is outstanding. One separately bounded proxy delivery batch
preserves proxy order; synchronous classification delivers its TUN subset first.
Only further tunnel batches pause while proxy delivery waits. Closed proxy
receivers drop their bounded delivery tail and release accounting.

The original implementation failed the new full-uplink and blocked-proxy
reverse-progress tests (502 passed, 2 failed in the library test run). The
regression asserts replies while capacity remains full; it does not drain the
uplink first. Additional tests cover colliding TUN/proxy ports, restored reply
bytes/checksums, direct replies, global cancellation, attachment replacement,
receiver close, exact-once admission order, capacity recovery, expired NAT
mapping retention during a wait, and cancellation of a proxy delivery tail.
GEO/internal DNS asynchronous direct-flow creation retains its existing behavior;
this stage does not eliminate that independent wait.

B checks completed with exit 0:

- `cargo fmt --all --check`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test`
  (1,270 passed, 8 ignored, 0 failed)
- `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2`
- `python tool/check_repository_policy.py` (verified executable listed above)
- `git diff --check`

The GUI and wire schema are unchanged from A; their checks were not repeated
for this Rust-only scheduling change. No device throughput result is available.

## C1 — H2 framing and conditional inbound rewriting

B source: `ff48bef4590e12ab7ad8c6642d63200c9deb9e96`.
A private H2 framer retains the current DATA as `Bytes` and copies only an
incomplete capsule into a bounded partial buffer (at most 65,552 bytes). It
finishes that capsule before interpreting the DATA tail, so the size check is
per capsule instead of aggregate buffered bytes. The mux first classifies an
immutable packet and obtains mutable storage only for an actual NAT identifier
or quoted ICMP rewrite. Copy counters are accumulated at drain/batch boundaries.
The larger connection state is boxed once when creating the private transport
enum; no per-packet task/boxing is introduced.

Before the fix, the three new storage/boundary tests failed (509 passed,
3 failed in the transport library): complete-DATA pointer retention, maximum
capsule tail plus following capsule, and no-rewrite inbound pointer retention.
The small-window test already passed and remains a regression guard: a 65,535-byte
IP packet traverses a 1,024-byte stream receive window, with used capacity back
to zero. Every DATA still returns its capacity exactly once. The 128-packet
ready-frame regression, control order, bounded rejection replies, incomplete
receive cancellation, deferred lookahead error, EOF and batch bounds remain.

New property tests use the locked proptest dependency for arbitrary bytes and
random chunking. Deterministic tests split every position across all four
varint widths and verify that the following complete capsule retains its DATA
pointer. Owned inbound tests cover IPv4, IPv6, fragments, ICMP quotes, policy
rejection, shared-source immutability and unique-allocation reuse.

C1 checks completed with exit 0:

- `cargo fmt --all --check`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test`
  (1,280 passed, 8 ignored, 0 failed)
- `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2`
- `python tool/check_repository_policy.py` (verified executable listed above)
- `git diff --check`

The unchanged protobuf/GUI/Kotlin checks retain A's results. No device
throughput or allocation/CPU improvement is claimed from unit tests alone.

## C2 — Android ready TUN writes for MASQUE

C1 source: `262f136fb29f3bdaeadc0580105bbcb128c5dbff`.
The ready write loop now requires a TUN and packet I/O, with an optional L4
observer. The same bounded loop is shared with host tests: one pending packet,
at most 16 packets / 64 KiB / 200 microseconds, cancellation before each packet,
and a retained pending packet on WouldBlock or budget exhaustion. Each TUN
write remains one IP packet. Transport/write errors return to the session owner
for existing stop handling. The main asynchronous readiness branches remain.

Moving the former L4-only eligibility into the testable loop first reproduced
four failures without an observer (50 Android crate tests passed, 4 failed).
Removing that eligibility passed the same tests for both observer modes,
WouldBlock recovery/order, packet/byte/time budgets, errors, per-packet
cancellation, and pending-slot cleanup before a new simulated session. These
are deterministic pump tests, not actual Android VPN lifecycle evidence.

C2 checks completed with exit 0:

- `cargo fmt --all --check`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy`
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test`
  (1,284 passed, 8 ignored, 0 failed)
- `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy`
  (compiles the real Android caller and its optional observer)
- `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2`
- `python tool/check_repository_policy.py` (verified executable listed above)
- `git diff --check`

The unchanged protobuf/GUI/Kotlin checks retain A's results. No device
throughput improvement is claimed from host tests.

## D — bounded H3 send work

C2 source: `f3469b245791b069875797bdcd724fd4d937e0bf`.
Each synchronous application step prepares one fixed-size stack DATAGRAM header
and queries the effective payload limit once. The private encoder accepts only
packets validated by the batch admission boundary; public send methods still
reject malformed IP input. Every next actor round recalculates the limits after
network/path events. Header-copy and PMTU-defer counters are aggregated per step.
A guarded try_recv claims at most one ready batch without waiting, while the
existing recv branch still wakes an empty actor. Startup, pending-batch and
migration injection barriers remain in force.

Wait-group availability is also tightened: manually accounted queues without
an instrumented admission publish no wait group. For A–C2 comparisons, ignore
those queues' placeholder zero waits and use the measured TransportOutgoing
admission group and actual queue-depth/drop counters.

Application and wire steps now return typed progress and stop reasons, used by
metrics and tests. QUIC Done with backlog remains an observation, not a diagnosis
of insufficient congestion window. No queue/pool capacity, MTU, congestion
algorithm, send quantum, pacing deadline, path generation, UDP partial-prefix
handling, GSO, kernel parameter or vendored quiche algorithm is changed.

A test-only thread-local query counter first reproduced 64 payload-limit lookups
for one 64-packet batch (518 passed, 1 failed in the library run); it passes with
one lookup after the change. Additional tests cover one-batch ready admission,
startup/migration barriers, producer closure, pool exhaustion with zero/one/all
buffers returned, DATAGRAM full/recovery, public malformed input, bounded wire
progress, small quantum and Done with backlog. Existing PMTU regressions now
also assert deferred/cancelled stop reasons. The full suite retains four-algorithm
handshakes, future send times, migration generations, partial UDP completion
(0/1/N), WouldBlock, portable fallback and EMSGSIZE coverage.

D validation results:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,291 passed, 8 ignored, 0 failed |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `buf lint` | exit 0 |
| `buf format --exit-code --diff` | exit 0 |
| `buf breaking --against '.git#ref=d00dafb9f9d4e2e86ecd2ffb89d4d9b91f446543'` | exit 0 |
| `pwsh -NoProfile -File tool/check_source.ps1` after Windows helper in same session | exit 0 |
| `python tool/check_repository_policy.py` using the verified executable above | exit 0 |
| `git diff --check` | exit 0 |

The aggregate reruns Flutter analysis, Dart formatting, Kotlin ktlint, Ruff,
PSScriptAnalyzer and Buf checks against the final source. The unchanged GUI's
657 widget/golden tests, Windows Flutter release build, and Kotlin unit/lint
suites retain A's results. The eight ignored Rust tests consist of two isolated
Wintun-load tests, one optional supplied-profile test, four credential-dependent
live proxy tests, and one controlled WireGuard memory benchmark; none is a pass.
No benchmark or device performance result is inferred from these checks.

Candidates are local source commits. No CI APK artifact has been produced by
this task; candidate packages still come from the existing build workflow for
the selected full SHA. These are mechanism/correctness results; real throughput
gains remain unmeasured.

## Device and isolated evidence

All candidate throughput, CPU, RSS, device lifecycle, and protected-runner
results are `not_run`. Existing user screenshots are problem reports, not
controlled baselines. Local unit tests and compile-only builds do not establish
native VPN/TUN cleanup or leak behavior. No VPN/TUN session, system networking
mutation, APK/MSI installation, release signing, or publication is performed.

Use the existing build workflow for each full candidate SHA. Alternate each
candidate with its predecessor on the same dedicated test device/network,
SmarTone node, account, endpoint, MTU, routing and disabled chain proxy. Reconnect
for every protocol/algorithm choice. Start with three alternating pairs, then
at least seven pairs for confirmation. Export diagnostics before disconnect;
include candidate SHA, order and screenshots. Stop a set if heat or direct
baseline drift invalidates comparison. Compare same-instance counter deltas.
Unknown CPU/RSS stays unknown. Throughput median must reach 95% of control;
other measured budgets follow the existing performance policy. Claim a speedup
only when repeated improvement exceeds variability. Keep correctness fixes;
revert a performance subcommit with stable regression.

## Follow-up — device feedback and cooperative-yield accounting

Recorded 2026-09-24, based on source
`4a57f9f650969281e74ee5766c444a9a659e805a`. Its transport source is D;
the intervening commit changes the GUI disconnected headline. The user reports
building the tested package from current HEAD; this is not independent artifact
or device verification. The commit containing this follow-up identifies the
subsequent diagnostic correction, not the package in the screenshots.

| User observation | Download (Mbps) | Upload (Mbps) |
| --- | ---: | ---: |
| Earlier H2 | 308.7 | 586.2 |
| Earlier H3/Cubic | 902.1 | 380.4 |
| Current H2 | 539.6 | 395.5 |
| Current H3/Cubic | 1,008.1 | 346.0 |

These single measurements show higher download and lower upload than the
earlier screenshots. They do not establish a causal gain or regression: there
are no alternating repeated samples, CPU/RSS observations or paired diagnostic
deltas, and the earlier and current pairs show different exits. The current
H2/H3 screenshots use the same displayed exit and SmarTone test node. The user
reports that H3's upload ramp is most pronounced after reconnect, less pronounced
on subsequent tests, but still plateaus in the 300 Mbps range. All four tested
H3 congestion choices previously gave similar upload rates. Treat startup and
the sustained ceiling as separate unresolved observations.

The new upload timeline shows `QueueBackpressured` on `transport_outgoing`,
mostly `0 ms` and once `1 ms`. This is successful admission after a sampled
wait, not `SEND_QUEUE_FULL` or evidence of packet loss. Integer milliseconds
truncate sub-millisecond waits. Power-of-two sampling explains why visible
events become further apart without proving that queue pressure subsided.

Source inspection found an additional measurement defect. Locked Tokio 1.53.1
checks its cooperative budget before polling a semaphore. Previously, the
admission wrapper interpreted every Pending as exhausted queue capacity. An
empty-queue regression first failed with one recorded wait instead of zero
(525 library tests passed, one failed). The correction preserves the underlying
future and its cooperative yield, and only starts timing when the poll retains
budget to reach capacity acquisition. Tests cover exhaustion before each of
the channel, item and byte permits, and a real capacity wait following an
unrelated cooperative yield. Only the real wait contributes its duration;
existing cancellation, closure, ordering and permit cleanup tests still pass.

This correction changes diagnostics only. It does not remove cooperative
fairness, enlarge buffers, alter sending or receiving, change congestion
control, or establish a fix for the upload ceiling. No new fields or sensitive
data are exported; the existing RAII settlement and failure semantics remain.

Follow-up validation on the same pinned workstation toolchains:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,293 passed, 8 ignored, 0 failed |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `python tool/check_repository_policy.py` using the verified executable above | exit 0 |
| `git diff --check` | exit 0 |

Only transport Rust and these references change in this follow-up. Flutter,
Kotlin, protobuf and aggregate multi-language checks are not rerun for it;
historical results above remain attached to their original candidates. Device,
isolated lifecycle, controlled performance, APK creation and installation are
`not_run`. The screenshots remain user feedback, not a performance-lab pass.

### Send-only mihomo reference

The user reports higher mihomo MASQUE upload with HEAD and default settings.
The source review is pinned to mihomo's Meta source branch at
[`ab405bad5beeeac8b003bb01f60f134f6df54471`](https://github.com/MetaCubeX/mihomo/tree/ab405bad5beeeac8b003bb01f60f134f6df54471),
whose module lock selects connect-ip-go `67ccdb0cf771` and quic-go
`2548683b76f4`. The exact user binary is not independently identified. The
comparison concerns sending only; no receive implementation is adopted.

- The [MASQUE sender](https://github.com/MetaCubeX/mihomo/blob/ab405bad5beeeac8b003bb01f60f134f6df54471/adapter/outbound/masque.go)
  uses one long-lived goroutine and a reused read buffer, forwarding packets
  directly to WritePacket. Its IP stack also originates proxied TCP connections;
  this differs from forwarding Android TUN packets. The documented default
  [IP stack mode](https://github.com/MetaCubeX/Meta-Docs/blob/main/docs/config/proxies/masque.md)
  is auto, selecting gVisor when compiled in and MIPS otherwise. It is not an
  identical inner TCP stack comparison.
- The locked [DATAGRAM send queue](https://github.com/MetaCubeX/quic-go/blob/2548683b76f4/datagram_queue.go)
  holds at most 32 frames. A full queue blocks admission until capacity or close;
  enqueue wakes the QUIC sender. The reference offers no evidence that Usque
  needs a larger application queue or encoding pool. Its
  [CONNECT-IP encoder](https://github.com/MetaCubeX/connect-ip-go/blob/67ccdb0cf771/conn.go)
  and [QUIC admission](https://github.com/MetaCubeX/quic-go/blob/2548683b76f4/connection.go)
  still allocate and copy packet data, so its speed does not demonstrate an
  entirely zero-copy send path.
- With no outer congestion-controller override, mihomo's
  [selection function](https://github.com/MetaCubeX/mihomo/blob/ab405bad5beeeac8b003bb01f60f134f6df54471/transport/tuic/common/congestion.go)
  leaves the QUIC default in place. The locked
  [packet handler](https://github.com/MetaCubeX/quic-go/blob/2548683b76f4/internal/ackhandler/sent_packet_handler.go)
  constructs its CubicSender with `use Reno = true`. Default therefore does not
  imply the same outer Cubic algorithm used in this Usque test.
- quic-go separates packet construction from socket writes with a bounded
  [send worker](https://github.com/MetaCubeX/quic-go/blob/2548683b76f4/send_queue.go)
  and supports GSO where the socket/kernel/path allows it. Usque already has
  Linux/Android sendmmsg batching; GSO is a different optimization, not proof
  that the user's mihomo run used it. Keep it as a separately measured follow-up
  if syscall/batch evidence points there, outside the initial no-GSO plan.

The first candidate for further investigation is the cost of handing each
uplink packet through Android, mux and transport admission. Check application
batch sizes, queue wait/depth deltas, QUIC stop observations and UDP datagrams
per syscall from the same connection instance before selecting a change. A
bounded ready-send/drain path could amortize repeated select/admission work,
but must preserve reverse progress, cancellation and packet order. Entering a
new select round does not by itself prove a thread switch or an extra wakeup.
No send scheduling change is made solely on this source comparison. The current
snapshot's congestion window is not a historical per-second series, and bytes
in flight remains unavailable; do not infer either from the timeline screenshot.

## Workstation investigation after b5eb520 (2026-09-24)

The follow-up baseline is
`b5eb52047eade9ff7b62f2b7e873f0af0e42cd58`. Tests use a temporary,
IPv4-loopback SOCKS listener, the existing account in a temporary configuration,
and isolated Chrome sessions on the user's Speedtest Custom page with SmarTone
Hong Kong selected. MTU is 1280; chain and direct splitting are disabled. No
system proxy, TUN, WFP, route or DNS setting is changed. Each run stops its
listener and browser and verifies that the original configuration is unchanged.
Probe sources, binary hashes, per-second numeric observations and browser
results stay in the ignored local evidence directory; no credentials or packet
contents are recorded or committed.

Earlier third-party HTTP CLI results were not a valid absolute-throughput
baseline. The official Ookla CLI and the same browser page both demonstrated
substantially faster direct upload. The follow-up uses the browser page for
the comparisons below. Different WARP® exits and an uncontrolled workstation
remain confounders: these results are not Android TUN or performance-lab
certification.

### Reproduced defects and changes

- The H2 framer copied a whole IP payload when the peer put its capsule header
  in a separate DATA frame. A pointer-retention regression failed on the old
  implementation. The candidate retains a contiguous DATAGRAM payload in its
  DATA storage and reuses only the small header assembly buffer. Fragmented
  payloads and control capsules keep the existing bounded parser; IP validation,
  control ordering and per-DATA capacity return are unchanged. Tests include
  non-minimal varint widths, every header split, randomized DATAGRAM chunking,
  cancellation/resume and exact flow-control return.
- quiche notified BBR of application-limited sending while a DATAGRAM was still
  queued but could not fit the remaining window or output buffer. Four memory
  tests reproduced the notification with BBRv2/BBRv3. Requiring an empty DATAGRAM
  queue fixes that classification; this change alone did not remove the
  workstation's low BBRv2 upload plateau.
- BBR's byte-exact window-limited check did not account for an indivisible
  DATAGRAM leaving a sub-packet tail. The old BBRv2 PROBE_UP regression could
  not increase `inflight_hi` even with just one unused byte; BBRv3 also failed
  to record that round as window-limited. Both now use the current path MSS for
  this classification, including after PMTU changes. Exactly one MSS of free
  space remains non-limiting. Actual packet admission, pacing, quantum, buffer
  capacities and algorithm gains are unchanged.
- Both quiche recovery backends left per-path lost bytes at zero. Loss tests
  failed for all four algorithms while the connection counter was nonzero.
  The counters now accumulate once per declared loss; repeat detection does
  not double count, and PMTU probe losses remain excluded. Older byte-loss
  observations are unavailable for comparisons, not evidence of no loss.
- Temporary actor timing identified portable UDP sends as the largest measured
  section during Cubic upload. These were wall-clock section timings, not a CPU
  stack profile. The portable send callback nested Tokio `try_send_to` inside
  `try_io`, contrary to that API's raw-I/O contract. An IPv4/IPv6 test first
  failed with a cached `WouldBlock` although the kernel socket was writable.
  Borrowing the same protected socket through `SockRef` leaves readiness to
  the outer batch operation. Datagram boundaries, send order, partial prefixes,
  cancellation, fallback and EMSGSIZE handling are retained. No GSO is added.

### Follow-up validation

The normal source includes no actor timing prints or temporary probe entrypoint.
The changes do not add a privileged operation, weaken pinning or authorization,
alter protocol field numbers, or upload diagnostics. The same socket ownership
and bounded cleanup paths remain in use. Complete safe checks apply to the
Rust changes; Flutter, Kotlin, protobuf and aggregate multi-language checks are
not applicable to this follow-up. Their historical results above retain their
original scope. Android device tests, controlled performance sampling and all
isolated lifecycle/leak tests are `not_run`.

The command results and completed browser comparisons are recorded below.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,297 passed, 8 ignored |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false` | exit 0; 1,076 passed |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --features qlog --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false recovery::gcongestion::bbr3::` | exit 0; 21 passed |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --features qlog --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false queued_datagram_is_not_application_limited` | exit 0; 4 passed |
| `python tool/check_repository_policy.py` using the verified executable above | exit 0 |
| `git diff --check` | exit 0 |

The standalone checks ran after the supported Windows helper initialized the
native toolchain. The `profile.dev` overrides are the pinned dependency's
documented Windows BoringSSL CRT requirements, not a relaxation of TLS checks.

### Browser comparison and retention

| Protocol / direction | Runs per version | Baseline median Mbps | Candidate median Mbps | Baseline / candidate MAD divided by median |
| --- | ---: | ---: | ---: | ---: |
| H2 download | 7 | 298.2 | 325.4 | 21.9% / 15.7% |
| H2 upload | 7 | 571.7 | 570.2 | 9.0% / 12.0% |
| H3 Cubic download | 3 | 583.0 | 559.8 | 0.4% / 0.1% |
| H3 Cubic upload | 3 | 222.7 | 228.1 | 1.2% / 0.2% |
| H3 BBRv2 download | 7 | 646.9 | 663.9 | 2.0% / 1.0% |
| H3 BBRv2 upload | 7 | 37.3 | 271.7 | 16.9% / 3.5% |

Direct browser calibration moved from 1497.9/2165.5 Mbps before the investigation
to 1238.9/1927.7 Mbps afterward (download/upload). Measurement stopped after
detecting this drift. This and the unstable H2 and BBR baseline samples prevent
a controlled throughput acceptance claim or a precise speedup multiplier.
Each BBRv2 candidate upload nevertheless exceeded every baseline upload in the
seven adjacent comparisons: 239.5–294.0 versus 18.9–47.4 Mbps. Together with the
memory regressions and restored window growth, this supports repairing the
low-window defect; it does not establish the Android improvement or lab fairness.

The H2 candidate reduced assembly copies from essentially all DATA bytes to
less than 0.4%, while retaining payload ownership and flow-control correctness.
Keep this copy reduction as a candidate with **unconfirmed throughput benefit**;
the noisy measurements do not show a stable regression. Cubic's small observed
change also remains unconfirmed, and its upload plateau is **not resolved**.
Retain the independent UDP readiness and QUIC correctness fixes. No default
algorithm, queue capacity, MTU, H2 window or encoding-pool capacity was changed.

Recorded queue drops, send timeouts and mux incoming-copy bytes remained zero
in these sessions. This does not mean the network was lossless: QUIC packet and
byte losses were observed. Portable Windows UDP still uses one syscall per
datagram. Exact CPU per bit, latency p95, true RSS peak, bytes in flight and
thermal state were not obtained; process CPU time and sampled RSS cannot stand
in for those acceptance metrics. No performance-lab report or passing budget
status is synthesized from this workstation evidence.

All 44 proxy test sessions in this follow-up reported successful shutdown,
closed listeners and unchanged original configuration hashes; no probe process
remained. The two direct browser sessions were also closed. Existing user
browser sessions were not modified.

## Device regression and baseline restoration (2026-09-24)

The user reported lower throughput in both directions with Cubic after
`1122daa36735509badd6113d464da3ec23e3ad88`,
`add8b6811215d5bff389bf01b873cbb53c56384b`, and
`197b1f215e9c06a939055a2f0a6c05f766630305`:

| Device feedback | Download Mbps | Upload Mbps |
| --- | ---: | ---: |
| H2 | 202.3 | 352.7 |
| H3 / Cubic | 727.8 | 248.9 |

The user measured approximately 1600 Mbps in both directions without the
proxy, reinstalled the previous package, and observed the previous performance
again. The user also reported that H3 upload no longer showed the earlier
gradual ramp or obvious stalls. Smoothness and throughput are separate
observations; the former does not offset the reported regression. These are
device feedback, not an independently executed Android or performance-lab gate.

Restore the complete transport implementation from
`b5eb52047eade9ff7b62f2b7e873f0af0e42cd58` as a recovery candidate. This removes
the three-commit experiment as a group rather than claiming a particular line
has been proved responsible. Keep the earlier A-D work and cooperative-yield
diagnostic correction, including mux reverse progress and cancellation,
bounded H2 framing, whole-capsule zero-copy, and Android ready-write batching.
The unrelated GUI changes in
`d13616fafadc4fb850a7fe6132068290ca559a46` are preserved.

This deliberately restores the older split-capsule assembly, DATAGRAM/BBR
classification and portable UDP send behavior, including their known
limitations. The per-path lost-byte accumulation change is also withdrawn:
zero byte-loss values are not evidence of a lossless connection. Earlier BBRv2
workstation gains and the reported smoother H3 upload cannot be promised for
this recovery candidate. Reintroducing any part requires a separate candidate
and relevant device comparison; the previous workstation results do not
establish Android/Cubic acceptance. Later note: `9957329` reintroduced the
portable UDP sender change as a separate candidate with a Windows workstation
comparison only. Its device comparison is `not_run`; see
[the portable UDP follow-up](#follow-up--portable-udp-send-readiness-contract-2026-09-24).

Source inspection did not identify one changed hot path common to H2 and
H3/Cubic. The BBR model predicates are not used by Cubic, legacy Cubic's
`on_app_limited` callback is empty, and Android normally uses sendmmsg rather
than the portable send fallback. The H2 slice path can retain a DATA backing
allocation longer, but its effect on the reported device is unmeasured. These
facts bound the investigation; they do not invalidate the package rollback
comparison or establish a root cause. A baseline restoration is a recovery
step, not a claim that the source of the Android regression is resolved.

### Repeated workstation comparison

Run the same browser page and SmarTone node through fresh loopback SOCKS
sessions with MTU 1280, chain disabled and Cubic selected. Each protocol has
three adjacent old/new pairs; order is old/new, new/old, old/new. Reuse the
previously recorded `b5eb520` and post-three-commit probe binaries, verifying
their SHA-256 hashes before each run. The former's production Rust sources
match this restoration; these tests do not execute a rebuilt Android package.

| Protocol / direction | Runs per version | b5eb520 median Mbps | Three-commit median Mbps |
| --- | ---: | ---: | ---: |
| H2 download | 3 | 335.1 | 340.3 |
| H2 upload | 3 | 798.2 | 767.4 |
| H3 / Cubic download | 3 | 535.2 | 522.8 |
| H3 / Cubic upload | 3 | 208.6 | 204.6 |

H2 download ranges overlap (236.4–408.6 and 219.6–356.6 Mbps). The last H3
pair's uploads fall to 150.8/146.9 Mbps; the new version's ping/jitter also
reach 213/268 ms. Keep these observations rather than removing unfavorable
samples. Only two of the six pairs report the same WARP exit. Direct download
moves from 1153.7 to 1074.8 Mbps and upload from 1747.2 to 1764.5 Mbps. Stop
performance comparisons after this screening: these data neither reproduce
the device's four-direction regression reliably nor establish a passing
throughput/latency/resource budget. No seven-pair speedup claim is made.

All twelve proxy sessions report zero recorded queue drops and send timeouts,
normal shutdown and unchanged original configurations. QUIC packet loss is
nonzero; the old byte-loss counter is excluded from comparison. Queue waiting
alone is not a packet-drop count. Raw diagnostics, browser snapshots and
binary hashes remain in ignored local evidence. The two direct browser
sessions are also closed. No workstation TUN/VPN or system-network mutation
is performed.

### Restoration checks

The complete commit containing this record identifies the recovery candidate.
The following safe checks run on its production source, not on an installed
package:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,293 passed, 8 ignored |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -Package usque-core -CargoAction clippy` | first initialization exit 1; fresh-shell retry exit 0 |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false` | exit 0; 1,068 passed |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --features qlog --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false recovery::gcongestion::bbr3::` | exit 0; 20 passed |
| `python tool/check_repository_policy.py` using the verified executable above | exit 0 |
| `git diff --check` | exit 0 |
| `git diff --exit-code b5eb52047eade9ff7b62f2b7e873f0af0e42cd58 -- crates third_party/quiche-0.29.3/src Cargo.toml Cargo.lock rust-toolchain.toml tool/build_android_rust.ps1` | exit 0; no source difference |

Repeated `vcvars64.bat` initialization in one validation process reached the
Windows command-line length limit. Run the scoped helper in a fresh shell
before the standalone tests; it succeeds without changing the helper or
relaxing any check. Preserve the initial failure in the local command log.

The tests added with these three changes are reverted together with their
implementations. Earlier correctness, malformed-input, property,
queue/cancellation and PMTU tests remain in the full suites. No parser bound,
authorization, TLS verification, cleanup or fail-closed policy is relaxed.
This rollback changes Rust and technical records only; Flutter/Kotlin/protobuf
and aggregate multi-language checks are not applicable. Android device runs,
isolated lifecycle/leak testing and performance-lab validation remain
`not_run`. No package is installed, signed, published or uploaded.

## Post-restoration investigation and PTO correction — 2026-09-24

Starting revision: `b33d59fa8d865116ddd9c2beb7162e78f9364dd3`.
The complete commit containing this record identifies the retained source.
The earlier Android package rollback remains evidence of a device regression;
these Windows experiments do not establish Android recovery. A smoother H3
upload curve and a higher upload rate are separate outcomes.

### Retained correctness change

The vendored QUIC path counter named `total_pto_count` previously incremented
on every recovery timeout callback, including ordinary time-threshold loss
detection. Both recovery implementations now identify actual PTO expiration;
only that branch increments the cumulative PTO counter. ACK progress does not
reset it. A separate cumulative `loss_detection_timeout_count` preserves the
callback count, excluding ACK-driven loss detection. Rust path statistics gain
that field; C FFI layout, protobuf and application settings are unchanged.

CONNECT-IP PMTU revalidation now uses actual PTOs. A trigger probe recorded
1,942 declared lost packets among 83,907 sent and four increments of the old
counter in about three seconds. The 25% loss condition was false; the inflated
PTO alternative admitted revalidation. The writable QUIC DATAGRAM payload then
fell from 1,428 to 1,156 bytes before HTTP/3/context headers. These counters are
not physical packet-loss rates, and the four increments do not prove four PTOs.
This accounting defect is supported independently of WAN throughput results.

L4 reliable-stream PMTU detection retains its previous callback-based trigger
set through the separate counter. Changing that policy incidentally would have
made low-loss timeout cases behave differently. Three additional policy tests
cover L4 compatibility, DATAGRAM use of true PTOs, and counter reset; the
compatibility red run had 17 passes and one expected failure before the fix.
Twenty vendor cases cover Cubic, Reno, BBRv2 and BBRv3 across loss-only timers,
actual PTO/ACK reset, mixed timers, PMTU probe loss and ACK-driven loss.

A separate eight-second, socket-free STREAM probe dropped packets above 1,300
bytes while allowing a small stream to progress. Both PTO-only and legacy-count
variants delivered zero bulk bytes and performed zero revalidations: small
ACKs detected loss before timeout callbacks. This exposes an existing L4
policy blind spot, not a newly introduced regression or a blackhole-recovery
pass. The final change preserves that policy; broader L4 detection is deferred.

No congestion-control formula, MTU, receive window, queue/pool capacity,
quantum, GSO setting or platform network setting changes in the retained fix.

### Measurement controls and corrected route scope

Workstation comparisons use the supplied Speedtest Custom page and SmarTone
Hong Kong node, fresh loopback SOCKS sessions, Cubic, MTU 1280 and chain disabled.
Later cohorts fix outer IPv4, two runtime workers and child-only CPU affinity.
Builds and network workloads run serially; each completed session checks probe
cleanup and preservation of the original application configuration.

A later live idle H2 audit found the endpoint route selecting a pre-existing
virtual Meta Tunnel interface with MTU 4064. The earlier H2 TCP_INFO diagnostic
cohort reported MSS 4024 and minimum RTT as low as 19 microseconds. Application
`chain=false` therefore did not establish an unmediated outer connection.
Historical runs were not individually route-audited: do not assign that route
to every old H3 session, or use their ratios as pure-MASQUE acceptance. Earlier
“direct” browser results mean no temporary Usque SOCKS, not verified physical
egress. The old numeric observations and failed runs remain preserved.

A separate temporary probe binds only its own MASQUE socket and source to the
physical 2.5GbE interface. Option readback and source membership are verified
per session. An independent idle H2 source lookup agrees; its post-connect
TCP_INFO reports MSS 1400 and RTT 3093 microseconds. These checks establish the
socket configuration, not proof against all interception or per-packet egress.
They do not change global routing or the user's existing tunnel.

Windows SOCKS includes a userspace TCP stack absent from ordinary Android TUN.
Browser goodput and transport IP-byte counters use different byte domains.
The baseline path lost-byte counter is unreliable; zero is not evidence of no
loss. Sampled RSS is not peak RSS, browser ping is not p95 latency, and absent
CPU-per-accepted-byte measurements remain unknown.

### Performance candidates not retained

The WAN rows below precede the physical-socket cohort and retain that route
limitation. They justify not shipping an unproved change, not a universal
causal performance claim. Memory and loopback results have their own scopes.

| Experiment | Observation | Decision |
| --- | --- | --- |
| Two versus sixteen runtime workers | Reversed H3 upload comparisons showed no repeatable gain | Keep runtime defaults |
| Immediate mux admission polling | Memory TUN +0.4%, proxy +6.1%; both far above observed WAN rates | No demonstrated WAN bottleneck |
| Connected UDP send | 2.6 million verified loopback datagrams; about 1–2% packet-rate gain, mixed CPU | No socket/migration rewrite |
| H2 TLS ciphertext buffering | Fewer reads, inconsistent paired throughput | Restored |
| H2 lookahead/release aggregation | Three-pair down/up medians 283.1/530.0 to 265.3/521.1 Mbps | Restored; no repeatable benefit |
| H2 ready-read fairness | Paired download/upload median ratios 0.96235/0.85684; download CPU/GiB +16.9% | Rejected and restored |
| Cubic loss-restoration heuristic | Seven-pair download/upload median ratios 0.9972/0.9962 | Rejected and restored |
| Larger inner MTU | Both guarded 1280 runs aborted during PMTU revalidation; 1400 never ran | No MTU comparison or default change |
| H3 memory send service | Verified pair throughput about 4.8 Gbit/s, sender service about 7.3 Gbit/s | Excludes actor, socket, WAN and device paths |

The earlier seven-pair PTO-only cohort had paired down/up median ratios
0.9662/1.0659 and sampled post-stable revalidation in 6/7 controls versus 0/7
candidates. Its receive DATAGRAM local-drop totals were 931 versus 1373;
unfavorable samples remain included. It predates explicit L4 compatibility
and verified socket binding. It is historical attribution, not acceptance of
the final candidate or proof of Android improvement.

### Final compatibility candidate: separate physical-socket comparison

Seven alternating pairs (501–507) complete, excluding calibration 401 and
unbound pairs 101–107. Control restores the old unconditional PTO count while
retaining the same L4 callback field and temporary binding; candidate uses true
PTO. Neither instrumented executable is a stock APK. All 14 sessions verify
binding, the expected settings, one connection, normal exit, listener closure
and original-configuration SHA-256 preservation. All low results remain.

| Direction | Control median (MAD), Mbps | Candidate median (MAD), Mbps | Median paired ratio (MAD) |
| --- | ---: | ---: | ---: |
| Download | 914.5 (31.1) | 935.0 (47.7) | 1.03207 (0.06772) |
| Upload | 522.7 (16.0) | 509.4 (35.8) | 1.02028 (0.06029) |

Five download pairs and four upload pairs improve. Group medians and paired
ratios differ; these results do not establish a repeatable throughput gain.
Neither group shows a sampled post-stability PMTU revalidation. Upload/download
CPU paired medians are 1.00604/0.93370; normalized CPU/GiB remains unknown.
Sampled RSS is not peak RSS, so no complete resource/latency budget passes.

The exported combined DATAGRAM-drop delta totals 3,707 versus 5,638. Available
send-queue drop deltas are zero throughout the covered fresh sample windows,
allowing these totals to be attributed to the receive-overflow counter there.
The overflow occurs in quiche's 64-entry receive queue; a full actor-to-mux
channel preserves its application batch but can indirectly prevent draining.
Telemetry-inferred upload intervals account for subtotals 2,886 versus 4,593;
exact browser-phase totals are unknown because phase timestamps were not saved.
This does not identify the dropped payloads as TCP ACKs or prove a speed limit.

Control SHA-256: `8fcececa0b6249a51fc414cd3de5eafbd2d98aa678d068168c473f7f5debb921`.
Candidate SHA-256: `62894f4d1914fae92bff45a580058d53308ad80cd903e04036ff0ee853b66b30`.
An independent H2 diagnostic run (601) observes actual stream credit immediately
after existing capacity releases, without changing the window or release count.
All 37 samples over 51.227 seconds have available credit 4,186,609–4,194,304
bytes and available-plus-used 4,194,304 bytes. There is one observer, verified
physical-socket binding, MSS 1400, post-connect RTT 2884 microseconds, normal
cleanup and unchanged configuration. Browser down/up is 177.1/635.1 Mbps.
Thus the observed local stream credit exceeds the default 65,535-byte window;
it does not measure peer receipt of WINDOW_UPDATE or connection-level credit.
Separate getter reads are not atomic. Low-frequency observation can perturb
timing, so this is a diagnostic run, not an uninstrumented performance result.

### Validation of the retained PTO and L4 compatibility source

Native tests use the supported Windows helper environment. The standalone
vendor commands restore default Rust flags; all Cargo operations are locked.
Counts below belong to the final compatibility source, not the older PTO-only
run (1,293 workspace passes and 1,084 vendor passes). Ignored tests are not run.

| Exact command from repository root | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 after correcting one test-format discrepancy |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,296 passed, 8 ignored across 22 suites |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false` | exit 0; 1,088 passed, including 20 new accounting cases |
| `cargo test --manifest-path third_party/quiche-0.29.3/Cargo.toml --locked --lib --features qlog --config profile.dev.package.boring-sys.opt-level=1 --config profile.dev.package.boring-sys.debug=false recovery::gcongestion::bbr3::` | exit 0; 20 passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 on final compatibility source |
| `& '<python>' tool/check_repository_policy.py` | exit 0; verified Python 3.12.14 |
| `git diff --check` | exit 0 |

Temporary probes and the engine example are removed; guarded restores verify
the original source bytes before the production release build. Rust and technical records are
the only retained changes; Flutter, Kotlin, protobuf and aggregate multi-language
checks are not applicable. No parser, TLS, authorization or cleanup rule is
relaxed. No packet contents, addresses or credentials enter the retained change;
raw diagnostics and test binaries stay in ignored local evidence.

No package installation, VPN/TUN creation, system proxy, DNS, route or WFP
mutation was performed. Android device, isolated lifecycle/leak and controlled
performance-lab validation remain `not_run`. No optimal configuration, blanket
performance-budget pass or proven phone throughput improvement is claimed.

## Follow-up — bounded H3 receive-burst fairness, 2026-09-24

This change starts independently from
`52ebb9de5bacb283ff5758ca7adb5d567a31e154` (the retained PTO/L4 compatibility
fix). Retain the GREEN scheduling change after the numerical throughput
retention screen and receive-overflow evidence below; a general throughput or
CPU-efficiency gain remains unproven. Final retained-workspace checks completed;
their results are recorded below.

After a ready CONNECT-IP drain leaves DATAGRAMs queued because the incoming
application channel is full, the actor offers at most one `yield_now()` per
bounded UDP batch and retries the same retained application batch before
decoding the next wire packet. Queue capacities, MTU, Cubic, pacing and quantum
stay unchanged. There is no channel-capacity await, new task or extra packet
storage. L4/unaccepted streams take the fast path. One cooperative opportunity
does not guarantee scheduler order or wall-clock latency; persistent pressure
and overflow within one wire packet can still drop data.

The RED debug fixture used 128 actual encrypted QUIC DATAGRAMs and failed for
the intended reason: 64 drops versus expected zero (0 passed / 1 failed).
GREEN scoped validation recorded 535 unit and 4 integration passes plus scoped
Clippy success, including all five fairness fixtures:

- transient-full consumer progress with exact-once ordered delivery;
- persistent pressure yields once and returns to the actor;
- available-capacity and unaccepted-stream fast paths do not yield;
- receiver closure during the yield is detected before more wire input;
- cancelling only the helper future retains the application batch/QUIC queue.

Manual polling establishes those ownership/order properties, not a particular
Tokio schedule. Scoped GREEN results do not replace the final workspace gates.

Seven alternating physical-interface pairs (`701..707`) used H3/IPv4, Cubic,
MTU 1280, two workers, process affinity `[0,2]`, and chain disabled. All 14
endpoints verified interface-6 option/source membership, one quality connection,
proxy use, exit 0, unchanged original configuration, closed listener and cleanup.
No browser windows overlapped. Every pair had different observed WARP exits;
those differences and all low results were retained rather than filtered.

| Pair | Control down/up Mbps | GREEN down/up Mbps | Control/GREEN Rx endpoint delta |
| --- | --- | --- | --- |
| 701 | 795.3 / 515.0 | 918.1 / 493.8 | 0 / 0 |
| 702 | 1086.6 / 550.4 | 998.7 / 566.1 | 303 / 0 |
| 703 | 845.4 / 330.9 | 945.7 / 559.4 | 56 / 0 |
| 704 | 711.7 / 363.4 | 1028.0 / 491.7 | 79 / 0 |
| 705 | 957.1 / 438.6 | 1017.3 / 505.0 | 582 / 0 |
| 706 | 1001.6 / 551.2 | 928.5 / 532.3 | 538 / 0 |
| 707 | 1090.5 / 552.2 | 919.2 / 569.1 | 0 / 0 |

Download median/MAD: control 957.1/129.5, GREEN 945.7/27.6 Mbps; upload:
515.0/37.2 versus 532.3/33.8 Mbps. Ratios of medians are 0.988089/1.033592,
meeting the 95% median-retention threshold. Paired-ratio median/MAD is
1.062898/0.135882 download and 1.030605/0.071770 upload. Download pairs
702/706/707 are individually below 95%. GREEN 707 jitter is 10 ms (control
2 ms), retained despite both variants' 1 ms aggregate jitter median.

Fresh combined DATAGRAM-drop endpoint differences were 1,558/0; available
kind-4 send differences were zero, yielding inferred receive overflow 1,558/0.
There were no observed counter resets/time reversals. Conservative DOM
interiors account for control download 0/upload 265; 1,293 increments remain
phase-unknown. Snapshot calls do not reveal exact phase boundaries. Startup,
clock-agreement and sampling gaps keep complete contiguous-window and full
phase totals unknown. Neither zero candidate endpoints nor upload-stage
observations prove comprehensive losslessness or identify discarded TCP ACKs.

Whole-browser CPU median/MAD is 0.813904/0.064552 versus 0.848727/0.067673
cores; paired ratio median/MAD is 0.971456/0.137390. Inferred download/upload
CPU paired medians are 1.002027/1.062374. H3 CPU/GiB remains unknown because
the required attributed IP-byte denominator is unavailable.

The source audit found no fixed Cubic 64 KiB/ms rate cap: send quantum is a
per-drain byte budget, and Cubic pacing does not turn it into that claimed
time-based limit. Observed source application batches were commonly about
20–60 packets in the examined bulk intervals, not generally single packets.
This does not characterize every downstream wire batch or prove a sender cap.

Separate H2 observation `601` saw actual stream available credit
4,186,609–4,194,304 bytes in all 37 samples, with sums of 4 MiB; this is local
stream accounting, not peer send credit or the connection window. Separate
physical TCP observation `801` retained 190.7/492.2 Mbps. Sustained download
sampled a 524,280-byte receive buffer and 522,935–524,280-byte receive window,
contradicting a persistent 64 KiB/zero-window explanation for those samples.
Its approximately 0.791 all-thread CPU cores and 33.873 CPU-seconds/GiB of outer
TCP input do not establish two-worker saturation or exclude a hot thread/short
stall. About two H2 DATA frames per IP packet and 1.819 packets per receive
batch identify receiver work, without measuring TLS/kernel copy cost. The
remaining H2 bottleneck is unresolved; no new window/buffer tuning is retained.

Control executable SHA-256:
`62894f4d1914fae92bff45a580058d53308ad80cd903e04036ff0ee853b66b30`.
GREEN physical-probe executable SHA-256:
`f6f776ab16a06609c7ec8c710849824d1d286407a3fc85e6f18c9e638c6013e5`.
Raw artifacts, the frozen three-pair report and separate seven-pair report stay
local/ignored. Temporary socket/window diagnostics are excluded from GREEN.
This Windows SOCKS screen is not device/lab acceptance or independent packet-egress proof.

| Final retained-source check | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,301 passed, 8 ignored |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `python tool/check_repository_policy.py` using the verified Python executable above | exit 0 |
| `git diff --check` | exit 0 |

## Follow-up — physical H2 ciphertext buffering rejected, 2026-09-24

Keep H2 unchanged. A seven-pair comparison without per-read instrumentation
did not retain upload throughput or establish a CPU benefit. The separate
instrumented screen showed why reducing read calls alone was insufficient
evidence for a production change. These experiments start from
`4f403855242fa3592d94f82872255b2027f24cc4`; their temporary probe changes and
binaries remain local and ignored.

Physical observation `901` recorded 246.6/611.2 Mbps, not an A/B improvement.
In its strict sustained-download read-shape subset, 50.58% of positive raw
AsyncRead completions were at most 64 bytes; their mean size was 332.43 bytes.
Requested buffer space was unobserved in that probe. Sampled TCP/TLS/H2 CPU
scopes overlap and cannot be added, subtracted as exclusive costs, extrapolated
to total CPU, or converted from cycles to elapsed seconds. These observations
do not establish thread saturation. Fresh readable-input queries were mostly
zero, which does not exclude transient queues or bytes already in TLS/H2.

Both subsequent cohorts compared a zero-capacity and 32 KiB ciphertext
BufReader using one executable per cohort. Actual constructor capacity was
checked in both ready and accepted-socket-owner records. H2, IPv4, Cubic,
MTU 1280, two workers, affinity `[0,2]`, interface-6 socket binding and chain
disabled remained fixed. No system networking settings changed. The source
selects one configured literal IPv4 endpoint; actual remote endpoint equality
was not independently observed. Provider exits differed in all three
instrumented pairs and six lean pairs; lean pair 1107 had matching exits.

The instrumented three-pair screen (`1001..1003`) added raw AsyncRead counters
without per-poll clocks. Download medians were 139.6 versus 338.3 Mbps; upload
422.0 versus 725.3 Mbps. Median paired ratios were 1.424292/1.557121.
Raw polls per returned ciphertext GiB fell in all three pairs, with a median
paired ratio of 0.134488. Requested/completed size pairs showed that almost all
small control completions followed small requests. This measures AsyncRead
polls, not OS syscalls or packets. Several atomic operations on each successful
poll made observer cost larger for the high-call-count control. The 53 ms
control jitter, low results and one upload regression were retained. This
screen was not sufficient to accept buffering.

The independent lean cohort (`1101..1107`) removed all per-read counters,
branches and timing from the wrapper. Its `raw_read` field is absent, not zero.
The same bounded, per-second native TCP observations remained on both sides.
Native query timestamps define the CPU/byte comparisons. Sustained direction
is inferred from adjacent byte-dominant intervals, separately from conservative
browser-phase attribution; neither reconstructs exact test transitions.
Instrumented and lean samples are not pooled.

| Lean pair | Control down/up Mbps | Buffered down/up Mbps |
| --- | --- | --- |
| 1101 | 214.8 / 623.6 | 149.8 / 441.1 |
| 1102 | 304.3 / 652.5 | 335.5 / 370.1 |
| 1103 | 139.5 / 393.4 | 212.0 / 526.2 |
| 1104 | 203.6 / 622.9 | 194.3 / 625.4 |
| 1105 | 199.5 / 437.8 | 219.3 / 570.4 |
| 1106 | 265.9 / 671.0 | 139.0 / 391.8 |
| 1107 | 147.0 / 369.1 | 150.2 / 431.7 |

Lean download median/MAD was 203.6/56.6 versus 194.3/44.1 Mbps, a ratio of
medians of 0.954322. Upload was 622.9/48.1 versus 441.1/71.0 Mbps, ratio
0.708139, below the 95% retention threshold. Download MAD/median was
27.80%/22.70%; upload was 7.72%/16.10%. Both download groups and buffered
upload exceed the 10% stability limit; no stable causal slowdown or optimal
buffer size is claimed.

At nominal timestamp alignment, whole-process CPU-seconds per directional
outer-TCP GiB worsened in six of seven download pairs and all seven upload
pairs. One upload pair crosses unity under the +/-0.25-second sensitivity
shift. Median paired cost ratios were 1.37733 and 1.12998 respectively. This
is a layer-specific proxy, not exclusive TLS cost or inner-packet CPU/bit.
Upload sampled RSS maxima had
medians 58.871/60.219 MiB; sampled maxima are not true peaks. Speedtest ping is
not latency p95. No complete performance-budget or protected-lab pass is claimed.

All six instrumented and fourteen lean sessions passed recorded capacity,
owner, binding and cleanup checks, with exit 0, original configuration
unchanged, listener closed and observer closed. No browser tests overlapped.
Two reconstructed memory-only pinned-TLS tests passed: for 64 queued TLS
records, raw successful reads fell from 128 to 2 while delivering the same
plaintext; wrong pins, ALPN, read cancellation before plaintext delivery,
fragmented recovery, bidirectional writes and clean EOF were also checked.
Those tests establish component behavior, not WAN throughput.

Scoped Windows helper Clippy completed with exit 0 for both compositions.
After helper initialization and `RUSTFLAGS=-C target-cpu=x86-64-v2`,
`cargo test --locked -p usque-transport --all-targets` passed 541 unit plus
4 integration tests for the instrumented composition, and 540 plus 4 for lean.
The corresponding locked release engine-example builds both exited 0. Exact
guarded restores removed all temporary sources before their WAN tests.

Instrumented executable SHA-256:
`a56f4213ab0a406ace4e236f565b2425874b1dc225756a145c7f4934f9caae8c`.
Lean executable SHA-256:
`1d6d8362a82c404b6f8ec5fe36b88783be6c8a0ec71e6675490542a55dc42e17`.
The candidate buffer/helper and test adaptation were not applied to the
retained H2 implementation. Android-device throughput, isolated lifecycle/leak
validation and controlled performance-lab validation remain `not_run`.

## Follow-up — portable UDP send readiness contract, 2026-09-24

Retain the independently tested send-side contract correction after the
numerical throughput-retention screen below. This is not a claim of stable
throughput or CPU-efficiency improvement. It starts from
`4f403855242fa3592d94f82872255b2027f24cc4`, without the rejected H2 buffer.
The earlier grouped revert did not establish which of its three changes caused
the phone regression; this experiment does not reuse that group's acceptance.

`UdpBatchIo::send_batch` retains its outer Tokio writability wait and `try_io`.
The portable helper now borrows the same socket through `SockRef` and performs
raw sends inside that callback, instead of consulting Tokio readiness again
for every datagram. This follows the locked Tokio callback contract. Socket
ownership, options, destination/path checks, 64-packet bound, quantum, PMTU,
queue capacity and cancellation remain unchanged. Portable receive is unchanged.
H2 does not use this sender; Android normally uses `sendmmsg`, so this change
does not explain or establish a fix for the phone's dual-protocol slowdown.

The new RED fixture enters an actual outer `try_io`, then deliberately
invalidates its cached writable flag inside the admitted callback. The original
sender fails immediately with `WouldBlock` (exit 101, 0 passed / 1 failed).
GREEN sends the expected ordered datagrams on IPv4 and IPv6. This is explicitly
a synthetic cache-transition test, not a naturally reproduced actor deadlock.
A second real-loopback test covers empty batches, a successful prefix followed
by actual OS EMSGSIZE, error on retry, pre-cancelled sending and valid-tail
recovery, including send accounting and no false fallback. Scoped Clippy and
537 unit plus 4 integration tests passed on GREEN.

When raw WouldBlock follows a successful prefix, only that prefix is removed;
the retained tail is eligible again in the next actor iteration. A subsequent
WouldBlock with zero progress reaches outer Mio/Tokio handling and rearms the
wait. The first hidden error may therefore add a retry counter compared with
the old inner Tokio handling. Higher observed WouldBlock counts do not prove
greater network congestion. The legacy send-call metric can count cached
readiness rejection before OS I/O; neither version is syscall tracing.
Natural kernel send-WouldBlock followed by cancellation was not reproduced
deterministically by the new tests; the synthetic/pre-cancelled cases must not
be presented as that coverage.

Seven alternating physical H3 pairs (`1201..1207`) used Cubic, IPv4, MTU1280,
two workers, affinity `[0,2]`, interface6 binding and chain disabled. The
physical binding and probe entry were byte-identical to the retained fairness
control; the only release-path candidate difference was the portable sender.
All 14 sessions passed ready, ownership, socket-binding, proxy, exit0,
configuration-preservation and listener/cleanup checks. Browser tests did not
overlap. Four pairs had different observed provider exits; none were filtered.

| Pair | Control down/up Mbps | Candidate down/up Mbps |
| --- | --- | --- |
| 1201 | 769.9 / 490.2 | 871.5 / 532.1 |
| 1202 | 868.1 / 553.4 | 798.5 / 485.7 |
| 1203 | 981.9 / 575.2 | 983.1 / 551.1 |
| 1204 | 725.3 / 390.6 | 891.2 / 384.2 |
| 1205 | 930.2 / 436.1 | 919.0 / 564.7 |
| 1206 | 974.5 / 562.9 | 1030.1 / 577.4 |
| 1207 | 805.2 / 429.1 | 966.8 / 562.6 |

Download median/MAD was 868.1/98.2 versus 919.0/47.8 Mbps; upload was
490.2/63.2 versus 551.1/19.0 Mbps. Ratios of medians, 1.05863 and 1.12424,
meet the numerical 95% retention line. Median paired ratios were 1.05705 and
1.02576, with MAD 0.07491 and 0.06766. Control MAD/median was 11.31% download
and 12.89% upload, exceeding the 10% stability limit; candidate values were
5.20%/3.45%. Stable causal speedup remains unproven. Candidate1201 ping14/
jitter8 ms and control1206 jitter5 ms remain included; these are not latency p95.

Whole-browser process CPU medians were 1.0084/1.08299 cores, with paired ratio
1.06645. CPU/bit is unknown; higher CPU usage is not a demonstrated efficiency
gain. Whole-browser sampled RSS maxima had medians 58.2422/51.7656 MiB, but the
median paired maximum ratio was 1.00883; sampled maxima are not true peaks.
Fresh receive-overflow endpoint differences summed to 3388/1640, with available
kind4 send-drop differences zero. Of those increments, 2721/1365 were outside
conservative DOM interiors. These are not complete loss/phase totals, and no
ACK contents or exact browser-transition times were observed. No complete
performance-budget or protected-lab pass is claimed.

Control executable SHA-256:
`f6f776ab16a06609c7ec8c710849824d1d286407a3fc85e6f18c9e638c6013e5`.
Candidate executable SHA-256:
`a627ade5630faab93f64e4e0c92597ea8ba46e8b823690c7565700d0c3c38059`.
The locked probe build exited 0, and all eight temporary source targets were
restored before WAN tests. Only the three-file sender/test change is retained;
raw evidence, experimental probes and generated artifacts remain ignored.

| Final retained-source check | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 1,303 passed, 8 ignored, 0 failed |
| `& .\tool\build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | exit 0; compile only |
| `python tool/check_repository_policy.py` using verified Python 3.12.14 | exit 0 |
| `git diff --check` | exit 0 |

Rust and technical records are the only retained changes. Flutter, Kotlin,
protobuf and aggregate multi-language checks are not applicable. Android
device, VPN/TUN, isolated lifecycle/leak and controlled performance-lab tests
remain `not_run`; no installation or system-network mutation was performed.
This change reintroduces the sender change withdrawn with `197b1f2`. The
device comparison that the baseline-restoration record requires for a
reintroduction is `not_run`; the Windows SOCKS pairs above do not replace it.


## Uplink batching and segmentation offload candidates (2026-12-08)

Base: `8807ced1ae0b` (parent of the first candidate). A source review found
that every TUN pump and the packet mux moved uplink packets one select round
at a time, while downlink was already batched; the user reports that Android
TUN upload is clearly slower than on other platforms. The review also found
that quiche's legacy Cubic/Reno recovery never paces and keeps a constant
ten-packet `send_quantum`, and that no platform used UDP segmentation offload.
Each candidate is a separate commit so it can be compared on its own:

| Commit | Candidate |
| --- | --- |
| `99f6fa50` | macOS portable send queries the connected peer once per batch instead of once per datagram |
| `9bd481c4` | Android pump reads already-queued TUN packets (16 packets / 64 KiB / 200 µs) into one owned, ordered send; shared `usque_transport::tun_pump` helpers and `TunPacketIo` batch send APIs |
| `054e467e` | Packet mux routes already-queued TUN packets (one packet batch) behind one admission |
| `b1aa57b8` | Packet mux does the same for SOCKS/HTTP userspace-stack packets |
| `11b18805` | Windows ring pump and the shared Linux/macOS pump batch ready uploads; Linux/macOS downloads drain ready packets |
| `248c2125` | Unpaced Cubic/Reno H3 rounds may fill the 64-datagram wire queue; BBRv2/BBRv3 keep their pacing quantum |
| `515b5d5d` | Linux/Android H3 sends equal-size runs with `UDP_SEGMENT` |
| `7dad22eb` | Windows H3 sends equal-size runs with `WSASendMsg` and `UDP_SEND_MSG_SIZE` |

### Behaviour retained and changed

- Packets keep device order. Admission remains per packet through the same
  validated, cancellable tracked queues; queue wait timing and drop counters
  are unchanged (no try-send that would count a full queue as a drop).
- Each direction still holds one waiting unit, so a blocked upload cannot stop
  downloads. The unit is now an upload batch of at most one ready budget, so a
  TUN reattach or reconfiguration discards at most that batch instead of one
  packet. TCP retransmission recovers these packets as before.
- In the mux, a packet that needs a DIRECT decision ends the drain; later
  packets stay queued until the router returns, so order across DIRECT fallback
  and attachment cancellation is unchanged. Flow maintenance still pauses
  while an admission is outstanding.
- TUN read errors and EOF are not consumed by the ready-read loop; the
  ordinary awaited read reports them with existing handling. An invalid Darwin
  frame stays fatal and is never forwarded; Darwin `ENOBUFS` keeps its delayed
  retry. Desktop pumps copy frames into exact-size packets because they do
  not know the TUN MTU.
- Cubic/Reno: quiche still applies the congestion window, flow control and
  amplification limit to every packet, so the unpaced flight on the wire is
  unchanged; only the number of actor rounds and UDP batches per flight drops.
- Segmentation offload groups only consecutive datagrams to one destination
  with exactly the same size (at most 64 segments and 65,000 bytes). A PMTU
  probe has a unique size, so it is always an ordinary send and its
  `EMSGSIZE` still identifies exactly that datagram. If the kernel refuses an
  offloaded send before transmitting it, the tail is resent without offload:
  `EINVAL`/`EMSGSIZE` (Linux) and `WSAEMSGSIZE` (Windows) affect only that send;
  `EIO`/`EOPNOTSUPP`/`ENOPROTOOPT`/`ESOCKTNOSUPPORT` (Linux) and
  `WSAEINVAL`/`WSAEOPNOTSUPP`/`WSAENOPROTOOPT` (Windows) disable offload for the
  socket with one log line. The `udp_segmentation_offload` feature flag is the
  build-time rollback. Receive coalescing (GRO/URO) is not enabled.
- The workspace `windows-sys` dependency gains the `Win32_System_IO` feature,
  which gates `WSASendMsg`; `Cargo.lock` is unchanged. Darwin utun framing in
  `usque-platform` now also compiles on Linux so the shared pump tests cover it.
- No protobuf field, diagnostics schema, GUI allowlist, vendored quiche/smoltcp
  source, MTU, window, queue capacity or congestion algorithm changes.

Regression tests were checked against the previous behaviour where possible:
the mux drain tests fail with a one-packet batch, and the Cubic round test
fails with the old quantum. GSO loopback tests verify boundaries, order and a
single `sendmmsg` for 49 mixed datagrams, plus an `EINVAL` fallback forced with
`SO_NO_CHECK`. The Windows offload test accepts either an offloaded or refused
send but requires every datagram once, in order.

### Validation

Linux/WSL x86-64, pinned Rust 1.97.1:

| Command | Result |
| --- | --- |
| `bash tool/dev.sh check rust` (`cargo fmt --all --check`, workspace Clippy and tests, `--locked`) | exit 0; 2,424 passed, 4 ignored, 0 failed (before the final test-helper `cfg` narrowing; `usque-transport` Clippy rerun afterwards, exit 0) |
| `pwsh -NoProfile -File tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| Temporary Linux compile of `macos_tun_io.rs` with a stub logger (scaffold removed) | 3 macOS pump tests passed |
Windows x64 through the supported helper, from a temporary copy of the same
source (user-authorized for this task; removed afterwards):

| Command | Result |
| --- | --- |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | first run exit 1 (a Linux-only test helper unused on Windows); exit 0 after the fix in `7dad22eb` |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | exit 0; 2,582 passed, 13 ignored, 0 failed |

Whether the Windows loopback test exercised an offloaded send or the
individual-send fallback was not recorded; both paths satisfy that test.

`not_run`: macOS compilation and tests (no macOS toolchain on this host; CI
builds the macOS packages); Android armv7/x86-64 Clippy (the helper's Clippy
mode is arm64-only); Windows release compilation; Kotlin/Flutter checks
(no Kotlin, Dart or protobuf change); every device, VPN/TUN lifecycle,
isolated leak and controlled performance-lab test. No throughput, CPU or
latency improvement is claimed from these checks.

### Device comparison

Compare each candidate with its predecessor on the same phone, network, node,
account, endpoint, MTU, routing and protocol, alternating order, starting with
three pairs and confirming with seven. Export diagnostics before disconnect
and compare the deltas of `h3_batch_sizes`, `quantum_limited`,
`datagram_queue_full`, `udp_would_block` and `send_syscalls`/`sent_datagrams`.
Count a speedup only when the paired upload median improvement exceeds the
observed variability; revert a candidate with a stable regression.

### Deferred: receive coalescing (GRO/URO)

Receive coalescing needs a different receive pool: today 192 slots of 2,049
bytes cover active, candidate and retiring sockets. A coalesced read can return
up to 64 KiB, which must be split by the reported segment size (`UDP_GRO` on
Linux/Android, `UDP_COALESCED_INFO` on Windows) into per-datagram views for the
H3 actor without exceeding today's total byte budget or losing per-datagram
truncation accounting. Evaluate it only after the send-side candidates have
device results.

## Android uplink review and send-buffer candidate (2026-12-08)

Base: `efc16989`, which contains the batching and offload candidates above.
The user reports that HEAD on Android peaks at about 480 Mbps H3/Cubic upload
on symmetric 2.5 Gbit/s Wi-Fi, against 346–380 Mbps earlier. That is still
below the official WARP iOS client on the same Wi-Fi. These are single device
observations, not a controlled comparison.

### Local loopback measurements

A temporary ignored test ran a quiche CONNECT-IP sink on its own thread. The
client ran on a two-worker Tokio runtime with the feeder on the `block_on`
thread, matching the Android pump. The socket protector refused every
non-loopback target. Each run used an unprivileged user and network namespace
(`unshare -rn`) with its own loopback; the host network was not changed and no
WARP endpoint was contacted. The harness is not retained in the repository.
Release build, i7-13620H, 1280-byte IPv4/UDP inner packets, Cubic, five
measured seconds after one second of warm-up.

| Client path | Sink replies | Client CPU µs/packet | Loopback Gbit/s |
| --- | --- | ---: | ---: |
| H3 send half, 64-packet batches | QUIC ACK per receive burst | 2.18–2.19 | 5.3 |
| + supervisor | same | 3.07–3.09 | 4.9 |
| + packet mux and TUN I/O, 16-packet batches | same | 4.16 | 5.0–5.1 |
| H3 send half | ACK + 52-byte inner reply every 4 / 8 packets | 3.65 / 2.62 | sink-limited |
| + supervisor | same | 3.68 / 3.76 | sink-limited |
| + packet mux and TUN I/O | same | 4.56 / 4.57 | 4.7 |

With a reply every two packets the sink used a whole core, so those runs only
bound the sink. Two conclusions follow. First, handing packets from the pump to
the mux, supervisor and H3 actor accounts for nearly half of the client's
uplink CPU. Second, the desktop rate is about ten times the device rate, so CPU
on a performance core is an unlikely cause of the 480 Mbps ceiling. Placement
on efficiency cores was not measured. One raw-H3 harness run closed the tunnel
during warm-up; eight reruns did not reproduce it.

A netem delay on the namespace loopback did not exercise the send buffer.
`udp_would_block` stayed zero at a 2 ms delay with the default and with 1–4 MiB
requests, because netem orphans UDP buffers on enqueue. The loopback runs
neither support nor refute the explanation below.

### Findings

1. **Send buffer (candidate).** H3/L4 sockets enlarged only `SO_RCVBUF`. The
   2026-09-10 Android diagnostic reported a 229376-byte send buffer, which holds
   about 130 KB of QUIC payload as separate datagrams or about 190 KB as
   segmentation-offloaded sends. A UDP socket stays charged until the Wi-Fi
   driver completes transmission, so upload is capped near buffer ÷ completion
   latency. At about 3 ms completion latency this predicts the earlier ~350 Mbps
   and the current ~480 Mbps. The ratio between the two matches the reduced
   accounting overhead of offloaded sends. The fit is consistent but not proof.
   It also matches the earlier report that all four congestion controllers gave
   similar upload, that H2 upload (kernel TCP buffers) was higher, and that the
   receive-buffer increase raised download. quic-go, used by mihomo, requests
   7 MiB for both buffers. The candidate requests 2 MiB on Windows and Android
   under the [socket-buffer policy](UDP_RECEIVE_BUFFER.md#send-buffer).
2. **Handoff cost (measured above).** Each uplink packet crosses three channels
   and four tasks; reducing hops is a larger, separate change.
3. **Unpaced Cubic bursts (not measured).** Legacy Cubic/Reno never pace, and
   since `248c2125` a round can send 64 datagrams (about 85 KB) at once. That
   suits Wi-Fi aggregation, but can cost loss on policed paths; watch QUIC loss
   in device diagnostics.
4. **Thread placement (not measured).** The data plane runs on two unpinned
   default-priority workers plus the pump thread.

### Device check

With HEAD, export diagnostics right after an upload test and compare the deltas
of `transport_performance.h3.udp_would_block`, `udp_io.send_syscalls`,
`udp_io.sent_datagrams` and QUIC lost packets, plus
`udp_socket_receive.send_buffer_bytes`. A 229376-byte buffer with
`udp_would_block` rising by thousands per test confirms the send-buffer limit.
Then alternate HEAD and the candidate on the same network and node. The
candidate should report a larger `send_buffer_bytes`: 4194304 when the kernel
permits the full request, since Android reports the doubled value.
`udp_would_block` should then stay near zero. Per-thread CPU during the test
(`top -H`) shows whether a worker is saturated.

### Validation

Linux/WSL x86-64, pinned Rust 1.97.1, on the candidate source:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --all-targets --locked` | exit 0; 2,461 passed, 4 ignored, 0 failed |
| `pwsh -NoProfile -File tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `python3 tool/check_repository_policy.py` | exit 0 |
| `git diff --check` | exit 0 |

`not_run`: Windows Clippy, tests and release build (no Windows authorization
for this task); macOS; Android armv7/x86-64 Clippy; Kotlin and Flutter checks
(unchanged); every device, VPN/TUN, isolated lifecycle and performance-lab
test. No throughput improvement is claimed for the candidate.

## Android TUN ring overflow and staged uplink reads (2026-12-10)

Base: `47085bff`. The user reports that the 2 MiB send-buffer candidate above
left H3/Cubic upload at about 400 Mbps. More MASQUE connections clearly raised
download but not upload, and an inner MTU of 1400 gave no visible gain. Whether
that MTU reached the wire is unconfirmed: until PMTU discovery confirms a
larger path, oversized inner packets receive ICMP Packet Too Big and the
kernel caches the smaller path MTU. These device results do not support the
send-buffer finding above or a per-connection H3 actor CPU limit.

### End-to-end reproduction

With the user's authorization, a temporary harness ran inside unprivileged
user, network, PID and mount namespaces (`unshare -rn --pid --fork
--kill-child --mount --mount-proc`). Its script refused to run in the host
network namespace. Kernel TCP sockets sent through `tunC` to a loop that
mirrors the Android pump, then through the packet mux, the supervisor, the H3
actor, loopback UDP with netem delay and a quiche CONNECT-IP sink, into `tunS`
in a child namespace with a kernel TCP receiver. A veth pair with the same
netem delay gave a direct comparison. The client namespace's `tcp_wmem` was
`262144 524288 1048576`, the AOSP Wi-Fi default; inner MTU 1280; Cubic; four
flows; i7-13620H. Host link, address, route, rule, qdisc, sysctl,
`resolv.conf` and `wg0` snapshots were identical before and after every run,
and no process remained. The harness is not retained in the repository.

| Path at 20 ms RTT | Goodput | Inner retransmissions | `tunC` TX dropped |
| --- | ---: | ---: | ---: |
| veth, `tcp_wmem` max 1 MiB | 1,643.8 Mbps | 0 | — |
| veth, `tcp_wmem` max 4 MiB | 6,428.6 Mbps | 1 | — |
| tunnel, previous pump, 1 MiB | 271.7 Mbps | 1,507 | 1,436 |
| tunnel, previous pump, 4 MiB | 268.0 Mbps | 2,111 | 2,107 |
| tunnel, previous pump, `txqueuelen` 5000 | 956.1 Mbps | 180 | 4 |

The outer QUIC connection lost no packets, and the pump, workers and sink each
used at most 0.2 cores. Inner retransmissions matched `tunC` drops in every
run. A Linux/Android TUN device keeps at most its transmit queue length (500
by default) of unread packets. `tun_net_xmit` orphans each packet, so TCP small
queues never throttle the sender, and drops it when the ring is full. Inner
ACKs reach the TUN in batches; each write runs the local stack's ACK
processing synchronously and queues released segments at once. The previous
pump did not read while it wrote ACKs or while one upload batch awaited
admission. With the previous pump, the four-flow rate fell from 1,918.5 Mbps
at about 0 ms RTT to 433.1, 284.7 (three-run median) and 203.2 Mbps at 10,
20 and 40 ms. Applications cannot change the device's queue length on
Android, so the pump must drain the ring itself.

### Change

- `usque_transport::tun_pump::TunReadStage` holds up to 2,048 packets or 4 MiB
  that were read but not yet admitted. `fill_stage` performs at most 512 reads
  per call, reads only when a full-size packet still fits, and leaves errors
  and EOF to the awaited read.
- The Android pump reads whenever the stage has room instead of waiting for
  the pending upload batch. Admission takes the stage in device order, 64
  packets per pending send.
- After every successful TUN write, the pump immediately reads what is queued,
  without consulting Tokio's cached readiness (`usque-android` `tun_reads`).
  The released segments may not have reached the reactor yet. A WouldBlock on
  this path never clears that readiness, so it cannot hide queued data.
- An attachment change discards staged packets together with the pending
  batch, as the pending batch was discarded before.

| Pump logic in the harness, 20 ms RTT, 4 flows | Upload runs (Mbps) | Median |
| --- | --- | ---: |
| Previous | 266.3, 284.7, 285.6 | 284.7 |
| Staged reads, as committed | 842.0, 911.9, 865.6 | 865.6 |

Rejected variants: staging through readiness-gated reads only (median
533.2 Mbps) and a dedicated reader thread, with or without a nonblocking
forwarding queue (medians 351.1 and 335.8 Mbps). Download through the same
harness was not lower with staged reads (83.2, 51.0 and 226.4 versus 46.9,
45.7 and 64.0 Mbps). The harness sink is not optimized for download, so these
download figures only show the absence of a regression.

### Retained behavior and limits

- IP packets are never split, merged or reordered; uploads keep device order.
  Downloads keep their existing one-pending-packet write path and budgets.
- Under sustained downstream backpressure, reads stop only when the stage is
  full, which can add up to 2,048 packets of queueing before the device ring
  drops. Memory stays bounded by the stage's packet and byte limits.
- Device-ring drops are reduced in effect, not eliminated: the harness still
  recorded 1,560–3,391 `tunC` drops per run with staged reads. Their burst
  sources were not attributed.
- Each successful TUN write now also attempts one nonblocking read; when
  nothing is queued, that costs one extra system call.
- Desktop pumps are unchanged. The Linux pump reads the same kind of device
  and is a separate candidate.
- The harness mirrors the Android pump in a test module; the committed
  `android_runtime.rs` loop itself runs only on Android. Kernel 6.18 on the
  workstation is not an Android GKI kernel, and no Wi-Fi path was involved.

### Validation

Linux/WSL x86-64, pinned Rust 1.97.1:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --all-targets --locked` | exit 0; 2,495 passed, 4 ignored, 0 failed |
| `pwsh -NoProfile -File tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | exit 0 |
| `python3 tool/check_repository_policy.py` | exit 0 |
| `git diff --check` | exit 0 |

New tests cover stage order, packet and byte bounds for several MTUs, fill
bounds, cancellation, deferred reads, clearing, and, on a packet-preserving
socket pair, that an immediate read finds a packet the readiness-gated read
cannot yet see, that an empty immediate read never hides a later packet from
the awaited read, and that EOF is left to the awaited read.

`not_run`: every device test, including the upload comparison and
`adb shell ip -s link show tun0` drop counts before and after an upload;
Android armv7/x86-64 Clippy; Kotlin and Flutter checks (no Kotlin, Dart or
protobuf change); Windows and macOS checks (no desktop source change);
isolated VPN lifecycle, leak and performance-lab tests. No device throughput
improvement is claimed until the device comparison runs.

## Linux TUN queue length and staged reads (2026-12-10)

Base: `81bff9d7`. The Linux Agent created its TUN at the kernel's default
transmit queue length of 500, and the shared desktop pump
(`usque-engine` `unix_tun_pump`) had the read pattern that the Android
section above replaced. A Linux TUN drops excess packets the same way as an
Android one, so Linux desktop TUN mode was affected too.

### Reproduction

The harness from the Android section ran a verbatim copy of the Linux pump's
loop, without Darwin framing, in the same private namespaces. It used 20 ms
RTT, four Cubic flows, inner MTU 1280 and the namespace's default `tcp_wmem`
maximum of 4 MiB. Host network snapshots were again identical before and after
every run, and no process remained.

| Pump, `tunC` queue length | Upload runs (Mbps) | Median | `tunC` TX dropped per run |
| --- | --- | ---: | --- |
| Previous, 500 | 261.0, 248.8, 250.4 | 250.4 | 752, 3,366, 385 |
| Previous, 2,000 | 917.7, 749.6, 1,260.7 | 917.7 | 4,782, 2,450, 337 |
| Previous, 4,096 | 1,217.0, 1,099.9, 1,407.3 | 1,217.0 | 1,497, 3,866, 2,505 |
| Previous, 5,000 | 1,052.4, 1,777.5, 1,609.1 | 1,609.1 | 2,544, 2, 1 |
| Staged reads, 500 | 804.8, 782.6, 1,129.7 | 804.8 | 2,700, 2,371, 378 |
| Staged reads, 1,000 | 1,419.4, 1,366.2, 1,348.6 | 1,366.2 | 1,649, 2,264, 1,998 |
| Staged reads, 2,000 | 960.5, 1,184.0, 1,137.5 | 1,137.5 | 70, 1,251, 2,981 |
| Staged reads, 4,096 | 1,560.9, 1,884.8, 1,607.2 | 1,607.2 | 1, 3, 2 |

Inner retransmissions again tracked the drops. Run-to-run variance is large
while the device still drops. Both changes contribute: at 4,096 packets the
previous pump still dropped thousands of packets per run, while the staged
pump recorded at most three.

### Change

- The Agent sets the owned TUN's `IFLA_TXQLEN` to 4,096 with `RTM_NEWLINK`
  right after creating the device. The tun driver resizes its packet ring on
  this change. The setting is best-effort: if the kernel rejects it, the
  session continues at the default and the Agent logs a warning. It belongs
  to the owned interface and disappears with it, so recovery has nothing
  extra to restore. The kernel may now hold up to 4,096 unread packets
  instead of 500.
- The desktop pump uses `TunReadStage` and `fill_stage` like the Android
  pump. It reads whenever the stage has room, admits staged packets in device
  order 64 at a time, and keeps a frame that fails to decode fatal.
- On Linux, the pump reads queued frames right after each successful device
  write. A Linux TUN write runs the local stack's processing synchronously,
  so the frames it released are already queued. These reads bypass Tokio's
  cached readiness; a WouldBlock on them never clears it.

### macOS utun

The macOS system TUN runs the same pump with Darwin framing, so the staged
reads apply there too. The following is from Usque's Agent code and the XNU
source on the apple-oss-distributions `main` branch: `bsd/net/if_utun.c`,
`bsd/kern/kern_control.c`, `bsd/net/classq/classq_fq_codel.c`,
`bsd/net/kpi_interface.c`, `bsd/net/dlil.c` and
`bsd/netinet/tcp_output.c`. Nothing was run on macOS.

- The Linux and Android failure does not apply. The Agent creates utun
  without `UTUN_OPT_ENABLE_NETIF`, so utun uses its legacy interface path.
  `utun_start` moves a packet from the interface send queue into the control
  socket only while fewer than `utun_max_pending_packets` (default 1) wait
  unread. Otherwise it disables interface output until a read re-enables it.
  Packets wait in the interface's FQ-CoDel queue. There, a local TCP flow
  whose queue delay stays high is paused by a flow advisory instead of losing
  packets. Drops start only at the queue's 2,048-packet limit and are taken
  from the head of the largest flow.
- Interface input is asynchronous by default (`net_async`), so a utun write
  returns before the local stack processes the packet. An immediate read after
  each write would mostly cost one extra system call per downloaded packet.
  The pump therefore keeps readiness-gated reads after writes on Darwin.
- Unmeasured macOS candidate: with one pending packet, the kernel hands over
  the next upload packet only after the pump reads the previous one and the
  interface's starter thread runs again. The pump then usually finds the
  device empty and waits for kqueue once per packet. The Agent could raise
  `UTUN_OPT_MAX_PENDING_PACKETS` on its utun socket. The kernel does not check
  space before moving a packet. A packet that does not fit the control
  socket's receive buffer is dropped, and utun registers that buffer at
  512 KiB. The pending count times the largest frame must therefore stay
  within that buffer. This needs a measurement on a Mac first.

### Validation

Linux/WSL x86-64, pinned Rust 1.97.1:

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --all-targets --locked` | exit 0; 2,499 passed, 4 ignored, 0 failed |
| `cargo build --release --locked -p usque-engine -p usque-agent -p usque-update` | exit 0 |
| `python3 -m unittest discover -s tool -p "test_linux_package.py" -v` | exit 0; 21 tests |
| `python3 tool/check_repository_policy.py` | exit 0 |
| `git diff --check` | exit 0 |

New tests check that the Agent's request changes only `IFLA_TXQLEN` on the
owned interface index. They also check that the desktop pump keeps reading
while an upload batch awaits admission, and that it reads a frame queued by a
write without waiting for the reactor. A frame that fails to decode on that
path stays fatal. The existing Darwin-framing pump tests run on Linux with
socket pairs. In a private network namespace, the kernel acknowledged the
same `RTM_NEWLINK` layout for a TUN and reported a queue length of 4,096. That
check used a standalone script, not the Agent.

`not_run`: the Linux Flutter release build and native runner fixtures (no
Dart, runner or C++ change); a Linux TUN session through the Agent; macOS
builds, tests and any utun measurement; Windows and Android checks (no source
change on those platforms in this step); isolated VPN lifecycle, leak and
performance-lab tests. No Linux desktop throughput gain is claimed outside the
harness.

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
