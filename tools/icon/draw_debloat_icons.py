"""Draws the Debloat section's icons: its sidebar glyph and one icon per page.

    python -I tools/icon/draw_debloat_icons.py [--out crates/app/assets/icons/ui]

Drawn here, in code, in the style of the rest of the set: the sidebar glyph is a flat white mask
(style A-1), the page icons are flat colours with a darker half and no outline (style B-1). 128 px
masters like the others: the app resamples them to the exact pixel size the screen needs
(crates/app/src/icons.rs). Each is a generic object, never a product's logo. Needs Pillow.
"""
import argparse
import math
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

SIZE = 128
SS = 8  # drawn 8 times larger, then reduced: smooth edges at 128 px
S = SIZE * SS
WHITE = "#ffffff"


def pts(*xy):
    return [(x * SS, y * SS) for x, y in xy]


class Art:
    """A drawing in 128 px units."""

    def __init__(self):
        self.im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        self.d = ImageDraw.Draw(self.im)

    def rect(self, x0, y0, x1, y1, fill, r=0):
        self.d.rounded_rectangle([v * SS for v in (x0, y0, x1, y1)], radius=r * SS, fill=fill)

    def disc(self, cx, cy, r, fill, ry=None):
        ry = r if ry is None else ry
        self.d.ellipse([v * SS for v in (cx - r, cy - ry, cx + r, cy + ry)], fill=fill)

    def poly(self, fill, *xy):
        self.d.polygon(pts(*xy), fill=fill)

    def line(self, fill, w, *xy):
        """A line with round ends and corners."""
        self.d.line(pts(*xy), fill=fill, width=round(w * SS), joint="curve")
        for x, y in xy:
            self.disc(x, y, w / 2, fill)

    def arc(self, cx, cy, r, a0, a1, w, fill):
        """An arc of a circle, `w` thick around radius `r`, from `a0` to `a1` degrees clockwise."""
        o = r + w / 2
        box = [v * SS for v in (cx - o, cy - o, cx + o, cy + o)]
        self.d.arc(box, a0, a1, fill=fill, width=round(w * SS))

    def shade(self, *xy, amount=0.16):
        """Darkens what is drawn so far inside a polygon: the set's second tone."""
        area = Image.new("L", (S, S), 0)
        ImageDraw.Draw(area).polygon(pts(*xy), fill=round(255 * amount))
        alpha = ImageChops.multiply(self.im.getchannel("A"), area)
        dark = Image.new("RGBA", (S, S), (0, 0, 40, 255))
        dark.putalpha(alpha)
        self.im = Image.alpha_composite(self.im, dark)
        self.d = ImageDraw.Draw(self.im)

    def cut(self, draw):
        """Takes what `draw(art)` paints out of the drawing."""
        hole = Art()
        draw(hole)
        a = ImageChops.subtract(self.im.getchannel("A"), hole.im.getchannel("A"))
        self.im.putalpha(a)
        self.d = ImageDraw.Draw(self.im)


def star(cx, cy, r, waist=0.2):
    """A four-pointed star with curved sides."""
    out = []
    for i in range(4):
        a, b = math.radians(90 * i - 90), math.radians(90 * i)
        p0 = (math.cos(a) * r, math.sin(a) * r)
        p2 = (math.cos(b) * r, math.sin(b) * r)
        m = math.radians(90 * i - 45)
        p1 = (math.cos(m) * r * waist, math.sin(m) * r * waist)
        for k in range(20):
            t = k / 20
            out.append(tuple(
                c + (1 - t) ** 2 * u + 2 * t * (1 - t) * v + t * t * w
                for c, u, v, w in zip((cx, cy), p0, p1, p2)))
    return out


def shield(cx, top, w, h):
    """A shield's outline."""
    left, right = cx - w / 2, cx + w / 2
    side = top + h * 0.17
    out = [(cx, top), (right, side)]
    for k in range(1, 21):
        t = k / 20
        x = (1 - t) ** 2 * right + 2 * t * (1 - t) * right + t * t * cx
        y = (1 - t) ** 2 * side + 2 * t * (1 - t) * (top + h * 0.78) + t * t * (top + h)
        out.append((x, y))
    out += [(2 * cx - x, y) for x, y in reversed(out[1:-1])]
    return out


