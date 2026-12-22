"""Tests of tools/ci/win7_imports.py (CI's windows-7 job), standard library only:

    python3 -m unittest discover -s tools/ci/tests

Its list's rows, the check's verdicts, the documentation's version texts, and its PE reader:
against programs made here, and against LLVM's reader (llvm-readobj --coff-imports) on Windows'
own programs, 64-bit and 32-bit, where LLVM is installed (GitHub's Windows runners). Ported from
Mister Download Manager's tests of the same check.
"""

from __future__ import annotations

import contextlib
import io
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import win7_imports as imports  # noqa: E402


def pe(os_version=(6, 0), subsystem=(6, 0), wide=True, extra=b""):
    """A minimal PE file's bytes (headers only: no sections, no imports), asking for these
    operating system and subsystem versions, followed by `extra`."""
    lfanew = 0x40
    optional_size = 240 if wide else 224
    data = bytearray(lfanew + 24 + optional_size)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, lfanew)
    data[lfanew : lfanew + 4] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, lfanew + 4, 0x8664 if wide else 0x14C, 0, 0, 0, 0,
                     optional_size, 0x22)
    opt = lfanew + 24
    struct.pack_into("<H", data, opt, 0x20B if wide else 0x10B)
    struct.pack_into("<HH", data, opt + 40, *os_version)
    struct.pack_into("<HH", data, opt + 48, *subsystem)
    return bytes(data) + extra


class TheList(unittest.TestCase):
    def test_every_row_is_well_formed_and_windows_7s(self):
        known = imports.load_list()
        self.assertGreater(len(known), 100)
        for (dll, fn), (version, text, source) in known.items():
            self.assertEqual(dll, dll.lower())
            self.assertTrue(dll.endswith(".dll"), dll)
            self.assertTrue(source.strip(), f"{dll}!{fn} says where its version comes from")
            # The list is of Windows 7's functions: a newer one is looked up at run time instead,
            # never imported, so it has no row (the check would refuse it anyway).
            self.assertLessEqual(version[:2], imports.WIN7, f"{dll}!{fn} needs Windows {text}")

    def test_every_dll_of_a_function_has_its_own_row(self):
        known = imports.load_list()
        for dll, fn in known:
            self.assertIn((dll, "*"), known, f"{dll} has functions but no row of its own")

    def test_rows_are_sorted(self):
        # One place for each row, so two pull requests adding rows merge without a fight.
        rows = [line.split("\t")[:2] for line in Path(imports.LIST).read_text(encoding="utf-8")
                .splitlines() if line and not line.startswith("#")]
        self.assertEqual(rows, sorted(rows, key=lambda r: (r[0], r[1] != "*", r[1])))


