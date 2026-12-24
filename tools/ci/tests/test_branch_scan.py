"""Tests of `tools/ci/history_scan.py --branch`, the check of a pull request's own commits, from the
outside: the script as CI runs it, on a small repository made for each test, with the toolbox's real
scanner. CI's job checks the toolbox out; anywhere else, name it (without it these tests are skipped):

    TOOLBOX=<ai-rulebook>/toolbox python3 -m unittest discover -s tools/ci/tests
"""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_ci_steps import REPO, run_blocks  # noqa: E402

SCRIPT = REPO / "tools/ci/history_scan.py"
LIST = "tools/ci/history-accepted.tsv"
TOOLBOX = os.environ.get("TOOLBOX", "")
KIND = "path into a user folder"
# Written in parts: the scans read this file too.
PATH = "let p = r\"C:\\Us" + "ers\\Ann\\notes\";"
SECRET = "let t = \"gh" + "p_" + "A1b2C3d4" * 5 + "\";"


def bash() -> str:
    """Git's own bash: on Windows the one on the PATH may be another system's."""
    if os.name == "nt":
        for folder in Path(shutil.which("git") or "").resolve().parents:
            if (folder / "bin/bash.exe").is_file():
                return str(folder / "bin/bash.exe")
    return "bash"


@unittest.skipUnless(TOOLBOX or os.environ.get("GITHUB_ACTIONS"), "TOOLBOX names no toolbox")
class BranchScan(unittest.TestCase):
    def setUp(self):
        self.scanner = Path(TOOLBOX, "components/scan-for-secrets.py")
        self.assertTrue(TOOLBOX and self.scanner.is_file(), "no scanner in TOOLBOX")
        folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        self.repo = self.dir / "repo"
        subprocess.run(["git", "init", "-q", "-b", "main", str(self.repo)], check=True)
        for key, value in {"user.name": "t", "user.email": "t@example.com", "gc.auto": "0",
                           "commit.gpgsign": "false", "core.autocrlf": "false"}.items():
            self.git("config", key, value)
        self.commit({LIST: "# none\n", "a.rs": "one\ntwo\nthree\n"})
        self.git("switch", "-q", "-c", "topic")

    def git(self, *args: str, ok: tuple[int, ...] = (0,), **more) -> str:
        done = subprocess.run(["git", "-C", str(self.repo), *args], capture_output=True,
                              encoding="utf-8", check=False, **more)
        self.assertIn(done.returncode, ok, done.stderr)
        return done.stdout.strip()

    def write(self, files: dict[str, str | None]):
        for name, text in files.items():
            file = self.repo / name
            if text is None:
                file.unlink()
                continue
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(text.encode("utf-8"))

    def commit(self, files: dict[str, str | None], message: str = "a step") -> str:
        self.write(files)
        self.git("add", "-A")
        self.git("commit", "-q", "--cleanup=verbatim", "-F", "-", input=message)
        return self.git("rev-parse", "HEAD")

    def on_main(self, files: dict[str, str | None]) -> str:
        self.git("switch", "-q", "main")
        sha = self.commit(files)
        self.git("switch", "-q", "topic")
        return sha

    def ran(self, *command: str, cwd: Path, **more) -> tuple[int, str]:
        done = subprocess.run(command, cwd=cwd, capture_output=True, encoding="utf-8",
                              check=False, **more)
        said = done.stdout + done.stderr
        for text in ("Ann", "A1b2"):
            self.assertNotIn(text, said, "the log holds the text of a line")
        self.assertNotIn("Traceback", said)
        return done.returncode, said

    def scan(self) -> tuple[int, str]:
        return self.ran(sys.executable, "-I", str(SCRIPT), str(self.scanner), "--branch", "main",
                        "topic", cwd=self.repo)

    def passes(self, *says: str):
        code, said = self.scan()
        self.assertEqual(code, 0, said)
        for text in says:
            self.assertIn(text, said)

    def finds(self, *places: str):
        """The scan fails, for these places and no other."""
        code, said = self.scan()
        self.assertEqual(code, 1, said)
        self.assertEqual([row for row in said.splitlines() if row.endswith((KIND, "GitHub token"))],
                         list(places), said)

    def breaks(self, why: str):
        code, said = self.scan()
        self.assertEqual(code, 2, said)
        self.assertIn(why, said)

    # What one commit adds and the next takes out.

    def test_a_path_the_next_commit_removes_is_found(self):
        planted = self.commit({"a.rs": f"one\n{PATH}\nthree\n"})
        self.commit({"a.rs": "one\n2\nthree\n"})
        net = self.ran(sys.executable, "-I", str(self.scanner), "--diff", "main...topic",
                       cwd=self.repo)
        self.assertEqual(net[0], 0, "the scan of the net change was meant to miss it")
        self.finds(f"{planted[:12]}:a.rs:2: {KIND}")

    def test_a_secret_the_next_commit_removes_is_found(self):
        planted = self.commit({"a.rs": f"one\n{SECRET}\nthree\n"})
        self.commit({"a.rs": "one\n2\nthree\n"})
        self.finds(f"{planted[:12]}:a.rs:2: GitHub token")

    def test_the_same_commits_without_a_plant_pass(self):
        self.commit({"a.rs": "one\nlet p = 1;\nthree\n"})
        self.commit({"a.rs": "one\n2\nthree\n"})
        self.passes("0 finding(s): 0 accepted, 0 not (2 added line(s) read, 2 commit(s), 0 merge(s))")

    def test_a_branch_rewritten_without_it_passes(self):
        self.commit({"a.rs": f"{PATH}\n"})
        self.git("reset", "-q", "--hard", "main")
        self.commit({"a.rs": "clean\n"})
        self.passes("1 commit(s)")

    # Which commits are the branch's own.

    def test_what_main_added_since_does_not_count(self):
        self.commit({"b.rs": "mine\n"})
        self.on_main({"c.rs": f"{PATH}\n"})
        self.passes("1 commit(s), 0 merge(s)")

    def test_main_merged_into_the_branch_does_not_count(self):
        self.commit({"b.rs": "mine\n"})
        self.on_main({"c.rs": f"{PATH}\n"})
        self.git("merge", "-q", "--no-edit", "main")
        self.passes("(1 added line(s) read, 2 commit(s), 1 merge(s))")

    def test_another_branch_merged_into_it_is(self):
        self.git("switch", "-q", "-c", "other")
        planted = self.commit({"c.rs": f"{PATH}\n"})
        self.commit({"c.rs": "clean\n"})
        self.git("switch", "-q", "topic")
        self.commit({"b.rs": "mine\n"})
        self.git("merge", "-q", "--no-edit", "other")
        self.finds(f"{planted[:12]}:c.rs:1: {KIND}")

    def resolve(self, ours: str, theirs: str, resolved: str) -> str:
        self.commit({"a.rs": f"one\n{ours}\nthree\n"})
        self.on_main({"a.rs": f"one\n{theirs}\nthree\n"})
        self.git("merge", "-q", "main", ok=(1,))
        return self.commit({"a.rs": f"one\n{resolved}\nthree\n"})

    def test_a_line_only_a_conflicts_resolution_adds_is_found(self):
        merge = self.resolve("ours", "theirs", f"both\n{PATH}")
        self.commit({"a.rs": "one\nboth\nthree\n"})
        self.finds(f"{merge[:12]}:a.rs:3: {KIND}")

    def test_a_resolution_that_keeps_mains_line_adds_nothing(self):
        self.resolve("ours", PATH, PATH)
        self.passes("2 commit(s), 1 merge(s)")

    def test_a_merge_of_three_is_compared_with_its_first_parent(self):
        for name in ("x", "y"):
            self.git("switch", "-q", "-c", name, "main")
            self.commit({f"{name}.rs": "clean\n"})
        self.git("switch", "-q", "topic")
        self.commit({"b.rs": "mine\n"})
        self.git("merge", "-q", "--no-commit", "x", "y")
        merge = self.commit({"b.rs": f"mine\n{SECRET}\n"})
        self.finds(f"{merge[:12]}:b.rs:2: GitHub token")

    # What a commit's message says.

    def test_a_path_or_a_secret_in_a_message_is_found(self):
        first = self.commit({"b.rs": "1\n"}, f"A step\n\nSeen in {PATH}\n")
        second = self.commit({"b.rs": "2\n"}, f"{SECRET}\n\nmore\n")
        self.finds(f"{second[:12]}:/message:1: GitHub token", f"{first[:12]}:/message:3: {KIND}")

    def test_a_merges_message_is_read_and_mains_are_not(self):
        self.commit({"b.rs": "mine\n"})
        self.git("switch", "-q", "main")
        self.commit({"c.rs": "later\n"}, f"A step on main {PATH}")
        self.git("switch", "-q", "topic")
        self.git("merge", "-q", "-m", f"Merge main\n\n{PATH}", "main")
        self.finds(f"{self.git('rev-parse', 'HEAD')[:12]}:/message:3: {KIND}")

    def test_every_line_of_a_message_is_read_whatever_ends_it(self):
        # Python and the scanner end a line at more characters than git does.
        marks = "\r", "\f", "\v", "\x1c", "\x85", "\u2028"
        planted = [self.commit({"b.rs": f"{n}\n"}, f"A step\n\nthen{mark}{PATH}\r\nend\n\n")
                   for n, mark in enumerate(marks)]
        self.finds(*(f"{sha[:12]}:/message:3: {KIND}" for sha in reversed(planted)))

    def test_an_empty_message(self):
        self.write({"b.rs": "1\n"})
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty-message", "-m", "")
        self.passes("1 commit(s)")

    def raw_commit(self, message: bytes, headers: bytes = b"", author: bytes = b"t") -> str:
        """A commit written by hand: git's own command would not make most of these."""
        parent = self.git("rev-parse", "topic")
        tree = self.git("rev-parse", "topic^{tree}")
        body = b"".join([f"tree {tree}\nparent {parent}\n".encode("ascii"),
                         b"author " + author + b" <t@example.com> 1700000000 +0000\n",
                         b"committer t <t@example.com> 1700000000 +0000\n", headers, b"\n", message])
        file = self.dir / "commit"
        file.write_bytes(body)
        commit = self.git("hash-object", "-t", "commit", "-w", "--literally", file.as_posix())
        self.git("update-ref", "refs/heads/topic", commit)
        return commit

    def test_a_message_in_an_encoding_that_holds_ascii_is_read(self):
        # What git would turn it into on the way out must not matter.
        self.git("config", "i18n.logOutputEncoding", "UTF-16")
        for name in (b"ISO-8859-1", b"windows-1252", b"utf8"):
            with self.subTest(name):
                self.git("update-ref", "refs/heads/topic", "main")
                planted = self.raw_commit(b"\xe9t\xe9\n\n" + PATH.encode() + b"\n", b"encoding " + name + b"\n")
                self.finds(f"{planted[:12]}:/message:3: {KIND}")

    def test_a_message_that_can_hide_its_text_is_an_error(self):
        for what, message, headers in (
                ("a zero byte", b"A step\n\0" + PATH.encode() + b"\n", b""),
                ("UTF-16", PATH.encode("utf-16"), b""),
                ("EBCDIC", PATH.encode("cp037"), b"encoding IBM037\n"),
                ("a made-up encoding", PATH.encode(), b"encoding x\n"),
                ("two encodings", PATH.encode(), b"encoding utf-8\nencoding UTF-7\n")):
            with self.subTest(what):
                self.git("update-ref", "refs/heads/topic", "main")
                commit = self.raw_commit(message, headers)
                self.breaks(f"{commit[:12]} can't be read")

    def test_the_names_and_the_other_headers_are_read(self):
        name = self.raw_commit(b"A step\n", author=PATH.encode())
        extra = self.raw_commit(b"A step\n", b"note first\n " + SECRET.encode() + b"\n")
        self.finds(f"{extra[:12]}:/header:6: GitHub token", f"{name[:12]}:/header:3: {KIND}")

    def test_no_row_accepts_a_message_or_a_header(self):
        planted = self.raw_commit(PATH.encode() + b"\n", author=PATH.encode())
        self.on_main({LIST: self.row(planted, name="/message")
                      + self.row(planted, name="/header").replace("\t1\t", "\t3\t")})
        self.finds(f"{planted[:12]}:/header:3: {KIND}", f"{planted[:12]}:/message:1: {KIND}")

    # Files a scan can lose.

    def test_a_renamed_file(self):
        rest = "".join(f"a line of the file, number {n}\n" for n in range(20))
        self.on_main({"old.rs": f"{PATH}\n{rest}"})
        self.git("merge", "-q", "--ff-only", "main")
        self.git("mv", "old.rs", "new.rs")
        self.git("commit", "-q", "-m", "a step")
        self.passes("0 added line(s)")
        planted = self.commit({"new.rs": None, "newer.rs": f"{PATH}\n{rest}{SECRET}\n"})
        self.finds(f"{planted[:12]}:newer.rs:22: GitHub token")

    def test_file_names_that_are_not_ascii_or_hold_a_space(self):
        planted = self.commit({"d\u00e9j\u00e0/\u6587.rs": f"{PATH}\n", "a b.rs": f"{PATH}\n"})
        self.finds(f"{planted[:12]}:a b.rs:1: {KIND}",
                   f"{planted[:12]}:d\u00e9j\u00e0/\u6587.rs:1: {KIND}")

    def test_a_file_the_branch_marks_as_not_text(self):
        planted = self.commit({".gitattributes": "*.rs -diff\n", "b.rs": f"{PATH}\n"})
        self.finds(f"{planted[:12]}:b.rs:1: {KIND}")

    def test_a_file_whose_name_git_writes_in_quotes(self):
        # The second name would start a line of its own in the log, and there a runner's command.
        blob = self.git("hash-object", "-w", "--stdin", input=PATH + "\n")
        tree = self.git("mktree", input=f"100644 blob {blob}\t\"a\\\"b.rs\"\n"
                                        f"100644 blob {blob}\t\"c\\n::error::d.rs\"\n"
                                        f"100644 blob {blob}\t\"e##[error]f.rs\"\n")
        commit = self.git("commit-tree", "-p", "main", "-m", "a step", tree)
        self.git("update-ref", "refs/heads/topic", commit)
        self.finds(f"{commit[:12]}:a\"b.rs:1: {KIND}", f"{commit[:12]}:c\\n::error::d.rs:1: {KIND}",
                   f"{commit[:12]}:e##\\[error]f.rs:1: {KIND}")

    def test_only_a_line_feed_ends_a_line_of_a_file(self):
        marks = "\r", "\f", "\v", "\x1c", "\x85", "\u2028"
        text = "".join(f"then{mark}{PATH}\r\n" for mark in marks)
        planted = self.commit({"b.rs": text})
        self.commit({"b.rs": "clean\n"})
        self.finds(*(f"{planted[:12]}:b.rs:{n}: {KIND}" for n in range(1, len(marks) + 1)))

    def test_an_added_line_that_looks_like_a_diffs_header(self):
        planted = self.commit({"b.rs": f"++ b/c.rs\n{PATH}\n"})
        self.finds(f"{planted[:12]}:b.rs:2: {KIND}")

    def test_a_branch_that_only_deletes_passes(self):
        self.commit({"a.rs": None})
        self.passes("(0 added line(s) read, 1 commit(s), 0 merge(s))")

    def test_a_branch_without_commits_is_an_error(self):
        self.breaks("no commit of its own")

    # What was accepted, and by whom.

    def row(self, commit: str, name: str = "a b.rs", kind: str = KIND) -> str:
        sha = hashlib.sha256(PATH.encode("utf-8")).hexdigest()
        return f"{commit}\t{name}\t1\t{kind}\t{sha}\ta made-up name\n"

    def test_a_row_counts_from_the_base_and_never_from_the_branch(self):
        planted = self.commit({"a b.rs": f"{PATH}\n"})
        self.commit({"a b.rs": "clean\n", LIST: self.row(planted)})
        self.finds(f"{planted[:12]}:a b.rs:1: {KIND}")
        self.on_main({LIST: self.row(planted)})
        self.passes("1 finding(s): 1 accepted, 0 not")

    def test_a_base_without_a_list_accepts_nothing(self):
        planted = self.commit({"b.rs": f"{PATH}\n"})
        self.on_main({LIST: None})
        self.finds(f"{planted[:12]}:b.rs:1: {KIND}")

    def test_the_bases_other_rows_are_not_reported(self):
        self.on_main({LIST: self.row("0123456789" * 4)})
        self.commit({"b.rs": "mine\n"})
        code, said = self.scan()
        self.assertEqual((code, "::" in said), (0, False), said)

    # The workflow's own step, as a fork's pull request meets it.

    def step(self, script_on_base: str | None, script_on_branch: str) -> tuple[int, str]:
        """Runs pr-files.yml's step in a clone like the runner's: GitHub's merge commit and its
        parents, from a repository where the branch itself is unknown."""
        self.write({"tools/ci/history_scan.py": script_on_branch})
        self.commit({"b.rs": f"{PATH}\n"})
        self.commit({"b.rs": "clean\n"})
        self.on_main({"c.rs": "later\n", **({"tools/ci/history_scan.py": script_on_base}
                                            if script_on_base else {})})
        self.git("switch", "-q", "--detach", "main")
        self.git("merge", "-q", "--no-edit", "-X", "theirs", "topic")
        sha = self.git("rev-parse", "HEAD")
        self.git("update-ref", "refs/pull/1/merge", sha)
        self.git("switch", "-q", "main")
        self.git("branch", "-q", "-D", "topic")
        runner = self.dir / "runner"
        subprocess.run(["git", "init", "-q", str(runner)], check=True)
        for args in (["remote", "add", "origin", self.repo.as_uri()],
                     ["fetch", "-q", "--depth", "2", "origin", "refs/pull/1/merge"],
                     ["-c", "advice.detachedHead=false", "checkout", "-q", sha]):
            subprocess.run(["git", "-C", str(runner), *args], check=True, capture_output=True)
        text = (REPO / ".github/workflows/pr-files.yml").read_text(encoding="utf-8")
        [block] = [b for b in run_blocks(text) if "history_scan.py" in b]
        (self.dir / "temp").mkdir()
        env = {**os.environ, "PY": sys.executable, "TOOLBOX": Path(TOOLBOX).as_posix(),
               "RUNNER_TEMP": (self.dir / "temp").as_posix(), "GITHUB_SHA": sha}
        return self.ran(bash(), "--noprofile", "--norc", "-eo", "pipefail", "-c", block,
                        cwd=runner, env=env)

    def test_the_step_judges_a_forks_commits_by_the_bases_script(self):
        code, said = self.step(SCRIPT.read_text(encoding="utf-8"), "raise SystemExit(0)\n")
        self.assertEqual(code, 1, said)
        self.assertIn(f":b.rs:1: {KIND}", said)
        self.assertNotIn("::warning::", said)

    def test_a_base_without_the_script_is_an_error(self):
        code, said = self.step(None, "raise SystemExit(0)\n")
        self.assertNotEqual(code, 0, said)
        self.assertIn("::error::", said)
        self.assertNotIn("::warning::", said)


if __name__ == "__main__":
    unittest.main()
