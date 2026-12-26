//! WebAssembly bindings for [`kannadi`], used by the editor page in `web/`.
//!
//! Offsets and ranges are in UTF-16 code units, the unit JavaScript strings use,
//! so they work with `String.prototype.slice` and `setSelectionRange` as given.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod fix;
#[cfg(feature = "pdf")]
mod pdf;

#[cfg(feature = "pdf")]
pub use pdf::read_pdf;

use kannadi::legacy;
use kannadi::Scheme;
use wasm_bindgen::prelude::*;

/// Settings for [`to_unicode`] and [`nudi_to_unicode`]. The defaults match
/// [`legacy::Options`].
#[wasm_bindgen(js_name = NudiOptions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NudiOptions {
    /// Write digits as Kannada digits, for text set in the `k` variants of the Nudi fonts.
    #[wasm_bindgen(js_name = kannadaDigits)]
    pub kannada_digits: bool,
    /// Turn a zero typed in place of an anusvara into ಂ (U+0C82).
    #[wasm_bindgen(js_name = zeroAsAnusvara)]
    pub zero_as_anusvara: bool,
}

#[wasm_bindgen(js_class = NudiOptions)]
impl NudiOptions {
    /// The default settings.
    #[wasm_bindgen(constructor)]
    pub fn new() -> NudiOptions {
        legacy::Options::default().into()
    }
}

impl Default for NudiOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl From<legacy::Options> for NudiOptions {
    fn from(o: legacy::Options) -> Self {
        NudiOptions {
            kannada_digits: o.kannada_digits,
            zero_as_anusvara: o.zero_as_anusvara,
        }
    }
}

impl From<NudiOptions> for legacy::Options {
    fn from(o: NudiOptions) -> Self {
        legacy::Options {
            kannada_digits: o.kannada_digits,
            zero_as_anusvara: o.zero_as_anusvara,
        }
    }
}

/// The result of [`nudi_to_unicode`]. The reports are flat arrays, so a large
/// input crosses into JavaScript as 2 typed arrays.
#[wasm_bindgen]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    text: String,
    unknown: Vec<u32>,
    unknown_in_text: Vec<u32>,
    malformed: Vec<u32>,
}

#[wasm_bindgen]
impl Conversion {
    /// The Unicode text. Unknown glyphs are kept as they were, apart from a stray
    /// mahaprana stroke, which is left out.
    #[wasm_bindgen(getter)]
    pub fn text(&self) -> String {
        self.text.clone()
    }

    /// Offsets in the input of glyphs the converter could not place, ascending.
    #[wasm_bindgen(getter)]
    pub fn unknown(&self) -> Vec<u32> {
        self.unknown.clone()
    }

    /// Offsets in the output text of the unknown glyphs the converter kept, in the
    /// order of [`Conversion::unknown`]. A stray mahaprana stroke is left out of
    /// the text, so it has no offset here.
    #[wasm_bindgen(getter, js_name = unknownInText)]
    pub fn unknown_in_text(&self) -> Vec<u32> {
        self.unknown_in_text.clone()
    }

    /// Ranges of the output text that are not valid syllables, as
    /// `[start0, end0, start1, end1, ...]`, ascending.
    #[wasm_bindgen(getter)]
    pub fn malformed(&self) -> Vec<u32> {
        self.malformed.clone()
    }

    /// True if every glyph was converted and every syllable is well formed.
    #[wasm_bindgen(getter, js_name = isClean)]
    pub fn is_clean(&self) -> bool {
        self.unknown.is_empty() && self.malformed.is_empty()
    }
}

/// Converts text typed in a Nudi or Baraha ANSI font to Unicode Kannada.
/// See [`legacy::nudi_to_unicode`].
#[wasm_bindgen(js_name = nudiToUnicode)]
pub fn nudi_to_unicode(text: &str, options: &NudiOptions) -> Conversion {
    convert(text, legacy::Layout::Nudi, options)
}

/// Converts text typed in a legacy font with the layout named `layout`, such as
/// `"nudi"`, `"nudi-b"`, `"kan-eng"`, `"akruti"`, `"shree-lipi"` or `"shree-lipi-7"`, to Unicode Kannada. See [`legacy::to_unicode`].
#[wasm_bindgen(js_name = toUnicode)]
pub fn to_unicode(text: &str, layout: &str, options: &NudiOptions) -> Result<Conversion, JsError> {
    Ok(convert(text, layout.parse()?, options))
}

/// The name of the layout of the font named `name`, such as `"nudi"` for BRH
/// Kannada, or `undefined` for a font with no table. See [`legacy::font_layout`].
#[wasm_bindgen(js_name = fontLayout)]
pub fn font_layout(name: &str) -> Option<String> {
    legacy::font_layout(name).map(|l| l.name().to_string())
}

