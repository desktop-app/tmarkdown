//! The parts of buffer.c and chunk.h the parser uses, on byte vectors and
//! ranges. A C strbuf is NUL-terminated, so a read one past its end gives 0.

use crate::ctype::{is_punct, is_space};

/// buf->ptr[i], which is the terminating NUL at i == size.
#[inline]
pub fn at(buf: &[u8], i: usize) -> u8 {
    buf.get(i).copied().unwrap_or(0)
}

/// cmark_strbuf_drop.
pub fn drop_front(buf: &mut Vec<u8>, n: usize) {
    if n > 0 {
        let n = n.min(buf.len());
        buf.drain(..n);
    }
}

/// cmark_strbuf_truncate.
pub fn truncate(buf: &mut Vec<u8>, len: isize) {
    let len = len.max(0) as usize;
    if len < buf.len() {
        buf.truncate(len);
    }
}

/// cmark_strbuf_rtrim.
pub fn rtrim(buf: &mut Vec<u8>) {
    while let Some(&c) = buf.last() {
        if !is_space(c) {
            break;
        }
        buf.pop();
    }
}

/// cmark_strbuf_trim.
pub fn trim(buf: &mut Vec<u8>) {
    if buf.is_empty() {
        return;
    }
    let i = buf.iter().take_while(|&&c| is_space(c)).count();
    drop_front(buf, i);
    rtrim(buf);
}

/// cmark_strbuf_normalize_whitespace.
pub fn normalize_whitespace(s: &mut Vec<u8>) {
    let mut last_char_was_space = false;
    let mut w = 0;
    for r in 0..s.len() {
        let c = s[r];
        if is_space(c) {
            if !last_char_was_space {
                s[w] = b' ';
                w += 1;
                last_char_was_space = true;
            }
        } else {
            s[w] = c;
            w += 1;
            last_char_was_space = false;
        }
    }
    truncate(s, w as isize);
}

/// cmark_strbuf_unescape: drops backslashes before ASCII punctuation.
pub fn unescape(buf: &mut Vec<u8>) {
    let mut w = 0;
    let mut r = 0;
    let size = buf.len();
    while r < size {
        if buf[r] == b'\\' && is_punct(at(buf, r + 1)) {
            r += 1;
        }
        buf[w] = buf[r];
        w += 1;
        r += 1;
    }
    truncate(buf, w as isize);
}

/// cmark_chunk_ltrim on data[start..start + len].
pub fn chunk_ltrim(data: &[u8], start: &mut usize, len: &mut usize) {
    while *len > 0 && is_space(data[*start]) {
        *start += 1;
        *len -= 1;
    }
}

/// cmark_chunk_rtrim on data[start..start + len].
pub fn chunk_rtrim(data: &[u8], start: usize, len: &mut usize) {
    while *len > 0 {
        if !is_space(data[start + *len - 1]) {
            break;
        }
        *len -= 1;
    }
}

/// cmark_chunk_trim on data[start..start + len].
pub fn chunk_trim(data: &[u8], start: &mut usize, len: &mut usize) {
    chunk_ltrim(data, start, len);
    chunk_rtrim(data, *start, len);
}
