# quiche 0.30.2 migration and RESET_STREAM regression

## Connection impact

The intermittent `InvalidAckRange` in
[`reset_stream_ack_cancels_retransmission`](../third_party/quiche-0.30.2/src/tests.rs)
was caused by a synthetic packet missing from the test client's sent-packet
accounting. Usque sends packets through `Connection::send` or
`Connection::send_on_path`. Both record the largest packet number sent in
the relevant number space before returning a datagram to the caller. The
application does not enable quiche's `internal` test utilities.

This specific mismatch does not occur on the normal send path. The production
check still rejects an ACK above the largest transmitted packet number, as
described in [RFC 9000 §13.1](https://www.rfc-editor.org/rfc/rfc9000.html#section-13.1).
An actual protocol violation can still close a connection.

### Why the original test was intermittent

1. The server acknowledged the request, sent a RESET_STREAM and sent a second
   copy. The test manually constructed an ACK for the first reset. In the
   observed CUBIC run, [`test_utils::encode_pkt`](../third_party/quiche-0.30.2/src/test_utils.rs)
   used client packet 4 and advanced the next number to 5. It bypassed
   [`on_packet_sent`](../third_party/quiche-0.30.2/src/lib.rs), leaving
   [`largest_tx_pkt_num`](../third_party/quiche-0.30.2/src/packet.rs) at 3.
2. The hand-built ACK omitted the server's earlier ACK-only packet. If that
   packet was old enough when the reset ACK arrived, loss detection queued
   its ACK frame for another send. A 45 ms delay before sending the reset
   reproduced this with a measured loss threshold of 1 ms. The packet numbers
   and threshold can vary between runs.
3. The next server packet then acknowledged client packet 4 before another
   normal client send could advance the recorded maximum. The client rejected
   the ACK. Without that return ACK the bookkeeping discrepancy could go
   unnoticed. Adding a PING to the synthetic ACK also reproduced the error
   without a delay.

In an instrumented copy of the published crate, the same delayed exchange
through the normal sender recorded client packet 4 and accepted the return ACK.
The checked-in fixture delivers the first reset, drops the second and keeps a
third queued. It checks that the client's ACK covers the first reset and
excludes the second. A PING variant forces the return ACK without a sleep.
The fixture verifies that ACK-driven loss does not resurrect the reset, checks
stream collection and transfers data on a new stream.

### Loopback control

A separate workstation probe used two connected IPv4 loopback UDP sockets
and real QUIC handshakes. The client verified the server certificate against
the crate's test CA. The probe discarded the server's earlier ACK, delayed the
reset by 45 ms and checked the return ACK and delivery on stream 4. Both
request FIN states and both ACK-only and ACK-with-PING cases succeeded.
The published Rust sources passed 12 cases with Reno, CUBIC and BBRv2.
The rebased sources passed all 16 cases including Usque's BBRv3.
The probe ran in separate temporary copies. The permanent regression uses
the in-memory packet pair and requires neither sockets nor wall-clock delays.

## Source and compatibility

The [0.30.2 release](https://github.com/cloudflare/quiche/releases/tag/0.30.2)
includes migration, stream completion, pacing and 32-bit recovery fixes.
The base was `c662ffcc7e1ce997faea2ac54cea2bd34b7cb974` on `dev`.
The tested `third_party/quiche-0.30.2` Git tree is
`56712f3bff3df5b7ebf012b5ef536599d961a086`.
Both registry archives matched their crates.io SHA-256 checksums. All 90
upstream files are present, 76 match the published files after line-ending
normalization, and six additional files carry the Usque code, tests, license
and [patch record](../third_party/quiche-0.30.2/USQUE-PATCH.md).

The per-path PMTUD limits, local probe rejection, DATAGRAM admission rules,
independent BBRv3 and separate loss-time and PTO counters remain in place.
BBRv3 follows the sampler's 64-bit byte counters across the 4 GiB boundary.
The pacer test selects the BBRv2 variant of the existing sender enum. The
upstream BBRv2, Reno, CUBIC and bandwidth sampler files remain unmodified.
Algorithm numbers, application preferences and wire formats are unchanged.
No verification policy, network privilege, platform cleanup or diagnostic
logging changes are required.

The initial workspace run also exposed a timing assumption in the
[HTTP/3 actor test](../crates/usque-transport/src/h3.rs). Upstream BBRv2 now
applies its startup pacing gain to the first ACK. A 200 ms wait no longer
guarantees a one-packet send quantum. The test runs all four algorithms
with their default pacing and adds a BBRv2 case with a 400 ms first RTT.
This keeps the first-ACK rate below the 1.2 Mbit/s two-packet threshold
without setting a pacing cap, which would also limit the congestion window.
Both address families must complete the handshake, stay inside the byte
budget and deliver a DATAGRAM. The delayed cases must reach exactly 1,200
bytes. Production pacing and congestion-window settings are unchanged.

The workspace lock changes only quiche. Boring 4.22.0, libc 0.2.191 and the
workspace rustix 1.1.6 stay locked. The standalone test lock uses qlog 0.18.3.

| Lockfile | SHA-256 |
| --- | --- |
| Workspace | `6953a10c45b337e400eaf3713a479c3ecf6991fdb71c2121e0920ef2380a15fa` |
| Standalone quiche | `985fce338da78c6ed035729befe7c089fe96de5d1d054a485245cd000d33e98d` |

## Standalone validation

The Windows x64 checks on 2026-12-19 used Rust 1.97.1, the repository's
Windows helper and the [standalone MSVC and bindgen settings](../third_party/quiche-0.30.2/USQUE-PATCH.md#regression-coverage-and-removal).
The test commands below use the same locked manifest and dev-CRT overrides.

```powershell
$manifest = 'third_party/quiche-0.30.2/Cargo.toml'
$crt = @('--config', 'profile.dev.package.boring-sys.opt-level=1', '--config', 'profile.dev.package.boring-sys.debug=false')
cargo test --manifest-path $manifest --locked --lib @crt
cargo test --manifest-path $manifest --locked --lib @crt reset_stream_ack_cancels_retransmission
cargo test --manifest-path $manifest --locked --lib @crt validate_peer_sent_ack_range
cargo test --manifest-path $manifest --locked --lib @crt delivery_rounds_cross_the_32_bit_byte_boundary
cargo test --manifest-path $manifest --locked --lib @crt --features qlog recovery::gcongestion::bbr3::
cargo test --manifest-path $manifest --locked --lib @crt --features congestion_window_unchecked_available bbr3_and_unchecked_keep_independent_recovery
```

| Check | Result |
| --- | --- |
| Full library suite | 1,341 passed, 0 failed |
| RESET_STREAM with four controllers, two FIN states and two ACK modes | 100 consecutive runs of all 16 cases passed |
| Invalid ACK rejection on one and multiple paths | 4 passed |
| BBRv3 virtual delivery beyond 4 GiB | Passed |
| BBRv3 with qlog | 21 passed |
| BBRv3 and unchecked controller coexistence | Passed |

## Application checks and limits

The following workstation checks used the same quiche sources and lockfiles.
The final adjustment to the HTTP/3 test only affects `#[cfg(test)]` code.
The Android build input now tracks the new vendored directory. Flutter
3.44.7 at `84fc5cbb223bc12f83d65b647ff8a56caf779ffd` matched CI.

| Command or check | Result |
| --- | --- |
| `cargo fmt --all --check` | Passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | Passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | Full rerun passed 3,042 tests, including 96 HTTP/3 tests. 15 opt-in tests were ignored. |
| `cargo test --locked -p usque-transport h3::tests::actor_completes_handshake_with_every_algorithm_and_family_ceiling -- --exact` | 10 consecutive runs passed |
| `cargo test --locked -p usque-transport h3::pmtu_tests:: -- --test-threads=1` | 27 passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | Release compile passed |
| `& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | Passed |
| `& ./tool/build_android_rust.ps1 -CargoAction build -AbiFilter all` | Debug JNI builds and ELF architecture checks passed for arm64-v8a, armeabi-v7a and x86_64 |
| In `apps/usque_gui`, `flutter pub get --enforce-lockfile` and `flutter build apk --debug --config-only --no-pub` | Passed |
| In `apps/usque_gui/android`, `.\gradlew.bat --no-daemon :app:ktlintCheck` | Passed |
| In the same directory, `.\gradlew.bat --no-daemon :app:testDebugUnitTest :app:lintDebug` | 736 tests passed, lint passed |
| `go install github.com/rhysd/actionlint/cmd/actionlint@914e7df21a07ef503a81201c76d2b11c789d3fca` and `actionlint -no-color` | Passed |
| In `oracle/go`, `go mod verify` and `go test ./...` | Modules verified, packages compiled with no Go test files |
| `python tool/verify_oracle_archive.py` | 41 archived files verified |
| `python tool/check_repository_policy.py` and `git diff --check` | Passed |

`pwsh -NoProfile -File tool/check_source.ps1` stopped at PSScriptAnalyzer.
Windows returned `NotTrusted` for the signed format file in version 1.25.0.
The fresh PSGallery copy had the same SHA-256 and signature result. Trust
settings were left intact. The aggregate's Rust, Dart formatting, Flutter
analysis, ktlint and Ruff steps passed. `buf lint` and
`buf format --exit-code --diff` passed separately.

Native Linux, macOS, Windows ARM64 and Android device execution were
`not_run` on this workstation. The 4 GiB test uses virtual packet metadata.
The 32-bit Android check is compile-only. Live WARP, TUN, route and DNS
restoration, external leak observation and performance testing were
`not_run`. The loopback result applies to this ACK sequence only.
