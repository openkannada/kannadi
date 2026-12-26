//! Converts 1 piece of text in either direction and lists what went wrong.

use std::ops::Range;

use kannadi::legacy::{
    draws_kannada_digits, from_unicode, nudi_font_with_digits, nudi_legacy_font, nudi_unicode_font,
    to_unicode, windows_1252_byte, Layout, Options,
};
use kannadi::typos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    ToUnicode(Options),
    ToNudi,
}

impl Direction {
    /// The direction for text in a font that draws Kannada digits when `drawn` is
    /// true: to Unicode, its digits are Kannada digits.
    pub fn with_kannada_digits(self, drawn: bool) -> Self {
        match self {
            Direction::ToUnicode(options) => Direction::ToUnicode(Options {
                kannada_digits: options.kannada_digits || drawn,
                ..options
            }),
            Direction::ToNudi => self,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub direction: Direction,
    pub fonts: Fonts,
    /// The layout of text files read as legacy text, and of all text `to-nudi`
    /// writes.
    pub text_layout: Layout,
}

impl Settings {
    pub fn new(direction: Direction) -> Self {
        Settings {
            direction,
            fonts: Fonts::default(),
            text_layout: Layout::Nudi,
        }
    }
}

/// Font names for documents that record fonts, such as HTML.
#[derive(Clone, Debug)]
pub struct Fonts {
    /// Set on text converted to Unicode.
    pub unicode: String,
    /// Set on text converted to Nudi.
    pub legacy: String,
    /// Set text in the font of the same number instead: NudiUni05e for Nudi 05 e,
    /// and back. Fonts with no such pair still take `unicode` or `legacy`.
    pub match_nudi: bool,
    /// More font names to treat as legacy fonts, each with its layout.
    pub extra_legacy: Vec<(String, Layout)>,
}

/// The font `to-unicode` sets converted text in, unless told otherwise.
pub const UNICODE_FONT: &str = "Noto Sans Kannada";
/// The font `to-nudi` sets converted text in, unless told otherwise.
pub const LEGACY_FONT: &str = "Nudi 01 e";

impl Default for Fonts {
    fn default() -> Self {
        Fonts {
            unicode: UNICODE_FONT.to_string(),
            legacy: LEGACY_FONT.to_string(),
            match_nudi: false,
            extra_legacy: Vec::new(),
        }
    }
}

impl Fonts {
    /// The layout of text set in `font`, if it is a legacy font.
    pub fn layout(&self, font: &str) -> Option<Layout> {
        crate::fonts::layout(font, &self.extra_legacy)
    }

    /// The font for text converted to Unicode that was set in `font`.
    pub fn unicode_for(&self, font: &str) -> String {
        self.matched(nudi_unicode_font(font), &self.unicode)
    }

    /// The font for text converted to Nudi that was set in `font`.
    pub fn legacy_for(&self, font: &str) -> String {
        self.matched(nudi_legacy_font(font), &self.legacy)
    }

    fn matched(&self, pair: Option<String>, otherwise: &str) -> String {
        pair.filter(|_| self.match_nudi)
            .unwrap_or_else(|| otherwise.to_string())
    }

    /// A `font-family` list with each legacy family replaced by the Unicode font,
    /// in `quote` marks when given. A trailing `!important` is kept.
    pub fn unicode_family(&self, list: &str, quote: Option<char>) -> String {
        let trimmed = list.trim_end();
        let (families, important) = match trimmed.strip_suffix("!important") {
            Some(rest) => (rest.trim_end(), &list[rest.trim_end().len()..]),
            None => (list, ""),
        };
        let replaced = crate::fonts::replace_legacy(families, quote, &self.extra_legacy, |f| {
            self.unicode_for(f)
        });
        format!("{replaced}{important}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    UnknownGlyph,
    Malformed,
    Unencodable,
    /// Text left out because it cannot be read, such as a PDF font whose glyph
    /// codes were renumbered.
    NotConverted,
    /// Well-formed text that is often a typing mistake; a suggestion only.
    LikelyTypo,
}

impl Kind {
    /// False for suggestions, which do not make a file count as having issues.
    pub fn is_problem(self) -> bool {
        self != Kind::LikelyTypo
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::UnknownGlyph => "unknown glyph",
            Kind::Malformed => "malformed syllable",
            Kind::Unencodable => "unencodable",
            Kind::NotConverted => "part not converted",
            Kind::LikelyTypo => "likely typo",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Kind::UnknownGlyph => "unknown glyphs",
            Kind::Malformed => "malformed syllables",
            Kind::Unencodable => "unencodable characters",
            Kind::NotConverted => "parts not converted",
            Kind::LikelyTypo => "likely typos",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub kind: Kind,
    /// 1-based line in the converted piece of text.
    pub line: usize,
    pub detail: String,
    /// Unicode text around the issue.
    pub context: String,
}

pub struct Converted {
    pub text: String,
    /// By line. Within a line, unknown glyphs come first in input order, then
    /// malformed syllables and likely typos in output order.
    pub issues: Vec<Issue>,
}

/// Converts `text` from `layout` to Unicode, or from Unicode to `layout`, as
/// `direction` says.
pub fn convert(text: &str, layout: Layout, direction: Direction) -> Converted {
    let input = Lines::new(text);
    match direction {
        Direction::ToUnicode(options) => {
            let c = to_unicode(text, layout, &options);
            let output = Lines::new(&c.text);
            let unknown = c.unknown.iter().map(|u| {
                let around = to_unicode(window(text, &input, u.offset), layout, &options).text;
                (
                    (0, u.offset),
                    Issue {
                        kind: Kind::UnknownGlyph,
                        line: input.line(u.offset),
                        detail: describe_glyph(u.glyph),
                        context: around,
                    },
                )
            });
            // Malformed ranges and typos are in the output, whose positions cannot be
            // compared with input offsets, so they follow the unknown glyphs of their line.
            let found = |kind, at: usize, detail| {
                let issue = Issue {
                    kind,
                    line: output.line(at),
                    detail,
                    context: window(&c.text, &output, at).to_string(),
                };
                ((1, at), issue)
            };
            let malformed = c
                .malformed
                .iter()
                .map(|r| found(Kind::Malformed, r.start, c.text[r.clone()].to_string()));
            let typos =
                likely_typos(&c.text).map(|(at, detail)| found(Kind::LikelyTypo, at, detail));
            let issues = in_order(unknown.chain(malformed).chain(typos));
            Converted {
                issues,
                text: c.text,
            }
        }
        Direction::ToNudi => {
            let e = from_unicode(text, layout);
            let issue = |kind, at: usize, detail| {
                let context = window(text, &input, at).to_string();
                let line = input.line(at);
                (
                    (0, at),
                    Issue {
                        kind,
                        line,
                        detail,
                        context,
                    },
                )
            };
            let unencodable = e
                .unencodable
                .iter()
                .map(|u| issue(Kind::Unencodable, u.offset, describe_char(u.character)));
            let malformed = e
                .malformed
                .iter()
                .map(|r| issue(Kind::Malformed, r.start, text[r.clone()].to_string()));
            Converted {
                issues: in_order(unencodable.chain(malformed)),
                text: e.text,
            }
        }
    }
}

/// Text that is already Unicode, kept as it is, with its likely typos.
pub fn keep(text: &str) -> Converted {
    let lines = Lines::new(text);
    let issues = likely_typos(text)
        .map(|(at, detail)| Issue {
            kind: Kind::LikelyTypo,
            line: lines.line(at),
            detail,
            context: window(text, &lines, at).to_string(),
        })
        .collect();
    Converted {
        text: text.to_string(),
        issues,
    }
}

/// Where each likely typo starts, and its report detail.
fn likely_typos(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    typos::find(text).into_iter().map(|t| {
        let spelled = &text[t.range.clone()];
        let detail = format!("{} for {spelled} ({})", t.replacement, t.rule.name());
        (t.range.start, detail)
    })
}

/// Sorts by line, then by the key: (0, input offset) or (1, output offset).
fn in_order(issues: impl Iterator<Item = ((u8, usize), Issue)>) -> Vec<Issue> {
    let mut issues: Vec<((u8, usize), Issue)> = issues.collect();
    issues.sort_by_key(|(at, issue)| (issue.line, *at));
    issues.into_iter().map(|(_, issue)| issue).collect()
}

/// Line numbers by binary search over the line starts.
struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    fn new(text: &str) -> Self {
        let breaks = text.match_indices('\n').map(|(i, _)| i + 1);
        Lines {
            starts: std::iter::once(0).chain(breaks).collect(),
        }
    }

    /// The 1-based line holding byte `at`.
    fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|&s| s <= at)
    }

    /// The byte where 1-based `line` starts.
    fn start(&self, line: usize) -> usize {
        self.starts
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(0)
    }
}

/// Up to 30 characters on each side of byte `at`, within its line.
fn window<'t>(text: &'t str, lines: &Lines, at: usize) -> &'t str {
    let line = lines.line(at);
    let line_start = lines.start(line);
    let line_end = lines.starts.get(line).map_or(text.len(), |&next| next - 1);
    let start = text[line_start..at]
        .char_indices()
        .rev()
        .nth(29)
        .map_or(line_start, |(i, _)| line_start + i);
    let end = text[at..line_end]
        .char_indices()
        .nth(30)
        .map_or(line_end, |(i, _)| at + i);
    text[start..end].trim_end_matches('\r')
}

