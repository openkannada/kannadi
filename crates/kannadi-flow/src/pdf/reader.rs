//! Walks a page's content and collects its text as lines of pieces, each piece in
//! 1 font.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use anyhow::{Context, Result};
use kannadi::legacy::decode_windows_1252;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, Stream};

use super::cmap::CMap;
use super::encoding::{differences, glyph_codes, FontEncoding};
use super::fonts::Fonts;
use super::widths::Widths;
use super::{resolve, FontLayout, LIMIT};

/// Forms may draw other forms; deeper nesting is taken as a loop.
const MAX_FORM_DEPTH: usize = 8;

/// The most operations 1 page may run, counting each time a form is drawn, so
/// forms that draw each other many times cannot hang the reader.
const MAX_OPERATIONS: usize = 1_000_000;

/// How many of the last strings a new one is compared with, to find copies. A
/// phrase of a page is seldom drawn in more.
const RECENT: usize = 256;

/// The widest gap between words, in font sizes. A wider one is between 2 cells of a
/// table. Justified lines in narrow columns have gaps of up to 0.93.
const CELL_GAP: f32 = 1.0;

/// The deepest indent of a paragraph's first line, in font sizes: half an inch at 9
/// points.
const INDENT: f32 = 4.0;

/// Text shown in 1 font, or a space the layout implies.
#[derive(Clone, Debug)]
pub enum Piece {
    Text {
        font: usize,
        /// The string bytes, or the encoding's reading of them.
        raw: String,
        /// The font's ToUnicode reading, where the font has a map of its own.
        mapped: Option<String>,
        /// For a font not named as legacy that has a ToUnicode map, and for
        /// every composite one: its text through the map, and how many glyph
        /// codes have no Unicode text.
        unicode: Option<(String, usize)>,
    },
    Space,
    /// A marked-content span with an `/ActualText` replacement, such as the
    /// spans Chrome writes for each conjunct, and the pieces drawn inside it.
    Actual {
        text: String,
        inner: Vec<Piece>,
    },
}

pub type Line = Vec<Piece>;

/// A page's text, and how many strings were drawn in fonts the page does not define.
pub struct Page {
    pub lines: Vec<Line>,
    /// Where each line lies; `None` for a line with no string.
    pub places: Vec<Option<Place>>,
    pub lost: usize,
}

/// Where a line lies on the page, in the order it is drawn. `baseline` is measured
/// across the direction its text runs, the page's y for upright text, and the other
/// positions along it.
#[derive(Clone, Copy)]
pub struct Place {
    pub baseline: f32,
    pub start: f32,
    /// Where the last cell starts, in a line drawn in several.
    pub cell: Option<f32>,
    pub end: f32,
    /// The font size of the last string.
    pub em: f32,
}

impl Place {
    /// Whether a line at `next` may go on with the last word of this one: it starts
    /// in the column of this line's last cell. A line of 1 cell may be indented.
    pub fn continues_at(&self, next: &Place) -> bool {
        let left = match self.cell {
            Some(cell) => cell - 0.5 * self.em,
            None => self.start - INDENT * self.em,
        };
        (left..self.end).contains(&next.start)
    }
}

