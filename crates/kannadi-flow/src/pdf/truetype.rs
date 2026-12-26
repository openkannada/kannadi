//! The character table of a TrueType font embedded in a PDF.

use std::collections::HashMap;

use kannadi::legacy::decode_windows_1252;
use lopdf::{Dictionary, Document, Object};
use ttf_parser::{cmap, PlatformId, RawFace, Tag};

use super::{resolve, LIMIT};

/// The most subtables read, since a small hostile file can list 65,535 of them.
/// Fonts have a few.
const MAX_SUBTABLES: u16 = 16;

/// The codes that draw each glyph of a composite legacy font, as Windows-1252
/// characters, by the `cmap` table of the TrueType file it embeds. Empty when the
/// font has no such table or its strings are not glyph numbers.
pub fn legacy_codes(doc: &Document, font: &Dictionary) -> HashMap<u16, Vec<char>> {
    font_file(doc, font)
        .and_then(|file| codes(&file))
        .unwrap_or_default()
}

/// The TrueType file of a Type0 font whose string codes are its glyph numbers.
fn font_file(doc: &Document, font: &Dictionary) -> Option<Vec<u8>> {
    let is_name = |object: &Object, name: &[u8]| object.as_name().is_ok_and(|n| n == name);
    if !is_name(entry(doc, font, b"Encoding")?, b"Identity-H") {
        return None;
    }
    let fonts = entry(doc, font, b"DescendantFonts")?.as_array().ok()?;
    let descendant = resolve(doc, fonts.first()?)?.as_dict().ok()?;
    if entry(doc, descendant, b"CIDToGIDMap").is_some_and(|map| !is_name(map, b"Identity")) {
        return None;
    }
    let descriptor = entry(doc, descendant, b"FontDescriptor")?.as_dict().ok()?;
    let file = entry(doc, descriptor, b"FontFile2")?.as_stream().ok()?;
    file.decompressed_content_with_limit(LIMIT).ok()
}

fn entry<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    resolve(doc, dict.get(key).ok()?)
}

fn codes(file: &[u8]) -> Option<HashMap<u16, Vec<char>>> {
    let table = RawFace::parse(file, 0)
        .ok()?
        .table(Tag::from_bytes(b"cmap"))?;
    let mut codes: HashMap<u16, Vec<char>> = HashMap::new();
    let subtables = cmap::Table::parse(table)?.subtables;
    let subtables = (0..subtables.len().min(MAX_SUBTABLES)).filter_map(|i| subtables.get(i));
    // A Macintosh subtable's codes are not Windows-1252.
    for subtable in
        subtables.filter(|s| matches!(s.platform_id, PlatformId::Unicode | PlatformId::Windows))
    {
        for byte in 0x20..=0xFF {
            let c = decode_windows_1252(&[byte]).chars().next()?;
            // Symbol fonts put their codes at U+F000.
            let glyphs = [u32::from(c), 0xF000 + u32::from(byte)]
                .into_iter()
                .filter_map(|c| subtable.glyph_index(c));
            for glyph in glyphs {
                let of_glyph = codes.entry(glyph.0).or_default();
                if !of_glyph.contains(&c) {
                    of_glyph.push(c);
                }
            }
        }
    }
    Some(codes)
}
