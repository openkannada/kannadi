use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;

use unicode_normalization::UnicodeNormalization;

use crate::akshara::{aksharas, Akshara, AksharaKind, AA_YA};
use crate::chars::{class, is_consonant, Class, NUKTA, VIRAMA, ZWJ, ZWNJ};
use crate::numerals::to_ascii_digit;

use super::table::{file_name, rows, subscripts, Entry, Prefer};
use super::{is_passthrough, repeats_a_modifier, unaspirated, windows_1252_byte, Layout};

/// A character [`from_unicode`] could not encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unencodable {
    /// Byte offset of the character in the input.
    pub offset: usize,
    /// The character.
    pub character: char,
}

/// The result of [`from_unicode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoding {
    /// The glyph codes as Windows-1252 characters, ready to be set in a font with
    /// the layout. Characters that could not be encoded are kept as they were.
    pub text: String,
    /// Characters with no glyph in the layout, in input order. A nukta on the
    /// akshara's first letter is kept after that letter's glyphs; joiners and other
    /// nuktas are kept at the end of their akshara.
    pub unencodable: Vec<Unencodable>,
    /// Byte ranges in the input that are not valid aksharas: a mark with no letter,
    /// 2 vowel signs on 1 consonant, or a sign on a vowel letter. Their glyphs are
    /// written, but they may not read back as the same text.
    pub malformed: Vec<Range<usize>>,
}

impl Encoding {
    /// True if every character was encoded and every akshara is well formed.
    pub fn is_clean(&self) -> bool {
        self.unencodable.is_empty() && self.malformed.is_empty()
    }
}

/// Converts Unicode Kannada to the glyph codes of the fonts with layout `layout`.
///
/// Each akshara is written in the order typists stored it: the consonant shape,
/// the vowel sign, the subscript consonants, ೃ and the length marks ೕ ೖ, the
/// arkavattu and then ಂ or ಃ. Where the layout has 2 glyphs for 1 sign, the one the
/// font uses in that position is chosen.
///
/// When the result [`is_clean`](Encoding::is_clean),
/// [`to_unicode`](super::to_unicode) gives back the NFC form of the input, without
/// any joiner after a virama that no consonant follows, as in ಆಫ್ + ZWNJ, and with
/// ZWNJ for a ZWJ between a virama and a consonant. Fonts draw both spellings the
/// same, and [`normalize`](crate::normalize()) makes the same changes.
/// Kannada digits are written with the layout's glyphs for them, and a digit the
/// layout has no glyph for, such as ೦ in Akruti, is reported. A layout with no
/// Kannada digit glyphs, such as Nudi, gets ASCII digits, which the `k` variants of the Nudi fonts
/// draw as Kannada digits. A digit zero written between 2 letters reads back as ಂ
/// unless [`Options::zero_as_anusvara`](super::Options::zero_as_anusvara) is off.
///
/// ```
/// use kannadi::legacy::{from_unicode, Layout};
///
/// let encoded = from_unicode("ಕನ್ನಡ", Layout::Nudi);
/// assert_eq!(encoded.text, "PÀ£ÀßqÀ");
/// assert!(encoded.is_clean());
///
/// let mixed = from_unicode("ಕ A", Layout::Nudi);
/// assert_eq!(mixed.unencodable[0].character, 'A');
/// ```
pub fn from_unicode(text: &str, layout: Layout) -> Encoding {
    encode_with(text, glyphs(layout))
}

fn encode_with(text: &str, glyphs: &'static Glyphs) -> Encoding {
    let text = &settle_zwj(text, glyphs);
    let mut writer = Writer {
        glyphs,
        text,
        out: String::with_capacity(text.len()),
        unencodable: Vec::new(),
    };
    let mut malformed = Vec::new();
    let mut offset = 0;
    for akshara in aksharas(text) {
        let chars: Vec<(usize, char)> = akshara
            .text
            .char_indices()
            .map(|(i, c)| (offset + i, c))
            .collect();
        if !is_well_formed(&akshara) {
            malformed.push(offset..offset + akshara.text.len());
        }
        let next = text[offset + akshara.text.len()..].chars().next();
        // Before a consonant, a ZWNJ is written as a visible virama only where that
        // reads back so. Before anything else the virama is visible either way.
        let joiner_settled = match next.filter(|&c| is_consonant(c)) {
            Some(c) => {
                akshara.text.ends_with(ZWNJ)
                    && (writer.glyphs.has_subscript(c)
                        || akshara.text.starts_with("ರ\u{0CCD}\u{200C}"))
            }
            None => true,
        };
        match Parts::of(&chars, joiner_settled) {
            Some(parts) => {
                for part in parts.split_at_missing_subscript(writer.glyphs) {
                    writer.consonant(&part);
                }
            }
            None if writer.vowel_with_subscripts(&chars) => {}
            // A layout with no glyph for the subscript gets ಆ, a visible virama and ಯ.
            None if akshara.text.starts_with(AA_YA) => {
                chars[..2].iter().for_each(|&c| writer.single(c));
                match Parts::of(&chars[2..], joiner_settled) {
                    Some(parts) => parts
                        .split_at_missing_subscript(writer.glyphs)
                        .iter()
                        .for_each(|part| writer.consonant(part)),
                    None => chars[2..].iter().for_each(|&c| writer.single(c)),
                }
            }
            None => chars.iter().for_each(|&c| writer.single(c)),
        }
        offset += akshara.text.len();
    }
    Encoding {
        text: writer.out,
        unencodable: writer.unencodable,
        malformed,
    }
}

/// `text` with each virama + ZWJ before a consonant spelled as fonts draw it (rules
/// C6 and C7 of the normalization profile): a ZWNJ for the visible virama, or after
/// a ರ that starts its syllable, ZWJ + virama. Byte offsets stay the same. A
/// consonant with no subscript glyph keeps its ZWJ, which is then reported.
fn settle_zwj<'t>(text: &'t str, glyphs: &Glyphs) -> Cow<'t, str> {
    if !text.contains("\u{0CCD}\u{200D}") {
        return Cow::Borrowed(text);
    }
    let mut chars: Vec<char> = text.chars().collect();
    for i in 1..chars.len().saturating_sub(2) {
        let after_consonant = match chars[i - 1] {
            NUKTA => i > 1 && is_consonant(chars[i - 2]),
            c => is_consonant(c),
        };
        let cluster = chars[i] == VIRAMA
            && chars[i + 1] == ZWJ
            && after_consonant
            && glyphs.has_subscript(chars[i + 2]);
        if !cluster {
            continue;
        }
        let starts = i < 2 || !matches!(chars[i - 2], VIRAMA | ZWJ);
        if chars[i - 1] == 'ರ' && starts {
            chars.swap(i, i + 1);
        } else {
            chars[i + 1] = ZWNJ;
        }
    }
    Cow::Owned(chars.into_iter().collect())
}

