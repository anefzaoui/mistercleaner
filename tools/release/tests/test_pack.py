"""Tests of tools/release/pack.py, on a made-up repository and program, standard library only:

    python -I -m unittest discover -s tools/release/tests
"""

from __future__ import annotations

import hashlib
import re
import struct
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import pack

COMMIT = "0123456789abcdef0123456789abcdef01234567"
VERSION = "0.1.0-pre.1"
README = """Mister Cleaner {version}, {bits}-bit
Built from {commit}
""" + "\n".join([pack.ONLY_LOOKS, *pack.NOT_YET.values()]) + """

What works:
- Options.

What only reads and shows:
- Custom Clean.
- Tools: Startup,
  Uninstall. Text.
- Debloat: Apps.

What is empty, or only drawn: its buttons do nothing.
- Registry.
- Tools: Drive Wiper.

KNOWN LIMITS
""" + pack.DATABASES_STAY + "\n"
NAV = '''
    pub fn id(self) { match self { Section::Registry => "registry", } }
    pub fn label(self) -> &'static str {
        match self {
            Section::Custom => "Custom Clean",
            Section::Registry => "Registry",
            Section::Tools => "Tools",
            Section::Debloat => "Debloat",
            Section::Options => "Options",
        }
    }
            Section::Tools => TOOLS,
            Section::Debloat => DEBLOAT,
            _ => &[],
pub const DEBLOAT: &[Page] = &[
    p("apps", "Apps"),
];
pub const TOOLS: &[Page] = &[
    p("startup", "Startup"),
    p("uninstall", "Uninstall"),
    p("wiper", "Drive Wiper"),
];
'''


def program(machine=0x8664, version=VERSION, rest=b"", commit=COMMIT) -> bytes:
    """A file with the parts of a Windows program that are read."""
    head = b"MZ".ljust(0x3C, b"\0") + struct.pack("<I", 0x40) + b"PE\0\0" + struct.pack("<H", machine)
    said = "ProductVersion\0".encode("utf-16-le") + b"\0\0" + (version + "\0").encode("utf-16-le")
    return head + bytes(20) + said + b"not recorded" + commit.encode() + rest


def abilities(on=()) -> str:
    names = [*pack.NOT_YET, *pack.HOW_FAR]
    return "".join(f"/// An act.\npub const {a}: bool = {str(a in on).lower()};\n" for a in names)


def works(readme: str, page: str) -> str:
    """The read-me with this page under "What works:" and not where it was."""
    was = {
        "Custom Clean": "- Custom Clean.\n",
        "Registry": "- Registry.\n",
        "Tools: Startup": "Startup,\n  ",
        "Tools: Uninstall": ",\n  Uninstall",
        "Debloat: Apps": "- Debloat: Apps.\n",
        "Tools: Drive Wiper": "- Tools: Drive Wiper.\n",
    }[page]
    assert readme.count(was) == 1, page
    return readme.replace(was, "").replace("What works:\n", f"What works:\n- {page}.\n")


