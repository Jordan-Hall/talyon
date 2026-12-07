#!/usr/bin/env python3
"""Writes ios/GoldDesk/Theme/Tokens.swift from design/tokens.json.

design/tokens.json is the design system's source of truth (docs/DESIGN.md);
Android's Theme.kt mirrors it and BrandTokensTest pins the two together. iOS
does not copy the values by hand: this script turns them into Swift, and CI
runs it with --check so the Swift can never drift from the tokens.

It also refuses a brand that fails the design's checks, the same ones as
Android's BrandTokensTest:
  * WCAG contrast: accent.dark on the dark background >= 3.0, accent.onDark
    on accent.dark >= 4.5, accent.light on the light background >= 4.5,
    accent.onLight on accent.light >= 4.5;
  * the dark accent at least ΔE76 15 from standard profit, loss and caution;
  * every GDBrandId in ios/project.yml names a brand in the tokens and has
    its asset catalogue under ios/Brands/<id>/ (gen_brand_assets.py).

Standard library only. Usage:
  python3 ios/scripts/gen_tokens.py          # write Tokens.swift
  python3 ios/scripts/gen_tokens.py --check  # fail if it is out of date
"""
import json
import math
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOKENS = ROOT / "design" / "tokens.json"
OUT = ROOT / "ios" / "GoldDesk" / "Theme" / "Tokens.swift"
PROJECT = ROOT / "ios" / "project.yml"
BRANDS_DIR = ROOT / "ios" / "Brands"


def hex_value(text):
    t = text.strip().lstrip("#")
    if not re.fullmatch(r"[0-9A-Fa-f]{6}", t):
        raise SystemExit(f"not a #RRGGBB colour: {text!r}")
    return int(t, 16)


def swift_hex(text):
    return "0x%06X" % hex_value(text)


def swift_string(text):
    out = []
    for ch in text:
        if ch in '"\\':
            out.append("\\" + ch)
        elif 32 <= ord(ch) < 127:
            out.append(ch)
        else:
            out.append("\\u{%X}" % ord(ch))
    return '"' + "".join(out) + '"'


def swift_number(value):
    if isinstance(value, bool):
        raise SystemExit("expected a number, got a boolean")
    if float(value).is_integer():
        return str(int(value))
    return repr(float(value))


def ident(name):
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
        raise SystemExit(f"not usable as a Swift name: {name!r}")
    return name


# ---- checks -----------------------------------------------------------------

def luminance(rgb):
    def ch(v):
        c = v / 255.0
        return c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4
    return 0.2126 * ch(rgb >> 16 & 0xFF) + 0.7152 * ch(rgb >> 8 & 0xFF) + 0.0722 * ch(rgb & 0xFF)


def contrast(a, b):
    x, y = luminance(a), luminance(b)
    return (max(x, y) + 0.05) / (min(x, y) + 0.05)


def lab(rgb):
    def lin(v):
        c = v / 255.0
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    r, g, b = lin(rgb >> 16 & 0xFF), lin(rgb >> 8 & 0xFF), lin(rgb & 0xFF)
    x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883

    def f(t):
        return t ** (1.0 / 3.0) if t > 0.008856 else 7.787 * t + 16.0 / 116
    return (116 * f(y) - 16, 500 * (f(x) - f(y)), 200 * (f(y) - f(z)))


def delta_e(a, b):
    p, q = lab(a), lab(b)
    return math.sqrt(sum((p[i] - q[i]) ** 2 for i in range(3)))


