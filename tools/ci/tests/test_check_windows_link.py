"""Tests of tools/ci/check_windows_link.py's checks of the pins and of a fork's tree, against small
texts and a small repository made here (no network), standard library and git only:

    python3 -m unittest discover -s tools/ci/tests

Ported from Mister Download Manager's tests of the same check.
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_windows_link as c  # noqa: E402

REPO = Path(__file__).resolve().parents[3]

OLD, NEW = c.PINS
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def toml(*pins, extra=""):
    lines = ["[patch.crates-io]"]
    for p in pins:
        package = '' if p["key"] == "windows-link" else ', package = "windows-link"'
        lines.append(f'{p["key"]} = {{ git = "{c.FORK}", rev = "{p["rev"]}"{package} }}')
    return "\n".join(lines) + "\n" + extra


def forked(pin):
    return (f'[[package]]\nname = "windows-link"\nversion = "{pin["version"]}"\n'
            f'source = "git+{c.FORK}?rev={pin["rev"]}#{pin["rev"]}"\n\n')


def published(version):
    return (f'[[package]]\nname = "windows-link"\nversion = "{version}"\n'
            f'source = "{REGISTRY}"\nchecksum = "{"ab" * 32}"\n\n')


class Pins(unittest.TestCase):
    def test_this_repository_names_the_pins(self):
        # What CI's check reads first, without its downloads.
        read = lambda name: (REPO / name).read_text(encoding="utf-8")  # noqa: E731
        self.assertEqual(c.check_pins(read("Cargo.toml"), read("Cargo.lock")), [])

    def test_both_versions_from_the_fork(self):
        self.assertEqual(c.check_pins(toml(OLD, NEW), forked(OLD) + forked(NEW)), [])

    def test_a_version_from_crates_io_beside_the_fork(self):
        # windows-sys 0.101 unpatched: its windows-link links combase.dll on Windows 7's build.
        self.assertTrue(c.check_pins(toml(OLD), forked(OLD) + published("0.101.0"), [OLD]))
        self.assertTrue(c.check_pins(toml(OLD, NEW), forked(OLD) + published("0.101.0")))

    def test_a_pin_missing_from_cargo_toml(self):
        self.assertTrue(c.check_pins(toml(OLD), forked(OLD) + forked(NEW)))

    def test_the_renamed_entry_without_its_package(self):
        text = toml(OLD, NEW).replace(', package = "windows-link"', "")
        self.assertTrue(c.check_pins(text, forked(OLD) + forked(NEW)))

    def test_another_commit(self):
        text = toml(OLD, NEW).replace(NEW["rev"], "0" * 40)
        self.assertTrue(c.check_pins(text, forked(OLD) + forked(NEW)))

    def test_another_windows_link_patch(self):
        extra = 'windows-link-x = { git = "https://example.invalid/w.git", package = "windows-link" }\n'
        self.assertTrue(c.check_pins(toml(OLD, NEW, extra=extra), forked(OLD) + forked(NEW)))


# A published lib.rs shaped as windows-link 0.101's: two Windows macros and one for the rest.
LIB = """#![doc = include_str!("../readme.md")]
#![no_std]

#[cfg(all(windows, target_arch = "x86"))]
#[macro_export]
macro_rules! link {
    (x86) => ();
}

#[cfg(all(windows, not(target_arch = "x86")))]
#[macro_export]
macro_rules! link {
    (other) => ();
}