/// Reads 1 page whose content streams decompress to at most `limit` bytes.
pub fn read_page(
    doc: &Document,
    page: lopdf::ObjectId,
    fonts: &mut Fonts,
    layout: FontLayout,
    limit: usize,
) -> Result<Page> {
    let content = doc
        .get_page_content_with_limit(page, limit)
        .context("reading the page")?;
    let (inline, inherited) = doc.get_page_resources(page).unwrap_or_default();
    let mut resources: Vec<&Dictionary> = inline.into_iter().collect();
    resources.extend(
        inherited
            .iter()
            .filter_map(|&id| doc.get_dictionary(id).ok()),
    );
    let mut reader = PageReader {
        doc,
        fonts,
        layout,
        page_fonts: HashMap::new(),
        forms: HashMap::new(),
        lines: vec![Vec::new()],
        pen: Pen::default(),
        current: None,
        recent: VecDeque::new(),
        copying: false,
        held_gap: false,
        saved: Vec::new(),
        places: Vec::new(),
        lost: 0,
        operations_left: MAX_OPERATIONS,
        marked: Vec::new(),
        actual: None,
        in_text: false,
    };
    let content = Content::decode(&content).context("reading the page's content")?;
    reader.walk(&content.operations, &resources, 0)?;
    // A copy drawn after the page's last text starts a line and adds nothing to it.
    if reader.lines.len() > 1 && reader.lines.last().is_some_and(Vec::is_empty) {
        reader.lines.pop();
    }
    reader.places.resize(reader.lines.len(), None);
    Ok(Page {
        lines: reader.lines,
        places: reader.places,
        lost: reader.lost,
    })
}

struct Form<'d> {
    operations: Vec<Operation>,
    resources: Option<&'d Dictionary>,
    matrix: Matrix,
}

/// An affine transformation `[a b c d e f]`, as PDF writes it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Matrix([f32; 6]);

impl Matrix {
    const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn from_operands(operands: &[Object]) -> Option<Matrix> {
        let numbers: Vec<f32> = operands.iter().filter_map(|o| o.as_float().ok()).collect();
        let values: [f32; 6] = numbers.try_into().ok()?;
        values
            .iter()
            .all(|v| v.is_finite())
            .then_some(Matrix(values))
    }

    /// This transformation followed by `outer`.
    fn then(self, outer: Matrix) -> Matrix {
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = outer.0;
        Matrix([
            a * p + b * r,
            a * q + b * s,
            c * p + d * r,
            c * q + d * s,
            e * p + f * r + t,
            e * q + f * s + u,
        ])
    }

    fn x(self, x: f32, y: f32) -> f32 {
        self.0[0] * x + self.0[2] * y + self.0[4]
    }

    fn y(self, x: f32, y: f32) -> f32 {
        self.0[1] * x + self.0[3] * y + self.0[5]
    }

    /// How much the transformation scales lengths, on average.
    fn scale(self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c).abs().sqrt()
    }
}

/// How a font not named as legacy gives Unicode text.
enum UnicodeReading {
    /// A composite font and its ToUnicode map, if any. With no map, its text is lost.
    Composite(Option<Rc<CMap>>),
    /// A 1-byte font and its ToUnicode map, if any. A code the map lacks is read
    /// by the encoding.
    Simple(Option<Rc<CMap>>),
}

struct PageFont {
    index: usize,
    /// 1-byte fonts named as legacy: their bytes are the glyph codes.
    raw_codes: bool,
    /// Characters by code: for other 1-byte fonts with a `Differences` list, and
    /// for legacy fonts whose list names glyphs by their code.
    table: Option<Vec<char>>,
    encoding: Option<FontEncoding>,
    cmap: Option<Rc<CMap>>,
    /// How a font not named as legacy gives Unicode text: by its ToUnicode map
    /// first, since an encoding gives 1 character per code and Kannada conjuncts
    /// and vowel signs need more.
    unicode: Option<UnicodeReading>,
    widths: Rc<Widths>,
}

impl PageFont {
    fn raw(&self, bytes: &[u8]) -> String {
        if let Some(table) = &self.table {
            return bytes.iter().map(|&b| table[usize::from(b)]).collect();
        }
        if self.raw_codes {
            return decode_windows_1252(bytes);
        }
        self.encoding
            .as_ref()
            .and_then(|e| e.decode(bytes))
            .unwrap_or_else(|| decode_windows_1252(bytes))
    }

