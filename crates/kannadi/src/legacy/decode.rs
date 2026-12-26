use std::borrow::Cow;
use std::ops::Range;
use std::sync::OnceLock;

use unicode_normalization::{is_nfc_quick, IsNormalized, UnicodeNormalization};

use crate::chars::{class, is_consonant, Class, ANUSVARA, NUKTA, VIRAMA, ZWJ, ZWNJ};
use crate::lookup::Lookup;
use crate::numerals::to_kannada_digit;

use super::table::{rows, subscripts, Entry};
use super::{aspirated, is_passthrough, is_unicode_kannada, repeats_a_modifier, Layout};

/// Settings for [`to_unicode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Write digits as Kannada digits. Use this for text set in the `k` variants of
    /// the Nudi fonts, which draw Kannada digits at the ASCII digit positions.
    pub kannada_digits: bool,
    /// Turn a zero typed between a Kannada letter or vowel sign and the next letter
    /// into an anusvara (ಂ), a common typing habit in legacy documents: ಪ್ರಾರ0ಭ
    /// becomes ಪ್ರಾರಂಭ.
    pub zero_as_anusvara: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            kannada_digits: false,
            zero_as_anusvara: true,
        }
    }
}

/// A glyph the converter could not place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unknown {
    /// Byte offset of the glyph in the input.
    pub offset: usize,
    /// The glyph, as it appears in the input.
    pub glyph: char,
}

/// The result of a conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    /// The Unicode text. Unknown glyphs are kept as they were, apart from a stray
    /// mahaprana stroke, which is left out.
    pub text: String,
    /// Glyphs the converter could not place: glyphs with no known meaning, and
    /// known glyphs in a position they cannot take, such as a second arkavattu.
    pub unknown: Vec<Unknown>,
    /// Byte ranges in `text` that are not valid syllables: a mark with no letter,
    /// 2 vowel signs on 1 consonant, a sign on a vowel letter, or a consonant shape
    /// typed without its sign. A clean conversion has none.
    pub malformed: Vec<Range<usize>>,
}

impl Conversion {
    /// True if every glyph was converted and every syllable is well formed.
    pub fn is_clean(&self) -> bool {
        self.unknown.is_empty() && self.malformed.is_empty()
    }
}

/// Converts text typed in a legacy font with glyph layout `layout` to Unicode
/// Kannada.
///
/// The input is the text as stored, read as Windows-1252: Word documents and web
/// pages give it that way. For raw bytes, use [`decode_windows_1252`](super::decode_windows_1252) first.
/// Only pass text that was set in a legacy font; English text in the same document
/// would be converted too.
///
/// ```
/// use kannadi::legacy::{to_unicode, Layout, Options};
///
/// let converted = to_unicode("PÀ£ÀßqÀ", Layout::Nudi, &Options::default());
/// assert_eq!(converted.text, "ಕನ್ನಡ");
/// assert!(converted.is_clean());
/// ```
pub fn to_unicode(text: &str, layout: Layout, options: &Options) -> Conversion {
    let table = table(layout);
    let mut writer = Writer::new(text.len() * 2, table);
    decode(text, table, options, &mut writer, |_| true);
    writer.finish()
}

/// How many steps [`decode`] takes between calls to its `go_on`.
const CHECK_EVERY: usize = 256;

/// Feeds `text` to `writer`. Every [`CHECK_EVERY`] steps it asks `go_on`, and stops
/// with false if the answer is false.
fn decode(
    text: &str,
    table: &'static Table,
    options: &Options,
    writer: &mut Writer,
    mut go_on: impl FnMut(&Writer) -> bool,
) -> bool {
    let lookup = &table.lookup;
    let mut pos = 0;
    let mut steps = 0usize;
    // The match at `pos`, when the step before looked it up already.
    let mut ahead = None;
    while let Some(c) = text[pos..].chars().next() {
        steps += 1;
        if steps % CHECK_EVERY == 0 && !go_on(writer) {
            return false;
        }
        let rest = &text[pos..];
        let found = ahead
            .take()
            .unwrap_or_else(|| lookup.longest_match(rest.chars()));
        // A sequence that starts with a space joins the syllable before it, if any.
        match found.filter(|_| !c.is_whitespace() || writer.in_syllable()) {
            Some((entry, len)) => {
                let bytes = rest.chars().take(len).map(char::len_utf8).sum();
                writer.apply(entry, pos, &rest[..bytes]);
                pos += bytes;
            }
            None => {
                let next = &rest[c.len_utf8()..];
                let next_match = lookup.longest_match(next.chars());
                let starts_syllable =
                    matches!(next_match, Some((Entry::Letter(_) | Entry::Base(_), _)))
                        || next.chars().next().is_some_and(is_letter);
                writer.plain((pos, c), options, starts_syllable);
                ahead = Some(next_match);
                pos += c.len_utf8();
            }
        }
    }
    true
}

/// Converts text typed in a Nudi or Baraha ANSI font to Unicode Kannada: the same
/// as [`to_unicode`] with [`Layout::Nudi`].
///
/// ```
/// use kannadi::legacy::{nudi_to_unicode, Options};
///
/// assert_eq!(nudi_to_unicode("PÀ£ÀßqÀ", &Options::default()).text, "ಕನ್ನಡ");
/// ```
pub fn nudi_to_unicode(text: &str, options: &Options) -> Conversion {
    to_unicode(text, Layout::Nudi, options)
}

/// The layout `text` reads best in: the one whose conversion has the fewest unknown
/// glyphs and malformed syllables, then the fewest Latin letters, then the fewest
/// viramas, then the first in [`Layout::ALL`]. Use it for legacy text whose font is not known, such as
/// pasted text. Short text can read cleanly in more than 1 layout; the more text,
/// the surer the choice.
///
/// ```
/// use kannadi::legacy::{best_layout, Layout};
///
/// assert_eq!(best_layout("PÀ£ÀßqÀ"), Layout::Nudi);
/// assert_eq!(best_layout("dâ}â"), Layout::Akruti);
/// ```
pub fn best_layout(text: &str) -> Layout {
    best_in_order(text, trial_order(text))
}

/// The layout with the lowest score, then the first in [`Layout::ALL`], trying
/// layouts in `order`. Every count in a score only grows as the text is read, so a
/// layout whose score so far already loses to a finished layout's is dropped.
fn best_in_order(text: &str, order: [Layout; Layout::ALL.len()]) -> Layout {
    let mut best: Option<(Score, Layout)> = None;
    for layout in order {
        let bound = best.map(|(score, l)| (score, l.index()));
        let Some(score) = score(text, layout, bound) else {
            continue;
        };
        if bound.map_or(true, |bound| (score, layout.index()) < bound) {
            best = Some((score, layout));
        }
    }
    best.map_or(Layout::Nudi, |(_, layout)| layout)
}

/// The layouts in the order their scores on the start of `text` rank them, so that
/// [`best_layout`] most likely tries the winner first and the rest stop early.
fn trial_order(text: &str) -> [Layout; Layout::ALL.len()] {
    let mut order = Layout::ALL;
    if text.len() > SAMPLE {
        let mut end = SAMPLE;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        order.sort_by_cached_key(|&layout| score(&text[..end], layout, None));
    }
    order
}

/// How many bytes from the start of the text [`trial_order`] reads.
const SAMPLE: usize = 4096;