#[cfg(not(windows))]
#[macro_export]
macro_rules! link {
    (rest) => ();
}
"""
X86_ARM = c.ARM_0101.format(attrs=', import_name_type = "undecorated"')
ARM = c.ARM_0101.format(attrs="")


def patched(x86_arm=X86_ARM, arm=ARM):
    text = LIB.replace("    (x86)", x86_arm + "    (x86)").replace("    (other)", arm + "    (other)")
    return "// The fork's copy.\n\n" + text


def tree(lib):
    return {f"{c.CRATE_DIR}/src/lib.rs": lib.encode(), f"{c.CRATE_DIR}/Cargo.toml": b"[package]\n",
            "README.md": b"fork\n"}


PUBLISHED = {"src/lib.rs": LIB.encode(), "Cargo.toml": b"[package]\n", "Cargo.toml.orig": b"x"}


class Tree(unittest.TestCase):
    def test_the_patch_as_written(self):
        self.assertEqual(c.check_tree(tree(patched()), PUBLISHED, NEW["arms"]), [])

    def test_0_2s_arm_in_0_101(self):
        old = c.ARM_02.format(attrs="")
        self.assertTrue(c.check_tree(tree(patched(arm=old)), PUBLISHED, NEW["arms"]))

    def test_an_arm_that_links_elsewhere(self):
        arm = ARM.replace('"ole32.dll"', '"evil.dll"')
        self.assertTrue(c.check_tree(tree(patched(arm=arm)), PUBLISHED, NEW["arms"]))

    def test_an_arm_with_a_fixed_abi(self):
        # "C" would call CoTaskMemFree (stdcall) as cdecl on 32-bit Windows 7.
        good = {a: c.ARM_02.format(attrs=a) for a in c.X86}
        lib = patched(good[c.X86[1]], good[c.X86[0]])
        self.assertEqual(c.check_tree(tree(lib), PUBLISHED, OLD["arms"]), [])
        for arm in good.values():
            fixed = arm.replace("extern $abi {", 'extern "C" {')
            self.assertNotEqual(fixed, arm)
            self.assertTrue(c.check_tree(tree(lib.replace(arm, fixed)), PUBLISHED, OLD["arms"]))

    def test_a_gitattributes_anywhere(self):
        for path in (".gitattributes", f"{c.CRATE_DIR}/src/.gitattributes"):
            got = c.check_tree(tree(patched()) | {path: b"* text\n"}, PUBLISHED, NEW["arms"])
            self.assertEqual(len(got), 1, got)
            self.assertIn("holds a .gitattributes", got[0])

    def test_one_arm_missing(self):
        self.assertTrue(c.check_tree(tree(patched(arm="")), PUBLISHED, NEW["arms"]))

    def test_another_change(self):
        lib = patched().replace("(rest) => ();", "(rest) => (compile_error!(\"\"));")
        self.assertTrue(c.check_tree(tree(lib), PUBLISHED, NEW["arms"]))

    def test_a_file_beside_the_crate(self):
        files = tree(patched()) | {"build.rs": b"fn main() {}"}
        self.assertTrue(c.check_tree(files, PUBLISHED, NEW["arms"]))


def targz(entries):
    """A .tar.gz's bytes: entries are (name, bytes) for files, (name, None) for folders, or
    (name, "link") for a symbolic link."""
    import io
    import tarfile

    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz", format=tarfile.PAX_FORMAT) as tar:
        for name, data in entries:
            info = tarfile.TarInfo(name)
            if data is None:
                info.type = tarfile.DIRTYPE
                tar.addfile(info)
            elif data == "link":
                info.type, info.linkname = tarfile.SYMTYPE, "/etc/passwd"
                tar.addfile(info)
            else:
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
    return buf.getvalue()


class Archives(unittest.TestCase):
    def test_files_under_the_top_folder(self):
        data = targz([("w-1/", None), ("w-1/src/lib.rs", b"x"), ("w-1/README.md", b"r")])
        files, problems = c.files_of(data, "w-1/")
        self.assertEqual(files, {"src/lib.rs": b"x", "README.md": b"r"})
        self.assertEqual(problems, [])

    def test_anything_outside_it_or_not_a_file_is_refused(self):
        data = targz([("w-1/a", b"x"), ("elsewhere/b", b"y"), ("w-1/l", "link")])
        files, problems = c.files_of(data, "w-1/")
        self.assertEqual(files, {"a": b"x"})
        self.assertEqual(len(problems), 2, problems)


class GitTrees(unittest.TestCase):
    """The commit read from a repository made here, as CI reads the fork's."""

    def commit(self, repo, files, *index):
        def git(*args):
            return c.run_git(repo, "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                             "-c", "commit.gpgsign=false", *args)

        git("init", "--quiet")
        for name, data in files.items():
            path = Path(repo, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        git("add", "--all")
        for args in index:
            git(*args)
        git("commit", "--quiet", "--message", "t")
        return git("rev-parse", "HEAD").decode().strip()

    def test_every_file_even_one_an_archive_leaves_out(self):
        files = {".gitattributes": b"hidden.rs export-ignore\n.gitattributes export-ignore\n",
                 "src/lib.rs": b"x\r\n", "src/hidden.rs": b"h"}
        with tempfile.TemporaryDirectory() as repo:
            rev = self.commit(repo, files)
            archive = c.run_git(repo, "archive", "--format=tar.gz", "--prefix=w/", rev)
            self.assertEqual(set(c.files_of(archive, "w/")[0]), {"src/lib.rs"})
            self.assertEqual(c.git_tree(Path(repo).as_uri(), rev), (files, []))

    def test_a_link_is_refused(self):
        with tempfile.TemporaryDirectory() as repo:
            self.commit(repo, {"a": b"x"})
            blob = c.run_git(repo, "rev-parse", "HEAD:a").decode().strip()
            rev = self.commit(repo, {}, ["update-index", "--add", "--cacheinfo",
                                         f"120000,{blob},l"])
            files, problems = c.git_tree(Path(repo).as_uri(), rev)
        self.assertEqual(files, {"a": b"x"})
        self.assertEqual(len(problems), 1, problems)

    def test_a_commit_the_repository_lacks_is_an_error(self):
        with tempfile.TemporaryDirectory() as repo:
            self.commit(repo, {"a": b"x"})
            with self.assertRaises(RuntimeError):
                c.git_tree(Path(repo).as_uri(), "0" * 40)


class HeaderAndArms(unittest.TestCase):
    def test_the_header_comment_and_arms_come_off_in_order(self):
        body, arms = c.without_changes(patched())
        self.assertEqual(body, LIB)
        self.assertEqual(arms, [X86_ARM, ARM])

    def test_a_published_file_without_changes_is_itself(self):
        self.assertEqual(c.without_changes(LIB), (LIB, []))

    def test_each_pin_allows_its_own_arms_only(self):
        # 0.101's arm declares the function's type too; 0.2's doesn't.
        self.assertTrue(all("pub type $name" in a for a in NEW["arms"]))
        self.assertFalse(any("pub type $name" in a for a in OLD["arms"]))
        self.assertTrue(all('"ole32.dll"' in a for a in OLD["arms"] | NEW["arms"]))
