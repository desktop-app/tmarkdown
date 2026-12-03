"""Generates random Markdown documents for differential testing.

Documents are built from fragments of every construct the parser knows
(blocks, inlines, the GFM extensions, footnotes) nested and mixed at
random, then mutated: spec examples spliced together, characters dropped,
doubled or swapped, line endings varied, NUL bytes, tabs and invalid UTF-8
mixed in. The same seed always gives the same corpus.

Usage: python -I corpus_fuzz.py <spec.mdc> <out.mdc> [--count N] [--seed S]
       [--prefix P] [--max-size BYTES]
"""

import argparse
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402

WORDS = [
    "foo", "bar", "baz", "qux", "hello", "world", "Привет", "мир", "日本語",
    "a", "b", "x", "café", "naïve", "ß", "ǅ", "İstanbul", "ΑΒΓ", "😀", "x_y",
    "snake_case", "a*b", "1", "42", "3.14", "www", "http", "mail", "user",
]
PUNCT = list("!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~") + ["“", "”", "—", "¡", "§"]
ENTITIES = [
    "&amp;", "&lt;", "&gt;", "&quot;", "&nbsp;", "&copy;", "&#35;", "&#x22;",
    "&#0;", "&#xD800;", "&#1114112;", "&#99999999;", "&ouml;", "&AElig;",
    "&notanentity;", "&#;", "&#x;", "&", "&#94;", "&#x5E;", "&ThickSpace;",
]
URLS = [
    "http://example.com", "https://a.b/c?d=e&f=g#h", "/url", "", "<>",
    "<http://x y>", "foo(bar)", "foo(and(bar))", "\\(foo\\)", "%20",
    "mailto:a@b.c", "javascript:alert(1)", "<url with spaces>", "a\\*b",
    "http://example.com/Pikachu_(Electric)", "www.commonmark.org",
]
TITLES = ['"title"', "'title'", "(title)", '"ti\\"tle"', '"&amp;"', ""]
LANGS = ["", "ruby", "c++", "python startline=3", "~~~", "`", "{.cls}", "&ouml;"]
SCHEMES = ["http", "https", "ftp", "HTTP", "Https", "mailto", "irc", "foo"]


