//! Coordinate plane with points, segments, polygons, lines and functions.

use std::f64::consts::PI;

use super::canvas::{
    Anchor, Canvas, INK, MARGIN, Rect, SIZE, STYLES, WIDTH, label_box, text_width, wrap,
};
use super::claims::{Equation, contradicts, equation, stated_pair};
use super::expr::Expr;
use super::number::{Num, pretty_math, show};
use super::plot::{Plot, Scale, Swatch, clip, edge_look, legend, x_title, y_title};
use super::spec::{Fields, pair};
use super::{Drawn, top};
use crate::json::JsonValue;

const SAMPLES: u32 = 1_200;
/// Smallest step that is left open, in page units. Smaller ones cannot be seen.
const SMALLEST_JUMP: f64 = 0.5;
const MAX_SIDE: f64 = 600.0;
const MIN_SIDE: f64 = 260.0;

struct Dot {
    at: (Num, Num),
    label: String,
    open: bool,
    coordinates: bool,
}

impl Dot {
    fn place(&self) -> String {
        format!("({}, {})", self.at.0.show(), self.at.1.show())
    }
}

struct Segment {
    from: (Num, Num),
    to: (Num, Num),
    label: String,
    arrow: bool,
}

struct Polygon {
    points: Vec<(Num, Num)>,
    label: String,
}

