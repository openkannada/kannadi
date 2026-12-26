//! Which styles in `word/styles.xml` set a legacy font.

use std::collections::HashMap;

use anyhow::Result;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::convert::Fonts;

use super::xml::attr;

/// The fonts a `w:rFonts` element names. `None` inherits the setting; an empty
/// name is a theme font, which is never a legacy one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunFonts {
    /// The font of Latin text and of legacy glyph codes.
    pub latin: Option<String>,
    /// The complex-script font, which Word draws Unicode Kannada in.
    pub complex: Option<String>,
}

impl RunFonts {
    /// These fonts, with each one that is not set taken from `next`.
    pub fn or(self, next: RunFonts) -> RunFonts {
        RunFonts {
            latin: self.latin.or(next.latin),
            complex: self.complex.or(next.complex),
        }
    }
}

/// The fonts of a run, as far as styles say.
#[derive(Debug, Default)]
pub struct Styles {
    styles: HashMap<String, Style>,
    default_paragraph: Option<String>,
    /// From `w:docDefaults`.
    default: RunFonts,
}

#[derive(Debug, Default)]
struct Style {
    based_on: Option<String>,
    fonts: RunFonts,
}

impl Styles {
    pub fn parse(source: &str, fonts: &Fonts) -> Result<Self> {
        let mut styles = Styles::default();
        let mut reader = Reader::from_str(source);
        let mut current: Option<(String, Style)> = None;
        let mut in_defaults = false;
        loop {
            match reader.read_event()? {
                Event::Eof => break,
                Event::Empty(e) if e.name().as_ref() == "w:style" => {
                    let id = attr(&e, "w:styleId").unwrap_or_default();
                    let paragraph = attr(&e, "w:type").as_deref() == Some("paragraph");
                    let default = attr(&e, "w:default");
                    if paragraph && matches!(default.as_deref(), Some("1" | "true" | "on")) {
                        styles.default_paragraph = Some(id.clone());
                    }
                    styles.styles.insert(id, Style::default());
                }
                Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                    "w:docDefaults" => in_defaults = true,
                    "w:style" => {
                        let id = attr(&e, "w:styleId").unwrap_or_default();
                        let paragraph = attr(&e, "w:type").as_deref() == Some("paragraph");
                        let default = attr(&e, "w:default");
                        if paragraph && matches!(default.as_deref(), Some("1" | "true" | "on")) {
                            styles.default_paragraph = Some(id.clone());
                        }
                        current = Some((id, Style::default()));
                    }
                    "w:basedOn" => {
                        if let Some((_, style)) = current.as_mut() {
                            style.based_on = attr(&e, "w:val");
                        }
                    }
                    "w:rFonts" => {
                        let set = run_fonts(&e, fonts);
                        if let Some((_, style)) = current.as_mut() {
                            style.fonts = set.or(std::mem::take(&mut style.fonts));
                        } else if in_defaults {
                            styles.default = set.or(std::mem::take(&mut styles.default));
                        }
                    }
                    _ => {}
                },
                Event::End(e) => match e.name().as_ref() {
                    "w:docDefaults" => in_defaults = false,
                    "w:style" => {
                        if let Some((id, style)) = current.take() {
                            styles.styles.insert(id, style);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Ok(styles)
    }

    /// The fonts of a style, each from the nearest style it is based on that sets it.
    pub fn fonts(&self, id: &str) -> RunFonts {
        let mut fonts = RunFonts::default();
        let mut id = id;
        for _ in 0..32 {
            let Some(style) = self.styles.get(id) else {
                break;
            };
            fonts = fonts.or(style.fonts.clone());
            let Some(next) = style.based_on.as_deref() else {
                break;
            };
            id = next;
        }
        fonts
    }

    /// The fonts of a paragraph's style. A paragraph with no style, or with a
    /// style the document does not define, has the default paragraph style.
    pub fn paragraph(&self, id: Option<&str>) -> RunFonts {
        id.filter(|id| self.styles.contains_key(*id))
            .or(self.default_paragraph.as_deref())
            .map_or_else(RunFonts::default, |id| self.fonts(id))
    }

    pub fn document_default(&self) -> RunFonts {
        self.default.clone()
    }
}

/// The fonts a `w:rFonts` element sets. Word draws Latin-1 glyph codes with the
/// `w:ascii` and `w:hAnsi` fonts. In each slot a theme font wins over a named
/// font. A legacy font in either of those 2 slots wins.
pub fn run_fonts(e: &BytesStart, fonts: &Fonts) -> RunFonts {
    let slot = |named, theme| {
        attr(e, theme)
            .map(|_| String::new())
            .or_else(|| attr(e, named))
    };
    let ascii = slot("w:ascii", "w:asciiTheme");
    let high = slot("w:hAnsi", "w:hAnsiTheme");
    let high_is_legacy = high.as_deref().is_some_and(|f| fonts.layout(f).is_some());
    let ascii_is_legacy = ascii.as_deref().is_some_and(|f| fonts.layout(f).is_some());
    RunFonts {
        latin: if high_is_legacy && !ascii_is_legacy {
            high
        } else {
            ascii.or(high)
        },
        complex: slot("w:cs", "w:cstheme"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: &str = r#"<w:styles xmlns:w="w">
        <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi"/></w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:type="paragraph" w:default="true" w:styleId="Normal"><w:rPr><w:rFonts w:ascii="Nudi 01 e" w:hAnsi="Nudi 01 e" w:cs="NudiUni01e"/></w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="Heading1"><w:basedOn w:val="Normal"/></w:style>
        <w:style w:type="paragraph" w:styleId="English"><w:basedOn w:val="Normal"/><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Loop"><w:basedOn w:val="Loop"/></w:style>
        <w:style w:type="paragraph" w:styleId="Plain"/>
    </w:styles>"#;

    fn named(latin: &str, complex: &str) -> RunFonts {
        let set = |f: &str| (f != "-").then(|| f.to_string());
        RunFonts {
            latin: set(latin),
            complex: set(complex),
        }
    }

    #[test]
    fn theme_fonts_win_in_their_slot() {
        let fonts = Fonts::default();
        let rfonts = |attrs: &str| {
            let xml = format!("<w:rFonts {attrs}/>");
            let mut reader = Reader::from_str(&xml);
            match reader.read_event().unwrap() {
                Event::Empty(e) => run_fonts(&e.into_owned(), &fonts),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(rfonts(r#"w:ascii="Nudi 01 e""#), named("Nudi 01 e", "-"));
        assert_eq!(
            rfonts(r#"w:ascii="Arial" w:hAnsi="AkrutiKndPadmaDemi""#),
            named("AkrutiKndPadmaDemi", "-")
        );
        assert_eq!(
            rfonts(r#"w:ascii="Nudi 04 k" w:hAnsi="Nudi 01 e""#),
            named("Nudi 04 k", "-")
        );
        let themed = r#"w:ascii="Nudi 01 e" w:hAnsi="Nudi 01 e" w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi""#;
        assert_eq!(rfonts(themed), named("", "-"));
        assert_eq!(rfonts(r#"w:cs="Tunga""#), named("-", "Tunga"));
        assert_eq!(
            rfonts(r#"w:cs="Tunga" w:cstheme="minorBidi""#),
            named("-", "")
        );
    }

    #[test]
    fn styles_inherit_each_font() {
        let styles = Styles::parse(STYLES, &Fonts::default()).unwrap();
        let normal = named("Nudi 01 e", "NudiUni01e");
        assert_eq!(styles.fonts("Normal"), normal);
        assert_eq!(styles.fonts("Heading1"), normal);
        assert_eq!(styles.fonts("English"), named("Arial", "NudiUni01e"));
        assert_eq!(styles.fonts("Loop"), RunFonts::default());
        assert_eq!(styles.fonts("Missing"), RunFonts::default());
        assert_eq!(styles.paragraph(None), normal);
        assert_eq!(styles.paragraph(Some("Gone")), normal);
        assert_eq!(
            styles.paragraph(Some("English")),
            named("Arial", "NudiUni01e")
        );
        assert_eq!(styles.paragraph(Some("Plain")), RunFonts::default());
        assert_eq!(styles.document_default(), named("", "-"));
    }
}
