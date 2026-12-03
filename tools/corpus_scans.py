"""Builds corpus/scans.mdc: subjects for cmark-gfm's re2c scanners.

A record's bytes are "<scanner name>\\n<subject>", the input of the oracle's
--scan mode (see scan_run.py). For every scanner the subjects are:
- suffixes of the spec examples where the parser could call it: each line
  from its first non-space byte, and the text after the characters that
  start the construct it matches ('<', '&', quotes, pipes and so on);
- hand-picked edge cases for each rule, with all their prefixes;
- seeded random strings built from the scanner's alphabet, many of them
  near-matches made by a small grammar, with NUL, CR and invalid UTF-8
  mixed in.

The output is deterministic for a given seed.

Usage: python -I corpus_scans.py <corpus/spec.mdc> <corpus/scans.mdc>
       [--seed N] [--random N]
"""

import argparse
import random
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdc  # noqa: E402

SCANNERS = [
    "scheme", "autolink_uri", "autolink_email", "html_tag",
    "liberal_html_tag", "html_comment", "html_pi", "html_declaration",
    "html_cdata", "html_block_start", "html_block_start_7",
    "html_block_end_1", "html_block_end_2", "html_block_end_3",
    "html_block_end_4", "html_block_end_5", "link_title", "spacechars",
    "atx_heading_start", "setext_heading_line", "open_code_fence",
    "close_code_fence", "entity", "dangerous_url", "footnote_definition",
    "table_start", "table_cell", "table_cell_end", "table_row_end",
    "tasklist",
]

# Scanners the block parser calls on the current line: their subjects end
# with the line. The others see the rest of the inline text.
LINE_SCANNERS = {
    "html_block_start", "html_block_start_7", "html_block_end_1",
    "html_block_end_2", "html_block_end_3", "html_block_end_4",
    "html_block_end_5", "atx_heading_start", "setext_heading_line",
    "open_code_fence", "close_code_fence", "footnote_definition",
    "table_start", "table_cell", "table_cell_end", "table_row_end",
    "tasklist",
}
INLINE_CAP = 64

# Where a scanner is worth calling in an example, besides line starts: right
# after one of these strings, or at one of these bytes.
AFTER = {
    "scheme": [b"<", b"(", b"]("],
    "autolink_uri": [b"<"],
    "autolink_email": [b"<"],
    "html_tag": [b"<"],
    "liberal_html_tag": [b"<"],
    "html_comment": [b"<!"],
    "html_pi": [b"<?"],
    "html_declaration": [b"<!"],
    "html_cdata": [b"<!["],
    "spacechars": [b")", b">", b"]", b'"', b"'"],
    "dangerous_url": [b"(", b"<"],
    "table_cell": [b"|"],
    "table_row_end": [b"|"],
}
AT = {
    "html_block_start": b"<",
    "html_block_start_7": b"<",
    "link_title": b"\"'(",
    "entity": b"&",
    "table_cell_end": b"|",
    "tasklist": b"-+*0123456789",
}

SPACE = [b" ", b"\t", b"\x0b", b"\x0c", b"\r", b"\n"]
NOISE = [
    b"\x00", b"\r", b"\n", b"\r\n", b"\t", b"\x0b", b"\x0c", b" ",
    b"\x80", b"\xbf", b"\xc0\x80", b"\xc1\xbf", b"\xc2", b"\xc2\xa0",
    b"\xdf\xbf", b"\xe0\x80\x80", b"\xe0\x9f\xbf", b"\xe0\xa0\x80",
    b"\xe2\x82\xac", b"\xe2\x82", b"\xed\x9f\xbf", b"\xed\xa0\x80",
    b"\xee\x80\x80", b"\xef\xbf\xbf", b"\xf0\x8f\xbf\xbf",
    b"\xf0\x90\x80\x80", b"\xf0\x9f\x98\x80", b"\xf0\x9f\x98",
    b"\xf4\x8f\xbf\xbf", b"\xf4\x90\x80\x80", b"\xf5\x80\x80\x80",
    b"\xf8", b"\xfe", b"\xff", "é".encode(), "Ж".encode(),
]

BLOCK_NAMES = (
    "address article aside base basefont blockquote body caption center "
    "col colgroup dd details dialog dir div dl dt fieldset figcaption "
    "figure footer form frame frameset h1 h2 h3 h4 h5 h6 head header hr "
    "html iframe legend li link main menu menuitem nav noframes ol "
    "optgroup option p param section source title summary table tbody td "
    "tfoot th thead tr track ul").split()
