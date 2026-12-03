//! The re2c scanners of cmark-gfm's src/scanners.re and
//! extensions/ext_scanners.re. Each one matches at the start of `s`: the
//! subject the C scanner sees, which ends where `s` ends (the C NUL
//! terminator). It returns the length of the match, or 0 for none, exactly
//! as the C function does.
//!
//! The generated C these port was built by re2c in UTF-8 mode with
//! case-insensitive strings, so:
//! - a negated class `[^...]` (and `.`) matches only a whole, valid UTF-8
//!   code point: an invalid or truncated sequence ends the match like an
//!   excluded byte does;
//! - every string literal, '...' or "...", ignores ASCII case (so "CDATA["
//!   and "[x]" do too); character classes like `[A-Z]` keep their case.
//!
//! re2c matches the longest prefix any rule accepts, the first rule winning
//! ties. Most rules here can only end in one place, so the matchers below
//! walk forward once; where several ends are possible they keep the last one.
//!
//! Most classes exclude NUL, so a NUL inside `s` ends a match like the
//! terminator does. `table_cell`'s `[^|\r\n]` and `tasklist`'s `.` accept
//! NUL: inside `s` they consume it as C does, but they never consume the
//! terminator itself, where the C code would read past the subject.

/// The byte the C scanner reads at `i`: the NUL terminator at `s.len()`.
#[inline]
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Skips the bytes from `i` on that `accept` takes. It rejects NUL, as every
/// class it is used for does, so stopping at the end of `s` is what the C
/// code does at its terminator.
#[inline]
fn skip(s: &[u8], mut i: usize, accept: impl Fn(u8) -> bool) -> usize {
    while i < s.len() && accept(s[i]) {
        i += 1;
    }
    i
}

/// Whether `s` has `prefix` at `i`, ignoring ASCII case.
#[inline]
fn has_at(s: &[u8], i: usize, prefix: &[u8]) -> bool {
    s.len() >= i + prefix.len() && s[i..i + prefix.len()].eq_ignore_ascii_case(prefix)
}

/// The length of the valid UTF-8 sequence at `i`, or 0: re2c's ranges, so
/// no overlong forms, surrogates or code points past U+10FFFF.
#[inline]
fn utf8_len(s: &[u8], i: usize) -> usize {
    let lead = at(s, i);
    if lead < 0x80 {
        return 1;
    }
    let (low, high, len) = match lead {
        0xC2..=0xDF => (0x80, 0xBF, 2),
        0xE0 => (0xA0, 0xBF, 3),
        0xE1..=0xEC | 0xEE..=0xEF => (0x80, 0xBF, 3),
        0xED => (0x80, 0x9F, 3),
        0xF0 => (0x90, 0xBF, 4),
        0xF1..=0xF3 => (0x80, 0xBF, 4),
        0xF4 => (0x80, 0x8F, 4),
        _ => return 0,
    };
    if !(low..=high).contains(&at(s, i + 1)) {
        return 0;
    }
    // The terminator is no continuation byte, so this stops at the end.
    for j in 2..len {
        if !(0x80..=0xBF).contains(&at(s, i + j)) {
            return 0;
        }
    }
    len
}

/// The length of the code point at `i` if a negated class takes it, or 0.
/// `excluded` names the ASCII bytes the class leaves out.
#[inline]
fn class_len(s: &[u8], i: usize, excluded: impl Fn(u8) -> bool) -> usize {
    let c = at(s, i);
    if c < 0x80 {
        usize::from(!excluded(c))
    } else {
        utf8_len(s, i)
    }
}

/// spacechar in scanners.re.
#[inline]
fn is_spacechar(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | 0x0B | 0x0C | b'\r' | b'\n')
}

/// spacechar in ext_scanners.re: no CR or LF there.
#[inline]
fn is_ext_spacechar(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | 0x0B | 0x0C)
}

#[inline]
fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

#[inline]
fn is_line_end(c: u8) -> bool {
    c == b'\r' || c == b'\n'
}

/// scheme [:], the end of the match.
fn scheme_end(s: &[u8]) -> Option<usize> {
    if !at(s, 0).is_ascii_alphabetic() {
        return None;
    }
    // [A-Za-z][A-Za-z0-9.+-]{1,31}: a longer run cannot reach the colon.
    let is_scheme_char = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-');
    let mut i = 1;
    while i < 32 && is_scheme_char(at(s, i)) {
        i += 1;
    }
    (i >= 2 && at(s, i) == b':').then_some(i + 1)
}

