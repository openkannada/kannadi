//! PDF files through [`kannadi_flow::pdf::read`].
#![cfg(feature = "pdf")]

use kannadi::legacy::{font_layout, to_unicode, Layout, Options};
use kannadi_flow::pdf::{self, Line};
use kannadi_flow::Part;
use lopdf::{
    dictionary, Document, EncryptionState, EncryptionVersion, Object, Permissions, Stream,
};

/// `legacy.docx` exported to PDF by LibreOffice with the legacy fonts replaced by
/// bundled fonts, so the reader finds them by their glyph codes. See the README
/// beside it.
fn fixture() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../kannadi-cli/tests/fixtures/legacy.pdf"
    );
    std::fs::read(path).unwrap()
}

fn unicode(line: &Line) -> String {
    line.parts
        .iter()
        .map(|part| match part {
            Part::Legacy { codes, layout, .. } => {
                to_unicode(codes, *layout, &Options::default()).text
            }
            Part::Text { text, .. } | Part::NoTable { text, .. } => text.clone(),
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[test]
fn a_libreoffice_pdf_reads_as_legacy_parts_and_kept_text() {
    let pdf = pdf::read(&fixture(), &font_layout).unwrap();
    assert!(pdf.problems.is_empty(), "{:?}", pdf.problems);
    assert_eq!(pdf.pages.len(), 1);
    let lines = &pdf.pages[0].lines;
    let text: Vec<String> = lines.iter().map(unicode).collect();
    assert_eq!(
        text,
        [
            "ಕಾಮಗಾರಿ ಕೈಗೊಳ್ಳವುದು. ಸರ್ಕಾರಿ ಪ್ರೌಢಶಾಲಾ ಕಟ್ಟಡಗಳಿಗೆ ಅಗತ್ಯವಿರುವ",
            "ಪೀರಿಕೆ ರಾಜ್ಯದಲ್ಲಿನ ಗ್ರಾಮೀಣ ಪ್ರದೇಶಗಳ ಅಭಿವೃದ್ದಿಯು ಗ್ರಾಮೀಣ",
            "ಪ್ರದೇಶಗಳ ಕೃಷಿಉತ್ಪಾದಕತೆ ಮತ್ತು ಇತರೆ ಆರ್ಥಿಕ ಚಟುವಟಿಕೆಗಳ",
            "Rural Development Department, 2002: ಸುಧಾರಣೆಯನ್ನು ಅವಲಂಬಿಸಿದ್ದು, ಮಾನವ",
            "ಸಂಪನ್ಮೂಲಗಳ ಗುಣಮಟ್ಟವನ್ನು",
            "ಕರ್ನಾಟಕ ಸರ್ಕಾರ",
            "2002",
            "ಅಂದಾಜು ಅಂದಾಜು ಅಂದಾಜು ಪ್ರಾರಂಭ ಶಿಲ್ಕು ಎ. ರಾಜಸ್ವ ಲೆಕ್ಕ ಜಮೆ ರಾಜ್ಯ ತೆರಿಗೆ",
            "ಶಿಕ್ಷಣ, ಆರೋಗ್ಯ, ವೈದ್ಯಕೀಯ ಶಿಕ್ಷಣ, ನೀರು ಸರಬರಾಜು, ಮತ್ತು",
            "ಕೇಂದ್ರ ತೆರಿಗೆಯಲ್ಲಿ ಪಾಲು",
            "ಕೇಂದ್ರ ಸರ್ಕಾರದ",
            "ಅನುದಾನಗಳು ತೆರಿಗೆಯೇತರ",
            "Total",
            "End",
        ]
    );
    // The English run is kept and the Nudi run after it is legacy codes.
    assert!(
        matches!(&lines[3].parts[..], [Part::Text { text: t, .. }, Part::Legacy { layout: Layout::Nudi, .. }] if t.starts_with("Rural"))
    );
    // Its font has no name in the PDF, so its codes tell it is Akruti.
    assert!(matches!(
        &lines[8].parts[..],
        [Part::Legacy {
            layout: Layout::Akruti,
            ..
        }]
    ));
    assert!(lines.iter().all(|l| l.unreadable == 0));
    // The header stands apart from the body, and the table rows have wide gaps.
    let paragraphs: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].starts_paragraph)
        .collect();
    assert_eq!(paragraphs, [1, 12, 13]);
}

#[test]
fn not_a_pdf_is_an_error() {
    let e = pdf::read(b"%PDF-1.4 nothing", &font_layout).unwrap_err();
    assert!(format!("{e:#}").contains("not a readable PDF"), "{e:#}");
}

/// A 1-page PDF drawing `PÀ£ÀßqÀ` (ಕನ್ನಡ) in Nudi 01 e, encrypted with these passwords.
fn encrypted(user_password: &str) -> Vec<u8> {
    save(encrypted_doc(user_password))
}

fn save(mut doc: Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn encrypted_doc(user_password: &str) -> Document {
    let mut doc = Document::with_version("1.5");
    doc.trailer.set(
        "ID",
        Object::Array(vec![
            Object::string_literal(b"0123456789abcdef"),
            Object::string_literal(b"fedcba9876543210"),
        ]),
    );
    let pages = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "Nudi 01 e",
        "Encoding" => "WinAnsiEncoding",
    });
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 12 Tf 72 700 Td (P\xC0\xA3\xC0\xDFq\xC0) Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let state = EncryptionState::try_from(EncryptionVersion::V2 {
        document: &doc,
        owner_password: "owner",
        user_password,
        key_length: 128,
        permissions: Permissions::all(),
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
    doc
}

#[test]
fn a_pdf_that_needs_a_password_is_refused_and_one_with_only_an_owner_password_opens() {
    let e = pdf::read(&encrypted("user"), &font_layout).unwrap_err();
    assert!(
        format!("{e:#}").contains("encrypted and needs a password"),
        "{e:#}"
    );
    let pdf = pdf::read(&encrypted(""), &font_layout).unwrap();
    assert_eq!(unicode(&pdf.pages[0].lines[0]), "ಕನ್ನಡ");
}

#[test]
fn an_encryption_dictionary_written_in_the_trailer_is_refused() {
    let mut doc = encrypted_doc("user");
    let id = doc.trailer.get(b"Encrypt").unwrap().as_reference().unwrap();
    let dict = doc.objects.remove(&id).unwrap();
    doc.trailer.set("Encrypt", dict);
    let e = pdf::read(&save(doc), &font_layout).unwrap_err();
    assert!(
        format!("{e:#}").contains("encrypted and needs a password"),
        "{e:#}"
    );
}