    /// The Unicode reading of a string, with how many codes have no text.
    fn unicode(&self, bytes: &[u8]) -> Option<(String, usize)> {
        Some(match self.unicode.as_ref()? {
            UnicodeReading::Composite(Some(cmap)) => cmap.read(bytes),
            UnicodeReading::Composite(None) => {
                let codes = bytes.len().div_ceil(2);
                ("\u{FFFD}".repeat(codes), codes)
            }
            UnicodeReading::Simple(cmap) => {
                let mut text = String::new();
                let mut missing = 0;
                for b in bytes {
                    let code = std::slice::from_ref(b);
                    if let Some(mapped) = cmap.as_ref().and_then(|m| m.get(code)) {
                        text.push_str(mapped);
                        continue;
                    }
                    // Chrome's Type 3 glyph names, such as /g101, read as NUL.
                    let read = self.raw(code);
                    if read.is_empty() || read.chars().all(char::is_control) {
                        text.push('\u{FFFD}');
                        missing += 1;
                    } else {
                        text.push_str(&read);
                    }
                }
                (text, missing)
            }
        })
    }
}

/// Where the next glyph goes, for finding line breaks and word gaps.
struct Pen {
    size: f32,
    /// The length of the text matrix's x axis.
    scale: f32,
    /// The text matrix's axes divided by `scale`, and its origin in user space.
    turn: [f32; 4],
    origin: (f32, f32),
    /// Where the pen is, along the text matrix's axes, from `origin`.
    line_x: f32,
    x: f32,
    y: f32,
    /// The text leading, which `T*` moves down by.
    leading: f32,
    /// `Tc` and `Tw`: space added after each glyph, and after each byte 32 of a
    /// 1-byte font, in unscaled text space.
    char_spacing: f32,
    word_spacing: f32,
    /// `Tz` over 100.
    stretch: f32,
    /// Where the last string ended, within this text object, along the x axis.
    end: Option<f32>,
    /// The current transformation matrix, from user space to the page.
    ctm: Matrix,
    /// The baseline of the last string shown, as [`Pen::baseline`] gives it.
    last_line: Option<((f32, f32), f32)>,
}

impl Default for Pen {
    fn default() -> Self {
        Pen {
            size: 0.0,
            scale: 1.0,
            turn: [1.0, 0.0, 0.0, 1.0],
            origin: (0.0, 0.0),
            line_x: 0.0,
            x: 0.0,
            y: 0.0,
            leading: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            stretch: 1.0,
            end: None,
            ctm: Matrix::IDENTITY,
            last_line: None,
        }
    }
}

impl Pen {
    fn em(&self) -> f32 {
        self.size.abs() * self.scale
    }

    /// `BT` starts with the identity text matrix. Gaps are measured within a text
    /// object only: glyph widths in real PDFs are not exact enough to measure
    /// across them.
    fn begin(&mut self) {
        self.set(Matrix::IDENTITY);
        self.end = None;
    }

    fn move_by(&mut self, tx: f32, ty: f32) {
        self.line_x += tx * self.scale;
        self.x = self.line_x;
        self.y += ty * self.scale;
    }

    /// Sets the text matrix, as `Tm` does, keeping the last string's end for
    /// measuring the next gap.
    fn set(&mut self, Matrix([a, b, c, d, e, f]): Matrix) {
        let end = self.end.map(|end| self.point(end, self.y));
        let scale = a.hypot(b);
        self.scale = if scale > 0.0 { scale } else { 1.0 };
        self.turn = [a, b, c, d].map(|v| v / self.scale);
        self.origin = (e, f);
        self.line_x = 0.0;
        self.x = 0.0;
        self.y = 0.0;
        self.end = end
            .map(|(x, y)| (x - e) * self.turn[0] + (y - f) * self.turn[1])
            .filter(|end| end.is_finite());
    }

    fn user(&self) -> (f32, f32) {
        self.point(self.x, self.y)
    }

