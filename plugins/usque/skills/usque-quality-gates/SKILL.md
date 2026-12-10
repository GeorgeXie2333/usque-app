---
name: usque-quality-gates
description: Choose and run Usque change-scoped format, lint, and test gates from CONTRIBUTING.md (Cargo, Flutter, Ruff, Buf, actionlint, repository policy) and record not_run accurately.
---

# Usque quality gates

Use this skill when deciding which checks a change needs before a pull request. Prefer the smallest set that covers the touched languages, then widen only when the diff crosses crates, UI, packaging, or workflows.

## Always-safe repository policy

From the repository root:

```shell
python tool/check_repository_policy.py
git diff --check
```

Markdown-only documentation changes can stop here after a careful link review. The policy checker validates community files, UTF-8, placeholders, local Markdown links, and full-SHA Actions pins.

## Aggregate static checks

```shell
pwsh -NoProfile -File tool/check_source.ps1
```

Collects format and static checks without rewriting files. Does **not** replace Rust/Flutter/Kotlin/Python/Go tests, Android Rust Clippy, or platform builds. On Windows, initialize the native environment with the Windows Rust helper in the same PowerShell session first.

## Rust

```shell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
```

- Every host runs `cargo fmt --all --check`.
- On Windows, use `tool/build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy` / `test` instead of plain Cargo in a fresh shell.
- OpenVPN-touching changes also need:

```shell
python tool/check_openvpn_sources.py
cargo clippy -p usque-openvpn --all-targets --features interop-test --locked -- -D warnings
cargo test -p usque-openvpn --features interop-test --locked
```

- Every `unsafe` block needs a `// SAFETY:` comment; public unsafe APIs need a rustdoc `# Safety` section.

## Flutter / Dart

From `apps/usque_gui` with the verified SDK:

```shell
flutter pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test
flutter analyze --no-pub
flutter test --no-pub
```

- Non-Windows hosts: `flutter test --no-pub --exclude-tags golden`
- Linux amd64: also `flutter test --no-pub --tags linux-golden`
- Windows goldens: `flutter test --no-pub --tags golden` on Windows only
- Never update baselines in CI. Regenerate Windows baselines only on Windows; Linux baselines only on Linux amd64 via `test/linux_desktop_golden_test.dart --update-goldens`.

Linux preview compile after Flutter UI changes:

```shell
flutter build linux --debug --no-pub -t lib/main_preview.dart
```

## Python tooling

```shell
ruff check tool
ruff format --check tool
python -m unittest discover -s tool -p "test_*.py" -v
```

## Protobuf and Actions

```shell
buf lint
buf format --exit-code --diff
actionlint -no-color
```

## Linux wrapper shortcuts

When on Linux/WSL, `bash tool/dev.sh check {rust|flutter|android|python|static|all}` runs the matching CONTRIBUTING scopes.

## Pull request recording

Fill `.github/PULL_REQUEST_TEMPLATE.md`:

- Platforms, outputs, and security/privileged-state impact.
- Exact commands run and their results.
- Isolated validation status: `passed` / `failed` / `not_run` / `N/A`.
- List anything not tested. Missing isolated evidence is never a pass.
- Conventional Commit PR title, for example `fix(android): reconnect HTTP proxy after network change`.

## Authoritative docs

- `CONTRIBUTING.md`
- `.github/PULL_REQUEST_TEMPLATE.md`
- `docs/RELIABILITY_TESTING.md`
