---
name: usque-app-dev-loop
description: Use the usque-app Linux or WSL developer helper to check a change, preview the Flutter UI, or regenerate README artwork.
---

# Linux and WSL development

From the usque-app checkout, follow `docs/LINUX_DEVELOPMENT.md` to configure native Linux tool paths in `apps/usque_gui/android/local.properties`. Run `bash tool/dev.sh doctor` from the repository root to verify the SDK and tools.

Choose the scope for your change. For example, `bash tool/dev.sh check flutter` runs the Flutter checks. See `CONTRIBUTING.md` for the full set required across platforms.

- Use `bash tool/dev.sh preview` for an interactive Flutter preview, or `bash tool/dev.sh build-preview` on a headless host. Both use the fake engine.
- For README artwork, use `bash tool/dev.sh readme-assets` on Linux amd64 and inspect the resulting image changes.
- Record the host and checks you ran. Windows goldens and native VPN behavior require their own validation.