RAW_NAMES = ["script", "pre", "textarea", "style"]
OTHER_NAMES = [
    "a", "b", "span", "x-y", "h7", "h", "scrip", "scripts", "texta", "pr",
    "di", "divs", "col1", "tablex", "basefon", "menuitems", "figcaptions",
    "blockquotes", "A1", "z9-", "abc-def-1",
]


def utf8_len(data, i):
    """The length of the valid UTF-8 sequence at i, or 0, as re2c sees it."""
    lead = data[i]
    if lead < 0x80:
        return 1
    size = 2 if lead < 0xE0 else 3 if lead < 0xF0 else 4
    try:
        data[i:i + size].decode("utf-8")
    except UnicodeDecodeError:
        return 0
    return size


def reads_past_end(name, subject):
    """Whether the C scanner reads past the NUL terminator (undefined).

    Only table_cell's [^|\\r\\n] and tasklist's `.` take NUL, so only they
    can step over the terminator. Such subjects get no golden result.
    """
    if name == "table_cell":
        i = 0
        while i < len(subject):
            c = subject[i]
            if c == 0x7C and not (i > 0 and subject[i - 1] == 0x5C):
                return False
            if c in (0x0D, 0x0A):
                return False
            size = utf8_len(subject, i)
            if size == 0:
                return False
            i += size
        return True
    if name == "tasklist":
        return re.fullmatch(rb"[ \t\x0b\x0c]*[0-9]+", subject) is not None
    return False


def safe(name, subject):
    """The subject, ended so the C scanner stays inside it."""
    if reads_past_end(name, subject):
        subject += b"\n" if name == "table_cell" else b" "
    return subject


def spec_subjects(name, text):
    """Suffixes of one example where `name` is worth calling."""
    lines = text.splitlines(keepends=True)
    offset = 0
    starts = set()
    line_end = {}
    for line in lines:
        end = offset + len(line)
        stripped = len(line) - len(line.lstrip(b" \t"))
        for i in range(offset, end):
            line_end[i] = end
        if name in LINE_SCANNERS or name in ("spacechars", "scheme",
                                             "dangerous_url"):
            starts.add(offset + stripped)
            if name in ("tasklist", "table_start", "table_cell",
                        "table_cell_end", "table_row_end"):
                starts.add(offset)
        offset = end
    for i in range(len(text)):
        for before in AFTER.get(name, []):
            if text[max(0, i - len(before)):i] == before:
                starts.add(i)
        if text[i] in AT.get(name, b""):
            starts.add(i)
        # spacechars: where a run of spaces starts.
        if (name == "spacechars" and text[i] in b" \t\n"
                and (i == 0 or text[i - 1] not in b" \t\n")):
            starts.add(i)
    for i in sorted(starts):
        if i >= len(text):
            continue
        if name in LINE_SCANNERS:
            yield text[i:line_end[i]]
        else:
            yield text[i:i + INLINE_CAP]


