from __future__ import annotations

import datetime
import os
import subprocess
import sys
import tempfile
import unittest
from contextlib import contextmanager
from pathlib import Path
from unittest.mock import patch

import macos_dmg

try:
    from ds_store import DSStore
    from ds_store.store import DSStoreEntry
    from mac_alias import ALIAS_FIXED_DISK, ALIAS_KIND_FILE, Alias, TargetInfo, VolumeInfo
except ImportError:
    DSStore = None

# CI installs tool/macos_dmg_requirements.lock; never let it skip the real-library checks.
REQUIRE_LIBRARIES = bool(os.environ.get("CI"))


def relative_luminance(rgb: bytes) -> float:
    def linear(value: int) -> float:
        value /= 255
        return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4

    red, green, blue = (linear(value) for value in rgb)
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue


class BackgroundTests(unittest.TestCase):
    def test_committed_backgrounds_are_the_generated_retina_pair(self) -> None:
        for scale, name in macos_dmg.background_names().items():
            with self.subTest(scale=scale):
                width, height, density, pixels = macos_dmg.decode_png(
                    (macos_dmg.ASSETS / name).read_bytes()
                )
                window_width, window_height = macos_dmg.WINDOW_SIZE
                self.assertEqual((width, height), (window_width * scale, window_height * scale))
                self.assertEqual(density, macos_dmg.PIXELS_PER_METRE[scale])
                # An image larger than the window in points adds scroll bars.
                points = 72 / (density * 0.0254)
                self.assertLessEqual(width * points, window_width)
                self.assertLessEqual(height * points, window_height)
                self.assertGreater(width * points, window_width - 0.5)
                self.assertEqual(
                    pixels,
                    macos_dmg.render_background(scale),
                    "regenerate with: python3 tool/macos_dmg.py render-background",
                )

    def test_black_labels_stay_readable_on_the_artwork(self) -> None:
        # Finder draws icon labels in black over a picture in light and dark mode.
        pixels = macos_dmg.render_background(1)
        width = macos_dmg.WINDOW_SIZE[0]
        label_top = macos_dmg.ICON_SIZE // 2
        for name, (x, y) in macos_dmg.ICON_LOCATIONS.items():
            darkest = min(
                relative_luminance(
                    pixels[(row * width + column) * 3 : (row * width + column) * 3 + 3]
                )
                for row in range(y + label_top, y + label_top + 3 * macos_dmg.TEXT_SIZE)
                for column in range(x - 60, x + 60)
            )
            with self.subTest(name=name):
                self.assertGreaterEqual((darkest + 0.05) / 0.05, 15)

    def test_png_codec_round_trips_and_rejects_other_images(self) -> None:
        pixels = macos_dmg.render_background(1)
        self.assertEqual(macos_dmg.decode_png(macos_dmg.encode_png(pixels, 1))[3], pixels)
        with self.assertRaisesRegex(ValueError, "Not a PNG"):
            macos_dmg.decode_png(b"GIF89a")


class LayoutTests(unittest.TestCase):
    def test_icons_fit_the_window_and_the_arrow_stays_between_them(self) -> None:
        width, height = macos_dmg.WINDOW_SIZE
        half = macos_dmg.ICON_SIZE / 2
        for x, y in macos_dmg.ICON_LOCATIONS.values():
            self.assertTrue(half <= x <= width - half)
            # Leave room for a two-line label below the icon.
            self.assertTrue(half <= y and y + half + 3 * macos_dmg.TEXT_SIZE <= height)
        app_edge = macos_dmg.ICON_LOCATIONS[macos_dmg.APP][0] + half
        applications_edge = macos_dmg.ICON_LOCATIONS[macos_dmg.APPLICATIONS][0] - half
        for start, end, *_ in macos_dmg.arrow_strokes():
            for x, _ in (start, end):
                self.assertGreater(x - macos_dmg.STROKE_RADIUS, app_edge)
                self.assertLess(x + macos_dmg.STROKE_RADIUS, applications_edge)
        for _, y in macos_dmg.HIDDEN_LOCATIONS.values():
            self.assertGreater(y - half, height)

    def test_records_hide_window_chrome_and_use_only_the_classic_alias(self) -> None:
        records = macos_dmg.finder_records(b"alias")
        self.assertNotIn("pBBk", {code for _, code, _ in records})
        window = {code: value for name, code, value in records if name == "."}
        self.assertEqual(window["icvp"]["backgroundType"], 2)
        self.assertEqual(window["icvp"]["backgroundImageAlias"], b"alias")
        self.assertEqual(window["icvp"]["iconSize"], 128.0)
        self.assertEqual(window["bwsp"]["WindowBounds"], "{{350, 210}, {660, 380}}")
        self.assertFalse(
            [key for key, value in window["bwsp"].items() if key.startswith("Show") and value]
        )
        self.assertEqual(window["icvl"], ("type", b"icnv"))
        locations = {name: value for name, code, value in records if code == "Iloc"}
        for name, location in macos_dmg.ICON_LOCATIONS.items():
            self.assertEqual(locations[name], location)

    def test_finder_window_fits_compact_and_balances_common_desktops(self) -> None:
        left, bottom = macos_dmg.WINDOW_ORIGIN
        width, height = macos_dmg.WINDOW_SIZE
        self.assertLessEqual(left + width, 1024)
        self.assertLessEqual(bottom + height + 40, 640)
        for w, h in ((1168, 660), (1552, 876)):
            self.assertLessEqual(abs(left + width / 2 - w / 2), 100)
            self.assertLessEqual(abs(bottom + height / 2 - h / 2), 75)

    def test_missing_layout_libraries_name_the_locked_install(self) -> None:
        with (
            patch.dict(sys.modules, {"ds_store": None}),
            self.assertRaisesRegex(ValueError, "macos_dmg_requirements.lock"),
        ):
            macos_dmg.require_layout_libraries()


