"""Lay out and assemble the macOS drag-to-Applications disk image.

The Finder window shows only Usque.app and an Applications link over a branded
background. Its `.DS_Store` is written with the hash-locked `ds_store` and
`mac_alias` packages from `tool/macos_dmg_requirements.lock`; no Finder
scripting or GUI session is involved. Only the classic background alias is
recorded: Finder on macOS 26.2 and later shows no background when a `pBBk`
bookmark is present, and the alias format requires an HFS+ volume.

`python3 tool/macos_dmg.py render-background` regenerates the committed
background PNGs from the layout below without third-party imaging libraries.
"""

from __future__ import annotations

import argparse
import contextlib
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from collections.abc import Callable, Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "packaging/macos/dmg"
APP_ICONSET = ROOT / "apps/usque_gui/macos/Runner/Assets.xcassets/AppIcon.appiconset"
REQUIREMENTS = "tool/macos_dmg_requirements.lock"

APP = "Usque.app"
APPLICATIONS = "Applications"
BACKGROUND = ".background.tiff"
VOLUME_ICON = ".VolumeIcon.icns"
FILESYSTEM = "HFS+"

# Finder stores a fixed offset from the lower left, in points. Balance
# 1168- and 1552-point desktops while keeping both targets on a 1024x640 screen.
WINDOW_ORIGIN = (350, 210)
WINDOW_SIZE = (660, 380)
ICON_SIZE = 128
TEXT_SIZE = 13
ICON_LOCATIONS = {APP: (180, 176), APPLICATIONS: (480, 176)}
# Hidden entries stay below the artwork if a user shows hidden files.
HIDDEN_LOCATIONS = {
    name: (110 + 110 * index, WINDOW_SIZE[1] + 140)
    for index, name in enumerate((BACKGROUND, VOLUME_ICON, ".DS_Store", ".fseventsd"))
}

CANVAS_TOP = (0xFB, 0xFA, 0xF7)
CANVAS_BOTTOM = (0xF1, 0xEE, 0xE9)
EMBER = (0xC2, 0x50, 0x0C)
# A faint ember glow centred on the arrow; radii in points.
GLOW_ALPHA = 0.07
GLOW_RADII = (250.0, 150.0)
STROKE_RADIUS = 2.75
ARROW_WING = 15.0
# A 1x image at 72.009 dpi and a 2x image at 144.018 dpi both measure 659.92 x
# 379.95 points: never larger than the window, which would add scroll bars.
# Finder draws icon labels in black over a picture in light and dark mode, so
# the artwork stays light.
PIXELS_PER_METRE = {1: 2835, 2: 5670}

ICONSET = {
    "icon_16x16.png": 16,
    "icon_16x16@2x.png": 32,
    "icon_32x32.png": 32,
    "icon_32x32@2x.png": 64,
    "icon_128x128.png": 128,
    "icon_128x128@2x.png": 256,
    "icon_256x256.png": 256,
    "icon_256x256@2x.png": 512,
    "icon_512x512.png": 512,
    "icon_512x512@2x.png": 1024,
}


def run(arguments: list[str | Path]) -> str:
    return subprocess.check_output(  # noqa: S603 - fixed image-tool argv; no shell command text.
        [str(value) for value in arguments], text=True, stderr=subprocess.STDOUT
    )


def background_names() -> dict[int, str]:
    return {1: "background.png", 2: "background@2x.png"}


# --- Background artwork ---------------------------------------------------------------


Point = tuple[float, float]


def _segment_distance(x: float, y: float, start: Point, end: Point) -> tuple[float, float]:
    """Return the distance to a segment and the clamped position along it."""
    dx, dy = end[0] - start[0], end[1] - start[1]
    along = ((x - start[0]) * dx + (y - start[1]) * dy) / (dx * dx + dy * dy)
    along = min(1.0, max(0.0, along))
    # sqrt is correctly rounded everywhere, keeping the committed PNGs reproducible.
    ex, ey = x - start[0] - along * dx, y - start[1] - along * dy
    return math.sqrt(ex * ex + ey * ey), along


def arrow_strokes() -> list[tuple[Point, Point, float, float]]:
    """Return (start, end, start alpha, end alpha) strokes between the two icons."""
    (app_x, y), (applications_x, _) = ICON_LOCATIONS[APP], ICON_LOCATIONS[APPLICATIONS]
    gap = ICON_SIZE / 2 + 22
    tail, tip = app_x + gap, applications_x - gap
    return [
        ((tail, y), (tip - 1.5, y), 0.16, 1.0),
        ((tip, y), (tip - ARROW_WING, y - ARROW_WING), 1.0, 1.0),
        ((tip, y), (tip - ARROW_WING, y + ARROW_WING), 1.0, 1.0),
    ]