def check(tokens):
    problems = []
    base = tokens["base"]
    color = base["color"]
    minimum = base["contrast"]
    dark_bg = hex_value(color["dark"]["background"])
    light_bg = hex_value(color["light"]["background"])
    std = color["direction"]["standard"]["dark"]
    others = {
        "profit": hex_value(std["up"]),
        "loss": hex_value(std["down"]),
        "caution": hex_value(color["status"]["caution"]["standard"]["dark"]["bg"]),
    }
    ids = set()
    for b in tokens["brands"]:
        bid = b["id"]
        if bid in ids:
            problems.append(f"brand id {bid!r} is listed twice")
        ids.add(bid)
        a = b["accent"]
        pairs = [
            ("accent.dark on the dark background", hex_value(a["dark"]), dark_bg, minimum["accentOnDarkBackground"]),
            ("accent.onDark on accent.dark", hex_value(a["onDark"]), hex_value(a["dark"]), minimum["onAccentOnAccent"]),
            ("accent.light on the light background", hex_value(a["light"]), light_bg, minimum["accentLightOnLightBackground"]),
            ("accent.onLight on accent.light", hex_value(a["onLight"]), hex_value(a["light"]), minimum["onAccentLightOnAccentLight"]),
        ]
        for name, fg, bg, need in pairs:
            ratio = contrast(fg, bg)
            if ratio < need:
                problems.append(f"{bid}: {name} is {ratio:.2f}:1, needs {need}:1")
        for name, other in others.items():
            d = delta_e(hex_value(a["dark"]), other)
            if d < 15.0:
                problems.append(f"{bid}: accent.dark is dE76 {d:.1f} from {name}; needs 15")
    if PROJECT.exists():
        for bid in re.findall(r"^\s*GDBrandId:\s*\"?([A-Za-z0-9_-]+)\"?\s*$", PROJECT.read_text(encoding="utf-8"), re.M):
            if bid not in ids:
                problems.append(f"ios/project.yml uses GDBrandId {bid!r}, which is not in design/tokens.json")
            elif not (BRANDS_DIR / bid / "Assets.xcassets" / "AppIcon.appiconset").is_dir():
                problems.append(f"brand {bid!r} has no ios/Brands/{bid}/Assets.xcassets; run python3 ios/scripts/gen_brand_assets.py")
    return problems


# ---- Swift ------------------------------------------------------------------

HEADER = """\
// Generated by ios/scripts/gen_tokens.py from design/tokens.json. Do not edit:
// change the tokens and run `python3 ios/scripts/gen_tokens.py`. CI fails when
// this file and the tokens disagree.
//
// It lives beside the theme it feeds but is compiled into DeskKit
// (ios/project.yml), so the app and the DeskKit tests read the same values.
// Foundation only: colours are 0xRRGGBB, sizes are points.

import Foundation

/// A colour as 0xRRGGBB.
public typealias RGBHex = UInt32

/// The neutral ground of one theme: background, surfaces, outline and text.
public struct SurfaceTokens: Equatable {
    public let background: RGBHex
    public let surface: RGBHex
    public let surfaceRaised: RGBHex
    public let outline: RGBHex
    public let text: RGBHex
    public let textMuted: RGBHex
}

/// Up (buy, profit) and down (sell, loss) for one theme and palette.
public struct DirectionTokens: Equatable {
    public let up: RGBHex
    public let down: RGBHex
}

/// A status strip's text and fill.
public struct StatusColours: Equatable {
    public let fg: RGBHex
    public let bg: RGBHex
}

/// One step of the type scale, in points before Dynamic Type.
public struct TypeToken: Equatable {
    public let size: Double
    public let line: Double
    public let weight: Int
    public let tracking: Double
}

/// One white-label brand: its name and its accent in both themes.
public struct BrandTokens: Equatable {
    public let id: String
    public let name: String
    public let customerApp: Bool
    /// The brand's tenant id on gd-hub; the id unless the tokens name another.
    public let hubTenant: String
    public let accentDark: RGBHex
    public let onAccentDark: RGBHex
    public let accentLight: RGBHex
    public let onAccentLight: RGBHex
    public let secondary: RGBHex?
}
"""


def surface(obj, indent):
    keys = ["background", "surface", "surfaceRaised", "outline", "text", "textMuted"]
    args = ", ".join(f"{k}: {swift_hex(obj[k])}" for k in keys)
    return f"{indent}SurfaceTokens({args})"


