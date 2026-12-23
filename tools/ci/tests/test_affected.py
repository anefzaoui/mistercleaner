"""Tests of tools/ci/affected.py, standard library only:

    python3 -m unittest discover -s tools/ci/tests

Small workspaces are written to temporary folders for the crate graph; the last tests read this
repository itself, so a new file or crate that the analyzer can't judge fails here first.
"""

from __future__ import annotations

import contextlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from dataclasses import dataclass, field
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import affected  # noqa: E402

REPO = Path(__file__).resolve().parents[3]

# The ways a crate's code names a file or folder (from Mister Download Manager's tests): each is
# resolved against the source file's folder, the crate's folder or the repository's root.
INCLUDE = re.compile(r'include(?:_str|_bytes)?!\(\s*"([^"]+)"')
INCLUDE_CONCAT_DIR = re.compile(
    r'include(?:_str|_bytes)?!\(\s*concat!\(\s*env!\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,\s*"([^"]+)"')
INCLUDE_CONCAT = re.compile(r'include(?:_str|_bytes)?!\(\s*concat!\(\s*"([^"]+)"')
MANIFEST_CONCAT = re.compile(r'concat!\(\s*env!\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,\s*"([^"]+)"')
# format!("{}/../../x", env!("CARGO_MANIFEST_DIR")): its format string, whose first placeholder
# (`{}`, `{0}` or `{name}`, with or without a `:spec`) may stand for the crate's folder.
FORMAT = re.compile(r'format!\(\s*"((?:[^"\\]|\\.)*)"')
FORMAT_HEAD = re.compile(r'\{(\w*)(?::[^{}]*)?\}')
NAMED_ARG = re.compile(r'(\w+)\s*=(?!=)(.*)', re.S)  # `d = env!(...)`, not `a == b`
# A name for the crate's folder: `let d = env!(...)`, or a `const` or `static` (with a type or not).
MANIFEST_NAME = re.compile(
    r'\b(?:let(?:\s+mut)?|const|static)\s+(\w+)\s*(?::[^=;]*)?=\s*env!\(\s*"CARGO_MANIFEST_DIR"\s*\)')
PATH_ATTR = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')
# `mod x;` with its attributes (a #[path] among them, say), `pub` or not; not `mod x { ... }`.
MOD_DECL = re.compile(
    r'^[ \t]*((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(?:r#)?(\w+)\s*;', re.M)
RERUN = re.compile(r'rerun-if-changed=([^"\s{}]+)')
UP_LITERAL = re.compile(r'"((?:\.\./)+[\w.][^"\\]*)"')
JOIN = re.compile(r'\.join\(\s*"([^"]+)"')
JOIN_CHAIN = re.compile(r'(?:\.join\(\s*"[^"]+"\s*\)\s*){2,}')
# The crate's folder and the steps a path takes from it: `Path::new(...)`'s closing bracket (first
# only), `.parent()`, `.ancestors().nth(n)`, `.join("...")`, and what unwraps or copies them.
MANIFEST_DIR = re.compile(r'env!\(\s*"CARGO_MANIFEST_DIR"\s*\)')
STEP = re.compile(
    r'\s*(?:(?P<close>\))'
    r'|\.parent\(\)'
    r'|\.ancestors\(\)\s*\.nth\(\s*(?P<nth>\d+)\s*\)'
    r'|\.join\(\s*"(?P<join>[^"]+)"\s*\)'
    r'|\.unwrap\(\)|\.expect\(\s*"[^"]*"\s*\)|\?|\.to_path_buf\(\)|\.to_owned\(\))')


def macro_args(text: str, pos: int) -> list[str]:
    """The arguments of a macro call from `pos` (just after its first argument) to its closing
    bracket: split at the commas outside brackets and string literals, each stripped."""
    args, cur, depth, i = [], "", 0, pos
    while i < len(text):
        c = text[i]
        if c == '"':
            j = i + 1
            while j < len(text) and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            cur, i = cur + text[i:j + 1], j + 1
            continue
        if c in ")]}" and depth == 0:
            args.append(cur)
            break
        if c == "," and depth == 0:
            args.append(cur)
            cur, i = "", i + 1
            continue
        depth += 1 if c in "([{" else -1 if c in ")]}" else 0
        cur, i = cur + c, i + 1
    # The first piece is what lies between the first argument and its comma: nothing.
    return [a.strip() for a in args[1:] if a.strip()]


def manifest_formats(text: str, crate: Path) -> list[tuple[Path, bool]]:
    """The paths a `format!` builds on the crate's folder: `format!("{}/../../x",
    env!("CARGO_MANIFEST_DIR"))`, or `{0}`, or `{d}` with `d = env!(...)`, or `{d}` or `{}`, d
    after `let d = env!(...)`. A further `{...}` can't be known here: the folder before it stands
    for every file it could name. Each path comes with whether such a placeholder follows it."""
    out = []
    names = set(MANIFEST_NAME.findall(text))
    for m in FORMAT.finditer(text):
        fmt = m.group(1)
        head = FORMAT_HEAD.match(fmt)
        if head is None:
            continue
        positional, named = [], {}
        for a in macro_args(text, m.end()):
            if (n := NAMED_ARG.fullmatch(a)) is not None:
                named[n.group(1)] = n.group(2).strip()
            else:
                positional.append(a)
        key = head.group(1)
        if key == "" or key.isdigit():
            i = int(key or 0)
            expr = positional[i] if i < len(positional) else None
        else:
            expr = named.get(key, key)  # not an argument: a variable of that name (Rust 2021)
        if expr is None or not (MANIFEST_DIR.fullmatch(expr) or expr in names):
            continue
        # `{{` and `}}` are a brace each; a single `{` starts the next placeholder.
        rest = fmt[head.end():].replace("{{", "\0").replace("}}", "}")
        open_ = "{" in rest
        if open_:
            before = rest.split("{", 1)[0]
            folder, last = before.rsplit("/", 1) if "/" in before else ("", before)
            # A last piece of only dots is a step up, whatever follows it: keep it.
            rest = before if last in (".", "..") else folder
        out.append((crate / rest.replace("\0", "{").lstrip("/"), open_))
    return out


def manifest_chains(text: str, crate: Path) -> list[Path]:
    """Where each `env!("CARGO_MANIFEST_DIR")` path ends after its steps, the way Rust's Path
    takes them (by the names, not the disk): `Path::new(env!(...)).parent().unwrap().join("x")`
    is the crate's parent's x."""
    out = []
    for m in MANIFEST_DIR.finditer(text):
        p, pos, steps = crate, m.end(), 0
        while (s := STEP.match(text, pos)) is not None:
            if s.group("close") is not None and steps:
                break  # a bracket that closes something else
            if s.group(0).strip() == ".parent()":
                p = p.parent
            elif s.group("nth") is not None:
                for _ in range(int(s.group("nth"))):
                    p = p.parent
            elif s.group("join") is not None:
                p = p / s.group("join").lstrip("/")  # "/x": the crate's x, rather than nothing
            pos, steps = s.end(), steps + 1
        if p != crate:  # the folder alone (a concat!'s first piece, say): the crate's own
            out.append(p)
    return out


def deepest_existing(p: Path, root: Path) -> Path | None:
    """`p` if it exists, else the deepest existing folder on its way down from `root` (a file a
    crate may write before reading it, or reads only when it is there); None when that is the root
    itself or `p` lies outside it: the root stands for every file, which no rule can scope."""
    p = Path(os.path.normpath(p))
    for q in (p, *p.parents):
        if q == root or root not in q.parents:
            return None
        if q.exists():
            return q
    return None


