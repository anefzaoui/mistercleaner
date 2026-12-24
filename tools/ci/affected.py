#!/usr/bin/env python3
"""Which CI jobs a change needs: the crates it affects, and whether anything has to build.

    python3 tools/ci/affected.py --base <sha> [--head HEAD] [--event pull_request]
                                 [--files-from FILE] [--repo DIR]
                                 [--github-output] [--summary]

Ported from Mister Download Manager's tools/ci/affected.py and cut to what Mister Cleaner has: one
system (Windows) and Rust crates only. Like Chromium's `gn analyze`, the changed files are mapped
to the crates that own them or read them, then to every crate that depends on those (the
workspace's manifests, dev-dependencies included). A member patched in for an outside crate
([patch.*] or [replace] in the root manifest, [patch.*] or `paths` in .cargo/config.toml) may be
built through any outside crate, so it reaches every member.
Anything it can't decide runs everything. A full run is chosen for every event but a pull request
(main's pushes, the nightly, manual runs), for a root file (Cargo.lock, the toolchain, the CI
workflow, this analyzer), for a file no rule knows, and for any error (a missing base, git failing,
a manifest it can't read, a bug here). It never exits non-zero: a failure is a full run, said so.
Standard library only, as it runs before anything is installed: the manifests are read with tomllib
(Python 3.11 and later), not with cargo, so the planning job needs no Rust toolchain. Its tests are
in tools/ci/tests.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Events that always run everything: only a pull request is scoped.
SCOPED_EVENTS = {"pull_request"}

# A change here runs everything: the whole build's inputs, the CI workflow, or this analyzer.
ROOT_FULL = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/**",
    ".gitattributes",
    ".github/workflows/ci.yml",
    ".github/actions/affected/**",
    ".github/actions/nasm/**",
    "tools/ci/**",
    # Windows 7's build: its pinned nightly and the cargo that uses it (CI's windows-7 job).
    "tools/win7/**",
    "deny.toml",
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
]

# Inputs outside a crate's own folder, and the crates that read them. Every rule that matches a
# file applies (a crate's own files get their crate as well). `crates` are package names. A new
# file a crate reads from outside its folder (include_str!, include_bytes!, a build script, a
# test reading a file, a file it may write first, a manifest's `[lib] path` or `build` and the
# modules that file declares) must be matched here: tools/ci/tests checks every such read.
@dataclass(frozen=True)
class Rule:
    pattern: str
    crates: tuple[str, ...] = ()
    why: str = ""
    unless: tuple[str, ...] = ()  # paths this rule leaves to the others


# None today: every file a crate reads lies inside its own folder.
RULES: list[Rule] = []

# Read by nothing CI builds or tests here. The other workflows check their own files when they
# run (the docs' spelling and links, the pull request's description and files, CodeQL).
INERT = [
    "**/*.md",
    "docs/**",
    "changes/**",
    "notes/**",
    "art/**",
    "LICENSE*",
    # Claude Code's own files: the verify skill, its settings and the guard (.claude/hooks), whose
    # tests run in CI's analyzer job on every run, whatever the plan says.
    ".claude/**",
    # Rules files AI coding assistants read (.github/rulebook/ai_rules.py writes them).
    ".aider.conf.yml",
    ".augment-guidelines",
    ".clinerules",
    ".cursorrules",
    ".windsurfrules",
    ".rules",
    ".amazonq/**",
    ".continue/**",
    ".cursor/**",
    ".grok/**",
    ".junie/**",
    ".kiro/**",
    ".openhands/**",
    ".roo/**",
    ".trae/**",
    ".windsurf/**",
    ".github/ISSUE_TEMPLATE/**",
    ".github/CODEOWNERS",
    ".github/dependabot.yml",
    ".github/pr-description.json",
    ".github/codeql/**",
    ".github/rulebook/**",
    ".github/actions/rulebook-toolbox/**",
    # Every other workflow: each runs and checks itself (ci.yml is a root file, matched first).
    ".github/workflows/*.yml",
    ".gitignore",
    ".typos.toml",
    ".lychee.toml",
    # Tools run by hand: the screenshots and pixel comparisons, the logo and the program icon
    # (whose output lies inside crates/app, which is what builds).
    "tools/dev/**",
    # Run by hand to put a release together; no crate reads them. Their own tests run in the
    # analyzer job on every run.
    "tools/release/**",
    # Run by hand to make the installer, likewise.
    "tools/installer/**",
    "tools/art/**",
    "tools/icon/**",
]

CRATE_NAME = re.compile(r"^[A-Za-z0-9_-]+$")

# Mister Cleaner runs on Windows only: every run builds there.
LEGS = [{"os": "windows-latest"}]


def glob_re(pattern: str) -> re.Pattern[str]:
    """A path glob: `**/` any folders (or none), `**` anything, `*` and `?` within one name."""
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out += r"(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            out += r".*"
            i += 2
        elif pattern[i] == "*":
            out += r"[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += r"[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(out + r"\Z")


_GLOBS: dict[str, re.Pattern[str]] = {}


def matches(path: str, pattern: str) -> bool:
    if pattern not in _GLOBS:
        _GLOBS[pattern] = glob_re(pattern)
    return bool(_GLOBS[pattern].match(path))


# ---- the crate graph -------------------------------------------------------------------------


@dataclass
class Graph:
    dirs: dict[str, str]  # crate folder (relative, "crates/app") -> package name
    deps: dict[str, set[str]]  # package -> workspace packages it depends on (any kind)
    # Members swapped in for an outside crate ([patch.*] or [replace], in the root manifest or the
    # workspace's .cargo/config.toml). Any crate may build with one through an outside crate (the
    # app uses eframe, which uses a patched winit), which the members' manifests don't show: a
    # change to one reaches every member.
    patched: set[str] = field(default_factory=set)

    def owner(self, path: str) -> str | None:
        best = None
        for d, name in self.dirs.items():
            if (path == d or path.startswith(d + "/")) and (best is None or len(d) > len(best[0])):
                best = (d, name)
        return best[1] if best else None

    def dependents(self, start: set[str]) -> dict[str, str | None]:
        """Every crate reached from `start` through reverse dependencies, with the crate through
        which it was reached (None for the start)."""
        rev: dict[str, set[str]] = {n: set() for n in self.deps}
        for n, ds in self.deps.items():
            for d in ds:
                rev.setdefault(d, set()).add(n)
        for p in self.patched:
            rev.setdefault(p, set()).update(n for n in self.deps if n != p)
        seen: dict[str, str | None] = {s: None for s in start}
        todo = sorted(start)
        while todo:
            cur = todo.pop(0)
            for n in sorted(rev.get(cur, ())):
                if n not in seen:
                    seen[n] = cur
                    todo.append(n)
        return seen


# ---- the manifests ---------------------------------------------------------------------------


def read_toml(path: Path) -> dict:
    import tomllib

    return tomllib.loads(path.read_text(encoding="utf-8"))


def cargo_configs(root: Path) -> list[dict]:
    """The workspace's own Cargo configuration: `.cargo/config.toml`, and `.cargo/config` (its
    older name, which Cargo still reads). Paths in it are relative to `root`, the folder that holds
    `.cargo`."""
    folder = root / ".cargo"
    return [read_toml(folder / n) for n in ("config", "config.toml") if (folder / n).is_file()]


def dep_tables(manifest: dict) -> list[dict]:
    """Every dependency table of a crate's manifest: normal, dev and build, and the same three
    under each `[target.'cfg(...)']`."""
    kinds = ("dependencies", "dev-dependencies", "build-dependencies")
    tables = [manifest.get(k, {}) for k in kinds]
    for target in manifest.get("target", {}).values():
        if isinstance(target, dict):
            tables += [target.get(k, {}) for k in kinds]
    return [t for t in tables if isinstance(t, dict)]


def members(root: Path, workspace: dict) -> list[Path]:
    """The workspace's crate folders: its `members` globs, without its `exclude`."""
    out: list[Path] = []
    excluded = {(root / e).resolve() for e in workspace.get("exclude", [])}
    for pattern in workspace.get("members", []):
        for d in sorted(root.glob(pattern)):
            if (d / "Cargo.toml").is_file() and d.resolve() not in excluded and d not in out:
                out.append(d)
    return out


