"""The licence texts of the crates built into Mister Cleaner, for the copies people get (#44).

    python -I tools/release/third_party.py --target x86_64-win7-windows-msvc --out <folder>

MIT, BSD, ISC, Apache-2.0 and the others ask that their text and copyright lines go with the
program. The crates are those `cargo tree` says the program is built from for that target, with its
own features (not those that only build or test it). Their texts are the licence files in their own
sources on this computer, and the comments in those sources that hold somebody's copyright: code of
others inside a crate is often told there only. Nothing is downloaded. What it can't decide fails the
run by name: a crate with no text, or one whose sources name a licence file that isn't there.

It writes THIRD-PARTY.txt, and RUST-STANDARD-LIBRARY.html: Rust's own list for its standard library,
from the toolchain the Windows 7 build uses (tools/win7/toolchain.txt).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[2]
PROGRAM = "mcl-app"

# A licence's file by its name, wherever it is in a crate; never code of that name (license.rs).
NAMED = re.compile(r"(un)?licen[cs]e|copying|copyright|notice", re.IGNORECASE)
# A folder of licences: every text in it (LICENSES/Zlib.txt).
FOLDER = re.compile(r"licen[cs]es", re.IGNORECASE)
CODE = {".rs", ".c", ".h", ".cc", ".cpp", ".py", ".go", ".pl", ".js", ".json", ".toml", ".sh", ".yml"}

# The sources whose comments are read, and the folders of a crate that are never built in.
SOURCES = {".rs", ".c", ".h", ".cc", ".cpp", ".s", ".asm", ".inc", ".glsl", ".txt", ".md"}
NOT_BUILT = {"tests", "benches", "examples", ".git"}
COPYRIGHT = re.compile(r"copyright\s*(?:\(c\)|©|\d{4}|by\b)", re.IGNORECASE)
# A licence file a source names: LICENSE.chromium.
A_FILE = re.compile(r"\b(?:UN)?(?:LICEN[CS]E|COPYING)[-.][A-Za-z0-9][-.A-Za-z0-9]*[A-Za-z0-9]")
# The names a crate's own licence goes by, whatever its file is called.
OWN = re.compile(r"[^-.]+(?:[-.](?:mit|apache|2\.0|apache-2\.0|bsd|zlib|isc|md|txt|html))+", re.IGNORECASE)
LINE_COMMENT = re.compile(r"\s*(//[/!]?|[#;*]+)")

# Texts whose files have other names: the fonts egui builds in.
ALSO = {
    "epaint_default_fonts": [
        "fonts/Hack-Regular.txt",
        "fonts/OFL.txt",
        "fonts/UFL.txt",
        "fonts/egui-icons.txt",
        "fonts/emoji-icon-font-mit-license.txt",
    ],
}


class Borrowed(NamedTuple):
    """Where the text of a crate that ships none is: `file` of the built-in crate `crate`, the text of
    `licence`, one the crate itself offers in its Cargo.toml."""

    crate: str
    file: str
    licence: str


# Crates whose published sources hold no licence text. The Apache License's own text is the same
# for everyone; their copyright lines are in their sources' comments, taken from there.
APACHE = Borrowed("serde", "LICENSE-APACHE", "Apache-2.0")
BORROWED = {
    "profiling": APACHE,
}

# Licence files a crate's sources name and its published copy leaves out: a file with the text, kept
# here (with its row in ATTRIBUTION.md); or the built-in crate that ships it, and where.
GIVEN = {
    # regex's read-me, of its sister crate's tables.
    ("regex", "LICENSE-UNICODE"): ("regex-syntax", "src/unicode_tables/LICENSE-UNICODE"),
}


# The git repositories whose own licence, at their root, stands for the crates in them that bring no
# text: the address we take it from, and the project those crates say they are of (`repository` in their
# Cargo.toml). Another author's crate kept in the same repository says something else, and stops the
# run: look where its licence is before anything is written here.
ROOTS = {
    "https://github.com/anefzaoui/accesskit.git": "https://github.com/AccessKit/accesskit",
    "https://github.com/anefzaoui/egui.git": "https://github.com/emilk/egui",
    "https://github.com/storytold/craft-libs": "https://github.com/storytold/craft-libs",
}


class Missing(Exception):
    """Something a complete list needs isn't there: which, one a line."""


