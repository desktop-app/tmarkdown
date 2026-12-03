"""Runs the util oracle over corpus/utils.mdc and its sweeps, writing the
goldens engine/tests/utils.rs checks the Rust against.

utils.tsv: one tab-separated line per record: id, return value ("-" for
void functions) and output. The output is its hex when it has at most 48
bytes, else "fnv1a64:<digest>:<length>".

utils_sweep.txt: what `cmark_util_oracle --sweep` prints: runs of the class
functions over every byte and code point, the encode_char lengths, and
FNV-1a digests of encode_char, case_fold and short byte strings.

Usage: python -I util_run.py [--oracle <exe>] [--corpus <utils.mdc>]
       [--golden <golden dir>]
"""

import argparse
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ORACLE = ROOT / "out" / "util_oracle" / "Release" / (
    "cmark_util_oracle.exe" if sys.platform == "win32" else "cmark_util_oracle")
HEX_LIMIT = 48


def fnv1a64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def output_field(hex_text):
    data = bytes.fromhex(hex_text)
    if len(data) <= HEX_LIMIT:
        return hex_text
    return f"fnv1a64:{fnv1a64(data):016x}:{len(data)}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", default=str(DEFAULT_ORACLE))
    parser.add_argument("--corpus", default=str(ROOT / "corpus" / "utils.mdc"))
    parser.add_argument("--golden", default=str(ROOT / "corpus" / "golden"))
    options = parser.parse_args()

    ids = [ident for ident, _ in mdc.read(options.corpus)]
    result = subprocess.run(
        [options.oracle],
        input=Path(options.corpus).read_bytes(),
        stdout=subprocess.PIPE,
        check=True)
    lines = []
    for ident, line in zip(ids, result.stdout.decode("utf-8").split("\n"), strict=False):
        got, ret, out = line.split("\t")
        if got != ident:
            raise ValueError(f"expected {ident}, got {got}")
        lines.append(f"{ident}\t{ret}\t{output_field(out)}\n")
    if len(lines) != len(ids):
        raise ValueError(f"{len(ids)} records, {len(lines)} results")

    sweep = subprocess.run(
        [options.oracle, "--sweep"],
        stdout=subprocess.PIPE,
        check=True).stdout
    golden = Path(options.golden)
    golden.mkdir(parents=True, exist_ok=True)
    (golden / "utils.tsv").write_bytes("".join(lines).encode("utf-8"))
    (golden / "utils_sweep.txt").write_bytes(sweep.replace(b"\r\n", b"\n"))
    print(len(lines), "records,", sweep.count(b"\n"), "sweep lines")


if __name__ == "__main__":
    main()
