//! inlines.c, with the inline parts of the strikethrough and autolink
//! extensions.

use crate::ctype::{is_alnum, is_alpha, is_punct, is_space};
use crate::houdini;
use crate::map::{RefMap, Reference};
use crate::node::*;
use crate::scanners;
use crate::strbuf;
use crate::utf8;
use crate::{
    OPT_FOOTNOTES, OPT_LIBERAL_HTML_TAG, OPT_SMART, OPT_SOURCEPOS, OPT_STRIKETHROUGH_DOUBLE_TILDE,
};

const MAXBACKTICKS: usize = 80;

const FLAG_SKIP_HTML_CDATA: u32 = 1 << 0;
const FLAG_SKIP_HTML_DECLARATION: u32 = 1 << 1;
const FLAG_SKIP_HTML_PI: u32 = 1 << 2;
const FLAG_SKIP_HTML_COMMENT: u32 = 1 << 3;

const EMDASH: &[u8] = b"\xE2\x80\x94";
const ENDASH: &[u8] = b"\xE2\x80\x93";

/// What the inline parser needs from the parser.
pub struct InlineConfig {
    pub options: u32,
    pub strikethrough: bool,
    pub autolink: bool,
    /// SPECIAL_CHARS with the extensions' characters added.
    pub special: [bool; 256],
    /// SKIP_CHARS: the characters of emphasis-like extensions.
    pub skip: [bool; 256],
}

impl InlineConfig {
    pub fn new(options: u32, strikethrough: bool, autolink: bool) -> InlineConfig {
        let mut special = [false; 256];
        for &c in b"\r\n\\`&_*[]<!" {
            special[c as usize] = true;
        }
        let mut skip = [false; 256];
        // Extensions add their characters in attachment order: strikethrough
        // before autolink.
        if strikethrough {
            special[b'~' as usize] = true;
            skip[b'~' as usize] = true;
        }
        if autolink {
            special[b':' as usize] = true;
            special[b'w' as usize] = true;
        }
        InlineConfig {
            options,
            strikethrough,
            autolink,
            special,
            skip,
        }
    }
}

fn is_smart_punct(c: u8) -> bool {
    matches!(c, b'"' | b'\'' | b'-' | b'.')
}

struct Delimiter {
    previous: u32,
    next: u32,
    inl_text: NodeId,
    position: i32,
    length: i32,
    delim_char: u8,
    can_open: bool,
    can_close: bool,
}

struct Bracket {
    inl_text: NodeId,
    position: i32,
    image: bool,
    bracket_after: bool,
    in_bracket_image0: bool,
    in_bracket_image1: bool,
}

const NO_DELIM: u32 = u32::MAX;

/// The subject: a block's content being parsed into inlines.
struct Subject {
    /// The whole content buffer; the C reads past `len` into it.
    input: Vec<u8>,
    len: i32,
    /// Where `input` starts in the pool, for literals that view it.
    base: u32,
    flags: u32,
    line: i32,
    pos: i32,
    block_offset: i32,
    column_offset: i32,
    delims: Vec<Delimiter>,
    last_delim: u32,
    brackets: Vec<Bracket>,
    backticks: [i32; MAXBACKTICKS + 1],
    scanned_for_backticks: bool,
    no_link_openers: bool,
}

pub struct InlineParser<'a> {
    pub tree: &'a mut Tree,
    pub refmap: &'a mut RefMap,
    pub config: &'a InlineConfig,
}

#[inline]
fn is_line_end_char(c: u8) -> bool {
    c == b'\n' || c == b'\r'
}

impl Subject {
    #[inline]
    fn data(&self) -> &[u8] {
        &self.input[..self.len as usize]
    }

    /// peek_char_n.
    #[inline]
    fn peek_char_n(&self, n: i32) -> u8 {
        let i = self.pos + n;
        if i < self.len {
            self.input[i as usize]
        } else {
            0
        }
    }

    #[inline]
    fn peek_char(&self) -> u8 {
        self.peek_char_n(0)
    }

    /// peek_at: the C reads the buffer unchecked; past it there is the NUL.
    #[inline]
    fn peek_at(&self, pos: i32) -> u8 {
        if pos < 0 {
            return 0;
        }
        strbuf::at(&self.input, pos as usize)
    }

    #[inline]
    fn is_eof(&self) -> bool {
        self.pos >= self.len
    }

    #[inline]
    fn advance(&mut self) {
        self.pos += 1;
    }

    fn skip_spaces(&mut self) -> bool {
        let mut skipped = false;
        while self.peek_char() == b' ' || self.peek_char() == b'\t' {
            self.advance();
            skipped = true;
        }
        skipped
    }

    fn skip_line_end(&mut self) -> bool {
        let mut seen_line_end_char = false;
        if self.peek_char() == b'\r' {
            self.advance();
            seen_line_end_char = true;
        }
        if self.peek_char() == b'\n' {
            self.advance();
            seen_line_end_char = true;
        }
        seen_line_end_char || self.is_eof()
    }

    /// A view of input[pos..pos + len] as a pool string.
    #[inline]
    fn view(&self, pos: i32, len: i32) -> Str {
        Str {
            start: self.base + pos as u32,
            len: len as u32,
        }
    }

    fn count_newlines(&self, from: i32, len: i32, since_newline: &mut i32) -> i32 {
        let mut nls = 0;
        let mut since_nl = 0;
        for at in from..from + len.max(0) {
            if self.peek_at(at) == b'\n' {
                nls += 1;
                since_nl = 0;
            } else {
                since_nl += 1;
            }
        }
        if nls == 0 {
            return 0;
        }
        *since_newline = since_nl;
        nls
    }

    /// scan_at() on the subject.
    #[inline]
    fn scan(&self, scanner: fn(&[u8]) -> usize, offset: i32) -> i32 {
        if offset < 0 {
            return 0;
        }
        scanners::scan_at(scanner, self.data(), offset as usize) as i32
    }
}

/// link_label: the label's trimmed (start, len) in `input[..len]`, with the
/// position after the closing bracket, or None (position unchanged).
fn link_label(input: &[u8], len: i32, pos: &mut i32) -> Option<(i32, i32)> {
    let startpos = *pos;
    let peek = |p: i32| if p < len { input[p as usize] } else { 0 };
    let mut length = 0;
    if peek(*pos) == b'[' {
        *pos += 1;
    } else {
        return None;
    }
    let mut c;
    loop {
        c = peek(*pos);
        if c == 0 || c == b'[' || c == b']' {
            break;
        }
        if c == b'\\' {
            *pos += 1;
            length += 1;
            if is_punct(peek(*pos)) {
                *pos += 1;
                length += 1;
            }
        } else {
            *pos += 1;
            length += 1;
        }
        if length > crate::map::MAX_LINK_LABEL_LENGTH as i32 {
            *pos = startpos;
            return None;
        }
    }
    if c == b']' {
        let mut s = (startpos + 1) as usize;
        let mut l = (*pos - (startpos + 1)) as usize;
        strbuf::chunk_trim(input, &mut s, &mut l);
        *pos += 1;
        return Some((s as i32, l as i32));
    }
    *pos = startpos;
    None
}

/// manual_scan_link_url_2: (match length, url start, url len) or -1.
fn manual_scan_link_url_2(input: &[u8], len: i32, offset: i32) -> (i32, i32, i32) {
    let mut i = offset;
    let mut nb_p: usize = 0;
    while i < len {
        let c = input[i as usize];
        if c == b'\\' && i + 1 < len && is_punct(input[(i + 1) as usize]) {
            i += 2;
        } else if c == b'(' {
            nb_p += 1;
            i += 1;
            if nb_p > 32 {
                return (-1, 0, 0);
            }
        } else if c == b')' {
            if nb_p == 0 {
                break;
            }
            nb_p -= 1;
            i += 1;
        } else if is_space(c) {
            if i == offset {
                return (-1, 0, 0);
            }
            break;
        } else {
            i += 1;
        }
    }
    if i >= len {
        return (-1, 0, 0);
    }
    (i - offset, offset, i - offset)
}

/// manual_scan_link_url: (match length, url start, url len) or -1.
fn manual_scan_link_url(input: &[u8], len: i32, offset: i32) -> (i32, i32, i32) {
    let mut i = offset;
    if i < len && input[i as usize] == b'<' {
        i += 1;
        while i < len {
            let c = input[i as usize];
            if c == b'>' {
                i += 1;
                break;
            } else if c == b'\\' {
                i += 2;
            } else if c == b'\n' || c == b'<' {
                return (-1, 0, 0);
            } else {
                i += 1;
            }
        }
    } else {
        return manual_scan_link_url_2(input, len, offset);
    }
    if i >= len {
        return (-1, 0, 0);
    }
    (i - offset, offset + 1, i - 2 - offset)
}

