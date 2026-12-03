"""Compares the engine's memory accounting with the bytes cmark-gfm holds.

For large inputs of many shapes, up to tdesktop's 4 MB source limit, prints
the peak of the bytes cmark allocates (each allocation with a 16-byte
header, as a budgeting allocator counts them) next to the engine's
Tree::memory() at the end of the parse, and whether each passes a limit.

Usage: python -I memory.py [--oracle <exe>] [--compare <exe>] [--limit MB]
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_run  # noqa: E402
import mdc  # noqa: E402
import oracle_run  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SIZE = 4 * 1024 * 1024


def fill(unit):
    return (unit * (SIZE // len(unit) + 1))[:SIZE]


def inputs():
    spec = (ROOT / "oracle" / "cmark-gfm" / "test" / "spec.txt").read_bytes()
    yield "spec", fill(spec)
    fuzz = b"\n\n".join(body for _, body in mdc.read(ROOT / "corpus" / "fuzz.mdc"))
    yield "fuzz", fuzz[:SIZE]
    yield "prose", fill(b"Some *words* and **more** words with `code` and [a link](http://x.y).\n")
    yield "brackets", fill(b"[")
    yield "bangs", fill(b"![")
    yield "emph_open", fill(b"*a ")
    yield "emph_pairs", fill(b"*a* ")
    yield "underscores", fill(b"a_")
    yield "strike", fill(b"~~a")
    yield "backticks", fill(b"`a")
    yield "entities", fill(b"&amp;")
    yield "backslashes", fill(b"\\*")
    yield "lt", fill(b"<a")
    yield "softbreaks", fill(b"a\n")
    yield "hardbreaks", fill(b"a  \n")
    yield "list_items", fill(b"- a\n")
    yield "list_empty", fill(b"-\n")
    yield "list_nested", fill(b"- - - - - - - - - - a\n")
    yield "quotes", fill(b"> a\n")
    yield "quote_nest", fill(b">>>>>>>>>>>>>>>>>>>> a\n")
    yield "headings", fill(b"# a\n")
    yield "hr", fill(b"***\n")
    yield "fences", fill(b"```\n")
    yield "html_blocks", fill(b"<div>\n\n")
    yield "refs", b"".join(b"[r%d]: /u\n" % i for i in range(300000))[:SIZE]
    yield "ref_uses", b"[a]: /u\n" + fill(b"[a]")
    yield "footnote_refs", b"[^a]: b\n\n" + fill(b"[^a]")
    yield "footnote_defs", b"".join(b"[^%d]: a\n" % i for i in range(400000))[:SIZE]
    yield "table_rows", b"a|b|c|d\n-|-|-|-\n" + fill(b"|\n")
    yield "table_wide", b"|" + b"a|" * 2000 + b"\n|" + b"-|" * 2000 + b"\n" + fill(b"|\n")
    yield "table_cells", b"a|b\n-|-\n" + fill(b"x|y\n")
    yield "tasks", fill(b"- [ ] a\n")
    yield "www", fill(b"www.a.b ")
    yield "emails", fill(b"a@b.c ")
    yield "urls", fill(b"http://a.b ")


def peak(exe, path):
    result = subprocess.run([str(exe), "--peak", str(path)], stdout=subprocess.PIPE, check=True)
    match = re.search(rb"peak (\d+) nodes (\d+)", result.stdout)
    return int(match.group(1)), int(match.group(2))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", default=str(oracle_run.DEFAULT_ORACLE))
    parser.add_argument("--compare", default=str(compare_run.DEFAULT_COMPARE))
    parser.add_argument("--limit", type=float, default=120.0)
    options = parser.parse_args()
    limit = options.limit * 1024 * 1024

    out = ROOT / "out" / "memory"
    out.mkdir(parents=True, exist_ok=True)
    print(f"{'input':14} {'nodes':>9} {'C MB':>8} {'Rust MB':>8} {'Rust/C':>7}  over {options.limit:g} MB")
    for name, data in inputs():
        path = out / f"{name}.md"
        path.write_bytes(data)
        c, c_nodes = peak(options.oracle, path)
        rust, rust_nodes = peak(options.compare, path)
        assert c_nodes == rust_nodes, (name, c_nodes, rust_nodes)
        over = ("C " if c > limit else "  ") + ("Rust" if rust > limit else "")
        print(f"{name:14} {c_nodes:>9} {c / 2**20:>8.1f} {rust / 2**20:>8.1f} {rust / c:>7.2f}  {over}")


if __name__ == "__main__":
    main()
