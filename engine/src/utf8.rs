//! utf8.c: UTF-8 decoding, validation, case folding and classes.

/// cmark_utf8proc_iterate(str, str_len, &dst): the length of the sequence at
/// the start of `s` and its code point, or (-1, -1) when it is invalid.
pub fn iterate(s: &[u8]) -> (i32, i32) {
    let _ = s;
    todo!()
}

/// cmark_utf8proc_encode_char: appends the encoding of `uc`.
pub fn encode_char(uc: i32, out: &mut Vec<u8>) {
    let _ = (uc, out);
    todo!()
}

/// cmark_utf8proc_check: appends `line`, replacing invalid sequences.
pub fn check(out: &mut Vec<u8>, line: &[u8]) {
    let _ = (out, line);
    todo!()
}

/// cmark_utf8proc_case_fold: appends the case folding of `s`.
pub fn case_fold(out: &mut Vec<u8>, s: &[u8]) {
    let _ = (out, s);
    todo!()
}

/// cmark_utf8proc_is_space.
pub fn is_space(uc: i32) -> bool {
    let _ = uc;
    todo!()
}

/// cmark_utf8proc_is_punctuation.
pub fn is_punctuation(uc: i32) -> bool {
    let _ = uc;
    todo!()
}
