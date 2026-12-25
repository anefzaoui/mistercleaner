"""Tests of tools/release/third_party.py, on made-up crates, standard library only:

    python -I -m unittest discover -s tools/release/tests
"""

from __future__ import annotations

import shutil
import subprocess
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
        self.packages = []

    def crate(self, name, files=(), licence="MIT", source="registry+x", at=None):
        """A crate's folder with `files` (name to text)."""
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
        return folder

    def text(self, borrowed=None, given=None, roots=None):
        # The crates made here say they are of https://example.invalid.
        roots = {"https://x": "https://example.invalid"} if roots is None else roots
        used = {tp.address(p).partition(" at ")[0] for p in self.packages if p["source"]}
        return tp.document(self.packages, borrowed or {}, given or {},
                           {url: of for url, of in roots.items() if url in used})


@unittest.skipUnless(shutil.which("cargo"), "needs cargo")
class WhatIsBuiltIn(unittest.TestCase):
    """Asked of cargo itself, about a workspace made here: nothing is built or downloaded."""

    def test_only_what_the_program_is_made_of_with_its_own_features(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(
                '[workspace]\nresolver = "3"\nmembers = ["app", "other"]\n'
            )

            def crate(name, rest=""):
                (root / name / "src").mkdir(parents=True)
                (root / name / "src/lib.rs").write_text("")
                (root / name / "Cargo.toml").write_text(
                    f'[package]\nname = "{name}"\nversion = "1.0.0"\nedition = "2021"\n{rest}'
                )

            crate("app", '[dependencies]\nlib = { path = "../lib" }\n'
                  '[build-dependencies]\nmaker = { path = "../maker" }\n'
                  '[dev-dependencies]\ntester = { path = "../tester" }\n')
            crate("lib", '[dependencies]\ndeep = { path = "../deep" }\n'
                  'extra = { path = "../extra", optional = true }\n')
            # Only this member of the workspace turns `extra` on.
            crate("other", '[dependencies]\nlib = { path = "../lib", features = ["extra"] }\n')
            for name in ("deep", "extra", "maker", "tester"):
                crate(name)
            subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=root, check=True,
                           capture_output=True)
            built = tp.built_in("app", "x86_64-pc-windows-msvc", root)
        self.assertEqual([p["name"] for p in built], ["app", "deep", "lib"])


