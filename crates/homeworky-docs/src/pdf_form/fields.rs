//! Finds the fields of a fillable PDF and writes values with real appearance streams.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream, decode_text_string, dictionary, text_string,
};

use super::layout::{Rect, array, dict, number, rect, visible_rect};
use super::pen::{self, PenFonts};
use crate::FormField;

const MAX_FIELDS: usize = 4_000;
const MAX_DEPTH: usize = 32;
const MAX_OPTIONS: usize = 1_000;
const MAX_NAME_CHARS: usize = 1_000;
const MAX_VALUE_CHARS: usize = 20_000;
/// Most text all fields together may hold.
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Smallest text size used to make an answer fit its box.
pub(super) const MIN_TEXT_SIZE: f64 = 7.0;
const DEFAULT_TEXT_SIZE: f64 = 12.0;

/// Annotation flags of boxes that a reader never sees.
const HIDDEN: i64 = 1 << 1;
const NO_VIEW: i64 = 1 << 5;

const READ_ONLY: i64 = 1;
const MULTILINE: i64 = 1 << 12;
const PASSWORD: i64 = 1 << 13;
const RADIO: i64 = 1 << 15;
const PUSH_BUTTON: i64 = 1 << 16;
const COMBO: i64 = 1 << 17;
const EDITABLE: i64 = 1 << 18;
const FILE_SELECT: i64 = 1 << 20;
const MULTI_SELECT: i64 = 1 << 21;
const COMB: i64 = 1 << 24;

/// What kind of answer a field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    /// One box that is either checked or not.
    Checkbox,
    /// Several buttons of which one can be chosen.
    Radio,
    /// A drop-down or list.
    Choice,
    Signature,
    /// A button, a password box or another field that takes no homework answer.
    Other,
}

/// One visible box of a field.
#[derive(Clone, Debug)]
pub(super) struct Widget {
    pub(super) id: ObjectId,
    /// Index of the page that shows it. `None` when no page does.
    pub(super) page: Option<usize>,
    pub(super) rect: Rect,
    /// Name of the "on" appearance of a checkbox or radio button.
    on_state: Option<Vec<u8>>,
    has_appearance: bool,
}

impl Widget {
    /// The button's own name for "on", when it says something.
    pub(super) fn state_text(&self) -> Option<String> {
        self.on_state
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).into_owned())
    }
}

/// One form field with its inherited attributes resolved.
#[derive(Clone, Debug)]
pub(super) struct Field {
    pub(super) id: ObjectId,
    /// Full name with parent names, such as `page1.q3`.
    pub(super) name: String,
    /// Description shown by PDF viewers (`/TU`).
    pub(super) tooltip: String,
    pub(super) kind: Kind,
    flags: i64,
    pub(super) widgets: Vec<Widget>,
    pub(super) value: String,
    default_value: String,
    appearance: String,
    align: i64,
    max_len: Option<usize>,
    /// Stored value and visible text of each choice.
    pub(super) options: Vec<(String, String)>,
}

impl Field {
    pub(super) fn read_only(&self) -> bool {
        self.flags & READ_ONLY != 0
    }

    pub(super) fn multiline(&self) -> bool {
        self.flags & MULTILINE != 0
    }

    pub(super) fn accepts_any_text(&self) -> bool {
        self.kind == Kind::Choice && self.flags & COMBO != 0 && self.flags & EDITABLE != 0
    }

    pub(super) fn multi_select(&self) -> bool {
        self.kind == Kind::Choice && self.flags & MULTI_SELECT != 0
    }

