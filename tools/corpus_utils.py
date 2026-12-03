"""Builds corpus/utils.mdc: subjects for the character class, UTF-8 and
HTML entity functions, for the util oracle and engine/tests/utils.rs.

A record is "<function>/<group>/<label>" with the bytes
"<function>\\n<subject>". The subjects: the spec examples, every named entity
with and without ';', numeric entities around every boundary, hand-picked
and random invalid UTF-8, and text in many scripts for case folding. The
random part is seeded, so the output is the same on every run.

Usage: python -I corpus_utils.py <cmark-gfm checkout> <corpus/spec.mdc>
       <corpus/utils.mdc>
"""

import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_case_fold  # noqa: E402
import gen_entities  # noqa: E402
import mdc  # noqa: E402

SEED = 20261204
RANDOM_COUNT = 200
ENTITY_GROUP = 16

BYTE_FUNCTIONS = [
    "iterate",
    "check",
    "case_fold",
    "unescape_html",
    "unescape_html_f",
]
CTYPE_FUNCTIONS = ["isspace", "ispunct", "isalnum", "isdigit", "isalpha"]
CODE_POINT_FUNCTIONS = ["encode_char", "is_space", "is_punctuation"]


class Corpus:
    def __init__(self):
        self.records = []
        self.ids = set()

    def add(self, function, group, label, subject):
        if isinstance(subject, str):
            subject = subject.encode("utf-8")
        ident = f"{function}/{group}/{label}"
        base, n = ident, 1
        while ident in self.ids:
            n += 1
            ident = f"{base}~{n}"
        self.ids.add(ident)
        self.records.append((ident, function.encode("ascii") + b"\n" + subject))


def label(subject, limit=40):
    """A readable id part: printable ASCII as is, other bytes as \\xNN."""
    if isinstance(subject, str):
        subject = subject.encode("utf-8")
    text = "".join(
        chr(b) if 0x21 <= b < 0x7F and b != 0x5C else f"\\x{b:02x}"
        for b in subject)
    if not text:
        return "(empty)"
    return text if len(text) <= limit else text[:limit] + "..."


def utf8(cp):
    """The standard UTF-8 form of any value below 0x200000, surrogates too."""
    if cp < 0x80:
        return bytes([cp])
    if cp < 0x800:
        return bytes([0xC0 | cp >> 6, 0x80 | cp & 0x3F])
    if cp < 0x10000:
        return bytes([0xE0 | cp >> 12, 0x80 | cp >> 6 & 0x3F, 0x80 | cp & 0x3F])
    return bytes([0xF0 | cp >> 18, 0x80 | cp >> 12 & 0x3F,
                  0x80 | cp >> 6 & 0x3F, 0x80 | cp & 0x3F])


def overlong(cp, length):
    """`cp` in `length` bytes, more than it needs."""
    if length == 2:
        return bytes([0xC0 | cp >> 6, 0x80 | cp & 0x3F])
    if length == 3:
        return bytes([0xE0 | cp >> 12, 0x80 | cp >> 6 & 0x3F, 0x80 | cp & 0x3F])
    return bytes([0xF0 | cp >> 18, 0x80 | cp >> 12 & 0x3F,
                  0x80 | cp >> 6 & 0x3F, 0x80 | cp & 0x3F])


