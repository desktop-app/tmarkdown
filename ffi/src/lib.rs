//! The C interface of tmarkdown, declared in `include/tmarkdown.h`.
//!
//! A document is parsed once, and the handle keeps its tree as a flat array
//! of nodes in preorder, the root first, linked by indexes, and the bytes
//! their strings point into, until it is freed. The engine itself has no
//! unsafe code; everything unsafe in tmarkdown is in the `abi` module below,
//! which turns C pointers into slices and handles. Every entry point
//! catches panics.

use std::panic::{AssertUnwindSafe, catch_unwind};

use tmarkdown::{Document, Ext, Extensions, NONE, NodeId, NodeType};

/// The document was parsed.
pub const TMARKDOWN_OK: i32 = 0;
/// The parse passed its memory limit and was abandoned.
pub const TMARKDOWN_MEMORY_LIMIT: i32 = 1;
/// The arguments were invalid.
pub const TMARKDOWN_INVALID: i32 = 2;
/// The engine failed in a way it never should: a bug.
pub const TMARKDOWN_INTERNAL: i32 = 3;

pub const TMARKDOWN_EXT_TABLE: u32 = 1 << 0;
pub const TMARKDOWN_EXT_STRIKETHROUGH: u32 = 1 << 1;
pub const TMARKDOWN_EXT_AUTOLINK: u32 = 1 << 2;
pub const TMARKDOWN_EXT_TAGFILTER: u32 = 1 << 3;
pub const TMARKDOWN_EXT_TASKLIST: u32 = 1 << 4;

/// `TMarkdownString`: bytes of `tmarkdown_strings()`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TMarkdownString {
    pub offset: u32,
    pub length: u32,
}

/// `TMarkdownNode`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TMarkdownNode {
    pub kind: u8,
    pub extension: u8,
    pub list_type: u8,
    pub list_delimiter: u8,
    pub list_tight: u8,
    pub task_checked: u8,
    pub table_header: u8,
    pub heading_level: u8,
    pub parent: i32,
    pub first_child: i32,
    pub last_child: i32,
    pub prev: i32,
    pub next: i32,
    pub start_line: i32,
    pub start_column: i32,
    pub end_line: i32,
    pub end_column: i32,
    pub list_start: i32,
    pub footnote_definition: i32,
    pub literal: TMarkdownString,
    pub info: TMarkdownString,
    pub url: TMarkdownString,
    pub title: TMarkdownString,
    pub alignments: TMarkdownString,
}

/// `TMarkdownDocument`: a parse result.
pub struct TMarkdownDocument {
    status: i32,
    nodes: Vec<TMarkdownNode>,
    strings: Vec<u8>,
}

impl TMarkdownDocument {
    fn failed(status: i32) -> TMarkdownDocument {
        TMarkdownDocument {
            status,
            nodes: Vec::new(),
            strings: Vec::new(),
        }
    }

    /// Parses `input`, never panicking out.
    pub fn parse(
        input: &[u8],
        options: u32,
        extensions: u32,
        memory_limit: usize,
    ) -> TMarkdownDocument {
        let extensions = Extensions {
            table: extensions & TMARKDOWN_EXT_TABLE != 0,
            strikethrough: extensions & TMARKDOWN_EXT_STRIKETHROUGH != 0,
            autolink: extensions & TMARKDOWN_EXT_AUTOLINK != 0,
            tagfilter: extensions & TMARKDOWN_EXT_TAGFILTER != 0,
            tasklist: extensions & TMARKDOWN_EXT_TASKLIST != 0,
        };
        let limit = if memory_limit == 0 {
            usize::MAX
        } else {
            memory_limit
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            match tmarkdown::parse_with_limit(input, options, extensions, limit) {
                Some(document) => flatten(document),
                None => TMarkdownDocument::failed(TMARKDOWN_MEMORY_LIMIT),
            }
        }));
        result.unwrap_or_else(|_| TMarkdownDocument::failed(TMARKDOWN_INTERNAL))
    }

    pub fn status(&self) -> i32 {
        self.status
    }

    pub fn nodes(&self) -> &[TMarkdownNode] {
        &self.nodes
    }

    pub fn strings(&self) -> &[u8] {
        &self.strings
    }
}

/// A string of the tree as C code sees it: cmark's getters return
/// NUL-terminated copies, so a string ends at its first NUL.
fn c_string(pool: &[u8], s: tmarkdown::Str) -> TMarkdownString {
    let start = s.start as usize;
    let bytes = &pool[start..start + s.len as usize];
    let length = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
    TMarkdownString {
        offset: s.start,
        length: length as u32,
    }
}

