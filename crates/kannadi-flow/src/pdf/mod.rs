//! PDF files read for their text, as lines of [`Part`]s in the order the pages
//! draw them. Text in legacy fonts comes as glyph codes with their layout; other
//! text is kept. A legacy font is found by its name, or by its text: mostly
//! Latin-1 glyph codes that convert into clean Kannada syllables. A font named as
//! legacy whose codes were renumbered is read through its ToUnicode map when that
//! gives the legacy codes back; where the map and the character table of the
//! embedded font file disagree, the font file is right. Fonts that cannot be read
//! are listed in [`Pdf::problems`] and left out. See `docs/pdf.md` in the repository.
//!
//! ```no_run
//! use kannadi::legacy::font_layout;
//! use kannadi_flow::{pdf, Part};
//!
//! let pdf = pdf::read(&std::fs::read("notice.pdf")?, &font_layout)?;
//! for line in pdf.pages.iter().flat_map(|p| &p.lines) {
//!     for part in &line.parts {
//!         if let Part::Legacy { codes, layout, .. } = part {
//!             println!("{}", kannadi::legacy::to_unicode(codes, *layout, &Default::default()).text);
//!         }
//!     }
//! }
//! # Ok::<(), anyhow::Error>(())
//! ```

mod cmap;
mod encoding;
mod fonts;
mod reader;
mod truetype;
mod widths;

use std::borrow::Cow;

use anyhow::{bail, Context, Result};
use kannadi::legacy::{syllable_starts, to_unicode, Layout, Options};
use lopdf::{Document, Object};

use crate::Part;
use fonts::{from_acrobat_copy, from_map, Fonts, Source, Verdict};
use reader::{read_page, Piece, Place};

/// The layout of a font name, or `None` for a font that is not legacy.
type FontLayout<'a> = &'a dyn Fn(&str) -> Option<Layout>;

/// The most a single page or font stream may decompress to.
const LIMIT: usize = 64 << 20;

/// A line's baseline is this many times the page's usual line spacing below the
/// last line's, or more, where a paragraph starts.
const PARAGRAPH_GAP: f32 = 1.3;

/// The text of a PDF file.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Pdf {
    pub pages: Vec<Page>,
    /// What was left out, pages first in page order, then fonts.
    pub problems: Vec<Problem>,
}

/// The text of 1 page.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Page {
    /// The page number, from 1.
    pub number: u32,
    pub lines: Vec<Line>,
}

/// 1 line of text, as the page draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Line {
    /// Never [`Part::NoTable`]: text in a legacy font with no table is left out
    /// and its font listed in [`Pdf::problems`].
    pub parts: Vec<Part>,
    /// How many glyphs of kept text have no Unicode text; each is U+FFFD in
    /// the parts.
    pub unreadable: usize,
    /// The line's baseline is more than 1.3 times the page's median line
    /// spacing below the last line's, or above it, as at a new column.
    pub starts_paragraph: bool,
}

/// Text left out of a [`Pdf`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    /// A page that could not be read, or strings it draws in a font it does
    /// not define.
    Page { number: u32, detail: String },
    /// A font whose text was left out, and why.
    Font { name: String, reason: FontProblem },
}

/// Why a font's text was left out. `Display` gives the reason as the
/// `kannadi` command reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontProblem {
    /// Named as a legacy font, but its glyph codes do not follow the layout and
    /// its ToUnicode map does not give them back.
    Renumbered,
    /// Looks like legacy Kannada in a layout with no table.
    OtherLayout,
    /// Named as a legacy font with no table, such as Shree-Kan-0851.
    NoTable,
    /// Not named as legacy, with glyph codes renumbered and no usable
    /// ToUnicode map, so its text may be in any script.
    RenumberedSubset,
}

impl FontProblem {
    /// Whether the font's text is known to be legacy Kannada.
    pub fn is_kannada(self) -> bool {
        !matches!(self, Self::RenumberedSubset)
    }
}

impl std::fmt::Display for FontProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Renumbered => {
                "named as a legacy font, but its glyph codes do not follow the layout and its \
                 character map does not help; the PDF maker may have renumbered them"
            }
            Self::OtherLayout => "looks like legacy Kannada in a layout this tool does not know",
            Self::NoTable => {
                "named as a legacy font whose layout this tool has no table for, such as \
                 Shree-Kan-0851"
            }
            Self::RenumberedSubset => {
                "its glyph codes were renumbered and the PDF has no usable character map, so \
                 its text cannot be read"
            }
        })
    }
}