/// Converts Unicode Kannada to the glyph codes of the Nudi and Baraha ANSI fonts:
/// the same as [`from_unicode`] with [`Layout::Nudi`].
///
/// ```
/// use kannadi::legacy::unicode_to_nudi;
///
/// assert_eq!(unicode_to_nudi("ಕನ್ನಡ").text, "PÀ£ÀßqÀ");
/// ```
pub fn unicode_to_nudi(text: &str) -> Encoding {
    from_unicode(text, Layout::Nudi)
}

fn is_well_formed(akshara: &Akshara) -> bool {
    let mut classes = akshara.text.chars().map(class);
    let marks_fit = match akshara.kind {
        AksharaKind::Other => !classes.any(Class::is_mark),
        AksharaKind::Vowel => !akshara
            .text
            .strip_prefix(AA_YA)
            .unwrap_or(akshara.text)
            .chars()
            .any(|c| matches!(class(c), Class::VowelSign | Class::Virama | Class::Nukta)),
        AksharaKind::Consonant => {
            let composed = akshara.text.nfc().map(class);
            composed.filter(|&c| c == Class::VowelSign).count() <= 1
        }
    };
    marks_fit && !repeats_a_modifier(akshara.text)
}

/// Vowel signs the layouts draw on the letter form of a consonant. The other signs
/// take the place of the head stroke, so they go on the base form.
const LETTER_SIGNS: [char; 3] = ['ಿ', 'ು', 'ೂ'];

/// Signs typists stored after the subscript consonants: ೃ (U+0CC3), ೄ (U+0CC4) and
/// the length marks ೕ (U+0CD5) and ೖ (U+0CD6).
const AFTER_SUBSCRIPTS: [char; 4] = ['ೃ', 'ೄ', '\u{0CD5}', '\u{0CD6}'];

const RA: char = 'ರ';

struct Choice {
    key: String,
    prefer: Prefer,
}

/// The glyph table indexed by meaning.
#[derive(Default)]
struct Glyphs {
    /// Keyed by the NFD form of the letter.
    letters: HashMap<String, String>,
    bases: HashMap<char, String>,
    /// Keyed by vowel sign part, and the virama.
    signs: HashMap<char, Vec<Choice>>,
    head_stroke: String,
    ottus: HashMap<char, Vec<Choice>>,
    arka: Vec<Choice>,
    aspirate: Vec<Choice>,
    nukta: Option<String>,
    mods: HashMap<char, String>,
    literals: HashMap<char, String>,
    /// The layout has glyphs for Kannada digits, so ASCII digits would show as
    /// Latin digits.
    kannada_digits: bool,
    /// First characters of the glyph codes; anything else passes through decoding.
    key_starts: HashSet<char>,
    subscripts: &'static [char],
}

impl Glyphs {
    fn has_subscript(&self, c: char) -> bool {
        self.subscripts.contains(&c)
    }
}

fn glyphs(layout: Layout) -> &'static Glyphs {
    static GLYPHS: OnceLock<Vec<Glyphs>> = OnceLock::new();
    let all = GLYPHS.get_or_init(|| Layout::ALL.iter().map(|&l| build(l)).collect());
    &all[layout.index()]
}

/// Indexes a layout's table by meaning.
fn build(layout: Layout) -> Glyphs {
    let file = file_name(layout);
    let mut g = Glyphs {
        subscripts: subscripts(layout),
        ..Glyphs::default()
    };
    for row in rows(layout) {
        let mut key = row.key.chars();
        let first = key.next();
        // Read-only sequences may start with a space or another glyph that is
        // written as itself.
        if row.prefer != Prefer::Read || key.next().is_none() {
            g.key_starts.extend(first);
        }
        if row.prefer == Prefer::Read {
            continue;
        }
        let choice = Choice {
            key: row.key,
            prefer: row.prefer,
        };
        let choosable = matches!(
            row.entry,
            Entry::Sign(ref s) if !s.is_empty()
        ) || matches!(
            row.entry,
            Entry::Virama | Entry::Ottu(..) | Entry::Arka | Entry::Aspirate
        );
        assert!(
            choosable || choice.prefer == Prefer::Otherwise,
            "{file}: a preference on {:?} has no effect",
            row.entry
        );
        match row.entry {
            Entry::Letter(l) => {
                g.letters.entry(l.nfd().collect()).or_insert(choice.key);
            }
            Entry::Base(b) => {
                let c = single(&b, file);
                g.bases.entry(c).or_insert(choice.key);
            }
            Entry::Sign(s) if s.is_empty() => {
                if g.head_stroke.is_empty() {
                    g.head_stroke = choice.key;
                }
            }
            Entry::Sign(s) => g.signs.entry(single(&s, file)).or_default().push(choice),
            Entry::Virama => g.signs.entry(VIRAMA).or_default().push(choice),
            Entry::Ottu(consonants, None) if consonants.len() == 1 => {
                g.ottus.entry(consonants[0]).or_default().push(choice);
            }
            Entry::Arka => g.arka.push(choice),
            Entry::Aspirate => g.aspirate.push(choice),
            Entry::Nukta => {
                g.nukta.get_or_insert(choice.key);
            }
            Entry::Mod(m) => {
                g.mods.entry(m).or_insert(choice.key);
            }
            Entry::Literal(l) => {
                let c = single(&l, file);
                g.kannada_digits |= class(c) == Class::Digit && !c.is_ascii();
                g.literals.entry(c).or_insert(choice.key);
            }
            Entry::Ottu(..) | Entry::Ignore | Entry::None => {}
        }
    }
    g
}

fn single(value: &str, file: &str) -> char {
    let mut chars = value.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c,
        _ => panic!("{file}: expected 1 character, found {value:?}"),
    }
}

fn choose_sign<'a>(glyphs: &'a Glyphs, part: char, context: &Context) -> Option<&'a str> {
    glyphs.signs.get(&part).and_then(|s| choose(s, context))
}

