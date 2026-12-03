//! utf8.c: UTF-8 decoding, validation, case folding and classes.

mod case_fold;

use crate::ctype;
use case_fold::CASE_FOLD;

/// What encode_unknown appends: U+FFFD.
const REPLACEMENT: &[u8] = "\u{FFFD}".as_bytes();

/// utf8proc_utf8class: the length of the sequence a byte starts, 0 for
/// continuation bytes and 0xF8..=0xFF.
static UTF8_CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut i = 0;
    while i < 256 {
        class[i] = match i {
            0x00..=0x7F => 1,
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 0,
        };
        i += 1;
    }
    class
};

/// encode_unknown.
fn encode_unknown(out: &mut Vec<u8>) {
    out.extend_from_slice(REPLACEMENT);
}

/// utf8proc_charlen: the sequence length by the first byte, once its
/// continuation bytes are there; minus the bytes left when there are fewer
/// than that, minus the index of the first byte that does not continue it.
fn charlen(s: &[u8]) -> i32 {
    let Some(&first) = s.first() else {
        return 0;
    };
    let length = UTF8_CLASS[first as usize] as usize;
    if length == 0 {
        return -1;
    }
    if length > s.len() {
        return -(s.len() as i32);
    }
    for (i, &byte) in s.iter().enumerate().take(length).skip(1) {
        if byte & 0xC0 != 0x80 {
            return -(i as i32);
        }
    }
    length as i32
}

/// utf8proc_valid: like charlen, by RFC 3629, for a non-empty `s` that
/// starts with a byte above 0x7F. An overlong form, a surrogate or a value
/// above 0x10FFFF is invalid as a whole sequence.
fn valid(s: &[u8]) -> i32 {
    let length = UTF8_CLASS[s[0] as usize] as i32;
    if length == 0 {
        return -1;
    }
    if length as usize > s.len() {
        return -(s.len() as i32);
    }
    let continues = |i: usize| s[i] & 0xC0 == 0x80;
    match length {
        2 => {
            if !continues(1) {
                return -1;
            }
            if s[0] < 0xC2 {
                return -length;
            }
        }
        3 => {
            if !continues(1) {
                return -1;
            }
            if !continues(2) {
                return -2;
            }
            if (s[0] == 0xE0 && s[1] < 0xA0) || (s[0] == 0xED && s[1] >= 0xA0) {
                return -length;
            }
        }
        4 => {
            if !continues(1) {
                return -1;
            }
            if !continues(2) {
                return -2;
            }
            if !continues(3) {
                return -3;
            }
            if (s[0] == 0xF0 && s[1] < 0x90) || (s[0] >= 0xF4 && (s[0] > 0xF4 || s[1] >= 0x90)) {
                return -length;
            }
        }
        _ => {}
    }
    length
}

/// cmark_utf8proc_iterate(str, str_len, &dst): the length of the sequence at
/// the start of `s` and its code point, or (-1, -1) when it is invalid.
pub fn iterate(s: &[u8]) -> (i32, i32) {
    let length = charlen(s);
    let byte = |i: usize| s[i] as i32;
    let uc = match length {
        1 => byte(0),
        2 => {
            let uc = ((byte(0) & 0x1F) << 6) + (byte(1) & 0x3F);
            if uc < 0x80 { -1 } else { uc }
        }
        3 => {
            let uc = ((byte(0) & 0x0F) << 12) + ((byte(1) & 0x3F) << 6) + (byte(2) & 0x3F);
            if uc < 0x800 || (0xD800..0xE000).contains(&uc) {
                -1
            } else {
                uc
            }
        }
        4 => {
            let uc = ((byte(0) & 0x07) << 18)
                + ((byte(1) & 0x3F) << 12)
                + ((byte(2) & 0x3F) << 6)
                + (byte(3) & 0x3F);
            if !(0x10000..0x110000).contains(&uc) {
                -1
            } else {
                uc
            }
        }
        // Empty, or not a whole sequence.
        _ => -1,
    };
    if uc < 0 { (-1, -1) } else { (length, uc) }
}

/// cmark_utf8proc_encode_char: appends the encoding of `uc`.
///
/// Quirks kept from the C: U+FFFE and U+FFFF become the single bytes 0xFE
/// and 0xFF, surrogates get their 3-byte form, values from 0x110000 up
/// become U+FFFD, and a negative value (the C asserts, release builds go on)
/// becomes its low byte.
pub fn encode_char(uc: i32, out: &mut Vec<u8>) {
    if uc < 0x80 {
        out.push(uc as u8);
    } else if uc < 0x800 {
        out.extend_from_slice(&[(0xC0 + (uc >> 6)) as u8, (0x80 + (uc & 0x3F)) as u8]);
    } else if uc == 0xFFFF {
        out.push(0xFF);
    } else if uc == 0xFFFE {
        out.push(0xFE);
    } else if uc < 0x10000 {
        out.extend_from_slice(&[
            (0xE0 + (uc >> 12)) as u8,
            (0x80 + ((uc >> 6) & 0x3F)) as u8,
            (0x80 + (uc & 0x3F)) as u8,
        ]);
    } else if uc < 0x110000 {
        out.extend_from_slice(&[
            (0xF0 + (uc >> 18)) as u8,
            (0x80 + ((uc >> 12) & 0x3F)) as u8,
            (0x80 + ((uc >> 6) & 0x3F)) as u8,
            (0x80 + (uc & 0x3F)) as u8,
        ]);
    } else {
        encode_unknown(out);
    }
}