/// cmark_clean_url.
pub fn clean_url(tree: &mut Tree, data: &[u8]) -> Str {
    let mut start = 0;
    let mut len = data.len();
    strbuf::chunk_trim(data, &mut start, &mut len);
    if len == 0 {
        return S_EMPTY;
    }
    let mut buf = Vec::with_capacity(len);
    houdini::unescape_html_f(&mut buf, &data[start..start + len]);
    strbuf::unescape(&mut buf);
    tree.intern(&buf)
}

/// cmark_clean_title.
pub fn clean_title(tree: &mut Tree, data: &[u8]) -> Str {
    if data.is_empty() {
        return S_EMPTY;
    }
    let first = data[0];
    let last = data[data.len() - 1];
    let mut buf = Vec::with_capacity(data.len());
    if (first == b'\'' && last == b'\'')
        || (first == b'(' && last == b')')
        || (first == b'"' && last == b'"')
    {
        if data.len() >= 2 {
            houdini::unescape_html_f(&mut buf, &data[1..data.len() - 1]);
        }
    } else {
        houdini::unescape_html_f(&mut buf, data);
    }
    strbuf::unescape(&mut buf);
    tree.intern(&buf)
}

/// cmark_reference_create.
fn reference_create(tree: &mut Tree, refmap: &mut RefMap, label: &[u8], url: &[u8], title: &[u8]) {
    let Some(reflabel) = crate::map::normalize_label(label) else {
        return;
    };
    let url = clean_url(tree, url);
    let title = clean_title(tree, title);
    let size = (url.len + title.len) as usize;
    // The label, the entry and its place in the sorted order, about.
    tree.accounted += reflabel.capacity() + 64;
    refmap.insert(reflabel, size, Reference { url, title });
}

/// spnl on a plain cursor.
fn spnl(input: &[u8], len: i32, pos: &mut i32) {
    let peek = |p: i32| if p < len { input[p as usize] } else { 0 };
    let skip_spaces = |pos: &mut i32| {
        while peek(*pos) == b' ' || peek(*pos) == b'\t' {
            *pos += 1;
        }
    };
    skip_spaces(pos);
    if skip_line_end_at(input, len, pos) {
        skip_spaces(pos);
    }
}

fn skip_line_end_at(input: &[u8], len: i32, pos: &mut i32) -> bool {
    let peek = |p: i32| if p < len { input[p as usize] } else { 0 };
    let mut seen = false;
    if peek(*pos) == b'\r' {
        *pos += 1;
        seen = true;
    }
    if peek(*pos) == b'\n' {
        *pos += 1;
        seen = true;
    }
    seen || *pos >= len
}

/// cmark_parse_reference_inline: the length of the reference definition
/// at the start of `input`, added to the map, or 0.
pub fn parse_reference_inline(tree: &mut Tree, refmap: &mut RefMap, input: &[u8]) -> usize {
    let len = input.len() as i32;
    let mut pos = 0;
    let peek = |p: i32| if p < len { input[p as usize] } else { 0 };

    let Some((lab_start, lab_len)) = link_label(input, len, &mut pos) else {
        return 0;
    };
    if lab_len == 0 {
        return 0;
    }
    if peek(pos) == b':' {
        pos += 1;
    } else {
        return 0;
    }
    spnl(input, len, &mut pos);
    let (matchlen, url_start, url_len) = manual_scan_link_url(input, len, pos);
    if matchlen > -1 {
        pos += matchlen;
    } else {
        return 0;
    }
    let beforetitle = pos;
    spnl(input, len, &mut pos);
    let matchlen = if pos == beforetitle {
        0
    } else {
        scanners::scan_at(scanners::link_title, input, pos as usize) as i32
    };
    let (title_start, title_len);
    if matchlen != 0 {
        title_start = pos;
        title_len = matchlen;
        pos += matchlen;
    } else {
        pos = beforetitle;
        title_start = 0;
        title_len = 0;
    }
    while peek(pos) == b' ' || peek(pos) == b'\t' {
        pos += 1;
    }
    if !skip_line_end_at(input, len, &mut pos) {
        if matchlen != 0 {
            pos = beforetitle;
            while peek(pos) == b' ' || peek(pos) == b'\t' {
                pos += 1;
            }
            if !skip_line_end_at(input, len, &mut pos) {
                return 0;
            }
        } else {
            return 0;
        }
    }
    let slice = |s: i32, l: i32| &input[s as usize..(s + l) as usize];
    reference_create(
        tree,
        refmap,
        slice(lab_start, lab_len),
        slice(url_start, url_len),
        slice(title_start, title_len),
    );
    pos as usize
}

/// cmark_chunk_rtrim on a view.
fn rtrim_view(data: &[u8], start: i32, len: i32) -> i32 {
    let mut l = len as usize;
    strbuf::chunk_rtrim(data, start as usize, &mut l);
    l as i32
}

impl<'a> InlineParser<'a> {
    /// make_literal.
    fn make_literal(
        &mut self,
        subj: &Subject,
        kind: NodeType,
        start_column: i32,
        end_column: i32,
        s: Str,
        owned: bool,
    ) -> NodeId {
        let mut node = Node::new(kind);
        node.literal = s;
        if owned {
            node.flags |= FLAG_LITERAL_OWNED;
        }
        node.start_line = subj.line;
        node.end_line = subj.line;
        node.start_column = start_column + 1 + subj.column_offset + subj.block_offset;
        node.end_column = end_column + 1 + subj.column_offset + subj.block_offset;
        self.tree.add(node)
    }

    fn make_str(&mut self, subj: &Subject, sc: i32, ec: i32, s: Str) -> NodeId {
        self.make_literal(subj, NodeType::Text, sc, ec, s, false)
    }

    fn make_str_owned(&mut self, subj: &Subject, sc: i32, ec: i32, bytes: &[u8]) -> NodeId {
        let s = self.tree.intern(bytes);
        self.make_literal(subj, NodeType::Text, sc, ec, s, true)
    }

    fn make_simple(&mut self, kind: NodeType) -> NodeId {
        self.tree.add(Node::new(kind))
    }

    /// make_str_with_entities on input[pos..pos + len].
    fn make_str_with_entities(
        &mut self,
        subj: &Subject,
        sc: i32,
        ec: i32,
        pos: i32,
        len: i32,
    ) -> NodeId {
        let mut unescaped = Vec::new();
        let content = &subj.input[pos as usize..(pos + len) as usize];
        if houdini::unescape_html(&mut unescaped, content) {
            self.make_str_owned(subj, sc, ec, &unescaped)
        } else {
            let view = subj.view(pos, len);
            self.make_str(subj, sc, ec, view)
        }
    }

    /// make_autolink, with the url at input[pos..pos + len].
    fn make_autolink(
        &mut self,
        subj: &Subject,
        sc: i32,
        ec: i32,
        pos: i32,
        len: i32,
        is_email: bool,
    ) -> NodeId {
        let link = self.make_simple(NodeType::Link);
        // cmark_clean_autolink trims the caller's chunk in place.
        let mut s = pos as usize;
        let mut l = len as usize;
        strbuf::chunk_trim(&subj.input, &mut s, &mut l);
        let url = if l == 0 {
            S_EMPTY
        } else {
            let mut buf = Vec::new();
            if is_email {
                buf.extend_from_slice(b"mailto:");
            }
            houdini::unescape_html_f(&mut buf, &subj.input[s..s + l]);
            self.tree.intern(&buf)
        };
        {
            let n = self.tree.m(link);
            n.url = url;
            n.title = S_EMPTY;
            n.start_line = subj.line;
            n.end_line = subj.line;
            n.start_column = sc + 1;
            n.end_column = ec + 1;
        }
        let text = self.make_str_with_entities(subj, sc + 1, ec - 1, s as i32, l as i32);
        self.tree.append_child_raw(link, text);
        link
    }

