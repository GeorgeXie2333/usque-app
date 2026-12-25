"""Sign and verify the macOS app for direct distribution on a disposable Mac."""

from __future__ import annotations

import argparse
import plistlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import macos_dmg
from macos_package import (
    ARCHITECTURES,
    DMG_FORMAT,
    IDENTIFIER,
    artifact_name,
    digest,
    inspect_bundle,
    inspect_macho,
    macho_files,
    run,
    sign_app,
)

VOLUME_NAME = "Usque"


def verify_signature(path: Path, fingerprint: str) -> None:
    run(["codesign", "--verify", "--strict", path])
    with tempfile.TemporaryDirectory() as directory:
        prefix = Path(directory) / "cert"
        run(["codesign", "--display", f"--extract-certificates={prefix}", path])
        if digest(Path(directory) / "cert0") != fingerprint:
            raise ValueError(f"Incorrect macOS signing certificate on {path.name}")


def sign_connector(
    connector: Path, arch: str, output: Path, keychain: Path, identity: str, fingerprint: str
) -> Path:
    """Sign the Cloudflare Tunnel connector, a separate download the Engine starts itself."""
    inspect_macho(connector, arch)
    output.mkdir(parents=True, exist_ok=True)
    signed = output / f"usque-connector-macos-{arch}"
    with tempfile.TemporaryDirectory(dir=output) as directory:
        candidate = Path(directory) / signed.name
        shutil.copy2(connector, candidate)
        command = ["codesign", "--force", "--sign", identity, "--timestamp=none"]
        command += ["--keychain", keychain, "--options", "runtime"]
        run([*command, "--identifier", IDENTIFIER + ".tunnel-host", candidate])
        verify_signature(candidate, fingerprint)
        inspect_macho(candidate, arch)
        candidate.replace(signed)
    return signed


def check_source(app: Path, arch: str, tag: str, build_number: str) -> str:
    inspect_bundle(app, arch)
    with (app / "Contents/Info.plist").open("rb") as handle:
        info = plistlib.load(handle)
    version = tag.removeprefix("v")
    name = artifact_name(version, arch)
    if (
        tag != f"v{version}"
        or info.get("UsqueReleaseVersion") != version
        or info.get("CFBundleShortVersionString") != version.partition("-")[0]
        or not (build_number.isascii() and build_number.isdecimal() and build_number[0] != "0")
        or info.get("CFBundleVersion") != build_number
        or info.get("UsqueTestTunEnabled") is not False
        or info.get("UsqueAgentServiceIncluded") is not True
        or info.get("UsqueNetworkPrototypeIncluded") is not False
    ):
        raise ValueError("The release requires the exact tagged ordinary Agent build")
    return name


def create_image(
    app: Path,
    arch: str,
    tag: str,
    build_number: str,
    output: Path,
    keychain: Path,
    identity: str,
    fingerprint: str,
) -> None:
    name = check_source(app, arch, tag, build_number)
    output.mkdir(parents=True, exist_ok=True)
    macos_dmg.require_layout_libraries()
    with tempfile.TemporaryDirectory(dir=output) as directory:
        work = Path(directory)
        volume = work / "volume"
        volume.mkdir()
        bundled = volume / "Usque.app"
        shutil.copytree(app, bundled, symlinks=True)
        sign_app(bundled, identity, keychain)

        def verify_bundle(candidate: Path) -> None:
            check_source(candidate, arch, tag, build_number)
            for path in [candidate, *macho_files(candidate)]:
                verify_signature(path, fingerprint)

        verify_bundle(bundled)
        image = work / name
        # The image check repeats the identity checks on the app copy it ships.
        macos_dmg.create_disk_image(
            volume, image, VOLUME_NAME, DMG_FORMAT, inspect_app=verify_bundle
        )
        run(["codesign", "--sign", identity, "--keychain", keychain, "--timestamp=none", image])
        run(["hdiutil", "verify", image])
        verify_signature(image, fingerprint)
        image.replace(output / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--connector", required=True, type=Path)
    parser.add_argument("--arch", required=True, choices=ARCHITECTURES)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--build-number", required=True)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--keychain", required=True, type=Path)
    parser.add_argument("--identity", required=True)
    parser.add_argument("--fingerprint", required=True)
    args = parser.parse_args()
    try:
        sign_connector(
            args.connector,
            args.arch,
            args.output,
            args.keychain,
            args.identity,
            args.fingerprint,
        )
        create_image(
            args.app,
            args.arch,
            args.tag,
            args.build_number,
            args.output,
            args.keychain,
            args.identity,
            args.fingerprint,
        )
    except subprocess.CalledProcessError as error:
        print(error.output, file=sys.stderr)
        raise SystemExit(error.returncode) from error
