"""Runs the Rust engine over a corpus and checks it against the C oracle.

With a golden file the engine's digests are compared with it. With --oracle
both executables run over the corpus and their full outputs are compared,
which is what a random campaign does.

Usage: python -I compare_run.py <corpus.mdc> [--golden <golden.tsv>]
       [--oracle <exe>] [--compare <exe>] [--config tdesktop|commonmark]
       [--show N] [--dump <dir>]
"""

import argparse
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import oracle_run  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if sys.platform == "win32" else ""
DEFAULT_COMPARE = ROOT / "target" / "release" / f"tmarkdown_compare{EXE}"


def run(exe, args, data):
    result = subprocess.run([str(exe)] + args, input=data, stdout=subprocess.PIPE)
    if result.returncode != 0:
        raise SystemExit(f"{exe} failed with {result.returncode}")
    return dict(oracle_run.blocks(result.stdout))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("corpus")
    parser.add_argument("--golden")
    parser.add_argument("--oracle")
    parser.add_argument("--compare", default=str(DEFAULT_COMPARE))
    parser.add_argument("--config", default="tdesktop")
    parser.add_argument("--show", type=int, default=5)
    parser.add_argument("--dump")
    options = parser.parse_args()

    data = Path(options.corpus).read_bytes()
    ours = run(options.compare, ["--config", options.config], data)
    mismatches = []
    if options.golden:
        for line in Path(options.golden).read_text(encoding="utf-8").splitlines():
            ident = line.split("\t", 1)[0]
            if ident not in ours:
                mismatches.append((ident, None, b"missing\n"))
            elif oracle_run.digest_line(ident, ours[ident]) != line:
                mismatches.append((ident, None, ours[ident]))
    if options.oracle:
        theirs = run(options.oracle, ["--config", options.config], data)
        for ident, block in theirs.items():
            if ours.get(ident) != block:
                mismatches.append((ident, block, ours.get(ident, b"missing\n")))
    print(f"{len(ours)} records, {len(mismatches)} mismatches")
    if options.dump:
        dump = Path(options.dump)
        dump.mkdir(parents=True, exist_ok=True)
        records = {}
        import mdc  # noqa: E402
        for ident, body in mdc.read(options.corpus):
            records[ident] = body
        for ident, expected, actual in mismatches:
            safe = ident.replace("/", "_")
            (dump / f"{safe}.md").write_bytes(records[ident])
            if expected is not None:
                (dump / f"{safe}.c.txt").write_bytes(expected)
            (dump / f"{safe}.rust.txt").write_bytes(actual)
    for ident, expected, actual in mismatches[: options.show]:
        print(f"--- {ident}")
        if expected is not None:
            exp = expected.split(b"\n")
            act = actual.split(b"\n")
            for i in range(max(len(exp), len(act))):
                e = exp[i] if i < len(exp) else b"<none>"
                a = act[i] if i < len(act) else b"<none>"
                if e != a:
                    print(f"  line {i}: C    {e.decode('utf-8', 'replace')}")
                    print(f"  line {i}: Rust {a.decode('utf-8', 'replace')}")
                    break
        else:
            print(actual.decode("utf-8", "replace")[:600])
    sys.exit(1 if mismatches else 0)


if __name__ == "__main__":
    main()
