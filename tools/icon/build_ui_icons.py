"""Builds the app's UI icon masters (crates/app/assets/icons/ui/) from the generated artwork.

    python -I tools/icon/build_ui_icons.py <art-folder> [--out crates/app/assets/icons/ui]

<art-folder> is the icon artwork of issue #38 (kept outside the repository: the maintainer's art
folder, made with Google's Nano Banana 3, see ATTRIBUTION.md). Each set there has 1024 px model
sheets in `<set>/originals/` and, per candidate, `<set>/<candidate>/large/<icon>.png`: the
full-resolution crop of one icon out of its sheet. This script reads those crops for the picked
candidates (SOURCES below) and writes one master per icon:

- a whole multiple of the icon's size at 100 %: 128 px for the sidebar glyphs (32 px) and the
  16 px list icons, 144 px for the bulb (24 px), 288 px for Health Check's heart (96 px: its
  source crop is about 253 px wide, so a larger master would only stretch it further);
- the icon cropped to its ink, scaled with Lanczos on premultiplied alpha (so edges don't
  darken) to fit its slot's share (sidebar glyphs 30 of 32 px, the bulb 22 of 24, the heart 92 of
  96, list icons all 16), centred; its box and offset are the 100 % icon's whole pixels times the
  multiple, so at 100 % and at the multiple's scale the edges fall on the same pixels as the
  approved picks;
- one-colour glyphs (sidebar, heart, bulb) keep only their alpha and are filled white: the app
  tints them with the theme's colour;
- faint fringe removed: alpha under 20 becomes 0, the rest is stretched back to full range.

The app resamples each master to the exact pixel size the screen needs (crates/app/src/icons.rs).
Needs Pillow.
"""
import argparse
from pathlib import Path

from PIL import Image

# (set, name, source under <art-folder>, one-colour, size at 100 %, ink box at 100 %, multiple)
SIDEBAR = [("health", "health"), ("custom", "custom"), ("registry", "reg-cubes"),
           ("tools", "tools"), ("sysinfo", "sysinfo"), ("options", "options")]
GROUPS = ["browser", "explorer", "system", "advanced", "applications", "internet",
          "utilities"]
SYSINFO = ["summary", "os", "cpu", "ram", "motherboard", "graphics", "storage", "optical",
           "audio", "peripherals", "network"]
TOOLS = ["uninstall", "updater", "startup", "plugins", "diskanalyzer", "duplicates", "restore",
         "wiper"]
OPTIONS = ["settings", "cookies", "include", "exclude", "scheduling", "smart", "users",
           "updates", "advanced", "privacy", "about"]

SOURCES = (
    # Sidebar: style A-1 (bold flat white glyphs); Registry is the stacked cubes (round 4).
    [("sidebar", n, f"sidebar/A-1/large/{src}.png", True, 32, 30, 4) for n, src in SIDEBAR]
    # 16 px lists: style B-1 (flat colour, no outline).
    + [("groups", n, f"groups/B-1/large/{n}.png", False, 16, 16, 8) for n in GROUPS]
    # B-1's Windows window from round 4 (B-1's first one read as the Windows flag) and the
    # Registry Cleaner grid from B2-1 (B-1's was mushy at 16 px).
    + [("groups", "windows", "groups/_more/win-B-1/large/windows.png", False, 16, 16, 8),
       ("groups", "regcleaner", "groups/_more/B2-1/large/regcleaner.png", False, 16, 16, 8)]
    + [("sysinfo", n, f"sysinfo/B-1/large/{n}.png", False, 16, 16, 8) for n in SYSINFO]
    + [("tools", n, f"tools/B-1/large/{n}.png", False, 16, 16, 8) for n in TOOLS]
    + [("options", n, f"options/B-1/large/{n}.png", False, 16, 16, 8) for n in OPTIONS]
    # Extras: Health Check's heart (the sidebar heart, large) and the empty-state bulb.
    + [("extras", "hero-heart", "sidebar/A-1/large/health.png", True, 96, 92, 3),
       ("extras", "bulb", "extras/bulb-1/large/bulb-line.png", True, 24, 22, 6)]
)


def master(src, slot, ink, k, mono):
    im = Image.open(src).convert("RGBA")
    im = im.crop(im.getchannel("A").getbbox())
    w, h = im.size
    s = ink / max(w, h)
    # the 100 % icon's ink box (process.py's rounding), then k times it
    nw, nh = max(1, round(w * s)), max(1, round(h * s))
    ox, oy = (slot - nw) // 2 * k, (slot - nh) // 2 * k
    nw, nh, size = nw * k, nh * k, slot * k
    small = im.convert("RGBa").resize((nw, nh), Image.LANCZOS, reducing_gap=3.0).convert("RGBA")
    alpha = small.getchannel("A").point(lambda v: 0 if v < 20 else min(255, round((v - 20) * 255 / 235)))
    if mono:
        small = Image.new("RGBA", small.size, (255, 255, 255, 255))
    small.putalpha(alpha)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.alpha_composite(small, (ox, oy))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("art", type=Path, help="the icon artwork folder (see the docstring)")
    ap.add_argument("--out", type=Path,
                    default=Path(__file__).resolve().parents[2] / "crates/app/assets/icons/ui")
    a = ap.parse_args()
    for set_, name, rel, mono, slot, ink, k in SOURCES:
        if "_rejected" in rel:
            raise SystemExit(f"{rel}: rejected artwork (a trademark look-alike) is never used")
        d = a.out / set_
        d.mkdir(parents=True, exist_ok=True)
        master(a.art / rel, slot, ink, k, mono).save(d / f"{name}.png", optimize=True)
        print(f"{set_}/{name}.png <- {rel}")


if __name__ == "__main__":
    main()