/// _scan_scheme.
pub fn scheme(s: &[u8]) -> usize {
    scheme_end(s).unwrap_or(0)
}

/// _scan_autolink_uri.
pub fn autolink_uri(s: &[u8]) -> usize {
    let Some(mut i) = scheme_end(s) else {
        return 0;
    };
    loop {
        let len = class_len(s, i, |c| c <= b' ' || c == b'<' || c == b'>');
        if len == 0 {
            break;
        }
        i += len;
    }
    if at(s, i) == b'>' { i + 1 } else { 0 }
}

/// _scan_autolink_email.
pub fn autolink_email(s: &[u8]) -> usize {
    let mut i = skip(s, 0, |c| {
        c.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&c)
    });
    if i == 0 || at(s, i) != b'@' {
        return 0;
    }
    i += 1;
    // Labels: [a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?, joined by dots.
    // Each is followed by '.' or '>', which it cannot hold, so it is the
    // whole run of label characters.
    loop {
        let start = i;
        while at(s, i).is_ascii_alphanumeric() || at(s, i) == b'-' {
            i += 1;
            if i - start > 63 {
                return 0;
            }
        }
        if i == start || at(s, start) == b'-' || at(s, i - 1) == b'-' {
            return 0;
        }
        match at(s, i) {
            b'.' => i += 1,
            b'>' => return i + 1,
            _ => return 0,
        }
    }
}

/// tagname: [A-Za-z][A-Za-z0-9-]*.
fn tag_name_end(s: &[u8], i: usize) -> Option<usize> {
    at(s, i)
        .is_ascii_alphabetic()
        .then(|| skip(s, i + 1, |c| c.is_ascii_alphanumeric() || c == b'-'))
}

/// attributevalue at `i`, the end of it.
fn attribute_value_end(s: &[u8], i: usize) -> Option<usize> {
    let quote = at(s, i);
    if quote == b'\'' || quote == b'"' {
        let mut j = i + 1;
        loop {
            if at(s, j) == quote {
                return Some(j + 1);
            }
            let len = class_len(s, j, |c| c == 0);
            if len == 0 {
                return None;
            }
            j += len;
        }
    }
    let mut j = i;
    loop {
        let len = class_len(s, j, |c| b" \t\r\n\x0B\x0C\"'=<>`\0".contains(&c));
        if len == 0 {
            break;
        }
        j += len;
    }
    (j > i).then_some(j)
}

/// opentag | closetag at `i`, the end of it. Only a quoted value can hold
/// a '>', so the tag can end in one place only.
fn tag_end(s: &[u8], i: usize) -> Option<usize> {
    if at(s, i) == b'/' {
        let j = skip(s, tag_name_end(s, i + 1)?, is_spacechar);
        return (at(s, j) == b'>').then_some(j + 1);
    }
    let mut i = tag_name_end(s, i)?;
    loop {
        // attribute: spacechar+ attributename attributevaluespec?
        let j = skip(s, i, is_spacechar);
        if j > i && matches!(at(s, j), b'A'..=b'Z' | b'a'..=b'z' | b'_' | b':') {
            i = skip(s, j + 1, |c| {
                c.is_ascii_alphanumeric() || matches!(c, b':' | b'.' | b'_' | b'-')
            });
            let k = skip(s, i, is_spacechar);
            if at(s, k) == b'=' {
                // Nothing else takes a '=', so the value must follow.
                i = attribute_value_end(s, skip(s, k + 1, is_spacechar))?;
            }
            continue;
        }
        // spacechar* [/]? [>]
        let mut j = j;
        if at(s, j) == b'/' {
            j += 1;
        }
        return (at(s, j) == b'>').then_some(j + 1);
    }
}

/// _scan_html_tag.
pub fn html_tag(s: &[u8]) -> usize {
    tag_end(s, 0).unwrap_or(0)
}

/// _scan_liberal_html_tag: [^\n\x00]+ [>], so up to the last '>' of the line.
pub fn liberal_html_tag(s: &[u8]) -> usize {
    let mut i = 0;
    let mut end = 0;
    loop {
        if i > 0 && at(s, i) == b'>' {
            end = i + 1;
        }
        let len = class_len(s, i, |c| c == 0 || c == b'\n');
        if len == 0 {
            return end;
        }
        i += len;
    }
}

