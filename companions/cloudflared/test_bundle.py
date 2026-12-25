"""Offline component package tests. No executable or signing key is needed."""

import hashlib
import json
import shutil
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import bundle
import check


def fake_pe() -> bytes:
    body = bytearray(96)
    body[:2] = b"MZ"
    struct.pack_into("<I", body, 60, 64)
    body[64:70] = b"PE\0\0\x64\x86"
    return bytes(body)


class PackageTests(unittest.TestCase):
    def test_supported_machines(self):
        for prefix, expected in [
            (b"\x7fELF\x02\x01" + bytes(12) + b"\xb7\0", ("linux", "aarch64")),
            (b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\0", ("linux", "x86_64")),
            (b"\xcf\xfa\xed\xfe\x0c\0\0\x01", ("macos", "aarch64")),
            (b"\xcf\xfa\xed\xfe\x07\0\0\x01", ("macos", "x86_64")),
        ]:
            self.assertEqual(bundle.platform(prefix + bytes(64)), expected)
        self.assertEqual(bundle.platform(fake_pe()), ("windows", "x86_64"))
        for data in [b"", b"MZ" + bytes(100), b"\x7fELF\x02\x01" + bytes(70)]:
            with self.assertRaises(ValueError):
                bundle.manifest(data)

    def test_manifest_and_frame(self):
        image = fake_pe()
        header = bundle.manifest(image)
        self.assertEqual(
            json.loads(header),
            {
                "kind": "usque-tunnel-host",
                "version": bundle.version(),
                "source": bundle.COMMIT,
                "protocol": 1,
                "size": len(image),
                "sha256": hashlib.sha256(image).hexdigest(),
                "os": "windows",
                "arch": "x86_64",
            },
        )
        # Only exercise the byte layout in memory. Trust verification has a
        # separate negative case against the repository public key.
        signature = b"\x11" * 64
        with patch.object(bundle, "verify") as verify:
            data = bundle.bundle(image, header, signature)
            verify.assert_called_once_with(header, signature)
        self.assertEqual(data, struct.pack(">I", len(header)) + signature + header + image)
        name = bundle.package_name(image) + ".utb"
        with patch.object(bundle, "verify") as verify:
            self.assertEqual(bundle.verify_package(data, name), image)
            verify.assert_called_once_with(header, signature)
        with tempfile.TemporaryDirectory() as directory:
            package = Path(directory) / name
            package.write_bytes(data)
            output = Path(directory) / "image"
            command = ["bundle.py", "extract", str(package), "--output", str(output)]
            # An unsigned package leaves nothing behind that could be scanned or run.
            with patch.object(sys, "argv", command), self.assertRaises(ValueError):
                bundle.main()
            self.assertFalse(output.exists())
            with patch.object(sys, "argv", command), patch.object(bundle, "verify"):
                bundle.main()
            self.assertEqual(output.read_bytes(), image)
        for invalid, filename in [
            (data, "unexpected.utb"),
            (data + b"x", name),
            (data[:68], name),
            (bytes(4) + data[4:], name),
            (data[:68] + b"!" + data[69:], name),
            (data[:-1] + b"x", name),
        ]:
            with self.assertRaises(ValueError):
                bundle.verify_package(invalid, filename)

    def test_reject_bad_signature_or_candidate(self):
        image = fake_pe()
        header = bundle.manifest(image)
        for candidate, metadata, signature in [
            (image + b"x", header, bytes(64)),
            (image, header + b" ", bytes(64)),
            (image, header, bytes(63)),
        ]:
            with self.assertRaises(ValueError):
                bundle.bundle(candidate, metadata, signature)

    @unittest.skipUnless(shutil.which("openssl"), "OpenSSL not available")
    def test_reject_untrusted_signature(self):
        image = fake_pe()
        with self.assertRaisesRegex(ValueError, "signature rejected"):
            bundle.bundle(image, bundle.manifest(image), bytes(64))

    def test_start_check_accepts_only_a_ready_event(self):
        ready = struct.pack(">IBI", 22, 3, 0) + b'{"state":"ready"}'
        connector = "import sys; sys.stdin.buffer.read({}); sys.stdout.buffer.write({!r})"
        check.check([sys.executable, "-c", connector.format(35, ready)])
        for reply in (
            b"",
            ready[:-1],
            ready + b"x",
            ready.replace(b"\x03", b"\x07", 1),
            ready.replace(b"ready", b"error"),
        ):
            with self.subTest(reply=reply), self.assertRaises(ValueError):
                check.check([sys.executable, "-c", connector.format(35, reply)])


if __name__ == "__main__":
    unittest.main()
