//! WebAssembly bindings for kannadi-search, so a page can analyze a query with the
//! same analyzer that built its index, and match words typed in Latin letters.

#![forbid(unsafe_code)]

use kannadi_search::Analyzer;
use wasm_bindgen::prelude::*;

/// The search tokens of a text: their keys, and where each word is in the text.
#[wasm_bindgen]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    keys: Vec<String>,
    offsets: Vec<u32>,
}

#[wasm_bindgen]
impl Tokens {
    /// The search key of each token, in order.
    #[wasm_bindgen(getter)]
    pub fn keys(&self) -> Vec<String> {
        self.keys.clone()
    }

    /// The UTF-16 range of each token's word in the text, as `[start0, end0, ...]`.
    #[wasm_bindgen(getter)]
    pub fn offsets(&self) -> Vec<u32> {
        self.offsets.clone()
    }
}

/// The search tokens of `text`. With `stemming` off, a key is the word's spelling
/// key alone. See [`kannadi_search::Analyzer::analyze`].
#[wasm_bindgen]
pub fn analyze(text: &str, stemming: bool) -> Tokens {
    let tokens = Analyzer::new().stemming(stemming).analyze(text);
    let mut units = Utf16Offsets::new(text);
    let mut out = Tokens::default();
    for token in tokens {
        out.offsets.push(units.at(token.offsets.start));
        out.offsets.push(units.at(token.offsets.end));
        out.keys.push(token.text);
    }
    out
}

/// The sound-alike key of a Kannada word at "narrow", "medium" or "broad" level.
/// See [`kannadi::phonetic::key()`].
///
/// # Errors
///
/// Throws if the level is not recognized.
#[wasm_bindgen(js_name = phoneticKey)]
pub fn phonetic_key(word: &str, level: &str) -> Result<String, JsError> {
    Ok(kannadi::phonetic::key(word, level.parse()?))
}

/// The key of a word typed in Latin letters, comparable with [`phonetic_key`] at
/// "medium" or "broad" level. See [`kannadi::phonetic::latin_key()`].
///
/// # Errors
///
/// Throws if the level is not recognized.
#[wasm_bindgen(js_name = latinKey)]
pub fn latin_key(text: &str, level: &str) -> Result<String, JsError> {
    Ok(kannadi::phonetic::latin_key(text, level.parse()?))
}

/// Byte offsets to UTF-16 offsets, for offsets that only grow.
struct Utf16Offsets<'a> {
    text: &'a str,
    byte: usize,
    unit: u32,
}

impl<'a> Utf16Offsets<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            unit: 0,
        }
    }

    fn at(&mut self, byte: usize) -> u32 {
        if byte < self.byte {
            self.byte = 0;
            self.unit = 0;
        }
        for c in self.text[self.byte..byte].chars() {
            self.unit += c.len_utf16() as u32;
        }
        self.byte = byte;
        self.unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_utf16_offsets() {
        let tokens = analyze("ಮರಗಳಲ್ಲಿ 🌳 ಹಕ್ಕಿಗಳಿವೆ", true);
        assert_eq!(tokens.keys(), ["ಮರ", "ಹಕ್ಕಿ"]);
        // The emoji takes 2 UTF-16 units, so the second word starts at 12, not 11.
        assert_eq!(tokens.offsets(), [0, 8, 12, 22]);
    }

    #[test]
    fn stemming_off_keeps_endings() {
        assert_eq!(analyze("ಮರಗಳಲ್ಲಿ", false).keys(), ["ಮರಗಳಲ್ಲಿ"]);
    }

    #[test]
    fn variant_spellings_share_keys() {
        assert_eq!(
            analyze("ಕನ್\u{200C}ನಡದ", true).keys(),
            analyze("ಕನ್ನಡ", true).keys()
        );
    }

    #[test]
    fn latin_matches_kannada_at_medium_level() {
        let kannada = phonetic_key("ನೀರು", "medium").unwrap();
        assert_eq!(latin_key("neeru", "medium").unwrap(), kannada);
    }

    #[test]
    fn offsets_restart_when_they_go_back() {
        let mut units = Utf16Offsets::new("ಅ🌳ಆ");
        assert_eq!(units.at(7), 3);
        assert_eq!(units.at(3), 1);
    }
}
