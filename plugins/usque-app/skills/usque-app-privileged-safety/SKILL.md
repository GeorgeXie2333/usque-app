---
name: usque-app-privileged-safety
description: Choose safe verification for usque-app networking, installer, updater, uninstall or recovery changes on the available host.
---

# Verify privileged changes

Read **Development machines** in the checkout's `CONTRIBUTING.md` before selecting a check. On a development workstation, use compile-only builds, deterministic fixtures, loopback proxy tests, or MSI table and ICE checks as appropriate.

For an engine configuration check, replace `./test-config.json` below with the path to an existing test fixture. For the platform agent, use `usque-agent --validate-only`.

```shell
usque-engine --config ./test-config.json --validate-only
```

For a Windows uninstall command preview, supply the synthetic all-zero ProductCode explicitly. Omitting it makes the dry run look up the installed product.

```powershell
usque-uninstall --dry-run --product-code '{00000000-0000-0000-0000-000000000000}'
```

Reserve live VPN/TUN sessions, firewall, route, DNS or system-proxy changes, package installation, upgrades, uninstalls, and recovery or purge exercises for the environments specified in `CONTRIBUTING.md` and `docs/RELIABILITY_TESTING.md`. Windows and Linux destructive tests require a snapshot and an independent management channel. Android lifecycle tests require a dedicated device or isolated emulator.

Record unavailable isolated checks as `not_run`. Protected-runner evidence is supplemental. Follow `SECURITY.md` for private reporting and keep raw captures, credentials and diagnostic bundles out of public PRs.