def workspace(tmp: Path, crates: dict[str, str], top_extra: str = "",
              config: dict[str, str] | None = None) -> Path:
    """A workspace under `tmp`: `crates` maps a folder under crates/ to its manifest's text after
    the [package] name, which is the folder's name prefixed with `t-`. `config` maps a file name
    in .cargo ("config.toml" or "config") to its text."""
    (tmp / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crates/*"]\n' + top_extra, encoding="utf-8")
    for name, text in (config or {}).items():
        (tmp / ".cargo").mkdir(exist_ok=True)
        (tmp / ".cargo" / name).write_text(text, encoding="utf-8")
    for folder, rest in crates.items():
        d = tmp / "crates" / folder
        d.mkdir(parents=True)
        (d / "Cargo.toml").write_text(f'[package]\nname = "t-{folder}"\n{rest}', encoding="utf-8")
    return tmp


def graph_of(crates: dict[str, str], top_extra: str = "",
             config: dict[str, str] | None = None) -> affected.Graph:
    with tempfile.TemporaryDirectory() as tmp:
        return affected.load_graph(workspace(Path(tmp), crates, top_extra, config))


def chain() -> affected.Graph:
    """t-base <- t-mid <- t-app, and t-lone on its own."""
    return affected.Graph(
        dirs={"crates/base": "t-base", "crates/mid": "t-mid", "crates/app": "t-app",
              "crates/lone": "t-lone"},
        deps={"t-base": set(), "t-mid": {"t-base"}, "t-app": {"t-mid"}, "t-lone": set()},
    )


class Globs(unittest.TestCase):
    def test_double_star_slash_is_any_folders_or_none(self):
        self.assertTrue(affected.matches("a.md", "**/*.md"))
        self.assertTrue(affected.matches("docs/x/a.md", "**/*.md"))
        self.assertFalse(affected.matches("a.mdx", "**/*.md"))

    def test_star_stays_within_one_name(self):
        self.assertTrue(affected.matches("crates/app/Cargo.toml", "crates/*/Cargo.toml"))
        self.assertFalse(affected.matches("crates/app/x/Cargo.toml", "crates/*/Cargo.toml"))

    def test_trailing_double_star_is_everything_below(self):
        self.assertTrue(affected.matches("tools/ci/tests/x.py", "tools/ci/**"))
        self.assertFalse(affected.matches("tools/cix/a.py", "tools/ci/**"))

    def test_question_mark_is_one_character(self):
        self.assertTrue(affected.matches("a1.txt", "a?.txt"))
        self.assertFalse(affected.matches("a/.txt", "a?.txt"))
        self.assertFalse(affected.matches("a12.txt", "a?.txt"))

    def test_dots_are_literal(self):
        self.assertFalse(affected.matches("Cargo_toml", "Cargo.toml"))
        self.assertTrue(affected.matches("LICENSE-MIT", "LICENSE*"))

    def test_whole_path_only(self):
        self.assertFalse(affected.matches("x/Cargo.toml", "Cargo.toml"))
        self.assertFalse(affected.matches("Cargo.toml.bak", "Cargo.toml"))


class Manifests(unittest.TestCase):
    def test_names_and_folders(self):
        g = graph_of({"a": "", "b": ""})
        self.assertEqual(g.dirs, {"crates/a": "t-a", "crates/b": "t-b"})
        self.assertEqual(g.deps, {"t-a": set(), "t-b": set()})

    def test_path_dependency(self):
        g = graph_of({"a": "", "b": '[dependencies]\nt-a = { path = "../a" }\n'})
        self.assertEqual(g.deps["t-b"], {"t-a"})

    def test_workspace_dependency(self):
        g = graph_of({"a": "", "b": "[dependencies]\nt-a.workspace = true\n"},
                     '[workspace.dependencies]\nt-a = { path = "crates/a" }\n')
        self.assertEqual(g.deps["t-b"], {"t-a"})

    def test_renamed_dependency(self):
        g = graph_of({"a": "", "b": '[dependencies]\nother = { path = "../a", package = "t-a" }\n'})
        self.assertEqual(g.deps["t-b"], {"t-a"})

    def test_dev_and_build_dependencies(self):
        g = graph_of({"a": "", "b": "", "c": (
            '[dev-dependencies]\nt-a = { path = "../a" }\n'
            '[build-dependencies]\nt-b = { path = "../b" }\n')})
        self.assertEqual(g.deps["t-c"], {"t-a", "t-b"})

    def test_target_dependencies(self):
        g = graph_of({"a": "", "b": "[target.'cfg(windows)'.dependencies]\nt-a.workspace = true\n"},
                     '[workspace.dependencies]\nt-a = { path = "crates/a" }\n')
        self.assertEqual(g.deps["t-b"], {"t-a"})

    def test_registry_and_git_dependencies_are_not_crates_here(self):
        g = graph_of({"a": (
            '[dependencies]\nserde = "1"\nx = { version = "1" }\n'
            'y = { git = "https://example.invalid/y" }\nz.workspace = true\n')},
            '[workspace.dependencies]\nz = "2"\n')
        self.assertEqual(g.deps["t-a"], set())

    def test_patch_links_the_crates_that_use_it(self):
        g = graph_of({"egui": "", "app": "[dependencies]\negui.workspace = true\n",
                      "other": '[dependencies]\negui = "0.37"\n'},
                     '[workspace.dependencies]\negui = "0.37"\n'
                     '[patch.crates-io]\negui = { path = "crates/egui" }\n')
        self.assertEqual(g.deps["t-app"], {"t-egui"})
        self.assertEqual(g.deps["t-other"], {"t-egui"})

    def test_patched_members_are_listed(self):
        g = graph_of({"egui": "", "fork": "", "app": ""},
                     '[patch.crates-io]\negui = { path = "crates/egui" }\n'
                     '[replace]\n"winit:0.30.0" = { path = "crates/fork" }\n')
        self.assertEqual(g.patched, {"t-egui", "t-fork"})

    def test_no_patch_no_patched_members(self):
        self.assertEqual(graph_of({"a": "", "b": ""}).patched, set())

    def test_patch_of_a_git_source_by_package_name(self):
        g = graph_of({"fork": "", "app": '[dependencies]\nwinit = { version = "0.30" }\n'},
                     '[patch."https://example.invalid/winit"]\n'
                     'w = { path = "crates/fork", package = "winit" }\n')
        self.assertEqual(g.deps["t-app"], {"t-fork"})

    def test_replace(self):
        g = graph_of({"x": "", "app": '[dependencies]\nx = "1"\n'},
                     '[replace]\n"x:1.0.0" = { path = "crates/x" }\n')
        self.assertEqual(g.deps["t-app"], {"t-x"})

    def test_replace_by_name_at_version(self):
        g = graph_of({"x": "", "app": '[dependencies]\nx = "1"\n'},
                     '[replace]\n"x@1.0.0" = { path = "crates/x" }\n')
        self.assertEqual(g.deps["t-app"], {"t-x"})

    def test_replace_by_url_package_id(self):
        g = graph_of({"fork": "", "app": '[dependencies]\nwinit = "0.30"\n'},
                     '[replace]\n"https://github.com/rust-lang/crates.io-index#winit@0.30.0" = '
                     '{ path = "crates/fork" }\n')
        self.assertEqual(g.deps["t-app"], {"t-fork"})

    def test_patch_to_an_outside_folder_is_no_link(self):
        g = graph_of({"app": '[dependencies]\negui = "0.37"\n'},
                     '[patch.crates-io]\negui = { path = "../egui" }\n')
        self.assertEqual(g.deps["t-app"], set())

    def test_patch_in_the_cargo_configuration_is_listed(self):
        # `.cargo/**` runs everything, but a later change to the member itself is judged by the
        # graph: without this, only the crates naming it by path would run.
        g = graph_of({"winit": "", "app": ""}, config={
            "config.toml": '[patch.crates-io]\nwinit = { path = "crates/winit" }\n'})
        self.assertEqual(g.patched, {"t-winit"})

    def test_patch_in_the_cargo_configuration_links_the_crates_that_use_it(self):
        g = graph_of({"winit": "", "app": '[dependencies]\nwinit = "0.30"\n'}, config={
            "config.toml": '[patch.crates-io]\nwinit = { path = "crates/winit" }\n'})
        self.assertEqual(g.deps["t-app"], {"t-winit"})

    def test_patch_in_the_older_cargo_config_file(self):
        g = graph_of({"winit": "", "app": ""}, config={
            "config": '[patch.crates-io]\nwinit = { path = "crates/winit" }\n'})
        self.assertEqual(g.patched, {"t-winit"})

    def test_path_override_in_the_cargo_configuration(self):
        g = graph_of({"winit": "", "app": ""}, config={"config.toml": 'paths = ["crates/winit"]\n'})
        self.assertEqual(g.patched, {"t-winit"})

    def test_cargo_configuration_without_patches(self):
        g = graph_of({"a": ""}, config={"config.toml": '[env]\nX = "1"\n'})
        self.assertEqual(g.patched, set())

    def test_cargo_configuration_patch_to_an_outside_folder_is_no_link(self):
        g = graph_of({"app": '[dependencies]\nwinit = "0.30"\n'}, config={
            "config.toml": '[patch.crates-io]\nwinit = { path = "../winit" }\n'
                           'paths = ["../elsewhere"]\n'})
        self.assertEqual((g.deps["t-app"], g.patched), (set(), set()))

    def test_broken_cargo_configuration_is_an_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""}, config={"config.toml": "[patch\n"})
            with self.assertRaises(Exception):
                affected.load_graph(root)

    def test_exclude(self):
        g = graph_of({"a": "", "b": ""}, 'exclude = ["crates/b"]\n'.replace("exclude", "exclude"))
        # `exclude` under [workspace]: written right after members by workspace().
        self.assertEqual(set(g.dirs.values()), {"t-a"})

    def test_folder_without_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            (root / "crates" / "notes").mkdir()
            self.assertEqual(affected.load_graph(root).dirs, {"crates/a": "t-a"})

    def test_duplicate_names_are_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": "", "b": ""})
            (root / "crates" / "b" / "Cargo.toml").write_text('[package]\nname = "t-a"\n')
            with self.assertRaises(ValueError):
                affected.load_graph(root)

    def test_odd_names_are_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            (root / "crates" / "a" / "Cargo.toml").write_text('[package]\nname = "a b"\n')
            with self.assertRaises(ValueError):
                affected.load_graph(root)

    def test_broken_manifest_is_an_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            (root / "crates" / "a" / "Cargo.toml").write_text("[package\n")
            with self.assertRaises(Exception):
                affected.load_graph(root)


