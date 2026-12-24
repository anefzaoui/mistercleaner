"""Makes the dark theme's versions of the icons that vanish on it.

    python -I tools/icon/build_dark_icons.py [--sheet sheet.png]

Most of the coloured icons read as well on dark grey as on white. The few below have dark parts (a
monitor's stand, a dial's rim, a code window) that disappear there. Each gets a second master beside
its own, `<name>-dark.png`, made from our own master: the dark colours are lifted, the light ones
stay, so the drawing and its shading are the same. The app draws it on dark backgrounds only
(crates/app/src/icons.rs); the light theme's masters aren't touched. `--sheet` writes both on the
dark theme's grey, to look at. Needs Pillow.
"""
import argparse
import colorsys
from pathlib import Path

from PIL import Image

UI = Path(__file__).resolve().parents[2] / "crates/app/assets/icons/ui"

# Each icon, and the lightness its black becomes (0 to 1).
ICONS = {
    "debloat/desktop": 0.40,
    "debloat/performance": 0.40,
    "debloat/taskbar": 0.36,
    "kinds/developer": 0.42,
    "options/smart": 0.40,
    "sysinfo/cpu": 0.40,
    "sysinfo/graphics": 0.42,
    "sysinfo/os": 0.40,
    "tools/restore": 0.40,
}


def lift(im, floor):
    """`im` with its lightness moved from 0..1 to floor..1, less the lighter a colour already is."""
    out = im.copy()
    px = out.load()
    seen = {}
    for y in range(im.height):
        for x in range(im.width):
            r, g, b, a = px[x, y]
            if a == 0:
                continue
            new = seen.get((r, g, b))
            if new is None:
                h, li, s = colorsys.rgb_to_hls(r / 255, g / 255, b / 255)
                li = li + floor * (1 - li) ** 2
                new = tuple(round(v * 255) for v in colorsys.hls_to_rgb(h, min(li, 1.0), s))
                seen[(r, g, b)] = new
            px[x, y] = (*new, a)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sheet")
    a = ap.parse_args()
    sheet = Image.new("RGB", (len(ICONS) * 150, 230), (0x28, 0x28, 0x28))
    for i, (name, floor) in enumerate(ICONS.items()):
        im = Image.open(UI / f"{name}.png").convert("RGBA")
        dark = lift(im, floor)
        dark.save(UI / f"{name}-dark.png", optimize=True)
        for row, pic in enumerate((im, dark)):
            big = pic.resize((72, 72), Image.LANCZOS)
            small = pic.resize((16, 16), Image.LANCZOS)
            y = row * 115 + 10
            sheet.paste(big, (i * 150 + 6, y), big)
            zoom = small.resize((48, 48), Image.NEAREST)
            sheet.paste(zoom, (i * 150 + 84, y + 12), zoom)
            sheet.paste(small, (i * 150 + 84, y + 70), small)
    if a.sheet:
        sheet.save(a.sheet)


if __name__ == "__main__":
    main()
