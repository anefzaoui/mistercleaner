"""Tests of the CI workflow's own shell steps (.github/workflows/ci.yml and the planning action),
standard library only:

    python3 -m unittest discover -s tools/ci/tests
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import failure_issue  # noqa: E402

REPO = Path(__file__).resolve().parents[3]
CI_FILES = [".github/workflows/ci.yml", ".github/actions/affected/action.yml"]

# How a step finds Python. A name on the PATH may be the Microsoft Store's stand-in for Python on
# a self-hosted Windows runner, which runs nothing: each candidate is run, and none is a failure.
PROBE = "\n".join([
    "py=",
    "for c in python3 python; do",
    "  \"$c\" -I -c 'import sys; sys.exit(sys.version_info < (3, 11))' 2>/dev/null && py=$c && break",
    "done",
    "[ -n \"$py\" ] || { echo \"::error::No Python 3.11 or later on this runner (tried python3, "
    "python).\"; exit 1; }",
])


def run_blocks(text: str) -> list[str]:
    """The `run: |` blocks of a workflow or action file, each dedented."""
    lines = text.splitlines()
    out, i = [], 0
    while i < len(lines):
        m = re.match(r"^(\s*(?:- )?)run: \|\s*$", lines[i])
        i += 1
        if m is None:
            continue
        key = len(m.group(1))
        block = []
        while i < len(lines) and (not lines[i].strip()
                                  or len(lines[i]) - len(lines[i].lstrip()) > key):
            block.append(lines[i])
            i += 1
        out.append(textwrap.dedent("\n".join(block)).strip("\n"))
    return out


def ci_blocks() -> list[tuple[str, str]]:
    """(file, block) for every run block of the CI files."""
    return [(f, b) for f in CI_FILES
            for b in run_blocks((REPO / f).read_text(encoding="utf-8"))]


class RunBlocks(unittest.TestCase):
    def test_blocks_end_where_the_indent_does(self):
        text = ("steps:\n  - name: a\n    run: |\n      one\n\n      two\n  - run: |\n"
                "      three\n    shell: bash\n")
        self.assertEqual(run_blocks(text), ["one\n\ntwo", "three"])


class PythonSteps(unittest.TestCase):
    def test_no_step_finds_python_by_its_name_alone(self):
        for f, b in ci_blocks():
            self.assertNotRegex(b, r"command -v python|which python|type -P python", f)

    def test_every_step_that_runs_python_probes_for_it_first(self):
        users = 0
        for f, b in ci_blocks():
            if '"$py"' in b or re.search(r"(?m)^\s*python3?\s", b):
                users += 1
                self.assertIn(PROBE, b, f"{f}: a step runs Python without the probe:\n{b}")
                rest = b.split(PROBE, 1)[1]
                self.assertNotRegex(rest, r"(?m)^\s*python3?\s", f)
                self.assertNotIn('"$py"', b.split(PROBE, 1)[0], f)
        # The plan, the analyzer's tests and ci-ok at least: the test can't pass by finding none.
        self.assertGreaterEqual(users, 3)


class FailureIssueJob(unittest.TestCase):
    def job(self) -> str:
        text = (REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        m = re.search(r"(?ms)^  main-issue:\n(.*?)(?=^  \S|\Z)", text)
        self.assertIsNotNone(m, "ci.yml has no main-issue job")
        return m.group(1)

    def test_one_at_a_time_and_never_cancelled(self):
        # Two jobs at once could both find no issue and both open one.
        job = self.job()
        self.assertIn("group: ci-failure-issue", job)
        self.assertIn("cancel-in-progress: false", job)

    def test_the_job_names_the_script_reads(self):
        # failure_issue.replaced() tells a replaced job from a maintainer's cancel by these names.
        text = (REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        self.assertIn(f"    name: {failure_issue.ISSUE_JOB}\n", self.job())
        self.assertRegex(text, rf"(?m)^  ci-ok:\n    name: {failure_issue.CI_OK}$")

    def test_it_reports_every_failed_run_through_the_script(self):
        job = self.job()
        self.assertIn('"$py" -I tools/ci/failure_issue.py', job)
        self.assertIn("actions: read", job)  # to list the workflow's failed runs
        self.assertIn("issues: write", job)


class WindowsSevenJob(unittest.TestCase):
    def job(self, name: str) -> str:
        text = (REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        m = re.search(rf"(?ms)^  {name}:\n(.*?)(?=^  \S|\Z)", text)
        self.assertIsNotNone(m, f"ci.yml has no {name} job")
        return m.group(1)

    def test_both_processors_whenever_rust_builds(self):
        job = self.job("windows-7")
        self.assertIn("arch: [x64, x86]", job)
        self.assertIn("if: needs.plan.outputs.rust != 'false'", job)

    def test_32_bit_compiles_tests_too(self):
        # A reference into a packed struct (only 32-bit Windows packs some) is an error there.
        self.assertIn("check --locked --workspace --all-targets", self.job("windows-7"))

    def test_the_import_check_reads_the_whole_output_folder(self):
        self.assertIn("\"$py\" -I tools/ci/win7_imports.py check \"target/$TARGET/release\"",
                      self.job("windows-7"))

    def test_the_import_check_reads_the_debug_and_test_programs_too(self):
        # A release build drops what only debug builds call: SetupAPI imports that only the
        # --dump-icons switch uses went unseen (#107). After the steps that make the programs.
        job = self.job("windows-7")
        check = ('"$py" -I tools/ci/win7_imports.py check "target/$TARGET/debug" '
                 '"target/$TARGET/debug/deps" "target/$TARGET/debug/examples"')
        self.assertIn(check, job)
        for made in ("test --locked --workspace\n", "build --locked --workspace --bins\n"):
            self.assertIn(made, job[:job.index(check)])

    def test_tests_run_from_bash_as_the_rust_jobs(self):
        # Who owns what the tests make follows the shell (#104): the same one as the rust job's.
        job = self.job("windows-7")
        step = job[job.index("- name: Tests"):]
        self.assertIn("shell: bash", step[:step.index("run:")])
        self.assertIn("run: pwsh -NoProfile -File tools/win7/cargo.ps1", step)

    def test_ci_ok_needs_both_windows_7_jobs(self):
        self.assertRegex(self.job("ci-ok"), r"needs: \[[^\]]*\bwindows-7\b[^\]]*\bwindows-link\b")


POWERSHELL = shutil.which("pwsh") or shutil.which("powershell")


@unittest.skipIf(POWERSHELL is None, "no PowerShell here (GitHub's runners have it)")
class Nasm(unittest.TestCase):
    """The NASM action's step, run with a stand-in for the download (and for Chocolatey, which it
    must not ask): only the pinned file is ever used."""

    def step(self, download: str) -> tuple[subprocess.CompletedProcess, str]:
        """The step's result, and what it put on the later steps' PATH."""
        action = (REPO / ".github/actions/nasm/action.yml").read_text(encoding="utf-8")
        block, = run_blocks(action)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "path.txt")
            Path(tmp, "step.ps1").write_text(block, encoding="utf-8")
            script = Path(tmp, "run.ps1")
            # The error's own text on the output: PowerShell wraps the one it prints itself.
            script.write_text("function Invoke-WebRequest { param($Uri, $OutFile, $MaximumRetryCount, "
                              "$RetryIntervalSec, $TimeoutSec) " + download + " }\n"
                              "function choco { $global:LASTEXITCODE = 0 }\n"
                              "try { . (Join-Path $PSScriptRoot 'step.ps1') }\n"
                              "catch { [Console]::Out.WriteLine($_.Exception.Message); exit 1 }\n",
                              encoding="utf-8")
            done = subprocess.run(
                [POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                 "-File", str(script)],
                env=dict(os.environ, RUNNER_TEMP=tmp, GITHUB_PATH=str(path)),
                capture_output=True, text=True, timeout=120,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            return done, path.read_text(encoding="utf-8", errors="replace") if path.exists() else ""

    def test_a_failed_download_fails_the_step_and_says_so(self):
        done, path = self.step("throw 'nasm.us is down'")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("couldn't be downloaded", done.stdout)
        self.assertEqual(path, "")

    def test_another_file_fails_the_step(self):
        done, path = self.step("Set-Content -Path $OutFile -Value 'not NASM'")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("expected 3ee4782247bcb874", done.stdout)
        self.assertEqual(path, "")


def git_bash() -> str | None:
    """bash as `shell: bash` runs it: on Windows Git for Windows' own, never the launcher of the
    Windows Subsystem for Linux in the Windows folder."""
    if os.name != "nt":
        return shutil.which("bash")
    git = shutil.which("git")
    for up in Path(git).resolve().parents[:3] if git else []:
        for cand in (up / "bin" / "bash.exe", up / "usr" / "bin" / "bash.exe"):
            if cand.is_file():
                return str(cand)
    return None


@unittest.skipIf(git_bash() is None, "no bash here (CI's runners have it)")
class Probe(unittest.TestCase):
    """The probe run in bash, with stand-ins for python3 and python on an otherwise empty PATH."""

    STAND_IN = ("#!/bin/sh\n"
                "echo 'Python was not found; run without arguments to install it' >&2\n"
                "exit 9009\n")
    REAL = f'#!/bin/sh\nexec "{Path(sys.executable).as_posix()}" "$@"\n'

    def probe(self, **programs: str) -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory() as tmp:
            for name, text in programs.items():
                p = Path(tmp) / name
                p.write_bytes(text.encode("utf-8"))
                p.chmod(0o755)
            env = dict(os.environ, PATH=tmp)
            return subprocess.run(
                [git_bash(), "--noprofile", "--norc", "-c", PROBE + '\necho "found=$py"'],
                env=env, capture_output=True, text=True, timeout=60,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))

    def test_a_stand_in_python3_is_passed_over(self):
        r = self.probe(python3=self.STAND_IN, python=self.REAL)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "found=python"), r.stderr)

    def test_python3_first_when_it_runs(self):
        r = self.probe(python3=self.REAL, python=self.REAL)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "found=python3"), r.stderr)

    def test_only_python(self):
        r = self.probe(python=self.REAL)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "found=python"), r.stderr)

    def test_none_that_runs_fails_the_step(self):
        r = self.probe(python3=self.STAND_IN)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("::error::No Python 3.11 or later", r.stdout)
        self.assertNotIn("found=", r.stdout)


if __name__ == "__main__":
    unittest.main()