/// _scan_html_comment: "--" ([^\x00-]+ | "-" [^\x00-] | "--" [^\x00>])* "-->".
pub fn html_comment(s: &[u8]) -> usize {
    if at(s, 0) != b'-' || at(s, 1) != b'-' {
        return 0;
    }
    // The dashes since the last whole piece: "--" then '-' is a piece, so
    // "--->" does not close, but a '>' after two pending dashes does.
    let mut dashes = 0;
    let mut i = 2;
    loop {
        match at(s, i) {
            b'-' => {
                dashes = if dashes == 2 { 0 } else { dashes + 1 };
                i += 1;
            }
            b'>' if dashes == 2 => return i + 1,
            _ => {
                let len = class_len(s, i, |c| c == 0);
                if len == 0 {
                    return 0;
                }
                dashes = 0;
                i += len;
            }
        }
    }
}

/// _scan_html_pi: ([^?>\x00]+ | [?][^>\x00] | [>])+, the longest run.
pub fn html_pi(s: &[u8]) -> usize {
    let mut i = 0;
    loop {
        // A '?' always takes the code point after it, even another '?'.
        let len = if at(s, i) == b'?' {
            match class_len(s, i + 1, |c| c == 0 || c == b'>') {
                0 => 0,
                len => len + 1,
            }
        } else {
            class_len(s, i, |c| c == 0 || c == b'?')
        };
        if len == 0 {
            return i;
        }
        i += len;
    }
}

/// _scan_html_declaration: [A-Z]+ spacechar+ [^>\x00]*.
pub fn html_declaration(s: &[u8]) -> usize {
    let mut i = skip(s, 0, |c| c.is_ascii_uppercase());
    if i == 0 || !is_spacechar(at(s, i)) {
        return 0;
    }
    i += 1;
    loop {
        let len = class_len(s, i, |c| c == 0 || c == b'>');
        if len == 0 {
            return i;
        }
        i += len;
    }
}

/// _scan_html_cdata: "CDATA[" ([^\]\x00]+ | "]" [^\]\x00] | "]]" [^>\x00])*,
/// the longest run.
pub fn html_cdata(s: &[u8]) -> usize {
    if !has_at(s, 0, b"CDATA[") {
        return 0;
    }
    let mut i = 6;
    loop {
        let len = if at(s, i) != b']' {
            class_len(s, i, |c| c == 0 || c == b']')
        } else if at(s, i + 1) != b']' {
            match class_len(s, i + 1, |c| c == 0 || c == b']') {
                0 => 0,
                len => len + 1,
            }
        } else {
            // "]]" then anything but '>', a third ']' too.
            match class_len(s, i + 2, |c| c == 0 || c == b'>') {
                0 => 0,
                len => len + 2,
            }
        };
        if len == 0 {
            return i;
        }
        i += len;
    }
}

/// The lowercase ASCII letters and digits at `i`, if a tag name of at most
/// `N` of them ends there.
fn short_name<const N: usize>(s: &[u8], i: usize) -> Option<([u8; N], usize)> {
    let mut name = [0; N];
    let mut len = 0;
    while at(s, i + len).is_ascii_alphanumeric() {
        if len == N {
            return None;
        }
        name[len] = at(s, i + len).to_ascii_lowercase();
        len += 1;
    }
    Some((name, len))
}

/// blocktagname.
fn is_block_tag_name(name: &[u8]) -> bool {
    matches!(
        name,
        b"address"
            | b"article"
            | b"aside"
            | b"base"
            | b"basefont"
            | b"blockquote"
            | b"body"
            | b"caption"
            | b"center"
            | b"col"
            | b"colgroup"
            | b"dd"
            | b"details"
            | b"dialog"
            | b"dir"
            | b"div"
            | b"dl"
            | b"dt"
            | b"fieldset"
            | b"figcaption"
            | b"figure"
            | b"footer"
            | b"form"
            | b"frame"
            | b"frameset"
            | b"h1"
            | b"h2"
            | b"h3"
            | b"h4"
            | b"h5"
            | b"h6"
            | b"head"
            | b"header"
            | b"hr"
            | b"html"
            | b"iframe"
            | b"legend"
            | b"li"
            | b"link"
            | b"main"
            | b"menu"
            | b"menuitem"
            | b"nav"
            | b"noframes"
            | b"ol"
            | b"optgroup"
            | b"option"
            | b"p"
            | b"param"
            | b"section"
            | b"source"
            | b"title"
            | b"summary"
            | b"table"
            | b"tbody"
            | b"td"
            | b"tfoot"
            | b"th"
            | b"thead"
            | b"tr"
            | b"track"
            | b"ul"
    )
}