    /// Whether someone already filled this field in.
    pub(super) fn already_answered(&self) -> bool {
        let value = self.value.trim();
        match self.kind {
            Kind::Text => !value.is_empty() && value != self.default_value.trim(),
            Kind::Checkbox | Kind::Radio => {
                !value.is_empty() && value != "Off" && value != self.default_value.trim()
            }
            Kind::Choice => {
                let shown = self
                    .options
                    .iter()
                    .find(|(stored, _)| *stored == self.value);
                let shown = shown.map_or(value, |(_, shown)| shown.trim());
                let lower = shown.to_lowercase();
                let prompt = ["choose", "select", "pick"]
                    .iter()
                    .any(|w| lower.starts_with(w))
                    || !shown.chars().any(char::is_alphanumeric);
                !prompt && value != self.default_value.trim()
            }
            _ => false,
        }
    }
}

/// The first `limit` characters of a text. Boxes inherit the texts of their parents, so a long
/// one would be copied thousands of times.
fn short(mut text: String, limit: usize) -> String {
    if let Some((end, _)) = text.char_indices().nth(limit) {
        text.truncate(end);
    }
    text
}

/// Everything known about a document's form.
#[derive(Default)]
pub(super) struct Form {
    pub(super) fields: Vec<Field>,
    pub(super) xfa: bool,
    pub(super) signed: bool,
    pub(super) too_many: bool,
}

#[derive(Clone, Default)]
struct Inherited {
    name: String,
    tooltip: String,
    field_type: Vec<u8>,
    flags: i64,
    value: String,
    default_value: String,
    appearance: String,
    align: i64,
    max_len: Option<usize>,
    options: Vec<(String, String)>,
}

/// The text of a PDF string or name object.
fn text_of(doc: &Document, obj: &Object) -> Option<String> {
    match doc.dereference(obj).ok()?.1 {
        Object::Name(name) => Some(String::from_utf8_lossy(name).into_owned()),
        Object::Stream(s) => {
            let bytes = s.get_plain_content_with_limit(1024 * 1024).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        obj @ Object::String(bytes, _) => Some(
            decode_text_string(obj).unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned()),
        ),
        // Several chosen rows of a list.
        Object::Array(items) => Some(
            items
                .iter()
                .take(MAX_OPTIONS)
                .filter_map(|item| match item {
                    Object::Array(_) => None,
                    item => text_of(doc, item),
                })
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    }
}

fn read_options(doc: &Document, obj: &Object) -> Vec<(String, String)> {
    let Some(items) = array(doc, obj) else {
        return Vec::new();
    };
    items
        .iter()
        .take(MAX_OPTIONS)
        .map(|item| {
            if let Some([export, shown, ..]) = array(doc, item) {
                let export = text_of(doc, export).unwrap_or_default();
                let shown = text_of(doc, shown).unwrap_or_else(|| export.clone());
                (export, shown)
            } else {
                let text = text_of(doc, item).unwrap_or_default();
                (text.clone(), text)
            }
        })
        .collect()
}

impl Inherited {
    /// Applies the attributes `node` sets itself on top of its parent's.
    fn extend(&self, doc: &Document, node: &Dictionary) -> Self {
        let mut out = self.clone();
        let text = |key: &[u8]| node.get(key).ok().and_then(|o| text_of(doc, o));
        let integer = |key: &[u8]| node.get_deref(key, doc).and_then(Object::as_i64).ok();
        if let Some(part) = text(b"T") {
            if !out.name.is_empty() {
                out.name.push('.');
            }
            out.name.push_str(part.trim());
            out.name = short(out.name, MAX_NAME_CHARS);
        }
        if let Some(t) = text(b"TU") {
            out.tooltip = short(t, MAX_NAME_CHARS);
        }
        if let Some(t) = text(b"FT") {
            out.field_type = short(t, 8).into_bytes();
        }
        if let Some(v) = text(b"V") {
            out.value = short(v, MAX_VALUE_CHARS);
        }
        if let Some(v) = text(b"DV") {
            out.default_value = short(v, MAX_VALUE_CHARS);
        }
        if let Some(v) = text(b"DA") {
            out.appearance = short(v, MAX_NAME_CHARS);
        }
        out.flags = integer(b"Ff").unwrap_or(out.flags);
        out.align = integer(b"Q").unwrap_or(out.align);
        out.max_len = integer(b"MaxLen")
            .and_then(|n| usize::try_from(n).ok())
            .or(out.max_len);
        if let Ok(opt) = node.get(b"Opt") {
            out.options = read_options(doc, opt);
        }
        out
    }

    fn kind(&self, widgets: &[Widget]) -> Kind {
        match self.field_type.as_slice() {
            b"Tx" if self.flags & (PASSWORD | FILE_SELECT) == 0 => Kind::Text,
            b"Ch" => Kind::Choice,
            b"Sig" => Kind::Signature,
            b"Btn" if self.flags & PUSH_BUTTON != 0 => Kind::Other,
            b"Btn" => {
                let states: HashSet<_> = widgets.iter().map(|w| &w.on_state).collect();
                if self.flags & RADIO != 0 || states.len() > 1 {
                    Kind::Radio
                } else {
                    Kind::Checkbox
                }
            }
            _ => Kind::Other,
        }
    }
}

struct Walker<'a> {
    doc: &'a Document,
    /// The page that lists each annotation, with the part of it that is visible.
    annotation_pages: BTreeMap<ObjectId, (usize, Rect)>,
    visited: HashSet<ObjectId>,
    /// Size of the texts of all fields so far.
    text_bytes: usize,
    form: Form,
}

