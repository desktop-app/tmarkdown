"""Builds corpus/pathological.mdc: inputs that stress cmark's limits.

Deep nesting, long delimiter runs, unclosed constructs, wide tables, many
references and the reference expansion limit: each at a few sizes, so both
the cut-off behaviour and the ordinary behaviour around it are compared.

Usage: python -I corpus_pathological.py <out.mdc>
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402


def cases(n):
    yield "brackets_open", "[" * n
    yield "brackets_close", "]" * n
    yield "brackets_pairs", "[a](" * n
    yield "images", "![" * n + "a" + "]" * n
    yield "link_nest", "[" * n + "a" + "](b)" * n
    yield "emph_open", "*a " * n + "b"
    yield "emph_close", "a* " * n
    yield "emph_nest", "*" * n + "a" + "*" * n
    yield "emph_mixed", "_*" * n + "a" + "*_" * n
    yield "underscores", "a_" * n + "b"
    yield "strike_runs", "~~a" * n + "~~"
    yield "strike_single", "~a " * n
    yield "backticks", "".join("`" * (i % 90 + 1) + "a" for i in range(n))
    yield "backtick_runs", "`a``" * n
    yield "lt", "<" * n
    yield "html_open", "<a " * n
    yield "comments", "<!--" * n
    yield "pi", "<?" * n
    yield "decl", "<!A" * n
    yield "cdata", "<![CDATA[" * n
    yield "entities", "&#x" * n + "&amp" * n
    yield "backslashes", "\\" * n + "*a*"
    yield "blockquotes", ">" * n + " a"
    yield "blockquotes_lines", "".join(">" * i + " a\n" for i in range(min(n, 700)))
    yield "lists_nested", "".join("  " * i + "- a\n" for i in range(min(n, 300)))
    yield "lists_ordered", "".join("   " * i + "1. a\n" for i in range(min(n, 300)))
    yield "lists_one_line", "- " * n + "a"
    yield "lists_items", "- a\n" * n
    yield "loose_list", "- a\n\n" * n
    yield "code_fences", "```\n" * n
    yield "tildes", "~~~a\n" * n
    yield "indented", "    a\n" * n
    yield "headings", "# a #\n" * n
    yield "setext", "a\n=\n" * n
    yield "thematic", "* " * n + "\n"
    yield "thematic_kill", "- - " * n + "a\n"
    yield "tabs", "\t" * n + "a"
    yield "tab_lists", "-\t" * n + "a"
    yield "long_line", "a" * (n * 10)
    yield "spaces", " " * (n * 10) + "a"
    yield "newlines", "\n" * n
    yield "crs", "\r" * n + "a"
    yield "nuls", "\x00" * n + "a"
    yield "refs", "".join(f"[r{i}]: /u{i}\n" for i in range(n)) + "".join(f"[r{i}]" for i in range(n))
    yield "ref_dupes", "[a]: /x\n" * n + "[a]\n"
    yield "ref_bomb", "[a]: <" + "x" * 1000 + ">\n" + "[a]" * n
    yield "ref_label_long", "[" + "a" * 1001 + "]: /x\n[" + "a" * 1001 + "]"
    yield "footnotes", "".join(f"[^{i}]" for i in range(n)) + "\n\n" + "".join(f"[^{i}]: n\n" for i in range(n))
    yield "footnote_nest", "".join("    " * i + f"[^{i}]: a\n" for i in range(min(n, 200)))
    yield "footnote_refs", "[^a]" * n + "\n\n[^a]: b\n"
    yield "table_wide", "|" + "a|" * n + "\n|" + "-|" * n + "\n|" + "b|" * n + "\n"
    yield "table_tall", "| a | b |\n|---|---|\n" + "| c |\n" * n
    yield "table_empty_rows", "a|b\n-|-\n" + "|\n" * n
    yield "table_pipes", "a|b\n-|-\n" + "\\|" * n + "\n"
    yield "tasklists", "- [ ] " * n + "a"
    yield "www", "www." * n
    yield "www_domain", "www." + "a." * n + "b"
    yield "www_underscore", "www." + "a_." * n + "b"
    yield "urls", "http://" * n
    yield "url_parens", "http://a.b/" + "(" * n + ")" * (n + 1)
    yield "emails", "a@" * n + "b.c"
    yield "email_dots", "a@" + "b." * n + "c"
    yield "mailto", "mailto:" * n + "a@b.c"
    yield "autolinks", "<http://a.b>" * n


def main():
    records = []
    for n in (10, 100, 1000, 10000):
        for name, text in cases(n):
            records.append((f"pathological/{name}/{n}", text.encode("utf-8")))
    print(mdc.write(sys.argv[1], records), "records")


if __name__ == "__main__":
    main()
