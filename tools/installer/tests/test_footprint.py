"""Tests of tools/installer/footprint.py and footprint.ps1. The list is only ever taken of the test's own
folder here."""

from __future__ import annotations

import contextlib
import io
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))
import footprint  # noqa: E402

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
WINDOWS = ["file\tC:\\Windows\\Tasks\\x\t10 1", "key\tHKLM\\SOFTWARE\\Vendor", "program\texplorer"]
INSTALLED = [
    "folder\tC:\\Program Files\\Mister Cleaner",
    "file\tC:\\Program Files\\Mister Cleaner\\mistercleaner.exe\t19 1",
    "key\tHKLM\\SOFTWARE\\Uninstall\\{0}_is1",
    "value\tHKLM\\SOFTWARE\\Uninstall\\{0}_is1\tDisplayName\tMister Cleaner",
]


class Compare(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()

    def run_on(self, before: list[str], after: list[str], *more: str, end: str = "end") -> tuple[int, str]:
        a, b = self.tmp / "a.txt", self.tmp / "b.txt"
        a.write_text("\n".join([*before, "end"]) + "\n", "utf-8")
        b.write_text("\n".join([*after, end]) + "\n", "utf-8")
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = footprint.main([str(a), str(b), *more])
        return code, said.getvalue()

    def test_what_an_install_made(self):
        code, said = self.run_on(WINDOWS, WINDOWS + INSTALLED)
        self.assertEqual(code, 0)
        # The key itself doesn't say whose it is; its value does.
        self.assertIn("Mister Cleaner's: 3\nOthers: 1 new key\n", said)
        self.assertIn("new     file    C:\\Program Files\\Mister Cleaner\\mistercleaner.exe", said)

    def test_a_removal_that_left_nothing(self):
        busy = ["file\tC:\\Windows\\Tasks\\x\t10 2", *WINDOWS[1:], "key\tHKLM\\SOFTWARE\\Other"]
        code, said = self.run_on(WINDOWS, busy, "--clean")
        self.assertEqual((code, said), (0, "Mister Cleaner's: 0\nOthers: 1 changed file, 1 new key\n"))
        self.assertIn("other   new     key     HKLM\\SOFTWARE\\Other", self.run_on(WINDOWS, busy, "--all")[1])

    def test_each_thing_left_fails(self):
        for left in (
            "folder\tC:\\ProgramData\\Mister Cleaner-0123456789abcdef",
            "key\tHKLM\\SOFTWARE\\Mister Cleaner",
            "folder\tC:\\Users\\someone\\AppData\\Roaming\\MisterCleaner",
            "program\tmistercleaner",
            INSTALLED[3],
        ):
            with self.subTest(left):
                self.assertEqual(self.run_on(WINDOWS, [*WINDOWS, left], "--clean")[0], 1)

    def test_what_was_kept_must_be_as_it_was(self):
        kept = "file\tC:\\Users\\someone\\AppData\\Roaming\\MisterCleaner\\settings.json\t"
        self.assertEqual(self.run_on([kept + "9 1"], [kept + "9 1"], "--clean")[0], 0)
        self.assertEqual(self.run_on([kept + "9 1"], [kept + "9 2"], "--clean")[0], 1)
        self.assertEqual(self.run_on([kept + "9 1"], [], "--clean")[0], 1)

    def test_windows_own_notes_are_not_ours(self):
        notes = [
            "file\tC:\\Windows\\Prefetch\\MISTERCLEANER.EXE-1.pf\t1 1",
            "value\tHKU\\S\\Software\\Local Settings\\MuiCache\tC:\\x\\mistercleaner.exe\tMister Cleaner",
        ]
        self.assertEqual(self.run_on([], notes, "--clean")[0], 0)

    def test_a_list_that_is_not_whole_is_no_pass(self):
        code, said = self.run_on(WINDOWS, WINDOWS, "--clean", end="")
        self.assertEqual(code, 2)
        self.assertIn("cut off", said)
        unread = "unread\tC:\\ProgramData\\Mister Cleaner-0123456789abcdef\tUnauthorizedAccessException"
        self.assertEqual(self.run_on(WINDOWS, [*WINDOWS, unread], "--clean")[0], 2)

    @unittest.skipUnless(sys.platform == "win32", "a script for Windows")
    def test_the_list_of_a_folder(self):
        top = self.tmp / "top"
        (top / "MisterCleaner" / "logs").mkdir(parents=True)
        (top / "MisterCleaner" / "logs" / "é.log").write_text("four", "ascii")
        outside = self.tmp / "outside"
        (outside / "deep").mkdir(parents=True)
        subprocess.run(["cmd", "/c", "mklink", "/J", str(top / "link"), str(outside)], check=True,
                       capture_output=True, creationflags=NO_WINDOW)
        out = self.tmp / "list.txt"
        command = ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
                   str(HERE / "footprint.ps1"), "-Out", str(out), "-Folders", str(top),
                   "-Keys", r"HKCU\Software\MisterCleanerTest-never-made"]
        done = subprocess.run(command, capture_output=True, text=True, creationflags=NO_WINDOW)
        self.assertEqual(done.returncode, 0, done.stderr)
        things = footprint.read(out)
        found = {t[:1] + (t[1].removeprefix(str(top)),) for t in things if t[0] != "program"}
        self.assertEqual(found, {
            ("folder", "\\MisterCleaner"), ("folder", "\\MisterCleaner\\logs"),
            ("file", "\\MisterCleaner\\logs\\é.log"), ("link", "\\link"),
        })
        self.assertTrue(things[("file", str(top / "MisterCleaner/logs/é.log"))].startswith("4 "))
        self.assertTrue(any(t[0] == "program" for t in things))


if __name__ == "__main__":
    unittest.main()