def built_in(program: str, target: str, root: Path = ROOT) -> list[dict]:
    """The packages `program` is built from for `target`, itself included, by name and version.
    `cargo metadata` alone would add what other members of the workspace turn on."""
    tree = run("cargo", "tree", "-p", program, "-e", "normal", "--target", target, "--locked",
               "--offline", "--prefix", "none", "--format", "{p}", at=root)
    names = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    meta = json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked", "--offline",
            "--filter-platform", target, at=root)
    )
    packages = [p for p in meta["packages"] if (p["name"], f"v{p['version']}") in names]
    if len(packages) != len(names):
        raise Missing(f"cargo tree names {len(names)} crates, cargo metadata has {len(packages)} of them")
    return sorted(packages, key=lambda p: (p["name"], p["version"]))


def label(package: dict) -> str:
    return f"{package['name']} {package['version']}"


def folder_of(package: dict) -> Path:
    return Path(package["manifest_path"]).parent


def address(package: dict) -> str:
    """Where its sources are: of one from a git repository (a fork of ours, often), that repository and
    the commit built in, as its Cargo.toml still names the original."""
    source = package["source"]
    if source.startswith("git+"):
        url, _, commit = source.removeprefix("git+").partition("#")
        return f"{url.partition('?')[0]} at {commit}"
    return package.get("repository") or f"https://crates.io/crates/{package['name']}"


def read(path: Path) -> str:
    """The text at `path`, its line ends and the blanks around it made even."""
    text = path.read_bytes().decode("utf-8", "replace")
    return "\n".join(line.rstrip() for line in text.splitlines()).strip()


def pointed(path: Path) -> Path | None:
    """The file a pointer leads to: a link in a git repository, which Windows checks out as a file
    that holds the path alone. `path` itself when it is none; None when it leads nowhere."""
    text = read(path)
    if not re.fullmatch(r"[\w./-]{1,200}", text) or not NAMED.match(text.rsplit("/", 1)[-1]):
        return path
    there = path.parent / text
    return there if there.is_file() else None


def is_text(path: Path, base: Path) -> bool:
    if path.suffix.lower() in CODE:
        return False
    above = path.relative_to(base).parts[:-1]
    return bool(NAMED.match(path.name)) or any(FOLDER.fullmatch(part) for part in above)


def at_root(package: dict) -> list[Path]:
    """The licence files at the root of the git repository a crate is from, where a workspace keeps
    them; none for a crate from elsewhere. Beside a licence there, a folder of licences is for what
    other parts of the repository bring: of it only the texts named as the crate's own licence
    (LICENSES/OFL-1.1.txt). A crate whose sources name another one of them is stopped, not passed."""
    folder = folder_of(package)
    if not package["source"].startswith("git+"):
        return []
    top = next((d for d in (folder, *folder.parents) if (d / ".git").exists()), folder)
    entries = sorted(top.iterdir())
    files = [p for p in entries if p.is_file() and is_text(p, top)]
    for entry in entries:
        if entry.is_dir() and FOLDER.fullmatch(entry.name):
            inside = [p for p in sorted(entry.rglob("*")) if p.is_file() and is_text(p, top)]
            files += [p for p in inside if not files or p.parent == entry and offers(package, p.stem)]
    return files


def has_text(path: Path) -> bool:
    """Whether a text can be read there: not from an empty file or a pointer that leads nowhere."""
    there = pointed(path)
    return bool(there and read(there))


def own_texts(package: dict) -> list[str]:
    """The licence texts in the crate's own sources; for one from a git repository, also those beside
    the folders it is in, below the root ([`at_root`] has that one's)."""
    folder = folder_of(package)
    files = [p for p in sorted(folder.rglob("*")) if p.is_file() and is_text(p, folder)]
    if package["source"].startswith("git+"):
        above = [folder, *folder.parents]
        top = next((i for i, d in enumerate(above) if (d / ".git").exists()), 0)
        for between in above[1:top]:
            files += [p for p in sorted(between.iterdir()) if p.is_file() and is_text(p, between)]
    return texts_of(files)


