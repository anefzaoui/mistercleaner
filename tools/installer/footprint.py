"""Says what an install made on a test machine, and what its removal left, from the lists footprint.ps1
wrote there (#44, #249).

    python -I tools/installer/footprint.py <before.txt> <after.txt> [--clean]

It prints what is new, changed and gone in <after>, Mister Cleaner's own first; Windows' own changes in
the meantime are only counted, by kind (--all lists them). With --clean, <after> was taken after the
removal: it ends with 1 when anything of Mister Cleaner's is there that wasn't before, or anything of its
that was there before is gone or changed. A list that was cut off, or that couldn't be read whole where
Mister Cleaner keeps things, is an error (2), never a pass.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import Counter
from pathlib import Path

OURS = re.compile(r"mister ?cleaner", re.IGNORECASE)
# Windows' own notes about programs that ran; no installer makes or removes them.
NOTES = re.compile(
    r"\\(?:Prefetch|AppCompatCache|MuiCache|UserAssist|AppCompatFlags|FeatureUsage|bam|RecentDocs|WER)(?:\\|\t|$)", re.IGNORECASE
)


class Stop(Exception):
    """Why the lists can't be compared."""


def read(path: Path) -> dict[tuple[str, ...], str]:
    """What a list names, with what can change of it: a file's size and time, a value's data."""
    lines = path.read_text("utf-8").splitlines()
    if not lines or lines[-1] != "end":
        raise Stop(f"{path.name} was cut off")
    things = {}
    for line in lines[:-1]:
        kind, *rest = line.split("\t")
        name = rest[:2] if kind == "value" else rest[:1]
        things[(kind, *name)] = "\t".join(rest[len(name):])
    return things


def is_ours(thing: tuple[str, ...], *said: str) -> bool:
    line = "\t".join((*thing, *said))
    return bool(OURS.search(line)) and not NOTES.search("\t".join(thing) + "\t")


def compare(before: dict, after: dict) -> list[tuple[str, tuple[str, ...], bool]]:
    """Each difference: "new", "gone" or "changed", the thing, and whether it is Mister Cleaner's."""
    found = []
    for thing in sorted(before.keys() | after.keys()):
        old, new = before.get(thing), after.get(thing)
        if old != new:
            how = "new" if old is None else "gone" if new is None else "changed"
            found.append((how, thing, is_ours(thing, old or "", new or "")))
    return found


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="What an install made, or its removal left.")
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--clean", action="store_true")
    parser.add_argument("--all", action="store_true")
    a = parser.parse_args(argv)
    try:
        before, after = read(a.before), read(a.after)
        for things in (before, after):
            if unread := [t for t in things if t[0] == "unread" and is_ours(t)]:
                raise Stop(f"{unread[0][1]} couldn't be read")
    except (Stop, OSError, UnicodeDecodeError) as why:
        print(f"Not compared: {why}", file=sys.stderr)
        return 2
    differences = compare(before, after)
    ours = [d for d in differences if d[2]]
    others = [d for d in differences if not d[2]]
    for how, thing, _ in ours:
        print(f"{how:8}{thing[0]:8}{chr(92).join(thing[1:])}")
    print(f"Mister Cleaner's: {len(ours)}")
    for how, thing, _ in others if a.all else []:
        print(f"other   {how:8}{thing[0]:8}{chr(92).join(thing[1:])}")
    counts = Counter(f"{how} {thing[0]}" for how, thing, _ in others)
    print("Others: " + (", ".join(f"{n} {what}" for what, n in sorted(counts.items())) or "none"))
    return 1 if a.clean and ours else 0


if __name__ == "__main__":
    sys.exit(main())
