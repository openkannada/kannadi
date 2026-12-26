//! Which fonts in a PDF hold legacy text, judged once all their text is known.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use kannadi::legacy::{
    best_layout, draws_kannada_digits, is_legacy_font, to_unicode, windows_1252_byte, Layout,
    Options,
};
use lopdf::{Dictionary, Document, Object};

use super::cmap::CMap;
use super::truetype;
use super::widths::Widths;
use super::{resolve, FontLayout, FontProblem, LIMIT};

/// Which reading of a font's strings holds its legacy codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The string bytes themselves, or the encoding's reading of them.
    Raw,
    /// The font's ToUnicode map, for subsets whose codes were renumbered.
    Mapped,
    /// The ToUnicode map of the CID copy Acrobat makes of a WinAnsi font for the
    /// glyphs WinAnsi cannot show, read back by [`from_acrobat_copy`].
    AcrobatCopy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Legacy(Source),
    Other,
    /// Legacy text that does not convert, for the reason given.
    Unreadable(FontProblem),
}

#[derive(Debug)]
pub struct Font {
    pub name: String,
    /// The layout the font's name gives, if it is a legacy font.
    named: Option<Layout>,
    /// Named as a legacy font with no table, such as Shree-Kan-0850.
    no_table: bool,
    /// The layout its text is read in: the named one, or the one its text fits.
    read_as: Layout,
    /// The font maps codes with its own glyph list and no ToUnicode map.
    custom_codes: bool,
    /// A Type0 font, as the copies Acrobat makes are.
    cid: bool,
    pub kannada_digits: bool,
    /// The raw reading of all text shown in the font.
    text: String,
    /// The ToUnicode reading, for a font named as legacy that has a map.
    mapped: String,
    pub verdict: Verdict,
}

impl Font {
    pub fn layout(&self) -> Layout {
        self.read_as
    }

    pub fn is_named_legacy(&self) -> bool {
        self.named.is_some()
    }
}

#[derive(Debug, Default)]
pub struct Fonts {
    pub fonts: Vec<Font>,
    /// By [`font_key`]: copies of 1 font on many pages pool their text, and
    /// different fonts that share a name stay apart.
    by_key: HashMap<(String, u64), usize>,
    /// By the address of the font's dictionary, which lives as long as the PDF.
    widths: HashMap<usize, Rc<Widths>>,
    /// By the address of the font's dictionary.
    cmaps: HashMap<usize, Option<Rc<CMap>>>,
}