/// The Kannada text of `text`, which was set in the font `drawn_in`, and the Nudi
/// font for each range. A Nudi font draws 1 kind of digits, so digits that show as
/// Kannada take the `k` font of `legacy_font`'s number and Latin ones its `e` font.
/// Latin digits are left out of the ranges where that font would draw them as
/// Kannada, as Nudi 18 e does.
pub fn nudi_runs(text: &str, drawn_in: &str, legacy_font: &str) -> Vec<(Range<usize>, String)> {
    let ascii_shows_kannada = draws_kannada_digits(drawn_in);
    let font_with = |kannada| {
        nudi_font_with_digits(legacy_font, kannada).unwrap_or_else(|| legacy_font.to_string())
    };
    let kannada_font = Some(font_with(true));
    let latin_font = Some(font_with(false)).filter(|f| !draws_kannada_digits(f));
    let mut out = Vec::new();
    for run in kannada_runs(text, ascii_shows_kannada) {
        let mut start = run.start;
        let mut font: Option<&String> = None;
        for (i, c) in text[run.clone()].char_indices() {
            let digit_font = match c {
                _ if is_kannada_digit(c) => &kannada_font,
                '0'..='9' if ascii_shows_kannada => &kannada_font,
                '0'..='9' => &latin_font,
                _ => continue,
            };
            let at = run.start + i;
            if digit_font.is_none() || font.is_some_and(|f| Some(f) != digit_font.as_ref()) {
                out.push((start..at, font.take()));
                start = if digit_font.is_none() { at + 1 } else { at };
            }
            font = digit_font.as_ref();
        }
        out.push((start..run.end, font));
    }
    out.into_iter()
        .filter(|(r, _)| {
            text[r.clone()]
                .chars()
                .any(|c| is_kannada_text(c) || c.is_ascii_digit())
        })
        .map(|(r, font)| (r, font.map_or(legacy_font, String::as_str).to_string()))
        .collect()
}