/// A straight line `a x + b y = c`.
struct Line {
    a: f64,
    b: f64,
    c: f64,
    name: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shade {
    None,
    Above,
    Below,
    Axis,
}

struct Function {
    expr: Expr,
    name: String,
    domain: Option<(f64, f64)>,
    shade: Shade,
    dashed: bool,
}

struct Content {
    dots: Vec<Dot>,
    segments: Vec<Segment>,
    polygons: Vec<Polygon>,
    lines: Vec<Line>,
    functions: Vec<Function>,
}

fn show_pair(p: &(Num, Num)) -> String {
    format!("({}, {})", p.0.show(), p.1.show())
}

fn read_dot(v: &JsonValue, at: &str) -> Result<Dot, String> {
    if v.as_array().is_some() {
        return Ok(Dot {
            at: pair(v, at)?,
            label: String::new(),
            open: false,
            coordinates: true,
        });
    }
    let p = Fields::new(v, at, &["at", "label", "open", "show_coordinates"])?;
    let (place, label) = (p.need_pair("at")?, p.text("label")?);
    if let Some((x, y)) = stated_pair(&label)
        && ((x - place.0.value).abs() > place.0.value.abs() * 1e-3 + 1e-9
            || (y - place.1.value).abs() > place.1.value.abs() * 1e-3 + 1e-9)
    {
        return Err(format!(
            "{at} is labeled {label}, but it is at {}",
            show_pair(&place)
        ));
    }
    Ok(Dot {
        at: place,
        label,
        open: p.flag("open")?.unwrap_or(false),
        coordinates: p.flag("show_coordinates")?.unwrap_or(true),
    })
}

fn read_line(v: &JsonValue, at: &str) -> Result<Line, String> {
    let p = Fields::new(v, at, &["slope", "intercept", "through", "x", "label"])?;
    let ways = [p.has("slope"), p.has("through"), p.has("x")];
    if ways.iter().filter(|w| **w).count() != 1 {
        return Err(format!(
            "{at} needs one of: \"slope\" with \"intercept\", \"through\" with two points, or \"x\" for a vertical line"
        ));
    }
    let label = p.text("label")?;
    let (a, b, c, name) = if p.has("x") {
        let x = p.need_num("x")?;
        (1.0, 0.0, x.value, format!("x = {}", x.show()))
    } else if p.has("slope") {
        let (m, k) = (p.need_num("slope")?, p.need_num("intercept")?);
        (-m.value, 1.0, k.value, slope_form(&m, &k))
    } else {
        let list = p.need_list("through", 2)?;
        let [first, second] = list else {
            return Err(format!("{at}: \"through\" needs two points"));
        };
        let (p1, p2) = (pair(first, at)?, pair(second, at)?);
        let (dx, dy) = (p2.0.value - p1.0.value, p2.1.value - p1.1.value);
        if dx == 0.0 && dy == 0.0 {
            return Err(format!("{at}: the two points are the same"));
        }
        let name = format!("Line through {} and {}", show_pair(&p1), show_pair(&p2));
        (dy, -dx, dy.mul_add(p1.0.value, -dx * p1.1.value), name)
    };
    if line_label_differs(&label, a, b, c) {
        return Err(format!("{at} is labeled {label}, but it is {name}"));
    }
    let name = if label.is_empty() {
        name
    } else if p.has("through") {
        label
    } else {
        format!("{label}: {name}")
    };
    Ok(Line { a, b, c, name })
}

/// Whether `label` gives an equation of another line than `a x + b y = c`.
fn line_label_differs(label: &str, a: f64, b: f64, c: f64) -> bool {
    let left = label.split('=').next().unwrap_or("").trim();
    let names_x = label.contains('=') && left.eq_ignore_ascii_case("x");
    if b == 0.0 {
        return names_x && contradicts(label, c / a)
            || equation(label, |_| 0.0) != Equation::None && left == "y";
    }
    names_x && super::claims::claim(label).is_some()
        || equation(label, |x| (c - a * x) / b) == Equation::Differs
}

fn slope_form(m: &Num, k: &Num) -> String {
    let slope = match m.show() {
        s if s == "1" => "x".to_owned(),
        s if s == "\u{2212}1" => "\u{2212}x".to_owned(),
        s if s.contains('/') => s
            .strip_prefix('\u{2212}')
            .map_or_else(|| format!("({s})x"), |r| format!("\u{2212}({r})x")),
        s => format!("{s}x"),
    };
    if m.value == 0.0 {
        return format!("y = {}", k.show());
    }
    if k.value == 0.0 {
        return format!("y = {slope}");
    }
    let k_text = k.show();
    k_text.strip_prefix('\u{2212}').map_or_else(
        || format!("y = {slope} + {k_text}"),
        |rest| format!("y = {slope} \u{2212} {rest}"),
    )
}

fn read_function(v: &JsonValue, at: &str) -> Result<Function, String> {
    let p = Fields::new(v, at, &["expr", "label", "domain", "shade", "dashed"])?;
    let raw = p.need_text("expr")?;
    let expr = Expr::parse(&raw).map_err(|e| format!("{at}: {e}"))?;
    let shade = match p.choice("shade", &["none", "above", "below", "axis"])? {
        "above" => Shade::Above,
        "below" => Shade::Below,
        "axis" => Shade::Axis,
        _ => Shade::None,
    };
    let dashed = p.flag("dashed")?.unwrap_or(false);
    let body = raw.split_once('=').map_or(raw.as_str(), |(_, b)| b).trim();
    let sign = match (shade, dashed) {
        (Shade::Above, true) => ">",
        (Shade::Above, false) => "\u{2265}",
        (Shade::Below, true) => "<",
        (Shade::Below, false) => "\u{2264}",
        _ => "=",
    };
    let formula = format!("y {sign} {}", pretty_math(body));
    let label = p.text("label")?;
    if equation(&label, |x| expr.eval(x)) == Equation::Differs {
        return Err(format!("{at} is labeled {label}, but it is {formula}"));
    }
    Ok(Function {
        expr,
        name: if label.is_empty() {
            formula
        } else {
            format!("{label}: {formula}")
        },
        domain: p.range("domain")?,
        shade,
        dashed,
    })
}

fn read(f: &Fields<'_>) -> Result<Content, String> {
    let mut content = Content {
        dots: Vec::new(),
        segments: Vec::new(),
        polygons: Vec::new(),
        lines: Vec::new(),
        functions: Vec::new(),
    };
    for (i, v) in f.list("points", 40)?.iter().enumerate() {
        content.dots.push(read_dot(v, &format!("point {}", i + 1))?);
    }
    for (i, v) in f.list("segments", 20)?.iter().enumerate() {
        let at = format!("segment {}", i + 1);
        let p = Fields::new(v, &at, &["from", "to", "label", "arrow"])?;
        content.segments.push(Segment {
            from: p.need_pair("from")?,
            to: p.need_pair("to")?,
            label: p.text("label")?,
            arrow: p.flag("arrow")?.unwrap_or(false),
        });
    }
    for (i, v) in f.list("polygons", 6)?.iter().enumerate() {
        let at = format!("polygon {}", i + 1);
        let p = Fields::new(v, &at, &["points", "label"])?;
        let points = p
            .need_list("points", 20)?
            .iter()
            .map(|v| pair(v, &at))
            .collect::<Result<Vec<_>, _>>()?;
        if points.len() < 3 {
            return Err(format!("{at} needs at least three points"));
        }
        content.polygons.push(Polygon {
            points,
            label: p.text("label")?,
        });
    }
    for (i, v) in f.list("lines", 6)?.iter().enumerate() {
        content
            .lines
            .push(read_line(v, &format!("line {}", i + 1))?);
    }
    for (i, v) in f.list("functions", 6)?.iter().enumerate() {
        let at = format!("function {}", i + 1);
        content.functions.push(read_function(v, &at)?);
    }
    if content.lines.len() + content.functions.len() > STYLES.len() {
        return Err("at most 6 lines and functions fit on one plane".into());
    }
    Ok(content)
}

/// Line width and dash for an entry of the legend.
fn look(swatch: Swatch, index: usize) -> (f64, &'static str) {
    match swatch {
        Swatch::Edge { dashed, thick } => edge_look(dashed, thick),
        _ => (2.8, STYLES[index].dash),
    }
}

impl Content {
    /// With an inequality on the plane, dashes mean "not included" and nothing else.
    fn swatch(&self, index: usize) -> Swatch {
        let dashes_mean_something = self
            .functions
            .iter()
            .any(|f| f.dashed || matches!(f.shade, Shade::Above | Shade::Below));
        if !dashes_mean_something {
            return Swatch::Line;
        }
        Swatch::Edge {
            dashed: index
                .checked_sub(self.lines.len())
                .is_some_and(|k| self.functions[k].dashed),
            thick: index % 2 == 1,
        }
    }