/// True for a font that stores Kannada as glyph codes, with or without a table.
/// See [`legacy::is_legacy_font`].
#[wasm_bindgen(js_name = isLegacyFont)]
pub fn is_legacy_font(name: &str) -> bool {
    legacy::is_legacy_font(name)
}

/// True for a font that draws Kannada digits at the ASCII digit codes. See
/// [`legacy::draws_kannada_digits`].
#[wasm_bindgen(js_name = drawsKannadaDigits)]
pub fn draws_kannada_digits(name: &str) -> bool {
    legacy::draws_kannada_digits(name)
}

/// The name of the layout `text` reads best in. See [`legacy::best_layout`].
#[wasm_bindgen(js_name = bestLayout)]
pub fn best_layout(text: &str) -> String {
    legacy::best_layout(text).name().to_string()
}

/// True if `text` is already Unicode Kannada and needs no conversion from
/// `layout`. See [`legacy::is_unicode`].
#[wasm_bindgen(js_name = isUnicode)]
pub fn is_unicode(text: &str, layout: &str) -> Result<bool, JsError> {
    Ok(legacy::is_unicode(text, layout.parse()?))
}

/// Offsets in legacy `text` where a syllable or other character starts, ascending.
/// Text cut only there converts piece by piece the same way as whole, which keeps a
/// syllable together when it is drawn in 2 elements. See [`legacy::syllable_starts`].
#[wasm_bindgen(js_name = syllableStarts)]
pub fn syllable_starts(text: &str, layout: &str) -> Result<Vec<u32>, JsError> {
    let mut cursor = Utf16Cursor::new(text);
    Ok(legacy::syllable_starts(text, layout.parse()?)
        .into_iter()
        .map(|start| cursor.at(start))
        .collect())
}

fn convert(text: &str, layout: legacy::Layout, options: &NudiOptions) -> Conversion {
    let converted = legacy::to_unicode(text, layout, &(*options).into());

    let mut input = Utf16Cursor::new(text);
    let unknown = converted
        .unknown
        .iter()
        .map(|u| input.at(u.offset))
        .collect();

    let mut output = Utf16Cursor::new(&converted.text);
    let mut from = 0;
    let unknown_in_text = converted
        .unknown
        .iter()
        .filter_map(|u| {
            let at = from + converted.text[from..].find(u.glyph)?;
            from = at + u.glyph.len_utf8();
            Some(output.at(at))
        })
        .collect();

    let mut output = Utf16Cursor::new(&converted.text);
    let malformed = converted
        .malformed
        .iter()
        .flat_map(|r| [output.at(r.start), output.at(r.end)])
        .collect();

    Conversion {
        text: converted.text,
        unknown,
        unknown_in_text,
        malformed,
    }
}

/// Ranges of `text` that are not well-formed aksharas, as
/// `[start0, end0, start1, end1, ...]`, ascending. See
/// [`kannadi::Akshara::is_well_formed`].
#[wasm_bindgen]
pub fn malformed(text: &str) -> Vec<u32> {
    let mut cursor = Utf16Cursor::new(text);
    let mut out = Vec::new();
    let mut pos = 0;
    for a in kannadi::aksharas(text) {
        if !a.is_well_formed() {
            out.push(cursor.at(pos));
            out.push(cursor.at(pos + a.text.len()));
        }
        pos += a.text.len();
    }
    out
}

/// A repair for a malformed akshara: replace `start..end` with `replacement`.
#[wasm_bindgen]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// First code unit to replace.
    pub start: u32,
    /// Code unit after the last one to replace.
    pub end: u32,
    replacement: String,
    kind: &'static str,
}

#[wasm_bindgen]
impl Fix {
    /// The text to put in place of the range.
    #[wasm_bindgen(getter)]
    pub fn replacement(&self) -> String {
        self.replacement.clone()
    }

    /// `normalize`, `join`, `remove`, `keep-first` or `keep-last`.
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.kind.to_string()
    }
}

/// Up to 4 checked repairs for the malformed akshara at `start..end`, most
/// likely first. Empty when the range is not exactly 1 malformed akshara.
#[wasm_bindgen]
pub fn fixes(text: &str, start: u32, end: u32) -> Vec<Fix> {
    let (Some(start), Some(end)) = (byte_offset(text, start), byte_offset(text, end)) else {
        return Vec::new();
    };
    if start > end {
        return Vec::new();
    }
    fix::fixes(text, start..end)
        .into_iter()
        .map(|f| {
            let mut cursor = Utf16Cursor::new(text);
            Fix {
                start: cursor.at(f.range.start),
                end: cursor.at(f.range.end),
                replacement: f.replacement,
                kind: f.kind.name(),
            }
        })
        .collect()
}

