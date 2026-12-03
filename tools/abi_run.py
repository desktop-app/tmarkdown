"""Checks the C interface against the C oracle on a corpus.

tmarkdown_abi_check parses through include/tmarkdown.h and prints what
cmark_oracle prints, less what the interface leaves out: an item's index
and a code block's fence details. Those are dropped from the oracle's
output, and the rest must be byte-identical.

Usage: python -I abi_run.py <corpus.mdc> [--oracle <exe>] [--abi <exe>]
       [--config tdesktop|commonmark] [--show N]
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import oracle_run  # noqa: E402

EXE = ".exe" if sys.platform == "win32" else ""
DEFAULT_ABI = oracle_run.DEFAULT_ORACLE.parent / f"tmarkdown_abi_check{EXE}"
LEFT_OUT = re.compile(rb" index=-?\d+| fenced=\d+ length=\d+ offset=\d+ char=\d+")


def run(exe, config, data):
    result = subprocess.run([str(exe), "--config", config], input=data, stdout=subprocess.PIPE)
    if result.returncode != 0:
        raise SystemExit(f"{exe} failed with {result.returncode}")
    return dict(oracle_run.blocks(result.stdout))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("corpus")
    parser.add_argument("--oracle", default=str(oracle_run.DEFAULT_ORACLE))
    parser.add_argument("--abi", default=str(DEFAULT_ABI))
    parser.add_argument("--config", default="tdesktop")
    parser.add_argument("--show", type=int, default=5)
    options = parser.parse_args()

    data = Path(options.corpus).read_bytes()
    theirs = run(options.oracle, options.config, data)
    ours = run(options.abi, options.config, data)
    mismatches = []
    for ident, block in theirs.items():
        expected = LEFT_OUT.sub(b"", block)
        if ours.get(ident) != expected:
            mismatches.append((ident, expected, ours.get(ident, b"missing\n")))
    print(f"{len(theirs)} records, {len(mismatches)} mismatches")
    for ident, expected, actual in mismatches[: options.show]:
        exp = expected.split(b"\n")
        act = actual.split(b"\n")
        for i in range(max(len(exp), len(act))):
            e = exp[i] if i < len(exp) else b"<none>"
            a = act[i] if i < len(act) else b"<none>"
            if e != a:
                print(f"--- {ident} line {i}")
                print(f"  C   {e.decode('utf-8', 'replace')}")
                print(f"  ABI {a.decode('utf-8', 'replace')}")
                break
    sys.exit(1 if mismatches else 0)


if __name__ == "__main__":
    main()