fn is_kannada_digit(c: char) -> bool {
    ('\u{0CE6}'..='\u{0CEF}').contains(&c)
}

/// Byte ranges of Kannada text in `text`. Each starts and ends with a Kannada
/// character, or an ASCII digit when `digits` says the font draws those as Kannada
/// digits, and may hold spaces, joiners, digits and punctuation between.
fn kannada_runs(text: &str, digits: bool) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut open: Option<Range<usize>> = None;
    for (i, c) in text.char_indices() {
        if is_kannada_text(c) || (digits && c.is_ascii_digit()) {
            let end = i + c.len_utf8();
            open = Some(open.map_or(i..end, |r| r.start..end));
        } else if !(c.is_whitespace()
            || c.is_ascii_punctuation()
            || c.is_ascii_digit()
            || c == '\u{200C}'
            || c == '\u{200D}')
        {
            runs.extend(open.take());
        }
    }
    runs.extend(open);
    runs
}

/// Kannada letters and marks, and the dandas (U+0964, U+0965) Kannada uses.
fn is_kannada_text(c: char) -> bool {
    kannadi::chars::is_kannada(c) || c == '\u{0964}' || c == '\u{0965}'
}

pub fn describe_char(c: char) -> String {
    if c.is_control() || c.is_whitespace() {
        format!("U+{:04X}", u32::from(c))
    } else {
        format!("{c} (U+{:04X})", u32::from(c))
    }
}

