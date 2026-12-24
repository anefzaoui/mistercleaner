"""Makes Mister Cleaner's installer (#44) from the zips tools/release/build-zip.ps1 made: the same
program and licence texts, byte for byte, so what was checked there is what gets installed.

    python -I tools/installer/build.py --zips <folder> --out <folder> [--arch x64|x86] [--draft]

<zips>: the zips and their SHA256SUMS.txt. <out>: outside the repository, empty or not there yet; it
gets the installers and a SHA256SUMS.txt of them. Without --arch both are made. Needs Inno Setup 6.3 or
later: ISCC.exe on PATH, in the ISCC environment variable, or in one of its usual folders. It downloads,
signs, publishes and starts nothing.

--draft: to try it out. Its installer id, its folder and its file's name are a draft's, so it never
takes the place of a real installation, and nobody mistakes it for a release. Without it, the installer's
id is read from tools/installer/app-id.txt, which the maintainer makes once and which never changes.

It stops, and leaves no installer, when a zip isn't the one in the list, holds a file no zip has or lacks
one, when the program isn't of the processor or version the zip's name says, or when Inno Setup fails.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SCRIPT = HERE / "mister-cleaner.iss"
APP_ID = HERE / "app-id.txt"
# No installation of a release or a test version ever has it.
DRAFT_ID = "00000000-0000-0000-0000-00000000D0AF"
GUID = re.compile(r"[0-9A-F]{8}(?:-[0-9A-F]{4}){3}-[0-9A-F]{12}")

PROGRAM = "mistercleaner.exe"
MACHINE = {"x64": 0x8664, "x86": 0x014C}
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:-pre\.(\d+))?")
# What a zip holds in its one folder (tools/release/pack.py): all of these, and the licences' texts.
NEEDED = frozenset({PROGRAM, "README.txt", "LICENSE.txt", "ATTRIBUTION.txt", "THIRD-PARTY.txt"})
LICENCE_FILE = re.compile(r"licences/[A-Za-z0-9-]+\.(?:txt|html)")
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


class Stop(Exception):
    """Why there is no installer."""


def win4(version: str) -> str:
    """Windows' four numbers of a version, as crates/version gives them to the program: a pre-release
    comes before its release (0.6.0-pre.1 is 0.5.65535.1)."""
    match = VERSION.fullmatch(version)
    if not match:
        raise Stop(f"{version} is no version (X.Y.Z or X.Y.Z-pre.N)")
    major, minor, patch = (int(n) for n in match.groups()[:3])
    if match[4] is None:
        return f"{major}.{minor}.{patch}.0"
    if patch:
        patch -= 1
    elif minor:
        minor, patch = minor - 1, 65535
    elif major:
        major, minor, patch = major - 1, 65535, 65535
    else:
        raise Stop(f"{version}: no version comes before 0.0.0")
    return f"{major}.{minor}.{patch}.{match[4]}"


def listed(zips: Path) -> dict[str, str]:
    """The sums in SHA256SUMS.txt, by file name."""
    file = zips / "SHA256SUMS.txt"
    if not file.is_file():
        raise Stop(f"no {file.name} beside the zips")
    lines = file.read_text("ascii").splitlines()
    return {name: digest for digest, name in (line.split("  ", 1) for line in lines if line.strip())}


def the_zip(zips: Path, arch: str) -> tuple[Path, str]:
    """The one zip for `arch` in the list, checked against its sum, and its version."""
    sums = listed(zips)
    name = re.compile(rf"MisterCleaner-({VERSION.pattern})-{arch}\.zip")
    found = [match for file in sums if (match := name.fullmatch(file))]
    if len(found) != 1:
        raise Stop(f"{len(found)} zips for {arch} in SHA256SUMS.txt, not one")
    path = zips / found[0][0]
    if not path.is_file():
        raise Stop(f"{path.name} isn't there")
    if hashlib.sha256(path.read_bytes()).hexdigest() != sums[path.name]:
        raise Stop(f"{path.name} isn't the file in SHA256SUMS.txt")
    return path, found[0][1]


def program_facts(exe: bytes) -> tuple[int, str]:
    """The program's processor, and the version its properties say (Windows' four numbers)."""
    at = struct.unpack_from("<I", exe, 0x3C)[0] if exe[:2] == b"MZ" else 0
    if exe[at:at + 4] != b"PE\0\0":
        raise Stop("the program is no Windows program")
    machine = struct.unpack_from("<H", exe, at + 4)[0]
    # VS_FIXEDFILEINFO: its signature, its own version, then the file's in two halves.
    info = exe.find(struct.pack("<II", 0xFEEF04BD, 0x00010000))
    if info < 0:
        raise Stop("the program says no version")
    high, low = struct.unpack_from("<II", exe, info + 8)
    return machine, f"{high >> 16}.{high & 0xFFFF}.{low >> 16}.{low & 0xFFFF}"


def unpack(path: Path, arch: str, version: str, to: Path) -> None:
    """The zip's files, checked, in the new folder `to`."""
    folder = path.stem + "/"
    with zipfile.ZipFile(path) as z:
        files = {name.removeprefix(folder): z.read(name) for name in z.namelist() if not name.endswith("/")}
    names = set(files)
    if odd := sorted(n for n in names - NEEDED if not LICENCE_FILE.fullmatch(n)):
        raise Stop(f"{path.name} holds {odd[0]}, which no zip has")
    if missing := sorted(NEEDED - names):
        raise Stop(f"{path.name} has no {missing[0]}")
    if names == NEEDED:
        raise Stop(f"{path.name} has no licences")
    machine, said = program_facts(files[PROGRAM])
    if machine != MACHINE[arch]:
        raise Stop(f"the program in {path.name} isn't an {arch} one")
    if said != win4(version):
        raise Stop(f"the program in {path.name} says {said}, not {win4(version)}")
    for name, content in files.items():
        target = to / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)