class PackageIds(unittest.TestCase):
    def test_plain_forms(self):
        for spec in ("winit", "winit:0.30.0", "winit@0.30.0"):
            self.assertEqual(affected.package_id_name(spec), "winit", spec)

    def test_url_with_the_name_after_the_hash(self):
        for spec in ("https://github.com/rust-lang/crates.io-index#winit@0.30.0",
                     "https://github.com/rust-lang/crates.io-index#winit:0.30.0",
                     "registry+https://github.com/rust-lang/crates.io-index#winit@0.30.0",
                     "https://github.com/rust-lang/crates.io-index#winit"):
            self.assertEqual(affected.package_id_name(spec), "winit", spec)

    def test_url_named_by_its_last_folder(self):
        # Cargo's own form when the name is the URL's last folder: `#` holds the version only.
        for spec in ("https://github.com/rust-windowing/winit#0.30.0",
                     "https://github.com/rust-windowing/winit"):
            self.assertEqual(affected.package_id_name(spec), "winit", spec)


class GraphTests(unittest.TestCase):
    def test_owner_is_the_deepest_folder(self):
        g = affected.Graph(dirs={"crates/app": "t-app", "crates/app/inner": "t-inner"}, deps={})
        self.assertEqual(g.owner("crates/app/src/lib.rs"), "t-app")
        self.assertEqual(g.owner("crates/app/inner/src/lib.rs"), "t-inner")

    def test_no_owner_outside_crates(self):
        g = chain()
        self.assertIsNone(g.owner("README.md"))
        self.assertIsNone(g.owner("crates/application/x.rs"))

    def test_dependents_are_transitive(self):
        self.assertEqual(chain().dependents({"t-base"}),
                         {"t-base": None, "t-mid": "t-base", "t-app": "t-mid"})

    def test_a_top_crate_reaches_only_itself(self):
        self.assertEqual(chain().dependents({"t-app"}), {"t-app": None})

    def test_a_patched_member_reaches_every_member(self):
        g = chain()
        g.patched = {"t-lone"}
        self.assertEqual(set(g.dependents({"t-lone"})), {"t-base", "t-mid", "t-app", "t-lone"})

    def test_a_patched_member_is_reached_only_by_its_users(self):
        g = chain()
        g.patched = {"t-lone"}
        self.assertEqual(set(g.dependents({"t-base"})), {"t-base", "t-mid", "t-app"})

    def test_diamond(self):
        g = affected.Graph(
            dirs={}, deps={"b": set(), "l": {"b"}, "r": {"b"}, "top": {"l", "r"}})
        self.assertEqual(set(g.dependents({"b"})), {"b", "l", "r", "top"})