    /// adjust_subj_node_newlines.
    fn adjust_subj_node_newlines(
        &mut self,
        subj: &mut Subject,
        node: NodeId,
        matchlen: i32,
        extra: i32,
    ) {
        if self.config.options & OPT_SOURCEPOS == 0 {
            return;
        }
        let mut since_newline = 0;
        let newlines =
            subj.count_newlines(subj.pos - matchlen - extra, matchlen, &mut since_newline);
        if newlines != 0 {
            subj.line += newlines;
            let n = self.tree.m(node);
            n.end_line += newlines;
            n.end_column = since_newline;
            subj.column_offset = -subj.pos + since_newline + extra;
        }
    }

    /// take_while(isbacktick): the run's length.
    fn take_backticks(subj: &mut Subject) -> i32 {
        let mut len = 0;
        while subj.peek_char() == b'`' {
            subj.advance();
            len += 1;
        }
        len
    }

    /// scan_to_closing_backticks.
    fn scan_to_closing_backticks(subj: &mut Subject, openticklength: i32) -> i32 {
        if openticklength as usize > MAXBACKTICKS {
            return 0;
        }
        if subj.scanned_for_backticks && subj.backticks[openticklength as usize] <= subj.pos {
            return 0;
        }
        loop {
            // Skip to the next backtick, stopping at a NUL as peek_char does.
            let rest = &subj.input[subj.pos as usize..subj.len as usize];
            subj.pos += rest
                .iter()
                .position(|&c| c == b'`' || c == 0)
                .unwrap_or(rest.len()) as i32;
            if subj.is_eof() {
                break;
            }
            let mut numticks = 0;
            while subj.peek_char() == b'`' {
                subj.advance();
                numticks += 1;
            }
            if numticks as usize <= MAXBACKTICKS {
                subj.backticks[numticks as usize] = subj.pos - numticks;
            }
            if numticks == openticklength {
                return subj.pos;
            }
        }
        subj.scanned_for_backticks = true;
        0
    }

    /// handle_backticks.
    fn handle_backticks(&mut self, subj: &mut Subject) -> NodeId {
        let open_start = subj.pos;
        let openticks_len = Self::take_backticks(subj);
        let startpos = subj.pos;
        let endpos = Self::scan_to_closing_backticks(subj, openticks_len);
        if endpos == 0 {
            subj.pos = startpos;
            let view = subj.view(open_start, openticks_len);
            return self.make_str(subj, subj.pos, subj.pos, view);
        }
        let mut buf = subj.input[startpos as usize..(endpos - openticks_len) as usize].to_vec();
        normalize_code(&mut buf);
        let s = self.tree.intern(&buf);
        let node = self.make_literal(
            subj,
            NodeType::Code,
            startpos,
            endpos - openticks_len - 1,
            s,
            true,
        );
        self.adjust_subj_node_newlines(subj, node, endpos - startpos, openticks_len);
        node
    }

    /// scan_delims.
    fn scan_delims(
        &self,
        subj: &mut Subject,
        c: u8,
        can_open: &mut bool,
        can_close: &mut bool,
    ) -> i32 {
        let skip = &self.config.skip;
        let mut numdelims = 0;
        let mut before_char: i32;
        let mut after_char: i32;
        if subj.pos == 0 {
            before_char = 10;
        } else {
            let mut before_char_pos = subj.pos - 1;
            while (subj.peek_at(before_char_pos) >> 6 == 2
                || skip[subj.peek_at(before_char_pos) as usize])
                && before_char_pos > 0
            {
                before_char_pos -= 1;
            }
            let (len, uc) = utf8::iterate(&subj.input[before_char_pos as usize..subj.pos as usize]);
            before_char = uc;
            if len == -1 || (before_char < 256 && skip[(before_char as u8) as usize]) {
                before_char = 10;
            }
        }
        if c == b'\'' || c == b'"' {
            numdelims += 1;
            subj.advance();
        } else {
            while subj.peek_char() == c {
                numdelims += 1;
                subj.advance();
            }
        }
        if subj.pos == subj.len {
            after_char = 10;
        } else {
            let mut after_char_pos = subj.pos;
            while skip[subj.peek_at(after_char_pos) as usize] && after_char_pos < subj.len {
                after_char_pos += 1;
            }
            let end = (subj.len.max(after_char_pos)) as usize;
            let (len, uc) = utf8::iterate(&subj.input[after_char_pos as usize..end]);
            after_char = uc;
            if len == -1 || (after_char < 256 && skip[(after_char as u8) as usize]) {
                after_char = 10;
            }
        }
        let left_flanking = numdelims > 0
            && !utf8::is_space(after_char)
            && (!utf8::is_punctuation(after_char)
                || utf8::is_space(before_char)
                || utf8::is_punctuation(before_char));
        let right_flanking = numdelims > 0
            && !utf8::is_space(before_char)
            && (!utf8::is_punctuation(before_char)
                || utf8::is_space(after_char)
                || utf8::is_punctuation(after_char));
        if c == b'_' {
            *can_open = left_flanking && (!right_flanking || utf8::is_punctuation(before_char));
            *can_close = right_flanking && (!left_flanking || utf8::is_punctuation(after_char));
        } else if c == b'\'' || c == b'"' {
            *can_open = left_flanking
                && !right_flanking
                && before_char != b']' as i32
                && before_char != b')' as i32;
            *can_close = right_flanking;
        } else {
            *can_open = left_flanking;
            *can_close = right_flanking;
        }
        numdelims
    }

    fn remove_delimiter(subj: &mut Subject, delim: u32) {
        if delim == NO_DELIM {
            return;
        }
        let (previous, next) = {
            let d = &subj.delims[delim as usize];
            (d.previous, d.next)
        };
        if next == NO_DELIM {
            subj.last_delim = previous;
        } else {
            subj.delims[next as usize].previous = previous;
        }
        if previous != NO_DELIM {
            subj.delims[previous as usize].next = next;
        }
    }

    fn pop_bracket(subj: &mut Subject) {
        subj.brackets.pop();
    }

    fn push_delimiter(
        &self,
        subj: &mut Subject,
        c: u8,
        can_open: bool,
        can_close: bool,
        inl_text: NodeId,
    ) {
        let index = subj.delims.len() as u32;
        let previous = subj.last_delim;
        subj.delims.push(Delimiter {
            previous,
            next: NO_DELIM,
            inl_text,
            position: subj.pos,
            length: self.tree.n(inl_text).literal.len as i32,
            delim_char: c,
            can_open,
            can_close,
        });
        if previous != NO_DELIM {
            subj.delims[previous as usize].next = index;
        }
        subj.last_delim = index;
    }

    fn push_bracket(subj: &mut Subject, image: bool, inl_text: NodeId) {
        let mut b = Bracket {
            inl_text,
            position: subj.pos,
            image,
            bracket_after: false,
            in_bracket_image0: false,
            in_bracket_image1: false,
        };
        if let Some(last) = subj.brackets.last_mut() {
            last.bracket_after = true;
            b.in_bracket_image0 = last.in_bracket_image0;
            b.in_bracket_image1 = last.in_bracket_image1;
        }
        if image {
            b.in_bracket_image1 = true;
        } else {
            b.in_bracket_image0 = true;
        }
        subj.brackets.push(b);
        if !image {
            subj.no_link_openers = false;
        }
    }

    /// handle_delim.
    fn handle_delim(&mut self, subj: &mut Subject, c: u8, smart: bool) -> NodeId {
        let mut can_open = false;
        let mut can_close = false;
        let numdelims = self.scan_delims(subj, c, &mut can_open, &mut can_close);
        let contents = if c == b'\'' && smart {
            S_RIGHT_SINGLE_QUOTE
        } else if c == b'"' && smart {
            if can_close {
                S_RIGHT_DOUBLE_QUOTE
            } else {
                S_LEFT_DOUBLE_QUOTE
            }
        } else {
            subj.view(subj.pos - numdelims, numdelims)
        };
        let inl_text = self.make_str(subj, subj.pos - numdelims, subj.pos - 1, contents);
        if (can_open || can_close) && (!(c == b'\'' || c == b'"') || smart) {
            self.push_delimiter(subj, c, can_open, can_close, inl_text);
        }
        inl_text
    }