/// Reads a PDF file. `layout` gives the layout of a font name, without its
/// subset tag and style, or `None` for any other font;
/// [`kannadi::legacy::font_layout`] is the usual choice. A page that cannot be
/// read is listed in [`Pdf::problems`] and the other pages are still read.
///
/// # Errors
///
/// Fails for a file lopdf cannot read as a PDF, and for one that needs a
/// password to open. A PDF with only an owner password opens.
pub fn read(bytes: &[u8], layout: &dyn Fn(&str) -> Option<Layout>) -> Result<Pdf> {
    read_with_limit(bytes, layout, LIMIT)
}

/// [`read`], with pages whose content streams decompress to at most `page_limit`
/// bytes.
#[doc(hidden)]
pub fn read_with_limit(bytes: &[u8], layout: FontLayout, page_limit: usize) -> Result<Pdf> {
    let doc = Document::load_mem(bytes).context("not a readable PDF")?;
    // lopdf removes /Encrypt once it opens a file with an empty user password.
    if doc.is_encrypted() || doc.trailer.has(b"Encrypt") {
        bail!("the PDF is encrypted and needs a password to open");
    }
    let mut fonts = Fonts::default();
    let mut problems = Vec::new();
    let mut pages = Vec::new();
    for (number, id) in doc.get_pages() {
        match read_page(&doc, id, &mut fonts, layout, page_limit) {
            Ok(page) => {
                if page.lost > 0 {
                    problems.push(Problem::Page {
                        number,
                        detail: format!("{} strings in a font the page does not define", page.lost),
                    });
                }
                pages.push((number, page));
            }
            Err(e) => {
                problems.push(Problem::Page {
                    number,
                    detail: format!("{e:#}"),
                });
                pages.push((
                    number,
                    reader::Page {
                        lines: Vec::new(),
                        places: Vec::new(),
                        lost: 0,
                    },
                ));
            }
        }
    }
    fonts.decide();
    problems.extend(fonts.skipped().map(|(name, reason)| Problem::Font {
        name: name.to_string(),
        reason,
    }));
    let builder = LineBuilder { fonts: &fonts };
    let pages = pages
        .into_iter()
        .map(|(number, page)| {
            let baselines: Vec<Option<f32>> =
                page.places.iter().map(|p| p.map(|p| p.baseline)).collect();
            let lines = page.lines.iter().zip(paragraph_starts(&baselines));
            let lines = lines.map(|(line, starts_paragraph)| Line {
                starts_paragraph,
                ..builder.build(line)
            });
            Page {
                number,
                lines: rejoin_syllables(lines.zip(page.places)),
            }
        })
        .collect();
    Ok(Pdf { pages, problems })
}

/// The object a reference points to, or the object itself.
fn resolve<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Object> {
    match object {
        Object::Reference(id) => doc.get_object(*id).ok(),
        other => Some(other),
    }
}

/// For each line, whether it starts a paragraph, from where each line starts:
/// its baseline drops further below the last line's than [`PARAGRAPH_GAP`] times
/// the page's median drop, or it rises above it.
fn paragraph_starts(starts: &[Option<f32>]) -> Vec<bool> {
    let drops: Vec<Option<f32>> = std::iter::once(None)
        .chain(starts.windows(2).map(|w| Some(w[0]? - w[1]?)))
        .collect();
    let mut down: Vec<f32> = drops
        .iter()
        .flatten()
        .copied()
        .filter(|&d| d > 0.0)
        .collect();
    down.sort_by(f32::total_cmp);
    let Some(&usual) = down.get(down.len() / 2) else {
        return vec![false; starts.len()];
    };
    drops
        .iter()
        .map(|d| d.is_some_and(|d| d < 0.0 || d > PARAGRAPH_GAP * usual))
        .collect()
}

/// Builds lines of parts: runs of legacy text in 1 layout are joined, so a
/// syllable drawn in pieces converts whole.
struct LineBuilder<'a> {
    fonts: &'a Fonts,
}

/// A line being built.
struct Parts {
    parts: Vec<Part>,
    /// Legacy codes not yet in `parts`, read in `reading`.
    legacy: String,
    reading: (Layout, bool),
    /// The page leaves a word gap before the next text.
    gap: bool,
}

impl Parts {
    fn text(&mut self, text: &str) {
        match self.parts.last_mut() {
            Some(Part::Text { text: last, .. }) => last.push_str(text),
            _ => self.parts.push(Part::Text {
                font: None,
                text: text.to_string(),
            }),
        }
    }

    /// Writes a pending word gap: into the legacy codes when there are some, so
    /// it converts with them.
    fn space(&mut self) {
        if std::mem::take(&mut self.gap) {
            if self.legacy.is_empty() {
                self.text(" ");
            } else {
                self.legacy.push(' ');
            }
        }
    }