def _blend(pixels: bytearray, offset: int, alpha: float) -> None:
    for channel in range(3):
        base = pixels[offset + channel]
        pixels[offset + channel] = round(base + (EMBER[channel] - base) * alpha)


def render_background(scale: int) -> bytes:
    """Render the background as packed 8-bit RGB rows."""
    width, height = WINDOW_SIZE[0] * scale, WINDOW_SIZE[1] * scale
    pixels = bytearray()
    for row in range(height):
        t = (row + 0.5) / height
        pixels += (
            bytes(
                round(top + (bottom - top) * t)
                for top, bottom in zip(CANVAS_TOP, CANVAS_BOTTOM, strict=True)
            )
            * width
        )
    centre_x = (ICON_LOCATIONS[APP][0] + ICON_LOCATIONS[APPLICATIONS][0]) / 2
    centre_y = ICON_LOCATIONS[APP][1]
    for py in range(height):
        dy = ((py + 0.5) / scale - centre_y) / GLOW_RADII[1]
        for px in range(width):
            dx = ((px + 0.5) / scale - centre_x) / GLOW_RADII[0]
            falloff = 1 - (dx * dx + dy * dy)
            if falloff > 0:
                _blend(pixels, (py * width + px) * 3, GLOW_ALPHA * falloff * falloff)
    strokes = arrow_strokes()
    margin = STROKE_RADIUS + 2
    xs = [point[0] for stroke in strokes for point in stroke[:2]]
    ys = [point[1] for stroke in strokes for point in stroke[:2]]
    for py in range(int((min(ys) - margin) * scale), int((max(ys) + margin) * scale) + 1):
        for px in range(int((min(xs) - margin) * scale), int((max(xs) + margin) * scale) + 1):
            x, y = (px + 0.5) / scale, (py + 0.5) / scale
            alpha = 0.0
            for start, end, start_alpha, end_alpha in strokes:
                distance, along = _segment_distance(x, y, start, end)
                coverage = min(1.0, max(0.0, 0.5 - (distance - STROKE_RADIUS) * scale))
                eased = along * along * (3 - 2 * along)
                alpha = max(alpha, coverage * (start_alpha + (end_alpha - start_alpha) * eased))
            if alpha:
                _blend(pixels, (py * width + px) * 3, alpha)
    return bytes(pixels)


