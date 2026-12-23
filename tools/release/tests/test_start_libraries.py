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


def program(names: list[str], wide: bool = True, flag: int | None = 0x800) -> bytes:
    """A program's headers, an import table with these names and the load flag (none: a table that
    ends before it), in one section."""
    size = 240 if wide else 224
    section, there = 0x1000, 0x400
    rows, texts = b"", b""
    first = section + 20 * (len(names) + 1)
    for n in names:
        rows += struct.pack("<IIIII", 0, 0, 0, first + len(texts), 0)
        texts += n.encode() + b"\0"
    body = rows + bytes(20) + texts
    load, field = section + len(body), 0x4E if wide else 0x36
    table = bytearray(field + 2)
    struct.pack_into("<I", table, 0, len(table) if flag is not None else field)
    struct.pack_into("<H", table, field, 0xFFFF if flag is None else flag)
    body += table
    optional = bytearray(size)
    struct.pack_into("<H", optional, 0, 0x20B if wide else 0x10B)
    struct.pack_into("<I", optional, (112 if wide else 96) + 8, section if names else 0)
    struct.pack_into("<I", optional, (112 if wide else 96) + 80, load)
    head = b"MZ" + bytes(0x3A) + struct.pack("<I", 0x40)
    head += b"PE\0\0" + struct.pack("<HHIIIHH", 0, 1, 0, 0, 0, size, 0) + bytes(optional)
    head += b".rdata\0\0" + struct.pack("<IIII", len(body), section, len(body), there) + bytes(16)
    return head.ljust(there, b"\0") + body


class StartLibraries(unittest.TestCase):
    def says(self, data: bytes) -> tuple[int, str]:
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "app.exe"
            path.write_bytes(data)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                return sl.main([str(path)]), out.getvalue()

    def test_windows_own_pass(self):
        for wide in (True, False):
            self.assertEqual(self.says(program(["KERNEL32.dll", "ntdll.dll"], wide)), (0, ""))

    def test_the_runtime_is_refused(self):
        for name in ("VCRUNTIME140.dll", "api-ms-win-crt-heap-l1-1-0.dll", "dwmapi.dll"):
            code, said = self.says(program(["KERNEL32.dll", name]))
            self.assertEqual(code, 1)
            self.assertIn(name.lower(), said)

    def test_the_load_flag_has_to_be_there(self):
        for wide in (True, False):
            for flag in (None, 0, 0x1000):
                code, said = self.says(program(["KERNEL32.dll"], wide, flag))
                self.assertEqual(code, 1)
                self.assertIn("load flag", said)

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
