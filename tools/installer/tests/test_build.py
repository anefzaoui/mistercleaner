"""Tests of tools/installer/build.py and mister-cleaner.iss, on made-up zips; nothing is installed or run
but Inno Setup's compiler, and that only where it is installed."""

from __future__ import annotations

import hashlib
import os
import re
import struct
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import build  # noqa: E402

VERSION = "0.2.0-pre.3"


def program(machine: int = 0x8664, version: tuple[int, ...] = (0, 1, 65535, 3)) -> bytes:
    """As much of a program as build.py reads: its processor and its version."""
    a, b, c, d = version
    head = b"MZ".ljust(0x3C, b"\0") + struct.pack("<I", 0x40) + b"PE\0\0" + struct.pack("<H", machine)
    return head + bytes(50) + struct.pack("<IIII", 0xFEEF04BD, 0x10000, a << 16 | b, c << 16 | d) + bytes(40)


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.zips = self.tmp / "zips"
        self.zips.mkdir()

    def files(self, **more: bytes | None) -> dict[str, bytes]:
        files = {name: b"text" for name in build.NEEDED}
        files |= {build.PROGRAM: program(), "licences/Some-List.txt": b"text"}
        return files

    def put(self, files: dict[str, bytes], arch: str = "x64", version: str = VERSION) -> Path:
        path = self.zips / f"MisterCleaner-{version}-{arch}.zip"
        with zipfile.ZipFile(path, "w") as z:
            for name, content in files.items():
                z.writestr(f"{path.stem}/{name}", content)
        with (self.zips / "SHA256SUMS.txt").open("a", encoding="ascii") as sums:
            sums.write(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n")
        return path

    def stops(self, why: str, act, *args):
        with self.assertRaisesRegex(build.Stop, why):
            act(*args)

    def unpacked(self, files: dict[str, bytes], arch: str = "x64"):
        path = self.put(files, arch)
        build.unpack(path, arch, VERSION, self.tmp / "files")


class Zips(Case):
    def test_the_files_come_out_as_they_went_in(self):
        files = self.files()
        self.unpacked(files)
        out = self.tmp / "files"
        got = {p.relative_to(out).as_posix(): p.read_bytes() for p in out.rglob("*") if p.is_file()}
        self.assertEqual(got, files)

    def test_a_zip_that_is_not_the_one_in_the_list(self):
        path = self.put(self.files())
        self.assertEqual(build.the_zip(self.zips, "x64"), (path, VERSION))
        path.write_bytes(path.read_bytes() + b"x")
        self.stops("isn't the file in", build.the_zip, self.zips, "x64")
        path.unlink()
        self.stops("isn't there", build.the_zip, self.zips, "x64")
        self.stops("0 zips for x86", build.the_zip, self.zips, "x86")

    def test_two_versions_side_by_side(self):
        self.put(self.files())
        self.put(self.files(), version="0.2.0")
        self.stops("2 zips for x64", build.the_zip, self.zips, "x64")

    def test_no_list(self):
        self.stops("no SHA256SUMS.txt", build.the_zip, self.zips, "x64")

    def test_a_file_no_zip_has(self):
        for name in ("mistercleaner.pdb", "other.exe", "licences/run.exe", "licences/a/b.txt", "../x.txt"):
            with self.subTest(name):
                self.stops("which no zip has", self.unpacked, self.files() | {name: b"x"})
        self.assertFalse((self.tmp / "x.txt").exists())

    def test_a_missing_file(self):
        for name in sorted(build.NEEDED):
            with self.subTest(name):
                files = self.files()
                del files[name]
                self.stops(f"has no {name}", self.unpacked, files)
        files = self.files()
        del files["licences/Some-List.txt"]
        self.stops("no licences", self.unpacked, files)

    def test_another_programs(self):
        for wrong, why in ((program(0x014C), "isn't an x64 one"), (program(version=(0, 2, 0, 0)), "says 0.2.0.0"),
                           (b"text", "no Windows program"), (program()[:0x60], "says no version")):
            with self.subTest(why):
                self.stops(why, self.unpacked, self.files() | {build.PROGRAM: wrong})


class Names(Case):
    def test_windows_numbers_order_as_the_versions_do(self):
        for version, numbers in (("0.2.0", "0.2.0.0"), ("0.2.0-pre.1", "0.1.65535.1"),
                                 ("0.2.3-pre.4", "0.2.2.4"), ("1.0.0-pre.2", "0.65535.65535.2")):
            self.assertEqual(build.win4(version), numbers)
        for bad in ("0.2", "0.0.0-pre.1", "v0.2.0", "0.2.0-beta"):
            with self.subTest(bad), self.assertRaises(build.Stop):
                build.win4(bad)

    def test_the_update_check_finds_the_installer_by_its_name(self):
        self.assertEqual(build.setup_name("0.3.0", "x64", False), "MisterCleaner-0.3.0-setup.exe")
        self.assertEqual(build.setup_name("0.3.0", "x86", False), "MisterCleaner-0.3.0-setup-x86.exe")
        # Said there in the program's own code.
        release = (ROOT / "crates/update/src/release.rs").read_text("utf-8")
        self.assertIn('Install::Installer => (named("setup"), "exe")', release)
        self.assertIn('vec![format!("{PRODUCT}-{version}-{tail}.{ext}")]', release)

    def test_the_id_is_the_maintainers(self):
        file = self.tmp / "app-id.txt"
        self.assertEqual(build.app_id(True, file), build.DRAFT_ID)
        self.stops("the maintainer makes", build.app_id, False, file)
        for bad in ("", "{12345678-1234-1234-1234-123456789ABC}", "soon", build.DRAFT_ID):
            file.write_text(bad)
            self.stops("holds no id", build.app_id, False, file)
        file.write_text("12345678-1234-1234-1234-123456789ABC\n")
        self.assertEqual(build.app_id(False, file), "12345678-1234-1234-1234-123456789ABC")


class Script(Case):
    """What the installer promises, read in its script."""

    text = (HERE / "mister-cleaner.iss").read_text("utf-8")

    def test_its_numbers_are_the_programs(self):
        rust = (ROOT / "crates/app/src/win32/removal.rs").read_text("utf-8")
        for ours, theirs in (("KeptAnswer", "ANSWER"), ("KeptAccount", "ACCOUNT"),
                             ("KeptComputer", "COMPUTER"), ("KeptOff", "OFF")):
            here = re.search(rf"^  {ours} = (\d+);", self.text, re.MULTILINE)
            there = re.search(rf"^const {theirs}: u8 = (\d+);", rust, re.MULTILINE)
            self.assertEqual(here[1], there[1], ours)
        self.assertIn('"--remove-kept"', (ROOT / "crates/app/src/lib.rs").read_text("utf-8"))
        for what in re.findall(r"AskProgram\('(\w+)'\)", self.text):
            self.assertIn(f'"{what}" => Some(', rust)

    def test_nothing_is_ticked_downloaded_or_ended(self):
        sections = re.split(r"^\[(\w+)\]$", self.text, flags=re.MULTILINE)
        parts = dict(zip(sections[1::2], sections[2::2]))
        for line in re.findall(r"^Name:.*$", parts["Tasks"], re.MULTILINE):
            self.assertIn("unchecked", line)
        # Started without being asked only for the program's own update, which closed it.
        for line in re.findall(r"^Filename:.*$", parts["Run"], re.MULTILINE):
            self.assertRegex(line, "unchecked|Check: Relaunch$")
        self.assertEqual(len(re.findall(r"^Source:", parts["Files"], re.MULTILINE)), 1)
        self.assertIn("CloseApplications=no", parts["Setup"])
        for word in ("CreateDownloadPage", "DownloadTemporaryFile", "taskkill", "TerminateProcess", "DelTree"):
            self.assertFalse(word in self.text, word)

    def test_keeping_is_the_safe_answer(self):
        self.assertIn("MB_YESNO or MB_DEFBUTTON2", self.text)
        self.assertRegex(self.text, r"if UninstallSilent then\s+begin\s+RemoveKept := ToldToRemoveKept;")

    def code(self, name: str) -> str:
        """A function of the script, from its name to its end."""
        found = re.search(rf"^(?:function|procedure) {name}\b.*?^end;$", self.text, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(found, name)
        return found[0]

    def test_a_folder_is_judged_on_every_way_in(self):
        # The folder's page is skipped by an update, and by nobody else.
        self.assertIn("FolderProblem(WizardDirValue)", self.code("NextButtonClick"))
        ready = self.code("PrepareToInstall")
        self.assertIn("FolderProblem(WizardDirValue)", ready)
        self.assertLess(ready.index("FolderProblem"), ready.index("ProgramClosed"))
        judge = self.code("FolderProblem")
        self.assertIn("mistercleaner.portable", judge)
        self.assertRegex(judge, r"not IsOurs\(Dir\) and not IsEmpty\(Dir\)")
        self.assertRegex(judge, r"IsAdminInstallMode and not KeptFromOthers\(Dir\)")
        self.assertIn("{commonpf}", self.code("KeptFromOthers"))
        # A folder that can't be looked into isn't an empty one.
        self.assertRegex(self.code("IsEmpty"), r"Result := not DirExists\(Dir\);")

    def test_an_older_setup_stops_before_anything_else(self):
        start = self.code("InitializeSetup")
        self.assertIn("NewerInstalled", start)
        newer = self.code("NewerInstalled")
        self.assertIn("StrToVersion('{#FileVersion}'", newer)
        self.assertRegex(newer, r"ComparePackedVersion\(Theirs, Mine\) > 0")

    def test_an_update_of_the_program_itself(self):
        # The switch the program starts it with, and a silent run only.
        self.assertRegex(self.code("Relaunch"), r"WizardSilent and \(ExpandConstant\('\{param:relaunch\|0\}'\) = '1'\)")
        self.assertRegex(self.text, r'(?m)^Filename: "\{app\}\\\{#AppExe\}"; Flags: nowait runasoriginaluser; Check: Relaunch$')
        # Said there in the program's own code, once its update is in (#17).
        job = (ROOT / "crates/update/src/job.rs")
        if job.is_file() and "SETUP_ARGS" in job.read_text("utf-8"):
            self.assertIn('"/relaunch=1"', job.read_text("utf-8"))
        # It closed itself for the update: when that stops, the version from before starts again.
        self.assertRegex(self.code("DeinitializeSetup"), r"if Relaunch and not Installed")
        self.assertIn("/update-undone=", self.code("DeinitializeSetup"))

    def test_only_a_file_in_use_counts_as_open(self):
        self.assertRegex(self.text, r"InUse = 32;")
        self.assertNotIn("TFileStream", self.text)
        self.assertRegex(self.code("ProgramClosed"), r"OpenError <> InUse")

    def test_it_compiles(self):
        try:
            build.compiler()
        except build.Stop as why:
            # Said where it is seen; where the compiler has to be there, NEED_INNO_SETUP=1 makes it a failure.
            self.assertNotEqual(os.environ.get("NEED_INNO_SETUP"), "1", why)
            mark = "::warning::" if os.environ.get("GITHUB_ACTIONS") == "true" else "\nWarning: "
            print(f"{mark}The installer's script was not compiled here. {why}", flush=True)
            self.skipTest(str(why))
        self.put(self.files())
        self.put(self.files() | {build.PROGRAM: program(0x014C)}, "x86")
        for arch in build.MACHINE:
            made = build.build(self.zips, self.tmp / "out", arch, draft=True)
            self.assertEqual(made.name, build.setup_name(VERSION, arch, True))
            _, version = build.program_facts(made.read_bytes())
            self.assertEqual(version, build.win4(VERSION))


if __name__ == "__main__":
    unittest.main()