def package_id_name(spec: str) -> str:
    """The crate name in a package id ([replace]'s keys): "name", "name:version", "name@version",
    or a URL with the name after `#` ("https://github.com/rust-lang/crates.io-index#winit@0.30.0").
    A URL whose `#` holds only a version, or that has no `#`, is named by its last folder."""
    url, hash_, frag = spec.partition("#")
    if not hash_:
        if "://" not in url:
            return re.split(r"[:@]", spec)[0]
        frag = ""
    name = re.split(r"[:@]", frag)[0]
    if name and not name[0].isdigit():
        return name
    return url.split("?")[0].rstrip("/").rsplit("/", 1)[-1]


def patch_entries(table: dict) -> list[tuple[str, object]]:
    """(name, spec) for each crate a `[patch.<source>]` table swaps in."""
    patch = table.get("patch", {})
    sources = patch.values() if isinstance(patch, dict) else []
    return [(k, v) for source in sources if isinstance(source, dict) for k, v in source.items()]


def patched_names(root: Path, top: dict, by_dir: dict[Path, str],
                  configs: list[dict] | None = None) -> dict[str, str]:
    """Outside crates a member replaces ([patch.<source>] or [replace] with a path, in the root
    manifest or in `configs`, the workspace's Cargo configuration): the crate's name -> the member.
    A crate that depends on that name by version builds with the member."""
    out: dict[str, str] = {}
    entries = patch_entries(top)
    # [patch] in .cargo/config.toml works as in the manifest, its paths from the same root.
    for config in configs or []:
        entries += patch_entries(config)
    # [replace]'s keys are package ids ("name:version", "name@version" or a URL with `#name`).
    entries += [(package_id_name(k), v) for k, v in top.get("replace", {}).items()]
    for key, spec in entries:
        if isinstance(spec, dict) and spec.get("path"):
            member = by_dir.get((root / spec["path"]).resolve())
            if member is not None:
                out[spec.get("package", key)] = member
    # Path overrides (`paths = ["crates/x"]` in the configuration): the folder's crate stands in
    # for every outside crate of its own name.
    for config in configs or []:
        paths = config.get("paths", [])
        for p in paths if isinstance(paths, list) else []:
            member = by_dir.get((root / p).resolve()) if isinstance(p, str) else None
            if member is not None:
                out[member] = member
    return out