@unittest.skipUnless(
    DSStore is not None or REQUIRE_LIBRARIES, "install tool/macos_dmg_requirements.lock"
)
class LockedLibraryTests(unittest.TestCase):
    def setUp(self) -> None:
        if DSStore is None:
            self.fail("CI must install tool/macos_dmg_requirements.lock")

    @staticmethod
    def alias(volume: str) -> bytes:
        # Mirror Alias.for_file on a mounted image: UTF-8 bytes names, volume-root parent.
        when = datetime.datetime(2026, 12, 21, tzinfo=datetime.timezone.utc)
        name, filename = volume.encode(), macos_dmg.BACKGROUND.encode()
        alias = Alias()
        alias.volume = VolumeInfo(name, when, b"H+", ALIAS_FIXED_DISK, 0, b"\0\0")
        alias.target = TargetInfo(ALIAS_KIND_FILE, filename, 2, 20, when, b"\0" * 4, b"\0" * 4)
        alias.target.folder_name = name
        alias.target.posix_path = b"/" + filename
        return alias.to_bytes()

    def mount(self, root: Path, *, alias_volume: str = "Usque", records=None) -> Path:
        mount = root / "Usque"
        (mount / "Usque.app/Contents").mkdir(parents=True)
        (mount / "Applications").symlink_to("/Applications")
        for name in (macos_dmg.BACKGROUND, macos_dmg.VOLUME_ICON):
            (mount / name).write_bytes(b"asset")
        with DSStore.open(str(mount / ".DS_Store"), "w+") as store:
            for name, code, value in records or macos_dmg.finder_records(self.alias(alias_volume)):
                store[name][code] = value
        return mount

    def test_written_layout_passes_and_drift_is_rejected(self) -> None:
        moved = [
            (
                name,
                code,
                (value[0] + 10, value[1]) if name == macos_dmg.APP and code == "Iloc" else value,
            )
            for name, code, value in macos_dmg.finder_records(self.alias("Usque"))
        ]
        cases = {
            "accepted": ({}, None, None),
            "notice file": (
                {},
                lambda mount: (mount / "READ ME.txt").write_text("x"),
                "only the app",
            ),
            "bookmark": (
                {},
                lambda mount: self.add_bookmark(mount),
                "Background bookmarks",
            ),
            "other volume": ({"alias_volume": "Other"}, None, "differs"),
            "moved icon": ({"records": moved}, None, "differs"),
        }
        for label, (options, change, error) in cases.items():
            with self.subTest(label), tempfile.TemporaryDirectory() as directory:
                mount = self.mount(Path(directory), **options)
                if change:
                    change(mount)
                if error is None:
                    macos_dmg.check_layout(mount, "Usque")
                else:
                    with self.assertRaisesRegex(ValueError, error):
                        macos_dmg.check_layout(mount, "Usque")

    @staticmethod
    def add_bookmark(mount: Path) -> None:
        with DSStore.open(str(mount / ".DS_Store"), "r+") as store:
            store.insert(DSStoreEntry(".", b"pBBk", b"ustr", "/.background.tiff"))