    /// A point given along the text matrix's axes, in user space.
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d] = self.turn;
        (self.origin.0 + a * x + c * y, self.origin.1 + b * x + d * y)
    }

    /// Whether the next string starts a new line: it runs in another direction,
    /// or its baseline is more than half the font size from the last one's, since
    /// vowel signs and subscripts are often drawn a little off the baseline.
    fn starts_line(&self) -> bool {
        let limit = (0.5 * self.em() * self.ctm.scale()).max(0.5);
        let (direction, offset) = self.baseline();
        self.last_line.is_some_and(|((dx, dy), last)| {
            dx * direction.0 + dy * direction.1 < 0.99 || (offset - last).abs() > limit
        })
    }

    /// The direction text runs in on the page, and where its baseline lies across
    /// that direction: the page's y for upright text.
    fn baseline(&self) -> ((f32, f32), f32) {
        let [a, b, ..] = self.turn;
        let [p, q, r, s, ..] = self.ctm.0;
        let (dx, dy) = (a * p + b * r, a * q + b * s);
        let length = dx.hypot(dy);
        let direction = if length > 0.0 {
            (dx / length, dy / length)
        } else {
            (1.0, 0.0)
        };
        let (x, y) = self.user();
        let (x, y) = (self.ctm.x(x, y), self.ctm.y(x, y));
        (direction, direction.0 * y - direction.1 * x)
    }

    /// Where the next string starts on the page, and the font size there.
    fn page_point(&self) -> (f32, f32, f32) {
        let (x, y) = self.user();
        (
            self.ctm.x(x, y),
            self.ctm.y(x, y),
            self.em() * self.ctm.scale(),
        )
    }

    /// Where the pen is on the page, along the direction text runs in.
    fn along(&self) -> f32 {
        let ((dx, dy), _) = self.baseline();
        let (x, y, _) = self.page_point();
        dx * x + dy * y
    }

    /// Whether a string starting here leaves a word gap after the last one.
    fn gap(&self) -> bool {
        self.end.is_some_and(|end| self.x - end > 0.2 * self.em())
    }

    /// Moves the pen along the line, unless the move overflows.
    fn move_along(&mut self, dx: f32) {
        if (self.x + dx).is_finite() {
            self.x += dx;
        }
    }

    fn advance(&mut self, thousandths: f32) {
        self.move_along(thousandths / 1000.0 * self.em() * self.stretch);
        self.end = Some(self.x);
        self.last_line = Some(self.baseline());
    }

    fn advance_string(&mut self, widths: &Widths, bytes: &[u8]) {
        let (glyphs, spaces) = widths.spaced(bytes);
        let spacing = glyphs as f32 * self.char_spacing + spaces as f32 * self.word_spacing;
        self.move_along(spacing * self.scale * self.stretch);
        self.advance(widths.advance(bytes));
    }
}

/// The part of the graphics state the reader follows, as `q` saves it.
#[derive(Clone, Copy)]
struct State<'d> {
    font: Option<&'d Dictionary>,
    size: f32,
    leading: f32,
    char_spacing: f32,
    word_spacing: f32,
    stretch: f32,
    ctm: Matrix,
}

struct PageReader<'d, 'f> {
    doc: &'d Document,
    fonts: &'f mut Fonts,
    layout: FontLayout<'f>,
    /// By the address of the font's dictionary, since forms may reuse a name.
    page_fonts: HashMap<usize, PageFont>,
    /// Decoded forms by the address of their stream; `None` for a stream that is
    /// not a readable form.
    forms: HashMap<usize, Option<Rc<Form<'d>>>>,
    lines: Vec<Line>,
    pen: Pen,
    current: Option<&'d Dictionary>,
    /// The last strings shown, up to [`RECENT`]: each one's font, bytes and start
    /// on the page.
    recent: VecDeque<(usize, Vec<u8>, f32, f32)>,
    /// The last string was a copy that was left out.
    copying: bool,
    /// A word gap follows the copy, and is kept if the next string is not one too.
    held_gap: bool,
    saved: Vec<State<'d>>,
    /// By line.
    places: Vec<Option<Place>>,
    lost: usize,
    operations_left: usize,
    /// Open marked-content sequences, each true if it began an `/ActualText`
    /// span that is being collected.
    marked: Vec<bool>,
    /// The open `/ActualText` span: its text, where its pieces start, the form
    /// depth it opened at, and whether it opened inside a text object.
    actual: Option<(String, usize, usize, usize, bool)>,
    /// Whether a text object (`BT` to `ET`) is open.
    in_text: bool,
}

