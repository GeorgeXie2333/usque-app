# Usque App developer skills

The `usque-app` plugin provides four skills for contributors to `GeorgeXie2333/usque-app`.
Open the application checkout when using a skill. Repository paths in the instructions refer to that checkout.

## Install

Register the marketplace from the `dev` branch, then install `usque-app@usque-app`.

### Codex

```shell
codex plugin marketplace add GeorgeXie2333/usque-app --ref dev
codex plugin add usque-app@usque-app
```

### Claude Code

```shell
claude plugin marketplace add 'GeorgeXie2333/usque-app#dev'
claude plugin install usque-app@usque-app
```

To test a pull request before it reaches `dev`, open its checkout in a fresh CLI configuration.
Run `codex plugin marketplace add ./` or `claude plugin marketplace add ./` from the repository
root, then use the corresponding install command above.

## Skills

- [usque-app-dev-loop](skills/usque-app-dev-loop/SKILL.md) runs Linux/WSL checks and previews the UI with the fake engine.
- [usque-app-quality-gates](skills/usque-app-quality-gates/SKILL.md) selects the checks required for a particular diff.
- [usque-app-privileged-safety](skills/usque-app-privileged-safety/SKILL.md) identifies workstation-safe checks and the environments needed for live operations.
- [usque-app-platform-packaging](skills/usque-app-platform-packaging/SKILL.md) locates the platform build and package verification procedures.
