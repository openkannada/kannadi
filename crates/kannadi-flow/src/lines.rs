//! A [`Document`] as output lines, each run sorted by how its font is read.

use kannadi::legacy::{draws_kannada_digits, is_legacy_font, windows_1252_byte, Layout};

use crate::{glyph_code, Document};

/// A piece of 1 output line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Glyph codes to convert in `layout`, joined across runs that share the
    /// layout and the digits, so a syllable split between runs converts whole.
    /// `kannada_digits` is true for fonts that draw Kannada digits at the ASCII
    /// digit codes.
    Legacy {
        codes: String,
        layout: Layout,
        kannada_digits: bool,
    },
    /// Text to keep as it is, joined across runs in 1 font. `font` is its index in
    /// [`Document::fonts`], or `None` for a run with no font and for characters in
    /// a legacy run that are not glyph codes, such as Unicode Kannada.
    #[non_exhaustive]
    Text { font: Option<usize>, text: String },
    /// A run in a legacy font with no table, by its index in
    /// [`Document::fonts`]. Each run is its own part.
    NoTable { font: usize, text: String },
}

/// How the runs in 1 font are read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Legacy(Layout, bool),
    NoTable,
    Text,
}

impl Document {
    /// The document as lines: 1 per paragraph, and an empty line between
    /// stories. `layout` gives the layout of a font name, or `None` for any
    /// other font; [`kannadi::legacy::font_layout`] is the usual choice. A font
    /// with no layout that [`kannadi::legacy::is_legacy_font`] knows gives
    /// [`Part::NoTable`].
    pub fn lines(&self, layout: impl Fn(&str) -> Option<Layout>) -> Vec<Vec<Part>> {
        let mut lines = Vec::new();
        for (i, (_, story)) in self.story_lines(layout).enumerate() {
            if i > 0 {
                lines.push(Vec::new());
            }
            lines.extend(story);
        }
        lines
    }

    /// The lines of each story, as [`Document::lines`] gives them, with its name.
    pub fn story_lines(
        &self,
        layout: impl Fn(&str) -> Option<Layout>,
    ) -> impl Iterator<Item = (&'static str, Vec<Vec<Part>>)> + '_ {
        let readings: Vec<Reading> = self
            .fonts
            .iter()
            .map(|f| match layout(&f.name) {
                Some(l) => Reading::Legacy(l, draws_kannada_digits(&f.name)),
                None if is_legacy_font(&f.name) => Reading::NoTable,
                None => Reading::Text,
            })
            .collect();
        self.stories.iter().map(move |story| {
            let mut lines = Vec::new();
            for paragraph in &story.paragraphs {
                let mut line = Line::default();
                for run in paragraph {
                    match run.font.and_then(|f| Some((f, *readings.get(f)?))) {
                        Some((_, Reading::Legacy(layout, digits))) => {
                            for c in run.text.chars() {
                                let code = glyph_code(c);
                                if windows_1252_byte(code).is_some() {
                                    line.legacy(code, layout, digits);
                                } else {
                                    line.text(c, None);
                                }
                            }
                        }
                        Some((font, Reading::NoTable)) => line.parts.push(Part::NoTable {
                            font,
                            text: run.text.clone(),
                        }),
                        other => {
                            let font = other.map(|(font, _)| font);
                            run.text.chars().for_each(|c| line.text(c, font));
                        }
                    }
                }
                lines.push(line.parts);
            }
            (story.name, lines)
        })
    }
}

#[derive(Default)]
struct Line {
    parts: Vec<Part>,
}

impl Line {
    fn legacy(&mut self, code: char, layout: Layout, digits: bool) {
        match self.parts.last_mut() {
            Some(Part::Legacy {
                codes,
                layout: l,
                kannada_digits: d,
            }) if *l == layout && *d == digits => codes.push(code),
            _ => self.parts.push(Part::Legacy {
                codes: code.to_string(),
                layout,
                kannada_digits: digits,
            }),
        }
    }

