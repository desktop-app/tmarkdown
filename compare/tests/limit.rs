//! The memory limit: ordinary documents parse as without it, and documents
//! that would grow the tree past it stop.

use std::path::Path;

use tmarkdown_compare::{config, print_document, read_records};

const LIMIT: usize = 120 << 20;
const SIZE: usize = 4 << 20;

fn printed(document: &tmarkdown::Document) -> Vec<u8> {
    let mut out = Vec::new();
    print_document(&mut out, "", document);
    out
}

fn fill(unit: &[u8]) -> Vec<u8> {
    unit.iter().copied().cycle().take(SIZE).collect()
}

#[test]
fn small_documents_parse_as_without_a_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let (options, extensions) = config("tdesktop");
    for corpus in ["spec.mdc", "pathological.mdc"] {
        let data = std::fs::read(root.join("corpus").join(corpus)).unwrap();
        for (id, body) in read_records(&data) {
            let limited = tmarkdown::parse_with_limit(body, options, extensions, LIMIT)
                .unwrap_or_else(|| panic!("{id} passed the limit"));
            let full = tmarkdown::parse(body, options, extensions);
            assert_eq!(printed(&limited), printed(&full), "{id}");
        }
    }
}

#[test]
fn large_documents_stop_at_the_limit() {
    let (options, extensions) = config("tdesktop");
    let mut table = b"a|b\n-|-\n".to_vec();
    table.extend(fill(b"x|y\n"));
    let mut footnotes = b"[^a]: b\n\n".to_vec();
    footnotes.extend(fill(b"[^a]"));
    let hostile = [
        fill(b"["),
        fill(b"*a* "),
        fill(b"a\n"),
        fill(b"- - - - - - - - - - a\n"),
        fill(b"Some *words* and **more** words with `code` and [a link](http://x.y).\n"),
        table,
        footnotes,
    ];
    for (i, input) in hostile.iter().enumerate() {
        assert!(
            tmarkdown::parse_with_limit(input, options, extensions, LIMIT).is_none(),
            "input {i} stayed under the limit"
        );
    }
}

#[test]
fn email_autolinks_stop_at_the_limit() {
    // Email links are made after inline parsing, in one pass over each text
    // node, so a paragraph of them has to stop inside that pass.
    let (options, extensions) = config("tdesktop");
    for unit in [&b"a@b.c "[..], b"xmpp:a@b.c ", b"mailto:a@b.c "] {
        let mut parser = tmarkdown::blocks::Parser::new(options, extensions);
        parser.set_memory_limit(LIMIT);
        parser.feed(&fill(unit));
        assert!(parser.finish().is_none());
        // The node array grows by doubling, so one step can reach twice it.
        assert!(
            parser.tree.memory() <= 2 * LIMIT,
            "{} held {} MB",
            String::from_utf8_lossy(unit),
            parser.tree.memory() >> 20
        );
    }
}

#[test]
fn the_spec_document_stays_under_the_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let spec = std::fs::read(root.join("oracle/cmark-gfm/test/spec.txt"));
    // The oracle submodule may not be checked out.
    let Ok(spec) = spec else {
        return;
    };
    let input: Vec<u8> = spec.iter().copied().cycle().take(SIZE).collect();
    let (options, extensions) = config("tdesktop");
    let document = tmarkdown::parse_with_limit(&input, options, extensions, LIMIT)
        .expect("4 MB of prose passed the limit");
    assert!(document.tree.memory() <= LIMIT);
}
