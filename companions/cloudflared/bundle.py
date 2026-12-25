"""Create the unsigned header, or assemble, verify and unpack an externally signed UTB.

This offline tool never executes a candidate and cannot sign anything.
"""

import argparse
import hashlib
import json
import re
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

from build import COMMIT, HERE

ROOT = HERE.parents[1]
LIMIT = 96 * 1024 * 1024


def read(path: Path, limit: int) -> bytes:
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
        raise ValueError("expected a bounded, non-empty regular file")
    with path.open("rb") as source:
        data = source.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError("input size changed")
    return data


def version() -> str:
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'(?m)^\[workspace\.package\]\s+version\s*=\s*"([0-9A-Za-z.+-]+)"', cargo)
    if not match:
        raise ValueError("missing workspace version")
    return match[1]


def platform(image: bytes) -> tuple[str, str]:
    # Match Rust's OS and architecture names, not Go's GOOS and GOARCH.
    if len(image) < 64:
        raise ValueError("truncated executable")
    if image[:2] == b"MZ":
        offset = int.from_bytes(image[60:64], "little")
        if image[offset : offset + 4] != b"PE\0\0":
            raise ValueError("invalid PE")
        machine = int.from_bytes(image[offset + 4 : offset + 6], "little")
        os_name, arch = "windows", {0x8664: "x86_64", 0xAA64: "aarch64"}.get(machine)
    elif image[:6] == b"\x7fELF\x02\x01":
        machine = int.from_bytes(image[18:20], "little")
        os_name, arch = "linux", {62: "x86_64", 183: "aarch64"}.get(machine)
    elif image[:4] == b"\xcf\xfa\xed\xfe":
        machine = int.from_bytes(image[4:8], "little")
        os_name, arch = "macos", {0x1000007: "x86_64", 0x100000C: "aarch64"}.get(machine)
    else:
        raise ValueError("unknown executable type")
    if not arch:
        raise ValueError("unsupported target")
    return os_name, arch


def manifest(image: bytes) -> bytes:
    os_name, arch = platform(image)
    fields = {
        "kind": "usque-tunnel-host",
        "version": version(),
        "protocol": 1,
        "source": COMMIT,
        "os": os_name,
        "arch": arch,
        "size": len(image),
        "sha256": hashlib.sha256(image).hexdigest(),
    }
    header = json.dumps(fields, sort_keys=True, separators=(",", ":")).encode()
    if len(header) > 4096 or len(header) + 68 + len(image) > LIMIT:
        raise ValueError("package exceeds Engine limit")
    return header


def verify(header: bytes, signature: bytes) -> None:
    key = (ROOT / "packaging/linux/release-public-key.hex").read_text(encoding="ascii").strip()
    if not re.fullmatch(r"[0-9a-f]{64}", key) or len(signature) != 64:
        raise ValueError("invalid Ed25519 input")
    openssl = shutil.which("openssl")
    if not openssl:
        raise ValueError("OpenSSL 3 is required for offline manifest verification")
    # Use the verified bytes again during assembly. Never reopen an input path
    # between verifying the signature and copying it into the result.
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        (work / "key.der").write_bytes(bytes.fromhex("302a300506032b6570032100" + key))
        (work / "header").write_bytes(header)
        (work / "signature").write_bytes(signature)
        result = subprocess.run(  # noqa: S603 - fixed verification arguments and repository key
            [
                openssl,
                "pkeyutl",
                "-verify",
                "-pubin",
                "-keyform",
                "DER",
                "-inkey",
                "key.der",
                "-rawin",
                "-in",
                "header",
                "-sigfile",
                "signature",
            ],
            cwd=work,
            capture_output=True,
            timeout=15,
            check=False,
        )
        if result.returncode:
            raise ValueError("manifest signature rejected")


def bundle(image: bytes, header: bytes, signature: bytes) -> bytes:
    if header != manifest(image):
        raise ValueError("header differs from the expected candidate manifest")
    verify(header, signature)
    return struct.pack(">I", len(header)) + signature + header + image


def package_name(image: bytes) -> str:
    os_name, arch = platform(image)
    return f"usque-tunnel-host-v{version()}-{os_name}-{arch}"


def verify_package(data: bytes, name: str) -> bytes:
    if not 70 <= len(data) <= LIMIT:
        raise ValueError("package size out of range")
    length = int.from_bytes(data[:4], "big")
    if not 0 < length <= 4096 or length + 68 >= len(data):
        raise ValueError("invalid manifest length")
    header = data[68 : length + 68]
    image = data[length + 68 :]
    if name != package_name(image) + ".utb":
        raise ValueError("wrong package name")
    if header != manifest(image):
        raise ValueError("header does not match executable, platform, source or version")
    verify(header, data[4:68])
    return image


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("manifest", "bundle", "verify", "extract"))
    parser.add_argument("image", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--signature", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    image = read(args.image, LIMIT)
    if args.action == "verify":
        if args.signature or args.manifest or args.output:
            parser.error("verify accepts only the package path")
        verify_package(image, args.image.name)
        print(args.image.name)
        return
    if args.action == "extract":
        if args.signature or args.manifest or not args.output:
            parser.error("extract requires the package path and --output")
        executable = verify_package(image, args.image.name)
        with args.output.open("xb") as dest:
            dest.write(executable)
        return
    name = package_name(image)
    if args.action == "manifest":
        if args.signature or args.manifest:
            parser.error("manifest accepts only the executable and optional --output")
        data = manifest(image)
        output = args.output or args.image.with_name(name + ".manifest.json")
    else:
        if not args.manifest or not args.signature:
            parser.error("bundle requires --manifest and --signature")
        data = bundle(image, read(args.manifest, 4096), read(args.signature, 64))
        output = args.output or args.image.with_name(name + ".utb")
    with output.open("xb") as dest:
        dest.write(data)
    print(output)


if __name__ == "__main__":
    main()