/// cmark_utf8proc_check: appends `line`, replacing invalid sequences.
///
/// Each NUL becomes one U+FFFD. An invalid sequence becomes one U+FFFD that
/// covers its valid prefix (one byte for a stray byte, the whole sequence
/// for an overlong form, a surrogate or a value past 0x10FFFF), and a
/// sequence cut by the end of `line` takes all the bytes left, even ASCII.
pub fn check(out: &mut Vec<u8>, line: &[u8]) {
    let size = line.len();
    let mut i = 0;
    while i < size {
        let org = i;
        let mut charlen = 0;
        while i < size {
            let c = line[i];
            if c < 0x80 && c != 0 {
                i += 1;
            } else if c >= 0x80 {
                let length = valid(&line[i..]);
                if length < 0 {
                    charlen = -length as usize;
                    break;
                }
                i += length as usize;
            } else {
                // NUL is valid UTF-8, but rejected for security.
                charlen = 1;
                break;
            }
        }
        if i > org {
            out.extend_from_slice(&line[org..i]);
        }
        if i >= size {
            break;
        }
        encode_unknown(out);
        i += charlen;
    }
}

/// cmark_utf8proc_case_fold: appends the case folding of `s`.
///
/// Every byte where no valid sequence starts becomes one U+FFFD on its own,
/// so this replaces invalid input differently from check(). Folded code
/// points go through encode_char(), so U+FFFE and U+FFFF become single bytes.
pub fn case_fold(out: &mut Vec<u8>, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        let byte = s[i];
        if byte < 0x80 {
            // The switch folds exactly 'A'..='Z' below 0x80, as
            // tools/gen_case_fold.py checks.
            out.push(byte.to_ascii_lowercase());
            i += 1;
            continue;
        }
        let (length, c) = iterate(&s[i..]);
        if length < 0 {
            encode_unknown(out);
            i += 1;
            continue;
        }
        match CASE_FOLD.binary_search_by_key(&(c as u32), |&(key, _)| key) {
            Ok(index) => {
                for &folded in CASE_FOLD[index].1.iter().take_while(|&&v| v != 0) {
                    encode_char(folded as i32, out);
                }
            }
            Err(_) => encode_char(c, out),
        }
        i += length as usize;
    }
}

/// cmark_utf8proc_is_space: the Zs class, plus tab, LF, FF and CR.
pub fn is_space(uc: i32) -> bool {
    matches!(
        uc,
        9 | 10 | 12 | 13 | 32 | 160 | 5760 | 8192..=8202 | 8239 | 8287 | 12288
    )
}

/// cmark_utf8proc_is_punctuation: the P[cdefios] classes. Below 128 the C
/// checks the low byte of `uc`, so some negative values count too.
pub fn is_punctuation(uc: i32) -> bool {
    (uc < 128 && ctype::is_punct(uc as u8))
        || matches!(
            uc,
            161 | 167 | 171 | 182 | 183 | 187 | 191 | 894 | 903 | 1370..=1375 | 1417 | 1418 | 1470
                | 1472 | 1475 | 1478 | 1523 | 1524 | 1545 | 1546 | 1548 | 1549 | 1563 | 1566 | 1567
                | 1642..=1645 | 1748 | 1792..=1805 | 2039..=2041 | 2096..=2110 | 2142 | 2404 | 2405
                | 2416 | 2800 | 3572 | 3663 | 3674 | 3675 | 3844..=3858 | 3860 | 3898..=3901 | 3973
                | 4048..=4052 | 4057 | 4058 | 4170..=4175 | 4347 | 4960..=4968 | 5120 | 5741 | 5742
                | 5787 | 5788 | 5867..=5869 | 5941 | 5942 | 6100..=6102 | 6104..=6106 | 6144..=6154
                | 6468 | 6469 | 6686 | 6687 | 6816..=6822 | 6824..=6829 | 7002..=7008 | 7164..=7167
                | 7227..=7231 | 7294 | 7295 | 7360..=7367 | 7379 | 8208..=8231 | 8240..=8259
                | 8261..=8273 | 8275..=8286 | 8317 | 8318 | 8333 | 8334 | 8968..=8971 | 9001 | 9002
                | 10088..=10101 | 10181 | 10182 | 10214..=10223 | 10627..=10648 | 10712..=10715
                | 10748 | 10749 | 11513..=11516 | 11518 | 11519 | 11632 | 11776..=11822
                | 11824..=11842 | 12289..=12291 | 12296..=12305 | 12308..=12319 | 12336 | 12349
                | 12448 | 12539 | 42238 | 42239 | 42509..=42511 | 42611 | 42622 | 42738..=42743
                | 43124..=43127 | 43214 | 43215 | 43256..=43258 | 43310 | 43311 | 43359
                | 43457..=43469 | 43486 | 43487 | 43612..=43615 | 43742 | 43743 | 43760 | 43761
                | 44011 | 64830 | 64831 | 65040..=65049 | 65072..=65106 | 65108..=65121 | 65123
                | 65128 | 65130 | 65131 | 65281..=65283 | 65285..=65290 | 65292..=65295 | 65306
                | 65307 | 65311 | 65312 | 65339..=65341 | 65343 | 65371 | 65373 | 65375..=65381
                | 65792..=65794 | 66463 | 66512 | 66927 | 67671 | 67871 | 67903 | 68176..=68184
                | 68223 | 68336..=68342 | 68409..=68415 | 68505..=68508 | 69703..=69709 | 69819
                | 69820 | 69822..=69825 | 69952..=69955 | 70004 | 70005 | 70085..=70088 | 70093
                | 70200..=70205 | 70854 | 71105..=71113 | 71233..=71235 | 74864..=74868 | 92782
                | 92783 | 92917 | 92983..=92987 | 92996 | 113823
        )
}
