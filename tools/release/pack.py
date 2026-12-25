"""Packs a built Mister Cleaner into the zip people unpack and start (#44), with its read-me and the
licences of all that is in it; tools/release/build-zip.ps1 runs it after each build.

    python -I tools/release/pack.py --exe <file> --arch x64|x86 --version <X.Y.Z-pre.N>
        --commit <sha> --lists <folder of third_party.py's files> --out <folder>
    python -I tools/release/pack.py --sums --out <folder>

It stops, and leaves no zip, when a text is missing or empty, a list built into the program has no
licence here, the read-me and the app disagree on what it can do or on which pages there are, the
read-me's texts for one copy are another version's, the program is a draft, reads the test switches or
is of another version, commit or kind than the zip says, a file is none of those a
zip has (the program's symbols, our own tools), a file still holds a folder or the name of this
computer, or the zip read again isn't what went in.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import struct
import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import private_paths

ROOT = Path(__file__).resolve().parents[2]
MACHINE = {"x64": 0x8664, "x86": 0x014C}
BITS = {"x64": "64", "x86": "32"}

# The lists of others that are built into the program: every file and folder that lies right in a crate's
# `data`, with its licences (beside it, or in it) and their names in the zip.
DATA = "crates/*/data"
LISTS = {
    "crates/cleaners/data/bleachbit": {"bleachbit/COPYING": "licences/BleachBit-COPYING.txt"},
    "crates/cleaners/data/cleanerml": {"cleanerml/COPYING": "licences/CleanerML-COPYING.txt"},
    "crates/cleaners/data/winapp2": {"winapp2/License.md": "licences/Winapp2-License.txt"},
    "crates/debloat/data/store-apps.tsv": {
        "Win11Debloat-LICENSE": "licences/Win11Debloat-LICENSE.txt",
        "WSL-LICENSE": "licences/WSL-LICENSE.txt",
    },
}
# No list: the sums that hold the lists to what was fetched.
NO_LIST = {"crates/cleaners/data/SHA256SUMS"}

# What the app can do to a PC: a constant for each act, which its pages obey. The read-me has the
# sentence of each that is false, and no other of these sentences.
ABILITIES = "crates/app/src/abilities.rs"
NOT_YET = {
    "CLEAN": "Nothing is cleaned yet",
    "FIX_REGISTRY": "Nothing in the registry is fixed yet",
    "SWITCH_STARTUP": "What starts with Windows can't be switched off yet",
    "UNINSTALL": "No program is uninstalled yet",
    "REMOVE_APPS": "Store apps can't be removed yet",
    "DELETE_FOR_GOOD": "Nothing is deleted for good yet",
}
# The page each act is on: under "What works:" in the read-me exactly while the act is there.
PAGE_OF = {
    "CLEAN": ("Custom Clean", ""),
    "FIX_REGISTRY": ("Registry", ""),
    "SWITCH_STARTUP": ("Tools", "Startup"),
    "UNINSTALL": ("Tools", "Uninstall"),
    "REMOVE_APPS": ("Debloat", "Apps"),
    "DELETE_FOR_GOOD": ("Tools", "Drive Wiper"),
}
# Constants there that are no act: how far an act may go. The app does nothing by one alone, so the
# read-me has no sentence for it.
HOW_FAR = {"SETS_PROVEN"}
# But once the app cleans, what it leaves alone meanwhile belongs in the read-me.
DATABASES_STAY = "this version leaves databases alone"
WORKS = "\nWhat works:\n"
# As long as all are false; and what the read-me has to have once one isn't.
ONLY_LOOKS = "This version only looks at your PC."
UNDO = "\nHOW TO UNDO\n"


# The read-me's texts that are true of one copy only: "version X.Y.Z-pre.N", then each open place's
# name in brackets with its text below. They name their version, so none is taken along to the next.
THIS_COPY = "tools/release/this-copy.txt"
PLACE = re.compile(r"\{(\w+)\}")

# Names a program holds only when it reads the switches for tests (a debug build, or the feature
# `dev`): with them it can be started on made-up data, or start work without a click.
SWITCHES = (b"MCL_TEST_PROFILE", b"MCL_ANALYZE")

PROGRAM = "mistercleaner.exe"

# All that lies in the zip's folder. Analyze knows a second copy of Mister Cleaner by these names
# and leaves it alone: they are the list `others` in crates/app/src/own_places.rs, and `data`, which
# a portable copy makes itself, is there too. Change both together; a test compares them.
NAMES = frozenset({
    PROGRAM, "README.txt", "LICENSE.txt", "ATTRIBUTION.txt", "THIRD-PARTY.txt", "licences",
})
# What the folder `licences` may hold, whatever its name.
LICENCE_FILE = re.compile(r"licences/[A-Za-z0-9-]+\.(?:txt|html)")
# Kept here to read people's crash reports with: the symbols, and the tool that reads them.
OURS = re.compile(r"\.pdb$|mcl[-_]symbolicate", re.IGNORECASE)
SYMBOLS = b"Microsoft C/C++ MSF "

# What MCL_COMMIT ends with in a program built with build-zip.ps1's -Draft.
DRAFT = ", a draft"

# The app's sections and pages; the read-me's list names each once ("- Tools: Startup, ...").
NAV = "crates/app/src/nav.rs"


class Stop(Exception):
    """Why there is no zip."""


def pages_of(nav: str) -> set[tuple[str, str]]:
    """Every page of the app, (section, page), from its nav.rs; ("Registry", "") without pages."""
    of_label = nav.split("fn label(self)")[-1].split("}")[0]
    labels = dict(re.findall(r'Section::(\w+) => "([^"]+)"', of_label))
    lists = dict(re.findall(r"Section::(\w+) => ([A-Z]+),", nav))
    pages = set()
    for section, label in labels.items():
        names = [""]
        if section in lists:
            body = nav.split(f"pub const {lists[section]}: &[Page] = &[")[-1].split("];")[0]
            names = re.findall(r'p\("[^"]*", "([^"]+)"\)', body)
        pages |= {(label, name) for name in names}
    return pages


def pages_named(readme: str) -> list[tuple[str, str]]:
    """Every page the read-me's list names: "- <section>: <page>, <page>." or "- <section>."."""
    named = []
    for entry in re.findall(r"^- ([^.]+)\.", readme, re.MULTILINE):
        section, _, names = " ".join(entry.split()).partition(": ")
        named += [(section, name) for name in names.split(", ")]
    return named


