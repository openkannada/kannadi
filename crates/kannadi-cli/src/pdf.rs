//! PDF files, read for their text by [`kannadi_flow::pdf`] and written as UTF-8
//! text: legacy runs are converted, other text is kept, and pages are separated
//! by a form feed. What the reader left out goes in the report.

use anyhow::{bail, Result};
use kannadi_flow::pdf::{self, Problem};
use kannadi_flow::Part;

use crate::convert::{Direction, Kind, Settings};
use crate::flow_writer::LegacyConverter;
use crate::report::{Report, Row};

/// The most a single page or font stream may decompress to.
const LIMIT: usize = 64 << 20;

pub fn convert_file(bytes: &[u8], settings: &Settings) -> Result<(Vec<u8>, Report)> {
    convert_with_limit(bytes, settings, LIMIT)
}

fn convert_with_limit(
    bytes: &[u8],
    settings: &Settings,
    page_limit: usize,
) -> Result<(Vec<u8>, Report)> {
    let Direction::ToUnicode(options) = settings.direction else {
        bail!("PDF files can only be converted to Unicode");
    };
    let pdf = pdf::read_with_limit(bytes, &|font| settings.fonts.layout(font), page_limit)?;
    let mut report = Report::default();
    for problem in pdf.problems {
        let (location, detail) = match problem {
            Problem::Page { number, detail } => (format!("page {number}"), detail),
            Problem::Font { name, reason } => (format!("font {name}"), reason.to_string()),
            other => ("file".to_string(), format!("{other:?}")),
        };
        report.rows.push(not_converted(location, detail));
    }
    let legacy = LegacyConverter::new(options);
    let mut out = String::new();
    for (i, page) in pdf.pages.iter().enumerate() {
        if i > 0 {
            out.push('\u{0C}');
        }
        for (l, line) in page.lines.iter().enumerate() {
            let location = format!("page {}, line {}", page.number, l + 1);
            let mut text = String::new();
            for part in &line.parts {
                match part {
                    Part::Legacy {
                        codes,
                        layout,
                        kannada_digits,
                    } => text.push_str(&legacy.convert(
                        codes,
                        *layout,
                        *kannada_digits,
                        &location,
                        &mut report,
                    )),
                    Part::Text { text: t, .. } | Part::NoTable { text: t, .. } => text.push_str(t),
                }
            }
            if line.unreadable > 0 {
                report.rows.push(not_converted(
                    location,
                    format!(
                        "{} glyphs with no Unicode text, shown as U+FFFD",
                        line.unreadable
                    ),
                ));
            }
            out.push_str(text.trim_end());
            out.push('\n');
        }
    }
    Ok((out.into_bytes(), report))
}

