"""Draws Tools > Windows Update's icon (crates/app/assets/icons/ui/tools/winupdate.png): a screen
that takes something in, in the flat colours of its neighbours. Drawn here, from nothing else.

    python -I tools/icon/draw_winupdate.py

Needs Pillow.
"""
from pathlib import Path

from PIL import Image, ImageDraw

SIZE, UP = 128, 8  # the master's size; drawn larger, then scaled down for smooth edges
OUT = Path(__file__).resolve().parents[2] / "crates/app/assets/icons/ui/tools/winupdate.png"


def main():
    im = Image.new("RGBA", (SIZE * UP, SIZE * UP), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)

    def box(x0, y0, x1, y1, r, c):
        d.rounded_rectangle([v * UP for v in (x0, y0, x1, y1)], r * UP, fill=c)

    def shape(points, c):
        d.polygon([(x * UP, y * UP) for x, y in points], fill=c)

    box(48, 96, 80, 114, 0, "#3B5B8C")  # the foot
    box(32, 110, 96, 122, 5, "#4C73AE")
    box(2, 10, 126, 102, 9, "#2F6FD0")  # the screen
    box(12, 20, 116, 92, 4, "#BFE0FF")
    shape([(52, 28), (76, 28), (76, 54), (96, 54), (64, 86), (32, 54), (52, 54)], "#35B45A")
    shape([(64, 28), (76, 28), (76, 54), (96, 54), (64, 86)], "#2A9A4A")
    im.resize((SIZE, SIZE), Image.LANCZOS).save(OUT, optimize=True)


if __name__ == "__main__":
    main()