    fn corners(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = self
            .dots
            .iter()
            .map(|d| (d.at.0.value, d.at.1.value))
            .collect();
        for s in &self.segments {
            out.push((s.from.0.value, s.from.1.value));
            out.push((s.to.0.value, s.to.1.value));
        }
        for p in &self.polygons {
            out.extend(p.points.iter().map(|p| (p.0.value, p.1.value)));
        }
        out
    }
}

/// Range that shows `values` and zero with some room around them.
fn padded(values: impl Iterator<Item = f64>) -> Result<Scale, String> {
    let (low, high) = values.fold((0.0f64, 0.0f64), |(a, b), v| (a.min(v), b.max(v)));
    if low == 0.0 && high == 0.0 {
        return Scale::exact(-10.0, 10.0, 10.0);
    }
    let pad = (high - low) * 0.12;
    Scale::covering(low - pad, high + pad, 10.0)
}

/// Vertical range for the curves: all of it, or the middle part when it runs off to infinity.
fn curve_values(content: &Content, x: &Scale) -> Vec<f64> {
    let mut out = Vec::new();
    for l in content.lines.iter().filter(|l| l.b != 0.0) {
        out.extend([x.low, x.high].map(|v| (l.c - l.a * v) / l.b));
    }
    for f in &content.functions {
        let (a, b) = f.domain.unwrap_or((x.low, x.high));
        let mut ys: Vec<f64> = (0..=400)
            .map(|i| f.expr.eval(a + (b - a) * f64::from(i) / 400.0))
            .filter(|y| y.is_finite())
            .collect();
        ys.sort_by(f64::total_cmp);
        if let (Some(first), Some(last)) = (ys.first(), ys.last()) {
            let (q1, q3) = (ys[ys.len() / 10], ys[(ys.len() * 9 / 10).min(ys.len() - 1)]);
            if last - first > 8.0 * (q3 - q1) && q3 > q1 {
                out.extend([q1, q3]);
            } else {
                out.extend([*first, *last]);
            }
        }
    }
    out.retain(|v| v.abs() <= super::number::MAX_ABS);
    out
}

/// Writes the vertical axis name over the axis, or from the page edge when it is long.
fn y_name_above(c: &mut Canvas, plot: &Plot, top: f64, name: &str) {
    if text_width(name, SIZE) < 120.0 {
        let x = plot.area.x.max(MARGIN + text_width(name, SIZE) / 2.0);
        c.text(x, top + SIZE * 0.8, Anchor::Middle, name);
    } else {
        y_title(c, top, name);
    }
}

/// Whether the range was given in terms of pi, as for trigonometric functions.
fn written_with_pi(f: &Fields<'_>) -> bool {
    f.raw("x").and_then(JsonValue::as_array).is_some_and(|r| {
        r.iter()
            .filter_map(JsonValue::as_str)
            .any(|t| t.contains("pi") || t.contains('\u{3c0}'))
    })
}

/// An axis with ticks at halves, quarters or whole multiples of pi.
fn pi_scale(low: f64, high: f64) -> Scale {
    let turns = (high - low) / PI;
    let den = if turns <= 1.5 {
        4.0
    } else if turns <= 6.0 {
        2.0
    } else {
        1.0
    };
    let step = if turns > 14.0 {
        (turns / 10.0).ceil()
    } else {
        1.0
    };
    Scale::with_step(low, high, PI * step / den, |k| {
        let k = k * step;
        let (mut top, mut den) = (k.abs(), den);
        while den > 1.0 && top.rem_euclid(2.0) < 0.5 {
            top /= 2.0;
            den /= 2.0;
        }
        if top < 0.5 {
            return "0".into();
        }
        let sign = if k < 0.0 { "\u{2212}" } else { "" };
        let many = if top < 1.5 { String::new() } else { show(top) };
        let under = if den > 1.0 {
            format!("/{den}")
        } else {
            String::new()
        };
        format!("{sign}{many}\u{3c0}{under}")
    })
}

/// Uses one tick distance on both axes when they are close, so the grid is square.
fn same_grid(x: Scale, y: Scale) -> (Scale, Scale) {
    let (a, b) = (x.step(), y.step());
    let step = a.max(b);
    let same = (a - b).abs() < step * 1e-9;
    let simple = [2.0, 2.5, 5.0]
        .iter()
        .any(|r| (step / a.min(b) - r).abs() < 1e-6);
    if same || !simple {
        return (x, y);
    }
    let fine = a.min(b);
    let (long, short) = if a > b { (&x, &y) } else { (&y, &x) };
    // The finer distance reads better, unless it crowds the longer axis.
    let crowded = (long.high - long.low) / fine > 16.0;
    // Whole units are easier to read than halves.
    let step = if crowded || (fine < 1.0 && step >= 1.0) {
        step
    } else {
        fine
    };
    if (short.high - short.low) / step < 3.0 {
        return (x, y);
    }
    let redo = |s: &Scale| {
        Scale::exact(s.low, s.high, (s.high - s.low) / step * 1.001).unwrap_or_else(|_| s.clone())
    };
    (redo(&x), redo(&y))
}

fn layout(top: f64, x: Scale, y: Scale) -> Plot {
    let (xs, ys) = (x.high - x.low, y.high - y.low);
    let mut plot = Plot::new(top, 440.0, x, y);
    // Equal units on both axes keep slopes, right angles and circles looking right.
    let height = plot.area.w / xs * ys;
    if (MIN_SIDE..=MAX_SIDE).contains(&height) {
        plot.area.h = height;
    } else {
        let width = MAX_SIDE / ys * xs;
        if height > MAX_SIDE && width >= MIN_SIDE {
            plot.area.h = MAX_SIDE;
            plot.area.x += (plot.area.w - width) / 2.0;
            plot.area.w = width;
        }
    }
    plot
}

/// Points along the zero axes, so that labels keep off them as well as off the curves.
fn axis_ink(plot: &Plot) -> Vec<(f64, f64)> {
    let (mut ink, a) = (Vec::new(), plot.area);
    if plot.x.low < 0.0 && plot.x.high > 0.0 {
        let x = plot.sx(0.0);
        sample_segment((x, a.y), (x, a.y + a.h), &mut ink);
    }
    if plot.y.low < 0.0 && plot.y.high > 0.0 {
        let y = plot.sy(0.0);
        sample_segment((a.x, y), (a.x + a.w, y), &mut ink);
    }
    ink
}

/// A point outside the shown range would vanish, so it is an error.
fn check_inside(corners: &[(f64, f64)], x: &Scale, y: &Scale) -> Result<(), String> {
    if let Some(p) = corners
        .iter()
        .find(|p| p.0 < x.low || p.0 > x.high || p.1 < y.low || p.1 > y.high)
    {
        return Err(format!(
            "({}, {}) is outside the plane; make the \"x\" or \"y\" range larger",
            show(p.0),
            show(p.1)
        ));
    }
    Ok(())
}

pub(super) fn draw(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(
        value,
        &[
            "x",
            "y",
            "x_label",
            "y_label",
            "points",
            "segments",
            "polygons",
            "lines",
            "functions",
        ],
    )?;
    let content = read(&f)?;
    let corners = content.corners();
    let x = match f.range("x")? {
        Some((a, b)) if written_with_pi(&f) => pi_scale(a, b),
        Some((a, b)) => Scale::exact(a, b, 12.0)?,
        None => padded(corners.iter().map(|p| p.0))?,
    };
    let y = match f.range("y")? {
        Some((a, b)) => Scale::exact(a, b, 12.0)?,
        None => padded(
            corners
                .iter()
                .map(|p| p.1)
                .chain(curve_values(&content, &x)),
        )?,
    };
    let (x, y) = same_grid(x, y);
    check_inside(&corners, &x, &y)?;
    let name = |key: &str, fallback: &str| {
        f.text(key)
            .map(|t| if t.is_empty() { fallback.to_owned() } else { t })
    };
    let (x_name, y_name) = (name("x_label", "x")?, name("y_label", "y")?);
    let ranges = format!(
        "x from {} to {} and y from {} to {}",
        show(x.low),
        show(x.high),
        show(y.low),
        show(y.high)
    );

    let mut c = Canvas::new(title);
    c.halo = true;
    let names = content.lines.iter().map(|l| &l.name);
    let entries: Vec<_> = names
        .chain(content.functions.iter().map(|f| &f.name))
        .enumerate()
        .map(|(i, name)| (i, content.swatch(i), name.clone()))
        .collect();
    let first = c.top;
    let start = legend(&mut c, first, &entries);
    let name_height = wrap(&y_name, SIZE, WIDTH - 2.0 * MARGIN).len() as f64 * SIZE * 1.2;
    let plot = layout(start + name_height + 12.0, x, y);
    y_name_above(&mut c, &plot, start, &y_name);

    let curves = content
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| trace(f, &plot).map_err(|e| format!("function {}: {e}", i + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    for (f, runs) in content.functions.iter().zip(&curves) {
        shade(&mut c, &plot, f.shade, runs);
    }
    plot.draw_y_axis(&mut c);
    let labels_end = plot.draw_x_axis(&mut c, true);
    zero_axes(&mut c, &plot);

    let mut ink = axis_ink(&plot);
    draw_polygons(&mut c, &plot, &content.polygons, &mut ink)?;
    for (i, line) in content.lines.iter().enumerate() {
        let (a, b) = line_ends(line, &plot)
            .ok_or_else(|| format!("line {} does not cross the part shown", i + 1))?;
        let (width, dash) = look(content.swatch(i), i);
        c.dashed_line(a, b, STYLES[i].color, width, dash);
        sample_segment(a, b, &mut ink);
    }
    for (k, runs) in curves.iter().enumerate() {
        let index = content.lines.len() + k;
        let (width, dash) = look(content.swatch(index), index);
        for run in runs {
            for piece in clip_run(run, plot.area) {
                c.polyline(&piece, STYLES[index].color, width, dash);
                ink.extend(piece);
            }
        }
    }
    draw_segments(&mut c, &plot, &content.segments, &mut ink)?;
    draw_dots(&mut c, &plot, &content, &ink)?;
    let bottom = x_title(&mut c, plot.area, labels_end, &x_name);
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 18.0,
        alt: alt_text(&content, &ranges),
    })
}

fn alt_text(content: &Content, ranges: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(content.lines.iter().map(|l| format!("the line {}", l.name)));
    parts.extend(content.functions.iter().map(|f| {
        let domain = f.domain.map_or(String::new(), |(a, b)| {
            format!(" for x from {} to {}", show(a), show(b))
        });
        let area = match f.shade {
            Shade::Axis => ", with the area to the x axis shaded",
            Shade::None => "",
            _ => ", with the region shaded",
        };
        format!("the curve {}{domain}{area}", f.name)
    }));
    for s in &content.segments {
        let kind = if s.arrow { "an arrow" } else { "a segment" };
        let label = if s.label.is_empty() {
            String::new()
        } else {
            format!(" labeled {}", s.label)
        };
        parts.push(format!(
            "{kind} from {} to {}{label}",
            show_pair(&s.from),
            show_pair(&s.to)
        ));
    }
    for p in &content.polygons {
        let corners: Vec<String> = p.points.iter().map(show_pair).collect();
        parts.push(format!(
            "a shape {}with corners {}",
            if p.label.is_empty() {
                String::new()
            } else {
                format!("{} ", p.label)
            },
            corners.join(", ")
        ));
    }
    for d in &content.dots {
        let kind = if d.open { "open point" } else { "point" };
        let label = if d.label.is_empty() {
            String::new()
        } else {
            format!("{} ", d.label)
        };
        parts.push(format!("{kind} {label}at {}", d.place()));
    }
    if parts.is_empty() {
        format!("Empty coordinate plane, {ranges}.")
    } else {
        format!("Coordinate plane, {ranges}, showing {}.", parts.join("; "))
    }
}

fn zero_axes(c: &mut Canvas, plot: &Plot) {
    let a = plot.area;
    if plot.y.low <= 0.0 && plot.y.high >= 0.0 {
        let y = plot.sy(0.0);
        c.line((a.x, y), (a.x + a.w, y), INK, 2.0);
    }
    if plot.x.low <= 0.0 && plot.x.high >= 0.0 {
        let x = plot.sx(0.0);
        c.line((x, a.y), (x, a.y + a.h), INK, 2.0);
    }
}

fn sample_segment(a: (f64, f64), b: (f64, f64), ink: &mut Vec<(f64, f64)>) {
    let steps = ((b.0 - a.0).hypot(b.1 - a.1) / 6.0)
        .ceil()
        .clamp(1.0, 400.0);
    let mut k = 0.0;
    while k <= steps {
        let t = k / steps;
        ink.push((t.mul_add(b.0 - a.0, a.0), t.mul_add(b.1 - a.1, a.1)));
        k += 1.0;
    }
}

/// Where a line enters and leaves the plane.
fn line_ends(line: &Line, plot: &Plot) -> Option<((f64, f64), (f64, f64))> {
    let (x0, x1) = (plot.x.low, plot.x.high);
    let (y0, y1) = (plot.y.low, plot.y.high);
    let (p, q) = if line.b == 0.0 {
        let x = line.c / line.a;
        ((x, y0), (x, y1))
    } else {
        let at = |x: f64| (line.c - line.a * x) / line.b;
        ((x0, at(x0)), (x1, at(x1)))
    };
    clip(plot.point(p.0, p.1), plot.point(q.0, q.1), plot.area)
        .filter(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) > 1.0)
}