class WhereTheTextIs(Made):
    def test_each_crate_has_its_version_licence_and_source(self):
        self.crate("a", {"LICENSE": "x"}, licence="MPL-2.0")
        self.assertIn("a 1.0.0 (MPL-2.0) https://example.invalid/a", self.text())

    def test_a_fork_is_named_by_its_own_address_and_commit(self):
        self.crate("a", {"LICENSE": "x"}, source="git+https://example.invalid/fork.git?rev=abc#abcdef12")
        self.assertIn("a 1.0.0 (MIT) https://example.invalid/fork.git at abcdef12\n", self.text())

    def test_our_own_crates_are_no_one_elses(self):
        self.crate("ours", source=None)
        self.crate("a", {"LICENSE": "x"})
        self.assertNotIn("ours", self.text())

    def test_a_pointer_is_followed_and_one_to_nowhere_is_no_text(self):
        # What Windows makes of a link in a git repository: a file that holds the path.
        self.crate("a", {"docs/LICENSE": "../real/LICENSE", "real/LICENSE": "the real text"})
        text = self.text()
        self.assertIn("the real text", text)
        self.assertNotIn("../real", text)
        self.crate("b", {"LICENSE": "../LICENSE"})
        with self.assertRaises(tp.Missing) as failed:
            self.text()
        self.assertIn("b 1.0.0", str(failed.exception))

    def test_a_crate_without_a_text_fails_by_name(self):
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
        self.crate("a", {
            "LICENSE": "of a", "c/third_party/fiat/LICENSE": "of fiat", "NOTICE.txt": "a notice",
            "LICENSES/Zlib.txt": "of zlib", "src/license.rs": "fn code() {}",
        })
        text = self.text()
        for there in ("of a", "of fiat", "a notice", "of zlib"):
            self.assertIn(there, text)
        self.assertNotIn("fn code", text)

    def test_a_crate_of_a_git_repository_has_its_root_s_text(self):
        checkout = self.root / "git" / "repo-1" / "abc"
        self.crate("a", source="git+https://x", at="git/repo-1/abc/crates/a")
        (checkout / ".git").mkdir()
        (checkout / "LICENSE").write_text("of the repository")
        (checkout.parent / "LICENSE").write_text("of somebody else")
        text = self.text()
        self.assertIn("of the repository", text)
        self.assertNotIn("somebody else", text)

    def test_a_repository_s_folder_of_licences_is_for_other_parts_of_it(self):
        """Once its own licence lies beside that folder: only the texts of the crate's licence are taken."""
        checkout = self.root / "git" / "repo-1" / "abc"
        self.crate("a", licence="MIT AND OFL-1.1", source="git+https://x", at="git/repo-1/abc/crates/a")
        (checkout / ".git").mkdir()
        (checkout / "licenses/reader").mkdir(parents=True)
        (checkout / "licenses/OFL-1.1.txt").write_text("of the font")
        (checkout / "licenses/reader/MPL-2.0.txt").write_text("of a reader that isn't built in")
        # The folder is all there is.
        self.assertIn("of a reader", self.text())
        (checkout / "LICENSE").write_text("of the repository")
        text = self.text()
        for there in ("of the repository", "of the font"):
            self.assertIn(there, text)
        self.assertNotIn("of a reader", text)

    def test_a_repository_s_licence_isnt_taken_for_somebody_else_s_crate_in_it(self):
        checkout = self.root / "git" / "repo-1" / "abc"
        folder = self.crate("a", source="git+https://x", at="git/repo-1/abc/vendor/more/a")
        (checkout / ".git").mkdir()
        (checkout / "LICENSE").write_text("of the repository")
        self.assertIn("of the repository", self.text())
        # A crate of another project, one that doesn't say, and a repository nobody looked at yet.
        for repository, roots in (("https://example.org/a", None), ("https://example.invalid.org/a", None),
                                  (None, None), ("https://example.invalid/a", {})):
            self.packages[0]["repository"] = repository
            with self.assertRaises(tp.Missing) as failed:
                self.text(roots=roots)
            self.assertIn("a 1.0.0", str(failed.exception))
        # With a text of its own, or beside the folder it is in, it needs nobody's word.
        self.packages[0]["repository"] = None
        (folder.parent / "COPYING").write_text("of the other project")
        self.assertIn("of the other project", self.text(roots={}))
        (folder.parent / "COPYING").write_text("")
        (folder / "LICENSE").write_text("of the crate")
        self.assertIn("of the crate", self.text(roots={}))
        # A row no crate needs is said.
        with self.assertRaises(tp.Missing):
            self.text()

    def test_a_file_the_source_names_may_be_at_the_repository_s_root(self):
        self.crate("a", {"src/lib.rs": "// The licence is in the LICENSE.somewhere file."}, source="git+https://x",
                   at="git/repo-1/abc/crates/a")
        checkout = self.root / "git" / "repo-1" / "abc"
        (checkout / ".git").mkdir()
        (checkout / "LICENSE").write_text("x")
        with self.assertRaises(tp.Missing):
            self.text()
        (checkout / "LICENSE.somewhere").write_text(" ")
        with self.assertRaises(tp.Missing):
            self.text()
        (checkout / "LICENSE.somewhere").write_text("Somewhere's terms")
        self.assertEqual(self.text().count("Somewhere's terms"), 1)
        # A row for it isn't needed then.
        with self.assertRaises(tp.Missing):
            self.text(given={("a", "LICENSE.somewhere"): checkout / "LICENSE"})

    def test_the_fonts_texts_are_named_files(self):
        fonts = {f: f"of {f}" for f in tp.ALSO["epaint_default_fonts"]}
        self.crate("epaint_default_fonts", {"LICENSE": "x", **fonts})
        text = self.text()
        for f in fonts:
            self.assertIn(f"of {f}", text)

    def test_a_named_file_that_is_gone_fails(self):
        self.crate("epaint_default_fonts", {"LICENSE": "x"})
        with self.assertRaises(tp.Missing):
            self.text()


class BorrowedTexts(Made):
    """A crate that ships no text, whose text is another's by name (`BORROWED`)."""

    def two(self, licence="MIT OR Apache-2.0", files=()):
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


