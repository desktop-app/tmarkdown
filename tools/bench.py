"""Times the engine against the C oracle on the same inputs.

Both executables parse each input a number of times, building and freeing
the whole tree each time, with tdesktop's options and extensions. Inputs are
written to out/bench: the GFM spec as one document and repeated, fuzz
documents joined together, and the largest pathological cases.

Usage: python -I bench.py [--oracle <exe>] [--compare <exe>] [--rounds N]
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402
import oracle_run  # noqa: E402
import compare_run  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
PATHOLOGICAL = [
    "emph_nest", "emph_open", "brackets_open", "link_nest", "backticks",
    "blockquotes_lines", "lists_items", "loose_list", "refs", "footnotes",
    "table_wide", "table_tall", "www_domain", "emails", "entities",
]


def inputs():
    out = ROOT / "out" / "bench"
    out.mkdir(parents=True, exist_ok=True)
    spec = (ROOT / "oracle" / "cmark-gfm" / "test" / "spec.txt").read_bytes()
    yield "spec", spec, 50
    yield "spec_x8", spec * 8, 10
    fuzz = b"\n\n".join(body for _, body in list(mdc.read(ROOT / "corpus" / "fuzz.mdc"))[:4000])
    yield "fuzz_4000", fuzz, 10
    records = dict(mdc.read(ROOT / "corpus" / "pathological.mdc"))
    for name in PATHOLOGICAL:
        yield f"{name}_10000", records[f"pathological/{name}/10000"], 20


def time_one(exe, path, iterations):
    result = subprocess.run(
        [str(exe), "--bench", str(path), str(iterations)],
        stdout=subprocess.PIPE, check=True)
    match = re.search(rb"([0-9.]+) ms each", result.stdout)
    return float(match.group(1))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", default=str(oracle_run.DEFAULT_ORACLE))
    parser.add_argument("--compare", default=str(compare_run.DEFAULT_COMPARE))
    parser.add_argument("--rounds", type=int, default=3)
    options = parser.parse_args()

    print(f"{'input':24} {'bytes':>9} {'C ms':>9} {'Rust ms':>9} {'Rust/C':>7}")
    total_c = total_rust = 0.0
    for name, data, iterations in inputs():
        path = ROOT / "out" / "bench" / f"{name}.md"
        path.write_bytes(data)
        # The best of a few rounds, alternating, to keep noise out.
        c = min(time_one(options.oracle, path, iterations) for _ in range(options.rounds))
        rust = min(time_one(options.compare, path, iterations) for _ in range(options.rounds))
        total_c += c
        total_rust += rust
        print(f"{name:24} {len(data):>9} {c:>9.3f} {rust:>9.3f} {rust / c:>7.2f}")
    print(f"{'total':24} {'':>9} {total_c:>9.3f} {total_rust:>9.3f} {total_rust / total_c:>7.2f}")


if __name__ == "__main__":
    main()
