from __future__ import annotations

import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from check_repository_policy import (
    validate_action_pins,
    validate_markdown,
    validate_pr_title,
)


class PullRequestTitleTests(unittest.TestCase):
    def test_accepts_conventional_title(self) -> None:
        self.assertEqual([], validate_pr_title("fix(android): reconnect HTTP proxy"))

    def test_accepts_dependabot_title(self) -> None:
        self.assertEqual([], validate_pr_title("deps(actions): bump actions/checkout"))

    def test_rejects_unstructured_and_draft_titles(self) -> None:
        self.assertTrue(validate_pr_title("Reconnect the proxy"))
        self.assertTrue(validate_pr_title("WIP: fix(android): reconnect proxy"))


class RepositoryPolicyTests(unittest.TestCase):
    def test_root_scratch_is_skipped_only_when_git_confirms_it_is_ignored(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".gitignore").write_text("/tmp/\n", encoding="utf-8")  # noqa: S108 -- Git rule
            for source in ("tmp/old-build/README.md", "docs/tmp/README.md"):
                path = root / source
                path.parent.mkdir(parents=True)
                path.write_text("[invalid](missing.txt)", encoding="utf-8")
            self.assertEqual(len(validate_markdown(root)), 2)
            (root / ".git").mkdir()
            with (
                patch("check_repository_policy.shutil.which", return_value="git"),
                patch("check_repository_policy.subprocess.run") as run,
            ):
                run.return_value = subprocess.CompletedProcess([], 0, stdout=b"")
                errors = validate_markdown(root)
                self.assertEqual(len(errors), 1)
                self.assertTrue(errors[0].startswith("docs/tmp/README.md:"))
                for code, output in ((1, b""), (0, b"tmp/old-build/README.md\x00")):
                    run.return_value = subprocess.CompletedProcess([], code, stdout=output)
                    self.assertEqual(len(validate_markdown(root)), 2)
                run.side_effect = OSError()
                self.assertEqual(len(validate_markdown(root)), 2)

    def test_link_targets_still_include_generated_files_but_not_git_metadata(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("target/file.txt", ".git/file.txt"):
                path = root / name
                path.parent.mkdir()
                path.touch()
            (root / "README.md").write_text(
                "[generated](target/file.txt) [private](.git/file.txt) [directory](target/)",
                encoding="utf-8",
            )
            errors = validate_markdown(root)
            self.assertEqual(len(errors), 2)
            self.assertIn(".git/file.txt", errors[0])
            self.assertTrue(errors[1].endswith("target/"))

    def test_ignores_generated_desktop_flutter_plugin_documents(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for platform in ("linux", "windows"):
                generated = (
                    root
                    / "apps"
                    / "usque_gui"
                    / platform
                    / "flutter/ephemeral/.plugin_symlinks/jni/android/README.md"
                )
                generated.parent.mkdir(parents=True)
                generated.write_text("[Pub cache source](missing.java)\n", encoding="utf-8")
            self.assertEqual([], validate_markdown(root))

    def test_still_checks_first_party_flutter_and_ephemeral_documents(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sources = (
                "docs/ephemeral/README.md",
                "apps/usque_gui/windows/runner/ephemeral/README.md",
                "apps/usque_gui/windows/flutter/README.md",
            )
            for source in sources:
                path = root / source
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("[missing](missing.md)\n", encoding="utf-8")
            errors = validate_markdown(root)
            self.assertEqual(len(sources), len(errors))
            for source in sources:
                self.assertTrue(any(error.startswith(source + ":") for error in errors))

    def test_detects_broken_relative_markdown_link(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "README.md").write_text("[missing](docs/missing.md)\n", encoding="utf-8")
            errors = validate_markdown(root)
            self.assertEqual(1, len(errors))
            self.assertIn("missing or case-mismatched", errors[0])

    def test_requires_full_action_sha(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            workflows = root / ".github" / "workflows"
            workflows.mkdir(parents=True)
            (workflows / "test.yml").write_text(
                "jobs:\n  test:\n    steps:\n      - uses: actions/checkout@v6\n",
                encoding="utf-8",
            )
            errors = validate_action_pins(root)
            self.assertEqual(1, len(errors))
            self.assertIn("not pinned to a full SHA", errors[0])

    def test_accepts_full_action_sha(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            workflows = root / ".github" / "workflows"
            workflows.mkdir(parents=True)
            (workflows / "test.yml").write_text(
                "jobs:\n  test:\n    steps:\n"
                "      - uses: actions/checkout@de0fac2e4500dabe0009e67214ff5f5447ce83dd\n",
                encoding="utf-8",
            )
            self.assertEqual([], validate_action_pins(root))


class FlutterGoldenWorkflowTests(unittest.TestCase):
    def test_exact_windows_goldens_and_ubuntu_widgets_are_both_required(self) -> None:
        root = Path(__file__).resolve().parent.parent
        workflow = (root / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"(?ms)^  ([\w-]+):\n(.*?)(?=^  [\w-]+:|\Z)", workflow))
        self.assertIn("runs-on: ubuntu-24.04", jobs["flutter"])
        self.assertIn("test --no-pub --exclude-tags golden", jobs["flutter"])
        goldens = jobs["flutter-goldens"]
        self.assertIn("runs-on: windows-2025", goldens)
        self.assertIn("rev-parse HEAD) -ne $env:FLUTTER_COMMIT", goldens)
        self.assertIn("pub get --enforce-lockfile", goldens)
        self.assertIn("test --no-pub --tags golden", goldens)
        self.assertNotIn("continue-on-error", goldens)
        self.assertNotIn("--update-goldens", workflow)
        gate = jobs["gate"]
        self.assertIn("      - flutter\n", gate)
        self.assertIn("      - flutter-goldens\n", gate)
        self.assertIn("FLUTTER_GOLDENS: ${{ needs.flutter-goldens.result }}", gate)
        self.assertIn('"$FLUTTER_GOLDENS"', gate)


if __name__ == "__main__":
    unittest.main()