impl Fonts {
    pub fn index(&mut self, doc: &Document, dict: &Dictionary, layout: FontLayout) -> usize {
        let key = font_key(doc, dict);
        if let Some(&i) = self.by_key.get(&key) {
            return i;
        }
        let name = key.0.clone();
        let plain = plain_name(&name);
        let named = layout(plain);
        let custom_codes = dict.get(b"ToUnicode").is_err() && has_differences(doc, dict);
        self.fonts.push(Font {
            named,
            read_as: named.unwrap_or(Layout::Nudi),
            custom_codes,
            cid: dict
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|s| s == b"Type0"),
            no_table: named.is_none() && is_legacy_font(plain),
            kannada_digits: draws_kannada_digits(plain),
            name,
            text: String::new(),
            mapped: String::new(),
            verdict: Verdict::Other,
        });
        self.by_key.insert(key, self.fonts.len() - 1);
        self.fonts.len() - 1
    }

    pub fn is_named_legacy(&self, index: usize) -> bool {
        self.fonts[index].is_named_legacy()
    }

    pub fn widths(&mut self, doc: &Document, dict: &Dictionary) -> Rc<Widths> {
        let key = std::ptr::from_ref(dict) as usize;
        Rc::clone(
            self.widths
                .entry(key)
                .or_insert_with(|| Rc::new(Widths::of(doc, dict))),
        )
    }

    /// The ToUnicode map of font `index`, read once per document. For a font named
    /// as legacy, the code [`CMap::restore_af`] finds is read as AF, and glyphs the
    /// map gives at the wrong code are put right by [`trust_font_file`].
    pub fn cmap(&mut self, doc: &Document, dict: &Dictionary, index: usize) -> Option<Rc<CMap>> {
        let key = std::ptr::from_ref(dict) as usize;
        if let Some(cmap) = self.cmaps.get(&key) {
            return cmap.clone();
        }
        let named = self.fonts[index].is_named_legacy();
        let drawn = if named {
            self.widths(doc, dict).drawn()
        } else {
            Vec::new()
        };
        let cmap = (|| {
            let stream = resolve(doc, dict.get(b"ToUnicode").ok()?)?
                .as_stream()
                .ok()?;
            let bytes = stream.decompressed_content_with_limit(LIMIT).ok()?;
            let mut cmap = CMap::parse(&bytes);
            cmap.restore_af(&drawn);
            if named {
                trust_font_file(&mut cmap, &truetype::legacy_codes(doc, dict));
            }
            Some(Rc::new(cmap)).filter(|m| !m.is_empty())
        })();
        self.cmaps.insert(key, cmap.clone());
        cmap
    }

    pub fn add_text(&mut self, index: usize, raw: &str, mapped: Option<&str>) {
        let font = &mut self.fonts[index];
        font.text.push_str(raw);
        if let Some(text) = mapped {
            font.mapped.push_str(text);
        }
    }

    /// Decides which fonts hold legacy text, once all their text is known.
    pub fn decide(&mut self) {
        for font in &mut self.fonts {
            let layout = font.layout();
            let raw_text = if font.is_named_legacy() {
                from_map(&font.text)
            } else {
                Cow::Borrowed(font.text.as_str())
            };
            let raw = Judgment::of(&raw_text, layout);
            let renumbered = looks_renumbered(&font.text);
            font.verdict = if font.no_table && looks_legacy(&font.text) {
                Verdict::Unreadable(FontProblem::NoTable)
            } else if font.named.is_some() && font.cid && is_acrobat_copy(&font.mapped) {
                Verdict::Legacy(Source::AcrobatCopy)
            } else if font.named.is_some() {
                let mapped_text = from_map(&font.mapped);
                let mapped = Judgment::of(&mapped_text, layout);
                // Short text: the map wins when only its reading looks like legacy codes.
                let mapped_usable = mapped.clean()
                    || (mapped.short()
                        && mapped.flawless()
                        && looks_legacy(&mapped_text)
                        && !looks_legacy(&raw_text));
                // Akruti draws letters at codes renumbered text uses for symbols, so
                // short text that reads with no problems is taken as it is.
                let raw_usable = raw.short()
                    && (raw.flawless() || !(renumbered || only_control_codes(&font.text)));
                if raw.clean() || (raw_usable && !mapped_usable) {
                    Verdict::Legacy(Source::Raw)
                } else if mapped_usable {
                    Verdict::Legacy(Source::Mapped)
                } else {
                    Verdict::Unreadable(FontProblem::Renumbered)
                }
            } else if looks_legacy(&font.text) {
                let best = best_layout(&font.text);
                let judged = Judgment::of(&font.text, best);
                // A layout that draws Latin at the ASCII codes has Kannada at most of
                // the others, so almost any short Latin-1 snippet reads in it with no
                // problems; such a snippet is not taken as that layout.
                let short_usable = judged.short() && judged.flawless() && !best.draws_latin();
                if judged.clean() || short_usable {
                    font.read_as = best;
                    Verdict::Legacy(Source::Raw)
                } else if raw.short() {
                    Verdict::Other
                } else {
                    Verdict::Unreadable(FontProblem::OtherLayout)
                }
            } else if font.custom_codes && renumbered {
                Verdict::Unreadable(FontProblem::RenumberedSubset)
            } else {
                Verdict::Other
            };
        }
    }

    pub fn skipped(&self) -> impl Iterator<Item = (&str, FontProblem)> {
        self.fonts.iter().filter_map(|f| match f.verdict {
            Verdict::Unreadable(reason) => Some((f.name.as_str(), reason)),
            _ => None,
        })
    }
}