/// A likely typing mistake in well-formed text: replace `start..end` with
/// `replacement`. See [`kannadi::typos::find`].
#[wasm_bindgen]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typo {
    /// First code unit to replace.
    pub start: u32,
    /// Code unit after the last one to replace.
    pub end: u32,
    replacement: &'static str,
    rule: &'static str,
}

#[wasm_bindgen]
impl Typo {
    /// The likely intended spelling.
    #[wasm_bindgen(getter)]
    pub fn replacement(&self) -> String {
        self.replacement.to_string()
    }

    /// The rule that found it, such as `ra-vocalic-r`.
    #[wasm_bindgen(getter)]
    pub fn rule(&self) -> String {
        self.rule.to_string()
    }
}

/// Likely typing mistakes in `text`, in text order, with UTF-16 offsets.
#[wasm_bindgen]
pub fn typos(text: &str) -> Vec<Typo> {
    let mut cursor = Utf16Cursor::new(text);
    kannadi::typos::find(text)
        .into_iter()
        .map(|t| Typo {
            start: cursor.at(t.range.start),
            end: cursor.at(t.range.end),
            replacement: t.replacement,
            rule: t.rule.name(),
        })
        .collect()
}

/// Counts vowel and consonant aksharas. See [`kannadi::count_aksharas`].
#[wasm_bindgen(js_name = countAksharas)]
pub fn count_aksharas(text: &str) -> u32 {
    u32::try_from(kannadi::count_aksharas(text)).unwrap_or(u32::MAX)
}

/// Maps Old Kannada letters to modern ones. See [`kannadi::modernize()`].
#[wasm_bindgen]
pub fn modernize(text: &str) -> String {
    kannadi::modernize(text)
}

/// The byte offset of UTF-16 offset `unit`, if it falls on a char boundary.
fn byte_offset(text: &str, unit: u32) -> Option<usize> {
    let unit = usize::try_from(unit).ok()?;
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units == unit {
            return Some(byte);
        }
        if units > unit {
            return None;
        }
        units += c.len_utf16();
    }
    (units == unit).then_some(text.len())
}

/// The result of [`unicode_to_nudi`].
#[wasm_bindgen]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoding {
    text: String,
    unencodable: Vec<u32>,
    malformed: Vec<u32>,
}

#[wasm_bindgen]
impl Encoding {
    /// The glyph codes as Windows-1252 characters. Characters that could not be
    /// encoded are kept as they were.
    #[wasm_bindgen(getter)]
    pub fn text(&self) -> String {
        self.text.clone()
    }

    /// Offsets in the input of characters with no glyph in the layout, ascending.
    #[wasm_bindgen(getter)]
    pub fn unencodable(&self) -> Vec<u32> {
        self.unencodable.clone()
    }

    /// Ranges of the input that are not valid aksharas, as `[start0, end0, ...]`.
    #[wasm_bindgen(getter)]
    pub fn malformed(&self) -> Vec<u32> {
        self.malformed.clone()
    }
}

/// Converts Unicode Kannada to Nudi and Baraha ANSI glyph codes.
/// See [`legacy::unicode_to_nudi`].
#[wasm_bindgen(js_name = unicodeToNudi)]
pub fn unicode_to_nudi(text: &str) -> Encoding {
    let encoded = legacy::unicode_to_nudi(text);
    let mut input = Utf16Cursor::new(text);
    let unencodable = encoded
        .unencodable
        .iter()
        .map(|u| input.at(u.offset))
        .collect();
    let mut input = Utf16Cursor::new(text);
    let malformed = encoded
        .malformed
        .iter()
        .flat_map(|r| [input.at(r.start), input.at(r.end)])
        .collect();
    Encoding {
        text: encoded.text,
        unencodable,
        malformed,
    }
}

/// Encodes text as Windows-1252 bytes, for a legacy text file. A character with
/// no Windows-1252 byte becomes `?`.
#[wasm_bindgen(js_name = encodeWindows1252)]
pub fn encode_windows_1252(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| legacy::windows_1252_byte(c).unwrap_or(b'?'))
        .collect()
}

/// Decodes the bytes of a legacy text file. See [`legacy::decode_windows_1252`].
#[wasm_bindgen(js_name = decodeWindows1252)]
pub fn decode_windows_1252(bytes: &[u8]) -> String {
    legacy::decode_windows_1252(bytes)
}

