"""Writes nak-host/src/text_match/folds.rs again from the Unicode data of this Python.

Each pair is a small letter with accents and the letter it stands on, so find in page matches both. Run it after a new
version of Unicode adds letters under U+2000.
"""

import unicodedata
from pathlib import Path

TARGET = Path(__file__).resolve().parent.parent / "nak-host" / "src" / "text_match" / "folds.rs"
LETTERS = range(0x80, 0x2000)
HEADER = "// Written by scripts/update-folds.py from the Unicode data of Python, sorted by letter for a binary search."


def is_accent(ch):
    return unicodedata.category(ch) == "Mn"


def main():
    pairs = {}
    for ch in map(chr, LETTERS):
        letter = ch.lower()[0]
        base, *accents = unicodedata.normalize("NFD", letter)
        if accents and all(map(is_accent, accents)) and not is_accent(letter):
            pairs[letter] = base
    lines = [HEADER, "#[rustfmt::skip]", f"pub(super) static BASES: [(u16, u16); {len(pairs)}] = ["]
    lines += [f"    (0x{ord(letter):04X}, 0x{ord(base):04X})," for letter, base in sorted(pairs.items())]
    lines.append("];")
    TARGET.write_text("\n".join(lines) + "\n", encoding="ascii", newline="\n")
    print(f"{len(pairs)} letters written to {TARGET}")


if __name__ == "__main__":
    main()
