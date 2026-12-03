//! Parses every committed corpus and checks each printed tree against the
//! C oracle's golden digest, so the engine is checked without the oracle.

use std::path::Path;

use tmarkdown_compare::{config, print_document, read_records};

/// SHA-1, as the goldens use it (hashlib.sha1 in tools/oracle_run.py).
fn sha1(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The golden line tools/oracle_run.py writes for a printed record.
fn digest_line(id: &str, block: &[u8]) -> String {
    let status_end = block.iter().position(|&c| c == b'\n').unwrap();
    let status = std::str::from_utf8(&block[..status_end]).unwrap();
    let nodes = block.iter().filter(|&&c| c == b'\n').count() - 1;
    format!("{id}\t{status}\t{nodes}\t{}", sha1(block))
}

fn check(corpus: &str, golden: &str, config_name: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let data = std::fs::read(root.join("corpus").join(corpus)).unwrap();
    let golden = std::fs::read_to_string(root.join("corpus").join("golden").join(golden)).unwrap();
    let expected: Vec<&str> = golden.lines().collect();
    let (options, extensions) = config(config_name);
    let records = read_records(&data);
    assert_eq!(records.len(), expected.len(), "{corpus}: record count");
    let mut mismatches = Vec::new();
    for ((id, body), line) in records.iter().zip(&expected) {
        let document = tmarkdown::parse(body, options, extensions);
        let mut out = Vec::new();
        print_document(&mut out, id, &document);
        // The golden digests the block between the "@ id" line and ".".
        let header = format!("@ {id}\n").len();
        let block = &out[header..out.len() - 2];
        let actual = digest_line(id, block);
        if actual != *line {
            mismatches.push(format!("{line}\n  got {actual}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{corpus}: {} mismatches, first:\n{}",
        mismatches.len(),
        mismatches
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn sha1_known_values() {
    assert_eq!(sha1(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(sha1(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
}

#[test]
fn spec() {
    check("spec.mdc", "spec.tsv", "tdesktop");
}

#[test]
fn pathological() {
    check("pathological.mdc", "pathological.tsv", "tdesktop");
}

#[test]
fn fuzz() {
    check("fuzz.mdc", "fuzz.tsv", "tdesktop");
}

#[test]
fn spec_without_extensions() {
    check("spec.mdc", "spec_commonmark.tsv", "commonmark");
}

#[test]
fn spec_with_every_option() {
    check("spec.mdc", "spec_full.tsv", "full");
}

#[test]
fn fuzz_with_every_option() {
    check("fuzz.mdc", "fuzz_full.tsv", "full");
}
