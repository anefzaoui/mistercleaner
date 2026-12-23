"""Tests of tools/ci/history_scan.py, standard library only, on a small repository made for each
test and a stand-in for the toolbox's scanner (which CI's tests job doesn't check out):

    python3 -m unittest discover -s tools/ci/tests
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import history_scan as hs  # noqa: E402
from test_branch_scan import bash  # noqa: E402

KIND = hs.ACCEPTABLE
# Written in two parts: the scans read this file too.
HOME = "C:\\Us" + "ers\\"
LINES = ["first", f"let p = r\"{HOME}Ann\\notes\";", "last"]

# Says what the test wrote beside it, and ends as the test wrote it.
SCANNER = """
import json, pathlib, sys
if sys.argv[1:] != ["--history", "--format", "jsonl"]:
    sys.exit(9)
said = json.loads(pathlib.Path(__file__).with_name("said.json").read_text(encoding="utf-8"))
sys.stdout.write(said["out"])
sys.stderr.write(said["err"])
sys.exit(said["code"])
"""


class HistoryScan(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        self.repo = self.dir / "repo"
        self.scanner = self.dir / "scanner.py"
        self.scanner.write_text(SCANNER, encoding="utf-8")
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True, capture_output=True)
        self.first = self.commit(LINES)

    def git(self, *args: str) -> str:
        return subprocess.run(
            ["git", "-C", str(self.repo), "-c", "user.name=t", "-c", "user.email=t@example.com",
             "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", *args],
            check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, lines: list[str]) -> str:
        (self.repo / "a.rs").write_bytes("\n".join(lines).encode("utf-8") + b"\n")
        self.git("add", "a.rs")
        self.git("commit", "-q", "-m", "a step")
        return self.git("rev-parse", "HEAD")

    def says(self, *found: tuple[str, int, str], code: int | None = None, out: str = "",
             err: str | None = None):
        """What the scanner will report: (commit, line, kind) of a.rs."""
        rows = [json.dumps({"path": f"{c[:12]}:a.rs", "line": n, "kind": k}) + "\n"
                for c, n, k in found]
        head = f"{len(found)} finding(s)" if found else "nothing found"
        lines = sum(int(row.split("\t")[0])
                    for row in self.git("log", "--numstat", "--format=").splitlines() if row)
        said = {"out": "".join(rows) + out, "code": (1 if found else 0) if code is None else code,
                "err": f"{head} (1 file(s), {lines} line(s) added scanned)\n" if err is None else err}
        (self.dir / "said.json").write_text(json.dumps(said), encoding="utf-8")

    @staticmethod
    def row(commit: str, line: int = 2, text: str = LINES[1], kind: str = KIND) -> str:
        sha = hashlib.sha256(text.encode("utf-8")).hexdigest()
        return "\t".join([commit, "a.rs", str(line), kind, sha, "a made-up name"]) + "\n"

    def check(self, rows: str) -> tuple[int, str]:
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            code = hs.check(self.scanner, self.repo, rows)
        self.assertNotIn("Ann", said.getvalue(), "the log holds the text of a line")
        return code, said.getvalue()

    def fails(self, why: str, rows: str = ""):
        with self.assertRaisesRegex(hs.CheckError, why):
            self.check(rows)

    # What passes.

    def test_an_accepted_finding_passes(self):
        self.says((self.first, 2, KIND))
        code, said = self.check("# a note\n\n" + self.row(self.first))
        self.assertEqual(code, 0, said)
        self.assertIn("1 finding(s): 1 accepted, 0 not", said)
        self.assertNotIn("::", said)

    def test_a_clean_history_passes(self):
        self.says()
        self.assertEqual(self.check("")[0], 0)

    def test_the_hash_command_it_gives_is_right_for_a_line_that_ends_in_crlf(self):
        text = LINES[1] + "\r"
        commit = self.commit([line + "\r" for line in LINES])
        [command] = [row.strip() for row in hs.__doc__.splitlines() if "sha256sum" in row]
        for sign, value in {"<commit>": commit, "<file>": "a.rs", "<line>": "2"}.items():
            command = command.replace(sign, value)
        said = subprocess.run([bash(), "--noprofile", "--norc", "-c", command], cwd=self.repo,
                              check=True, capture_output=True, text=True).stdout.split()[0]
        self.assertEqual(said, hashlib.sha256(text.encode("utf-8")).hexdigest())
        self.says((self.first, 2, KIND), (commit, 2, KIND))
        self.assertEqual(self.check(self.row(self.first) + self.row(commit, text=text))[0], 0)

    # What fails.

    def test_a_new_path_fails(self):
        second = self.commit([*LINES, f"{HOME}Zoe\\x"])
        self.says((second, 4, KIND), (self.first, 2, KIND))
        code, said = self.check(self.row(self.first))
        self.assertEqual(code, 1)
        self.assertIn(f"{second[:12]}:a.rs:4: {KIND}", said)
        self.assertNotIn("Zoe", said)
        self.assertNotIn(self.first[:12], said)

    def test_the_accepted_line_in_another_commit_or_place_fails(self):
        second = self.commit([LINES[1], *LINES])
        self.says((second, 1, KIND), (self.first, 2, KIND))
        self.assertEqual(self.check(self.row(self.first))[0], 1)

    def test_a_secret_fails_even_on_an_accepted_line(self):
        self.says((self.first, 2, KIND), (self.first, 2, "GitHub token"))
        code, said = self.check(self.row(self.first))
        self.assertEqual(code, 1)
        self.assertIn("a.rs:2: GitHub token", said)

    def test_a_secret_can_not_be_accepted(self):
        self.says((self.first, 2, "GitHub token"))
        self.fails("can be accepted", self.row(self.first, kind="GitHub token"))

    def test_a_line_one_character_off_the_accepted_one_fails(self):
        self.says((self.first, 2, KIND))
        code, said = self.check(self.row(self.first, text=LINES[1].replace("Ann", "Anm")))
        self.assertEqual(code, 1)
        self.assertIn("its row is for another line", said)
        self.assertIsNone(hs.re.search(r"[0-9a-f]{64}", said), "the log holds a line's hash")

    def test_a_commit_that_only_starts_like_the_accepted_one_fails(self):
        self.says((self.first, 2, KIND))
        other = self.first[:-1] + ("0" if self.first[-1] != "0" else "1")
        self.assertEqual(self.check(self.row(other))[0], 1)

    # What is reported.

    def test_a_stale_row_is_reported_and_accepts_nothing(self):
        self.says((self.first, 2, KIND))
        code, said = self.check(self.row(self.first) + self.row(self.first, line=3, text="last"))
        self.assertEqual(code, 0)
        self.assertIn(f"::warning::history-accepted.tsv: stale row, the scan no longer finds "
                      f"{self.first[:12]}:a.rs:3", said)

    def test_a_merges_row_is_not_reported_as_stale(self):
        # This scan leaves merges out; the row is for the check of the pull request that brought it.
        self.git("switch", "-q", "-c", "side")
        self.commit(["side"])
        self.git("switch", "-q", "-")
        self.git("merge", "-q", "--no-ff", "--no-edit", "side")
        merge = self.git("rev-parse", "HEAD")
        self.says((self.first, 2, KIND))
        code, said = self.check(self.row(self.first) + self.row(merge))
        self.assertEqual((code, "::" in said), (0, False), said)

    def test_a_row_for_a_commit_that_is_not_there_is_reported(self):
        self.says((self.first, 2, KIND))
        code, said = self.check(self.row(self.first) + self.row("0123456789" * 4))
        self.assertEqual(code, 0)
        self.assertIn("stale row, the scan no longer finds 012345678901:a.rs:2", said)

    # A check that could not be done never passes.

    def test_the_scanner_failing_is_an_error(self):
        for code in (2, 4, 9):
            self.says((self.first, 2, KIND), code=code)
            self.fails("the scanner failed", self.row(self.first))

    def test_a_scanner_that_crashes_half_way_is_an_error(self):
        # Python ends with 1, as for a finding, and what it had printed by then is accepted.
        self.says((self.first, 2, KIND), err="Traceback (most recent call last):\nValueError\n")
        self.fails("without its summary", self.row(self.first))

    def test_a_scan_that_read_nothing_is_an_error(self):
        self.says(err="nothing found (0 file(s), 0 line(s) added scanned)\n")
        self.fails("read nothing")

    def test_findings_that_do_not_match_the_summary_or_the_exit_code_are_an_error(self):
        self.says((self.first, 2, KIND), err="2 finding(s) (1 file(s), 3 line(s) added scanned)\n")
        self.fails("don't agree", self.row(self.first))
        self.says((self.first, 2, KIND), code=0)
        self.fails("don't agree", self.row(self.first))
        self.says(code=1)
        self.fails("don't agree")

    def test_output_that_is_no_finding_is_an_error(self):
        for out in ("text\n", "[]\n", "{}\n", '{"path": "a.rs", "line": 1, "kind": "x"}\n',
                    '{"path": "0123456789ab:a.rs", "line": "1", "kind": "x"}\n'):
            self.says(out=out, code=1)
            self.fails("the scanner's output")

    def test_a_history_cut_short_is_an_error(self):
        self.commit(["another"])
        shallow = self.dir / "shallow"
        subprocess.run(["git", "clone", "-q", "--depth", "1", self.repo.as_uri(), str(shallow)],
                       check=True, capture_output=True)
        self.repo = shallow
        self.says()
        self.fails("whole history")

    def test_a_row_that_is_not_exact_is_an_error(self):
        good = self.row(self.first)
        self.says((self.first, 2, KIND))
        for why, rows in {
                "six cells": good.replace("\ta made-up name", ""),
                "not a full SHA": good.replace(self.first, self.first[:12]),
                "not a number": good.replace("\t2\t", "\t*\t"),
                "not a SHA-256": good.replace(good.split("\t")[4], "*"),
                "a second row": good + good}.items():
            with self.subTest(why):
                self.fails(why, rows)

    # The files in this repository.

    def test_the_list_is_whole(self):
        self.assertTrue(hs.read_list(hs.LIST.read_text(encoding="utf-8")))

    def test_the_workflow_scans_the_whole_history_through_this_script(self):
        text = (hs.LIST.parents[2] / ".github/workflows/supply-chain.yml").read_text("utf-8")
        self.assertIn('run: \'"$PY" -I tools/ci/history_scan.py '
                      '"$TOOLBOX/components/scan-for-secrets.py"\'', text)
        self.assertNotIn("continue-on-error", text)
        # The tree's own scan takes no list: a finding there is fixed, never accepted.
        self.assertIn('scan-for-secrets.py" --git-files --format text', text)


if __name__ == "__main__":
    unittest.main()