def load_graph(root: Path) -> Graph:
    top = read_toml(root / "Cargo.toml")
    workspace = top.get("workspace", {})
    # `name.workspace = true` takes its path from [workspace.dependencies].
    shared = workspace.get("dependencies", {})
    dirs: dict[str, str] = {}
    by_dir: dict[Path, str] = {}
    manifests: dict[str, tuple[Path, dict]] = {}
    for d in members(root, workspace):
        manifest = read_toml(d / "Cargo.toml")
        name = manifest.get("package", {}).get("name")
        if not isinstance(name, str) or not CRATE_NAME.match(name):
            raise ValueError(f"unexpected crate name {name!r} in {d}")
        if name in manifests:
            raise ValueError(f"two crates named {name}")
        dirs[d.relative_to(root).as_posix()] = name
        by_dir[d.resolve()] = name
        manifests[name] = (d, manifest)
    patched = patched_names(root, top, by_dir, cargo_configs(root))
    deps: dict[str, set[str]] = {n: set() for n in manifests}
    for name, (d, manifest) in manifests.items():
        for table in dep_tables(manifest):
            for key, spec in table.items():
                if isinstance(spec, dict) and spec.get("workspace") is True:
                    entry = shared.get(key, {})
                    entry = entry if isinstance(entry, dict) else {}
                    path, base, package = entry.get("path"), root, entry.get("package", key)
                elif isinstance(spec, dict):
                    path, base, package = spec.get("path"), d, spec.get("package", key)
                else:
                    path, base, package = None, d, key
                # A path names the member; anything else may be a member swapped in by name.
                dep = by_dir.get((base / path).resolve()) if path else patched.get(package)
                if dep is not None and dep != name:
                    deps[name].add(dep)
    return Graph(dirs, deps, set(patched.values()))