    /// handle_hyphen.
    fn handle_hyphen(&mut self, subj: &mut Subject, smart: bool) -> NodeId {
        let startpos = subj.pos;
        subj.advance();
        if !smart || subj.peek_char() != b'-' {
            return self.make_str(subj, subj.pos - 1, subj.pos - 1, S_HYPHEN);
        }
        while smart && subj.peek_char() == b'-' {
            subj.advance();
        }
        let numhyphens = subj.pos - startpos;
        let (en_count, em_count);
        if numhyphens % 3 == 0 {
            en_count = 0;
            em_count = numhyphens / 3;
        } else if numhyphens % 2 == 0 {
            en_count = numhyphens / 2;
            em_count = 0;
        } else if numhyphens % 3 == 2 {
            en_count = 1;
            em_count = (numhyphens - 2) / 3;
        } else {
            en_count = 2;
            em_count = (numhyphens - 4) / 3;
        }
        let mut buf = Vec::new();
        for _ in 0..em_count {
            buf.extend_from_slice(EMDASH);
        }
        for _ in 0..en_count {
            buf.extend_from_slice(ENDASH);
        }
        self.make_str_owned(subj, startpos, subj.pos - 1, &buf)
    }

    /// handle_period.
    fn handle_period(&mut self, subj: &mut Subject, smart: bool) -> NodeId {
        subj.advance();
        if smart && subj.peek_char() == b'.' {
            subj.advance();
            if subj.peek_char() == b'.' {
                subj.advance();
                self.make_str(subj, subj.pos - 3, subj.pos - 1, S_ELLIPSES)
            } else {
                self.make_str(subj, subj.pos - 2, subj.pos - 1, S_TWO_PERIODS)
            }
        } else {
            self.make_str(subj, subj.pos - 1, subj.pos - 1, S_PERIOD)
        }
    }

    /// process_emphasis.
    fn process_emphasis(&mut self, subj: &mut Subject, stack_bottom: i32) {
        let mut openers_bottom = [[0i32; 256]; 3];
        for row in openers_bottom.iter_mut() {
            row[b'*' as usize] = stack_bottom;
            row[b'_' as usize] = stack_bottom;
            row[b'\'' as usize] = stack_bottom;
            row[b'"' as usize] = stack_bottom;
        }

        let mut closer = NO_DELIM;
        let mut candidate = subj.last_delim;
        while candidate != NO_DELIM && subj.delims[candidate as usize].position >= stack_bottom {
            closer = candidate;
            candidate = subj.delims[candidate as usize].previous;
        }

        while closer != NO_DELIM {
            let c = &subj.delims[closer as usize];
            let delim_char = c.delim_char;
            let is_extension = self.config.strikethrough && delim_char == b'~';
            if c.can_close {
                let closer_length = c.length;
                let closer_can_open = c.can_open;
                let mut opener = c.previous;
                let mut opener_found = false;
                while opener != NO_DELIM {
                    let o = &subj.delims[opener as usize];
                    if !(o.position >= stack_bottom
                        && o.position
                            >= openers_bottom[(closer_length % 3) as usize][delim_char as usize])
                    {
                        break;
                    }
                    if o.can_open
                        && o.delim_char == delim_char
                        && (!(closer_can_open || o.can_close)
                            || closer_length % 3 == 0
                            || (o.length + closer_length) % 3 != 0)
                    {
                        opener_found = true;
                        break;
                    }
                    opener = o.previous;
                }
                let old_closer = closer;

                if is_extension {
                    if opener_found {
                        closer = self.strikethrough_insert(subj, opener, closer);
                    } else {
                        closer = subj.delims[closer as usize].next;
                    }
                } else if delim_char == b'*' || delim_char == b'_' {
                    if opener_found {
                        closer = self.insert_emph(subj, opener, closer);
                    } else {
                        closer = subj.delims[closer as usize].next;
                    }
                } else if delim_char == b'\'' || delim_char == b'"' {
                    let closer_text = subj.delims[closer as usize].inl_text;
                    let s = if delim_char == b'\'' {
                        S_RIGHT_SINGLE_QUOTE
                    } else {
                        S_RIGHT_DOUBLE_QUOTE
                    };
                    self.tree.set_literal_view(closer_text, s);
                    closer = subj.delims[closer as usize].next;
                    if opener_found {
                        let opener_text = subj.delims[opener as usize].inl_text;
                        let s = if delim_char == b'\'' {
                            S_LEFT_SINGLE_QUOTE
                        } else {
                            S_LEFT_DOUBLE_QUOTE
                        };
                        self.tree.set_literal_view(opener_text, s);
                        Self::remove_delimiter(subj, opener);
                        Self::remove_delimiter(subj, old_closer);
                    }
                }
                if !opener_found {
                    let oc = &subj.delims[old_closer as usize];
                    openers_bottom[(oc.length % 3) as usize][oc.delim_char as usize] = oc.position;
                    if !oc.can_open {
                        Self::remove_delimiter(subj, old_closer);
                    }
                }
            } else {
                closer = c.next;
            }
        }
        while subj.last_delim != NO_DELIM
            && subj.delims[subj.last_delim as usize].position >= stack_bottom
        {
            let last = subj.last_delim;
            Self::remove_delimiter(subj, last);
        }
    }

    /// S_insert_emph.
    fn insert_emph(&mut self, subj: &mut Subject, opener: u32, closer: u32) -> u32 {
        let opener_inl = subj.delims[opener as usize].inl_text;
        let closer_inl = subj.delims[closer as usize].inl_text;
        let mut opener_num_chars = self.tree.n(opener_inl).literal.len as i32;
        let mut closer_num_chars = self.tree.n(closer_inl).literal.len as i32;
        let use_delims = if closer_num_chars >= 2 && opener_num_chars >= 2 {
            2
        } else {
            1
        };
        opener_num_chars -= use_delims;
        closer_num_chars -= use_delims;
        self.tree.m(opener_inl).literal.len = opener_num_chars as u32;
        self.tree.m(closer_inl).literal.len = closer_num_chars as u32;

        let mut delim = subj.delims[closer as usize].previous;
        while delim != NO_DELIM && delim != opener {
            let tmp = subj.delims[delim as usize].previous;
            Self::remove_delimiter(subj, delim);
            delim = tmp;
        }

        let emph = self.make_simple(if use_delims == 1 {
            NodeType::Emph
        } else {
            NodeType::Strong
        });
        let mut tmp = self.tree.n(opener_inl).next;
        while tmp != NONE && tmp != closer_inl {
            let tmpnext = self.tree.n(tmp).next;
            self.tree.unlink(tmp);
            self.tree.append_child_raw(emph, tmp);
            tmp = tmpnext;
        }
        self.tree.insert_after(opener_inl, emph);

        let (sl, sc) = {
            let o = self.tree.n(opener_inl);
            (o.start_line, o.start_column)
        };
        let (el, ec) = {
            let c = self.tree.n(closer_inl);
            (c.end_line, c.end_column)
        };
        {
            let e = self.tree.m(emph);
            e.start_line = sl;
            e.end_line = el;
            e.start_column = sc;
            e.end_column = ec;
        }

        let mut closer = closer;
        if opener_num_chars == 0 {
            self.tree.free(opener_inl);
            Self::remove_delimiter(subj, opener);
        }
        if closer_num_chars == 0 {
            self.tree.free(closer_inl);
            let tmp_delim = subj.delims[closer as usize].next;
            Self::remove_delimiter(subj, closer);
            closer = tmp_delim;
        }
        closer
    }

    /// handle_backslash.
    fn handle_backslash(&mut self, subj: &mut Subject) -> NodeId {
        subj.advance();
        let nextchar = subj.peek_char();
        if is_punct(nextchar) {
            subj.advance();
            let view = subj.view(subj.pos - 1, 1);
            self.make_str(subj, subj.pos - 2, subj.pos - 1, view)
        } else if !subj.is_eof() && subj.skip_line_end() {
            self.make_simple(NodeType::LineBreak)
        } else {
            self.make_str(subj, subj.pos - 1, subj.pos - 1, S_BACKSLASH)
        }
    }

    /// handle_entity.
    fn handle_entity(&mut self, subj: &mut Subject) -> NodeId {
        subj.advance();
        let mut ent = Vec::new();
        let len = houdini::unescape_ent(&mut ent, &subj.input[subj.pos as usize..subj.len as usize])
            as i32;
        if len == 0 {
            return self.make_str(subj, subj.pos - 1, subj.pos - 1, S_AMP);
        }
        subj.pos += len;
        self.make_str_owned(subj, subj.pos - 1 - len, subj.pos - 1, &ent)
    }