def glyph():
    """Three app tiles and a minus where the fourth was."""
    a = Art()
    for x, y in [(6, 6), (68, 6), (6, 68)]:
        a.rect(x, y, x + 54, y + 54, WHITE, 11)
    a.rect(70, 87, 122, 103, WHITE, 6)
    return a


def apps():
    """Tiles of different shapes and sizes (four equal squares would look like a known logo)."""
    a = Art()
    a.rect(6, 6, 60, 74, "#8b5cf6", 12)
    a.rect(68, 6, 122, 46, "#17a6b8", 12)
    a.rect(6, 82, 60, 122, "#ff9130", 12)
    a.shade((60, 6), (60, 74), (6, 74), amount=0.13)
    a.shade((122, 6), (122, 46), (68, 46), amount=0.13)
    a.shade((60, 82), (60, 122), (6, 122), amount=0.13)
    a.disc(95, 88, 31, "#ec4f8b")
    a.shade((117, 66), (128, 66), (128, 128), (73, 128), (73, 110), amount=0.13)
    return a


def components():
    a = Art()
    for y, left, right in [(86, "#6f5fd8", "#5443b8"), (63, "#4a9ff4", "#2c80d8"),
                           (40, "#5fd8e6", "#2fb6c8")]:
        a.poly(left, (64, y - 34), (64, y + 34), (6, y))
        a.poly(right, (64, y - 34), (122, y), (64, y + 34))
    return a


def privacy():
    a = Art()
    top = [(6 + 116 * k / 40, 64 - 46 * math.sin(math.pi * k / 40)) for k in range(41)]
    a.poly("#1f86d6", *top, *[(x, 128 - y) for x, y in reversed(top)])
    inner = [(20 + 88 * k / 40, 64 - 33 * math.sin(math.pi * k / 40)) for k in range(41)]
    a.poly("#eef6fd", *inner, *[(x, 128 - y) for x, y in reversed(inner)])
    a.disc(64, 64, 24, "#1fb5c9")
    a.disc(64, 64, 11, "#1d3557")
    a.cut(lambda h: h.line(WHITE, 27, (22, 112), (106, 16)))
    a.line("#f0464b", 13, (22, 112), (106, 16))
    return a


def ai():
    a = Art()
    a.poly("#8b5cf6", *star(52, 70, 52))
    a.shade((52, 0), (128, 0), (128, 128), (52, 128))
    a.poly("#ffc83d", *star(101, 27, 25))
    return a


def programs():
    a = Art()
    a.rect(6, 14, 112, 102, "#2b6fd0", 11)
    a.rect(14, 38, 104, 94, "#eaf2fc", 5)
    for x, c in [(20, "#ff6b61"), (36, "#ffc83d"), (52, "#5fd38a")]:
        a.disc(x, 26, 5, c)
    a.rect(24, 50, 66, 58, "#a9c6ea", 4)
    a.rect(24, 66, 54, 74, "#a9c6ea", 4)
    a.cut(lambda h: h.disc(91, 87, 35, WHITE))
    a.disc(91, 87, 30, "#17a6b8")
    a.disc(91, 87, 13, "#17a6b8")
    a.shade((91, 57), (128, 57), (128, 128), (91, 128))
    a.line(WHITE, 5, (63, 87), (119, 87))
    a.arc(91, 87, 28, 0, 360, 4, WHITE)
    a.d.ellipse([v * SS for v in (78, 59, 104, 115)], outline=WHITE, width=5 * SS)
    return a


def updates():
    a = Art()
    a.arc(64, 64, 48, -50, 250, 16, "#2fc26a")
    x, y = 64 + 48 * math.cos(math.radians(-50)), 64 + 48 * math.sin(math.radians(-50))
    a.poly("#2fc26a", (x - 28, y + 4), (x + 16, y - 24), (x + 18, y + 26))
    a.shade((0, 64), (128, 64), (128, 128), (0, 128))
    a.rect(45, 42, 58, 86, "#2f8ff0", 4)
    a.rect(70, 42, 83, 86, "#2f8ff0", 4)
    return a


def performance():
    a = Art()
    a.disc(64, 70, 58, "#33507a")
    a.arc(64, 70, 41, 150, 225, 15, "#2fc26a")
    a.arc(64, 70, 41, 230, 310, 15, "#ffb52e")
    a.arc(64, 70, 41, 315, 390, 15, "#f2555a")
    a.poly(WHITE, (57, 66), (71, 76), (96, 40))
    a.disc(64, 72, 10, WHITE)
    a.rect(46, 98, 82, 110, "#8fb4e6", 5)
    return a