/// The text of a file as segments in reading order with `\n` between lines. A
/// segment is legacy glyph codes to convert in its layout, or text to keep as it
/// is. From [`read_word`], a Word 97 to 2003 `.doc` or RTF file gives 1 line per
/// paragraph and an empty line between stories. From `readPdf`, with the `pdf`
/// feature, a PDF gives the lines its pages draw, with an empty line between
/// paragraphs and between pages, and lists what it left out.
#[wasm_bindgen]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordText {
    texts: Vec<String>,
    layouts: Vec<String>,
    digits: Vec<u8>,
    fonts: Vec<String>,
    parts: Vec<&'static str>,
    problem_pages: Vec<u32>,
    skipped_fonts: Vec<String>,
    unreadable: u32,
}

#[wasm_bindgen]
impl WordText {
    /// The text of each segment.
    #[wasm_bindgen(getter)]
    pub fn texts(&self) -> Vec<String> {
        self.texts.clone()
    }

    /// The layout of each segment, such as `"nudi"`, or `""` for text to keep.
    /// Text in a legacy font with no table is kept as it is, so it can be
    /// converted by hand.
    #[wasm_bindgen(getter)]
    pub fn layouts(&self) -> Vec<String> {
        self.layouts.clone()
    }

    /// 1 for each segment set in a font that draws Kannada digits at the ASCII
    /// digit codes, such as Nudi 04 k, and 0 for the others.
    #[wasm_bindgen(getter, js_name = kannadaDigits)]
    pub fn kannada_digits(&self) -> Vec<u8> {
        self.digits.clone()
    }

    /// The font of each segment to keep in a Word file, as the file names it, so
    /// a font that could not be read can be named. `""` for a segment with a
    /// layout, for text with no font of its own or typed as Unicode in a legacy
    /// font, and in PDFs.
    #[wasm_bindgen(getter)]
    pub fn fonts(&self) -> Vec<String> {
        self.fonts.clone()
    }

    /// The part of the Word file each segment is from, so a header or footer can be
    /// shown as one: `"body"`, `"footnotes"`, `"header"`, `"footer"`, `"comments"`,
    /// `"endnotes"`, `"text boxes"` or `"header text boxes"`. `"note separators"` is
    /// text typed where Word draws the line above notes, and `"headers and footers"`
    /// is for a file that does not say where each one starts. `""` for the empty
    /// line between 2 parts, and in PDFs.
    #[wasm_bindgen(getter)]
    pub fn parts(&self) -> Vec<String> {
        self.parts.iter().map(|&name| name.to_string()).collect()
    }

    /// The numbers of PDF pages, from 1, with text that could not be read: the
    /// page itself, or strings in a font it does not define. Empty for Word files.
    #[wasm_bindgen(getter, js_name = problemPages)]
    pub fn problem_pages(&self) -> Vec<u32> {
        self.problem_pages.clone()
    }

    /// The names of PDF fonts whose text was left out because it cannot be
    /// converted. Empty for Word files.
    #[wasm_bindgen(getter, js_name = skippedFonts)]
    pub fn skipped_fonts(&self) -> Vec<String> {
        self.skipped_fonts.clone()
    }

    /// How many PDF glyphs have no Unicode text; each is U+FFFD in the
    /// segments. 0 for Word files.
    #[wasm_bindgen(getter, js_name = unreadableGlyphs)]
    pub fn unreadable_glyphs(&self) -> u32 {
        self.unreadable
    }
}

impl WordText {
    fn push(
        &mut self,
        text: &str,
        layout: Option<legacy::Layout>,
        digits: bool,
        font: &str,
        part: &'static str,
    ) {
        let layout = layout.map_or("", |l| l.name());
        let digits = u8::from(digits);
        match (
            self.texts.last_mut(),
            self.layouts.last(),
            self.digits.last(),
            self.fonts.last(),
            self.parts.last(),
        ) {
            (Some(last), Some(l), Some(&d), Some(f), Some(&p))
                if l == layout && d == digits && f == font && p == part =>
            {
                last.push_str(text)
            }
            _ => {
                self.texts.push(text.to_string());
                self.layouts.push(layout.to_string());
                self.digits.push(digits);
                self.fonts.push(font.to_string());
                self.parts.push(part);
            }
        }
    }

    /// Adds `part` of a line in the story `story`.
    fn push_part(
        &mut self,
        part: &kannadi_flow::Part,
        fonts: &[kannadi_flow::Font],
        story: &'static str,
    ) {
        let name = |font: Option<usize>| {
            font.and_then(|f| fonts.get(f))
                .map_or("", |f| f.name.as_str())
        };
        match part {
            kannadi_flow::Part::Legacy {
                codes,
                layout,
                kannada_digits,
            } => self.push(codes, Some(*layout), *kannada_digits, "", story),
            kannadi_flow::Part::Text { font, text, .. } => {
                self.push(text, None, false, name(*font), story)
            }
            kannadi_flow::Part::NoTable { font, text } => {
                self.push(text, None, false, name(Some(*font)), story)
            }
        }
    }
}