/// Lays the tree out as the C array: the nodes reachable from the root in
/// preorder, links as indexes. The alignments of tables go to the end of
/// the string pool.
fn flatten(document: Document) -> TMarkdownDocument {
    let Document { tree, root } = document;
    let mut index = vec![-1i32; tree.nodes.len()];
    let mut order: Vec<NodeId> = Vec::new();
    // A preorder walk by the links alone: down, else along, else up.
    let mut node = root;
    while node != NONE {
        index[node as usize] = order.len() as i32;
        order.push(node);
        let n = tree.n(node);
        if n.first_child != NONE {
            node = n.first_child;
            continue;
        }
        let mut up = node;
        node = NONE;
        while up != root {
            let u = tree.n(up);
            if u.next != NONE {
                node = u.next;
                break;
            }
            up = u.parent;
        }
    }
    let link = |id: NodeId| if id == NONE { -1 } else { index[id as usize] };
    let mut strings = tree.pool;
    let mut nodes = Vec::with_capacity(order.len());
    for &id in &order {
        let n = &tree.nodes[id as usize];
        let has_literal = matches!(
            n.kind,
            NodeType::HtmlBlock
                | NodeType::Text
                | NodeType::HtmlInline
                | NodeType::Code
                | NodeType::FootnoteReference
                | NodeType::FootnoteDefinition
                | NodeType::CodeBlock
        );
        let is_link = matches!(n.kind, NodeType::Link | NodeType::Image);
        let is_list = matches!(n.kind, NodeType::List | NodeType::Item);
        let alignments = if n.kind == NodeType::Table && n.ext == Ext::Table {
            let table = &tree.tables[n.table as usize];
            let offset = strings.len() as u32;
            let columns = table.n_columns as usize;
            strings.extend((0..columns).map(|i| table.alignments.get(i).copied().unwrap_or(0)));
            TMarkdownString {
                offset,
                length: columns as u32,
            }
        } else {
            TMarkdownString::default()
        };
        let pick = |yes: bool, s: tmarkdown::Str| {
            if yes {
                c_string(&strings, s)
            } else {
                TMarkdownString::default()
            }
        };
        nodes.push(TMarkdownNode {
            kind: n.kind as u8,
            extension: match n.ext {
                Ext::None => 0,
                Ext::Table => TMARKDOWN_EXT_TABLE as u8,
                Ext::Strikethrough => TMARKDOWN_EXT_STRIKETHROUGH as u8,
                Ext::Tasklist => TMARKDOWN_EXT_TASKLIST as u8,
            },
            list_type: if is_list { n.list.list_type as u8 } else { 0 },
            list_delimiter: if is_list { n.list.delimiter as u8 } else { 0 },
            list_tight: (n.kind == NodeType::List && n.list.tight) as u8,
            task_checked: (n.ext == Ext::Tasklist && n.list.checked) as u8,
            table_header: (n.kind == NodeType::TableRow && n.row_is_header) as u8,
            heading_level: if n.kind == NodeType::Heading {
                n.level as u8
            } else {
                0
            },
            parent: if id == root { -1 } else { link(n.parent) },
            first_child: link(n.first_child),
            last_child: link(n.last_child),
            prev: if id == root { -1 } else { link(n.prev) },
            next: if id == root { -1 } else { link(n.next) },
            start_line: n.start_line,
            start_column: n.start_column,
            end_line: n.end_line,
            end_column: n.end_column,
            list_start: if is_list { n.list.start } else { 0 },
            footnote_definition: if n.kind == NodeType::FootnoteReference {
                link(n.parent_footnote_def)
            } else {
                -1
            },
            literal: pick(has_literal, n.literal),
            info: pick(n.kind == NodeType::CodeBlock, n.info),
            url: pick(is_link, n.url),
            title: pick(is_link, n.title),
            alignments,
        });
    }
    TMarkdownDocument {
        status: TMARKDOWN_OK,
        nodes,
        strings,
    }
}

#[allow(unsafe_code)]
mod abi {
    use super::*;

