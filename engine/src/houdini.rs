//! houdini_html_u.c: HTML entity decoding.

mod entities;

use crate::utf8;
use entities::{ENTITIES, MAX_LENGTH, MIN_LENGTH};

/// S_lookup_entity: the bytes of the entity named `name`.
///
/// It takes the same probes as the C binary search (S_lookup). The C
/// compares with strncmp, which stops at a NUL in `name`; when what comes
/// before that NUL is an entity name, the C then reads past the end of that
/// name to check it ends there, which is undefined (MSVC builds match when
/// that byte is the string's padding). The port never matches there.
fn lookup(name: &[u8]) -> Option<&'static [u8]> {
    let until_nul = match name.iter().position(|&b| b == 0) {
        Some(nul) => &name[..nul],
        None => name,
    };
    let mut low = 0;
    let mut hi = ENTITIES.len() - 1;
    let mut i = ENTITIES.len() / 2;
    loop {
        let (entity, bytes) = ENTITIES[i];
        // strncmp(name, entity, name.len()) > 0: entity names have no NUL,
        // and when `name` is a prefix of `entity` it is 0, not greater.
        let greater = until_nul > entity;
        if until_nul == entity && until_nul.len() == name.len() {
            return Some(bytes);
        } else if !greater && i > low {
            let mut j = i - (i - low) / 2;
            if j == i {
                j -= 1;
            }
            hi = i - 1;
            i = j;
        } else if greater && i < hi {
            let mut j = i + (hi - i) / 2;
            if j == i {
                j += 1;
            }
            low = i + 1;
            i = j;
        } else {
            return None;
        }
    }
}

/// strchr("0123456789ABCDEFabcdef", c) != NULL: strchr finds the string's
/// own terminator, so NUL counts as a hex digit, worth 23.
fn is_hex_digit(c: u8) -> bool {
    c == 0 || c.is_ascii_hexdigit()
}

/// houdini_unescape_ent: decodes the entity `src` starts with (the text
/// after '&'), appending its bytes. Returns how many bytes of `src` it
/// used, 0 when `src` starts with no entity (nothing is appended then).
///
/// Numeric entities need at least 3 bytes and take one to eight digits, the
/// value clamped at 0x110000 while counting; a NUL counts as a hex digit
/// worth 23. 0, surrogates and values past 0x10FFFF become U+FFFD, and the
/// bytes come from utf8::encode_char(), so &#xFFFF; is the single byte 0xFF.
/// Named ones need their ';' at index 2 to 31 of `src`, with no ' ' before.
pub fn unescape_ent(out: &mut Vec<u8>, src: &[u8]) -> usize {
    let size = src.len();
    if size >= 3 && src[0] == b'#' {
        let mut codepoint: i32 = 0;
        let mut num_digits = 0;
        let mut i = 0;
        if src[1].is_ascii_digit() {
            i = 1;
            while i < size && src[i].is_ascii_digit() {
                codepoint = codepoint * 10 + i32::from(src[i] - b'0');
                // Keep counting digits, but avoid the overflow.
                codepoint = codepoint.min(0x110000);
                i += 1;
            }
            num_digits = i - 1;
        } else if src[1] == b'x' || src[1] == b'X' {
            i = 2;
            while i < size && is_hex_digit(src[i]) {
                codepoint = codepoint * 16 + i32::from((src[i] | 32) % 39) - 9;
                codepoint = codepoint.min(0x110000);
                i += 1;
            }
            num_digits = i - 2;
        }
        if (1..=8).contains(&num_digits) && i < size && src[i] == b';' {
            if codepoint == 0 || (0xD800..0xE000).contains(&codepoint) || codepoint >= 0x110000 {
                codepoint = 0xFFFD;
            }
            utf8::encode_char(codepoint, out);
            return i + 1;
        }
    } else {
        let size = size.min(MAX_LENGTH);
        for i in MIN_LENGTH..size {
            if src[i] == b' ' {
                break;
            }
            if src[i] == b';' {
                if let Some(bytes) = lookup(&src[..i]) {
                    out.extend_from_slice(bytes);
                    return i + 1;
                }
                break;
            }
        }
    }
    0
}

/// houdini_unescape_html: false, with nothing appended, when `src` is not
/// empty and has no '&'; otherwise appends `src` decoded and returns true.
pub fn unescape_html(out: &mut Vec<u8>, src: &[u8]) -> bool {
    let size = src.len();
    let mut i = 0;
    while i < size {
        let org = i;
        i += src[i..].iter().position(|&b| b == b'&').unwrap_or(size - i);
        if i > org {
            if org == 0 {
                if i >= size {
                    return false;
                }
                out.reserve(size);
            }
            out.extend_from_slice(&src[org..i]);
        }
        if i >= size {
            break;
        }
        i += 1;
        let used = unescape_ent(out, &src[i..]);
        i += used;
        // Not really an entity.
        if used == 0 {
            out.push(b'&');
        }
    }
    true
}

/// houdini_unescape_html_f: appends `src` decoded, or as is.
pub fn unescape_html_f(out: &mut Vec<u8>, src: &[u8]) {
    if !unescape_html(out, src) {
        out.extend_from_slice(src);
    }
}