/// The glyph's code in the font, which is its Windows-1252 byte.
fn describe_glyph(g: char) -> String {
    match windows_1252_byte(g) {
        Some(b) => format!("glyph {b:02X}"),
        None => describe_char(g),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kannada_runs_stop_at_other_scripts() {
        let text = "Dept: ಕನ್ನಡ ನಾಡು, 2026। English ಕ";
        let runs: Vec<&str> = kannada_runs(text, false)
            .into_iter()
            .map(|r| &text[r])
            .collect();
        assert_eq!(runs, ["ಕನ್ನಡ ನಾಡು, 2026।", "ಕ"]);
    }

    fn fonts_of(text: &str, drawn_in: &str, legacy_font: &str) -> Vec<(String, String)> {
        nudi_runs(text, drawn_in, legacy_font)
            .into_iter()
            .map(|(r, font)| (text[r].to_string(), font))
            .collect()
    }

    fn pair(text: &str, font: &str) -> (String, String) {
        (text.to_string(), font.to_string())
    }

    #[test]
    fn kannada_digits_take_the_k_font() {
        assert_eq!(
            fonts_of("ಪುಟ ೧೨, 34 ಮತ್ತು ೫", "Tunga", "Nudi 05 e"),
            [
                pair("ಪುಟ ೧೨, ", "Nudi 05 k"),
                pair("34 ಮತ್ತು ", "Nudi 05 e"),
                pair("೫", "Nudi 05 k"),
            ]
        );
        assert_eq!(
            fonts_of("ಪುಟ 12", "Tunga", "Nudi 05 e"),
            [pair("ಪುಟ", "Nudi 05 e")]
        );
        // BRH Kannada has no font with Kannada digits to pair with.
        assert_eq!(
            fonts_of("ಪುಟ ೧", "Tunga", "BRH Kannada"),
            [pair("ಪುಟ ೧", "BRH Kannada")]
        );
    }

    #[test]
    fn ascii_digits_a_font_draws_as_kannada_stay_so() {
        assert_eq!(
            fonts_of("ಪುಟ 12 A 3", "NudiUni05k", "Nudi 05 k"),
            [pair("ಪುಟ 12", "Nudi 05 k"), pair("3", "Nudi 05 k")]
        );
    }

    #[test]
    fn digits_look_the_same_in_the_nudi_font() {
        // The font given draws the other kind of digits.
        assert_eq!(
            fonts_of("ಪುಟ 12", "NudiUni05k", "Nudi 03 e"),
            [pair("ಪುಟ 12", "Nudi 03 k")]
        );
        assert_eq!(
            fonts_of("ಪುಟ 12 ಕ", "Arial", "Nudi 05 k"),
            [pair("ಪುಟ 12 ಕ", "Nudi 05 e")]
        );
        // Nudi 18 e draws Kannada digits, so 1, 2 and 3 stay in the first font.
        assert_eq!(
            fonts_of("ಪುಟ 1, 23 ಕ ೪", "NudiUni18e", "Nudi 18 e"),
            [pair("ಪುಟ ", "Nudi 18 e"), pair(" ಕ ೪", "Nudi 18 k")]
        );
    }

    fn to_unicode() -> Direction {
        Direction::ToUnicode(Options::default())
    }

    #[test]
    fn to_unicode_lists_issues_in_line_order() {
        let c = convert("PÀ Á\nPÀ\u{F5}\r\nÁ", Layout::Nudi, to_unicode());
        assert_eq!(c.text, "ಕ ಾ\nಕ\u{F5}\r\nಾ");
        let found: Vec<(usize, Kind)> = c.issues.iter().map(|i| (i.line, i.kind)).collect();
        assert_eq!(
            found,
            [
                (1, Kind::Malformed),
                (2, Kind::UnknownGlyph),
                (3, Kind::Malformed)
            ]
        );
        assert_eq!(c.issues[1].detail, "glyph F5");
        assert_eq!(c.issues[1].context, "ಕ\u{F5}");
    }

    #[test]
    fn to_unicode_suggests_likely_typos_after_other_issues() {
        // Nudi ಋ (49 C4) with an arkavattu (F0), then ರ (gÀ) with ೃ (È).
        let c = convert("IÄð\ngÀÈ", Layout::Nudi, to_unicode());
        assert_eq!(c.text, "ರ್ಋ\nರೃ");
        let found: Vec<(usize, Kind, &str)> = c
            .issues
            .iter()
            .map(|i| (i.line, i.kind, i.detail.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (1, Kind::Malformed, "ರ್ಋ"),
                (1, Kind::LikelyTypo, "ಋ for ರ್ಋ (ra-virama-vocalic-r)"),
                (2, Kind::LikelyTypo, "ಋ for ರೃ (ra-vocalic-r)"),
            ]
        );
        assert_eq!(c.issues[2].context, "ರೃ");
    }

    #[test]
    fn rows_from_the_output_follow_the_unknown_glyphs_of_their_line_in_position_order() {
        // ರೃ, then a stray ಾ, then an unknown glyph, then ರ್ಋ.
        let c = convert("gÀÈ Á \u{F5} IÄð", Layout::Nudi, to_unicode());
        let kinds: Vec<(Kind, &str)> = c
            .issues
            .iter()
            .map(|i| (i.kind, i.detail.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (Kind::UnknownGlyph, "glyph F5"),
                (Kind::LikelyTypo, "ಋ for ರೃ (ra-vocalic-r)"),
                (Kind::Malformed, "ಾ"),
                (Kind::Malformed, "ರ್ಋ"),
                (Kind::LikelyTypo, "ಋ for ರ್ಋ (ra-virama-vocalic-r)"),
            ]
        );
    }

    #[test]
    fn rows_keep_line_order_across_crlf_lines() {
        let c = convert("Á \u{F5}\r\ngÀÈ\r\n\u{F5}", Layout::Nudi, to_unicode());
        let found: Vec<(usize, Kind)> = c.issues.iter().map(|i| (i.line, i.kind)).collect();
        assert_eq!(
            found,
            [
                (1, Kind::UnknownGlyph),
                (1, Kind::Malformed),
                (2, Kind::LikelyTypo),
                (3, Kind::UnknownGlyph),
            ]
        );
    }

    #[test]
    fn to_nudi_does_not_suggest_typos() {
        let c = convert("ನೈರೃತ್ಯ", Layout::Nudi, Direction::ToNudi);
        assert!(c.issues.is_empty(), "{:?}", c.issues);
    }

    #[test]
    fn issue_context_is_read_in_the_layout() {
        let c = convert("dâ}â ¡", Layout::Akruti, to_unicode());
        assert_eq!(c.issues[0].kind, Kind::UnknownGlyph);
        assert_eq!(c.issues[0].context, "ಕನ ¡");
    }

    #[test]
    fn to_nudi_lists_malformed_input() {
        let c = convert("ಕ ಕೇೂ", Layout::Nudi, Direction::ToNudi);
        assert_eq!(c.issues[0].kind, Kind::Malformed);
        assert_eq!(c.issues[0].detail, "ಕೇೂ");
        assert_eq!(c.issues[0].context, "ಕ ಕೇೂ");
    }

    #[test]
    fn to_nudi_lists_unencodable() {
        let c = convert("ಕ ಌ", Layout::Nudi, Direction::ToNudi);
        assert_eq!(c.issues.len(), 1);
        assert_eq!(c.issues[0].detail, "ಌ (U+0C8C)");
    }

    #[test]
    fn windows_stay_short_and_on_1_line() {
        let long = format!(
            "{}\n{}X{}\nz",
            "a".repeat(50),
            "b".repeat(50),
            "c".repeat(50)
        );
        let at = long.find('X').unwrap();
        let lines = Lines::new(&long);
        let w = window(&long, &lines, at);
        assert_eq!(w, format!("{}X{}", "b".repeat(30), "c".repeat(29)));
        assert_eq!(lines.line(0), 1);
        assert_eq!(lines.line(at), 2);
        assert_eq!(lines.line(long.len() - 1), 3);
    }
}
