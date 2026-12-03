"""Runs the C oracle over a corpus and writes golden digests.

Output, one tab-separated line per record: id, status (ok / null), the number
of nodes and the SHA-1 of the record's printed tree. With --full the trees
themselves are written too, for diffing.

Usage: python -I oracle_run.py <corpus.mdc> <golden.tsv>
       [--oracle <exe>] [--config tdesktop|commonmark] [--full <dump.txt>]
"""

import argparse
import hashlib
import subprocess
import sys
from pathlib import Path

DEFAULT_ORACLE = Path(__file__).resolve().parent.parent / "out" / "oracle" / "Release" / (
    "cmark_oracle.exe" if sys.platform == "win32" else "cmark_oracle")


def blocks(output):
    """Splits the oracle's output into (id, block) pairs."""
    lines = output.split(b"\n")
    i = 0
    while i < len(lines) and lines[i]:
        if not lines[i].startswith(b"@ "):
            raise ValueError(f"unexpected line {lines[i][:80]!r}")
        ident = lines[i][2:].decode("utf-8")
        j = i + 1
        while lines[j] != b".":
            j += 1
        yield ident, b"\n".join(lines[i + 1:j]) + b"\n"
        i = j + 1


def digest_line(ident, block):
    status = block.split(b"\n", 1)[0].decode("ascii")
    nodes = block.count(b"\n") - 1
    return f"{ident}\t{status}\t{nodes}\t{hashlib.sha1(block).hexdigest()}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("corpus")
    parser.add_argument("golden")
    parser.add_argument("--oracle", default=str(DEFAULT_ORACLE))
    parser.add_argument("--config", default="tdesktop")
    parser.add_argument("--full")
    options = parser.parse_args()

    data = Path(options.corpus).read_bytes()
    result = subprocess.run(
        [options.oracle, "--config", options.config],
        input=data,
        stdout=subprocess.PIPE,
        check=True)
    lines = []
    full = []
    for ident, block in blocks(result.stdout):
        lines.append(digest_line(ident, block))
        full.append(b"@ " + ident.encode("utf-8") + b"\n" + block)
    Path(options.golden).parent.mkdir(parents=True, exist_ok=True)
    Path(options.golden).write_bytes(("\n".join(lines) + "\n").encode("utf-8"))
    if options.full:
        Path(options.full).write_bytes(b"".join(full))
    print(len(lines), "records")


if __name__ == "__main__":
    main()
