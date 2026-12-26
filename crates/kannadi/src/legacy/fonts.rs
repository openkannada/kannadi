//! Legacy font names: the layout a font draws, and which fonts draw Kannada digits.

use super::Layout;

/// The glyph layout of text set in the font named `name`, or `None` for a font
/// this crate has no table for. Case, spaces, quotes and punctuation in the name
/// are ignored.
///
/// - [`Layout::Nudi`]: the ANSI Nudi fonts (Nudi 01 e to Nudi 28 k,
///   Nudi web, Nudi vedic, Nudi kvk, Nudi Akshar, Nudi Akshara) and Baraha's BRH
///   fonts for Kannada. The PostScript names some of them carry in PDF files, such
///   as Nudi-02 and K-vanjre-10, are known too. The Unicode
///   Nudi fonts, such as Nudi Parijatha, names that say Uni or Unicode, and
///   Baraha's BRH fonts for other scripts are not legacy Kannada fonts.
/// - [`Layout::Akruti`]: AkrutiKndPadma and its weights. Other Akruti Kannada
///   fonts, such as AkrutiKndPadmini, were not checked and are left out.
/// - [`Layout::ShreeLipi`]: Shree-Kan-0850, also with a style word such as Bold
///   after it. Other Shree-Kan numbers were not checked; [`is_legacy_font`] still
///   knows them.
/// - [`Layout::ShreeLipi7`]: SHREE-KAN7-0850 and SHREE-KAN7-Shreenidhi-0850, the
///   Shree-Lipi 7 fonts of the Karnataka school board's papers.
/// - [`Layout::NudiB`]: Nudi B-Akshara (NudiB-Akshar), the bilingual Nudi font.
/// - [`Layout::KanEng`]: the Kan-Eng fonts (Kan-EngPraja, Kan-EngDeepa,
///   Kan-EngKarn, Kan-EngVani, Kan-EngUsha), which share 1 layout.
///
/// ```
/// use kannadi::legacy::{font_layout, Layout};
///
/// assert_eq!(font_layout("BRH Kannada"), Some(Layout::Nudi));
/// assert_eq!(font_layout("AkrutiKndPadmaDemi"), Some(Layout::Akruti));
/// assert_eq!(font_layout("Shree-Kan-0850"), Some(Layout::ShreeLipi));
/// assert_eq!(font_layout("NudiB-Akshar"), Some(Layout::NudiB));
/// assert_eq!(font_layout("Nudi Parijatha"), None);
/// ```
pub fn font_layout(name: &str) -> Option<Layout> {
    let key = key(name);
    if key.contains("uni") {
        return None;
    }
    if let Some(rest) = key.strip_prefix("brh") {
        return (!BRH_OTHER_SCRIPTS.iter().any(|s| rest.starts_with(s))).then_some(Layout::Nudi);
    }
    if key.starts_with("nudibakshar") {
        return Some(Layout::NudiB);
    }
    if key.starts_with("kaneng") {
        return Some(Layout::KanEng);
    }
    if key.starts_with("akrutikndpadma") {
        return Some(Layout::Akruti);
    }
    for (font, layout) in SHREE_LIPI_FONTS {
        if key
            .strip_prefix(font)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
        {
            return Some(layout);
        }
    }
    if NUDI_POSTSCRIPT_NAMES.contains(&key.as_str()) {
        return Some(Layout::Nudi);
    }
    let rest = key.strip_prefix("nudi")?;
    let numbered = rest.len() >= 2 && rest.bytes().take(2).all(|b| b.is_ascii_digit());
    let named = NUDI_FAMILIES.iter().any(|f| rest.starts_with(f));
    (numbered || named).then_some(Layout::Nudi)
}

/// True for a font that stores Kannada as glyph codes in place of letters: the
/// fonts [`font_layout`] knows, the other Shree-Lipi Shree-Kan fonts, such as
/// Shree-Kan-0851, and the fonts Baraha had before the BRH ones, such as Baraha
/// Kan New. The last 2 kinds have no table yet, so [`font_layout`] gives `None`
/// for them.
///
/// ```
/// use kannadi::legacy::{font_layout, is_legacy_font};
///
/// assert!(is_legacy_font("Shree-Kan-0851"));
/// assert_eq!(font_layout("Shree-Kan-0851"), None);
/// assert!(!is_legacy_font("Arial"));
/// ```
pub fn is_legacy_font(name: &str) -> bool {
    let key = key(name);
    font_layout(name).is_some() || is_shree_lipi(&key) || is_old_baraha(&key)
}

