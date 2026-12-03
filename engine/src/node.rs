//! node.c and iterator.c: the node arena, tree surgery and iteration.
//!
//! Nodes live in one arena and refer to each other by index. Freeing a node
//! only unlinks it: the arena keeps it, unreachable. Literals are ranges of
//! one byte pool, so a C chunk that views another buffer is a range of the
//! same bytes and an owned chunk is a range of bytes appended to the pool.

pub type NodeId = u32;
pub const NONE: NodeId = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum NodeType {
    None = 0,
    Document,
    BlockQuote,
    List,
    Item,
    CodeBlock,
    HtmlBlock,
    CustomBlock,
    Paragraph,
    Heading,
    ThematicBreak,
    FootnoteDefinition,
    Table,
    TableRow,
    TableCell,
    Text,
    SoftBreak,
    LineBreak,
    Code,
    HtmlInline,
    CustomInline,
    Emph,
    Strong,
    Link,
    Image,
    FootnoteReference,
    Strikethrough,
}

impl NodeType {
    /// CMARK_NODE_TYPE_BLOCK_P.
    pub fn is_block(self) -> bool {
        (self as u8) >= (NodeType::Document as u8) && (self as u8) <= (NodeType::TableCell as u8)
    }

    /// CMARK_NODE_TYPE_INLINE_P.
    pub fn is_inline(self) -> bool {
        (self as u8) >= (NodeType::Text as u8)
    }
}

/// The syntax extension a node belongs to (node->extension).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Ext {
    None = 0,
    Table,
    Strikethrough,
    Tasklist,
}

pub const FLAG_OPEN: u8 = 1 << 0;
pub const FLAG_LAST_LINE_BLANK: u8 = 1 << 1;
pub const FLAG_LAST_LINE_CHECKED: u8 = 1 << 2;
pub const FLAG_TABLE_VISITED: u8 = 1 << 3;
/// The literal owns its bytes (cmark_chunk.alloc).
pub const FLAG_LITERAL_OWNED: u8 = 1 << 4;

