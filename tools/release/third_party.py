"""The licence texts of the crates built into Mister Cleaner, for the copies people get (#44).

    python -I tools/release/third_party.py --target x86_64-win7-windows-msvc --out <folder>

MIT, BSD, ISC, Apache-2.0 and the others ask that their text and copyright lines go with the
program. The crates are those `cargo metadata` says the program is made of for that target (not
those that only build or test it), their texts the files in their own sources on this computer:
nothing is downloaded, and a crate with no text fails the run by name.

It writes THIRD-PARTY.txt, and RUST-STANDARD-LIBRARY.html: Rust's own list for its standard library,
from the toolchain the Windows 7 build uses (tools/win7/toolchain.txt).
"""

from __future__ import annotations

import argparse
import json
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
# for everyone (its copyright line stands in a NOTICE file, which none of them has); BSD-3-Clause
# names its author, so alloc-stdlib's comes from its sister crate, of the same repository.
APACHE = Borrowed("serde", "LICENSE-APACHE", "Apache-2.0")
BORROWED = {
    "accesskit": APACHE,
    "accesskit_consumer": APACHE,
    "accesskit_windows": APACHE,
    "accesskit_winit": APACHE,
    "alloc-stdlib": Borrowed("alloc-no-stdlib", "LICENSE", "BSD-3-Clause"),
    "binary-merge": APACHE,
    "inplace-vec-builder": APACHE,
    "profiling": APACHE,
    "samply-symbols": APACHE,
    "scala-native-demangle": APACHE,
}


class Missing(Exception):
    """Something a complete list needs isn't there: which, one a line."""


def built_in(meta: dict, program: str) -> list[dict]:
    """The packages `program` is made of, from others' sources, sorted by name and version."""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i, p in packages.items() if p["name"] == program]
    seen: set[str] = set()
    while todo:
        one = todo.pop()
        if one in seen:
            continue
        seen.add(one)
        for dep in nodes[one]["deps"]:
            # A normal dependency has no kind; the others only build or test.
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    others = (packages[i] for i in seen if packages[i]["source"] is not None)
    return sorted(others, key=lambda p: (p["name"], p["version"]))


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


def is_text(path: Path, base: Path) -> bool:
    if path.suffix.lower() in CODE:
        return False
    above = path.relative_to(base).parts[:-1]
    return bool(NAMED.match(path.name)) or any(FOLDER.fullmatch(part) for part in above)


def own_texts(package: dict) -> list[str]:
    """The licence texts in the crate's own sources; for one from a git repository, those at the
    repository's root too, where a workspace keeps them."""
    folder = folder_of(package)
    files = [p for p in sorted(folder.rglob("*")) if p.is_file() and is_text(p, folder)]
    if package["source"].startswith("git+"):
        top = next((d for d in (folder, *folder.parents) if (d / ".git").exists()), folder)
        for entry in sorted(top.iterdir()):
            if entry.is_file() and is_text(entry, top):
                files.append(entry)
            elif entry.is_dir() and FOLDER.fullmatch(entry.name):
                files += sorted(p for p in entry.rglob("*") if p.is_file() and is_text(p, top))
    texts = [read(p) for p in files]
    return list(dict.fromkeys(t for t in texts if t))


def offers(package: dict, licence: str) -> bool:
    return licence in re.split(r"[\s()/]+", package["license"] or "")


def document(meta: dict, program: str, borrowed: dict[str, Borrowed]) -> str:
    """THIRD-PARTY.txt's text. [`Missing`] names every crate that keeps it from being whole."""
    packages = built_in(meta, program)
    by_name = {p["name"]: p for p in packages}
    wrong = [f"{name}: named in BORROWED, but not built in" for name in borrowed if name not in by_name]
    texts: dict[str, list[str]] = {}
    notes = []
    for package in packages:
        own = own_texts(package)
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
        for text in own:
            texts.setdefault(text, []).append(label(package))
    if wrong:
        raise Missing("\n".join(wrong))
    if not packages:
        raise Missing(f"{program}: no crate found")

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
    return "\n".join(out) + "\n"


def run(*command: str) -> str:
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if done.returncode:
        sys.exit(f"{command[0]} failed:\n{done.stderr}")
    return done.stdout


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    meta = json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked", "--offline",
            "--filter-platform", args.target)
    )
    try:
        text = document(meta, PROGRAM, BORROWED)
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
    print(f"THIRD-PARTY.txt: {len(built_in(meta, PROGRAM))} crates, {len(text.encode()) // 1024} KB")


if __name__ == "__main__":
    main()