/// Places a label at the first free spot. One without a spot is an error, never left out.
fn place_label(
    c: &mut Canvas,
    text: &str,
    spots: &[(f64, f64)],
    bounds: Rect,
    ink: &[(f64, f64)],
) -> Result<(), String> {
    if c.place(text, spots, bounds, ink) {
        return Ok(());
    }
    Err(format!(
        "there is no room for the label \"{text}\"; use fewer points, shorter labels, or \"show_coordinates\": false"
    ))
}

fn draw_polygons(
    c: &mut Canvas,
    plot: &Plot,
    polygons: &[Polygon],
    ink: &mut Vec<(f64, f64)>,
) -> Result<(), String> {
    for p in polygons {
        let pts: Vec<(f64, f64)> = p
            .points
            .iter()
            .map(|p| plot.point(p.0.value, p.1.value))
            .collect();
        // Light enough that grid lines and labels on top stay readable.
        c.polygon(&pts, "#dbe8f4", STYLES[0].color, 2.4);
        for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
            sample_segment(*a, *b, ink);
        }
        if !p.label.is_empty() {
            let n = pts.len() as f64;
            let (sx, sy) = pts.iter().fold((0.0, 0.0), |(x, y), p| (x + p.0, y + p.1));
            let spots = around((sx / n, sy / n), &p.label, 0.0);
            place_label(c, &p.label, &spots, plot.area, ink)?;
        }
    }
    Ok(())
}

