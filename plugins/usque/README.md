# Usque agent skills

Agent-agnostic skills for developing Usque safely. The generic marketplace entry lives at `.agents/plugins/marketplace.json` and points at this plugin directory.

Skills cover:

- Linux/WSL developer loop via `bash tool/dev.sh`
- Change-scoped format, lint, and test gates from `CONTRIBUTING.md`
- Privileged networking, installer, and recovery caution
- Platform packaging checks that stay off live installs

Install through your agent's marketplace support. Claude Code and Codex plugins ship beside the skills; this repository does not ship an MCP server.
