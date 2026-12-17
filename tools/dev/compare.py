"""Compares Mister Cleaner's screenshot with a reference screen, pixel by pixel (verify skill §3).

    python -I tools/dev/compare.py ours.png reference.png -o diff.png [--box x0,y0,x1,y1 ...]
          [--ignore x0,y0,x1,y1 ...]

Both images start at the client area's top-left. Only the overlapping area is compared (our
window is taller: it has three more sidebar items). --box limits the comparison to rectangles;
--ignore leaves out expected differences (our own logo and icons, our own texts). The diff image
shows the reference dimmed, with every differing pixel in red, and the report gives the share of
differing pixels and the bounding box of each differing region per box.
"""

import argparse
import sys

from PIL import Image


def rect(s):
    x0, y0, x1, y1 = (int(v) for v in s.split(","))
    return (x0, y0, x1, y1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ours")
    ap.add_argument("reference")
    ap.add_argument("-o", "--out", required=True)
    ap.add_argument("--box", type=rect, action="append", default=[])
    ap.add_argument("--ignore", type=rect, action="append", default=[])
    ap.add_argument("--tolerance", type=int, default=0, help="per-channel difference allowed")
    ap.add_argument("--ours-dy", type=int, default=0,
                    help="our pixel for reference row y is at y + this (parts that move down in our taller window)")
    a = ap.parse_args()

    ours = Image.open(a.ours).convert("RGB")
    ref = Image.open(a.reference).convert("RGB")
    w, h = min(ours.width, ref.width), min(ours.height - a.ours_dy, ref.height)
    boxes = a.box or [(0, 0, w, h)]

    po, pr = ours.load(), ref.load()
    diff = ref.crop((0, 0, w, h)).point(lambda v: 128 + v // 2)
    pd = diff.load()

    def ignored(x, y):
        return any(x0 <= x < x1 and y0 <= y < y1 for x0, y0, x1, y1 in a.ignore)

    total_bad = total = 0
    for bx in boxes:
        x0, y0, x1, y1 = max(bx[0], 0), max(bx[1], 0), min(bx[2], w), min(bx[3], h)
        bad = n = 0
        bb = [None, None, None, None]
        for y in range(y0, y1):
            for x in range(x0, x1):
                if ignored(x, y):
                    continue
                n += 1
                o, r = po[x, y + a.ours_dy], pr[x, y]
                if max(abs(o[0] - r[0]), abs(o[1] - r[1]), abs(o[2] - r[2])) > a.tolerance:
                    bad += 1
                    pd[x, y] = (255, 0, 0)
                    bb = [
                        x if bb[0] is None else min(bb[0], x),
                        y if bb[1] is None else min(bb[1], y),
                        x if bb[2] is None else max(bb[2], x),
                        y if bb[3] is None else max(bb[3], y),
                    ]
        total_bad += bad
        total += n
        where = f" differing within x {bb[0]}-{bb[2]}, y {bb[1]}-{bb[3]}" if bad else ""
        print(f"box {x0},{y0},{x1},{y1}: {bad}/{n} pixels differ ({100.0 * bad / max(n, 1):.2f} %){where}")
    diff.save(a.out)
    print(f"all: {total_bad}/{total} differ ({100.0 * total_bad / max(total, 1):.2f} %) -> {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