/// Unknown glyphs and malformed syllables, then Latin letters, then viramas. On a
/// tie in the first, fewer Latin letters wins, as a layout that draws Latin at the
/// ASCII codes reads any other layout's text cleanly as English; then fewer viramas,
/// as legacy text read in the wrong layout often comes out as a run of clusters,
/// such as ದ್ಬ್ಟ for ಅಥವಾ.
type Score = (usize, usize, usize);

/// The score of `text` in `layout`, or None once (score so far, layout index)
/// passes `bound`.
fn score(text: &str, layout: Layout, bound: Option<(Score, usize)>) -> Option<Score> {
    let table = table(layout);
    let mut writer = Writer::new(text.len() * 2, table);
    let mut tally = Tally::default();
    let finished = decode(text, table, &Options::default(), &mut writer, |w| {
        bound.map_or(true, |bound| (tally.score(w), layout.index()) < bound)
    });
    finished.then(|| {
        writer.flush();
        tally.score(&writer)
    })
}

/// Counts Latin letters and viramas in a writer's output as it grows.
#[derive(Default)]
struct Tally {
    counted: usize,
    latin: usize,
    viramas: usize,
}

impl Tally {
    fn score(&mut self, writer: &Writer) -> Score {
        debug_assert!(self.counted <= writer.out.len());
        for c in writer.out[self.counted..].chars() {
            self.latin += usize::from(c.is_ascii_alphabetic());
            self.viramas += usize::from(c == VIRAMA);
        }
        self.counted = writer.out.len();
        (
            writer.unknown.len() + writer.malformed.len(),
            self.latin,
            self.viramas,
        )
    }
}

/// Byte offsets in legacy `text` where a syllable or other character starts, in
/// order, always including 0 for text that is not empty. Text split only at
/// these offsets converts piece by piece the same way as whole, apart from a zero
/// typed for ಂ at a split. Signs, subscripts and other marks start a piece only at
/// offset 0, and neither does a consonant right after a visible virama, which may need a ZWNJ.
///
/// ```
/// use kannadi::legacy::{syllable_starts, Layout};
///
/// assert_eq!(syllable_starts("PÀ£ÀßqÀ", Layout::Nudi), [0, 3, 9]);
/// ```
pub fn syllable_starts(text: &str, layout: Layout) -> Vec<usize> {
    let table = table(layout);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut starts = Vec::new();
    let mut virama = false;
    let mut i = 0;
    while i < chars.len() {
        let (starts_here, len) = match table
            .lookup
            .longest_match(chars[i..].iter().map(|&(_, c)| c))
        {
            // A visible virama before this consonant may need a ZWNJ, which only the
            // whole syllable shows: a mahaprana stroke or an arkavattu comes after it.
            Some((Entry::Letter(l) | Entry::Base(l), len)) => {
                let after_virama =
                    std::mem::take(&mut virama) && l.chars().next().is_some_and(is_consonant);
                (!after_virama, len)
            }
            Some((entry, len)) => {
                virama |= matches!(entry, Entry::Virama);
                (matches!(entry, Entry::Literal(_) | Entry::None), len)
            }
            None => (true, 1),
        };
        if starts_here || i == 0 {
            starts.push(chars[i].0);
        }
        if starts_here {
            virama = false;
        }
        i += len;
    }
    starts
}

/// [`syllable_starts`] for [`Layout::Nudi`].
pub fn nudi_syllable_starts(text: &str) -> Vec<usize> {
    syllable_starts(text, Layout::Nudi)
}

/// True if `layout` is known to draw something at `c` on its own.
pub(super) fn is_glyph_code(layout: Layout, c: char) -> bool {
    table(layout)
        .lookup
        .longest_match(std::iter::once(c))
        .is_some_and(|(entry, _)| !matches!(entry, Entry::None))
}

struct Table {
    lookup: Lookup<Entry>,
    /// Vowel sign parts and the sign they make together, from rows that key 1 sign
    /// on 2 or more sign glyphs; they join even with other glyphs typed between.
    joins: Vec<(String, String)>,
    subscripts: &'static [char],
}

fn table(layout: Layout) -> &'static Table {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| Layout::ALL.iter().map(|&l| build(l)).collect());
    &tables[layout.index()]
}