def check_pages(readme: str, nav: str) -> None:
    app, named = pages_of(nav), pages_named(readme)
    if not app:
        raise Stop(f"no page found in {NAV}")
    wrong = sorted(app ^ set(named)) + sorted({p for p in named if named.count(p) > 1})
    if wrong:
        said = "; ".join(": ".join(filter(None, p)) for p in wrong)
        raise Stop(f"README.txt doesn't name each page of the app once: {said}")


def check_acts(readme: str, abilities: str) -> None:
    """Stops when the read-me and the app disagree on what the app can do."""
    can = {
        name: value == "true"
        for name, value in re.findall(r"^pub const (\w+): bool = (true|false);", abilities, re.MULTILINE)
    }
    if odd := sorted(can.keys() ^ (NOT_YET.keys() | HOW_FAR)):
        raise Stop(f"{', '.join(odd)}: not both in {ABILITIES} and in pack.py's NOT_YET or HOW_FAR")
    text = " ".join(readme.split())
    can, proven = {act: can[act] for act in NOT_YET}, can["SETS_PROVEN"]
    for act, sentence in NOT_YET.items():
        if can[act] == (sentence in text):
            raise Stop(f"README.txt and the app disagree on {act} ({'on' if can[act] else 'off'} in the app)")
    if any(can.values()) == (ONLY_LOOKS in text):
        raise Stop("README.txt and the app disagree on whether it only looks")
    if any(can.values()) and UNDO not in readme:
        raise Stop("README.txt doesn't say how to undo what the app does (a part HOW TO UNDO)")
    if readme.count(WORKS) != 1:
        raise Stop('README.txt has no list "What works:"')
    works = pages_named(readme.split(WORKS)[1].split("\nWhat ")[0])
    for act, page in PAGE_OF.items():
        if can[act] != (page in works):
            name = ": ".join(filter(None, page))
            raise Stop(f'README.txt lists {name} under "What works:", or not, against {act} in the app')
    if can["CLEAN"] and proven == (DATABASES_STAY in text):
        raise Stop(f'README.txt and the app disagree on SETS_PROVEN ("{DATABASES_STAY}")')


