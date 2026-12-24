#!/usr/bin/env python3
"""Draws every Talyon icon from the one flat mark below. Needs Pillow.

    python design/brands/talyon/render.py

The mark: two steel wings that make a face, and a gold centre blade. The metal
pictures (metal-on-dark.png, metal-on-light.png) are for big moments only, never small sizes.
"""
import re
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SOLID = "M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3Z"
EYE = "M15 23C18 33 25 39 36 39V32Z"
BLADE = "M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z"
GROUND, WING, GOLD = "#0B0F14", "#E8ECF1", "#D9A441"
LIGHT_WING, LIGHT_GOLD = "#10151B", "#8A6212"


def points(path):
    """The outline as straight steps, for M L V C Z only."""
    out, at = [], (0.0, 0.0)
    for op, rest in re.findall(r"([MLVCZ])([^MLVCZ]*)", path):
        n = [float(v) for v in rest.split()]
        if op in "ML":
            at = (n[0], n[1])
            out.append(at)
        elif op == "V":
            at = (at[0], n[0])
            out.append(at)
        elif op == "C":
            a, b, c, d = at, (n[0], n[1]), (n[2], n[3]), (n[4], n[5])
            for i in range(1, 49):
                t = i / 48
                u = 1 - t
                out.append(tuple(u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k] for k in (0, 1)))
            at = d
    return out


def mark(size, scale=1.0, ground=None, wing=WING, gold=GOLD, corner=0.0):
    """The mark, centred. At 20 px and under the eye would only blur, so it goes."""
    big = max(size * 8, 512)
    k = big * scale / 100
    off = (big - 100 * k) / 2

    def mask(path, flip=False):
        m = Image.new("L", (big, big), 0)
        ImageDraw.Draw(m).polygon([(off + (100 - x if flip else x) * k, off + y * k) for x, y in points(path)], fill=255)
        return m

    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    if ground:
        ImageDraw.Draw(img).rounded_rectangle((0, 0, big - 1, big - 1), radius=big * corner, fill=ground)
    for flip in (False, True):
        wings = mask(SOLID, flip)
        if size > 20:
            wings = ImageChops.subtract(wings, mask(EYE, flip))
        img.paste(Image.new("RGBA", img.size, wing), (0, 0), wings)
    img.paste(Image.new("RGBA", img.size, gold), (0, 0), mask(BLADE))
    return img.resize((size, size), Image.LANCZOS)


def svg(wing, gold, scale=1.0, ground=None, eye=True):
    d = SOLID + (EYE if eye else "")
    body = (f'<path fill="{wing}" fill-rule="evenodd" d="{d}"/>'
            f'<path fill="{wing}" fill-rule="evenodd" transform="matrix(-1 0 0 1 100 0)" d="{d}"/>'
            f'<path fill="{gold}" d="{BLADE}"/>')
    if ground:
        o = 50 * (1 - scale)
        body = f'<rect width="100" height="100" rx="22" fill="{ground}"/><g transform="translate({o:g} {o:g}) scale({scale:g})">{body}</g>'
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{body}</svg>\n'


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


def main():
    write(HERE / "mark.svg", svg(WING, GOLD))
    write(HERE / "mark-light.svg", svg(LIGHT_WING, LIGHT_GOLD))
    write(HERE / "mark-mono.svg", svg("currentColor", "currentColor"))
    write(HERE / "mark-small.svg", svg(WING, GOLD, eye=False))
    write(HERE / "app-icon.svg", svg(WING, GOLD, 0.6, GROUND))
    write(ROOT / "web/public/installed-app-icon.svg", svg(WING, GOLD, 0.6, GROUND))
    # On its own dark tile, so it reads on a light page too.
    mark(512, 0.72, GROUND, corner=0.22).save(HERE / "logo.png")
    mark(1024, 0.6, GROUND).convert("RGB").save(HERE / "app-icon.png")
    mark(360).save(HERE / "launch-mark.png")
    sizes = [16, 20, 24, 32, 48, 64, 128, 256]
    frames = [mark(s, 0.84 if s <= 32 else 0.72, GROUND, corner=0.18) for s in sizes]
    frames[-1].save(HERE / "app.ico", sizes=[(s, s) for s in sizes], append_images=frames[:-1])


if __name__ == "__main__":
    main()
