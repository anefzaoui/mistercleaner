"""Builds every app icon size from art/Mister Cleaner.png (made with Nano Banana 3, R1 #1).

- Every size uses the whole artwork (C, broom, cubes, hat), cropped to its visible pixels and
  centred in a square.
- The source's nearly solid pixels (alpha >= 240) are made fully opaque so the taskbar never
  shows through.
- header-50.png: the logo at the size the window's header draws it (50 x 50 px at 100 %).

Writes crates/app/assets/icons/app/mcl-<size>.png, mcl.ico (all sizes) and header-50.png.
Run from the repository root: python -I tools/icon/build_icon.py
"""

from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "art" / "Mister Cleaner.png"
APP = ROOT / "crates" / "app" / "assets" / "icons" / "app"
SIZES = [16, 20, 24, 32, 48, 64, 128, 256]


def opaque(im: Image.Image) -> Image.Image:
    r, g, b, a = im.split()
    return Image.merge("RGBA", (r, g, b, a.point(lambda v: 255 if v >= 240 else v)))


def square(im: Image.Image, box, pad: float) -> Image.Image:
    c = im.crop(box)
    w, h = c.size
    s = int(max(w, h) * (1 + 2 * pad))
    out = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    out.paste(c, ((s - w) // 2, (s - h) // 2), c)
    return out


def main() -> None:
    APP.mkdir(parents=True, exist_ok=True)
    src = opaque(Image.open(SRC).convert("RGBA"))
    bbox = src.split()[3].point(lambda v: 255 if v > 16 else 0).getbbox()
    full = square(src, bbox, 0.02)
    icons = {}
    for size in SIZES:
        icons[size] = full.resize((size, size), Image.LANCZOS)
        icons[size].save(APP / f"mcl-{size}.png")
    icons[256].save(
        APP / "mcl.ico",
        sizes=[(s, s) for s in SIZES],
        append_images=[icons[s] for s in SIZES if s != 256],
    )
    full.resize((50, 50), Image.LANCZOS).save(APP / "header-50.png")
    print("wrote", ", ".join(str(s) for s in SIZES), "+ mcl.ico + header-50.png")


if __name__ == "__main__":
    main()
