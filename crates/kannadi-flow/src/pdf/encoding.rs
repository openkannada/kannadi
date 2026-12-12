//! Simple font encodings. [`FontEncoding`] reads a font's strings from tables kept
//! here, as lopdf's `get_font_encoding` does, apart from 2 cases: a glyph name it
//! does not know leaves only its own code to the base encoding, and a `Differences`
//! list given by reference is read. lopdf rejects the whole list and reads the font
//! on StandardEncoding. Its own glyph-name lookup compiles to 1 function of 527 KB
//! of WebAssembly, which Node 24 runs out of memory optimizing.
//!
//! [`differences`] reads a `Differences` list on a Windows-1252 base for the codes
//! legacy fonts use, where lopdf reads a list with no `BaseEncoding` on
//! StandardEncoding. Glyph names and `uniXXXX` names give their characters,
//! `c<n>` names give code n, and the rest keep their code's Windows-1252
//! character, or its StandardEncoding one when the list has no base.

mod tables;

use std::rc::Rc;

use kannadi::legacy::{decode_windows_1252, windows_1252_byte, windows_1252_char};
use lopdf::{Dictionary, Document, Object};

use super::cmap::CMap;
use super::resolve;
use tables::{
    MAC_EXPERT_ENCODING, MAC_ROMAN_ENCODING, NAMES, PDF_DOC_ENCODING, STANDARD_ENCODING,
    WIN_ANSI_ENCODING,
};

/// How a font's string bytes become text.
pub enum FontEncoding {
    /// A base encoding; codes with no glyph give no text.
    Table(&'static [Option<char>; 256]),
    /// A `Differences` list over another encoding. A code whose glyph name is not
    /// known here is read by that encoding.
    Differences(Box<[Option<char>; 256]>, Box<FontEncoding>),
    /// The font's ToUnicode map.
    Unicode(Rc<CMap>),
    /// UTF-16BE, for the UniGB-UCS2-H and UniGB-UTF16-H CMaps.
    Utf16,
    /// A named encoding with no table here; its strings cannot be read.
    Unread,
}

impl FontEncoding {
    /// The encoding of `font`, with its ToUnicode map if it has one. `None` if the
    /// dictionary is not a font. An encoding that cannot be read falls back to
    /// StandardEncoding, and a named encoding with no table here is
    /// [`FontEncoding::Unread`].
    pub fn of(doc: &Document, font: &Dictionary, to_unicode: Option<Rc<CMap>>) -> Option<Self> {
        if font.get(b"Type").and_then(Object::as_name).ok() != Some(b"Font") {
            return None;
        }
        let read = match font.get(b"Encoding") {
            Ok(object) => Self::from_object(doc, object, to_unicode.as_ref()),
            Err(_) => Some(to_unicode.map_or(Self::Table(&STANDARD_ENCODING), Self::Unicode)),
        };
        Some(read.unwrap_or(Self::Table(&STANDARD_ENCODING)))
    }

    fn from_object(doc: &Document, object: &Object, to_unicode: Option<&Rc<CMap>>) -> Option<Self> {
        match resolve(doc, object)? {
            Object::Name(name) => Self::named(name, to_unicode),
            Object::Dictionary(dict) => {
                let typed = dict.get(b"Type").and_then(Object::as_name);
                if typed.is_ok_and(|t| t != b"Encoding") {
                    return None;
                }
                let base = match dict.get(b"BaseEncoding").and_then(Object::as_name) {
                    Ok(name) => Self::named(name, to_unicode)?,
                    Err(_) => Self::Table(&STANDARD_ENCODING),
                };
                let Ok(list) = dict.get(b"Differences") else {
                    return Some(base);
                };
                let mut map = Box::new([None; 256]);
                let mut code = 0u8;
                for item in resolve(doc, list)?.as_array().ok()? {
                    match item {
                        Object::Integer(n) => code = u8::try_from(*n).ok()?,
                        Object::Name(name) => {
                            map[usize::from(code)] = glyph(name);
                            code = code.wrapping_add(1);
                        }
                        _ => return None,
                    }
                }
                Some(Self::Differences(map, Box::new(base)))
            }
            _ => None,
        }
    }

    fn named(name: &[u8], to_unicode: Option<&Rc<CMap>>) -> Option<Self> {
        Some(match name {
            b"StandardEncoding" => Self::Table(&STANDARD_ENCODING),
            b"MacRomanEncoding" => Self::Table(&MAC_ROMAN_ENCODING),
            b"MacExpertEncoding" => Self::Table(&MAC_EXPERT_ENCODING),
            b"WinAnsiEncoding" => Self::Table(&WIN_ANSI_ENCODING),
            b"PDFDocEncoding" => Self::Table(&PDF_DOC_ENCODING),
            b"Identity-H" | b"Identity-V" => Self::Unicode(to_unicode?.clone()),
            b"UniGB-UCS2-H" | b"UniGB-UTF16-H" => Self::Utf16,
            _ => Self::Unread,
        })
    }

