#!/usr/bin/env python3
"""Writes each brand's placeholder app icon and launch screen assets.

For every brand in design/tokens.json this writes ios/Brands/<id>/Assets.xcassets:
  * AppIcon: a 1024 px icon (RGB, no alpha, as App Store Connect requires):
    the brand's initials in its dark accent on the dark background, over an
    accent bar;
  * LaunchBackground: the dark background colour;
  * LaunchMark: the same initials on a transparent ground, for the launch screen.

These are placeholders until a brand's real icon arrives: put app-icon.png
(1024 px, no alpha) and launch-mark.png in design/brands/<id> and they are used
instead, or leave a brand alone with --skip <id>. Standard library only (zlib and struct write the PNGs); the
letters come from a small 5x7 bitmap font, so the output is identical on
every machine. Run it by hand after adding a brand:
  python3 ios/scripts/gen_brand_assets.py
"""
import json
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOKENS = ROOT / "design" / "tokens.json"
BRANDS = ROOT / "ios" / "Brands"

# 5x7 capitals, one row per entry, the high bit of five on the left.
FONT = {
    "A": [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], "B": [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
    "C": [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E], "D": [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
    "E": [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F], "F": [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
    "G": [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F], "H": [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
    "I": [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], "J": [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
    "K": [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11], "L": [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
    "M": [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11], "N": [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
    "O": [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], "P": [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
    "Q": [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D], "R": [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
    "S": [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E], "T": [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
    "U": [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], "V": [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
    "W": [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A], "X": [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
    "Y": [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04], "Z": [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
}


def rgb(text):
    v = int(text.lstrip("#"), 16)
    return (v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF)


def initials(name):
    """The capitals of the name, at most three: Talyon -> JT, Partner Brand -> TMT."""
    caps = [c for c in name if c in FONT]
    if not caps:
        caps = [w[0].upper() for w in name.split() if w and w[0].upper() in FONT]
    return "".join(caps[:3]) or "GD"


def png(width, height, pixels, alpha):
    """pixels: a bytearray of rows, RGB or RGBA."""
    channels = 4 if alpha else 3
    stride = width * channels
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        raw += pixels[y * stride:(y + 1) * stride]

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", width, height, 8, 6 if alpha else 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")


def canvas(width, height, fill):
    return bytearray(bytes(fill) * (width * height))


def rect(pixels, width, x0, y0, w, h, colour):
    channels = len(colour)
    for y in range(y0, y0 + h):
        start = (y * width + x0) * channels
        pixels[start:start + w * channels] = bytes(colour) * w


def letters(pixels, width, text, cell, x0, y0, colour):
    x = x0
    for ch in text:
        for row, bits in enumerate(FONT[ch]):
            for col in range(5):
                if bits & (0x10 >> col):
                    rect(pixels, width, x + col * cell, y0 + row * cell, cell, cell, colour)
        x += 6 * cell


def text_width(text, cell):
    return (6 * len(text) - 1) * cell


def icon(brand, background):
    size = 1024
    accent = rgb(brand["accent"]["dark"])
    mark = initials(brand["name"])
    cell = min(64, (size * 64 // 100) // (6 * len(mark) - 1))
    pixels = canvas(size, size, background)
    tw = text_width(mark, cell)
    top = (size - 7 * cell) // 2 - cell
    letters(pixels, size, mark, cell, (size - tw) // 2, top, accent)
    bar_w = tw
    rect(pixels, size, (size - bar_w) // 2, top + 7 * cell + cell, bar_w, max(cell // 2, 8), accent)
    return png(size, size, pixels, alpha=False)


def launch_mark(brand):
    accent = rgb(brand["accent"]["dark"]) + (255,)
    mark = initials(brand["name"])
    cell = 12
    width = text_width(mark, cell) + 2 * cell
    height = 7 * cell + 2 * cell
    pixels = canvas(width, height, (0, 0, 0, 0))
    letters(pixels, width, mark, cell, cell, cell, accent)
    return png(width, height, pixels, alpha=True)


def drawn(brand, name):
    """The brand's real artwork in design/brands/<id>, once it has some."""
    path = ROOT / "design" / "brands" / brand["id"] / name
    return path.read_bytes() if path.is_file() else None


def write_json(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(json.dumps(obj, indent=2) + "\n")


def write_bytes(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def main(argv):
    skip = set()
    if "--skip" in argv:
        i = argv.index("--skip")
        skip = set(argv[i + 1].split(",")) if i + 1 < len(argv) else set()
    tokens = json.loads(TOKENS.read_text(encoding="utf-8"))
    background = rgb(tokens["base"]["color"]["dark"]["background"])
    info = {"author": "xcode", "version": 1}
    for brand in tokens["brands"]:
        if brand["id"] in skip:
            continue
        catalog = BRANDS / brand["id"] / "Assets.xcassets"
        write_json(catalog / "Contents.json", {"info": info})
        write_bytes(catalog / "AppIcon.appiconset" / "AppIcon.png", drawn(brand, "app-icon.png") or icon(brand, background))
        write_json(catalog / "AppIcon.appiconset" / "Contents.json", {
            "images": [{"filename": "AppIcon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"}],
            "info": info,
        })
        r, g, b = background
        write_json(catalog / "LaunchBackground.colorset" / "Contents.json", {
            "colors": [{"color": {"color-space": "srgb", "components": {
                "alpha": "1.000", "red": "0x%02X" % r, "green": "0x%02X" % g, "blue": "0x%02X" % b}}, "idiom": "universal"}],
            "info": info,
        })
        write_bytes(catalog / "LaunchMark.imageset" / "LaunchMark.png", drawn(brand, "launch-mark.png") or launch_mark(brand))
        write_json(catalog / "LaunchMark.imageset" / "Contents.json", {
            "images": [{"filename": "LaunchMark.png", "idiom": "universal", "scale": "3x"}],
            "info": info,
        })
        print(f"wrote ios/Brands/{brand['id']}/Assets.xcassets ({initials(brand['name'])})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