    /// `tmarkdown_parse`: parses a document. Never returns NULL: check
    /// `tmarkdown_status`.
    ///
    /// # Safety
    ///
    /// `data` points to `length` bytes, or is NULL when `length` is 0.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tmarkdown_parse(
        data: *const u8,
        length: usize,
        options: u32,
        extensions: u32,
        memory_limit: usize,
    ) -> *mut TMarkdownDocument {
        let document = if data.is_null() && length > 0 {
            TMarkdownDocument::failed(TMARKDOWN_INVALID)
        } else {
            let input: &[u8] = if length == 0 {
                &[]
            } else {
                // SAFETY: the caller promises `length` bytes at `data`.
                unsafe { std::slice::from_raw_parts(data, length) }
            };
            TMarkdownDocument::parse(input, options, extensions, memory_limit)
        };
        Box::into_raw(Box::new(document))
    }

    fn live<'a>(document: *const TMarkdownDocument) -> Option<&'a TMarkdownDocument> {
        // SAFETY: every function taking a document requires NULL or a
        // handle `tmarkdown_parse` returned and `tmarkdown_free` has not freed.
        unsafe { document.as_ref() }
    }

    /// # Safety
    ///
    /// `document` is NULL or a live handle from `tmarkdown_parse`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tmarkdown_free(document: *mut TMarkdownDocument) {
        if !document.is_null() {
            // SAFETY: the handle came from `Box::into_raw` in `tmarkdown_parse`
            // and is freed once.
            drop(unsafe { Box::from_raw(document) });
        }
    }

    /// # Safety
    ///
    /// `document` is NULL or a live handle from `tmarkdown_parse`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tmarkdown_status(document: *const TMarkdownDocument) -> i32 {
        live(document).map_or(TMARKDOWN_INVALID, |d| d.status)
    }

    /// # Safety
    ///
    /// `document` is NULL or a live handle from `tmarkdown_parse`; `count` is
    /// NULL or writable.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tmarkdown_nodes(
        document: *const TMarkdownDocument,
        count: *mut usize,
    ) -> *const TMarkdownNode {
        let nodes = live(document).map_or(&[][..], |d| d.nodes());
        if !count.is_null() {
            // SAFETY: the caller passes NULL or a writable size_t.
            unsafe { *count = nodes.len() };
        }
        if nodes.is_empty() {
            std::ptr::null()
        } else {
            nodes.as_ptr()
        }
    }

    /// # Safety
    ///
    /// `document` is NULL or a live handle from `tmarkdown_parse`; `length` is
    /// NULL or writable.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tmarkdown_strings(
        document: *const TMarkdownDocument,
        length: *mut usize,
    ) -> *const u8 {
        let strings = live(document).map_or(&[][..], |d| d.strings());
        if !length.is_null() {
            // SAFETY: the caller passes NULL or a writable size_t.
            unsafe { *length = strings.len() };
        }
        if strings.is_empty() {
            std::ptr::null()
        } else {
            strings.as_ptr()
        }
    }
}

