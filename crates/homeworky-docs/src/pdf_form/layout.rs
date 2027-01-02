//! Reads where text, lines and pictures sit on a PDF page.
//!
//! This is a small content stream interpreter. It only needs to answer "what is printed where",
//! so it ignores clipping and colors other than light or dark fills. Every loop is bounded
//! because the page comes from an untrusted file.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};

use super::tables::{HELVETICA, HELVETICA_BOLD, TIMES, TIMES_BOLD, WIN_ANSI_HIGH};

/// Limits for one page. A page over them only gets answer pages.
const MAX_CONTENT_BYTES: usize = 4 * 1024 * 1024;
const MAX_FONT_BYTES: usize = 1024 * 1024;
const MAX_GLYPHS: usize = 60_000;
const MAX_SHAPES: usize = 4_000;
/// Limits for a whole document. Going over them ends the work.
const MAX_ALL_CONTENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_ALL_OPERATIONS: usize = 1_000_000;
const MAX_ALL_GLYPHS: usize = 600_000;
const MAX_ALL_SHAPES: usize = 40_000;
const MAX_TIME: Duration = Duration::from_secs(20);
/// Most character widths kept for one font.
const MAX_WIDTHS: usize = 200_000;
/// What loading one font or form object costs, counted in operations.
const LOAD_COST: usize = 200;
const MAX_FORM_DEPTH: usize = 5;
const MAX_STATE_DEPTH: usize = 256;
const MAX_PARENTS: usize = 64;

/// How much work is left for a whole document, so that many heavy pages cannot add up.
pub(super) struct Budget {
    bytes: usize,
    operations: usize,
    glyphs: usize,
    shapes: usize,
    until: Instant,
    spent: bool,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            bytes: MAX_ALL_CONTENT_BYTES,
            operations: MAX_ALL_OPERATIONS,
            glyphs: MAX_ALL_GLYPHS,
            shapes: MAX_ALL_SHAPES,
            until: Instant::now() + MAX_TIME,
            spent: false,
        }
    }

    /// Whether the document asked for more work than it may.
    pub(super) fn is_spent(&self) -> bool {
        self.spent || Instant::now() > self.until
    }

    fn take(&mut self, amount: usize, part: impl Fn(&mut Self) -> &mut usize) -> bool {
        match part(self).checked_sub(amount) {
            Some(left) => *part(self) = left,
            None => self.spent = true,
        }
        !self.spent
    }
}

/// An upright rectangle in page coordinates, with `x0 <= x1` and `y0 <= y1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) x0: f64,
    pub(super) y0: f64,
    pub(super) x1: f64,
    pub(super) y1: f64,
}

impl Rect {
    pub(super) fn new(xa: f64, ya: f64, xb: f64, yb: f64) -> Self {
        Self {
            x0: xa.min(xb),
            y0: ya.min(yb),
            x1: xa.max(xb),
            y1: ya.max(yb),
        }
    }

    pub(super) fn width(&self) -> f64 {
        self.x1 - self.x0
    }

    pub(super) fn height(&self) -> f64 {
        self.y1 - self.y0
    }

    pub(super) fn overlaps(&self, other: &Self) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    pub(super) fn intersection(&self, other: &Self) -> Self {
        let (x0, y0) = (self.x0.max(other.x0), self.y0.max(other.y0));
        Self {
            x0,
            y0,
            x1: self.x1.min(other.x1).max(x0),
            y1: self.y1.min(other.y1).max(y0),
        }
    }

    fn of_points(points: &[(f64, f64)]) -> Option<Self> {
        let (&(x, y), rest) = points.split_first()?;
        Some(
            rest.iter()
                .fold(Self::new(x, y, x, y), |r, &(px, py)| Self {
                    x0: r.x0.min(px),
                    y0: r.y0.min(py),
                    x1: r.x1.max(px),
                    y1: r.y1.max(py),
                }),
        )
    }
}

