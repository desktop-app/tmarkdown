//! The printer shared by the compare tool and the corpus tests: it prints
//! a tree exactly as the C oracle prints it.

use tmarkdown::{Delim, Document, Ext, Extensions, ListType, NONE, NodeId, NodeType, Tree};

/// Splits a corpus into its records: `@ <id>`, the length and the bytes,
/// each followed by a newline.
pub fn read_records(data: &[u8]) -> Vec<(&str, &[u8])> {
    let mut records = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let end = pos
            + data[pos..]
                .iter()
                .position(|&c| c == b'\n')
                .expect("header");
        let header = std::str::from_utf8(&data[pos..end]).expect("utf-8 header");
        let id = header.strip_prefix("@ ").expect("record header");
        pos = end + 1;
        let end = pos
            + data[pos..]
                .iter()
                .position(|&c| c == b'\n')
                .expect("length");
        let length: usize = std::str::from_utf8(&data[pos..end])
            .unwrap()
            .parse()
            .unwrap();
        pos = end + 1;
        records.push((id, &data[pos..pos + length]));
        pos += length + 1;
    }
    records
}

fn escaped(out: &mut Vec<u8>, text: &[u8]) {
    out.push(b'"');
    for &c in text {
        if c == 0 {
            break;
        }
        if (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\' {
            out.push(c);
        } else {
            out.extend_from_slice(format!("\\x{c:02x}").as_bytes());
        }
    }
    out.push(b'"');
}

fn string(out: &mut Vec<u8>, key: &str, value: Option<&[u8]>) {
    out.extend_from_slice(format!(" {key}=").as_bytes());
    match value {
        Some(v) => escaped(out, v),
        None => out.extend_from_slice(b"null"),
    }
}

fn print_node(out: &mut Vec<u8>, tree: &Tree, id: NodeId, depth: usize) {
    let n = tree.n(id);
    let kind = tree.type_string(id);
    out.extend_from_slice(
        format!(
            "{depth} {kind} {}:{}-{}:{}",
            n.start_line, n.start_column, n.end_line, n.end_column
        )
        .as_bytes(),
    );
    if let Some(literal) = tree.literal(id) {
        string(out, "literal", Some(literal));
    }
    match n.kind {
        NodeType::List => {
            let list = match n.list.list_type {
                ListType::Bullet => "bullet",
                ListType::Ordered => "ordered",
                ListType::None => "none",
            };
            let delim = match n.list.delimiter {
                Delim::Period => "period",
                Delim::Paren => "paren",
                Delim::None => "none",
            };
            out.extend_from_slice(
                format!(
                    " list={list} delim={delim} start={} tight={}",
                    n.list.start, n.list.tight as i32
                )
                .as_bytes(),
            );
        }
        NodeType::Item => {
            out.extend_from_slice(format!(" index={}", n.list.start).as_bytes());
            if kind == "tasklist" {
                out.extend_from_slice(format!(" checked={}", n.list.checked as i32).as_bytes());
            }
        }
        NodeType::CodeBlock => {
            string(out, "info", Some(tree.bytes(n.info)));
            out.extend_from_slice(
                format!(
                    " fenced={} length={} offset={} char={}",
                    n.fenced as i32, n.fence_length, n.fence_offset, n.fence_char
                )
                .as_bytes(),
            );
        }
        NodeType::Heading => {
            out.extend_from_slice(format!(" level={}", n.level).as_bytes());
        }
        NodeType::Link | NodeType::Image => {
            string(out, "url", Some(tree.bytes(n.url)));
            string(out, "title", Some(tree.bytes(n.title)));
        }
        NodeType::FootnoteReference => {
            let def = n.parent_footnote_def;
            if def != NONE {
                let d = tree.n(def);
                out.extend_from_slice(
                    format!(" def={}:{}", d.start_line, d.start_column).as_bytes(),
                );
                string(out, "def_literal", tree.literal(def));
            } else {
                out.extend_from_slice(b" def=null");
            }
        }
        _ => {}
    }
    if n.ext == Ext::Table {
        if kind == "table" {
            let table = &tree.tables[n.table as usize];
            out.extend_from_slice(format!(" columns={} align=", table.n_columns).as_bytes());
            for i in 0..table.n_columns as usize {
                let a = table.alignments.get(i).copied().unwrap_or(0);
                out.push(if a != 0 { a } else { b'-' });
            }
        } else if kind == "table_header" || kind == "table_row" {
            out.extend_from_slice(format!(" header={}", n.row_is_header as i32).as_bytes());
        }
    }
    out.push(b'\n');
}

