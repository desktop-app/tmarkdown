//! Compares every scanner with the C oracle's results on corpus/scans.mdc
//! (tools/corpus_scans.py makes it, tools/scan_run.py the golden results).

use std::collections::HashMap;
use std::path::Path;

use tmarkdown::scanners;

type Scanner = fn(&[u8]) -> usize;

const SCANNERS: &[(&str, Scanner)] = &[
    ("scheme", scanners::scheme),
    ("autolink_uri", scanners::autolink_uri),
    ("autolink_email", scanners::autolink_email),
    ("html_tag", scanners::html_tag),
    ("liberal_html_tag", scanners::liberal_html_tag),
    ("html_comment", scanners::html_comment),
    ("html_pi", scanners::html_pi),
    ("html_declaration", scanners::html_declaration),
    ("html_cdata", scanners::html_cdata),
    ("html_block_start", scanners::html_block_start),
    ("html_block_start_7", scanners::html_block_start_7),
    ("html_block_end_1", scanners::html_block_end_1),
    ("html_block_end_2", scanners::html_block_end_2),
    ("html_block_end_3", scanners::html_block_end_3),
    ("html_block_end_4", scanners::html_block_end_4),
    ("html_block_end_5", scanners::html_block_end_5),
    ("link_title", scanners::link_title),
    ("spacechars", scanners::spacechars),
    ("atx_heading_start", scanners::atx_heading_start),
    ("setext_heading_line", scanners::setext_heading_line),
    ("open_code_fence", scanners::open_code_fence),
    ("close_code_fence", scanners::close_code_fence),
    ("entity", scanners::entity),
    ("dangerous_url", scanners::dangerous_url),
    ("footnote_definition", scanners::footnote_definition),
    ("table_start", scanners::table_start),
    ("table_cell", scanners::table_cell),
    ("table_cell_end", scanners::table_cell_end),
    ("table_row_end", scanners::table_row_end),
    ("tasklist", scanners::tasklist),
];

/// Takes a line off the front of `rest`.
fn line<'a>(rest: &mut &'a [u8]) -> &'a str {
    let end = rest.iter().position(|&c| c == b'\n').expect("a line");
    let text = std::str::from_utf8(&rest[..end]).expect("a UTF-8 line");
    *rest = &rest[end + 1..];
    text
}

/// The (id, bytes) records of an .mdc corpus: "@ <id>\n<length>\n<bytes>\n".
fn records(data: &[u8]) -> Vec<(&str, &[u8])> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let id = line(&mut rest).strip_prefix("@ ").expect("a record header");
        let length: usize = line(&mut rest).parse().expect("a record length");
        out.push((id, &rest[..length]));
        assert_eq!(rest[length], b'\n', "record {id} ends with a newline");
        rest = &rest[length + 1..];
    }
    out
}

#[test]
fn scanners_match_the_c_oracle() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let corpus = std::fs::read(root.join("corpus/scans.mdc")).expect("corpus/scans.mdc");
    let golden =
        std::fs::read_to_string(root.join("corpus/golden/scans.tsv")).expect("the golden results");
    let expected: HashMap<&str, usize> = golden
        .lines()
        .map(|line| {
            let (id, result) = line.split_once('\t').expect("id\tresult");
            (id, result.parse().expect("a result"))
        })
        .collect();
    let by_name: HashMap<&str, Scanner> = SCANNERS.iter().copied().collect();

    let records = records(&corpus);
    assert_eq!(
        records.len(),
        expected.len(),
        "one golden result per record"
    );
    // (records, matches) by scanner, to see that each one is exercised.
    let mut seen: HashMap<&str, (usize, usize)> = HashMap::new();
    let mut mismatches = 0;
    for &(id, data) in &records {
        let newline = data
            .iter()
            .position(|&c| c == b'\n')
            .expect("a scanner name");
        let name = std::str::from_utf8(&data[..newline]).expect("a UTF-8 name");
        let subject = &data[newline + 1..];
        let scanner = by_name[name];
        let want = expected[id];
        let got = scanner(subject);
        let entry = seen.entry(name).or_default();
        entry.0 += 1;
        entry.1 += usize::from(want != 0);
        if got != want {
            mismatches += 1;
            if mismatches <= 20 {
                eprintln!(
                    "{id} {name}(\"{}\"): C {want}, Rust {got}",
                    subject.escape_ascii()
                );
            }
        }
    }
    assert_eq!(
        mismatches,
        0,
        "{mismatches} of {} results differ",
        records.len()
    );
    for &(name, _) in SCANNERS {
        let (count, matches) = seen.get(name).copied().unwrap_or_default();
        assert!(
            matches > 0 && matches < count,
            "{name}: {matches} matches in {count} records"
        );
    }
}