class Gen:
    def __init__(self, rng):
        self.r = rng
        self.labels = []
        self.notes = []

    def word(self):
        r = self.r.random()
        if r < 0.75:
            return self.r.choice(WORDS)
        if r < 0.9:
            return self.r.choice(PUNCT)
        return self.r.choice(ENTITIES)

    def text(self, n=None):
        n = n or self.r.randint(1, 6)
        out = []
        for _ in range(n):
            out.append(self.word())
            out.append(self.r.choice([" ", " ", " ", "", "  ", "\t"]))
        return "".join(out).strip(" ")

    def label(self):
        if self.labels and self.r.random() < 0.6:
            return self.r.choice(self.labels)
        lab = self.r.choice(["foo", "Foo", "FOO", "bar", "ẞ", "ss", "a b", " a  b ", "1", "x*y", "[x]", "\\]"])
        self.labels.append(lab)
        return lab

    def note(self):
        if self.notes and self.r.random() < 0.7:
            return self.r.choice(self.notes)
        lab = self.r.choice(["1", "2", "note", "Note", "a b", "^", "x]", "long-note", "é"])
        self.notes.append(lab)
        return lab

    def autolink(self):
        r = self.r.random()
        if r < 0.25:
            return "www." + self.r.choice(["commonmark.org", "a.b", "x_y.z", "a.b_c", "b", "a.b/c(d)", "a.b.c?x=1."])
        if r < 0.5:
            return self.r.choice(SCHEMES) + "://" + self.r.choice(["a.b", "x", "a.b/c", "a.b_c", "a.b).", "a.b&amp;", "a.b?"])
        if r < 0.75:
            return self.r.choice(["", "mailto:", "xmpp:", "foo+"]) + "a.b-c_d@" + self.r.choice(["e.f", "e", "e.f.", "e.f/g", "e.f@g.h"])
        return "<" + self.r.choice(["http://a.b", "mailto:x@y.z", "a@b.c", "x:y", "irc://foo"]) + ">"

    def inline(self, depth=0):
        r = self.r.random()
        if depth > 3 or r < 0.3:
            return self.text()
        inner = self.inline(depth + 1)
        if r < 0.38:
            d = self.r.choice(["*", "**", "_", "__", "***", "~", "~~", "~~~"])
            if self.r.random() < 0.2:
                return d + inner
            return d + inner + d
        if r < 0.45:
            return "`" * self.r.randint(1, 3) + inner + "`" * self.r.randint(1, 3)
        if r < 0.55:
            dest = self.r.choice(URLS)
            title = self.r.choice(TITLES)
            bang = "!" if self.r.random() < 0.3 else ""
            sep = self.r.choice([" ", "\n", "  "]) if title else ""
            return f"{bang}[{inner}]({dest}{sep}{title})"
        if r < 0.62:
            form = self.r.randint(0, 2)
            lab = self.label()
            if form == 0:
                return f"[{inner}][{lab}]"
            if form == 1:
                return f"[{lab}][]"
            return f"[{lab}]"
        if r < 0.68:
            return f"[^{self.note()}]"
        if r < 0.74:
            return self.autolink()
        if r < 0.8:
            return self.r.choice(["<a href=\"x\">", "</a>", "<!-- c -->", "<?php ?>", "<!DOCTYPE x>", "<![CDATA[x]]>", "<b/>", "<x y='1'", "<!-->"]) + inner
        if r < 0.85:
            return inner + self.r.choice(["\\", "  ", "\\*", "\\[", "\\|", "\\\\"]) + self.r.choice(["\n", " "]) + self.text()
        if r < 0.9:
            return "[" + inner
        if r < 0.95:
            return inner + "]" + self.r.choice(["", "(", "[", ":"])
        return inner + " " + self.inline(depth + 1)

    def paragraph(self):
        lines = [self.inline() for _ in range(self.r.randint(1, 3))]
        return "\n".join(lines)

    def table(self):
        cols = self.r.randint(1, 4)
        edge = self.r.random() < 0.7

        def row(cells):
            body = " | ".join(cells)
            return f"| {body} |" if edge else body

        header = row([self.inline(2) for _ in range(cols)])
        delim = row([self.r.choice(["---", ":--", "--:", ":-:", "-", "--- ", ":---:"]) for _ in range(cols)])
        rows = [row([self.inline(2) for _ in range(self.r.randint(0, cols + 1))]) for _ in range(self.r.randint(0, 3))]
        if self.r.random() < 0.2:
            rows.append(row([self.text() + "\\|" + self.text()]))
        pre = self.paragraph() + "\n" if self.r.random() < 0.2 else ""
        return pre + "\n".join([header, delim] + rows)

    def block(self, depth=0):
        r = self.r.random()
        if depth > 4 or r < 0.25:
            return self.paragraph()
        if r < 0.32:
            return "#" * self.r.randint(1, 7) + self.r.choice([" ", "", "\t"]) + self.inline() + self.r.choice(["", " #", " ##  ", "#"])
        if r < 0.36:
            return self.paragraph() + "\n" + self.r.choice(["===", "---", "= =", "-", "  ===  "])
        if r < 0.42:
            fence = self.r.choice(["```", "~~~", "````", "``", "~~~~"])
            body = "\n".join(self.text() for _ in range(self.r.randint(0, 3)))
            close = self.r.choice([fence, fence + "`", "", "```", " " + fence])
            return f"{fence}{self.r.choice(LANGS)}\n{body}\n{close}"
        if r < 0.46:
            return "\n".join("    " + self.text() for _ in range(self.r.randint(1, 3)))
        if r < 0.52:
            inner = self.block(depth + 1)
            prefix = self.r.choice(["> ", ">", ">> ", " > "])
            return "\n".join((prefix if self.r.random() < 0.85 else "") + line for line in inner.split("\n"))
        if r < 0.64:
            ordered = self.r.random() < 0.4
            items = []
            start = self.r.choice([1, 0, 2, 10, 123456789, 1234567890])
            for i in range(self.r.randint(1, 4)):
                if ordered:
                    marker = f"{start + i}{self.r.choice(['.', ')'])}"
                else:
                    marker = self.r.choice(["-", "*", "+"])
                task = self.r.choice(["", "", "[ ] ", "[x] ", "[X] ", "[] ", "[  ] "])
                inner = self.block(depth + 1)
                pad = " " * (len(marker) + 1)
                lines = inner.split("\n")
                rest = [(pad if self.r.random() < 0.85 else "") + line for line in lines[1:]]
                items.append(marker + self.r.choice([" ", "  ", "\t"]) + task + lines[0] + ("\n" + "\n".join(rest) if rest else ""))
                if self.r.random() < 0.3:
                    items.append("")
            return "\n".join(items)
        if r < 0.7:
            return self.table()
        if r < 0.74:
            return self.r.choice(["***", "---", "___", " - - -", "* * *", "-- -"])
        if r < 0.8:
            tag = self.r.choice(["<div>", "<script>", "<pre>", "<!-- x", "<?x", "<!X", "<![CDATA[", "<table>", "<custom-tag a=1>", "</div>"])
            return tag + "\n" + self.text() + "\n" + self.r.choice(["", "</div>", "-->", "?>", ">", "]]>", "</script>"])
        if r < 0.87:
            lab = self.label()
            return f"[{lab}]:{self.r.choice([' ', '', '\n'])}{self.r.choice(URLS)}{self.r.choice([' ', '\n'])}{self.r.choice(TITLES)}"
        if r < 0.94:
            inner = self.block(depth + 1)
            lines = inner.split("\n")
            rest = [("    " if self.r.random() < 0.8 else "") + line for line in lines[1:]]
            return f"[^{self.note()}]: " + lines[0] + ("\n" + "\n".join(rest) if rest else "")
        return self.block(depth + 1) + "\n" + self.block(depth + 1)

    def document(self):
        blocks = [self.block() for _ in range(self.r.randint(1, 6))]
        seps = [self.r.choice(["\n\n", "\n", "\n\n\n", "\n \n"]) for _ in blocks]
        return "".join(b + s for b, s in zip(blocks, seps))


