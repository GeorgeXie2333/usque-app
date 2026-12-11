---
name: usque-app-platform-packaging
description: Build and verify usque-app platform packages or sidecars using the checkout's platform-specific helpers and release contracts.
---

# Platform packaging checks

Read the relevant sections of `CONTRIBUTING.md` in the usque-app checkout. Resolve toolchain pins from the manifests and workflows. For package versions, read the current `Cargo.toml` and `apps/usque_gui/pubspec.yaml`.

- **Linux** — Follow **Linux desktop and packages**. Run the production Flutter build in `apps/usque_gui`. Return to the repository root for the Rust sidecars, package contract tests and native fixtures. `docs/LINUX_DESKTOP.md` describes package verification.
- **Windows** — Follow **Windows Rust and MSI authoring** with `tool/build_windows_rust_release.ps1`. Flutter and runner changes also require **Windows Flutter and runner**. MSI table and ICE checks can run on a workstation.
- **Android** — Follow **Android Rust and Kotlin**. The JNI helper `tool/build_android_rust.ps1` enforces the NDK and CMake pins. Run Flutter configuration from `apps/usque_gui` and Gradle checks from `apps/usque_gui/android`. Keep generated `jniLibs` out of commits.
- **macOS** — On a Darwin host, use **Build one architecture** and **Validation** in `docs/MACOS_DEVELOPMENT_PACKAGING.md` for the requested architecture.

Local validation MSIs and release APK builds require an explicit request and the procedure under **Local validation packages**. Use the prescribed temporary signing identity. Official packages follow `docs/CODE_SIGNING.md` and `docs/RELEASE.md`.