class TheCheck(unittest.TestCase):
    def setUp(self):
        self.known = {
            ("kernel32.dll", "*"): ((5, 0), "5.0", "test"),
            ("kernel32.dll", "CreateFileW"): ((5, 0), "5.0", "test"),
            ("kernel32.dll", "GetSystemTimePreciseAsFileTime"): ((6, 2), "6.2", "test"),
            ("combase.dll", "*"): ((6, 2), "6.2", "test"),
            ("combase.dll", "CoTaskMemFree"): ((5, 0), "5.0", "test"),
        }

    def verdicts(self, imported, data=None):
        real = imports.read_imports, imports.read_file
        imports.read_imports = lambda path: imported
        imports.read_file = lambda path: pe() if data is None else data
        try:
            return [(name, why) for _, name, why in imports.check(["x.exe"], self.known)]
        finally:
            imports.read_imports, imports.read_file = real

    def test_windows_7s_functions_pass(self):
        # A DLL's name in any case: Windows' loader doesn't mind, nor does the list.
        self.assertEqual(self.verdicts([("KERNEL32.dll", "CreateFileW", False)]), [])

    def test_a_newer_function_fails(self):
        (name, why), = self.verdicts([("kernel32.dll", "GetSystemTimePreciseAsFileTime", False)])
        self.assertIn("6.2", why)

    def test_a_function_of_a_newer_dll_fails(self):
        # combase.dll's CoTaskMemFree is documented as Windows 2000's, but combase.dll is
        # Windows 8's: ole32.dll has it on Windows 7.
        (name, why), = self.verdicts([("combase.dll", "CoTaskMemFree", False)])
        self.assertIn("combase.dll is new", why)

    def test_an_unknown_function_or_dll_fails(self):
        got = self.verdicts([("kernel32.dll", "Unheard", False), ("shcore.dll", "X", True)])
        self.assertEqual(len(got), 2)
        self.assertIn("not in tools/ci/win7-imports.tsv", got[0][1])
        self.assertIn("(delay-loaded)", got[1][0])
        self.assertIn("shcore.dll isn't in", got[1][1])

    def test_a_delay_loaded_newer_function_fails_too(self):
        got = self.verdicts([("kernel32.dll", "GetSystemTimePreciseAsFileTime", True)])
        self.assertEqual(len(got), 1)
        self.assertIn("(delay-loaded)", got[0][0])

    def test_a_header_asking_for_newer_windows_fails(self):
        for wide in (True, False):
            # MSVC's own defaults (6.0) and older pass.
            for ok in ((6, 0), (6, 1), (5, 2)):
                self.assertEqual(self.verdicts([], pe(ok, ok, wide)), [], ok)
            got = self.verdicts([], pe((10, 0), (6, 0), wide))
            self.assertEqual(len(got), 1, got)
            self.assertIn("operating system version 10.0", got[0][0])
            got = self.verdicts([], pe((6, 0), (6, 2), wide))
            self.assertEqual(len(got), 1, got)
            self.assertIn("subsystem version 6.2", got[0][0])

    def test_windows_8s_random_numbers_by_name_fail(self):
        for name in ("ProcessPrng", "bcryptprimitives"):
            for encoding in ("ascii", "utf-16-le"):
                got = self.verdicts([], pe(extra=b"..." + name.encode(encoding) + b"\0"))
                self.assertEqual(len(got), 1, (name, encoding))
                self.assertIn(name, got[0][0])
        # Windows 7's own: RtlGenRandom (SystemFunction036), BCryptGenRandom.
        self.assertEqual(self.verdicts([], pe(extra=b"BCryptGenRandom\0SystemFunction036")), [])


class TheDocsVersions(unittest.TestCase):
    def test_minimum_clients(self):
        for text, want in [
            ("Windows 2000 Professional [desktop apps only]", "5.0"),
            ("Windows XP [desktop apps \\| UWP apps]", "5.1"),
            ("Windows\u00a0Vista [desktop apps \\| UWP apps]", "6.0"),
            ("Windows 7 [desktop apps only]", "6.1"),
            ("Windows 8 [desktop apps \\| UWP apps]", "6.2"),
            ("Windows 8.1 [desktop apps only]", "6.3"),
            ("Windows 10, version 1607 [desktop apps only]", "10.0.14393"),
            ("Windows 10 [desktop apps only]", "10.0"),
            ("Windows 11 [desktop apps only]", "10.0.22000"),
        ]:
            self.assertEqual(imports.client_version(text), want, text)

    def test_no_windows_named(self):
        self.assertIsNone(imports.client_version("None supported"))


def program(imported=(), delayed=(), wide=True):
    """A PE file's bytes with one section holding an import table and a delay-load table:
    `imported` and `delayed` are [(dll, [function name, or ordinal as an int])]."""
    base, size = 0x1000, 8 if wide else 4
    flag = 1 << 63 if wide else 1 << 31
    blob = bytearray()

    def alloc(n):
        at = len(blob)
        blob.extend(b"\0" * n)
        return at

    def cstring(text):
        at = alloc(len(text) + 1)
        blob[at : at + len(text)] = text.encode("ascii")
        return at

    def thunks(names):
        table = alloc(size * (len(names) + 1))
        for i, name in enumerate(names):
            if isinstance(name, int):
                value = flag | name
            else:
                value = base + cstring("hh" + name)  # a hint's two bytes, then the name
            struct.pack_into("<Q" if wide else "<I", blob, table + size * i, value)
        return table

    imp = alloc(20 * (len(imported) + 1))
    dly = alloc(32 * (len(delayed) + 1))
    for i, (dll, names) in enumerate(imported):
        table, name = thunks(names), cstring(dll)
        struct.pack_into("<IIIII", blob, imp + 20 * i, base + table, 0, 0, base + name, base + table)
    for i, (dll, names) in enumerate(delayed):
        table, name = thunks(names), cstring(dll)
        # Attributes 1: the table holds addresses relative to the image, as MSVC writes them.
        struct.pack_into("<IIIIIIII", blob, dly + 32 * i, 1, base + name, 0, 0, base + table, 0, 0, 0)

    head = bytearray(pe(wide=wide))
    lfanew = 0x40
    struct.pack_into("<H", head, lfanew + 6, 1)  # one section
    opt = lfanew + 24
    dirs = opt + (112 if wide else 96)
    if imported:
        struct.pack_into("<II", head, dirs + 8 * 1, base + imp, 20 * (len(imported) + 1))
    if delayed:
        struct.pack_into("<II", head, dirs + 8 * 13, base + dly, 32 * (len(delayed) + 1))
    raw = 0x400
    section = struct.pack("<8sIIIIIIHHI", b".idata", len(blob), base, len(blob), raw, 0, 0, 0, 0,
                          0xC0000040)
    head += section
    return bytes(head) + b"\0" * (raw - len(head)) + bytes(blob)