# Byte sequences UTF-8 decoders get wrong: overlong forms, surrogates, values
# past 0x10FFFF, stray and truncated sequences, the 5 and 6 byte forms.
SEQUENCES = [
    b"\x00", b"\x7f", b"\x80", b"\xbf", b"\xc0", b"\xc1", b"\xc2", b"\xdf",
    b"\xe0", b"\xef", b"\xf0", b"\xf4", b"\xf5", b"\xf7", b"\xf8", b"\xfb",
    b"\xfc", b"\xfd", b"\xfe", b"\xff",
    b"\xc0\x80", b"\xc0\xaf", b"\xc1\xbf", b"\xc2\x80", b"\xdf\xbf",
    b"\xe0\x80\x80", b"\xe0\x80\xaf", b"\xe0\x9f\xbf", b"\xe0\xa0\x80",
    b"\xed\x9f\xbf", b"\xed\xa0\x80", b"\xed\xaf\xbf", b"\xed\xb0\x80",
    b"\xed\xbf\xbf", b"\xed\xa0\x80\xed\xb0\x80", b"\xee\x80\x80",
    b"\xef\xbf\xbd", b"\xef\xbf\xbe", b"\xef\xbf\xbf", b"\xef\xb7\x90",
    b"\xf0\x80\x80\x80", b"\xf0\x80\x80\xaf", b"\xf0\x8f\xbf\xbf",
    b"\xf0\x90\x80\x80", b"\xf3\xbf\xbf\xbf", b"\xf4\x8f\xbf\xbf",
    b"\xf4\x90\x80\x80", b"\xf4\xbf\xbf\xbf", b"\xf5\x80\x80\x80",
    b"\xf7\xbf\xbf\xbf", b"\xf8\x88\x80\x80\x80", b"\xfb\xbf\xbf\xbf\xbf",
    b"\xfc\x84\x80\x80\x80\x80", b"\xfd\xbf\xbf\xbf\xbf\xbf",
    b"\xe2\x82", b"\xe2", b"\xf0\x9f", b"\xf0\x9f\x98", b"\xf0\x9f\x98\x80",
    b"\xe2\x82\xac", b"\xc3\xa4", b"\xc3", b"\x80\x80", b"\xbf\xbf\xbf",
    b"\xc3\xc3\xa4", b"\xe2\xe2\x82\xac", b"\xf0\xf0\x9f\x98\x80",
    b"\xc3A", b"\xe2A\xac", b"\xe2\x82A", b"\xf0\x9fA\x80", b"\xf0\x9f\x98A",
    b"\xe0\xa0", b"\xed\xa0", b"\xf4\x90", b"\xf0\x8f",
]