# ---- the diff --------------------------------------------------------------------------------


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True,
                          encoding="utf-8", errors="replace", check=True).stdout


def diff_range(base: str, head: str) -> tuple[str, str]:
    git("cat-file", "-e", f"{base}^{{commit}}")
    git("cat-file", "-e", f"{head}^{{commit}}")
    try:
        mb = git("merge-base", base, head).strip()
    except subprocess.CalledProcessError:
        mb = base  # a shallow clone: the base itself (the merge commit's first parent)
    return mb, head


def changed_files(base: str, head: str) -> list[str]:
    # --no-renames: a moved file is its old path and its new one, so both sides are judged.
    out = git("diff", "--name-only", "--no-renames", "-z", base, head)
    return sorted({f for f in out.split("\0") if f})


# ---- the decision ----------------------------------------------------------------------------


@dataclass
class Decision:
    mode: str = "scoped"
    reason: str = ""
    files: dict[str, str] = field(default_factory=dict)  # file -> how it was classified
    changed_crates: dict[str, list[str]] = field(default_factory=dict)  # crate -> why
    affected: dict[str, str] = field(default_factory=dict)  # crate -> why
    unmatched: list[str] = field(default_factory=list)
    event: str = "pull_request"

    def full(self, reason: str) -> None:
        if self.mode != "full":
            self.mode, self.reason = "full", reason

    def crate(self, name: str, why: str) -> None:
        self.changed_crates.setdefault(name, [])
        if why not in self.changed_crates[name]:
            self.changed_crates[name].append(why)

    def rust(self) -> bool:
        return self.mode == "full" or bool(self.affected)

    def cargo_args(self) -> str:
        if self.mode == "full" or not self.affected:
            return "--workspace"
        names = sorted(self.affected)
        assert all(CRATE_NAME.match(n) for n in names), names
        return " ".join(f"-p {n}" for n in names)

    def outputs(self) -> dict[str, str]:
        return {
            "mode": self.mode,
            "reason": re.sub(r"[\x00-\x1f\x7f]", " ", self.reason),
            "rust": "true" if self.rust() else "false",
            "cargo_args": self.cargo_args(),
            "matrix": json.dumps(LEGS, separators=(",", ":")),
        }

    def as_json(self) -> dict:
        return {
            "mode": self.mode,
            "reason": self.reason,
            "event": self.event,
            "changed_crates": {k: v for k, v in sorted(self.changed_crates.items())},
            "affected_crates": {k: v for k, v in sorted(self.affected.items())},
            "cargo_args": self.cargo_args() if self.rust() else "",
            "outputs": self.outputs(),
            "unmatched_files": self.unmatched,
            "files": self.files,
        }


def classify(path: str, graph: Graph) -> tuple[str | None, list[Rule], bool, bool]:
    """(owning crate, matching rules, root-full, inert) for one path."""
    full = any(matches(path, p) for p in ROOT_FULL)
    owner = graph.owner(path)
    rules = [r for r in RULES
             if matches(path, r.pattern) and not any(matches(path, u) for u in r.unless)]
    inert = not full and owner is None and not rules and any(matches(path, p) for p in INERT)
    return owner, rules, full, inert