impl From<&kannadi_flow::Document> for WordText {
    fn from(doc: &kannadi_flow::Document) -> Self {
        let mut out = WordText::default();
        for (i, (story, lines)) in doc.story_lines(legacy::font_layout).enumerate() {
            if i > 0 {
                out.push("\n\n", None, false, "", "");
            }
            for (j, line) in lines.iter().enumerate() {
                if j > 0 {
                    out.push("\n", None, false, "", story);
                }
                line.iter()
                    .for_each(|part| out.push_part(part, &doc.fonts, story));
            }
        }
        out
    }
}

/// Reads a Word 97 to 2003 `.doc` or RTF file, told apart by its first bytes,
/// for its text and the layout of each run's font. See [`kannadi_flow::read`].
///
/// # Errors
///
/// Throws for a file that is neither, a Word 6 or 95 file, a password-protected
/// file, or one too damaged to read.
#[wasm_bindgen(js_name = readWord)]
pub fn read_word(bytes: &[u8]) -> Result<WordText, JsError> {
    kannadi_flow::read(bytes)
        .map(|doc| WordText::from(&doc))
        .map_err(|e| JsError::new(&format!("{e:#}")))
}

/// Converts `text` between `kannada`, `iso15919`, `iast` and `baraha`.
/// See [`kannadi::transliterate()`].
///
/// # Errors
///
/// Throws if a scheme name is not recognized.
#[wasm_bindgen]
pub fn transliterate(text: &str, from: &str, to: &str) -> Result<String, JsError> {
    let from: Scheme = from.parse()?;
    let to: Scheme = to.parse()?;
    Ok(kannadi::transliterate(text, from, to))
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
/// "medium" or "broad" level; "narrow" gives the medium key. See
/// [`kannadi::phonetic::latin_key()`].
///
/// # Errors
///
/// Throws if the level is not recognized.
#[wasm_bindgen(js_name = latinKey)]
pub fn latin_key(text: &str, level: &str) -> Result<String, JsError> {
    Ok(kannadi::phonetic::latin_key(text, level.parse()?))
}

/// Makes equal-looking Kannada text compare equal. See [`kannadi::normalize()`].
#[wasm_bindgen]
pub fn normalize(text: &str) -> String {
    kannadi::normalize(text)
}

/// Normalizes text to a form of the profile: "canonical", "legacy" or "search".
/// The legacy form also mends text typed or converted with old habits, such as ೦
/// for ಂ. See [`kannadi::normalize::normalize_as()`].
///
/// # Errors
///
/// Throws if the form is not recognized.
#[wasm_bindgen(js_name = normalizeAs)]
pub fn normalize_as(text: &str, form: &str) -> Result<String, JsError> {
    let form = kannadi::normalize::Form::from_name(form)
        .ok_or_else(|| JsError::new(&format!("unknown normalization form {form:?}")))?;
    Ok(kannadi::normalize::normalize_as(text, form))
}

/// Splits text into aksharas and other segments. See [`kannadi::aksharas()`].
#[wasm_bindgen]
pub fn aksharas(text: &str) -> Vec<String> {
    kannadi::aksharas(text)
        .map(|a| a.text.to_string())
        .collect()
}

/// Maps byte offsets in a string to UTF-16 offsets. Ascending queries cost
/// 1 pass over the string in total.
struct Utf16Cursor<'a> {
    text: &'a str,
    byte: usize,
    unit: usize,
}

impl<'a> Utf16Cursor<'a> {
    fn new(text: &'a str) -> Self {
        Utf16Cursor {
            text,
            byte: 0,
            unit: 0,
        }
    }