/// 'script'|'pre'|'textarea'|'style'.
fn is_raw_tag_name(name: &[u8]) -> bool {
    matches!(name, b"script" | b"pre" | b"textarea" | b"style")
}

/// _scan_html_block_start: the HTML block type 1 to 6, or 0. Not a length.
pub fn html_block_start(s: &[u8]) -> usize {
    if at(s, 0) != b'<' {
        return 0;
    }
    match at(s, 1) {
        b'!' => {
            if at(s, 2) == b'-' && at(s, 3) == b'-' {
                2
            } else if at(s, 2).is_ascii_uppercase() {
                4
            } else if has_at(s, 2, b"[CDATA[") {
                5
            } else {
                0
            }
        }
        b'?' => 3,
        _ => {
            let slash = at(s, 1) == b'/';
            let start = 1 + usize::from(slash);
            // Every name is a whole run of letters and digits: what follows
            // it is a space, '>' or "/>".
            let Some((name, len)) = short_name::<10>(s, start) else {
                return 0;
            };
            let name = &name[..len];
            let next = at(s, start + len);
            if !slash && is_raw_tag_name(name) && (is_spacechar(next) || next == b'>') {
                1
            } else if is_block_tag_name(name)
                && (is_spacechar(next)
                    || next == b'>'
                    || (next == b'/' && at(s, start + len + 1) == b'>'))
            {
                6
            } else {
                0
            }
        }
    }
}

/// _scan_html_block_start_7: 7 for an HTML block of type 7, or 0.
pub fn html_block_start_7(s: &[u8]) -> usize {
    if at(s, 0) != b'<' {
        return 0;
    }
    let Some(end) = tag_end(s, 1) else {
        return 0;
    };
    // [\t\n\f ]* [\r\n]: the first other byte must end the line.
    let end = skip(s, end, |c| matches!(c, b'\t' | 0x0C | b' '));
    if is_line_end(at(s, end)) { 7 } else { 0 }
}

/// [^\n\x00]* `close`, the end of the last `close` on the line, or 0.
fn last_on_line(s: &[u8], close: impl Fn(&[u8], usize) -> usize) -> usize {
    let mut i = 0;
    let mut end = 0;
    loop {
        match close(s, i) {
            0 => {}
            len => end = i + len,
        }
        let len = class_len(s, i, |c| c == 0 || c == b'\n');
        if len == 0 {
            return end;
        }
        i += len;
    }
}

/// The length of the literal `text` at `i`, ignoring case, or 0.
fn literal_len(s: &[u8], i: usize, text: &[u8]) -> usize {
    if has_at(s, i, text) { text.len() } else { 0 }
}

/// _scan_html_block_end_1: up to the last "</script>", "</pre>",
/// "</textarea>" or "</style>" on the line.
pub fn html_block_end_1(s: &[u8]) -> usize {
    last_on_line(s, |s, i| {
        if at(s, i) != b'<' || at(s, i + 1) != b'/' {
            return 0;
        }
        match short_name::<8>(s, i + 2) {
            Some((name, len)) if is_raw_tag_name(&name[..len]) && at(s, i + 2 + len) == b'>' => {
                len + 3
            }
            _ => 0,
        }
    })
}

/// _scan_html_block_end_2: up to the last "-->" on the line.
pub fn html_block_end_2(s: &[u8]) -> usize {
    last_on_line(s, |s, i| literal_len(s, i, b"-->"))
}

/// _scan_html_block_end_3: up to the last "?>" on the line.
pub fn html_block_end_3(s: &[u8]) -> usize {
    last_on_line(s, |s, i| literal_len(s, i, b"?>"))
}

/// _scan_html_block_end_4: up to the last '>' on the line.
pub fn html_block_end_4(s: &[u8]) -> usize {
    last_on_line(s, |s, i| usize::from(at(s, i) == b'>'))
}

/// _scan_html_block_end_5: up to the last "]]>" on the line.
pub fn html_block_end_5(s: &[u8]) -> usize {
    last_on_line(s, |s, i| literal_len(s, i, b"]]>"))
}

/// _scan_link_title.
pub fn link_title(s: &[u8]) -> usize {
    let close = match at(s, 0) {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return 0,
    };
    // A delimiter inside the title must be escaped_char, so it needs a
    // backslash before it. Any backslash can start one, so an escaped
    // closer may end the title or go on: the longest match keeps going.
    let mut i = 1;
    let mut end = 0;
    loop {
        let c = at(s, i);
        let escaped = s[i - 1] == b'\\';
        if c == close || (close == b')' && c == b'(') {
            if c == close {
                end = i + 1;
            }
            if !escaped {
                return end;
            }
            i += 1;
            continue;
        }
        let len = class_len(s, i, |c| c == 0);
        if len == 0 {
            return end;
        }
        i += len;
    }
}