def edge_cases():
    """Hand-picked subjects for each rule, by scanner."""
    cases = {
        "scheme": [
            b"http:", b"a:", b"ab:", b"a1:", b"a.b+c-d:", b"1a:", b"-a:",
            b"a" * 32 + b":", b"a" * 33 + b":", b"a" * 31 + b":",
            b"h\x00:", b"ht tp:", b"MAILTO:x", b"a::",
        ],
        "autolink_uri": [
            b"http://a>", b"a:>", b"ab:>", b"irc://x y>", b"x:<a>",
            b"http://\xc3\xa9>", b"http://\xc3>", b"http://\xed\xa0\x80>",
            b"http://a\x00>", b"http://a\x7f>", b"m:a\\>", b"a" * 33 + b":>",
            b"a" * 32 + b":x>",
        ],
        "autolink_email": [
            b"a@b>", b"a@b.c>", b"a.b@c-d.e>", b"a@-b>", b"a@b->", b"a@b..c>",
            b"a@.b>", b"@b>", b"a@b", b"a@" + b"b" * 63 + b">",
            b"a@" + b"b" * 64 + b">", b"a@b" + b"-" * 61 + b"c>",
            b"a@b" + b"-" * 62 + b"c>", b"a@b.>", b"a+b@c.d.e.f>",
            b"!#$%&'*+/=?^_`{|}~-@x>", b"a b@c>", b"a@b_c>", b"a@1>",
        ],
        "html_tag": [
            b"a>", b"a/>", b"a />", b"a\n>", b"/a>", b"/a >", b"/a\t\n>",
            b"/a/>", b"a b>", b"a b=c>", b"a b = c>", b"a b='c'>",
            b'a b="c">', b"a b='>'>", b"a b=c/>", b"a b=c />", b"a b= >",
            b"a b=>", b"a b c d>", b"a _b:c.d-e>", b"a 1b>", b"a b=c d=e>",
            b"a b='c'd>", b"a b=`c`>", b"a b=c<d>", b"a b=\"c\x00\">",
            b"a b='\xc3\xa9'>", b"a b='\xc3'>", b"a b=\xc3\xa9>",
            b"a-1 b>", b"1a>", b"a\x0bb>", b"a\x0b>", b"a\r\nb\r\n=\r\nc>",
            b"A B=C>", b"a/ >", b"a//>", b"a b==c>", b"a :b>", b"a b'>",
        ],
        "liberal_html_tag": [
            b">", b"a>", b">>", b"a>b>", b"a>\n>", b"a\x00>", b"a\xff>",
            b"\xc3\xa9>", b"\xc3>", b"a>b", b"\n>",
        ],
        "html_comment": [
            b"-->", b"--->", b"---->", b"----->", b"-- -->", b"-- --->",
            b"-- ---->", b"--a-->", b"--a->-->", b"--a--b-->", b"--a---b-->",
            b"--a--->", b"--a---->", b"--\x00-->", b"--\xc3\xa9-->",
            b"--\xc3-->", b"--a--!>", b"-a-->", b"--", b"--a", b"--a--",
        ],
        "html_pi": [
            b"?>", b"a?>", b"??>", b"???>", b"?a?>", b">", b">>", b"a",
            b"?", b"??", b"a?", b"a??b", b"?\x00", b"a\x00", b"?\xc3\xa9",
            b"?\xc3", b"\xff", b"a\nb?>",
        ],
        "html_declaration": [
            b"A ", b"DOCTYPE html>", b"A\tb", b"A\n", b"AB", b"a b",
            b"A >", b"A b>c", b"A \x00", b"A \xc3\xa9", b"A \xc3", b"A\x0b",
            b"ELEMENT br EMPTY>",
        ],
        "html_cdata": [
            b"CDATA[", b"cdata[x", b"CDATA[x]]>", b"CDATA[]", b"CDATA[]]",
            b"CDATA[]]]", b"CDATA[]]]]>", b"CDATA[]a", b"CDATA[]]a",
            b"CDATA[]>", b"CDATA[\x00", b"CDATA[a\xc3", b"CDATA[a\xc3\xa9",
            b"CDATA", b"CDAT[",
        ],
        "html_block_start": [
            b"<script>", b"<script ", b"<SCRIPT\n", b"<script/>", b"<scripts>",
            b"<pre>", b"<pre", b"<textarea\t", b"<style\x0b", b"</script>",
            b"<!--", b"<!-", b"<?", b"<!A", b"<!a", b"<![CDATA[", b"<![cdata[",
            b"<![CDATA", b"<div>", b"<div/>", b"<div/", b"</div>", b"<div ",
            b"<DIV\r", b"<divs>", b"<h1>", b"<h7>", b"<colgroup>", b"<col>",
            b"<menuitem/>", b"<p>", b"<pa>", b"<", b"</", b"< div>",
        ],
        "html_block_start_7": [
            b"<a>\n", b"<a>", b"<a> \t\x0c\n", b"<a>\x0b\n", b"<a>\r",
            b"<a>\n\n", b"<a>x\n", b"</a>\n", b"</a >\r\n", b"<a b='c'>\n",
            b"<a/>\n", b"<a\n>\n", b"<div>\n", b"<a> \n x",
        ],
        "html_block_end_1": [
            b"</script>", b"x</pre>", b"</PRE>", b"</textarea>x</style>",
            b"</style", b"</pre>\n</pre>", b"\xc3\xa9</pre>", b"\xc3</pre>",
            b"\x00</pre>", b"</pre1>", b"</ pre>", b"</pre >",
        ],
        "html_block_end_2": [
            b"-->", b"--->", b"a-->b-->", b"-->\n-->", b"\xff-->", b"-- >",
        ],
        "html_block_end_3": [b"?>", b"a?>b?>", b"?>\n?>", b"? >", b"\xc3?>"],
        "html_block_end_4": [b">", b"a>b>", b">\n>", b"\x00>", b"\xc3>"],
        "html_block_end_5": [
            b"]]>", b"]]]>", b"a]]>b]]>", b"]]>\n]]>", b"] ]>", b"\xed\xa0\x80]]>",
        ],
        "link_title": [
            b'""', b'"a"', b'"a\\"b"', b'"\\"', b'"\\\\"', b'"\\\\\\""',
            b'"a"b"', b'"\x00"', b"''", b"'a\\'b'", b"()", b"(a)", b"(a(b)",
            b"(a\\(b)", b"(a\\)b)", b"(a\\))", b"(\\()", b'"\xc3\xa9"',
            b'"\xc3"', b'"a\nb"', b"(a\\)", b"x", b'"', b"(", b'"\\a"',
        ],
        "spacechars": [b" ", b" \t\x0b\x0c\r\nx", b"x ", b"\x00", b"\xc2\xa0"],
        "atx_heading_start": [
            b"# ", b"#\t", b"#\n", b"#\r", b"#\r\n", b"###### x", b"####### x",
            b"#x", b"# \t \tx", b"#\x0b", b"######\n",
        ],
        "setext_heading_line": [
            b"=\n", b"===\r", b"-\n", b"--- \t\n", b"= =\n", b"-=\n", b"==",
            b"--\x0b\n", b"=\t\r\n",
        ],
        "open_code_fence": [
            b"```\n", b"``\n", b"```", b"````a b\n", b"```a`b\n", b"~~~a`~\n",
            b"~~~~~\n", b"```\x00\n", b"```\xc3\xa9\n", b"```\xc3\n",
            b"~~~\xff\n", b"```\r", b"~~~ ~~~\r\n",
        ],
        "close_code_fence": [
            b"```\n", b"```", b"`````  \t\n", b"~~~\r", b"``` a\n", b"~~~\x0b\n",
            b"``~\n", b"~~\n",
        ],
        "entity": [
            b"&amp;", b"&a;", b"&ab;", b"&" + b"a" * 32 + b";",
            b"&" + b"a" * 33 + b";", b"&#1;", b"&#1234567;", b"&#12345678;",
            b"&#x1;", b"&#X123456;", b"&#x1234567;", b"&#x;", b"&#;", b"&#xg;",
            b"&1a;", b"&a1;", b"&a", b"&a-b;",
        ],
        "dangerous_url": [
            b"javascript:", b"JavaScript:x", b"vbscript:", b"file:", b"data:",
            b"data:image/png", b"DATA:IMAGE/GIF", b"data:image/jpeg",
            b"data:image/webp", b"data:image/svg", b"data:image/", b"data:imag",
            b"javascript", b"java script:",
        ],
        "footnote_definition": [
            b"[^a]:", b"[^a]: \t x", b"[^]:", b"[^a b]:", b"[^a\tb]:",
            b"[^a\x0bb]:", b"[^a]", b"[^a]x", b"[^\xc3\xa9]:", b"[^\xc3]:",
            b"[^a\x00]:", b"[^^]:",
        ],
        "table_start": [
            b"-\n", b"|-|\n", b"|-\n", b"-|\n", b"|\n", b"||\n", b"-||\n",
            b":-:\n", b"::\n", b"| :--- | ---: |\r\n", b"-|-\r", b" -\n",
            b"\t|-\n", b"|-| \x0b\x0c\n", b"- -\n", b"-:-\n", b"|-|-|-|\n",
            b"---", b"| --- |\n",
        ],
        "table_cell": [
            b"a|", b"a\\|b|", b"\\\\|", b"a\nb", b"a\rb", b"a\x00b\n",
            b"\xc3\xa9|", b"\xc3|", b"|", b"\\|\n", b"a\\\n", b"a\xff\n",
        ],
        "table_cell_end": [b"|", b"| \t\x0b\x0c", b"|\n", b"a", b"|\r"],
        "table_row_end": [b"\n", b"\r\n", b"\r", b" \t\x0b\x0c\n", b" \r", b"a\n"],
        "tasklist": [
            b"- [ ] ", b"- [x] a", b"- [X]\t", b"* [ ] ", b"+ [ ] ",
            b"1. [ ] ", b"1) [x] ", b"12 [ ] ", b"1 [ ] ", b"1  [ ] ",
            b"1\x00 [ ] ", b"1\xc3\xa9 [ ] ", b"1\xc3 [ ] ", b"1\n [ ] ",
            b"1\r [ ] ", b"  - [ ] ", b"-[ ] ", b"- [ ]", b"- [ ]\n", b"- [] ",
            b"- [y] ", b"\x0b-\x0c[ ]\x0b", b"a. [ ] ",
        ],
    }
    out = {}
    for name in SCANNERS:
        subjects = [b""]
        for case in cases.get(name, []):
            for end in range(len(case) + 1):
                subjects.append(case[:end])
            subjects += [case + b"\n", case + b"x", case + b"\x00x"]
        out[name] = subjects
    return out