    /// handle_pointy_brace.
    fn handle_pointy_brace(&mut self, subj: &mut Subject) -> NodeId {
        subj.advance();
        let mut matchlen = subj.scan(scanners::autolink_uri, subj.pos);
        if matchlen > 0 {
            let start = subj.pos;
            subj.pos += matchlen;
            return self.make_autolink(
                subj,
                subj.pos - 1 - matchlen,
                subj.pos - 1,
                start,
                matchlen - 1,
                false,
            );
        }
        matchlen = subj.scan(scanners::autolink_email, subj.pos);
        if matchlen > 0 {
            let start = subj.pos;
            subj.pos += matchlen;
            return self.make_autolink(
                subj,
                subj.pos - 1 - matchlen,
                subj.pos - 1,
                start,
                matchlen - 1,
                true,
            );
        }

        if subj.pos + 2 <= subj.len {
            let mut c = subj.peek_at(subj.pos);
            if c == b'!' && (subj.flags & FLAG_SKIP_HTML_COMMENT) == 0 {
                c = subj.peek_at(subj.pos + 1);
                if c == b'-' && subj.peek_at(subj.pos + 2) == b'-' {
                    if subj.peek_at(subj.pos + 3) == b'>' {
                        matchlen = 4;
                    } else if subj.peek_at(subj.pos + 3) == b'-'
                        && subj.peek_at(subj.pos + 4) == b'>'
                    {
                        matchlen = 5;
                    } else {
                        matchlen = subj.scan(scanners::html_comment, subj.pos + 1);
                        if matchlen > 0 {
                            matchlen += 1;
                        } else {
                            subj.flags |= FLAG_SKIP_HTML_COMMENT;
                        }
                    }
                } else if c == b'[' {
                    if (subj.flags & FLAG_SKIP_HTML_CDATA) == 0 {
                        matchlen = subj.scan(scanners::html_cdata, subj.pos + 2);
                        if matchlen > 0 {
                            matchlen += 5;
                            if subj.pos + matchlen > subj.len {
                                subj.flags |= FLAG_SKIP_HTML_CDATA;
                                matchlen = 0;
                            }
                        }
                    }
                } else if (subj.flags & FLAG_SKIP_HTML_DECLARATION) == 0 {
                    matchlen = subj.scan(scanners::html_declaration, subj.pos + 1);
                    if matchlen > 0 {
                        matchlen += 2;
                        if subj.pos + matchlen > subj.len {
                            subj.flags |= FLAG_SKIP_HTML_DECLARATION;
                            matchlen = 0;
                        }
                    }
                }
            } else if c == b'?' {
                if (subj.flags & FLAG_SKIP_HTML_PI) == 0 {
                    matchlen = subj.scan(scanners::html_pi, subj.pos + 1);
                    matchlen += 3;
                    if subj.pos + matchlen > subj.len {
                        subj.flags |= FLAG_SKIP_HTML_PI;
                        matchlen = 0;
                    }
                }
            } else {
                matchlen = subj.scan(scanners::html_tag, subj.pos);
            }
        }
        if matchlen > 0 {
            let view = subj.view(subj.pos - 1, matchlen + 1);
            subj.pos += matchlen;
            let node = self.make_literal(
                subj,
                NodeType::HtmlInline,
                subj.pos - matchlen - 1,
                subj.pos - 1,
                view,
                false,
            );
            self.adjust_subj_node_newlines(subj, node, matchlen, 1);
            return node;
        }

        if self.config.options & OPT_LIBERAL_HTML_TAG != 0 {
            matchlen = subj.scan(scanners::liberal_html_tag, subj.pos);
            if matchlen > 0 {
                let view = subj.view(subj.pos - 1, matchlen + 1);
                subj.pos += matchlen;
                let node = self.make_literal(
                    subj,
                    NodeType::HtmlInline,
                    subj.pos - matchlen - 1,
                    subj.pos - 1,
                    view,
                    false,
                );
                self.adjust_subj_node_newlines(subj, node, matchlen, 1);
                return node;
            }
        }

        self.make_str(subj, subj.pos - 1, subj.pos - 1, S_LT)
    }

    /// handle_close_bracket.
    fn handle_close_bracket(&mut self, subj: &mut Subject) -> NodeId {
        subj.advance();
        let initial_pos = subj.pos;

        let Some(opener) = subj.brackets.last() else {
            return self.make_str(subj, subj.pos - 1, subj.pos - 1, S_CLOSE_BRACKET);
        };
        let is_image = opener.image;
        let opener_position = opener.position;
        let opener_inl = opener.inl_text;
        let opener_bracket_after = opener.bracket_after;

        if !is_image && subj.no_link_openers {
            Self::pop_bracket(subj);
            return self.make_str(subj, subj.pos - 1, subj.pos - 1, S_CLOSE_BRACKET);
        }

        let after_link_text_pos = subj.pos;
        let mut found: Option<(Str, Str)> = None;

        if subj.peek_char() == b'(' {
            let sps = subj.scan(scanners::spacechars, subj.pos + 1);
            let (n, url_start, url_len) =
                manual_scan_link_url(&subj.input, subj.len, subj.pos + 1 + sps);
            if sps > -1 && n > -1 {
                let endurl = subj.pos + 1 + sps + n;
                let starttitle = endurl + subj.scan(scanners::spacechars, endurl);
                let endtitle = if starttitle == endurl {
                    starttitle
                } else {
                    starttitle + subj.scan(scanners::link_title, starttitle)
                };
                let endall = endtitle + subj.scan(scanners::spacechars, endtitle);
                if subj.peek_at(endall) == b')' {
                    subj.pos = endall + 1;
                    let url = clean_url(
                        self.tree,
                        &subj.input[url_start as usize..(url_start + url_len) as usize],
                    );
                    let title = clean_title(
                        self.tree,
                        &subj.input[starttitle as usize..endtitle as usize],
                    );
                    found = Some((url, title));
                } else {
                    subj.pos = after_link_text_pos;
                }
            }
        }

        if found.is_none() {
            let mut pos = subj.pos;
            let label = link_label(&subj.input, subj.len, &mut pos);
            subj.pos = pos;
            let mut found_label = label.is_some();
            let (mut lab_start, mut lab_len) = label.unwrap_or((0, 0));
            if !found_label {
                subj.pos = initial_pos;
            }
            if (!found_label || lab_len == 0) && !opener_bracket_after {
                lab_start = opener_position;
                lab_len = initial_pos - opener_position - 1;
                found_label = true;
            }
            if found_label {
                let raw_label = &subj.input[lab_start as usize..(lab_start + lab_len) as usize];
                if let Some((_, r)) = self.refmap.lookup(raw_label) {
                    found = Some((r.url, r.title));
                }
            }
        }

        let Some((url, title)) = found else {
            return self.close_bracket_no_match(subj, initial_pos, opener_inl, opener_position);
        };

        let inl = self.make_simple(if is_image {
            NodeType::Image
        } else {
            NodeType::Link
        });
        let opener_start_column = self.tree.n(opener_inl).start_column;
        {
            let n = self.tree.m(inl);
            n.url = url;
            n.title = title;
            n.start_line = subj.line;
            n.end_line = subj.line;
            n.start_column = opener_start_column;
            n.end_column = subj.pos + subj.column_offset + subj.block_offset;
        }
        self.tree.insert_before(opener_inl, inl);
        let mut tmp = self.tree.n(opener_inl).next;
        while tmp != NONE {
            let tmpnext = self.tree.n(tmp).next;
            self.tree.unlink(tmp);
            self.tree.append_child_raw(inl, tmp);
            tmp = tmpnext;
        }
        self.tree.free(opener_inl);
        self.process_emphasis(subj, opener_position);
        Self::pop_bracket(subj);
        if !is_image {
            subj.no_link_openers = true;
        }
        NONE
    }