pub use abi::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_header() {
        assert_eq!(std::mem::size_of::<TMarkdownString>(), 8);
        assert_eq!(std::mem::size_of::<TMarkdownNode>(), 92);
        assert_eq!(std::mem::align_of::<TMarkdownNode>(), 4);
        assert_eq!(std::mem::offset_of!(TMarkdownNode, parent), 8);
        assert_eq!(std::mem::offset_of!(TMarkdownNode, footnote_definition), 48);
        assert_eq!(std::mem::offset_of!(TMarkdownNode, literal), 52);
        assert_eq!(std::mem::offset_of!(TMarkdownNode, alignments), 84);
    }

    #[test]
    fn node_types_match_the_header() {
        // The values TMarkdownNodeType gives them.
        let expected = [
            (NodeType::None, 0),
            (NodeType::Document, 1),
            (NodeType::BlockQuote, 2),
            (NodeType::List, 3),
            (NodeType::Item, 4),
            (NodeType::CodeBlock, 5),
            (NodeType::HtmlBlock, 6),
            (NodeType::CustomBlock, 7),
            (NodeType::Paragraph, 8),
            (NodeType::Heading, 9),
            (NodeType::ThematicBreak, 10),
            (NodeType::FootnoteDefinition, 11),
            (NodeType::Table, 12),
            (NodeType::TableRow, 13),
            (NodeType::TableCell, 14),
            (NodeType::Text, 15),
            (NodeType::SoftBreak, 16),
            (NodeType::LineBreak, 17),
            (NodeType::Code, 18),
            (NodeType::HtmlInline, 19),
            (NodeType::CustomInline, 20),
            (NodeType::Emph, 21),
            (NodeType::Strong, 22),
            (NodeType::Link, 23),
            (NodeType::Image, 24),
            (NodeType::FootnoteReference, 25),
            (NodeType::Strikethrough, 26),
        ];
        for (kind, value) in expected {
            assert_eq!(kind as u8, value, "{kind:?}");
        }
    }

    const ALL: u32 = TMARKDOWN_EXT_TABLE
        | TMARKDOWN_EXT_STRIKETHROUGH
        | TMARKDOWN_EXT_AUTOLINK
        | TMARKDOWN_EXT_TAGFILTER
        | TMARKDOWN_EXT_TASKLIST;
    const OPTIONS: u32 = tmarkdown::OPT_SOURCEPOS
        | tmarkdown::OPT_FOOTNOTES
        | tmarkdown::OPT_STRIKETHROUGH_DOUBLE_TILDE;

    fn text(document: &TMarkdownDocument, s: TMarkdownString) -> &[u8] {
        &document.strings()[s.offset as usize..(s.offset + s.length) as usize]
    }

    #[test]
    fn flattens_in_preorder_with_links() {
        let input = b"# Title\n\n- [x] done\n- [ ] not *yet*\n\n| a | b |\n|:-|-:|\n| 1 | 2 |\n\nSee[^n] www.example.com\n\n[^n]: Note.\n";
        let document = TMarkdownDocument::parse(input, OPTIONS, ALL, 0);
        assert_eq!(document.status(), TMARKDOWN_OK);
        let nodes = document.nodes();
        assert_eq!(nodes[0].kind, NodeType::Document as u8);
        assert_eq!(nodes[0].parent, -1);
        // Every link points back: children to parents, siblings both ways.
        for (i, node) in nodes.iter().enumerate() {
            let mut child = node.first_child;
            let mut last = -1;
            while child != -1 {
                let c = &nodes[child as usize];
                assert_eq!(c.parent, i as i32);
                assert_eq!(c.prev, last);
                assert!(child as usize > i, "preorder");
                last = child;
                child = c.next;
            }
            assert_eq!(node.last_child, last);
        }
        let heading = &nodes[1];
        assert_eq!(heading.kind, NodeType::Heading as u8);
        assert_eq!(heading.heading_level, 1);
        assert_eq!(text(&document, nodes[2].literal), b"Title");
        let tasks: Vec<_> = nodes
            .iter()
            .filter(|n| n.extension == TMARKDOWN_EXT_TASKLIST as u8)
            .collect();
        assert_eq!(tasks.len(), 2);
        assert_eq!((tasks[0].task_checked, tasks[1].task_checked), (1, 0));
        let table = nodes
            .iter()
            .find(|n| n.kind == NodeType::Table as u8)
            .unwrap();
        assert_eq!(text(&document, table.alignments), b"lr");
        let header = &nodes[table.first_child as usize];
        assert_eq!(header.table_header, 1);
        let reference = nodes
            .iter()
            .find(|n| n.kind == NodeType::FootnoteReference as u8)
            .unwrap();
        let definition = &nodes[reference.footnote_definition as usize];
        assert_eq!(definition.kind, NodeType::FootnoteDefinition as u8);
        assert_eq!(text(&document, definition.literal), b"n");
        let link = nodes
            .iter()
            .find(|n| n.kind == NodeType::Link as u8)
            .unwrap();
        assert_eq!(text(&document, link.url), b"http://www.example.com");
    }

    #[test]
    fn reports_the_memory_limit() {
        let input = vec![b'['; 1 << 20];
        let document = TMarkdownDocument::parse(&input, OPTIONS, ALL, 1 << 20);
        assert_eq!(document.status(), TMARKDOWN_MEMORY_LIMIT);
        assert!(document.nodes().is_empty());
        let document = TMarkdownDocument::parse(&input, OPTIONS, ALL, 0);
        assert_eq!(document.status(), TMARKDOWN_OK);
    }

    #[test]
    fn c_entry_points() {
        let input = b"*a*";
        // SAFETY: the pointers are valid for the calls, the handle is freed once.
        #[allow(unsafe_code)]
        unsafe {
            let document = tmarkdown_parse(input.as_ptr(), input.len(), OPTIONS, ALL, 0);
            assert_eq!(tmarkdown_status(document), TMARKDOWN_OK);
            let mut count = 0;
            let nodes = tmarkdown_nodes(document, &mut count);
            assert_eq!(count, 4);
            assert_eq!((*nodes.add(2)).kind, NodeType::Emph as u8);
            let mut length = 0;
            assert!(!tmarkdown_strings(document, &mut length).is_null());
            assert!(length > 0);
            tmarkdown_free(document);

            let empty = tmarkdown_parse(std::ptr::null(), 0, OPTIONS, ALL, 0);
            assert_eq!(tmarkdown_status(empty), TMARKDOWN_OK);
            tmarkdown_free(empty);
            let invalid = tmarkdown_parse(std::ptr::null(), 1, OPTIONS, ALL, 0);
            assert_eq!(tmarkdown_status(invalid), TMARKDOWN_INVALID);
            tmarkdown_free(invalid);
            assert_eq!(tmarkdown_status(std::ptr::null()), TMARKDOWN_INVALID);
            tmarkdown_free(std::ptr::null_mut());
        }
    }
}
