//! `best_layout` on the words of the golden fixtures, whose layouts are known.

use kannadi::legacy::{best_layout, decode_windows_1252, to_unicode, Layout, Options};
use proptest::prelude::*;

/// The words of the legacy column, the `column`th, of a table of hex codes.
fn words(table: &str, column: usize) -> Vec<String> {
    table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .flat_map(|row| {
            let bytes: Vec<u8> = row
                .split('\t')
                .nth(column)
                .unwrap()
                .split_whitespace()
                .map(|h| u8::from_str_radix(h, 16).unwrap())
                .collect();
            decode_windows_1252(&bytes)
                .split(' ')
                .filter(|w| !w.is_ascii())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn wrong(table: &str, column: usize, layout: Layout) -> (usize, usize) {
    let words = words(table, column);
    let wrong = words.iter().filter(|w| best_layout(w) != layout).count();
    (wrong, words.len())
}

#[test]
fn single_words_mostly_find_their_layout() {
    let (nudi, nudi_words) = wrong(include_str!("fixtures/nudi.tsv"), 0, Layout::Nudi);
    let (akruti, akruti_words) = wrong(include_str!("fixtures/akruti.tsv"), 0, Layout::Akruti);
    let (shree, shree_words) = wrong(
        include_str!("fixtures/shree-lipi.tsv"),
        0,
        Layout::ShreeLipi,
    );
    assert_eq!(nudi, 0, "{nudi} of {nudi_words} Nudi words");
    assert!(
        akruti * 100 <= akruti_words,
        "{akruti} of {akruti_words} Akruti words"
    );
    assert!(
        shree * 50 <= shree_words,
        "{shree} of {shree_words} Shree-Lipi words"
    );
}

/// Budget words in Kan-Eng that read cleanly in Shree-Lipi 7 too, as ಫು, ಫರಿ and ಬೀ—ಫ.
#[test]
fn kan_eng_words_are_not_taken_for_shree_lipi_7() {
    for (codes, text) in [
        (&[0x24, 0xB6, 0xDC, 0xE1][..], "ಅದು"),
        (&[0x24, 0xB6, 0xDC, 0xC4, 0xDC], "ಅದರ"),
        (&[0xB9, 0xE0, 0xAC, 0xB6, 0xDC], "ನೀಡಿದ"),
    ] {
        let word = decode_windows_1252(codes);
        let read = |layout| to_unicode(&word, layout, &Options::default());
        assert_eq!(best_layout(&word), Layout::KanEng, "{text}");
        assert_eq!(read(Layout::KanEng).text, text);
    }
}

/// Whole lines carry enough text to tell the layouts apart, the Assembly layout's
/// included, whose single words often read cleanly in Nudi too.
#[test]
fn whole_lines_find_their_layout() {
    for (table, layout) in [
        (include_str!("fixtures/nudi.tsv"), Layout::Nudi),
        (include_str!("fixtures/akruti.tsv"), Layout::Akruti),
        (include_str!("fixtures/shree-lipi.tsv"), Layout::ShreeLipi),
        (
            include_str!("fixtures/shree-lipi-7.tsv"),
            Layout::ShreeLipi7,
        ),
        (include_str!("fixtures/nudi-b.tsv"), Layout::NudiB),
        (include_str!("fixtures/kan-eng.tsv"), Layout::KanEng),
    ] {
        for row in table
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let bytes: Vec<u8> = row
                .split('\t')
                .next()
                .unwrap()
                .split_whitespace()
                .map(|h| u8::from_str_radix(h, 16).unwrap())
                .collect();
            let line = decode_windows_1252(&bytes);
            assert_eq!(best_layout(&line), layout, "{line}");
        }
    }
}

/// The corpus was not used to choose the rule.
#[test]
fn corpus_words_find_their_layout() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/nudi-2002.tsv");
    let corpus = std::fs::read_to_string(path).expect(path);
    let (nudi, words) = wrong(&corpus, 3, Layout::Nudi);
    assert!(nudi * 200 <= words, "{nudi} of {words} corpus words");
}

/// `best_layout` as it was before it stopped early: every layout read in full, and
/// the lowest score wins, then the first in `Layout::ALL`.
fn every_layout_in_full(text: &str) -> Layout {
    let score = |layout: Layout| {
        let c = to_unicode(text, layout, &Options::default());
        let latin = c.text.chars().filter(char::is_ascii_alphabetic).count();
        let viramas = c.text.chars().filter(|&ch| ch == '\u{0CCD}').count();
        (c.unknown.len() + c.malformed.len(), latin, viramas)
    };
    Layout::ALL
        .into_iter()
        .min_by_key(|&layout| score(layout))
        .unwrap()
}

/// The legacy and Unicode columns of each benchmark table, with its layout.
fn benchmark_lines() -> Vec<(Layout, Vec<(String, String)>)> {
    let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/nudi-2002.tsv");
    let corpus = std::fs::read_to_string(corpus).expect(corpus);
    [
        (Layout::Nudi, corpus.as_str(), 3),
        (Layout::Nudi, include_str!("fixtures/nudi.tsv"), 0),
        (Layout::Akruti, include_str!("fixtures/akruti.tsv"), 0),
        (
            Layout::ShreeLipi,
            include_str!("fixtures/shree-lipi.tsv"),
            0,
        ),
        (
            Layout::ShreeLipi7,
            include_str!("fixtures/shree-lipi-7.tsv"),
            0,
        ),
        (Layout::NudiB, include_str!("fixtures/nudi-b.tsv"), 0),
        (Layout::KanEng, include_str!("fixtures/kan-eng.tsv"), 0),
    ]
    .into_iter()
    .map(|(layout, table, column)| {
        let rows = table
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|row| {
                let cols: Vec<&str> = row.split('\t').collect();
                let bytes: Vec<u8> = cols[column]
                    .split_whitespace()
                    .map(|h| u8::from_str_radix(h, 16).unwrap())
                    .collect();
                (decode_windows_1252(&bytes), cols[column + 1].to_string())
            })
            .collect();
        (layout, rows)
    })
    .collect()
}

