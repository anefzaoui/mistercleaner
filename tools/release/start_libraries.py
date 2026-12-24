"""Says whether a program for other people needs only Windows' own libraries from the start:

    python -I tools/release/start_libraries.py <program>...

The allowed ones are `FROM_THE_START` in crates/app/tests/start.rs, which checks the test build the
same way. The C runtime is none of them: it has to be in the program (docs/windows-7.md), so a plain
`cargo build` is refused here. The program also has to carry the load flag crates/app/build.rs gives
it, and each function it leaves for its first use has to lie in the table of its own library: the
linker can get that wrong (`one_spelling` there), and the program then ends at that use.

Windows' own libraries pass some functions on to another library, which Windows then loads before the
program's first line too. These are followed in the libraries of the Windows this runs on: another
Windows may pass on others, and elsewhere than on Windows it can't be told. Exit code 1 when a program
needs another library, lacks the flag, has a first use in the wrong place, or can't be read or
followed.
"""

from __future__ import annotations

import os
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


# LOAD_LIBRARY_SEARCH_SYSTEM32, as crates/app/build.rs has it for the linker.
FLAG = 0x800

# Where Windows' own may pass a function on to besides the allowed ones: kernel32 needs it itself.
PASSED_ON = "kernelbase.dll"

# Names Windows 8 and later answer themselves, with a library of their own folder: no files.
NO_FILE = ("api-ms-", "ext-ms-")

# A program for 32-bit Windows (its header's machine).
X86 = 0x14C

# The linker's instructions for a first use: the function's place, then a jump to those of its library,
# which begin like this and name the library's description before they call the linker's helper.
# 64-bit: `lea rax, [place]`, `jmp`; the four arguments are kept, `lea rcx, [description]`, `call`.
WIDE_USE = re.compile(rb"\x48\x8d\x05(.{4})\xe9(.{4})", re.S)
WIDE_LIBRARY = re.compile(
    rb"\x48\x89\x4c\x24\x08\x48\x89\x54\x24\x10\x4c\x89\x44\x24\x18\x4c\x89\x4c\x24\x20\x48\x83\xec"
    rb".{0,64}?\x48\x8d\x0d(.{4})\xe8",
    re.S,
)
# 32-bit: `mov eax, place`, `jmp`; `push` of ecx, edx, eax and the description, `call`.
X86_USE = re.compile(rb"\xb8(.{4})\xe9(.{4})", re.S)
X86_LIBRARY = re.compile(rb"\x51\x52\x50\x68(.{4})\xe8", re.S)

# A function by its name, or by its number.
Function = str | int


def allowed(text: str) -> set[str]:
    """The list in tests/start.rs."""
    found = re.search(r"const FROM_THE_START: \[&str; (\d+)\] = \[(.*?)\];", text, re.S)
    names = set(re.findall(r'"([^"]+)"', found[2])) if found else set()
    if not found or len(names) != int(found[1]):
        raise ValueError("no list FROM_THE_START in crates/app/tests/start.rs")
    return names


class Pe:
    """A program or library file."""

    def __init__(self, data: bytes) -> None:
        self.data = data
        header = self.read("I", 0x3C)
        if data[:2] != b"MZ" or data[header : header + 4] != b"PE\0\0":
            raise ValueError("no Windows program")
        self.machine = self.read("H", header + 4)
        self.optional = header + 24
        self.wide = self.read("H", self.optional) == 0x20B
        first = self.optional + self.read("H", header + 20)
        self.places = [
            struct.unpack_from("<IIII", data, first + 40 * i + 8)
            for i in range(self.read("H", header + 6))
        ]

    def read(self, form: str, at: int) -> int:
        return struct.unpack_from("<" + form, self.data, at)[0]

    def at(self, place: int) -> int:
        """Where a place in the loaded file is in the file."""
        for loaded, start, stored, there in self.places:
            if start <= place < start + max(loaded, stored):
                return place - start + there
        raise ValueError("a place outside the program")

    def text(self, place: int) -> str:
        start = self.at(place)
        return self.data[start : self.data.index(b"\0", start)].decode("ascii")

    def table(self, n: int) -> tuple[int, int]:
        """Table `n`: its place, 0 when there is none, and its length."""
        at = self.optional + (112 if self.wide else 96) + 8 * n
        return self.read("I", at), self.read("I", at + 4)

    def start(self) -> dict[str, list[Function]]:
        """The functions the program needs before its first line, by library."""
        place, _ = self.table(1)
        needs: dict[str, list[Function]] = {}
        row = self.at(place) if place else 0
        while place and (name := self.read("I", row + 12)):
            functions = needs.setdefault(self.text(name).lower(), [])
            names = self.at(self.read("I", row) or self.read("I", row + 16))
            size, form, high = (8, "Q", 63) if self.wide else (4, "I", 31)
            while entry := self.read(form, names):
                functions.append(entry & 0xFFFF if entry >> high else self.text(entry + 2))
                names += size
            row += 20
        if not needs:
            raise ValueError("no import table")
        return needs

    def flag(self) -> int:
        """The program's load flag (`DependentLoadFlags`), 0 when it has none."""
        place, _ = self.table(10)
        if not place:
            return 0
        start, field = self.at(place), 0x4E if self.wide else 0x36
        # The table says how long it is: an older one ends before this field.
        return self.read("H", start + field) if self.read("I", start) >= field + 2 else 0

    def described(self) -> dict[int, tuple[str, int, int]]:
        """The libraries of its first uses, by their description's place: the name, the place of the
        table of functions, and how many it has."""
        place, _ = self.table(13)
        size, form = (8, "Q") if self.wide else (4, "I")
        libraries = {}
        while place and (name := self.read("I", (row := self.at(place)) + 4)):
            names, count = self.at(self.read("I", row + 16)), 0
            while self.read(form, names + size * count):
                count += 1
            libraries[place] = (self.text(name).lower(), self.read("I", row + 12), count)
            place += 32
        return libraries

    def uses(self) -> list[tuple[int, int]]:
        """The function's place and the library's description that each first use names."""
        use, library = (WIDE_USE, WIDE_LIBRARY) if self.wide else (X86_USE, X86_LIBRARY)
        base = 0 if self.wide else self.read("I", self.optional + 28)
        found = []
        for _, start, stored, there in self.places:
            code = self.data[there : there + stored]
            for m in use.finditer(code):
                to = m.end() + struct.unpack("<i", m[2])[0]
                its = library.match(code, to) if 0 <= to < len(code) else None
                if not its:
                    continue
                if self.wide:
                    # Told by their distance from the end of the instruction.
                    place = start + m.end(1) + struct.unpack("<i", m[1])[0]
                    description = start + its.end(1) + struct.unpack("<i", its[1])[0]
                else:
                    place, description = (struct.unpack("<I", x[1])[0] - base for x in (m, its))
                found.append((place, description))
        return found

    def functions(self) -> dict[Function, tuple[str, Function] | None]:
        """A library's functions: None for one of its own, or the library and the function it passes
        the caller on to."""
        place, size = self.table(0)
        if not place:
            return {}
        table = self.at(place)
        first, count, named = (self.read("I", table + k) for k in (16, 20, 24))
        known: dict[Function, tuple[str, Function] | None] = {}
        functions = self.at(self.read("I", table + 28))
        for i in range(count):
            to = self.read("I", functions + 4 * i)
            known[first + i] = None
            if place <= to < place + size:
                library, name = self.text(to).rsplit(".", 1)
                known[first + i] = (
                    f"{library.lower()}.dll",
                    int(name[1:]) if name.startswith("#") else name,
                )
        if named:
            names, numbers = (self.at(self.read("I", table + k)) for k in (32, 36))
            for i in range(named):
                number = first + self.read("H", numbers + 2 * i)
                known[self.text(self.read("I", names + 4 * i))] = known[number]
        return known


