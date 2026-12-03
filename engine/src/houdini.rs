//! houdini_html_u.c: HTML entity decoding.

/// houdini_unescape_ent: decodes the entity `src` starts with (the text
/// after '&'), appending its bytes. Returns how many bytes of `src` it
/// used, 0 when `src` starts with no entity (nothing is appended then).
pub fn unescape_ent(out: &mut Vec<u8>, src: &[u8]) -> usize {
    let _ = (out, src);
    todo!()
}

/// houdini_unescape_html: false, with nothing appended, when `src` is not
/// empty and has no '&'; otherwise appends `src` decoded and returns true.
pub fn unescape_html(out: &mut Vec<u8>, src: &[u8]) -> bool {
    let _ = (out, src);
    todo!()
}

/// houdini_unescape_html_f: appends `src` decoded, or as is.
pub fn unescape_html_f(out: &mut Vec<u8>, src: &[u8]) {
    let _ = (out, src);
    todo!()
}
