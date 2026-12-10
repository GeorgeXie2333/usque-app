---
name: usque-platform-packaging
description: Build and contract-test Usque platform packages (Linux sidecars, Android Rust/JNI helpers, macOS package.py, Windows Rust helpers) without installing packages or committing secrets or jniLibs.
---

# Usque platform packaging (no live installs)

Use this skill when changing packaging, sidecars, installers, or release contracts. Compile and run contract fixtures; do not install the resulting packages on a personal machine.

## Shared rules

- Do not commit `local.properties`, signing material, generated JNI libraries, build directories, logs, diagnostics, or release artifacts.
- Official signing rules: `docs/CODE_SIGNING.md`.
- Prefer `--locked` Cargo and Flutter `--enforce-lockfile` / `--no-pub` after a verified SDK.
- Leave `oracle/go` alone unless interoperability work explicitly requires it.

## Linux desktop packages

From the repository root, after Flutter production compile from `apps/usque_gui`:

```shell
flutter build linux --release --no-pub -t lib/main.dart
cargo build --release --locked -p usque-engine -p usque-agent -p usque-update
python -m unittest discover -s tool -p "test_linux_package.py" -v
```

These commands do **not** install a package or change networking. See `docs/LINUX_DESKTOP.md` for package command limits.

## Android

Rust Clippy (no JNI copy):

```powershell
& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy
```

Full JNI build uses `-CargoAction build` (optionally `-AbiFilter all`). **Do not commit** generated `jniLibs`.

Then from `apps/usque_gui`:

```shell
flutter build apk --debug --config-only --no-pub
```

And from `apps/usque_gui/android`:

```shell
./gradlew --no-daemon :app:ktlintCheck
./gradlew --no-daemon :app:testDebugUnitTest :app:lintDebug
```

Do not install a release APK on a personal or shared device. Device/VPN lifecycle needs `usque-android-device`.

## macOS

On Darwin hosts:

```shell
python3 tool/macos_package.py build --arch arm64
python3 tool/macos_package.py build --arch x86_64
```

Follow `docs/MACOS_DEVELOPMENT_PACKAGING.md` and release signing docs. Do not treat a local unsigned build as a release artifact.

## Windows

Use the helpers; do not run plain `cargo build --release` in a fresh shell:

```powershell
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction build
```

MSI table/ICE checks are safe. Do **not** install a generated MSI or run `usque-update.exe` upgrades on a workstation. Uninstall dry-runs must not target a live ProductCode.

## Shipping binaries (context)

| Binary | Role | Safe flags |
| --- | --- | --- |
| `usque-engine` | MASQUE control plane / sidecar | `--config`, `--validate-only` |
| `usque-agent` | Privileged platform agent | `--validate-only` |
| `usque-update` | Installer/updater helper | prefer `--verify-only` over `--install` on workstations |
| `usque-uninstall` | Windows uninstall | `--dry-run` without a live ProductCode |

## Release metadata

- Workspace version lives in root `Cargo.toml` (`0.3.5` as of this plugin).
- Flutter app version: `apps/usque_gui/pubspec.yaml`.
- Configuration schema advances are one-way; see `docs/INSTALLATION.md` compatibility notes.
- Release process: `docs/RELEASE.md`.

## Authoritative docs

- `CONTRIBUTING.md`
- `docs/LINUX_DESKTOP.md`
- `docs/MACOS_DEVELOPMENT_PACKAGING.md`
- `docs/INSTALLATION.md`
- `docs/RELEASE.md`
- `docs/CODE_SIGNING.md`
