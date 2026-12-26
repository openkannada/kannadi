//! PDF files read for their text, behind the `pdf` feature.

use kannadi::legacy;
use kannadi_flow::pdf::{FontProblem, Pdf, Problem};
use kannadi_flow::Part;
use wasm_bindgen::prelude::*;

use crate::WordText;

/// Reads a PDF file for its text and the layout of each legacy font, as
/// [`kannadi_flow::pdf::read`] does for the `kannadi` command: lines in the
/// order the pages draw them, an empty line between paragraphs and between
/// pages, and no spaces at the end of a line. Text in fonts that cannot be read
/// is left out and listed in `skippedFonts`.
///
/// # Errors
///
/// Throws for a file that is not a readable PDF, and with these messages:
///
/// - "the PDF is encrypted and needs a password to open"
/// - "the PDF's Kannada text is in fonts that cannot be read", when the only
///   Kannada was in such fonts
/// - "the PDF's text is in fonts with no character map, so it cannot be read"
/// - "the PDF's pages could not be read"
/// - "the PDF has no text layer; its pages may be scanned images, which need OCR"
/// - "the PDF has no Kannada text"
#[wasm_bindgen(js_name = readPdf)]
pub fn read_pdf(bytes: &[u8]) -> Result<WordText, JsError> {
    pdf_text(bytes).map_err(|e| JsError::new(&e))
}

fn pdf_text(bytes: &[u8]) -> Result<WordText, String> {
    let pdf = kannadi_flow::pdf::read(bytes, &legacy::font_layout).map_err(|e| format!("{e:#}"))?;
    let mut text = segments(&pdf);
    let mut unmapped_font = false;
    let mut kannada_font = false;
    for problem in &pdf.problems {
        match problem {
            Problem::Page { number, .. } => {
                if text.problem_pages.last() != Some(number) {
                    text.problem_pages.push(*number);
                }
            }
            Problem::Font { name, reason } => {
                kannada_font |= reason.is_kannada();
                unmapped_font |= *reason == FontProblem::RenumberedSubset;
                text.skipped_fonts.push(name.clone());
            }
            _ => {}
        }
    }
    if has_kannada(&text) {
        return Ok(text);
    }
    let letters = text
        .texts
        .iter()
        .any(|t| t.chars().any(char::is_alphabetic));
    Err(if kannada_font {
        "the PDF's Kannada text is in fonts that cannot be read"
    } else if (unmapped_font || text.unreadable > 0) && !letters {
        "the PDF's text is in fonts with no character map, so it cannot be read"
    } else if text.texts.is_empty() && !text.problem_pages.is_empty() {
        "the PDF's pages could not be read"
    } else if text.texts.is_empty() {
        "the PDF has no text layer; its pages may be scanned images, which need OCR"
    } else {
        "the PDF has no Kannada text"
    }
    .to_string())
}

fn segments(pdf: &Pdf) -> WordText {
    let mut out = WordText::default();
    for page in &pdf.pages {
        let mut blank = true;
        for line in &page.lines {
            let unreadable = u32::try_from(line.unreadable).unwrap_or(u32::MAX);
            out.unreadable = out.unreadable.saturating_add(unreadable);
            blank |= line.starts_paragraph;
            let parts = trimmed(&line.parts);
            if parts.is_empty() {
                continue;
            }
            if !out.texts.is_empty() {
                out.push(if blank { "\n\n" } else { "\n" }, None, false, "", "");
            }
            blank = false;
            parts.iter().for_each(|part| out.push_part(part, &[], ""));
        }
    }
    out
}

/// The parts with no white space at the end.
fn trimmed(parts: &[Part]) -> Vec<Part> {
    let mut parts = parts.to_vec();
    while let Some(last) = parts.last_mut() {
        let (Part::Legacy { codes: text, .. }
        | Part::Text { text, .. }
        | Part::NoTable { text, .. }) = last;
        text.truncate(text.trim_end().len());
        if !text.is_empty() {
            break;
        }
        parts.pop();
    }
    parts
}

