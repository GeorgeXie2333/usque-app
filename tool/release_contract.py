#!/usr/bin/env python3
"""Fail-closed signed-artifact manifest contract for Usque releases.

Tunnel Host validation is opt-in and offline. The protected release workflow
opts in: it stages and publishes 16 installers and packages plus six Tunnel Host
packages. The native jobs sign and verify the Windows and macOS images first. A
separately approved job then signs the six headers with the Linux release key.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from linux_release_contract import verify_linux_release

SCHEMA_VERSION = 1
TAG_PATTERN = re.compile(r"^v\d+\.\d+\.\d+(?:-beta\.\d+)?$")
SHA256_PATTERN = re.compile(r"^[0-9a-f]{64}$")
COMMIT_PATTERN = re.compile(r"^[0-9a-f]{40}$")
REPOSITORY_PATTERN = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
RELEASE_TEMPLATE_TOKEN_PATTERN = re.compile(r"\{\{([^{}]+)\}\}")
HTTP_URL_PATTERN = re.compile(r"https?://[^\s<>)\]]+")
CARGO_WORKSPACE_PACKAGE_PATTERN = re.compile(
    r"^\[workspace\.package\]\s*$\n(.*?)(?=^\[|\Z)", re.MULTILINE | re.DOTALL
)
CARGO_VERSION_PATTERN = re.compile(r"^version\s*=\s*[\"']([^\"']+)[\"']\s*$", re.MULTILINE)
FLUTTER_VERSION_PATTERN = re.compile(r"^version:\s*([^\s+]+)\+([0-9]+)\s*$", re.MULTILINE)
APP_VERSION_PATTERN = re.compile(r"^\s*'app_version':\s*'Usque ([^']+)',\s*$", re.MULTILINE)
APP_VERSION_KEY_PATTERN = re.compile(r"['\"]app_version['\"]\s*:")
LOCALE_IMPORT_LINE_PATTERN = re.compile(r"^[ \t]*import\b[^\r\n]*", re.MULTILINE)
LOCALE_IMPORT_PATTERN = re.compile(r"^import ['\"]([a-z][a-z0-9_]*\.dart)['\"];[ \t]*$")
RELEASE_TAG_ENV_PATTERN = re.compile(r"^  RELEASE_TAG:\s*[\"']?([^\"'\s]+)[\"']?\s*$", re.MULTILINE)
ANDROID_VERSION_CODE_ENV_PATTERN = re.compile(
    r"^  ANDROID_VERSION_CODE:\s*[\"']?([0-9]+)[\"']?\s*$", re.MULTILINE
)
RELEASE_TAG_TRIGGER_PATTERN = re.compile(
    r"^    tags:\s*\n      -\s*[\"']?([^\"'\s]+)[\"']?\s*$", re.MULTILINE
)

WINDOWS_VARIANTS = ("x64-v2", "arm64")
ANDROID_VARIANTS = ("arm64-v8a", "x86_64", "armeabi-v7a", "universal")
RELEASE_TEMPLATE_TOKENS = {
    "release_tag",
    "repository",
    "windows_signer_sha256",
    "android_signer_sha256",
    "linux_ed25519_public_key",
    "macos_signer_sha256",
}
RELEASE_NOTES_REQUIRED_HEADINGS = (
    "## ✨ Highlights",
    "## 📥 Downloads",
    "## 🔐 Verify before installing",
    "## 💬 Feedback",
)
CHINESE_HIGHLIGHTS = "<details>\n<summary>🇨🇳 中文版更新亮点（点击展开）</summary>\n\n"
HAN_CHARACTER = re.compile(r"[\u3400-\u9fff\uf900-\ufaff\U00020000-\U000323af]")
HIGHLIGHT_EMOJI = re.compile(r"[\u231a-\u23ff\u2600-\u27bf\U0001f300-\U0001faff]\ufe0f?")


class ContractError(ValueError):
    """A release input violates the protected release contract."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def canonical_json_bytes(value: Any) -> bytes:
    return (
        json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    ).encode("utf-8")