def generate(tokens):
    base = tokens["base"]
    color = base["color"]
    d = color["direction"]
    s = color["status"]
    lines = [HEADER, "public enum Tokens {"]
    lines.append(f"    public static let version = {int(tokens['version'])}")
    lines.append("")
    lines.append("    /// Dark theme ground and text.")
    lines.append("    public static let dark =" + surface(color["dark"], " "))
    lines.append("    /// Light theme ground and text.")
    lines.append("    public static let light =" + surface(color["light"], " "))
    lines.append("")
    lines.append("    /// Never shown by colour alone: always with a sign and an arrow or a word.")
    lines.append("    public enum Direction {")
    for palette, pname in (("standard", "standard"), ("colourBlind", "colourBlind")):
        for theme in ("dark", "light"):
            v = d[palette][theme]
            name = pname + theme.capitalize()
            lines.append(f"        public static let {name} = DirectionTokens(up: {swift_hex(v['up'])}, down: {swift_hex(v['down'])})")
    lines.append("    }")
    lines.append("")
    lines.append("    /// Desk health: ok is a dot, caution a triangle, alarm a diamond.")
    lines.append("    public enum Status {")
    for theme in ("dark", "light"):
        v = s["ok"][theme]
        lines.append(f"        public static let ok{theme.capitalize()} = StatusColours(fg: {swift_hex(v['fg'])}, bg: {swift_hex(v['bg'])})")
    for palette in ("standard", "colourBlind"):
        for theme in ("dark", "light"):
            v = s["caution"][palette][theme]
            name = "caution" + palette[0].upper() + palette[1:] + theme.capitalize()
            lines.append(f"        public static let {name} = StatusColours(fg: {swift_hex(v['fg'])}, bg: {swift_hex(v['bg'])})")
    for palette in ("standard", "colourBlind"):
        v = s["alarm"][palette]
        name = "alarm" + palette[0].upper() + palette[1:]
        lines.append(f"        public static let {name} = StatusColours(fg: {swift_hex(v['fg'])}, bg: {swift_hex(v['bg'])})")
    lines.append("    }")
    lines.append("")
    lines.append("    /// Direction, sign and status in characters, so none of it rests on colour.")
    lines.append("    public enum Glyph {")
    for k, v in base["glyph"].items():
        lines.append(f"        public static let {ident(k)} = {swift_string(v)}")
    lines.append("    }")
    lines.append("")
    lines.append("    /// Every style uses tabular figures and the platform sans.")
    lines.append("    public enum TypeScale {")
    for k, v in base["type"]["scale"].items():
        lines.append(
            f"        public static let {ident(k)} = TypeToken(size: {swift_number(v['size'])}, line: {swift_number(v['line'])}, "
            f"weight: {int(v['weight'])}, tracking: {swift_number(v.get('tracking', 0))})"
        )
    lines.append("    }")
    lines.append("")
    lines.append("    public enum Space {")
    for k, v in base["space"].items():
        lines.append(f"        public static let {ident(k)}: Double = {swift_number(v)}")
    lines.append("    }")
    lines.append("")
    lines.append("    public enum Radius {")
    for k, v in base["radius"].items():
        lines.append(f"        public static let {ident(k)}: Double = {swift_number(v)}")
    lines.append("    }")
    lines.append("")
    lines.append("    /// The design's touch size in real points. iOS actions use at least 44 pt (docs/DESIGN.md).")
    lines.append(f"    public static let touchMinTarget: Double = {swift_number(base['touch']['minTarget'])}")
    lines.append("")
    lines.append("    /// The WCAG contrast every brand must reach.")
    lines.append("    public enum Contrast {")
    for k, v in base["contrast"].items():
        if k.startswith("$"):
            continue
        lines.append(f"        public static let {ident(k)}: Double = {swift_number(v)}")
    lines.append("    }")
    lines.append("")
    lines.append("    /// Every brand, in the order design/tokens.json lists them.")
    lines.append("    public static let brands: [BrandTokens] = [")
    for b in tokens["brands"]:
        a = b["accent"]
        secondary = b.get("secondary")
        sec = "nil" if not secondary else swift_hex(secondary if isinstance(secondary, str) else secondary["dark"])
        lines.append("        BrandTokens(")
        lines.append(f"            id: {swift_string(b['id'])}, name: {swift_string(b['name'])}, customerApp: {'true' if b['customerApp'] else 'false'},")
        lines.append(f"            hubTenant: {swift_string(b.get('hubTenant') or b['id'])},")
        lines.append(f"            accentDark: {swift_hex(a['dark'])}, onAccentDark: {swift_hex(a['onDark'])},")
        lines.append(f"            accentLight: {swift_hex(a['light'])}, onAccentLight: {swift_hex(a['onLight'])},")
        lines.append(f"            secondary: {sec}")
        lines.append("        ),")
    lines.append("    ]")
    lines.append("")
    lines.append("    /// The brand with this id, or nil when the tokens do not list it.")
    lines.append("    public static func brand(id: String) -> BrandTokens? {")
    lines.append("        brands.first { $0.id == id }")
    lines.append("    }")
    lines.append("}")
    return "\n".join(lines) + "\n"


def main(argv):
    tokens = json.loads(TOKENS.read_text(encoding="utf-8"))
    problems = check(tokens)
    if problems:
        for p in problems:
            print("error: " + p, file=sys.stderr)
        return 1
    text = generate(tokens)
    if "--check" in argv:
        current = OUT.read_text(encoding="utf-8") if OUT.exists() else ""
        if current != text:
            print(f"error: {OUT.relative_to(ROOT)} is out of date; run python3 ios/scripts/gen_tokens.py", file=sys.stderr)
            return 1
        print("Tokens.swift matches design/tokens.json; every brand passes its checks")
        return 0
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