def this_copy(root: Path, version: str) -> dict[str, str]:
    """The read-me's texts for the copy of this version, by the place each fills."""
    path = root / THIS_COPY
    if not path.is_file():
        raise Stop(f"{THIS_COPY} isn't there, with the read-me's texts for {version}")
    head, *parts = re.split(r"^\[(\w+)\]\n", path.read_text("utf-8"), flags=re.MULTILINE)
    if head.strip() != f"version {version}":
        raise Stop(f"{path.name} is written for {head.strip() or 'no version'}, not for version {version}")
    names, said = parts[::2], [text.strip() for text in parts[1::2]]
    if twice := sorted({n for n in names if names.count(n) > 1}):
        raise Stop(f"{path.name} has {', '.join(twice)} twice")
    for name, text in zip(names, said):
        if not text:
            raise Stop(f"{path.name} has no text for {name}")
        if left := PLACE.search(text):
            raise Stop(f"{path.name} still has {left[0]}")
    return dict(zip(names, said))


def fill(readme: str, known: dict[str, str], copy: dict[str, str] | None) -> str:
    """The read-me with its places filled; those of `copy` stay open in a draft (None)."""
    if copy is not None:
        open_places = set(PLACE.findall(readme)) - known.keys()
        if wrong := sorted(open_places ^ copy.keys()):
            raise Stop(f"README.txt's places and {THIS_COPY} differ: {', '.join(wrong)}")
        known = known | copy
    return PLACE.sub(lambda m: known.get(m[1], m[0]), readme)


def for_notepad(text: str) -> bytes:
    """As Windows 7's Notepad reads it: \\r\\n, and a mark in front of what isn't plain ASCII."""
    # Only the ends of lines change: a form feed in a licence is no end of a line.
    lines = re.split("\r\n|\r|\n", text.removeprefix("\ufeff").rstrip("\r\n"))
    text = "\r\n".join(lines) + "\r\n"
    return text.encode("ascii" if text.isascii() else "utf-8-sig")


def kind(exe: bytes) -> int:
    at = struct.unpack_from("<I", exe, 0x3C)[0] if exe[:2] == b"MZ" else 0
    if exe[at:at + 4] != b"PE\0\0":
        raise Stop("the program is no Windows program")
    return struct.unpack_from("<H", exe, at + 4)[0]


def says_version(exe: bytes) -> str:
    """The ProductVersion of the program's properties."""
    name = "ProductVersion\0".encode("utf-16-le")
    at = exe.find(name)
    if at < 0:
        return ""
    value = exe[at + len(name):][:200].decode("utf-16-le", "replace").lstrip("\0")
    return value.split("\0", 1)[0]


def check_name(name: str) -> None:
    """Stops at a file, by its name in the zip's folder, that people don't get."""
    if OURS.search(name):
        raise Stop(f"{name} is for reading crash reports here, and never in a zip")
    if name not in NAMES - {"licences"} and not LICENCE_FILE.fullmatch(name):
        raise Stop(f"{name} is no file a zip has (NAMES in pack.py)")


def texts(root: Path, lists: Path) -> dict[str, Path]:
    """Every text of the zip: its name there and where it comes from."""
    files = {
        "README.txt": root / "tools/release/README.txt",
        "LICENSE.txt": root / "LICENSE",
        "ATTRIBUTION.txt": root / "ATTRIBUTION.md",
        "THIRD-PARTY.txt": lists / "THIRD-PARTY.txt",
        "licences/RUST-STANDARD-LIBRARY.html": lists / "RUST-STANDARD-LIBRARY.html",
    }
    licences = {
        f"{listed.rsplit('/', 1)[0]}/{file}": name
        for listed, own in LISTS.items() for file, name in own.items()
    }
    there = {p.relative_to(root).as_posix() for p in root.glob(f"{DATA}/*")}
    if unknown := sorted(there - LISTS.keys() - licences.keys() - NO_LIST):
        raise Stop(f"{', '.join(unknown)}: built in, and pack.py knows no licence of it")
    return files | {name: root / file for file, name in licences.items()}