def texts_of(files: list[Path]) -> list[str]:
    """What can be read in `files`, each text once."""
    texts = [read(p) for p in map(pointed, files) if p]
    return list(dict.fromkeys(t for t in texts if t))


def comment(lines: list[str], at: int, prose: bool) -> str:
    """The whole comment line `at` is in, without its marks; in `prose`, the paragraph; else the line."""

    def around(belongs) -> range:
        first = last = at
        while first > 0 and belongs(lines[first - 1]):
            first -= 1
        while last + 1 < len(lines) and belongs(lines[last + 1]):
            last += 1
        return range(first, last + 1)

    opened = next((i for i in range(at, -1, -1) if "/*" in lines[i] or ("*/" in lines[i] and i < at)), -1)
    if opened >= 0 and "/*" in lines[opened] and "*/" not in "".join(lines[opened:at]):
        closed = next((i for i in range(at, len(lines)) if "*/" in lines[i]), len(lines) - 1)
        taken = range(opened, closed + 1)
    elif mark := LINE_COMMENT.match(lines[at]):
        taken = around(lambda line: line.lstrip().startswith(mark[1][:2]))
    elif prose:
        taken = around(str.strip)
    else:
        taken = range(at, at + 1)
    bare = (re.sub(r"^\s*(?:/\*+!?|\*+/|//[/!]?|[#;*]+)?\s?|\s*\*+/\s*$", "", lines[i]) for i in taken)
    return "\n".join(line.rstrip() for line in bare).strip()


def in_sources(package: dict, own: list[str]) -> tuple[list[str], set[str]]:
    """The comments in the crate's sources that hold a copyright its own texts don't, and the
    licence files its sources name that aren't there with a text."""
    folder = folder_of(package)
    said = " ".join(" ".join(own).lower().split())
    notices, named = {}, set()
    there = {p.name.lower() for p in at_root(package) if has_text(p)}
    for above, folders, files in os.walk(folder):
        if Path(above) == folder:
            folders[:] = [f for f in folders if f not in NOT_BUILT]
        folders.sort()
        for name in sorted(files):
            path = Path(above) / name
            if NAMED.match(name) and has_text(path):
                there.add(name.lower())
            if path.suffix.lower() not in SOURCES or is_text(path, folder):
                continue
            data = path.read_bytes()
            if b"opyright" not in data and b"OPYRIGHT" not in data and b"LICEN" not in data:
                continue
            lines = data.decode("utf-8", "replace").splitlines()
            for at, line in enumerate(lines):
                if "LICEN" in line or "COPYING" in line:
                    named.update(f for f in A_FILE.findall(line) if not OWN.fullmatch(f))
                if found := COPYRIGHT.search(line):
                    words = " ".join(line[found.start():].lower().split())
                    if words not in said:
                        notices.setdefault(comment(lines, at, path.suffix.lower() in {".txt", ".md"}))
    return list(notices), {f for f in named if f.lower() not in there}


def offers(package: dict, licence: str) -> bool:
    return licence in re.split(r"[\s()/]+", package["license"] or "")