#[test]
fn every_benchmark_line_gets_the_layout_a_full_reading_gives() {
    for (_, rows) in benchmark_lines() {
        for (legacy, unicode) in rows {
            for line in [&legacy, &unicode] {
                assert_eq!(best_layout(line), every_layout_in_full(line), "{line}");
            }
        }
    }
}

/// Texts longer than the sample `best_layout` orders the layouts by.
#[test]
fn long_texts_get_the_layout_a_full_reading_gives() {
    let tables = benchmark_lines();
    let block = |rows: &[(String, String)]| {
        rows.iter()
            .map(|(legacy, _)| legacy.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut texts: Vec<String> = tables.iter().map(|(_, rows)| block(rows)).collect();
    let mut mixed = Vec::new();
    for a in &texts {
        for b in &texts {
            mixed.push(format!("{a}\n{b}"));
        }
    }
    texts.extend(mixed);
    texts.push(tables.iter().map(|(_, rows)| block(rows)).collect());
    texts.push(
        tables
            .iter()
            .flat_map(|(_, rows)| rows.iter().map(|(_, unicode)| unicode.as_str()))
            .collect::<Vec<_>>()
            .join(" "),
    );
    assert!(texts.iter().any(|t| t.len() > 20_000));
    for text in &texts {
        assert_eq!(best_layout(text), every_layout_in_full(text));
    }
}

/// The sample decides only the order layouts are tried in: a text that starts in
/// Nudi and goes on longer in Akruti reads best in Akruti.
#[test]
fn the_start_of_a_text_does_not_decide_its_layout() {
    let tables = benchmark_lines();
    let lines = |layout: Layout| -> String {
        tables
            .iter()
            .filter(|(l, _)| *l == layout)
            .flat_map(|(_, rows)| rows.iter().map(|(legacy, _)| legacy.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let nudi = lines(Layout::Nudi);
    let akruti = lines(Layout::Akruti);
    assert!(nudi.len() > 8192, "{}", nudi.len());
    let text = format!("{nudi}\n{}", akruti.repeat(10));
    assert_eq!(best_layout(&text[..4096]), Layout::Nudi);
    assert_eq!(every_layout_in_full(&text), Layout::Akruti);
    assert_eq!(best_layout(&text), Layout::Akruti);
}

/// Pieces of benchmark lines, Unicode Kannada, raw Windows-1252 bytes and spaces,
/// some repeated to past the sample size.
fn mixed_text() -> impl Strategy<Value = String> {
    let lines: Vec<String> = benchmark_lines()
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().flat_map(|(l, u)| [l, u]))
        .collect();
    let piece = prop_oneof![
        3 => (prop::sample::select(lines), 0.0..1.0f64, 1..40usize).prop_map(|(line, cut, times)| {
            let chars: Vec<char> = line.chars().collect();
            let at = (chars.len() as f64 * cut) as usize;
            chars[at..].iter().collect::<String>().repeat(times)
        }),
        2 => prop::collection::vec(any::<u8>(), 0..32).prop_map(|b| decode_windows_1252(&b)),
        1 => prop::sample::select(vec![" ", "\n", "  ", "0", "2026", "ಕನ್ನಡ "]).prop_map(str::to_string),
    ];
    prop::collection::vec(piece, 0..24).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn any_text_gets_the_layout_a_full_reading_gives(text in mixed_text()) {
        prop_assert_eq!(best_layout(&text), every_layout_in_full(&text));
    }
}
