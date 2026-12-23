"""Tests of tools/release/build-zip.ps1: the real script in a made-up repository, where the build and the
other tools only do what the test says. Windows only."""

from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


@unittest.skipUnless(sys.platform == "win32", "a script for Windows")
class BuildZip(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.repo, self.out = self.tmp / "repo", self.tmp / "out"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        for key, value in (("user.name", "Someone"), ("user.email", "someone@example.com"),
                           ("core.autocrlf", "false"), ("commit.gpgsign", "false")):
            self.git("config", key, value)
        self.write("Cargo.toml", 'version = "0.1.0-pre.1"\n')
        self.write("tools/release/build-zip.ps1", "")
        shutil.copy(HERE / "build-zip.ps1", self.repo / "tools/release/build-zip.ps1")
        self.write("tools/ci/win7_imports.py", "")
        self.write("tools/release/third_party.py", "")
        # Says that it was reached, as the packing would.
        self.write("tools/release/pack.py", "print('PACKED')\n")
        self.build("")

    def git(self, *args: str) -> str:
        done = subprocess.run(["git", "-C", str(self.repo), *args], check=True, capture_output=True,
                              text=True, creationflags=NO_WINDOW)
        return done.stdout.strip()

    def write(self, name: str, text: str) -> None:
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")

    def build(self, meanwhile: str) -> None:
        """A build that makes a program and, `meanwhile`, does something to the checkout."""
        self.write("tools/win7/cargo.ps1", """
$to = "$env:CARGO_TARGET_DIR\\x86_64-win7-windows-msvc\\release"
New-Item -ItemType Directory -Force $to | Out-Null
"exe" | Set-Content "$to\\mistercleaner.exe"
"pdb" | Set-Content "$to\\mistercleaner.pdb"
""" + meanwhile + "\n$global:LASTEXITCODE = 0\n")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "a build")
        self.publish()

    def publish(self) -> None:
        bare = self.tmp / "origin.git"
        if not bare.exists():
            self.git("init", "-q", "--bare", "-b", "main", str(bare))
            self.git("remote", "add", "origin", str(bare))
        self.git("push", "-q", "origin", "HEAD:main")

    def run_it(self, *more: str) -> tuple[int, str]:
        done = subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
             str(self.repo / "tools/release/build-zip.ps1"), "-Out", str(self.out), "-Arch", "x64", *more],
            capture_output=True, text=True, errors="replace", stdin=subprocess.DEVNULL,
            creationflags=NO_WINDOW)
        # The console breaks long lines.
        return done.returncode, " ".join((done.stdout + done.stderr).split())

    def test_a_clean_checkout_of_mains_newest_is_packed(self):
        code, said = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertIn("PACKED", said)
        self.assertNotIn("newest", said)

    def test_a_checkout_changed_during_the_build_isnt_packed(self):
        self.build('"more" | Add-Content Cargo.toml')
        code, said = self.run_it()
        self.assertNotEqual(code, 0)
        self.assertNotIn("PACKED", said)
        self.assertIn("changes that aren't committed", said)

    def test_a_checkout_moved_during_the_build_isnt_packed(self):
        self.build("& git commit -q --allow-empty -m other")
        for more in ((), ("-Draft",)):
            shutil.rmtree(self.out, ignore_errors=True)
            code, said = self.run_it(*more)
            self.assertNotEqual(code, 0)
            self.assertNotIn("PACKED", said)
            self.assertIn("the checkout moved", said)
            self.publish()

    def test_an_older_commit_is_packed_and_told(self):
        older = self.git("rev-parse", "HEAD")
        self.git("commit", "-q", "--allow-empty", "-m", "newer")
        self.publish()
        self.git("switch", "-q", "--detach", older)
        code, said = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertIn("PACKED", said)
        self.assertIn("isn't main's newest: main has 1 more", said)

    def test_a_commit_that_isnt_on_main_or_a_changed_checkout_builds_nothing(self):
        self.git("commit", "-q", "--allow-empty", "-m", "not pushed")
        self.assertIn("isn't on main", self.run_it()[1])
        self.publish()
        self.write("Cargo.toml", 'version = "0.1.0-pre.1"\n# more\n')
        self.assertIn("changes that aren't committed", self.run_it()[1])
        self.assertFalse((self.out / "build").exists())


if __name__ == "__main__":
    unittest.main()