class Packing(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root, self.lists, self.out = (Path(tmp.name) / n for n in ("repo", "lists", "out"))
        for name, text in {
            "repo/LICENSE": "GPL\n",
            "repo/ATTRIBUTION.md": "| What | Author |\n",
            "repo/tools/release/README.txt": README,
            f"repo/{pack.NAV}": NAV,
            f"repo/{pack.ABILITIES}": abilities(),
            f"repo/{pack.THIS_COPY}": f"version {VERSION}\n",
            "repo/crates/cleaners/data/bleachbit/COPYING": "GPL of BleachBit\n",
            "repo/crates/cleaners/data/cleanerml/COPYING": "GPL of CleanerML\n",
            "repo/crates/cleaners/data/winapp2/License.md": "CC BY-SA\n",
            "repo/crates/cleaners/data/SHA256SUMS": "0 bleachbit/x.xml\n",
            "repo/crates/debloat/data/store-apps.tsv": "a table\n",
            "repo/crates/debloat/data/Win11Debloat-LICENSE": "MIT of Win11Debloat\n",
            "repo/crates/debloat/data/WSL-LICENSE": "MIT of WSL\n",
            "lists/THIRD-PARTY.txt": "crates\n",
            "lists/RUST-STANDARD-LIBRARY.html": "<p>std\n",
        }.items():
            path = Path(tmp.name) / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, newline="\n")
        self.exe = Path(tmp.name) / "mistercleaner.exe"
        self.exe.write_bytes(program())

    def pack(self, arch="x64", ours=None):
        return pack.pack(self.exe, arch, VERSION, COMMIT, self.lists, self.out, self.root, ours or {})

    def stops(self, *words, **options):
        with self.assertRaises(pack.Stop) as stopped:
            self.pack(**options)
        for word in words:
            self.assertIn(word, str(stopped.exception))
        self.assertEqual(list(self.out.glob("*")) if self.out.exists() else [], [], "something is left")

    def test_what_is_in_it(self):
        file = self.pack()
        self.assertEqual(file.name, "MisterCleaner-0.1.0-pre.1-x64.zip")
        folder = "MisterCleaner-0.1.0-pre.1-x64/"
        with zipfile.ZipFile(file) as z:
            self.assertEqual(sorted(z.namelist()), sorted(folder + n for n in (
                "mistercleaner.exe", "README.txt", "LICENSE.txt", "ATTRIBUTION.txt", "THIRD-PARTY.txt",
                "licences/BleachBit-COPYING.txt", "licences/CleanerML-COPYING.txt",
                "licences/Winapp2-License.txt", "licences/Win11Debloat-LICENSE.txt",
                "licences/WSL-LICENSE.txt", "licences/RUST-STANDARD-LIBRARY.html",
            )))
            self.assertEqual(z.read(folder + "mistercleaner.exe"), self.exe.read_bytes())
            readme = z.read(folder + "README.txt").decode()
            # Windows 7's Notepad shows a file without \r as one line.
            first = f"Mister Cleaner {VERSION}, 64-bit\r\nBuilt from {COMMIT}\r\n"
            self.assertTrue(readme.startswith(first), readme)

    def test_nothing_but_the_programs_own_files_goes_in(self):
        real = pack.texts
        extra = self.lists / "extra"
        extra.write_text("some text\n")
        for name in ("mistercleaner.pdb", "licences/MISTERCLEANER.PDB", "mcl-symbolicate.exe",
                     "mcl_symbolicate.txt", "licences/mcl-symbolicate.txt", "NOTES.txt", "data/x.txt",
                     "portable.txt", "licences/helper.exe", "licences/more/x.txt", "../README.txt"):
            with mock.patch.object(pack, "texts", lambda *a, name=name: real(*a) | {name: extra}):
                self.stops(name)
        self.pack()

    def test_the_symbols_beside_the_program_stay_there(self):
        """They hold the linker's command line, with the folders of the computer that built it."""
        for folder in (self.exe.parent, self.lists, self.root):
            (folder / "mistercleaner.pdb").write_bytes(b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0")
        with zipfile.ZipFile(self.pack()) as z:
            self.assertFalse([n for n in z.namelist() if n.lower().endswith(".pdb")])
            self.assertFalse([n for n in z.namelist() if pack.SYMBOLS in z.read(n)])

    def test_symbols_under_another_name_stop_it(self):
        (self.root / "LICENSE").write_bytes(b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0")
        self.stops("LICENSE.txt", "symbols")

    def test_another_program_of_ours_stops_it(self):
        self.exe = self.exe.rename(self.exe.with_name("mcl-symbolicate.exe"))
        self.stops("mcl-symbolicate.exe")

    def test_analyze_knows_a_copy_by_the_names_the_zip_has(self):
        """Analyze leaves a second copy of Mister Cleaner alone when its folder holds only these."""
        places = (pack.ROOT / "crates/app/src/own_places.rs").read_text("utf-8")
        known = re.findall(r'"([^"]+)"', places.split("others: &[")[1].split("]")[0])
        # `data` is what a portable copy makes itself; no zip brings one.
        self.assertEqual(sorted(known), sorted(pack.NAMES | {"data"}))
        self.assertNotIn("data", pack.NAMES)
        # And they are the names of a zip made of the real list of texts.
        with zipfile.ZipFile(self.pack()) as z:
            inside = {name.split("/")[1] for name in z.namelist()}
        self.assertEqual(inside, pack.NAMES)

    def test_text_that_isnt_plain_ascii_is_marked_for_notepad(self):
        (self.root / "LICENSE").write_text("Größe\n", encoding="utf-8")
        with zipfile.ZipFile(self.pack()) as z:
            text = z.read("MisterCleaner-0.1.0-pre.1-x64/LICENSE.txt")
        self.assertEqual(text, "\ufeffGröße\r\n".encode())

    def test_the_same_each_time(self):
        first = self.pack().read_bytes()
        self.assertEqual(first, self.pack().read_bytes())

    def test_a_missing_or_empty_text_stops_it(self):
        for name in ("LICENSE", "ATTRIBUTION.md", "crates/cleaners/data/winapp2/License.md",
                     "crates/cleaners/data/bleachbit/COPYING", "crates/debloat/data/WSL-LICENSE",
                     "crates/debloat/data/Win11Debloat-LICENSE"):
            path = self.root / name
            kept = path.read_bytes()
            path.write_bytes(b" \n")
            self.stops(path.name)
            path.unlink()
            self.stops(path.name)
            path.write_bytes(kept)
        (self.lists / "THIRD-PARTY.txt").unlink()
        self.stops("THIRD-PARTY.txt")

    def test_a_list_added_without_its_licence_stops_it(self):
        for made in ("cleaners/data/newlist/a.xml", "debloat/data/services.tsv", "registry/data/keys.txt",
                     "debloat/data/Other-LICENSE"):
            path = self.root / "crates" / made
            there = path.parent.exists()
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("text\n")
            self.stops("/".join(made.split("/")[:3]))
            path.unlink()
            if not there:
                path.parent.rmdir()
        self.pack()

    def test_what_the_app_builds_in_is_known(self):
        """The real app: each file it builds in is ours, or in a folder that is looked at for lists."""
        ours = ("crates/app/assets/", "crates/cleaners/kinds/")
        places = set()
        for file in (pack.ROOT / "crates").glob("*/src/**/*.rs"):
            text = file.read_text("utf-8")
            for path in re.findall(r'include_(?:str|bytes)!\(\s*(?:concat!\(\s*)?"([^"]+)"', text):
                full = (file.parent / path).resolve().relative_to(pack.ROOT).as_posix() + "/"
                # A test that reads the app's own source, or its list of crates.
                if path.endswith((".rs", "/Cargo.lock")):
                    continue
                places.add(full)
        self.assertGreater(len(places), 5)
        for place in places:
            self.assertTrue(place.startswith(ours) or re.match(r"crates/\w+/data/", place), place)
        self.assertTrue(pack.texts(pack.ROOT, self.lists))

    def test_a_program_of_the_other_kind_stops_it(self):
        self.stops("x86", arch="x86")
        self.exe.write_bytes(program(machine=0x014C))
        self.assertTrue(self.pack(arch="x86").name.endswith("-x86.zip"))

    def test_a_program_of_another_version_stops_it(self):
        self.exe.write_bytes(program(version="0.1.0"))
        self.stops("0.1.0-pre.1")

    def test_a_program_that_doesnt_know_its_commit_stops_it(self):
        for commit in ("", COMMIT[:12], COMMIT[::-1]):
            self.exe.write_bytes(program(commit=commit))
            self.stops("commit")

    def test_a_folder_of_this_computer_stops_it(self):
        self.exe.write_bytes(program(rest=rb"D:\Work\mistercleaner\x.rs"))
        self.stops("the checkout", ours={"the checkout": [r"D:\Work\mistercleaner"]})

    def test_a_read_me_with_an_open_place_stops_it(self):
        (self.root / "tools/release/README.txt").write_text(README + "Tested on {todo}\n")
        self.stops("todo")
        file = pack.pack(self.exe, "x64", VERSION, COMMIT, self.lists, self.out, self.root, {}, draft=True)
        with zipfile.ZipFile(file) as z:
            readme = z.read("MisterCleaner-0.1.0-pre.1-x64/README.txt").decode()
        self.assertTrue(readme.startswith("A DRAFT"))

    def test_a_read_me_that_is_wrong_about_what_the_app_does_stops_it(self):
        source, readme = self.root / pack.ABILITIES, self.root / "tools/release/README.txt"
        for act, sentence in pack.NOT_YET.items():
            # The app does it, and the read-me says it doesn't.
            source.write_text(abilities([act]))
            self.stops(act)
            # The read-me is told so, but has no way back in it, or still says "only looks".
            page = ": ".join(filter(None, pack.PAGE_OF[act]))
            told = README.replace(sentence, "")
            # Its page is still listed as one that only shows, or is empty.
            readme.write_text(told.replace(pack.ONLY_LOOKS, "") + pack.UNDO)
            self.stops(page)
            told = works(told, page)
            readme.write_text(told.replace(pack.ONLY_LOOKS, ""))
            self.stops("undo")
            readme.write_text(told + pack.UNDO)
            self.stops("only looks")
            readme.write_text(told.replace(pack.ONLY_LOOKS, "") + pack.UNDO)
            self.pack().unlink()
            # The app doesn't do it, and the read-me leaves that out, or lists its page as one that works.
            source.write_text(abilities())
            readme.write_text(works(README, page))
            self.stops(page)
            readme.write_text(told)
            source.write_text(abilities())
            self.stops(act)
            readme.write_text(README)
        self.pack()

    def test_an_act_that_is_new_or_gone_stops_it(self):
        source = self.root / pack.ABILITIES
        source.write_text(abilities() + "pub const FORMAT_A_DRIVE: bool = false;\n")
        self.stops("FORMAT_A_DRIVE")
        source.write_text(abilities().replace("pub const CLEAN:", "pub const CLEANS:"))
        self.stops("CLEAN")

    def test_how_far_an_act_may_go_is_no_act(self):
        source = self.root / pack.ABILITIES
        for value in ("false", "true"):
            source.write_text(re.sub(r"(SETS_PROVEN: bool =) \w+", rf"\1 {value}", abilities()))
            self.pack().unlink()
        # A read-me that says the app cleans is still wrong: that takes the act itself.
        source.write_text(abilities().replace("SETS_PROVEN", "SETS"))
        self.stops("SETS_PROVEN")

    def test_a_read_me_says_that_databases_stay_while_they_do(self):
        source, readme = self.root / pack.ABILITIES, self.root / "tools/release/README.txt"
        told = README.replace(pack.DATABASES_STAY, "").replace(pack.NOT_YET["CLEAN"], "")
        told = works(told.replace(pack.ONLY_LOOKS, ""), "Custom Clean") + pack.UNDO
        source.write_text(abilities(["CLEAN"]))
        readme.write_text(told)
        self.stops("SETS_PROVEN")
        readme.write_text(told + pack.DATABASES_STAY.replace(" ", "\n  ", 1) + "\n")
        self.pack().unlink()
        # They no longer do, and it still says so.
        source.write_text(abilities(["CLEAN", "SETS_PROVEN"]))
        self.stops("SETS_PROVEN")
        readme.write_text(told)
        self.pack()

    def test_the_real_read_me_and_the_real_app_agree_on_what_it_does(self):
        readme = (pack.ROOT / "tools/release/README.txt").read_text("utf-8")
        pack.check_acts(readme, (pack.ROOT / pack.ABILITIES).read_text("utf-8"))

    def test_the_page_of_each_act_is_one_of_the_app(self):
        self.assertEqual(pack.PAGE_OF.keys(), pack.NOT_YET.keys())
        nav = (pack.ROOT / pack.NAV).read_text("utf-8")
        self.assertLessEqual(set(pack.PAGE_OF.values()), pack.pages_of(nav))

    def test_a_program_with_the_test_switches_stops_it(self):
        for switch in pack.SWITCHES:
            self.exe.write_bytes(program(rest=switch))
            self.stops(switch.decode())
            with self.assertRaisesRegex(pack.Stop, switch.decode()):
                pack.pack(self.exe, "x64", VERSION, COMMIT, self.lists, self.out, self.root, {}, True)
        # The names the app really looks for.
        code = "".join(
            (pack.ROOT / "crates/app/src" / f).read_text("utf-8")
            for f in ("cleaning/account.rs", "pages/custom.rs")
        )
        for switch in pack.SWITCHES:
            self.assertRegex(code, rf'(?:var_os|dev_switch)\("{switch.decode()}"\)')

    def test_texts_written_for_another_version_stop_it(self):
        readme, copy = self.root / "tools/release/README.txt", self.root / pack.THIS_COPY
        readme.write_text(README + "{where} {tested}\n")
        self.stops("where")
        copy.unlink()
        self.stops("isn't there")
        good = f"version {VERSION}\n\n[where]\nOn a page.\n\n[tested]\nTwo lines,\nof text.\n"
        copy.write_text(good.replace(VERSION, "0.1.0-pre.2"))
        self.stops("0.1.0-pre.2")
        for wrong, why in (
            (good.replace("[where]", "[were]"), "were"),
            (good.replace("On a page.\n", ""), "where"),
            (good.replace("On a page.", "On {a} page."), "{a}"),
            (good.replace(f"version {VERSION}", ""), "version"),
            (good.replace("[tested]", "[where]"), "where"),
        ):
            copy.write_text(wrong)
            self.stops(why)
        copy.write_text(good)
        with zipfile.ZipFile(self.pack()) as z:
            said = z.read(f"MisterCleaner-{VERSION}-x64/README.txt").decode()
        self.assertTrue(said.endswith("On a page. Two lines,\r\nof text.\r\n"), said)

    def test_the_account_s_name_in_the_texts_of_this_copy_stops_it(self):
        readme, copy = self.root / "tools/release/README.txt", self.root / pack.THIS_COPY
        readme.write_text(README + "{tested}\n")
        copy.write_text(f"version {VERSION}\n[tested]\nBy someone, on two machines.\n")
        with mock.patch.object(pack.private_paths, "account_names", lambda: ["Someone"]):
            self.stops("the account's name")
        with mock.patch.object(pack.private_paths, "account_names", lambda: ["some"]):
            self.pack()

    def test_a_zip_that_reads_back_otherwise_stops_it(self):
        write = zipfile.ZipFile.writestr

        def other(z, info, content, **options):
            write(z, info, content + b"x" if info.filename.endswith("LICENSE.txt") else content, **options)

        with mock.patch.object(zipfile.ZipFile, "writestr", other):
            self.stops("read again")
        self.pack()

    def test_a_draft_goes_without_the_texts_of_this_copy(self):
        (self.root / "tools/release/README.txt").write_text(README + "{where}\n")
        (self.root / pack.THIS_COPY).unlink()
        pack.pack(self.exe, "x64", VERSION, COMMIT, self.lists, self.out, self.root, {}, True)

    def test_a_read_me_that_leaves_out_or_invents_a_page_stops_it(self):
        nav, readme = self.root / pack.NAV, self.root / "tools/release/README.txt"
        nav.write_text(NAV.replace('"Drive Wiper"),', '"Drive Wiper"),\n    p("new", "New Page"),'))
        self.stops("Tools: New Page")
        nav.write_text(NAV)
        readme.write_text(README + "- Tools: Nothing.\n")
        self.stops("Tools: Nothing")
        readme.write_text(README + "- Registry. Named twice.\n")
        self.stops("Registry")

    def test_the_real_read_me_names_every_page_of_the_app(self):
        readme = (pack.ROOT / "tools/release/README.txt").read_text("utf-8")
        nav = (pack.ROOT / pack.NAV).read_text("utf-8")
        self.assertGreater(len(pack.pages_of(nav)), 40)
        pack.check_pages(readme, nav)

    def test_a_program_built_as_a_draft_stops_it(self):
        self.exe.write_bytes(program(commit=COMMIT + ", a draft"))
        self.stops("a draft")
        # The words the build script really puts there.
        script = (pack.ROOT / "tools/release/build-zip.ps1").read_text("utf-8")
        self.assertIn(f'"$commit{pack.DRAFT}"', script)
        pack.pack(self.exe, "x64", VERSION, COMMIT, self.lists, self.out, self.root, {}, draft=True)

    def test_a_text_changes_only_in_its_line_ends(self):
        text = pack.for_notepad("a\n\x0cb\x0b\r\nc\rd\n\n")
        self.assertEqual(text, b"a\r\n\x0cb\x0b\r\nc\r\nd\r\n")

    def test_the_sums_are_of_every_zip_there(self):
        first = self.pack()
        self.exe.write_bytes(program(machine=0x014C))
        second = self.pack(arch="x86")
        lines = pack.sums(self.out).read_text().splitlines()
        self.assertEqual(lines, [
            f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}" for f in (first, second)
        ])


if __name__ == "__main__":
    unittest.main()