fn draw_segments(
    c: &mut Canvas,
    plot: &Plot,
    segments: &[Segment],
    ink: &mut Vec<(f64, f64)>,
) -> Result<(), String> {
    for s in segments {
        let a = plot.point(s.from.0.value, s.from.1.value);
        let b = plot.point(s.to.0.value, s.to.1.value);
        c.line(a, b, STYLES[0].color, 2.8);
        if s.arrow {
            c.arrowhead(a, b, STYLES[0].color);
        }
        sample_segment(a, b, ink);
    }
    for s in segments.iter().filter(|s| !s.label.is_empty()) {
        let a = plot.point(s.from.0.value, s.from.1.value);
        let b = plot.point(s.to.0.value, s.to.1.value);
        // Beside the middle, or else nearer to one end.
        let spots: Vec<(f64, f64)> = [0.5, 0.3, 0.7]
            .iter()
            .map(|t| (t * (b.0 - a.0) + a.0, t * (b.1 - a.1) + a.1))
            .flat_map(|p| around(p, &s.label, 8.0))
            .collect();
        place_label(c, &s.label, &spots, plot.area, ink)?;
    }
    Ok(())
}

/// Places around a point to try for a label, nearest first.
fn around(at: (f64, f64), label: &str, gap: f64) -> Vec<(f64, f64)> {
    let (w, h) = label_box(label);
    let mut out = Vec::new();
    if gap == 0.0 {
        out.push(at);
    }
    for extra in [0.0, 10.0, 22.0, 38.0, 58.0] {
        let (dx, dy) = (w / 2.0 + gap + extra, h / 2.0 + gap + extra);
        out.extend([
            (at.0 + dx, at.1 - dy * 0.7),
            (at.0 - dx, at.1 - dy * 0.7),
            (at.0 + dx, at.1 + dy * 0.7),
            (at.0 - dx, at.1 + dy * 0.7),
            (at.0, at.1 - dy),
            (at.0, at.1 + dy),
            (at.0 + dx, at.1),
            (at.0 - dx, at.1),
        ]);
    }
    out
}