class Analyze(unittest.TestCase):
    def test_docs_alone_build_nothing(self):
        d = affected.analyze(["README.md", "docs/ARCHITECTURE.md", "changes/x.md"], chain())
        self.assertEqual(d.mode, "scoped")
        self.assertFalse(d.rust())
        self.assertEqual(d.reason, "nothing to build")
        self.assertEqual(set(d.files.values()), {"inert"})

    def test_one_top_crate(self):
        d = affected.analyze(["crates/app/src/lib.rs"], chain())
        self.assertEqual(d.mode, "scoped")
        self.assertEqual(d.cargo_args(), "-p t-app")

    def test_patched_member_runs_its_users(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"egui": "", "app": '[dependencies]\negui = "0.37"\n'},
                             '[patch.crates-io]\negui = { path = "crates/egui" }\n')
            d = affected.analyze(["crates/egui/src/lib.rs"], affected.load_graph(root))
        self.assertEqual(d.cargo_args(), "-p t-app -p t-egui")
        # A crate that names it keeps the plain reason.
        self.assertEqual(d.affected["t-app"], "depends on t-egui")

    def test_patched_member_used_through_an_outside_crate_runs_every_member(self):
        # The app names only eframe (from crates.io), which builds with the patched winit fork.
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"winit": "", "app": '[dependencies]\neframe = "0.37"\n',
                                         "lone": ""},
                             '[patch.crates-io]\nwinit = { path = "crates/winit" }\n')
            d = affected.analyze(["crates/winit/src/lib.rs"], affected.load_graph(root))
        self.assertEqual(d.cargo_args(), "-p t-app -p t-lone -p t-winit")
        self.assertEqual(d.affected["t-app"],
                         "may build t-winit through an outside crate ([patch] or [replace])")

    def test_member_patched_in_by_the_cargo_configuration_runs_every_member(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"winit": "", "app": '[dependencies]\neframe = "0.37"\n',
                                         "lone": ""},
                             config={"config.toml": '[patch.crates-io]\n'
                                                    'winit = { path = "crates/winit" }\n'})
            d = affected.analyze(["crates/winit/src/lib.rs"], affected.load_graph(root))
        self.assertEqual(d.cargo_args(), "-p t-app -p t-lone -p t-winit")

    def test_replaced_member_runs_every_member(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"fork": "", "app": "", "lone": ""},
                             '[replace]\n"https://github.com/rust-lang/crates.io-index#winit@0.30.0"'
                             ' = { path = "crates/fork" }\n')
            d = affected.analyze(["crates/fork/src/lib.rs"], affected.load_graph(root))
        self.assertEqual(d.cargo_args(), "-p t-app -p t-fork -p t-lone")

    def test_base_crate_runs_its_dependents(self):
        d = affected.analyze(["crates/base/src/lib.rs"], chain())
        self.assertEqual(d.cargo_args(), "-p t-app -p t-base -p t-mid")
        self.assertEqual(d.affected["t-app"], "depends on t-mid")
        self.assertNotIn("t-lone", d.affected)

    def test_crate_manifest_is_the_crate(self):
        d = affected.analyze(["crates/lone/Cargo.toml"], chain())
        self.assertEqual(d.cargo_args(), "-p t-lone")

    def test_lock_file_runs_everything(self):
        d = affected.analyze(["Cargo.lock", "crates/app/src/lib.rs"], chain())
        self.assertEqual(d.mode, "full")
        self.assertEqual(d.cargo_args(), "--workspace")
        self.assertEqual(d.reason, "root file Cargo.lock")

    def test_toolchain_runs_everything(self):
        self.assertEqual(affected.analyze(["rust-toolchain.toml"], chain()).mode, "full")

    def test_windows_7s_toolchain_runs_everything(self):
        # The pinned nightly and its cargo script build every crate, for CI's windows-7 job.
        for f in ("tools/win7/toolchain.txt", "tools/win7/cargo.ps1", ".github/actions/nasm/action.yml"):
            d = affected.analyze([f], chain())
            self.assertEqual((d.mode, d.reason), ("full", f"root file {f}"), f)

    def test_ci_workflow_runs_everything_other_workflows_nothing(self):
        self.assertEqual(affected.analyze([".github/workflows/ci.yml"], chain()).mode, "full")
        d = affected.analyze([".github/workflows/docs.yml"], chain())
        self.assertEqual(d.mode, "scoped")
        self.assertFalse(d.rust())

    def test_the_analyzer_runs_everything(self):
        for f in ("tools/ci/affected.py", "tools/ci/tests/test_affected.py",
                  ".github/actions/affected/action.yml"):
            self.assertEqual(affected.analyze([f], chain()).mode, "full", f)

    def test_unknown_file_runs_everything(self):
        d = affected.analyze(["crates/app/src/lib.rs", "build/new-thing.sh"], chain())
        self.assertEqual(d.mode, "full")
        self.assertEqual(d.unmatched, ["build/new-thing.sh"])
        self.assertEqual(d.files["build/new-thing.sh"], "unknown: full run")

    def test_other_events_run_everything(self):
        for event in ("push", "schedule", "workflow_dispatch"):
            d = affected.analyze([], chain(), event)
            self.assertEqual(d.mode, "full", event)
            self.assertTrue(d.rust())

    def test_no_files(self):
        d = affected.analyze([], chain())
        self.assertEqual((d.mode, d.reason, d.rust()), ("scoped", "no changed files", False))

    def test_ai_rules_files_are_inert(self):
        files = ["CLAUDE.md", ".cursor/rules/project.mdc", ".rules", ".windsurfrules"]
        self.assertFalse(affected.analyze(files, chain()).rust())

    def test_the_guard_builds_nothing_and_its_tests_run_whatever_the_plan(self):
        files = [".claude/settings.json", ".claude/guard.json", ".claude/hooks/guard.py",
                 ".claude/hooks/tests/test_guard.py"]
        self.assertFalse(affected.analyze(files, chain()).rust())
        ci = (REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        job = re.search(r"(?ms)^  analyzer:\n(.*?)(?=^  \S)", ci).group(1)
        self.assertIn("discover -s .claude/hooks/tests", job)
        self.assertNotRegex(job, r"(?m)^    (if|needs):")

    def test_first_full_reason_is_kept(self):
        d = affected.analyze(["Cargo.lock", "zzz/unknown"], chain())
        self.assertEqual(d.reason, "root file Cargo.lock")
        self.assertEqual(d.unmatched, ["zzz/unknown"])

    def test_rule_adds_its_crate(self):
        rule = affected.Rule("data/list.json", crates=("t-mid",), why="include_str! in mid")
        with mock.patch.object(affected, "RULES", [rule]):
            d = affected.analyze(["data/list.json"], chain())
        self.assertEqual(d.cargo_args(), "-p t-app -p t-mid")
        self.assertIn("reads data/list.json (include_str! in mid)", d.changed_crates["t-mid"])

    def test_rule_unless(self):
        rule = affected.Rule("data/**", crates=("t-mid",), unless=("data/*.md",))
        with mock.patch.object(affected, "RULES", [rule]):
            d = affected.analyze(["data/notes.md"], chain())
        self.assertFalse(d.rust())
        self.assertEqual(d.files["data/notes.md"], "inert")

    def test_rule_with_unknown_crate_runs_everything(self):
        rule = affected.Rule("data/list.json", crates=("t-gone",))
        with mock.patch.object(affected, "RULES", [rule]):
            d = affected.analyze(["data/list.json"], chain())
        self.assertEqual(d.mode, "full")
        self.assertIn("t-gone", d.reason)


class Outputs(unittest.TestCase):
    def test_scoped_outputs(self):
        o = affected.analyze(["crates/mid/src/lib.rs"], chain()).outputs()
        self.assertEqual(o["mode"], "scoped")
        self.assertEqual(o["rust"], "true")
        self.assertEqual(o["cargo_args"], "-p t-app -p t-mid")
        self.assertEqual(json.loads(o["matrix"]), [{"os": "windows-latest"}])

    def test_nothing_to_build_outputs(self):
        o = affected.analyze(["README.md"], chain()).outputs()
        self.assertEqual((o["rust"], o["cargo_args"]), ("false", "--workspace"))
        self.assertTrue(json.loads(o["matrix"]))

    def test_reason_has_no_control_characters(self):
        d = affected.Decision()
        d.full("bad\nname\r\x7f")
        self.assertEqual(d.outputs()["reason"], "bad name  ")

    def test_every_output_is_one_line(self):
        d = affected.analyze(["crates/base/src/lib.rs", "x\ny"], chain())
        for k, v in d.outputs().items():
            self.assertNotIn("\n", v, k)

    def test_as_json(self):
        j = affected.analyze(["crates/mid/src/lib.rs", "README.md"], chain()).as_json()
        self.assertEqual(sorted(j["affected_crates"]), ["t-app", "t-mid"])
        self.assertEqual(j["files"]["README.md"], "inert")
        self.assertEqual(j["cargo_args"], "-p t-app -p t-mid")
        json.dumps(j)


class Summary(unittest.TestCase):
    def test_scoped_summary(self):
        s = affected.summary(affected.analyze(["crates/mid/src/lib.rs"], chain()))
        self.assertIn("**scoped**", s)
        self.assertIn("`cargo {clippy,test,build --bins} -p t-app -p t-mid` on windows-latest", s)
        self.assertIn("| t-app | depends on t-mid |", s)
        self.assertIn("- Windows 7 SP1: the whole workspace for x64 and x86", s)

    def test_nothing_to_build(self):
        s = affected.summary(affected.analyze(["README.md"], chain()))
        self.assertIn("- Rust: nothing to build", s)
        self.assertNotIn("Windows 7", s)

    def test_long_list_is_cut(self):
        files = [f"docs/{i}.md" for i in range(600)]
        s = affected.summary(affected.analyze(files, chain()))
        self.assertIn("600 changed files", s)
        self.assertIn("| ... | 100 more |", s)


class Decide(unittest.TestCase):
    @contextlib.contextmanager
    def root(self, path: Path):
        with mock.patch.object(affected, "ROOT", path):
            yield

    def test_unreadable_manifests_run_everything(self):
        with tempfile.TemporaryDirectory() as tmp, self.root(Path(tmp)):
            d = affected.decide("abc", "HEAD", "pull_request", None)
        self.assertEqual(d.mode, "full")
        self.assertIn("the manifests couldn't be read", d.reason)

    def test_no_base_runs_everything(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            with self.root(root):
                for base in (None, "", "0000000000000000000000000000000000000000"):
                    d = affected.decide(base, "HEAD", "pull_request", None)
                    self.assertEqual((d.mode, d.reason), ("full", "no base commit to compare with"))

    def test_files_from(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": "", "b": '[dependencies]\nt-a = { path = "../a" }\n'})
            listing = root / "changed.txt"
            listing.write_text("crates/a/src/lib.rs\n\nREADME.md\n", encoding="utf-8")
            with self.root(root):
                d = affected.decide(None, "HEAD", "pull_request", str(listing))
        self.assertEqual(d.cargo_args(), "-p t-a -p t-b")

    def test_unknown_base_runs_everything(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            git(root, "init", "-q")
            git(root, "add", "-A")
            git(root, "commit", "-q", "-m", "one")
            with self.root(root):
                d = affected.decide("1234567890abcdef", "HEAD", "pull_request", None)
        self.assertEqual(d.mode, "full")
        self.assertIn("analyzer error", d.reason)

    def test_real_diff(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": "", "b": '[dependencies]\nt-a = { path = "../a" }\n',
                                         "c": ""})
            git(root, "init", "-q")
            git(root, "add", "-A")
            git(root, "commit", "-q", "-m", "one")
            base = git(root, "rev-parse", "HEAD").strip()
            (root / "crates" / "a" / "lib.rs").write_text("// changed\n", encoding="utf-8")
            (root / "README.md").write_text("words\n", encoding="utf-8")
            git(root, "add", "-A")
            git(root, "commit", "-q", "-m", "two")
            with self.root(root):
                d = affected.decide(base, "HEAD", "pull_request", None)
        self.assertEqual(d.mode, "scoped")
        self.assertEqual(d.cargo_args(), "-p t-a -p t-b")
        self.assertEqual(d.files["README.md"], "inert")

    def test_moved_file_counts_both_sides(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": "", "b": ""})
            (root / "crates" / "a" / "x.rs").write_text("// x\n" * 20, encoding="utf-8")
            git(root, "init", "-q")
            git(root, "add", "-A")
            git(root, "commit", "-q", "-m", "one")
            base = git(root, "rev-parse", "HEAD").strip()
            git(root, "mv", "crates/a/x.rs", "crates/b/x.rs")
            git(root, "commit", "-q", "-m", "move")
            with self.root(root):
                d = affected.decide(base, "HEAD", "pull_request", None)
        self.assertEqual(d.cargo_args(), "-p t-a -p t-b")


class Main(unittest.TestCase):
    def test_writes_outputs_and_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp), {"a": ""})
            listing = root / "changed.txt"
            listing.write_text("crates/a/src/lib.rs\n", encoding="utf-8")
            out, summ = root / "out.txt", root / "summary.md"
            env = {"GITHUB_OUTPUT": str(out), "GITHUB_STEP_SUMMARY": str(summ)}
            with mock.patch.dict(os.environ, env), mock.patch.object(affected, "ROOT", root), \
                    contextlib.redirect_stdout(io.StringIO()):
                code = affected.main(["--files-from", str(listing), "--github-output", "--summary",
                                      "--repo", str(root)])
            self.assertEqual(code, 0)
            lines = dict(ln.split("=", 1) for ln in out.read_text(encoding="utf-8").splitlines())
            self.assertEqual(lines["cargo_args"], "-p t-a")
            self.assertIn("What this change runs", summ.read_text(encoding="utf-8"))

    def test_error_is_a_full_run_not_a_failure(self):
        printed = io.StringIO()
        with mock.patch.object(affected, "decide", side_effect=RuntimeError("boom")), \
                contextlib.redirect_stdout(printed):
            self.assertEqual(affected.main(["--base", "x"]), 0)
        j = json.loads(printed.getvalue())
        self.assertEqual(j["mode"], "full")
        self.assertIn("boom", j["reason"])


@dataclass
class Named:
    """The paths one source file names, resolved (not yet checked for existence)."""

    # Named outright (an include, a #[path], a literal): read when it exists.
    found: list[Path] = field(default_factory=list)
    # Where a path built from the crate's folder ends (env!("CARGO_MANIFEST_DIR") and its steps,
    # and the joins on such a base outside the crate). Read when it exists; when it doesn't (yet),
    # its deepest existing folder is read instead: the crate may create the file, or read it only
    # when it is there.
    ends: list[Path] = field(default_factory=list)
    # The repository's root followed by a name built at run time (`format!("{}/../../{}",
    # env!("CARGO_MANIFEST_DIR"), name)`): any file may be read, and the scan says so.
    anywhere: list[Path] = field(default_factory=list)

    def all(self) -> list[Path]:
        return self.found + self.ends + self.anywhere


def named_in(text: str, src: Path, crate: Path, root: Path,
             build_script: bool | None = None) -> Named:
    """Every path a source file names. A build script's rerun-if-changed lines count too:
    `build_script`, or by default a file named build.rs."""
    found = [src.parent / m for m in INCLUDE.findall(text)]
    found += [src.parent / m for m in INCLUDE_CONCAT.findall(text)]
    found += [crate / m.lstrip("/") for m in INCLUDE_CONCAT_DIR.findall(text)]
    found += [src.parent / m for m in PATH_ATTR.findall(text)]
    bases = [crate / m.lstrip("/") for m in MANIFEST_CONCAT.findall(text)]
    # `env!("CARGO_MANIFEST_DIR")` with its .join(), .parent() and .ancestors() steps.
    bases += manifest_chains(text, crate)
    anywhere = []
    for p, open_ in manifest_formats(text, crate):
        if open_ and Path(os.path.normpath(p)) == root:
            anywhere.append(root)
        else:
            bases.append(p)
    ends = list(bases)
    if build_script or (build_script is None and src.name == "build.rs"):
        # Relative to the crate's folder, whatever the script's own folder.
        found += [crate / m for m in RERUN.findall(text)]
    for m in UP_LITERAL.findall(text):
        found += [crate / m, src.parent / m]
    # A base outside the crate (the repository's root): the file's other joins on it.
    for b in bases:
        b = Path(os.path.normpath(b))
        if crate not in b.parents and b != crate and b.is_dir():
            ends += [b / m for m in JOIN.findall(text)]
            # Chained joins, whole (`root.join("docs").join("x.json")`); each piece above too.
            ends += [b.joinpath(*JOIN.findall(c)) for c in JOIN_CHAIN.findall(text)]
    return Named(found=[Path(os.path.normpath(p)) for p in found],
                 ends=[Path(os.path.normpath(p)) for p in ends], anywhere=anywhere)


def names_in(text: str, src: Path, crate: Path, root: Path,
             build_script: bool | None = None) -> list[Path]:
    """named_in()'s paths, all together."""
    return named_in(text, src, crate, root, build_script).all()


def module_files(src: Path, text: str, owns_dir: bool) -> list[tuple[Path, bool]]:
    """The files that may hold the modules `src` declares (`mod x;`), each with whether its own
    modules sit next to it. `owns_dir`: those of `src` do (a crate's root, a mod.rs, a file a
    #[path] names), so x.rs or x/mod.rs is in its folder; another file's are in a folder named
    after it (a.rs: a/x.rs). A #[path] is relative to `src`'s folder."""
    base = src.parent if owns_dir else src.parent / src.stem
    out = []
    for m in MOD_DECL.finditer(text):
        path = PATH_ATTR.search(m.group(1))
        if path:
            out.append((src.parent / path.group(1), True))
        else:
            out += [(base / f"{m.group(2)}.rs", False), (base / m.group(2) / "mod.rs", True)]
    return [(Path(os.path.normpath(p)), owns) for p, owns in out]


def manifest_files(crate: Path) -> tuple[list[Path], Path | None]:
    """The source files a crate's manifest names (`[lib]`, `[[bin]]`, `[[test]]`, `[[bench]]`
    and `[[example]]` paths, and `build = "..."`), which may lie outside its folder, and its build
    script: `build`'s file, or build.rs when there is one and `build` isn't false."""
    manifest = affected.read_toml(crate / "Cargo.toml")
    targets = [manifest.get("lib", {})]
    for kind in ("bin", "test", "bench", "example"):
        targets += manifest.get(kind, [])
    files = [crate / t["path"] for t in targets if isinstance(t, dict) and isinstance(t.get("path"), str)]
    build = manifest.get("package", {}).get("build")
    script = None
    if isinstance(build, str):
        script = crate / build
        files.append(script)
    elif build is not False and (crate / "build.rs").is_file():
        script = crate / "build.rs"
    files = [Path(os.path.normpath(f)) for f in files]
    return files, (Path(os.path.normpath(script)) if script else None)


def tracked(root: Path) -> list[str]:
    """The files git tracks under `root`, as Mister Download Manager's tests read them: build
    output, a stray scratch file or another checkout inside the folder are not the crate's code."""
    out = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, text=True,
                         encoding="utf-8", check=True).stdout
    return sorted(f for f in out.split("\0") if f)


def reads(root: Path, graph: affected.Graph) -> list[tuple[str, str, str]]:
    """(reading crate, source file or manifest, path it names) for each existing file or folder
    outside its crate that a crate's code or manifest names, and for a chain's end point that
    doesn't exist, the deepest existing folder on its way (the root excepted). "." is a read that
    may be of any file (Named.anywhere). A crate's code is its tracked .rs files, the tracked
    source files its manifest names, wherever they lie, and the modules those declare."""
    out = []
    files = tracked(root)
    known = set(files)

    def note(name: str, folder: str, by: str, p: Path, end: bool = False) -> None:
        if end and not p.exists():
            # A chain's end that doesn't exist (yet): the deepest existing folder on its way.
            p = deepest_existing(p, root) or p
        try:
            rel = p.relative_to(root).as_posix()
        except ValueError:
            return
        if rel in ("", ".") or rel == folder or rel.startswith(folder + "/"):
            return
        if p.exists():
            out.append((name, by, rel))

    for folder, name in graph.dirs.items():
        crate = root / folder
        named, script = manifest_files(crate)
        # The manifest's own paths outside the folder ([lib] path, build = "..."): read by it.
        for p in named:
            note(name, folder, f"{folder}/Cargo.toml", p)
        sources = [Path(os.path.normpath(root / f)) for f in files
                   if f.startswith(folder + "/") and f.endswith(".rs")]
        for p in named:
            try:
                outside_and_tracked = p.relative_to(root).as_posix() in known
            except ValueError:
                outside_and_tracked = False
            if outside_and_tracked and p not in sources:
                sources.append(p)
        # The crate's roots and the files a #[path] names: their modules sit next to them.
        owns_dir = set(named)
        for src in sources:  # grows: the modules a file outside the folder declares join it
            text = src.read_text(encoding="utf-8", errors="replace")
            is_script = True if script is not None and src == script else None
            names = named_in(text, src, crate, root, build_script=is_script)
            by = src.relative_to(root).as_posix()
            for p in names.found:
                note(name, folder, by, p)
            for p in names.ends:
                note(name, folder, by, p, end=True)
            if names.anywhere:
                out.append((name, by, "."))
            # Its modules: those in the folder are already here; one outside is the crate's code
            # too, and read by it.
            for p, owns in module_files(src, text, src in owns_dir or src.name == "mod.rs"):
                try:
                    tracked_here = p.relative_to(root).as_posix() in known
                except ValueError:
                    tracked_here = False
                if tracked_here and p not in sources:
                    sources.append(p)
                    if owns:
                        owns_dir.add(p)
                    note(name, folder, by, p)
    return sorted(set(out))


def unmapped(root: Path, graph: affected.Graph) -> list[str]:
    """The tracked files a crate reads (reads()) whose change wouldn't run that crate: each file
    read, each file in a folder read, and every file for a read that may be of any (".")."""
    files_here = tracked(root)
    missing = []
    for crate, src, target in reads(root, graph):
        files = files_here if target == "." else [target] if target in files_here else [
            f for f in files_here if f.startswith(target.rstrip("/") + "/")]
        for f in files:
            d = affected.analyze([f], graph)
            if d.mode != "full" and crate not in d.affected:
                missing.append(f"{f} (read by {src})")
    return missing


def tracked_workspace(tmp: str, crates: dict[str, str], files: dict[str, str]) -> Path:
    """workspace() with `files` (path -> text) written and added to a new git repository."""
    root = workspace(Path(tmp).resolve(), crates)
    for rel, text in files.items():
        (root / rel).parent.mkdir(parents=True, exist_ok=True)
        (root / rel).write_text(text, encoding="utf-8")
    git(root, "init", "-q")
    git(root, "add", "-A")
    return root


class MacroArgs(unittest.TestCase):
    def test_split_at_the_top_level_commas(self):
        text = 'format!("{}/{}", env!("CARGO_MANIFEST_DIR"), f(a, [b, c]), d = x) + 1'
        self.assertEqual(macro_args(text, text.index('",') + 1),
                         ['env!("CARGO_MANIFEST_DIR")', "f(a, [b, c])", "d = x"])

    def test_commas_and_brackets_in_strings_are_text(self):
        text = 'format!("{}", "a, b)", "c\\", d")'
        self.assertEqual(macro_args(text, text.index('",') + 1), ['"a, b)"', '"c\\", d"'])

    def test_no_arguments_and_a_trailing_comma(self):
        self.assertEqual(macro_args('format!("x")', len('format!("x"')), [])
        self.assertEqual(macro_args('format!("{}", a,)', len('format!("{}"')), ["a"])


class ModuleFiles(unittest.TestCase):
    def test_next_to_a_root(self):
        src = Path("/r/tools/main.rs")
        self.assertEqual(module_files(src, "mod helper;\npub(crate) mod sub;", True), [
            (Path(os.path.normpath("/r/tools/helper.rs")), False),
            (Path(os.path.normpath("/r/tools/helper/mod.rs")), True),
            (Path(os.path.normpath("/r/tools/sub.rs")), False),
            (Path(os.path.normpath("/r/tools/sub/mod.rs")), True)])

    def test_under_a_folder_named_after_another_file(self):
        src = Path("/r/tools/helper.rs")
        self.assertEqual([p for p, _ in module_files(src, "mod inner;", False)], [
            Path(os.path.normpath("/r/tools/helper/inner.rs")),
            Path(os.path.normpath("/r/tools/helper/inner/mod.rs"))])

    def test_a_path_attribute(self):
        src = Path("/r/tools/helper.rs")
        text = '#[cfg(windows)]\n#[path = "win/impl.rs"]\nmod imp;'
        self.assertEqual(module_files(src, text, False),
                         [(Path(os.path.normpath("/r/tools/win/impl.rs")), True)])

    def test_inline_modules_and_uses_are_no_files(self):
        text = "mod tests {\n    use super::*;\n}\nuse crate::module;\n// mod gone;\n"
        self.assertEqual(module_files(Path("/r/a.rs"), text, True), [])


class DeepestExisting(unittest.TestCase):
    def test_an_existing_path_is_itself(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "data").mkdir()
            (root / "data" / "x.txt").write_text("x", encoding="utf-8")
            self.assertEqual(deepest_existing(root / "data" / "x.txt", root),
                             root / "data" / "x.txt")

    def test_a_missing_file_is_its_deepest_existing_folder(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "data").mkdir()
            self.assertEqual(deepest_existing(root / "data" / "new" / "x.txt", root), root / "data")

    def test_steps_up_are_taken_by_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "data").mkdir()
            (root / "crates" / "a").mkdir(parents=True)
            self.assertEqual(deepest_existing(root / "crates" / "a" / ".." / ".." / "data" / "x",
                                              root), root / "data")

    def test_the_root_and_outside_are_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            self.assertIsNone(deepest_existing(root / "new" / "x.txt", root))
            self.assertIsNone(deepest_existing(root, root))
            self.assertIsNone(deepest_existing(root.parent / "elsewhere", root))