/// One printed character with its horizontal extent.
#[derive(Clone, Debug)]
pub(super) struct Cell {
    pub(super) text: String,
    pub(super) x0: f64,
    pub(super) x1: f64,
}

/// A run of characters on one baseline with no wide gap inside it.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) y: f64,
    pub(super) size: f64,
    pub(super) cells: Vec<Cell>,
}

impl Line {
    pub(super) fn x0(&self) -> f64 {
        self.cells.first().map_or(0.0, |c| c.x0)
    }

    pub(super) fn x1(&self) -> f64 {
        self.cells.last().map_or(0.0, |c| c.x1)
    }

    pub(super) fn rect(&self) -> Rect {
        Rect::new(
            self.x0(),
            self.y - self.size * 0.22,
            self.x1(),
            self.y + self.size * 0.75,
        )
    }
}

/// Everything placement needs to know about one page.
pub(super) struct PageLayout {
    /// The part of the page a reader sees.
    pub(super) visible: Rect,
    /// Upright text in reading order.
    pub(super) lines: Vec<Line>,
    /// Long thin horizontal lines, which are often answer blanks.
    pub(super) rules: Vec<Rect>,
    /// Empty outlined rectangles, which are often answer boxes.
    pub(super) boxes: Vec<Rect>,
    /// Areas that already hold something and must not be written over.
    pub(super) obstacles: Vec<Rect>,
    /// False when positions cannot be trusted, so nothing may be placed on the page itself.
    pub(super) reliable: bool,
    /// Saved graphics states the page leaves open, or closes too often when negative.
    pub(super) open_states: i32,
    /// How many more states the page closes than it opened at its worst point.
    pub(super) underflow: i32,
}

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a` applied first, then `b`.
fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

/// Follows references and returns the number at `obj`.
pub(super) fn number(doc: &Document, obj: &Object) -> Option<f64> {
    let (_, obj) = doc.dereference(obj).ok()?;
    let value = obj.as_float_f64().ok()?;
    value.is_finite().then_some(value)
}

/// Follows references and returns the dictionary at `obj`.
pub(super) fn dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Dictionary> {
    match doc.dereference(obj).ok()?.1 {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

/// Follows references and returns the array at `obj`.
pub(super) fn array<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a [Object]> {
    doc.dereference(obj)
        .ok()?
        .1
        .as_array()
        .ok()
        .map(Vec::as_slice)
}

/// Reads four numbers at `obj` as a rectangle.
pub(super) fn rect(doc: &Document, obj: &Object) -> Option<Rect> {
    let values: Vec<f64> = array(doc, obj)?
        .iter()
        .take(4)
        .filter_map(|o| number(doc, o))
        .collect();
    let [xa, ya, xb, yb] = values.try_into().ok()?;
    Some(Rect::new(xa, ya, xb, yb))
}

/// Finds a page attribute on the page or the nearest ancestor that sets it.
pub(super) fn inherited<'a>(
    doc: &'a Document,
    page_id: ObjectId,
    key: &[u8],
) -> Option<&'a Object> {
    let mut node = doc.get_dictionary(page_id).ok()?;
    for _ in 0..MAX_PARENTS {
        if let Ok(value) = node.get(key) {
            return doc.dereference(value).ok().map(|(_, o)| o);
        }
        node = dict(doc, node.get(b"Parent").ok()?)?;
    }
    None
}

/// The visible rectangle of a page: its crop box inside its media box.
pub(super) fn visible_rect(doc: &Document, page_id: ObjectId) -> Rect {
    let media = inherited(doc, page_id, b"MediaBox")
        .and_then(|o| rect(doc, o))
        .filter(|r| r.width() > 1.0 && r.height() > 1.0)
        .unwrap_or(Rect::new(0.0, 0.0, 612.0, 792.0));
    inherited(doc, page_id, b"CropBox")
        .and_then(|o| rect(doc, o))
        .map(|crop| crop.intersection(&media))
        .filter(|r| r.width() > 1.0 && r.height() > 1.0)
        .unwrap_or(media)
}

/// The page's rotation in degrees: 0, 90, 180 or 270.
pub(super) fn rotation(doc: &Document, page_id: ObjectId) -> i64 {
    inherited(doc, page_id, b"Rotate")
        .and_then(|o| o.as_i64().ok())
        .map_or(0, |r| r.rem_euclid(360))
}

struct Font<'a> {
    encoding: Option<Encoding<'a>>,
    two_byte: bool,
    known: bool,
    unit: f64,
    first: usize,
    widths: Vec<f64>,
    cid_widths: HashMap<usize, f64>,
    missing: Option<f64>,
    fallback: &'static [u16; 95],
    fixed_pitch: bool,
    cache: HashMap<usize, (String, f64)>,
}

impl<'a> Font<'a> {
    fn load(doc: &'a Document, font: &'a Dictionary) -> Self {
        let name_of = |d: &Dictionary, key: &[u8]| {
            d.get_deref(key, doc)
                .and_then(Object::as_name)
                .map_or_default(|n| String::from_utf8_lossy(n).into_owned())
        };
        let subtype = name_of(font, b"Subtype");
        let base = name_of(font, b"BaseFont").to_ascii_lowercase();
        let bold = base.contains("bold");
        let serif = base.contains("times") || base.contains("serif") || base.contains("roman");
        let mut out = Self {
            encoding: font.get_font_encoding_with_limit(doc, MAX_FONT_BYTES).ok(),
            two_byte: subtype == "Type0",
            known: true,
            unit: 0.001,
            first: 0,
            widths: Vec::new(),
            cid_widths: HashMap::new(),
            missing: None,
            fallback: match (serif, bold) {
                (true, true) => &TIMES_BOLD,
                (true, false) => &TIMES,
                (false, true) => &HELVETICA_BOLD,
                (false, false) => &HELVETICA,
            },
            fixed_pitch: base.contains("courier") || base.contains("mono"),
            cache: HashMap::new(),
        };
        if out.two_byte {
            out.known = name_of(font, b"Encoding") == "Identity-H";
            out.load_cid_widths(doc, font);
            return out;
        }
        if subtype == "Type3" {
            out.unit = font
                .get(b"FontMatrix")
                .ok()
                .and_then(|m| array(doc, m))
                .and_then(|m| m.first())
                .and_then(|n| number(doc, n))
                .unwrap_or(0.001);
        }
        out.first = font
            .get_deref(b"FirstChar", doc)
            .and_then(Object::as_i64)
            .ok()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);
        out.widths = font
            .get(b"Widths")
            .ok()
            .and_then(|w| array(doc, w))
            .map_or_default(|w| {
                w.iter()
                    .take(256)
                    .map(|n| number(doc, n).unwrap_or(0.0))
                    .collect()
            });
        out.missing = font
            .get(b"FontDescriptor")
            .ok()
            .and_then(|d| dict(doc, d))
            .and_then(|d| d.get(b"MissingWidth").ok())
            .and_then(|n| number(doc, n));
        out
    }

    fn load_cid_widths(&mut self, doc: &Document, font: &Dictionary) {
        let Some(descendant) = font
            .get(b"DescendantFonts")
            .ok()
            .and_then(|d| array(doc, d))
            .and_then(|d| d.first())
            .and_then(|d| dict(doc, d))
        else {
            self.known = false;
            return;
        };
        self.missing = Some(
            descendant
                .get(b"DW")
                .ok()
                .and_then(|n| number(doc, n))
                .unwrap_or(1000.0),
        );
        let Some(entries) = descendant.get(b"W").ok().and_then(|w| array(doc, w)) else {
            return;
        };
        let cid = |o: &Object| {
            doc.dereference(o)
                .ok()
                .and_then(|(_, o)| o.as_i64().ok())
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n <= 0xFFFF)
        };
        let mut i = 0;
        let mut left = MAX_WIDTHS;
        while i + 1 < entries.len() {
            let Some(start) = cid(&entries[i]) else { break };
            let list = array(doc, &entries[i + 1]);
            let count = match (list, cid(&entries[i + 1])) {
                (Some(list), _) => list.len(),
                (None, Some(end)) => (end + 1).saturating_sub(start),
                (None, None) => break,
            };
            // A few entries can ask for millions of widths.
            let Some(rest) = left.checked_sub(count.max(1)) else {
                self.known = false;
                return;
            };
            left = rest;
            if let Some(list) = list {
                for (k, w) in list.iter().enumerate() {
                    self.cid_widths
                        .insert(start + k, number(doc, w).unwrap_or(0.0));
                }
                i += 2;
            } else {
                let Some(w) = entries.get(i + 2).and_then(|o| number(doc, o)) else {
                    break;
                };
                for code in start..start + count {
                    self.cid_widths.insert(code, w);
                }
                i += 3;
            }
        }
    }

    fn standard_width(&self, text: &str) -> f64 {
        if self.fixed_pitch {
            return 600.0;
        }
        let Some(ch) = text.chars().next() else {
            return 0.0;
        };
        let code = usize::try_from(u32::from(ch)).unwrap_or(0);
        let units = if (32..127).contains(&code) {
            self.fallback[code - 32]
        } else if (0xA0..=0xFF).contains(&code) {
            WIN_ANSI_HIGH[code - 128]
        } else {
            556
        };
        f64::from(units)
    }

    /// The text and the advance, for a font size of 1, of one character code.
    fn glyph(&mut self, code: &[u8]) -> (String, f64) {
        let key = code.iter().fold(0, |acc, b| acc * 256 + usize::from(*b));
        if let Some(hit) = self.cache.get(&key) {
            return hit.clone();
        }
        let text = self
            .encoding
            .as_ref()
            .and_then(|e| e.bytes_to_string(code).ok())
            .unwrap_or_default();
        let units = if self.two_byte {
            self.cid_widths.get(&key).copied().or(self.missing)
        } else {
            key.checked_sub(self.first)
                .and_then(|i| self.widths.get(i).copied())
                .or(if self.widths.is_empty() {
                    None
                } else {
                    self.missing.or(Some(0.0))
                })
        }
        .unwrap_or_else(|| self.standard_width(&text));
        let entry = (text, units * self.unit);
        self.cache.insert(key, entry.clone());
        entry
    }
}

#[derive(Clone)]
struct State {
    ctm: Matrix,
    font: Option<usize>,
    size: f64,
    char_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    light_fill: bool,
}

struct Glyph {
    text: String,
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
}

struct Interpreter<'a, 'b> {
    doc: &'a Document,
    budget: &'b mut Budget,
    visible: Rect,
    fonts: Vec<Font<'a>>,
    font_ids: HashMap<*const Dictionary, usize>,
    glyphs: Vec<Glyph>,
    rules: Vec<Rect>,
    boxes: Vec<Rect>,
    obstacles: Vec<Rect>,
    reliable: bool,
    open_states: i32,
    underflow: i32,
}

/// Reads the layout of one page. Returns `None` when its content cannot be read at all.
pub(super) fn read_page(
    doc: &Document,
    page_id: ObjectId,
    budget: &mut Budget,
) -> Option<PageLayout> {
    let visible = visible_rect(doc, page_id);
    let content = doc
        .get_page_content_with_limit(page_id, MAX_CONTENT_BYTES)
        .ok()?;
    let resources = inherited(doc, page_id, b"Resources").and_then(|o| o.as_dict().ok());
    let mut run = Interpreter {
        doc,
        budget,
        visible,
        fonts: Vec::new(),
        font_ids: HashMap::new(),
        glyphs: Vec::new(),
        rules: Vec::new(),
        boxes: Vec::new(),
        obstacles: Vec::new(),
        reliable: rotation(doc, page_id) == 0,
        open_states: 0,
        underflow: 0,
    };
    run.content(&content, resources, IDENTITY, 0);
    run.annotations(page_id);
    let (glyphs, shapes) = (run.glyphs.len(), run.obstacles.len() + run.rules.len());
    let fits =
        run.budget.take(glyphs, |b| &mut b.glyphs) && run.budget.take(shapes, |b| &mut b.shapes);
    fits.then(|| run.finish())
}

impl<'a> Interpreter<'a, '_> {
    #[allow(clippy::too_many_lines)]
    fn content(
        &mut self,
        bytes: &[u8],
        resources: Option<&'a Dictionary>,
        ctm: Matrix,
        depth: usize,
    ) {
        if self.budget.is_spent() || !self.budget.take(bytes.len(), |b| &mut b.bytes) {
            return;
        }
        let Ok(content) = Content::decode(bytes) else {
            self.reliable = false;
            return;
        };
        let mut st = State {
            ctm,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            light_fill: false,
        };
        let mut stack: Vec<State> = Vec::new();
        let (mut tm, mut tlm) = (IDENTITY, IDENTITY);
        let mut path = Path::default();
        if !self
            .budget
            .take(content.operations.len(), |b| &mut b.operations)
        {
            return;
        }
        for (step, op) in content.operations.iter().enumerate() {
            // An unreliable page only gets answer pages, so the rest of it does not matter.
            if !self.reliable || self.budget.spent || (step % 256 == 0 && self.budget.is_spent()) {
                return;
            }
            if self.glyphs.len() > MAX_GLYPHS
                || self.obstacles.len() + self.rules.len() > MAX_SHAPES
            {
                self.reliable = false;
                return;
            }
            let operands: Vec<f64> = op
                .operands
                .iter()
                .filter_map(|o| number(self.doc, o))
                .collect();
            match (op.operator.as_str(), operands.as_slice()) {
                ("q", _) => {
                    if stack.len() >= MAX_STATE_DEPTH {
                        self.reliable = false;
                        return;
                    }
                    stack.push(st.clone());
                }
                ("Q", _) => {
                    if let Some(previous) = stack.pop() {
                        st = previous;
                    } else if depth == 0 {
                        self.underflow += 1;
                    }
                }
                ("cm", values) => {
                    if let Ok(matrix) = Matrix::try_from(values) {
                        st.ctm = multiply(&matrix, &st.ctm);
                    }
                }
                ("BT", _) => (tm, tlm) = (IDENTITY, IDENTITY),
                ("Tf", _) => {
                    st.size = operands.last().copied().unwrap_or(0.0);
                    let name = op.operands.first().and_then(|o| o.as_name().ok());
                    st.font = name.and_then(|name| self.font(resources, name));
                }
                ("Tc", &[v]) => st.char_space = v,
                ("Tw", &[v]) => st.word_space = v,
                ("Tz", &[v]) => st.scale = v / 100.0,
                ("TL", &[v]) => st.leading = v,
                ("Ts", &[v]) => st.rise = v,
                ("Tm", values) => {
                    if let Ok(matrix) = Matrix::try_from(values) {
                        (tm, tlm) = (matrix, matrix);
                    }
                }
                ("Td", &[x, y]) => next_line(&mut tm, &mut tlm, x, y),
                ("TD", &[x, y]) => {
                    st.leading = -y;
                    next_line(&mut tm, &mut tlm, x, y);
                }
                ("T*", _) => next_line(&mut tm, &mut tlm, 0.0, -st.leading),
                ("Tj" | "TJ", _) => self.show(op, &st, &mut tm),
                ("'" | "\"", _) => {
                    if let &[word, ch] = operands.as_slice() {
                        (st.word_space, st.char_space) = (word, ch);
                    }
                    next_line(&mut tm, &mut tlm, 0.0, -st.leading);
                    self.show(op, &st, &mut tm);
                }
                ("g" | "rg" | "k" | "sc" | "scn", values) => st.light_fill = is_light(values),
                ("cs", _) => st.light_fill = false,
                ("m", &[x, y]) => path.start(apply(&st.ctm, x, y)),
                ("l", &[x, y]) => path.line(apply(&st.ctm, x, y)),
                ("c" | "v" | "y", values) => {
                    for point in values.as_chunks::<2>().0 {
                        path.curve(apply(&st.ctm, point[0], point[1]));
                    }
                }
                ("h", _) => path.close(),
                ("re", &[x, y, width, height]) => {
                    path.start(apply(&st.ctm, x, y));
                    path.line(apply(&st.ctm, x + width, y));
                    path.line(apply(&st.ctm, x + width, y + height));
                    path.line(apply(&st.ctm, x, y + height));
                    path.close();
                }
                ("S", _) => self.paint(&mut path, false, st.light_fill),
                ("s", _) => {
                    path.close();
                    self.paint(&mut path, false, st.light_fill);
                }
                ("f" | "F" | "f*" | "B" | "B*" | "b" | "b*", _) => {
                    self.paint(&mut path, true, st.light_fill);
                }
                ("n", _) => path = Path::default(),
                ("sh", _) => self.obstacles.push(self.visible),
                ("BI", _) => self.picture(&st.ctm),
                ("Do", _) => {
                    if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
                        self.external(resources, name, &st.ctm, depth);
                    }
                }
                _ => {}
            }
        }
        if depth == 0 {
            self.open_states = i32::try_from(stack.len()).unwrap_or(0) - self.underflow;
        }
    }

    fn font(&mut self, resources: Option<&'a Dictionary>, name: &[u8]) -> Option<usize> {
        let fonts = dict(self.doc, resources?.get(b"Font").ok()?)?;
        let font = dict(self.doc, fonts.get(name).ok()?)?;
        let key = std::ptr::from_ref(font);
        if let Some(index) = self.font_ids.get(&key) {
            return Some(*index);
        }
        if self.budget.is_spent() {
            return None;
        }
        let loaded = Font::load(self.doc, font);
        let cost = LOAD_COST + loaded.cid_widths.len() / 10;
        self.budget.take(cost, |b| &mut b.operations);
        self.fonts.push(loaded);
        self.font_ids.insert(key, self.fonts.len() - 1);
        Some(self.fonts.len() - 1)
    }

    fn external(
        &mut self,
        resources: Option<&'a Dictionary>,
        name: &[u8],
        ctm: &Matrix,
        depth: usize,
    ) {
        let doc = self.doc;
        let Some(stream) = resources
            .and_then(|r| r.get(b"XObject").ok())
            .and_then(|x| dict(doc, x))
            .and_then(|x| x.get(name).ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok())
        else {
            return;
        };
        if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form".as_slice()) {
            self.picture(ctm);
            return;
        }
        if depth >= MAX_FORM_DEPTH {
            self.reliable = false;
            return;
        }
        // Unpacking is the slow part, so it is paid for before it is done.
        if self.budget.is_spent() || !self.budget.take(LOAD_COST, |b| &mut b.operations) {
            return;
        }
        let Ok(bytes) = stream.get_plain_content_with_limit(MAX_CONTENT_BYTES) else {
            self.reliable = false;
            return;
        };
        let matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .and_then(|m| array(doc, m))
            .map(|m| m.iter().filter_map(|n| number(doc, n)).collect::<Vec<_>>())
            .and_then(|m| Matrix::try_from(m).ok())
            .unwrap_or(IDENTITY);
        let own = stream
            .dict
            .get(b"Resources")
            .ok()
            .and_then(|r| dict(doc, r))
            .or(resources);
        self.content(&bytes, own, multiply(&matrix, ctm), depth + 1);
    }

    fn picture(&mut self, ctm: &Matrix) {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        self.obstacles
            .extend(Rect::of_points(&corners.map(|(x, y)| apply(ctm, x, y))));
    }

    fn show(&mut self, op: &Operation, st: &State, tm: &mut Matrix) {
        let Some(font_index) = st.font else {
            self.reliable = false;
            return;
        };
        let items: Vec<&Object> = op
            .operands
            .iter()
            .flat_map(|o| match o {
                Object::Array(items) => items.iter().collect(),
                other => vec![other],
            })
            .collect();
        for item in items {
            if let Object::String(bytes, _) = item {
                self.show_bytes(bytes, font_index, st, tm);
            } else if op.operator == "TJ"
                && let Some(shift) = number(self.doc, item)
            {
                let tx = -shift / 1000.0 * st.size * st.scale;
                *tm = multiply(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], tm);
            }
        }
    }

    fn show_bytes(&mut self, bytes: &[u8], font_index: usize, st: &State, tm: &mut Matrix) {
        let font = &mut self.fonts[font_index];
        self.reliable &= font.known;
        for code in bytes.chunks(if font.two_byte { 2 } else { 1 }) {
            let (text, advance) = font.glyph(code);
            let word = if code == b" " { st.word_space } else { 0.0 };
            let inked = advance * st.size * st.scale;
            let total = inked + (st.char_space + word) * st.scale;
            let at = multiply(&[1.0, 0.0, 0.0, 1.0, 0.0, st.rise], tm);
            let at = multiply(&at, &st.ctm);
            let (x0, y0) = apply(&at, 0.0, 0.0);
            let (x1, y1) = apply(&at, inked, 0.0);
            let (xt, yt) = apply(&at, 0.0, st.size);
            let upright =
                (y1 - y0).abs() < 0.01 && x1 >= x0 && yt > y0 && (xt - x0).abs() < yt - y0;
            if upright {
                self.glyphs.push(Glyph {
                    text,
                    x0,
                    x1,
                    y: y0,
                    size: yt - y0,
                });
            } else if !text.trim().is_empty() {
                let (xc, yc) = apply(&at, inked, st.size);
                self.obstacles
                    .extend(Rect::of_points(&[(x0, y0), (x1, y1), (xt, yt), (xc, yc)]));
            }
            *tm = multiply(&[1.0, 0.0, 0.0, 1.0, total, 0.0], tm);
        }
    }

    fn paint(&mut self, path: &mut Path, filled: bool, light: bool) {
        for shape in std::mem::take(path).shapes {
            let Some(bounds) = Rect::of_points(&shape.points) else {
                continue;
            };
            if bounds.height() <= 2.0 && bounds.width() >= 20.0 && !(filled && light) {
                self.rules.push(bounds);
                continue;
            }
            if filled && light && !shape.curved && shape.is_rectangle() {
                // A white or pale panel sits behind the text, so it blocks nothing.
                continue;
            }
            if !filled && !shape.curved && shape.is_rectangle() && bounds.width() > 2.0 {
                self.boxes.push(bounds);
                let Rect { x0, y0, x1, y1 } = bounds;
                self.obstacles.extend([
                    Rect::new(x0, y0 - 0.5, x1, y0 + 0.5),
                    Rect::new(x0, y1 - 0.5, x1, y1 + 0.5),
                    Rect::new(x0 - 0.5, y0, x0 + 0.5, y1),
                    Rect::new(x1 - 0.5, y0, x1 + 0.5, y1),
                ]);
                continue;
            }
            self.obstacles.push(bounds);
        }
    }

    fn annotations(&mut self, page_id: ObjectId) {
        for note in self.doc.get_page_annotations(page_id).unwrap_or_default() {
            let kind = note.get(b"Subtype").and_then(Object::as_name).ok();
            if kind != Some(b"Link".as_slice())
                && kind != Some(b"Popup".as_slice())
                && let Some(area) = note.get(b"Rect").ok().and_then(|r| rect(self.doc, r))
            {
                self.obstacles.push(area);
            }
        }
    }

    fn finish(mut self) -> PageLayout {
        let visible = self.visible;
        self.glyphs.retain(|g| {
            g.size > 0.5
                && g.x1 > visible.x0
                && g.x0 < visible.x1
                && g.y > visible.y0
                && g.y < visible.y1
        });
        PageLayout {
            visible,
            lines: build_lines(self.glyphs),
            rules: self.rules,
            boxes: self.boxes,
            obstacles: self.obstacles,
            reliable: self.reliable,
            open_states: self.open_states,
            underflow: self.underflow,
        }
    }
}

/// Whether a fill color, as gray, RGB or CMYK values, is white or pale.
fn is_light(color: &[f64]) -> bool {
    match color {
        [gray] => *gray > 0.8,
        [_, _, _] => color.iter().all(|part| *part > 0.7),
        [_, _, _, _] => color.iter().all(|ink| *ink < 0.3),
        _ => false,
    }
}

fn next_line(tm: &mut Matrix, tlm: &mut Matrix, x: f64, y: f64) {
    *tlm = multiply(&[1.0, 0.0, 0.0, 1.0, x, y], tlm);
    *tm = *tlm;
}

#[derive(Default)]
struct Shape {
    points: Vec<(f64, f64)>,
    curved: bool,
}

impl Shape {
    fn is_rectangle(&self) -> bool {
        let Some(bounds) = Rect::of_points(&self.points) else {
            return false;
        };
        self.points.len() >= 4
            && self.points.iter().all(|&(x, y)| {
                ((x - bounds.x0).abs() < 0.5 || (x - bounds.x1).abs() < 0.5)
                    && ((y - bounds.y0).abs() < 0.5 || (y - bounds.y1).abs() < 0.5)
            })
    }
}

#[derive(Default)]
struct Path {
    shapes: Vec<Shape>,
}

impl Path {
    fn start(&mut self, point: (f64, f64)) {
        self.shapes.push(Shape {
            points: vec![point],
            curved: false,
        });
    }

    fn line(&mut self, point: (f64, f64)) {
        if let Some(shape) = self.shapes.last_mut() {
            shape.points.push(point);
        }
    }

    fn curve(&mut self, point: (f64, f64)) {
        if let Some(shape) = self.shapes.last_mut() {
            shape.points.push(point);
            shape.curved = true;
        }
    }

    fn close(&mut self) {
        if let Some(shape) = self.shapes.last_mut()
            && let Some(first) = shape.points.first().copied()
        {
            shape.points.push(first);
        }
    }
}

/// Joins characters into lines, top to bottom and left to right, splitting at wide gaps.
fn build_lines(mut glyphs: Vec<Glyph>) -> Vec<Line> {
    glyphs.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x0.total_cmp(&b.x0)));
    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for glyph in glyphs {
        match rows.last_mut() {
            Some(row) if (row[0].y - glyph.y).abs() <= row[0].size.min(glyph.size) * 0.3 => {
                row.push(glyph);
            }
            _ => rows.push(vec![glyph]),
        }
    }
    let mut lines = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut line: Option<Line> = None;
        for glyph in row {
            let gap = line.as_ref().map_or(0.0, |l| glyph.x0 - l.x1());
            let blank = glyph.text.trim().is_empty();
            if gap > glyph.size * 2.0 {
                lines.extend(line.take());
            }
            if let Some(open) = line.as_mut() {
                let spaced = open.cells.last().is_some_and(|c| c.text.ends_with(' '));
                if gap > glyph.size * 0.18 && !spaced && !blank {
                    let x0 = open.x1();
                    open.cells.push(Cell {
                        text: " ".into(),
                        x0,
                        x1: glyph.x0,
                    });
                }
                open.size = open.size.max(glyph.size);
            } else if blank {
                continue;
            }
            let text = if blank { " ".into() } else { glyph.text };
            line.get_or_insert_with(|| Line {
                y: glyph.y,
                size: glyph.size,
                cells: Vec::new(),
            })
            .cells
            .push(Cell {
                text,
                x0: glyph.x0,
                x1: glyph.x1,
            });
        }
        lines.extend(line);
    }
    for line in &mut lines {
        while line.cells.len() > 1 && line.cells.last().is_some_and(|c| c.text == " ") {
            line.cells.pop();
        }
    }
    lines
}