fn draw_dots(
    c: &mut Canvas,
    plot: &Plot,
    content: &Content,
    ink: &[(f64, f64)],
) -> Result<(), String> {
    for d in &content.dots {
        let at = plot.point(d.at.0.value, d.at.1.value);
        let fill = if d.open { "#ffffff" } else { INK };
        c.circle(at, 5.5, fill, INK, 2.4);
        c.reserve(Rect::centered(at.0, at.1, 15.0, 15.0));
    }
    for d in &content.dots {
        let text = match (d.label.is_empty(), d.coordinates) {
            (true, true) => d.place(),
            (true, false) => continue,
            (false, true) => format!("{} {}", d.label, d.place()),
            (false, false) => d.label.clone(),
        };
        let at = plot.point(d.at.0.value, d.at.1.value);
        let bounds = plot.area.grown(-2.0);
        place_label(c, &text, &around(at, &text, 9.0), bounds, ink)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Curves
// ---------------------------------------------------------------------------------------------

/// Follows a function across the plane and returns its unbroken runs in page coordinates.
///
/// Runs break where the function is undefined or jumps, so an asymptote or a step is never
/// joined by a false line.
fn trace(f: &Function, plot: &Plot) -> Result<Vec<Vec<(f64, f64)>>, String> {
    let (a, b) = f.domain.unwrap_or((plot.x.low, plot.x.high));
    let (a, b) = (a.max(plot.x.low), b.min(plot.x.high));
    if a >= b {
        return Err("its domain is outside the part shown".into());
    }
    // Far outside values are pinned so page coordinates stay finite; clipping removes them.
    let reach = plot.area.h * 50.0;
    let page = |x: f64| -> Option<(f64, f64)> {
        let y = f.expr.eval(x);
        y.is_finite().then(|| {
            let mid = plot.area.y + plot.area.h / 2.0;
            (plot.sx(x), plot.sy(y).clamp(mid - reach, mid + reach))
        })
    };
    let step = (b - a) / f64::from(SAMPLES);
    let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut run: Vec<(f64, f64)> = Vec::new();
    let mut last: Option<(f64, Option<(f64, f64)>)> = None;
    let (mut bent, mut seen) = (0u32, 0u32);
    for i in 0..=SAMPLES {
        let x = if i == SAMPLES {
            b
        } else {
            step.mul_add(f64::from(i), a)
        };
        let here = page(x);
        if let Some((px, previous)) = last {
            match (previous, here) {
                (Some(p), Some(q)) => {
                    seen += 1;
                    if page(f64::midpoint(px, x))
                        .is_some_and(|m| (m.1 - f64::midpoint(p.1, q.1)).abs() > 12.0)
                        && p.1.min(q.1) < plot.area.y + plot.area.h
                        && p.1.max(q.1) > plot.area.y
                    {
                        bent += 1;
                    }
                    if (p.1 - q.1).abs() > SMALLEST_JUMP
                        && let Some((left, right)) = jump(&page, px, x)
                    {
                        run.push(left);
                        runs.push(std::mem::take(&mut run));
                        run.push(right);
                    }
                }
                (Some(_), None) => {
                    run.extend(edge(&page, px, x));
                    runs.push(std::mem::take(&mut run));
                }
                (None, Some(_)) => run.extend(edge(&page, x, px)),
                (None, None) => {}
            }
        }
        run.extend(here);
        last = Some((x, here));
    }
    runs.push(run);
    if seen > 0 && bent * 12 > seen {
        return Err(
            "it changes too fast to draw over this range; use a narrower \"x\" range".into(),
        );
    }
    let visible = runs.iter().any(|r| !clip_run(r, plot.area).is_empty());
    if !visible {
        return Err("no part of it is inside the plane; check the \"x\" and \"y\" ranges".into());
    }
    Ok(runs)
}

type PagePoint = (f64, f64);

/// Narrows down a jump between `a` and `b`. Returns its two sides, or `None` for a steep but
/// unbroken stretch.
fn jump(
    page: &impl Fn(f64) -> Option<PagePoint>,
    mut a: f64,
    mut b: f64,
) -> Option<(PagePoint, PagePoint)> {
    let (mut pa, mut pb) = (page(a)?, page(b)?);
    for _ in 0..48 {
        let m = f64::midpoint(a, b);
        let Some(pm) = page(m) else {
            return Some((pa, pb));
        };
        if (pm.1 - pa.1).abs() > (pb.1 - pm.1).abs() {
            (b, pb) = (m, pm);
        } else {
            (a, pa) = (m, pm);
        }
    }
    ((pa.1 - pb.1).abs() > SMALLEST_JUMP).then_some((pa, pb))
}

/// Last defined place between `inside`, where the function has a value, and `outside`.
fn edge(
    page: &impl Fn(f64) -> Option<PagePoint>,
    mut inside: f64,
    mut outside: f64,
) -> Option<PagePoint> {
    for _ in 0..48 {
        let m = f64::midpoint(inside, outside);
        if page(m).is_some() {
            inside = m;
        } else {
            outside = m;
        }
    }
    page(inside)
}

/// Cuts a run to the plane.
fn clip_run(run: &[PagePoint], area: Rect) -> Vec<Vec<PagePoint>> {
    let mut out: Vec<Vec<PagePoint>> = Vec::new();
    let mut piece: Vec<PagePoint> = Vec::new();
    for w in run.windows(2) {
        let Some((a, b)) = clip(w[0], w[1], area) else {
            out.push(std::mem::take(&mut piece));
            continue;
        };
        let joined = piece
            .last()
            .is_some_and(|p: &PagePoint| (p.0 - a.0).abs() < 1e-6 && (p.1 - a.1).abs() < 1e-6);
        if !joined {
            out.push(std::mem::take(&mut piece));
            piece.push(a);
        }
        piece.push(b);
    }
    out.push(piece);
    // A step that starts exactly at the edge leaves a speck, not a line.
    out.retain(|p| p.len() > 1 && p.iter().any(|q| (q.0 - p[0].0).hypot(q.1 - p[0].1) > 0.5));
    out
}

fn shade(c: &mut Canvas, plot: &Plot, shade: Shade, runs: &[Vec<PagePoint>]) {
    let a = plot.area;
    let base = match shade {
        Shade::None => return,
        Shade::Above => a.y,
        Shade::Below => a.y + a.h,
        Shade::Axis => plot.sy(0.0).clamp(a.y, a.y + a.h),
    };
    for run in runs {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            continue;
        };
        let mut shape = vec![(first.0, base)];
        shape.extend(run.iter().map(|p| (p.0, p.1.clamp(a.y, a.y + a.h))));
        shape.push((last.0, base));
        c.tint(&shape);
    }
}

#[cfg(test)]
mod tests {
    use crate::figures::{Figure, render};

    fn plane(rest: &str) -> Result<Figure, String> {
        render(&format!("{{\"kind\":\"plane\",\"title\":\"t\",{rest}}}"))
    }

    fn polylines(svg: &str) -> Vec<Vec<(f64, f64)>> {
        svg.lines()
            .filter_map(|l| l.strip_prefix("<polyline points=\""))
            .map(|l| {
                l.split('"')
                    .next()
                    .unwrap()
                    .split(' ')
                    .map(|p| {
                        let (x, y) = p.split_once(',').unwrap();
                        (x.parse().unwrap(), y.parse().unwrap())
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_zero_axes_cross_at_the_origin() {
        let fig = plane(r#""x":[-5,5],"y":[-6,6],"points":[[0,0]]"#).unwrap();
        let attr = |line: &str, name: &str| -> f64 {
            let rest = line.split(&format!(" {name}=\"")).nth(1).unwrap();
            rest.split('"').next().unwrap().parse().unwrap()
        };
        let dot = fig.svg.lines().find(|l| l.starts_with("<circle")).unwrap();
        let (cx, cy) = (attr(dot, "cx"), attr(dot, "cy"));
        let axes: Vec<&str> = fig
            .svg
            .lines()
            .filter(|l| l.starts_with("<line") && l.contains("stroke-width=\"2\""))
            .collect();
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        let level = |l: &&str| near(attr(l, "y1"), cy) && near(attr(l, "y2"), cy);
        let upright = |l: &&str| near(attr(l, "x1"), cx) && near(attr(l, "x2"), cx);
        assert!(
            axes.iter().any(level) && axes.iter().any(upright),
            "{axes:?}"
        );
    }

    #[test]
    fn a_point_on_the_curve_is_drawn_on_the_curve() {
        let fig = plane(r#""x":[-5,5],"y":[-6,6],"functions":[{"expr":"x^2-4"}],"points":[[3,5]]"#)
            .unwrap();
        let dot = fig.svg.lines().find(|l| l.starts_with("<circle")).unwrap();
        let num = |name: &str| -> f64 {
            dot.split(&format!("{name}=\""))
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let (x, y) = (num("cx"), num("cy"));
        let curve = &polylines(&fig.svg)[0];
        let near = curve.windows(2).any(|w| {
            w[0].0 <= x
                && x <= w[1].0
                && (w[0].1.min(w[1].1) - 1.0..=w[0].1.max(w[1].1) + 1.0).contains(&y)
        });
        assert!(near, "({x}, {y})");
    }

    #[test]
    fn asymptotes_and_steps_are_never_joined() {
        for (expr, pieces) in [("1/x", 2), ("tan(x)", 3), ("floor(x)", 8), ("x^3", 1)] {
            let fig = plane(&format!(
                "\"x\":[-4,4],\"y\":[-5,5],\"functions\":[{{\"expr\":\"{expr}\"}}]"
            ))
            .unwrap();
            assert_eq!(polylines(&fig.svg).len(), pieces, "{expr}");
        }
    }

    #[test]
    fn a_half_defined_curve_reaches_its_edge() {
        let fig = plane(r#""x":[-3,9],"y":[-1,4],"functions":[{"expr":"sqrt(x-0.123)"}]"#).unwrap();
        let curve = &polylines(&fig.svg)[0];
        let zero = curve[0].1;
        // The y axis has 5 units; the start is on y = 0, four fifths of the way down.
        let (top, bottom) = curve
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        assert!((zero - bottom).abs() < 0.1 && top < bottom);
    }

    #[test]
    fn false_or_empty_pictures_are_refused() {
        for (rest, want) in [
            (r#""functions":[{"expr":"sin(1000x)"}]"#, "too fast"),
            (
                r#""x":[0,1],"y":[0,1],"functions":[{"expr":"x+50"}]"#,
                "no part",
            ),
            (r#""functions":[{"expr":"sqrt(-1-x^2)"}]"#, "no part"),
            (r#""x":[0,5],"y":[0,5],"points":[[9,9]]"#, "outside"),
            (r#""x":[5,0]"#, "low to high"),
            (r#""lines":[{"slope":1}]"#, "intercept"),
            (r#""lines":[{"through":[[1,1],[1,1]]}]"#, "same"),
            (r#""functions":[{"expr":"system(x)"}]"#, "not known"),
        ] {
            let err = plane(rest).unwrap_err();
            assert!(err.contains(want), "{rest}: {err}");
        }
    }

    #[test]
    fn lines_shapes_and_awkward_ranges_draw() {
        for rest in [
            r#""lines":[{"x":3},{"slope":"-2/3","intercept":-1,"label":"m"},{"through":[[0,0],[2,5]]}]"#,
            r#""polygons":[{"points":[[1,1],[4,1],[1,5]],"label":"T"}],"segments":[{"from":[0,0],"to":[-3,-3],"label":"v","arrow":true}]"#,
            r#""functions":[{"expr":"exp(x)"}]"#,
            r#""functions":[{"expr":"x^2","shade":"above","dashed":true}]"#,
            r#""x":[0,4],"functions":[{"expr":"x^2","domain":[1,3],"shade":"axis"}]"#,
            r#""points":[[1000000,0.001]]"#,
            r#""points":[]"#,
            r#""x":["-2*pi","2*pi"],"functions":[{"expr":"sin(x)"},{"expr":"cos(x)"}]"#,
        ] {
            plane(rest).unwrap_or_else(|e| panic!("{rest}: {e}"));
        }
        let fig = plane(r#""lines":[{"slope":"-2/3","intercept":-1}]"#).unwrap();
        assert!(
            fig.alt.contains("y = \u{2212}(2/3)x \u{2212} 1"),
            "{}",
            fig.alt
        );
    }
}
