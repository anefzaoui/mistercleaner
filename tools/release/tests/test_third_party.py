"""Tests of tools/release/third_party.py, on made-up crates, standard library only:

    python -I -m unittest discover -s tools/release/tests
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import third_party as tp

APACHE = "Apache License\nVersion 2.0, January 2004\n"


class Made(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.packages, self.nodes = [], []

    def crate(self, name, files=(), licence="MIT", source="registry+x", deps=(), at=None):
        """A crate's folder with `files` (name to text); `deps`: (name, kind)."""
        folder = self.root / (at or name)
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "Cargo.toml").write_text("")
        for file, text in dict(files).items():
            path = folder / file
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(text.encode())
        self.packages.append({
            "id": name, "name": name, "version": "1.0.0", "license": licence, "source": source,
            "repository": f"https://example.invalid/{name}", "manifest_path": str(folder / "Cargo.toml"),
        })
        self.nodes.append({
            "id": name,
            "deps": [{"pkg": d, "dep_kinds": [{"kind": k}]} for d, k in deps],
        })
        return folder

    def meta(self):
        return {"packages": self.packages, "resolve": {"nodes": self.nodes}}

    def text(self, borrowed=None):
        return tp.document(self.meta(), "app", borrowed or {})


class WhatIsBuiltIn(Made):
    def test_only_what_the_program_is_made_of(self):
        self.crate("app", source=None, deps=[("a", None), ("maker", "build"), ("tester", "dev")])
        self.crate("a", {"LICENSE": "text of a"}, deps=[("b", None)])
        self.crate("b", {"LICENSE-MIT": "text of b"})
        self.crate("maker")
        self.crate("tester")
        text = self.text()
        self.assertIn("text of a", text)
        self.assertIn("text of b", text)
        for not_in in ("maker", "tester", "app 1.0.0"):
            self.assertNotIn(not_in, text)

    def test_each_crate_has_its_version_licence_and_source(self):
        self.crate("app", source=None, deps=[("a", None)])
        self.crate("a", {"LICENSE": "x"}, licence="MPL-2.0")
        self.assertIn("a 1.0.0 (MPL-2.0) https://example.invalid/a", self.text())


    def test_a_fork_is_named_by_its_own_address_and_commit(self):
        self.crate("app", source=None, deps=[("a", None)])
        self.crate("a", {"LICENSE": "x"}, source="git+https://example.invalid/fork.git?rev=abc#abcdef12")
        self.assertIn("a 1.0.0 (MIT) https://example.invalid/fork.git at abcdef12\n", self.text())


class WhereTheTextIs(Made):
    def test_a_crate_without_a_text_fails_by_name(self):
        self.crate("app", source=None, deps=[("a", None), ("bare", None), ("empty", None)])
        self.crate("a", {"LICENSE": "x"})
        self.crate("bare", {"README.md": "MIT, says the read-me"})
        self.crate("empty", {"LICENSE": " \n"})
        with self.assertRaises(tp.Missing) as failed:
            self.text()
        said = str(failed.exception)
        self.assertIn("bare 1.0.0", said)
        self.assertIn("empty 1.0.0", said)
        self.assertNotIn("a 1.0.0 ", said.replace("bare 1.0.0", ""))

    def test_texts_deeper_in_the_crate_are_found_and_code_isnt_one(self):
        self.crate("app", source=None, deps=[("a", None)])
        self.crate("a", {
            "LICENSE": "of a", "c/third_party/fiat/LICENSE": "of fiat", "NOTICE.txt": "a notice",
            "LICENSES/Zlib.txt": "of zlib", "src/license.rs": "fn code() {}",
        })
        text = self.text()
        for there in ("of a", "of fiat", "a notice", "of zlib"):
            self.assertIn(there, text)
        self.assertNotIn("fn code", text)

    def test_a_crate_of_a_git_repository_has_its_root_s_text(self):
        self.crate("app", source=None, deps=[("a", None)])
        checkout = self.root / "git" / "repo-1" / "abc"
        self.crate("a", source="git+https://x", at="git/repo-1/abc/crates/a")
        (checkout / ".git").mkdir()
        (checkout / "LICENSE").write_text("of the repository")
        (checkout.parent / "LICENSE").write_text("of somebody else")
        text = self.text()
        self.assertIn("of the repository", text)
        self.assertNotIn("somebody else", text)

    def test_the_fonts_texts_are_named_files(self):
        self.crate("app", source=None, deps=[("epaint_default_fonts", None)])
        fonts = {f: f"of {f}" for f in tp.ALSO["epaint_default_fonts"]}
        self.crate("epaint_default_fonts", {"LICENSE": "x", **fonts})
        text = self.text()
        for f in fonts:
            self.assertIn(f"of {f}", text)

    def test_a_named_file_that_is_gone_fails(self):
        self.crate("app", source=None, deps=[("epaint_default_fonts", None)])
        self.crate("epaint_default_fonts", {"LICENSE": "x"})
        with self.assertRaises(tp.Missing):
            self.text()


class BorrowedTexts(Made):
    """A crate that ships no text, whose text is another's by name (`BORROWED`)."""

    def two(self, licence="MIT OR Apache-2.0", files=()):
        self.crate("app", source=None, deps=[("bare", None), ("full", None)])
        self.crate("bare", files, licence=licence)
        self.crate("full", {"LICENSE-APACHE": APACHE, "LICENSE-MIT": "MIT of full"})

    def test_the_text_and_why(self):
        self.two()
        text = self.text({"bare": tp.Borrowed("full", "LICENSE-APACHE", "Apache-2.0")})
        self.assertIn("bare 1.0.0 ships no licence text; used under Apache-2.0.", text)
        self.assertEqual(text.count(APACHE.strip()), 1)

    def test_only_a_licence_the_crate_offers(self):
        self.two(licence="MIT")
        with self.assertRaises(tp.Missing):
            self.text({"bare": tp.Borrowed("full", "LICENSE-APACHE", "Apache-2.0")})

    def test_a_row_no_longer_needed_is_said(self):
        self.two(files={"LICENSE": "its own by now"})
        with self.assertRaises(tp.Missing) as failed:
            self.text({"bare": tp.Borrowed("full", "LICENSE-APACHE", "Apache-2.0")})
        self.assertIn("bare", str(failed.exception))

    def test_a_row_for_a_crate_that_left_is_said(self):
        self.two()
        rows = {n: tp.Borrowed("full", "LICENSE-APACHE", "Apache-2.0") for n in ("bare", "gone")}
        with self.assertRaises(tp.Missing) as failed:
            self.text(rows)
        self.assertIn("gone", str(failed.exception))


class TheFile(Made):
    def test_the_same_text_is_there_once_with_every_crate(self):
        self.crate("app", source=None, deps=[("a", None), ("b", None)])
        self.crate("a", {"LICENSE": "one text\r\nin two lines\r\n"})
        self.crate("b", {"LICENSE": "one text\nin two lines"})
        text = self.text()
        self.assertEqual(text.count("one text\nin two lines"), 1)
        self.assertRegex(text, r"(?m)^a 1\.0\.0, b 1\.0\.0$")

    def test_the_same_each_time_and_no_folder_of_this_computer(self):
        self.crate("app", source=None, deps=[("b", None), ("a", None)])
        self.crate("a", {"LICENSE": "of a"})
        self.crate("b", {"LICENSE": "of b"})
        first = self.text()
        self.packages.reverse()
        self.nodes.reverse()
        self.assertEqual(first, self.text())
        self.assertNotIn(str(self.root), first)


if __name__ == "__main__":
    unittest.main()