/// Whether any segment holds Kannada: legacy glyph codes other than spaces, or
/// kept text with a character in the Kannada block (U+0C80 to U+0CFF).
fn has_kannada(text: &WordText) -> bool {
    text.texts.iter().zip(&text.layouts).any(|(text, layout)| {
        if layout.is_empty() {
            text.chars().any(|c| ('\u{0C80}'..='\u{0CFF}').contains(&c))
        } else {
            text.chars().any(|c| !c.is_whitespace())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Dictionary, Document, Object, Stream};

    /// A 1-page PDF drawing `content` with `F1` set to a TrueType font named `font`.
    fn pdf(font: &str, content: &[u8]) -> Vec<u8> {
        pdf_with(vec![("F1", simple_font(font))], content, None)
    }

    fn simple_font(name: &str) -> Dictionary {
        dictionary! {
            "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => name,
            "Encoding" => "WinAnsiEncoding", "FirstChar" => 32,
            "Widths" => vec![Object::Integer(500); 224],
        }
    }

    fn pdf_with(fonts: Vec<(&str, Dictionary)>, content: &[u8], filter: Option<&str>) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let mut font_refs = Dictionary::new();
        for (name, font) in fonts {
            font_refs.set(name, doc.add_object(font));
        }
        let mut stream = Dictionary::new();
        if let Some(filter) = filter {
            stream.set("Filter", filter);
        }
        let contents = doc.add_object(Stream::new(stream, content.to_vec()));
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

    fn converted(text: &WordText) -> String {
        text.texts
            .iter()
            .zip(&text.layouts)
            .map(|(t, layout)| match layout.parse::<legacy::Layout>() {
                Ok(layout) => legacy::to_unicode(t, layout, &legacy::Options::default()).text,
                Err(_) => t.clone(),
            })
            .collect()
    }

    #[test]
    fn a_libreoffice_pdf_gives_segments_with_paragraphs_apart() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../kannadi-cli/tests/fixtures/legacy.pdf"
        );
        let text = pdf_text(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(text.layouts[..3], ["nudi", "", "nudi"]);
        assert_eq!(text.texts[1], "\n\n");
        assert!(text.layouts.contains(&"akruti".to_string()));
        assert_eq!(
            converted(&text),
            "ಕಾಮಗಾರಿ ಕೈಗೊಳ್ಳವುದು. ಸರ್ಕಾರಿ ಪ್ರೌಢಶಾಲಾ ಕಟ್ಟಡಗಳಿಗೆ ಅಗತ್ಯವಿರುವ\n\n\
             ಪೀರಿಕೆ ರಾಜ್ಯದಲ್ಲಿನ ಗ್ರಾಮೀಣ ಪ್ರದೇಶಗಳ ಅಭಿವೃದ್ದಿಯು ಗ್ರಾಮೀಣ\n\
             ಪ್ರದೇಶಗಳ ಕೃಷಿಉತ್ಪಾದಕತೆ ಮತ್ತು ಇತರೆ ಆರ್ಥಿಕ ಚಟುವಟಿಕೆಗಳ\n\
             Rural Development Department, 2002: ಸುಧಾರಣೆಯನ್ನು ಅವಲಂಬಿಸಿದ್ದು, ಮಾನವ\n\
             ಸಂಪನ್ಮೂಲಗಳ ಗುಣಮಟ್ಟವನ್ನು\n\
             ಕರ್ನಾಟಕ ಸರ್ಕಾರ\n\
             2002\n\
             ಅಂದಾಜು ಅಂದಾಜು ಅಂದಾಜು ಪ್ರಾರಂಭ ಶಿಲ್ಕು ಎ. ರಾಜಸ್ವ ಲೆಕ್ಕ ಜಮೆ ರಾಜ್ಯ ತೆರಿಗೆ\n\
             ಶಿಕ್ಷಣ, ಆರೋಗ್ಯ, ವೈದ್ಯಕೀಯ ಶಿಕ್ಷಣ, ನೀರು ಸರಬರಾಜು, ಮತ್ತು\n\
             ಕೇಂದ್ರ ತೆರಿಗೆಯಲ್ಲಿ ಪಾಲು\n\
             ಕೇಂದ್ರ ಸರ್ಕಾರದ\n\
             ಅನುದಾನಗಳು ತೆರಿಗೆಯೇತರ\n\n\
             Total\n\n\
             End"
        );
    }

    #[test]
    fn lines_lose_trailing_spaces_and_empty_lines_are_dropped() {
        let text = pdf_text(&pdf(
            "Nudi 01 e",
            b"BT /F1 12 Tf 72 700 Td (P\xC0\xA3\xC0\xDFq\xC0   ) Tj 0 -14 Td (   ) Tj 0 -14 Td (P\xC0) Tj ET",
        ))
        .unwrap();
        assert_eq!(
            text.texts,
            ["P\u{C0}\u{A3}\u{C0}\u{DF}q\u{C0}", "\n", "P\u{C0}"]
        );
        assert_eq!(text.layouts, ["nudi", "", "nudi"]);
    }

    #[test]
    fn pdfs_with_nothing_to_convert_say_why() {
        let no_text = pdf("Arial", b"0 0 m 100 100 l S");
        assert!(pdf_text(&no_text).unwrap_err().contains("no text layer"));
        let english = pdf(
            "Arial",
            b"BT /F1 12 Tf 72 700 Td (Annual report 2002) Tj ET",
        );
        assert_eq!(
            pdf_text(&english).unwrap_err(),
            "the PDF has no Kannada text"
        );
        let no_table = pdf(
            "Shree-Kan-0851",
            b"BT /F1 12 Tf 72 700 Td (\xC0\xA3\xC0\xDF\xC0 \xC0\xA3\xC0\xDF\xC0) Tj ET",
        );
        assert!(pdf_text(&no_table)
            .unwrap_err()
            .contains("fonts that cannot be read"));
        assert!(pdf_text(b"not a pdf")
            .unwrap_err()
            .contains("not a readable PDF"));
    }

    #[test]
    fn unicode_text_in_a_font_with_no_map_is_not_called_english() {
        let font = dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "AAAAAA+NotoSansKannada",
            "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Dictionary(dictionary! {
                "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "AAAAAA+NotoSansKannada",
                "CIDSystemInfo" => dictionary! {
                    "Registry" => Object::string_literal("Adobe"),
                    "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
                },
                "DW" => 1000,
            })],
        };
        let bytes = pdf_with(
            vec![("F1", font)],
            b"BT /F1 12 Tf 72 700 Td <00010002> Tj ET",
            None,
        );
        assert_eq!(
            pdf_text(&bytes).unwrap_err(),
            "the PDF's text is in fonts with no character map, so it cannot be read"
        );
    }

    #[test]
    fn a_page_that_cannot_be_read_is_not_called_a_scan() {
        let bytes = pdf_with(
            vec![("F1", simple_font("Nudi 01 e"))],
            b"BT 72 700 Td (P\xC0) Tj /Missing 12 Tf (P\xC0) Tj ET",
            None,
        );
        assert_eq!(
            pdf_text(&bytes).unwrap_err(),
            "the PDF's pages could not be read"
        );
    }

    #[test]
    fn text_left_out_is_listed() {
        let bytes = pdf_with(
            vec![
                ("F1", simple_font("Nudi 01 e")),
                ("F2", simple_font("Shree-Kan-0851")),
            ],
            b"BT /F1 12 Tf 72 700 Td (P\xC0\xA3\xC0\xDFq\xC0) Tj \
              /F2 12 Tf 0 -14 Td (\xC0\xA3\xC0\xDF\xC0 \xC0\xA3\xC0\xDF\xC0) Tj \
              /F3 12 Tf 0 -14 Td (abc) Tj ET",
            None,
        );
        let text = pdf_text(&bytes).unwrap();
        assert_eq!(text.texts, ["P\u{C0}\u{A3}\u{C0}\u{DF}q\u{C0}"]);
        assert_eq!(text.skipped_fonts, ["Shree-Kan-0851"]);
        assert_eq!(text.problem_pages, [1]);
        assert_eq!(text.unreadable, 0);
    }

    #[test]
    fn a_paragraph_break_survives_a_line_with_nothing_to_show() {
        let bytes = pdf_with(
            vec![
                ("F1", simple_font("Nudi 01 e")),
                ("F2", simple_font("Shree-Kan-0851")),
            ],
            b"BT /F1 12 Tf 72 700 Td (P\xC0) Tj 0 -14 Td (P\xC0) Tj \
              /F2 12 Tf 0 -40 Td (\xC0\xA3\xC0\xDF\xC0 \xC0\xA3\xC0\xDF\xC0) Tj \
              /F1 12 Tf 0 -14 Td (P\xC0) Tj ET",
            None,
        );
        let text = pdf_text(&bytes).unwrap();
        assert_eq!(text.texts, ["P\u{C0}", "\n", "P\u{C0}", "\n\n", "P\u{C0}"]);
    }
}