impl<'d> PageReader<'d, '_> {
    /// Reads a content stream drawn with `resources`, and the forms it draws.
    fn walk(
        &mut self,
        operations: &[Operation],
        resources: &[&'d Dictionary],
        depth: usize,
    ) -> Result<()> {
        self.operations_left = self
            .operations_left
            .checked_sub(operations.len())
            .context("the page draws too many operations; its forms may draw each other")?;
        for op in operations {
            let number = |i: usize| {
                op.operands
                    .get(i)
                    .and_then(|o| o.as_float().ok())
                    .filter(|v| v.is_finite())
            };
            let name = || op.operands.first().and_then(|o| o.as_name().ok());
            match op.operator.as_str() {
                "BT" => {
                    self.pen.begin();
                    self.in_text = true;
                }
                "ET" => {
                    self.in_text = false;
                    // Only a span that opened inside this text object ends with it.
                    if self.actual.as_ref().is_some_and(|a| a.4 && a.3 == depth) {
                        self.drop_open_span();
                    }
                }
                "Tf" => {
                    self.current = name().and_then(|n| self.resource(resources, b"Font", n));
                    self.pen.size = number(1).unwrap_or(self.pen.size);
                }
                "Td" | "TD" => {
                    let ty = number(1).unwrap_or(0.0);
                    if op.operator == "TD" {
                        self.pen.leading = -ty;
                    }
                    self.pen.move_by(number(0).unwrap_or(0.0), ty);
                }
                "TL" => self.pen.leading = number(0).unwrap_or(self.pen.leading),
                "Tc" => self.pen.char_spacing = number(0).unwrap_or(self.pen.char_spacing),
                "Tw" => self.pen.word_spacing = number(0).unwrap_or(self.pen.word_spacing),
                "Tz" => self.pen.stretch = number(0).map_or(self.pen.stretch, |v| v / 100.0),
                "Tm" => {
                    if let Some(m) = Matrix::from_operands(&op.operands) {
                        self.pen.set(m);
                    }
                }
                // Acrobat Distiller moves to the next part of a line with a
                // leading of 0, which stays on the baseline.
                "T*" | "'" => self.pen.move_by(0.0, -self.pen.leading),
                "\"" => {
                    self.pen.word_spacing = number(0).unwrap_or(self.pen.word_spacing);
                    self.pen.char_spacing = number(1).unwrap_or(self.pen.char_spacing);
                    self.pen.move_by(0.0, -self.pen.leading);
                }
                "q" => self.saved.push(self.state()),
                "Q" => {
                    if let Some(state) = self.saved.pop() {
                        self.restore(state);
                    }
                }
                "cm" => {
                    if let Some(m) = Matrix::from_operands(&op.operands) {
                        self.pen.ctm = m.then(self.pen.ctm);
                    }
                }
                "Do" if depth < MAX_FORM_DEPTH => {
                    if let Some(form) = name().and_then(|n| self.form(resources, n)) {
                        let mut inner: Vec<&Dictionary> = form.resources.into_iter().collect();
                        inner.extend_from_slice(resources);
                        // A form is drawn inside its own `q` and `Q`.
                        let state = self.state();
                        let saved = std::mem::take(&mut self.saved);
                        self.pen.ctm = form.matrix.then(state.ctm);
                        let walked = self.walk(&form.operations, &inner, depth + 1);
                        self.restore(state);
                        self.saved = saved;
                        walked?;
                    }
                }
                "BMC" => self.marked.push(false),
                "BDC" => self.begin_marked(op, depth),
                "EMC" => self.end_marked(),
                "Tj" | "TJ" => {}
                _ => continue,
            }
            if matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
                self.show(op);
            }
        }
        if self.actual.as_ref().is_some_and(|a| a.3 == depth) {
            self.drop_open_span();
        }
        Ok(())
    }

    fn state(&self) -> State<'d> {
        State {
            font: self.current,
            size: self.pen.size,
            leading: self.pen.leading,
            char_spacing: self.pen.char_spacing,
            word_spacing: self.pen.word_spacing,
            stretch: self.pen.stretch,
            ctm: self.pen.ctm,
        }
    }

    fn restore(&mut self, state: State<'d>) {
        self.current = state.font;
        self.pen.size = state.size;
        self.pen.leading = state.leading;
        self.pen.char_spacing = state.char_spacing;
        self.pen.word_spacing = state.word_spacing;
        self.pen.stretch = state.stretch;
        self.pen.ctm = state.ctm;
    }

    /// Starts collecting an `/ActualText` span, unless one is already open.
    fn begin_marked(&mut self, op: &Operation, depth: usize) {
        let text = op
            .operands
            .get(1)
            .and_then(|o| o.as_dict().ok())
            .and_then(|d| d.get(b"ActualText").ok())
            .and_then(|o| o.as_str().ok())
            .map(text_string);
        let starts = text.as_ref().is_some_and(|t| !t.is_empty()) && self.actual.is_none();
        if let (true, Some(text)) = (starts, text) {
            let line = self.lines.len() - 1;
            let at = self.lines[line].len();
            self.actual = Some((text, line, at, depth, self.in_text));
        }
        self.marked.push(starts);
    }

    /// Ends a marked-content sequence. An `/ActualText` span that stayed on 1
    /// line becomes 1 piece; one that broke the line keeps its pieces as drawn.
    fn end_marked(&mut self) {
        if self.marked.pop() != Some(true) {
            return;
        }
        let Some((text, line, at, ..)) = self.actual.take() else {
            return;
        };
        if line + 1 != self.lines.len() {
            return;
        }
        // Word gaps around the span's glyphs stay as they were drawn.
        let mut inner: Vec<Piece> = self.lines[line].drain(at..).collect();
        let lead = inner
            .iter()
            .take_while(|p| matches!(p, Piece::Space))
            .count();
        let trail = inner[lead..]
            .iter()
            .rev()
            .take_while(|p| matches!(p, Piece::Space))
            .count();
        let after = inner.split_off(inner.len() - trail);
        let middle = inner.split_off(lead);
        let line = &mut self.lines[line];
        line.extend(inner);
        line.push(Piece::Actual {
            text,
            inner: middle,
        });
        line.extend(after);
    }

    /// Gives up on an `/ActualText` span left open at the end of a text object
    /// or of the stream it opened in. Its glyphs stay as drawn.
    fn drop_open_span(&mut self) {
        if self.actual.take().is_some() {
            self.marked.iter_mut().for_each(|m| *m = false);
        }
    }

    fn break_line(&mut self) {
        if self.lines.last().is_some_and(|l| !l.is_empty()) {
            self.lines.push(Vec::new());
            // A span that opened before its first glyph moved to a new line
            // starts on that line.
            if let Some((_, line, at, ..)) = &mut self.actual {
                if *at == self.lines[*line].len() {
                    *line = self.lines.len() - 1;
                    *at = 0;
                }
            }
        }
        self.pen.end = None;
        self.held_gap = false;
    }

    /// A named entry in a resource category, such as a font, from the innermost
    /// resources that have it.
    fn resource(
        &self,
        resources: &[&'d Dictionary],
        category: &[u8],
        name: &[u8],
    ) -> Option<&'d Dictionary> {
        resources.iter().find_map(|r| {
            let entries = resolve(self.doc, r.get(category).ok()?)?.as_dict().ok()?;
            resolve(self.doc, entries.get(name).ok()?)?.as_dict().ok()
        })
    }

    /// A form XObject by its name in `resources`, decoded once per page.
    fn form(&mut self, resources: &[&'d Dictionary], name: &[u8]) -> Option<Rc<Form<'d>>> {
        let doc = self.doc;
        let stream = resources.iter().find_map(|r| {
            let entries = resolve(doc, r.get(b"XObject").ok()?)?.as_dict().ok()?;
            resolve(doc, entries.get(name).ok()?)?.as_stream().ok()
        })?;
        let key = std::ptr::from_ref(stream) as usize;
        self.forms
            .entry(key)
            .or_insert_with(|| decode_form(doc, stream).map(Rc::new))
            .clone()
    }

    fn page_font(&mut self, dict: &'d Dictionary) -> &PageFont {
        let key = std::ptr::from_ref(dict) as usize;
        let (doc, layout) = (self.doc, self.layout);
        let fonts = &mut *self.fonts;
        self.page_fonts.entry(key).or_insert_with(|| {
            let simple = dict
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|s| s != b"Type0");
            let index = fonts.index(doc, dict, layout);
            let named = fonts.is_named_legacy(index);
            let raw_codes = simple && named;
            let encoding = FontEncoding::of(doc, dict, fonts.cmap(doc, dict, index));
            PageFont {
                index,
                raw_codes,
                table: if raw_codes {
                    glyph_codes(doc, dict)
                } else if simple {
                    differences(doc, dict)
                } else {
                    None
                },
                encoding,
                cmap: if named {
                    fonts.cmap(doc, dict, index)
                } else {
                    None
                },
                unicode: if named {
                    None
                } else if simple {
                    Some(UnicodeReading::Simple(fonts.cmap(doc, dict, index)))
                } else {
                    Some(UnicodeReading::Composite(fonts.cmap(doc, dict, index)))
                },
                widths: fonts.widths(doc, dict),
            }
        })
    }

    fn show(&mut self, op: &Operation) {
        let Some(dict) = self.current else {
            self.lost += 1;
            return;
        };
        if self.pen.starts_line() {
            self.break_line();
        }
        let (index, widths) = {
            let font = self.page_font(dict);
            (font.index, Rc::clone(&font.widths))
        };
        for item in shown(op) {
            match item {
                Shown::Adjust(n) => {
                    if n < -200.0 {
                        if self.copying {
                            self.held_gap = true;
                        } else {
                            self.push(Piece::Space, index);
                        }
                    }
                    self.pen.advance(-n);
                }
                Shown::Bytes(bytes) => {
                    self.copying = self.overprints(index, bytes, widths.advance(bytes));
                    let held_gap = std::mem::take(&mut self.held_gap);
                    if self.copying {
                        self.pen.advance_string(&widths, bytes);
                        continue;
                    }
                    if self.pen.gap() || held_gap && !self.ends_with_space() {
                        self.push(Piece::Space, index);
                    }
                    let start = self.pen.along();
                    let font = self.page_font(dict);
                    let raw = font.raw(bytes);
                    let mapped = font.cmap.as_ref().map(|m| m.decode(bytes));
                    let unicode = font.unicode(bytes);
                    self.fonts.add_text(index, &raw, mapped.as_deref());
                    self.push(
                        Piece::Text {
                            font: index,
                            raw,
                            mapped,
                            unicode,
                        },
                        index,
                    );
                    self.pen.advance_string(&widths, bytes);
                    self.place(start);
                }
            }
        }
    }

    /// Whether `bytes` repeat a recent string in the same font, starting within a
    /// tenth of the font size of it: the copies some PDF makers draw, a little
    /// apart, to make text look bold. A copy may be a whole phrase drawn in many
    /// strings. A string with no `width` leaves the pen where it was, so outside a
    /// copy it is compared with the last string only.
    fn overprints(&mut self, font: usize, bytes: &[u8], width: f32) -> bool {
        let (x, y, em) = self.pen.page_point();
        let compared = if width > 0.0 || self.copying {
            RECENT
        } else {
            1
        };
        let repeat = self
            .recent
            .iter()
            .rev()
            .take(compared)
            .any(|(f, b, px, py)| {
                (x - px).abs().max((y - py).abs()) < 0.1 * em && *f == font && b == bytes
            });
        if !repeat && !bytes.is_empty() {
            if self.recent.len() == RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back((font, bytes.to_vec(), x, y));
        }
        repeat
    }

    fn ends_with_space(&self) -> bool {
        match self.lines.last().and_then(|l| l.last()) {
            Some(Piece::Text { raw, .. }) => raw.ends_with(' '),
            last => matches!(last, Some(Piece::Space)),
        }
    }

    /// Extends the line's place by the string that starts at `start` and ends at the
    /// pen.
    fn place(&mut self, start: f32) {
        let line = self.lines.len().saturating_sub(1);
        if self.places.len() <= line {
            self.places.resize(line + 1, None);
        }
        let (end, em) = (self.pen.along(), self.pen.page_point().2);
        let place = self.places[line].get_or_insert(Place {
            baseline: self.pen.baseline().1,
            start,
            cell: None,
            end: start,
            em,
        });
        if (start - place.end).abs() > CELL_GAP * em {
            place.cell = Some(start);
        }
        (place.end, place.em) = (end, em);
    }

    fn push(&mut self, piece: Piece, font: usize) {
        if matches!(piece, Piece::Space) {
            self.fonts.add_text(font, " ", Some(" "));
        }
        if let Some(line) = self.lines.last_mut() {
            line.push(piece);
        }
    }
}

