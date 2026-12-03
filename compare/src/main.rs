//! Prints what the C oracle prints, from the Rust engine, so the two can be
//! compared byte for byte.
//!
//! Usage:
//!   tmarkdown_compare [--config tdesktop|commonmark] < corpus.mdc
//!   tmarkdown_compare --scan < scans.mdc
//!   tmarkdown_compare --bench <file> <iterations>

use std::io::{self, Read, Write};

use tmarkdown_compare::{config, print_document, read_records, scanner};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut config_name = "tdesktop".to_string();
    let mut scan = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--config" if i + 1 < args.len() => {
                config_name = args[i + 1].clone();
                i += 1;
            }
            "--scan" => scan = true,
            "--peak" if i + 1 < args.len() => {
                // The accounted memory only grows, so its peak is its end.
                let data = std::fs::read(&args[i + 1]).expect("peak input");
                let (options, extensions) = config(&config_name);
                let limit = args.get(i + 2).map_or(usize::MAX, |mb| {
                    mb.parse::<usize>().expect("limit in MB") << 20
                });
                let Some(document) = tmarkdown::parse_with_limit(&data, options, extensions, limit)
                else {
                    println!("aborted");
                    return;
                };
                let mut nodes = 0;
                let mut iter = tmarkdown::node::Iter::new(document.root);
                loop {
                    match iter.next(&document.tree) {
                        tmarkdown::node::Event::Done => break,
                        tmarkdown::node::Event::Enter => nodes += 1,
                        tmarkdown::node::Event::Exit => {}
                    }
                }
                println!("peak {} nodes {}", document.tree.memory(), nodes);
                return;
            }
            "--bench" if i + 2 < args.len() => {
                let data = std::fs::read(&args[i + 1]).expect("bench input");
                let iterations: usize = args[i + 2].parse().expect("iterations");
                let (options, extensions) = config(&config_name);
                let started = std::time::Instant::now();
                let mut nodes = 0;
                for _ in 0..iterations {
                    let document = tmarkdown::parse(&data, options, extensions);
                    nodes += document.tree.nodes.len();
                }
                let elapsed = started.elapsed();
                println!(
                    "{} iterations, {:.3} ms each, {} nodes",
                    iterations,
                    elapsed.as_secs_f64() * 1000.0 / iterations as f64,
                    nodes / iterations
                );
                return;
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let mut data = Vec::new();
    io::stdin().read_to_end(&mut data).expect("stdin");
    let (options, extensions) = config(&config_name);
    let mut out = Vec::new();
    for (id, body) in read_records(&data) {
        if scan {
            let newline = body.iter().position(|&c| c == b'\n').expect("scanner name");
            let name = std::str::from_utf8(&body[..newline]).unwrap();
            let subject = &body[newline + 1..];
            out.extend_from_slice(format!("{id} {}\n", scanner(name)(subject)).as_bytes());
        } else {
            let document = tmarkdown::parse(body, options, extensions);
            print_document(&mut out, id, &document);
        }
    }
    io::stdout().write_all(&out).expect("stdout");
}