def passed_on(needs: dict[str, list[Function]], may: set[str], folder: Path) -> list[str]:
    """What Windows' libraries in `folder` pass these functions on to, beyond the allowed ones."""
    read: dict[str, dict[Function, tuple[str, Function] | None]] = {}
    more = set()
    for library, functions in needs.items():
        for function in functions:
            at, asked = library, function
            while True:
                if at not in read:
                    read[at] = Pe((folder / at).read_bytes()).functions()
                if asked not in read[at]:
                    raise ValueError(f"{at} has no {asked}")
                to = read[at][asked]
                if to is None or to[0].startswith(NO_FILE):
                    break
                if to[0] not in may and to[0] != PASSED_ON:
                    more.add(f"{to[0]} (for {library}'s {function})")
                    break
                at, asked = to
    return sorted(more)


def wrong_uses(file: Pe) -> list[str]:
    """What is wrong with the program's first uses. tests/late/mod.rs in crates/app checks the same."""
    libraries, size = file.described(), 8 if file.wide else 4
    wrong, met = [], set()
    for place, description in file.uses():
        if description not in libraries:
            wrong.append(f"{place:#x}: its library isn't described")
            continue
        name, table, count = libraries[description]
        if place in range(table, table + size * count, size):
            met.add(place)
        else:
            wrong.append(f"{place:#x}: not in {name}'s table")
    for name, table, count in libraries.values():
        # One nobody uses can't be: then this doesn't know the linker's instructions.
        if unmet := count - len(met & set(range(table, table + size * count, size))):
            wrong.append(f"{name}: no first use found of {unmet}")
    return wrong


def windows_folder(machine: int) -> Path:
    """This Windows' own libraries, for a program of this kind."""
    root = os.environ.get("SystemRoot")
    if os.name != "nt" or not root:
        raise ValueError("what Windows passes on can only be followed on Windows")
    both = Path(root, "SysWOW64").is_dir()
    return Path(root, "SysWOW64" if machine == X86 and both else "System32")


def main(programs: list[str], folder: Path | None = None) -> int:
    if not programs:
        print(__doc__)
        return 1
    may = allowed((ROOT / "crates/app/tests/start.rs").read_text(encoding="utf-8"))
    bad = 0
    for program in programs:
        try:
            file = Pe(Path(program).read_bytes())
            needs, flag = file.start(), file.flag()
            more = sorted(n for n in needs if n not in may)
            allowed_ones = {n: f for n, f in needs.items() if n in may}
            uses = wrong_uses(file)
            more += passed_on(allowed_ones, may, folder or windows_folder(file.machine))
        except (OSError, ValueError, struct.error) as e:
            print(f"{Path(program).name}: can't be read: {e}")
            bad += 1
            continue
        if more:
            print(f"{Path(program).name}: needs from the start, and may not: {', '.join(more)}")
            bad += 1
        if uses:
            print(f"{Path(program).name}: first uses that can't work: {'; '.join(uses)}")
            bad += 1
        if flag != FLAG:
            print(f"{Path(program).name}: its load flag is {flag:#x}, not {FLAG:#x}")
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