fn not_converted(location: String, detail: String) -> Row {
    Row {
        location,
        kind: Kind::NotConverted,
        detail,
        context: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kannadi::legacy::{Layout, Options};
    use kannadi_flow::pdf::FontProblem;
    use lopdf::{dictionary, Dictionary, Document, Object, Stream};

    /// A 1-page PDF with the given fonts and content stream.
    fn pdf(fonts: Vec<(&str, Dictionary)>, content: &[u8]) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let mut font_refs = Dictionary::new();
        for (name, font) in fonts {
            let id = doc.add_object(font);
            font_refs.set(name, Object::Reference(id));
        }
        let contents = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "Contents" => contents,
            "Resources" => dictionary! { "Font" => font_refs },
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    fn simple_font(name: &str) -> Dictionary {
        dictionary! {
            "Type" => "Font",
            "Subtype" => "TrueType",
            "BaseFont" => name,
            "Encoding" => "WinAnsiEncoding",
            "FirstChar" => 32,
            "Widths" => vec![Object::Integer(500); 224],
        }
    }

    fn run(bytes: &[u8]) -> (String, Report) {
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        let (out, report) = convert_file(bytes, &settings).unwrap();
        (String::from_utf8(out).unwrap(), report)
    }

    const KANNADA: &[u8] = b"P\xC0\xA3\xC0\xDFq\xC0";

    #[test]
    fn a_pdf_that_needs_a_password_fails_and_writes_nothing() {
        use lopdf::{EncryptionState, EncryptionVersion, Permissions};
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj ET";
        let plain = pdf(vec![("F1", simple_font("Nudi 01 e"))], content);
        let mut doc = Document::load_mem(&plain).unwrap();
        let id = Object::string_literal(b"0123456789abcdef");
        doc.trailer.set("ID", vec![id.clone(), id]);
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: "user",
            key_length: 128,
            permissions: Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        let e = convert_file(&bytes, &settings).unwrap_err();
        assert!(format!("{e:#}").contains("needs a password"), "{e:#}");
    }

    #[test]
    fn strings_overprinted_for_bold_are_read_once() {
        let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj -0.24 -0.24 Td (");
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj 0.24 0 Td (");
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj 100 0 Td (");
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj ET");
        let (text, _) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &content));
        assert_eq!(text, "ಕನ್ನಡ ಕನ್ನಡ\n");
    }

    /// The pattern of the heading of a panchayat's file list (haveri, Ghostscript
    /// 8.15): each phrase is drawn 4 times, a quarter point apart, in pieces.
    #[test]
    fn a_phrase_drawn_again_in_pieces_is_read_once() {
        let phrase = b"[(P\xC0) -6 (\xA3\xC0\xDF) -8 (q\xC0) -300 (P\xC0)] TJ ";
        let mut content = b"BT /F1 12 Tf 72 700 Td ".to_vec();
        for (i, step) in ["-0.24 -0.24 Td ", "0.24 0 Td ", "-0.24 0.24 Td ", ""]
            .iter()
            .enumerate()
        {
            content.extend_from_slice(phrase);
            if i == 3 {
                content.extend_from_slice(b"80 0 Td (q\xC0) Tj ");
            }
            content.extend_from_slice(step.as_bytes());
        }
        content.extend_from_slice(b"ET");
        let (text, _) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &content));
        assert_eq!(text, "ಕನ್ನಡ ಕ ಡ\n");
    }

    /// A list of farmers printed twice in place (Khanapur, 2023), with the head
    /// stroke C0 and the subscripts in strings of their own that have no width.
    #[test]
    fn a_copy_takes_its_strings_of_no_width_with_it() {
        let mut font = simple_font("Nudi 01 e");
        let widths = font.get_mut(b"Widths").unwrap().as_array_mut().unwrap();
        widths[0xC0 - 32] = 0.into();
        widths[0xDF - 32] = 0.into();
        let line = b"(P) Tj (\xC0) Tj (\xA3) Tj (\xC0) Tj (\xDF) Tj (q) Tj (\xC0) Tj ";
        let mut content = b"BT /F1 12 Tf 72 700 Td ".to_vec();
        content.extend_from_slice(line);
        content.extend_from_slice(b"1 0 0 1 72 700 Tm ");
        content.extend_from_slice(line);
        content.extend_from_slice(b"ET");
        let (text, _) = run(&pdf(vec![("F1", font)], &content));
        assert_eq!(text, "ಕನ್ನಡ\n");
    }

    #[test]
    fn a_word_gap_after_a_copy_is_kept() {
        // ಕನ್ನ with its subscript drawn twice, then ಡ.
        let mut font = simple_font("Nudi 01 e");
        let widths = font.get_mut(b"Widths").unwrap().as_array_mut().unwrap();
        widths[0xDF - 32] = 0.into();
        let content = b"BT /F1 12 Tf 72 700 Td [(P\xC0\xA3\xC0) (\xDF) (\xDF) -300 (q\xC0)] TJ ET";
        let (text, _) = run(&pdf(vec![("F1", font)], content));
        assert_eq!(text, "ಕನ್ನ ಡ\n");
        // A copy of ಕ and its space, then the next word: 1 space.
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0 ) Tj 0 0 Td [(P\xC0 ) -300 (q\xC0)] TJ ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], content));
        assert_eq!(text, "ಕ ಡ\n");
        // The gap is after 2 copies, and the copy of ಡ takes it.
        let content = b"BT /F1 12 Tf 72 700 Td [(P\xC0) -300 (q\xC0)] TJ \
            0 0 Td [(P\xC0) -300 (q\xC0) (\xA3\xC0)] TJ ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], content));
        assert_eq!(text, "ಕ ಡನ\n");
        // A new line drops the gap.
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 0 0 Td [(P\xC0) -300] TJ \
            0 -14 Td (q\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], content));
        assert_eq!(text, "ಕ\nಡ\n");
    }

    #[test]
    fn strings_in_a_font_with_no_widths_are_not_taken_for_copies() {
        let mut font = simple_font("Nudi 01 e");
        font.set("Widths", vec![Object::Integer(0); 224]);
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj (\xA3\xC0) Tj (P\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", font)], content));
        assert_eq!(text, "ಕನಕ\n");
    }

    #[test]
    fn a_syllable_wrapped_onto_the_next_line_is_joined() {
        // ಮೀಸಲಾತಿ in a narrow column, wrapped before ಾ.
        let content =
            b"BT /F1 12 Tf 72 700 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj 0 -14 Td (\xC1w) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], content));
        assert_eq!(text, "ಮೀಸಲಾ\nತಿ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_wrapped_syllable_joins_only_its_own_table_cell() {
        let read = |content: &[u8]| run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], content)).0;
        // The first cell wraps, and the row's last cell is ಕ.
        let first = b"BT /F1 12 Tf 72 700 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj 50 0 Td (P\xC0) Tj \
            -50 -14 Td (\xC1w) Tj ET";
        assert_eq!(read(first), "ಮೀಸಲ ಕ\nಾತಿ\n");
        // A justified line, with a gap of 0.93 of the font size between words.
        let justified =
            b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 23.2 0 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj \
            -23.2 -14 Td (\xC1w) Tj ET";
        assert_eq!(read(justified), "ಕ ಮೀಸಲಾ\nತಿ\n");
        // The last cell wraps, a little to the left as centered text does.
        let last = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 48 0 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj \
            -2 -14 Td (\xC1w) Tj ET";
        assert_eq!(read(last), "ಕ ಮೀಸಲಾ\nತಿ\n");
        // A paragraph with its first line indented by half an inch.
        let indented =
            b"BT /F1 12 Tf 108 700 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj -36 -14 Td (\xC1w) Tj ET";
        assert_eq!(read(indented), "ಮೀಸಲಾ\nತಿ\n");
        // ಕ is centered between the 2 lines of the first cell, on a line of its own.
        let centered =
            b"BT /F1 12 Tf 72 700 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj 228 -7 Td (P\xC0) Tj \
            -228 -7 Td (\xC1w) Tj ET";
        assert_eq!(read(centered), "ಮೀಸಲ\nಕ\nಾತಿ\n");
        // The next line is in a column to the right.
        let right = b"BT /F1 12 Tf 72 700 Td (\xAB\xC4\xC3\xB8\xC0\xAE) Tj \
            100 -14 Td (\xC1w) Tj ET";
        assert_eq!(read(right), "ಮೀಸಲ\nಾತಿ\n");
    }

    #[test]
    fn a_string_repeated_further_away_or_in_another_font_is_kept() {
        let mut content = b"BT /F1 10 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj 1.5 0 Td (");
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj /F2 10 Tf 0 0 Td (");
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj ET");
        let fonts = vec![
            ("F1", simple_font("Nudi 01 e")),
            ("F2", simple_font("BRH Kannada")),
        ];
        let (text, _) = run(&pdf(fonts, &content));
        assert_eq!(text.matches("ಕನ್ನಡ").count(), 3, "{text}");
    }

    /// ರಹೀಮ್ ಖಾನ್, from a Legislative Assembly member page of 2011, in a font whose
    /// name the PDF dropped. Its `Differences` list names ಂ's code `c129`.
    #[test]
    fn a_hidden_font_in_the_assembly_layout_is_read_by_its_text() {
        let mut font = simple_font("TTE10AECA0t00");
        font.set(
            "Encoding",
            dictionary! { "Differences" => vec![Object::Integer(1), Object::Name(b"c129".to_vec())] },
        );
        let content =
            b"BT /F1 12 Tf 72 700 Td (\xA4\xD0\xCD\xD3\xC0\xD0\xA6\xFD \x94\xD1\xB9\xFD) Tj \
            0 -20 Td (\xB3\xD0\x01\xB7\xD9\x01\xA6\xD0\xD4 \xCC\xD9\xCA\xD0\xA4\xD0\xD4 \
            \xC0\xD9\xD6\xCC\xD0\xC0\xD0\xD4\xB7\xFD \x94\xD1\xB9\xFD) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", font)], content));
        assert_eq!(text, "ರಹೀಮ್ ಖಾನ್\nತಂದೆಯ ಹೆಸರು ಮೊಹಮದ್ ಖಾನ್\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn named_legacy_fonts_convert_and_others_stay() {
        let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj /F2 12 Tf 60 0 Td (Office) Tj ET");
        let fonts = vec![
            ("F1", simple_font("ABCDEF+BRHKannada")),
            ("F2", simple_font("Arial")),
        ];
        let (text, report) = run(&pdf(fonts, &content));
        assert_eq!(text, "ಕನ್ನಡ Office\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn named_legacy_fonts_without_an_encoding_give_raw_codes() {
        let mut font = simple_font("BRHKannada");
        font.remove(b"Encoding");
        let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj ET");
        let (text, _) = run(&pdf(vec![("F1", font)], &content));
        assert_eq!(text, "ಕನ್ನಡ\n");
    }

    #[test]
    fn fragments_join_and_wide_gaps_are_spaces() {
        // Each glyph is 6 units wide at 12 points: "P\xC0" ends at 12.
        let content =
            b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 12 0 Td (\xA3\xC0\xDF) Tj 18 0 Td (q\xC0) Tj \
                        30 0 Td (P\xC0) Tj 0 -14 Td (q\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕನ್ನಡ ಕ\nಡ\n");
    }

    #[test]
    fn a_font_with_a_hidden_name_is_found_by_its_text() {
        let (doc, font) = cid_font(None);
        let shown = "<0001000200030002000400010002>".repeat(6);
        let content = format!("BT /F1 12 Tf 72 700 Td {shown} Tj ET");
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
        assert!(text.starts_with("ಕನ ಕಕನ ಕ"), "{text:?}");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn cid_widths_place_word_gaps() {
        // With W, the 8 glyphs of a word take 24 units at 12 points; with DW alone, 48.
        let (doc, font) = cid_font(Some(vec![1.into(), vec![Object::Integer(250); 4].into()]));
        let word = "<00010002000300020001000200030002>";
        let shown = format!("{word} Tj 30 0 Td ").repeat(3);
        let content = format!("BT /F1 12 Tf 72 700 Td {shown} ET");
        let (text, _) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
        assert!(text.starts_with("ಕನಕನ ಕನಕನ"), "{text:?}");
    }

    /// A CID font with a hidden name whose ToUnicode map gives Nudi codes for
    /// CIDs 1 to 4: P, À, £ and a space.
    fn cid_font(widths: Option<Vec<Object>>) -> (Document, Dictionary) {
        let cmap = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
4 beginbfchar\n<0001> <0050>\n<0002> <00C0>\n<0003> <00A3>\n<0004> <0020>\nendbfchar\n\
endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
        let mut descendant = dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "CIDFont+F1", "DW" => 500,
        };
        if let Some(w) = widths {
            descendant.set("W", w);
        }
        let mut doc = Document::with_version("1.5");
        let d = doc.add_object(descendant);
        let t = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
        let font = dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "CIDFont+F1",
            "Encoding" => "Identity-H", "DescendantFonts" => vec![d.into()], "ToUnicode" => t,
        };
        (doc, font)
    }

    #[test]
    fn text_in_forms_is_read_where_the_forms_place_it() {
        let mut doc = Document::with_version("1.5");
        let font = doc.add_object(simple_font("BRHKannada"));
        let mut form_text = b"BT /K 12 Tf 72 700 Td (".to_vec();
        form_text.extend_from_slice(KANNADA);
        form_text.extend_from_slice(b") Tj ET");
        let mut form = |matrix: Vec<Object>| {
            doc.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Form", "Matrix" => matrix,
                    "Resources" => dictionary! { "Font" => dictionary! { "K" => font } },
                },
                form_text.clone(),
            ))
        };
        let identity = form(vec![
            1.into(),
            0.into(),
            0.into(),
            1.into(),
            0.into(),
            0.into(),
        ]);
        let lower = form(vec![
            1.into(),
            0.into(),
            0.into(),
            1.into(),
            0.into(),
            (-20).into(),
        ]);
        let upper = form(vec![
            1.into(),
            0.into(),
            0.into(),
            1.into(),
            0.into(),
            20.into(),
        ]);
        let pages = doc.new_object_id();
        let contents = doc.add_object(Stream::new(
            dictionary! {},
            b"/X1 Do /X1 Do /X2 Do /X1 Do /X3 Do /X1 Do".to_vec(),
        ));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => contents,
            "Resources" => dictionary! { "XObject" => dictionary! { "X1" => identity, "X2" => lower, "X3" => upper } },
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let (text, _) = run(&bytes);
        assert_eq!(text, "ಕನ್ನಡ\nಕನ್ನಡ\nಕನ್ನಡ\n");
    }

    #[test]
    fn small_vertical_moves_and_tj_gaps() {
        let content =
            b"BT /F1 12 Tf 72 700 Td (P) Tj 6 -2 Td (\xC0) Tj [(P\xC0) -300 (P\xC0)] TJ ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕಕ ಕ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn ascii_text_in_other_fonts_is_never_converted() {
        let content = b"BT /F1 12 Tf 72 700 Td (Qa Qa Qa Qa Qa Qa Qa) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("Arial"))], content));
        assert_eq!(text, "Qa Qa Qa Qa Qa Qa Qa\n");
    }

    #[test]
    fn a_named_font_whose_text_does_not_convert_is_reported() {
        let content =
            b"BT /F1 12 Tf 72 700 Td (The quick brown fox jumps over the lazy dog again) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("BRH Kannada"))], content));
        assert_eq!(report.rows[0].detail, FontProblem::Renumbered.to_string());
        assert_eq!(text, "\n");
    }

    #[test]
    fn a_renumbered_named_font_is_read_through_its_map() {
        // Codes from ! up, mapped back to the Nudi codes of ಕನ್ನಡ by ToUnicode.
        let cmap = b"/CMapName //ABCDEF+Nudi01k def\nbegincmap\n\
            5 beginbfchar\n<21> <0050>\n<22> <00C0>\n<23> <00A3>\n<24> <00DF>\n<25> <0071>\nendbfchar\nendcmap\n";
        for words in [4, 1] {
            let mut doc = Document::with_version("1.5");
            let map = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
            let mut font = simple_font("ABCDEF+Nudi01k");
            font.set("ToUnicode", map);
            let shown = "!\"#\"$%\" ".repeat(words);
            let content = format!("BT /F1 12 Tf 72 700 Td ({shown}) Tj ET");
            let (text, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
            assert_eq!(text, format!("{}\n", "ಕನ್ನಡ ".repeat(words).trim_end()));
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    /// A Nudi subset renumbered from 1, as Word printed through PScript5 and
    /// Ghostscript 9.06 writes it: codes 1 to 7 map to E Á S É f è and a space,
    /// and code 8, the ಲ glyph at AF, has a width and no entry. Code 9 has no
    /// entry and no width, as glyphs a subset keeps but never shows. `lost` leaves
    /// more codes out of the map.
    fn subset_without_la(name: &str, lost: &[u8]) -> (Document, Dictionary) {
        let entries: String = ["0045", "00C1", "0053", "00C9", "0066", "00E8", "0020"]
            .iter()
            .zip(1u8..)
            .filter(|(_, code)| !lost.contains(code))
            .map(|(u, code)| format!("<{code:02X}> <{u}>\n"))
            .collect();
        let count = entries.lines().count();
        let cmap = format!("begincmap\n{count} beginbfchar\n{entries}endbfchar\nendcmap\n");
        let mut doc = Document::with_version("1.5");
        let map = doc.add_object(Stream::new(dictionary! {}, cmap.into_bytes()));
        let mut font = simple_font(name);
        font.set("FirstChar", 1);
        let mut widths = vec![Object::Integer(500); 8];
        widths.push(Object::Integer(0));
        font.set("Widths", widths);
        font.set("ToUnicode", map);
        font.remove(b"Encoding");
        (doc, font)
    }

    /// ಇಲಾಖೆ ಜಿಲ್ಲೆ in the codes of [`subset_without_la`].
    const DEPARTMENT_DISTRICT: &str = "\x01\x08\x02\x03\x04\x07\x05\x08\x04\x06\x07";

    #[test]
    fn the_la_a_renumbered_map_leaves_out_is_read() {
        // 3 words are judged by their problem rate, 1 word as short text.
        for words in [3, 1] {
            let (doc, font) = subset_without_la("RDZRPI+Nudi05e", &[]);
            let content = format!(
                "BT /F1 12 Tf 72 700 Td ({}) Tj ET",
                DEPARTMENT_DISTRICT.repeat(words)
            );
            let (text, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
            assert_eq!(text, format!("{}\n", "ಇಲಾಖೆ ಜಿಲ್ಲೆ ".repeat(words).trim_end()));
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    #[test]
    fn a_font_not_named_as_legacy_keeps_its_lost_code_unread() {
        let (doc, mut font) = subset_without_la("RDZRPI+Arial", &[]);
        // Without an encoding its codes would be read by the map, which gives Nudi codes.
        font.set("Encoding", "WinAnsiEncoding");
        let content = format!(
            "BT /F1 12 Tf 72 700 Td ({}) Tj ET",
            DEPARTMENT_DISTRICT.repeat(3)
        );
        let (text, _) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
        assert!(text.starts_with("E\u{FFFD}ÁSÉ"), "{text:?}");
    }

    #[test]
    fn a_font_with_no_encoding_is_judged_by_its_map() {
        let (doc, font) = subset_without_la("RDZRPI+Arial", &[]);
        let content = format!(
            "BT /F1 12 Tf 72 700 Td ({}) Tj ET",
            DEPARTMENT_DISTRICT.repeat(3)
        );
        let (_, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.detail.contains("looks like legacy Kannada")),
            "{:?}",
            report.rows
        );
    }

    #[test]
    fn control_codes_of_a_renumbered_font_are_never_read_as_glyphs() {
        let (doc, font) = subset_without_la("RDZRPI+Nudi05e", &[6]);
        let content = format!(
            "BT /F1 12 Tf 72 700 Td ({}) Tj ET",
            DEPARTMENT_DISTRICT.repeat(3)
        );
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
        assert_eq!(text, "\n");
        assert_eq!(report.rows.len(), 1, "{:?}", report.rows);
        assert_eq!(report.rows[0].detail, FontProblem::Renumbered.to_string());
    }

    /// A Type0 copy of the font `name` whose ToUnicode map gives CID n the n-th of
    /// `mapped`, as Acrobat writes it, and the document that holds it.
    fn acrobat_copy(name: &str, mapped: &[&str]) -> (Document, Dictionary) {
        let entries: String = mapped
            .iter()
            .enumerate()
            .map(|(i, u)| format!("<{:04X}> <{u}>\n", i + 1))
            .collect();
        let cmap = format!(
            "begincmap\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
            {} beginbfchar\n{entries}endbfchar\nendcmap\n",
            mapped.len()
        );
        let mut doc = Document::with_version("1.5");
        let map = doc.add_object(Stream::new(dictionary! {}, cmap.into_bytes()));
        let descendant = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name,
        });
        let copy = dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name,
            "Encoding" => "Identity-H", "DescendantFonts" => vec![descendant.into()], "ToUnicode" => map,
        };
        (doc, copy)
    }

    /// A Unicode font as Chrome writes it: Type0, with a ToUnicode map.
    fn unicode_font(mapped: &[&str]) -> (Document, Dictionary) {
        acrobat_copy("AAAAAA+NotoSansKannada-Regular", mapped)
    }

    const SKA: &str = "0CB80CCD0C950CBE";

    #[test]
    fn unicode_glyphs_that_map_to_several_characters_are_kept() {
        let (doc, font) = unicode_font(&["0C95", SKA]);
        let (text, report) = run(&pdf_with_objects(
            doc,
            vec![font],
            b"BT /F1 12 Tf 72 700 Td <00010002> Tj ET",
        ));
        assert_eq!(text, "ಕಸ್ಕಾ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn actual_text_replaces_the_glyphs_drawn_inside_it() {
        // Glyphs 3 and 4 are parts of ಸ್ಕಾ with no ToUnicode entry, as in Chrome's PDFs.
        let (doc, font) = unicode_font(&["0CA8", "0CAE"]);
        let content = b"BT /F1 12 Tf 72 700 Td <00010002> Tj \
            /Span <</ActualText <FEFF0CB80CCD0C950CBE>>> BDC <0003> Tj 6 0 Td <0004> Tj EMC \
            <0002> Tj ET";
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ನಮಸ್ಕಾಮ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_span_opened_just_before_a_new_line_reads_on_that_line() {
        let (doc, font) = unicode_font(&["0CA8"]);
        let content = b"BT /F1 12 Tf 72 700 Td <0001> Tj \
            /Span <</ActualText <FEFF0CB60CCD0CB00CC0>>> BDC 0 -20 Td <0003> Tj EMC \
            <0001> Tj ET";
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ನ\nಶ್ರೀನ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn unicode_glyphs_with_no_text_are_marked_and_reported() {
        let (doc, font) = unicode_font(&["0CA8"]);
        let (text, report) = run(&pdf_with_objects(
            doc,
            vec![font],
            b"BT /F1 12 Tf 72 700 Td <000100090009> Tj ET",
        ));
        assert_eq!(text, "ನ\u{FFFD}\u{FFFD}\n");
        assert_eq!(report.rows.len(), 1, "{:?}", report.rows);
        assert_eq!(report.rows[0].kind, Kind::NotConverted);
        assert_eq!(report.rows[0].location, "page 1, line 1");
        assert!(
            report.rows[0].detail.starts_with("2 glyphs"),
            "{:?}",
            report.rows
        );
    }

    #[test]
    fn a_composite_font_with_no_map_is_reported() {
        let (doc, mut font) = unicode_font(&["0CA8"]);
        font.remove(b"ToUnicode");
        let (text, report) = run(&pdf_with_objects(
            doc,
            vec![font],
            b"BT /F1 12 Tf 72 700 Td <00010002> Tj ET",
        ));
        assert_eq!(text, "\u{FFFD}\u{FFFD}\n");
        assert_eq!(report.count(Kind::NotConverted), 1, "{:?}", report.rows);
        assert!(
            report.rows[0].detail.starts_with("2 glyphs"),
            "{:?}",
            report.rows
        );
    }

    #[test]
    fn a_word_gap_drawn_inside_a_span_is_kept() {
        let (doc, font) = unicode_font(&["0CA8", "0CAE"]);
        let content = b"BT /F1 12 Tf 72 700 Td <00010002> Tj \
            /Span <</ActualText <FEFF0CB80CCD0C950CBE>>> BDC [-400 <0003>] TJ <0004> Tj EMC ET";
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ನಮ ಸ್ಕಾ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_span_left_open_keeps_its_glyphs_and_the_rest_of_the_line() {
        let (doc, font) = unicode_font(&["0CA8", "0CAE"]);
        // The EMC at the end closes the outer sequence; it must not close the span.
        let content =
            b"/Art BMC BT /F1 12 Tf 72 700 Td /Span <</ActualText (x)>> BDC <0001> Tj ET \
            BT /F1 12 Tf 84 700 Td <0002> Tj ET EMC";
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ನಮ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn an_empty_actual_text_does_not_replace_its_glyphs() {
        let (doc, font) = unicode_font(&["0CA8"]);
        let content = b"BT /F1 12 Tf 72 700 Td /Span <</ActualText ()>> BDC <0001> Tj EMC ET";
        let (text, _) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ನ\n");
    }

    #[test]
    fn simple_font_codes_with_no_text_are_marked_and_reported() {
        let cmap = b"begincmap\n1 beginbfchar\n<41> <0CA8>\nendbfchar\nendcmap\n";
        let mut doc = Document::with_version("1.5");
        let map = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
        let mut font = simple_font("AAAAAA+NotoSansKannada-Regular");
        font.set("ToUnicode", map);
        // A glyph name with no character, as in Chrome's Type 3 fonts.
        font.set(
            "Encoding",
            dictionary! { "Differences" => vec![1.into(), Object::Name(b"g101".to_vec())] },
        );
        let (text, report) = run(&pdf_with_objects(
            doc,
            vec![font],
            b"BT /F1 12 Tf 72 700 Td (A\x01B) Tj ET",
        ));
        assert_eq!(text, "ನ\u{FFFD}B\n");
        assert_eq!(report.count(Kind::NotConverted), 1, "{:?}", report.rows);
    }

    #[test]
    fn a_span_around_whole_text_objects_reads_as_its_text() {
        let (doc, font) = unicode_font(&["0CA8", "0CAE"]);
        let content = b"/Span <</ActualText <FEFF0CB80CCD0C950CBE>>> BDC \
            BT /F1 12 Tf 72 700 Td <0003> Tj ET BT /F1 12 Tf 84 700 Td <0004> Tj ET EMC \
            BT /F1 12 Tf 96 700 Td <0001> Tj ET";
        let (text, report) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "ಸ್ಕಾನ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_font_with_no_map_and_glyph_names_with_no_text_is_reported() {
        let mut font = simple_font("AAAAAA+SomeType3Font");
        font.set(
            "Encoding",
            dictionary! { "Differences" => vec![1.into(), Object::Name(b"g101".to_vec())] },
        );
        let (text, report) = run(&pdf(
            vec![("F1", font)],
            b"BT /F1 12 Tf 72 700 Td (A\x01) Tj ET",
        ));
        assert_eq!(text, "A\u{FFFD}\n");
        assert_eq!(report.count(Kind::NotConverted), 1, "{:?}", report.rows);
    }

    #[test]
    fn actual_text_around_legacy_text_is_ignored() {
        let mut content = b"BT /F1 12 Tf 72 700 Td /Span <</ActualText (xyz)>> BDC (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj EMC ET");
        let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &content));
        assert_eq!(text, "ಕನ್ನಡ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn glyphs_acrobat_moved_to_a_cid_copy_join_their_words() {
        let (doc, copy) = acrobat_copy("GHIJKL+Kan-EngPraja", &["009D", "2212"]);
        let content =
            b"BT /F1 12 Tf 72 700 Td (\xC9\xE5) Tj /F2 12 Tf <0001> Tj /F1 12 Tf (\xDC\x9C) Tj \
            ( \xB0\xDC) Tj /F2 12 Tf <0002> Tj ET";
        let fonts = vec![simple_font("ABCDEF+Kan-EngPraja"), copy];
        let (text, report) = run(&pdf_with_objects(doc, fonts, content));
        assert!(report.is_empty(), "{:?}", report.rows);
        assert_eq!(text, "ವೆಚ್ಚ ತ್ಣ\n");
    }

    #[test]
    fn a_simple_font_with_a_map_is_not_taken_for_an_acrobat_copy() {
        let cmap = b"begincmap\n1 beginbfchar\n<24> <0081>\nendbfchar\nendcmap\n";
        let mut doc = Document::with_version("1.5");
        let map = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
        let mut font = simple_font("ABCDEF+Kan-EngPraja");
        font.set("ToUnicode", map);
        let (text, _) = run(&pdf_with_objects(
            doc,
            vec![font],
            b"BT /F1 12 Tf 72 700 Td ($) Tj ET",
        ));
        assert_eq!(text, "ಅ\n");
    }

    #[test]
    fn a_copy_with_only_ad_or_b5_is_read_back() {
        for (mapped, code, shown, text) in [
            ("2212", 0xAD, b"\xB0\xDC", "ತ್ಣ\n"),
            ("03BC", 0xB5, b"\xDA\xDC", "ಕ್ದ\n"),
        ] {
            let (mut doc, mut copy) = acrobat_copy("GHIJKL+Kan-EngPraja", &[mapped]);
            let content = [
                &b"BT /F1 12 Tf 72 700 Td ("[..],
                shown,
                b") Tj /F2 12 Tf <0001> Tj ET",
            ]
            .concat();
            let read = |doc: Document, copy: Dictionary| {
                let fonts = vec![simple_font("ABCDEF+Kan-EngPraja"), copy];
                run(&pdf_with_objects(doc, fonts, &content)).0
            };
            assert_eq!(read(doc.clone(), copy.clone()), text, "{mapped}");
            embed(&mut doc, &mut copy, font_file(&[code], 0), "Identity");
            assert_eq!(read(doc, copy), text, "{mapped} with its font file");
        }
    }

    #[test]
    fn a_nudi_copy_that_gives_la_as_u02c9_is_read_back() {
        // ಜಿಲ್ಲಾ, with ಲ drawn from the copy, which names it `macron` as U+02C9.
        let (doc, copy) = acrobat_copy("CIGDAC+Nudi05e", &["02C9"]);
        let content =
            b"BT /F1 12 Tf 72 700 Td (f) Tj /F2 12 Tf <0001> Tj /F1 12 Tf (\xC1\xE8) Tj ET";
        let fonts = vec![simple_font("CIGDAD+Nudi05e"), copy];
        let (text, report) = run(&pdf_with_objects(doc, fonts, content));
        assert_eq!(text, "ಜಿಲ್ಲಾ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_nudi_map_that_gives_sha_as_u03bc_is_read_as_b5() {
        // ವಿಷಯ ಜಿಲ್ಲಾ in a copy whose map gives every glyph, ಷ at B5 as U+03BC.
        let (doc, copy) = acrobat_copy(
            "DMVHZX+Nudi01e",
            &[
                "00AB", "03BC", "00C0", "0041", "0069", "00C4", "0020", "0066", "00AF", "00C1",
                "00E8",
            ],
        );
        let shown: String = [1, 2, 3, 4, 5, 3, 6, 7, 8, 9, 10, 11]
            .iter()
            .map(|cid| format!("{cid:04X}"))
            .collect();
        let content = format!("BT /F1 12 Tf 72 700 Td <{shown}> Tj ET");
        for words in [1, 3] {
            let content =
                content.replace(&format!("<{shown}>"), &format!("<{}>", shown.repeat(words)));
            let (text, report) = run(&pdf_with_objects(
                doc.clone(),
                vec![copy.clone()],
                content.as_bytes(),
            ));
            assert_eq!(text, format!("{}\n", "ವಿಷಯ ಜಿಲ್ಲಾ".repeat(words)));
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    #[test]
    fn short_text_that_does_not_convert_cleanly_is_kept() {
        for (shown, kept) in [
            (
                &b"\x95 \x95 \x95 \x95"[..],
                "\u{2022} \u{2022} \u{2022} \u{2022}",
            ),
            (b"\xC1\xC1 \xC1\xC1", "\u{C1}\u{C1} \u{C1}\u{C1}"),
        ] {
            let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
            content.extend_from_slice(shown);
            content.extend_from_slice(b") Tj ET");
            let (text, report) = run(&pdf(vec![("F1", simple_font("ABCDEF+F1"))], &content));
            assert_eq!(text, format!("{kept}\n"));
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    #[test]
    fn glyph_names_are_read_on_the_right_base() {
        let with_base = |base: Option<&str>| {
            let mut encoding = dictionary! {
                "Differences" => vec![Object::Integer(65), Object::Name(b"fi".to_vec())],
            };
            if let Some(base) = base {
                encoding.set("BaseEncoding", base);
            }
            let mut font = simple_font("Arial");
            font.set("Encoding", encoding);
            font
        };
        let content = b"BT /F1 12 Tf 72 700 Td (A\x8E) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", with_base(None))], content));
        assert_eq!(text, "\u{FB01}\u{17D}\n");
        let (text, _) = run(&pdf(
            vec![("F1", with_base(Some("MacRomanEncoding")))],
            content,
        ));
        assert_eq!(text, "\u{FB01}\u{E9}\n");
    }

    #[test]
    fn fonts_with_a_differences_list_are_read_by_code() {
        let mut font = simple_font("SXVTNG+TTE10AECA0t00");
        let differences = vec![Object::Integer(1), Object::Name(b"c129".to_vec())];
        font.set(
            "Encoding",
            dictionary! { "BaseEncoding" => Object::Name(b"WinAnsiEncoding".to_vec()), "Differences" => differences },
        );
        let content = b"BT /F1 12 Tf 72 700 Td (\xA8s\xC1U\xC0 \xA8s\xC1U\xC0) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", font)], content));
        assert_eq!(text, "ಭಾಗ ಭಾಗ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn each_text_object_starts_from_the_page_origin() {
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj ET BT /F1 12 Tf 90 700 Td (P\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕಕ\n");
    }

    #[test]
    fn text_placed_by_the_transformation_matrix_keeps_its_lines() {
        let content = b"q 1 0 0 1 72 700 cm BT /F1 12 Tf (P\xC0) Tj ET Q \
            q 1 0 0 1 72 680 cm BT /F1 12 Tf (P\xC0) Tj ET Q \
            q 1 0 0 1 72 680 cm 2 0 0 2 0 0 cm BT /F1 6 Tf 9 0 Td (P\xC0) Tj ET Q";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕ\nಕಕ\n");
    }

    #[test]
    fn line_breaks_are_measured_on_the_page() {
        let content = b"0.05 0 0 0.05 0 0 cm BT /F1 240 Tf 1440 14000 Td (P\xC0) Tj \
            0 -300 Td (P\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕ\nಕ\n");
    }

    #[test]
    fn next_line_operators_move_down_by_the_leading() {
        let content = b"BT /F1 12 Tf 14 TL 72 700 Td (P\xC0) Tj T* (P\xC0) Tj (P\xC0) ' ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], content));
        assert_eq!(text, "ಕ\nಕ\nಕ\n");
        let td = b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 0 -14 TD (P\xC0) Tj T* (P\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], td));
        assert_eq!(text, "ಕ\nಕ\nಕ\n");
        let distiller = b"BT /F1 12 Tf 72 700 Td (P) Tj 7 0 TD T* (\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], distiller));
        assert_eq!(text, "ಕ\n");
        let quote_on_the_line = b"BT /F1 12 Tf 72 700 Td (P) Tj (\xC0) ' ET";
        let (text, _) = run(&pdf(
            vec![("F1", simple_font("BRHKannada"))],
            quote_on_the_line,
        ));
        assert_eq!(text, "ಕ\n");
    }

    #[test]
    fn the_leading_lasts_across_text_objects_and_q_restores_it() {
        let kept =
            b"BT /F1 12 Tf 14 TL 72 700 Td (P\xC0) Tj ET BT 72 600 Td (P\xC0) Tj T* (P\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], kept));
        assert_eq!(text, "ಕ\nಕ\nಕ\n");
        let restored =
            b"BT /F1 12 Tf 72 700 Td (P) Tj ET q BT 14 TL ET Q BT 72 700 Td T* (\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("BRHKannada"))], restored));
        assert_eq!(text, "ಕ\n");
    }

    #[test]
    fn short_legacy_text_in_an_unknown_font_is_converted() {
        let content = b"BT /F1 12 Tf 72 700 Td (\xA8s\xC1U\xC0) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("CIDFont+F1"))], content));
        assert_eq!(text, "ಭಾಗ\n");
    }

    #[test]
    fn strings_without_a_font_are_reported() {
        let content = b"BT 72 700 Td (lost) Tj /Missing 12 Tf (also lost) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("Arial"))], content));
        assert_eq!(text, "\n");
        assert_eq!(report.rows[0].location, "page 1");
        assert_eq!(report.rows[0].kind, Kind::NotConverted);
    }

    /// A page with fonts F1 and F2 that draws form `/X`, whose own font F3 is
    /// Arial.
    fn page_with_form(page: &[u8], form: &[u8], form_references_itself: bool) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let nudi = doc.add_object(simple_font("BRHKannada"));
        let arial = doc.add_object(simple_font("Arial"));
        let form_id = doc.new_object_id();
        let mut form_resources = dictionary! { "Font" => dictionary! { "F3" => arial } };
        if form_references_itself {
            form_resources.set("XObject", dictionary! { "X" => form_id });
        }
        doc.objects.insert(
            form_id,
            Object::Stream(Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Form", "Resources" => form_resources },
                form.to_vec(),
            )),
        );
        let pages = doc.new_object_id();
        let contents = doc.add_object(Stream::new(dictionary! {}, page.to_vec()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => contents,
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => nudi, "F2" => arial },
                "XObject" => dictionary! { "X" => form_id },
            },
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_form_keeps_its_font_to_itself() {
        let page = b"BT /F1 12 Tf ET /X Do BT 72 600 Td (P\xC0) Tj ET";
        let form = b"BT /F3 12 Tf 72 650 Td (x) Tj ET";
        let (text, _) = run(&page_with_form(page, form, false));
        assert_eq!(text, "x\nಕ\n");
    }

    #[test]
    fn a_form_keeps_its_leading_to_itself() {
        let page = b"BT /F1 12 Tf 72 700 Td (P) Tj ET /X Do BT 72 700 Td T* (\xC0) Tj ET";
        let form = b"BT 14 TL ET";
        let (text, _) = run(&page_with_form(page, form, false));
        assert_eq!(text, "ಕ\n");
    }

    #[test]
    fn a_form_cannot_restore_the_state_the_page_saved() {
        let page = b"BT /F1 12 Tf ET q BT /F2 12 Tf ET /X Do Q BT 72 600 Td (P\xC0) Tj ET";
        let (text, _) = run(&page_with_form(page, b"Q", false));
        assert_eq!(text, "ಕ\n");
    }

    #[test]
    fn forms_that_draw_each_other_many_times_stop() {
        let form = b"/X Do ".repeat(20);
        let (_, report) = run(&page_with_form(b"/X Do", &form, true));
        assert_eq!(report.rows[0].location, "page 1");
        assert_eq!(report.rows[0].kind, Kind::NotConverted);
    }

    #[test]
    fn a_page_that_cannot_be_read_is_reported_and_the_rest_converted() {
        let mut doc = Document::with_version("1.5");
        let font = doc.add_object(simple_font("BRHKannada"));
        let pages = doc.new_object_id();
        let broken = doc.add_object(Stream::new(dictionary! {}, vec![b' '; 100]));
        let fine = doc.add_object(Stream::new(
            dictionary! {},
            b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj ET".to_vec(),
        ));
        let kids: Vec<Object> = [broken, fine]
            .into_iter()
            .map(|contents| {
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => pages, "Contents" => contents,
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                })
                .into()
            })
            .collect();
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2 }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        let (text, report) = convert_with_limit(&bytes, &settings, 50).unwrap();
        assert_eq!(String::from_utf8(text).unwrap(), "\u{c}ಕ\n");
        assert_eq!(report.rows.len(), 1, "{:?}", report.rows);
        assert_eq!(report.rows[0].location, "page 1");
        assert_eq!(report.rows[0].kind, Kind::NotConverted);
    }

    /// Like `pdf`, for fonts whose parts were added to `doc` already.
    fn pdf_with_objects(mut doc: Document, fonts: Vec<Dictionary>, content: &[u8]) -> Vec<u8> {
        let pages = doc.new_object_id();
        let mut font_refs = Dictionary::new();
        for (i, font) in fonts.into_iter().enumerate() {
            let id = doc.add_object(font);
            font_refs.set(format!("F{}", i + 1), Object::Reference(id));
        }
        let contents = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => contents,
            "Resources" => dictionary! { "Font" => font_refs },
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn unreadable_fonts_are_reported_and_left_out() {
        let renumbered =
            b"BT /F1 12 Tf 72 700 Td (!\"#$%&'()*+,-./!\"#$%&'()*+,-./ABCDEFGHIJ) Tj ET";
        let mut font = simple_font("Nudi01k");
        let mut differences = vec![Object::Integer(33)];
        differences.extend((1..=10).map(|i| Object::Name(format!("g{i}").into_bytes())));
        font.set(
            "Encoding",
            dictionary! { "Type" => "Encoding", "Differences" => differences },
        );
        let (text, report) = run(&pdf(vec![("F1", font)], renumbered));
        assert_eq!(text, "\n");
        assert_eq!(report.rows[0].kind, Kind::NotConverted);
        assert_eq!(report.rows[0].location, "font Nudi01k");
        let (_, report) = run(&pdf(vec![("F1", simple_font("F1"))], AKLITE));
        assert_eq!(report.rows[0].detail, FontProblem::OtherLayout.to_string());
    }

    /// AkliteKndPadmini text from the Repealing and Amending Act, 2003, twice,
    /// which fits no layout this tool knows.
    const AKLITE: &[u8] = b"BT /F1 12 Tf 72 700 Td (\xB0\xF0\xC2\xF1 \xF0 \x8B\xC7\xF0\xCD\xF0\xC2\xF0 \xB3\xFA\xF7\x92\xCD\xF0\xF4\xC6\xF0 \xC6\xF0\xF4\xC0\xF0\xF4\xDE \x89\xC1\xF0\xF4\xE0\xC3\xF0\x88 \xB0\xF0\xC2\xF1 \xF0 \x8B\xC7\xF0\xCD\xF0\xC2\xF0 \xB3\xFA\xF7\x92\xCD\xF0\xF4\xC6\xF0 \xC6\xF0\xF4\xC0\xF0\xF4\xDE \x89\xC1\xF0\xF4\xE0\xC3\xF0\x88) Tj ET";

    /// ಮಳೆಗಾಲ in Shree-Lipi.
    const MALEGALA: &[u8] = b"\xCA\xDC\xE1\xD9\xE6\x57\xDD\xC6";

    /// ರೋರಿಕ್ ಮತ್ತು ದೇವಿಕಾರಾಣಿ ರೋರಿಕ್, from the title of the Roerich Act, 2001.
    const AKRUTI: &[u8] = b"p\xEA\xB3\xA9\xEEd\xD2 \xC0\xE2\xB0y\xE2\xB0K {\xEA\xA9\xC6d\xD6p\xD6\xB9 p\xEA\xB3\xA9\xEEd\xD2";

    fn shown(font: &str, bytes: &[u8]) -> Vec<u8> {
        let mut content = format!("BT /{font} 12 Tf 72 700 Td (").into_bytes();
        content.extend_from_slice(bytes);
        content.extend_from_slice(b") Tj ET");
        content
    }

    #[test]
    fn a_legacy_font_with_no_table_is_reported_and_left_out() {
        let (text, report) = run(&pdf(
            vec![("F1", simple_font("ABCDEF+Shree-Kan-0851"))],
            &shown("F1", MALEGALA),
        ));
        assert_eq!(text, "\n");
        assert_eq!(report.rows[0].detail, FontProblem::NoTable.to_string());
    }

    #[test]
    fn shree_lipi_fonts_are_read_in_their_layout() {
        let (text, report) = run(&pdf(
            vec![("F1", simple_font("ABCDEF+Shree-Kan-0850"))],
            &shown("F1", MALEGALA),
        ));
        assert_eq!(text, "ಮಳೆಗಾಲ\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    /// A TrueType file with only a character table. Its Windows subtable gives each code
    /// of `codes`, moved up by `base`, the glyph numbered from 1 in their order; its
    /// Macintosh subtable gives every code the first glyph.
    fn font_file(codes: &[u8], base: u16) -> Vec<u8> {
        let mut glyphs = [0u16; 0xE0];
        for (glyph, code) in (1..).zip(codes) {
            glyphs[usize::from(code - 0x20)] = glyph;
        }
        let length = 10 + 2 * 0xE0;
        let words = [0, 2, 1, 0, 0, 20, 3, 1, 0, 20 + length]
            .into_iter()
            .chain([6, length, 0, 0x20, 0xE0])
            .chain([1; 0xE0])
            .chain([6, length, 0, base + 0x20, 0xE0])
            .chain(glyphs);
        let table: Vec<u8> = words.flat_map(u16::to_be_bytes).collect();
        let mut file = b"\0\x01\0\0\0\x01\0\x10\0\0\0\0cmap\0\0\0\0\0\0\0\x1C".to_vec();
        file.extend((table.len() as u32).to_be_bytes());
        file.extend(table);
        file
    }

    /// Embeds a TrueType file in a composite font.
    fn embed(doc: &mut Document, font: &mut Dictionary, file: Vec<u8>, cid_to_gid: &str) {
        let name = font.get(b"BaseFont").unwrap().clone();
        let file = doc.add_object(Stream::new(dictionary! {}, file));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => name.clone(), "FontFile2" => file,
        });
        let descendant = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name,
            "CIDToGIDMap" => cid_to_gid, "FontDescriptor" => descriptor,
        });
        font.set("DescendantFonts", vec![descendant.into()]);
    }

    const SHREE_LIPI_7: &str = "ABCDEE+SHREE-KAN7-0850";

    /// ಪಕ್ಷಿ ನಿನ್ನ in Shree-Lipi 7, then 6 codes it does not use.
    const FONT_CODES: [u8; 13] = [
        0xB1, 0xDC, 0xFC, 0x20, 0xAF, 0xAE, 0xB0, 0xC6, 0xD3, 0xCA, 0xC3, 0x41, 0x42,
    ];

    /// The text of ಪಕ್ಷಿ ನಿನ್ನ 6 times and glyphs 12 and 13, drawn by glyph number. The map
    /// gives the 4 codes from AE to B1 2 too low, as Word 2010 writes it, glyph 12 as 2
    /// codes and glyph 13 as Unicode Kannada.
    fn word_2010_copy(encoding: &str, cid_to_gid: &str, file: Vec<u8>) -> String {
        let mapped = [
            "00AF", "00DC", "00FC", "0020", "00AD", "00AC", "00AE", "00C6", "00D3", "00CA", "00C3",
            "00D300DC", "0C95",
        ];
        let (mut doc, mut font) = acrobat_copy(SHREE_LIPI_7, &mapped);
        font.set("Encoding", encoding);
        embed(&mut doc, &mut font, file, cid_to_gid);
        let words = "000100020003000400050006000200070004".repeat(6);
        let content = format!("BT /F1 12 Tf 72 700 Td <{words}000C000D> Tj ET");
        run(&pdf_with_objects(doc, vec![font], content.as_bytes())).0
    }

    #[test]
    fn a_map_that_disagrees_with_the_font_file_is_put_right() {
        // Symbol fonts keep their codes at U+F000.
        for base in [0, 0xF000] {
            let text = word_2010_copy("Identity-H", "Identity", font_file(&FONT_CODES, base));
            assert_eq!(text, format!("{}ಸಕ\n", "ಪಕ್ಷಿ ನಿನ್ನ ".repeat(6)), "{base:X}");
        }
    }

    #[test]
    fn a_font_file_with_other_glyph_numbers_or_codes_is_not_used() {
        let as_mapped = word_2010_copy("Identity-H", "Identity", Vec::new());
        assert!(!as_mapped.contains("ನಿನ್ನ"), "{as_mapped}");
        let file = font_file(&FONT_CODES, 0);
        for (encoding, cid_to_gid) in [("Identity-H", "Other"), ("Other", "Identity")] {
            let text = word_2010_copy(encoding, cid_to_gid, file.clone());
            assert_eq!(text, as_mapped, "{encoding} {cid_to_gid}");
        }
        let numbered: Vec<u8> = (0x41..0x4E).collect();
        let text = word_2010_copy("Identity-H", "Identity", font_file(&numbered, 0));
        assert_eq!(text, as_mapped);
    }

    #[test]
    fn the_map_of_a_font_not_named_as_legacy_is_kept() {
        let (mut doc, mut font) = acrobat_copy("ABCDEE+Tahoma", &["0063", "0062", "0074", "0073"]);
        embed(&mut doc, &mut font, font_file(b"cats", 0), "Identity");
        let content = b"BT /F1 12 Tf 72 700 Td <0001000200030004> Tj ET";
        let (text, _) = run(&pdf_with_objects(doc, vec![font], content));
        assert_eq!(text, "cbts\n");
    }

    #[test]
    fn digits_in_a_legacy_font_with_no_table_stay() {
        let (text, report) = run(&pdf(
            vec![("F1", simple_font("Shree-Kan-0851"))],
            &shown("F1", b"2002-03"),
        ));
        assert_eq!(text, "2002-03\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn an_added_name_gives_a_no_table_font_its_layout() {
        let mut settings = Settings::new(Direction::ToUnicode(Options::default()));
        settings.fonts.extra_legacy = vec![("Shree-Kan-0851".to_string(), Layout::Nudi)];
        let bytes = pdf(
            vec![("F1", simple_font("Shree-Kan-0851"))],
            &shown("F1", KANNADA),
        );
        let (out, report) = convert_file(&bytes, &settings).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "ಕನ್ನಡ\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn akruti_fonts_are_read_in_their_layout() {
        let (text, report) = run(&pdf(
            vec![("F1", simple_font("AkrutiKndPadma"))],
            &shown("F1", AKRUTI),
        ));
        assert_eq!(text, "ರೋರಿಕ್ ಮತ್ತು ದೇವಿಕಾರಾಣಿ ರೋರಿಕ್\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn short_text_in_a_font_with_a_hidden_name_is_read_in_its_best_layout() {
        // ಇತರ ಕ್ರಮ reads with no problems as Nudi too, as clusters.
        let (text, _) = run(&pdf(
            vec![("F1", simple_font("F1"))],
            &shown("F1", b"Ey\xE2p\xE2 d\xE2Z\xC0\xE2\xB0"),
        ));
        assert_eq!(text, "ಇತರ ಕ್ರಮ\n");
    }

    #[test]
    fn fonts_with_hidden_names_are_read_in_the_layout_their_text_fits() {
        let (text, _) = run(&pdf(vec![("F1", simple_font("F1"))], &shown("F1", AKRUTI)));
        assert_eq!(text, "ರೋರಿಕ್ ಮತ್ತು ದೇವಿಕಾರಾಣಿ ರೋರಿಕ್\n");
    }

    #[test]
    fn glyphs_named_by_their_code_are_read_as_that_code() {
        // Distiller renumbers the codes from 1 and names each glyph G<code>.
        let mut font = simple_font("BEEKHI+AkrutiKndPadmaDemi0108.313");
        let names = ["G100", "G226", "G125", "G32"];
        let mut differences = vec![Object::Integer(1)];
        differences.extend(names.iter().map(|n| Object::Name(n.as_bytes().to_vec())));
        font.set(
            "Encoding",
            dictionary! { "Type" => "Encoding", "Differences" => differences },
        );
        let (text, _) = run(&pdf(
            vec![("F1", font)],
            &shown("F1", b"\x01\x02\x03\x02\x04\x01\x02"),
        ));
        assert_eq!(text, "ಕನ ಕ\n");
    }

    #[test]
    fn a_gap_before_a_sign_is_not_a_word_space() {
        let content = b"BT /F1 12 Tf 72 700 Td (d) Tj 30 0 Td (\xE2}\xE2) Tj 30 0 Td (d\xE2) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("AkrutiKndPadma"))], content));
        assert_eq!(text, "ಕನ ಕ\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_gap_inside_a_letter_drawn_with_several_glyphs_is_not_a_word_space() {
        // ಗೆಯು, with a gap inside the 4 glyphs of ಯ.
        let content = b"BT /F1 12 Tf 72 700 Td (U\xC9Ai) Tj 30 0 Td (\xC0\xC4\xC4) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("BRH Kannada"))], content));
        assert_eq!(text, "ಗೆಯು\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_gap_before_a_spacing_glyph_is_a_word_space() {
        let content = b"BT /F1 12 Tf 72 700 Td (d\xE2) Tj 30 0 Td (<}\xE2) Tj ET";
        let (text, _) = run(&pdf(vec![("F1", simple_font("AkrutiKndPadma"))], content));
        assert_eq!(text, "ಕ ನ\n");
    }

    #[test]
    fn several_gaps_and_empty_strings_make_1_gap() {
        let content =
            b"BT /F1 12 Tf 72 700 Td [(d) -300 () -300 (\xE2}\xE2) -300 -300 (d\xE2)] TJ ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("AkrutiKndPadma"))], content));
        assert_eq!(text, "ಕನ ಕ\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn short_text_in_a_named_font_reads_though_it_has_symbol_codes() {
        // ದಿನಾಂಕ ಪತ್ರ ದಾನ: Akruti draws ದ, ನ and ಪ at { } ~.
        let short = b"\xAC}\xD6\xAAd\xE2 ~\xE2y\xE2Z {\xD6}\xE2";
        let (text, report) = run(&pdf(
            vec![("F1", simple_font("AkrutiKndPadmaBold"))],
            &shown("F1", short),
        ));
        assert_eq!(text, "ದಿನಾಂಕ ಪತ್ರ ದಾನ\n");
        assert!(report.rows.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn glyph_names_keep_their_codes_unless_the_list_renumbers_them() {
        let mut font = simple_font("Nudi 01 e");
        let differences = vec![Object::Integer(80), Object::Name(b"G3".to_vec())];
        font.set(
            "Encoding",
            dictionary! { "Type" => "Encoding", "Differences" => differences },
        );
        let (text, _) = run(&pdf(vec![("F1", font)], &shown("F1", KANNADA)));
        assert_eq!(text, "ಕನ್ನಡ\n");
    }

    /// ಇಲಾಖೆ ವಿಷ in a Nudi subset renumbered from 1, as Ghostscript 8.70 writes
    /// it: the `Differences` list keeps each glyph's name, and the ToUnicode map,
    /// if `with_map`, leaves out ಲ and ಷ, named `macron` and `mu1`.
    fn subset_with_names(with_map: bool) -> (Document, Dictionary) {
        let glyphs = [
            ("E", Some("0045")),
            ("macron", None),
            ("Aacute", Some("00C1")),
            ("S", Some("0053")),
            ("Eacute", Some("00C9")),
            ("space", Some("0020")),
            ("guillemotleft", Some("00AB")),
            ("mu1", None),
            ("Agrave", Some("00C0")),
        ];
        let mut doc = Document::with_version("1.5");
        let mut font = simple_font("QMAGXT+Nudi01e");
        let mut differences = vec![Object::Integer(1)];
        differences.extend(
            glyphs
                .iter()
                .map(|(n, _)| Object::Name(n.as_bytes().to_vec())),
        );
        font.set(
            "Encoding",
            dictionary! { "Type" => "Encoding", "BaseEncoding" => "WinAnsiEncoding", "Differences" => differences },
        );
        font.set("FirstChar", 1);
        font.set("Widths", vec![Object::Integer(500); glyphs.len()]);
        if with_map {
            let entries: Vec<String> = (1u8..)
                .zip(glyphs)
                .filter_map(|(code, (_, u))| Some(format!("<{code:02X}> <{}>", u?)))
                .collect();
            let cmap = format!(
                "begincmap\n{} beginbfchar\n{}\nendbfchar\nendcmap\n",
                entries.len(),
                entries.join("\n")
            );
            let map = doc.add_object(Stream::new(dictionary! {}, cmap.into_bytes()));
            font.set("ToUnicode", map);
        }
        (doc, font)
    }

    #[test]
    fn a_renumbered_subset_is_read_by_its_glyph_names() {
        for (with_map, words) in [(true, 3), (true, 1), (false, 3), (false, 1)] {
            let (doc, font) = subset_with_names(with_map);
            let shown = "\x01\x02\x03\x04\x05\x06\x07\x08\x09\x06".repeat(words);
            let content = format!("BT /F1 12 Tf 72 700 Td ({shown}) Tj ET");
            let (text, report) = run(&pdf_with_objects(doc, vec![font], content.as_bytes()));
            assert_eq!(
                text,
                format!("{}\n", "ಇಲಾಖೆ ವಿಷ ".repeat(words).trim_end()),
                "map: {with_map}"
            );
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    /// ಸದರ ಕಾರ್ಯ as Acrobat Distiller justifies it: the string's space is widened
    /// by `Tw`, every glyph by `Tc`, and the head stroke of ಯ is placed after them.
    /// `Tz` stretches the glyphs and the spacing alike.
    #[test]
    fn word_and_character_spacing_move_the_pen() {
        let words = b"\xB8\xC0z\xC0g\xC0 P\xC1Ai";
        let set = [
            [&b"1 Tw 0.1 Tc q 0 Tw 0 Tc Q ("[..], words, b") Tj"].concat(),
            [&b"1 0.1 ("[..], words, b") \""].concat(),
            [&b"200 Tz -0.2 Tc 0.5 Tw q 100 Tz Q ("[..], words, b") Tj"].concat(),
        ];
        for spacing in set {
            let content = [
                &b"BT /F1 1 Tf 12 0 0 12 72 700 Tm 0 TL "[..],
                &spacing,
                b" 7 0 Td (\xC0) Tj (\xC4\xF0) Tj ET",
            ]
            .concat();
            let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &content));
            assert_eq!(text, "ಸದರ ಕಾರ್ಯ\n");
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    /// ಸದರ and ಕನ್ನಡ on 2 lines turned a quarter turn by their text matrix, as
    /// Acrobat Distiller prints a landscape page, with a `cm` turning them back or
    /// left on their side. The first line is in 3 text objects with ಸ alone in the
    /// first and a `Td` along the line, and the second line starts level with the
    /// end of the first on the page.
    #[test]
    fn text_turned_by_its_matrix_reads_in_lines() {
        let mut words = b"BT /F1 1 Tf 0 12 -12 0 300 100 Tm (\xB8) Tj ET \
            BT 0 12 -12 0 300 106 Tm (\xC0z) Tj 1 0 Td (\xC0) Tj ET \
            BT 0 12 -12 0 300 124 Tm (g\xC0) Tj ET BT 0 12 -12 0 318 136 Tm ("
            .to_vec();
        words.extend_from_slice(KANNADA);
        words.extend_from_slice(b") Tj ET");
        let fonts = || vec![("F1", simple_font("Nudi 01 e"))];
        let turned = pdf(
            fonts(),
            &[&b"q 0 -1 1 0 0 792 cm "[..], &words, b" Q"].concat(),
        );
        for bytes in [turned, pdf(fonts(), &words)] {
            let (text, report) = run(&bytes);
            assert_eq!(text, "ಸದರ\nಕನ್ನಡ\n");
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    /// `Tz` stretches the character spacing as it does the glyphs, so a word
    /// that ends short of the next keeps its gap.
    #[test]
    fn horizontal_scaling_stretches_the_spacing() {
        let mut words =
            b"BT /F1 1 Tf 12 0 0 12 72 700 Tm 50 Tz 1 Tc (\xB8\xC0z\xC0g\xC0) Tj 5 0 Td (".to_vec();
        words.extend_from_slice(KANNADA);
        words.extend_from_slice(b") Tj ET");
        let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &words));
        assert_eq!(text, "ಸದರ ಕನ್ನಡ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    /// A `Tc` too large to be a number keeps the spacing set before it, which here
    /// narrows ಸದರ to leave a gap before ಕನ್ನಡ.
    #[test]
    fn a_spacing_too_large_to_be_a_number_keeps_the_last_one() {
        let mut words = b"BT /F1 1 Tf 12 0 0 12 72 700 Tm -0.25 Tc 1".to_vec();
        words.extend_from_slice(&[b'0'; 40]);
        words.extend_from_slice(b".0 Tc (\xB8\xC0z\xC0g\xC0) Tj 0 Tc 3 0 Td (");
        words.extend_from_slice(KANNADA);
        words.extend_from_slice(b") Tj ET");
        let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &words));
        assert_eq!(text, "ಸದರ ಕನ್ನಡ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    /// An upright string and a turned one whose baselines lie the same distance
    /// across their directions are on separate lines.
    #[test]
    fn a_string_in_another_direction_starts_a_line() {
        let mut words =
            b"BT /F1 1 Tf 12 0 0 12 72 500 Tm (\xB8\xC0z\xC0g\xC0) Tj ET BT 0 -12 12 0 500 400 Tm ("
                .to_vec();
        words.extend_from_slice(KANNADA);
        words.extend_from_slice(b") Tj ET");
        let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &words));
        assert_eq!(text, "ಸದರ\nಕನ್ನಡ\n");
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    /// Words placed each with its own `Tm` in 1 text object keep the gap between
    /// them, and a spacing too large to be a number, or to move by, moves nothing.
    #[test]
    fn a_word_placed_by_tm_is_a_word_of_its_own() {
        let huge = [b"1".as_slice(), &[b'0'; 40], b".0 Tc "].concat();
        let large = [b"3".as_slice(), &[b'0'; 38], b".0 Tc "].concat();
        for spacing in [&b""[..], &huge, &large] {
            let mut words = b"BT /F1 1 Tf 12 0 0 12 72 700 Tm ".to_vec();
            words.extend_from_slice(spacing);
            words.extend_from_slice(b"(\xB8\xC0z\xC0g\xC0) Tj 0 Tc 12 0 0 12 300 700 Tm (");
            words.extend_from_slice(KANNADA);
            words.extend_from_slice(b") Tj ET");
            let (text, report) = run(&pdf(vec![("F1", simple_font("Nudi 01 e"))], &words));
            assert_eq!(text, "ಸದರ ಕನ್ನಡ\n");
            assert!(report.is_empty(), "{:?}", report.rows);
        }
    }

    #[test]
    fn each_layout_in_a_line_is_converted_on_its_own() {
        let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj /F2 12 Tf (d\xE2}\xE2) Tj ET");
        let (text, _) = run(&pdf(
            vec![
                ("F1", simple_font("Nudi 01 e")),
                ("F2", simple_font("AkrutiKndPadmaDemi")),
            ],
            &content,
        ));
        assert_eq!(text, "ಕನ್ನಡಕನ\n");
    }

    #[test]
    fn code_in_an_ordinary_font_is_kept() {
        let content =
            b"BT /F1 12 Tf 72 700 Td (if \\(alpha == beta && gamma != delta\\) { return true; }) Tj ET";
        let (text, report) = run(&pdf(vec![("F1", simple_font("Arial"))], content));
        assert_eq!(
            text,
            "if (alpha == beta && gamma != delta) { return true; }\n"
        );
        assert!(report.is_empty(), "{:?}", report.rows);
    }

    #[test]
    fn a_font_saved_by_q_comes_back_after_the_restore() {
        let mut content = b"BT /F2 12 Tf ET q BT /F1 12 Tf 1 0 0 1 72 650 Tm (x) Tj ET Q \
                            BT 1 0 0 1 72 600 Tm ("
            .to_vec();
        content.extend_from_slice(KANNADA);
        content.extend_from_slice(b") Tj ET");
        let fonts = vec![
            ("F1", simple_font("Arial")),
            ("F2", simple_font("BRHKannada")),
        ];
        let (text, _) = run(&pdf(fonts, &content));
        assert_eq!(text, "x\nಕನ್ನಡ\n");
    }

    #[test]
    fn digit_conventions_stay_with_their_font() {
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0 12) Tj /F2 12 Tf (P\xC0 34) Tj ET";
        let fonts = vec![
            ("F1", simple_font("Nudi 04 k")),
            ("F2", simple_font("Nudi 01 e")),
        ];
        let (text, _) = run(&pdf(fonts, content));
        assert_eq!(text, "ಕ ೧೨ಕ 34\n");
    }

    #[test]
    fn fonts_with_one_name_are_judged_apart() {
        let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
        content.extend_from_slice(&KANNADA.repeat(4));
        content.extend_from_slice(b") Tj /F2 12 Tf 0 -20 Td (Plain English words here) Tj ET");
        let mut other = simple_font("CIDFont+F1");
        other.set("Encoding", "MacRomanEncoding");
        let fonts = vec![("F1", simple_font("CIDFont+F1")), ("F2", other)];
        let (text, _) = run(&pdf(fonts, &content));
        assert_eq!(
            text,
            format!("{}\nPlain English words here\n", "ಕನ್ನಡ".repeat(4))
        );
    }

    #[test]
    fn huge_width_ranges_do_not_panic() {
        let (doc, font) = cid_font(Some(vec![
            Object::Integer(4_294_967_295),
            Object::Integer(4_294_967_295),
            Object::Integer(500),
            Object::Integer(4_294_967_295),
            vec![Object::Integer(250); 3].into(),
        ]));
        let bytes = pdf_with_objects(doc, vec![font], b"BT /F1 12 Tf 72 700 Td <0001> Tj ET");
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        assert!(convert_file(&bytes, &settings).is_ok());
    }

    #[test]
    fn k_fonts_give_kannada_digits() {
        let content = b"BT /F1 12 Tf 72 700 Td (P\xC0 2025) Tj ET";
        let (text, _) = run(&pdf(
            vec![("F1", simple_font("ABCDEF+Nudi 04 k,Bold"))],
            content,
        ));
        assert_eq!(text, "ಕ ೨೦೨೫\n");
    }

    #[test]
    fn only_conversion_to_unicode_is_possible() {
        let settings = Settings::new(Direction::ToNudi);
        assert!(convert_file(&pdf(vec![], b""), &settings).is_err());
        assert!(run_err(b"not a pdf"));
    }

    fn run_err(bytes: &[u8]) -> bool {
        let settings = Settings::new(Direction::ToUnicode(Options::default()));
        convert_file(bytes, &settings).is_err()
    }
}
