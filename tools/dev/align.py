"""Finds how far a region of our screenshot is off from the reference (verify skill §3).

    python -I tools/dev/align.py ours.png reference.png x0,y0,x1,y1 [--range 4] [--ours-dy N]

Tries every shift of our image within +-range pixels and prints the best few: "dx, dy:
differing pixels". A shift of (+1, 0) means our content must move 1 px right to match.
"""

import argparse
import sys

from PIL import Image


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ours")
    ap.add_argument("reference")
    ap.add_argument("box")
    ap.add_argument("--range", type=int, default=4)
    ap.add_argument("--ours-dy", type=int, default=0)
    a = ap.parse_args()
    x0, y0, x1, y1 = (int(v) for v in a.box.split(","))
    po = Image.open(a.ours).convert("RGB").load()
    pr = Image.open(a.reference).convert("RGB").load()
    res = []
    k = a.range
    for dy in range(-k, k + 1):
        for dx in range(-k, k + 1):
            bad = 0
            for y in range(y0, y1):
                for x in range(x0, x1):
                    if po[x - dx, y - dy + a.ours_dy] != pr[x, y]:
                        bad += 1
            res.append((bad, dx, dy))
    res.sort()
    n = (x1 - x0) * (y1 - y0)
    for bad, dx, dy in res[:5]:
        print(f"move ours by dx {dx:+d}, dy {dy:+d}: {bad}/{n} differ")
    return 0


if __name__ == "__main__":
    sys.exit(main())