/// A PDF text string: UTF-16BE or UTF-8 after a byte order mark, or else
/// PDFDocEncoding, read here as Latin-1.
fn text_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes(*p))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        bytes.iter().map(|&b| pdf_doc_char(b)).collect()
    }
}

/// A PDFDocEncoding byte (PDF 1.7, Annex D): Latin-1, apart from 0x18 to 0x1F and
/// 0x80 to 0xA0. Its undefined codes, 0x7F, 0x9F and 0xAD, read as U+FFFD.
fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{FFFD}', '€',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(b - 0x80)],
        0x7F | 0xAD => '\u{FFFD}',
        _ => char::from(b),
    }
}

fn decode_form<'d>(doc: &'d Document, stream: &'d Stream) -> Option<Form<'d>> {
    if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form".as_slice()) {
        return None;
    }
    let entry = |key: &[u8]| stream.dict.get(key).ok().and_then(|o| resolve(doc, o));
    let content = stream.decompressed_content_with_limit(LIMIT).ok()?;
    Some(Form {
        operations: Content::decode(&content).ok()?.operations,
        resources: entry(b"Resources").and_then(|o| o.as_dict().ok()),
        matrix: entry(b"Matrix")
            .and_then(|o| o.as_array().ok())
            .and_then(|a| Matrix::from_operands(a))
            .unwrap_or(Matrix::IDENTITY),
    })
}