class TheReaderOnProgramsMadeHere(unittest.TestCase):
    def read(self, data):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "x.exe")
            with open(path, "wb") as f:
                f.write(data)
            return imports.read_imports(path)

    def test_imports_and_delay_loads_64_and_32_bit(self):
        for wide in (True, False):
            got = self.read(program(
                [("KERNEL32.dll", ["CreateFileW", "WaitOnAddress"]), ("ole32.dll", [6])],
                [("combase.dll", ["CoTaskMemFree"])], wide))
            self.assertEqual(got, [
                ("KERNEL32.dll", "CreateFileW", False),
                ("KERNEL32.dll", "WaitOnAddress", False),
                ("ole32.dll", "#6", False),
                ("combase.dll", "CoTaskMemFree", True),
            ], wide)

    def test_no_tables(self):
        self.assertEqual(self.read(program()), [])

    def test_not_a_program(self):
        with self.assertRaises(ValueError):
            self.read(b"#!/bin/sh\n")

    def test_an_old_style_delay_table_is_refused(self):
        # VC6's delay tables hold addresses, not offsets: read as offsets they would name
        # anything, so the reader stops instead of guessing.
        data = bytearray(program([], [("x.dll", ["F"])]))
        attrs = 0x400 + 20  # the delay table's first entry: the section's start, past the imports' end
        self.assertEqual(struct.unpack_from("<I", data, attrs)[0], 1)
        struct.pack_into("<I", data, attrs, 0)
        with self.assertRaises(ValueError):
            self.read(bytes(data))

    def test_a_table_outside_every_section_is_an_error(self):
        data = bytearray(program([("kernel32.dll", ["CreateFileW"])]))
        dirs = 0x40 + 24 + 112
        struct.pack_into("<I", data, dirs + 8, 0x9000)  # the import table moved off the map
        with self.assertRaises(ValueError):
            self.read(bytes(data))

    def test_the_check_reads_the_file_itself(self):
        known = {("kernel32.dll", "*"): ((5, 0), "5.0", "t"),
                 ("kernel32.dll", "CreateFileW"): ((5, 0), "5.0", "t")}
        with tempfile.TemporaryDirectory() as d:
            ok, bad = os.path.join(d, "ok.exe"), os.path.join(d, "bad.dll")
            with open(ok, "wb") as f:
                f.write(program([("kernel32.dll", ["CreateFileW"])]))
            with open(bad, "wb") as f:
                f.write(program([], [("kernel32.dll", ["WaitOnAddress"])], wide=False))
            got = imports.check(imports.programs([d]), known)
        self.assertEqual([(os.path.basename(p), n) for p, n, _ in got],
                         [("bad.dll", "kernel32.dll!WaitOnAddress (delay-loaded)")])


