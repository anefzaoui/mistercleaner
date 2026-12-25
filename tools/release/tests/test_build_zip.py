"""Tests of tools/release/build-zip.ps1: the real script in a made-up repository, where the build and the
other tools only do what the test says. Windows only."""

from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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
        self.write("tools/release/start_libraries.py", "")
        self.write("tools/release/third_party.py", "")
        # Says that it was reached, as the packing would, and leaves the files it would.
        self.write("tools/release/pack.py", """
import sys
from pathlib import Path
out = Path(sys.argv[sys.argv.index("--out") + 1])
out.mkdir(parents=True, exist_ok=True)
if "--sums" in sys.argv:
    (out / "SHA256SUMS.txt").write_text("sums")
else:
    (out / "a.zip").write_text("zip")
    print("PACKED")
""")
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
[IO.File]::WriteAllText("$to\\mistercleaner.exe", "exe")
[IO.File]::WriteAllText("$to\\mistercleaner.pdb", "pdb")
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
        self.assertEqual(sorted(p.name for p in (self.out / "zips").iterdir()), ["SHA256SUMS.txt", "a.zip"])
        # Its symbols are kept, under a name of this commit's own.
        short = self.git("rev-parse", "HEAD")[:12]
        kept = [p.name for p in (self.out / "symbols").iterdir()]
        self.assertEqual(kept, [f"mistercleaner-0.1.0-pre.1-x64-{short}.pdb"])

    def test_a_folder_with_brackets_is_one_like_any_other(self):
        self.out = self.tmp / "out [1]"
        code, said = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertEqual(len(list((self.out / "symbols").glob("*.pdb"))), 1)
        code, said = self.run_it()
        self.assertNotEqual(code, 0)
        self.assertIn("isn't empty", said)

    def test_a_build_without_its_symbols_gives_no_zip(self):
        self.build('[IO.File]::Delete("$to\\mistercleaner.pdb")')
        code, said = self.run_it()
        self.assertNotEqual(code, 0)
        self.assertNotIn("PACKED", said)
        self.assertIn("the x64 build left no mistercleaner.pdb", said)

    def test_a_program_that_needs_another_library_gives_no_zip(self):
        self.write("tools/release/start_libraries.py", """
import sys
from pathlib import Path
sys.exit("needs other.dll" if Path(sys.argv[1]).read_text() == "exe" else 0)
""")
        self.build("")
        for more in ((), ("-Draft",)):
            shutil.rmtree(self.out, ignore_errors=True)
            code, said = self.run_it(*more)
            self.assertNotEqual(code, 0)
            self.assertNotIn("PACKED", said)
            self.assertIn("the check of the libraries x64 needs from the start failed", said)
            self.assertFalse((self.out / "zips").exists())

    def test_a_path_into_the_build_s_or_cargo_s_folder_gives_no_zip(self):
        """Also where they lie outside the user's folder and the checkout: the packing's own check, on
        a program that holds one."""
        shutil.copy(HERE / "private_paths.py", self.repo / "tools/release/private_paths.py")
        self.write("tools/release/pack.py", """
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import private_paths
out = Path(sys.argv[sys.argv.index("--out") + 1])
if "--sums" not in sys.argv:
    ours = {"a build folder": private_paths.of_this_computer().get("a build folder", [])}
    exe = Path(sys.argv[sys.argv.index("--exe") + 1]).read_bytes()
    if hits := [h for h in private_paths.found(exe, ours) if h[0] in ours]:
        sys.exit(f"holds {hits[0][0]}")
    out.mkdir(parents=True, exist_ok=True)
    print("PACKED")
""")
        moved = self.tmp / "cargo of mine"
        with mock.patch.dict("os.environ", {"CARGO_HOME": str(moved)}):
            for folder, packed in ((r"$env:CARGO_TARGET_DIR", False), (r"$env:CARGO_HOME", False), ("cargo", True)):
                shutil.rmtree(self.out, ignore_errors=True)
                self.build(f'[IO.File]::WriteAllText("$to\\mistercleaner.exe", "x{folder}\\a.rs")')
                code, said = self.run_it()
                self.assertEqual((code == 0, "PACKED" in said), (packed, packed), said)
                self.assertEqual("holds a build folder" in said, not packed, said)

    def test_no_zip_lies_there_when_the_sums_fail(self):
        self.write("tools/release/pack.py", """
import sys
from pathlib import Path
out = Path(sys.argv[sys.argv.index("--out") + 1])
out.mkdir(parents=True, exist_ok=True)
(out / "a.zip").write_text("zip")
sys.exit("--sums" in sys.argv)
""")
        self.build("")
        code, said = self.run_it()
        self.assertNotEqual(code, 0)
        self.assertIn("the checksums failed", said)
        self.assertFalse((self.out / "zips").exists())

    def test_a_profile_changed_by_the_shell_stops_it(self):
        with mock.patch.dict("os.environ", {"CARGO_PROFILE_RELEASE_DEBUG": "0"}):
            code, said = self.run_it()
        self.assertNotEqual(code, 0)
        self.assertIn("CARGO_PROFILE_RELEASE_DEBUG", said)
        self.assertFalse((self.out / "build").exists())

    def test_a_new_file_counts_whatever_git_is_set_to(self):
        self.git("config", "status.showUntrackedFiles", "no")
        self.write("crates/new.rs", "")
        self.assertIn("changes that aren't committed", self.run_it()[1])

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