/// _scan_spacechars.
pub fn spacechars(s: &[u8]) -> usize {
    skip(s, 0, is_spacechar)
}

/// _scan_atx_heading_start: [#]{1,6} ([ \t]+|[\r\n]).
pub fn atx_heading_start(s: &[u8]) -> usize {
    let mut level = 0;
    while at(s, level) == b'#' {
        level += 1;
        if level > 6 {
            return 0;
        }
    }
    if level == 0 {
        return 0;
    }
    match at(s, level) {
        b' ' | b'\t' => skip(s, level, is_blank),
        b'\r' | b'\n' => level + 1,
        _ => 0,
    }
}

/// _scan_setext_heading_line: the heading level 1 ('=') or 2 ('-'), or 0.
/// Not a length.
pub fn setext_heading_line(s: &[u8]) -> usize {
    let c = at(s, 0);
    let level = match c {
        b'=' => 1,
        b'-' => 2,
        _ => return 0,
    };
    let i = skip(s, skip(s, 0, |x| x == c), is_blank);
    if is_line_end(at(s, i)) { level } else { 0 }
}

/// _scan_open_code_fence: the length of the fence run only. The rest of the
/// line is trailing context: valid UTF-8 without NUL (or backticks after
/// backticks) up to a CR or LF, which must be there.
pub fn open_code_fence(s: &[u8]) -> usize {
    let fence = at(s, 0);
    if fence != b'`' && fence != b'~' {
        return 0;
    }
    let len = skip(s, 0, |c| c == fence);
    if len < 3 {
        return 0;
    }
    let mut i = len;
    loop {
        let c = at(s, i);
        if is_line_end(c) {
            return len;
        }
        let step = class_len(s, i, |c| c == 0 || (fence == b'`' && c == b'`'));
        if step == 0 {
            return 0;
        }
        i += step;
    }
}

/// _scan_close_code_fence: the length of the fence, followed only by
/// spaces or tabs on its line.
pub fn close_code_fence(s: &[u8]) -> usize {
    let fence = at(s, 0);
    if fence != b'`' && fence != b'~' {
        return 0;
    }
    let len = skip(s, 0, |c| c == fence);
    if len >= 3 && is_line_end(at(s, skip(s, len, is_blank))) {
        len
    } else {
        0
    }
}

/// _scan_entity: [&] ([#] ([Xx][A-Fa-f0-9]{1,6}|[0-9]{1,7}) |
/// [A-Za-z][A-Za-z0-9]{1,31}) [;].
pub fn entity(s: &[u8]) -> usize {
    if at(s, 0) != b'&' {
        return 0;
    }
    // The run of `accept` bytes from `start` must have 1..=max of them.
    let (start, max, accept): (usize, usize, fn(u8) -> bool) = if at(s, 1) == b'#' {
        if matches!(at(s, 2), b'x' | b'X') {
            (3, 6, |c| c.is_ascii_hexdigit())
        } else {
            (2, 7, |c| c.is_ascii_digit())
        }
    } else if at(s, 1).is_ascii_alphabetic() {
        (2, 31, |c| c.is_ascii_alphanumeric())
    } else {
        return 0;
    };
    let mut i = start;
    while accept(at(s, i)) {
        i += 1;
        if i - start > max {
            return 0;
        }
    }
    if i > start && at(s, i) == b';' {
        i + 1
    } else {
        0
    }
}

/// _scan_dangerous_url: the length of a javascript:, vbscript:, file: or
/// data: prefix, but 0 for data:image/ with png, gif, jpeg or webp.
pub fn dangerous_url(s: &[u8]) -> usize {
    if has_at(s, 0, b"data:image/")
        && [&b"png"[..], b"gif", b"jpeg", b"webp"]
            .iter()
            .any(|kind| has_at(s, 11, kind))
    {
        return 0;
    }
    [&b"javascript:"[..], b"vbscript:", b"file:", b"data:"]
        .iter()
        .find(|prefix| has_at(s, 0, prefix))
        .map_or(0, |prefix| prefix.len())
}