/// True for the Nudi fonts that draw Kannada digits at the ASCII digit codes: the
/// `k` fonts, such as Nudi 04 k, Nudi web 01 k and the Unicode NudiUni04k, and the
/// older fonts named Akshara. Those named Akshar draw Latin digits.
///
/// ```
/// use kannadi::legacy::draws_kannada_digits;
///
/// assert!(draws_kannada_digits("Nudi 04 k"));
/// assert!(draws_kannada_digits("Nudi Akshara-02"));
/// assert!(!draws_kannada_digits("Nudi 01 e"));
/// assert!(!draws_kannada_digits("Nudi Akshar-02"));
/// ```
pub fn draws_kannada_digits(name: &str) -> bool {
    let key = key(name);
    let Some(rest) = key.strip_prefix("nudi") else {
        return false;
    };
    let rest = rest.strip_prefix("uni").unwrap_or(rest);
    if rest.starts_with("akshara") || rest.starts_with("bakshara") {
        return !rest.starts_with("bakshara2");
    }
    let style = ["vedic", "kvk", "web"]
        .iter()
        .find_map(|f| rest.strip_prefix(f))
        .or_else(|| {
            rest.starts_with(|c: char| c.is_ascii_digit())
                .then_some(rest)
        });
    let is_k = style.is_some_and(|s| {
        s.trim_start_matches(|c: char| c.is_ascii_digit())
            .starts_with('k')
    });
    is_k || key.starts_with("nudi18e")
}

/// The Unicode font of the same design as a numbered Nudi font: NudiUni05e for
/// Nudi 05 e. Kannada Ganaka Parishat made these for Nudi 01 to Nudi 20. Gives
/// `None` for every other font.
///
/// ```
/// use kannadi::legacy::{nudi_legacy_font, nudi_unicode_font};
///
/// assert_eq!(nudi_unicode_font("Nudi 05 e").as_deref(), Some("NudiUni05e"));
/// assert_eq!(nudi_legacy_font("NudiUni05e").as_deref(), Some("Nudi 05 e"));
/// assert_eq!(nudi_unicode_font("Nudi 25 e"), None);
/// ```
pub fn nudi_unicode_font(name: &str) -> Option<String> {
    let key = key(name);
    let (number, digits) = numbered_design(key.strip_prefix("nudi")?)?;
    Some(format!("NudiUni{number}{digits}"))
}

/// The legacy font of the same design as a Unicode NudiUni font, the inverse of
/// [`nudi_unicode_font`].
pub fn nudi_legacy_font(name: &str) -> Option<String> {
    let key = key(name);
    let (number, digits) = numbered_design(key.strip_prefix("nudiuni")?)?;
    Some(legacy_name(number, digits))
}

/// The numbered Nudi font that draws the letters of `name` with Kannada digits
/// (its `k` font) or Latin ones (its `e` font). Gives `None` for a font not made
/// in such a pair.
///
/// ```
/// use kannadi::legacy::nudi_font_with_digits;
///
/// assert_eq!(nudi_font_with_digits("Nudi 05 e", true).as_deref(), Some("Nudi 05 k"));
/// assert_eq!(nudi_font_with_digits("Nudi 05 e", false).as_deref(), Some("Nudi 05 e"));
/// assert_eq!(nudi_font_with_digits("BRH Kannada", true), None);
/// ```
pub fn nudi_font_with_digits(name: &str, kannada: bool) -> Option<String> {
    let key = key(name);
    let rest = key.strip_prefix("nudi")?;
    let number = rest.get(..2).filter(|n| is_number(n, 28))?;
    matches!(&rest[2..], "e" | "k").then(|| legacy_name(number, if kannada { "k" } else { "e" }))
}

/// The number and `e` or `k` of a design made both as a legacy and a Unicode font.
fn numbered_design(rest: &str) -> Option<(&str, &str)> {
    let (number, digits) = (rest.get(..2)?, rest.get(2..)?);
    (is_number(number, 20) && matches!(digits, "e" | "k")).then_some((number, digits))
}

fn is_number(text: &str, last: u8) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
        && text.parse().is_ok_and(|n: u8| (1..=last).contains(&n))
}

/// A numbered font's family name, which Word matches exactly.
fn legacy_name(number: &str, digits: &str) -> String {
    // KaGaPa's font files name number 17 with 2 spaces.
    let space = if number == "17" { "  " } else { " " };
    format!("Nudi {number}{space}{digits}")
}

/// Shree-Kan followed by its number, as in Shree-Kan-0850 and SHREE-KAN-0851.
fn is_shree_lipi(key: &str) -> bool {
    !key.contains("uni")
        && key
            .strip_prefix("shreekan")
            .is_some_and(|rest| rest.bytes().next().is_some_and(|b| b.is_ascii_digit()))
}

