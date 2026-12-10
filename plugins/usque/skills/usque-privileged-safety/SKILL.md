---
name: usque-privileged-safety
description: Keep Usque agent work off privileged VPN, installer, uninstall, and recovery commands on normal machines; use validate-only/dry-run alternatives and isolated labels when required.
---

# Usque privileged-network and installer safety

Use this skill whenever a task mentions VPN/TUN, Wintun, WFP, routes, system DNS/proxy, MSI/APK install, update, uninstall, kill-switch recovery, or `--purge-user-data`. Default to refusing those actions on a normal development machine.

## Forbidden on a normal workstation

Do **not**:

- Install a generated MSI or use `usque-update` to start an upgrade.
- Run `usque-uninstall` against a live ProductCode.
- Start Windows VPN mode or create a TUN/Wintun session.
- Apply WFP filters, routes, interface DNS, or system-proxy changes.
- Run `usque-agent --recover-state`, `--emergency-remove-kill-switch`, or the engine `--purge-user-data` just to test a build.
- Install or exercise a release APK on a personal or shared Android device.
- Invoke `usque-reliability-runner`, provision its protected labels, or set `USQUE_ISOLATED_SNAPSHOT_VM=1` as a workstation workaround.
- Mutate Linux package/TUN/firewall/DNS/session-proxy state outside an isolated snapshot VM.

A label or environment variable alone is not proof of isolation.

## Safe workstation alternatives

These are allowed on a development machine:

- SOCKS5 and HTTP loopback tests
- Compile-only builds
- MSI table/ICE checks
- `usque-agent --validate-only` (also accepted as `--validate_only` where clap defines it)
- `usque-uninstall --dry-run` **without** a live ProductCode
- Linux package contract unit tests that do not install packages
- Flutter preview (`bash tool/dev.sh preview`) with the fake engine

Examples:

```shell
# Privileged agent config check only — no service mutation
usque-agent --validate-only

# Windows uninstall dry-run without a live ProductCode
usque-uninstall --dry-run

# Engine config validation without starting the control plane session
usque-engine --config /path/to/config --validate-only
```

## Isolated environments (when the change requires them)

| Label | Purpose |
| --- | --- |
| `usque-snapshot-vm` | Windows install/upgrade/connected uninstall, crash recovery, Wintun lifecycle |
| `usque-linux-snapshot-vm` | Linux package install/upgrade/removal, TUN, nftables, DNS, multi-user ownership |
| `usque-android-device` | Dedicated device/emulator for Doze, Always-on, Lockdown, reboot, TV lifecycle |
| `usque-network-observer` | Externally observed IPv4/IPv6/DNS/Kill Switch/route/endpoint leak behavior |
| `usque-performance-lab` | Controlled repeated resource and performance sampling |

Windows destructive tests additionally need a snapshot and independent management channel. Detailed contracts live in `docs/RELIABILITY_TESTING.md`.

## Secrets and disclosure

Never put WARP Secrets, tokens, keys, licenses, pins, device IDs, diagnostic bundles, or signing material in Issues, PRs, commits, logs, or skill output. Report vulnerabilities privately per `SECURITY.md`. Do not add WebView UI (except the existing Proton challenge path), insecure TLS toggles, automatic telemetry, or automatic diagnostic upload.

## Pull request honesty

If privileged networking or installer paths changed and isolated tests were not run, say so. Status must be `not_run` with the exact candidate and environment named. Protected-runner reports are supplemental and do not gate publication; they never waive deterministic checks, compile-only gates, or release approvals.

## Authoritative docs

- `CONTRIBUTING.md` (Development machines)
- `SECURITY.md`
- `docs/INSTALLATION.md`
- `docs/RELIABILITY_TESTING.md`
- `docs/CODE_SIGNING.md`
