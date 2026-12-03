"""Builds corpus/spec.mdc from the example files cmark-gfm tests itself with.

Every example of spec.txt, extensions.txt, regression.txt, smart_punct.txt
and the two extension option files becomes a record "<file>/<number>", with
the spec's tab arrows turned back into tabs.

Usage: python -I corpus_spec.py <cmark-gfm checkout> <corpus/spec.mdc>
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402

FILES = [
    "spec.txt",
    "extensions.txt",
    "regression.txt",
    "smart_punct.txt",
    "extensions-full-info-string.txt",
    "extensions-table-prefer-style-attributes.txt",
]
FENCE = "`" * 32


def examples(text):
    """Yields the markdown of each example, in order."""
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        if lines[i].startswith(FENCE + " example"):
            i += 1
            markdown = []
            while lines[i] != ".":
                markdown.append(lines[i])
                i += 1
            yield ("\n".join(markdown) + "\n").replace("→", "\t")
            while lines[i] != FENCE:
                i += 1
        i += 1


def main():
    root = Path(sys.argv[1]) / "test"
    records = []
    for name in FILES:
        text = (root / name).read_text(encoding="utf-8")
        stem = name.removesuffix(".txt")
        for number, markdown in enumerate(examples(text), 1):
            records.append((f"{stem}/{number}", markdown))
    print(mdc.write(sys.argv[2], records), "records")


if __name__ == "__main__":
    main()