    /// The noMatch tail of handle_close_bracket: a footnote reference or a
    /// literal ']'.
    fn close_bracket_no_match(
        &mut self,
        subj: &mut Subject,
        initial_pos: i32,
        opener_inl: NodeId,
        opener_position: i32,
    ) -> NodeId {
        let next = self.tree.n(opener_inl).next;
        if self.config.options & OPT_FOOTNOTES != 0
            && next != NONE
            && self.tree.kind(next) == NodeType::Text
        {
            let literal = self.tree.n(next).literal;
            let owned = self.tree.n(next).flags & FLAG_LITERAL_OWNED != 0;
            let first = if literal.len > 0 {
                self.tree.pool[literal.start as usize]
            } else {
                0
            };
            if literal.len > 0
                && first == b'^'
                && (literal.len > 1 || self.tree.n(next).next != NONE)
            {
                subj.pos = initial_pos;
                let fnref = self.make_simple(NodeType::FootnoteReference);
                let fnref_end_column = subj.pos + subj.column_offset + subj.block_offset;
                let fnref_start_column = self.tree.n(opener_inl).start_column;
                let fnref_len = if fnref_start_column + 2 <= fnref_end_column {
                    let mut l = (fnref_end_column - fnref_start_column) - 2;
                    if owned && l > literal.len as i32 - 1 {
                        l = literal.len as i32 - 1;
                    }
                    l
                } else {
                    0
                };
                // A view may run past the text node into the following input.
                let start = literal.start as usize + 1;
                let end = (start + fnref_len as usize).min(self.tree.pool.len());
                let bytes = self.tree.pool[start..end].to_vec();
                if owned || end - start != fnref_len as usize {
                    self.tree.set_literal_owned(fnref, &bytes);
                } else {
                    self.tree.set_literal_view(
                        fnref,
                        Str {
                            start: start as u32,
                            len: fnref_len as u32,
                        },
                    );
                }
                {
                    let n = self.tree.m(fnref);
                    n.start_line = subj.line;
                    n.end_line = subj.line;
                    n.start_column = fnref_start_column;
                    n.end_column = fnref_end_column;
                }
                self.tree.insert_before(opener_inl, fnref);
                self.process_emphasis(subj, opener_position);
                let mut current = self.tree.n(opener_inl).next;
                while current != NONE {
                    let next_node = self.tree.n(current).next;
                    self.tree.free(current);
                    current = next_node;
                }
                self.tree.free(opener_inl);
                Self::pop_bracket(subj);
                return NONE;
            }
        }
        Self::pop_bracket(subj);
        subj.pos = initial_pos;
        self.make_str(subj, subj.pos - 1, subj.pos - 1, S_CLOSE_BRACKET)
    }

    /// handle_newline.
    fn handle_newline(&mut self, subj: &mut Subject) -> NodeId {
        let nlpos = subj.pos;
        if subj.peek_at(subj.pos) == b'\r' {
            subj.advance();
        }
        if subj.peek_at(subj.pos) == b'\n' {
            subj.advance();
        }
        subj.line += 1;
        subj.column_offset = -subj.pos;
        subj.skip_spaces();
        if nlpos > 1 && subj.peek_at(nlpos - 1) == b' ' && subj.peek_at(nlpos - 2) == b' ' {
            self.make_simple(NodeType::LineBreak)
        } else {
            self.make_simple(NodeType::SoftBreak)
        }
    }

    /// subject_find_special_char.
    fn find_special_char(&self, subj: &Subject) -> i32 {
        let smart = self.config.options & OPT_SMART != 0;
        let special = &self.config.special;
        let data = subj.data();
        let mut n = (subj.pos + 1) as usize;
        while n < data.len() {
            let c = data[n];
            if special[c as usize] || (smart && is_smart_punct(c)) {
                return n as i32;
            }
            n += 1;
        }
        subj.len
    }

    /// cmark_inline_parser_get_column.
    fn get_column(subj: &Subject) -> i32 {
        subj.pos + 1 + subj.column_offset + subj.block_offset
    }

    /// try_extensions: strikethrough, then autolink.
    fn try_extensions(&mut self, subj: &mut Subject, parent: NodeId, c: u8) -> NodeId {
        if self.config.strikethrough {
            let res = self.strikethrough_match(subj, c);
            if res != NONE {
                return res;
            }
        }
        if self.config.autolink {
            let res = self.autolink_match(subj, parent, c);
            if res != NONE {
                return res;
            }
        }
        NONE
    }

    /// parse_inline: false at the end of the subject.
    fn parse_inline(&mut self, subj: &mut Subject, parent: NodeId) -> bool {
        let c = subj.peek_char();
        if c == 0 {
            return false;
        }
        let smart = self.config.options & OPT_SMART != 0;
        let new_inl = match c {
            b'\r' | b'\n' => self.handle_newline(subj),
            b'`' => self.handle_backticks(subj),
            b'\\' => self.handle_backslash(subj),
            b'&' => self.handle_entity(subj),
            b'<' => self.handle_pointy_brace(subj),
            b'*' | b'_' | b'\'' | b'"' => self.handle_delim(subj, c, smart),
            b'-' => self.handle_hyphen(subj, smart),
            b'.' => self.handle_period(subj, smart),
            b'[' => {
                subj.advance();
                let inl = self.make_str(subj, subj.pos - 1, subj.pos - 1, S_OPEN_BRACKET);
                Self::push_bracket(subj, false, inl);
                inl
            }
            b']' => self.handle_close_bracket(subj),
            b'!' => {
                subj.advance();
                if subj.peek_char() == b'[' && subj.peek_char_n(1) != b'^' {
                    subj.advance();
                    let inl = self.make_str(subj, subj.pos - 2, subj.pos - 1, S_BANG_BRACKET);
                    Self::push_bracket(subj, true, inl);
                    inl
                } else {
                    self.make_str(subj, subj.pos - 1, subj.pos - 1, S_BANG)
                }
            }
            _ => {
                let res = self.try_extensions(subj, parent, c);
                if res != NONE {
                    res
                } else {
                    let endpos = self.find_special_char(subj);
                    let startpos = subj.pos;
                    let mut len = endpos - subj.pos;
                    subj.pos = endpos;
                    if is_line_end_char(subj.peek_char()) {
                        len = rtrim_view(&subj.input, startpos, len);
                    }
                    let view = subj.view(startpos, len);
                    self.make_str(subj, startpos, endpos - 1, view)
                }
            }
        };
        if new_inl != NONE {
            self.tree.append_child_raw(parent, new_inl);
        }
        true
    }

    /// cmark_parse_inlines.
    pub fn parse_inlines(&mut self, parent: NodeId) {
        let content = std::mem::take(&mut self.tree.m(parent).content);
        let base = self.tree.pool.len() as u32;
        self.tree.pool.extend_from_slice(&content);
        let (start_line, start_column, internal_offset) = {
            let n = self.tree.n(parent);
            (n.start_line, n.start_column, n.internal_offset)
        };
        let mut len = content.len();
        strbuf::chunk_rtrim(&content, 0, &mut len);
        let mut subj = Subject {
            input: content,
            len: len as i32,
            base,
            flags: 0,
            line: start_line,
            pos: 0,
            block_offset: start_column - 1 + internal_offset,
            column_offset: 0,
            delims: Vec::new(),
            last_delim: NO_DELIM,
            brackets: Vec::new(),
            backticks: [0; MAXBACKTICKS + 1],
            scanned_for_backticks: false,
            no_link_openers: true,
        };
        while !subj.is_eof() && self.parse_inline(&mut subj, parent) {
            if self.tree.over_limit() {
                // The parse is abandoned: the tree is never returned.
                return;
            }
        }
        self.process_emphasis(&mut subj, 0);
    }

    // The strikethrough extension.

    /// cmark_inline_parser_scan_delimiters.
    fn scan_delimiters(
        subj: &mut Subject,
        max_delims: i32,
        c: u8,
        left_flanking: &mut bool,
        right_flanking: &mut bool,
    ) -> i32 {
        let mut numdelims = 0;
        let mut before_char: i32;
        let mut after_char: i32;
        if subj.pos == 0 {
            before_char = 10;
        } else {
            let mut before_char_pos = subj.pos - 1;
            while subj.peek_at(before_char_pos) >> 6 == 2 && before_char_pos > 0 {
                before_char_pos -= 1;
            }
            let (len, uc) = utf8::iterate(&subj.input[before_char_pos as usize..subj.pos as usize]);
            before_char = uc;
            if len == -1 {
                before_char = 10;
            }
        }
        while subj.peek_char() == c && numdelims < max_delims {
            numdelims += 1;
            subj.advance();
        }
        let end = subj.len.max(subj.pos) as usize;
        let (len, uc) = utf8::iterate(&subj.input[subj.pos as usize..end]);
        after_char = uc;
        if len == -1 {
            after_char = 10;
        }
        let punct_before = utf8::is_punctuation(before_char);
        let punct_after = utf8::is_punctuation(after_char);
        let space_before = utf8::is_space(before_char);
        let space_after = utf8::is_space(after_char);
        *left_flanking = numdelims > 0
            && !utf8::is_space(after_char)
            && !(punct_after && !space_before && !punct_before);
        *right_flanking = numdelims > 0
            && !utf8::is_space(before_char)
            && !(punct_before && !space_after && !punct_after);
        numdelims
    }