class TheFolders(unittest.TestCase):
    def test_a_folder_is_its_programs_and_libraries(self):
        with tempfile.TemporaryDirectory() as d:
            for name in ("b.exe", "a.DLL", "c.pdb", "d.d"):
                Path(d, name).write_bytes(b"")
            os.mkdir(os.path.join(d, "deps.exe"))  # a folder, never a program
            got = [os.path.basename(p) for p in imports.programs([d])]
        self.assertEqual(got, ["a.DLL", "b.exe"])

    def test_a_folder_without_any_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(ValueError):
                imports.programs([d])

    def test_deep_is_the_folders_below_too_each_file_once(self):
        with tempfile.TemporaryDirectory() as d:
            Path(d, "build", "t", "out").mkdir(parents=True)
            Path(d, "empty").mkdir()
            Path(d, "app.exe").write_bytes(b"")
            os.link(Path(d, "app.exe"), Path(d, "build", "t", "out", "app.exe"))
            Path(d, "build", "t", "out", "tests-1.exe").write_bytes(b"")
            Path(d, "build", "t", "out", "tests-1.pdb").write_bytes(b"")
            got = [Path(p).relative_to(d).as_posix() for p in imports.programs([d], deep=True)]
            self.assertEqual(got, ["app.exe", "build/t/out/tests-1.exe"])
            self.assertEqual(imports.programs([d]), [os.path.join(d, "app.exe")])
            with self.assertRaises(ValueError):
                imports.programs([os.path.join(d, "empty")], deep=True)

    def test_a_file_is_itself(self):
        self.assertEqual(imports.programs(["x.exe"]), ["x.exe"])


class TheCommand(unittest.TestCase):
    def test_check_says_pass_or_fail_by_its_exit_code(self):
        with tempfile.TemporaryDirectory() as d:
            ok, bad = os.path.join(d, "ok.exe"), os.path.join(d, "bad.exe")
            Path(ok).write_bytes(program([("kernel32.dll", ["CreateFileW"])]))
            Path(bad).write_bytes(program([("api-ms-win-core-synch-l1-2-0.dll", ["WaitOnAddress"])]))
            run = lambda *a: subprocess.run(  # noqa: E731
                [sys.executable, "-I", imports.__file__, *a], capture_output=True, text=True)
            passed, failed = run("check", ok), run("check", bad)
        self.assertEqual(passed.returncode, 0, passed.stdout + passed.stderr)
        self.assertEqual(failed.returncode, 1, failed.stdout + failed.stderr)
        self.assertIn("bad.exe: api-ms-win-core-synch-l1-2-0.dll!WaitOnAddress", failed.stdout)

    def test_an_import_only_a_debug_build_has_fails_the_deep_check(self):
        # What CI missed (#107): a release program without an import only the debug one has.
        with tempfile.TemporaryDirectory() as d:
            for build, names in (("release", ["CreateFileW"]), ("debug", ["CreateFileW", "NoRow"])):
                out = Path(d, build, "build", "app", "out")
                out.mkdir(parents=True)
                Path(out, "app.exe").write_bytes(program([("kernel32.dll", names)]))
                Path(out, "app-0123456789abcdef.exe").write_bytes(
                    program([("kernel32.dll", ["CreateFileW"])]))
            run = lambda *a: subprocess.run(  # noqa: E731
                [sys.executable, "-I", imports.__file__, "check", *a], capture_output=True, text=True)
            release = run("--deep", os.path.join(d, "release"))
            debug = run("--deep", os.path.join(d, "debug"))
            nothing = run("--deep")
        self.assertEqual(release.returncode, 0, release.stdout + release.stderr)
        self.assertEqual(debug.returncode, 1, debug.stdout + debug.stderr)
        self.assertIn("app.exe: kernel32.dll!NoRow: not in tools/ci/win7-imports.tsv", debug.stdout)
        self.assertEqual(nothing.returncode, 2, nothing.stdout + nothing.stderr)

    def test_deep_without_a_test_program_fails(self):
        # What CI couldn't see (#107): a cargo that puts the tests' programs somewhere else.
        good = program([("kernel32.dll", ["CreateFileW"])])
        run = lambda *a: subprocess.run(  # noqa: E731
            [sys.executable, "-I", imports.__file__, "check", *a], capture_output=True, text=True)
        with tempfile.TemporaryDirectory() as d:
            out = Path(d, "build", "mcl-app", "fd6a21ec54c2814c", "out")
            out.mkdir(parents=True)
            Path(d, "mistercleaner.exe").write_bytes(good)
            app_only, flat = run("--deep", d), run(d)
            # Neither a build script nor a library is a test, though cargo gives them the suffix.
            Path(out, "build_script_build-81adb25dd4d0942a.exe").write_bytes(good)
            Path(out, "macros-81adb25dd4d0942a.dll").write_bytes(good)
            still_none = run("--deep", d)
            Path(out, "mcl_app-c3a8ef15fc5ca218.exe").write_bytes(good)
            with_a_test = run("--deep", d)
        for got in (app_only, still_none):
            self.assertEqual(got.returncode, 1, got.stdout + got.stderr)
            self.assertIn("no test program", got.stdout)
        self.assertEqual(flat.returncode, 0, flat.stdout + flat.stderr)
        self.assertEqual(with_a_test.returncode, 0, with_a_test.stdout + with_a_test.stderr)

    def test_no_command_is_usage(self):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(imports.main(["win7_imports.py"]), 2)
        self.assertIn("win7_imports.py check", out.getvalue())


