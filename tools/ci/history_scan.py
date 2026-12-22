#!/usr/bin/env python3
"""The secret scan of the whole history, with the findings a person checked and accepted.

    python3 -I tools/ci/history_scan.py <toolbox>/components/scan-for-secrets.py

Run by supply-chain.yml, weekly and by hand. A line in the history can't be edited, so a made-up
path in an old test would fail the scan for ever. This runs AI Rulebook's scan-for-secrets over
every commit and compares what it finds with `history-accepted.tsv`, beside this file. A finding
passes only if a row there names its commit, file, line and kind, and the SHA-256 of the line as
the commit holds it. Everything else fails, a made-up name used in a new place too.

Only a path into a user folder can be accepted. A secret in the history has to be revoked: no row
makes it pass. A row the scan no longer finds is reported (a warning; it accepts nothing).

To accept a finding: read the line (`git show <commit>:<file>`), make sure the path names nobody
and no real machine, and add a row with the reason. The hash is that of the line's bytes without
its line feed:

    git cat-file blob <commit>:<file> | sed -n '<line>p' | tr -d '\\n' | sha256sum

The output never holds the text of a line, nor the hash of one that isn't accepted.

Exit codes: 0 nothing but accepted findings, 1 a finding that isn't accepted, 2 the check itself
failed (the scanner, the list, git, a history that isn't whole): nothing is known then.
Standard library only.
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import NamedTuple

LIST = Path(__file__).resolve().with_name("history-accepted.tsv")
ACCEPTABLE = "path into a user folder"
# The scanner's last line on standard error, for a scan that read something.
SUMMARY = re.compile(r"(nothing found|(\d+) finding\(s\)) \(\d+ file\(s\), [1-9]\d* line\(s\) ")


class CheckError(Exception):
    """The check could not be done; its message holds no text from the history."""


class Finding(NamedTuple):
    commit: str  # as the scanner shortens it: 12 digits
    path: str
    line: int
    kind: str

    def __str__(self) -> str:
        return f"{self.commit}:{self.path}:{self.line}: {self.kind}"


class Accepted(NamedTuple):
    commit: str  # in full
    sha256: str


def read_list(text: str) -> dict[Finding, Accepted]:
    """The accepted findings. A row that isn't whole and exact is an error, never skipped."""
    out: dict[Finding, Accepted] = {}
    for number, row in enumerate(text.splitlines(), start=1):
        if not row.strip() or row.startswith("#"):
            continue
        cells = row.split("\t")
        if len(cells) != 6 or not all(c and c == c.strip() for c in cells):
            raise CheckError(f"{LIST.name}:{number}: a row has six cells: commit, file, line, "
                             "kind, SHA-256 of the line, reason")
        commit, path, line, kind, sha256, _reason = cells
        if not re.fullmatch(r"[0-9a-f]{40}", commit):
            raise CheckError(f"{LIST.name}:{number}: the commit is not a full SHA")
        if not re.fullmatch(r"[1-9][0-9]*", line):
            raise CheckError(f"{LIST.name}:{number}: the line is not a number")
        if not re.fullmatch(r"[0-9a-f]{64}", sha256):
            raise CheckError(f"{LIST.name}:{number}: the hash is not a SHA-256")
        if kind != ACCEPTABLE:
            raise CheckError(f"{LIST.name}:{number}: only \"{ACCEPTABLE}\" can be accepted")
        finding = Finding(commit[:12], path, int(line), kind)
        if finding in out:
            raise CheckError(f"{LIST.name}:{number}: a second row for the same finding")
        out[finding] = Accepted(commit, sha256)
    return out


def git(repo: Path, *args: str) -> bytes:
    done = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, check=False)
    if done.returncode != 0:
        raise CheckError(f"git {args[0]} failed (exit code {done.returncode})")
    return done.stdout


def scan(scanner: Path, repo: Path) -> list[Finding]:
    """What the scanner finds in the whole history. Python ends with 1 on a crash as the scanner
    does on a finding, so the exit code, the findings and the summary's count must all agree."""
    done = subprocess.run([sys.executable, "-I", str(scanner), "--history", "--format", "jsonl"],
                          cwd=repo, capture_output=True, encoding="utf-8", errors="replace",
                          check=False)
    if done.returncode not in (0, 1):
        raise CheckError(f"the scanner failed (exit code {done.returncode})")
    findings = []
    for row in done.stdout.splitlines():
        try:
            record = json.loads(row)
            commit, path = record["path"].split(":", 1)
            finding = Finding(commit, path, record["line"], record["kind"])
        except (ValueError, KeyError, TypeError, AttributeError):
            raise CheckError("the scanner's output has a line that is no finding") from None
        if not re.fullmatch(r"[0-9a-f]{12}", commit) or type(finding.line) is not int:
            raise CheckError("the scanner's output has a finding without its place")
        findings.append(finding)
    summary = SUMMARY.match((done.stderr.splitlines() or [""])[-1])
    if summary is None:
        raise CheckError("the scanner ended without its summary, or read nothing")
    if int(summary[2] or 0) != len(findings) or done.returncode != (1 if findings else 0):
        raise CheckError("the scanner's exit code, findings and summary don't agree")
    return findings


def is_accepted(repo: Path, finding: Finding, accepted: Accepted) -> bool:
    """Whether the history still holds, at the finding's place, the very line that was accepted."""
    # The short commit resolves to the row's own: a look-alike with the same 12 digits doesn't.
    full = git(repo, "rev-parse", "--verify", "--quiet", f"{finding.commit}^{{commit}}")
    if full.decode("ascii").strip() != accepted.commit:
        return False
    lines = git(repo, "cat-file", "blob", f"{accepted.commit}:{finding.path}").split(b"\n")
    return (finding.line <= len(lines)
            and hashlib.sha256(lines[finding.line - 1]).hexdigest() == accepted.sha256)


def check(scanner: Path, repo: Path, list_text: str) -> int:
    accepted = read_list(list_text)
    if git(repo, "rev-parse", "--is-shallow-repository").strip() != b"false":
        raise CheckError("this clone doesn't hold the whole history (fetch-depth: 0)")
    findings = scan(scanner, repo)
    refused = 0
    for finding in findings:
        row = accepted.get(finding)
        if row and is_accepted(repo, finding, row):
            continue
        refused += 1
        print(f"{finding}{' (its row is for another line)' if row else ''}")
    for finding in sorted(accepted.keys() - set(findings)):
        print(f"::warning::{LIST.name}: stale row, the scan no longer finds {finding}")
    print(f"{len(findings)} finding(s): {len(findings) - refused} accepted, {refused} not")
    if refused:
        print("::error::The history holds findings nobody accepted. A secret: revoke it now. A "
              "path that names nobody: tools/ci/history_scan.py says how to accept it.")
    return 1 if refused else 0


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: history_scan.py <path of scan-for-secrets.py>", file=sys.stderr)
        return 2
    try:
        return check(Path(sys.argv[1]).resolve(), Path.cwd(), LIST.read_text(encoding="utf-8"))
    except (CheckError, OSError, UnicodeError) as error:
        what = error if isinstance(error, CheckError) else type(error).__name__
        print(f"::error::The history was not checked: {what}")
        return 2


if __name__ == "__main__":
    sys.exit(main())