# Text in many scripts, with the case folding special cases: ß, ẞ, İ, ǰ,
# ΐ, ς, ſ, the Kelvin and Angstrom signs, ligatures, Cherokee (which folds to
# upper case), Georgian Mtavruli, Deseret, Osage, Adlam and more.
SCRIPTS = [
    "Hello, World! The QUICK brown fox JUMPS over the lazy dog.",
    "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞß àáâãäåæçèéêëìíîïðñòóôõöøùúûüýþÿ Ÿ µ",
    "ĀāĂăĄąĆćĈĉ ĲĳĴĵ ĹĺĻļ ŁłŃń Ŋŋ Œœ Ŵŵ ſ ŉ ǅ ǆ Ǆ ǈ ǋ ǲ ǰ Ǳ",
    "Ɓ Ɔ Ɖ Ɛ Ɣ Ɩ Ɯ Ɲ Ʃ Ʊ Ʒ Ȼ Ƚ Ⱥ Ⱦ Ɐ Ɑ Ɒ Ɫ Ɽ Ʌ Ʉ Ɋ",
    "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ αβγδεζηθικλμνξοπρστυφχψω ς ΐ ΰ ϐ ϑ ϕ ϖ ϰ ϱ ϴ ϵ Ϗ ͅ",
    "ἈἉἊἋἌἍἎἏ ᾈᾉᾊ ᾼ ῌ ῼ ᾲ ᾳ ᾴ ᾶ ᾷ ῒ ΐ ῖ ῗ ῢ ΰ ῤ ῦ ῧ ῲ ῳ ῴ ῶ ῷ Ὑ ὐ",
    "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ абвгдеёжзийклмнопрстуфхцчшщъыьэюя Ѐ Ѡ Ҁ Ҋ Ӂ Ӏ Ԁ Ԯ",
    "ԱԲԳԴԵԶԷԸԹ աբգդեզէըթ և ﬓ ﬔ ﬕ ﬖ ﬗ",
    "ႠႡႢႣ Ⴧ Ⴭ ᲐᲑᲒᲓ ᲽᲾᲿ ⴀⴁ ქართული",
    "ᎠᎡᎢ ᏰᏱᏲᏳᏴᏵ ᏸᏹᏺᏻᏼᏽ ꭰꭱꭲ ꮿ",
    "ḀḁḂḃ ẖ ẗ ẘ ẙ ẚ ẛ ẞ Ạạ Ỹỹ Ỽ Ỿ",
    "Ω Ω K K Å Å Ⅎ ⅎ Ⅰ Ⅱ Ⅻ ⅰ Ↄ Ⓐ Ⓩ ⓐ",
    "Ⰰ Ⰱ Ⱟ ⰰ Ⱡ Ɫ Ᵽ Ɽ Ⲁ Ⳣ Ⳬ Ⳳ",
    "Ꙁ Ꙭ Ꚁ Ꚛ Ꜣ Ꜯ Ꜳ Ꝺ Ᵹ Ꞁ Ꞌ Ɥ Ɦ Ɜ Ɡ Ɬ Ɪ Ʞ Ʇ Ʝ Ꭓ Ꞵ Ꟊ Ꟶ",
    "ﬀ ﬁ ﬂ ﬃ ﬄ ﬅ ﬆ ＡＢＣＺ ａｂｃｚ",
    "𐐀𐐁𐐧 𐐨𐑏 𐒰𐓓 𐓘𐓻 𐕰 𐖼 𐲀𐲲 𐳀𐳲 𑢠𑢿 𑣀𑣟 𖹀𖹟 𖹠𖹿 𞤀𞤡 𞤢𞥃",
    "İstanbul ıi̇I DİYARBAKIR",
    "日本語のテキスト 中文文本 한국어 텍스트",
    "हिन्दी पाठ বাংলা ਪੰਜਾਬੀ தமிழ் తెలుగు ಕನ್ನಡ മലയാളം සිංහල",
    "العربية فارسی اردو עברית ܣܘܪܝܝܐ ދިވެހި",
    "ไทย ລາວ ဗမာ ខ្មែរ ᮞᮥᮔ᮪ᮓ ꦗꦮ",
    "ግዕዝ ᠮᠣᠩᠭᠣᠯ ᚠᚢᚦ ᚁᚂ ⴰⵎⴰⵣⵉⵖ ꕙꔤ ߒߞߏ",
    "😀👍🏽👨‍👩‍👧 🇺🇦 ❤️ ✓ ∑ ∞ ≠ ← → ⌘",
    "﻿​‌‍  ­͏�\U000e0001",
]

# Values around the classes, the encoding lengths and the clamps.
CODE_POINTS = [
    -2147483648, -65503, -4097, -256, -223, -129, -128, -95, -2, -1, 0, 9,
    10, 11, 12, 13, 31, 32, 33, 47, 48, 64, 65, 126, 127, 128, 160, 161, 2047,
    2048, 5760, 8192, 8202, 8239, 12288, 55295, 55296, 57343, 57344, 65533,
    65534, 65535, 65536, 113823, 1114111, 1114112, 2097152, 2147483647,
]

NUMERIC_VALUES = [
    0, 1, 8, 9, 10, 13, 31, 32, 38, 60, 65, 127, 128, 159, 160, 255, 256,
    0x7FF, 0x800, 0xD7FF, 0xD800, 0xDBFF, 0xDC00, 0xDFFF, 0xE000, 0xFFFC,
    0xFFFD, 0xFFFE, 0xFFFF, 0x10000, 0x1F600, 0x10FFFE, 0x10FFFF, 0x110000,
    0x110001, 0x1FFFFF, 0x7FFFFF, 0xFFFFFF, 0xFFFFFFF, 0x10000000, 99999999,
    10**8, 10**9, 2**31 - 1, 2**31, 2**32, 10**20,
]

