//! blocks.c, with the block parts of the table and tasklist extensions.

use crate::ctype::{is_digit, is_space};
use crate::houdini;
use crate::inlines::{InlineConfig, InlineParser, autolink_postprocess, parse_reference_inline};
use crate::map::{Footnote, FootnoteMap, RefMap, normalize_label};
use crate::node::*;
use crate::scanners;
use crate::strbuf;
use crate::utf8;
use crate::{Extensions, OPT_FOOTNOTES, OPT_VALIDATE_UTF8};

const CODE_INDENT: i32 = 4;
const TAB_STOP: i32 = 4;
const MAX_LIST_DEPTH: usize = 100;
const MAX_BLOCK_QUOTE_DEPTH: usize = 512;
const MAX_AUTOCOMPLETED_CELLS: i32 = 0x80000;

#[inline]
fn is_line_end_char(c: u8) -> bool {
    c == b'\n' || c == b'\r'
}

#[inline]
fn is_space_or_tab(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

#[inline]
fn accepts_lines(kind: NodeType) -> bool {
    matches!(
        kind,
        NodeType::Paragraph | NodeType::Heading | NodeType::CodeBlock
    )
}

/// is_blank: only spaces and tabs up to a line end.
fn is_blank(s: &[u8], offset: usize) -> bool {
    for &c in &s[offset.min(s.len())..] {
        match c {
            b'\r' | b'\n' => return true,
            b' ' | b'\t' => {}
            _ => return false,
        }
    }
    true
}

/// remove_trailing_blank_lines.
fn remove_trailing_blank_lines(ln: &mut Vec<u8>) {
    let mut i = ln.len() as isize - 1;
    while i >= 0 {
        let c = ln[i as usize];
        if c != b' ' && c != b'\t' && !is_line_end_char(c) {
            break;
        }
        i -= 1;
    }
    if i < 0 {
        ln.clear();
        return;
    }
    let mut i = i as usize;
    while i < ln.len() {
        if is_line_end_char(ln[i]) {
            ln.truncate(i);
            break;
        }
        i += 1;
    }
}

/// A row of the table extension.
struct TableCellText {
    buf: Vec<u8>,
    start_offset: i32,
    end_offset: i32,
    internal_offset: i32,
}

struct TableRowText {
    paragraph_offset: i32,
    cells: Vec<TableCellText>,
}

/// unescape_pipes: drops backslashes before pipes.
fn unescape_pipes(string: &[u8]) -> Vec<u8> {
    let mut res = string.to_vec();
    let len = res.len();
    let mut w = 0;
    let mut r = 0;
    while r < len {
        if res[r] == b'\\' && strbuf::at(&res, r + 1) == b'|' {
            r += 1;
        }
        res[w] = res[r];
        w += 1;
        r += 1;
    }
    res.truncate(w);
    res
}

/// row_from_string over string[..len].
fn row_from_string(string: &[u8]) -> Option<TableRowText> {
    let len = string.len() as i32;
    let scan = |f: fn(&[u8]) -> usize, offset: i32| -> i32 {
        if offset < 0 {
            return 0;
        }
        scanners::ext_scan_at(f, string, offset as usize) as i32
    };
    let mut row = TableRowText {
        paragraph_offset: 0,
        cells: Vec::new(),
    };
    let mut int_overflow_abort = false;
    let mut offset = scan(scanners::table_cell_end, 0);
    let mut expect_more_cells = true;
    while offset < len && expect_more_cells {
        let cell_matched = scan(scanners::table_cell, offset);
        let pipe_matched = scan(scanners::table_cell_end, offset + cell_matched);
        if cell_matched != 0 || pipe_matched != 0 {
            let mut cell_buf =
                unescape_pipes(&string[offset as usize..(offset + cell_matched) as usize]);
            strbuf::trim(&mut cell_buf);
            // append_row_cell refuses the 65536th cell.
            if row.cells.len() + 1 > u16::MAX as usize {
                int_overflow_abort = true;
                break;
            }
            let mut cell = TableCellText {
                buf: cell_buf,
                start_offset: offset,
                end_offset: offset + cell_matched - 1,
                internal_offset: 0,
            };
            while cell.start_offset > row.paragraph_offset
                && string[(cell.start_offset - 1) as usize] != b'|'
            {
                cell.start_offset -= 1;
                cell.internal_offset += 1;
            }
            row.cells.push(cell);
        }
        offset += cell_matched + pipe_matched;
        if pipe_matched != 0 {
            expect_more_cells = true;
        } else {
            let row_end_offset = scan(scanners::table_row_end, offset);
            offset += row_end_offset;
            if row_end_offset != 0 && offset != len {
                row.paragraph_offset = offset;
                row.cells.clear();
                offset += scan(scanners::table_cell_end, offset);
                expect_more_cells = true;
            } else {
                expect_more_cells = false;
            }
        }
    }
    if offset != len || row.cells.is_empty() || int_overflow_abort {
        return None;
    }
    Some(row)
}

pub struct Parser {
    pub tree: Tree,
    refmap: RefMap,
    pub root: NodeId,
    current: NodeId,
    line_number: i32,
    offset: i32,
    column: i32,
    first_nonspace: i32,
    first_nonspace_column: i32,
    thematic_break_kill_pos: i32,
    indent: i32,
    blank: bool,
    partially_consumed_tab: bool,
    curline: Vec<u8>,
    /// The current line's chunk length; chop_trailing_hashtags shortens it.
    input_len: i32,
    last_line_length: i32,
    linebuf: Vec<u8>,
    options: u32,
    last_buffer_ended_with_cr: bool,
    total_size: u64,
    extensions: Extensions,
    /// The memory limit was passed: lines are ignored, finish() fails.
    aborted: bool,
}

impl Parser {
    pub fn new(options: u32, extensions: Extensions) -> Parser {
        let mut tree = Tree::new();
        let root = tree.add(Self::make_block(NodeType::Document, 1, 1));
        Parser {
            tree,
            refmap: RefMap::new(),
            root,
            current: root,
            line_number: 0,
            offset: 0,
            column: 0,
            first_nonspace: 0,
            first_nonspace_column: 0,
            thematic_break_kill_pos: 0,
            indent: 0,
            blank: false,
            partially_consumed_tab: false,
            curline: Vec::with_capacity(256),
            input_len: 0,
            last_line_length: 0,
            linebuf: Vec::new(),
            options,
            last_buffer_ended_with_cr: false,
            total_size: 0,
            extensions,
            aborted: false,
        }
    }

    fn make_block(kind: NodeType, start_line: i32, start_column: i32) -> Node {
        let mut node = Node::new(kind);
        node.flags = FLAG_OPEN;
        node.start_line = start_line;
        node.start_column = start_column;
        node.end_line = start_line;
        node
    }

    /// peek_at: the line's bytes, then its NUL terminator.
    #[inline]
    fn peek(&self, n: i32) -> u8 {
        if n < 0 {
            return 0;
        }
        strbuf::at(&self.curline, n as usize)
    }

    /// The current line as a chunk.
    #[inline]
    fn line(&self) -> &[u8] {
        &self.curline[..self.input_len as usize]
    }

    #[inline]
    fn scan(&self, scanner: fn(&[u8]) -> usize, offset: i32) -> i32 {
        if offset < 0 {
            return 0;
        }
        scanners::scan_at(scanner, self.line(), offset as usize) as i32
    }

    #[inline]
    fn last_line_blank(&self, id: NodeId) -> bool {
        self.tree.n(id).flags & FLAG_LAST_LINE_BLANK != 0
    }

    fn set_last_line_blank(&mut self, id: NodeId, is_blank: bool) {
        let n = self.tree.m(id);
        if is_blank {
            n.flags |= FLAG_LAST_LINE_BLANK;
        } else {
            n.flags &= !FLAG_LAST_LINE_BLANK;
        }
    }

    /// add_line.
    fn add_line(&mut self, node: NodeId) {
        if self.partially_consumed_tab {
            self.offset += 1;
            let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
            let content = &mut self.tree.nodes[node as usize].content;
            for _ in 0..chars_to_tab {
                content.push(b' ');
            }
        }
        if self.input_len > self.offset {
            let (from, to) = (self.offset as usize, self.input_len as usize);
            self.tree.accounted += to - from;
            let content = &mut self.tree.nodes[node as usize].content;
            content.extend_from_slice(&self.curline[from..to]);
        }
    }

    /// S_ends_with_blank_line, iterative.
    fn ends_with_blank_line(&mut self, node: NodeId) -> bool {
        let mut node = node;
        while self.tree.n(node).flags & FLAG_LAST_LINE_CHECKED == 0 {
            let n = self.tree.m(node);
            n.flags |= FLAG_LAST_LINE_CHECKED;
            if (n.kind == NodeType::List || n.kind == NodeType::Item) && n.last_child != NONE {
                node = n.last_child;
            } else {
                break;
            }
        }
        self.last_line_blank(node)
    }

    /// resolve_reference_link_definitions: true if content remains.
    fn resolve_reference_link_definitions(&mut self, b: NodeId) -> bool {
        let mut content = std::mem::take(&mut self.tree.m(b).content);
        let mut consumed = 0;
        while consumed < content.len() && content[consumed] == b'[' {
            let pos =
                parse_reference_inline(&mut self.tree, &mut self.refmap, &content[consumed..]);
            if pos == 0 {
                break;
            }
            consumed += pos;
        }
        strbuf::drop_front(&mut content, consumed);
        let has_content = !is_blank(&content, 0);
        self.tree.m(b).content = content;
        has_content
    }

    /// finalize: closes a block, returning its parent.
    fn finalize(&mut self, b: NodeId) -> NodeId {
        let parent = self.tree.n(b).parent;
        self.tree.m(b).flags &= !FLAG_OPEN;

        let kind = self.tree.kind(b);
        if self.curline.is_empty() {
            let (line, column) = (self.line_number, self.last_line_length);
            let n = self.tree.m(b);
            n.end_line = line;
            n.end_column = column;
        } else if kind == NodeType::Document
            || (kind == NodeType::CodeBlock && self.tree.n(b).fenced)
            || (kind == NodeType::Heading && self.tree.n(b).setext)
        {
            let mut end_column = self.curline.len();
            if end_column > 0 && self.curline[end_column - 1] == b'\n' {
                end_column -= 1;
            }
            if end_column > 0 && self.curline[end_column - 1] == b'\r' {
                end_column -= 1;
            }
            let line = self.line_number;
            let n = self.tree.m(b);
            n.end_line = line;
            n.end_column = end_column as i32;
        } else {
            let (line, column) = (self.line_number - 1, self.last_line_length);
            let n = self.tree.m(b);
            n.end_line = line;
            n.end_column = column;
        }

        match kind {
            NodeType::Paragraph => {
                if !self.resolve_reference_link_definitions(b) {
                    self.tree.free(b);
                }
            }
            NodeType::CodeBlock => {
                let mut content = std::mem::take(&mut self.tree.m(b).content);
                if !self.tree.n(b).fenced {
                    remove_trailing_blank_lines(&mut content);
                    content.push(b'\n');
                } else {
                    let mut pos = 0;
                    while pos < content.len() && !is_line_end_char(content[pos]) {
                        pos += 1;
                    }
                    let mut tmp = Vec::new();
                    houdini::unescape_html_f(&mut tmp, &content[..pos]);
                    strbuf::trim(&mut tmp);
                    strbuf::unescape(&mut tmp);
                    let info = self.tree.intern(&tmp);
                    self.tree.m(b).info = info;
                    if strbuf::at(&content, pos) == b'\r' {
                        pos += 1;
                    }
                    if strbuf::at(&content, pos) == b'\n' {
                        pos += 1;
                    }
                    strbuf::drop_front(&mut content, pos);
                }
                self.tree.set_literal_owned(b, &content);
            }
            NodeType::HtmlBlock => {
                let content = std::mem::take(&mut self.tree.m(b).content);
                self.tree.set_literal_owned(b, &content);
            }
            NodeType::List => {
                let mut tight = true;
                let mut item = self.tree.n(b).first_child;
                'items: while item != NONE {
                    if self.last_line_blank(item) && self.tree.n(item).next != NONE {
                        tight = false;
                        break;
                    }
                    let mut subitem = self.tree.n(item).first_child;
                    while subitem != NONE {
                        if (self.tree.n(item).next != NONE || self.tree.n(subitem).next != NONE)
                            && self.ends_with_blank_line(subitem)
                        {
                            tight = false;
                            break 'items;
                        }
                        subitem = self.tree.n(subitem).next;
                    }
                    item = self.tree.n(item).next;
                }
                self.tree.m(b).list.tight = tight;
            }
            _ => {}
        }
        parent
    }

    /// add_child: closes blocks until one can hold the new child.
    fn add_child(&mut self, parent: NodeId, block_type: NodeType, start_column: i32) -> NodeId {
        let mut parent = parent;
        while !self.tree.can_contain_type(parent, block_type) {
            parent = self.finalize(parent);
        }
        let child = self
            .tree
            .add(Self::make_block(block_type, self.line_number, start_column));
        self.tree.append_child_raw(parent, child);
        child
    }

    /// contains_inlines.
    fn contains_inlines(&self, id: NodeId) -> bool {
        let n = self.tree.n(id);
        if n.ext == Ext::Table {
            return n.kind == NodeType::TableCell;
        }
        n.kind == NodeType::Paragraph || n.kind == NodeType::Heading
    }

    /// process_inlines.
    fn process_inlines(&mut self) {
        let config = InlineConfig::new(
            self.options,
            self.extensions.strikethrough,
            self.extensions.autolink,
        );
        let mut iter = Iter::new(self.root);
        loop {
            let ev = iter.next(&self.tree);
            if ev == Event::Done {
                break;
            }
            let cur = iter.node();
            if ev == Event::Enter && self.contains_inlines(cur) {
                let mut inline_parser = InlineParser {
                    tree: &mut self.tree,
                    refmap: &mut self.refmap,
                    config: &config,
                };
                inline_parser.parse_inlines(cur);
                if self.tree.over_limit() {
                    self.aborted = true;
                    return;
                }
            }
        }
    }

    /// process_footnotes.
    fn process_footnotes(&mut self) {
        let mut map = FootnoteMap::new();
        let mut iter = Iter::new(self.root);
        loop {
            let ev = iter.next(&self.tree);
            if ev == Event::Done {
                break;
            }
            let cur = iter.node();
            if ev == Event::Exit && self.tree.kind(cur) == NodeType::FootnoteDefinition {
                let label = self.tree.bytes(self.tree.n(cur).literal);
                if let Some(reflabel) = normalize_label(label) {
                    map.insert(reflabel, 0, Footnote { node: cur, ix: 0 });
                }
            }
        }

        let mut iter = Iter::new(self.root);
        let mut ix: u32 = 0;
        loop {
            let ev = iter.next(&self.tree);
            if ev == Event::Done {
                break;
            }
            let cur = iter.node();
            if ev == Event::Exit && self.tree.kind(cur) == NodeType::FootnoteReference {
                let literal = self.tree.n(cur).literal;
                let label = self.tree.bytes(literal).to_vec();
                if let Some((index, mut footnote)) = map.lookup(&label) {
                    if footnote.ix == 0 {
                        ix += 1;
                        footnote.ix = ix;
                        map.set_value(index, footnote);
                    }
                    let def = footnote.node;
                    self.tree.m(cur).parent_footnote_def = def;
                    let count = self.tree.n(def).footnote_count + 1;
                    self.tree.m(def).footnote_count = count;
                    self.tree.m(cur).footnote_count = count;
                    let number = footnote.ix.to_string();
                    self.tree.set_literal_owned(cur, number.as_bytes());
                } else {
                    let mut buf = Vec::with_capacity(label.len() + 3);
                    buf.extend_from_slice(b"[^");
                    buf.extend_from_slice(&label);
                    buf.push(b']');
                    let text = self.tree.add(Node::new(NodeType::Text));
                    self.tree.set_literal_owned(text, &buf);
                    self.tree.insert_after(cur, text);
                    self.tree.free(cur);
                }
            }
        }

        if let Some(sorted) = map.sorted() {
            let mut order = sorted.to_vec();
            order.sort_by_key(|&i| map.value(i as usize).ix);
            for i in order {
                let footnote = map.value(i as usize);
                if footnote.ix == 0 {
                    self.tree.unlink(footnote.node);
                    continue;
                }
                self.tree.append_child(self.root, footnote.node);
                map.set_value(
                    i as usize,
                    Footnote {
                        node: NONE,
                        ix: footnote.ix,
                    },
                );
            }
        }
        // cmark_unlink_footnotes_map, then the map frees those nodes.
        let leftover: Vec<NodeId> = map
            .values()
            .map(|f| f.node)
            .filter(|&n| n != NONE)
            .collect();
        for node in leftover {
            self.tree.unlink(node);
        }
    }

    /// parse_list_marker.
    fn parse_list_marker(&self, pos: i32, interrupts_paragraph: bool) -> Option<(i32, ListData)> {
        let startpos = pos;
        let mut pos = pos;
        let c = self.peek(pos);
        let data;
        if c == b'*' || c == b'-' || c == b'+' {
            pos += 1;
            if !is_space(self.peek(pos)) {
                return None;
            }
            if interrupts_paragraph {
                let mut i = pos;
                while is_space_or_tab(self.peek(i)) {
                    i += 1;
                }
                if self.peek(i) == b'\n' {
                    return None;
                }
            }
            data = ListData {
                list_type: ListType::Bullet,
                bullet_char: c,
                start: 0,
                delimiter: Delim::None,
                tight: false,
                ..ListData::default()
            };
        } else if is_digit(c) {
            let mut start: i32 = 0;
            let mut digits = 0;
            loop {
                start = 10 * start + (self.peek(pos) as i32 - b'0' as i32);
                pos += 1;
                digits += 1;
                if !(digits < 9 && is_digit(self.peek(pos))) {
                    break;
                }
            }
            if interrupts_paragraph && start != 1 {
                return None;
            }
            let c = self.peek(pos);
            if c == b'.' || c == b')' {
                pos += 1;
                if !is_space(self.peek(pos)) {
                    return None;
                }
                if interrupts_paragraph {
                    let mut i = pos;
                    while is_space_or_tab(self.peek(i)) {
                        i += 1;
                    }
                    if is_line_end_char(self.peek(i)) {
                        return None;
                    }
                }
                data = ListData {
                    list_type: ListType::Ordered,
                    bullet_char: 0,
                    start,
                    delimiter: if c == b'.' {
                        Delim::Period
                    } else {
                        Delim::Paren
                    },
                    tight: false,
                    ..ListData::default()
                };
            } else {
                return None;
            }
        } else {
            return None;
        }
        Some((pos - startpos, data))
    }

    /// finalize_document.
    fn finalize_document(&mut self) {
        while self.current != self.root {
            self.current = self.finalize(self.current);
        }
        self.finalize(self.root);
        self.refmap.max_ref_size = if self.total_size > 100000 {
            self.total_size as usize
        } else {
            100000
        };
        self.process_inlines();
        if !self.aborted && self.options & OPT_FOOTNOTES != 0 {
            self.process_footnotes();
        }
    }

    /// cmark_parser_feed.
    pub fn feed(&mut self, buffer: &[u8]) {
        self.parser_feed(buffer, false);
    }

    /// S_parser_feed.
    fn parser_feed(&mut self, buffer: &[u8], eof: bool) {
        const REPL: &[u8] = b"\xEF\xBF\xBD";
        let len = buffer.len();
        if len as u64 > u32::MAX as u64 - self.total_size {
            self.total_size = u32::MAX as u64;
        } else {
            self.total_size += len as u64;
        }
        if len == 0 && !eof {
            return;
        }
        let mut pos = 0;
        if self.last_buffer_ended_with_cr && len > 0 && buffer[0] == b'\n' {
            pos += 1;
        }
        self.last_buffer_ended_with_cr = false;
        while pos < len {
            let mut eol = pos;
            let mut process = false;
            while eol < len {
                if is_line_end_char(buffer[eol]) {
                    process = true;
                    break;
                }
                if buffer[eol] == 0 {
                    break;
                }
                eol += 1;
            }
            if eol >= len && eof {
                process = true;
            }
            let chunk = &buffer[pos..eol];
            if process {
                if !self.linebuf.is_empty() {
                    self.linebuf.extend_from_slice(chunk);
                    let line = std::mem::take(&mut self.linebuf);
                    self.process_line(&line);
                    self.linebuf = line;
                    self.linebuf.clear();
                } else {
                    self.process_line(chunk);
                }
            } else if eol < len && buffer[eol] == 0 {
                self.linebuf.extend_from_slice(chunk);
                self.linebuf.extend_from_slice(REPL);
            } else {
                self.linebuf.extend_from_slice(chunk);
            }
            pos = eol;
            if pos < len {
                if buffer[pos] == 0 {
                    pos += 1;
                } else {
                    if buffer[pos] == b'\r' {
                        pos += 1;
                        if pos == len {
                            self.last_buffer_ended_with_cr = true;
                        }
                    }
                    if pos < len && buffer[pos] == b'\n' {
                        pos += 1;
                    }
                }
            }
        }
    }

    /// chop_trailing_hashtags on the current line.
    fn chop_trailing_hashtags(&mut self) {
        let mut len = self.input_len as usize;
        strbuf::chunk_rtrim(&self.curline, 0, &mut len);
        self.input_len = len as i32;
        let orig_n = self.input_len - 1;
        let mut n = orig_n;
        while n >= 0 && self.peek(n) == b'#' {
            n -= 1;
        }
        if n != orig_n && n >= 0 && is_space_or_tab(self.peek(n)) {
            let mut len = n as usize;
            strbuf::chunk_rtrim(&self.curline, 0, &mut len);
            self.input_len = len as i32;
        }
    }

    /// S_scan_thematic_break.
    fn scan_thematic_break(&mut self, offset: i32) -> i32 {
        let mut i = offset;
        let c = self.peek(i);
        if !(c == b'*' || c == b'_' || c == b'-') {
            self.thematic_break_kill_pos = i;
            return 0;
        }
        let mut count = 1;
        let mut nextc;
        loop {
            i += 1;
            nextc = self.peek(i);
            if nextc == 0 {
                break;
            }
            if nextc == c {
                count += 1;
            } else if nextc != b' ' && nextc != b'\t' {
                break;
            }
        }
        if count >= 3 && (nextc == b'\r' || nextc == b'\n') {
            (i - offset) + 1
        } else {
            self.thematic_break_kill_pos = i;
            0
        }
    }

    /// S_find_first_nonspace.
    fn find_first_nonspace(&mut self) {
        let mut chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
        if self.first_nonspace <= self.offset {
            self.first_nonspace = self.offset;
            self.first_nonspace_column = self.column;
            loop {
                let c = self.peek(self.first_nonspace);
                if c == b' ' {
                    self.first_nonspace += 1;
                    self.first_nonspace_column += 1;
                    chars_to_tab -= 1;
                    if chars_to_tab == 0 {
                        chars_to_tab = TAB_STOP;
                    }
                } else if c == b'\t' {
                    self.first_nonspace += 1;
                    self.first_nonspace_column += chars_to_tab;
                    chars_to_tab = TAB_STOP;
                } else {
                    break;
                }
            }
        }
        self.indent = self.first_nonspace_column - self.column;
        self.blank = is_line_end_char(self.peek(self.first_nonspace));
    }

    /// S_advance_offset.
    fn advance_offset(&mut self, count: i32, columns: bool) {
        let mut count = count;
        while count > 0 {
            let c = self.peek(self.offset);
            if c == 0 {
                break;
            }
            if c == b'\t' {
                let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
                if columns {
                    self.partially_consumed_tab = chars_to_tab > count;
                    let chars_to_advance = count.min(chars_to_tab);
                    self.column += chars_to_advance;
                    self.offset += if self.partially_consumed_tab { 0 } else { 1 };
                    count -= chars_to_advance;
                } else {
                    self.partially_consumed_tab = false;
                    self.column += chars_to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.partially_consumed_tab = false;
                self.offset += 1;
                self.column += 1;
                count -= 1;
            }
        }
    }

    fn last_child_is_open(&self, container: NodeId) -> bool {
        let last = self.tree.n(container).last_child;
        last != NONE && self.tree.n(last).flags & FLAG_OPEN != 0
    }

    fn parse_block_quote_prefix(&mut self) -> bool {
        if self.indent <= 3 && self.peek(self.first_nonspace) == b'>' {
            self.advance_offset(self.indent + 1, true);
            if is_space_or_tab(self.peek(self.offset)) {
                self.advance_offset(1, true);
            }
            true
        } else {
            false
        }
    }

    fn parse_footnote_definition_block_prefix(&mut self) -> bool {
        if self.indent >= 4 {
            self.advance_offset(4, true);
            true
        } else {
            // The C looks at the start of the line, not at the offset.
            self.input_len > 0
                && (self.curline[0] == b'\n' || (self.curline[0] == b'\r' && self.peek(1) == b'\n'))
        }
    }

    /// parse_node_item_prefix; the tasklist extension's match too.
    fn parse_node_item_prefix(&mut self, container: NodeId) -> bool {
        let (marker_offset, padding, has_children) = {
            let n = self.tree.n(container);
            (n.list.marker_offset, n.list.padding, n.first_child != NONE)
        };
        if self.indent >= marker_offset + padding {
            self.advance_offset(marker_offset + padding, true);
            true
        } else if self.blank && has_children {
            self.advance_offset(self.first_nonspace - self.offset, false);
            true
        } else {
            false
        }
    }

    fn parse_code_block_prefix(&mut self, container: NodeId, should_continue: &mut bool) -> bool {
        let (fenced, fence_char, fence_length, fence_offset) = {
            let n = self.tree.n(container);
            (n.fenced, n.fence_char, n.fence_length, n.fence_offset)
        };
        if !fenced {
            if self.indent >= CODE_INDENT {
                self.advance_offset(CODE_INDENT, true);
                true
            } else if self.blank {
                self.advance_offset(self.first_nonspace - self.offset, false);
                true
            } else {
                false
            }
        } else {
            let mut matched = 0;
            if self.indent <= 3 && self.peek(self.first_nonspace) == fence_char {
                matched = self.scan(scanners::close_code_fence, self.first_nonspace);
            }
            if matched >= fence_length as i32 {
                *should_continue = false;
                self.advance_offset(matched, false);
                self.current = self.finalize(container);
                false
            } else {
                let mut i = fence_offset as i32;
                while i > 0 && is_space_or_tab(self.peek(self.offset)) {
                    self.advance_offset(1, true);
                    i -= 1;
                }
                true
            }
        }
    }

    fn parse_html_block_prefix(&self, container: NodeId) -> bool {
        match self.tree.n(container).html_block_type {
            1..=5 => true,
            6 | 7 => !self.blank,
            _ => false,
        }
    }

    /// The extensions' last_block_matches.
    fn parse_extension_block(&mut self, container: NodeId) -> bool {
        match self.tree.n(container).ext {
            Ext::Table => self.table_matches(container),
            Ext::Tasklist => self.parse_node_item_prefix(container),
            _ => false,
        }
    }

    /// check_open_blocks: the last matching container (NONE when the line
    /// was used up) and whether all open blocks matched.
    fn check_open_blocks(&mut self) -> (NodeId, bool) {
        let mut should_continue = true;
        let mut container = self.root;
        let all_matched = loop {
            if !self.last_child_is_open(container) {
                break true;
            }
            container = self.tree.n(container).last_child;
            let cont_type = self.tree.kind(container);
            self.find_first_nonspace();
            if self.tree.n(container).ext != Ext::None {
                if !self.parse_extension_block(container) {
                    break false;
                }
                continue;
            }
            let matched = match cont_type {
                NodeType::BlockQuote => self.parse_block_quote_prefix(),
                NodeType::Item => self.parse_node_item_prefix(container),
                NodeType::CodeBlock => {
                    self.parse_code_block_prefix(container, &mut should_continue)
                }
                NodeType::Heading => false,
                NodeType::HtmlBlock => self.parse_html_block_prefix(container),
                NodeType::Paragraph => !self.blank,
                NodeType::FootnoteDefinition => self.parse_footnote_definition_block_prefix(),
                _ => true,
            };
            if !matched {
                break false;
            }
        };
        if !all_matched {
            container = self.tree.n(container).parent;
        }
        if !should_continue {
            container = NONE;
        }
        (container, all_matched)
    }

    /// open_new_blocks.
    fn open_new_blocks(&mut self, container: &mut NodeId, all_matched: bool) {
        let mut maybe_lazy = self.tree.kind(self.current) == NodeType::Paragraph;
        let mut cont_type = self.tree.kind(*container);
        let mut depth: usize = 0;

        while cont_type != NodeType::CodeBlock && cont_type != NodeType::HtmlBlock {
            depth += 1;
            self.find_first_nonspace();
            let indented = self.indent >= CODE_INDENT;
            let fns = self.first_nonspace;

            'branch: {
                if !indented && depth < MAX_BLOCK_QUOTE_DEPTH && self.peek(fns) == b'>' {
                    let blockquote_startpos = fns;
                    self.advance_offset(fns + 1 - self.offset, false);
                    if is_space_or_tab(self.peek(self.offset)) {
                        self.advance_offset(1, true);
                    }
                    *container =
                        self.add_child(*container, NodeType::BlockQuote, blockquote_startpos + 1);
                    break 'branch;
                }
                if !indented {
                    let matched = self.scan(scanners::atx_heading_start, fns);
                    if matched != 0 {
                        let heading_startpos = fns;
                        self.advance_offset(fns + matched - self.offset, false);
                        *container =
                            self.add_child(*container, NodeType::Heading, heading_startpos + 1);
                        let line = self.line();
                        let from = (self.first_nonspace as usize).min(line.len());
                        let mut hashpos = match line[from..].iter().position(|&c| c == b'#') {
                            Some(p) => (from + p) as i32,
                            None => line.len() as i32,
                        };
                        let mut level = 0;
                        while self.peek(hashpos) == b'#' {
                            level += 1;
                            hashpos += 1;
                        }
                        let n = self.tree.m(*container);
                        n.level = level;
                        n.setext = false;
                        n.internal_offset = matched;
                        break 'branch;
                    }
                }
                if !indented {
                    let matched = self.scan(scanners::open_code_fence, fns);
                    if matched != 0 {
                        *container = self.add_child(*container, NodeType::CodeBlock, fns + 1);
                        let fence_char = self.peek(fns);
                        let fence_offset = ((fns - self.offset) as i8) as u8;
                        let n = self.tree.m(*container);
                        n.fenced = true;
                        n.fence_char = fence_char;
                        n.fence_length = if matched > 255 { 255 } else { matched as u8 };
                        n.fence_offset = fence_offset;
                        n.info = S_EMPTY;
                        self.advance_offset(fns + matched - self.offset, false);
                        break 'branch;
                    }
                }
                if !indented {
                    let mut matched = self.scan(scanners::html_block_start, fns);
                    if matched == 0 && cont_type != NodeType::Paragraph {
                        matched = self.scan(scanners::html_block_start_7, fns);
                    }
                    if matched != 0 {
                        *container = self.add_child(*container, NodeType::HtmlBlock, fns + 1);
                        self.tree.m(*container).html_block_type = matched;
                        break 'branch;
                    }
                }
                if !indented && cont_type == NodeType::Paragraph {
                    let lev = self.scan(scanners::setext_heading_line, fns);
                    if lev != 0 {
                        if self.resolve_reference_link_definitions(*container) {
                            let n = self.tree.m(*container);
                            n.kind = NodeType::Heading;
                            n.level = lev;
                            n.setext = true;
                            self.advance_offset(self.input_len - 1 - self.offset, false);
                        }
                        break 'branch;
                    }
                }
                if !indented
                    && (cont_type != NodeType::Paragraph || all_matched)
                    && self.thematic_break_kill_pos <= fns
                {
                    let matched = self.scan_thematic_break(fns);
                    if matched != 0 {
                        *container = self.add_child(*container, NodeType::ThematicBreak, fns + 1);
                        self.advance_offset(self.input_len - 1 - self.offset, false);
                        break 'branch;
                    }
                }
                if !indented && self.options & OPT_FOOTNOTES != 0 && depth < MAX_LIST_DEPTH {
                    let matched = self.scan(scanners::footnote_definition, fns);
                    if matched != 0 {
                        let start = (fns + 2) as usize;
                        let mut len = (matched - 2) as usize;
                        while len > 0 && self.curline[start + len - 1] != b']' {
                            len -= 1;
                        }
                        len = len.saturating_sub(1);
                        let label = self.curline[start..start + len].to_vec();
                        self.advance_offset(fns + matched - self.offset, false);
                        *container = self.add_child(
                            *container,
                            NodeType::FootnoteDefinition,
                            fns + matched + 1,
                        );
                        self.tree.set_literal_owned(*container, &label);
                        self.tree.m(*container).internal_offset = matched;
                        break 'branch;
                    }
                }
                if (!indented || cont_type == NodeType::List)
                    && self.indent < 4
                    && depth < MAX_LIST_DEPTH
                {
                    let interrupts = self.tree.kind(*container) == NodeType::Paragraph;
                    if let Some((matched, mut data)) = self.parse_list_marker(fns, interrupts) {
                        self.advance_offset(fns + matched - self.offset, false);
                        let save_partially_consumed_tab = self.partially_consumed_tab;
                        let save_offset = self.offset;
                        let save_column = self.column;
                        while self.column - save_column <= 5
                            && is_space_or_tab(self.peek(self.offset))
                        {
                            self.advance_offset(1, true);
                        }
                        let i = self.column - save_column;
                        if !(1..5).contains(&i) || is_line_end_char(self.peek(self.offset)) {
                            data.padding = matched + 1;
                            self.offset = save_offset;
                            self.column = save_column;
                            self.partially_consumed_tab = save_partially_consumed_tab;
                            if i > 0 {
                                self.advance_offset(1, true);
                            }
                        } else {
                            data.padding = matched + i;
                        }
                        data.marker_offset = self.indent;
                        let fns = self.first_nonspace;
                        let lists_match = {
                            let l = &self.tree.n(*container).list;
                            l.list_type == data.list_type
                                && l.delimiter == data.delimiter
                                && l.bullet_char == data.bullet_char
                        };
                        if cont_type != NodeType::List || !lists_match {
                            *container = self.add_child(*container, NodeType::List, fns + 1);
                            self.tree.m(*container).list = data;
                        }
                        *container = self.add_child(*container, NodeType::Item, fns + 1);
                        self.tree.m(*container).list = data;
                        break 'branch;
                    }
                }
                if indented && !maybe_lazy && !self.blank {
                    self.advance_offset(CODE_INDENT, true);
                    *container = self.add_child(*container, NodeType::CodeBlock, self.offset + 1);
                    let n = self.tree.m(*container);
                    n.fenced = false;
                    n.fence_char = 0;
                    n.fence_length = 0;
                    n.fence_offset = 0;
                    n.info = S_EMPTY;
                    break 'branch;
                }
                let mut new_container = NONE;
                if self.extensions.table {
                    new_container = self.try_opening_table_block(indented, *container);
                }
                if new_container == NONE && self.extensions.tasklist {
                    new_container = self.open_tasklist_item(*container);
                }
                if new_container == NONE {
                    return;
                }
                *container = new_container;
            }

            if accepts_lines(self.tree.kind(*container)) {
                break;
            }
            cont_type = self.tree.kind(*container);
            maybe_lazy = false;
        }
    }

    /// add_text_to_container.
    fn add_text_to_container(&mut self, container: NodeId, last_matched_container: NodeId) {
        let mut container = container;
        self.find_first_nonspace();

        let last_child = self.tree.n(container).last_child;
        if self.blank && last_child != NONE {
            self.set_last_line_blank(last_child, true);
        }

        let ctype = self.tree.kind(container);
        let last_line_blank = {
            let n = self.tree.n(container);
            self.blank
                && ctype != NodeType::BlockQuote
                && ctype != NodeType::Heading
                && ctype != NodeType::ThematicBreak
                && !(ctype == NodeType::CodeBlock && n.fenced)
                && !(ctype == NodeType::Item
                    && n.first_child == NONE
                    && n.start_line == self.line_number)
        };
        self.set_last_line_blank(container, last_line_blank);

        let mut tmp = container;
        loop {
            let parent = self.tree.n(tmp).parent;
            if parent == NONE {
                break;
            }
            self.set_last_line_blank(parent, false);
            tmp = parent;
        }

        if self.current != last_matched_container
            && container == last_matched_container
            && !self.blank
            && self.tree.kind(self.current) == NodeType::Paragraph
        {
            self.add_line(self.current);
        } else {
            while self.current != last_matched_container {
                self.current = self.finalize(self.current);
            }
            let kind = self.tree.kind(container);
            if kind == NodeType::CodeBlock {
                self.add_line(container);
            } else if kind == NodeType::HtmlBlock {
                self.add_line(container);
                let fns = self.first_nonspace;
                let matches_end_condition = match self.tree.n(container).html_block_type {
                    1 => self.scan(scanners::html_block_end_1, fns),
                    2 => self.scan(scanners::html_block_end_2, fns),
                    3 => self.scan(scanners::html_block_end_3, fns),
                    4 => self.scan(scanners::html_block_end_4, fns),
                    5 => self.scan(scanners::html_block_end_5, fns),
                    _ => 0,
                };
                if matches_end_condition != 0 {
                    container = self.finalize(container);
                }
            } else if self.blank {
                // Nothing to add.
            } else if accepts_lines(kind) {
                if kind == NodeType::Heading && !self.tree.n(container).setext {
                    self.chop_trailing_hashtags();
                }
                self.advance_offset(self.first_nonspace - self.offset, false);
                self.add_line(container);
            } else {
                container = self.add_child(container, NodeType::Paragraph, self.first_nonspace + 1);
                self.advance_offset(self.first_nonspace - self.offset, false);
                self.add_line(container);
            }
            self.current = container;
        }
    }

    /// S_process_line.
    fn process_line(&mut self, buffer: &[u8]) {
        if self.aborted {
            return;
        }
        self.curline.clear();
        if self.options & OPT_VALIDATE_UTF8 != 0 {
            utf8::check(&mut self.curline, buffer);
        } else {
            self.curline.extend_from_slice(buffer);
        }
        let bytes = self.curline.len();
        if bytes == 0 || !is_line_end_char(self.curline[bytes - 1]) {
            self.curline.push(b'\n');
        }
        self.offset = 0;
        self.column = 0;
        self.first_nonspace = 0;
        self.first_nonspace_column = 0;
        self.thematic_break_kill_pos = 0;
        self.indent = 0;
        self.blank = false;
        self.partially_consumed_tab = false;
        self.input_len = self.curline.len() as i32;

        if self.line_number == 0 && self.input_len >= 3 && self.curline[..3] == *b"\xEF\xBB\xBF" {
            self.offset += 3;
        }
        self.line_number += 1;

        let (last_matched_container, all_matched) = self.check_open_blocks();
        if last_matched_container != NONE {
            let mut container = last_matched_container;
            let current = self.current;
            self.open_new_blocks(&mut container, all_matched);
            if current == self.current {
                self.add_text_to_container(container, last_matched_container);
            }
        }

        let mut last_line_length = self.input_len;
        if last_line_length > 0 && self.curline[(last_line_length - 1) as usize] == b'\n' {
            last_line_length -= 1;
        }
        if last_line_length > 0 && self.curline[(last_line_length - 1) as usize] == b'\r' {
            last_line_length -= 1;
        }
        self.last_line_length = last_line_length;
        self.curline.clear();
        if self.tree.over_limit() {
            self.aborted = true;
        }
    }

    /// cmark_parser_finish.
    /// Sets the memory the parse may use, see [`Tree::memory`].
    pub fn set_memory_limit(&mut self, limit: usize) {
        self.tree.limit = limit;
    }

    /// cmark_parser_finish. None when the parse passed its memory limit.
    pub fn finish(&mut self) -> Option<NodeId> {
        if !self.linebuf.is_empty() {
            let line = std::mem::take(&mut self.linebuf);
            self.process_line(&line);
        }
        if self.aborted {
            return None;
        }
        self.finalize_document();
        if self.aborted || self.tree.over_limit() {
            return None;
        }
        self.tree.consolidate_text_nodes(self.root);
        if self.extensions.autolink {
            autolink_postprocess(&mut self.tree, self.root);
        }
        if self.tree.over_limit() {
            return None;
        }
        Some(self.root)
    }

    // The table extension.

    fn table_data(&mut self, table: NodeId) -> &mut TableData {
        let index = self.tree.n(table).table as usize;
        &mut self.tree.tables[index]
    }

    /// matches.
    fn table_matches(&mut self, container: NodeId) -> bool {
        if self.tree.kind(container) != NodeType::Table {
            return false;
        }
        let fns = self.first_nonspace as usize;
        let line = &self.curline[..self.input_len as usize];
        match row_from_string(&line[fns.min(line.len())..]) {
            Some(row) => !row.cells.is_empty(),
            None => false,
        }
    }

    /// try_opening_table_block.
    fn try_opening_table_block(&mut self, indented: bool, container: NodeId) -> NodeId {
        let kind = self.tree.kind(container);
        if !indented && kind == NodeType::Paragraph {
            self.try_opening_table_header(container)
        } else if !indented && kind == NodeType::Table {
            self.try_opening_table_row(container)
        } else {
            NONE
        }
    }

    /// try_opening_table_header. Returns the container, changed or not.
    fn try_opening_table_header(&mut self, parent_container: NodeId) -> NodeId {
        if self.tree.n(parent_container).flags & FLAG_TABLE_VISITED != 0 {
            return parent_container;
        }
        let fns = self.first_nonspace;
        let line_len = self.input_len;
        if fns >= line_len
            || scanners::ext_scan_at(scanners::table_start, self.line(), fns as usize) == 0
        {
            return parent_container;
        }
        let Some(delimiter_row) = row_from_string(&self.line()[fns as usize..]) else {
            return parent_container;
        };
        let parent_string = self.tree.n(parent_container).content.clone();
        let header_row = row_from_string(&parent_string);
        let header_row = match header_row {
            Some(row) if row.cells.len() == delimiter_row.cells.len() => row,
            _ => {
                self.tree.m(parent_container).flags |= FLAG_TABLE_VISITED;
                return parent_container;
            }
        };
        if !self.tree.set_type(parent_container, NodeType::Table) {
            return parent_container;
        }
        if header_row.paragraph_offset != 0 {
            self.try_inserting_table_header_paragraph(
                parent_container,
                &parent_string[..header_row.paragraph_offset as usize],
            );
        }
        let alignments: Vec<u8> = delimiter_row
            .cells
            .iter()
            .map(|cell| {
                let left = cell.buf.first() == Some(&b':');
                let right = cell.buf.last() == Some(&b':');
                if left && right {
                    b'c'
                } else if left {
                    b'l'
                } else if right {
                    b'r'
                } else {
                    0
                }
            })
            .collect();
        let table_index = self.tree.tables.len() as u32;
        self.tree.tables.push(TableData {
            n_columns: header_row.cells.len() as u16,
            alignments,
            n_rows: 0,
            n_nonempty_cells: 0,
        });
        let (start_column, start_line) = {
            let n = self.tree.m(parent_container);
            n.ext = Ext::Table;
            n.table = table_index;
            (n.start_column, n.start_line)
        };

        let table_header = self.add_child(parent_container, NodeType::TableRow, start_column);
        {
            let n = self.tree.m(table_header);
            n.ext = Ext::Table;
            n.end_column = start_column + parent_string.len() as i32 - 2;
            n.start_line = start_line;
            n.end_line = start_line;
            n.row_is_header = true;
        }
        let mut i = 0;
        for cell in header_row.cells {
            let header_cell = self.add_child(
                table_header,
                NodeType::TableCell,
                start_column + cell.start_offset,
            );
            let n = self.tree.m(header_cell);
            n.start_line = start_line;
            n.end_line = start_line;
            n.internal_offset = cell.internal_offset;
            n.end_column = start_column + cell.end_offset;
            n.content = cell.buf;
            n.ext = Ext::Table;
            n.cell_index = i;
            i += 1;
        }
        let data = self.table_data(parent_container);
        data.n_rows += 1;
        data.n_nonempty_cells += i;
        self.advance_offset(self.curline.len() as i32 - 1 - self.offset, false);
        parent_container
    }

    /// try_inserting_table_header_paragraph.
    fn try_inserting_table_header_paragraph(&mut self, parent_container: NodeId, text: &[u8]) {
        let mut content = unescape_pipes(text);
        strbuf::trim(&mut content);
        let mut paragraph = Node::new(NodeType::Paragraph);
        paragraph.content = content;
        let paragraph = self.tree.add(paragraph);
        self.tree.insert_before(parent_container, paragraph);
    }

    /// try_opening_table_row.
    fn try_opening_table_row(&mut self, parent_container: NodeId) -> NodeId {
        if self.blank {
            return NONE;
        }
        let autocompleted = {
            let data = self.table_data(parent_container);
            data.n_columns as i32 * data.n_rows - data.n_nonempty_cells
        };
        if autocompleted > MAX_AUTOCOMPLETED_CELLS {
            return NONE;
        }
        let (start_column, end_column) = {
            let n = self.tree.n(parent_container);
            (n.start_column, n.end_column)
        };
        let table_row_block = self.add_child(parent_container, NodeType::TableRow, start_column);
        {
            let n = self.tree.m(table_row_block);
            n.ext = Ext::Table;
            n.end_column = end_column;
        }
        let fns = self.first_nonspace as usize;
        let row = {
            let line = self.line();
            row_from_string(&line[fns.min(line.len())..])
        };
        let Some(row) = row else {
            self.tree.free(table_row_block);
            return NONE;
        };
        let table_columns = self.table_data(parent_container).n_columns as i32;
        let mut i = 0;
        for cell in row.cells {
            if i >= table_columns {
                break;
            }
            let node = self.add_child(
                table_row_block,
                NodeType::TableCell,
                start_column + cell.start_offset,
            );
            let n = self.tree.m(node);
            n.internal_offset = cell.internal_offset;
            n.end_column = start_column + cell.end_offset;
            n.content = cell.buf;
            n.ext = Ext::Table;
            n.cell_index = i;
            i += 1;
        }
        {
            let data = self.table_data(parent_container);
            data.n_rows += 1;
            data.n_nonempty_cells += i;
        }
        while i < table_columns {
            let node = self.add_child(table_row_block, NodeType::TableCell, 0);
            let n = self.tree.m(node);
            n.ext = Ext::Table;
            n.cell_index = i;
            i += 1;
        }
        self.advance_offset(self.input_len - 1 - self.offset, false);
        table_row_block
    }

    // The tasklist extension.

    /// open_tasklist_item: marks the item, never opens a block.
    fn open_tasklist_item(&mut self, container: NodeId) -> NodeId {
        if self.tree.kind(container) != NodeType::Item {
            return NONE;
        }
        // The C scans the whole line from its start.
        let matched = scanners::ext_scan_at(scanners::tasklist, self.line(), 0);
        if matched == 0 {
            return NONE;
        }
        self.tree.m(container).ext = Ext::Tasklist;
        self.advance_offset(3, false);
        let line = self.line();
        let mut checked = false;
        let mut i = 0;
        while i + 2 < matched {
            if line[i] == b'['
                && (line[i + 1] == b'x' || line[i + 1] == b'X')
                && line[i + 2] == b']'
            {
                checked = true;
                break;
            }
            i += 1;
        }
        self.tree.m(container).list.checked = checked;
        NONE
    }
}
