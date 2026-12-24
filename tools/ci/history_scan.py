#!/usr/bin/env python3
"""The secret scan of the history, with the findings a person checked and accepted.

    python3 -I tools/ci/history_scan.py <toolbox>/components/scan-for-secrets.py
    python3 -I tools/ci/history_scan.py <toolbox>/components/scan-for-secrets.py --branch BASE HEAD

The first reads the whole history (supply-chain.yml, weekly and by hand). The second reads each
commit HEAD would bring to BASE (pr-files.yml, on every pull request; `--branch origin/main HEAD`
before a push), and what each commit says: its message, as `<commit>:/message:<line>`, and the lines
git keeps above it (the author's name, a signature), as `<commit>:/header:<line>`. A merge keeps every
commit, so a line that a later commit takes out still lands.

A line in the history can't be edited, so a made-up path in an old test would fail the scan for
ever. This runs AI Rulebook's scan-for-secrets and compares what it finds with
`history-accepted.tsv`, beside this file. A finding passes only if a row there names its commit,
file, line and kind, and the SHA-256 of the line as the commit holds it. Everything else fails, a
made-up name used in a new place too.

Only a path into a user folder can be accepted. A secret in the history has to be revoked: no row
makes it pass. A row the scan no longer finds is reported (a warning; it accepts nothing).

To accept a finding: read the line (`git show <commit>:<file>`), make sure the path names nobody
and no real machine, and add a row with the reason. The hash is that of the line's bytes without
its line feed:

    git cat-file blob <commit>:<file> | tail -n +<line> | head -n 1 | tr -d '\\n' | sha256sum

(Not `sed -n`: Git Bash's drops the carriage return of a line that ends in CRLF, and the hash is
then another one.)

With --branch the list is BASE's: a pull request can't accept its own finding. Its author rewrites
the branch without the line. Where that can't be done, a maintainer adds the row, with the branch's
commit, in a pull request of its own; once it is on main, a new run of the first one passes (a push,
or closing and reopening it: "Re-run" keeps the old base). Rewriting the branch voids the row. No row
accepts a message or a header: the commit is made again.

A merge commit is read with --branch only: what it holds beyond what git's own merge of its parents
gives, so the lines a person wrote while resolving a conflict. (The whole history's scan leaves
merges out, so it doesn't report a merge's row as one it no longer finds; it leaves messages and headers
out too.) The attributes of the repository are not used, as they could hide a file from the scan. A
binary file is not read, as in the toolbox's other scans. That includes text in UTF-16, which git
takes for binary: Windows often writes .reg, .inf and .ps1 files so. Look at such a file yourself.

The output never holds the text of a line, nor the hash of one that isn't accepted.

Exit codes: 0 nothing but accepted findings, 1 a finding that isn't accepted, 2 the check itself
failed (the scanner, the list, git, a history that isn't whole, a line the scanner didn't read):
nothing is known then.
Standard library only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import NamedTuple

LIST = Path(__file__).resolve().with_name("history-accepted.tsv")
LIST_PATH = "tools/ci/history-accepted.tsv"  # the same, in a commit
ACCEPTABLE = "path into a user folder"
# The scanner's last line on standard error.
SUMMARY = re.compile(r"(?:nothing found|(\d+) finding\(s\)) \(\d+ file\(s\), (\d+) line\(s\) ")
# A hunk's header in a patch without context; a line of the files never starts with "@".
HUNK = re.compile(rb"^@@ -\S+ \+\d+(?:,(\d+))? @@", re.MULTILINE)


# Where a commit's own text is, in a finding: no file's path in git starts with "/".
MESSAGE, HEADER = "/message", "/header"
# The encoding a commit says its message is in, and those whose ASCII is plain ASCII: the scanner
# looks for nothing else, so it can read them as they are.
ENCODING = re.compile(rb"^encoding ?(.*)$", re.MULTILINE)
PLAIN = re.compile(rb"utf-?8|us-ascii|iso-?8859-\d+|latin-?\d+|windows-125\d|cp125\d", re.IGNORECASE)
# Git knows the tree without files by this name in every repository.
EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"


class CheckError(Exception):
    """The check could not be done; its message holds no text from the history."""


class Finding(NamedTuple):
    commit: str  # as the scanner shortens it: 12 digits
    path: str
    line: int
    kind: str

    def __str__(self) -> str:
        # A name may hold a line feed: in a runner's log, what follows could be a command.
        path = "".join(c if c.isprintable() else ascii(c)[1:-1] for c in self.path).replace("##[", "##\\[")
        return f"{self.commit}:{path}:{self.line}: {self.kind}"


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


def settings() -> dict[str, str]:
    """The environment git runs in, for this script and the scanner alike: no .gitattributes, by
    which a branch could mark its files as not text."""
    return {**os.environ, "GIT_ATTR_SOURCE": EMPTY_TREE}


def git(repo: Path, *args: str, ok: tuple[int, ...] = (0,), stdin: str = "") -> bytes:
    done = subprocess.run(["git", "-C", str(repo), *args], input=stdin.encode("ascii"),
                          capture_output=True, check=False, env=settings())
    if done.returncode not in ok:
        raise CheckError(f"git {args[0]} failed (exit code {done.returncode})")
    return done.stdout


def run_scanner(scanner: Path, folder: Path, source: list[str],
                place: Callable[[str], tuple[str, str]]) -> tuple[list[Finding], int]:
    """The scanner's findings and how many lines it read; `place` tells the commit and the file from
    the path the scanner gives. Python ends with 1 on a crash as the scanner does on a finding, so
    the exit code, the findings and the summary's count must agree."""
    done = subprocess.run([sys.executable, "-I", str(scanner), *source, "--format", "jsonl"],
                          cwd=folder, capture_output=True, encoding="utf-8", errors="replace",
                          check=False, env=settings())
    if done.returncode not in (0, 1):
        raise CheckError(f"the scanner failed (exit code {done.returncode})")
    findings = []
    for row in done.stdout.splitlines():
        try:
            record = json.loads(row)
            finding = Finding(*place(record["path"]), record["line"], record["kind"])
        except (ValueError, KeyError, TypeError, AttributeError):
            raise CheckError("the scanner's output has a line that is no finding") from None
        if not re.fullmatch(r"[0-9a-f]{12}", finding.commit) or type(finding.line) is not int:
            raise CheckError("the scanner's output has a finding without its place")
        findings.append(finding)
    summary = SUMMARY.match((done.stderr.splitlines() or [""])[-1])
    if summary is None:
        raise CheckError("the scanner ended without its summary")
    if int(summary[1] or 0) != len(findings) or done.returncode != (1 if findings else 0):
        raise CheckError("the scanner's exit code, findings and summary don't agree")
    return findings, int(summary[2])