# Subjects for unescape_ent. None has an entity name, a NUL, then the ';'
# (see undefined()).
NAMED = [
    "", ";", "a", "a;", "a;b;", "am;", "amp", "amp;", "AMP;", "Amp;", "aMp;",
    "amp ;", " amp;", "amp;amp;", "ampx;", "amp;\0", "\0amp;", "am\0p;",
    "a\0;", "\0;", "\0\0;", "x\0lt;", "lt", "lt;", "lt;lt;", "LT;", "not", "not;", "notin;",
    "notinva;", "notinvz;", "nbsp;", "NotEqualTilde;", "nvlt;", "zwnj;",
    "AElig;", "aelig;", "AELIG;", "zzzz;", "AAAA;", "0;", "1;", "_;", "&amp;",
    "a b;", "ab;", "\xe4uml;", "Auml;", "auml;", "AUML;",
    "CounterClockwiseContourIntegral;", "CounterClockwiseContourIntegra;",
    "CounterClockwiseContourIntegralx;", "x" * 30 + ";", "x" * 31 + ";",
    "x" * 32 + ";", "x" * 33, "copy 2024", "copy;2024", "copy", "#",
    "#;", "#x", "#x;", "#X;", "#1", "#12", "#1;", "#a;", "#xg;", "#x\0;",
    "#x0\0;", "#x\0\0\0;", "#\0;", "#x\0", "#x\0\0\0\0\0\0\0\0;", "# 1;",
    "#-1;", "#+1;", "#1 ;", "#0;", "#00000000;", "#000000000;",
    "#x00000000;", "#x000000000;", "#" + "9" * 20 + ";", "#x" + "F" * 20 + ";",
    "#0000000001;", "#x0000000041;", "#１;", "#x1F600;", "#xd800;",
    "#xD800;", "#xdFfF;", "#X41;", "#x41", "#x41 ;", "#65;65;", "#38;#38;",
]

HTML = [
    "", "a", "abc", "&", "&&", "&&&", "a&", "&a", "&amp;", "&amp", "&amp;amp;",
    "x&amp;y&lt;z&gt;", "&#;", "&#x;", "&#38;", "&#38;#38;", "&#0;",
    "&#xFFFF;", "&#xFFFE;", "&#xD800;", "&#1234567890;", "&copy 2024",
    "&copy;2024", "AT&T", "a & b", "&;", "&#", "&#x", "\0", "a\0&amp;\0",
    "&nbsp;&nbsp;", b"\xff&amp;\xfe", b"&amp;\xc3", "&äuml;", "&am\0p;", "&#x\0;",
    "&#x41;&#X41;&#65;", "&NotEqualTilde;&ngE;", "&amp;&", "&&amp;",
    "tail&", "&\n", "\n&amp;\n", "&#9;&#10;&#13;", "&#128;&#159;",
]


def spec_records(corpus, spec):
    for ident, markdown in mdc.read(spec):
        for function in ["check", "case_fold", "unescape_html"]:
            corpus.add(function, "spec", ident, markdown)
        if any(b >= 0x80 for b in markdown):
            corpus.add("iterate", "spec", ident, markdown)
        at = markdown.find(b"&")
        while at >= 0:
            corpus.add("unescape_ent", "spec", f"{ident}@{at}",
                       markdown[at + 1:at + 49])
            at = markdown.find(b"&", at + 1)


def entity_records(corpus, entities):
    # Every name with ';', a few in a record, so that the decoded output is
    # short enough for the golden to show it. Then every name without ';',
    # by first letter.
    names = [name for name, _ in entities]
    for start in range(0, len(names), ENTITY_GROUP):
        group = names[start:start + ENTITY_GROUP]
        corpus.add("unescape_html", "entities", f"{group[0]}-{group[-1]}",
                   "".join(f"&{name};" for name in group))
    groups = {}
    for name in names:
        groups.setdefault(name[0], []).append(name)
    for first, group in sorted(groups.items()):
        corpus.add("unescape_html", "bare", first,
                   "".join(f"&{name} " for name in group) + "&" + group[-1])