    fn flush(&mut self) {
        if !self.legacy.is_empty() {
            let (layout, kannada_digits) = self.reading;
            self.parts.push(Part::Legacy {
                codes: std::mem::take(&mut self.legacy),
                layout,
                kannada_digits,
            });
        }
    }
}

impl LineBuilder<'_> {
    /// The line with each `/ActualText` span read: as its replacement text where
    /// every font drawn in it is a Unicode font, or else as the pieces drawn.
    fn expand(&self, line: &[Piece]) -> Vec<Piece> {
        let mut out = Vec::with_capacity(line.len());
        for piece in line {
            let Piece::Actual { text, inner } = piece else {
                out.push(piece.clone());
                continue;
            };
            let fonts: Vec<usize> = inner
                .iter()
                .filter_map(|p| match p {
                    Piece::Text { font, .. } => Some(*font),
                    _ => None,
                })
                .collect();
            let unicode = !fonts.is_empty()
                && fonts
                    .iter()
                    .all(|&f| matches!(self.fonts.fonts[f].verdict, Verdict::Other));
            if unicode {
                out.push(Piece::Text {
                    font: fonts[0],
                    raw: text.clone(),
                    mapped: None,
                    unicode: Some((text.clone(), 0)),
                });
            } else {
                out.extend(self.expand(inner));
            }
        }
        out
    }

    fn build(&self, line: &[Piece]) -> Line {
        let mut p = Parts {
            parts: Vec::new(),
            legacy: String::new(),
            reading: (Layout::Nudi, false),
            gap: false,
        };
        let mut unreadable = 0;
        for piece in &self.expand(line) {
            let Piece::Text {
                font,
                raw,
                mapped,
                unicode,
            } = piece
            else {
                p.gap = true;
                continue;
            };
            let font = &self.fonts.fonts[*font];
            match font.verdict {
                Verdict::Legacy(source) => {
                    let text = match (source, mapped) {
                        (Source::Mapped, Some(mapped)) => from_map(mapped),
                        (Source::AcrobatCopy, Some(mapped)) => {
                            Cow::Owned(from_acrobat_copy(mapped))
                        }
                        _ if font.is_named_legacy() => from_map(raw),
                        _ => Cow::Borrowed(raw.as_str()),
                    };
                    if text.is_empty() {
                        continue;
                    }
                    let reading = (font.layout(), font.kannada_digits);
                    if reading == p.reading && p.gap && inside_syllable(&p.legacy, &text, reading.0)
                    {
                        p.gap = false;
                    }
                    if reading != p.reading {
                        p.space();
                        p.flush();
                        p.reading = reading;
                    }
                    p.space();
                    p.legacy.push_str(&text);
                }
                Verdict::Unreadable(_) => {
                    p.space();
                    p.flush();
                }
                Verdict::Other => {
                    let text = match unicode {
                        Some((text, missing)) => {
                            unreadable += missing;
                            text
                        }
                        None => raw,
                    };
                    if text.is_empty() {
                        continue;
                    }
                    p.space();
                    p.flush();
                    p.text(text);
                }
            }
        }
        p.space();
        p.flush();
        Line {
            parts: p.parts,
            unreadable,
            starts_paragraph: false,
        }
    }
}

/// Moves the rest of a syllable that wraps onto the next line back to the line it
/// starts on, when the next line starts in the same column. Word and InDesign take
/// glyph codes for Latin letters, so they break a long word anywhere.
fn rejoin_syllables(lines: impl Iterator<Item = (Line, Option<Place>)>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut last: Option<Place> = None;
    for (mut line, place) in lines {
        let wraps = matches!((last, place), (Some(l), Some(p)) if l.continues_at(&p));
        last = place;
        if wraps && out.last_mut().is_some_and(|l| take_rest(l, &mut line)) && line.parts.is_empty()
        {
            continue;
        }
        out.push(line);
    }
    out
}

/// Spaces typed to line up columns, which hide where the last one starts.
const COLUMN_SPACES: &str = "   ";

/// Moves the rest of the syllable `line` ends in from the start of `next`, and
/// returns whether there was one.
fn take_rest(line: &mut Line, next: &mut Line) -> bool {
    let (
        Some(Part::Legacy { codes, layout, .. }),
        Some(Part::Legacy {
            codes: rest,
            layout: rest_layout,
            ..
        }),
    ) = (line.parts.last_mut(), next.parts.first_mut())
    else {
        return false;
    };
    if layout != rest_layout
        || codes.contains(COLUMN_SPACES)
        || !inside_syllable(codes, rest, *layout)
    {
        return false;
    }
    let whole = format!("{codes}{rest}");
    let end = syllable_starts(&whole, *layout)
        .into_iter()
        .find(|&start| start >= codes.len())
        .map_or(rest.len(), |start| start - codes.len());
    codes.extend(rest.drain(..end));
    if rest.trim().is_empty() {
        next.parts.remove(0);
    }
    true
}

