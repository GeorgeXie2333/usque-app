# Contributing to Usque

[![PR Check](https://github.com/GeorgeXie2333/usque-app/actions/workflows/pr-check.yml/badge.svg)](https://github.com/GeorgeXie2333/usque-app/actions/workflows/pr-check.yml)
[![CI](https://github.com/GeorgeXie2333/usque-app/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/GeorgeXie2333/usque-app/actions/workflows/ci.yml)
[![Build](https://github.com/GeorgeXie2333/usque-app/actions/workflows/build.yml/badge.svg)](https://github.com/GeorgeXie2333/usque-app/actions/workflows/build.yml)

Thanks for helping. This project changes DNS, routes, credentials, and leak prevention, so keep diffs small, say what the security impact is, and test the paths you touch.

[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) applies. Report vulnerabilities privately as in [SECURITY.md](SECURITY.md). Do not put exploit details or credentials in a public Issue.

## Before writing code

- Before opening a new Issue or Pull Request, search for an existing one covering the same work.
- When opening an Issue, use Bug for a reproducible defect and Feature for a product proposal.
- Resolve open design decisions for large protocol, privilege, storage, installer, release, or UX changes before implementing those decisions. An agreed scope and explicit task authorization do not need repeated confirmation; all safety and release approval rules still apply.
- Do not use a public Issue for traffic leaks, pin bypasses, credential exposure, privilege bugs, or release-chain problems.
- Leave the Go oracle snapshot in `oracle/go` and its attribution alone. It is a frozen local reference for interoperability, not a shipping client.

## Development machines

On a normal development machine, do not:

- install a generated MSI or use `usque-update.exe` to start an upgrade;
- run `usque-uninstall.exe` against a live ProductCode;
- start Windows VPN mode or create a TUN/Wintun session;
- apply WFP filters, routes, interface DNS, or system-proxy changes;
- run `usque-agent --recover-state`, `--emergency-remove-kill-switch`, or the engine `--purge-user-data` just to test a build;
- install or exercise a release APK on a personal or shared Android device;
- invoke `usque-reliability-runner`, provision its protected labels, or set `USQUE_ISOLATED_SNAPSHOT_VM=1` as a workstation workaround.

Windows VPN, recovery, upgrade, and uninstall tests need a snapshot VM with another way in. Android VPN lifecycle tests need a dedicated device or isolated emulator.

Keep the protected environments distinct:

- `usque-snapshot-vm`: Windows install, upgrade, connected uninstall, crash
  recovery, platform-state restoration, and Wintun lifecycle.
- `usque-linux-snapshot-vm`: Linux package install/upgrade/removal, TUN,
  nftables, DNS, multi-user ownership, reboot and session recovery. Require a
  snapshot and independent management channel; never substitute the Windows
  environment flag or a workstation label for isolation.
- `usque-android-device`: Android device, Doze, process, Always-on, Lockdown,
  reboot, upgrade, and TV lifecycle.
- `usque-network-observer`: externally observed IPv4, IPv6, DNS, Kill Switch,
  route, endpoint, and direct-rule leak behavior.
- `usque-performance-lab`: controlled repeated resource and performance
  sampling.

A label or environment variable alone is not proof of isolation. Windows
destructive tests additionally require a snapshot and independent management
channel; Android tests require a dedicated device or isolated emulator. Detailed
runner and evidence contracts are in
[docs/RELIABILITY_TESTING.md](docs/RELIABILITY_TESTING.md).

These are safe on a development machine: SOCKS5 and HTTP loopback tests, compile-only builds, MSI table/ICE checks, `usque-agent --validate-only`, and `usque-uninstall --dry-run` without a live ProductCode.

How the Windows package uninstalls and when it deletes user data is in [docs/INSTALLATION.md](docs/INSTALLATION.md). Local Windows build traps (MSVC, CMake, Ninja, libclang) are covered under [Windows Rust and MSI authoring](#windows-rust-and-msi-authoring).

If you change privileged networking or the installer and cannot run the isolated tests, say so in the pull request. Do not pretend they passed. Protected-runner execution and reports are supplemental and do not gate publication; this does not waive applicable deterministic checks, compile-only gates, or release approvals.

The root `AGENTS.md` is an ignored local configuration file. Keep shared
development procedures in tracked documentation and avoid linking to local
instruction files from published documents.

## Toolchains

- Rust `1.97.1`, always with `--locked`
- Flutter `3.44.7` (commit `84fc5cbb223bc12f83d65b647ff8a56caf779ffd`)
- Android NDK `29.0.14206865` and SDK CMake `3.22.1`
- Ruff `0.16.0`, PSScriptAnalyzer `1.25.0`, Buf `1.72.0`, actionlint `1.7.12`
- WiX `5.0.2` via the checked-in .NET tool manifest

Flutter and Android SDK paths come from `apps/usque_gui/android/local.properties`
(`flutter.sdk` and `sdk.dir`). Use that Flutter SDK's `bin` directory for the
`flutter` and `dart` commands below; do not assume a global installation is
correct. Verify `flutter --version` against the version and full commit pinned
in [CI](.github/workflows/ci.yml) before resolving packages. On a new machine,
install the pinned SDKs and create this local path file first. Use PowerShell 7
for the PowerShell helpers. The Windows helper additionally needs Visual Studio
C++ Build Tools and the Windows SDK; it selects the native build environment.

Toolchain manifests, Gradle configuration, and build helpers are authoritative
for versions and executable behavior. Do not commit `local.properties`, signing
material, generated JNI libraries, build directories, logs, diagnostics, or
release artifacts. Official signing rules are in
[docs/CODE_SIGNING.md](docs/CODE_SIGNING.md).

Linux/WSL setup, native editing, debug UI preview and the Linux check wrapper
are described in [Linux development](docs/LINUX_DEVELOPMENT.md). The wrapper
uses Linux tools without a Windows checkout. It does not replace the Windows
or isolated checks in the matrix below.

## Branches, commits, and pull requests

1. For dependency updates, branch from an up-to-date `dev` and target `dev`. Other pull requests branch from and target `main`. Long-lived local branches are fine; keep the target branch current before merging.
2. Leave unrelated formatting and generated-file noise out of the change.
3. Add or update tests before opening the pull request.
4. Fill in the pull request template and list tests you did not run.
5. Use a Conventional Commit-style title, for example `fix(android): reconnect HTTP proxy after network change`.
6. Resolve review threads and rerun required checks after the last change.

Accepted types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `revert`. The project squash-merges. Commits do not need `Signed-off-by`.

## Required checks by change scope

Run every applicable section, starting each code block at the repository root
unless it specifies another directory. Record exact commands, results, and
anything not run. The [CI](.github/workflows/ci.yml) and compile-only
[Build](.github/workflows/build.yml) workflows define the hosted gates.

### Markdown-only changes

```shell
python tool/check_repository_policy.py
git diff --check
```

Use a verified Python 3.10+ executable if `python` is not on PATH. The policy
check covers first-party local link targets, UTF-8, and repository rules; it
does not validate external URLs, heading anchors, or the truth of documentation.
Review those separately. Check release-note template edits with the renderer's
tests as well:

```shell
python -m unittest discover -s tool -p "test_release_contract.py" -v
```

### Writing documentation

Write user guides around tasks: where to open a feature, what to enter, how to
apply it, and what success or failure looks like. Use the current interface
labels and keep the English, Simplified Chinese, Traditional Chinese, Japanese,
Korean, Russian, Persian, and Turkish root READMEs in parallel. Link to technical
references for protocol, resource and lifecycle details.

Current references describe current behavior. Historical records keep their
original date, candidate, test counts and unavailable checks; if a record does
not identify the complete tested source, state that limit. Update the
[documentation index](docs/README.md) when adding a guide or reference. Shared
safety and release rules remain authoritative when shortening repeated prose.

Android store metadata lives in `fastlane/metadata/android/<locale>`. When
preparing a release, add its base build-number changelog and update each
locale's `changelogs/default.txt` symlink to that file. F-Droid uses the default
entry when an ABI-specific APK versionCode has no matching changelog filename.

### Aggregate source checks

For multi-language changes, the aggregate script collects format and static
checks without rewriting files:

```shell
pwsh -NoProfile -File tool/check_source.ps1
```

It does **not** replace Rust, Flutter, Kotlin, Python, or Go tests, Android Rust
Clippy, or platform builds. Run those separately when applicable. On Windows,
initialize the supported native environment with the Windows Rust helper in
the same PowerShell session before running the aggregate script.

### Rust

On Windows, use the helper-based Clippy and test commands in **Windows Rust
and MSI authoring** below instead of plain Cargo in a fresh shell. The format
check applies on every host.

```shell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
```

Development and test builds use line-table debug information and disable
incremental compilation to limit `target/` disk usage. Backtraces retain file
names and line numbers, but debugger inspection of types and variables is
limited. Cargo still reuses unchanged compiled dependencies; recompiling changed
crates can take longer. For a debugging session, temporarily set
`CARGO_PROFILE_DEV_DEBUG=2` and `CARGO_PROFILE_TEST_DEBUG=2` for full Rust debug
information, and `CARGO_INCREMENTAL=1` if incremental compilation is needed.
These overrides increase disk usage. Release settings are independent. Changing
profiles does not remove old artifacts; preserve local validation evidence and
avoid deleting the entire `target/` tree.

Every `unsafe` block needs a `// SAFETY:` comment that states the invariants. A public unsafe API needs a rustdoc `# Safety` section.

Release builds use `panic = "abort"`, so a panic ends the process. Fallbacks
based on `catch_unwind`, a panicked `JoinHandle` or jni's panic-to-exception
conversion run only in unwinding test and development builds; production code
must return errors instead of relying on them. The Engine log, the Agent panic
record and Android logcat keep only a sanitized panic location.

Userspace TCP budget or pinned stack changes also run the dependency tests;
workspace tests do not execute dependency unit tests. On Windows, initialize
the native environment through the Windows Rust helper before these commands.
Both manifests resolve the same local smoltcp patch. The integrated netstack
suite includes the former core tests and the upstream TCP/UDP socket tests;
throughput benchmarks and TUN examples are not executed on workstations.

```shell
cargo test --manifest-path third_party/smoltcp-0.14.0/Cargo.toml --locked --lib
cargo test --manifest-path third_party/ts_netstack_smoltcp-0.7.1/Cargo.toml --locked --lib --tests --features std,tokio
```

Embedded OpenVPN changes additionally require the source/notice lock check and
the memory-only TLS/CBC peer. Initialize the Windows native environment using
the helper above before these Cargo commands. The peer opens no OS socket or
TUN and is excluded from production builds.

```shell
python tool/check_openvpn_sources.py
cargo clippy -p usque-openvpn --all-targets --features interop-test --locked -- -D warnings
cargo test -p usque-openvpn --features interop-test --locked
```

Changes under `companions/cloudflared` or `crates/usque-engine/src/tunnel_host`
also run the connector tests and start a real connector inside the Engine's
sandbox. These commands need Go 1.27.5, use no credentials and register no
tunnel. The Rust test is ignored in the generic suite. See the
[connector guide](companions/cloudflared/README.md) for the license notice.

```shell
python -m unittest discover -s companions/cloudflared -p "test_*.py"
python companions/cloudflared/build.py test
python companions/cloudflared/build.py vet
python companions/cloudflared/build.py build
USQUE_TUNNEL_HOST_IMAGE="$PWD/companions/cloudflared/.build/usque-cloudflared" \
  cargo test --locked -p usque-engine --lib a_real_connector_starts -- --ignored
```

### Flutter and Dart

Analyzer settings live in `apps/usque_gui/analysis_options.yaml`.

```shell
cd apps/usque_gui
flutter pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test
flutter analyze --no-pub
flutter test --no-pub
```

Bitmap tests are tagged `golden` and have separate Windows x64 and Linux amd64
baselines: [custom-font rendering varies by host
platform](https://api.flutter.dev/flutter/flutter_test/matchesGoldenFile.html).
The command above runs all applicable tests on Windows. On other hosts, first
run `flutter test --no-pub --exclude-tags golden`. On Linux amd64, also run:

```shell
flutter test --no-pub --tags linux-golden
```

The Linux suite also has the `golden` tag, uses the real Linux UI branches with
a fake engine, and compares `test/goldens/linux/` with fixed test font fixtures.
It does not validate native GNOME/KDE, X11/Wayland, tray or networking behavior.
Linux arm64 golden validation is `not_run`; amd64 screenshots do not establish
equivalent rendering on another architecture.

Validate the Windows bitmap suite on Windows with
`flutter test --no-pub --tags golden`. CI requires the Ubuntu widget/Linux
golden job and the Windows golden job in `CI / gate`; neither replaces the
other. Keep exact pixel comparison with the pinned SDK, review every visual
diff, and never update baselines in CI. Regenerate existing Windows baselines
only on Windows. To regenerate just the Linux baselines on Linux amd64:

```shell
flutter test --no-pub test/linux_desktop_golden_test.dart --update-goldens
```

Linux preview changes additionally require a debug compile with the pinned SDK:

```shell
flutter build linux --debug --no-pub -t lib/main_preview.dart
```

Run this from `apps/usque_gui` after the Flutter checks above. The preview uses
an in-memory engine and does not establish native Linux VPN support or replace
Windows validation.

### Linux desktop and packages

Linux desktop changes require the Rust and Flutter sections above, both the
independent preview debug compile and the production compile below. Run the
Flutter command from `apps/usque_gui` with the verified SDK:

```shell
flutter build linux --release --no-pub -t lib/main.dart
```

From the repository root, compile the real sidecars and run the Linux package
contract fixtures. These commands do not install a package or change networking:

```shell
cargo build --release --locked -p usque-engine -p usque-agent -p usque-update
python -m unittest discover -s tool -p "test_linux_package.py" -v
```

Native Linux runner IPC tests use fake sockets and a fake child process; the
Proton verification policy test uses synthetic challenges and bounded malformed
inputs. The preferences fixture simulates a blocked disk and checks main-loop
responsiveness, coalescing, save failures and exit draining using temporary files.
After the production compile, build and run the fixtures below for the host
architecture:

```shell
cmake --build apps/usque_gui/build/linux/x64/release --target usque_linux_socket_test
apps/usque_gui/build/linux/x64/release/runner/usque_linux_socket_test
cmake --build apps/usque_gui/build/linux/x64/release --target usque_proton_verification_test
apps/usque_gui/build/linux/x64/release/runner/usque_proton_verification_test
cmake --build apps/usque_gui/build/linux/x64/release --target usque_proton_resource_test
apps/usque_gui/build/linux/x64/release/runner/usque_proton_resource_test
cmake --build apps/usque_gui/build/linux/x64/release --target usque_linux_preferences_test
apps/usque_gui/build/linux/x64/release/runner/usque_linux_preferences_test
cmake --build apps/usque_gui/build/linux/x64/release --target usque_linux_startup_io_test usque_nm_dns_fixture
apps/usque_gui/build/linux/x64/release/runner/usque_linux_startup_io_test
USQUE_NM_DNS_FIXTURE="$PWD/apps/usque_gui/build/linux/x64/release/runner/usque_nm_dns_fixture" \
  cargo test --locked -p usque-agent --lib private_network_manager_bus -- --ignored
```

The startup I/O fixture holds storage and socket workers for two seconds while
checking the GLib main loop, cancellation and descriptor cleanup. The DNS fixture
owns a private session D-Bus daemon and synthetic NetworkManager objects; it
checks the production busctl arguments and IPv4/IPv6 schemas without accessing
the system bus. The Rust test is ignored in the generic suite and must be run
explicitly with the compiled fixture above. It requires `dbus-daemon` and `busctl`.

Use the `arm64` directory on a native arm64 host. The exact test target is defined
in `apps/usque_gui/linux/runner/CMakeLists.txt`; no desktop session or VPN is
started by these fixtures.

Both native Ubuntu 22.04 builds in
[the Linux workflow](.github/workflows/linux.yml) must complete the package
helper for amd64/arm64, including ELF architecture, generic x86-64,
GLIBC/GLIBCXX limits and signed payload checks. Its build-only signing identity
is ephemeral and cannot pass the official release verifier. See
[Linux desktop](docs/LINUX_DESKTOP.md) for the package command and limits.
Keep Windows Rust/Flutter/golden and applicable Android gates; missing hosts are
`not_run`. Never install a package, start a TUN, or mutate Linux routes, firewall,
DNS or session proxy to exercise these workstation checks.

### Android Rust and Kotlin

First run the Android-target Rust check from the repository root. The helper
requires the pinned NDK and SDK CMake installation, uses locked dependencies,
and checks the arm64-v8a library without copying JNI output:

```powershell
& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy
```

Then run the Flutter configuration and Kotlin checks from the repository root:

```shell
cd apps/usque_gui
flutter pub get --enforce-lockfile
flutter build apk --debug --config-only --no-pub

cd android
./gradlew --no-daemon :app:ktlintCheck
./gradlew --no-daemon :app:testDebugUnitTest :app:lintDebug
```

On Windows, use `.\gradlew.bat` in place of `./gradlew`. The arm64 Rust check
does not establish three-ABI build coverage. Full JNI builds use the same
helper with `-CargoAction build -AbiFilter all`; generated `jniLibs` must not
be committed. Release APK builds require an explicit request and the ephemeral
build-only signing procedure in [Build](.github/workflows/build.yml), never
official signing material on a development host. Do not install a release APK
on a personal or shared device to validate it.

Release APKs compress native libraries for direct downloads. Android extracts
those libraries during installation, so APK bytes are not installed disk usage.
Verify compression, native-library hashes, extraction settings, ELF/ZIP alignment
and the build-only signer when comparing local packaging changes. Debug packaging
retains its existing behavior.

Kotlin compiler warnings and Android lint warnings are errors. ktlint is pinned through `org.jlleitschuh.gradle.ktlint` `15.0.1` and ktlint `1.8.0`.

### Python tooling

```shell
pip install ruff==0.16.0
ruff check tool
ruff format --check tool
python -m unittest discover -s tool -p "test_*.py" -v
```

CI also installs `tool/macos_dmg_requirements.lock` with
`--require-hashes --only-binary=:all:` for this suite. Without it, the macOS
disk-image `.DS_Store` round-trip test is skipped locally; report that skip as not run.

Security-rule suppressions such as `S603` or `S607` must be per-line and include a short reason. Do not add a global Ruff or Bandit suppression.

### PowerShell tooling

Every script in `tool/` must declare `[CmdletBinding()]`, call `Set-StrictMode -Version Latest`, and set `$ErrorActionPreference = 'Stop'`.

For release signing cleanup changes, also run:

```shell
pwsh -NoProfile -File tool/test_windows_release_signing.ps1
```

This executes the workflow's import and cleanup steps with inert certificate
doubles, including failed fingerprint, missing SignTool, and cleanup-error
paths. It never accesses a certificate store or real signing material.

```shell
Install-Module PSScriptAnalyzer -RequiredVersion 1.25.0 -Scope CurrentUser -Force
Invoke-ScriptAnalyzer -Path tool -Recurse -Settings tool/PSScriptAnalyzerSettings.psd1
Invoke-ScriptAnalyzer -Path tool -Recurse -IncludeRule PSUseCorrectCasing
```

Use `tool/check_source.ps1` or the CI tooling job for the real result. `Invoke-ScriptAnalyzer` does not always exit non-zero on findings.

### Protocol Buffers

```shell
buf lint
buf format --exit-code --diff
```

CI runs Buf's `FILE` breaking check against the PR target. Do not reuse field numbers or change the wire shape without a reviewed protocol migration and wire snapshot tests.

### GitHub Actions

```shell
go install github.com/rhysd/actionlint/cmd/actionlint@914e7df21a07ef503a81201c76d2b11c789d3fca
actionlint -no-color
```

Pin external Actions to a full commit SHA and put the human release in a trailing comment. PR workflows stay read-only and must not expose secrets to untrusted code.

### Windows Rust and MSI authoring

Do not run a plain `cargo build --release` in a fresh Windows shell. Use the helper so MSVC, Ninja, CMake, and libclang are set up.

With Visual Studio 18 Build Tools, CMake 3.22 cannot name the Visual Studio 18
generator, so BoringSSL needs the helper's Ninja environment. When editing
`tool/build_windows_rust_release.ps1`, preserve these invariants:

- call the selected `vcvars*.bat` without `-arch` or `-host_arch`;
- retain PATH normalization, Ninja selection, and loadable `libclang.dll`
  discovery;
- retain imported MSVC/Windows SDK include forwarding for vendored
  `boring-sys` bindgen.

A cached binding is not clean-shell evidence. After a failed configure, clean
only `boring-sys` for the affected profile/target; never delete the whole
`target` tree.

Run the applicable checks and release build through the helper:

```powershell
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2
```

For MSI or installer-bundle work, restore the pinned .NET tool and follow the multilingual CI fixture build. Table, transform, bundle extraction, detach/reattach, and ICE validation are safe; running the bundle or installing the MSI is not.

Native setup and uninstall design tokens live in
`packaging/windows/setup/tokens.json`. Regenerate the checked-in C++ and Rust
projections with `python tool/generate_windows_setup_tokens.py`; the Python
suite rejects stale projections and values that differ from the Flutter theme.

The native setup window has its own compile-only gate. Run this for `x64-v2`
and `arm64` with the corresponding Visual Studio C++ tools. The helper downloads
only the exact hash-locked WiX 5.0.2 SDK libraries and generates the shared
localization header. `-Test` runs only inert state/child-process tests on a
matching host architecture; a cross-architecture test is recorded as `not_run`.

```powershell
& ./tool/build_windows_bootstrapper.ps1 -Variant x64-v2 -OutputDirectory target/bootstrapper-x64-v2 -Test
& ./tool/build_windows_bootstrapper.ps1 -Variant arm64 -OutputDirectory target/bootstrapper-arm64 -Test
```

Pass `-PythonPath` when Python 3.10+ is not on PATH. To inspect only simulated
pages, add `-Preview` and open the separate `usque-setup-preview.exe`; it cannot
enter Burn or execute installation actions, even without command-line flags.
For the Rust uninstall preview, initialize the native environment through the
Windows Rust helper, then use `cargo build --locked --release --target
x86_64-pc-windows-msvc -p usque-uninstall --features preview --bin
usque-uninstall-preview`. The preview binary is not enabled by default or
included in the application payload. Never substitute the real installed
uninstaller for a preview.

The complete inert MSI matrix can be run using the same helper as CI. Use a new
empty output directory per run; none of its MSI/EXE artifacts are executed.

```powershell
& ./tool/test_windows_installer_authoring.ps1 -Variant x64-v2 -BootstrapperPath target/bootstrapper-x64-v2/usque-setup.exe -OutputDirectory target/installer-authoring-x64-v2
& ./tool/test_windows_installer_authoring.ps1 -Variant arm64 -BootstrapperPath target/bootstrapper-arm64/usque-setup.exe -OutputDirectory target/installer-authoring-arm64
```

An explicitly inert matching-architecture PE can test the authoring when a
native compiler is unavailable, but it does not establish that the actual
bootstrapper compiled or ran. Report that distinction. The helper includes all
language/ICE, transform, bundle, quiet-launcher, argument, replacement and
temporary Burn-signing tests below; it does not install a product or access
official signing material.

Run ICE validation inside the culture loop for every MSI in both architecture
sets. `tool/test_windows_msi_localization.ps1 -MsiPath <Japanese fixture MSI>`
checks a valid package and then proves ICE03 rejects the malformed localized
format string on a temporary copy. Do not suppress validation diagnostics or
substitute validation of only the final culture for the complete language set.

Run `tool/test_windows_burn_engine.ps1 -BundlePath <inert fixture bundle>` for
both architectures. It signs only temporary engine/bundle copies with a fresh
non-exportable test identity in `CurrentUser\My`, never a trust store, and
removes that identity and its key afterward. It checks byte-identical signed
engine recovery, tamper/wrong-pin rejection, malformed headers, and read-only
inputs. The test never executes a bundle or installs an MSI. Raw `wix burn
detach` is for the pre-signing step: verifying an engine from an already signed
bundle requires restoring the PE signature/checksum fields as Burn itself does.

For quiet-uninstall changes, run `pwsh -NoProfile -File
tool/test_windows_quiet_uninstall.ps1` and the same test script with Windows
PowerShell 5.1. These use inert process/registry doubles and a harmless child
process to check completion, exit codes, copy locking, and launcher encoding.
They do not run an MSI or uninstall a product.

For MSI argument changes, run `pwsh -NoProfile -File
tool/test_windows_wix_arguments.ps1` with `-Variant x64-v2` and `-Variant arm64`.
It compiles inert MSIs from the real authoring in Legacy, Standard, and Windows
argument-passing modes and checks their Registry tables. CI runs this gate for
both architectures. Pass only the Base64 quiet-launcher script through WiX
`-define`; the quoted executable prefix belongs in the WXS source.

### Windows Flutter and runner

For Flutter or Windows-runner changes, run the Windows Rust gates above and
the complete sequence below on Windows with the pinned Flutter SDK. For release
candidates reusing the reviewed engine (v0.3.5 and later), first restore the
reviewed engine to `target/release-engine/engine-x64` using
`tool/flutter_windows_release_engine.py restore` with the current commit. Other
source builds use the following source-build section. Do not substitute a
build-only command for format, analysis, and tests:

```powershell
Set-Location apps/usque_gui
$engineRoot = (Resolve-Path ../../target/release-engine/engine-x64).Path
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

For Windows Proton verification runner changes, additionally build and run its
pure native policy fixture after the complete sequence above. From the
repository root:

Use the same CMake executable reported by Flutter's verbose Windows build, and
put its directory on PATH for the fixture commands. With Visual Studio 2026,
the global Android SDK CMake 3.22 cannot load the Visual Studio 18 generator;
Flutter selects Visual Studio's bundled CMake instead.

```powershell
cmake --build apps/usque_gui/build/windows/x64 --config Release --target usque_proton_verification_test
& ./apps/usque_gui/build/windows/x64/tests/Release/usque_proton_verification_test.exe
cmake --build apps/usque_gui/build/windows/x64 --config Release --target usque_proton_webview_test
& ./apps/usque_gui/build/windows/x64/tests/Release/usque_proton_webview_test.exe
```

Use the `arm64` directory for a Windows arm64 build. This fixture tests synthetic
handoff/message parsing, challenge binding and bounds; it does not open a
WebView, authenticate an account or establish VPN behavior. It supplements the
complete platform gates above.

The separate `usque_proton_webview_test` requires the installed Evergreen
WebView2 runtime. It exercises the production verification session with a real
cross-origin iframe at `verify-api.proton.me`, intercepting all requests with
synthetic HTTPS documents. It checks automatic closure, a queued result followed
by window closure, wrong origins and mismatched challenges without contacting
Proton, submitting a puzzle or starting a VPN. An unavailable runtime is a failed
or `not_run` check, never a pass.

Keep Dart symbols outside the installable payload and archive them with the exact
source and binary identity as described in [Flutter release symbols](docs/FLUTTER_SYMBOLS.md).
Run `--analyze-size` separately from `--split-debug-info`.

The plugin-junction helper is part of the checked-in Windows build sequence.
Application assembly and binary inspection are defined in
[Build](.github/workflows/build.yml). This is compile-only validation: it does
not install an MSI, launch VPN mode, or demonstrate cleanup or leak behavior.
Create a local validation MSI only when explicitly requested and only after
fresh Rust and Flutter artifacts pass their applicable checks. Follow the
requirements in [Local validation packages](#local-validation-packages).

### Windows Flutter engine source build

For Windows engine recipe, patch, helper, or integration changes, run the
applicable Python, PowerShell, workflow-policy and documentation checks, the
standalone timer fixture below, and the complete Windows Rust and Flutter gates.
From the repository root, build and run the full native x64 engine tests:

```powershell
python tool/flutter_windows_engine.py verify-framework <resolved-pinned-flutter-sdk>
& ./tool/build_flutter_windows_engine.ps1 -Architecture x64 -Jobs 2 -RunTests
```

Replace the SDK placeholder with the pinned SDK resolved as described above.
The helper uses a fresh owned `target/flutter-engine` directory, downloads the
pinned dependencies, verifies and applies the checked-in patches, then runs GN,
Ninja and the full engine test driver. It does not modify the shared SDK or run
an application. See [prerequisites and provenance](docs/FLUTTER_WINDOWS_TIMER.md#windows-engine-integration).
Use `-Phase Prepare` and then `-Phase Build` to separate dependency preparation
from compilation. A changed recipe requires a fresh directory. Pass `-Python`,
`-WindowsSdkRoot`, or `-VisualStudioDirectory` for verified local prerequisites;
these overrides do not install or reconfigure the system.

For repeated local builds of the same recipe, retain that owned directory and
run `-Phase Build` with the same architecture, Python executable, prerequisite
paths and test requirements. Ninja can reuse its outputs; do not recreate the
directory or repeat dependency preparation for ordinary application changes.

Compile-only PR builds can reuse the complete attested engine dependency from
[the engine workflow](.github/workflows/flutter-engine.yml). Its exact reuse key
covers the recipe, patches, build/packaging tools and regression/producer code.
Missing or expired dependencies fall back to fresh source builds; integrity or
provenance failures fail explicitly. Compatible releases (v0.3.5 and later) may reuse their separately
reviewed, pinned source-built producer only through the release compatibility
check; untrusted or mismatched inputs fail without a build fallback. Package
completeness, trust, retention and bootstrap behavior are
described in [engine reuse](docs/FLUTTER_WINDOWS_TIMER.md#engine-reuse).
Engine packaging changes require the same checks as engine integration changes,
including these deterministic package tests:

```shell
python -m unittest discover -s tool -p "test_flutter_windows_engine_package.py" -v
```

Plan at least 40 GiB of free space for a fresh source build with x64 engine tests.
The Windows workflows use `create-build-directory` in
`tool/flutter_windows_engine.py` to select a sufficiently large volume under
`RUNNER_TEMP` or `LOCALAPPDATA`. They export the fresh owned directory as
`USQUE_FLUTTER_ENGINE_ROOT` for all later engine inputs. Insufficient capacity is
an explicit preparation failure; no global tool directories are removed.

For ARM64, build with `-Architecture arm64` and use `host_release_arm64` for
both Flutter local-engine arguments and `engine-build-arm64.json` for staging.
Cross compilation does not run ARM64 tests. The full engine test configuration
requires native x64 Windows; ARM64 application fixtures run on the native ARM64
CI runner. Report the two results separately. A recipe or successful compile
does not replace the isolated actual-GUI visibility comparison required to
establish that the reported CPU regression is repaired.

### Flutter Windows timer regression fixture

For changes to the retained Flutter timer patch or its reproduction tooling, run
the applicable Python, PowerShell and documentation checks above, plus this inert
native fixture from the repository root:

```powershell
& ./tool/test_flutter_windows_timer.ps1
```

Pass `-Python` with a verified Python 3.10+ executable if `python` is not available.
The helper selects the x64 MSVC environment through `vswhere`, verifies the frozen
upstream sources, applies the retained patch only in a fresh `target/` directory,
and compiles and runs the bounded timer regressions. It neither accesses a shared
Flutter SDK nor rebuilds the application engine. See the
[candidate record](docs/FLUTTER_WINDOWS_TIMER.md) for provenance and integration
limits. Application or toolchain integration also requires the complete
Windows Rust, Flutter and runner checks above.

### Local validation packages

Create a local validation MSI only when explicitly requested, after fresh Rust
and Flutter release artifacts from the same working tree pass all applicable
checks. Pass the current SemVer shared by `Cargo.toml` and
`apps/usque_gui/pubspec.yaml`; `tool/build_windows_local_validation.ps1`
otherwise copies whatever artifacts already exist.

The local packaging script temporarily creates and trusts a self-signed
identity. It may require approved certificate-store access and removes its key
and trust entries afterward. Never install, publish, or rename its output to
look official. Keep the custom installer UI; do not replace it with stock
`WixUI_InstallDir`.

Release APK builds also require an explicit request. Use
`tool/build_android_rust.ps1` for JNI builds and the ephemeral build-only
signing procedure in [Build](.github/workflows/build.yml), never official
signing material locally. Do not commit generated `jniLibs`. Before delivery,
verify ABI contents, absence of `kernel_blob.bin` and Vulkan validation layers,
and the signing-certificate identity.

Official packages come only from the approved tag workflow and exact staged
candidate. Local artifacts cannot replace a failed job. Accessing signing
secrets, moving release tags, publishing releases, or uploading artifacts
requires an explicit request and satisfied approval gates. See
[docs/CODE_SIGNING.md](docs/CODE_SIGNING.md) and
[docs/RELEASE.md](docs/RELEASE.md).

### Go oracle snapshot

```shell
cd oracle/go
go mod verify
go test ./...
cd ../..
python tool/verify_oracle_archive.py
```

Do not bump `oracle/go/go.mod`, `go.sum`, or archived source in a routine dependency PR. Oracle-only vulnerabilities are reported separately and are not a reason to edit the freeze.

## Dependency changes

- Keep new dependencies small and compatible with every declared target.
- Commit the matching lockfiles.
- For Gradle, also update verification metadata on purpose:

```shell
cd apps/usque_gui/android
./gradlew --no-daemon :app:dependencies --write-locks
./gradlew --no-daemon --write-verification-metadata sha256 help
```

- Review every new artifact and checksum. CI and release jobs must not generate lock or verification metadata.
- Dependabot PRs get the same review and checks as any other PR.
- A temporary vulnerability exception must name the advisory, say why it is not exploitable right now, and include an expiry date.

## Change-specific acceptance

- Protocol changes need unit/property tests and a Go-oracle fixture.
- Parsers and frame codecs need malformed-input tests. Externally reachable parsers need fuzz coverage.
- TUN, route, DNS, WFP/firewall, system-proxy, sleep/wake, update, installer, and uninstall changes need cleanup and leak-prevention tests in an isolated environment.
- New logs and diagnostics must be checked for secrets, tokens, keys, licenses, pins, device identifiers, and sensitive addresses.
- UI changes should keep English and Simplified Chinese, light and dark themes, and keyboard focus working. Screen readers, 200% scaling, and Android TV D-pad apply when the change can affect those paths.
- Use Lucide icons, not emoji, as interface icons.
- Keep application UI in native Flutter widgets. An isolated native WebView is
  permitted only for the official Proton human-verification page and its
  challenge-bound result bridge; do not use it for account passwords or other
  application UI. Do not add an insecure TLS toggle, automatic telemetry, or
  automatic diagnostic upload.

## Quality policy

- Do not add blanket lint baselines, repo-wide suppressions, auto-fix CI jobs, or generated snapshots that hide new findings.
- Do not reformat `oracle/`, `third_party/`, or generated sources as part of unrelated work.
- Do not introduce Detekt, mypy, clang-format, or another runner just to duplicate existing checks.