class AssemblyTests(unittest.TestCase):
    def test_image_is_laid_out_converted_checked_and_verified_in_order(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            volume = root / "volume"
            (volume / "Usque.app").mkdir(parents=True)
            image = root / "usque.dmg"
            events = []

            def tool(arguments):
                arguments = [str(value) for value in arguments]
                if arguments[0] == "tiffutil":
                    self.assertEqual(arguments[1], "-cathidpicheck")
                    Path(arguments[-1]).write_bytes(b"tiff")
                elif arguments[0] == "iconutil":
                    self.assertEqual(len(list(Path(arguments[-1]).iterdir())), 10)
                    Path(arguments[arguments.index("-o") + 1]).write_bytes(b"icns")
                elif arguments[:2] == ["hdiutil", "create"]:
                    self.assertEqual(arguments[arguments.index("-fs") + 1], "HFS+")
                    self.assertEqual(arguments[arguments.index("-format") + 1], "UDRW")
                    self.assertEqual(
                        {path.name for path in volume.iterdir()},
                        {"Usque.app", "Applications", ".background.tiff", ".VolumeIcon.icns"},
                    )
                    Path(arguments[-1]).write_bytes(b"scratch")
                elif arguments[:2] == ["hdiutil", "convert"]:
                    self.assertEqual(arguments[arguments.index("-format") + 1], "ULMO")
                    Path(arguments[-1]).write_bytes(b"compressed")
                events.append(" ".join(arguments[:2]))
                return ""

            @contextmanager
            def attached(_, mount_root, volume_name, *, writable):
                self.assertEqual(volume_name, "Usque")
                events.append("attach " + ("read-write" if writable else "read-only"))
                mount = mount_root / volume_name
                mount.mkdir(parents=True)
                yield mount
                events.append("detach")

            with (
                patch.object(macos_dmg, "run", side_effect=tool),
                patch.object(macos_dmg, "attached", attached),
                patch.object(macos_dmg, "require_layout_libraries"),
                patch.object(
                    macos_dmg, "write_layout", side_effect=lambda _: events.append("layout")
                ),
                patch.object(
                    macos_dmg, "check_layout", side_effect=lambda *_: events.append("check")
                ),
            ):
                macos_dmg.create_disk_image(
                    volume,
                    image,
                    "Usque",
                    "ULMO",
                    inspect_app=lambda app: events.append("inspect " + app.name),
                )
            self.assertEqual(
                events,
                [
                    "tiffutil -cathidpicheck",
                    "iconutil -c",
                    "hdiutil create",
                    "attach read-write",
                    "layout",
                    "SetFile -a",
                    "detach",
                    "hdiutil convert",
                    "attach read-only",
                    "check",
                    "inspect Usque.app",
                    "detach",
                    "hdiutil verify",
                ],
            )
            self.assertEqual(image.read_bytes(), b"compressed")
            self.assertEqual(sorted(path.name for path in root.iterdir()), ["usque.dmg", "volume"])

    def test_extra_staged_files_are_rejected_before_any_tool_runs(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            volume = Path(directory) / "volume"
            (volume / "Usque.app").mkdir(parents=True)
            (volume / "READ ME.txt").write_text("notice", encoding="utf-8")
            with (
                patch.object(macos_dmg, "run") as run,
                patch.object(macos_dmg, "require_layout_libraries"),
                self.assertRaisesRegex(ValueError, "only Usque.app"),
            ):
                macos_dmg.create_disk_image(volume, Path(directory) / "x.dmg", "Usque", "ULMO")
            run.assert_not_called()

    def test_attach_failure_to_mount_is_reported_without_detaching(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            with (
                patch.object(macos_dmg, "run", return_value="") as run,
                self.assertRaisesRegex(ValueError, "did not mount"),
                macos_dmg.attached(Path("x.dmg"), Path(directory) / "m", "Usque", writable=False),
            ):
                pass
            self.assertEqual(run.call_count, 1)
            self.assertIn("-readonly", run.call_args.args[0])

    def test_busy_volume_detach_retries_then_forces(self) -> None:
        busy = subprocess.CalledProcessError(16, ["hdiutil", "detach"])
        for forced_ok in (True, False):
            calls = []

            def tool(arguments, forced_ok=forced_ok, calls=calls):
                calls.append(arguments)
                if "-force" in arguments and forced_ok:
                    return ""
                raise busy

            with (
                self.subTest(forced_ok=forced_ok),
                patch.object(macos_dmg.time, "sleep"),
                patch.object(macos_dmg, "run", side_effect=tool),
            ):
                if forced_ok:
                    macos_dmg._detach(Path("/mnt/Usque"))
                else:
                    with self.assertRaises(subprocess.CalledProcessError) as raised:
                        macos_dmg._detach(Path("/mnt/Usque"))
                    self.assertIs(raised.exception, busy)
                self.assertEqual(len(calls), 5)
                self.assertIn("-force", calls[-1])


if __name__ == "__main__":
    unittest.main()
