//! tmarkdown: the Markdown parser of cmark-gfm in safe Rust.
//!
//! It builds the same tree cmark-gfm builds, with the same source positions,
//! for the options and extensions Telegram Desktop uses.
#![forbid(unsafe_code)]

pub mod blocks;
pub mod ctype;
pub mod houdini;
pub mod inlines;
pub mod map;
pub mod node;
pub mod scanners;
pub mod strbuf;
pub mod utf8;

pub use node::{Delim, Ext, ListType, NONE, Node, NodeId, NodeType, Str, TableData, Tree};

pub const OPT_DEFAULT: u32 = 0;
pub const OPT_SOURCEPOS: u32 = 1 << 1;
pub const OPT_VALIDATE_UTF8: u32 = 1 << 9;
pub const OPT_SMART: u32 = 1 << 10;
pub const OPT_LIBERAL_HTML_TAG: u32 = 1 << 12;
pub const OPT_FOOTNOTES: u32 = 1 << 13;
pub const OPT_STRIKETHROUGH_DOUBLE_TILDE: u32 = 1 << 14;

/// The core extensions, attached in this order: table, strikethrough,
/// autolink, tagfilter, tasklist. Tagfilter only changes HTML output.
#[derive(Clone, Copy, Default, Debug)]
pub struct Extensions {
    pub table: bool,
    pub strikethrough: bool,
    pub autolink: bool,
    pub tagfilter: bool,
    pub tasklist: bool,
}

impl Extensions {
    pub const ALL: Extensions = Extensions {
        table: true,
        strikethrough: true,
        autolink: true,
        tagfilter: true,
        tasklist: true,
    };
}

/// A parsed document: the arena and its root.
pub struct Document {
    pub tree: Tree,
    pub root: NodeId,
}

/// Parses a document as cmark_parser_feed() and cmark_parser_finish() do.
pub fn parse(input: &[u8], options: u32, extensions: Extensions) -> Document {
    let mut parser = blocks::Parser::new(options, extensions);
    parser.feed(input);
    let root = parser.finish();
    Document {
        tree: parser.tree,
        root,
    }
}