def mutate(rng, data):
    data = bytearray(data)
    for _ in range(rng.randint(0, 4)):
        if not data:
            break
        op = rng.random()
        i = rng.randrange(len(data))
        if op < 0.25:
            del data[i]
        elif op < 0.45:
            data.insert(i, data[i])
        elif op < 0.6:
            j = rng.randrange(len(data))
            data[i], data[j] = data[j], data[i]
        elif op < 0.75:
            data.insert(i, rng.choice(b" \t\n\r>*-_[]()!`~|\\:&#<"))
        elif op < 0.8:
            data.insert(i, 0)
        elif op < 0.85:
            data[i:i] = rng.choice([b"\xff", b"\xc3", b"\xe2\x80", b"\xed\xa0\x80", b"\xf4\x90\x80\x80", b"\xc0\xaf"])
        elif op < 0.9:
            data[i:i] = b"\t"
        else:
            j = rng.randrange(len(data))
            a, b = sorted((i, j))
            data[a:a] = data[a:b][:64]
    return bytes(data)


def line_endings(rng, text):
    r = rng.random()
    if r < 0.7:
        return text
    if r < 0.8:
        return text.replace(b"\n", b"\r\n")
    if r < 0.88:
        return text.replace(b"\n", b"\r")
    out = bytearray()
    for c in text:
        if c == 10:
            out += rng.choice([b"\n", b"\r\n", b"\r"])
        else:
            out.append(c)
    return bytes(out)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("spec")
    parser.add_argument("out")
    parser.add_argument("--count", type=int, default=20000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--prefix", default="fuzz")
    parser.add_argument("--max-size", type=int, default=4096)
    options = parser.parse_args()

    rng = random.Random(options.seed)
    spec = [body for _, body in mdc.read(options.spec)]
    records = []
    for n in range(options.count):
        gen = Gen(rng)
        r = rng.random()
        if r < 0.6:
            data = gen.document().encode("utf-8")
        elif r < 0.85:
            data = b"".join(rng.choice(spec) for _ in range(rng.randint(1, 4)))
        else:
            data = gen.document().encode("utf-8") + rng.choice(spec)
        if rng.random() < 0.6:
            data = mutate(rng, data)
        data = line_endings(rng, data)
        if rng.random() < 0.03:
            data = b"\xef\xbb\xbf" + data
        if rng.random() < 0.1 and data.endswith(b"\n"):
            data = data.rstrip(b"\n")
        records.append((f"{options.prefix}/{n}", data[: options.max_size]))
    print(mdc.write(options.out, records), "records")


if __name__ == "__main__":
    main()