def app_id(draft: bool, file: Path = APP_ID) -> str:
    if draft:
        return DRAFT_ID
    if not file.is_file():
        raise Stop(f"{file.name} isn't there: the maintainer makes the installer's id, once (RELEASING.md)")
    text = file.read_text("utf-8").strip()
    if not GUID.fullmatch(text) or text == DRAFT_ID:
        raise Stop(f"{file.name} holds no id (a GUID in capitals, without braces)")
    return text


def compiler() -> Path:
    given = os.environ.get("ISCC") or shutil.which("ISCC")
    bases = [os.environ.get("LOCALAPPDATA", "") + r"\Programs", os.environ.get("ProgramFiles(x86)", ""),
             os.environ.get("ProgramFiles", "")]
    usual = [Path(base) / "Inno Setup 6" / "ISCC.exe" for base in bases if base]
    for path in ([Path(given)] if given else usual):
        if path.is_file():
            return path
    raise Stop("Inno Setup 6 isn't installed (ISCC.exe)")


def defines(version: str, arch: str, files: Path, out: Path, the_id: str, draft: bool) -> list[str]:
    """What the script is compiled with."""
    values = {"AppVersion": version, "FileVersion": win4(version), "Arch": arch, "Files": files,
              "Out": out, "AppId": the_id}
    return [f"/D{name}={value}" for name, value in values.items()] + (["/DDraft"] if draft else [])


def setup_name(version: str, arch: str, draft: bool) -> str:
    """The names of crates/update/src/release.rs; a draft's is none of them."""
    return f"MisterCleaner-{version}{'-draft' if draft else ''}-setup{'' if arch == 'x64' else '-' + arch}.exe"


def build(zips: Path, out: Path, arch: str, draft: bool) -> Path:
    iscc, the_id = compiler(), app_id(draft)
    path, version = the_zip(zips, arch)
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="mcl-installer-") as tmp:
        files, made = Path(tmp) / "files", Path(tmp) / "out"
        files.mkdir()
        unpack(path, arch, version, files)
        # Compiled aside: a half-written installer never lies in `out`.
        done = subprocess.run([str(iscc), "/Q", *defines(version, arch, files, made, the_id, draft), str(SCRIPT)],
                              capture_output=True, text=True, errors="replace", creationflags=NO_WINDOW)
        if done.returncode:
            raise Stop(f"Inno Setup failed ({done.returncode}):\n{done.stdout}{done.stderr}")
        if done.stdout.strip() or done.stderr.strip():
            print(done.stdout + done.stderr, file=sys.stderr)
        name = setup_name(version, arch, draft)
        if [p.name for p in made.iterdir()] != [name]:
            raise Stop(f"Inno Setup didn't make {name}")
        return Path(shutil.move(made / name, out / name))


def write_sums(out: Path, setups: list[Path]) -> None:
    lines = [f"{hashlib.sha256(s.read_bytes()).hexdigest()}  {s.name}\n" for s in sorted(setups)]
    (out / "SHA256SUMS.txt").write_text("".join(lines), encoding="ascii", newline="\n")


def main() -> int:
    parser = argparse.ArgumentParser(description="Make Mister Cleaner's installer.")
    parser.add_argument("--zips", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--arch", choices=MACHINE, action="append")
    parser.add_argument("--draft", action="store_true")
    a = parser.parse_args()
    out = a.out.resolve()
    try:
        if out.is_relative_to(ROOT):
            raise Stop("--out is inside the repository")
        if out.exists() and any(out.iterdir()):
            raise Stop(f"{out} isn't empty")
        setups = [build(a.zips, out, arch, a.draft) for arch in a.arch or MACHINE]
        write_sums(out, setups)
    except Stop as why:
        print(f"No installer: {why}", file=sys.stderr)
        return 1
    for setup in setups:
        print(f"{setup.name}: {setup.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