/// What a glyph's preference is checked against.
struct Context<'a> {
    consonant: Option<char>,
    signs: &'a [char],
    after_ottu: bool,
}

/// The glyph to write: the first whose preference holds, or else the first with none.
fn choose<'a>(choices: &'a [Choice], context: &Context) -> Option<&'a str> {
    let holds = |p: &Prefer| match p {
        Prefer::Otherwise | Prefer::Read => false,
        Prefer::On(cs) => context.consonant.is_some_and(|c| cs.contains(c)),
        Prefer::With(cs) => context.signs.iter().any(|&s| cs.contains(s)),
        Prefer::AfterOttu => context.after_ottu,
    };
    choices
        .iter()
        .find(|c| holds(&c.prefer))
        .or_else(|| choices.iter().find(|c| c.prefer == Prefer::Otherwise))
        .map(|c| c.key.as_str())
}

/// A consonant akshara taken apart, each character with its byte offset. There is
/// always at least 1 consonant.
#[derive(Default)]
struct Parts {
    consonants: Vec<(usize, char)>,
    /// Vowel sign parts in NFD order, then a final virama.
    signs: Vec<(usize, char)>,
    mods: Vec<(usize, char)>,
    /// A nukta right after a consonant, and the index of that consonant.
    nukta: Option<((usize, char), usize)>,
    /// Joiners, and nuktas anywhere else, which the layout has no glyph for.
    other: Vec<(usize, char)>,
    /// The offset of the ZWJ in ರ + ZWJ + virama: ರ drawn in full with the next
    /// consonant below it.
    full_ra: Option<usize>,
}

impl Parts {
    /// None unless `chars` starts with a consonant. `joiner_settled` says whether a
    /// joiner after a final virama needs no report: no consonant follows, so it
    /// changes nothing (rule C8 of the normalization profile), or it is a ZWNJ and
    /// the visible virama reads back so. That takes a next consonant the layout
    /// draws as a subscript, or any after ರ alone, which could have been the
    /// arkavattu.
    fn of(chars: &[(usize, char)], joiner_settled: bool) -> Option<Self> {
        if chars.first().map(|&(_, c)| class(c)) != Some(Class::Consonant) {
            return None;
        }
        let mut parts = Parts::default();
        for (n, &(i, c)) in chars.iter().enumerate() {
            let class_at = |k: usize| chars.get(k).map(|&(_, c)| class(c));
            match class(c) {
                Class::Consonant => parts.consonants.push((i, c)),
                Class::Virama => {
                    let joins = match class_at(n + 1) {
                        Some(Class::Consonant) => true,
                        Some(Class::Zwj) => class_at(n + 2) == Some(Class::Consonant),
                        _ => false,
                    };
                    if !joins {
                        parts.signs.push((i, c));
                    }
                }
                Class::VowelSign => parts.signs.extend(c.nfd().map(|p| (i, p))),
                Class::Modifier => parts.mods.push((i, c)),
                Class::Nukta
                    if parts.nukta.is_none()
                        && n.checked_sub(1).and_then(class_at) == Some(Class::Consonant) =>
                {
                    parts.nukta = Some(((i, c), parts.consonants.len() - 1));
                }
                _ if c == ZWJ
                    && n == 1
                    && chars[0].1 == RA
                    && class_at(n + 1) == Some(Class::Virama)
                    && class_at(n + 2) == Some(Class::Consonant) =>
                {
                    parts.full_ra = Some(i);
                }
                _ if matches!(c, ZWNJ | ZWJ)
                    && n + 1 == chars.len()
                    && joiner_settled
                    && n.checked_sub(1).and_then(class_at) == Some(Class::Virama) => {}
                _ => parts.other.push((i, c)),
            }
        }
        Some(parts)
    }
}

impl Parts {
    /// True if the first consonant is ರ written as the arkavattu.
    fn has_arka(&self) -> bool {
        self.consonants.len() > 1 && self.consonants[0].1 == RA && self.full_ra.is_none()
    }

    /// The akshara as written: whole, or, where the layout has no glyph for a
    /// subscript consonant, split before it, the part before ending in a visible
    /// virama. Both read back as the same Unicode.
    fn split_at_missing_subscript(self, glyphs: &Glyphs) -> Vec<Parts> {
        let arka = usize::from(self.has_arka());
        let missing = self.consonants[arka..]
            .iter()
            .skip(1)
            .position(|&(_, c)| !glyphs.has_subscript(c));
        let Some(j) = missing.filter(|_| glyphs.signs.contains_key(&VIRAMA)) else {
            return vec![self];
        };
        let at = arka + 1 + j;
        let mut rest = self;
        let consonants: Vec<(usize, char)> = rest.consonants.drain(..at).collect();
        let nukta = rest.nukta.take();
        rest.nukta = nukta.filter(|&(_, k)| k >= at).map(|(n, k)| (n, k - at));
        let virama_at = consonants.last().map_or(0, |&(i, c)| i + c.len_utf8());
        let mut first = Parts {
            consonants,
            signs: vec![(virama_at, VIRAMA)],
            nukta: nukta.filter(|&(_, k)| k < at),
            ..Parts::default()
        };
        // A ರ left on its own with a visible virama cannot show its subscript, so its
        // ZWJ is reported.
        match rest.full_ra.take() {
            Some(zwj) if first.consonants.len() == 1 => first.other.push((zwj, ZWJ)),
            zwj => first.full_ra = zwj,
        }
        let mut parts = vec![first];
        parts.extend(rest.split_at_missing_subscript(glyphs));
        parts
    }
}

struct Writer<'a> {
    glyphs: &'static Glyphs,
    /// The input, to report a vowel sign whole when only some of its parts have glyphs.
    text: &'a str,
    out: String,
    unencodable: Vec<Unencodable>,
}