def readobj():
    """LLVM's llvm-readobj, if installed."""
    found = shutil.which("llvm-readobj")
    if found:
        return found
    default = r"C:\Program Files\LLVM\bin\llvm-readobj.exe"
    return default if os.path.exists(default) else None


@unittest.skipUnless(os.name == "nt" and readobj(), "needs Windows and LLVM's llvm-readobj")
class TheReaderAsLlvmReadsIt(unittest.TestCase):
    def llvm(self, path):
        out = subprocess.run([readobj(), "--coff-imports", path], check=True,
                             capture_output=True, text=True).stdout
        got, dll, delayed = [], None, False
        for raw in out.splitlines():
            line = raw.strip()
            # A table's block starts at the line's start; a delay table's entries are nested
            # "Import {" blocks.
            if raw.startswith("Import {"):
                delayed = False
            elif raw.startswith("DelayImport {"):
                delayed = True
            elif line.startswith("Name: "):
                dll = line[6:]
            elif line.startswith("Symbol: "):
                m = re.match(r"Symbol: (\S*) \((\d+)\)", line)
                name = m.group(1) if m and m.group(1) else f"#{m.group(2)}" if m else line[8:]
                got.append((dll, name, delayed))
        return got

    def test_windows_own_programs(self):
        root = os.environ.get("SystemRoot", r"C:\Windows")
        found = [os.path.join(root, "System32", n) for n in ("notepad.exe", "cmd.exe")]
        found += [os.path.join(root, "SysWOW64", n) for n in ("cmd.exe",)]
        found = [p for p in found if os.path.exists(p)]
        self.assertTrue(found)
        for path in found:
            # Copied first: System32 is redirected for a 32-bit Python, and LLVM reads the copy.
            with tempfile.TemporaryDirectory() as d:
                copy = os.path.join(d, os.path.basename(path))
                shutil.copy(path, copy)
                mine = imports.read_imports(copy)
                self.assertTrue(mine, path)
                self.assertEqual(sorted(mine), sorted(self.llvm(copy)), path)


class TheSuggestions(unittest.TestCase):
    """`win7_imports.py docs`: the rows a new import needs, from the docs' index."""

    def suggest(self, imported, index, known=None):
        real = imports.read_imports
        imports.read_imports = lambda path: imported
        try:
            return imports.suggest(index, known or {}, ["x.exe"])
        finally:
            imports.read_imports = real

    def test_a_documented_function_and_its_new_dll(self):
        index = {("shcore.dll", "GetDpiForMonitor"): ("6.3", "docs/x.md", "Windows 8.1")}
        self.assertEqual(self.suggest([("SHCORE.dll", "GetDpiForMonitor", False)], index), [
            "shcore.dll\t*\t?\tthe DLL: the first Windows that has it",
            "shcore.dll\tGetDpiForMonitor\t6.3\tdocs: docs/x.md (Windows 8.1)",
        ])

    def test_found_without_its_a_or_w_ending(self):
        index = {("", "MessageBox"): ("5.0", "docs/m.md", "Windows 2000")}
        known = {("user32.dll", "*"): ((5, 0), "5.0", "t")}
        got = self.suggest([("user32.dll", "MessageBoxW", False)], index, known)
        self.assertEqual(got, ["user32.dll\tMessageBoxW\t5.0\tdocs: docs/m.md (Windows 2000)"])

    def test_listed_or_undocumented(self):
        known = {("user32.dll", "*"): ((5, 0), "5.0", "t"), ("user32.dll", "A"): ((5, 0), "5.0", "t")}
        got = self.suggest([("user32.dll", "A", False), ("user32.dll", "B", False)], {}, known)
        self.assertEqual(got, ["user32.dll\tB\t?\tnot documented"])