def numeric_forms(value):
    yield f"#{value};"
    yield f"#{value}"
    yield f"#{value} ;"
    yield f"#{value}x"
    if value < 10**8:
        yield f"#{value:08d};"
    if value < 10**9:
        yield f"#{value:09d};"
    yield f"#x{value:x};"
    yield f"#X{value:X};"
    yield f"#x{value:X}"
    mixed = "".join(c.upper() if i % 2 else c for i, c in enumerate(f"{value:x}"))
    yield f"#X{mixed};"
    if value < 16**8:
        yield f"#x{value:08x};"
    if value < 16**9:
        yield f"#x{value:09X};"


def numeric_records(corpus):
    seen = set()
    for value in NUMERIC_VALUES:
        for subject in numeric_forms(value):
            if subject not in seen:
                seen.add(subject)
                corpus.add("unescape_ent", "numeric", label(subject), subject)
        corpus.add("unescape_html", "numeric", str(value),
                   f"a&#{value};b&#x{value:x};c&#X{value:X}")


def fixed_records(corpus):
    for subject in NAMED:
        corpus.add("unescape_ent", "named", label(subject), subject)
    for subject in HTML:
        corpus.add("unescape_html", "html", label(subject), subject)
        corpus.add("unescape_html_f", "html", label(subject), subject)
    for sequence in SEQUENCES:
        for subject in [sequence, b"A" + sequence, sequence + b"A",
                        b"A" + sequence + b"\xe2\x82\xac" + sequence]:
            for function in ["iterate", "check", "case_fold"]:
                corpus.add(function, "sequence", label(subject), subject)
    for cp in [0, 0x7F, 0x80, 0x7FF, 0x800, 0xFFFF, 0x10000, 0x10FFFF]:
        for length in [2, 3, 4]:
            if cp < [0x800, 0x10000, 0x200000][length - 2]:
                subject = overlong(cp, length)
                for function in ["iterate", "check", "case_fold"]:
                    corpus.add(function, "overlong", label(subject), subject)
    for number, text in enumerate(SCRIPTS):
        for function in ["iterate", "check", "case_fold"]:
            corpus.add(function, "script", str(number), text)
    for value in CODE_POINTS:
        for function in CODE_POINT_FUNCTIONS:
            corpus.add(function, "value", str(value), str(value))
    for function in CTYPE_FUNCTIONS:
        corpus.add(function, "bytes", "all", bytes(range(256)))
        corpus.add(function, "bytes", "text", "Hello, World! 123\t\n\x0b\x0c\r_~")


def case_fold_records(corpus, table):
    # Every code point the switch folds, with its neighbours, grouped by
    # its 256 block.
    blocks = {}
    for cp in sorted(table):
        block = blocks.setdefault(cp >> 8, [])
        for near in [cp - 1, cp, cp + 1]:
            if near not in block and not 0xD800 <= near < 0xE000:
                block.append(near)
    for block, cps in sorted(blocks.items()):
        corpus.add("case_fold", "table", f"{block:04x}xx",
                   b"".join(utf8(cp) for cp in cps))


def undefined(src, names):
    """Whether houdini_unescape_ent(src) looks up an entity name followed
    by a NUL and more. The C strncmp() stops at the NUL, then the C reads the
    entity name's byte at the ';' index, past its end: undefined (MSVC
    matches when that byte is the string's padding). The Rust never matches
    there, so such subjects stay out of the corpus.
    """
    if len(src) >= 3 and src[:1] == b"#":
        return False
    for i in range(2, min(len(src), 32)):
        if src[i] == 0x20:
            return False
        if src[i] == 0x3B:
            name = src[:i]
            return 0 in name and name[:name.index(0)] in names
    return False


