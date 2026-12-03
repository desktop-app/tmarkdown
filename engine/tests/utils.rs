//! Replays corpus/utils.mdc and the exhaustive sweeps of the C util oracle
//! (oracle/util_oracle.c) against the goldens tools/util_run.py wrote, and
//! prints the first mismatches.

use std::fmt::Write as _;
use std::path::PathBuf;

use tmarkdown::{ctype, houdini, utf8};

/// The longest output the goldens keep as hex, as in tools/util_run.py.
const HEX_LIMIT: usize = 48;

/// How many mismatches a test prints.
const SHOWN: usize = 20;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(relative: &str) -> Vec<u8> {
    let path = root().join(relative);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The (id, bytes) records of a corpus file, as tools/mdc.py reads them.
fn records(data: &[u8]) -> Vec<(String, &[u8])> {
    let mut result = Vec::new();
    let mut pos = 0;
    let line = |pos: &mut usize| {
        let end = *pos + data[*pos..].iter().position(|&b| b == b'\n').unwrap();
        let text = std::str::from_utf8(&data[*pos..end]).unwrap();
        *pos = end + 1;
        text
    };
    while pos < data.len() {
        let header = line(&mut pos);
        let ident = header.strip_prefix("@ ").expect("bad record header");
        let length: usize = line(&mut pos).parse().unwrap();
        result.push((ident.to_owned(), &data[pos..pos + length]));
        assert_eq!(data[pos + length], b'\n', "record {ident}");
        pos += length + 1;
    }
    result
}

const FNV_OFFSET: u64 = 0xcbf29ce484222325;

fn fnv(mut hash: u64, data: &[u8]) -> u64 {
    for &byte in data {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

fn fnv_u32(hash: u64, value: u32) -> u64 {
    fnv(hash, &value.to_le_bytes())
}

/// The length, then the bytes, as FnvBuf in the oracle.
fn fnv_buf(hash: u64, data: &[u8]) -> u64 {
    fnv(fnv_u32(hash, data.len() as u32), data)
}

fn hex(data: &[u8]) -> String {
    data.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn output_field(out: &[u8]) -> String {
    if out.len() <= HEX_LIMIT {
        hex(out)
    } else {
        format!("fnv1a64:{:016x}:{}", fnv(FNV_OFFSET, out), out.len())
    }
}

/// Printable ASCII as is, the rest as \xNN, cut at `limit` bytes.
fn escape(data: &[u8], limit: usize) -> String {
    let mut text = String::new();
    for &byte in data.iter().take(limit) {
        if (0x20..0x7f).contains(&byte) && byte != b'\\' {
            text.push(byte as char);
        } else {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    if data.len() > limit {
        text.push_str("...");
    }
    text
}

/// The subject of the code point functions: a decimal number, as strtoll()
/// reads it, cast to int32_t.
fn number(subject: &[u8]) -> i32 {
    let text = std::str::from_utf8(subject).unwrap();
    text.parse::<i64>().unwrap() as i32
}

fn ctype_function(name: &str) -> Option<fn(u8) -> bool> {
    Some(match name {
        "isspace" => ctype::is_space,
        "ispunct" => ctype::is_punct,
        "isalnum" => ctype::is_alnum,
        "isdigit" => ctype::is_digit,
        "isalpha" => ctype::is_alpha,
        _ => return None,
    })
}

/// What the oracle's Run() prints for a record, but the id: the return
/// value and the output bytes.
fn run(function: &str, subject: &[u8]) -> (String, Vec<u8>) {
    let mut out = Vec::new();
    let ret = match function {
        "iterate" => {
            // The return value is for the whole subject, the output lists
            // every shorter suffix as "<length>,<code point>;".
            for from in 1..=subject.len() {
                let (length, uc) = utf8::iterate(&subject[from..]);
                out.extend_from_slice(format!("{length},{uc};").as_bytes());
            }
            let (length, uc) = utf8::iterate(subject);
            format!("{length},{uc}")
        }
        "encode_char" => {
            utf8::encode_char(number(subject), &mut out);
            "-".to_owned()
        }
        "check" => {
            utf8::check(&mut out, subject);
            "-".to_owned()
        }
        "case_fold" => {
            utf8::case_fold(&mut out, subject);
            "-".to_owned()
        }
        "is_space" => i32::from(utf8::is_space(number(subject))).to_string(),
        "is_punctuation" => i32::from(utf8::is_punctuation(number(subject))).to_string(),
        "unescape_ent" => houdini::unescape_ent(&mut out, subject).to_string(),
        "unescape_html" => i32::from(houdini::unescape_html(&mut out, subject)).to_string(),
        "unescape_html_f" => {
            houdini::unescape_html_f(&mut out, subject);
            "-".to_owned()
        }
        name => {
            let test = ctype_function(name).unwrap_or_else(|| panic!("no function {name}"));
            out.extend(subject.iter().map(|&b| u8::from(test(b))));
            out.iter().filter(|&&b| b != 0).count().to_string()
        }
    };
    (ret, out)
}

#[test]
fn corpus() {
    let data = read("corpus/utils.mdc");
    let golden = String::from_utf8(read("corpus/golden/utils.tsv")).unwrap();
    let records = records(&data);
    let expected: Vec<&str> = golden.lines().collect();
    assert_eq!(records.len(), expected.len(), "records and golden lines");
    let mut mismatches = 0;
    for ((ident, bytes), expected) in records.iter().zip(expected) {
        let newline = bytes.iter().position(|&b| b == b'\n').unwrap();
        let function = std::str::from_utf8(&bytes[..newline]).unwrap();
        let subject = &bytes[newline + 1..];
        let (ret, out) = run(function, subject);
        let actual = format!("{ident}\t{ret}\t{}", output_field(&out));
        if actual != expected {
            mismatches += 1;
            if mismatches <= SHOWN {
                println!("mismatch in {ident}");
                println!("  subject:  {}", escape(subject, 200));
                println!("  expected: {expected}");
                println!("  actual:   {actual}");
                if out.len() > HEX_LIMIT {
                    println!("  output:   {}", escape(&out, 200));
                }
            }
        }
    }
    println!("{} records, {mismatches} mismatches", records.len());
    assert_eq!(mismatches, 0);
}

/// Prints "<name> <first> <last>" for each run of values in [from, till)
/// where `test` holds, as PrintRuns in the oracle.
fn runs(lines: &mut Vec<String>, name: &str, from: i64, till: i64, test: impl Fn(i64) -> bool) {
    let mut start = from;
    let mut inside = false;
    for v in from..=till {
        let now = v < till && test(v);
        if now && !inside {
            start = v;
        } else if !now && inside {
            lines.push(format!("{name} {start} {}", v - 1));
        }
        inside = now;
    }
}

// The code point sweeps cover [DOMAIN_FROM, DOMAIN_TILL) and EXTRAS.
const DOMAIN_FROM: i64 = -1024;
const DOMAIN_TILL: i64 = 0x110000 + 1024;
const EXTRAS: [i32; 18] = [
    i32::MIN,
    i32::MIN + 1,
    i32::MIN + 0x21,
    i32::MIN + 0xA0,
    -0x110000,
    -0x10000,
    -0x10000 + 0x21,
    -0x10000 + 0x7E,
    -0x1001,
    -1025,
    0x110400,
    0x1FFFFF,
    0x200000,
    0x3FFFFFF,
    0x4000000,
    0x10000021,
    0x7FFFFFFE,
    i32::MAX,
];
const BLOCK: i64 = 4096;

fn block_of(v: i64) -> i64 {
    v - v.rem_euclid(BLOCK)
}

/// The standard UTF-8 form of any value below 0x200000, surrogates included.
fn utf8_form(uc: u32) -> Vec<u8> {
    match uc {
        0..0x80 => vec![uc as u8],
        0x80..0x800 => vec![0xC0 | (uc >> 6) as u8, 0x80 | (uc & 0x3F) as u8],
        0x800..0x10000 => vec![
            0xE0 | (uc >> 12) as u8,
            0x80 | ((uc >> 6) & 0x3F) as u8,
            0x80 | (uc & 0x3F) as u8,
        ],
        _ => vec![
            0xF0 | (uc >> 18) as u8,
            0x80 | ((uc >> 12) & 0x3F) as u8,
            0x80 | ((uc >> 6) & 0x3F) as u8,
            0x80 | (uc & 0x3F) as u8,
        ],
    }
}

/// The bytes the byte string sweeps take in third and fourth place.
const TAIL_BYTES: [u8; 22] = [
    0x00, 0x0A, 0x26, 0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xDF, 0xE0, 0xED,
    0xEF, 0xF0, 0xF4, 0xF5, 0xF8, 0xFF,
];

/// Feeds what iterate, check and case_fold give for one byte string.
fn fnv_bytes(hash: u64, bytes: &[u8], out: &mut Vec<u8>) -> u64 {
    let (length, uc) = utf8::iterate(bytes);
    let mut hash = fnv_u32(fnv_u32(hash, length as u32), uc as u32);
    out.clear();
    utf8::check(out, bytes);
    hash = fnv_buf(hash, out);
    out.clear();
    utf8::case_fold(out, bytes);
    fnv_buf(hash, out)
}

fn sweep_classes() -> Vec<String> {
    let mut lines = Vec::new();
    for name in ["isspace", "ispunct", "isalnum", "isdigit", "isalpha"] {
        let test = ctype_function(name).unwrap();
        runs(&mut lines, name, 0, 256, |v| test(v as u8));
    }
    type Class = fn(i32) -> bool;
    let classes: [(&str, Class); 2] = [
        ("is_space", utf8::is_space),
        ("is_punctuation", utf8::is_punctuation),
    ];
    for (name, test) in classes {
        runs(&mut lines, name, DOMAIN_FROM, DOMAIN_TILL, |v| {
            test(v as i32)
        });
        for v in EXTRAS {
            lines.push(format!("{name} at {v} {}", i32::from(test(v))));
        }
    }
    lines
}

fn sweep_encode_char() -> Vec<String> {
    let mut lines = Vec::new();
    let mut out = Vec::new();
    let mut encode = |v: i32| {
        out.clear();
        utf8::encode_char(v, &mut out);
        out.clone()
    };
    let mut start = DOMAIN_FROM;
    let mut last = None;
    for v in DOMAIN_FROM..=DOMAIN_TILL {
        let now = (v < DOMAIN_TILL).then(|| encode(v as i32).len());
        if now != last {
            if let Some(length) = last {
                lines.push(format!("encode_char length {start} {} {length}", v - 1));
            }
            start = v;
            last = now;
        }
    }
    let mut hash = FNV_OFFSET;
    for v in DOMAIN_FROM..DOMAIN_TILL {
        hash = fnv_buf(hash, &encode(v as i32));
        if v + 1 == DOMAIN_TILL || block_of(v + 1) != block_of(v) {
            lines.push(format!("encode_char fnv {} {hash:016x}", block_of(v)));
            hash = FNV_OFFSET;
        }
    }
    for v in EXTRAS {
        lines.push(format!("encode_char at {v} {}", hex(&encode(v))));
    }
    lines
}

fn sweep_case_fold() -> Vec<String> {
    let mut lines = Vec::new();
    let mut out = Vec::new();
    let mut hash = FNV_OFFSET;
    for uc in 0..0x110000u32 {
        out.clear();
        utf8::case_fold(&mut out, &utf8_form(uc));
        hash = fnv_buf(hash, &out);
        if (uc + 1) % BLOCK as u32 == 0 {
            lines.push(format!(
                "case_fold fnv {} {hash:016x}",
                uc + 1 - BLOCK as u32
            ));
            hash = FNV_OFFSET;
        }
    }
    lines
}

/// The digest of every byte string the sweep takes that starts with
/// `first` and has `length` bytes.
fn bytes_digest(length: usize, first: u8) -> u64 {
    let mut out = Vec::new();
    let mut hash = FNV_OFFSET;
    for b in 0..=255u8 {
        match length {
            2 => hash = fnv_bytes(hash, &[first, b], &mut out),
            3 => {
                for c in TAIL_BYTES {
                    hash = fnv_bytes(hash, &[first, b, c], &mut out);
                }
            }
            _ => {
                for c in TAIL_BYTES {
                    for d in TAIL_BYTES {
                        hash = fnv_bytes(hash, &[first, b, c, d], &mut out);
                    }
                }
            }
        }
    }
    hash
}

fn sweep_bytes() -> Vec<String> {
    let mut out = Vec::new();
    let mut hash = FNV_OFFSET;
    for a in 0..=255u8 {
        hash = fnv_bytes(hash, &[a], &mut out);
    }
    let mut lines = vec![format!("bytes 1 all {hash:016x}")];
    let mut jobs: Vec<(usize, u8)> = (0..=255).map(|a| (2, a)).collect();
    jobs.extend((0x80..=0xFF).map(|a| (3, a)));
    jobs.extend((0xF0..=0xFF).map(|a| (4, a)));
    // The four byte strings take most of the time: spread over threads.
    let digests: Vec<u64> = std::thread::scope(|scope| {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let chunk = jobs.len().div_ceil(threads);
        let handles: Vec<_> = jobs
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|&(length, first)| bytes_digest(length, first))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    for ((length, first), digest) in jobs.iter().zip(digests) {
        lines.push(format!("bytes {length} {first:02x} {digest:016x}"));
    }
    lines
}

/// The golden sweep lines that start with one of `prefixes`.
fn golden_sweep(prefixes: &[&str]) -> Vec<String> {
    let text = String::from_utf8(read("corpus/golden/utils_sweep.txt")).unwrap();
    text.lines()
        .filter(|line| prefixes.iter().any(|p| line.starts_with(p)))
        .map(str::to_owned)
        .collect()
}

fn compare_sweep(name: &str, prefixes: &[&str], actual: Vec<String>) {
    let expected = golden_sweep(prefixes);
    let mut mismatches = 0;
    for i in 0..expected.len().max(actual.len()) {
        let (e, a) = (expected.get(i), actual.get(i));
        if e != a {
            mismatches += 1;
            if mismatches <= SHOWN {
                println!("{name} line {i}");
                println!("  expected: {}", e.map_or("(none)", String::as_str));
                println!("  actual:   {}", a.map_or("(none)", String::as_str));
            }
        }
    }
    println!("{name}: {} lines, {mismatches} mismatches", expected.len());
    assert!(!expected.is_empty(), "no golden lines for {name}");
    assert_eq!(mismatches, 0);
}

const CLASS_PREFIXES: [&str; 7] = [
    "isspace ",
    "ispunct ",
    "isalnum ",
    "isdigit ",
    "isalpha ",
    "is_space ",
    "is_punctuation ",
];

#[test]
fn sweep_covers_the_golden() {
    let mut prefixes = CLASS_PREFIXES.to_vec();
    prefixes.extend(["encode_char ", "case_fold ", "bytes "]);
    for line in &golden_sweep(&[""]) {
        assert!(
            prefixes.iter().any(|p| line.starts_with(p)),
            "unknown sweep line {line}"
        );
    }
}

#[test]
fn sweep_class() {
    compare_sweep("classes", &CLASS_PREFIXES, sweep_classes());
}

#[test]
fn sweep_encode() {
    compare_sweep("encode_char", &["encode_char "], sweep_encode_char());
}

#[test]
fn sweep_fold() {
    compare_sweep("case_fold", &["case_fold "], sweep_case_fold());
}

#[test]
fn sweep_byte_strings() {
    compare_sweep("bytes", &["bytes "], sweep_bytes());
}
