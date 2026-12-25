"""Finds what a file for other people must not hold of the computer that built it (#44): the
user's folder (any user's), the computer's name, the folder of the checkout.

    python -I tools/release/private_paths.py <file or folder>...

A program keeps the paths of its sources, for the place of a panic. The build takes them out; this
says whether any is left, in ordinary text or Windows' two-byte text, however its slashes, case and
spaces are written. It names the file, the kind and the place, never the text itself. Exit code 1
when something is found, or there was nothing to read.
"""

from __future__ import annotations

import os
import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Under Users, but nobody's.
SHARED = ("public", "default", "default user", "all users")

# Lists built into the program unchanged. A comment of theirs may name a folder of its author's PC,
# public already: that whole path, in one-byte text, is let through.
LISTS = "crates/*/data/**/*"


def pattern(text: str, wide: bool, word: bool = False) -> re.Pattern[bytes]:
    """`text` in one-byte or two-byte characters, its slashes and spaces written in any way; as a
    `word`, no letter or digit on either side."""
    after = b"\\x00" if wide else b""

    def one(c: str) -> bytes:
        if c in "\\/":
            back, slash = rb"\\" + after, b"/" + after
            return b"(?:(?:" + back + b"){1,2}|" + slash + b")"
        if c == " ":
            return b"(?: " + after + b"|%" + after + b"2" + after + b"0" + after + b")"
        if wide:
            return re.escape(c.encode("utf-16-le"))
        return re.escape(c.encode())

    body = b"".join(map(one, text))
    if word:
        letter = b"[A-Za-z0-9_]" + after
        body = b"(?<!" + letter + b")" + body + b"(?!" + letter + b")"
    return re.compile(body, re.IGNORECASE)


def anyones(wide: bool) -> re.Pattern[bytes]:
    """A folder of some user: `Users`, below a drive (or a root, as Git Bash writes it) or on another
    computer (`\\\\box\\Users`, `\\\\box\\C$\\Users`), and a name after it that is one (not `%s`,
    `<name>`, `*`)."""
    after = b"\\x00" if wide else b""
    sep = b"(?:(?:" + rb"\\" + after + b"){1,2}|/" + after + b")"
    users = b"".join(bytes([c]) + after for c in b"users")
    shared = b"|".join(
        b"".join(re.escape(bytes([c])) + after for c in name.encode()) for name in SHARED
    )
    # A name's first letter may be of any alphabet; a sign that no name starts with isn't one.
    name = rb"[^\x00-\x1f\\/:*?\"<>|%${}\[\]() ]" + after
    if wide:
        name = b"(?:" + name + b"|[\x00-\xff][\x01-\xff])"
    drive = b"(?:[A-Za-z]" + after + b":" + after + b"|/" + after + b"[A-Za-z]" + after + b")"
    # With backslashes only: with slashes it would be the address of a web page.
    back = rb"\\" + after
    host = b"(?:" + rb"[^\x00-\x1f\\/:*?\"<>| ]" + after + b"){1,63}"
    share = b"(?:(?:" + back + b"){1,2}[A-Za-z]" + after + rb"\$" + after + b")?"
    drive = b"(?:" + drive + b"|(?:" + back + b"){2,4}" + host + share + b")"
    end = b"(?!" + name + b")"
    return re.compile(
        drive + sep + users + sep + b"(?!(?:" + shared + b")" + end + b")" + name, re.IGNORECASE
    )


def rest(data: bytes, at: int) -> bytes:
    """The path that starts at `at`, to the end of its line or text."""
    return re.match(rb"[^\x00-\x1f]{0,120}", data[at:at + 120])[0]


def named_in(shipped: bytes) -> list[bytes]:
    """The paths into a user's folder that a shipped list names itself."""
    return [rest(shipped, m.start()) for m in anyones(False).finditer(shipped)]


def known_in(root: Path) -> list[bytes]:
    """The same of every list built into the program from the repository `root`."""
    files = sorted(p for p in root.glob(LISTS) if p.is_file())
    return [path for p in files for path in named_in(p.read_bytes())]


def found(
    data: bytes, ours: dict[str, list[str]], known: list[bytes] = (),
    words: dict[str, list[str]] | None = None,
) -> list[tuple[str, int]]:
    """What `data` holds of `ours` (kind to texts), of `words` (the same, each only on its own), or of
    any user's folder that isn't one of the `known` ones: the kind and where."""
    hits = []
    for wide in (False, True):
        for kind, texts in (words or {}).items():
            for text in texts:
                hits += [(kind, m.start()) for m in pattern(text, wide, True).finditer(data)]
        for kind, texts in ours.items():
            for text in texts:
                # A program's texts stand side by side, so a name counts anywhere; a short one, which
                # other words may hold, only on its own.
                word = len(text) < 6
                hits += [(kind, m.start()) for m in pattern(text, wide, word).finditer(data)]
        hits += [
            ("a user's folder", m.start())
            for m in anyones(wide).finditer(data)
            if not any(data.startswith(path, m.start()) for path in known)
        ]
    return sorted(set(hits), key=lambda hit: (hit[1], hit[0]))


def account_names() -> list[str]:
    """What the account is called here. Often a common word: looked for only in texts people write, as
    a program's own words may hold it."""
    names = {Path.home().name, os.environ.get("USERNAME", "")}
    return sorted(name for name in names if name)


def of_this_computer() -> dict[str, list[str]]:
    home = str(Path.home())
    homes = {home, os.environ.get("USERPROFILE", home)}
    computer = os.environ.get("COMPUTERNAME") or os.uname().nodename
    ours = {
        "the user's folder": sorted(homes),
        "the computer's name": [computer],
        "the checkout": [str(ROOT)],
    }
    # Cargo's and rustup's folders where they were moved: anywhere on the computer.
    moved = [os.environ.get(name) for name in ("CARGO_TARGET_DIR", "CARGO_HOME", "RUSTUP_HOME")]
    if folders := [str(Path(folder)) for folder in moved if folder]:
        ours["a build folder"] = folders
    return ours


def check(paths: list[Path], ours: dict[str, list[str]]) -> int:
    files = []
    for path in paths:
        files += sorted(p for p in path.rglob("*") if p.is_file()) if path.is_dir() else [path]
    if not files:
        print("private_paths: no file to read")
        return 1
    wrong = 0
    known = known_in(ROOT)
    for file in files:
        hits = found(file.read_bytes(), ours, known)
        kinds = Counter(kind for kind, _ in hits)
        for kind, times in kinds.items():
            wrong += 1
            at = next(place for k, place in hits if k == kind)
            print(f"{file.name}: {kind}, {times} times, first at byte {at}")
    if not wrong:
        print(f"private_paths: {len(files)} files, nothing of this computer in them")
    return 1 if wrong else 0


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(check([Path(a) for a in sys.argv[1:]], of_this_computer()))