fn build(layout: Layout) -> Table {
    let mut lookup = Lookup::new();
    let mut multi = Vec::new();
    for row in rows(layout) {
        if row.key.chars().count() > 1 {
            if let Entry::Sign(sign) = &row.entry {
                multi.push((row.key.clone(), sign.clone()));
            }
        }
        lookup.insert(row.key, row.entry);
    }
    let part = |c: char| match lookup.get(c.encode_utf8(&mut [0; 4])) {
        Some(Entry::Sign(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let joins = multi
        .into_iter()
        .filter_map(|(key, sign)| {
            let parts: String = key.chars().map(part).collect::<Option<_>>()?;
            (parts.nfc().collect::<String>() != sign).then_some((parts, sign))
        })
        .collect();
    Table {
        lookup,
        joins,
        subscripts: subscripts(layout),
    }
}

/// Builds the output and both reports in 1 pass. The output only grows.
struct Writer {
    table: &'static Table,
    out: String,
    unknown: Vec<Unknown>,
    malformed: Vec<Range<usize>>,
    /// The syllable being read, if `open`; its buffers are reused for the next.
    syllable: Syllable,
    open: bool,
    /// The open syllable follows one that ended in a visible virama.
    after_virama: bool,
    scratch: String,
}

impl Writer {
    fn new(capacity: usize, table: &'static Table) -> Self {
        Writer {
            table,
            out: String::with_capacity(capacity),
            unknown: Vec::new(),
            malformed: Vec::new(),
            syllable: Syllable::default(),
            open: false,
            after_virama: false,
            scratch: String::new(),
        }
    }

    /// Applies `entry`, matched by `glyphs` at byte `offset` of the input.
    fn apply(&mut self, entry: &Entry, offset: usize, glyphs: &str) {
        match entry {
            Entry::Letter(letter) => self.start(letter, false),
            Entry::Base(letter) => self.start(letter, true),
            Entry::Ignore => {}
            // A stroke with no letter to aspirate draws a stray tick, so it is reported and left out.
            Entry::Aspirate => {
                if !(self.open && self.syllable.aspirate()) {
                    self.report(offset, glyphs);
                }
            }
            Entry::Literal(l) => {
                self.flush();
                self.out.push_str(l);
            }
            Entry::None => {
                self.flush();
                self.report(offset, glyphs);
                self.out.push_str(glyphs);
            }
            _ if self.open => {
                if !self.syllable.add(entry) {
                    self.syllable.rejected.push_str(glyphs);
                    self.report(offset, glyphs);
                }
            }
            _ => self.stray(entry, offset, glyphs),
        }
    }

    fn in_syllable(&self) -> bool {
        self.open
    }

    fn start(&mut self, letter: &str, needs_sign: bool) {
        let after_syllable = self.open;
        self.flush();
        self.after_virama = after_syllable && self.out.ends_with(VIRAMA);
        self.syllable.reset(letter, needs_sign);
        self.open = true;
    }

    /// Writes a sign, subscript or mark that has no syllable to attach to.
    fn stray(&mut self, entry: &Entry, offset: usize, glyphs: &str) {
        let start = self.out.len();
        match entry {
            Entry::Sign(sign) if !sign.is_empty() => self.out.push_str(sign),
            Entry::Mod(m) => self.out.push(*m),
            Entry::Virama => self.out.push(VIRAMA),
            Entry::Nukta => self.out.push(NUKTA),
            Entry::Ottu(consonants, sign) => {
                for &c in consonants {
                    self.out.push(VIRAMA);
                    self.out.push(c);
                }
                self.out.extend(sign);
            }
            _ => {
                self.report(offset, glyphs);
                self.out.push_str(glyphs);
                return;
            }
        }
        self.malformed.push(start..self.out.len());
    }

    /// Writes a character the table does not cover: digits, spaces, punctuation,
    /// Unicode Kannada already in the text, or an unknown glyph.
    fn plain(&mut self, (offset, c): (usize, char), options: &Options, starts_syllable: bool) {
        self.flush();
        if c.is_ascii_digit() {
            let between_letters =
                starts_syllable && self.out.chars().next_back().is_some_and(is_letter);
            if options.zero_as_anusvara && c == '0' && between_letters {
                self.out.push(ANUSVARA);
            } else if options.kannada_digits {
                self.out.push(to_kannada_digit(c));
            } else {
                self.out.push(c);
            }
            return;
        }
        if !is_passthrough(c) && !is_unicode_kannada(c) {
            self.unknown.push(Unknown { offset, glyph: c });
        }
        self.out.push(c);
    }

    fn report(&mut self, offset: usize, glyphs: &str) {
        self.unknown
            .extend(glyphs.char_indices().map(|(i, glyph)| Unknown {
                offset: offset + i,
                glyph,
            }));
    }

    fn flush(&mut self) {
        let after_virama = std::mem::take(&mut self.after_virama);
        if std::mem::take(&mut self.open) {
            // A visible virama typed before a consonant the layout could have drawn as
            // a subscript shows on the page, which Unicode spells virama + ZWNJ
            // (section 12.8, "Explicit Virama"). Before a consonant with no subscript
            // glyph it is the only way to type the conjunct, so it reads as one,
            // unless it follows ರ alone, which every layout could have typed as the
            // arkavattu. The consonant is known only now, after any mahaprana
            // stroke, and an arkavattu puts ರ first.
            let head = self
                .syllable
                .letter
                .chars()
                .next()
                .filter(|&c| is_consonant(c));
            let head = if self.syllable.arka {
                head.map(|_| 'ರ')
            } else {
                head
            };
            let lone_ra = self
                .out
                .strip_suffix("ರ\u{0CCD}")
                .is_some_and(|rest| !rest.ends_with([VIRAMA, ZWJ]));
            let explicit = head.is_some_and(|c| lone_ra || self.table.subscripts.contains(&c));
            if after_virama && explicit {
                self.out.push(ZWNJ);
            }
            let start = self.out.len();
            if !self
                .syllable
                .write(&mut self.out, &mut self.scratch, &self.table.joins)
            {
                self.malformed.push(start..self.out.len());
            }
        }
    }

    fn finish(mut self) -> Conversion {
        self.flush();
        Conversion {
            text: self.out,
            unknown: self.unknown,
            malformed: self.malformed,
        }
    }
}

#[derive(Default)]
struct Syllable {
    letter: String,
    needs_sign: bool,
    signed: bool,
    signs: String,
    virama: bool,
    ottus: Vec<char>,
    arka: bool,
    nukta: bool,
    mods: String,
    /// Known glyphs that cannot belong here; written after the syllable.
    rejected: String,
}

impl Syllable {
    /// Starts a new syllable on `letter`, keeping the buffers.
    fn reset(&mut self, letter: &str, needs_sign: bool) {
        self.letter.clear();
        self.letter.push_str(letter);
        self.needs_sign = needs_sign;
        self.signed = false;
        self.signs.clear();
        self.virama = false;
        self.ottus.clear();
        self.arka = false;
        self.nukta = false;
        self.mods.clear();
        self.rejected.clear();
    }

    /// Adds a glyph to the syllable; false if it cannot belong here.
    fn add(&mut self, entry: &Entry) -> bool {
        match entry {
            Entry::Virama => {
                self.signed = true;
                !std::mem::replace(&mut self.virama, true)
            }
            Entry::Sign(sign) => {
                self.signed = true;
                self.signs.push_str(sign);
                true
            }
            Entry::Ottu(consonants, sign) => {
                self.ottus.extend(consonants);
                if let Some(sign) = sign {
                    self.signed = true;
                    self.signs.push(*sign);
                }
                true
            }
            Entry::Arka => !std::mem::replace(&mut self.arka, true),
            Entry::Mod(m) => {
                self.mods.push(*m);
                true
            }
            Entry::Nukta => !std::mem::replace(&mut self.nukta, true),
            _ => false,
        }
    }

    /// Turns the head letter into its aspirate; false if it has none.
    fn aspirate(&mut self) -> bool {
        let head = self.letter.chars().next();
        let Some((head, aspirated)) = head.and_then(|h| Some((h, aspirated(h)?))) else {
            return false;
        };
        self.letter
            .replace_range(..head.len_utf8(), aspirated.encode_utf8(&mut [0; 4]));
        true
    }

    /// Writes the syllable in Unicode order, building it in `s`; false if it is not
    /// a valid syllable.
    fn write(&self, out: &mut String, s: &mut String, joins: &[(String, String)]) -> bool {
        let letter = self.letter.as_str();
        let head = letter.chars().next();
        s.clear();
        if self.arka {
            s.push('ರ');
            s.push(VIRAMA);
        }
        let cluster = cluster_len(letter);
        s.push_str(&letter[..cluster]);
        if self.nukta {
            let at = s.len() - cluster + head.map_or(0, char::len_utf8);
            s.insert(at, NUKTA);
        }
        // ರ drawn in full with a subscript under it, which Unicode spells
        // ರ + ZWJ + virama (section 12.8); ರ + virama alone would be the arkavattu.
        let full_ra = letter[..cluster] == *"ರ" && !self.ottus.is_empty() && !self.arka;
        if full_ra {
            s.push(ZWJ);
        }
        for &o in &self.ottus {
            s.push(VIRAMA);
            s.push(o);
        }
        s.push_str(&letter[cluster..]);
        let mut signs = Cow::from(&self.signs);
        for (parts, sign) in joins {
            if signs.contains(parts.as_str()) {
                signs = Cow::from(signs.replace(parts.as_str(), sign));
            }
        }
        s.push_str(&signs);
        if self.virama {
            s.push(VIRAMA);
        }
        s.push_str(&self.mods);
        let start = out.len();
        if is_nfc_quick(s.chars()) == IsNormalized::Yes {
            out.push_str(s);
        } else {
            out.extend(s.nfc());
        }
        let vowel_signs = out[start..]
            .chars()
            .filter(|&c| class(c) == Class::VowelSign)
            .count();
        let on_vowel = head.is_some_and(|c| class(c) == Class::Vowel);
        let aa_ya = head == Some('ಆ') && self.ottus == ['ಯ'];
        let valid = !(self.needs_sign && !self.signed)
            && !(self.nukta && (full_ra || !head.is_some_and(is_consonant)))
            && vowel_signs <= 1
            && !(self.virama && vowel_signs > 0)
            && !repeats_a_modifier(&self.mods)
            && !(on_vowel && (self.arka || self.signed || !(self.ottus.is_empty() || aa_ya)));
        out.push_str(&self.rejected);
        valid
    }
}

/// Where subscripts typed after a letter join it: after its consonant cluster, such
/// as ಕ್ಷ in ಕ್ಷಿ, but before a final ್ರ, which Unicode keeps last (ಶ್ರೀ with ಕ is
/// ಶ್ಕ್ರೀ). A vowel letter counts as 1. The length is in bytes.
fn cluster_len(letter: &str) -> usize {
    let mut end = letter.chars().next().map_or(0, char::len_utf8);
    loop {
        let mut next = letter[end..].chars();
        match (next.next(), next.next()) {
            (Some(VIRAMA), Some(c)) if class(c) == Class::Consonant => {
                end += VIRAMA.len_utf8() + c.len_utf8();
            }
            _ => break,
        }
    }
    const VIRAMA_RA: &str = "\u{0CCD}ರ";
    if end > VIRAMA_RA.len() && letter[..end].ends_with(VIRAMA_RA) {
        end -= VIRAMA_RA.len();
    }
    end
}

fn is_letter(c: char) -> bool {
    matches!(class(c), Class::Vowel | Class::Consonant | Class::VowelSign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{decode_windows_1252, from_unicode, unicode_to_nudi, windows_1252_char};

    fn conv(legacy: &[u8]) -> Conversion {
        nudi_to_unicode(&decode_windows_1252(legacy), &Options::default())
    }

    fn text(legacy: &[u8]) -> String {
        let c = conv(legacy);
        assert!(c.is_clean(), "{c:?}");
        c.text
    }

    #[test]
    fn head_stroke_gives_the_inherent_vowel() {
        assert_eq!(text(&[0x50, 0xC0]), "ಕ");
        assert_eq!(text(&[0x50, 0xEF]), "ಕ್");
        assert_eq!(text(&[0x50, 0xC1]), "ಕಾ");
        assert_eq!(text(&[0x51]), "ಕಿ");
    }

    #[test]
    fn split_vowel_signs_join() {
        assert_eq!(text(&[0x51, 0xC3]), "ಕೀ");
        assert_eq!(text(&[0x50, 0xC9, 0xC3]), "ಕೇ");
        assert_eq!(text(&[0x50, 0xC9, 0xCA]), "ಕೈ");
        assert_eq!(text(&[0x50, 0xC9, 0xC6]), "ಕೊ");
        assert_eq!(text(&[0x50, 0xC9, 0xC6, 0xC3]), "ಕೋ");
    }

    #[test]
    fn subscripts_move_before_the_vowel_sign() {
        assert_eq!(text(&[0x50, 0xC0, 0xCC]), "ಕ್ಕ");
        assert_eq!(
            text(&[0xB8, 0xC9, 0xD6, 0xE7, 0xF6, 0xCA, 0x6D, 0xEF]),
            "ಸ್ಟ್ರೈಟ್"
        );
        assert_eq!(text(&[0xAE, 0x50, 0xC0, 0xEB, 0xF6, 0xE5]), "ಲಕ್ಷ್ಯ");
    }

    #[test]
    fn a_visible_virama_before_a_full_consonant_keeps_a_zwnj() {
        // ಗೆಜೆಟ್‌ನ: ಟ, ್, then ನ in full.
        assert_eq!(
            text(&[0x55, 0xC9, 0x65, 0xC9, 0x6D, 0xEF, 0xA3, 0xC0]),
            "ಗೆಜೆಟ್\u{200C}ನ"
        );
        // ಕುಮಾರ್‌ಗೌಡ: ರ with a visible virama stays ರ, without the arkavattu.
        assert_eq!(text(&[0x67, 0xEF, 0x55, 0xCB, 0x71, 0xC0]), "ರ್\u{200C}ಗೌಡ");
        assert_eq!(text(&[0x6D, 0xEF, 0x20, 0xA3, 0xC0]), "ಟ್ ನ");
        assert_eq!(text(&[0x6D, 0xEF, 0x44]), "ಟ್ಆ");
    }

    #[test]
    fn ra_with_a_visible_virama_keeps_a_zwnj_before_any_consonant() {
        for layout in Layout::ALL {
            for word in [
                "ಕುಮಾರ್\u{200C}ಜೀ",
                "ಸರ್\u{200C}ಹದ್ದು",
                "ಕುಮಾರ್\u{200C}ಶೆಟ್ಟಿ",
                "ಪರ್\u{200C}ಝ",
            ] {
                let e = from_unicode(word, layout);
                if e.unencodable.iter().any(|u| u.character != '\u{200C}') {
                    continue;
                }
                assert!(e.is_clean(), "{layout} {word}: {e:?}");
                assert_eq!(
                    to_unicode(&e.text, layout, &Options::default()).text,
                    word,
                    "{layout}"
                );
            }
        }
        // An arkavattu typed on a vowel letter puts no consonant after the virama.
        let legacy = decode_windows_1252(&[0x4E, 0xEF, 0x41, 0xEC]);
        assert!(!to_unicode(&legacy, Layout::ShreeLipi, &Options::default())
            .text
            .contains('\u{200C}'));
        // A subscript ರ before the virama is not the arkavattu's ರ.
        let legacy = from_unicode("ಕ್ರ್ಢ", Layout::KanEng).text;
        assert!(!to_unicode(&legacy, Layout::KanEng, &Options::default())
            .text
            .contains('\u{200C}'));
    }

    #[test]
    fn a_visible_virama_before_a_consonant_with_no_subscript_glyph_is_a_conjunct() {
        let shree = from_unicode("ಬುಡ್ಢ", Layout::ShreeLipi).text;
        assert_eq!(
            to_unicode(&shree, Layout::ShreeLipi, &Options::default()).text,
            "ಬುಡ್ಢ"
        );
    }

    #[test]
    fn a_mahaprana_stroke_decides_the_consonant_after_a_visible_virama() {
        // Kan-Eng draws ಭ as ಬ with a stroke and has no subscript ಭ, so ದ್ಭ is typed
        // with a visible virama and reads as the conjunct.
        let kan_eng = from_unicode("ಅದ್ಭುತ", Layout::KanEng);
        assert!(kan_eng.is_clean(), "{kan_eng:?}");
        assert_eq!(
            to_unicode(&kan_eng.text, Layout::KanEng, &Options::default()).text,
            "ಅದ್ಭುತ"
        );
    }

    #[test]
    fn full_ra_with_a_subscript_keeps_a_zwj() {
        // ಕಾರ‍್ಯ: ರ in full with the subscript ಯ, as older typists wrote it.
        assert_eq!(text(&[0x50, 0xC1, 0x67, 0xC0, 0xE5]), "ಕಾರ\u{200D}್ಯ");
        assert_eq!(text(&[0x50, 0xC1, 0x41, 0x69, 0xC0, 0xC4, 0xF0]), "ಕಾರ್ಯ");
        // With the arkavattu over it, the ರ heads the cluster and needs no ZWJ.
        let both = unicode_to_nudi("ರ್ರ್ಕ").text;
        assert_eq!(nudi_to_unicode(&both, &Options::default()).text, "ರ್ರ್ಕ");
    }

    #[test]
    fn no_split_point_between_a_visible_virama_and_a_full_consonant() {
        let gazette = decode_windows_1252(&[0x6D, 0xEF, 0xA3, 0xC0, 0x20, 0xA3, 0xC0]);
        assert_eq!(syllable_starts(&gazette, Layout::Nudi), [0, 7, 8]);
        // ಟ್‌ನಕಕ: only the ನ right after the virama joins the piece before.
        let word = decode_windows_1252(&[0x6D, 0xEF, 0xA3, 0xC0, 0x50, 0xC0, 0x50, 0xC0]);
        assert_eq!(syllable_starts(&word, Layout::Nudi), [0, 7, 10]);
    }

    #[test]
    fn pieces_after_a_visible_virama_convert_as_the_whole() {
        for layout in Layout::ALL {
            for word in [
                "ಅಕ್\u{200C}ರ್ಢವ",
                "ಅಕ್\u{200C}ರ್ಶವ",
                "ಅಕ್\u{200C}ಢವ",
                "ಟ್\u{200C}ನಕಕ",
            ] {
                let legacy = from_unicode(word, layout).text;
                let whole = to_unicode(&legacy, layout, &Options::default()).text;
                let mut bounds = syllable_starts(&legacy, layout);
                bounds.push(legacy.len());
                let pieces: String = bounds
                    .windows(2)
                    .map(|w| to_unicode(&legacy[w[0]..w[1]], layout, &Options::default()).text)
                    .collect();
                assert_eq!(pieces, whole, "{layout} {word}");
            }
        }
    }

    #[test]
    fn arkavattu_moves_to_the_front() {
        assert_eq!(text(&[0x44, 0x67, 0xEF, 0xA9, 0x4C]), "ಆರ್\u{200C}ಬಿಐ");
        assert_eq!(text(&[0x50, 0xC0, 0xF0]), "ರ್ಕ");
    }

    #[test]
    fn composite_consonants() {
        assert_eq!(text(&[0xAA, 0xC0, 0xC4]), "ಮ");
        assert_eq!(text(&[0xAA, 0xC0, 0xC4, 0xC4]), "ಮು");
        assert_eq!(text(&[0xAA, 0xC0, 0xC5]), "ವು");
        assert_eq!(text(&[0xAA, 0xC9, 0xC6]), "ಮೊ");
        assert_eq!(text(&[0xAA, 0xC9, 0xC7]), "ವೊ");
        assert_eq!(text(&[0x41, 0x69, 0xC0, 0xC4]), "ಯ");
        assert_eq!(text(&[0x67, 0xC0, 0x68, 0x69, 0xC1]), "ಝಾ");
    }

    #[test]
    fn mahaprana_mark() {
        assert_eq!(text(&[0xA5, 0x73, 0xC0]), "ಫ");
        assert_eq!(text(&[0xA9, 0xFC]), "ಭಿ");
        assert_eq!(text(&[0x7A, 0x73, 0xC0]), "ಧ");
    }

    #[test]
    fn standalone_vowels_and_marks() {
        assert_eq!(text(&[0x43, 0x41]), "ಅಂ");
        assert_eq!(text(&[0x49, 0xC4]), "ಋ");
        assert_eq!(text(&[0x50, 0xC0, 0x42]), "ಕಃ");
    }

    #[test]
    fn punctuation_from_the_windows_1252_range() {
        assert_eq!(text(&[0x50, 0xC0, 0x86]), "ಕ।");
        assert_eq!(text(&[0x50, 0xC0, 0x87]), "ಕ॥");
        assert_eq!(text(&[0x4A, 0x41, 0x8B, 0x4A, 0x41, 0x8B]), "ಎಂ.ಎಂ.");
    }

    #[test]
    fn zero_between_letters_is_an_anusvara() {
        let prarambha = [0xA5, 0xC0, 0xE6, 0xC1, 0x67, 0xC0, 0x30, 0xA8, 0x73, 0xC0];
        assert_eq!(text(&prarambha), "ಪ್ರಾರಂಭ");
        let off = Options {
            zero_as_anusvara: false,
            ..Options::default()
        };
        let raw = decode_windows_1252(&prarambha);
        assert_eq!(nudi_to_unicode(&raw, &off).text, "ಪ್ರಾರ0ಭ");
        assert_eq!(
            nudi_to_unicode("PÀ 2002", &Options::default()).text,
            "ಕ 2002"
        );
        assert_eq!(nudi_to_unicode("PÀ10", &Options::default()).text, "ಕ10");
    }

    #[test]
    fn kannada_digits_option() {
        let k = Options {
            kannada_digits: true,
            ..Options::default()
        };
        assert_eq!(nudi_to_unicode("PÀ 2026", &k).text, "ಕ ೨೦೨೬");
    }

    #[test]
    fn uncertain_glyphs_stay_unknown() {
        let c = conv(&[0xA5, 0xC0, 0xE6, 0x59, 0xF5, 0xEF]);
        assert_eq!(c.unknown.len(), 1, "{c:?}");
        assert_eq!(c.unknown[0].glyph, '\u{F5}');
    }

    #[test]
    fn unknown_glyphs_are_reported_and_kept() {
        let c = nudi_to_unicode("PÀ\u{F5}", &Options::default());
        assert_eq!(c.text, "ಕ\u{F5}");
        assert_eq!(
            c.unknown,
            [Unknown {
                offset: 3,
                glyph: '\u{F5}'
            }]
        );
    }

    #[test]
    fn unicode_kannada_passes_through_unreported() {
        for layout in Layout::ALL {
            let text = "ಕನ್ನಡ ನಾಡು। ಆರ್\u{200C}ಎನ್\u{200D}ಎ ೧೨೩॥";
            let c = to_unicode(text, layout, &Options::default());
            assert_eq!(c.text, text, "{layout:?}");
            assert!(c.is_clean(), "{layout:?}: {c:?}");
        }
    }

    #[test]
    fn a_zero_before_a_unicode_letter_is_an_anusvara() {
        let c = nudi_to_unicode("PÀ0ಕ", &Options::default());
        assert_eq!(c.text, "ಕಂಕ");
    }

    #[test]
    fn unicode_kannada_beside_legacy_text_keeps_both() {
        let c = nudi_to_unicode("PÀ£ÀßqÀ ನಾಡು PÀ", &Options::default());
        assert_eq!(c.text, "ಕನ್ನಡ ನಾಡು ಕ");
        assert!(c.is_clean(), "{c:?}");
    }

    #[test]
    fn stray_signs_are_reported() {
        let c = conv(&[0xC1, 0x50, 0xC0]);
        assert_eq!(c.text, "ಾಕ");
        assert_eq!(c.malformed, vec![0..3]);
    }

    fn report(input: &str) -> Conversion {
        nudi_to_unicode(input, &Options::default())
    }

    #[test]
    fn stray_marks_after_spaces_and_digits_are_malformed() {
        for input in [" Á", "PÀ Á", "1Á", " A", "\nÌ", "†A", " ï"] {
            assert!(!report(input).malformed.is_empty(), "{input:?}");
        }
    }

    #[test]
    fn misplaced_known_glyphs_are_reported() {
        assert_eq!(report("À").unknown.len(), 1);
        assert_eq!(report("PÀðð").unknown.len(), 1);
        assert_eq!(report("Pïï").unknown.len(), 1);
        let twice = report("PÀóó");
        assert_eq!(twice.text, "ಕ಼ó");
        assert_eq!(twice.unknown.len(), 1);
    }

    #[test]
    fn a_mahaprana_stroke_with_no_letter_to_aspirate_is_reported_and_left_out() {
        for (input, text, strokes) in [
            ("¯ÉÊs¸É£ïì", "ಲೈಸೆನ್ಸ್", &[6][..]),
            ("MzÀVss¸À", "ಒದಗಿಸ", &[5, 6]),
            (". s¸ÀºÁAiÀÄPÀ", ". ಸಹಾಯಕ", &[2]),
            ("PsÀ", "ಕ", &[1]),
            ("¥ssÀ", "ಫ", &[3]),
        ] {
            let c = report(input);
            assert_eq!(c.text, text, "{input:?}");
            assert!(c.malformed.is_empty(), "{input:?}: {c:?}");
            let unknown: Vec<usize> = c.unknown.iter().map(|u| u.offset).collect();
            assert_eq!(unknown, strokes, "{input:?}");
        }
    }

    #[test]
    fn f3_is_the_nukta_after_the_first_letter() {
        for (input, text) in [
            ("J¥sóï.n", "ಎಫ಼್.ಟಿ"),
            ("¥sóÉÊ£Á", "ಫ಼ೈನಾ"),
            ("¨sÁó¸À", "ಭ಼ಾಸ"),
            ("dóÉ", "ಜ಼ೆ"),
            ("dóÀÌ", "ಜ಼್ಕ"),
            ("dóÀð", "ರ್ಜ಼"),
        ] {
            let c = report(input);
            assert_eq!(c.text, text, "{input:?}");
            assert!(c.is_clean(), "{input:?}: {c:?}");
        }
        let on_a_vowel = report("Oó");
        assert_eq!(on_a_vowel.text, "ಔ಼");
        assert_eq!(on_a_vowel.malformed, vec![0..6]);
        // A full ರ with a subscript is spelled with a ZWJ, which a nukta cannot follow.
        let full_ra = report("gÀóÌ");
        assert_eq!(full_ra.text, "ರ಼\u{200D}್ಕ");
        assert_eq!(full_ra.malformed, vec![0..15]);
        let stray = report(" ó");
        assert_eq!(stray.text, " ಼");
        assert_eq!(stray.malformed, vec![1..4]);
    }

    #[test]
    fn f1_is_the_vowel_sign_rr() {
        let c = report("PÀñ");
        assert_eq!(c.text, "ಕೄ");
        assert!(c.is_clean(), "{c:?}");
    }

    #[test]
    fn invalid_syllables_are_malformed() {
        for input in ["PÁÁ", "QÁ", "PÉÃÆ", "CÁ", "Dð", "P", "PP"] {
            assert!(!report(input).malformed.is_empty(), "{input:?}");
        }
        assert!(report("PÉÆÃ").is_clean());
    }

    #[test]
    fn a_repeated_modifier_is_malformed() {
        let c = report("PÀAA");
        assert_eq!(c.text, "ಕಂಂ");
        assert_eq!(c.malformed, vec![0..9]);
        let c = akruti(&[0xB6, 0xAA, 0xAA]);
        assert_eq!(c.text, "ಲಿಂಂ");
        assert_eq!(c.malformed.len(), 1);
        assert!(report("PÀAB").is_clean());
    }

    #[test]
    fn a_vowel_sign_with_a_virama_is_malformed() {
        assert_eq!(report("PÉï").malformed.len(), 1);
        assert_eq!(akruti(&[0x79, 0xEA, 0xD2]).malformed.len(), 1);
        assert_eq!(akruti(&[0x79, 0xEA, 0xD2, 0xBD]).malformed.len(), 1);
        assert!(report("Pï").is_clean());
    }

    #[test]
    fn aa_with_the_subscript_ya_is_well_formed() {
        assert_eq!(text(&[0x44, 0xE5, 0xB9, 0x71, 0xEF]), "ಆ್ಯಸಿಡ್");
        assert_eq!(conv(&[0x43, 0xE5]).malformed.len(), 1);
        assert_eq!(conv(&[0x44, 0xE5, 0xE5]).malformed.len(), 1);
    }

    #[test]
    fn a_layout_stops_once_it_cannot_win() {
        let text = "PÀ£ÀßqÀ ".repeat(1000);
        let nudi = score(&text, Layout::Nudi, None).unwrap();
        assert_eq!(nudi, (0, 0, 1000));
        let after_nudi = Some((nudi, Layout::Nudi.index()));
        assert_eq!(score(&text, Layout::Akruti, after_nudi), None);
        assert_eq!(
            score(&text, Layout::Akruti, None).map(|s| s > nudi),
            Some(true)
        );
    }

    #[test]
    fn a_tie_goes_to_the_first_layout_in_all() {
        let text = format!("{}{}", "ಕನ್ನಡ ".repeat(100), "ಕ ".repeat(1000));
        let tie = score(&text, Layout::Nudi, None).unwrap();
        assert_eq!(score(&text, Layout::Akruti, None), Some(tie));
        let after_akruti = Some((tie, Layout::Akruti.index()));
        assert_eq!(score(&text, Layout::Nudi, after_akruti), Some(tie));
        let after_nudi = Some((tie, Layout::Nudi.index()));
        assert_eq!(score(&text, Layout::Akruti, after_nudi), None);
        let mut backwards = Layout::ALL;
        backwards.reverse();
        assert_eq!(best_in_order(&text, backwards), Layout::Nudi);
    }

    #[test]
    fn layouts_are_tried_in_the_order_the_start_of_the_text_ranks_them() {
        let akruti = decode_windows_1252(&[0x64, 0xE2, 0x7D, 0xE2, 0x20]).repeat(2000);
        assert_eq!(trial_order(&akruti)[0], Layout::Akruti);
        assert_eq!(trial_order(&akruti[..10]), Layout::ALL);
        let unicode = "ಕನ್ನಡ ".repeat(1000);
        assert_eq!(trial_order(&unicode), Layout::ALL);
    }

    #[test]
    fn syllable_starts_skip_marks() {
        assert_eq!(nudi_syllable_starts(""), Vec::<usize>::new());
        assert_eq!(nudi_syllable_starts("ÀP"), [0, 2]);
        let ksha = decode_windows_1252(&[0x50, 0xC0, 0xEB, 0x20, 0x41, 0x69, 0xC0, 0xC4]);
        assert_eq!(nudi_syllable_starts(&ksha), [0, 5, 6]);
    }

    #[test]
    fn zero_after_an_anusvara_stays_a_digit() {
        assert_eq!(report("PÀA0PÀ").text, "ಕಂ0ಕ");
    }

    fn akruti(legacy: &[u8]) -> Conversion {
        to_unicode(
            &decode_windows_1252(legacy),
            Layout::Akruti,
            &Options::default(),
        )
    }

    #[test]
    fn each_layout_reads_its_own_table() {
        let codes = [0x64, 0xE2];
        assert_eq!(akruti(&codes).text, "ಕ");
        assert_ne!(conv(&codes).text, "ಕ");
    }

    #[test]
    fn a_glyph_can_draw_several_subscripts_and_a_sign() {
        assert_eq!(akruti(&[0xB8, 0xE5, 0xA9, 0xCC, 0xE2, 0xB0]).text, "ಷ್ಟ್ರೀಯ");
        assert_eq!(akruti(&[0xC9, 0xE2, 0xAF, 0xBB]).text, "ಸ್ಕೃತಿ");
        assert_eq!(akruti(&[0x79, 0xEA, 0xE8]).text, "ತ್ತೈ");
        let stray = akruti(&[0x20, 0xE5]);
        assert_eq!(stray.text, " ್ಟ್ರ");
        assert_eq!(stray.malformed.len(), 1);
    }

    fn nudi_b(legacy: &[u8]) -> Conversion {
        to_unicode(
            &decode_windows_1252(legacy),
            Layout::NudiB,
            &Options::default(),
        )
    }

    #[test]
    fn nudi_b_builds_ma_ya_and_jha_and_keeps_latin() {
        for (codes, text) in [
            (&[0xC0, 0xD0, 0xD4][..], "ಮ"),
            (&[0xC0, 0xD0, 0xA6, 0xD1], "ಮಾ"),
            (&[0xC0, 0xD0, 0xA6, 0xFD], "ಮ್"),
            (&[0x81, 0xA6, 0xD0, 0xD4], "ಯ"),
            (
                &[0xB3, 0xD0, 0x81, 0xB7, 0xD9, 0x81, 0xA6, 0xD0, 0xD4],
                "ತಂದೆಯ",
            ),
            (&[0xBE, 0xB0, 0xD1], "ಭಾ"),
            (&[0x42, 0x4A, 0x50, 0x20, 0xB1, 0xD2], "BJP ಣಿ"),
            (&[0xA6, 0xD0, 0xD4], "ಯ"),
            (&[0xBA, 0x20, 0xA6, 0xD0, 0xD4], "ನಿಯ"),
            (&[0xBA, 0x20, 0x20, 0xA6, 0xD0, 0xD4], "ನಿ  ಯ"),
            (&[0x81, 0xA6, 0xD9, 0xD6, 0xD3], "ಯೋ"),
            (&[0xA4, 0xD0, 0xA5, 0xD4, 0xD6], "ಝೂ"),
            (&[0x8F, 0xA2, 0xD1], "ಓಜಾ"),
            (&[0x91, 0xD0, 0x9D, 0xD9, 0xD3], "ಕಛೇ"),
        ] {
            let c = nudi_b(codes);
            assert!(c.is_clean(), "{c:?}");
            assert_eq!(c.text, text);
        }
    }

    fn kan_eng(legacy: &[u8]) -> Conversion {
        to_unicode(
            &decode_windows_1252(legacy),
            Layout::KanEng,
            &Options::default(),
        )
    }

    #[test]
    fn kan_eng_builds_ye_on_either_circle() {
        for codes in [[0xF9, 0xE1, 0xE5, 0xE1], [0x8C, 0xE1, 0xE5, 0xE1]] {
            let c = kan_eng(&codes);
            assert!(c.is_clean(), "{c:?}");
            assert_eq!(c.text, "ಯೆ");
        }
        let c = kan_eng(&[0xB8, 0xE5, 0xF9, 0xE1, 0xE5, 0xE1, 0xF9, 0xB6, 0xDC, 0xE1]);
        assert!(c.is_clean(), "{c:?}");
        assert_eq!(c.text, "ನೆಯೆಂದು");
        let e = super::super::from_unicode("ಯೆ", Layout::KanEng);
        assert_eq!(e.text, decode_windows_1252(&[0xF9, 0xE1, 0xE5, 0xE1]));
        let back = to_unicode(&e.text, Layout::KanEng, &Options::default());
        assert_eq!(back.text, "ಯೆ");
    }

    #[test]
    fn kan_eng_reads_both_typings_of_ma_and_keeps_latin() {
        for (codes, text) in [
            (&[0xC9, 0xDC, 0xE1][..], "ಮ"),
            (&[0xC9, 0xE5, 0xE1, 0xDE], "ಮೊ"),
            (&[0xC9, 0xE5, 0xE3], "ಮೊ"),
            (&[0xC9, 0xE5, 0xE3, 0xE0], "ಮೋ"),
            (&[0xF9, 0xE1, 0xDC, 0xE1], "ಯ"),
            (&[0xB0, 0xDD], "ತ್"),
            (&[0xDA, 0xDC, 0xCD], "ಕ್ಷ"),
            (&[0x81, 0x9D, 0xDC], "ಆಚ"),
            (&[0xB0, 0xDC, 0xAD, 0xDE], "ತ್ಣಾ"),
            (&[0xDA, 0xDC, 0x8D], "ಕಃ"),
            (&[0x4D, 0x65, 0x67, 0x61, 0x20, 0xB0, 0xDC], "Mega ತ"),
        ] {
            let c = kan_eng(codes);
            assert!(c.is_clean(), "{c:?}");
            assert_eq!(c.text, text);
        }
    }

    #[test]
    fn a_subscript_after_a_letter_with_ra_goes_before_the_ra() {
        assert_eq!(akruti(&[0xDE, 0x22]).text, "ಶ್ಕ್ರೀ");
    }

    #[test]
    fn e_with_the_vocalic_r_glyph_reads_as_ai() {
        assert_eq!(akruti(&[0xC0, 0xEA, 0xBD, 0x70, 0xD2]).text, "ವೈರ್");
    }

    #[test]
    fn a_sign_typed_after_a_space_joins_the_syllable_before() {
        let c = akruti(&[0xC9, 0xE2, 0xAA, 0xC9, 0xE2, 0x22, 0x20, 0xBD, 0xBB]);
        assert!(c.is_clean(), "{c:?}");
        assert_eq!(c.text, "ಸಂಸ್ಕೃತಿ");
        assert_eq!(akruti(&[0x79, 0xEA, 0x20, 0xF4]).text, "ತೈ");
        assert_eq!(
            akruti(&[0xC9, 0xD6, 0x64, 0xE2, 0x5F, 0x20, 0x58]).text,
            "ಸಾಕ್ಷ್ಯ"
        );
        assert_eq!(akruti(&[0x64, 0xE2, 0x5F, 0x20, 0x57]).text, "ಕ್ಷ್ಮ");
        assert_eq!(akruti(&[0x79, 0xE2, 0x20, 0x79, 0xE2]).text, "ತ ತ");
    }

    #[test]
    fn subscripts_ra_and_ta_typed_after_a_space_join_the_syllable_before() {
        for (codes, text) in [
            (&[0xBB, 0x20, 0x5A][..], "ತ್ರಿ"),
            (&[0xBB, 0xA0, 0x5A], "ತ್ರಿ"),
            (&[0x79, 0xEA, 0x20, 0xE8], "ತ್ತೈ"),
            (&[0x79, 0xEA, 0xA0, 0xE8], "ತ್ತೈ"),
        ] {
            let c = akruti(codes);
            assert!(c.is_clean(), "{codes:02X?}: {c:?}");
            assert_eq!(c.text, text);
        }
    }

    #[test]
    fn sign_parts_join_with_glyphs_typed_between() {
        for (codes, text) in [
            (&[0x79, 0xEA, 0x4B, 0x20, 0xBD][..], "ತ್ತೈ"),
            (&[0x7A, 0xEA, 0x20, 0xBD, 0xCB], "ರ್ಥೈ"),
        ] {
            let c = akruti(codes);
            assert!(c.is_clean(), "{codes:02X?}: {c:?}");
            assert_eq!(c.text, text);
        }
        let c = shree(&[0xD3, 0xDD, 0x52, 0xE7]);
        assert!(c.is_clean(), "{c:?}");
        assert_eq!(c.text, "ಸ್ಕೈ");
    }

    #[test]
    fn a_space_before_a_sign_is_kept_with_no_syllable_before_it() {
        assert_eq!(akruti(&[0x2E, 0x20, 0xBD]).text, ". ೃ");
        assert_eq!(akruti(&[0x31, 0x20, 0x58]).text, "1 ್ಯ");
        assert_eq!(akruti(&[0x20, 0xBD]).text, " ೃ");
    }

    #[test]
    fn the_no_break_space_is_a_space() {
        assert_eq!(akruti(&[0x64, 0xE2, 0xA0, 0x64, 0xE2]).text, "ಕ\u{A0}ಕ");
        assert_eq!(akruti(&[0x64, 0xE2, 0x5F, 0xA0, 0x58]).text, "ಕ್ಷ್ಯ");
    }

    fn shree(legacy: &[u8]) -> Conversion {
        to_unicode(
            &decode_windows_1252(legacy),
            Layout::ShreeLipi,
            &Options::default(),
        )
    }

    #[test]
    fn shree_lipi_builds_ma_ya_and_jha_from_parts() {
        for (codes, text) in [
            (&[0xCA, 0xDC, 0xE1, 0xE1][..], "ಮು"),
            (&[0xCA, 0xDC, 0xDE], "ಮಾ"),
            (&[0xCA, 0xDC, 0xE5, 0x85], "ಮ್"),
            (&[0xBF, 0xE1], "ಯ"),
            (&[0xC1, 0xE5, 0x85], "ಯ್"),
            (&[0xC3, 0xDC, 0x6B, 0xDE], "ಝಾ"),
            (&[0xC4, 0x6B, 0xE1, 0xE0], "ಝೀ"),
            (&[0x4D, 0xE1], "ಋ"),
            (&[0xC3, 0xE6, 0x6B, 0xE1], "ಝೆ"),
            (&[0xC3, 0xDC, 0x6B, 0xE5, 0x85], "ಝ್"),
        ] {
            let c = shree(codes);
            assert!(c.is_clean(), "{c:?}");
            assert_eq!(c.text, text);
        }
    }

    #[test]
    fn shree_lipi_reads_cluster_glyphs_and_typing_habits() {
        assert_eq!(shree(&[0xFB, 0xDC]).text, "ಕ್ಷ");
        assert_eq!(shree(&[0xC6, 0xFC, 0xBE]).text, "ಲಕ್ಷ್ಮಿ");
        assert_eq!(shree(&[0xC6, 0xFB, 0xDC, 0xC2]).text, "ಲಕ್ಷ್ಯ");
        assert_eq!(shree(&[0x76, 0xE6, 0xF9]).text, "ಡೈ");
        assert_eq!(shree(&[0x50, 0xDC, 0x24, 0x20, 0xAE, 0xDC]).text, "ಕ ನ");
        assert_eq!(shree(&[0xFE, 0xDD]).text, "ಜ್ಞಾ");
        assert_eq!(shree(&[0xAE, 0xDC, 0x24, 0xC2]).text, "ನ್ಯ");
        assert_eq!(shree(&[0xD3, 0xDD, 0xE7]).text, "ಸೈ");
        assert_eq!(shree(&[0x50, 0xDC, 0x2D]).text, "ಕ");
        assert_eq!(shree(&[0x50, 0xDC, 0x26, 0x3E]).text, "ಕ-।");
    }

    #[test]
    fn both_shree_lipi_layouts_read_the_glyphs_they_share() {
        for layout in [Layout::ShreeLipi, Layout::ShreeLipi7] {
            for (codes, text) in [
                (&[0xF1, 0xDC, 0xFD][..], "ತಜ್ಞ"),
                (&[0xAF, 0xD0, 0xDC, 0xF8, 0xBF, 0xE1], "ನಿಷ್ಪ್ರಯ"),
                (&[0xD3, 0xDC, 0xB3, 0x83, 0xCD, 0xDC], "ಸ್ಪೃಶ"),
                (&[0xC7, 0xE6, 0xBE, 0x84], "ಲ್ಮೈ"),
                (&[0x5D, 0xE0, 0xAF], "ಶ್ರೀನಿ"),
                (&[0x51, 0x94, 0xE6], "ಕಿಱೆ"),
                (&[0xC3, 0xDD, 0xBF, 0xE5, 0x85], "ರಾಯ್"),
            ] {
                let c = to_unicode(&decode_windows_1252(codes), layout, &Options::default());
                assert!(c.is_clean(), "{layout}: {c:?}");
                assert_eq!(c.text, text, "{layout}");
            }
        }
    }

    #[test]
    fn shree_lipi_7_moves_4_glyphs() {
        for (codes, text) in [
            (&[0x41, 0x98, 0x50, 0xDC][..], "ಅಧಿಕ"),
            (&[0xB6, 0xDC, 0xC6], "ಫಲ"),
            (&[0xD3, 0xDC, 0xC7, 0xE6, 0x23, 0xE0, 0x70, 0x85], "ಸಲ್ಫೇಟ್"),
            (&[0xD4, 0x8C, 0xE0], "ಸ್ತ್ರೀ"),
        ] {
            let c = to_unicode(
                &decode_windows_1252(codes),
                Layout::ShreeLipi7,
                &Options::default(),
            );
            assert!(c.is_clean(), "{c:?}");
            assert_eq!(c.text, text);
        }
        // No document shows what draws at the codes these glyphs left, 2 of which
        // Windows-1252 shows as dashes.
        for code in [0x96, 0x97, 0xB4, 0xF7] {
            let glyph = windows_1252_char(code);
            let text = decode_windows_1252(&[0x50, 0xDC, code, 0x50, 0xDC]);
            let c = to_unicode(&text, Layout::ShreeLipi7, &Options::default());
            assert_eq!(c.text, format!("ಕ{glyph}ಕ"));
            assert_eq!(c.unknown.len(), 1, "{c:?}");
            assert_eq!(syllable_starts(&text, Layout::ShreeLipi7).len(), 3);
            assert!(!is_glyph_code(Layout::ShreeLipi7, glyph));
            assert!(is_glyph_code(Layout::ShreeLipi, glyph));
        }
        let dash = from_unicode("ಕ–", Layout::ShreeLipi7);
        assert_eq!(dash.unencodable.len(), 1, "{dash:?}");
    }

    /// Every row of every table reads without an unknown glyph: letters and
    /// literals alone, the rest, and rows typed after a space, after a consonant.
    #[test]
    fn every_table_row_reads() {
        for layout in Layout::ALL {
            let carrier = super::super::from_unicode("ಪ", layout).text;
            for row in rows(layout) {
                if matches!(row.entry, Entry::None) {
                    continue;
                }
                let after_space = row.key.starts_with(char::is_whitespace);
                let alone = matches!(
                    row.entry,
                    Entry::Letter(_) | Entry::Base(_) | Entry::Literal(_) | Entry::Ignore
                );
                let input = if alone && !after_space {
                    row.key.clone()
                } else {
                    format!("{carrier}{}", row.key)
                };
                let c = to_unicode(&input, layout, &Options::default());
                assert!(c.unknown.is_empty(), "{layout} {:?}: {c:?}", row.key);
                if let Entry::Letter(value) | Entry::Literal(value) = &row.entry {
                    let before = if after_space { "ಪ" } else { "" };
                    let expected: String = format!("{before}{value}").nfc().collect();
                    assert_eq!(c.text, expected, "{layout} {:?}", row.key);
                }
            }
        }
    }

    #[test]
    fn the_best_layout_has_the_fewest_problems() {
        assert_eq!(best_layout("PÀ£ÀßqÀ"), Layout::Nudi);
        assert_eq!(best_layout("ಸರ್ಕಾರ"), Layout::Nudi);
        assert_eq!(
            best_layout(&decode_windows_1252(&[
                0xC9, 0xE2, 0x64, 0xD6, 0xCB, 0x70, 0xE2
            ])),
            Layout::Akruti
        );
        assert_eq!(best_layout(""), Layout::Nudi);
    }
}
