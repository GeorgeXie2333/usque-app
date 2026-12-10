---
name: usque-dev-loop
description: Run the Linux/WSL Usque developer loop with bash tool/dev.sh — doctor, scoped checks, fake-engine UI preview, and build-preview — without touching VPN, credentials, or installers.
---

# Usque Linux/WSL developer loop

Use this skill when editing Usque on Linux or WSL. Prefer the wrapper over ad-hoc Flutter/Cargo invocations so the pinned SDK and CONTRIBUTING scopes stay consistent.

## Preconditions

- Work from the repository root.
- Create ignored `apps/usque_gui/android/local.properties` with absolute Linux paths:

```properties
flutter.sdk=/absolute/path/to/flutter
sdk.dir=/absolute/path/to/android-sdk
```

- Optional ignored `.toolchains/env.sh` may load local `JAVA_HOME`, `ANDROID_SDK_ROOT`, and cache paths.
- Pin expectations: Rust `1.97.1` with `--locked`, Flutter `3.44.7` (full commit from CI). Verify with `flutter --version` against `.github/workflows/ci.yml`.

## First command

```shell
bash tool/dev.sh doctor
```

Resolves Flutter from `local.properties`, rejects version/revision mismatches, and rejects Windows executables on mounted drives.

## Safe daily loop

```shell
bash tool/dev.sh check rust
bash tool/dev.sh check flutter
bash tool/dev.sh check android
bash tool/dev.sh check python
bash tool/dev.sh check static
bash tool/dev.sh check all
```

- Scopes map to the commands in `CONTRIBUTING.md`.
- `check flutter` runs widget tests with `--exclude-tags golden`, then Linux amd64 `--tags linux-golden`. Other architectures record Linux goldens as `not_run`.
- `check static` includes `tool/check_source.ps1`, `python tool/check_repository_policy.py`, actionlint, and whitespace checks. It does not replace tests or platform builds.
- Failed commands stop the selected scope and preserve exit status.

## UI preview (fake engine)

```shell
bash tool/dev.sh preview
bash tool/dev.sh build-preview
```

- Entry point: `apps/usque_gui/lib/main_preview.dart` (Linux debug only).
- Simulated engine: no native transport, account registration, VPN session, proxy listeners, or route/DNS/firewall/system-proxy changes.
- Preferences stay in-process. Preview results do **not** validate real networking, credentials, permissions, cleanup, or updates.
- Production target remains `lib/main.dart` with the real Rust engine.

## Editing helper

```shell
bash tool/dev.sh edit apps/usque_gui/lib/main_preview.dart
```

Opens Neovim with `tool/neovim.lua`. Rust Analyzer is invoked with `--locked`.

## README artwork

```shell
bash tool/dev.sh readme-assets
```

Linux amd64 only. Uses fixture data and a fake engine; inspect every changed image under `assets/branding/` and `assets/screenshots/` before committing.

## Do not substitute

- Linux passes do not replace Windows Rust/Flutter/golden jobs.
- Do not regenerate Windows golden baselines on Linux.
- Do not install packages, start TUN/VPN, or run recovery commands from this loop.
- Record unavailable checks as `not_run` in the pull request; never claim they passed.

## Authoritative docs

- `CONTRIBUTING.md`
- `docs/LINUX_DEVELOPMENT.md`
- `docs/LINUX_DESKTOP.md`
