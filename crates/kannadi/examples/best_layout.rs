//! Times `best_layout` on large inputs: `cargo run --release --example best_layout`.
//!
//! Each input is 1 line repeated to 1 MB and 10 MB: a Nudi line from the corpus,
//! a line from each other layout's fixtures, Unicode Kannada, and English. Each time
//! is the fastest of 3 runs.

use std::time::Instant;

use kannadi::legacy::{best_layout, decode_windows_1252, Layout};

fn first_line(table: &str, column: usize) -> String {
    let row = table
        .lines()
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .expect("a row");
    let bytes: Vec<u8> = row
        .split('\t')
        .nth(column)
        .expect("the column")
        .split_whitespace()
        .map(|h| u8::from_str_radix(h, 16).expect("hex"))
        .collect();
    decode_windows_1252(&bytes)
}

fn repeat_to(line: &str, bytes: usize) -> String {
    let line = format!("{line}\n");
    line.repeat(bytes.div_ceil(line.len()))
}

fn main() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");
    let read = |name: &str| std::fs::read_to_string(format!("{fixtures}{name}")).expect(name);
    let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/nudi-2002.tsv");
    let corpus = std::fs::read_to_string(corpus).expect("corpus");
    let lines = [
        ("Nudi", first_line(&corpus, 3)),
        ("Akruti", first_line(&read("akruti.tsv"), 0)),
        ("Shree-Lipi", first_line(&read("shree-lipi.tsv"), 0)),
        ("Nudi B-Akshara", first_line(&read("nudi-b.tsv"), 0)),
        ("Kan-Eng", first_line(&read("kan-eng.tsv"), 0)),
        (
            "Unicode Kannada",
            "ರಾಜ್ಯದಲ್ಲಿನ ಗ್ರಾಮೀಣ ಪ್ರದೇಶಗಳ ಅಭಿವೃದ್ಧಿಯು ಗ್ರಾಮೀಣ".to_string(),
        ),
        (
            "English",
            "The quick brown fox jumps over the lazy dog, 1234.".to_string(),
        ),
    ];
    println!("| Input | Size | Characters | Layout | Time | ns per character |");
    println!("|---|---|---|---|---|---|");
    for (name, line) in &lines {
        for mb in [1, 10] {
            let text = repeat_to(line, mb << 20);
            let chars = text.chars().count();
            let (layout, elapsed): (Layout, _) = (0..3)
                .map(|_| {
                    let start = Instant::now();
                    (best_layout(&text), start.elapsed())
                })
                .min_by_key(|&(_, elapsed)| elapsed)
                .expect("3 runs");
            println!(
                "| {name} | {mb} MB | {chars} | {layout} | {:.3} s | {:.0} |",
                elapsed.as_secs_f64(),
                elapsed.as_nanos() as f64 / chars as f64
            );
        }
    }
}