/// Reads the form of `doc`, if it has one.
pub(super) fn read_form(doc: &Document, page_ids: &[ObjectId]) -> Form {
    let mut walker = Walker {
        doc,
        annotation_pages: BTreeMap::new(),
        visited: HashSet::new(),
        text_bytes: 0,
        form: Form::default(),
    };
    let Ok(catalog) = doc.catalog() else {
        return walker.form;
    };
    // A document-level permission signature covers the whole file.
    walker.form.signed = catalog
        .get(b"Perms")
        .ok()
        .and_then(|p| dict(doc, p))
        .is_some_and(|p| !p.is_empty());
    let Some(acro) = catalog.get(b"AcroForm").ok().and_then(|a| dict(doc, a)) else {
        return walker.form;
    };
    walker.form.xfa = acro.get_deref(b"XFA", doc).is_ok_and(|x| !x.is_null());
    for (index, page) in page_ids.iter().enumerate() {
        let annots = doc
            .get_dictionary(*page)
            .ok()
            .and_then(|p| p.get(b"Annots").ok())
            .and_then(|a| array(doc, a))
            .unwrap_or_default();
        let visible = visible_rect(doc, *page);
        for id in annots.iter().filter_map(|a| a.as_reference().ok()) {
            walker.annotation_pages.insert(id, (index, visible));
        }
    }
    let root = Inherited::default().extend(
        doc,
        &acro
            .iter()
            .filter(|(k, _)| matches!(k.as_slice(), b"DA" | b"Q"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    );
    for id in acro
        .get(b"Fields")
        .ok()
        .and_then(|f| array(doc, f))
        .unwrap_or_default()
        .iter()
        .filter_map(|f| f.as_reference().ok())
    {
        walker.visit(id, &root, 0);
    }
    // Some programs put a box on the page but forget to list it in the form.
    let strays: Vec<ObjectId> = walker.annotation_pages.keys().copied().collect();
    for id in strays {
        let is_field = doc.get_dictionary(id).is_ok_and(|d| {
            d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Widget".as_slice())
                && d.has(b"T")
                && d.has(b"FT")
                && !d.has(b"Parent")
        });
        if is_field {
            walker.visit(id, &root, 0);
        }
    }
    walker.form
}

impl Walker<'_> {
    fn visit(&mut self, id: ObjectId, parent: &Inherited, depth: usize) {
        if self.form.too_many {
            return;
        }
        if depth > MAX_DEPTH || self.form.fields.len() >= MAX_FIELDS {
            self.form.too_many = true;
            return;
        }
        if !self.visited.insert(id) {
            return;
        }
        let Ok(node) = self.doc.get_dictionary(id) else {
            return;
        };
        let own = parent.extend(self.doc, node);
        let kids: Vec<ObjectId> = node
            .get(b"Kids")
            .ok()
            .and_then(|k| array(self.doc, k))
            .unwrap_or_default()
            .iter()
            .filter_map(|k| k.as_reference().ok())
            .collect();
        let (children, boxes): (Vec<ObjectId>, Vec<ObjectId>) = kids
            .into_iter()
            .partition(|k| self.doc.get_dictionary(*k).is_ok_and(|d| d.has(b"T")));
        for child in &children {
            self.visit(*child, &own, depth + 1);
        }
        if !children.is_empty() {
            return;
        }
        let boxes = if boxes.is_empty() { vec![id] } else { boxes };
        let widgets: Vec<Widget> = boxes
            .into_iter()
            .take(MAX_FIELDS)
            .filter_map(|w| self.widget(w))
            .collect();
        let options: usize = own.options.iter().map(|(a, b)| a.len() + b.len()).sum();
        self.text_bytes += own.name.len() + own.tooltip.len() + own.value.len() + options;
        if self.text_bytes > MAX_TEXT_BYTES {
            self.form.too_many = true;
            return;
        }
        let kind = own.kind(&widgets);
        if kind == Kind::Signature {
            self.form.signed |= node.get_deref(b"V", self.doc).is_ok_and(|v| !v.is_null());
        }
        self.form.fields.push(Field {
            id,
            kind,
            name: if own.name.is_empty() {
                format!("field_{}", self.form.fields.len() + 1)
            } else {
                own.name
            },
            tooltip: own.tooltip,
            flags: own.flags,
            widgets,
            value: own.value,
            default_value: own.default_value,
            appearance: own.appearance,
            align: own.align,
            max_len: own.max_len,
            options: own.options,
        });
    }

    fn widget(&mut self, id: ObjectId) -> Option<Widget> {
        self.visited.insert(id);
        let node = self.doc.get_dictionary(id).ok()?;
        let area = rect(self.doc, node.get(b"Rect").ok()?)?;
        let normal = node
            .get(b"AP")
            .ok()
            .and_then(|ap| dict(self.doc, ap))
            .and_then(|ap| ap.get(b"N").ok());
        let on_state = normal
            .and_then(|n| self.doc.dereference(n).ok())
            .and_then(|(_, n)| n.as_dict().ok())
            .and_then(|states| {
                states
                    .iter()
                    .map(|(name, _)| name)
                    .find(|name| name.as_slice() != b"Off")
                    .cloned()
            });
        let hidden = node
            .get_deref(b"F", self.doc)
            .and_then(Object::as_i64)
            .is_ok_and(|flags| flags & (HIDDEN | NO_VIEW) != 0);
        let page = self
            .annotation_pages
            .get(&id)
            .filter(|(_, visible)| {
                let seen = area.intersection(visible);
                let whole = area.width() * area.height();
                !hidden && whole > 0.0 && seen.width() * seen.height() > whole * 0.9
            })
            .map(|(page, _)| *page);
        Some(Widget {
            id,
            page,
            rect: area,
            has_appearance: on_state.is_some(),
            on_state,
        })
    }
}

/// Lists the fields of `doc` for display.
pub(super) fn describe(doc: &Document, page_ids: &[ObjectId]) -> Vec<FormField> {
    read_form(doc, page_ids)
        .fields
        .into_iter()
        .filter(|f| f.kind != Kind::Other)
        .map(|f| FormField {
            name: f.name,
            label: Some(f.tooltip).filter(|t| !t.trim().is_empty()),
            current_value: f.value.trim().to_owned(),
        })
        .collect()
}

/// Font size and color operators from a default appearance string.
fn parse_appearance(appearance: &str) -> (f64, String) {
    let tokens: Vec<&str> = appearance.split_whitespace().collect();
    let numbers_before = |index: usize, count: usize| -> Option<Vec<f64>> {
        let from = index.checked_sub(count)?;
        tokens[from..index]
            .iter()
            .map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()))
            .collect()
    };
    let mut size = 0.0;
    let mut color = "0 g".to_owned();
    for (index, token) in tokens.iter().enumerate() {
        let count = match *token {
            "Tf" => {
                size = numbers_before(index, 1).map_or(0.0, |v| v[0]);
                continue;
            }
            "g" => 1,
            "rg" => 3,
            "k" => 4,
            _ => continue,
        };
        if let Some(values) = numbers_before(index, count) {
            color.clear();
            for value in values {
                let _ = write!(color, "{value} ");
            }
            color.push_str(token);
        }
    }
    (size.clamp(0.0, 200.0), color)
}