/// A cmark_chunk: a range of the pool.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Str {
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum ListType {
    #[default]
    None = 0,
    Bullet,
    Ordered,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Delim {
    #[default]
    None = 0,
    Period,
    Paren,
}

/// cmark_list.
#[derive(Clone, Copy, Default, Debug)]
pub struct ListData {
    pub list_type: ListType,
    pub marker_offset: i32,
    pub padding: i32,
    pub start: i32,
    pub delimiter: Delim,
    pub bullet_char: u8,
    pub tight: bool,
    pub checked: bool,
}

/// node_table of the table extension.
#[derive(Clone, Default, Debug)]
pub struct TableData {
    pub n_columns: u16,
    pub alignments: Vec<u8>,
    pub n_rows: i32,
    pub n_nonempty_cells: i32,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeType,
    pub ext: Ext,
    pub flags: u8,
    pub parent: NodeId,
    pub prev: NodeId,
    pub next: NodeId,
    pub first_child: NodeId,
    pub last_child: NodeId,
    pub start_line: i32,
    pub start_column: i32,
    pub end_line: i32,
    pub end_column: i32,
    pub internal_offset: i32,
    /// The block's string content while it is parsed.
    pub content: Vec<u8>,
    /// as.literal, or as.code.literal of a code block.
    pub literal: Str,
    /// as.code.info.
    pub info: Str,
    pub url: Str,
    pub title: Str,
    pub list: ListData,
    pub fence_length: u8,
    pub fence_offset: u8,
    pub fence_char: u8,
    pub fenced: bool,
    pub level: i32,
    pub setext: bool,
    pub html_block_type: i32,
    pub cell_index: i32,
    /// Index into Tree::tables for a table.
    pub table: u32,
    /// node_table_row.is_header for a table row.
    pub row_is_header: bool,
    /// footnote.def_count of a definition, footnote.ref_ix of a reference.
    pub footnote_count: i32,
    pub parent_footnote_def: NodeId,
}

impl Node {
    /// A zeroed node, as calloc() makes it.
    pub fn new(kind: NodeType) -> Node {
        Node {
            kind,
            ext: Ext::None,
            flags: 0,
            parent: NONE,
            prev: NONE,
            next: NONE,
            first_child: NONE,
            last_child: NONE,
            start_line: 0,
            start_column: 0,
            end_line: 0,
            end_column: 0,
            internal_offset: 0,
            content: Vec::new(),
            literal: Str::default(),
            info: Str::default(),
            url: Str::default(),
            title: Str::default(),
            list: ListData::default(),
            fence_length: 0,
            fence_offset: 0,
            fence_char: 0,
            fenced: false,
            level: 0,
            setext: false,
            html_block_type: 0,
            cell_index: 0,
            table: 0,
            row_is_header: false,
            footnote_count: 0,
            parent_footnote_def: NONE,
        }
    }
}

/// Fixed strings the parser uses as cmark_chunk_literal(), kept at the start
/// of the pool: "![]&<\\-.." then the smart punctuation.
const STATICS: &[u8] = b"![]&<\\-..\xE2\x80\xA6\xE2\x80\x9C\xE2\x80\x9D\xE2\x80\x98\xE2\x80\x99";

pub const S_EMPTY: Str = Str { start: 0, len: 0 };
pub const S_BANG: Str = Str { start: 0, len: 1 };
pub const S_BANG_BRACKET: Str = Str { start: 0, len: 2 };
pub const S_OPEN_BRACKET: Str = Str { start: 1, len: 1 };
pub const S_CLOSE_BRACKET: Str = Str { start: 2, len: 1 };
pub const S_AMP: Str = Str { start: 3, len: 1 };
pub const S_LT: Str = Str { start: 4, len: 1 };
pub const S_BACKSLASH: Str = Str { start: 5, len: 1 };
pub const S_HYPHEN: Str = Str { start: 6, len: 1 };
pub const S_PERIOD: Str = Str { start: 7, len: 1 };
pub const S_TWO_PERIODS: Str = Str { start: 7, len: 2 };
pub const S_ELLIPSES: Str = Str { start: 9, len: 3 };
pub const S_LEFT_DOUBLE_QUOTE: Str = Str { start: 12, len: 3 };
pub const S_RIGHT_DOUBLE_QUOTE: Str = Str { start: 15, len: 3 };
pub const S_LEFT_SINGLE_QUOTE: Str = Str { start: 18, len: 3 };
pub const S_RIGHT_SINGLE_QUOTE: Str = Str { start: 21, len: 3 };

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Done,
    Enter,
    Exit,
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub pool: Vec<u8>,
    pub tables: Vec<TableData>,
    /// The memory the parse may use, see [`Tree::memory`].
    pub limit: usize,
    /// Bytes held outside the arena and the pool: block contents.
    pub accounted: usize,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    pub fn new() -> Tree {
        Tree {
            nodes: Vec::new(),
            pool: STATICS.to_vec(),
            tables: Vec::new(),
            limit: usize::MAX,
            accounted: 0,
        }
    }

    /// The memory the tree holds: the node arena, the string pool, the
    /// tables and the block contents read so far. Freed nodes stay in the
    /// arena, as cmark's freed nodes would count until freed. What else
    /// the parser holds grows with the input alone.
    pub fn memory(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.pool.capacity()
            + self.tables.capacity() * std::mem::size_of::<TableData>()
            + self.accounted
    }

    /// Whether the parse passed its memory limit and must stop.
    #[inline]
    pub fn over_limit(&self) -> bool {
        self.limit != usize::MAX && self.memory() > self.limit
    }

    pub fn add(&mut self, node: Node) -> NodeId {
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        id
    }

    #[inline]
    pub fn n(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    #[inline]
    pub fn m(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id as usize]
    }

    #[inline]
    pub fn kind(&self, id: NodeId) -> NodeType {
        self.nodes[id as usize].kind
    }

    pub fn bytes(&self, s: Str) -> &[u8] {
        &self.pool[s.start as usize..(s.start + s.len) as usize]
    }

    /// Appends owned bytes to the pool.
    pub fn intern(&mut self, bytes: &[u8]) -> Str {
        let start = self.pool.len() as u32;
        self.pool.extend_from_slice(bytes);
        Str {
            start,
            len: bytes.len() as u32,
        }
    }

    /// Sets a node's literal to owned bytes.
    pub fn set_literal_owned(&mut self, id: NodeId, bytes: &[u8]) {
        let s = self.intern(bytes);
        let node = self.m(id);
        node.literal = s;
        node.flags |= FLAG_LITERAL_OWNED;
    }

    /// Sets a node's literal to a view (or a static string).
    pub fn set_literal_view(&mut self, id: NodeId, s: Str) {
        let node = self.m(id);
        node.literal = s;
        node.flags &= !FLAG_LITERAL_OWNED;
    }

    /// cmark_node_can_contain_type.
    pub fn can_contain_type(&self, node: NodeId, child_type: NodeType) -> bool {
        if node == NONE || child_type == NodeType::Document {
            return false;
        }
        let n = self.n(node);
        match n.ext {
            Ext::Table => {
                return match n.kind {
                    NodeType::Table => child_type == NodeType::TableRow,
                    NodeType::TableRow => child_type == NodeType::TableCell,
                    NodeType::TableCell => matches!(
                        child_type,
                        NodeType::Text
                            | NodeType::Code
                            | NodeType::Emph
                            | NodeType::Strong
                            | NodeType::Link
                            | NodeType::Image
                            | NodeType::Strikethrough
                            | NodeType::HtmlInline
                            | NodeType::FootnoteReference
                    ),
                    _ => false,
                };
            }
            Ext::Strikethrough => {
                return n.kind == NodeType::Strikethrough && child_type.is_inline();
            }
            Ext::Tasklist => return n.kind == NodeType::Item,
            Ext::None => {}
        }
        match n.kind {
            NodeType::Document
            | NodeType::BlockQuote
            | NodeType::FootnoteDefinition
            | NodeType::Item => child_type.is_block() && child_type != NodeType::Item,
            NodeType::List => child_type == NodeType::Item,
            NodeType::CustomBlock => true,
            NodeType::Paragraph
            | NodeType::Heading
            | NodeType::Emph
            | NodeType::Strong
            | NodeType::Link
            | NodeType::Image
            | NodeType::CustomInline => child_type.is_inline(),
            _ => false,
        }
    }

    /// S_can_contain.
    fn can_contain(&self, node: NodeId, child: NodeId) -> bool {
        if node == NONE || child == NONE {
            return false;
        }
        self.can_contain_type(node, self.kind(child))
    }

    /// S_node_unlink.
    fn unlink_raw(&mut self, id: NodeId) {
        let (prev, next, parent) = {
            let n = self.n(id);
            (n.prev, n.next, n.parent)
        };
        if prev != NONE {
            self.m(prev).next = next;
        }
        if next != NONE {
            self.m(next).prev = prev;
        }
        if parent != NONE {
            let p = self.m(parent);
            if p.first_child == id {
                p.first_child = next;
            }
            if p.last_child == id {
                p.last_child = prev;
            }
        }
    }

    /// cmark_node_unlink.
    pub fn unlink(&mut self, id: NodeId) {
        self.unlink_raw(id);
        let n = self.m(id);
        n.next = NONE;
        n.prev = NONE;
        n.parent = NONE;
    }

    /// cmark_node_free: the subtree leaves the tree for good.
    pub fn free(&mut self, id: NodeId) {
        self.unlink(id);
    }

    /// append_child of inlines.c: no checks, for a new child.
    pub fn append_child_raw(&mut self, node: NodeId, child: NodeId) {
        let old_last_child = self.n(node).last_child;
        {
            let c = self.m(child);
            c.next = NONE;
            c.prev = old_last_child;
            c.parent = node;
        }
        self.m(node).last_child = child;
        if old_last_child != NONE {
            self.m(old_last_child).next = child;
        } else {
            self.m(node).first_child = child;
        }
    }

    /// cmark_node_append_child.
    pub fn append_child(&mut self, node: NodeId, child: NodeId) -> bool {
        if node == child || !self.can_contain(node, child) {
            return false;
        }
        self.unlink_raw(child);
        self.append_child_raw(node, child);
        true
    }

    /// cmark_node_insert_before.
    pub fn insert_before(&mut self, node: NodeId, sibling: NodeId) -> bool {
        if node == NONE || sibling == NONE || node == sibling {
            return false;
        }
        let parent = self.n(node).parent;
        if parent == NONE || !self.can_contain(parent, sibling) {
            return false;
        }
        self.unlink_raw(sibling);
        let old_prev = self.n(node).prev;
        if old_prev != NONE {
            self.m(old_prev).next = sibling;
        }
        {
            let s = self.m(sibling);
            s.prev = old_prev;
            s.next = node;
            s.parent = parent;
        }
        self.m(node).prev = sibling;
        if old_prev == NONE {
            self.m(parent).first_child = sibling;
        }
        true
    }

    /// cmark_node_insert_after.
    pub fn insert_after(&mut self, node: NodeId, sibling: NodeId) -> bool {
        if node == NONE || sibling == NONE || node == sibling {
            return false;
        }
        let parent = self.n(node).parent;
        if parent == NONE || !self.can_contain(parent, sibling) {
            return false;
        }
        self.unlink_raw(sibling);
        let old_next = self.n(node).next;
        if old_next != NONE {
            self.m(old_next).prev = sibling;
        }
        {
            let s = self.m(sibling);
            s.next = old_next;
            s.prev = node;
            s.parent = parent;
        }
        self.m(node).next = sibling;
        if old_next == NONE {
            self.m(parent).last_child = sibling;
        }
        true
    }

    /// cmark_node_set_type, with free_node_as clearing the old union.
    pub fn set_type(&mut self, id: NodeId, kind: NodeType) -> bool {
        let initial = self.kind(id);
        if kind == initial {
            return true;
        }
        let parent = self.n(id).parent;
        self.m(id).kind = kind;
        if !self.can_contain(parent, id) {
            self.m(id).kind = initial;
            return false;
        }
        let n = self.m(id);
        match initial {
            NodeType::CodeBlock => {
                n.info = Str::default();
                n.literal = Str::default();
                n.flags &= !FLAG_LITERAL_OWNED;
            }
            NodeType::Text
            | NodeType::HtmlInline
            | NodeType::Code
            | NodeType::HtmlBlock
            | NodeType::FootnoteReference
            | NodeType::FootnoteDefinition => {
                n.literal = Str::default();
                n.flags &= !FLAG_LITERAL_OWNED;
            }
            NodeType::Link | NodeType::Image => {
                n.url = Str::default();
                n.title = Str::default();
            }
            _ => {}
        }
        true
    }

    /// cmark_node_get_type_string.
    pub fn type_string(&self, id: NodeId) -> &'static str {
        let n = self.n(id);
        match n.ext {
            Ext::Table => {
                return match n.kind {
                    NodeType::Table => "table",
                    NodeType::TableRow => {
                        if n.row_is_header {
                            "table_header"
                        } else {
                            "table_row"
                        }
                    }
                    NodeType::TableCell => "table_cell",
                    _ => "<unknown>",
                };
            }
            Ext::Strikethrough => {
                return if n.kind == NodeType::Strikethrough {
                    "strikethrough"
                } else {
                    "<unknown>"
                };
            }
            Ext::Tasklist => return "tasklist",
            Ext::None => {}
        }
        match n.kind {
            NodeType::None => "none",
            NodeType::Document => "document",
            NodeType::BlockQuote => "block_quote",
            NodeType::List => "list",
            NodeType::Item => "item",
            NodeType::CodeBlock => "code_block",
            NodeType::HtmlBlock => "html_block",
            NodeType::CustomBlock => "custom_block",
            NodeType::Paragraph => "paragraph",
            NodeType::Heading => "heading",
            NodeType::ThematicBreak => "thematic_break",
            NodeType::Text => "text",
            NodeType::SoftBreak => "softbreak",
            NodeType::LineBreak => "linebreak",
            NodeType::Code => "code",
            NodeType::HtmlInline => "html_inline",
            NodeType::CustomInline => "custom_inline",
            NodeType::Emph => "emph",
            NodeType::Strong => "strong",
            NodeType::Link => "link",
            NodeType::Image => "image",
            // Footnotes and the extension types have no core name.
            _ => "<unknown>",
        }
    }

    /// cmark_node_get_literal: the literal, or None for types without one.
    pub fn literal(&self, id: NodeId) -> Option<&[u8]> {
        let n = self.n(id);
        match n.kind {
            NodeType::HtmlBlock
            | NodeType::Text
            | NodeType::HtmlInline
            | NodeType::Code
            | NodeType::FootnoteReference
            | NodeType::FootnoteDefinition
            | NodeType::CodeBlock => Some(self.bytes(n.literal)),
            _ => None,
        }
    }

    /// cmark_consolidate_text_nodes.
    pub fn consolidate_text_nodes(&mut self, root: NodeId) {
        if root == NONE {
            return;
        }
        let mut iter = Iter::new(root);
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let ev = iter.next(self);
            if ev == Event::Done {
                break;
            }
            let cur = iter.node();
            let next = self.n(cur).next;
            if ev == Event::Enter
                && self.kind(cur) == NodeType::Text
                && next != NONE
                && self.kind(next) == NodeType::Text
            {
                buf.clear();
                buf.extend_from_slice(self.bytes(self.n(cur).literal));
                let mut tmp = next;
                while tmp != NONE && self.kind(tmp) == NodeType::Text {
                    iter.next(self);
                    let s = self.n(tmp).literal;
                    let start = s.start as usize;
                    buf.extend_from_slice(&self.pool[start..start + s.len as usize]);
                    self.m(cur).end_column = self.n(tmp).end_column;
                    let after = self.n(tmp).next;
                    self.free(tmp);
                    tmp = after;
                }
                self.set_literal_owned(cur, &buf);
            }
        }
    }
}