def write_json(path: Path, value: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(canonical_json_bytes(value))


def load_json(path: Path) -> dict[str, Any]:
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise ContractError(f"cannot read JSON {path}: {error}") from error
    if not isinstance(value, dict):
        raise ContractError(f"{path} must contain one JSON object")
    return value


def expected_artifact_names(
    tag: str,
    *,
    include_linux: bool = False,
    include_macos: bool = False,
    include_tunnel_hosts: bool = False,
) -> dict[str, tuple[str, str]]:
    if not TAG_PATTERN.fullmatch(tag):
        raise ContractError(f"unsupported release tag: {tag}")
    expected: dict[str, tuple[str, str]] = {}
    for variant in WINDOWS_VARIANTS:
        expected[f"usque-{tag}-windows-{variant}.exe"] = ("windows", variant)
        expected[f"usque-{tag}-windows-{variant}.msi"] = ("windows", variant)
    for variant in ANDROID_VARIANTS:
        expected[f"usque-{tag}-android-{variant}.apk"] = ("android", variant)
    if include_linux:
        for architecture in ("amd64", "arm64"):
            for extension in ("AppImage", "deb", "rpm"):
                expected[f"usque-{tag}-linux-{architecture}.{extension}"] = ("linux", architecture)
    if include_macos:
        for architecture in ("arm64", "x86_64"):
            expected[f"usque-{tag}-macos-{architecture}.dmg"] = ("macos", architecture)
    if include_tunnel_hosts:
        if not include_linux or not include_macos:
            raise ContractError("Tunnel Host requires a complete desktop candidate")
        for target in ("linux", "windows", "macos"):
            for arch in ("x86_64", "aarch64"):
                variant = f"{target}-{arch}"
                expected[f"usque-tunnel-host-{tag}-{variant}.utb"] = ("tunnel-host", variant)
    return expected


def verify_tunnel_package(path: Path) -> None:
    """Use the same offline canonical-header and signature check as the UTB assembler."""
    if path.is_symlink() or not path.is_file() or not 70 <= path.stat().st_size <= 96 << 20:
        raise ContractError(f"invalid Tunnel Host package: {path.name}")
    verifier = Path(__file__).resolve().parents[1] / "companions/cloudflared/bundle.py"
    try:
        result = subprocess.run(  # noqa: S603 - fixed verifier, no shell or candidate execution
            [sys.executable, "-E", "-s", "-B", str(verifier), "verify", str(path)],
            capture_output=True,
            check=False,
            timeout=30,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise ContractError("could not verify the Tunnel Host package") from error
    if result.returncode:
        raise ContractError(f"Tunnel Host package verification failed: {path.name}")


def verify_tunnel_set(directory: Path, expected: dict[str, tuple[str, str]]) -> None:
    names = {name for name, (platform, _) in expected.items() if platform == "tunnel-host"}
    actual = {
        p.name
        for p in directory.iterdir()
        if p.suffix.lower() == ".utb" or p.name.lower().startswith("usque-tunnel-host-")
    }
    # Staging writes one SBOM beside each package. Every other sidecar is rejected.
    actual -= {f"{name}.spdx.json" for name in names}
    if actual != names:
        raise ContractError("Tunnel Host packages differ from the exact candidate set")
    for name in sorted(names):
        verify_tunnel_package(directory / name)


def macos_signer_sha256() -> str:
    pin = Path(__file__).resolve().parents[1] / "packaging/macos/release-certificate.sha256"
    return normalize_sha256(pin.read_text(encoding="ascii"), "macOS signing certificate")


def normalize_sha256(value: Any, label: str) -> str:
    normalized = str(value).strip().lower()
    if not SHA256_PATTERN.fullmatch(normalized):
        raise ContractError(f"{label} must be one SHA-256 digest")
    return normalized


def normalize_commit(value: Any) -> str:
    normalized = str(value).strip().lower()
    if not COMMIT_PATTERN.fullmatch(normalized):
        raise ContractError("commit must be one full 40-character Git SHA")
    return normalized


def verify_push_run(runs: dict[str, Any], commit: str, branch: str, workflow: str) -> dict:
    """Require a successful push of the specified workflow, branch and candidate."""
    commit = normalize_commit(commit)
    workflow_runs = runs.get("workflow_runs")
    if not isinstance(workflow_runs, list) or any(
        not isinstance(run, dict) for run in workflow_runs
    ):
        raise ContractError("Actions response must contain workflow run objects")
    for run in workflow_runs:
        if (
            run.get("path") == f".github/workflows/{workflow}"
            and run.get("head_sha") == commit
            and run.get("head_branch") == branch
            and run.get("event") == "push"
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
        ):
            return run
    raise ContractError(f"no successful completed {branch} push of {workflow} for the exact commit")


def verify_main_ci(runs: dict[str, Any], commit: str, workflow: str = "ci.yml") -> None:
    verify_push_run(runs, commit, "main", workflow)


def verify_beta_ci(runs: dict[str, Any], commit: str, tag: str, workflow: str = "ci.yml") -> None:
    """Require exact release/<beta tag> push CI, never a dev/main substitute."""
    if not TAG_PATTERN.fullmatch(tag) or "-beta." not in tag:
        raise ContractError("beta CI requires a supported beta tag")
    ordinal = tag.rsplit(".", 1)[1]
    if ordinal.startswith("0"):
        raise ContractError("beta ordinal must be canonical and positive")
    verify_push_run(runs, commit, f"release/{tag}", workflow)


def _highlight_layout(text: str, *, chinese: bool) -> list[list[str]]:
    """Record group boundaries and emoji order for translation checks."""
    groups: list[list[str]] = []
    for block in text.strip().split("\n\n"):
        if block.startswith("### ") and "\n" not in block and block[4:].strip():
            groups.append([])
            continue
        if not groups or groups[-1]:
            raise ContractError("each Highlights group needs a heading and one list of changes")
        for line in block.split("<br>\n"):
            if "\n" in line or "<br>" in line:
                raise ContractError("separate adjacent highlight lines with <br>")
            emoji, _, description = line.partition(" ")
            if not HIGHLIGHT_EMOJI.fullmatch(emoji) or not description.strip():
                raise ContractError("each highlight must start with an emoji and a description")
            if chinese and not HAN_CHARACTER.search(description):
                raise ContractError("expected Chinese text in each translated highlight")
            groups[-1].append(emoji)
    if not groups or not all(groups):
        raise ContractError("Highlights groups cannot be empty")
    return groups


def _validate_release_notes(text: str) -> None:
    headings = tuple(line for line in text.splitlines() if line.startswith("## "))
    if headings != ("## Usque {{release_tag}}", *RELEASE_NOTES_REQUIRED_HEADINGS):
        raise ContractError("release-note headings must appear exactly once in the required order")

    highlights, downloads, *_ = RELEASE_NOTES_REQUIRED_HEADINGS
    intro, _, body = text.partition(highlights + "\n")
    changes, _, rest = body.partition(downloads + "\n")
    english, marker, folded = changes.partition(CHINESE_HIGHLIGHTS)
    chinese, closing, trailing = folded.partition("\n</details>")
    if (
        not marker
        or not closing
        or trailing.strip()
        or re.search(r"</?details\b", intro + english + chinese, re.IGNORECASE)
    ):
        raise ContractError("end Highlights with one collapsed Simplified Chinese translation")
    if HAN_CHARACTER.search(intro + english + rest):
        raise ContractError("Chinese text is allowed only in the folded Highlights translation")
    if _highlight_layout(english, chinese=False) != _highlight_layout(chinese, chinese=True):
        raise ContractError("Highlights translations must match group sizes and emoji order")


def render_release_notes(
    template: Path,
    tag: str,
    repository: str,
    windows_signer: str,
    android_signer: str,
) -> str:
    """Render English release notes with a folded Simplified Chinese translation."""

    if not TAG_PATTERN.fullmatch(tag):
        raise ContractError(f"unsupported release tag: {tag}")
    repository = repository.strip()
    if not REPOSITORY_PATTERN.fullmatch(repository):
        raise ContractError(f"invalid GitHub repository: {repository!r}")
    windows_signer = normalize_sha256(windows_signer, "Windows signer")
    android_signer = normalize_sha256(android_signer, "Android signer")

    template_text = _read_text(template)
    tokens = set(RELEASE_TEMPLATE_TOKEN_PATTERN.findall(template_text))
    missing = sorted(RELEASE_TEMPLATE_TOKENS - tokens)
    unknown = sorted(tokens - RELEASE_TEMPLATE_TOKENS)
    if missing or unknown:
        raise ContractError(
            f"release-note template token mismatch; missing={missing}, unknown={unknown}"
        )
    malformed_delimiters = "{{" in RELEASE_TEMPLATE_TOKEN_PATTERN.sub("", template_text) or (
        "}}" in RELEASE_TEMPLATE_TOKEN_PATTERN.sub("", template_text)
    )
    if malformed_delimiters:
        raise ContractError("release-note template contains a malformed token")
    _validate_release_notes(template_text)

    repository_url = f"https://github.com/{repository}"
    replacements = {
        "release_tag": tag,
        "repository": repository,
        "windows_signer_sha256": windows_signer,
        "android_signer_sha256": android_signer,
        "macos_signer_sha256": macos_signer_sha256(),
        "linux_ed25519_public_key": normalize_sha256(
            (Path(__file__).resolve().parents[1] / "packaging/linux/release-public-key.hex")
            .read_text()
            .strip(),
            "Linux Ed25519 public key",
        ),
    }
    rendered = RELEASE_TEMPLATE_TOKEN_PATTERN.sub(
        lambda match: replacements[match.group(1)], template_text
    )
    # Only the two WARP credits may link to the reference implementation.
    project = "warp-migration-engine-luajit"
    author = "FrgfA4ftfzTdfyyyr5f6tESD3"
    credit_link = f"[{project}](https://github.com/{author}/{project})"
    issue_link = f"[#228]({repository_url}/issues/228)"
    checked_lines = []
    heading = ""
    credited = set()
    for line in rendered.splitlines():
        if line.startswith("#"):
            heading = line
        if (
            heading in {"### WARP exit regions", "### WARP 出口地区"}
            and heading not in credited
            and line.startswith("🙏 ")
            and f"@{author}" in line
            and issue_link in line
            and credit_link in line
            and f"!{credit_link}" not in line
        ):
            credited.add(heading)
            line = line.replace(credit_link, "", 1)
        checked_lines.append(line)
    external_urls = sorted(
        {
            url
            for url in HTTP_URL_PATTERN.findall("\n".join(checked_lines))
            if url != repository_url and not url.startswith(f"{repository_url}/")
        }
    )
    if external_urls:
        raise ContractError(
            "release notes may link only to the official repository: " + ", ".join(external_urls)
        )
    return rendered if rendered.endswith("\n") else rendered + "\n"


def _read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except OSError as error:
        raise ContractError(f"cannot read {path}: {error}") from error


def _single_match(pattern: re.Pattern[str], text: str, label: str) -> str:
    matches = pattern.findall(text)
    if len(matches) != 1:
        raise ContractError(f"{label} must appear exactly once")
    match = matches[0]
    if isinstance(match, tuple):
        raise AssertionError(f"{label} unexpectedly has multiple capture groups")
    return match


def verify_release_version(root: Path, tag: str, android_version_code: int) -> None:
    """Require every shipping version surface to agree before a tag is pushed."""

    if not TAG_PATTERN.fullmatch(tag):
        raise ContractError(f"unsupported release tag: {tag}")
    if android_version_code < 1:
        raise ContractError("Android versionCode must be positive")
    root = root.resolve(strict=True)
    expected_version = tag.removeprefix("v")

    cargo_path = root / "Cargo.toml"
    cargo_sections = CARGO_WORKSPACE_PACKAGE_PATTERN.findall(_read_text(cargo_path))
    if len(cargo_sections) != 1:
        raise ContractError(f"{cargo_path} must contain one [workspace.package] section")
    cargo_version = _single_match(
        CARGO_VERSION_PATTERN, cargo_sections[0], "Cargo workspace package version"
    )
    if cargo_version != expected_version:
        raise ContractError(f"Cargo workspace version {cargo_version!r} does not match {tag!r}")

    pubspec_path = root / "apps" / "usque_gui" / "pubspec.yaml"
    pubspec_matches = FLUTTER_VERSION_PATTERN.findall(_read_text(pubspec_path))
    if len(pubspec_matches) != 1:
        raise ContractError(f"{pubspec_path} must contain one version name and build number")
    flutter_version, flutter_build = pubspec_matches[0]
    if flutter_version != expected_version:
        raise ContractError(f"Flutter version {flutter_version!r} does not match {tag!r}")
    if int(flutter_build) != android_version_code:
        raise ContractError(
            f"Android versionCode {flutter_build} does not match {android_version_code}"
        )

    locale_directory = root / "apps" / "usque_gui" / "lib" / "core" / "l10n"
    registry_path = locale_directory / "catalogs.dart"
    # Feature translation tables are not full catalogs. Use the app's registry,
    # while still rejecting missing files/versions and unsupported import syntax.
    locale_names = [
        _single_match(LOCALE_IMPORT_PATTERN, line, "locale catalog import")
        for line in LOCALE_IMPORT_LINE_PATTERN.findall(_read_text(registry_path))
    ]
    if not locale_names or len(set(locale_names)) != len(locale_names):
        raise ContractError(f"{registry_path} must register distinct locale catalogs")
    locale_paths = [locale_directory / name for name in sorted(locale_names)]
    invalid_locales = []
    for path in locale_paths:
        versions = APP_VERSION_PATTERN.findall(_read_text(path))
        if versions != [expected_version]:
            invalid_locales.append(path.name)
    if invalid_locales:
        raise ContractError(
            "locale app_version values do not match the release: " + ", ".join(invalid_locales)
        )

    # AppStrings consults feature tables before the catalog. They must never
    # override the version that was just verified, even with the same value.
    catalog_files = set(locale_names) | {"catalogs.dart"}
    for path in sorted(locale_directory.glob("*.dart")):
        if path.name not in catalog_files and APP_VERSION_KEY_PATTERN.search(_read_text(path)):
            raise ContractError(f"non-catalog translation table defines app_version: {path.name}")

    workflow_path = root / ".github" / "workflows" / "release.yml"
    workflow = _read_text(workflow_path)
    workflow_tag = _single_match(RELEASE_TAG_ENV_PATTERN, workflow, "release workflow RELEASE_TAG")
    trigger_tag = _single_match(
        RELEASE_TAG_TRIGGER_PATTERN, workflow, "release workflow tag trigger"
    )
    workflow_build = int(
        _single_match(
            ANDROID_VERSION_CODE_ENV_PATTERN,
            workflow,
            "release workflow ANDROID_VERSION_CODE",
        )
    )
    if workflow_tag != tag or trigger_tag != tag:
        raise ContractError(
            f"release workflow tags {workflow_tag!r}/{trigger_tag!r} do not match {tag!r}"
        )
    if workflow_build != android_version_code:
        raise ContractError(
            "release workflow ANDROID_VERSION_CODE "
            f"{workflow_build} does not match {android_version_code}"
        )


def create_manifest(
    directory: Path,
    tag: str,
    commit: str,
    windows_signer: str,
    android_signer: str,
    *,
    include_linux: bool = False,
    include_macos: bool = False,
    include_tunnel_hosts: bool = False,
) -> dict[str, Any]:
    directory = directory.resolve(strict=True)
    expected = expected_artifact_names(
        tag,
        include_linux=include_linux,
        include_macos=include_macos,
        include_tunnel_hosts=include_tunnel_hosts,
    )
    commit = normalize_commit(commit)
    windows_signer = normalize_sha256(windows_signer, "Windows signer")
    android_signer = normalize_sha256(android_signer, "Android signer")

    actual_primary = {
        path.name
        for path in directory.iterdir()
        if path.is_file()
        and path.suffix.lower()
        in {".exe", ".msi", ".apk", ".appimage", ".deb", ".rpm", ".dmg", ".utb"}
    }
    missing = sorted(set(expected) - actual_primary)
    unexpected = sorted(actual_primary - set(expected))
    if missing or unexpected:
        raise ContractError(
            f"release artifact set mismatch; missing={missing}, unexpected={unexpected}"
        )

    verify_tunnel_set(directory, expected)
    artifacts = []
    for name in sorted(expected):
        path = directory / name
        digest = sha256_file(path)
        platform, variant = expected[name]
        artifacts.append(
            {
                "name": name,
                "platform": platform,
                "variant": variant,
                "sha256": digest,
                "size": path.stat().st_size,
                **({"install_format": path.suffix[1:]} if platform == "linux" else {}),
                **(
                    {"install_format": "dmg", "apple_notarized": False}
                    if platform == "macos"
                    else {}
                ),
            }
        )
    signers = {
        "windows_certificate_sha256": windows_signer,
        "android_certificate_sha256": android_signer,
    }
    if include_macos:
        signers["macos_certificate_sha256"] = macos_signer_sha256()
    if include_linux:
        try:
            signers["linux_ed25519_public_key"] = verify_linux_release(directory, tag)
        except (OSError, ValueError) as error:
            raise ContractError(str(error)) from error
    if include_tunnel_hosts:
        signers["tunnel_host_ed25519_public_key"] = signers["linux_ed25519_public_key"]
    return {
        # Append Linux entries while preserving old Windows/Android updaters,
        # which already ignore unknown fields but require schema version 1.
        "schema_version": SCHEMA_VERSION,
        "tag": tag,
        "commit": commit,
        "created_at": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
        "signers": signers,
        "artifacts": artifacts,
    }


def artifact_index(manifest: dict[str, Any]) -> dict[str, dict[str, Any]]:
    if manifest.get("schema_version") != SCHEMA_VERSION:
        raise ContractError("unsupported release manifest schema_version")
    normalize_commit(manifest.get("commit"))
    signers = manifest.get("signers")
    if not isinstance(signers, dict):
        raise ContractError("manifest signers must be an object")
    include_linux = "linux_ed25519_public_key" in signers
    include_macos = "macos_certificate_sha256" in signers
    include_tunnel_hosts = "tunnel_host_ed25519_public_key" in signers
    expected = expected_artifact_names(
        str(manifest.get("tag", "")),
        include_linux=include_linux,
        include_macos=include_macos,
        include_tunnel_hosts=include_tunnel_hosts,
    )
    if (
        include_tunnel_hosts
        and signers["tunnel_host_ed25519_public_key"] != signers["linux_ed25519_public_key"]
    ):
        raise ContractError("Tunnel Host signing key differs from the release trust anchor")
    if include_macos and signers["macos_certificate_sha256"] != macos_signer_sha256():
        raise ContractError("macOS signer differs from the pinned release certificate")
    normalize_sha256(signers.get("windows_certificate_sha256"), "Windows manifest signer")
    normalize_sha256(signers.get("android_certificate_sha256"), "Android manifest signer")
    if include_linux:
        normalize_sha256(signers.get("linux_ed25519_public_key"), "Linux Ed25519 public key")

    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, list):
        raise ContractError("manifest artifacts must be an array")
    index: dict[str, dict[str, Any]] = {}
    for artifact in artifacts:
        if not isinstance(artifact, dict):
            raise ContractError("manifest artifact entries must be objects")
        name = str(artifact.get("name", ""))
        if name in index:
            raise ContractError(f"duplicate manifest artifact: {name}")
        if name not in expected:
            raise ContractError(f"unexpected manifest artifact: {name}")
        platform, variant = expected[name]
        if artifact.get("platform") != platform or artifact.get("variant") != variant:
            raise ContractError(f"wrong platform or variant for {name}")
        if platform == "linux" and artifact.get("install_format") != Path(name).suffix[1:]:
            raise ContractError(f"wrong Linux installation format for {name}")
        if platform == "macos" and (
            artifact.get("install_format") != "dmg" or artifact.get("apple_notarized") is not False
        ):
            raise ContractError(f"wrong macOS distribution metadata for {name}")
        normalize_sha256(artifact.get("sha256"), f"artifact {name}")
        if not isinstance(artifact.get("size"), int) or artifact["size"] <= 0:
            raise ContractError(f"artifact {name} has an invalid size")
        index[name] = artifact
    if set(index) != set(expected):
        raise ContractError("manifest does not contain the exact artifact set")
    return index


def verify_artifacts(
    directory: Path,
    manifest: dict[str, Any],
    *,
    require_macos: bool = False,
    require_tunnel_hosts: bool = False,
    candidate_tag: str | None = None,
    candidate_commit: str | None = None,
) -> None:
    directory = directory.resolve(strict=True)
    index = artifact_index(manifest)
    if require_macos and "macos_certificate_sha256" not in manifest["signers"]:
        raise ContractError("the release candidate requires both project-signed macOS images")
    # The release workflow must explicitly opt into the six additional assets.
    # Never silently accept a larger set than its staging and publication gates.
    if require_tunnel_hosts != ("tunnel_host_ed25519_public_key" in manifest["signers"]):
        raise ContractError("Tunnel Host candidate policy mismatch")
    if require_tunnel_hosts and (not candidate_tag or not candidate_commit):
        raise ContractError("an exact candidate tag and commit are required for Tunnel Host")
    if candidate_tag is not None and candidate_tag != manifest.get("tag"):
        raise ContractError("candidate tag differs from the manifest")
    if candidate_commit is not None and normalize_commit(candidate_commit) != manifest["commit"]:
        raise ContractError("candidate commit differs from the manifest")
    verify_tunnel_set(
        directory, {name: (item["platform"], item["variant"]) for name, item in index.items()}
    )
    mac_images = {name for name, item in index.items() if item["platform"] == "macos"}
    if mac_images != {p.name for p in directory.iterdir() if p.suffix.lower() == ".dmg"}:
        raise ContractError("macOS disk images differ from the manifest")
    if "linux_ed25519_public_key" in manifest["signers"]:
        try:
            actual_key = verify_linux_release(directory, manifest["tag"])
        except (OSError, ValueError) as error:
            raise ContractError(str(error)) from error
        if manifest["signers"]["linux_ed25519_public_key"] != actual_key:
            raise ContractError("Linux manifest signer does not match the release trust anchor")
    for name, artifact in index.items():
        path = directory / name
        if not path.is_file():
            raise ContractError(f"artifact is missing: {name}")
        if path.stat().st_size != artifact["size"]:
            raise ContractError(f"artifact size mismatch: {name}")
        if sha256_file(path) != artifact["sha256"]:
            raise ContractError(f"artifact SHA-256 mismatch: {name}")


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)

    create = subparsers.add_parser("create-manifest")
    create.add_argument("--directory", type=Path, required=True)
    create.add_argument("--tag", required=True)
    create.add_argument("--commit", required=True)
    create.add_argument("--windows-signer-sha256", required=True)
    create.add_argument("--android-signer-sha256", required=True)
    create.add_argument("--output", type=Path, required=True)
    create.add_argument("--include-linux", action="store_true")
    create.add_argument("--include-macos", action="store_true")
    create.add_argument(
        "--include-tunnel-hosts",
        action="store_true",
        help="Require all six signed UTBs in addition to --include-linux and --include-macos.",
    )

    verify = subparsers.add_parser("verify-artifacts")
    verify.add_argument("--directory", type=Path, required=True)
    verify.add_argument("--manifest", type=Path, required=True)
    verify.add_argument("--require-macos", action="store_true")
    verify.add_argument(
        "--require-tunnel-hosts",
        action="store_true",
        help="Check UTB signatures and hashes against --candidate-tag and --candidate-commit. "
        "Native signatures need separate platform verification.",
    )
    verify.add_argument("--candidate-tag")
    verify.add_argument("--candidate-commit")

    version = subparsers.add_parser("verify-version")
    version.add_argument("--root", type=Path, required=True)
    version.add_argument("--tag", required=True)
    version.add_argument("--android-version-code", type=int, required=True)

    main_ci = subparsers.add_parser("verify-main-ci")
    main_ci.add_argument("--runs", type=Path, required=True)
    main_ci.add_argument("--commit", required=True)

    beta_ci = subparsers.add_parser("verify-beta-ci")
    beta_ci.add_argument("--runs", type=Path, required=True)
    beta_ci.add_argument("--commit", required=True)
    beta_ci.add_argument("--tag", required=True)
    for check in (main_ci, beta_ci):
        check.add_argument("--workflow", choices=("ci.yml", "codeql.yml"), default="ci.yml")

    notes = subparsers.add_parser("render-release-notes")
    notes.add_argument("--template", type=Path, required=True)
    notes.add_argument("--tag", required=True)
    notes.add_argument("--repository", required=True)
    notes.add_argument("--windows-signer-sha256", required=True)
    notes.add_argument("--android-signer-sha256", required=True)
    notes.add_argument("--output", type=Path, required=True)

    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    try:
        if args.command == "create-manifest":
            manifest = create_manifest(
                args.directory,
                args.tag,
                args.commit,
                args.windows_signer_sha256,
                args.android_signer_sha256,
                include_linux=args.include_linux,
                include_macos=args.include_macos,
                include_tunnel_hosts=args.include_tunnel_hosts,
            )
            write_json(args.output, manifest)
        elif args.command == "verify-artifacts":
            verify_artifacts(
                args.directory,
                load_json(args.manifest),
                require_macos=args.require_macos,
                require_tunnel_hosts=args.require_tunnel_hosts,
                candidate_tag=args.candidate_tag,
                candidate_commit=args.candidate_commit,
            )
        elif args.command == "verify-version":
            verify_release_version(args.root, args.tag, args.android_version_code)
        elif args.command == "verify-main-ci":
            verify_main_ci(load_json(args.runs), args.commit, args.workflow)
        elif args.command == "verify-beta-ci":
            verify_beta_ci(load_json(args.runs), args.commit, args.tag, args.workflow)
        elif args.command == "render-release-notes":
            notes = render_release_notes(
                args.template,
                args.tag,
                args.repository,
                args.windows_signer_sha256,
                args.android_signer_sha256,
            )
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_bytes(notes.encode("utf-8"))
        else:  # pragma: no cover - argparse guarantees the command
            raise AssertionError(args.command)
    except ContractError as error:
        print(f"release contract rejected: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