    /// The text of `bytes`, or `None` if the encoding cannot read them.
    pub fn decode(&self, bytes: &[u8]) -> Option<String> {
        match self {
            Self::Table(table) => Some(
                bytes
                    .iter()
                    .filter_map(|&b| table[usize::from(b)])
                    .collect(),
            ),
            Self::Differences(map, base) => {
                let mut out = String::new();
                for &b in bytes {
                    match map[usize::from(b)] {
                        Some(c) => out.push(c),
                        None => out.push_str(&base.decode(&[b])?),
                    }
                }
                Some(out)
            }
            Self::Unicode(cmap) => Some(cmap.read(bytes).0),
            Self::Utf16 => {
                let units = bytes.chunks(2).map(|pair| match *pair {
                    [hi, lo] => u16::from_be_bytes([hi, lo]),
                    _ => 0xFFFD,
                });
                Some(
                    char::decode_utf16(units)
                        .map(|c| c.unwrap_or('\u{FFFD}'))
                        .collect(),
                )
            }
            Self::Unread => None,
        }
    }
}

/// The character of a glyph name in the base encodings.
fn standard_name(name: &[u8]) -> Option<char> {
    let name = std::str::from_utf8(name).ok()?;
    let i = NAMES.binary_search_by(|&(n, _)| n.cmp(name)).ok()?;
    Some(NAMES[i].1)
}

/// The character for each code of a simple font with a `Differences` list and no
/// base encoding other than WinAnsi. A name with no known character keeps the
/// code's Windows-1252 character, or with no base encoding its StandardEncoding
/// character where it has one.
pub fn differences(doc: &Document, font: &Dictionary) -> Option<Vec<char>> {
    let encoding = resolve(doc, font.get(b"Encoding").ok()?)?.as_dict().ok()?;
    let base = encoding.get(b"BaseEncoding").and_then(Object::as_name).ok();
    if base.is_some_and(|b| b != b"WinAnsiEncoding") {
        return None;
    }
    let list = resolve(doc, encoding.get(b"Differences").ok()?)?;
    let mut table: Vec<char> = (0..=255u8)
        .map(|b| {
            decode_windows_1252(&[b])
                .chars()
                .next()
                .unwrap_or('\u{FFFD}')
        })
        .collect();
    let mut code = 0usize;
    for item in list.as_array().ok()? {
        match item {
            Object::Integer(n) => code = usize::try_from(*n).unwrap_or(256),
            Object::Name(name) => {
                if let Some(slot) = table.get_mut(code) {
                    // Chrome names Type 3 glyphs /g0 and on: read by StandardEncoding,
                    // codes C1 up are accents, which do not pass for legacy text.
                    let standard = || STANDARD_ENCODING[code].filter(|_| base.is_none());
                    if let Some(c) = glyph(name).or_else(standard) {
                        *slot = c;
                    }
                }
                code += 1;
            }
            _ => {}
        }
    }
    Some(table)
}

/// Codes by string byte for a font named as legacy whose codes were renumbered,
/// as [`renumbered_codes`] gives them. Other bytes keep their own code. `None`
/// if no name gives a code.
pub fn glyph_codes(doc: &Document, font: &Dictionary) -> Option<Vec<char>> {
    let named = renumbered_codes(doc, font);
    if named.is_empty() {
        return None;
    }
    let mut table: Vec<char> = (0..=255u8).map(windows_1252_char).collect();
    for (byte, c) in named {
        table[usize::from(byte)] = c;
    }
    Some(table)
}

/// The legacy code each glyph name gives, by string byte, in a font whose
/// `Differences` list starts below code 32, the mark of renumbered codes; empty
/// for any other font. `G<n>` gives code n: Acrobat Distiller names the glyphs
/// of the Akruti TrueType fonts it converts so, and the glyph named `G112` is the
/// font's code 112. Other names give their character, where it has a
/// Windows-1252 code: Ghostscript keeps names such as `macron` and `mu1` in
/// renumbered Nudi subsets.
pub fn renumbered_codes(doc: &Document, font: &Dictionary) -> Vec<(u8, char)> {
    let list = differences_list(doc, font).unwrap_or(&[]);
    if !matches!(list.first(), Some(Object::Integer(n)) if *n < 32) {
        return Vec::new();
    }
    let mut named = Vec::new();
    let mut code = 0usize;
    for item in list {
        match item {
            Object::Integer(n) => code = usize::try_from(*n).unwrap_or(256),
            Object::Name(name) => {
                let c = code_name(name)
                    .map(windows_1252_char)
                    .or_else(|| glyph(name).filter(|&c| windows_1252_byte(c).is_some()));
                if let (Ok(byte), Some(c)) = (u8::try_from(code), c) {
                    named.push((byte, c));
                }
                code += 1;
            }
            _ => {}
        }
    }
    named
}

/// The items of a simple font's `Differences` list.
fn differences_list<'a>(doc: &'a Document, font: &'a Dictionary) -> Option<&'a [Object]> {
    let encoding = resolve(doc, font.get(b"Encoding").ok()?)?.as_dict().ok()?;
    resolve(doc, encoding.get(b"Differences").ok()?)?
        .as_array()
        .ok()
        .map(Vec::as_slice)
}

/// The code in a glyph name `G<n>`, with n from 0 to 255 written in decimal.
fn code_name(name: &[u8]) -> Option<u8> {
    numbered(name, b"G")
}

/// The code in a glyph name made of `prefix` and 1 to 3 decimal digits, up to 255.
fn numbered(name: &[u8], prefix: &[u8]) -> Option<u8> {
    let digits = name.strip_prefix(prefix)?;
    if digits.is_empty() || digits.len() > 3 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

fn glyph(name: &[u8]) -> Option<char> {
    if let Some(c) = standard_name(name) {
        return Some(c);
    }
    let name = std::str::from_utf8(name).ok().filter(|n| !n.is_empty())?;
    // Ghostscript names a glyph with no standard name `c` and its code in decimal.
    if let Some(code) = numbered(name.as_bytes(), b"c") {
        return Some(windows_1252_char(code));
    }
    let hex = name.strip_prefix("uni").filter(|h| h.len() == 4)?;
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    #[test]
    fn names_give_characters_and_unknown_names_keep_their_code() {
        let doc = Document::new();
        let font = dictionary! {
            "Encoding" => dictionary! { "Differences" => vec![
                Object::Integer(1),
                Object::Name(b"currency".to_vec()),
                Object::Name(b"Eth".to_vec()),
                Object::Name(b"c129".to_vec()),
                Object::Name(b"uni0C95".to_vec()),
                Object::Name(b"bullet".to_vec()),
                Object::Name(Vec::new()),
                Object::Name(b"afii10017".to_vec()),
                Object::Name(b"c300".to_vec()),
                Object::Name(b"fi".to_vec()),
                Object::Name(b"mu1".to_vec()),
            ] },
        };
        let table = differences(&doc, &font).unwrap();
        assert_eq!(table[1], '¤');
        assert_eq!(table[2], 'Ð');
        assert_eq!(table[3], '\u{81}');
        assert_eq!(table[4], 'ಕ');
        assert_eq!(table[5], '•');
        assert_eq!(table[6], '\u{6}');
        assert_eq!(table[7], 'А');
        assert_eq!(table[8], '\u{8}');
        assert_eq!(table[9], 'ﬁ');
        // Nudi fonts made by some converters name ಷ, at code B5, by this alias of µ.
        assert_eq!(table[10], 'µ');
        assert_eq!(table[0x41], 'A');
    }

    #[test]
    fn a_renumbered_list_gives_the_legacy_codes_its_names_stand_for() {
        let list = |first: i64| {
            dictionary! { "Encoding" => dictionary! { "Differences" => vec![
                Object::Integer(first),
                Object::Name(b"macron".to_vec()),
                Object::Name(b"G112".to_vec()),
                Object::Name(b"uni0C95".to_vec()),
                Object::Name(b"a17".to_vec()),
                Object::Name(b"mu1".to_vec()),
            ] } }
        };
        let doc = Document::new();
        assert_eq!(
            renumbered_codes(&doc, &list(1)),
            [(1, '\u{AF}'), (2, 'p'), (5, '\u{B5}')]
        );
        assert!(renumbered_codes(&doc, &list(32)).is_empty());
        assert_eq!(glyph_codes(&doc, &list(1)).unwrap()[3], '\u{3}');
    }

    #[test]
    fn unknown_names_read_by_standard_encoding_only_with_no_base() {
        let list = vec![Object::Integer(0xC1), Object::Name(b"g101".to_vec())];
        let bare = dictionary! { "Encoding" => dictionary! { "Differences" => list.clone() } };
        assert_eq!(differences(&Document::new(), &bare).unwrap()[0xC1], '`');
        let on_win_ansi = dictionary! { "Encoding" => dictionary! {
            "BaseEncoding" => "WinAnsiEncoding",
            "Differences" => list,
        } };
        assert_eq!(
            differences(&Document::new(), &on_win_ansi).unwrap()[0xC1],
            'Á'
        );
    }

    #[test]
    fn other_base_encodings_are_left_to_the_font_encoding() {
        let font = dictionary! {
            "Encoding" => dictionary! {
                "BaseEncoding" => Object::Name(b"MacRomanEncoding".to_vec()),
                "Differences" => vec![Object::Integer(65), Object::Name(b"B".to_vec())],
            },
        };
        assert!(differences(&Document::new(), &font).is_none());
        let font =
            dictionary! { "Type" => "Font", "Encoding" => font.get(b"Encoding").unwrap().clone() };
        assert_eq!(read(&font, None, b"AB\x80").unwrap(), "BBÄ");
    }

    fn font(encoding: Object) -> Dictionary {
        dictionary! { "Type" => "Font", "Encoding" => encoding }
    }

    fn read(font: &Dictionary, cmap: Option<&str>, bytes: &[u8]) -> Option<String> {
        let cmap = cmap.map(|m| Rc::new(CMap::parse(m.as_bytes())));
        FontEncoding::of(&Document::new(), font, cmap)?.decode(bytes)
    }

    #[test]
    fn base_encodings_read_their_codes() {
        let named = |name: &str| font(Object::Name(name.as_bytes().to_vec()));
        assert_eq!(
            read(&named("WinAnsiEncoding"), None, b"A\x80\x95").unwrap(),
            "A€•"
        );
        assert_eq!(
            read(&named("MacRomanEncoding"), None, b"\x80\xA5").unwrap(),
            "Ä•"
        );
        assert_eq!(
            read(&named("StandardEncoding"), None, b"\x27\xAE\x80").unwrap(),
            "’ﬁ"
        );
        assert_eq!(read(&named("PDFDocEncoding"), None, b"\x84").unwrap(), "—");
        assert_eq!(
            read(&named("MacExpertEncoding"), None, b"\x56").unwrap(),
            "ﬀ"
        );
        assert_eq!(
            read(&named("UniGB-UCS2-H"), None, b"\x0C\x95\x0C").unwrap(),
            "ಕ\u{FFFD}"
        );
        assert_eq!(read(&named("Symbol"), None, b"a"), None);
    }

    #[test]
    fn differences_override_their_base_and_unknown_names_fall_back_to_it() {
        let encoding = dictionary! {
            "BaseEncoding" => "MacRomanEncoding",
            "Differences" => vec![
                Object::Integer(65),
                Object::Name(b"uni0C95".to_vec()),
                Object::Name(b"no-such-glyph".to_vec()),
                Object::Name(b"bullet".to_vec()),
            ],
        };
        assert_eq!(
            read(&font(Object::Dictionary(encoding)), None, b"ABC\x80").unwrap(),
            "ಕB•Ä"
        );
        let on_standard = dictionary! { "Differences" => vec![Object::Integer(65), Object::Name(b"Eth".to_vec())] };
        assert_eq!(
            read(&font(Object::Dictionary(on_standard)), None, b"A\x27").unwrap(),
            "Ð’"
        );
    }

    #[test]
    fn the_unicode_map_reads_identity_fonts_and_fonts_with_no_encoding() {
        let map = "1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
            1 beginbfchar\n<0001> <0C950CCD0CB7>\nendbfchar\n";
        let identity = font(Object::Name(b"Identity-H".to_vec()));
        assert_eq!(read(&identity, Some(map), b"\x00\x01").unwrap(), "ಕ್ಷ");
        // With no map to read it by, the font falls back to StandardEncoding.
        assert_eq!(read(&identity, None, b"\x00\x41").unwrap(), "A");
        let bare = dictionary! { "Type" => "Font" };
        assert_eq!(read(&bare, Some(map), b"\x00\x01").unwrap(), "ಕ್ಷ");
        assert_eq!(read(&bare, None, b"A\x27").unwrap(), "A’");
        assert_eq!(read(&dictionary! {}, None, b"A"), None);
    }

    #[test]
    fn a_referenced_list_is_read_and_a_broken_one_falls_back_to_standard() {
        let mut doc = Document::new();
        let list = doc.add_object(vec![
            Object::Integer(65),
            Object::Name(b"afii10017".to_vec()),
        ]);
        let font = font(Object::Dictionary(dictionary! {
            "BaseEncoding" => "WinAnsiEncoding",
            "Differences" => Object::Reference(list),
        }));
        let encoding = FontEncoding::of(&doc, &font, None).unwrap();
        assert_eq!(encoding.decode(b"AB\x80").unwrap(), "АB€");
        for list in [
            vec![Object::Integer(300), Object::Name(b"A".to_vec())],
            vec![Object::Integer(65), Object::Real(1.0)],
        ] {
            let broken = dictionary! { "BaseEncoding" => "WinAnsiEncoding", "Differences" => list };
            assert_eq!(read(&font_of(broken), None, b"\x27\x80").unwrap(), "’");
        }
    }

    fn font_of(encoding: Dictionary) -> Dictionary {
        font(Object::Dictionary(encoding))
    }
}