fn color_operator(
    doc: &Document,
    style: &Dictionary,
    key: &[u8],
    ops: [&str; 3],
) -> Option<String> {
    let values: Vec<String> = array(doc, style.get(key).ok()?)?
        .iter()
        .filter_map(|n| number(doc, n))
        .map(|n| n.to_string())
        .collect();
    let op = match values.len() {
        1 => ops[0],
        3 => ops[1],
        4 => ops[2],
        _ => return None,
    };
    Some(format!("{} {op}", values.join(" ")))
}

struct Frame {
    width: f64,
    height: f64,
    rotation: i64,
    border: f64,
    background: String,
}

/// Size, rotation, background and border of a widget, in the widget's own upright space.
fn frame(doc: &Document, widget: &Widget) -> Frame {
    let node = doc.get_dictionary(widget.id).ok();
    let style = node
        .and_then(|n| n.get(b"MK").ok())
        .and_then(|mk| dict(doc, mk));
    let rotation = style
        .and_then(|s| s.get_deref(b"R", doc).ok())
        .and_then(|r| r.as_i64().ok())
        .map_or(0, |r| r.rem_euclid(360));
    let (mut width, mut height) = (widget.rect.width(), widget.rect.height());
    if rotation == 90 || rotation == 270 {
        std::mem::swap(&mut width, &mut height);
    }
    let mut background = String::new();
    let mut border = 1.0;
    if let Some(declared) = node
        .and_then(|n| n.get(b"BS").ok())
        .and_then(|bs| dict(doc, bs))
        .and_then(|bs| bs.get(b"W").ok())
        .and_then(|w| number(doc, w))
    {
        border = declared.clamp(0.0, 12.0);
    }
    if let Some(style) = style {
        if let Some(fill) = color_operator(doc, style, b"BG", ["g", "rg", "k"]) {
            let _ = writeln!(background, "{fill} 0 0 {width:.2} {height:.2} re f");
        }
        if border > 0.0
            && let Some(stroke) = color_operator(doc, style, b"BC", ["G", "RG", "K"])
        {
            let _ = writeln!(
                background,
                "{stroke} {border:.2} w {:.2} {:.2} {:.2} {:.2} re S",
                border / 2.0,
                border / 2.0,
                width - border,
                height - border
            );
        }
    }
    Frame {
        width,
        height,
        rotation,
        border,
        background,
    }
}