    /// `byte` must be a char boundary of the text.
    fn at(&mut self, byte: usize) -> u32 {
        if byte < self.byte {
            self.byte = 0;
            self.unit = 0;
        }
        self.unit += self.text[self.byte..byte].encode_utf16().count();
        self.byte = byte;
        u32::try_from(self.unit).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_latin_meets_the_kannada_word_at_medium_level() {
        let word = phonetic_key("ನಮಸ್ಕಾರ", "medium").unwrap();
        assert_eq!(latin_key("namaskara", "medium").unwrap(), word);
        assert_eq!(latin_key("namaskAra", "medium").unwrap(), word);
        assert_eq!(
            latin_key("neeru", "medium").unwrap(),
            phonetic_key("ನೀರು", "medium").unwrap()
        );
    }

    #[test]
    fn cursor_counts_utf16_units() {
        // ಕ is 3 bytes and 1 unit; 𝔸 (U+1D538) is 4 bytes and 2 units.
        let text = "ಕa𝔸b";
        let mut c = Utf16Cursor::new(text);
        assert_eq!(c.at(0), 0);
        assert_eq!(c.at(3), 1);
        assert_eq!(c.at(4), 2);
        assert_eq!(c.at(8), 4);
        assert_eq!(c.at(9), 5);
        assert_eq!(c.at(3), 1, "a query before the last one starts over");
    }

    fn segments(w: &WordText) -> Vec<(String, String, u8)> {
        w.texts()
            .into_iter()
            .zip(w.layouts())
            .zip(w.kannada_digits())
            .map(|((t, l), d)| (t, l, d))
            .collect()
    }

    fn seg(text: &str, layout: &str, digits: u8) -> (String, String, u8) {
        (text.into(), layout.into(), digits)
    }

    #[test]
    fn reads_rtf_runs_as_segments_by_layout() {
        let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Nudi 01 e;}{\f1 Arial;}{\f2 Nudi 04 k;}{\f3 Shree-Kan-0851;}{\f4 AkrutiKndPadma;}}
\f0 P\'c0\f1  Office \f2 12\par
\f3 abc\f1  \u3221? \f4 d\'e2\par}";
        let w = read_word(rtf).unwrap();
        assert_eq!(
            segments(&w),
            [
                seg("PÀ", "nudi", 0),
                seg(" Office ", "", 0),
                seg("12", "nudi", 1),
                seg("\n", "", 0),
                seg("abc", "", 0),
                seg(" ಕ ", "", 0),
                seg("dâ", "akruti", 0),
            ]
        );
        assert_eq!(
            w.fonts(),
            ["", "Arial", "", "", "Shree-Kan-0851", "Arial", ""]
        );
    }

    #[test]
    fn reads_a_doc_file_with_stories_apart() {
        use kannadi_flow::doc::build::{font, Doc, Piece};
        let doc = Doc {
            fonts: vec!["Times New Roman", "Nudi 01 e"],
            pieces: vec![
                Piece::new(true, vec![(font(1), "PÀ"), (font(0), " 1\r")]),
                Piece::new(false, vec![(font(1), "\u{F050}\u{F0C0}\r")]),
            ],
            ..Doc::default()
        };
        let w = read_word(&doc.bytes()).unwrap();
        assert_eq!(
            segments(&w),
            [
                seg("PÀ", "nudi", 0),
                seg(" 1", "", 0),
                seg("\n", "", 0),
                seg("PÀ", "nudi", 0)
            ]
        );
        assert_eq!(w.fonts(), ["", "Times New Roman", "", ""]);
    }

    #[test]
    fn each_header_and_footer_is_named_and_stands_apart() {
        let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Nudi 01 e;}}{\header\f0 P\'c0\par\'a3\par}{\footer Page 1\par}Body\par More{\footnote Note}\par}";
        let w = read_word(rtf).unwrap();
        let named: Vec<(String, String)> = w.parts().into_iter().zip(w.texts()).collect();
        let named: Vec<(&str, &str)> = named.iter().map(|(p, t)| (&**p, &**t)).collect();
        assert_eq!(
            named,
            [
                ("body", "Body\nMore"),
                ("", "\n\n"),
                ("footnotes", "Note"),
                ("", "\n\n"),
                ("header", "PÀ"),
                ("header", "\n"),
                ("header", "£"),
                ("", "\n\n"),
                ("footer", "Page 1"),
            ]
        );
    }

    #[test]
    fn an_empty_document_has_no_segments() {
        let w = read_word(br"{\rtf1\ansi }").unwrap();
        assert!(w.texts().is_empty());
    }

    #[test]
    fn converts_clean_text() {
        let c = nudi_to_unicode("PÀ£ÀßqÀ", &NudiOptions::new());
        assert_eq!(c.text(), "ಕನ್ನಡ");
        assert!(c.is_clean());
    }

    #[test]
    fn font_names_give_layouts() {
        assert_eq!(font_layout("BRH Kannada").as_deref(), Some("nudi"));
        assert_eq!(font_layout("AkrutiKndPadma").as_deref(), Some("akruti"));
        for f in ["Nudi Parijatha", "BRH Devanagari", "BRH Telugu"] {
            assert_eq!(font_layout(f), None, "{f}");
            assert!(!is_legacy_font(f), "{f}");
        }
        assert_eq!(font_layout("Shree-Kan-0850").as_deref(), Some("shree-lipi"));
        assert_eq!(font_layout("NudiB-Akshar").as_deref(), Some("nudi-b"));
        assert_eq!(font_layout("Kan-EngPraja").as_deref(), Some("kan-eng"));
        assert!(is_legacy_font("Shree-Kan-0851"));
        assert!(draws_kannada_digits("Nudi 04 k"));
    }

    #[test]
    fn unicode_text_needs_no_conversion() {
        assert!(is_unicode("ಕನ್ನಡ ನಾಡು", "nudi").unwrap());
        assert!(!is_unicode("PÀ£ÀßqÀ", "nudi").unwrap());
        assert!(!is_unicode("ಕ PÀ£ÀßqÀ", "nudi").unwrap());
    }

    #[test]
    fn each_layout_converts() {
        let c = to_unicode("dâ}â", "akruti", &NudiOptions::new()).unwrap();
        assert_eq!(c.text(), "ಕನ");
        let c = to_unicode("PÀ£ÀßqÀ", "Nudi", &NudiOptions::new()).unwrap();
        assert_eq!(c.text(), "ಕನ್ನಡ");
        assert_eq!(best_layout("dâ}â"), "akruti");
        assert_eq!(best_layout("PÀ£ÀßqÀ"), "nudi");
    }

    #[test]
    fn options_reach_the_converter() {
        let mut options = NudiOptions::new();
        assert_eq!(legacy::Options::from(options), legacy::Options::default());
        options.kannada_digits = true;
        assert_eq!(nudi_to_unicode("1956", &options).text(), "೧೯೫೬");
        options.kannada_digits = false;
        assert_eq!(nudi_to_unicode("1956", &options).text(), "1956");
    }

    #[test]
    fn report_offsets_are_utf16() {
        let input = "PÀ£ÀßqÀ õ ¥Àæ";
        let c = nudi_to_unicode(input, &NudiOptions::new());
        let units: Vec<u16> = input.encode_utf16().collect();
        assert_eq!(c.unknown().len(), 1);
        assert_eq!(units[c.unknown()[0] as usize], 'õ' as u16);
        assert!(c.malformed().is_empty());
    }

    #[test]
    fn malformed_spans_select_the_bad_text() {
        // A vowel sign with no consonant before it, after 1 good syllable.
        let c = nudi_to_unicode("PÀ ÁA", &NudiOptions::new());
        let m = c.malformed();
        assert!(m.len() >= 2 && m.len().is_multiple_of(2), "{c:?}");
        let units: Vec<u16> = c.text().encode_utf16().collect();
        let bad = String::from_utf16(&units[m[0] as usize..m[1] as usize]).unwrap();
        let rust = legacy::nudi_to_unicode("PÀ ÁA", &legacy::Options::default());
        assert_eq!(bad, rust.text[rust.malformed[0].clone()]);
        assert!(m[0] > 0);
    }

    #[test]
    fn unknown_glyphs_are_found_in_the_output() {
        let c = nudi_to_unicode("PÀ£ÀßqÀ õ ¥Àæ õ", &NudiOptions::new());
        let units: Vec<u16> = c.text().encode_utf16().collect();
        assert_eq!(c.unknown_in_text().len(), 2);
        for at in c.unknown_in_text() {
            assert_eq!(units[at as usize], 'õ' as u16);
        }
        assert!(c.unknown_in_text()[0] < c.unknown_in_text()[1]);
    }

    #[test]
    fn a_stroke_left_out_of_the_text_has_no_offset_in_it() {
        let c = nudi_to_unicode("Ps\u{C0} \u{F5}", &NudiOptions::new());
        assert_eq!(c.text(), "ಕ \u{F5}");
        assert_eq!(c.unknown(), [1, 4]);
        assert_eq!(c.unknown_in_text(), [2]);
    }

    #[test]
    fn syllable_starts_are_utf16() {
        // An emoji, which is 2 units, then ಕನ್ನಡ.
        assert_eq!(syllable_starts("😀PÀ£ÀßqÀ", "nudi").unwrap(), [0, 2, 4, 7]);
    }

    #[test]
    fn malformed_ranges_are_utf16() {
        let text = "𝔸 ಕನ್ನಡ ಅಾ ಮನ ೆ";
        let m = malformed(text);
        let units: Vec<u16> = text.encode_utf16().collect();
        let parts: Vec<String> = m
            .chunks(2)
            .map(|r| String::from_utf16(&units[r[0] as usize..r[1] as usize]).unwrap())
            .collect();
        assert_eq!(parts, ["ಅಾ", " ೆ"]);
    }

    #[test]
    fn unicode_check_agrees_with_the_converter_on_real_text() {
        // RDPR page, 2002: both checks flag the virama after the unknown õ.
        // https://web.archive.org/web/20021218215751/http://www.kar.nic.in:80/rdpr/kan-www/aboutrdpr.html
        let c = nudi_to_unicode("gÁdQÃAiÀÄ ¥ÀæYõï ¨É¼É¸ÀÄªÀ", &NudiOptions::new());
        let (glyphs, unicode) = (c.malformed(), malformed(&c.text()));
        assert_eq!((glyphs.len(), unicode.len()), (2, 2));
        assert!(unicode[0] <= glyphs[0] && glyphs[1] <= unicode[1]);
    }

    #[test]
    fn fixes_use_utf16_offsets() {
        let text = "𝔸 ಮನ ೆ";
        let m = malformed(text);
        let f = fixes(text, m[0], m[1]);
        assert_eq!(f[0].kind(), "join");
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let replacement: Vec<u16> = f[0].replacement().encode_utf16().collect();
        units.splice(f[0].start as usize..f[0].end as usize, replacement);
        assert_eq!(String::from_utf16(&units).unwrap(), "𝔸 ಮನೆ");
        assert!(fixes(text, 1, 2).is_empty(), "inside a surrogate pair");
        assert!(fixes(text, 99, 100).is_empty());
    }

    #[test]
    fn typos_use_utf16_offsets() {
        let text = "😀 ನೈರೃತ್ಯ";
        let found = typos(text);
        assert_eq!(found.len(), 1);
        let units: Vec<u16> = text.encode_utf16().collect();
        let span = &units[found[0].start as usize..found[0].end as usize];
        assert_eq!(String::from_utf16(span).unwrap(), "ರೃ");
        assert_eq!(found[0].replacement(), "ಋ");
        assert_eq!(found[0].rule(), "ra-vocalic-r");
        assert!(typos("ನೈಋತ್ಯ").is_empty());
        let text = "😀 ನೈರ್ಋತ್ಯ";
        let found = typos(text);
        let units: Vec<u16> = text.encode_utf16().collect();
        let span = &units[found[0].start as usize..found[0].end as usize];
        assert_eq!(String::from_utf16(span).unwrap(), "ರ್ಋ");
        assert_eq!(found[0].rule(), "ra-virama-vocalic-r");
    }

    #[test]
    fn counts_and_modernizes() {
        assert_eq!(count_aksharas("ಕನ್ನಡ ನಾಡು, 2026"), 5);
        assert_eq!(modernize("ಬಾೞ್"), "ಬಾಳ್");
    }

    #[test]
    fn encodes_to_nudi_with_utf16_reports() {
        let e = unicode_to_nudi("ಕನ್ನಡ");
        assert_eq!(e.text(), "PÀ£ÀßqÀ");
        assert!(e.unencodable().is_empty() && e.malformed().is_empty());

        let text = "𝔸ಕ A";
        let e = unicode_to_nudi(text);
        let units: Vec<u16> = text.encode_utf16().collect();
        let marked: Vec<u16> = e.unencodable().iter().map(|&o| units[o as usize]).collect();
        assert!(marked.contains(&u16::from(b'A')), "{marked:?}");
    }

    #[test]
    fn nudi_text_round_trips_through_windows_1252_bytes() {
        let nudi = unicode_to_nudi("ಸರ್ಕಾರಿ ಶಾಲೆ").text();
        let bytes = encode_windows_1252(&nudi);
        assert_eq!(decode_windows_1252(&bytes), nudi);
        assert_eq!(encode_windows_1252("ಕ€"), [b'?', 0x80]);
    }

    #[test]
    fn splits_aksharas() {
        assert_eq!(aksharas("ಕನ್ನಡ"), ["ಕ", "ನ್ನ", "ಡ"]);
    }

    #[test]
    fn transliterates_by_scheme_name() {
        assert_eq!(
            transliterate("ಕನ್ನಡ", "kannada", "iso15919").ok(),
            Some("kannaḍa".to_string())
        );
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize("ಕಿ\u{0CD5}"), "ಕೀ");
    }

    #[test]
    fn normalizes_as_a_form() {
        assert_eq!(normalize_as("ಬೆ೦ಗಳೂರು", "legacy").unwrap(), "ಬೆಂಗಳೂರು");
        assert_eq!(normalize_as("ಬೆ೦ಗಳೂರು", "Canonical").unwrap(), "ಬೆ೦ಗಳೂರು");
        assert_eq!(normalize_as("ಬಾೞ್", "search").unwrap(), "ಬಾಳ್");
    }

    #[test]
    fn decodes_windows_1252() {
        assert_eq!(decode_windows_1252(&[0x50, 0xC0, 0x86]), "PÀ†");
    }
}