/// Reads each glyph that `cmap` and the font file's `codes` give at different legacy
/// codes at the font file's. Word 2010 writes 1 range over a gap in the font's codes:
/// its maps of SHREE-KAN7-0850 give the 6 glyphs from ನ at AE to ್ಪ at B3 as AC to B1.
///
/// Glyphs the map gives as other text are left alone, and so is a map that disagrees
/// with the font file on half its glyphs or more: that file has a numbering of its own.
fn trust_font_file(cmap: &mut CMap, codes: &HashMap<u16, Vec<char>>) {
    let mut agree = 0;
    let mut wrong = Vec::new();
    for (glyph, codes) in codes {
        let glyph = glyph.to_be_bytes();
        let Some(c) = cmap.get(&glyph).and_then(legacy_code) else {
            continue;
        };
        if codes.contains(&c) {
            agree += 1;
        } else {
            wrong.push((glyph, codes[0]));
        }
    }
    if wrong.len() < agree {
        for (glyph, code) in wrong {
            cmap.replace(&glyph, code);
        }
    }
}

/// The legacy code a map gives, if it gives 1 and nothing else.
fn legacy_code(mapped: &str) -> Option<char> {
    let mut chars = mapped.chars();
    let c = chars.next().filter(|_| chars.next().is_none())?;
    windows_1252_byte(c).map(|_| c)
}

/// Whether a simple font's encoding has a `Differences` list.
fn has_differences(doc: &Document, dict: &Dictionary) -> bool {
    dict.get(b"Encoding")
        .ok()
        .and_then(|e| resolve(doc, e))
        .and_then(|e| e.as_dict().ok())
        .is_some_and(|d| d.get(b"Differences").is_ok())
}

/// A font's name and a fingerprint of how it maps codes: its type, its encoding
/// and its ToUnicode map.
fn font_key(doc: &Document, dict: &Dictionary) -> (String, u64) {
    use std::hash::{Hash, Hasher};
    let name = dict
        .get(b"BaseFont")
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n).to_string())
        .unwrap_or_default();
    let entry = |key: &[u8]| dict.get(key).ok().and_then(|o| resolve(doc, o));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for key in [&b"Subtype"[..], b"Encoding", b"FontDescriptor"] {
        format!("{:?}", entry(key)).hash(&mut hasher);
    }
    if let Some(Object::Stream(s)) = entry(b"ToUnicode") {
        s.content.hash(&mut hasher);
    }
    (name, hasher.finish())
}

/// The font name without a subset tag (`ABCDEF+`) or a style suffix (`,Bold`).
pub fn plain_name(name: &str) -> &str {
    let name = match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => rest,
        _ => name,
    };
    name.split(',').next().unwrap_or(name)
}

/// How a font's text converts in a layout.
struct Judgment {
    syllables: usize,
    problems: usize,
}

impl Judgment {
    fn of(text: &str, layout: Layout) -> Self {
        let converted = to_unicode(text, layout, &Options::default());
        Judgment {
            syllables: kannadi::count_aksharas(&converted.text),
            problems: converted.unknown.len() + converted.malformed.len(),
        }
    }

    /// Fewer than 10 syllables: too little text to judge by its problem rate.
    fn short(&self) -> bool {
        self.syllables < 10
    }

    /// At least 10 syllables, with problems in at most 1 in 10.
    fn clean(&self) -> bool {
        !self.short() && self.problems * 10 <= self.syllables
    }

    /// Some syllables and no problems.
    fn flawless(&self) -> bool {
        self.syllables > 0 && self.problems == 0
    }
}

/// Whether text reads as symbols, as when a font's codes were renumbered from `!`:
/// at least 1 in 7 of its letters and symbols are symbols that prose, numbers,
/// web addresses and form blanks rarely use. A run of 1 symbol counts once.
pub fn looks_renumbered(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let mut symbols = 0;
    let mut last = None;
    for c in text.chars() {
        if "!\"#$%&+<=>?[\\]^`{|}~".contains(c) && last != Some(c) {
            symbols += 1;
        }
        last = Some(c);
    }
    letters >= 10 && symbols * 7 >= letters + symbols
}