def scan(scanner: Path, repo: Path, revs: tuple[str, ...] = (),
         merge: tuple[str, str] | None = None) -> tuple[list[Finding], int]:
    """What the scanner finds, and how many added lines it read: in the commits `revs` name (all
    without any), or in what a merge commit adds to a tree, `merge` being (tree, commit). The lines
    read must be all that git says were added."""
    if merge:
        source, patch = ["--diff", "..".join(merge)], ["diff", "..".join(merge)]
    else:
        source, patch = ["--history", *revs], ["log", "-p", "--no-merges", "--format=",
                                               *(revs or ["--all"])]

    def place(path: str) -> tuple[str, str]:
        return (merge[1][:12], path) if merge else tuple(path.split(":", 1))

    findings, read = run_scanner(scanner, repo, source, place)
    name = f" of {merge[1][:12]}" if merge else ""
    added = sum(int(count or 1) for count in HUNK.findall(
        git(repo, *patch[:1], "--no-color", "--no-ext-diff", "-U0", *patch[1:])))
    if read != added:
        raise CheckError(f"the scanner read {read or 'nothing'} of {added} added line(s){name}")
    return findings, read


def raw_commits(repo: Path, commits: list[str]) -> Iterator[tuple[str, bytes]]:
    """Each commit as git stores it. `git log` ends a message at a zero byte, and turns it from the
    encoding its header names into another one."""
    data, at = git(repo, "cat-file", "--batch", stdin="".join(f"{c}\n" for c in commits)), 0
    for commit in commits:
        head, _, _ = data[at:at + 200].partition(b"\n")
        size = re.fullmatch(commit.encode("ascii") + rb" commit (\d+)", head)
        if not size:
            raise CheckError(f"git didn't give the commit {commit[:12]}")
        start = at + len(head) + 1
        at = start + int(size[1]) + 1
        yield commit, data[start:at - 1]


def scan_messages(scanner: Path, repo: Path, commits: list[str]) -> list[Finding]:
    """What the commits' messages and headers hold, merges included: the scanner reads them as
    files, two a commit."""
    places, lines = {}, 0
    with tempfile.TemporaryDirectory(prefix="messages-") as folder:
        for number, (commit, raw) in enumerate(raw_commits(repo, commits)):
            header, _, message = raw.partition(b"\n\n")
            if b"\0" in raw or not all(PLAIN.fullmatch(name) for name in ENCODING.findall(header)):
                raise CheckError(f"the message of {commit[:12]} can't be read: it holds a zero byte, "
                                 "or its encoding isn't one this check knows. Write it again in UTF-8")
            for place, text in ((HEADER, header), (MESSAGE, message)):
                name = f"{number:08}{place.replace('/', '-')}"
                places[name] = commit[:12], place
                text = text.rstrip(b"\n") + b"\n"
                Path(folder, name).write_bytes(text)
                lines += text.count(b"\n")
        # The files' names keep the commits' order, and the scanner reads them in the names' order.
        findings, read = run_scanner(scanner, Path(folder), ["."],
                                     lambda path: places[path.rsplit("/", 1)[-1]])
    if read != lines:
        raise CheckError(f"the scanner read {read} of {lines} line(s) of the messages")
    return findings


