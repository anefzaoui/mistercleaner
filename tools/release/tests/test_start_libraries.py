"""Tests of tools/release/start_libraries.py, on made-up programs, standard library only:

    python -I -m unittest discover -s tools/release/tests
"""

from __future__ import annotations

import contextlib
import io
import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import start_libraries as sl


def program(
    names: list[str] | dict[str, list[str | int]],
    wide: bool = True,
    flag: int | None = 0x800,
    gives: dict[str, str | None] | None = None,
    later: str | None = None,
) -> bytes:
    """A program's headers, an import table with these names (and functions), the load flag (none: a
    table that ends before it), the functions it gives (to whom it passes each on) and two first uses
    (see `first_uses`), in one section."""
    size = 240 if wide else 224
    section, there = 0x1000, 0x400
    functions = names if isinstance(names, dict) else {n: [] for n in names}
    rows, texts = b"", b""
    first = section + 20 * (len(names) + 1)
    form, high = ("<Q", 63) if wide else ("<I", 31)
    for n, asked in functions.items():
        entries = b""
        for f in asked:
            if isinstance(f, str):
                entries += struct.pack(form, first + len(texts))
                texts += bytes(2) + f.encode() + b"\0"
            else:
                entries += struct.pack(form, 1 << high | f)
        rows += struct.pack("<III", first + len(texts), 0, 0)
        texts += entries + struct.pack(form, 0)
        rows += struct.pack("<II", first + len(texts), 0)
        texts += n.encode() + b"\0"
    body = rows + bytes(20) + texts
    export = section + len(body)
    if gives:
        body += exports(gives, export)
    exported = section + len(body) - export
    load, field = section + len(body), 0x4E if wide else 0x36
    table = bytearray(field + 2)
    struct.pack_into("<I", table, 0, len(table) if flag is not None else field)
    struct.pack_into("<H", table, field, 0xFFFF if flag is None else flag)
    body += table
    optional = bytearray(size)
    if later:
        described = section + len(body) if later != "undescribed" else 0
        struct.pack_into("<I", optional, (112 if wide else 96) + 104, described)
        body += first_uses(section + len(body), wide, later)
    struct.pack_into("<H", optional, 0, 0x20B if wide else 0x10B)
    if gives:
        struct.pack_into("<II", optional, 112 if wide else 96, export, exported)
    struct.pack_into("<I", optional, (112 if wide else 96) + 8, section if names else 0)
    struct.pack_into("<I", optional, (112 if wide else 96) + 80, load)
    head = b"MZ" + bytes(0x3A) + struct.pack("<I", 0x40)
    head += b"PE\0\0" + struct.pack("<HHIIIHH", 0, 1, 0, 0, 0, size, 0) + bytes(optional)
    head += b".rdata\0\0" + struct.pack("<IIII", len(body), section, len(body), there) + bytes(16)
    return head.ljust(there, b"\0") + body


def first_uses(at: int, wide: bool, how: str) -> bytes:
    """The description of a library `late.dll` with two functions, its table, and the linker's
    instructions for the first use of each. `how`: "right"; "outside", one place lies before the
    table; "between", one is no function's place; "unknown", instructions of another kind."""
    size, form = (8, "<Q") if wide else (4, "<I")
    # The description and an empty one, the name, the names' table, the functions' table.
    name = at + 64
    names = name + 16
    table = names + 3 * size + size  # one place before the table that isn't in it
    code = table + 3 * size
    head = struct.pack("<8I", 1, name, 0, table, names, 0, 0, 0) + bytes(32)
    head += b"late.dll".ljust(16, b"\0") + struct.pack(form, 1) + struct.pack(form, 2)
    head = head.ljust(code - at, b"\0")
    first = {"outside": table - size, "between": table + 1}.get(how, table)
    # The library's instructions come after the two uses'.
    long = 12 if wide else 10
    library = code + 2 * long
    text = b""
    for i, place in enumerate((first, table + size)):
        end = code + (i + 1) * long
        if wide:
            text += b"\x48\x8d\x05" + struct.pack("<i", place - (end - 5))
        else:
            text += b"\xb8" + struct.pack("<I", place)
        text += b"\xe9" + struct.pack("<i", library - end)
    if how == "unknown":
        return head + text + bytes(96)
    if wide:
        text += bytes.fromhex("48894c2408 4889542410 4c89442418 4c894c2420 4883ec68")
        text += b"\x48\x8d\x0d" + struct.pack("<i", at - (code + len(text) + 7))
    else:
        text += b"\x51\x52\x50\x68" + struct.pack("<I", at)
    return head + text + b"\xe8" + bytes(96)


