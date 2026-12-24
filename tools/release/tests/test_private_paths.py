"""Tests of tools/release/private_paths.py, on made-up files, standard library only:

    python -I -m unittest discover -s tools/release/tests
"""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import private_paths as pp

OURS = {
    "the user's folder": [r"C:\Users\Someone"],
    "the computer's name": ["SOMEONES-PC"],
    "the checkout": [r"D:\My Work\mistercleaner"],
}


def kinds(data: bytes, ours=OURS):
    return [kind for kind, _ in pp.found(data, ours)]


class Found(unittest.TestCase):
    def test_a_clean_file_has_none(self):
        self.assertEqual(kinds(b"MZ cargo\\registry\\src\\x.rs mcl\\crates\\app\\src\\main.rs"), [])

    def test_each_kind_planted(self):
        for text, kind in (
            (r"C:\Users\Someone\.cargo\registry\x.rs", "the user's folder"),
            ("built on SOMEONES-PC.", "the computer's name"),
            (r"D:\My Work\mistercleaner\crates\app\src\lib.rs", "the checkout"),
        ):
            self.assertIn(kind, kinds(b"\0\1" + text.encode() + b"\0"), text)

    def test_however_it_is_written(self):
        path = r"D:\My Work\mistercleaner\x"
        for text in (path.replace("\\", "/"), path.replace("\\", "\\\\"), path.upper(), path.lower(),
                     path.replace("\\", "/").replace(" ", "%20")):
            self.assertIn("the checkout", kinds(text.encode()), text)
            self.assertIn("the checkout", kinds(b"\0" + text.encode("utf-16-le")), text)

    def test_a_folder_of_any_other_user(self):
        for text in (r"C:\Users\Someone\.cargo\x", "/c/Users/someone/x", "E:/users/someone/x"):
            self.assertIn("a user's folder", kinds(text.encode(), {}), text)
            self.assertIn("a user's folder", kinds(text.encode("utf-16-le"), {}), text)

    def test_a_folder_of_a_user_on_another_computer(self):
        box = "\\\\box"
        for text in (box + r"\Users\someone\x", box + r"\C$\Users\someone\x",
                     (box + r"\Users\someone").replace("\\", "\\\\")):
            self.assertIn("a user's folder", kinds(text.encode(), {}), text)
            self.assertIn("a user's folder", kinds(text.encode("utf-16-le"), {}), text)
        for text in ("https://example.com/users/someone", box + r"\Users\Public\x", box + r"\tools\x"):
            self.assertEqual(kinds(text.encode(), {}), [], text)

    def test_the_account_s_name_is_a_word(self):
        for name in pp.account_names():
            self.assertTrue(name)
        words = {"the account's name": ["Someone"]}
        self.assertEqual(pp.found(b"by someone, here", {}, words=words), [("the account's name", 3)])
        self.assertEqual(pp.found(b"someones", {}, words=words), [])

    def test_a_user_with_a_name_in_any_letters(self):
        text = "C:\\Users" + "\\\u00c9lodie\\x"
        for data in (text.encode(), text.encode("cp1252"), text.encode("utf-16-le")):
            self.assertIn("a user's folder", kinds(data, {}), data)

    def test_one_that_a_list_we_ship_names_itself(self):
        # A comment in a public list that is built in unchanged, of its author's own PC.
        shipped = rb"<!-- C:\Users\Someone\AppData\Roaming\X -->"
        known = pp.named_in(shipped)
        self.assertEqual(pp.found(b"\0" + shipped, {}, known), [])
        self.assertNotEqual(pp.found(rb"C:\Users\Someone\.cargo\x", {}, known), [])
        # This computer's own is never let through.
        self.assertNotEqual(pp.found(shipped, OURS, known), [])

    def test_windows_own_folders_and_a_pattern_are_no_ones(self):
        for name in (r"Public\Desktop", r"Default\x", "<name>", "%s", "\0", "*"):
            text = r"C:\Users" + "\\" + name
            self.assertEqual(kinds(text.encode()), [], text)

    def test_a_computer_s_name_anywhere_a_short_one_as_a_word(self):
        # A program's texts stand side by side, with nothing between them.
        self.assertIn("the computer's name", kinds(b"not foundSOMEONES-PCerror"))
        self.assertIn("the computer's name", kinds(b"\\\\someones-pc\\share"))
        short = {"the computer's name": ["PC1"]}
        self.assertEqual(kinds(b"UPC12", short), [])
        self.assertIn("the computer's name", kinds(b"on PC1.", short))

    def test_where_it_is(self):
        self.assertEqual(pp.found(b"0123SOMEONES-PC", OURS), [("the computer's name", 4)])


class TheRun(unittest.TestCase):
    def run_on(self, *contents: bytes):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            for n, data in enumerate(contents):
                (folder / f"{n}.bin").write_bytes(data)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = pp.check([folder], OURS)
            return code, out.getvalue()

    def test_a_planted_one_fails_and_isnt_printed(self):
        code, said = self.run_on(b"fine", rb"x C:\Users\Someone\secret.rs x")
        self.assertEqual(code, 1)
        self.assertIn("1.bin", said)
        self.assertIn("the user's folder", said)
        for private in ("Someone", "secret"):
            self.assertNotIn(private, said)

    def test_clean_files_pass(self):
        self.assertEqual(self.run_on(b"fine", b"fine too")[0], 0)

    def test_no_file_at_all_is_no_pass(self):
        self.assertEqual(self.run_on()[0], 1)

    def test_a_build_folder_elsewhere_is_known_too(self):
        there = {"CARGO_TARGET_DIR": r"E:\builds\x", "CARGO_HOME": r"E:\cargo", "RUSTUP_HOME": r"E:\rustup"}
        with unittest.mock.patch.dict("os.environ", there):
            ours = pp.of_this_computer()
        self.assertEqual(kinds(rb"E:\builds\x\release\out\a.rs", ours), ["a build folder"])
        self.assertEqual(kinds(rb"E:\cargo\registry\a.rs", ours), ["a build folder"])
        self.assertEqual(kinds(rb"E:\rustup\toolchains\a.rs", ours), ["a build folder"])

    def test_this_computer_is_known(self):
        ours = pp.of_this_computer()
        self.assertLessEqual(set(OURS), set(ours))
        for kind, names in ours.items():
            self.assertTrue(names and all(len(n) >= 3 for n in names), kind)


if __name__ == "__main__":
    unittest.main()
