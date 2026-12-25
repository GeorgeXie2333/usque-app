from __future__ import annotations

import errno
import hashlib
import json
import plistlib
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import macos_dmg
import macos_package
import macos_release


def macho(
    architecture="arm64", *, minimum=0x000D0000, subtype=None, target_platform=1, test_tun=False
):
    cpu, default_subtype = macos_package.ARCHITECTURES[architecture]
    command = struct.pack("<6I", 0x32, 24, target_platform, minimum, 0x001B0000, 0)
    commands = 1
    payload = b""
    if test_tun:
        # Native __TEXT section shared by the Engine and Agent test builds.
        pos = 32 + len(command) + 72 + 80
        command += struct.pack(
            "<II16sQQQQIIII", 0x19, 152, b"__TEXT", 0, pos + 1, 0, pos + 1, 5, 5, 1, 0
        )
        command += struct.pack(
            "<16s16sQQ8I", b"__usque_tun", b"__TEXT", pos, 1, pos, 0, 0, 0, 0, 0, 0, 0
        )
        commands += 1
        payload = b"\x01"
    return (
        struct.pack(
            "<8I",
            0xFEEDFACF,
            cpu,
            default_subtype if subtype is None else subtype,
            2,
            commands,
            len(command),
            0,
            0,
        )
        + command
        + payload
    )


