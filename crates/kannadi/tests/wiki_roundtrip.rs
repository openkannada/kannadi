//! Every word of the Kannada Wikipedia test set in `kannadi-search/eval/data` that a
//! layout writes cleanly reads back unchanged, Nudi writes every Kannada character
//! in them, and every word Nudi has glyphs for reads back as the same text. It is
//! read from the repository at test time.

use kannadi::legacy::{from_unicode, to_unicode, Layout, Options};
use kannadi::numerals::to_ascii_digits;
use unicode_normalization::UnicodeNormalization;

fn words() -> Vec<String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../kannadi-search/eval/data/wiki-docs.tsv"
    );
    let source = std::fs::read_to_string(path).expect(path);
    let words: Vec<String> = source
        .lines()
        .skip(1)
        .filter_map(|row| row.split_once('\t'))
        .flat_map(|(_, text)| text.split_whitespace())
        .map(kannadi::normalize)
        .filter(|w| w.chars().any(kannadi::chars::is_kannada))
        .collect();
    assert!(words.len() > 30_000);
    words
}

fn options() -> Options {
    Options {
        zero_as_anusvara: false,
        ..Options::default()
    }
}

#[test]
fn clean_encodings_of_wikipedia_words_read_back_unchanged() {
    let words = words();
    let options = options();
    for layout in Layout::ALL {
        let mut clean = 0;
        for word in &words {
            let encoded = from_unicode(word, layout);
            if !encoded.is_clean() {
                continue;
            }
            clean += 1;
            let back = to_unicode(&encoded.text, layout, &options).text;
            assert!(
                back == *word || back == to_ascii_digits(word),
                "{layout}: {word:?} reads back as {back:?}"
            );
        }
        assert!(
            clean * 100 > words.len() * 98,
            "{layout}: {clean} of {}",
            words.len()
        );
    }
}

#[test]
fn every_wikipedia_word_nudi_can_draw_reads_back_unchanged() {
    for word in words() {
        let encoded = from_unicode(&word, Layout::Nudi);
        assert!(
            encoded
                .unencodable
                .iter()
                .all(|u| !kannadi::chars::is_kannada(u.character)),
            "{word:?}: {encoded:?}"
        );
        let back: String = to_unicode(&encoded.text, Layout::Nudi, &options())
            .text
            .nfc()
            .collect();
        assert!(
            back == word || back == to_ascii_digits(&word) || !encoded.unencodable.is_empty(),
            "{word:?} reads back as {back:?}: {encoded:?}"
        );
    }
}