class Random:
    """Random subjects from per-scanner alphabets and small grammars."""

    def __init__(self, seed):
        self.rng = random.Random(seed)

    def pick(self, items):
        return self.rng.choice(items)

    def chance(self, p):
        return self.rng.random() < p

    def count(self, mean):
        """A small count, geometric with the given mean."""
        n = 0
        while self.rng.random() < mean / (mean + 1):
            n += 1
        return n

    def tokens(self, alphabet, mean=4, noise=0.08):
        """Random tokens of the alphabet, some of them NOISE."""
        out = bytearray()
        for _ in range(self.count(mean)):
            out += self.pick(NOISE) if self.chance(noise) else self.pick(alphabet)
        return bytes(out)

    def run(self, chars, low, high):
        return bytes(self.pick(chars) for _ in range(self.rng.randint(low, high)))

    def spaces(self, low=0, high=3, chars=b" \t\x0b\x0c\r\n"):
        return self.run(chars, low, high)

    def case(self, text):
        mode = self.rng.random()
        if mode < 0.6:
            return text
        if mode < 0.8:
            return text.upper()
        return bytes(c ^ 0x20 if self.chance(0.5) and chr(c).isalpha() else c
                     for c in text)

    def mutate(self, data, alphabet):
        """Inserts, deletes or replaces a few bytes, or cuts the tail."""
        data = bytearray(data)
        for _ in range(1 + self.count(0.7)):
            kind = self.rng.randrange(5)
            pos = self.rng.randint(0, len(data))
            if kind == 0:
                data[pos:pos] = self.pick(NOISE)
            elif kind == 1:
                data[pos:pos] = self.pick(alphabet)
            elif kind == 2 and data:
                del data[min(pos, len(data) - 1)]
            elif kind == 3 and data:
                data[min(pos, len(data) - 1)] = self.rng.randrange(256)
            else:
                del data[pos:]
        return bytes(data)

    # Grammars of near-matches, by scanner.

    def scheme_text(self):
        first = self.pick(b"aZh" if self.chance(0.9) else b"1-.")
        rest = self.run(b"azAZ09.+-", *self.pick([(0, 3), (1, 8), (29, 33)]))
        return bytes([first]) + rest

    def tag(self):
        if self.chance(0.25):
            return (b"/" + self.tag_name() + self.spaces(0, 2)
                    + self.pick([b">", b">", b"/>", b""]))
        out = bytearray(self.tag_name())
        for _ in range(self.count(1.2)):
            out += self.spaces(1, 2) if self.chance(0.9) else b""
            out += self.attr_name()
            if self.chance(0.6):
                out += self.spaces(0, 1) + b"=" + self.spaces(0, 1)
                out += self.attr_value()
        out += self.spaces(0, 2)
        out += self.pick([b">", b">", b"/>", b"/", b"", b" />"])
        return bytes(out)

    def tag_name(self):
        if self.chance(0.3):
            return self.case(self.pick(BLOCK_NAMES + RAW_NAMES + OTHER_NAMES)
                             .encode())
        return (bytes([self.pick(b"aZq" if self.chance(0.95) else b"1-_")])
                + self.run(b"az09-", 0, 4))

    def attr_name(self):
        return (bytes([self.pick(b"aZ_:" if self.chance(0.95) else b"1-.")])
                + self.run(b"aZ09:._-", 0, 3))

    def attr_value(self):
        inner = [b"a", b" ", b">", b"'", b'"', b"=", b"\n", b"`", b"<", b"/"]
        kind = self.rng.randrange(3)
        if kind == 0:
            return b"'" + self.tokens(inner, 2) + self.pick([b"'", b"'", b""])
        if kind == 1:
            return b'"' + self.tokens(inner, 2) + self.pick([b'"', b'"', b""])
        return self.tokens([b"a", b"b1", b"/", b"\xc3\xa9", b"-", b"`", b"="],
                           1.5)

    def label(self):
        size = self.pick([0, 1, 1, 2, 2, 3, 5, 5, 61, 62, 63, 64, 65])
        body = self.run(b"aZ09-", size, size)
        if body and self.chance(0.7):
            body = b"a" + body[1:]
        if len(body) > 1 and self.chance(0.7):
            body = body[:-1] + b"z"
        return body

    def subject(self, name):
        """One random subject for the named scanner."""
        make = getattr(self, "gen_" + name)
        data, alphabet = make()
        if self.chance(0.35):
            data = self.mutate(data, alphabet)
        return safe(name, data)

    def gen_scheme(self):
        alphabet = [b"a", b"Z", b"0", b".", b"+", b"-", b":", b"/", b" "]
        return (self.scheme_text() + self.pick([b":", b":", b"", b"::"])
                + self.tokens(alphabet, 1)), alphabet

    def gen_autolink_uri(self):
        alphabet = [b"a", b"/", b"?", b"=", b"%", b"<", b">", b" ", b"\\",
                    b"`", b'"', b"\xc3\xa9", b":", b"\x7f"]
        return (self.scheme_text() + self.pick([b":", b":", b""])
                + self.tokens(alphabet, 3)
                + self.pick([b">", b">", b""])), alphabet

    def gen_autolink_email(self):
        local = list(b"aZ0.!#$%&'*+/=?^_`{|}~-") + list(b"@ <>\\")
        alphabet = [bytes([c]) for c in local]
        out = self.run(b"aZ0.!#$%&'*+/=?^_`{|}~-", 0, 5)
        out += b"@" if self.chance(0.9) else b""
        out += b".".join(self.label() for _ in range(1 + self.count(0.6)))
        out += self.pick([b">", b">", b".>", b"", b"x"])
        return out, alphabet + [b".", b"-"]

    def gen_html_tag(self):
        alphabet = [b"<", b">", b"/", b"=", b"'", b'"', b" ", b"a", b"1",
                    b"-", b"_", b":", b".", b"`"]
        return self.tag(), alphabet

    def gen_liberal_html_tag(self):
        alphabet = [b"a", b">", b" ", b"\n", b"<", b"/", b"\xc3\xa9"]
        return self.tokens(alphabet, 5), alphabet

    def gen_html_comment(self):
        alphabet = [b"-", b"--", b"---", b">", b"->", b"-->", b"a", b" ",
                    b"\n", b"<!--", b"--!>", b"!"]
        prefix = b"--" if self.chance(0.85) else self.pick([b"-", b"", b"- -"])
        return prefix + self.tokens(alphabet, 4), alphabet

    def gen_html_pi(self):
        alphabet = [b"?", b">", b"?>", b"??", b"a", b" ", b"\n", b"<"]
        return self.tokens(alphabet, 4), alphabet

    def gen_html_declaration(self):
        alphabet = [b"a", b" ", b">", b"\n", b"!", b"-", b"A", b"\t"]
        head = self.run(b"AZD", 0, 4) if self.chance(0.9) else b"a"
        return (head + self.spaces(0, 2)
                + self.tokens(alphabet, 3)), alphabet

    def gen_html_cdata(self):
        alphabet = [b"]", b"]]", b"]]>", b">", b"a", b"]>", b" ", b"\n"]
        head = self.pick([b"CDATA[", b"CDATA[", b"CDATA[", b"cdata[",
                          b"CdAtA[", b"CDATA", b"CDAT[", b""])
        return head + self.tokens(alphabet, 4), alphabet

    def gen_html_block_start(self):
        alphabet = [b"<", b"/", b"!", b"?", b"-", b"[", b">", b" ", b"a"]
        head = self.pick([b"", b"", b"", b"/", b"!", b"?", b"![", b"!-",
                          b"!--", b"![CDATA[", b"![cdata[", b"!D", b"!d"])
        name = self.case(self.pick(BLOCK_NAMES + RAW_NAMES + OTHER_NAMES)
                         .encode()) if self.chance(0.85) else b""
        tail = self.pick([b" ", b"\t", b"\x0b", b"\x0c", b"\r", b"\n", b">",
                          b"/>", b"/", b"x", b"1", b"-", b"", b"\x00"])
        return b"<" + head + name + tail + self.tokens(alphabet, 1), alphabet

    def gen_html_block_start_7(self):
        alphabet = [b"<", b">", b"/", b"=", b"'", b" ", b"a", b"\n", b"\t"]
        tail = self.run(b" \t\x0c\x0b\n\rx", 0, 2)
        if self.chance(0.7):
            tail += self.pick([b"\n", b"\r", b"\r\n"])
        return b"<" + self.tag() + tail, alphabet

    def end_alphabet(self, closers):
        return closers + [b"a", b" ", b"\n", b"<", b">", b"/", b"\xc3\xa9"]

    def gen_html_block_end_1(self):
        closers = [b"</script>", b"</SCRIPT>", b"</pre>", b"</textarea>",
                   b"</style>", b"</styles>", b"</div>", b"</pre",
                   b"< /pre>", b"</Style>"]
        alphabet = self.end_alphabet(closers)
        return self.tokens(alphabet, 3), alphabet

    def gen_html_block_end_2(self):
        alphabet = self.end_alphabet([b"-->", b"--", b"-", b"--->"])
        return self.tokens(alphabet, 4), alphabet

    def gen_html_block_end_3(self):
        alphabet = self.end_alphabet([b"?>", b"?", b"??>"])
        return self.tokens(alphabet, 4), alphabet

    def gen_html_block_end_4(self):
        alphabet = self.end_alphabet([b">"])
        return self.tokens(alphabet, 4), alphabet

    def gen_html_block_end_5(self):
        alphabet = self.end_alphabet([b"]]>", b"]]", b"]", b"]]]>"])
        return self.tokens(alphabet, 4), alphabet

    def gen_link_title(self):
        alphabet = [b'"', b"'", b"(", b")", b"\\", b'\\"', b"\\'", b"\\(",
                    b"\\)", b"\\\\", b"a", b" ", b"\n", b"\\a", b"\xc3\xa9"]
        opener = self.pick([b'"', b"'", b"(", b'"', b"'", b"(", b"x"])
        return opener + self.tokens(alphabet, 4), alphabet

    def gen_spacechars(self):
        alphabet = SPACE + [b"a", b"\xc2\xa0"]
        return self.tokens(alphabet, 3), alphabet

    def gen_atx_heading_start(self):
        alphabet = [b" ", b"\t", b"\r", b"\n", b"a", b"#", b"\x0b"]
        return (b"#" * self.rng.randint(0, 8)
                + self.tokens(alphabet, 2)), alphabet

    def gen_setext_heading_line(self):
        alphabet = [b" ", b"\t", b"=", b"-", b"\r", b"\n", b"a", b"\x0b"]
        fill = self.pick([b"=", b"-"])
        return (fill * self.rng.randint(0, 5)
                + self.tokens(alphabet, 2)), alphabet

    def gen_open_code_fence(self):
        alphabet = [b"a", b" ", b"`", b"~", b"\r", b"\n", b"\t", b"\xc3\xa9"]
        fill = self.pick([b"`", b"~"])
        return (fill * self.rng.randint(1, 6)
                + self.tokens(alphabet, 3)), alphabet

    def gen_close_code_fence(self):
        alphabet = [b" ", b"\t", b"\x0b", b"\r", b"\n", b"a", b"`", b"~"]
        fill = self.pick([b"`", b"~"])
        tail = self.tokens(alphabet, 2)
        if self.chance(0.5):
            tail = (self.spaces(0, 2, b" \t")
                    + self.pick([b"\n", b"\r", b"\r\n"]) + tail)
        return fill * self.rng.randint(1, 6) + tail, alphabet

    def gen_entity(self):
        alphabet = [b"&", b"#", b"x", b"X", b"a", b"F", b"9", b";", b"g"]
        kind = self.rng.randrange(3)
        if kind == 0:
            body = (b"#" + self.pick([b"x", b"X"])
                    + self.run(b"09afAFg", *self.pick([(0, 2), (5, 8)])))
        elif kind == 1:
            body = b"#" + self.run(b"0159a", *self.pick([(0, 2), (6, 9)]))
        else:
            body = (bytes([self.pick(b"aZ1")])
                    + self.run(b"azAZ09", *self.pick([(0, 3), (30, 33)])))
        return (b"&" + body + self.pick([b";", b";", b"", b"x"])), alphabet

    def gen_dangerous_url(self):
        alphabet = [b"a", b":", b"/", b"png", b"x", b" "]
        head = self.pick([b"javascript:", b"vbscript:", b"file:", b"data:",
                          b"data:image/", b"data:image/png", b"data:image/gif",
                          b"data:image/jpeg", b"data:image/webp",
                          b"data:image/svg", b"http:"])
        head = self.case(head)
        if self.chance(0.3):
            head = head[:self.rng.randint(0, len(head))]
        return head + self.tokens(alphabet, 1), alphabet

    def gen_footnote_definition(self):
        alphabet = [b"a", b"]", b" ", b"\t", b"\x0b", b"\x0c", b":", b"^",
                    b"[", b"\xc3\xa9"]
        head = b"[^" if self.chance(0.9) else self.pick([b"[", b"^", b"[ ^"])
        label = self.tokens([b"a", b"b", b"1", b"\xc3\xa9", b"^", b"["], 2)
        end = self.pick([b"]:", b"]:", b"]", b":", b"] :"])
        return (head + label + end + self.spaces(0, 2, b" \t\x0b")
                + self.tokens(alphabet, 1)), alphabet

    def gen_table_start(self):
        alphabet = [b"|", b":", b"-", b"--", b" ", b"\t", b"\x0b", b"\x0c",
                    b"\r\n", b"\n", b"\r", b"a"]
        cells = []
        for _ in range(1 + self.count(1)):
            cells.append(self.spaces(0, 1, b" \t\x0b\x0c")
                         + self.pick([b"", b":"])
                         + b"-" * self.rng.randint(0, 3)
                         + self.pick([b"", b":"])
                         + self.spaces(0, 1, b" \t\x0b\x0c"))
        out = (self.pick([b"", b"|"]) + b"|".join(cells)
               + self.pick([b"", b"|"]) + self.spaces(0, 1, b" \t\x0b")
               + self.pick([b"\n", b"\r\n", b"\n", b"\r", b""]))
        return out + self.tokens(alphabet, 0.5), alphabet

    def gen_table_cell(self):
        alphabet = [b"a", b"|", b"\\|", b"\\", b"\\\\", b" ", b"\r", b"\n",
                    b"\x00", b"\xc3\xa9", b"`"]
        return self.tokens(alphabet, 4), alphabet

    def gen_table_cell_end(self):
        alphabet = [b"|", b" ", b"\t", b"\x0b", b"\x0c", b"\r", b"\n", b"a"]
        return (self.pick([b"|", b"|", b"", b"a"])
                + self.tokens(alphabet, 2)), alphabet

    def gen_table_row_end(self):
        alphabet = [b" ", b"\t", b"\x0b", b"\x0c", b"\n", b"\r\n", b"\r", b"a",
                    b"|"]
        return (self.spaces(0, 3, b" \t\x0b\x0c")
                + self.tokens(alphabet, 1.5)), alphabet

    def gen_tasklist(self):
        alphabet = [b" ", b"\t", b"-", b"*", b"+", b"1", b".", b")", b"[",
                    b"]", b"x", b"X", b"[ ]", b"[x]", b"\n"]
        marker = self.pick([b"-", b"+", b"*", b"1.", b"1)", b"-", b"1.",
                            b"1", b"12", b"123.", b"a", b"1\xc3\xa9",
                            b"1\x00", b"1\n", b"1\r", b"", b"0"])
        box = self.pick([b"[ ]", b"[x]", b"[X]", b"[ ]", b"[x]", b"[y]",
                         b"[]", b"[  ]", b"[", b""])
        blank = b" \t\x0b\x0c"
        out = (self.spaces(0, 2, blank) + marker
               + self.spaces(*self.pick([(0, 2), (1, 2), (1, 2)]), blank)
               + box
               + self.spaces(*self.pick([(0, 2), (1, 2), (1, 2)]), blank))
        return out + self.tokens(alphabet, 1), alphabet


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("spec")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--random", type=int, default=3200,
                        help="random subjects per scanner")
    options = parser.parse_args()

    examples = [data for _, data in mdc.read(options.spec)]
    edges = edge_cases()
    rng = Random(options.seed)
    records = []
    counts = {"s": 0, "e": 0, "r": 0}

    def add(kind, name, subjects, seen):
        for subject in subjects:
            subject = safe(name, subject)
            if subject not in seen:
                seen.add(subject)
                counts[kind] += 1
                records.append((f"{kind}{counts[kind]}",
                                name.encode() + b"\n" + subject))

    for name in SCANNERS:
        seen = set()
        add("s", name, (subject for text in examples
                        for subject in spec_subjects(name, text)), seen)
        add("e", name, edges[name], seen)
        add("r", name, (rng.subject(name) for _ in range(options.random)),
            seen)
    print(mdc.write(options.output, records), "records")


if __name__ == "__main__":
    main()