/// Prints the tree in preorder, without recursion: inputs nest deeply.
fn print_tree(out: &mut Vec<u8>, tree: &Tree, root: NodeId) {
    let mut stack = vec![(root, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        print_node(out, tree, id, depth);
        let mut child = tree.n(id).last_child;
        while child != NONE {
            stack.push((child, depth + 1));
            child = tree.n(child).prev;
        }
    }
}

/// The configurations: "tdesktop" as Telegram Desktop parses, "full" with
/// every option that changes the tree and single-tilde strikethrough, and
/// "commonmark" with no extensions.
pub fn config(name: &str) -> (u32, Extensions) {
    if name == "full" {
        (
            tmarkdown::OPT_SOURCEPOS
                | tmarkdown::OPT_FOOTNOTES
                | tmarkdown::OPT_SMART
                | tmarkdown::OPT_LIBERAL_HTML_TAG
                | tmarkdown::OPT_VALIDATE_UTF8,
            Extensions::ALL,
        )
    } else if name == "tdesktop" {
        (
            tmarkdown::OPT_DEFAULT
                | tmarkdown::OPT_SOURCEPOS
                | tmarkdown::OPT_FOOTNOTES
                | tmarkdown::OPT_STRIKETHROUGH_DOUBLE_TILDE,
            Extensions::ALL,
        )
    } else {
        (
            tmarkdown::OPT_DEFAULT | tmarkdown::OPT_SOURCEPOS,
            Extensions::default(),
        )
    }
}

pub fn print_document(out: &mut Vec<u8>, id: &str, document: &Document) {
    out.extend_from_slice(format!("@ {id}\nok\n").as_bytes());
    print_tree(out, &document.tree, document.root);
    out.extend_from_slice(b".\n");
}

pub fn scanner(name: &str) -> fn(&[u8]) -> usize {
    use tmarkdown::scanners::*;
    match name {
        "scheme" => scheme,
        "autolink_uri" => autolink_uri,
        "autolink_email" => autolink_email,
        "html_tag" => html_tag,
        "liberal_html_tag" => liberal_html_tag,
        "html_comment" => html_comment,
        "html_pi" => html_pi,
        "html_declaration" => html_declaration,
        "html_cdata" => html_cdata,
        "html_block_start" => html_block_start,
        "html_block_start_7" => html_block_start_7,
        "html_block_end_1" => html_block_end_1,
        "html_block_end_2" => html_block_end_2,
        "html_block_end_3" => html_block_end_3,
        "html_block_end_4" => html_block_end_4,
        "html_block_end_5" => html_block_end_5,
        "link_title" => link_title,
        "spacechars" => spacechars,
        "atx_heading_start" => atx_heading_start,
        "setext_heading_line" => setext_heading_line,
        "open_code_fence" => open_code_fence,
        "close_code_fence" => close_code_fence,
        "entity" => entity,
        "dangerous_url" => dangerous_url,
        "footnote_definition" => footnote_definition,
        "table_start" => table_start,
        "table_cell" => table_cell,
        "table_cell_end" => table_cell_end,
        "table_row_end" => table_row_end,
        "tasklist" => tasklist,
        _ => panic!("unknown scanner {name}"),
    }
}