fn appearance_stream(frame: &Frame, resources: Option<Dictionary>, content: String) -> Stream {
    let matrix: [i64; 6] = match frame.rotation {
        90 => [0, 1, -1, 0, 0, 0],
        180 => [-1, 0, 0, -1, 0, 0],
        270 => [0, -1, 1, 0, 0, 0],
        _ => [1, 0, 0, 1, 0, 0],
    };
    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), frame.width.into(), frame.height.into()],
        "Matrix" => matrix.map(Object::Integer).to_vec(),
    };
    if let Some(resources) = resources {
        dict.set("Resources", resources);
    }
    Stream::new(dict, content.into_bytes())
}

/// Why a value could not be written into a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Misfit {
    TooLong,
    NoVisibleBox,
}

fn baseline_for_center(height: f64, size: f64) -> f64 {
    (height - size * 0.72) / 2.0
}

fn aligned(align: i64, left: f64, room: f64, text_width: f64) -> f64 {
    match align {
        1 => left + (room - text_width) / 2.0,
        2 => left + room - text_width,
        _ => left,
    }
}

fn count(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Draws `text` inside `frame`, shrinking it as needed. `None` when it cannot fit legibly.
fn draw_text(field: &Field, frame: &Frame, text: &str) -> Option<String> {
    let (declared, color) = parse_appearance(&field.appearance);
    let pad = frame.border.mul_add(2.0, 1.0).max(2.0);
    let (room, tall) = (frame.width - pad * 2.0, frame.height - frame.border * 2.0);
    if room <= 0.0 || tall <= 0.0 {
        return None;
    }
    let mut body = String::new();
    if field.kind == Kind::Text
        && field.flags & COMB != 0
        && !field.multiline()
        && let Some(cells) = field.max_len.filter(|n| *n > 0)
    {
        let cell = frame.width / count(cells);
        let start = if declared > 0.0 {
            declared
        } else {
            DEFAULT_TEXT_SIZE
        };
        let size = start.min(tall * 0.8).min(cell * 1.1).max(4.0);
        for (index, ch) in text.chars().enumerate() {
            let ch = ch.to_string();
            let x = cell * count(index) + (cell - pen::width(&ch, size)) / 2.0;
            pen::show_at(
                &mut body,
                &ch,
                size,
                x,
                baseline_for_center(frame.height, size),
            );
        }
    } else if field.multiline() {
        let mut size = if declared > 0.0 {
            declared
        } else {
            DEFAULT_TEXT_SIZE
        };
        let lines = loop {
            let lines = pen::wrap(text, size, &[room]);
            if count(lines.len()) * size * 1.15 + pad * 2.0 <= tall {
                break lines;
            }
            size -= 0.5;
            if size < MIN_TEXT_SIZE {
                return None;
            }
        };
        let mut y = frame.height - frame.border - pad - size * 0.8;
        for line in lines {
            let x = aligned(field.align, pad, room, pen::width(&line, size));
            pen::show_at(&mut body, &line, size, x, y);
            y -= size * 1.15;
        }
    } else {
        let start = if declared > 0.0 {
            declared
        } else {
            DEFAULT_TEXT_SIZE
        };
        let mut size = start.min((tall * 0.85).max(4.0));
        let floor = MIN_TEXT_SIZE.min(size);
        while pen::width(text, size) > room {
            size -= 0.25;
            if size < floor {
                return None;
            }
        }
        let x = aligned(field.align, pad, room, pen::width(text, size));
        pen::show_at(
            &mut body,
            text,
            size,
            x,
            baseline_for_center(frame.height, size),
        );
    }
    let (b, w, h) = (frame.border, frame.width, frame.height);
    Some(format!(
        "{}/Tx BMC\nq {b:.2} {b:.2} {:.2} {:.2} re W n\n{color}\n{body}Q\nEMC\n",
        frame.background,
        w - b * 2.0,
        h - b * 2.0
    ))
}

/// Draws a list box with the chosen rows marked.
fn draw_list(field: &Field, frame: &Frame, chosen: &[usize]) -> String {
    let (declared, color) = parse_appearance(&field.appearance);
    let size = if declared > 0.0 { declared } else { 10.0 };
    let row = size * 1.2;
    let first = chosen.first().copied().unwrap_or(0);
    let mut rows = 1;
    while count(rows + 1) * row <= frame.height - 2.0 {
        rows += 1;
    }
    let top = if first < rows { 0 } else { first };
    let mut out = format!(
        "{}/Tx BMC\nq 1 1 {:.2} {:.2} re W n\n",
        frame.background,
        frame.width - 2.0,
        frame.height - 2.0
    );
    for (line, (index, (_, shown))) in field
        .options
        .iter()
        .enumerate()
        .skip(top)
        .take(rows)
        .enumerate()
    {
        let y = frame.height - 1.0 - count(line + 1) * row;
        if chosen.contains(&index) {
            let _ = writeln!(
                out,
                "0.6 0.75 0.85 rg 1 {y:.2} {:.2} {row:.2} re f",
                frame.width - 2.0
            );
        }
        let _ = writeln!(out, "{color}");
        pen::show_at(&mut out, &pen::normalize(shown), size, 3.0, y + size * 0.3);
    }
    out.push_str("Q\nEMC\n");
    out
}

/// Writes field values into a document.
pub(super) struct Writer<'a> {
    pub(super) doc: &'a mut Document,
    pub(super) fonts: &'a PenFonts,
}