def analyze(files: list[str], graph: Graph, event: str = "pull_request") -> Decision:
    d = Decision(event=event)
    if event not in SCOPED_EVENTS:
        d.full(f"a {event} event runs everything")
    if not files and d.mode != "full":
        d.reason = "no changed files"

    for f in files:
        owner, rules, full, inert = classify(f, graph)
        if full:
            d.full(f"root file {f}")
            d.files[f] = "full run"
            continue
        notes = []
        if owner:
            d.crate(owner, f"changed: {f}")
            notes.append(owner)
        for r in rules:
            for c in r.crates:
                if c not in graph.deps:
                    d.full(f"rule for {r.pattern} names an unknown crate {c}")
                d.crate(c, f"reads {f} ({r.why})")
                notes.append(c)
        if owner is None and not rules:
            if inert:
                d.files[f] = "inert"
                continue
            d.unmatched.append(f)
            d.full(f"no rule for {f}")
            d.files[f] = "unknown: full run"
            continue
        d.files[f] = ", ".join(dict.fromkeys(notes))

    reached = graph.dependents(set(d.changed_crates))
    for c, via in reached.items():
        if via is None:
            d.affected[c] = "; ".join(d.changed_crates[c])
        elif via in graph.patched and via not in graph.deps.get(c, ()):
            d.affected[c] = f"may build {via} through an outside crate ([patch] or [replace])"
        else:
            d.affected[c] = f"depends on {via}"
    if d.mode != "full" and not d.reason:
        d.reason = "scoped to the changed files" if d.affected else "nothing to build"
    return d


def decide(base: str | None, head: str, event: str, files_from: str | None) -> Decision:
    try:
        graph = load_graph(ROOT)
    except Exception as e:  # a manifest it can't read: everything
        d = Decision(event=event)
        d.full(f"the manifests couldn't be read: {type(e).__name__}: {e}")
        return d
    try:
        if files_from:
            files = [ln.strip() for ln in Path(files_from).read_text(encoding="utf-8").splitlines()
                     if ln.strip()]
        elif event not in SCOPED_EVENTS:
            files = []
        else:
            if not base or set(base) == {"0"}:
                d = Decision(event=event)
                d.full("no base commit to compare with")
                return d
            b, h = diff_range(base, head)
            files = changed_files(b, h)
        return analyze(files, graph, event)
    except Exception as e:
        d = Decision(event=event)
        d.full(f"analyzer error: {type(e).__name__}: {e}")
        return d


def summary(d: Decision) -> str:
    o = d.outputs()
    lines = ["## What this change runs (tools/ci/affected.py)", ""]
    lines.append(f"**{d.mode}**: {d.reason}")
    lines.append("")
    if d.rust():
        # The build job's steps, in ci.yml: clippy, the tests, then the programs (`build --bins`).
        lines.append(f"- Rust: `cargo {{clippy,test,build --bins}} {o['cargo_args']}` on "
                     + ", ".join(leg["os"] for leg in LEGS))
        # The windows-7 job builds the whole workspace whatever the scope: an import comes from
        # anywhere in the program.
        lines.append("- Windows 7 SP1: the whole workspace for x64 and x86, its imports checked")
    else:
        lines.append("- Rust: nothing to build")
    if d.affected:
        lines += ["", "| crate | why |", "|---|---|"]
        for c, why in sorted(d.affected.items()):
            lines.append(f"| {c} | {why.replace('|', '/')} |")
    if d.files:
        lines += ["", f"<details><summary>{len(d.files)} changed files</summary>", "",
                  "| file | classified as |", "|---|---|"]
        for f, how in list(d.files.items())[:500]:
            lines.append(f"| `{f}` | {how} |")
        if len(d.files) > 500:
            lines.append(f"| ... | {len(d.files) - 500} more |")
        lines += ["", "</details>"]
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("--base")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--event", default="pull_request")
    ap.add_argument("--files-from")
    ap.add_argument("--github-output", action="store_true")
    ap.add_argument("--summary", action="store_true")
    ap.add_argument("--repo", help="the checkout to judge (default: this file's): CI runs the "
                    "base branch's copy of this file on the pull request's checkout")
    args = ap.parse_args(argv)
    if args.repo:
        global ROOT
        ROOT = Path(args.repo).resolve()
    try:
        d = decide(args.base, args.head, args.event, args.files_from)
    except Exception as e:  # never fail silently, never fail the job: run everything
        d = Decision(event=args.event)
        d.full(f"analyzer error: {type(e).__name__}: {e}")
    print(json.dumps(d.as_json(), indent=2))
    if args.github_output and os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as fh:
            for k, v in d.outputs().items():
                fh.write(f"{k}={v}\n")
    if args.summary and os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as fh:
            fh.write(summary(d))
    return 0


if __name__ == "__main__":
    sys.exit(main())
