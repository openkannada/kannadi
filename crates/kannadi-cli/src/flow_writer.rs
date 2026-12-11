//! Writes a [`Document`] read from a `.doc` or `.rtf` file as UTF-8 text, 1 line per
//! paragraph and a blank line between stories. Runs in a legacy font are converted
//! in that font's layout; other runs are kept. Report rows give the output line.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use kannadi::legacy::{Layout, Options};
use kannadi_flow::{Document, Part};

use crate::convert::{convert, Direction, Kind, Settings};
use crate::report::{Report, Row};

pub fn write(doc: &Document, settings: &Settings, format: &str) -> Result<(Vec<u8>, Report)> {
    let Direction::ToUnicode(options) = settings.direction else {
        bail!("{format} files can only be converted to Unicode");
    };
    let legacy = LegacyConverter::new(settings, options);
    let mut out = String::new();
    let mut report = Report::default();
    let mut left_out: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, parts) in doc.lines(|f| settings.fonts.layout(f)).iter().enumerate() {
        let location = format!("line {}", i + 1);
        for part in parts {
            match part {
                Part::Legacy {
                    codes,
                    layout,
                    kannada_digits,
                } => out.push_str(&legacy.convert(
                    codes,
                    *layout,
                    *kannada_digits,
                    &location,
                    &mut report,
                )),
                Part::Text(text) => out.push_str(text),
                Part::NoTable { font, text } => {
                    *left_out.entry(&doc.fonts[*font].name).or_default() += text.chars().count();
                }
            }
        }
        out.push('\n');
    }
    for (font, count) in left_out {
        report.rows.push(Row {
            location: format!("font {font}"),
            kind: Kind::NotConverted,
            detail: format!(
                "{count} characters in a legacy font whose layout this tool has no table for, \
                 left out"
            ),
            context: String::new(),
        });
    }
    Ok((out.into_bytes(), report))
}

/// Converts the legacy parts kannadi-flow reads, with Kannada digits for text in
/// the `k` fonts, which draw them.
pub struct LegacyConverter {
    latin_digits: Settings,
    kannada_digits: Settings,
}

impl LegacyConverter {
    pub fn new(settings: &Settings, options: Options) -> Self {
        let with = |kannada_digits: bool| Settings {
            direction: Direction::ToUnicode(Options {
                kannada_digits: options.kannada_digits || kannada_digits,
                ..options
            }),
            ..settings.clone()
        };
        Self {
            latin_digits: with(false),
            kannada_digits: with(true),
        }
    }

    /// The Unicode text of `codes`, with a report row at `location` for each issue.
    pub fn convert(
        &self,
        codes: &str,
        layout: Layout,
        kannada_digits: bool,
        location: &str,
        report: &mut Report,
    ) -> String {
        let settings = if kannada_digits {
            &self.kannada_digits
        } else {
            &self.latin_digits
        };
        let converted = convert(codes, layout, settings);
        report.rows.extend(
            converted
                .issues
                .iter()
                .map(|issue| Row::new(location.to_string(), issue)),
        );
        converted.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kannadi::legacy::Layout;
    use kannadi_flow::{Font, Run, Story};

    fn doc(fonts: &[&str], paragraphs: Vec<Vec<(Option<usize>, &str)>>) -> Document {
        let mut story = Story::new("body");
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
        Document {
            fonts: fonts
                .iter()
                .map(|n| Font {
                    name: n.to_string(),
                })
                .collect(),
            stories: vec![story],
        }
    }

    fn run(doc: &Document) -> (String, Report) {
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        let (out, report) = write(doc, &settings, "Word").unwrap();
        (String::from_utf8(out).unwrap(), report)
    }

    const FONTS: [&str; 6] = [
        "Times New Roman",
        "Nudi 01 e",
        "BRH Kannada",
        "AkrutiKndPadma",
        "Shree-Kan-0851",
        "Nudi 04 k",
    ];

    #[test]
    fn legacy_runs_convert_in_their_layout_and_others_stay() {
        let d = doc(
            &FONTS,
            vec![vec![
                (Some(1), "PÀ"),
                (Some(0), " Office 12 "),
                (Some(3), "dâ}â"),
                (None, " PÀ"),
            ]],
        );
        let (text, report) = run(&d);
        assert_eq!(text, "ಕ Office 12 ಕನ PÀ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_word_split_across_runs_of_1_layout_converts_whole() {
        // ಕಿ is P then the vowel sign at C2 in Nudi; Baraha shares the layout.
        let d = doc(&FONTS, vec![vec![(Some(1), "P"), (Some(2), "Â")]]);
        let (text, report) = run(&d);
        assert_eq!(text, "ಕಿ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn unicode_in_a_legacy_run_is_kept_and_symbol_codes_are_read() {
        let d = doc(
            &FONTS,
            vec![vec![(Some(1), "\u{F050}\u{F0C0} ಕನ್ನಡ ā क PÀ")]],
        );
        let (text, report) = run(&d);
        assert_eq!(text, "ಕ ಕನ್ನಡ ā क ಕ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn k_fonts_draw_kannada_digits() {
        let d = doc(&FONTS, vec![vec![(Some(5), "12")], vec![(Some(1), "12")]]);
        assert_eq!(run(&d).0, "೧೨\n12\n");
    }

    #[test]
    fn problems_are_reported_by_output_line_and_no_table_fonts_left_out() {
        let mut d = doc(
            &FONTS,
            vec![vec![(Some(0), "English")], vec![(Some(1), "PÀ Á")]],
        );
        let mut notes = Story::new("footnotes");
        notes.paragraphs = vec![vec![
            Run {
                font: Some(4),
                text: "abc".into(),
            },
            Run {
                font: Some(1),
                text: "\u{F5}".into(),
            },
        ]];
        d.stories.push(notes);
        let (text, report) = run(&d);
        assert_eq!(text, "English\nಕ ಾ\n\n\u{F5}\n");
        let rows: Vec<(&str, Kind)> = report
            .rows
            .iter()
            .map(|r| (r.location.as_str(), r.kind))
            .collect();
        assert_eq!(
            rows,
            [
                ("line 2", Kind::Malformed),
                ("line 4", Kind::UnknownGlyph),
                ("font Shree-Kan-0851", Kind::NotConverted),
            ]
        );
        assert!(report.rows[2].detail.starts_with("3 characters"));
    }

    #[test]
    fn added_legacy_fonts_are_read_in_their_layout() {
        let d = doc(&["House Font"], vec![vec![(Some(0), "dâ}â")]]);
        let mut settings = Settings::new(Direction::ToUnicode(Options::default()));
        settings.fonts.extra_legacy = vec![("house font".into(), Layout::Akruti)];
        let (out, _) = write(&d, &settings, "Word").unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "ಕನ\n");
    }

    #[test]
    fn to_nudi_is_refused() {
        let settings = Settings::new(Direction::ToNudi);
        let err = write(&doc(&FONTS, Vec::new()), &settings, "RTF").unwrap_err();
        assert!(err.to_string().contains("RTF files can only"), "{err}");
    }
}