def document(
    packages: list[dict],
    borrowed: dict[str, Borrowed],
    given: dict[tuple[str, str], Path | tuple[str, str]],
    roots: dict[str, str],
) -> str:
    """THIRD-PARTY.txt's text. [`Missing`] names all that keeps it from being whole."""
    packages = sorted(
        (p for p in packages if p["source"] is not None), key=lambda p: (p["name"], p["version"])
    )
    by_name = {p["name"]: p for p in packages}
    wrong = [f"{name}: named in BORROWED, but not built in" for name in borrowed if name not in by_name]
    unused = set(given)
    not_rooted = set(roots)
    texts: dict[str, list[str]] = {}
    sources: dict[str, list[str]] = {}
    notes = []
    for package in packages:
        own = own_texts(package)
        if root := texts_of(at_root(package)):
            url = address(package).partition(" at ")[0]
            says = package.get("repository") or ""
            if not own:
                not_rooted.discard(url)
                if url not in roots or not f"{says}/".startswith(f"{roots[url]}/"):
                    wrong.append(f"{label(package)}: no licence text of its own, and it says it is of "
                                 f"{says or 'no project'}: is the one at the root of {url} its? (ROOTS)")
            own = list(dict.fromkeys(own + root))
        for file in ALSO.get(package["name"], []):
            path = folder_of(package) / file
            if path.is_file():
                own.append(read(path))
            else:
                wrong.append(f"{label(package)}: {file} isn't there")
        row = borrowed.get(package["name"])
        if row and own:
            wrong.append(f"{label(package)}: has a text of its own now, take it out of BORROWED")
        elif row:
            lender = by_name.get(row.crate)
            path = lender and folder_of(lender) / row.file
            if not offers(package, row.licence):
                wrong.append(f"{label(package)}: doesn't offer {row.licence}")
            elif not path or not path.is_file():
                wrong.append(f"{label(package)}: {row.crate}'s {row.file} isn't there")
            else:
                own = [read(path)]
                notes.append(f"{label(package)} ships no licence text; used under {row.licence}.")
        elif not own:
            wrong.append(f"{label(package)}: no licence text ({package['license']})")
        notices, named = in_sources(package, own)
        for file in sorted(named):
            key = (package["name"], file)
            unused.discard(key)
            where = given.get(key)
            if isinstance(where, tuple):
                # Its own crate's text, listed with that crate.
                lender = by_name.get(where[0])
                if not lender or not (folder_of(lender) / where[1]).is_file():
                    wrong.append(f"{label(package)}: {where[0]}'s {where[1]} isn't there")
            elif where:
                own.append(read(where))
            else:
                wrong.append(f"{label(package)}: its sources name {file}, which isn't there or has no text")
        for text in own:
            texts.setdefault(text, []).append(label(package))
        for text in notices:
            sources.setdefault(text, []).append(label(package))
    wrong += [f"{name}: {file} in GIVEN isn't needed" for name, file in sorted(unused)]
    wrong += [f"{url} in ROOTS isn't needed" for url in sorted(not_rooted)]
    if wrong:
        raise Missing("\n".join(wrong))
    if not packages:
        raise Missing("no crate found")

    line = "=" * 78
    out = [
        "Mister Cleaner is made with the libraries below. Each is under its own licence; their",
        "texts follow the list. Their sources are at the addresses given.",
        "Rust's standard library: RUST-STANDARD-LIBRARY.html.",
        "",
    ]
    for p in packages:
        out.append(f"{label(p)} ({p['license'] or 'see its text'}) {address(p)}")
    if notes:
        out += ["", *notes]
    for text, crates in texts.items():
        out += ["", line, ", ".join(crates), line, "", text]
    if sources:
        out += ["", line, "Notices in the sources of these libraries", line]
    for text, crates in sources.items():
        out += ["", f"-- {', '.join(crates)}", "", text]
    return "\n".join(out) + "\n"


def run(*command: str, at: Path = ROOT) -> str:
    done = subprocess.run(command, cwd=at, capture_output=True, text=True, encoding="utf-8")
    if done.returncode:
        sys.exit(f"{command[0]} failed:\n{done.stderr}")
    return done.stdout


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    try:
        packages = built_in(PROGRAM, args.target)
        text = document(packages, BORROWED, GIVEN, ROOTS)
    except Missing as missing:
        sys.exit(f"No THIRD-PARTY.txt, the licence texts aren't complete:\n{missing}")
    toolchain = (ROOT / "tools/win7/toolchain.txt").read_text().split()[0]
    sysroot = Path(run("rustc", f"+{toolchain}", "--print", "sysroot").strip())
    rust = sysroot / "share/doc/rust/COPYRIGHT-library.html"
    if not rust.is_file():
        sys.exit(f"Rust's list for its standard library isn't in the toolchain {toolchain}")
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "THIRD-PARTY.txt").write_text(text, encoding="utf-8", newline="\r\n")
    shutil.copyfile(rust, args.out / "RUST-STANDARD-LIBRARY.html")
    print(f"THIRD-PARTY.txt: {sum(p['source'] is not None for p in packages)} crates, {len(text.encode()) // 1024} KB")


if __name__ == "__main__":
    main()
