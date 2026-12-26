//! Reads Word 97 to 2003 `.doc` and RTF files as stories of paragraphs, each a
//! list of runs with the font they are set in, and sorts the runs into legacy
//! Kannada font text and other text with [`Document::lines`]. Legacy runs hold
//! their glyph codes as the Windows-1252 characters of those codes. With the
//! `pdf` feature, `pdf::read` reads PDF files into lines of the same [`Part`]s.
//!
//! ```
//! use kannadi::legacy::{font_layout, Layout};
//! use kannadi_flow::Part;
//!
//! let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Nudi 01 e;}{\f1 Arial;}}\f0 P\'c0\f1  12\par}";
//! let document = kannadi_flow::read(rtf).unwrap();
//! let lines = document.lines(font_layout);
//! assert_eq!(
//!     lines[0][0],
//!     Part::Legacy { codes: "PÀ".into(), layout: Layout::Nudi, kannada_digits: false }
//! );
//! assert!(matches!(&lines[0][1], Part::Text { font: Some(1), text, .. } if text == " 12"));
//! ```

pub mod doc;
mod lines;
#[cfg(feature = "pdf")]
pub mod pdf;
pub mod rtf;

pub use lines::Part;

use std::collections::HashMap;

use anyhow::Result;

/// Reads a `.doc` or RTF file, told apart by their first bytes: RTF starts with
/// `{\rtf`, and anything else is read as a Word compound file.
pub fn read(bytes: &[u8]) -> Result<Document> {
    if bytes.starts_with(b"{\\rtf") {
        rtf::read(bytes)
    } else {
        doc::read(bytes)
    }
}

/// A font from the document's font table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Font {
    pub name: String,
}

impl Font {
    /// The font with the name a file gives, with no spaces around it and 1 between words.
    fn named(name: &str) -> Font {
        Font {
            name: name.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }
}

/// Text in 1 font.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Run {
    /// Index into [`Document::fonts`], or `None` when the file names no font.
    pub font: Option<usize>,
    pub text: String,
}

/// The [`Story::name`] of each header and each footer.
pub(crate) const HEADER: &str = "header";
pub(crate) const FOOTER: &str = "footer";

/// A part of the document with its own text, such as the body, the footnotes or
/// 1 header. `name` is "body", "footnotes", "header", "footer", "comments",
/// "endnotes", "text boxes" or "header text boxes". A `.doc` file may also have
/// "note separators", for text typed where Word draws the line above notes, and has
/// "headers and footers" when it does not say where each one starts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Story {
    pub name: &'static str,
    pub paragraphs: Vec<Vec<Run>>,
}

/// The font table and the stories of a file, in the order the file holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub fonts: Vec<Font>,
    pub stories: Vec<Story>,
}

impl Story {
    /// An empty story named `name`, with 1 open paragraph.
    pub fn new(name: &'static str) -> Self {
        Story {
            name,
            paragraphs: vec![Vec::new()],
        }
    }

    /// Adds `c` to the open paragraph, joining the last run when the font is the same.
    pub(crate) fn push(&mut self, font: Option<usize>, c: char) {
        let paragraph = self.paragraphs.last_mut().expect("a story has a paragraph");
        match paragraph.last_mut() {
            Some(run) if run.font == font => run.text.push(c),
            _ => paragraph.push(Run {
                font,
                text: c.to_string(),
            }),
        }
    }

    pub(crate) fn end_paragraph(&mut self) {
        self.paragraphs.push(Vec::new());
    }

    /// True when no paragraph holds text.
    pub(crate) fn is_empty(&self) -> bool {
        self.paragraphs
            .iter()
            .all(|p| p.iter().all(|r| r.text.is_empty()))
    }

    /// Drops the empty paragraphs at the end, such as the one left open after the
    /// last paragraph mark.
    pub(crate) fn finish(&mut self) {
        while self.paragraphs.len() > 1 && self.paragraphs.last().is_some_and(Vec::is_empty) {
            self.paragraphs.pop();
        }
    }
}

/// The headers and footers of a file, each with its place in it. One with no text,
/// or that repeats another as every section may, is never held, so a file with
/// millions of them takes little memory.
#[derive(Default)]
pub(crate) struct Headers(HashMap<Story, usize>);

impl Headers {
    pub(crate) fn add(&mut self, story: Story) {
        if !story.is_empty() {
            let place = self.0.len();
            self.0.entry(story).or_insert(place);
        }
    }

    /// In file order, with the footers after the rest.
    pub(crate) fn into_stories(self) -> impl Iterator<Item = Story> {
        let mut stories: Vec<_> = self.0.into_iter().collect();
        stories.sort_unstable_by_key(|(story, place)| (story.name == FOOTER, *place));
        stories.into_iter().map(|(story, _)| story)
    }
}

/// A symbol font's character at U+F020 to U+F0FF, as Word stores it, back to the
/// Windows-1252 character of its code; any other character unchanged.
pub(crate) fn glyph_code(c: char) -> char {
    match u32::from(c) {
        code @ 0xF020..=0xF0FF => {
            let byte = (code - 0xF000) as u8;
            kannadi::legacy::windows_1252_char(byte)
        }
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_join_by_font_and_paragraphs_close() {
        let mut story = Story::new("body");
        for (font, c) in [(Some(0), 'a'), (Some(0), 'b'), (None, 'c')] {
            story.push(font, c);
        }
        story.end_paragraph();
        story.end_paragraph();
        story.finish();
        assert_eq!(story.paragraphs.len(), 1);
        assert_eq!(story.paragraphs[0].len(), 2);
        assert_eq!(story.paragraphs[0][0].text, "ab");
        assert!(!story.is_empty());
    }

    #[test]
    fn symbol_font_codes_read_as_their_byte() {
        assert_eq!(glyph_code('\u{F050}'), 'P');
        assert_eq!(glyph_code('\u{F0C0}'), 'À');
        assert_eq!(glyph_code('\u{F092}'), '\u{2019}');
        assert_eq!(glyph_code('\u{0C95}'), '\u{0C95}');
        assert_eq!(glyph_code('\u{F01F}'), '\u{F01F}');
    }
}