def write(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    if data[:4] in macos_package.MACHO_MAGICS:
        path.chmod(0o755)


def symlink_fixture(link: Path, target: str | Path, *, directory: bool = False) -> None:
    try:
        link.symlink_to(target, target_is_directory=directory)
    except OSError as error:
        if getattr(error, "winerror", None) == 1314:
            raise unittest.SkipTest(
                "symlink fixtures require Windows symlink permission"
            ) from error
        if error.errno in (errno.EPERM, errno.EACCES, errno.ENOSYS, errno.ENOTSUP):
            raise unittest.SkipTest("symlink fixtures unavailable on this filesystem") from error
        raise


def flutter_fixture(app: Path, architecture="arm64") -> None:
    for relative in (
        "MacOS/Usque",
        "Frameworks/App.framework/Versions/A/App",
        "Frameworks/FlutterMacOS.framework/Versions/A/FlutterMacOS",
    ):
        write(app / "Contents" / relative, macho(architecture))
    for name in ("App", "FlutterMacOS"):
        framework = app / f"Contents/Frameworks/{name}.framework"
        symlink_fixture(framework / name, f"Versions/A/{name}")
        symlink_fixture(framework / "Versions/Current", "A", directory=True)
    write(
        app / "Contents/Info.plist",
        plistlib.dumps({"CFBundleIdentifier": macos_package.IDENTIFIER}),
    )


def prototype_fixture(app: Path, architecture="arm64") -> None:
    write(app / "Contents/MacOS/usque-macos-control", macho(architecture))
    for suffix, name in macos_package.PROVIDERS.items():
        path = app / (
            f"Contents/Library/SystemExtensions/{macos_package.IDENTIFIER}."
            f"{suffix}.systemextension/Contents/MacOS/{name}"
        )
        write(path, macho(architecture))


class MacOSPackageTests(unittest.TestCase):
    def test_release_rejects_an_unpinned_leaf_even_if_codesign_verifies(self):
        def fake_codesign(arguments):
            if "--display" in arguments:
                prefix = arguments[2].removeprefix("--extract-certificates=")
                Path(prefix + "0").write_bytes(b"different certificate")
            return ""

        with (
            patch.object(macos_release, "run", side_effect=fake_codesign),
            self.assertRaisesRegex(ValueError, "Incorrect macOS signing certificate"),
        ):
            macos_release.verify_signature(Path("fixture.dmg"), "f" * 64)

    def test_connector_is_signed_with_the_pinned_identity_before_it_is_kept(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "connector"
            write(source, macho())
            leaf = b"release certificate"

            def codesign(arguments):
                events.append(arguments[1])
                if arguments[1] == "--force":
                    self.assertEqual(arguments[2:5], ["--sign", "id", "--timestamp=none"])
                    self.assertIn("runtime", arguments)
                    self.assertIn(macos_package.IDENTIFIER + ".tunnel-host", arguments)
                if arguments[1] == "--display":
                    prefix = arguments[2].removeprefix("--extract-certificates=")
                    Path(prefix + "0").write_bytes(leaf)
                return ""

            def sign(arch, fingerprint):
                return macos_release.sign_connector(
                    source, arch, root / "out", root / "kc", "id", fingerprint
                )

            with patch.object(macos_release, "run", side_effect=codesign):
                events = []
                signed = sign("arm64", hashlib.sha256(leaf).hexdigest())
                self.assertEqual(events, ["--force", "--verify", "--display"])
                self.assertEqual(signed.name, "usque-connector-macos-arm64")
                self.assertEqual(signed.read_bytes(), source.read_bytes())
                signed.unlink()
                for arch, fingerprint in (("arm64", "f" * 64), ("x86_64", "f" * 64)):
                    with self.assertRaises(ValueError):
                        sign(arch, fingerprint)
                self.assertEqual(list((root / "out").iterdir()), [])

    def test_symlink_capability_guard_skips_permission_errors_only(self) -> None:
        with patch.object(Path, "symlink_to", side_effect=PermissionError(errno.EPERM, "denied")):
            with self.assertRaises(unittest.SkipTest):
                symlink_fixture(Path("unused"), "target")
        with patch.object(Path, "symlink_to", side_effect=FileExistsError(errno.EEXIST, "exists")):
            with self.assertRaises(FileExistsError):
                symlink_fixture(Path("unused"), "target")

    def test_beta_agent_package_binds_the_full_release_version(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            app = root / "source.app"
            flutter_fixture(app)
            for name in ("engine", "agent", "maintenance"):
                write(root / name, macho())
            with patch.object(macos_package, "_thin_and_sign"):
                macos_package.assemble_app(
                    app,
                    root / "engine",
                    None,
                    root / "out.app",
                    "arm64",
                    "0.3.6-beta.1",
                    "32",
                    agent=root / "agent",
                    agent_maintenance=root / "maintenance",
                )
            packaged = root / "out.app"
            info = plistlib.loads((packaged / "Contents/Info.plist").read_bytes())
            self.assertEqual(info["CFBundleShortVersionString"], "0.3.6")
            self.assertEqual(info["CFBundleVersion"], "32")
            self.assertEqual(info["UsqueReleaseVersion"], "0.3.6-beta.1")
            self.assertEqual(
                macos_release.check_source(packaged, "arm64", "v0.3.6-beta.1", "32"),
                "usque-v0.3.6-beta.1-macos-arm64.dmg",
            )
            for tag, build in [("v0.3.6", "32"), ("v0.3.6-beta.2", "32"), ("v0.3.6-beta.1", "31")]:
                with (
                    self.subTest(tag=tag, build=build),
                    self.assertRaisesRegex(ValueError, "exact tagged"),
                ):
                    macos_release.check_source(packaged, "arm64", tag, build)
            self.assertFalse((packaged / "Contents/Library/SystemExtensions").exists())
            self.assertTrue((packaged / "Contents/Helpers/usque-agent").is_file())
            (packaged / "Contents/Helpers/usque-agent").unlink()
            with self.assertRaises(ValueError):
                macos_package.inspect_bundle(packaged, "arm64")

    def test_tun_test_package_requires_two_opted_in_helpers_and_reports_pending_acceptance(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            gui = root / "gui.app"
            flutter_fixture(gui)
            engine, agent, maintenance = (root / p for p in ("engine", "agent", "maintenance"))
            write(engine, macho(test_tun=True))
            write(agent, macho())
            write(maintenance, macho())

            def assemble():
                return macos_package.package(
                    gui,
                    engine,
                    None,
                    root / "out",
                    "arm64",
                    "0.3.5",
                    "1",
                    agent=agent,
                    agent_maintenance=maintenance,
                    create_dmg=False,
                )

            with patch.object(macos_package, "_thin_and_sign"):
                with self.assertRaisesRegex(ValueError, "TUN"):
                    assemble()
                write(agent, macho(test_tun=True))
                manifest = assemble()
            self.assertEqual(manifest["components"]["root_agent"], "included_tun_test_enabled")
            self.assertFalse(manifest["production_capable"])
            self.assertEqual(manifest["validation"]["system_utun_network_acceptance"], "not_run")
            self.assertTrue(
                (root / "out/usque-v0.3.5-macos-arm64-tun-test.manifest.json").is_file()
            )

    def test_names_are_architecture_specific_and_reject_path_injection(self) -> None:
        self.assertEqual(
            macos_package.artifact_name("0.3.3", "arm64"), "usque-v0.3.3-macos-arm64.dmg"
        )
        self.assertEqual(
            macos_package.artifact_name("0.3.4-beta.1", "x86_64"),
            "usque-v0.3.4-beta.1-macos-x86_64.dmg",
        )
        for version, architecture in (
            ("../0.3.3", "arm64"),
            ("0.3.3\n", "arm64"),
            ("01.3.3", "arm64"),
            ("0.3.3", "x64"),
        ):
            with self.assertRaises(ValueError):
                macos_package.artifact_name(version, architecture)

    def test_macho_checks_minimum_os_architecture_cpu_and_platform_without_execution(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "inert"
            for arch in macos_package.ARCHITECTURES:
                path.write_bytes(macho(arch))
                self.assertEqual(macos_package.inspect_macho(path, arch)["minimum_macos"], "13.0.0")
                other = "arm64" if arch == "x86_64" else "x86_64"
                with self.assertRaises(ValueError):
                    macos_package.inspect_macho(path, other)
            for invalid in (
                macho(minimum=0x000D0001),
                macho(minimum=0),
                macho(subtype=2),
                macho("x86_64", subtype=8),
                macho(target_platform=2),
                macho()[:-1],
                b"\xcf\xfa\xed\xfe",
            ):
                path.write_bytes(invalid)
                with self.assertRaises(ValueError):
                    macos_package.inspect_macho(path, "arm64")

    def test_universal_framework_must_be_thinned_and_overlapping_slices_are_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "inert"
            arm, intel = macho(), macho("x86_64")
            header = struct.pack(">II", 0xCAFEBABE, 2)
            entries = struct.pack(">5I", 0x0100000C, 0, 48, len(arm), 0)
            entries += struct.pack(">5I", 0x01000007, 3, 48 + len(arm), len(intel), 0)
            path.write_bytes(header + entries + arm + intel)
            self.assertEqual(
                macos_package.inspect_macho(path, "arm64", universal=True)["architectures"],
                ["arm64", "x86_64"],
            )
            with self.assertRaises(ValueError):
                macos_package.inspect_macho(path, "arm64")
            overlapping = bytearray(path.read_bytes())
            struct.pack_into(">I", overlapping, 36, 48)
            path.write_bytes(overlapping)
            with self.assertRaises(ValueError):
                macos_package.inspect_macho(path, "arm64", universal=True)

    def test_escape_and_dangling_symlinks_cannot_enter_a_package(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            app = root / "Usque.app"
            app.mkdir()
            outside = root / "private-file"
            outside.write_text("fixture")
            link = app / "link"
            for target in (outside, Path("../private-file"), Path("missing")):
                symlink_fixture(link, target)
                with self.assertRaises((ValueError, FileNotFoundError)):
                    macos_package.bundle_files(app)
                link.unlink()

    def test_assembly_connects_engine_and_helper_layout_and_fails_mixed_architecture(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, prototype, engine = root / "GUI.app", root / "Prototype.app", root / "engine"
            flutter_fixture(source)
            prototype_fixture(prototype)
            engine.write_bytes(macho())
            # Existing GUI builds sometimes carry an old Engine in Resources.
            write(source / "Contents/Resources/usque-engine", b"old engine")
            destination = root / "Usque.app"
            with patch.object(macos_package, "run", return_value=""):
                reports = macos_package.assemble_app(
                    source, engine, prototype, destination, "arm64", "0.3.3", "29"
                )
            self.assertEqual(len(reports), 9)
            compatibility = destination / "Contents/Resources/usque-engine"
            self.assertTrue(compatibility.is_symlink())
            self.assertEqual(compatibility.resolve().parent.name, "MacOS")
            self.assertEqual(compatibility.read_bytes(), engine.read_bytes())
            self.assertTrue((destination / "Contents/Helpers/usque-macos-control").is_file())
            write(destination / "Contents/Helpers/usque-macos-control", macho("x86_64"))
            with self.assertRaises(ValueError):
                macos_package.inspect_bundle(destination, "arm64")

    def test_developer_manifest_hashes_files_and_cannot_advertise_production(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, prototype, engine = root / "GUI.app", root / "Prototype.app", root / "engine"
            flutter_fixture(source, "x86_64")
            prototype_fixture(prototype, "x86_64")
            engine.write_bytes(macho("x86_64"))
            output = root / "result"
            with patch.object(macos_package, "run", return_value=""):
                manifest = macos_package.package(
                    source, engine, prototype, output, "x86_64", "0.3.3", "29", create_dmg=False
                )
            self.assertFalse(manifest["production_capable"])
            self.assertFalse(manifest["automatic_installation_enabled"])
            self.assertFalse(manifest["notarized"])
            self.assertEqual(
                manifest["components"]["proton_guest_registration"], "unavailable_on_macos"
            )
            self.assertNotIn("cef_locales", manifest["packaging"])
            self.assertNotIn("proton_cef_verification", manifest["components"])
            self.assertEqual(manifest["validation"]["intel_native_execution"], "not_run")
            self.assertEqual(
                manifest["files"][0]["sha256"],
                macos_package.digest(output / "Usque.app" / manifest["files"][0]["path"]),
            )
            self.assertFalse(list(output.glob("*.dmg")))
            document = json.loads(next(output.glob("*.spdx.json")).read_text())
            self.assertEqual(document["spdxVersion"], "SPDX-2.3")
            self.assertEqual(len(document["files"]), len(manifest["files"]))
            info_path = output / "Usque.app/Contents/Info.plist"
            info = plistlib.loads(info_path.read_bytes())
            for key in (
                "UsqueProductionCapable",
                "UsqueAutomaticInstallationEnabled",
                "UsqueSignedPrototype",
            ):
                for value in (True, 0, None):
                    with self.subTest(key=key, value=value):
                        invalid = dict(info)
                        if value is None:
                            invalid.pop(key)
                        else:
                            invalid[key] = value
                        info_path.write_bytes(plistlib.dumps(invalid))
                        with self.assertRaises(ValueError):
                            macos_package.inspect_bundle(output / "Usque.app", "x86_64")

    def test_missing_or_non_executable_components_fail_verification(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            app = Path(directory) / "Usque.app"
            flutter_fixture(app)
            with self.assertRaises(ValueError):
                macos_package.inspect_bundle(app, "arm64")

    def test_maintenance_is_included_and_wrong_architecture_is_rejected(self) -> None:
        for architecture in macos_package.ARCHITECTURES:
            with (
                self.subTest(architecture=architecture),
                tempfile.TemporaryDirectory() as directory,
            ):
                root = Path(directory)
                source, prototype, engine = (
                    root / "GUI.app",
                    root / "Prototype.app",
                    root / "engine",
                )
                maintenance = root / "maintenance"
                flutter_fixture(source, architecture)
                prototype_fixture(prototype, architecture)
                engine.write_bytes(macho(architecture))
                write(maintenance, macho(architecture))
                with patch.object(macos_package, "run", return_value=""):
                    manifest = macos_package.package(
                        source,
                        engine,
                        prototype,
                        root / "output",
                        architecture,
                        "0.3.3",
                        "29",
                        create_dmg=False,
                        maintenance=maintenance,
                    )
                self.assertEqual(len(manifest["mach_o"]), 10)
                self.assertEqual(
                    manifest["components"]["atomic_update"], "helper_included_installation_disabled"
                )
                self.assertFalse(manifest["automatic_installation_enabled"])
                packaged = root / "output/Usque.app"
                self.assertEqual(
                    (packaged / "Contents/Helpers/usque-maintenance").read_bytes(),
                    maintenance.read_bytes(),
                )
                other = "arm64" if architecture == "x86_64" else "x86_64"
                maintenance.write_bytes(macho(other))
                with (
                    patch.object(macos_package, "run", return_value=""),
                    self.assertRaises(ValueError),
                ):
                    macos_package.assemble_app(
                        source,
                        engine,
                        prototype,
                        root / "mixed.app",
                        architecture,
                        "0.3.3",
                        "29",
                        maintenance=maintenance,
                    )

    def test_stale_proton_browser_outputs_are_rejected_before_copy_or_signing(self) -> None:
        for relative, directory_artifact in (
            ("Contents/Helpers/UsqueProtonVerification.app", True),
            ("Contents/Frameworks/Chromium Embedded Framework.framework", True),
            ("Contents/Frameworks/UsqueProtonVerification Helper (Renderer).app", True),
            ("Contents/MacOS/UsqueProtonVerification", False),
        ):
            with (
                self.subTest(artifact=relative),
                tempfile.TemporaryDirectory() as directory,
            ):
                root = Path(directory)
                source, prototype, engine = (
                    root / "GUI.app",
                    root / "Prototype.app",
                    root / "engine",
                )
                flutter_fixture(source)
                prototype_fixture(prototype)
                engine.write_bytes(macho())
                artifact = source / relative
                if directory_artifact:
                    artifact.mkdir(parents=True)
                else:
                    write(artifact, macho())
                destination = root / "Usque.app"
                with patch.object(macos_package, "run") as tool:
                    with self.assertRaisesRegex(ValueError, "stale browser artifacts"):
                        macos_package.assemble_app(
                            source, engine, prototype, destination, "arm64", "0.3.3", "29"
                        )
                tool.assert_not_called()
                self.assertFalse(destination.exists())
                self.assertTrue(artifact.exists())

    def test_inspection_rejects_a_stale_browser_added_to_an_otherwise_valid_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, prototype, engine = root / "GUI.app", root / "Prototype.app", root / "engine"
            flutter_fixture(source)
            prototype_fixture(prototype)
            engine.write_bytes(macho())
            destination = root / "Usque.app"
            with patch.object(macos_package, "run", return_value=""):
                macos_package.assemble_app(
                    source, engine, prototype, destination, "arm64", "0.3.3", "29"
                )
            stale = destination / "Contents/Helpers/UsqueProtonVerification.app"
            stale.mkdir()
            with self.assertRaisesRegex(ValueError, "stale browser artifacts"):
                macos_package.inspect_bundle(destination, "arm64")
            stale.rmdir()
            for path in macos_package.required_files(destination):
                if path.parent.name == "MacOS" or path.name == "usque-macos-control":
                    for mode in (0o644, 0o744, 0o645):
                        path.chmod(mode)
                        with self.subTest(non_executable=path.name, mode=mode):
                            with self.assertRaises(ValueError):
                                macos_package.inspect_bundle(destination, "arm64")
                    path.chmod(0o755)

    def test_signs_unsigned_engine_before_sealing_outer_app(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            app = Path(directory) / "Usque.app"
            flutter_fixture(app, "x86_64")
            write(app / "Contents/MacOS/usque-engine", macho("x86_64"))
            nested = app / "Contents/Helpers/Fixture.app"
            write(
                nested / "Contents/Info.plist",
                plistlib.dumps(
                    {
                        "CFBundleExecutable": "Verify",
                    }
                ),
            )
            principal = nested / "Contents/MacOS/Verify"
            write(principal, macho("x86_64"))
            write(nested / "Contents/MacOS/sidecar", macho("x86_64"))
            operations = []

            def tool(arguments):
                operations.append(arguments)
                return "_exported_fixture_symbol\n" if arguments[:2] == ["xcrun", "nm"] else ""

            with patch.object(macos_package, "run", side_effect=tool):
                macos_package._thin_and_sign(app, "x86_64")
            signed = [args[-1] for args in operations if "--sign" in args]
            self.assertNotIn(app / "Contents/MacOS/Usque", signed)
            self.assertNotIn(principal, signed)
            self.assertLess(signed.index(app / "Contents/MacOS/usque-engine"), signed.index(app))
            self.assertLess(signed.index(nested / "Contents/MacOS/sidecar"), signed.index(nested))
            self.assertLess(signed.index(nested), signed.index(app))
            self.assertEqual(operations[-1], ["codesign", "--verify", "--strict", "--deep", app])
            first_sign = next(index for index, args in enumerate(operations) if "--sign" in args)
            for binary in macos_package.macho_files(app):
                symbols = ["xcrun", "nm", "-gjU", binary]
                strip = ["xcrun", "strip", "-S", "-x", binary]
                symbol_checks = [index for index, args in enumerate(operations) if args == symbols]
                self.assertEqual(len(symbol_checks), 2)
                self.assertLess(symbol_checks[0], operations.index(strip))
                self.assertLess(operations.index(strip), symbol_checks[1])
                self.assertLess(symbol_checks[1], first_sign)

    def test_symbol_trimming_rejects_lost_exports_before_signing(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            app = Path(directory) / "Usque.app"
            flutter_fixture(app)
            operations = []
            checks = 0

            def tool(arguments):
                nonlocal checks
                operations.append(arguments)
                if arguments[:2] == ["xcrun", "nm"]:
                    checks += 1
                    return "_public_api\n" if checks == 1 else ""
                return ""

            with (
                patch.object(macos_package, "run", side_effect=tool),
                self.assertRaises(ValueError),
            ):
                macos_package._thin_and_sign(app, "arm64")
            self.assertFalse(any("--sign" in arguments for arguments in operations))
            self.assertTrue(
                any(arguments[:4] == ["xcrun", "strip", "-S", "-x"] for arguments in operations)
            )

    def test_image_is_verified_before_replacing_an_existing_artifact(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, prototype, engine = root / "GUI.app", root / "Prototype.app", root / "engine"
            flutter_fixture(source)
            prototype_fixture(prototype)
            engine.write_bytes(macho())
            output = root / "result"
            output.mkdir()
            name = macos_package.artifact_name("0.3.3", "arm64")
            previous = output / name
            previous.write_bytes(b"previous image")
            inspected = []

            def image(volume, target, volume_name, image_format, *, inspect_app):
                # Only the app is staged: no notice file joins the installer window.
                self.assertEqual([path.name for path in volume.iterdir()], ["Usque.app"])
                self.assertEqual(volume_name, "Usque Development 0.3.3 arm64")
                self.assertEqual(image_format, "ULMO")
                target.write_bytes(b"new image")
                inspect_app(target.parent / "mounted/Usque.app")
                if failing:
                    raise subprocess.CalledProcessError(1, ["hdiutil", "verify", target])

            def tool(arguments, **_):
                if arguments[:4] == ["codesign", "--verify", "--strict", "--deep"]:
                    inspected.append(Path(arguments[4]).parent.name)
                return ""

            for failing in (True, False):
                with (
                    self.subTest(failing=failing),
                    patch.object(macos_package, "run", side_effect=tool),
                    patch.object(macos_dmg, "create_disk_image", side_effect=image),
                ):
                    inspected.clear()
                    if failing:
                        with self.assertRaises(subprocess.CalledProcessError):
                            macos_package.package(
                                source, engine, prototype, output, "arm64", "0.3.3", "29"
                            )
                        self.assertEqual(previous.read_bytes(), b"previous image")
                        self.assertFalse((output / "Usque.app").exists())
                    else:
                        manifest = macos_package.package(
                            source, engine, prototype, output, "arm64", "0.3.3", "29"
                        )
                        self.assertEqual(previous.read_bytes(), b"new image")
                        self.assertEqual(
                            manifest["artifact"]["sha256"], macos_package.digest(previous)
                        )
                        self.assertTrue((output / "Usque.app").is_dir())
                    # Assembly verifies the staged app; the image check verifies its copy.
                    self.assertEqual(inspected, ["volume", "mounted"])

    def test_release_image_rechecks_identity_on_the_shipped_app_before_signing(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            app = root / "source/Usque.app"
            app.mkdir(parents=True)
            (app / "marker").write_text("built", encoding="utf-8")
            events = []

            def label(path: Path) -> str:
                return "image" if path.suffix == ".dmg" else path.parent.name

            def image(volume, target, volume_name, image_format, *, inspect_app):
                self.assertEqual([path.name for path in volume.iterdir()], ["Usque.app"])
                self.assertEqual((volume_name, image_format), ("Usque", "ULMO"))
                events.append("image")
                inspect_app(root / "mounted" / "Usque.app")
                target.write_bytes(b"image")

            def tool(arguments, **_):
                events.append(" ".join(str(value) for value in arguments[:2]))
                return ""

            with (
                patch.object(macos_dmg, "require_layout_libraries"),
                patch.object(macos_dmg, "create_disk_image", side_effect=image),
                patch.object(macos_release, "run", side_effect=tool),
                patch.object(macos_release, "sign_app"),
                patch.object(macos_release, "macho_files", return_value=[]),
                patch.object(
                    macos_release,
                    "check_source",
                    side_effect=lambda candidate, *_: (
                        events.append(f"check {label(candidate)}") or "usque-v0.4.1-macos-arm64.dmg"
                    ),
                ),
                patch.object(
                    macos_release,
                    "verify_signature",
                    side_effect=lambda path, _: events.append(f"identity {label(path)}"),
                ),
            ):
                macos_release.create_image(
                    app, "arm64", "v0.4.1", "34", root / "out", root / "kc", "id", "f" * 64
                )
            self.assertEqual(
                events,
                [
                    "check source",
                    "check volume",
                    "identity volume",
                    "image",
                    "check mounted",
                    "identity mounted",
                    "codesign --sign",
                    "hdiutil verify",
                    "identity image",
                ],
            )
            self.assertEqual((root / "out/usque-v0.4.1-macos-arm64.dmg").read_bytes(), b"image")


if __name__ == "__main__":
    unittest.main()