/// Whether a gap the page leaves between `legacy` and `next` falls inside a
/// syllable: a space there would leave more problems than none, as before a sign
/// or subscript. Only the last 2 syllables of `legacy` are converted again, since
/// a letter drawn with several glyphs, such as Nudi's ಯ, may read as 2 when cut.
fn inside_syllable(legacy: &str, next: &str, layout: Layout) -> bool {
    let window = legacy.char_indices().rev().nth(31).map_or(0, |(i, _)| i);
    let recent = &legacy[window..];
    let starts = syllable_starts(recent, layout);
    let Some(&from) = starts.iter().rev().nth(1).or(starts.first()) else {
        return false;
    };
    let tail = &recent[from..];
    let problems = |text: &str| {
        let c = to_unicode(text, layout, &Options::default());
        c.unknown.len() + c.malformed.len()
    };
    problems(&format!("{tail} {next}")) > problems(&format!("{tail}{next}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_start_after_a_wide_gap_or_where_a_line_rises() {
        let at = Some;
        let starts = [
            at(700.0),
            at(686.0),
            at(672.0),
            at(650.0),
            at(636.0),
            at(622.0),
            None,
            at(600.0),
            at(750.0),
            at(736.0),
        ];
        assert_eq!(
            paragraph_starts(&starts),
            [false, false, false, true, false, false, false, false, true, false]
        );
    }

    fn legacy_line(codes: &str, layout: Layout) -> Line {
        Line {
            parts: vec![Part::Legacy {
                codes: codes.to_string(),
                layout,
                kannada_digits: false,
            }],
            ..Line::default()
        }
    }

    fn rejoined(lines: &[(&str, Layout)]) -> Vec<String> {
        let place = Place {
            baseline: 700.0,
            start: 72.0,
            cell: None,
            end: 200.0,
            em: 12.0,
        };
        let lines = lines.iter().map(|&(c, l)| (legacy_line(c, l), Some(place)));
        let lines = rejoin_syllables(lines);
        let codes = |l: &Line| match &l.parts[..] {
            [Part::Legacy { codes, .. }] => codes.clone(),
            other => panic!("{other:?}"),
        };
        lines.iter().map(codes).collect()
    }

    #[test]
    fn a_syllable_wrapped_onto_the_next_line_goes_back_to_its_start() {
        let nudi = Layout::Nudi;
        // ಮೀಸಲಾತಿ, wrapped between ಲ (®) and ಾ (Á).
        assert_eq!(
            rejoined(&[("«ÄÃ¸À®", nudi), ("ÁwAiÀÄ", nudi)]),
            ["«ÄÃ¸À®Á", "wAiÀÄ"]
        );
        // ಸರ್ಕಾರ, wrapped after the base of ಸ, and a line that is only a sign.
        assert_eq!(
            rejoined(&[("PÀ£À¸", nudi), ("ÀPÁðgÀ", nudi)]),
            ["PÀ£À¸À", "PÁðgÀ"]
        );
        assert_eq!(
            rejoined(&[("PÀ£", nudi), ("À", nudi), ("ßqÀ", nudi)]),
            ["PÀ£Àß", "qÀ"]
        );
        // A sign and a space, as at the end of a table cell.
        assert_eq!(rejoined(&[("PÀ£", nudi), ("À ", nudi)]), ["PÀ£À"]);
    }

    #[test]
    fn lines_that_end_with_a_whole_syllable_or_a_space_stay_as_they_are() {
        let nudi = Layout::Nudi;
        for lines in [
            [("PÀ£ÀßqÀ", nudi), ("£ÁqÀÄ", nudi)],
            [("PÀ£ ", nudi), ("À£Á", nudi)],
            // ಮ and ಕ in columns made with spaces.
            [("ªÀÄ    P", nudi), ("ÁUÀ", nudi)],
            // A zero between letters may be a typed ಂ, but it starts this line well.
            [("PÀ", nudi), ("0qÀ", nudi)],
            [("PÀ£", nudi), ("À£Á", Layout::NudiB)],
        ] {
            assert_eq!(rejoined(&lines), lines.map(|(c, _)| c.to_string()));
        }
    }

    #[test]
    fn lines_with_no_drop_to_measure_start_no_paragraph() {
        assert_eq!(paragraph_starts(&[Some(700.0), None]), [false, false]);
        assert!(paragraph_starts(&[]).is_empty());
    }
}