/// _scan_footnote_definition: '[^' ([^\] \r\n\x00\t]+) ']:' [ \t]*.
pub fn footnote_definition(s: &[u8]) -> usize {
    if at(s, 0) != b'[' || at(s, 1) != b'^' {
        return 0;
    }
    let mut i = 2;
    loop {
        let len = class_len(s, i, |c| {
            matches!(c, b']' | b' ' | b'\r' | b'\n' | 0 | b'\t')
        });
        if len == 0 {
            break;
        }
        i += len;
    }
    if i == 2 || at(s, i) != b']' || at(s, i + 1) != b':' {
        return 0;
    }
    skip(s, i + 2, is_blank)
}

/// newline in ext_scanners.re: [\r]?[\n], the end of it.
fn newline_end(s: &[u8], i: usize) -> Option<usize> {
    match at(s, i) {
        b'\n' => Some(i + 1),
        b'\r' if at(s, i + 1) == b'\n' => Some(i + 2),
        _ => None,
    }
}

/// _scan_table_start: [|]? table_marker ([|] table_marker)* [|]? spacechar*
/// newline, where table_marker is spacechar* [:]? [-]+ [:]? spacechar*.
pub fn table_start(s: &[u8]) -> usize {
    let mut i = usize::from(at(s, 0) == b'|');
    let mut markers = 0;
    loop {
        let mut j = skip(s, i, is_ext_spacechar);
        if at(s, j) == b':' {
            j += 1;
        }
        if at(s, j) != b'-' {
            // Not a marker: a pipe before it was the optional last one.
            break;
        }
        j = skip(s, j, |c| c == b'-');
        if at(s, j) == b':' {
            j += 1;
        }
        i = skip(s, j, is_ext_spacechar);
        markers += 1;
        if at(s, i) != b'|' {
            break;
        }
        i += 1;
    }
    if markers == 0 {
        return 0;
    }
    newline_end(s, skip(s, i, is_ext_spacechar)).unwrap_or(0)
}

/// _scan_table_cell: (escaped_char|[^|\r\n])+. A backslash is a cell
/// character itself, so any '|' right after one is escaped.
pub fn table_cell(s: &[u8]) -> usize {
    let mut i = 0;
    // NUL is a cell character here: stop at the terminator, not at NUL.
    while i < s.len() {
        let len = match s[i] {
            b'|' if i > 0 && s[i - 1] == b'\\' => 1,
            b'|' | b'\r' | b'\n' => 0,
            _ => utf8_len(s, i),
        };
        if len == 0 {
            break;
        }
        i += len;
    }
    i
}

/// _scan_table_cell_end: [|] spacechar*.
pub fn table_cell_end(s: &[u8]) -> usize {
    if at(s, 0) == b'|' {
        skip(s, 1, is_ext_spacechar)
    } else {
        0
    }
}

/// _scan_table_row_end: spacechar* newline.
pub fn table_row_end(s: &[u8]) -> usize {
    newline_end(s, skip(s, 0, is_ext_spacechar)).unwrap_or(0)
}

/// spacechar+ ("[ ]"|"[x]") spacechar+ at `i`, the end of it, or 0.
fn tasklist_box_end(s: &[u8], i: usize) -> usize {
    let j = skip(s, i, is_ext_spacechar);
    if j == i
        || at(s, j) != b'['
        || !matches!(at(s, j + 1), b' ' | b'x' | b'X')
        || at(s, j + 2) != b']'
    {
        return 0;
    }
    let end = skip(s, j + 3, is_ext_spacechar);
    if end == j + 3 { 0 } else { end }
}

/// _scan_tasklist: spacechar* ("-"|"+"|"*"|[0-9]+.) spacechar+ ("[ ]"|"[x]")
/// spacechar+, where `.` is any code point but '\n' (NUL included).
pub fn tasklist(s: &[u8]) -> usize {
    let i = skip(s, 0, is_ext_spacechar);
    match at(s, i) {
        b'-' | b'+' | b'*' => tasklist_box_end(s, i + 1),
        b'0'..=b'9' => {
            let digits = skip(s, i, |c| c.is_ascii_digit());
            // `.` is the code point after the digits, or the last digit
            // when spaces follow them right away; both reach the same box.
            if digits < s.len() && s[digits] != b'\n' {
                let len = utf8_len(s, digits);
                if len > 0 {
                    let end = tasklist_box_end(s, digits + len);
                    if end > 0 {
                        return end;
                    }
                }
            }
            if digits - i >= 2 {
                tasklist_box_end(s, digits)
            } else {
                0
            }
        }
        _ => 0,
    }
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