def scan_branch(scanner: Path, repo: Path, base: str, head: str) -> tuple[list[Finding], str]:
    """What the commits add that `head` has and `base` lacks, and what was read, in words."""
    own = f"{base}..{head}"
    commits = git(repo, "rev-list", own).decode("ascii").split()
    if not commits:
        raise CheckError("the branch has no commit of its own, so nothing was read")
    findings, lines = scan(scanner, repo, (own,))
    merges = git(repo, "rev-list", "--merges", "--parents", own).decode("ascii").splitlines()
    for merge, *parents in map(str.split, merges):
        # Git's own merge of the two, conflict marks and both sides included: what the commit adds
        # to it, a person wrote. Git merges only two so; a merge of more is read against the first.
        before = parents[0]
        if len(parents) == 2:
            tree = git(repo, "merge-tree", "--write-tree", "--allow-unrelated-histories", *parents,
                       ok=(0, 1))
            before = tree.decode("utf-8", "replace").split("\n", 1)[0]
        found, more = scan(scanner, repo, merge=(before, merge))
        findings, lines = findings + found, lines + more
    findings += scan_messages(scanner, repo, commits)
    return findings, f"{lines} added line(s) read, {len(commits)} commit(s), {len(merges)} merge(s)"


def is_merge(repo: Path, commit: str) -> bool:
    """Whether the history holds this commit and it is a merge."""
    return bool(git(repo, "rev-list", "--no-walk", "--merges", commit, "--", ok=(0, 128)))


def is_accepted(repo: Path, finding: Finding, accepted: Accepted) -> bool:
    """Whether the history still holds, at the finding's place, the very line that was accepted."""
    # The short commit resolves to the row's own: a look-alike with the same 12 digits doesn't.
    full = git(repo, "rev-parse", "--verify", "--quiet", f"{finding.commit}^{{commit}}")
    if full.decode("ascii").strip() != accepted.commit:
        return False
    lines = git(repo, "cat-file", "blob", f"{accepted.commit}:{finding.path}").split(b"\n")
    return (finding.line <= len(lines)
            and hashlib.sha256(lines[finding.line - 1]).hexdigest() == accepted.sha256)


def check(scanner: Path, repo: Path, list_text: str | None = None,
          branch: tuple[str, str] | None = None) -> int:
    """The whole history against `list_text`, or a `branch` (base, head) against its base's list."""
    if git(repo, "rev-parse", "--is-shallow-repository").strip() != b"false":
        raise CheckError("this clone doesn't hold the whole history (fetch-depth: 0)")
    if branch:
        base, head = (git(repo, "rev-parse", "--verify", "--end-of-options", f"{rev}^{{commit}}")
                      .decode("ascii").strip() for rev in branch)
        # A base from before the list accepts nothing.
        listed = git(repo, "ls-tree", "--name-only", "--full-tree", base, "--", LIST_PATH)
        accepted = read_list(git(repo, "cat-file", "blob", f"{base}:{LIST_PATH}").decode("utf-8")
                             if listed else "")
        findings, read = scan_branch(scanner, repo, base, head)
    else:
        accepted = read_list(list_text or "")
        findings, lines = scan(scanner, repo)
        read = f"{lines} added line(s) read"
    refused = 0
    for finding in findings:
        row = accepted.get(finding) if finding.path not in (MESSAGE, HEADER) else None
        if row and is_accepted(repo, finding, row):
            continue
        refused += 1
        print(f"{finding}{' (its row is for another line)' if row else ''}")
    if not branch:
        for finding in sorted(accepted.keys() - set(findings)):
            if is_merge(repo, accepted[finding].commit):
                continue  # this scan leaves merges out
            print(f"::warning::{LIST.name}: stale row, the scan no longer finds {finding}")
    print(f"{len(findings)} finding(s): {len(findings) - refused} accepted, {refused} not ({read})")
    if refused and branch:
        print("::error::A commit of this branch adds a secret or a path into a user folder. A later "
              "commit that takes it out doesn't help: the merge keeps every commit. A secret: "
              "revoke it now. Then rewrite the branch without the line (\"/message\" is the "
              "commit's own message, \"/header\" its author and the like) and push it again. If it "
              "can't be rewritten: tools/ci/history_scan.py says what a maintainer does.")
    elif refused:
        print("::error::The history holds findings nobody accepted. A secret: revoke it now. A "
              "path that names nobody: tools/ci/history_scan.py says how to accept it.")
    return 1 if refused else 0


def main() -> int:
    parser = argparse.ArgumentParser(description="The secret scan of the history.")
    parser.add_argument("scanner", type=Path, help="the toolbox's scan-for-secrets.py")
    parser.add_argument("--branch", nargs=2, metavar=("BASE", "HEAD"),
                        help="only the commits HEAD would bring to BASE, against BASE's list")
    args = parser.parse_args()
    # A file's name may hold any character, whatever this system's own encoding.
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    try:
        text = None if args.branch else LIST.read_text(encoding="utf-8")
        return check(args.scanner.resolve(), Path.cwd(), text, args.branch)
    except (CheckError, OSError, UnicodeError) as error:
        what = error if isinstance(error, CheckError) else type(error).__name__
        print(f"::error::The history was not checked: {what}")
        return 2


if __name__ == "__main__":
    sys.exit(main())