def undefined_anywhere(subject, names):
    """undefined() for the subject itself and after every '&' in it."""
    return undefined(subject, names) or any(
        undefined(subject[at + 1:], names)
        for at in range(len(subject)) if subject[at] == 0x26)


def random_piece(rng, entities):
    kind = rng.randrange(16)
    if kind == 0:
        return bytes([rng.randrange(0x20, 0x7F)])
    if kind == 1:
        return rng.choice([b"&", b"#", b";", b"x", b"X", b" ", b"&#", b"&#x"])
    if kind == 2:
        return bytes(rng.choice(b"0123456789abcdefABCDEF")
                     for _ in range(rng.randrange(1, 11)))
    if kind == 3:
        name = rng.choice(entities)[0]
        return name[:rng.randrange(1, len(name) + 1)].encode("ascii")
    if kind == 4:
        return b"\0"
    if kind == 5:
        return bytes([rng.randrange(0x80, 0xC0)])
    if kind == 6:
        return bytes([rng.randrange(0xC0, 0x100)])
    if kind in (7, 8):
        cp = rng.choice([rng.randrange(0x80, 0x800),
                         rng.randrange(0x800, 0x10000),
                         rng.randrange(0x10000, 0x110000)])
        if 0xD800 <= cp < 0xE000:
            cp = 0xFFFD
        return utf8(cp)
    if kind == 9:
        return utf8(rng.randrange(0xD800, 0xE000))
    if kind == 10:
        length = rng.choice([2, 3, 4])
        below = [0x80, 0x800, 0x10000][length - 2]
        return overlong(rng.randrange(0, below), length)
    if kind == 11:
        # Past 0x10FFFF.
        return utf8(rng.randrange(0x110000, 0x200000))
    if kind == 12:
        full = utf8(rng.randrange(0x80, 0x110000))
        return full[:rng.randrange(1, len(full))]
    if kind == 13:
        value = rng.randrange(0, 10**rng.randrange(1, 11))
        return f"&#{value}".encode("ascii") + rng.choice([b";", b"", b" "])
    if kind == 14:
        value = rng.randrange(0, 16**rng.randrange(1, 10))
        return f"&#x{value:x}".encode("ascii") + rng.choice([b";", b"", b"\0;"])
    name = rng.choice(entities)[0]
    return f"&{name}".encode("ascii") + rng.choice([b";", b"", b" ;", b"x;"])


def random_records(corpus, entities):
    rng = random.Random(SEED)
    names = {name.encode("ascii") for name, _ in entities}
    number = 0
    while number < RANDOM_COUNT:
        subject = b"".join(random_piece(rng, entities)
                           for _ in range(rng.randrange(1, 13)))
        # unescape_ent gets the text after an '&': start with an entity.
        entity = random_piece(rng, entities).lstrip(b"&") + subject
        if undefined_anywhere(subject, names) or undefined(entity, names):
            continue
        for function in BYTE_FUNCTIONS:
            corpus.add(function, "random", str(number), subject)
        corpus.add("unescape_ent", "random", str(number), entity)
        number += 1


def main():
    root = Path(sys.argv[1]) / "src"
    entities = gen_entities.parse(
        (root / "entities.inc").read_text(encoding="ascii"))
    table = gen_case_fold.parse(
        (root / "case_fold_switch.inc").read_text(encoding="ascii"))
    corpus = Corpus()
    spec_records(corpus, sys.argv[2])
    entity_records(corpus, entities)
    numeric_records(corpus)
    fixed_records(corpus)
    case_fold_records(corpus, table)
    random_records(corpus, entities)
    names = {name.encode("ascii") for name, _ in entities}
    for ident, data in corpus.records:
        if undefined_anywhere(data.split(b"\n", 1)[1], names):
            raise ValueError(f"{ident} hits the undefined lookup")
    print(mdc.write(sys.argv[3], corpus.records), "records")


if __name__ == "__main__":
    main()