/// S_is_leaf of iterator.c.
fn is_leaf(kind: NodeType) -> bool {
    matches!(
        kind,
        NodeType::HtmlBlock
            | NodeType::ThematicBreak
            | NodeType::CodeBlock
            | NodeType::Text
            | NodeType::SoftBreak
            | NodeType::LineBreak
            | NodeType::Code
            | NodeType::HtmlInline
    )
}

/// cmark_iter.
pub struct Iter {
    root: NodeId,
    next_ev: Event,
    next_node: NodeId,
    cur_node: NodeId,
}

impl Iter {
    pub fn new(root: NodeId) -> Iter {
        Iter {
            root,
            next_ev: Event::Enter,
            next_node: root,
            cur_node: NONE,
        }
    }

    pub fn node(&self) -> NodeId {
        self.cur_node
    }

    /// cmark_iter_next.
    pub fn next(&mut self, tree: &Tree) -> Event {
        let ev = self.next_ev;
        let node = self.next_node;
        self.cur_node = node;
        if ev == Event::Done {
            return ev;
        }
        let n = tree.n(node);
        if ev == Event::Enter && !is_leaf(n.kind) {
            if n.first_child == NONE {
                self.next_ev = Event::Exit;
            } else {
                self.next_ev = Event::Enter;
                self.next_node = n.first_child;
            }
        } else if node == self.root {
            self.next_ev = Event::Done;
            self.next_node = NONE;
        } else if n.next != NONE {
            self.next_ev = Event::Enter;
            self.next_node = n.next;
        } else if n.parent != NONE {
            self.next_ev = Event::Exit;
            self.next_node = n.parent;
        } else {
            self.next_ev = Event::Done;
            self.next_node = NONE;
        }
        ev
    }
}
