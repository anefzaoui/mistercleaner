"""Draws the Recover section's sidebar glyph: a sheet of paper that comes back, in an arrow's bend.

    python -I tools/icon/draw_recover_icon.py [--out crates/app/assets/icons/ui]

Drawn here, in code, in the style of the rest of the set: a flat white mask (style A-1), a 128 px
master that the app resamples to the size the screen needs (crates/app/src/icons.rs). A generic
drawing, never a product's logo. Needs Pillow.
"""
import argparse
from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 128
SS = 8  # drawn 8 times larger, then reduced: smooth edges at 128 px


def s(*values):
    return [v * SS for v in values]


def glyph():
    mask = Image.new("L", (SIZE * SS, SIZE * SS), 0)
    d = ImageDraw.Draw(mask)
    # The arrow's bend, open at the upper left, where its head is.
    d.arc(s(10, 12, 118, 120), 222, 170, fill=255, width=11 * SS)
    d.polygon(s(8, 14, 8, 56, 50, 50), fill=255)
    # The sheet, its corner folded, with two lines of writing.
    d.polygon(s(44, 38, 70, 38, 86, 54, 86, 94, 44, 94), fill=255)
    d.polygon(s(68, 38, 68, 56, 86, 56, 86, 52, 72, 38), fill=0)
    d.polygon(s(73, 40, 73, 51, 84, 51), fill=255)
    for y in (66, 78):
        d.rectangle(s(52, y, 78, y + 5), fill=0)
    mask = mask.resize((SIZE, SIZE), Image.LANCZOS)
    white = Image.new("RGBA", (SIZE, SIZE), (255, 255, 255, 0))
    white.putalpha(mask)
    return white


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--out", type=Path, default=Path("crates/app/assets/icons/ui"))
    out = p.parse_args().out / "sidebar" / "recover.png"
    glyph().save(out, optimize=True)
    print(out)


if __name__ == "__main__":
    main()