/// Baraha Kan, Kan New, Kan Vedic, Kan Music, Baraha Vijay and Kai Baraha, whose
/// codes are not those of the BRH fonts.
fn is_old_baraha(key: &str) -> bool {
    let old = ["barahakan", "barahavijay", "kaibaraha"];
    !key.contains("uni") && old.iter().any(|name| key.starts_with(name))
}

/// A font name in lowercase letters and digits only.
fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The Shree-Lipi fonts whose glyphs were checked, as [`key`] gives their names.
const SHREE_LIPI_FONTS: [(&str, Layout); 3] = [
    ("shreekan0850", Layout::ShreeLipi),
    ("shreekan70850", Layout::ShreeLipi7),
    ("shreekan7shreenidhi0850", Layout::ShreeLipi7),
];

/// Nudi fonts named by a word in place of a number.
const NUDI_FAMILIES: [&str; 4] = ["akshar", "vedic", "kvk", "web"];

/// Names inside the font files of Nudi Akshar and Akshara 05, 11, 12 and 14.
const NUDI_POSTSCRIPT_NAMES: [&str; 2] = ["kvanjre10", "sri04ethin"];

/// Baraha also made BRH fonts for these scripts, in other layouts. BRH Kalidasa
/// is a Devanagari font.
const BRH_OTHER_SCRIPTS: [&str; 18] = [
    "kalidasa",
    "braille",
    "latin",
    "devanagari",
    "sanskrit",
    "hindi",
    "marathi",
    "tamil",
    "telugu",
    "malayalam",
    "bengali",
    "assamese",
    "gujarati",
    "gurmukhi",
    "gurumukhi",
    "punjabi",
    "oriya",
    "odia",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudi_and_brh_fonts() {
        for f in [
            "Nudi 01 e",
            "Nudi 05 k",
            "NudiAkshara",
            "Nudi Akshar-14",
            "BRH Kannada",
            "BRHKannada-Bold",
            "\"BRH Sirigannada\"",
            "brh kasturi",
            "Nudi 28 k",
            "Nudi web 01 e",
            "Nudiweb01eBold",
            "Nudi vedic k",
            "Nudi kvk e",
            "Nudi-02",
            "K-vanjre-10",
            "Sri04ethin",
        ] {
            assert_eq!(font_layout(f), Some(Layout::Nudi), "{f}");
        }
    }

    #[test]
    fn kan_eng_fonts() {
        for f in [
            "Kan-EngPraja",
            "Kan-EngDeepa,Bold",
            "Kan-EngPrajaBold",
            "Kan-EngKarn",
            "Kan-EngVani",
        ] {
            assert_eq!(font_layout(f), Some(Layout::KanEng), "{f}");
        }
        assert_eq!(font_layout("KanDevraj"), None);
    }

    #[test]
    fn nudi_b_akshara_fonts() {
        for f in [
            "NudiB-Akshar",
            "Nudi B-Akshara",
            "NudiB-Akshar,Bold",
            "nudi b akshar",
        ] {
            assert_eq!(font_layout(f), Some(Layout::NudiB), "{f}");
        }
    }

    #[test]
    fn akruti_fonts() {
        for f in [
            "AkrutiKndPadma",
            "AkrutiKndPadmaDemi",
            "AkrutiKndPadma,Bold",
            "Akruti Knd Padma Demib",
        ] {
            assert_eq!(font_layout(f), Some(Layout::Akruti), "{f}");
        }
    }

    #[test]
    fn unicode_and_other_script_fonts_are_not_legacy() {
        for f in [
            "Nudi Parijatha",
            "NudiUni01e",
            "NudiUniAnanth05e",
            "Nudi Diacritic",
            "Nudi KSCLP",
            "Nudi ISCII",
            "Nudi",
            "Nudi Unicode 01",
            "BRH Devanagari",
            "BRH Telugu",
            "BRH Latin",
            "BRH Kalidasa",
            "BRH Braille",
            "BRH Oriya",
            "BRH Gurmukhi",
            "BRH Gurumukhi",
            "BRH Punjabi",
            "BRH Odia",
            "BRH Assamese",
            "Baraha Devanagari",
            "Baraha Kan Unicode",
            "Tunga",
            "Noto Sans Kannada",
            "Arial",
            "AkrutiKndPadmini",
            "AkrutiDevPriya",
            "Shree Kannada",
            "Nudi 01 e Uni",
            "BRH Kannada Unicode",
            "Shree-Kan-0850 Unicode",
        ] {
            assert_eq!(font_layout(f), None, "{f}");
            assert!(!is_legacy_font(f), "{f}");
        }
    }

    #[test]
    fn shree_kan_0850_fonts() {
        for f in ["Shree-Kan-0850", "SHREE-KAN-0850", "Shree Kan 0850 Bold"] {
            assert_eq!(font_layout(f), Some(Layout::ShreeLipi), "{f}");
        }
    }

    #[test]
    fn shree_lipi_7_fonts() {
        for f in [
            "SHREE-KAN7-0850",
            "SHREE-KAN7-0850 Bold",
            "SHREE-KAN7-Shreenidhi-0850",
        ] {
            assert_eq!(font_layout(f), Some(Layout::ShreeLipi7), "{f}");
        }
        for f in ["SHREE-KAN7-0851", "SHREE-KAN7-Shreenidhi-0851"] {
            assert!(is_legacy_font(f), "{f}");
            assert_eq!(font_layout(f), None, "{f}");
        }
    }

    #[test]
    fn other_shree_lipi_fonts_are_legacy_with_no_table() {
        for f in ["SHREE-KAN-0851", "Shree Kan 0853 Bold", "Shree-Kan-08500"] {
            assert!(is_legacy_font(f), "{f}");
            assert_eq!(font_layout(f), None, "{f}");
        }
        assert!(is_legacy_font("BRH Kannada"));
    }

    #[test]
    fn older_baraha_fonts_are_legacy_with_no_table() {
        for f in [
            "Baraha Kan",
            "Baraha Kan New",
            "Baraha Kan Vedic",
            "Baraha Vijay",
            "Kai Baraha",
        ] {
            assert!(is_legacy_font(f), "{f}");
            assert_eq!(font_layout(f), None, "{f}");
        }
    }

    #[test]
    fn kannada_digit_fonts() {
        for f in [
            "Nudi 04 k",
            "Nudi01k",
            "Nudi01k-Bold",
            "Nudi01k-Italic",
            "Nudi 05 k Bold",
            "Nudi web 01 k",
            "Nudi vedic k",
            "Nudi kvk k",
            "Nudi Akshara",
            "Nudi Akshara-02",
            "Nudi B-Akshara",
            "Nudi BAkshara1",
            "Nudi 18 e",
            "NudiUni04k",
        ] {
            assert!(draws_kannada_digits(f), "{f}");
        }
        for f in [
            "Nudi 01 e",
            "Nudi web 01 e",
            "Nudi vedic e",
            "Nudi kvk e",
            "Nudi Akshar",
            "Nudi Akshar-02",
            "NudiB-Akshar",
            "Nudi BAkshar1",
            "Nudi BAkshara2",
            "NudiUni18e",
            "NudiUni01e",
            "NudiKSCLP",
            "BRH Kannada",
            "AkrutiKndPadma",
        ] {
            assert!(!draws_kannada_digits(f), "{f}");
        }
    }

    #[test]
    fn numbered_nudi_fonts_pair_with_their_unicode_fonts() {
        for n in 1..=20 {
            for digits in ["e", "k"] {
                let unicode = format!("NudiUni{n:02}{digits}");
                let legacy = nudi_legacy_font(&unicode).unwrap();
                assert_eq!(nudi_unicode_font(&legacy), Some(unicode));
                assert_eq!(font_layout(&legacy), Some(Layout::Nudi));
            }
        }
        assert_eq!(
            nudi_legacy_font("Nudi Uni 01 k").as_deref(),
            Some("Nudi 01 k")
        );
        assert_eq!(
            nudi_legacy_font("NudiUni17e").as_deref(),
            Some("Nudi 17  e")
        );
        for f in [
            "Nudi 21 e",
            "Nudi 00 e",
            "Nudi web 01 e",
            "Nudi",
            "NudiUni01e",
            "ನುಡಿ",
        ] {
            assert_eq!(nudi_unicode_font(f), None, "{f}");
        }
        for f in [
            "Nudi 01 e",
            "NudiUni21e",
            "NudiUni",
            "Nudi Parijatha",
            "Tunga",
        ] {
            assert_eq!(nudi_legacy_font(f), None, "{f}");
        }
    }

    #[test]
    fn a_numbered_font_has_a_pair_for_each_kind_of_digit() {
        assert_eq!(
            nudi_font_with_digits("Nudi 25 k", false).as_deref(),
            Some("Nudi 25 e")
        );
        for f in [
            "Nudi 29 e",
            "Nudi web 01 e",
            "Nudi Akshar-02",
            "NudiUni01e",
            "Tunga",
        ] {
            assert_eq!(nudi_font_with_digits(f, true), None, "{f}");
        }
    }
}