def services():
    a = Art()
    for i in range(8):
        t = math.radians(45 * i + 22.5)
        c, s = math.cos(t), math.sin(t)
        corners = [(36, -14), (58, -10), (58, 10), (36, 14)]
        a.poly("#6d7fa3", *[(64 + u * c - v * s, 64 + u * s + v * c) for u, v in corners])
    a.disc(64, 64, 45, "#6d7fa3")
    a.shade((128, 0), (128, 128), (0, 128))
    a.disc(64, 64, 31, "#eef2f8")
    a.poly("#2fa85c", (54, 44), (54, 84), (87, 64))
    return a


def network():
    a = Art()
    a.disc(64, 64, 58, "#1f86e0")
    a.shade((64, 0), (128, 0), (128, 128), (64, 128))
    a.rect(6, 60, 122, 68, WHITE)
    a.rect(60, 6, 68, 122, WHITE)
    a.d.ellipse([v * SS for v in (34, 6, 94, 122)], outline=WHITE, width=8 * SS)
    round_ = Image.new("L", (S, S), 0)
    ImageDraw.Draw(round_).ellipse([v * SS for v in (6, 6, 122, 122)], fill=255)
    a.im.putalpha(ImageChops.multiply(a.im.getchannel("A"), round_))
    return a


def security():
    a = Art()
    a.poly("#2fb863", *shield(64, 5, 104, 119))
    a.shade((64, 0), (128, 0), (128, 128), (64, 128))
    a.line(WHITE, 14, (41, 63), (58, 80), (89, 46))
    return a


def taskbar():
    a = Art()
    a.rect(5, 16, 123, 112, "#2f8ff0", 10)
    a.shade((123, 16), (123, 112), (20, 112))
    a.rect(5, 82, 123, 112, "#1d3557", 10)
    a.rect(5, 82, 123, 98, "#1d3557")
    a.disc(24, 97, 9, "#5cc8ff")
    for x, c in [(44, "#ffb52e"), (62, "#2fc26a"), (80, "#f2555a")]:
        a.rect(x, 90, x + 12, 104, c, 3)
    return a


def explorer():
    a = Art()
    a.rect(6, 16, 58, 60, "#e9a21b", 9)
    a.rect(6, 30, 116, 104, "#ffcf40", 9)
    a.shade((116, 30), (116, 104), (6, 104), amount=0.09)
    a.cut(lambda h: (h.disc(84, 78, 31, WHITE), h.line(WHITE, 24, (84, 78), (116, 112))))
    a.line("#4a5f86", 13, (101, 97), (116, 113))
    a.disc(84, 78, 26, "#4a5f86")
    a.disc(84, 78, 17, "#cfeaff")
    return a


def desktop():
    a = Art()
    a.rect(5, 12, 123, 96, "#26415f", 10)
    a.rect(14, 21, 114, 87, "#7cc7ff", 4)
    a.disc(91, 41, 10, "#ffd451")
    a.poly("#2fa85c", (14, 83), (46, 43), (80, 87), (18, 87))
    a.poly("#23884a", (56, 87), (84, 58), (110, 87))
    a.rect(54, 96, 74, 110, "#1b2f47")
    a.rect(36, 107, 92, 118, "#26415f", 5)
    return a


PAGES = [apps, components, privacy, ai, programs, updates, performance, services, network,
         security, taskbar, explorer, desktop]


def main():
    root = Path(__file__).resolve().parents[2]
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=root / "crates/app/assets/icons/ui")
    out = ap.parse_args().out
    for path, draw in [("sidebar/debloat", glyph)] + [(f"debloat/{f.__name__}", f) for f in PAGES]:
        im = draw().im.resize((SIZE, SIZE), Image.LANCZOS)
        if draw is glyph:
            # A mask is pure white, its edges in the alpha only.
            mask = Image.new("RGBA", im.size, (255, 255, 255, 0))
            mask.putalpha(im.getchannel("A"))
            im = mask
        file = out / f"{path}.png"
        file.parent.mkdir(parents=True, exist_ok=True)
        im.save(file, optimize=True)


if __name__ == "__main__":
    main()