    /// strikethrough.c match.
    fn strikethrough_match(&mut self, subj: &mut Subject, c: u8) -> NodeId {
        if c != b'~' {
            return NONE;
        }
        let mut left_flanking = false;
        let mut right_flanking = false;
        let delims =
            Self::scan_delimiters(subj, 100, b'~', &mut left_flanking, &mut right_flanking);
        let buffer = vec![b'~'; delims as usize];
        let res = self.tree.add(Node::new(NodeType::Text));
        self.tree.set_literal_owned(res, &buffer);
        {
            let n = self.tree.m(res);
            n.start_line = subj.line;
            n.end_line = subj.line;
            n.start_column = Self::get_column(subj) - delims;
        }
        if (left_flanking || right_flanking)
            && (delims == 2
                || (self.config.options & OPT_STRIKETHROUGH_DOUBLE_TILDE == 0 && delims == 1))
        {
            self.push_delimiter(subj, c, left_flanking, right_flanking, res);
        }
        res
    }

    /// strikethrough.c insert.
    fn strikethrough_insert(&mut self, subj: &mut Subject, opener: u32, closer: u32) -> u32 {
        let res = subj.delims[closer as usize].next;
        let strikethrough = subj.delims[opener as usize].inl_text;
        let closer_inl = subj.delims[closer as usize].inl_text;
        'done: {
            if self.tree.n(strikethrough).literal.len != self.tree.n(closer_inl).literal.len {
                break 'done;
            }
            if !self.tree.set_type(strikethrough, NodeType::Strikethrough) {
                break 'done;
            }
            self.tree.m(strikethrough).ext = Ext::Strikethrough;
            let mut tmp = self.tree.n(strikethrough).next;
            while tmp != NONE {
                if tmp == closer_inl {
                    break;
                }
                let next = self.tree.n(tmp).next;
                self.tree.append_child(strikethrough, tmp);
                tmp = next;
            }
            let end_column = {
                let c = self.tree.n(closer_inl);
                c.start_column + c.literal.len as i32 - 1
            };
            self.tree.m(strikethrough).end_column = end_column;
            self.tree.free(closer_inl);
        }
        let mut delim = closer;
        while delim != NO_DELIM && delim != opener {
            let tmp = subj.delims[delim as usize].previous;
            Self::remove_delimiter(subj, delim);
            delim = tmp;
        }
        Self::remove_delimiter(subj, opener);
        res
    }

    // The autolink extension.

    /// cmark_inline_parser_in_bracket.
    fn in_bracket(subj: &Subject, image: bool) -> bool {
        match subj.brackets.last() {
            None => false,
            Some(b) => {
                if image {
                    b.in_bracket_image1
                } else {
                    b.in_bracket_image0
                }
            }
        }
    }

    /// autolink.c match.
    fn autolink_match(&mut self, subj: &mut Subject, parent: NodeId, c: u8) -> NodeId {
        if Self::in_bracket(subj, false) || Self::in_bracket(subj, true) {
            return NONE;
        }
        if c == b':' {
            return self.url_match(subj, parent);
        }
        if c == b'w' {
            return self.www_match(subj);
        }
        NONE
    }

    /// www_match.
    fn www_match(&mut self, subj: &mut Subject) -> NodeId {
        let max_rewind = subj.pos as usize;
        let chunk = subj.data();
        let data = &chunk[max_rewind..];
        let size = data.len();
        let start = Self::get_column(subj);

        if max_rewind > 0 {
            let before = chunk[max_rewind - 1];
            if !(before == 0 || b"*_~(".contains(&before) || is_space(before)) {
                return NONE;
            }
        }
        if size < 4 || &data[..4] != b"www." {
            return NONE;
        }
        let mut link_end = check_domain(data, size, false);
        if link_end == 0 {
            return NONE;
        }
        while link_end < size && !is_space(data[link_end]) && data[link_end] != b'<' {
            link_end += 1;
        }
        link_end = autolink_delim(data, link_end);
        if link_end == 0 {
            return NONE;
        }
        let mut url = Vec::with_capacity(7 + link_end);
        url.extend_from_slice(b"http://");
        url.extend_from_slice(&data[..link_end]);
        subj.pos = (max_rewind + link_end) as i32;

        let url = self.tree.intern(&url);
        let node = self.tree.add(Node::new(NodeType::Link));
        self.tree.m(node).url = url;
        let text = self.tree.add(Node::new(NodeType::Text));
        let view = subj.view(max_rewind as i32, link_end as i32);
        self.tree.set_literal_view(text, view);
        self.tree.append_child(node, text);
        let end = Self::get_column(subj) - 1;
        for id in [node, text] {
            let n = self.tree.m(id);
            n.start_line = subj.line;
            n.end_line = subj.line;
            n.start_column = start - 1;
            n.end_column = end;
        }
        node
    }

    /// url_match.
    fn url_match(&mut self, subj: &mut Subject, parent: NodeId) -> NodeId {
        let max_rewind = subj.pos as usize;
        let chunk = subj.data();
        let data = &chunk[max_rewind..];
        let size = data.len();
        if size < 4 || data[1] != b'/' || data[2] != b'/' {
            return NONE;
        }
        let mut rewind = 0usize;
        while rewind < max_rewind && is_alpha(chunk[max_rewind - rewind - 1]) {
            rewind += 1;
        }
        if !autolink_issafe(&chunk[max_rewind - rewind..]) {
            return NONE;
        }
        let mut link_end = 3usize;
        let domain_len = check_domain(&data[link_end..], size - link_end, true);
        if domain_len == 0 {
            return NONE;
        }
        link_end += domain_len;
        while link_end < size && !is_space(data[link_end]) && data[link_end] != b'<' {
            link_end += 1;
        }
        link_end = autolink_delim(data, link_end);
        if link_end == 0 {
            return NONE;
        }
        subj.pos = (max_rewind + link_end) as i32;
        self.node_unput(parent, rewind as i32);

        let url = subj.view((max_rewind - rewind) as i32, (link_end + rewind) as i32);
        let node = self.tree.add(Node::new(NodeType::Link));
        self.tree.m(node).url = url;
        let text = self.tree.add(Node::new(NodeType::Text));
        self.tree.set_literal_view(text, url);
        self.tree.append_child(node, text);
        let end = Self::get_column(subj) - 1;
        for id in [node, text] {
            let n = self.tree.m(id);
            n.start_line = subj.line;
            n.end_line = subj.line;
            n.start_column = (max_rewind - rewind) as i32;
            n.end_column = end;
        }
        node
    }

    /// cmark_node_unput.
    fn node_unput(&mut self, node: NodeId, n: i32) {
        let mut n = n;
        let mut node = self.tree.n(node).last_child;
        while n > 0 && node != NONE && self.tree.kind(node) == NodeType::Text {
            let lit = &mut self.tree.m(node).literal;
            if (lit.len as i32) < n {
                n -= lit.len as i32;
                lit.len = 0;
            } else {
                lit.len -= n as u32;
                n = 0;
            }
            node = self.tree.n(node).prev;
        }
    }
}

/// S_normalize_code: line ends become spaces, then one leading and one
/// trailing space go, unless the span is all spaces. Works in place like
/// the C, so its reads after writes are kept.
fn normalize_code(s: &mut Vec<u8>) {
    let mut w = 0usize;
    let mut contains_nonspace = false;
    let size = s.len();
    for r in 0..size {
        match s[r] {
            b'\r' => {
                if strbuf::at(s, r + 1) != b'\n' {
                    s[w] = b' ';
                    w += 1;
                }
            }
            b'\n' => {
                s[w] = b' ';
                w += 1;
            }
            c => {
                s[w] = c;
                w += 1;
            }
        }
        if s[r] != b' ' {
            contains_nonspace = true;
        }
    }
    if contains_nonspace && strbuf::at(s, 0) == b' ' && w > 0 && s[w - 1] == b' ' {
        strbuf::drop_front(s, 1);
        strbuf::truncate(s, w as isize - 2);
    } else {
        strbuf::truncate(s, w as isize);
    }
}

/// is_valid_hostchar.
fn is_valid_hostchar(link: &[u8]) -> bool {
    let (r, ch) = utf8::iterate(link);
    if r < 0 {
        return false;
    }
    !utf8::is_space(ch) && !utf8::is_punctuation(ch)
}

