# SPDX-FileCopyrightText: 2026 The Open Kannada Authors
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Writes crates/kannadi-flow/src/pdf/encoding/tables.rs from lopdf's encoding tables.

Usage: python3 tools/encoding-tables.py PATH-TO-lopdf-0.47.0 > crates/kannadi-flow/src/pdf/encoding/tables.rs
"""

import re
import sys
from pathlib import Path

ENCODINGS = [
    "STANDARD_ENCODING",
    "MAC_ROMAN_ENCODING",
    "MAC_EXPERT_ENCODING",
    "WIN_ANSI_ENCODING",
    "PDF_DOC_ENCODING",
]


def main(lopdf: str) -> None:
    source = Path(lopdf, "src/encodings/glyphnames.rs").read_text(encoding="utf-8")
    code = {}
    for m in re.finditer(r"(0x[0-9a-fA-F]+) = \[([^\]]*)\];", source):
        for name in (n.strip() for n in m.group(2).split(",")):
            if name:
                code[name] = int(m.group(1), 16)
    source = Path(lopdf, "src/encodings/mappings.rs").read_text(encoding="utf-8")
    tables = {}
    for m in re.finditer(
        r"pub const (\w+): CodedCharacterSet = \[(.*?)\];", source, re.DOTALL
    ):
        items = [i.strip() for i in m.group(2).split(",") if i.strip()]
        assert len(items) == 256, m.group(1)
        tables[m.group(1)] = [
            None if i == "None" else re.match(r"Some\(Glyph::(\w+)\)", i).group(1)
            for i in items
        ]

    def char(c: int | None) -> int | None:
        return None if c is None or 0xD800 <= c <= 0xDFFF else c

    names = sorted((n, c) for n, c in code.items() if char(c) is not None)
    print("//! The base encodings of simple fonts (PDF 1.7, Annex D) by code, and the")
    print("//! Adobe Glyph List names with the character each gives.")
    print("//! Written by tools/encoding-tables.py from lopdf 0.47's tables.")
    for t in ENCODINGS:
        print(f"\npub static {t}: [Option<char>; 256] = [")
        for n in tables[t]:
            c = char(code[n]) if n else None
            print("    None," if c is None else f"    Some('\\u{{{c:04X}}}'),")
        print("];")
    print("\n/// Glyph names and the character each gives, sorted by name. Names of")
    print("/// characters outside the Basic Multilingual Plane are left out.")
    print(f"pub static NAMES: [(&str, char); {len(names)}] = [")
    for n, c in sorted(names, key=lambda p: p[0].encode()):
        print(f"    (\"{n}\", '\\u{{{c:04X}}}'),")
    print("];")


if __name__ == "__main__":
    main(sys.argv[1])
