"""Says whether a program for other people needs only Windows' own libraries from the start:

    python -I tools/release/start_libraries.py <program>...

The allowed ones are `FROM_THE_START` in crates/app/tests/start.rs, which checks the test build the
same way. The C runtime is none of them: it has to be in the program (docs/windows-7.md), so a plain
`cargo build` is refused here. The program also has to carry the load flag crates/app/build.rs gives
it. Exit code 1 when a program needs another library, lacks the flag, or can't be read.
"""

from __future__ import annotations

import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


# LOAD_LIBRARY_SEARCH_SYSTEM32, as crates/app/build.rs has it for the linker.
FLAG = 0x800


def allowed(text: str) -> set[str]:
    """The list in tests/start.rs."""
    found = re.search(r"const FROM_THE_START: \[&str; (\d+)\] = \[(.*?)\];", text, re.S)
    names = set(re.findall(r'"([^"]+)"', found[2])) if found else set()
    if not found or len(names) != int(found[1]):
        raise ValueError("no list FROM_THE_START in crates/app/tests/start.rs")
    return names


def needed(program: bytes) -> tuple[list[str], int]:
    """The libraries Windows loads before the program's first line, from its import table, and the
    program's load flag (`DependentLoadFlags`), 0 when it has none."""

    def read(form: str, at: int) -> tuple[int, ...]:
        return struct.unpack_from("<" + form, program, at)

    (header,) = read("I", 0x3C)
    if program[:2] != b"MZ" or program[header : header + 4] != b"PE\0\0":
        raise ValueError("no Windows program")
    (sections,), (size,) = read("H", header + 6), read("H", header + 20)
    optional = header + 24
    wide = read("H", optional)[0] == 0x20B
    tables = optional + (112 if wide else 96)
    places = [read("IIII", optional + size + 40 * i + 8) for i in range(sections)]

    def at(place: int) -> int:
        """Where a place in the loaded program is in the file."""
        for loaded, start, stored, there in places:
            if start <= place < start + max(loaded, stored):
                return place - start + there
        raise ValueError("a place outside the program")

    (table,) = read("I", tables + 8)
    names = []
    row = at(table) if table else None
    while row is not None and (name := read("I", row + 12)[0]):
        start = at(name)
        names.append(program[start : program.index(b"\0", start)].decode("ascii").lower())
        row += 20
    if not names:
        raise ValueError("no import table")
    (load,) = read("I", tables + 80)
    flag = 0
    if load:
        start, field = at(load), 0x4E if wide else 0x36
        # The table says how long it is: an older one ends before this field.
        if read("I", start)[0] >= field + 2:
            (flag,) = read("H", start + field)
    return sorted(set(names)), flag


def main(programs: list[str]) -> int:
    if not programs:
        print(__doc__)
        return 1
    may = allowed((ROOT / "crates/app/tests/start.rs").read_text(encoding="utf-8"))
    bad = 0
    for program in programs:
        try:
            names, flag = needed(Path(program).read_bytes())
            more = [n for n in names if n not in may]
        except (OSError, ValueError, struct.error) as e:
            print(f"{Path(program).name}: can't be read: {e}")
            bad += 1
            continue
        if more:
            print(f"{Path(program).name}: needs from the start, and may not: {', '.join(more)}")
            bad += 1
        if flag != FLAG:
            print(f"{Path(program).name}: its load flag is {flag:#x}, not {FLAG:#x}")
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
