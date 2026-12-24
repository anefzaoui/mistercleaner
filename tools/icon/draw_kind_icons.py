"""Draws the bundled fallback icons by kind of program (crates/app/assets/icons/ui/kinds/).

    python -I tools/icon/draw_kind_icons.py [--out crates/app/assets/icons/ui/kinds]

These stand in only where the system has no icon of a program's own (an entry found by a registry
key alone, with no file to read; issue #87). They are drawn here, in code, in the flat colour style
of the list icons (style B-1: flat fills, a lighter face, no outline), as 128 px masters like the
others: the app resamples them to the exact pixel size the screen needs (crates/app/src/icons.rs).
They are placeholders until the kind icons are drawn with the rest of the icon set (#38). Never a
product's logo: each is a generic object (a window, a gamepad, a box, a play button, a page, a
code window, a gear, a puzzle piece).

The browser kind uses the list's own globe (groups/browser.png), so it isn't drawn here.
Needs Pillow.
"""
import argparse
import math
from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 128
SS = 8  # drawn 8 times larger, then reduced: smooth edges at 128 px
S = SIZE * SS


def px(v):
    """A length in 128 px units, at the drawing's scale."""
    return round(v * SS)


def box(x0, y0, x1, y1):
    return [px(x0), px(y0), px(x1), px(y1)]


def canvas():
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    return im, ImageDraw.Draw(im)


def window(d, x0, y0, x1, y1, frame, face, bar):
    """An application window: a coloured frame with a title bar and a light face."""
    d.rounded_rectangle(box(x0, y0, x1, y1), radius=px(10), fill=frame)
    d.rounded_rectangle(box(x0 + 8, y0 + 26, x1 - 8, y1 - 8), radius=px(4), fill=face)
    for i in range(3):
        cx = x1 - 16 - i * 13
        d.ellipse(box(cx - 4, y0 + 9, cx + 4, y0 + 17), fill=bar)


def app():
    im, d = canvas()
    window(d, 10, 18, 118, 110, (52, 120, 210, 255), (232, 240, 250, 255), (200, 222, 248, 255))
    d.rounded_rectangle(box(26, 54, 66, 62), radius=px(3), fill=(170, 196, 230, 255))
    d.rounded_rectangle(box(26, 70, 100, 78), radius=px(3), fill=(170, 196, 230, 255))
    d.rounded_rectangle(box(26, 86, 86, 94), radius=px(3), fill=(170, 196, 230, 255))
    return im


def game():
    im, d = canvas()
    body = (124, 77, 200, 255)
    d.rounded_rectangle(box(8, 36, 120, 92), radius=px(28), fill=body)
    d.ellipse(box(8, 56, 52, 112), fill=body)
    d.ellipse(box(76, 56, 120, 112), fill=body)
    light = (236, 228, 250, 255)
    # The cross on the left.
    d.rounded_rectangle(box(26, 58, 50, 68), radius=px(2), fill=light)
    d.rounded_rectangle(box(33, 51, 43, 75), radius=px(2), fill=light)
    # Four buttons on the right.
    for cx, cy, c in [(90, 52, (255, 196, 64)), (90, 74, (96, 210, 140)),
                      (79, 63, (90, 170, 255)), (101, 63, (255, 110, 110))]:
        d.ellipse(box(cx - 6, cy - 6, cx + 6, cy + 6), fill=c + (255,))
    return im


def archive():
    im, d = canvas()
    d.rounded_rectangle(box(14, 30, 114, 114), radius=px(8), fill=(196, 140, 70, 255))
    d.rounded_rectangle(box(8, 16, 120, 40), radius=px(8), fill=(222, 170, 96, 255))
    # The zip down the middle.
    d.rectangle(box(56, 16, 72, 114), fill=(90, 90, 100, 255))
    for i in range(7):
        y = 20 + i * 13
        d.rectangle(box(58 if i % 2 else 62, y, 66 if i % 2 else 70, y + 7), fill=(220, 220, 228, 255))
    d.rounded_rectangle(box(54, 84, 74, 106), radius=px(4), fill=(70, 70, 80, 255))
    return im


def media():
    im, d = canvas()
    d.ellipse(box(8, 8, 120, 120), fill=(240, 120, 40, 255))
    d.ellipse(box(18, 18, 110, 110), fill=(250, 150, 70, 255))
    d.polygon([(px(50), px(38)), (px(50), px(90)), (px(92), px(64))], fill=(255, 255, 255, 255))
    return im


def office():
    im, d = canvas()
    d.polygon([(px(24), px(8)), (px(82), px(8)), (px(106), px(32)), (px(106), px(120)),
               (px(24), px(120))], fill=(36, 150, 130, 255))
    d.polygon([(px(82), px(8)), (px(106), px(32)), (px(82), px(32))], fill=(150, 214, 200, 255))
    for i, w in enumerate([58, 58, 44, 58, 36]):
        y = 46 + i * 14
        d.rounded_rectangle(box(36, y, 36 + w, y + 7), radius=px(3), fill=(226, 246, 240, 255))
    return im


def developer():
    im, d = canvas()
    window(d, 10, 18, 118, 110, (54, 64, 82, 255), (34, 40, 52, 255), (110, 122, 140, 255))
    c = (120, 220, 160, 255)
    w = px(7)
    d.line([(px(46), px(52)), (px(30), px(68)), (px(46), px(84))], fill=c, width=w, joint="curve")
    d.line([(px(82), px(52)), (px(98), px(68)), (px(82), px(84))], fill=c, width=w, joint="curve")
    d.line([(px(70), px(48)), (px(58), px(88))], fill=(240, 240, 250, 255), width=w)
    return im


def system():
    im, d = canvas()
    cx = cy = 64
    teeth = 8
    pts = []
    for i in range(teeth * 4):
        a = 2 * math.pi * i / (teeth * 4)
        r = 56 if (i % 4) in (0, 1) else 44
        pts.append((px(cx + r * math.cos(a)), px(cy + r * math.sin(a))))
    d.polygon(pts, fill=(104, 116, 132, 255))
    d.ellipse(box(cx - 40, cy - 40, cx + 40, cy + 40), fill=(140, 152, 168, 255))
    d.ellipse(box(cx - 18, cy - 18, cx + 18, cy + 18), fill=(0, 0, 0, 0))
    return im


def addon():
    """A puzzle piece: a knob on top and on the right, a notch on the left."""
    im, d = canvas()
    body = (72, 160, 90, 255)
    d.rounded_rectangle(box(14, 38, 92, 116), radius=px(8), fill=body)
    d.ellipse(box(38, 12, 68, 42), fill=body)
    d.rectangle(box(46, 34, 60, 44), fill=body)
    d.ellipse(box(88, 62, 118, 92), fill=body)
    d.rectangle(box(86, 70, 96, 84), fill=body)
    d.ellipse(box(4, 64, 32, 92), fill=(0, 0, 0, 0))
    # The lighter face.
    d.rounded_rectangle(box(40, 50, 82, 58), radius=px(4), fill=(170, 220, 176, 255))
    return im


KINDS = {"app": app, "game": game, "archive": archive, "media": media, "office": office,
         "developer": developer, "system": system, "addon": addon}


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default="crates/app/assets/icons/ui/kinds")
    out = Path(ap.parse_args().out)
    out.mkdir(parents=True, exist_ok=True)
    for name, draw in KINDS.items():
        im = draw().resize((SIZE, SIZE), Image.LANCZOS)
        im.save(out / f"{name}.png", optimize=True)
        print(out / f"{name}.png")


if __name__ == "__main__":
    main()
