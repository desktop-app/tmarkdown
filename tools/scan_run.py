"""Runs the C scanners over a scans corpus and writes golden results.

Each record of the corpus is "<scanner name>\\n<subject>" (see
corpus_scans.py). The oracle's --scan mode calls the C scanner on the
NUL-terminated subject. Output, one tab-separated line per record: id and
the scanner's result.

A length past the end of its subject means the C scanner read past the
NUL terminator, which is undefined: such a record is an error.

Usage: python -I scan_run.py <corpus/scans.mdc> <corpus/golden/scans.tsv>
       [--oracle <exe>]
"""

import argparse
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402

# These return a block type or heading level, not a length.
CODES = {"html_block_start", "html_block_start_7", "setext_heading_line"}

DEFAULT_ORACLE = Path(__file__).resolve().parent.parent / "out" / "oracle" / "Release" / (
    "cmark_oracle.exe" if sys.platform == "win32" else "cmark_oracle")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("corpus")
    parser.add_argument("golden")
    parser.add_argument("--oracle", default=str(DEFAULT_ORACLE))
    options = parser.parse_args()

    records = list(mdc.read(options.corpus))
    result = subprocess.run(
        [options.oracle, "--scan"],
        input=Path(options.corpus).read_bytes(),
        stdout=subprocess.PIPE,
        check=True)
    output = result.stdout.decode("ascii").split("\n")
    if output[-1] == "":
        output.pop()
    if len(output) != len(records):
        raise SystemExit(f"{len(records)} records but {len(output)} results")
    lines = []
    for (ident, data), line in zip(records, output):
        got, value = line.split(" ")
        if got != ident:
            raise SystemExit(f"result {got} for record {ident}")
        name, subject = data.split(b"\n", 1)
        if name.decode() not in CODES and int(value) > len(subject):
            raise SystemExit(f"{ident}: read past the end of {data!r}")
        lines.append(f"{ident}\t{value}\n")
    Path(options.golden).parent.mkdir(parents=True, exist_ok=True)
    Path(options.golden).write_bytes("".join(lines).encode("utf-8"))
    print(len(lines), "records")


if __name__ == "__main__":
    main()