enum Shown<'a> {
    Bytes(&'a [u8]),
    /// A `TJ` position adjustment, in thousandths of the font size; negative
    /// numbers move right.
    Adjust(f32),
}

fn shown(op: &Operation) -> Vec<Shown<'_>> {
    let mut items = Vec::new();
    for operand in &op.operands {
        match operand {
            Object::String(bytes, _) => items.push(Shown::Bytes(bytes)),
            Object::Array(array) => {
                for o in array {
                    match o {
                        Object::String(bytes, _) => items.push(Shown::Bytes(bytes)),
                        o => items.extend(o.as_float().ok().map(Shown::Adjust)),
                    }
                }
            }
            _ => {}
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_strings_read_in_each_encoding() {
        assert_eq!(text_string(b"\xFE\xFF\x0C\x95\x0C\xBE"), "ಕಾ");
        assert_eq!(text_string("\u{FEFF}ಕಾ".as_bytes()), "ಕಾ");
        assert_eq!(text_string(b"caf\xE9"), "café");
        assert_eq!(text_string(b"\x80 \x84 \x92 \xA0 \x18"), "• — ™ € ˘");
        assert_eq!(text_string(b"\x7F\x9F\xAD"), "\u{FFFD}\u{FFFD}\u{FFFD}");
    }
}
