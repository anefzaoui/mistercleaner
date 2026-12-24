"""Draws the Defrag section's sidebar glyph.

    python -I tools/icon/draw_defrag_icon.py [--out crates/app/assets/icons/ui]

Drawn here, in code, as Debloat's (draw_debloat_icons.py, whose pen it uses): a flat white mask,
128 px: a drive's blocks, two rows of them scattered, and under them one whole row. Needs Pillow.
"""
import argparse
import importlib.util
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("debloat_icons", HERE / "draw_debloat_icons.py")
pen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pen)


def glyph():
    a = pen.Art()
    for row, places in enumerate([(0, 2, 3), (1, 3)]):
        for i in places:
            x, y = 6 + i * 31, 14 + row * 34
            a.rect(x, y, x + 23, y + 24, pen.WHITE, 5)
    a.rect(6, 82, 122, 114, pen.WHITE, 7)
    return a


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=HERE.parents[1] / "crates/app/assets/icons/ui")
    out = ap.parse_args().out
    alpha = glyph().im.resize((pen.SIZE, pen.SIZE), Image.LANCZOS).getchannel("A")
    im = Image.new("RGBA", alpha.size, (255, 255, 255, 0))
    im.putalpha(alpha)
    im.save(out / "sidebar/defrag.png", optimize=True)


if __name__ == "__main__":
    main()