impl Writer<'_> {
    fn consonant(&mut self, parts: &Parts) {
        let arka = parts.has_arka();
        let cluster = &parts.consonants[usize::from(arka)..];
        let (head_offset, head) = cluster[0];
        let sign_chars: Vec<char> = parts.signs.iter().map(|&(_, c)| c).collect();
        let (before, after): (Vec<_>, Vec<_>) = parts
            .signs
            .iter()
            .partition(|&&(_, c)| !AFTER_SUBSCRIPTS.contains(&c));
        let mut context = Context {
            consonant: Some(head),
            signs: &sign_chars,
            after_ottu: false,
        };

        let before_chars: Vec<char> = before.iter().map(|&(_, c)| c).collect();
        let used = match self.head(head, &before_chars, &context) {
            Some((glyphs, used)) => {
                self.out.push_str(&glyphs);
                used
            }
            None => {
                self.unencodable(head_offset, head);
                0
            }
        };
        // Only the head's nukta has a place; the reader puts it after the first letter.
        let mut stray_nukta = None;
        if let Some(((i, c), k)) = parts.nukta {
            if k == usize::from(arka) {
                self.write(self.glyphs.nukta.as_deref(), i, c);
            } else {
                stray_nukta = Some((i, c));
            }
        }
        let unwritable: Vec<usize> = before[used..]
            .iter()
            .chain(&after)
            .filter(|&&(_, c)| !self.glyphs.signs.contains_key(&c))
            .map(|&(i, _)| i)
            .collect();
        let mut reported = Vec::new();
        let mut sign = |w: &mut Self, (i, c): (usize, char), context: &Context| {
            if !unwritable.contains(&i) {
                w.write(choose_sign(w.glyphs, c, context), i, c);
            } else if !reported.contains(&i) {
                reported.push(i);
                let whole = w.text[i..].chars().next().unwrap_or(c);
                w.unencodable(i, whole);
            }
        };
        for &(i, c) in &before[used..] {
            sign(self, (i, c), &context);
        }
        for &(i, c) in &cluster[1..] {
            let key = self.glyphs.ottus.get(&c).and_then(|o| choose(o, &context));
            self.write(key, i, c);
            context.after_ottu = true;
        }
        for &(i, c) in &after {
            sign(self, (i, c), &context);
            context.after_ottu = false;
        }
        if arka {
            let (i, c) = parts.consonants[0];
            self.write(choose(&self.glyphs.arka, &context), i, c);
        }
        for &(i, m) in &parts.mods {
            self.write(self.glyphs.mods.get(&m).map(String::as_str), i, m);
        }
        let mut left: Vec<(usize, char)> =
            parts.other.iter().chain(&stray_nukta).copied().collect();
        left.sort_unstable_by_key(|&(i, _)| i);
        for (i, c) in left {
            self.unencodable(i, c);
        }
    }

    /// The glyphs for the consonant shape, and how many of `signs` they include.
    fn head(&self, consonant: char, signs: &[char], context: &Context) -> Option<(String, usize)> {
        let g = self.glyphs;
        let letter = |c: char, signs: &[char]| {
            let mut key = String::from(c);
            key.extend(signs);
            g.letters.get(&key)
        };
        let plain = unaspirated(consonant);
        let aspirate = || choose(&g.aspirate, context).unwrap_or_default();
        for n in (1..=signs.len()).rev() {
            if let Some(key) = letter(consonant, &signs[..n]) {
                return Some((key.clone(), n));
            }
            if let Some(key) = plain.and_then(|p| letter(p, &signs[..n])) {
                return Some((format!("{key}{}", aspirate()), n));
            }
        }
        let on_letter = signs.first().map_or(true, |s| LETTER_SIGNS.contains(s));
        if on_letter {
            if let Some(key) = letter(consonant, &[]) {
                return Some((key.clone(), 0));
            }
        }
        let base = match (g.bases.get(&consonant), plain) {
            (Some(key), _) => Some(key.clone()),
            // A layout may draw the plain consonant only as a letter, as Kan-Eng draws
            // ಬ; the mahaprana mark then goes on the letter.
            (None, Some(p)) => g
                .bases
                .get(&p)
                .or_else(|| letter(p, &[]))
                .map(|key| format!("{key}{}", aspirate())),
            (None, None) => None,
        };
        match base {
            Some(mut key) => {
                if on_letter {
                    key.push_str(&g.head_stroke);
                }
                Some((key, 0))
            }
            None => letter(consonant, &[]).map(|key| (key.clone(), 0)),
        }
    }

    /// Writes a vowel letter with subscripts and modifiers, such as ಆ್ಯಂ, as the letter
    /// and the subscript glyphs, which read back as the same text. False, writing
    /// nothing, for any other akshara or if a subscript has no glyph.
    fn vowel_with_subscripts(&mut self, chars: &[(usize, char)]) -> bool {
        let Some((&first, rest)) = chars.split_first() else {
            return false;
        };
        let mods = rest
            .iter()
            .position(|&(_, c)| class(c) == Class::Modifier)
            .unwrap_or(rest.len());
        let (subscripts, mods) = rest.split_at(mods);
        let context = Context {
            consonant: None,
            signs: &[],
            after_ottu: false,
        };
        let mut keys = Vec::new();
        for pair in subscripts.chunks(2) {
            let &[(_, VIRAMA), (_, c)] = pair else {
                return false;
            };
            match self.glyphs.ottus.get(&c).and_then(|o| choose(o, &context)) {
                Some(key) => keys.push(key),
                None => return false,
            }
        }
        if class(first.1) != Class::Vowel
            || keys.is_empty()
            || mods.iter().any(|&(_, c)| class(c) != Class::Modifier)
        {
            return false;
        }
        self.single(first);
        keys.iter().for_each(|key| self.out.push_str(key));
        mods.iter().for_each(|&c| self.single(c));
        true
    }

    /// Writes a character outside a consonant akshara.
    fn single(&mut self, (offset, c): (usize, char)) {
        let g = self.glyphs;
        let plain = c.is_ascii_digit() || is_passthrough(c);
        // Outside ASCII, a layout may draw punctuation at other codes, as Akruti
        // draws – at F6 and leaves 96 empty.
        let drawn_as_itself = c.is_ascii() || !g.literals.contains_key(&c);
        if plain && drawn_as_itself && windows_1252_byte(c).is_some() && !g.key_starts.contains(&c)
        {
            self.out.push(c);
            return;
        }
        let context = Context {
            consonant: None,
            signs: &[],
            after_ottu: false,
        };
        match class(c) {
            Class::Digit => match g.literals.get(&c) {
                Some(key) => self.out.push_str(key),
                None if g.kannada_digits => self.unencodable(offset, c),
                None => self.out.push(to_ascii_digit(c)),
            },
            Class::Vowel => {
                let key = g.letters.get(&c.nfd().collect::<String>());
                self.write(key.map(String::as_str), offset, c);
            }
            Class::VowelSign | Class::Virama => {
                let keys: Option<String> = c
                    .nfd()
                    .map(|part| g.signs.get(&part).and_then(|s| choose(s, &context)))
                    .collect();
                self.write(keys.as_deref(), offset, c);
            }
            Class::Modifier => self.write(g.mods.get(&c).map(String::as_str), offset, c),
            Class::Nukta => self.write(g.nukta.as_deref(), offset, c),
            _ => self.write(g.literals.get(&c).map(String::as_str), offset, c),
        }
    }

    fn write(&mut self, key: Option<&str>, offset: usize, c: char) {
        match key {
            Some(key) => self.out.push_str(key),
            None => self.unencodable(offset, c),
        }
    }

    fn unencodable(&mut self, offset: usize, character: char) {
        self.out.push(character);
        self.unencodable.push(Unencodable { offset, character });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{nudi_to_unicode, to_unicode, Options};

    fn encode(text: &str) -> Vec<u8> {
        let e = unicode_to_nudi(text);
        assert!(e.is_clean(), "{e:?}");
        e.text
            .chars()
            .map(|c| windows_1252_byte(c).expect("Windows-1252 character"))
            .collect()
    }

    fn roundtrip(text: &str) {
        let back = nudi_to_unicode(&unicode_to_nudi(text).text, &Options::default());
        assert!(back.is_clean(), "{back:?}");
        assert_eq!(back.text, text);
    }

    #[test]
    fn inherent_vowel_takes_the_head_stroke() {
        assert_eq!(encode("ಕ"), [0x50, 0xC0]);
        assert_eq!(encode("ಕನ್ನಡ"), [0x50, 0xC0, 0xA3, 0xC0, 0xDF, 0x71, 0xC0]);
    }

    #[test]
    fn letter_forms_carry_i_u_and_uu() {
        assert_eq!(encode("ಕಿ"), [0x51]);
        assert_eq!(encode("ಜ"), [0x64]);
        assert_eq!(encode("ಜು"), [0x64, 0xC4]);
        assert_eq!(encode("ಣಿ"), [0x74, 0xC2]);
        assert_eq!(encode("ಸು"), [0xB8, 0xC0, 0xC4]);
    }

    #[test]
    fn other_signs_go_on_the_base_form() {
        assert_eq!(encode("ಜೆ"), [0x65, 0xC9]);
        assert_eq!(encode("ಲಾ"), [0xAF, 0xC1]);
        assert_eq!(encode("ಟ್"), [0x6D, 0xEF]);
        assert_eq!(encode("ಪೌ"), [0xA5, 0xCB]);
    }

    #[test]
    fn split_vowel_signs() {
        assert_eq!(encode("ಕೀ"), [0x51, 0xC3]);
        assert_eq!(encode("ಕೇ"), [0x50, 0xC9, 0xC3]);
        assert_eq!(encode("ಕೈ"), [0x50, 0xC9, 0xCA]);
        assert_eq!(encode("ಕೊ"), [0x50, 0xC9, 0xC6]);
        assert_eq!(encode("ಕೋ"), [0x50, 0xC9, 0xC6, 0xC3]);
    }

    #[test]
    fn subscripts_follow_the_sign_and_length_marks_follow_them() {
        assert_eq!(encode("ತ್ತು"), [0x76, 0xC0, 0xC4, 0xDB]);
        assert_eq!(encode("ದ್ದೇ"), [0x7A, 0xC9, 0xDD, 0xC3]);
        assert_eq!(encode("ಕ್ರೀ"), [0x51, 0xE6, 0xC3]);
        assert_eq!(encode("ಸ್ಟ್ರೈ"), [0xB8, 0xC9, 0xD6, 0xE7, 0xCA]);
        assert_eq!(encode("ಷ್ಕೃ"), [0xB5, 0xC0, 0xCC, 0xF8]);
        assert_eq!(encode("ಕೃ"), [0x50, 0xC0, 0xC8]);
        assert_eq!(encode("ಚ್ಚ್"), [0x5A, 0xEF, 0xD1]);
    }

    #[test]
    fn second_ra_subscript_uses_its_own_glyph() {
        assert_eq!(encode("ಪ್ರ"), [0xA5, 0xC0, 0xE6]);
        assert_eq!(encode("ಸ್ತ್ರ"), [0xB8, 0xC0, 0xDB, 0xE7]);
    }

    #[test]
    fn arkavattu_comes_after_the_cluster() {
        assert_eq!(encode("ರ್ಕ"), [0x50, 0xC0, 0xF0]);
        assert_eq!(encode("ರ್ದೇ"), [0x7A, 0xC9, 0xC3, 0xF0]);
        assert_eq!(encode("ರ್ಥ್ಯ"), [0x78, 0xC0, 0xE5, 0xF0]);
        assert_eq!(encode("ರ್ಕಂ"), [0x50, 0xC0, 0xF0, 0x41]);
    }

    #[test]
    fn composite_consonants() {
        assert_eq!(encode("ಮ"), [0xAA, 0xC0, 0xC4]);
        assert_eq!(encode("ಮು"), [0xAA, 0xC0, 0xC4, 0xC4]);
        assert_eq!(encode("ಮಾ"), [0xAA, 0xC0, 0x69, 0xC1]);
        assert_eq!(encode("ಮೀ"), [0xAB, 0xC4, 0xC3]);
        assert_eq!(encode("ಯೇ"), [0x41, 0x69, 0xC9, 0xC4, 0xC3]);
        assert_eq!(encode("ಯೋ"), [0x41, 0x69, 0xC9, 0xC6, 0xC3]);
        assert_eq!(encode("ಝಾ"), [0x67, 0xC0, 0x68, 0x69, 0xC1]);
    }

    #[test]
    fn pa_and_va_take_their_own_u_signs() {
        assert_eq!(encode("ವು"), [0xAA, 0xC0, 0xC5]);
        assert_eq!(encode("ಪೂ"), [0xA5, 0xC0, 0xC7]);
        assert_eq!(encode("ವೊ"), [0xAA, 0xC9, 0xC7]);
        assert_eq!(encode("ಗು"), [0x55, 0xC0, 0xC4]);
    }

    #[test]
    fn aspirated_consonants() {
        assert_eq!(encode("ಭ"), [0xA8, 0x73, 0xC0]);
        assert_eq!(encode("ಭೂ"), [0xA8, 0x73, 0xC0, 0xC6]);
        assert_eq!(encode("ಧಾ"), [0x7A, 0x73, 0xC1]);
        assert_eq!(encode("ಧಿ"), [0xA2, 0xFC]);
        assert_eq!(encode("ಢೀ"), [0x72, 0xFC, 0xC3]);
    }

    #[test]
    fn vowels_marks_digits_and_punctuation() {
        assert_eq!(encode("ಅಂ"), [0x43, 0x41]);
        assert_eq!(encode("ಋ"), [0x49, 0xC4]);
        assert_eq!(encode("ಕಃ"), [0x50, 0xC0, 0x42]);
        assert_eq!(encode("ಕ।"), [0x50, 0xC0, 0x86]);
        assert_eq!(encode("೨೦೨೬, ಕ."), b"2026, P\xC0.");
    }

    #[test]
    fn unencodable_characters_are_reported_and_kept() {
        let e = unicode_to_nudi("ಕ A ಌ ಕ್ಕ಼");
        let found: Vec<(usize, char)> = e
            .unencodable
            .iter()
            .map(|u| (u.offset, u.character))
            .collect();
        assert_eq!(found, [(4, 'A'), (6, 'ಌ'), (19, '\u{0CBC}')]);
        assert!(e.text.contains('A') && e.text.contains('ಌ'));
        assert!(!unicode_to_nudi("„").is_clean());
        let offsets: Vec<usize> = unicode_to_nudi("ಕ್ಕ಼಼")
            .unencodable
            .iter()
            .map(|u| u.offset)
            .collect();
        assert_eq!(offsets, [9, 12]);
    }

    #[test]
    fn the_nukta_goes_after_the_first_letter_and_round_trips() {
        assert_eq!(encode("ಫ಼್"), [0xA5, 0x73, 0xF3, 0xEF]);
        assert_eq!(encode("ಕ್ಕೄ").last(), Some(&0xF1));
        for text in [
            "ಐ.ಎಫ಼್.ಟಿ",
            "ಫ಼ೈನಾನ್ಸಿಯಲ್",
            "ಜ಼ೀರೋ",
            "ಜ಼ಿ",
            "ಕಾರ್ಜ಼ು",
            "ಜ಼್ಞಾ",
            "ಕೄ",
            "ಕ್ಕೄ",
            "ಜ಼್ಕ",
            "ರ್ಜ಼",
        ] {
            roundtrip(text);
        }
        let on_a_vowel = unicode_to_nudi("ಔ಼");
        assert!(on_a_vowel.unencodable.is_empty(), "{on_a_vowel:?}");
        assert_eq!(on_a_vowel.malformed, vec![0..6]);
    }

    #[test]
    fn a_vowel_letter_with_a_subscript_is_written_as_typed_and_round_trips() {
        assert_eq!(encode("ಆ್ಯ"), [0x44, 0xE5]);
        for layout in Layout::ALL {
            for text in ["ಆ್ಯಸಿಡ್", "ಆ್ಯಂಗಲ್"] {
                let e = from_unicode(text, layout);
                assert!(e.is_clean(), "{layout} {text}: {e:?}");
                let back = to_unicode(&e.text, layout, &Options::default());
                assert!(back.is_clean(), "{layout} {text}: {back:?}");
                assert_eq!(back.text, text, "{layout}");
            }
        }
        let other = unicode_to_nudi("ಅ್ಯ");
        assert!(other.unencodable.is_empty(), "{other:?}");
        assert_eq!(other.malformed, vec![3..6]);
    }

    #[test]
    fn aa_ya_with_no_ya_subscript_glyph_is_written_with_a_visible_virama() {
        let mut glyphs = build(Layout::Nudi);
        glyphs.ottus.remove(&'ಯ');
        let e = encode_with("ಆ್ಯ", Box::leak(Box::new(glyphs)));
        assert!(e.unencodable.is_empty(), "{e:?}");
        assert_eq!(e.text, "D\u{EF}Ai\u{C0}\u{C4}");
    }

    #[test]
    fn a_virama_on_a_vowel_letter_leaves_the_next_consonant_encoded() {
        for layout in Layout::ALL {
            for c in ('ಕ'..='ಹ')
                .chain(['ೞ'])
                .filter(|&c| from_unicode(&c.to_string(), layout).is_clean())
            {
                for text in [format!("ಅ್{c}"), format!("ಆ್{c}ಾ"), format!("ಆ್{c}\u{0C82}")]
                {
                    let e = from_unicode(&text, layout);
                    assert!(
                        e.unencodable
                            .iter()
                            .all(|u| !crate::chars::is_kannada(u.character)),
                        "{layout} {text}: {e:?}"
                    );
                }
            }
        }
        let e = unicode_to_nudi("ಆ್ಯಾ");
        assert!(e.unencodable.is_empty(), "{e:?}");
        assert_eq!(e.malformed, vec![3..6]);
    }

    #[test]
    fn a_virama_on_a_vowel_letter_with_nothing_after_is_a_stray_mark() {
        let e = unicode_to_nudi("ಅ್");
        assert_eq!(e.text, "C\u{EF}");
        assert_eq!(e.malformed, vec![3..6]);
    }

    #[test]
    fn zwnj_before_a_consonant_is_written_as_a_visible_virama() {
        let e = unicode_to_nudi("ಡ್\u{200C}ಗೆ");
        assert!(e.is_clean(), "{e:?}");
        assert_eq!(e.text, "qï UÉ".replace(' ', ""));
        assert_eq!(
            nudi_to_unicode(&e.text, &Options::default()).text,
            "ಡ್\u{200C}ಗೆ"
        );
    }

    #[test]
    fn a_joiner_that_changes_nothing_is_left_out() {
        for joiner in [ZWNJ, ZWJ] {
            for after in ["", " ನ", ".", "ಅ", "೧"] {
                let text = format!("ಆಫ್{joiner}{after}");
                let e = unicode_to_nudi(&text);
                assert!(e.is_clean(), "{text:?}: {e:?}");
                assert_eq!(e.text, unicode_to_nudi(&format!("ಆಫ್{after}")).text);
            }
        }
    }

    #[test]
    fn other_joiners_are_reported() {
        for text in ["ಕ\u{200C}", "ಅ\u{200C}", "ಆಫ್\u{200C}\u{200C}"] {
            assert_eq!(unicode_to_nudi(text).unencodable.len(), 1, "{text:?}");
        }
    }

    #[test]
    fn zwnj_before_a_consonant_with_no_subscript_glyph_is_reported() {
        // Shree-Lipi has no subscript ಢ, so ಡ್ಢ is typed with a visible virama and
        // reads back as the conjunct.
        let e = from_unicode("ಬುಡ್\u{200C}ಢ", Layout::ShreeLipi);
        assert_eq!(e.unencodable.len(), 1);
        let back = to_unicode(
            &e.text.replace('\u{200C}', ""),
            Layout::ShreeLipi,
            &Options::default(),
        );
        assert_eq!(back.text, "ಬುಡ್ಢ");
    }

    #[test]
    fn full_ra_with_a_subscript_the_layout_cannot_draw_reports_the_zwj() {
        // Nudi B-Akshara has no subscript ಶ.
        let e = from_unicode("ದರ\u{200D}್ಶನ", Layout::NudiB);
        assert_eq!(e.unencodable.len(), 1, "{e:?}");
        assert_eq!(e.unencodable[0].character, ZWJ);
    }

    #[test]
    fn full_ra_with_a_subscript_is_written_as_ra_and_the_subscript() {
        for layout in Layout::ALL {
            let e = from_unicode("ಕಾರ\u{200D}್ಯ", layout);
            assert!(e.is_clean(), "{layout}: {e:?}");
            assert_ne!(e.text, from_unicode("ಕಾರ್ಯ", layout).text, "{layout}");
            let back = to_unicode(&e.text, layout, &Options::default());
            assert_eq!(back.text, "ಕಾರ\u{200D}್ಯ", "{layout}");
        }
    }

    #[test]
    fn a_visible_virama_before_an_arkavattu_round_trips() {
        for layout in Layout::ALL {
            for word in [
                "ಅಕ್\u{200C}ರ್ಢವ",
                "ಅಕ್\u{200C}ರ್ಶವ",
                "ಅಕ್\u{200C}ರ್ಖವ",
                "ಅಕ್\u{200C}ರ್ಕವ",
            ] {
                let e = from_unicode(word, layout);
                assert!(e.is_clean(), "{layout} {word}: {e:?}");
                let back = to_unicode(&e.text, layout, &Options::default());
                assert_eq!(back.text, word, "{layout}");
            }
        }
    }

    #[test]
    fn zwj_after_a_virama_writes_as_fonts_draw_it() {
        // ಯೂನಿಕೋಡ್‍ಗೆ is from the help file of Nudi 6.5.
        for word in [
            "ಯೂನಿಕೋಡ್\u{200D}ಗೆ",
            "ರಾಜ್\u{200D}ಕುಮಾರ್",
            "ನೆದರ್\u{200D}ಲ್ಯಾಂಡ್ಸ್",
            "ರ್\u{200D}ಯಾಂಕ್",
            "ಪ್ರ್\u{200D}ಕ",
            "ಆಫ಼್\u{200D}ನ",
        ] {
            let e = unicode_to_nudi(word);
            assert!(e.is_clean(), "{word}: {e:?}");
            assert_eq!(e.text, unicode_to_nudi(&crate::normalize(word)).text);
            let back = nudi_to_unicode(&e.text, &Options::default());
            assert_eq!(back.text, crate::normalize(word));
        }
        let e = unicode_to_nudi("ಡ್\u{200D}ಗೆ A");
        assert_eq!(e.unencodable[0].offset, "ಡ್\u{200D}ಗೆ ".len());
        // Shree-Lipi has no subscript ಢ.
        for word in ["ಬುಡ್\u{200D}ಢ", "ಬರ್\u{200D}ಢ"] {
            let e = from_unicode(word, Layout::ShreeLipi);
            let at = word.find(ZWJ).unwrap();
            let expected = Unencodable {
                offset: at,
                character: ZWJ,
            };
            assert_eq!(e.unencodable, [expected], "{word}");
        }
    }

    #[test]
    fn nakaara_pollu_is_reported() {
        let e = unicode_to_nudi("ವೝು");
        assert_eq!(e.unencodable[0].character, 'ೝ');
        assert!(e.text.contains('ೝ'));
    }

    #[test]
    fn a_repeated_modifier_is_malformed() {
        for text in ["ಅಃಃ", "ಕಂಂ"] {
            let e = unicode_to_nudi(text);
            assert_eq!(e.malformed.len(), 1, "{text}: {e:?}");
        }
        assert!(unicode_to_nudi("ಕಂಃ").is_clean());
    }

    #[test]
    fn a_vowel_sign_with_a_virama_is_malformed() {
        assert_eq!(unicode_to_nudi("ಕೆ್").malformed.len(), 1);
        assert!(unicode_to_nudi("ಕ್ಷೆ").is_clean());
    }

    #[test]
    fn malformed_aksharas_are_reported() {
        for text in ["ಕಂಾ", "ಕೇೂ", "ಠೕೆ", "ಅಾ", "ಾ", "1ಾ", " ್"] {
            let e = unicode_to_nudi(text);
            assert!(!e.malformed.is_empty(), "{text}");
        }
        let e = unicode_to_nudi("ಕ ಕೇೂ");
        assert_eq!(e.malformed, vec![4..13]);
        assert!(unicode_to_nudi("ಕಿ\u{0CD5}").is_clean());
    }

    #[test]
    fn characters_without_a_windows_1252_byte_are_reported() {
        for text in ["ಕ\u{2003}ಕ", "ಕ\u{2010}", "\u{3000}"] {
            assert!(!unicode_to_nudi(text).unencodable.is_empty(), "{text:?}");
        }
        assert!(unicode_to_nudi("ಕ\u{A0}ಕ\u{2013}").is_clean());
    }

    #[test]
    fn government_page_words_roundtrip() {
        for word in [
            "ಪ್ರಾರಂಭ",
            "ಸ್ಟ್ರೈಟ್",
            "ಲಕ್ಷ್ಯ",
            "ಆರ್ಬಿಐ",
            "ಕಾರ್ಯಕ್ರಮ",
            "ಪರಿಷ್ಕೃತ",
            "ಜ್ಞಾನ",
        ] {
            roundtrip(word);
        }
    }

    fn akruti(text: &str) -> Vec<u8> {
        let e = from_unicode(text, Layout::Akruti);
        assert!(e.is_clean(), "{e:?}");
        e.text
            .chars()
            .map(|c| windows_1252_byte(c).expect("Windows-1252 character"))
            .collect()
    }

    #[test]
    fn each_layout_writes_its_own_glyphs() {
        assert_eq!(akruti("ಕನ್ನಡ"), [0x64, 0xE2, 0x7D, 0xE2, 0x51, 0x76, 0xE2]);
        assert_eq!(akruti("ಮುಖ"), [0xC0, 0xE2, 0xB0, 0xB0, 0xD9]);
    }

    #[test]
    fn spaces_are_written_as_spaces_where_a_sign_may_follow_one() {
        assert_eq!(akruti("ಕ ಕ"), [0x64, 0xE2, 0x20, 0x64, 0xE2]);
        assert_eq!(akruti("ಕ\u{A0}ಕ"), [0x64, 0xE2, 0xA0, 0x64, 0xE2]);
    }

    #[test]
    fn punctuation_outside_ascii_uses_the_layout_glyph() {
        assert_eq!(akruti("‘ಕ’"), [0x60, 0x64, 0xE2, 0x27]);
        assert_eq!(akruti("ಕ–ಕ"), [0x64, 0xE2, 0xF6, 0x64, 0xE2]);
        assert_eq!(encode("ಕ. ಕ।"), [0x50, 0xC0, 0x2E, 0x20, 0x50, 0xC0, 0x86]);
    }

    #[test]
    fn akruti_words_roundtrip() {
        for word in ["ಸರ್ಕಾರ", "ಮೋಟಾರು", "ಯೋಜನೆ", "ಶ್ರೀ", "ಋಣ", "ಸಾಮಾಜಿಕ", "ವಿಶ್ವವಿದ್ಯಾನಿಲಯ"]
        {
            let back = to_unicode(
                &from_unicode(word, Layout::Akruti).text,
                Layout::Akruti,
                &Options::default(),
            );
            assert!(back.is_clean(), "{back:?}");
            assert_eq!(back.text, word);
        }
    }

    #[test]
    fn a_sign_with_a_part_the_layout_lacks_is_reported_whole() {
        let e = from_unicode("ಞೀ", Layout::Akruti);
        assert_eq!(
            e.unencodable,
            [Unencodable {
                offset: 3,
                character: 'ೀ'
            }]
        );
        assert_eq!(e.text, "qೀ");
    }

    fn shree(text: &str) -> Vec<u8> {
        let e = from_unicode(text, Layout::ShreeLipi);
        assert!(e.is_clean(), "{e:?}");
        e.text
            .chars()
            .map(|c| windows_1252_byte(c).expect("Windows-1252 character"))
            .collect()
    }

    #[test]
    fn shree_lipi_writes_as_typists_did() {
        assert_eq!(shree("ಕನ್ನಡ"), [0x50, 0xDC, 0xAE, 0xDC, 0xB0, 0x76, 0xDC]);
        assert_eq!(shree("ಮಾಮು"), [0xCA, 0xDC, 0xDE, 0xCA, 0xDC, 0xE1, 0xE1]);
        assert_eq!(shree("ಲಕ್ಷ"), [0xC6, 0x50, 0xDC, 0xD2]);
        assert_eq!(shree("ಕ-ಕ"), [0x50, 0xDC, 0x26, 0x50, 0xDC]);
        assert_eq!(shree("ಪುವೂ"), [0xB1, 0xDC, 0xE2, 0xCA, 0xDC, 0xE4]);
        assert_eq!(shree("ತ್ರ್ಯ"), [0xF1, 0xDC, 0xC5, 0xE9]);
        assert_eq!(shree("ಝೆ"), [0xC3, 0xE6, 0x6B, 0xE1]);
        let dollar = from_unicode("$", Layout::ShreeLipi);
        assert_eq!(dollar.unencodable.len(), 1);
    }

    #[test]
    fn a_subscript_the_layout_cannot_draw_is_written_after_a_virama() {
        let e = from_unicode("ಕ್ಶ", Layout::NudiB);
        assert!(e.is_clean(), "{e:?}");
        let bytes: Vec<u8> = e.text.chars().filter_map(windows_1252_byte).collect();
        assert_eq!(bytes, [0x91, 0xFD, 0xC6, 0xD0]);
        for (text, at) in [("ಜ಼್ಶ", 3), ("ಕ್ಶ಼", 9)] {
            let nukta = from_unicode(text, Layout::NudiB).unencodable;
            assert_eq!(nukta.len(), 1, "{text}");
            assert_eq!((nukta[0].offset, nukta[0].character), (at, NUKTA), "{text}");
        }
        let shree = from_unicode("ಬುಡ್ಢ", Layout::ShreeLipi);
        assert!(shree.is_clean(), "{shree:?}");
        let back = to_unicode(&shree.text, Layout::ShreeLipi, &Options::default());
        assert_eq!(back.text, "ಬುಡ್ಢ");
        assert_eq!(encode("ಕ್ಗ"), [0x50, 0xC0, 0xCE]);
    }

    #[test]
    fn a_nukta_stays_with_its_letter_when_a_cluster_is_split() {
        let mut nudi = build(Layout::Nudi);
        nudi.subscripts = &['ಕ'];
        let e = encode_with("ಕ್ಶ಼ಾ", Box::leak(Box::new(nudi)));
        assert!(e.is_clean(), "{e:?}");
        assert_eq!(e.text, "Pï±óÁ");
    }

    #[test]
    fn an_aspirate_goes_on_a_letter_when_the_layout_has_no_base() {
        let e = from_unicode("ಭಾಗ್ಯ", Layout::KanEng);
        assert!(e.is_clean(), "{e:?}");
        let bytes: Vec<u8> = e.text.chars().filter_map(windows_1252_byte).collect();
        assert_eq!(&bytes[..3], [0xBE, 0xFB, 0xDE]);
        let back = to_unicode(&e.text, Layout::KanEng, &Options::default());
        assert_eq!(back.text, "ಭಾಗ್ಯ");
    }

    #[test]
    fn kannada_digits_use_the_layout_glyphs() {
        assert_eq!(akruti("೧೨೯"), [0x81, 0x82, 0x89]);
        let zero = from_unicode("೧೦", Layout::Akruti);
        assert_eq!(zero.unencodable.len(), 1);
        assert_eq!(zero.unencodable[0].character, '೦');
        assert_eq!(encode("೧೦"), [0x31, 0x30]);
    }
}