def encode_png(pixels: bytes, scale: int) -> bytes:
    width, height = WINDOW_SIZE[0] * scale, WINDOW_SIZE[1] * scale
    stride = width * 3
    raw = b"".join(b"\0" + pixels[row * stride : (row + 1) * stride] for row in range(height))

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        )

    density = PIXELS_PER_METRE[scale]
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"pHYs", struct.pack(">IIB", density, density, 1))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def decode_png(data: bytes) -> tuple[int, int, int, bytes]:
    """Decode an unfiltered 8-bit RGB PNG written by encode_png."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Not a PNG image")
    position, size, density, compressed = 8, None, None, b""
    while position < len(data):
        (length,) = struct.unpack_from(">I", data, position)
        kind = data[position + 4 : position + 8]
        body = data[position + 8 : position + 8 + length]
        position += 12 + length
        if kind == b"IHDR":
            width, height, depth, colour, *_ = struct.unpack(">IIBBBBB", body)
            if (depth, colour) != (8, 2):
                raise ValueError("Background PNG must be 8-bit RGB")
            size = (width, height)
        elif kind == b"pHYs":
            x, y, unit = struct.unpack(">IIB", body)
            if x != y or unit != 1:
                raise ValueError("Background PNG must declare square metric density")
            density = x
        elif kind == b"IDAT":
            compressed += body
    if size is None or density is None:
        raise ValueError("Background PNG lacks size or density")
    width, height = size
    raw = zlib.decompress(compressed)
    stride = width * 3 + 1
    if len(raw) != stride * height or any(raw[row * stride] for row in range(height)):
        raise ValueError("Background PNG rows must be unfiltered")
    pixels = b"".join(raw[row * stride + 1 : (row + 1) * stride] for row in range(height))
    return width, height, density, pixels


def write_backgrounds(directory: Path = ASSETS) -> list[Path]:
    directory.mkdir(parents=True, exist_ok=True)
    written = []
    for scale, name in background_names().items():
        path = directory / name
        path.write_bytes(encode_png(render_background(scale), scale))
        written.append(path)
    return written


# --- Finder layout --------------------------------------------------------------------


def finder_records(background_alias: bytes) -> list[tuple[str, str, object]]:
    """Return the `.DS_Store` records for the installer window."""
    (x, y), (width, height) = WINDOW_ORIGIN, WINDOW_SIZE
    records: list[tuple[str, str, object]] = [
        (".", "vSrn", ("long", 1)),
        (
            ".",
            "bwsp",
            {
                "ContainerShowSidebar": False,
                "PreviewPaneVisibility": False,
                "ShowPathbar": False,
                "ShowSidebar": False,
                "ShowStatusBar": False,
                "ShowTabView": False,
                "ShowToolbar": False,
                "SidebarWidth": 180,
                "WindowBounds": f"{{{{{x}, {y}}}, {{{width}, {height}}}}}",
            },
        ),
        (
            ".",
            "icvp",
            {
                "viewOptionsVersion": 1,
                "arrangeBy": "none",
                "backgroundType": 2,
                "backgroundImageAlias": background_alias,
                "backgroundColorRed": 1.0,
                "backgroundColorGreen": 1.0,
                "backgroundColorBlue": 1.0,
                "gridOffsetX": 0.0,
                "gridOffsetY": 0.0,
                "gridSpacing": 100.0,
                "iconSize": float(ICON_SIZE),
                "labelOnBottom": True,
                "scrollPositionX": 0.0,
                "scrollPositionY": 0.0,
                "showIconPreview": False,
                "showItemInfo": False,
                "textSize": float(TEXT_SIZE),
            },
        ),
        (".", "icvl", ("type", b"icnv")),
    ]
    for name, location in {**ICON_LOCATIONS, **HIDDEN_LOCATIONS}.items():
        records.append((name, "Iloc", location))
    return records


def require_layout_libraries():
    try:
        from ds_store import DSStore
        from mac_alias import Alias
    except ImportError as error:
        raise ValueError(
            "The disk-image window layout requires the locked ds_store and mac_alias "
            f"packages: python3 -m pip install --require-hashes --only-binary=:all: "
            f"-r {REQUIREMENTS}"
        ) from error
    return DSStore, Alias


def write_layout(mount: Path) -> None:
    DSStore, Alias = require_layout_libraries()
    # mac_alias derives volume-relative paths from statfs, which reports the
    # resolved mount point, so pass a resolved path.
    alias = Alias.for_file(str((mount / BACKGROUND).resolve())).to_bytes()
    with DSStore.open(str(mount / ".DS_Store"), "w+") as store:
        for name, code, value in finder_records(alias):
            store[name][code] = value


def check_layout(mount: Path, volume_name: str) -> None:
    """Reject an image whose window would not show the intended layout."""
    DSStore, Alias = require_layout_libraries()
    visible = {path.name for path in mount.iterdir() if not path.name.startswith(".")}
    if visible != {APP, APPLICATIONS}:
        raise ValueError(f"Disk image window must show only the app and Applications: {visible}")
    if not (mount / APP).is_dir() or (mount / APP).is_symlink():
        raise ValueError("Disk image app bundle is missing")
    if os.readlink(mount / APPLICATIONS) != "/Applications":
        raise ValueError("Disk image Applications link is incorrect")
    for name in (BACKGROUND, VOLUME_ICON, ".DS_Store"):
        path = mount / name
        if path.is_symlink() or not path.is_file() or path.stat().st_size == 0:
            raise ValueError(f"Disk image layout file is missing: {name}")
    with DSStore.open(str(mount / ".DS_Store"), "r") as store:
        if any(entry.code == b"pBBk" for entry in store):
            raise ValueError("Background bookmarks hide the background on current macOS")
        try:
            view = store["."]["icvp"]
            window = store["."]["bwsp"]
            locations = {name: store[name]["Iloc"] for name in ICON_LOCATIONS}
        except KeyError as error:
            raise ValueError(f"Disk image window layout is incomplete: {error}") from None
    background = view.get("backgroundImageAlias")
    if view.get("backgroundType") != 2 or not isinstance(background, bytes):
        raise ValueError("Disk image window has no background picture")
    alias = Alias.from_bytes(background)
    expected = {code: value for name, code, value in finder_records(background) if name == "."}
    if (
        alias.volume.name != volume_name
        or alias.target.filename != BACKGROUND
        or locations != ICON_LOCATIONS
        or window != expected["bwsp"]
        or view != expected["icvp"]
    ):
        raise ValueError("Disk image window layout differs from the expected design")


# --- Image assembly -------------------------------------------------------------------


def stage_assets(volume: Path, work: Path) -> None:
    """Add the Retina background and volume icon to the staged volume."""
    images = [ASSETS / name for name in background_names().values()]
    for scale, image in zip(background_names(), images, strict=True):
        width, height, density, _ = decode_png(image.read_bytes())
        if (width, height, density) != (
            WINDOW_SIZE[0] * scale,
            WINDOW_SIZE[1] * scale,
            PIXELS_PER_METRE[scale],
        ):
            raise ValueError(f"{image.name} does not match the {scale}x window size")
    run(["tiffutil", "-cathidpicheck", *images, "-out", volume / BACKGROUND])
    iconset = work / "VolumeIcon.iconset"
    iconset.mkdir()
    for name, size in ICONSET.items():
        shutil.copyfile(APP_ICONSET / f"app_icon_{size}.png", iconset / name)
    run(["iconutil", "-c", "icns", "-o", volume / VOLUME_ICON, iconset])


def image_megabytes(volume: Path) -> int:
    """Size a scratch HFS+ image with room for the layout and filesystem metadata."""
    total = 0
    for directory, _, files in os.walk(volume):
        for name in files:
            total += -(-os.lstat(Path(directory) / name).st_size // 4096) * 4096
    return math.ceil(total * 1.2 / (1024 * 1024)) + 32


def _detach(mount: Path) -> None:
    error = None
    for delay in (0, 1, 2, 4):
        time.sleep(delay)
        try:
            run(["hdiutil", "detach", mount])
            return
        except subprocess.CalledProcessError as failure:
            # Spotlight or fseventsd can briefly hold a freshly written volume.
            error = failure
    try:
        run(["hdiutil", "detach", "-force", mount])
    except subprocess.CalledProcessError:
        raise error from None


@contextlib.contextmanager
def attached(image: Path, root: Path, volume_name: str, *, writable: bool) -> Iterator[Path]:
    root.mkdir()
    run(
        [
            "hdiutil",
            "attach",
            image,
            "-nobrowse",
            "-noautoopen",
            "-noverify",
            *([] if writable else ["-readonly"]),
            "-mountroot",
            root,
        ]
    )
    # The mount directory carries the volume name, as /Volumes/<name> would.
    mount = (root / volume_name).resolve()
    try:
        if not os.path.ismount(mount):
            raise ValueError(f"Disk image did not mount at {mount}")
        yield mount
    finally:
        if os.path.ismount(mount):
            _detach(mount)


def create_disk_image(
    volume: Path,
    image: Path,
    volume_name: str,
    image_format: str,
    *,
    inspect_app: Callable[[Path], None] | None = None,
) -> None:
    """Build a compressed image from a staged volume containing only Usque.app.

    The staged app is copied by hdiutil exactly as before; the layout is
    written on a scratch read-write image, then the converted image is mounted
    read-only to check the shipped window and, optionally, the shipped app.
    """
    require_layout_libraries()
    if {path.name for path in volume.iterdir()} != {APP}:
        raise ValueError("The staged disk-image volume must contain only Usque.app")
    if "/" in volume_name or ":" in volume_name or not volume_name.strip():
        raise ValueError("Invalid disk-image volume name")
    work = Path(tempfile.mkdtemp(prefix=".usque-dmg-", dir=image.parent))
    try:
        (volume / APPLICATIONS).symlink_to("/Applications")
        stage_assets(volume, work)
        scratch = work / "layout.dmg"
        run(
            [
                "hdiutil",
                "create",
                "-srcfolder",
                volume,
                "-volname",
                volume_name,
                "-fs",
                FILESYSTEM,
                "-format",
                "UDRW",
                "-size",
                f"{image_megabytes(volume)}m",
                scratch,
            ]
        )
        with attached(scratch, work / "write", volume_name, writable=True) as mount:
            write_layout(mount)
            run(["SetFile", "-a", "C", mount])
            shutil.rmtree(mount / ".Trashes", ignore_errors=True)
        run(["hdiutil", "convert", scratch, "-format", image_format, "-o", image])
        with attached(image, work / "check", volume_name, writable=False) as mount:
            check_layout(mount, volume_name)
            if inspect_app is not None:
                inspect_app(mount / APP)
        run(["hdiutil", "verify", image])
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    render = commands.add_parser("render-background", help="Regenerate the background PNGs")
    render.add_argument("--output", type=Path, default=ASSETS)
    arguments = parser.parse_args()
    for path in write_backgrounds(arguments.output):
        print(path)


if __name__ == "__main__":
    sys.exit(main())