def exports(gives: dict[str, str | None], at: int) -> bytes:
    """An export table at this place: each function by its name and, from 5 on, by its number."""
    n = len(gives)
    texts, functions, names = b"", b"", b""
    first = at + 40 + 10 * n
    for name, to in gives.items():
        names += struct.pack("<I", first + len(texts))
        texts += name.encode() + b"\0"
        # One of its own lies outside the table.
        functions += struct.pack("<I", first + len(texts) if to else 1)
        texts += to.encode() + b"\0" if to else b""
    head = bytes(16) + struct.pack("<IIIIII", 5, n, n, at + 40, at + 40 + 4 * n, at + 40 + 8 * n)
    return head + functions + names + struct.pack(f"<{n}H", *range(n)) + texts


class StartLibraries(unittest.TestCase):
    # Two Windows' libraries that pass functions on.
    WINDOWS = {
        "kernel32.dll": {"Own": None, "Heap": "NTDLL.Heap", "Base": "kernelbase.Base"},
        "ntdll.dll": {"Heap": None},
        "kernelbase.dll": {"Base": None},
        "shell32.dll": {"Set": "api-ms-win-core-com-l1-1-0.Set", "Out": "KERNEL32.Heap"},
        "user32.dll": {"Random": "CRYPTBASE.Random", "Chain": "KERNEL32.Away", "Number": "ntdll.#5"},
    }

    def says(self, data: bytes, windows: dict | None = None) -> tuple[int, str]:
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "app.exe"
            path.write_bytes(data)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                for name, gives in (windows or self.WINDOWS).items():
                    (Path(folder) / name).write_bytes(program(["ntdll.dll"], gives=gives))
                return sl.main([str(path)], Path(folder)), out.getvalue()

    def test_windows_own_pass(self):
        for wide in (True, False):
            self.assertEqual(self.says(program(["KERNEL32.dll", "ntdll.dll"], wide)), (0, ""))

    def test_the_runtime_is_refused(self):
        for name in ("VCRUNTIME140.dll", "api-ms-win-crt-heap-l1-1-0.dll", "dwmapi.dll"):
            code, said = self.says(program(["KERNEL32.dll", name]))
            self.assertEqual(code, 1)
            self.assertIn(name.lower(), said)

    def test_what_windows_passes_on_is_followed(self):
        fine = {"KERNEL32.dll": ["Own", "Heap", "Base", 6], "shell32.dll": ["Set", "Out"]}
        fine["user32.dll"] = ["Number"]
        for wide in (True, False):
            self.assertEqual(self.says(program(fine, wide)), (0, ""))
            for function in ("Random", 5):
                code, said = self.says(program({"USER32.dll": [function]}, wide))
                self.assertEqual(code, 1)
                self.assertIn(f"cryptbase.dll (for user32.dll's {function})", said)

    def test_a_chain_is_followed_to_its_end(self):
        away = {**self.WINDOWS, "kernel32.dll": {"Away": "dxcore.Away"}}
        code, said = self.says(program({"USER32.dll": ["Chain"]}), away)
        self.assertEqual(code, 1)
        self.assertIn("dxcore.dll", said)

    def test_a_function_windows_lacks_is_refused(self):
        code, said = self.says(program({"KERNEL32.dll": ["Newer"]}))
        self.assertEqual(code, 1)
        self.assertIn("kernel32.dll has no Newer", said)

    def test_the_load_flag_has_to_be_there(self):
        for wide in (True, False):
            for flag in (None, 0, 0x1000):
                code, said = self.says(program(["KERNEL32.dll"], wide, flag))
                self.assertEqual(code, 1)
                self.assertIn("load flag", said)

    def test_each_first_use_lies_in_the_table_of_its_library(self):
        for wide in (True, False):
            right = program(["KERNEL32.dll"], wide, later="right")
            self.assertEqual(self.says(right), (0, ""))
            for how, why in (
                ("outside", "not in late.dll's table"),
                ("between", "not in late.dll's table"),
                ("undescribed", "its library isn't described"),
                ("unknown", "late.dll: no first use found of 2"),
            ):
                code, said = self.says(program(["KERNEL32.dll"], wide, later=how))
                self.assertEqual(code, 1, (wide, how))
                self.assertIn(why, said)

    def test_what_cant_be_read_is_refused(self):
        for data in (b"", b"text", program([]), program(["KERNEL32.dll"])[:0x100]):
            self.assertEqual(self.says(data)[0], 1, data[:8])

    def test_the_list_is_found(self):
        text = (sl.ROOT / "crates/app/tests/start.rs").read_text(encoding="utf-8")
        self.assertIn("kernel32.dll", sl.allowed(text))
        with self.assertRaises(ValueError):
            sl.allowed("const OTHER: [&str; 0] = [];")


if __name__ == "__main__":
    unittest.main()