/// sd_autolink_issafe.
fn autolink_issafe(link: &[u8]) -> bool {
    for uri in [&b"http://"[..], b"https://", b"ftp://"] {
        let len = uri.len();
        if link.len() > len
            && link[..len].eq_ignore_ascii_case(uri)
            && is_valid_hostchar(&link[len..])
        {
            return true;
        }
    }
    false
}

/// autolink_delim.
fn autolink_delim(data: &[u8], link_end: usize) -> usize {
    let mut link_end = link_end;
    let mut closing = 0usize;
    let mut opening = 0usize;
    for (i, &c) in data.iter().enumerate().take(link_end) {
        if c == b'<' {
            link_end = i;
            break;
        } else if c == b'(' {
            opening += 1;
        } else if c == b')' {
            closing += 1;
        }
    }
    while link_end > 0 {
        match data[link_end - 1] {
            b')' => {
                if closing <= opening {
                    return link_end;
                }
                closing -= 1;
                link_end -= 1;
            }
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' => {
                link_end -= 1;
            }
            b';' => {
                if link_end <= 2 {
                    link_end -= 1;
                    continue;
                }
                let mut new_end = link_end - 2;
                while new_end > 0 && is_alpha(data[new_end]) {
                    new_end -= 1;
                }
                if new_end < link_end - 2 && data[new_end] == b'&' {
                    link_end = new_end;
                } else {
                    link_end -= 1;
                }
            }
            _ => return link_end,
        }
    }
    link_end
}

/// check_domain.
fn check_domain(data: &[u8], size: usize, allow_short: bool) -> usize {
    let mut np = 0usize;
    let mut uscore1 = 0usize;
    let mut uscore2 = 0usize;
    let mut i = 1usize;
    while i < size.wrapping_sub(1) {
        if data[i] == b'\\' && i < size.wrapping_sub(2) {
            i += 1;
        }
        if data[i] == b'_' {
            uscore2 += 1;
        } else if data[i] == b'.' {
            uscore1 = uscore2;
            uscore2 = 0;
            np += 1;
        } else if !is_valid_hostchar(&data[i..size]) && data[i] != b'-' {
            break;
        }
        i += 1;
    }
    if (uscore1 > 0 || uscore2 > 0) && np <= 10 {
        return 0;
    }
    if allow_short || np != 0 { i } else { 0 }
}

// The autolink extension's postprocessing of text nodes into email links.

/// validate_protocol, with `at` the position of the '@' in `data`.
fn validate_protocol(
    protocol: &[u8],
    data: &[u8],
    at: usize,
    rewind: usize,
    max_rewind: usize,
) -> bool {
    let len = protocol.len();
    if len + rewind > max_rewind {
        return false;
    }
    if &data[at - rewind - len..at - rewind] != protocol {
        return false;
    }
    if len == max_rewind - rewind {
        return true;
    }
    let prev_char = data[at - (rewind + len + 1)];
    !is_alnum(prev_char)
}

/// postprocess_text.
fn postprocess_text(tree: &mut Tree, text: NodeId) {
    let detached = tree.n(text).literal;
    if !tree.bytes(detached).contains(&b'@') {
        // Nothing to split: the C only makes the literal owned.
        tree.m(text).flags |= FLAG_LITERAL_OWNED;
        return;
    }
    // The C reads the original literal while it splits the node.
    let data_vec = tree.bytes(detached).to_vec();
    let data = data_vec.as_slice();
    let base = detached.start;
    let mut text = text;
    let mut start = 0usize;
    let mut offset = 0usize;
    let mut remaining = data.len();
    let view = |s: usize, l: usize| Str {
        start: base + s as u32,
        len: l as u32,
    };
    // cmark_chunk_dup of the detached chunk: a view, owned only after
    // cmark_chunk_to_cstr.
    tree.set_literal_view(text, view(0, data.len()));

    loop {
        // Past the limit the parse is dropped, so stop splitting.
        if offset >= remaining || tree.over_limit() {
            break;
        }
        let from = start + offset;
        let Some(found) = data[from..from + (remaining - offset)]
            .iter()
            .position(|&c| c == b'@')
        else {
            break;
        };
        let mut max_rewind = found;
        let mut auto_mailto = true;
        let mut is_xmpp = false;
        let mut rewind;
        let mut link_end = 0usize;
        let mut np = 0usize;
        'found_at: loop {
            let at = start + offset + max_rewind;
            rewind = 0;
            while rewind < max_rewind {
                let c = data[at - rewind - 1];
                if is_alnum(c) {
                    rewind += 1;
                    continue;
                }
                if c == 0 || b".+-_".contains(&c) {
                    rewind += 1;
                    continue;
                }
                if c == 0 || c == b':' {
                    if validate_protocol(b"mailto:", data, at, rewind, max_rewind) {
                        auto_mailto = false;
                        rewind += 1;
                        continue;
                    }
                    if validate_protocol(b"xmpp:", data, at, rewind, max_rewind) {
                        auto_mailto = false;
                        is_xmpp = true;
                        rewind += 1;
                        continue;
                    }
                }
                break;
            }
            if rewind == 0 {
                break 'found_at;
            }
            link_end = 1usize;
            while link_end < remaining - offset - max_rewind {
                let c = data[at + link_end];
                if is_alnum(c) {
                    link_end += 1;
                    continue;
                }
                if c == b'@' {
                    offset += max_rewind + 1;
                    max_rewind = link_end - 1;
                    continue 'found_at;
                } else if c == b'.'
                    && link_end < remaining - offset - max_rewind - 1
                    && is_alnum(data[at + link_end + 1])
                {
                    np += 1;
                } else if c == b'/' && is_xmpp {
                    link_end += 1;
                    continue;
                } else if c != b'-' && c != b'_' {
                    break;
                }
                link_end += 1;
            }
            break 'found_at;
        }
        if rewind == 0 {
            offset += max_rewind + 1;
            continue;
        }
        let at = start + offset + max_rewind;
        if link_end < 2
            || np == 0
            || (!is_alpha(data[at + link_end - 1]) && data[at + link_end - 1] != b'.')
        {
            offset += max_rewind + link_end;
            continue;
        }
        link_end = autolink_delim(&data[at..], link_end);
        if link_end == 0 {
            offset += max_rewind + 1;
            continue;
        }

        let mut url = Vec::with_capacity(7 + link_end + rewind);
        if auto_mailto {
            url.extend_from_slice(b"mailto:");
        }
        url.extend_from_slice(&data[at - rewind..at + link_end]);
        let url = tree.intern(&url);
        let link_node = tree.add(Node::new(NodeType::Link));
        tree.m(link_node).url = url;
        let link_text = tree.add(Node::new(NodeType::Text));
        tree.set_literal_view(link_text, view(at - rewind, link_end + rewind));
        tree.m(link_text).flags |= FLAG_LITERAL_OWNED;
        tree.append_child(link_node, link_text);
        tree.insert_after(text, link_node);

        let post = tree.add(Node::new(NodeType::Text));
        let post_start = at + link_end;
        let post_len = remaining - offset - max_rewind - link_end;
        tree.set_literal_view(post, view(post_start, post_len));
        tree.insert_after(link_node, post);

        tree.set_literal_view(text, view(start, offset + max_rewind - rewind));
        tree.m(text).flags |= FLAG_LITERAL_OWNED;

        text = post;
        start += offset + max_rewind + link_end;
        remaining -= offset + max_rewind + link_end;
        offset = 0;
    }
    // cmark_chunk_to_cstr: the last piece becomes owned, same bytes. Pool
    // bytes never change, so a view flagged as owned stands for the copy.
    tree.m(text).flags |= FLAG_LITERAL_OWNED;
}

/// The autolink extension's postprocess.
pub fn autolink_postprocess(tree: &mut Tree, root: NodeId) {
    tree.consolidate_text_nodes(root);
    let mut iter = Iter::new(root);
    let mut in_link = false;
    loop {
        let ev = iter.next(tree);
        if ev == Event::Done || tree.over_limit() {
            break;
        }
        let node = iter.node();
        let kind = tree.kind(node);
        if in_link {
            if ev == Event::Exit && kind == NodeType::Link {
                in_link = false;
            }
            continue;
        }
        if ev == Event::Enter && kind == NodeType::Link {
            in_link = true;
            continue;
        }
        if ev == Event::Enter && kind == NodeType::Text {
            postprocess_text(tree, node);
        }
    }
}