/// The legacy code behind a character of an Acrobat copy's map. Acrobat moves the
/// glyphs at codes Windows-1252 leaves undefined, at AD and at B5 into the copy;
/// its map gives the undefined codes back as themselves, AD as U+2212 and B5 as
/// U+03BC, as seen in Kan-Eng, Akruti and Nudi B-Akshara budget papers.
fn acrobat_code(c: char) -> Option<char> {
    match c {
        '\u{81}' | '\u{8D}' | '\u{8F}' | '\u{90}' | '\u{9D}' => Some(c),
        '\u{2212}' => Some('\u{AD}'),
        _ => alias_code(c),
    }
}

/// The legacy code behind a character a map gives for a glyph name with 2 code
/// points: `mu` is U+00B5 or U+03BC, and `macron` U+00AF or U+02C9. Maps of Nudi
/// fonts give ಷ at B5 as U+03BC and ಲ at AF as U+02C9.
fn alias_code(c: char) -> Option<char> {
    match c {
        '\u{3BC}' => Some('\u{B5}'),
        '\u{2C9}' => Some('\u{AF}'),
        _ => None,
    }
}

/// The legacy codes of a legacy font's text, with [`alias_code`] applied.
pub fn from_map(text: &str) -> Cow<'_, str> {
    if text.chars().any(|c| alias_code(c).is_some()) {
        Cow::Owned(text.chars().map(|c| alias_code(c).unwrap_or(c)).collect())
    } else {
        Cow::Borrowed(text)
    }
}

fn is_acrobat_copy(text: &str) -> bool {
    text.chars().any(|c| !c.is_whitespace())
        && text
            .chars()
            .all(|c| c.is_whitespace() || acrobat_code(c).is_some())
}

/// The legacy codes of text read through an Acrobat copy's map.
pub fn from_acrobat_copy(text: &str) -> String {
    text.chars().map(|c| acrobat_code(c).unwrap_or(c)).collect()
}

/// Whether all visible characters are control codes, as in a legacy font renumbered
/// from 1, since no legacy layout has a glyph below 0x20. Ghostscript 9.24 subsets
/// keep most codes and move a few glyphs below 0x20, so text with only some
/// control codes does not count.
fn only_control_codes(text: &str) -> bool {
    let mut visible = text.chars().filter(|c| !c.is_whitespace()).peekable();
    visible.peek().is_some() && visible.all(|c| c.is_ascii_control())
}

/// Whether at least 3 in 10 visible characters are Windows-1252 characters above
/// ASCII, as in legacy Kannada and rarely in other text.
pub fn looks_legacy(text: &str) -> bool {
    let visible: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let high = visible
        .iter()
        .filter(|&&c| !c.is_ascii() && windows_1252_byte(c).is_some())
        .count();
    visible.len() >= 4 && high * 10 >= visible.len() * 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renumbered_text_is_told_from_forms_addresses_and_code() {
        assert!(looks_renumbered(
            "!\"! #$$ %&%&%& )*+,-*!*.*! /-01&-01& KLMC'KLMC' WXYZQUQV[R\\Q]"
        ));
        for text in [
            "www.advgen.kar.nic.in 560 001. 16000-400-17200 85/2015-16, 09.07.2015",
            "Sultan & Another Vs. U.P. Public Service Commission (C) No. 2/2024",
            "Name: ______________ Address: ____ Date: ____",
            "Contact info@kar.nic.in for forms #12 and the annexure",
        ] {
            assert!(!looks_renumbered(text), "{text}");
        }
    }

    #[test]
    fn only_text_made_of_control_codes_counts_as_renumbered_from_1() {
        assert!(only_control_codes("\u{1}\u{2}\u{3}\u{4}\u{5}\t\n \u{1}"));
        for text in ["\u{0}¸ÀAeÉ\u{1} 4.00", "Name:\tRamesh\r\n", " \n", ""] {
            assert!(!only_control_codes(text), "{text:?}");
        }
    }

    #[test]
    fn names_lose_their_subset_tag_and_style() {
        assert_eq!(plain_name("ABCDEF+Nudi 04 k,Bold"), "Nudi 04 k");
        assert_eq!(plain_name("CIDFont+F1"), "CIDFont+F1");
    }

    #[test]
    fn short_legacy_text_counts() {
        assert!(looks_legacy("¨sÁUÀ"));
        assert!(!looks_legacy("José Müller"));
    }
}