    fn text(&mut self, c: char, font: Option<usize>) {
        match self.parts.last_mut() {
            Some(Part::Text { font: f, text }) if *f == font => text.push(c),
            _ => self.parts.push(Part::Text {
                font,
                text: c.to_string(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use kannadi::legacy::font_layout;

    use super::*;
    use crate::{Font, Run, Story};

    const FONTS: [&str; 6] = [
        "Times New Roman",
        "Nudi 01 e",
        "BRH Kannada",
        "AkrutiKndPadma",
        "Shree-Kan-0851",
        "Nudi 04 k",
    ];

    fn story(name: &'static str, paragraphs: Vec<Vec<(Option<usize>, &str)>>) -> Story {
        let mut story = Story::new(name);
        story.paragraphs = paragraphs
            .into_iter()
            .map(|p| {
                p.into_iter()
                    .map(|(font, text)| Run {
                        font,
                        text: text.to_string(),
                    })
                    .collect()
            })
            .collect();
        story
    }

    fn doc(stories: Vec<Story>) -> Document {
        Document {
            fonts: FONTS
                .iter()
                .map(|n| Font {
                    name: n.to_string(),
                })
                .collect(),
            stories,
        }
    }

    fn legacy(codes: &str, layout: Layout, kannada_digits: bool) -> Part {
        Part::Legacy {
            codes: codes.into(),
            layout,
            kannada_digits,
        }
    }

    fn text(font: Option<usize>, t: &str) -> Part {
        Part::Text {
            font,
            text: t.into(),
        }
    }

    #[test]
    fn runs_sort_by_font_and_join_by_layout() {
        let d = doc(vec![story(
            "body",
            vec![vec![
                (Some(1), "P"),
                (Some(2), "À"),
                (Some(0), " Off"),
                (Some(0), "ice "),
                (None, "12 "),
                (Some(3), "dâ"),
                (Some(5), "12"),
            ]],
        )]);
        assert_eq!(
            d.lines(font_layout),
            [vec![
                legacy("PÀ", Layout::Nudi, false),
                text(Some(0), " Office "),
                text(None, "12 "),
                legacy("dâ", Layout::Akruti, false),
                legacy("12", Layout::Nudi, true),
            ]]
        );
    }

    #[test]
    fn e_and_k_fonts_of_1_layout_stay_apart() {
        let d = doc(vec![story(
            "body",
            vec![vec![(Some(1), "12"), (Some(5), "12")]],
        )]);
        assert_eq!(
            d.lines(font_layout),
            [vec![
                legacy("12", Layout::Nudi, false),
                legacy("12", Layout::Nudi, true),
            ]]
        );
    }

    #[test]
    fn unicode_in_a_legacy_run_is_kept_and_symbol_codes_are_read() {
        let d = doc(vec![story(
            "body",
            vec![vec![(Some(1), "\u{F050}\u{F0C0} ಕ ā")]],
        )]);
        assert_eq!(
            d.lines(font_layout),
            [vec![
                legacy("PÀ ", Layout::Nudi, false),
                text(None, "ಕ"),
                legacy(" ", Layout::Nudi, false),
                text(None, "ā"),
            ]]
        );
    }

    #[test]
    fn no_table_runs_stand_alone_and_break_a_legacy_join() {
        let d = doc(vec![story(
            "body",
            vec![vec![(Some(1), "P"), (Some(4), ""), (Some(1), "À")]],
        )]);
        assert_eq!(
            d.lines(font_layout),
            [vec![
                legacy("P", Layout::Nudi, false),
                Part::NoTable {
                    font: 4,
                    text: String::new(),
                },
                legacy("À", Layout::Nudi, false),
            ]]
        );
    }

    #[test]
    fn stories_are_apart_by_an_empty_line_and_bad_font_indexes_are_text() {
        let d = doc(vec![
            story("body", vec![vec![(Some(0), "a")], vec![]]),
            story("footnotes", vec![vec![(Some(99), "PÀ")]]),
        ]);
        assert_eq!(
            d.lines(font_layout),
            [
                vec![text(Some(0), "a")],
                vec![],
                vec![],
                vec![text(None, "PÀ")]
            ]
        );
        let stories: Vec<_> = d.story_lines(font_layout).collect();
        assert_eq!(stories[0], ("body", vec![vec![text(Some(0), "a")], vec![]]));
        assert_eq!(stories[1], ("footnotes", vec![vec![text(None, "PÀ")]]));
    }

    #[test]
    fn the_caller_decides_each_font_layout() {
        let d = doc(vec![story("body", vec![vec![(Some(0), "dâ")]])]);
        let lines = d.lines(|name| (name == "Times New Roman").then_some(Layout::Akruti));
        assert_eq!(lines, [vec![legacy("dâ", Layout::Akruti, false)]]);
    }
}
