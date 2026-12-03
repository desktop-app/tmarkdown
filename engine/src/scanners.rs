//! The re2c scanners of cmark-gfm's src/scanners.re and
//! extensions/ext_scanners.re. Each one matches at the start of `s`: the
//! subject the C scanner sees, which ends where `s` ends (the C NUL
//! terminator). It returns the length of the match, or 0 for none, exactly
//! as the C function does.

/// _scan_scheme.
pub fn scheme(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_autolink_uri.
pub fn autolink_uri(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_autolink_email.
pub fn autolink_email(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_tag.
pub fn html_tag(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_liberal_html_tag.
pub fn liberal_html_tag(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_comment.
pub fn html_comment(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_pi.
pub fn html_pi(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_declaration.
pub fn html_declaration(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_cdata.
pub fn html_cdata(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_start.
pub fn html_block_start(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_start_7.
pub fn html_block_start_7(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_end_1.
pub fn html_block_end_1(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_end_2.
pub fn html_block_end_2(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_end_3.
pub fn html_block_end_3(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_end_4.
pub fn html_block_end_4(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_html_block_end_5.
pub fn html_block_end_5(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_link_title.
pub fn link_title(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_spacechars.
pub fn spacechars(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_atx_heading_start.
pub fn atx_heading_start(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_setext_heading_line.
pub fn setext_heading_line(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_open_code_fence.
pub fn open_code_fence(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_close_code_fence.
pub fn close_code_fence(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_entity.
pub fn entity(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_dangerous_url.
pub fn dangerous_url(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_footnote_definition.
pub fn footnote_definition(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_table_start.
pub fn table_start(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_table_cell.
pub fn table_cell(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_table_cell_end.
pub fn table_cell_end(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_table_row_end.
pub fn table_row_end(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_tasklist.
pub fn tasklist(s: &[u8]) -> usize {
    let _ = s;
    todo!()
}

/// _scan_at(scanner, chunk, offset): scans `s` from `offset`, 0 past its end.
pub fn scan_at(scanner: fn(&[u8]) -> usize, s: &[u8], offset: usize) -> usize {
    if offset > s.len() {
        0
    } else {
        scanner(&s[offset..])
    }
}

/// _ext_scan_at(scanner, ptr, len, offset): as scan_at, but 0 at the end too.
pub fn ext_scan_at(scanner: fn(&[u8]) -> usize, s: &[u8], offset: usize) -> usize {
    if offset >= s.len() {
        0
    } else {
        scanner(&s[offset..])
    }
}
