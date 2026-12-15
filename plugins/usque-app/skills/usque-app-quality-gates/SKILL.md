---
name: usque-app-quality-gates
description: Select and run the checks required for a usque-app diff using the contribution matrix in the active checkout.
---

# Choose checks for a change

Review the files changed against the PR base, including any pending local edits. Run every applicable section of the checkout's `CONTRIBUTING.md` with its specified working directory and pinned tools. [Required checks by change scope](https://github.com/GeorgeXie2333/usque-app/blob/dev/CONTRIBUTING.md#required-checks-by-change-scope)

- For Flutter or Windows runner changes, run the Windows Rust gates from **Windows Rust and MSI authoring** and the full **Windows Flutter and runner** sequence through the release build and staged engine DLL verification. On Linux, apply the host-specific widget, golden and preview checks in the matrix. [Windows Flutter and runner](https://github.com/GeorgeXie2333/usque-app/blob/dev/CONTRIBUTING.md#windows-flutter-and-runner)
- For documentation, start with **Markdown-only changes**. Release-note template edits also require the renderer tests in that section.
- `tool/check_source.ps1` collects static checks. Include the applicable tests and platform builds as separate results.

Record exact commands, results and unavailable checks in the PR. Use `not_run` for validation that required an unavailable host or isolated environment.