class Reads(unittest.TestCase):
    def scan(self, text: str, files: list[str], src: str = "src/lib.rs") -> set[str]:
        """What names_in finds in `text`, read by crates/a's `src`, among `files` (written under
        a new root): the existing paths outside crates/a, relative to the root."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            crate = root / "crates" / "a"
            (crate / "src").mkdir(parents=True)
            for rel in files:
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text("x", encoding="utf-8")
            out = set()
            for p in names_in(text, crate / src, crate, root):
                if p.exists() and root in p.parents and crate != p and crate not in p.parents:
                    out.add(p.relative_to(root).as_posix())
            return out

    def test_parent_then_join(self):
        text = ('Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent()\n'
                '    .expect("the root").join("docs/spec/one.json")')
        self.assertIn("docs/spec/one.json", self.scan(text, ["docs/spec/one.json"]))

    def test_parents_kept_in_a_variable(self):
        text = ('let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();\n'
                'fs::read(root.join("docs/spec/one.json"))')
        self.assertIn("docs/spec/one.json", self.scan(text, ["docs/spec/one.json"]))

    def test_ancestors_nth_then_join(self):
        text = 'PathBuf::from(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("data/x.txt")'
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_on_the_manifest_folder(self):
        text = 'let p = format!("{}/../../data/x.txt", env!("CARGO_MANIFEST_DIR"));'
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_with_another_placeholder_names_its_folder(self):
        text = 'format!("{}/../../data/{}.txt", env!("CARGO_MANIFEST_DIR"), name)'
        self.assertIn("data", self.scan(text, ["data/x.txt"]))

    def test_format_by_position(self):
        text = 'format!("{0}/../../data/x.txt", env!("CARGO_MANIFEST_DIR"))'
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_with_a_named_argument(self):
        text = 'format!("{d}/../../data/x.txt", d = env!("CARGO_MANIFEST_DIR"))'
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_named_after_positional_arguments(self):
        text = ('format!("{dir}/../../data/{}.txt",\n'
                '        name, dir = env!("CARGO_MANIFEST_DIR"))')
        self.assertIn("data", self.scan(text, ["data/x.txt"]))

    def test_format_with_an_inline_variable(self):
        text = ('let d = env!("CARGO_MANIFEST_DIR");\n'
                'let p = format!("{d}/../../data/x.txt");')
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_with_a_variable_as_its_argument(self):
        text = ('let dir: &str = env!("CARGO_MANIFEST_DIR");\n'
                'let p = format!("{}/../../data/x.txt", dir);')
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_with_a_constant(self):
        text = ('const DIR: &str = env!("CARGO_MANIFEST_DIR");\n'
                'fn p() -> String { format!("{DIR}/../../data/x.txt") }')
        self.assertIn("data/x.txt", self.scan(text, ["data/x.txt"]))

    def test_format_with_an_unknown_variable_names_nothing(self):
        text = 'let p = format!("{d}/../../data/x.txt");'
        self.assertEqual(self.scan(text, ["data/x.txt"]), set())

    def test_format_with_escaped_braces(self):
        # `{{` and `}}` are braces in the name, not a placeholder.
        text = 'format!("{}/../../data/{{x}}.txt", env!("CARGO_MANIFEST_DIR"))'
        self.assertIn("data/{x}.txt", self.scan(text, ["data/{x}.txt"]))

    def test_format_on_another_folder_names_nothing(self):
        text = 'format!("{}/../../data/x.txt", other)'
        self.assertEqual(self.scan(text, ["data/x.txt"]), set())

    def test_chained_joins(self):
        text = ('Path::new(env!("CARGO_MANIFEST_DIR"))\n'
                '    .join("..").join("..").join("docs/spec/one.json")')
        self.assertIn("docs/spec/one.json", self.scan(text, ["docs/spec/one.json"]))

    def test_chained_joins_on_a_root_variable(self):
        text = ('let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");\n'
                'fs::read(root.join("docs").join("spec/one.json"))')
        self.assertIn("docs/spec/one.json", self.scan(text, ["docs/spec/one.json"]))

    def test_manifest_paths_outside_the_crate(self):
        manifest = ('build = "../../tools/gen.rs"\n'
                    '[lib]\npath = "../../shared/lib.rs"\n'
                    '[[bin]]\nname = "a"\npath = "../../tools/main.rs"\n')
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": manifest}, {
                "shared/lib.rs": 'pub const W: &str = include_str!("words.txt");',
                "shared/words.txt": "words",
                "tools/main.rs": "fn main() {}",
                "tools/gen.rs": 'fn main() { println!("cargo:rerun-if-changed=../../art/logo.png"); }',
                "art/logo.png": "png"})
            found = reads(root, affected.load_graph(root))
        self.assertEqual(found, [
            ("t-a", "crates/a/Cargo.toml", "shared/lib.rs"),
            ("t-a", "crates/a/Cargo.toml", "tools/gen.rs"),
            ("t-a", "crates/a/Cargo.toml", "tools/main.rs"),
            # The outside sources are the crate's code: their own reads count, and the build
            # script's rerun-if-changed paths are the crate folder's.
            ("t-a", "shared/lib.rs", "shared/words.txt"),
            ("t-a", "tools/gen.rs", "art/logo.png"),
        ])

    def reads_of(self, text: str, files: dict[str, str] | None = None) -> list[tuple[str, str]]:
        """reads() of a workspace whose crates/a/src/lib.rs is `text`, with `files` tracked
        too: (source, path read) pairs."""
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": "", "b": ""},
                                     {"crates/a/src/lib.rs": text, **(files or {})})
            return [(src, p) for _, src, p in reads(root, affected.load_graph(root))]

    def test_optional_read_of_a_missing_file_is_its_folder(self):
        # Read only when it is there (or written first): the file is in no commit yet.
        text = ('let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/cache.json");\n'
                'if p.exists() { fs::read(&p).unwrap(); }')
        self.assertEqual(self.reads_of(text, {"data/list.txt": "x"}),
                         [("crates/a/src/lib.rs", "data")])

    def test_missing_end_on_a_root_variable_is_its_folder(self):
        text = ('let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();\n'
                'let _ = fs::read(root.join("data/new/cache.json"));')
        self.assertEqual(self.reads_of(text, {"data/list.txt": "x"}),
                         [("crates/a/src/lib.rs", "data")])

    def test_missing_end_in_another_crate_is_that_crate(self):
        text = 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../b/generated/x.rs")'
        self.assertEqual(self.reads_of(text), [("crates/a/src/lib.rs", "crates/b")])

    def test_missing_end_inside_the_crate_is_its_own(self):
        text = 'Path::new(env!("CARGO_MANIFEST_DIR")).join("target/cache/x.json")'
        self.assertEqual(self.reads_of(text), [])

    def test_missing_end_with_only_the_root_on_its_way_is_nothing(self):
        # The root stands for every file: nothing a rule could scope, and every join on a root
        # variable would land there.
        text = 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nowhere/x.json")'
        self.assertEqual(self.reads_of(text), [])

    def test_unmapped_reads_are_listed_file_by_file(self):
        # A file no rule knows runs everything anyway: another crate's files are judged.
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": "", "b": ""}, {
                "crates/a/src/lib.rs": 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../b/data/new.txt")',
                "crates/b/data/one.txt": "1", "crates/b/data/two.txt": "2", "other.txt": "x"})
            self.assertEqual(unmapped(root, affected.load_graph(root)), [
                "crates/b/data/one.txt (read by crates/a/src/lib.rs)",
                "crates/b/data/two.txt (read by crates/a/src/lib.rs)"])

    def test_format_with_a_trailing_placeholder_on_the_root_reads_anything(self):
        text = 'let p = format!("{}/../../{}", env!("CARGO_MANIFEST_DIR"), name);'
        self.assertEqual(self.reads_of(text), [("crates/a/src/lib.rs", ".")])

    def test_format_with_a_name_begun_in_the_root_reads_anything(self):
        for fmt in ("{d}/../../data{}", "{d}/../..{}", "{d}/../../{}"):
            text = f'let d = env!("CARGO_MANIFEST_DIR"); let p = format!("{fmt}", rest);'
            self.assertEqual(self.reads_of(text, {"data/x.txt": "x"}),
                             [("crates/a/src/lib.rs", ".")], fmt)

    def test_format_ending_on_the_root_is_a_base_not_a_read(self):
        # The root itself, later joined: its joins are the reads.
        text = ('let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));\n'
                'let p = Path::new(&root).join("data/x.txt");')
        self.assertEqual(self.reads_of(text, {"data/x.txt": "x"}),
                         [("crates/a/src/lib.rs", "data/x.txt")])

    def test_a_read_of_anything_needs_every_file_mapped(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": "", "b": ""}, {
                "crates/a/src/lib.rs": 'format!("{}/../../{}", env!("CARGO_MANIFEST_DIR"), n)',
                "crates/b/src/lib.rs": "", "README.md": "words"})
            self.assertEqual(unmapped(root, affected.load_graph(root)), [
                "README.md (read by crates/a/src/lib.rs)",
                "crates/b/Cargo.toml (read by crates/a/src/lib.rs)",
                "crates/b/src/lib.rs (read by crates/a/src/lib.rs)"])

    def test_missing_literal_is_still_nothing(self):
        # A literal path's base is a guess (the crate's folder or the source's): only an existing
        # file is taken as read.
        self.assertEqual(self.reads_of('let p = "../../data/missing.txt";',
                                       {"data/list.txt": "x"}), [])

    def outside_bin(self, files: dict[str, str]) -> list[tuple[str, str, str]]:
        """reads() of crates/a, whose program is tools/main.rs (`[[bin]] path`), with `files`."""
        manifest = '[[bin]]\nname = "a"\npath = "../../tools/main.rs"\n'
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": manifest}, files)
            return reads(root, affected.load_graph(root))

    def test_modules_of_an_outside_source(self):
        found = self.outside_bin({
            "tools/main.rs": "mod helper;\nfn main() {}",
            "tools/helper.rs": 'pub const W: &str = include_str!("words.txt");',
            "tools/words.txt": "words"})
        self.assertEqual(found, [
            ("t-a", "crates/a/Cargo.toml", "tools/main.rs"),
            ("t-a", "tools/helper.rs", "tools/words.txt"),
            ("t-a", "tools/main.rs", "tools/helper.rs")])

    def test_module_in_its_own_folder(self):
        found = self.outside_bin({"tools/main.rs": "pub mod sub;", "tools/sub/mod.rs": ""})
        self.assertIn(("t-a", "tools/main.rs", "tools/sub/mod.rs"), found)

    def test_modules_of_an_outside_module(self):
        found = self.outside_bin({
            "tools/main.rs": "mod helper;", "tools/helper.rs": "mod inner;",
            "tools/helper/inner.rs": 'include_bytes!("../../art/logo.png");',
            "art/logo.png": "png"})
        self.assertIn(("t-a", "tools/helper.rs", "tools/helper/inner.rs"), found)
        self.assertIn(("t-a", "tools/helper/inner.rs", "art/logo.png"), found)

    def test_module_a_path_attribute_names(self):
        found = self.outside_bin({
            "tools/main.rs": '#[path = "imp/windows.rs"]\nmod imp;',
            "tools/imp/windows.rs": "mod detail;",
            "tools/imp/detail.rs": 'include_str!("../words.txt");', "tools/words.txt": "w"})
        self.assertIn(("t-a", "tools/imp/detail.rs", "tools/words.txt"), found)

    def test_outside_file_a_path_attribute_in_the_crate_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": ""}, {
                "crates/a/src/lib.rs": '#[path = "../../../shared/common.rs"]\nmod common;',
                "shared/common.rs": "mod more;",
                "shared/more.rs": 'include_str!("data.txt");', "shared/data.txt": "d"})
            found = reads(root, affected.load_graph(root))
        self.assertIn(("t-a", "shared/more.rs", "shared/data.txt"), found)

    def test_untracked_module_is_not_followed(self):
        with tempfile.TemporaryDirectory() as tmp:
            manifest = '[[bin]]\nname = "a"\npath = "../../tools/main.rs"\n'
            root = tracked_workspace(tmp, {"a": manifest}, {"tools/main.rs": "mod scratch;"})
            (root / "tools" / "scratch.rs").write_text('include_str!("x.txt");', encoding="utf-8")
            (root / "tools" / "x.txt").write_text("x", encoding="utf-8")
            found = reads(root, affected.load_graph(root))
        self.assertEqual(found, [("t-a", "crates/a/Cargo.toml", "tools/main.rs")])

    def test_build_script_named_in_the_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": 'build = "gen.rs"\n'}, {
                "crates/a/gen.rs": 'fn main() { println!("cargo:rerun-if-changed=../../art/logo.png"); }',
                "art/logo.png": "png"})
            found = reads(root, affected.load_graph(root))
        self.assertEqual(found, [("t-a", "crates/a/gen.rs", "art/logo.png")])

    def test_test_bench_and_example_paths(self):
        manifest = "".join(f'[[{k}]]\nname = "{k}"\npath = "../../shared/{k}.rs"\n'
                           for k in ("test", "bench", "example"))
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": manifest}, {
                f"shared/{k}.rs": "" for k in ("test", "bench", "example")})
            found = reads(root, affected.load_graph(root))
        self.assertEqual([r for _, _, r in found],
                         ["shared/bench.rs", "shared/example.rs", "shared/test.rs"])

    def test_untracked_files_are_not_scanned(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = tracked_workspace(tmp, {"a": ""}, {
                "data/x.txt": "x", "crates/a/src/lib.rs": 'include_str!("../../../data/x.txt");'})
            # Written after `git add`: a scratch file git doesn't know.
            (root / "crates" / "a" / "src" / "scratch.rs").write_text(
                'include_str!("../../../data/y.txt");', encoding="utf-8")
            (root / "data" / "y.txt").write_text("y", encoding="utf-8")
            found = reads(root, affected.load_graph(root))
        self.assertEqual(found, [("t-a", "crates/a/src/lib.rs", "data/x.txt")])

    def test_every_form_is_found(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            crate = root / "crates" / "a"
            (crate / "src").mkdir(parents=True)
            for rel in ("docs/spec/one.json", "docs/two.txt", "docs/three.rs", "data/four.bin",
                        "data/five.txt", "data/six.txt", "data/seven.txt", "data/eight.txt",
                        "data/nine.rs"):
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text("x", encoding="utf-8")
            text = "\n".join([
                'include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/spec/one.json"))',
                'include_bytes!("../../../docs/two.txt")',
                '#[path = "../../../docs/three.rs"] mod three;',
                'include_bytes!(concat!("../../../data/", "four.bin"))',
                'std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/five.txt"))',
                'let p = "../../data/six.txt";',
                'let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."); root.join("data/seven.txt")',
                'concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/eight.txt")',
                'include!("../../../data/nine.rs");',
            ])
            src = crate / "src" / "lib.rs"
            found = {p.relative_to(root).as_posix() for p in names_in(text, src, crate, root)
                     if p.exists() and (p == root or root in p.parents)}
        # concat!'s first piece names the folder ("data"), which covers every file in it; the
        # `../..` joins name the root (".") and, from the source's folder, "crates".
        self.assertEqual(found, {"docs/spec/one.json", "docs/two.txt", "docs/three.rs", "data",
                                 "data/five.txt", "data/six.txt", "data/seven.txt",
                                 "data/eight.txt", "data/nine.rs", ".", "crates"})

    def test_build_script_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            crate = root / "crates" / "a"
            crate.mkdir(parents=True)
            (root / "art").mkdir()
            (root / "art" / "logo.png").write_bytes(b"x")
            text = 'println!("cargo:rerun-if-changed=../../art/logo.png");'
            found = names_in(text, crate / "build.rs", crate, root)
        self.assertIn(Path(os.path.normpath(root / "art" / "logo.png")), found)

    def test_build_script_by_another_name(self):
        # `build = "tools/gen.rs"`: its rerun-if-changed paths are still the crate folder's.
        text = 'println!("cargo:rerun-if-changed=../../art/logo.png");'
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            crate = root / "crates" / "a"
            found = names_in(text, crate / "tools" / "gen.rs", crate, root, build_script=True)
            plain = names_in(text, crate / "tools" / "gen.rs", crate, root)
        self.assertIn(Path(os.path.normpath(root / "art" / "logo.png")), found)
        self.assertEqual(plain, [])


class ThisRepository(unittest.TestCase):
    def test_graph_reads_every_crate(self):
        g = affected.load_graph(REPO)
        folders = {p.parent.relative_to(REPO).as_posix()
                   for p in (REPO / "crates").glob("*/Cargo.toml")}
        self.assertEqual(set(g.dirs), folders)

    def test_every_tracked_file_is_judged(self):
        """A file no rule knows makes every pull request that touches it a full run: give it a
        rule (INERT, RULES or ROOT_FULL) instead."""
        g = affected.load_graph(REPO)
        files = git(REPO, "ls-files", "-z").split("\0")
        unknown = []
        for f in filter(None, files):
            owner, rules, full, inert = affected.classify(f, g)
            if not (owner or rules or full or inert):
                unknown.append(f)
        self.assertEqual(unknown, [])

    def test_rules_name_real_crates(self):
        g = affected.load_graph(REPO)
        for r in affected.RULES:
            for c in r.crates:
                self.assertIn(c, g.deps, r.pattern)

    def test_every_read_is_mapped(self):
        """A file a crate reads from outside its folder must make that crate affected when it
        changes, or the crate's tests would skip a change that breaks them: give it a rule in
        RULES (a full run counts too)."""
        self.assertEqual(unmapped(REPO.resolve(), affected.load_graph(REPO)), [])


def git(root: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-c", "user.name=test", "-c", "user.email=test@example.invalid",
         "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", *args],
        cwd=root, capture_output=True, text=True, check=True).stdout


if __name__ == "__main__":
    unittest.main()
