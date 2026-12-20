# Upstream v5 compatibility checks

On 2026-12-20, the Windows x64 workstation checks covered the Rust and
Flutter working tree based on `51b4a4a2`. A separate Home country display
change landed as `8347900e` during validation. Final Flutter tests, the
staged engine check and the last four-thread Rust run used that newer base.
Neither commit alone identifies the uncommitted changes under test.

## What the regressions cover

- [Upstream v5.0.0](https://github.com/Diniboy1123/usque/releases/tag/v5.0.0)
  adds an optional hybrid-only exchange and P-384 device keys. The two
  choices are independent. In-memory TLS and QUIC tests use a P-384 device
  and a P-256 server pin. Both strict presets accept X25519MLKEM768 and
  reject a classical-only peer. The post-handshake check rejects absent
  pin confirmation or an unknown group in strict mode. Only the selected
  attempt publishes an algorithm in the timeline. L4 uses the same QUIC
  handshake path. No separate live L4 negotiation was measured.
- [The synthetic Go P-384 sample](../oracle/fixtures/README.md) round-trips
  through import, portable identity serialization and export. The tests
  check the refresh SPKI and enrollment label, reject inconsistent points
  and unnamed P-384 keys, and reject P-384 as a replacement server pin.
  A loopback registration server verifies both the default and opt-in device
  curves. Cloudflare acceptance remains untested in this run.
- [Issue 151](https://github.com/Diniboy1123/usque/issues/151) and the
  [multiple-client case](https://github.com/Diniboy1123/usque/pull/107#issuecomment-7707548749)
  motivated tests with a local SOCKS control connection and paired smoltcp
  stacks. They check actual source addresses and replies, independent
  relay ports, reversed first-send order, explicit port checks, missing
  address families and cleanup. The idle test failed on the original
  implementation when the entire relay exited. It now verifies that
  the upstream port is replaced, the local port and learned client persist,
  and late replies and other clients' packets stay isolated.
- Outbound UDP workers and pending replies are discarded on idle expiry.
  No new direct fallback or cross-session packet replay was introduced.
  Algorithm names are allowlisted for live diagnostics. The new metrics
  contain no handshake bytes, device identifiers, keys, pins or addresses.

## Workstation results

Commands ran from the repository root unless a directory is given.
`python` below denotes the verified Python 3.12.14 executable. Flutter and
Dart were resolved from `apps/usque_gui/android/local.properties` and the
SDK checkout matched CI's `3.44.7` tag.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | Passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` | Passed |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` | 3,096 passed, 15 ignored with both one and four test threads |
| `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` | Release compilation passed |
| `buf lint` and `buf format --exit-code --diff` | Passed |
| `& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy` | Passed |
| In `apps/usque_gui`, `flutter pub get --enforce-lockfile` and `flutter build apk --debug --config-only --no-pub` | Passed |
| In `apps/usque_gui/android`, `.\gradlew.bat --no-daemon :app:ktlintCheck` | Passed after correcting Kotlin parameter formatting |
| In the same directory, `.\gradlew.bat --no-daemon :app:testDebugUnitTest :app:lintDebug` | 742 tests passed, lint passed. Gradle built debug JNI for all three ABIs. NDK `llvm-nm -D --defined-only` found all three registration entry points in each library |
| In `oracle/go`, `go mod verify` and `go test ./...` | Modules verified and six packages compiled with no Go test files |
| `python tool/verify_oracle_archive.py` | All 41 frozen files matched |
| `python tool/check_repository_policy.py` and `git diff --check` | Passed |

One concurrent run failed two encrypted DNS connection-count assertions
and one IPv6 loopback fixture with a socket reset. All three passed in
isolation and in both full reruns. The cause was not established. A separate
five-round run of the following filters passed 45 of 45 cases using the
transport unit-test executable from the helper.

```powershell
& $transportTests --test-threads=1 socks5::tests::udp_lifetime:: socks5::tests::udp_association_retains_control_and_port_during_long_recovery socks5::tests::udp_association_migration_rebuilds_both_direct_ports_and_keeps_the_local_relay tls_fingerprint::tests::p384_device_with_p256_pin_enforces_hybrid_on_both_carriers h2::tests::strict_postcheck_requires_positive_pin_and_negotiated_group
```

### Windows Flutter

A separate build directory preserved the previous engine receipt. The
following sequence passed with 2,118 Flutter tests and 59 skips. The separate
Windows golden run passed 106 tests and skipped 50. Three reviewed baselines
changed to show the new switch. The country-list drag tests emitted hit-test
warnings. Flutter widget and golden tests use a fake engine.

```powershell
python tool/flutter_windows_release_engine.py restore --architecture x64 --commit (git rev-parse HEAD) --destination target/release-engine/engine-x64-8347900e-pq
Set-Location apps/usque_gui
$engineRoot = (Resolve-Path ../../target/release-engine/engine-x64-8347900e-pq).Path
$engineSource = (Resolve-Path "$engineRoot/flutter/engine/src").Path
$engineArguments = @("--local-engine-src-path=$engineSource", "--local-engine=host_release", "--local-engine-host=host_release")
flutter @engineArguments pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test
flutter analyze --no-pub
flutter test --no-pub
& ../../tool/prepare_windows_plugin_junctions.ps1 -FlutterProject .
flutter @engineArguments build windows --release --no-pub --split-debug-info=build/symbols/windows
python ../../tool/flutter_windows_release_engine.py verify-staged --dll build/windows/x64/runner/Release/flutter_windows.dll --build-root $engineRoot --architecture x64 --commit (git rev-parse HEAD)
```

After inspecting all three before/after pairs, the scoped baseline update
and independent comparison used these commands in `apps/usque_gui`.

```powershell
flutter test --no-pub test/ui_workflow_golden_test.dart --name 'congestion selector phone|congestion selector Chinese TV|L4 transport hint en_light' --update-goldens
flutter test --no-pub --tags golden
```

### Aggregate check and limits

`pwsh -NoProfile -File tool/check_source.ps1` did not complete. After the
Windows helper initialized the build environment, its Rust, Dart, Flutter,
ktlint and Ruff steps passed outside the sandbox. Windows reported
`NotTrusted` for PSScriptAnalyzer 1.25.0's format file there. In the sandbox
the same file verified, but the aggregate stalled at Dart startup. No trust
or execution policy was changed. Both standalone checks returned zero findings
in the sandbox.

```powershell
Invoke-ScriptAnalyzer -Path tool -Recurse -Settings tool/PSScriptAnalyzerSettings.psd1
Invoke-ScriptAnalyzer -Path tool -Recurse -IncludeRule PSUseCorrectCasing
```

Live WARP enrollment and handshakes, native VPN and platform restoration,
external leak checks, device and performance labs, Linux and macOS runtime
validation, Windows ARM64, installation and release packaging were `not_run`.