def pack(
    exe: Path, arch: str, version: str, commit: str, lists: Path, out: Path,
    root: Path = ROOT, ours: dict[str, list[str]] | None = None, draft: bool = False,
) -> Path:
    """The zip for `arch`, in `out`. `ours`: what no file may hold (this computer's, if not given).
    A `draft` may have a read-me that isn't finished, and says so."""
    ours = private_paths.of_this_computer() if ours is None else ours
    if exe.name.lower() != PROGRAM:
        raise Stop(f"{exe.name} isn't {PROGRAM}")
    data = exe.read_bytes()
    if kind(data) != MACHINE[arch]:
        raise Stop(f"the program isn't an {arch} one")
    if (said := says_version(data)) != version:
        raise Stop(f"the program says it is version {said or '(none)'}, not {version}")
    # Built with MCL_COMMIT: its crash reports name the commit.
    if commit.encode() not in data:
        raise Stop(f"the program doesn't hold its commit, {commit}")
    if not draft and (commit + DRAFT).encode() in data:
        raise Stop("the program was built as a draft")
    if held := [s.decode() for s in SWITCHES if s in data]:
        raise Stop(f"the program reads the switches for tests ({', '.join(held)})")
    contents = {PROGRAM: data}
    for name, path in texts(root, lists).items():
        check_name(name)
        text = path.read_text("utf-8") if path.is_file() else ""
        if not text.strip():
            raise Stop(f"{path.name} is missing or empty ({name} of the zip)")
        if name == "README.txt":
            check_acts(text, (root / ABILITIES).read_text("utf-8"))
            check_pages(text, (root / NAV).read_text("utf-8"))
            known = {"version": version, "commit": commit, "bits": BITS[arch]}
            copy = None if draft else this_copy(root, version)
            # Written here for one copy, by a person: the only text that could name them.
            words = {"the account's name": private_paths.account_names()}
            if copy and private_paths.found("\n".join(copy.values()).encode(), {}, words=words):
                raise Stop(f"{THIS_COPY} holds the account's name")
            text = fill(text, known, copy)
            if draft:
                text = "A DRAFT, NOT FOR USE\n\n" + text
        contents[name] = for_notepad(text)
    known = private_paths.known_in(root)
    for name, content in contents.items():
        if SYMBOLS in content[:64]:
            raise Stop(f"{name} holds a program's symbols")
        if hits := private_paths.found(content, ours, known):
            raise Stop(f"{name} holds {hits[0][0]} ({len(hits)} places, first at byte {hits[0][1]})")

    base = f"MisterCleaner-{version}-{arch}"
    contents = {f"{base}/{name}": content for name, content in contents.items()}
    out.mkdir(parents=True, exist_ok=True)
    part = out / f"{base}.zip.part"
    try:
        with zipfile.ZipFile(part, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for name, content in contents.items():
                # No time of this computer: the same files make the same zip.
                info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                z.writestr(info, content, compresslevel=9)
        with zipfile.ZipFile(part) as z:
            if {n: z.read(n) for n in z.namelist()} != contents:
                raise Stop("the zip read again isn't what went in")
        return part.replace(out / f"{base}.zip")
    finally:
        part.unlink(missing_ok=True)


def sums(out: Path) -> Path:
    """SHA256SUMS.txt beside the zips, one line each, as sha256sum writes them."""
    zips = sorted(out.glob("*.zip"))
    if not zips:
        raise Stop("no zip to sum")
    file = out / "SHA256SUMS.txt"
    lines = [f"{hashlib.sha256(z.read_bytes()).hexdigest()}  {z.name}\n" for z in zips]
    file.write_text("".join(lines), encoding="ascii", newline="\n")
    return file


def main() -> int:
    parser = argparse.ArgumentParser(description="Pack Mister Cleaner's zip.")
    parser.add_argument("--exe", type=Path)
    parser.add_argument("--arch", choices=MACHINE)
    parser.add_argument("--version")
    parser.add_argument("--commit")
    parser.add_argument("--lists", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--sums", action="store_true")
    parser.add_argument("--draft", action="store_true")
    a = parser.parse_args()
    if not a.sums and not all((a.exe, a.arch, a.version, a.commit, a.lists)):
        parser.error("--exe, --arch, --version, --commit and --lists go together")
    try:
        made = sums(a.out) if a.sums else pack(
            a.exe, a.arch, a.version, a.commit, a.lists, a.out, draft=a.draft
        )
    except Stop as why:
        print(f"No {'sums' if a.sums else 'zip'}: {why}", file=sys.stderr)
        return 1
    print(f"{made.name}: {made.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