impl Writer<'_> {
    /// Checks whether `text` fits every box of the field without changing anything.
    pub(super) fn fits(&self, field: &Field, text: &str) -> Result<(), Misfit> {
        if field.widgets.is_empty() {
            return Err(Misfit::NoVisibleBox);
        }
        if field.max_len.is_some_and(|max| text.chars().count() > max) {
            return Err(Misfit::TooLong);
        }
        for widget in &field.widgets {
            if draw_text(field, &frame(self.doc, widget), text).is_none() {
                return Err(Misfit::TooLong);
            }
        }
        Ok(())
    }

    fn set_normal_appearance(&mut self, widget: &Widget, content: String) {
        let stream = appearance_stream(
            &frame(self.doc, widget),
            Some(self.fonts.resources()),
            content,
        );
        let id = self.doc.add_object(stream);
        if let Ok(node) = self.doc.get_dictionary_mut(widget.id) {
            node.set("AP", dictionary! { "N" => id });
            node.remove(b"AS");
        }
    }

    /// Writes text into a text field or a drop-down that fits it. Call [`Self::fits`] first.
    pub(super) fn write_text(&mut self, field: &Field, text: &str, stored: &str) {
        for widget in &field.widgets {
            if let Some(content) = draw_text(field, &frame(self.doc, widget), text) {
                self.set_normal_appearance(widget, content);
            }
        }
        self.set_value(field, text_string(stored));
    }

    /// Chooses rows of a drop-down or list.
    pub(super) fn write_choices(&mut self, field: &Field, chosen: &[usize]) -> Result<(), Misfit> {
        let picked: Vec<(String, String)> = chosen
            .iter()
            .filter_map(|i| field.options.get(*i).cloned())
            .collect();
        let Some((stored, shown)) = picked.first() else {
            return Err(Misfit::NoVisibleBox);
        };
        if field.flags & COMBO != 0 {
            let shown = pen::normalize(shown).replace('\n', " ");
            self.fits(field, &shown)?;
            self.write_text(field, &shown, stored);
        } else {
            for widget in &field.widgets {
                let content = draw_list(field, &frame(self.doc, widget), chosen);
                self.set_normal_appearance(widget, content);
            }
            let values: Vec<Object> = picked.iter().map(|(s, _)| text_string(s)).collect();
            self.set_value(
                field,
                if let [only] = values.as_slice() {
                    only.clone()
                } else {
                    Object::Array(values)
                },
            );
        }
        if let Ok(node) = self.doc.get_dictionary_mut(field.id) {
            let rows = chosen
                .iter()
                .filter_map(|i| i64::try_from(*i).ok())
                .map(Object::Integer)
                .collect::<Vec<_>>();
            node.set("I", rows);
        }
        Ok(())
    }

    fn set_value(&mut self, field: &Field, value: Object) {
        if let Ok(node) = self.doc.get_dictionary_mut(field.id) {
            node.set("V", value);
            // An old rich text copy would contradict the new value.
            node.remove(b"RV");
            node.remove(b"I");
            if field.appearance.trim().is_empty() {
                node.set("DA", Object::string_literal("/HwText 0 Tf 0 g"));
            }
        }
    }

    /// Checks a checkbox, or the button at `chosen` of a radio group. `None` leaves all off.
    pub(super) fn write_button(&mut self, field: &Field, chosen: Option<usize>) {
        let fallback = |index: usize| -> Vec<u8> {
            if field.kind == Kind::Checkbox {
                b"Yes".to_vec()
            } else {
                format!("Choice{}", index + 1).into_bytes()
            }
        };
        let state_of = |index: usize, widget: &Widget| {
            widget.on_state.clone().unwrap_or_else(|| fallback(index))
        };
        let value = chosen
            .and_then(|i| field.widgets.get(i).map(|w| state_of(i, w)))
            .unwrap_or_else(|| b"Off".to_vec());
        for (index, widget) in field.widgets.iter().enumerate() {
            let state = state_of(index, widget);
            if !widget.has_appearance {
                self.add_button_appearance(widget, &state);
            }
            // Boxes of one field that share a state switch on together.
            let shown = if value == state {
                state
            } else {
                b"Off".to_vec()
            };
            if let Ok(node) = self.doc.get_dictionary_mut(widget.id) {
                node.set("AS", Object::Name(shown));
            }
        }
        if let Ok(node) = self.doc.get_dictionary_mut(field.id) {
            node.set("V", Object::Name(value));
        }
    }

    fn add_button_appearance(&mut self, widget: &Widget, state: &[u8]) {
        let frame = frame(self.doc, widget);
        let (w, h) = (frame.width, frame.height);
        let on = format!(
            "{}q 0 G {:.2} w 1 J 1 j {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S Q\n",
            frame.background,
            (w.min(h) * 0.12).max(0.8),
            w * 0.2,
            h * 0.5,
            w * 0.42,
            h * 0.25,
            w * 0.8,
            h * 0.78
        );
        let on = self.doc.add_object(appearance_stream(&frame, None, on));
        let off = appearance_stream(&frame, None, frame.background.clone());
        let off = self.doc.add_object(off);
        let mut states = Dictionary::new();
        states.set(state.to_vec(), on);
        states.set("Off", off);
        if let Ok(node) = self.doc.get_dictionary_mut(widget.id) {
            node.set("AP", dictionary! { "N" => states });
        }
    }

    /// Makes the pen's font available to viewers that redraw a field when it is edited, and
    /// stops viewers from replacing finished appearances with their own.
    pub(super) fn finish_form(&mut self, form: &Form) {
        let doc = &mut *self.doc;
        let all_drawn = form
            .fields
            .iter()
            .flat_map(|f| &f.widgets)
            .all(|w| doc.get_dictionary(w.id).is_ok_and(|node| node.has(b"AP")));
        let Ok(catalog) = doc.catalog() else { return };
        let Some(mut acro) = catalog
            .get(b"AcroForm")
            .ok()
            .and_then(|a| dict(doc, a))
            .cloned()
        else {
            return;
        };
        let mut resources = acro
            .get(b"DR")
            .ok()
            .and_then(|r| dict(doc, r))
            .cloned()
            .unwrap_or_default();
        let mut fonts = resources
            .get(b"Font")
            .ok()
            .and_then(|f| dict(doc, f))
            .cloned()
            .unwrap_or_default();
        self.fonts.register(&mut fonts);
        resources.set("Font", fonts);
        acro.set("DR", resources);
        if all_drawn {
            acro.remove(b"NeedAppearances");
        }
        let target = doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"AcroForm").ok())
            .and_then(|a| a.as_reference().ok());
        if let Some(id) = target {
            doc.objects.insert(id, Object::Dictionary(acro));
        } else if let Ok(catalog) = doc.catalog_mut() {
            catalog.set("AcroForm", acro);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_appearance;

    #[test]
    fn default_appearance_gives_size_and_color() {
        assert_eq!(
            parse_appearance("0 0 1 rg /Helv 11 Tf"),
            (11.0, "0 0 1 rg".to_owned())
        );
        assert_eq!(parse_appearance("/Helv 0 Tf"), (0.0, "0 g".to_owned()));
        assert_eq!(parse_appearance("rg Tf g"), (0.0, "0 g".to_owned()));
    }
}