class NoticesInTheSources(Made):
    """Code of others inside a crate, told in a comment of the source only."""

    def test_the_whole_comment_is_taken(self):
        self.crate("a", {
            "LICENSE": "Copyright 2020 The A Authors\nof a",
            "src/lib.rs": "// Copyright 2020 The A Authors\n\nfn code() {}\n",
            "src/line.rs": "// Portions copyright (c) 1999, Some Body\n// use it freely\nfn code() {}\n",
            "c/block.c": "/*\n * Copyright (C) 1993 by Some Company\n *\n * Keep this notice.\n */\nint code;\n",
        })
        text = self.text()
        self.assertIn("Portions copyright (c) 1999, Some Body\nuse it freely", text)
        self.assertIn("Copyright (C) 1993 by Some Company\n\nKeep this notice.", text)
        self.assertNotIn("code", text)
        # Said by the crate's own text already.
        self.assertEqual(text.count("The A Authors"), 1)

    def test_tests_and_examples_arent_built_in(self):
        self.crate("a", {"LICENSE": "x", "tests/t.rs": "// Copyright 1999 Some Body"})
        self.assertNotIn("Some Body", self.text())

    def test_a_licence_file_the_source_names_must_be_there(self):
        source = ("// Derived from Somewhere's work.\n// Copyright 2018 Somewhere.\n// The licence can be\n"
                  "// found in the LICENSE.somewhere file.\n")
        self.crate("a", {"LICENSE": "x", "src/lib.rs": source})
        with self.assertRaises(tp.Missing) as failed:
            self.text()
        self.assertIn("a 1.0.0", str(failed.exception))
        self.assertIn("LICENSE.somewhere", str(failed.exception))
        kept = self.root / "kept.txt"
        kept.write_text("Somewhere's terms")
        self.assertIn("Somewhere's terms", self.text(given={("a", "LICENSE.somewhere"): kept}))
        # Named there, but empty, or a pointer to nowhere: no text of it was read.
        for nothing in ("", "../LICENSE.gone"):
            self.crate("a", {"LICENSE.somewhere": nothing})
            self.packages.pop()
            with self.assertRaises(tp.Missing):
                self.text()
        # Shipped by the crate one day: the row goes.
        self.crate("a", {"LICENSE.somewhere": "Somewhere's terms"})
        self.packages.pop()
        with self.assertRaises(tp.Missing):
            self.text(given={("a", "LICENSE.somewhere"): kept})

    def test_a_file_a_sister_crate_ships_must_be_there(self):
        self.crate("a", {"LICENSE": "x", "README.md": "The tables are under LICENSE-TABLES."})
        self.crate("a-tables", {"LICENSE": "x", "src/LICENSE-TABLES": "of the tables"})
        row = {("a", "LICENSE-TABLES"): ("a-tables", "src/LICENSE-TABLES")}
        self.assertEqual(self.text(given=row).count("of the tables"), 1)
        with self.assertRaises(tp.Missing):
            self.text(given={("a", "LICENSE-TABLES"): ("a-tables", "LICENSE-TABLES")})

    def test_the_crate_s_own_licence_by_name_is_no_other_file(self):
        self.crate("a", {"LICENSE-MIT.txt": "x",
                         "src/lib.rs": "// See the COPYRIGHT file, LICENSE-APACHE or LICENSE-MIT."})
        self.text()


class TheFile(Made):
    def test_the_same_text_is_there_once_with_every_crate(self):
        self.crate("a", {"LICENSE": "one text\r\nin two lines\r\n"})
        self.crate("b", {"LICENSE": "one text\nin two lines"})
        text = self.text()
        self.assertEqual(text.count("one text\nin two lines"), 1)
        self.assertRegex(text, r"(?m)^a 1\.0\.0, b 1\.0\.0$")

    def test_the_same_each_time_and_no_folder_of_this_computer(self):
        self.crate("a", {"LICENSE": "of a"})
        self.crate("b", {"LICENSE": "of b"})
        first = self.text()
        self.packages.reverse()
        self.assertEqual(first, self.text())
        self.assertNotIn(str(self.root), first)


if __name__ == "__main__":
    unittest.main()
