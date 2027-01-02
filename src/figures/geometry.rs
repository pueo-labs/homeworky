//! Triangles, rectangles, circles and angles, drawn to scale from solved measures.

use std::f64::consts::PI;

use super::canvas::{
    Anchor, Canvas, INK, MARGIN, Rect, SIZE, STYLES, WIDTH, label_box, px, text_width, wrap,
};
use super::claims::{claim, contradicts};
use super::number::{show, show_rounded};
use super::spec::Fields;
use super::{Drawn, top};
use crate::json::JsonValue;

type P = (f64, f64);

const FILL: &str = "#eaf1f8";
const SIDE_KEYS: [&str; 3] = ["a", "b", "c"];
const ANGLE_KEYS: [&str; 3] = ["A", "B", "C"];
const DEG: &str = "\u{b0}";

/// Three sides and the three opposite angles in degrees.
#[derive(Clone, Copy, Debug)]
struct Solved {
    sides: [f64; 3],
    angles: [f64; 3],
}

#[derive(Clone, Copy, Debug, Default)]
struct Given {
    sides: [Option<f64>; 3],
    angles: [Option<f64>; 3],
}

impl Given {
    fn count(&self) -> usize {
        self.sides.iter().chain(&self.angles).flatten().count()
    }

    /// First given measure that `t` contradicts by more than rounding explains, as a message.
    fn conflict(&self, t: &Solved) -> Option<String> {
        let spread = self.spread(t);
        for i in 0..3 {
            if let Some(s) = self.sides[i]
                && (s - t.sides[i]).abs() > half_unit(s).min(s * 0.01) + spread.sides[i] + s * 1e-6
            {
                return Some(format!(
                    "side {} is given as {}, but the other measures make it {}",
                    SIDE_KEYS[i],
                    show(s),
                    show_rounded(t.sides[i], 3)
                ));
            }
            if let Some(a) = self.angles[i]
                && (a - t.angles[i]).abs() > angle_rounding(a) + spread.angles[i] + 1e-6
            {
                return Some(format!(
                    "angle {} is given as {}{DEG}, but the other measures make it {}{DEG}",
                    ANGLE_KEYS[i],
                    show(a),
                    show_rounded(t.angles[i], 2)
                ));
            }
        }
        None
    }

    /// How far each measure of `t` can move when the given measures are rounded numbers.
    fn spread(&self, t: &Solved) -> Solved {
        let mut out = Solved {
            sides: [0.0; 3],
            angles: [0.0; 3],
        };
        for k in 0..6 {
            let mut moved = *self;
            let slot = if k < 3 {
                &mut moved.sides[k]
            } else {
                &mut moved.angles[k - 3]
            };
            let Some(v) = *slot else { continue };
            let by = if k >= 3 {
                angle_rounding(v)
            } else if v.fract() == 0.0 {
                // Whole side lengths are taken as exact.
                0.0
            } else {
                half_unit(v)
            };
            if by == 0.0 {
                continue;
            }
            *slot = Some(v + by);
            let far = |s: &Solved| {
                (0..3)
                    .map(|i| (s.angles[i] - t.angles[i]).abs())
                    .sum::<f64>()
            };
            let Some(near) = candidates(&moved)
                .ok()
                .and_then(|all| all.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))))
            else {
                continue;
            };
            for i in 0..3 {
                out.sides[i] += (near.sides[i] - t.sides[i]).abs();
                out.angles[i] += (near.angles[i] - t.angles[i]).abs();
            }
        }
        out
    }
}

/// Half a unit of the last decimal a number is written with.
fn half_unit(v: f64) -> f64 {
    let text = v.to_string();
    let decimals = text.split_once('.').map_or(0, |(_, d)| d.len());
    0.5 * 10f64.powi(-i32::try_from(decimals).unwrap_or(0))
}

/// How far an angle may be rounded. A right angle is meant exactly.
fn angle_rounding(a: f64) -> f64 {
    if (a - 90.0).abs() < 1e-9 {
        0.0
    } else {
        half_unit(a)
    }
}

fn cos_deg(d: f64) -> f64 {
    d.to_radians().cos()
}

fn sin_deg(d: f64) -> f64 {
    d.to_radians().sin()
}

fn from_sides(sides: [f64; 3]) -> Solved {
    let angle = |i: usize| {
        let (a, b, c) = (sides[i], sides[(i + 1) % 3], sides[(i + 2) % 3]);
        // Law of cosines, divided through so large and tiny sides do not overflow.
        (f64::midpoint(b / c, c / b) - a / b * (a / c) / 2.0)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    };
    // The third angle comes from the sum, so the three always add up to 180.
    let (x, y) = (angle(0), angle(1));
    Solved {
        sides,
        angles: [x, y, 180.0 - x - y],
    }
}

/// Every triangle that fits three of the given measures.
fn candidates(g: &Given) -> Result<Vec<Solved>, String> {
    // With a right angle and its two legs, the third side is a rounded result, not a measure.
    if g.sides.iter().all(Option::is_some)
        && let Some(k) = (0..3).find(|k| g.angles[*k].is_some_and(|a| (a - 90.0).abs() < 1e-9))
    {
        let mut legs = Given::default();
        (legs.sides, legs.angles[k]) = (g.sides, Some(90.0));
        legs.sides[k] = None;
        return candidates(&legs);
    }
    if let [Some(a), Some(b), Some(c)] = g.sides {
        let mut sorted = [a, b, c];
        sorted.sort_by(f64::total_cmp);
        if sorted[0] + sorted[1] <= sorted[2] * (1.0 + 1e-12) {
            return Err(format!(
                "no triangle has sides {}, {} and {}: the two shorter sides together ({}) must be longer than the longest ({})",
                show(a),
                show(b),
                show(c),
                show(sorted[0] + sorted[1]),
                show(sorted[2])
            ));
        }
        return Ok(vec![from_sides([a, b, c])]);
    }
    let known: Vec<usize> = (0..3).filter(|i| g.angles[*i].is_some()).collect();
    if known.len() >= 2 {
        let mut angles = g.angles;
        if known.len() == 2 {
            let missing = 3 - known[0] - known[1];
            let sum: f64 = angles.iter().flatten().sum();
            angles[missing] = Some(180.0 - sum);
        }
        let angles = angles.map(|a| a.unwrap_or(0.0));
        let sum: f64 = angles.iter().sum();
        let rounding: f64 = g.angles.iter().flatten().map(|a| angle_rounding(*a)).sum();
        if angles.iter().any(|a| *a <= 0.0) || (sum - 180.0).abs() > rounding.min(0.6) + 1e-9 {
            return Err(format!(
                "the angles of a triangle add up to 180{DEG}; these do not leave a triangle ({})",
                known
                    .iter()
                    .map(|i| format!("{} = {}{DEG}", ANGLE_KEYS[*i], show(angles[*i])))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let i = (0..3)
            .find(|i| g.sides[*i].is_some())
            .ok_or("angles alone do not fix the size; give at least one side")?;
        let ratio = g.sides[i].unwrap_or(1.0) / sin_deg(angles[i]);
        return Ok(vec![Solved {
            sides: angles.map(|a| ratio * sin_deg(a)),
            angles,
        }]);
    }
    let Some(k) = known.first().copied() else {
        return Err(NEED.into());
    };
    let angle = g.angles[k].unwrap_or(0.0);
    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
    if let (Some(p), Some(q)) = (g.sides[i], g.sides[j]) {
        // Two sides and the angle between them.
        let third = (p - q).hypot(2.0 * (p * q).sqrt() * sin_deg(angle / 2.0));
        let mut sides = [0.0; 3];
        (sides[i], sides[j], sides[k]) = (p, q, third);
        return Ok(vec![from_sides(sides)]);
    }
    // The side across from the angle and one more side: none, one or two triangles.
    let opposite = g.sides[k].ok_or(NEED)?;
    let (near, other) = if g.sides[i].is_some() { (i, j) } else { (j, i) };
    let side = g.sides[near].ok_or(NEED)?;
    let base = side * cos_deg(angle);
    let height = side * sin_deg(angle);
    let room = opposite * opposite - height * height;
    if room < -opposite * opposite * 1e-9 {
        return Err(format!(
            "no triangle fits: side {} is {}, too short to reach the other side (at least {} is needed)",
            SIDE_KEYS[k],
            show(opposite),
            show_rounded(height, 3)
        ));
    }
    let root = room.max(0.0).sqrt();
    let mut out = Vec::new();
    for third in [base + root, base - root] {
        if third > side * 1e-9 && (out.is_empty() || root > side * 1e-6) {
            let mut sides = [0.0; 3];
            (sides[k], sides[near], sides[other]) = (opposite, side, third);
            out.push(from_sides(sides));
        }
    }
    if out.is_empty() {
        return Err(format!(
            "no triangle fits: side {} is too short for that angle",
            SIDE_KEYS[k]
        ));
    }
    Ok(out)
}

const NEED: &str = "a triangle needs three measures with at least one side: sides a, b, c and the angles A, B, C across from them";

fn solve(g: &Given) -> Result<Solved, String> {
    if g.count() < 3 {
        return Err(NEED.into());
    }
    if let Some(i) = (0..3).find(|i| g.angles[*i].is_some_and(|a| a <= 0.0 || a >= 180.0)) {
        return Err(format!(
            "angle {} must be between 0{DEG} and 180{DEG}",
            ANGLE_KEYS[i]
        ));
    }
    let all = candidates(g)?;
    let fitting: Vec<Solved> = all
        .iter()
        .filter(|t| g.conflict(t).is_none())
        .copied()
        .collect();
    match fitting[..] {
        [one] => Ok(one),
        [] => Err(all
            .first()
            .and_then(|t| g.conflict(t))
            .unwrap_or_else(|| NEED.into())),
        [x, y, ..] => {
            let i = (0..3).find(|i| g.angles[*i].is_none()).unwrap_or(0);
            Err(format!(
                "two different triangles fit these measures (angle {} can be {}{DEG} or {}{DEG}); give one more side or angle",
                ANGLE_KEYS[i],
                show_rounded(x.angles[i], 1),
                show_rounded(y.angles[i], 1)
            ))
        }
    }
}

const TRIANGLE_FIELDS: [&str; 10] = [
    "a",
    "b",
    "c",
    "A",
    "B",
    "C",
    "unit",
    "labels",
    "vertices",
    "show_computed",
];

pub(super) fn triangle(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    draw_triangle(value, title, false)
}

pub(super) fn right_triangle(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    draw_triangle(value, title, true)
}

fn read_given(f: &Fields<'_>, right: bool) -> Result<Given, String> {
    let mut g = Given::default();
    for i in 0..3 {
        g.sides[i] = f.length(SIDE_KEYS[i])?;
        g.angles[i] = f.num(ANGLE_KEYS[i])?.map(|n| n.value);
    }
    if right {
        if g.angles[2].is_some_and(|c| (c - 90.0).abs() > 1e-9) {
            return Err(format!(
                "in a right triangle angle C is the 90{DEG} angle; a and b are the legs and c is the hypotenuse"
            ));
        }
        g.angles[2] = Some(90.0);
        if g.count() < 3 {
            return Err("a right triangle needs two measures with at least one side: legs a and b, hypotenuse c, angles A and B".into());
        }
        if let (Some(leg), Some(c)) = (g.sides[0].or(g.sides[1]), g.sides[2])
            && leg >= c
        {
            return Err(format!(
                "a leg ({}) must be shorter than the hypotenuse ({})",
                show(leg),
                show(c)
            ));
        }
    }
    Ok(g)
}

/// A label for one measure, checked against its value when it is a number.
fn checked_label(
    labels: Option<&Fields<'_>>,
    key: &str,
    value: f64,
) -> Result<Option<String>, String> {
    let Some(text) = labels
        .map(|l| l.text(key))
        .transpose()?
        .filter(|t| !t.is_empty())
    else {
        return Ok(None);
    };
    let is_angle = ANGLE_KEYS.contains(&key);
    if claim(&text).is_some_and(|c| {
        !(if is_angle {
            c.allows_angle(value)
        } else {
            c.allows(value)
        })
    }) {
        return Err(format!(
            "{key} is labeled {text}, but it is {}",
            show_rounded(value, 2)
        ));
    }
    Ok(Some(text))
}

struct TriangleText {
    sides: [String; 3],
    angles: [String; 3],
    vertices: [String; 3],
}

fn triangle_text(
    f: &Fields<'_>,
    g: &Given,
    t: &Solved,
    right: bool,
) -> Result<TriangleText, String> {
    let unit = f.text("unit")?;
    let all = f.flag("show_computed")?.unwrap_or(false);
    let keys: Vec<&str> = SIDE_KEYS.iter().chain(&ANGLE_KEYS).copied().collect();
    let labels = f
        .raw("labels")
        .map(|v| Fields::new(v, "\"labels\"", &keys))
        .transpose()?;
    let mut out = TriangleText {
        sides: Default::default(),
        angles: Default::default(),
        vertices: ["A".into(), "B".into(), "C".into()],
    };
    for i in 0..3 {
        out.sides[i] = match checked_label(labels.as_ref(), SIDE_KEYS[i], t.sides[i])? {
            Some(text) => text,
            None => match g.sides[i] {
                Some(s) => with_unit(&show(s), &unit),
                None if all => with_unit(&show_rounded(t.sides[i], 2), &unit),
                None => String::new(),
            },
        };
        let square = (t.angles[i] - 90.0).abs() < 1e-6;
        out.angles[i] = match checked_label(labels.as_ref(), ANGLE_KEYS[i], t.angles[i])? {
            Some(text) => text,
            // A right angle is shown by its square corner mark.
            None if square => String::new(),
            None => match g.angles[i] {
                Some(a) => format!("{}{DEG}", show(a)),
                None if all && !(right && i == 2) => {
                    format!("{}{DEG}", show_rounded(t.angles[i], 1))
                }
                None => String::new(),
            },
        };
    }
    let names = f.list("vertices", 3)?;
    if !names.is_empty() {
        if names.len() != 3 {
            return Err("\"vertices\" needs three names, for A, B and C in that order".into());
        }
        for (slot, v) in out.vertices.iter_mut().zip(names) {
            *slot = super::spec::label(v, "a name in \"vertices\"")?;
        }
    }
    Ok(out)
}

fn with_unit(number: &str, unit: &str) -> String {
    if unit.is_empty() {
        number.to_owned()
    } else {
        format!("{number} {unit}")
    }
}

/// Distance from a point to the center of a `w` by `h` box that just clears it along `dir`.
fn reach(dir: P, (w, h): P) -> f64 {
    dir.0.abs().mul_add(w / 2.0, dir.1.abs() * h / 2.0)
}

fn unit_vector(a: P, b: P) -> P {
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-12);
    ((b.0 - a.0) / len, (b.1 - a.1) / len)
}

fn draw_triangle(value: &JsonValue, title: &str, right: bool) -> Result<Drawn, String> {
    let f = top(value, &TRIANGLE_FIELDS)?;
    let g = read_given(&f, right)?;
    let t = solve(&g)?;
    let smallest = t.angles.iter().copied().fold(f64::MAX, f64::min);
    if smallest < 2.0 {
        return Err(format!(
            "the triangle is right, but its smallest angle is {}{DEG}, too thin to draw to scale",
            show_rounded(smallest, 2)
        ));
    }
    let text = triangle_text(&f, &g, &t, right)?;
    let mut c = Canvas::new(title);

    // A right triangle stands on its leg with the square corner at the lower left. Others stand
    // on side c with A at the left.
    let [a, b, cc] = t.sides;
    let raw: [P; 3] = if right {
        [(0.0, b), (a, 0.0), (0.0, 0.0)]
    } else {
        let (x, y) = (b * cos_deg(t.angles[0]), b * sin_deg(t.angles[0]));
        [(0.0, 0.0), (cc, 0.0), (x, y)]
    };
    let min_x = raw.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let max_x = raw.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let max_y = raw.iter().map(|p| p.1).fold(0.0, f64::max);
    let widest = text
        .sides
        .iter()
        .chain(&text.vertices)
        .map(|s| text_width(s, SIZE))
        .fold(0.0, f64::max);
    let room = (WIDTH - 2.0 * (MARGIN + 24.0 + widest)).max(220.0);
    let scale = (room / (max_x - min_x)).min(330.0 / max_y);
    let left = (WIDTH - (max_x - min_x) * scale) / 2.0;
    let floor = c.top + 44.0 + max_y * scale;
    let pts = raw.map(|p| {
        (
            (p.0 - min_x).mul_add(scale, left),
            p.1.mul_add(-scale, floor),
        )
    });

    c.polygon(&pts, FILL, INK, 2.8);
    triangle_angles(&mut c, &pts, &t, &text)?;
    triangle_sides(&mut c, &pts, &text);

    let mut shown = Vec::new();
    for i in 0..3 {
        if !text.sides[i].is_empty() {
            let (p, q) = (&text.vertices[(i + 1) % 3], &text.vertices[(i + 2) % 3]);
            shown.push(format!("side {p}{q} labeled {}", text.sides[i]));
        }
        if (t.angles[i] - 90.0).abs() < 1e-6 {
            shown.push(format!("a right angle at {}", text.vertices[i]));
        }
        if !text.angles[i].is_empty() {
            shown.push(format!(
                "angle {} labeled {}",
                text.vertices[i], text.angles[i]
            ));
        }
    }
    let bottom = (floor + 16.0).max(c.lowest_label()) + 18.0;
    let kind = if right { "Right triangle" } else { "Triangle" };
    Ok(Drawn {
        canvas: c,
        bottom,
        alt: format!(
            "{kind} {} drawn to scale with {}.",
            text.vertices.join(""),
            super::join_words(&shown)
        ),
    })
}

fn triangle_sides(c: &mut Canvas, pts: &[P; 3], text: &TriangleText) {
    let center = (
        (pts[0].0 + pts[1].0 + pts[2].0) / 3.0,
        (pts[0].1 + pts[1].1 + pts[2].1) / 3.0,
    );
    for (i, label) in text.sides.iter().enumerate() {
        if label.is_empty() {
            continue;
        }
        let (p, q) = (pts[(i + 1) % 3], pts[(i + 2) % 3]);
        let along = unit_vector(p, q);
        let mid = (f64::midpoint(p.0, q.0), f64::midpoint(p.1, q.1));
        let mut out = (-along.1, along.0);
        if (center.0 - mid.0) * out.0 + (center.1 - mid.1) * out.1 > 0.0 {
            out = (-out.0, -out.1);
        }
        let size = label_box(label);
        // Normally right next to the side; farther out when a corner label is in the way.
        let near = reach(out, size) + 9.0;
        let spots: Vec<P> = (0..12)
            .map(|k| f64::from(k).mul_add(5.0, near))
            .map(|d| (out.0.mul_add(d, mid.0), out.1.mul_add(d, mid.1)))
            .collect();
        let at = spots
            .iter()
            .find(|p| c.is_free(Rect::centered(p.0, p.1, size.0, size.1)))
            .unwrap_or(&spots[0]);
        c.centered_lines(at.0, at.1, SIZE, std::slice::from_ref(label));
    }
}

fn triangle_angles(
    c: &mut Canvas,
    pts: &[P; 3],
    t: &Solved,
    text: &TriangleText,
) -> Result<(), String> {
    for i in 0..3 {
        let here = pts[i];
        let (u, v) = (
            unit_vector(here, pts[(i + 1) % 3]),
            unit_vector(here, pts[(i + 2) % 3]),
        );
        let inward = unit_vector((0.0, 0.0), (u.0 + v.0, u.1 + v.1));
        let mut name = text.vertices[i].clone();
        if (t.angles[i] - 90.0).abs() < 1e-6 {
            corner_mark(c, here, u, v);
        } else if !text.angles[i].is_empty() {
            let side = |j: usize| (pts[j].0 - here.0).hypot(pts[j].1 - here.1);
            let shorter = side((i + 1) % 3).min(side((i + 2) % 3));
            arc(c, here, u, v, (shorter * 0.42).min(30.0));
        }
        let label = &text.angles[i];
        if !label.is_empty() {
            let size = label_box(label);
            let spot = (0..34)
                .map(|k| f64::from(k).mul_add(4.0, 34.0 + reach(inward, size)))
                .map(|d| (inward.0.mul_add(d, here.0), inward.1.mul_add(d, here.1)))
                .find(|p| {
                    let r = Rect::centered(p.0, p.1, size.0, size.1);
                    r.grown(3.0).corners().iter().all(|q| inside(*q, pts)) && c.is_free(r)
                });
            if let Some(p) = spot {
                c.centered_lines(p.0, p.1, SIZE, std::slice::from_ref(label));
            } else if name.is_empty() {
                name.clone_from(label);
            } else {
                // Too narrow inside: write it with the corner name outside.
                name = if label.starts_with('\u{2248}') {
                    format!("{name} {label}")
                } else {
                    format!("{name} = {label}")
                };
            }
        }
        if !name.is_empty() {
            let out = (-inward.0, -inward.1);
            let d = reach(out, label_box(&name)) + 9.0;
            let at = (out.0.mul_add(d, here.0), out.1.mul_add(d, here.1));
            let size = label_box(&name);
            if !c.is_free(Rect::centered(at.0, at.1, size.0, size.1)) {
                return Err(format!("there is no room for the label \"{name}\""));
            }
            c.centered_lines(at.0, at.1, SIZE, &[name]);
        }
    }
    Ok(())
}

fn inside(p: P, t: &[P; 3]) -> bool {
    let side = |a: P, b: P| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    s.iter().all(|v| *v > 0.0) || s.iter().all(|v| *v < 0.0)
}

fn corner_mark(c: &mut Canvas, at: P, u: P, v: P) {
    let s = 17.0;
    let a = (u.0.mul_add(s, at.0), u.1.mul_add(s, at.1));
    let b = (v.0.mul_add(s, at.0), v.1.mul_add(s, at.1));
    let m = (v.0.mul_add(s, a.0), v.1.mul_add(s, a.1));
    c.polyline(&[a, m, b], INK, 1.8, "");
}

/// Arc of radius `r` between two directions, the short way around.
fn arc(c: &mut Canvas, at: P, u: P, v: P, r: f64) {
    let radius = px(r);
    let sweep = u8::from(u.0 * v.1 - u.1 * v.0 > 0.0);
    c.path(
        &format!(
            "M{} {} A{radius} {radius} 0 0 {sweep} {} {}",
            px(u.0.mul_add(r, at.0)),
            px(u.1.mul_add(r, at.1)),
            px(v.0.mul_add(r, at.0)),
            px(v.1.mul_add(r, at.1))
        ),
        "none",
        STYLES[0].color,
        2.0,
    );
}

fn check_ratio(ratio: f64) -> Result<(), String> {
    if !(0.05..=20.0).contains(&ratio) {
        return Err(format!(
            "one side is {} times the other, too thin to draw to scale",
            show_rounded(ratio.max(1.0 / ratio), 0)
        ));
    }
    Ok(())
}

pub(super) fn rectangle(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(
        value,
        &[
            "width",
            "height",
            "unit",
            "labels",
            "diagonal",
            "show_computed",
        ],
    )?;
    let unit = f.text("unit")?;
    let need = |key: &str| -> Result<f64, String> {
        f.length(key)?
            .ok_or_else(|| format!("\"{key}\" is missing"))
    };
    let (w, h) = (need("width")?, need("height")?);
    let labels = f
        .raw("labels")
        .map(|v| Fields::new(v, "\"labels\"", &["width", "height", "diagonal"]))
        .transpose()?;
    let diagonal = f.flag("diagonal")?.unwrap_or(false);
    let d = w.hypot(h);
    let name = |key: &str, v: f64| -> Result<String, String> {
        Ok(checked_label(labels.as_ref(), key, v)?.unwrap_or_else(|| with_unit(&show(v), &unit)))
    };
    let (wide, high) = (name("width", w)?, name("height", h)?);
    let across = match checked_label(labels.as_ref(), "diagonal", d)? {
        Some(t) => t,
        None if f.flag("show_computed")?.unwrap_or(false) => with_unit(&show_rounded(d, 2), &unit),
        None => String::new(),
    };
    if !across.is_empty() && !diagonal {
        return Err("set \"diagonal\": true to label the diagonal".into());
    }
    check_ratio(w / h)?;
    let mut c = Canvas::new(title);
    let side = label_box(&high).0;
    let room = WIDTH - 2.0 * (MARGIN + side + 16.0);
    let scale = (room.min(470.0) / w).min(320.0 / h);
    let r = Rect {
        x: (WIDTH - w * scale) / 2.0,
        y: c.top + 6.0,
        w: w * scale,
        h: h * scale,
    };
    c.rect(r, FILL, INK, 2.8, 0.0);
    for (x, y, dx, dy) in [
        (r.x, r.y, 1.0, 1.0),
        (r.x + r.w, r.y, -1.0, 1.0),
        (r.x, r.y + r.h, 1.0, -1.0),
        (r.x + r.w, r.y + r.h, -1.0, -1.0),
    ] {
        if r.w.min(r.h) > 50.0 {
            corner_mark(&mut c, (x, y), (dx, 0.0), (0.0, dy));
        }
    }
    if diagonal {
        let (a, b) = ((r.x, r.y + r.h), (r.x + r.w, r.y));
        c.dashed_line(a, b, STYLES[0].color, 2.4, "8 5");
        if !across.is_empty() {
            let size = label_box(&across);
            let out = unit_vector((0.0, 0.0), (-r.h, -r.w));
            let d = reach(out, size) + 7.0;
            let at = (
                out.0.mul_add(d, r.x + r.w / 2.0),
                out.1.mul_add(d, r.y + r.h / 2.0),
            );
            let label = Rect::centered(at.0, at.1, size.0, size.1);
            if !label.corners().iter().all(|p| r.contains(*p)) {
                return Err("the rectangle is too thin for a diagonal label".into());
            }
            c.centered_lines(at.0, at.1, SIZE, std::slice::from_ref(&across));
        }
    }
    c.text(r.x + r.w / 2.0, r.y + r.h + 26.0, Anchor::Middle, &wide);
    c.text(
        r.x + r.w + 12.0,
        r.y + r.h / 2.0 + 6.0,
        Anchor::Start,
        &high,
    );
    let extra = match (diagonal, across.is_empty()) {
        (false, _) => String::new(),
        (true, true) => ", with its diagonal".into(),
        (true, false) => format!(", with its diagonal labeled {across}"),
    };
    let bottom = r.y + r.h + 50.0;
    Ok(Drawn {
        canvas: c,
        bottom,
        alt: format!(
            "{} drawn to scale, width labeled {wide} and height labeled {high}{extra}.",
            if (w - h).abs() <= w * 1e-9 {
                "Square"
            } else {
                "Rectangle"
            }
        ),
    })
}

pub(super) fn circle(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["radius", "diameter", "unit", "label", "center"])?;
    let unit = f.text("unit")?;
    let (key, size) = match (f.length("radius")?, f.length("diameter")?) {
        (Some(r), None) => ("radius", r),
        (None, Some(d)) => ("diameter", d),
        _ => return Err("give \"radius\" or \"diameter\", one of them".into()),
    };
    let given = f.text("label")?;
    if contradicts(&given, size) {
        return Err(format!(
            "the {key} is labeled {given}, but it is {}",
            show(size)
        ));
    }
    let text = if given.is_empty() {
        with_unit(&show(size), &unit)
    } else {
        given
    };
    let center_name = f.text("center")?;
    let mut c = Canvas::new(title);
    let r = 145.0;
    let o = (WIDTH / 2.0, c.top + r + 6.0);
    c.circle(o, r, FILL, INK, 2.8);
    let color = STYLES[0].color;
    let start = if key == "radius" { o } else { (o.0 - r, o.1) };
    c.line(start, (o.0 + r, o.1), color, 2.8);
    c.circle(o, 4.5, INK, INK, 1.0);
    let mid = if key == "radius" { o.0 + r / 2.0 } else { o.0 };
    let length = if key == "radius" { r } else { 2.0 * r };
    if text_width(&text, SIZE) <= length - 14.0 {
        c.text(mid, o.1 - 10.0, Anchor::Middle, &text);
    } else {
        // Too long for the line: write it beside the circle, next to the end of the line.
        let lines = wrap(&text, SIZE, WIDTH / 2.0 - r - MARGIN - 10.0);
        let first = o.1 + 6.0 - (lines.len() as f64 - 1.0) * SIZE * 0.6;
        for (i, line) in lines.iter().enumerate() {
            let y = (SIZE * 1.2).mul_add(i as f64, first);
            c.text(o.0 + r + 10.0, y, Anchor::Start, line);
        }
    }
    if !center_name.is_empty() {
        c.text(o.0 - 4.0, o.1 + 26.0, Anchor::Middle, &center_name);
    }
    let center = if center_name.is_empty() {
        String::new()
    } else {
        format!(" and center {center_name}")
    };
    Ok(Drawn {
        canvas: c,
        bottom: o.1 + r + 26.0,
        alt: format!("Circle with {key} labeled {text}{center}."),
    })
}

struct Wedge {
    degrees: f64,
    label: String,
    shown: String,
}

fn read_wedges(f: &Fields<'_>) -> Result<Vec<Wedge>, String> {
    let mut wedges = Vec::new();
    for (i, v) in f.need_list("angles", 8)?.iter().enumerate() {
        let at = format!("angle {}", i + 1);
        let w = if v.as_object().is_some() {
            let p = Fields::new(v, &at, &["degrees", "label"])?;
            (p.need_num("degrees")?.value, p.text("label")?)
        } else {
            (super::spec::number(v, &at)?.value, String::new())
        };
        if w.0 <= 0.0 || w.0 > 360.0 {
            return Err(format!(
                "{at} must be more than 0{DEG} and at most 360{DEG}"
            ));
        }
        if claim(&w.1).is_some_and(|c| !c.allows_angle(w.0)) {
            return Err(format!(
                "{at} is labeled {}, but it is {}{DEG}",
                w.1,
                show(w.0)
            ));
        }
        let shown = if w.1.is_empty() {
            format!("{}{DEG}", show(w.0))
        } else {
            w.1.clone()
        };
        wedges.push(Wedge {
            degrees: w.0,
            label: w.1,
            shown,
        });
    }
    Ok(wedges)
}

pub(super) fn angles(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["angles", "vertex", "rays"])?;
    let wedges = read_wedges(&f)?;
    let total: f64 = wedges.iter().map(|w| w.degrees).sum();
    if total > 360.0 + 1e-6 {
        return Err(format!(
            "the angles add up to {}{DEG}, more than a full turn",
            show(total)
        ));
    }
    let full = total > 360.0 - 1e-6;
    let ray_count = wedges.len() + usize::from(!full);
    let rays: Vec<String> = f
        .list("rays", 9)?
        .iter()
        .map(|v| super::spec::label(v, "a name in \"rays\""))
        .collect::<Result<_, _>>()?;
    if !rays.is_empty() && rays.len() != ray_count {
        return Err(format!(
            "\"rays\" needs {ray_count} names, one for each ray"
        ));
    }
    let vertex = f.text("vertex")?;

    let mut c = Canvas::new(title);
    let len = 205.0;
    let heights = (0..=72).map(|k| f64::from(k) * total / 72.0);
    let (up, down) = heights.fold((0.0f64, 0.0f64), |(u, d), a| {
        let s = sin_deg(a) * len;
        (u.max(s), d.max(-s))
    });
    let o = (WIDTH / 2.0, c.top + up + 30.0);
    let spot = |deg: f64, r: f64| {
        let a = deg * PI / 180.0;
        (o.0 + r * a.cos(), o.1 - r * a.sin())
    };
    let mut turn = 0.0;
    let mut edges = vec![0.0];
    for w in &wedges {
        turn += w.degrees;
        edges.push(turn);
    }
    if full {
        edges.pop();
    }
    for (i, deg) in edges.iter().enumerate() {
        let tip = spot(*deg, len);
        c.line(o, tip, INK, 2.8);
        c.arrowhead(o, spot(*deg, len + 6.0), INK);
        if let Some(name) = rays.get(i).filter(|n| !n.is_empty()) {
            let dir = unit_vector(o, tip);
            let r = len + 14.0 + reach(dir, label_box(name));
            let p = spot(*deg, r);
            c.centered_lines(p.0, p.1, SIZE, std::slice::from_ref(name));
        }
    }
    draw_wedges(&mut c, &wedges, o, len, &vertex, &edges)?;
    c.circle(o, 4.5, INK, INK, 1.0);
    let bottom = (o.1 + down + 20.0).max(c.lowest_label() + 20.0);
    let parts: Vec<String> = wedges
        .iter()
        .map(|w| {
            if w.label.is_empty() || claim(&w.label).is_some() {
                w.shown.clone()
            } else {
                // The picture does not give an unknown away, so the alt text does not either.
                format!("one labeled {}", w.label)
            }
        })
        .collect();
    let at = if vertex.is_empty() {
        String::new()
    } else {
        format!(" at {vertex}")
    };
    let sum = if full {
        " around a full turn"
    } else if (total - 180.0).abs() < 1e-6 && wedges.len() > 1 {
        " that together make a straight line"
    } else {
        ""
    };
    let noun = if wedges.len() == 1 {
        "Angle"
    } else {
        "Angles side by side"
    };
    Ok(Drawn {
        canvas: c,
        bottom,
        alt: format!(
            "{noun}{at}{sum}, drawn to scale: {}.",
            super::join_words(&parts)
        ),
    })
}

fn draw_wedges(
    c: &mut Canvas,
    wedges: &[Wedge],
    o: P,
    len: f64,
    vertex: &str,
    edges: &[f64],
) -> Result<(), String> {
    let spot = |deg: f64, r: f64| {
        let a = deg * PI / 180.0;
        (o.0 + r * a.cos(), o.1 - r * a.sin())
    };
    let mut start = 0.0;
    for (i, w) in wedges.iter().enumerate() {
        let end = start + w.degrees;
        let mid = f64::midpoint(start, end);
        // Neighbors get different radii, so it is clear which arc belongs to which angle.
        let r = if i % 2 == 0 { 42.0 } else { 54.0 };
        if (w.degrees - 90.0).abs() < 1e-9 {
            corner_mark(
                c,
                o,
                unit_vector(o, spot(start, 10.0)),
                unit_vector(o, spot(end, 10.0)),
            );
        } else if w.degrees > 359.999 {
            c.circle(o, r, "none", STYLES[0].color, 2.0);
        } else {
            let (a, b) = (spot(start, r), spot(end, r));
            let large = u8::from(w.degrees > 180.0);
            c.path(
                &format!(
                    "M{} {} A{r} {r} 0 {large} 0 {} {}",
                    px(a.0),
                    px(a.1),
                    px(b.0),
                    px(b.1)
                ),
                "none",
                STYLES[0].color,
                2.0,
            );
        }
        let size = label_box(&w.shown);
        let clear = |p: P| {
            let rect = Rect::centered(p.0, p.1, size.0, size.1).grown(3.0);
            c.is_free(rect) && !edges.iter().any(|e| crosses(rect, o, spot(*e, len + 8.0)))
        };
        let place = (0..50)
            .map(|k| {
                let near = r + 5.0 + reach(unit_vector(o, spot(mid, 1.0)), size);
                spot(mid, f64::from(k).mul_add(4.0, near))
            })
            .find(|p| clear(*p))
            .ok_or_else(|| {
                format!(
                    "there is no room for the label \"{}\" in a {}{DEG} angle",
                    w.shown,
                    show(w.degrees)
                )
            })?;
        c.centered_lines(place.0, place.1, SIZE, std::slice::from_ref(&w.shown));
        start = end;
    }
    if !vertex.is_empty() {
        let size = label_box(vertex);
        // Try the open side first, or the widest angle of a full turn, then all around.
        let open = if start < 359.0 {
            f64::midpoint(start, 360.0)
        } else {
            let widest = (0..wedges.len())
                .max_by(|a, b| wedges[*a].degrees.total_cmp(&wedges[*b].degrees))
                .unwrap_or(0);
            edges[widest] + wedges[widest].degrees / 2.0
        };
        let place = (0..24)
            .map(|k| spot(f64::from(k).mul_add(15.0, open), 24.0 + size.0 / 2.0))
            .find(|p| {
                let rect = Rect::centered(p.0, p.1, size.0, size.1);
                c.is_free(rect) && !edges.iter().any(|e| crosses(rect, o, spot(*e, len)))
            })
            .ok_or_else(|| format!("there is no room for the vertex name \"{vertex}\""))?;
        c.centered_lines(place.0, place.1, SIZE, &[vertex.to_owned()]);
    }
    Ok(())
}

fn crosses(r: Rect, a: P, b: P) -> bool {
    super::plot::clip(a, b, r).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figures::{Figure, render};

    fn draw(kind: &str, rest: &str) -> Result<Figure, String> {
        render(&format!("{{\"kind\":\"{kind}\",\"title\":\"t\",{rest}}}"))
    }

    fn corners(svg: &str) -> Vec<P> {
        svg.lines()
            .find_map(|l| l.strip_prefix("<polygon points=\""))
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .split(' ')
            .map(|p| {
                let (x, y) = p.split_once(',').unwrap();
                (x.parse().unwrap(), y.parse().unwrap())
            })
            .collect()
    }

    /// Side lengths a, b and c measured on the page.
    fn measured(svg: &str) -> [f64; 3] {
        let p = corners(svg);
        let d = |i: usize, j: usize| (p[i].0 - p[j].0).hypot(p[i].1 - p[j].1);
        [d(1, 2), d(2, 0), d(0, 1)]
    }

    #[test]
    fn drawn_triangles_have_the_given_proportions() {
        for (kind, rest, want) in [
            ("triangle", r#""a":7,"b":5,"c":9"#, [7.0, 5.0, 9.0]),
            ("triangle", r#""a":5,"c":5,"B":60"#, [5.0, 5.0, 5.0]),
            (
                "triangle",
                r#""A":30,"B":60,"c":10"#,
                [5.0, 75f64.sqrt(), 10.0],
            ),
            ("triangle", r#""a":4,"b":3,"A":90"#, [4.0, 3.0, 7f64.sqrt()]),
            ("triangle", r#""a":3,"b":8,"c":10"#, [3.0, 8.0, 10.0]),
            ("right_triangle", r#""a":3,"b":4"#, [3.0, 4.0, 5.0]),
            ("right_triangle", r#""b":12,"c":13"#, [5.0, 12.0, 13.0]),
            (
                "right_triangle",
                r#""c":10,"A":30"#,
                [5.0, 75f64.sqrt(), 10.0],
            ),
        ] {
            let fig = draw(kind, rest).unwrap_or_else(|e| panic!("{rest}: {e}"));
            let got = measured(&fig.svg);
            for i in 1..3 {
                let (g, w) = (got[i] / got[0], want[i] / want[0]);
                assert!((g - w).abs() < 0.002 * w, "{rest}: {got:?}");
            }
        }
    }

    #[test]
    fn impossible_or_unclear_triangles_are_refused() {
        for (rest, want) in [
            (r#""a":1,"b":2,"c":10"#, "must be longer than the longest"),
            (r#""a":1,"b":2,"c":3"#, "must be longer than the longest"),
            (r#""A":100,"B":90,"c":3"#, "add up to 180"),
            (r#""A":60,"B":60,"C":60"#, "at least one side"),
            (r#""a":1,"b":5,"A":60"#, "too short"),
            (r#""a":6,"b":7,"A":50"#, "two different triangles"),
            (r#""a":3,"b":4,"c":5,"A":70"#, "angle A is given as 70"),
            (r#""a":3,"b":4"#, "three measures"),
            (r#""a":-3,"b":4,"c":5"#, "more than 0"),
            (r#""a":3,"b":4,"c":5,"labels":{"c":"6 cm"}"#, "labeled 6 cm"),
            (r#""a":1000,"b":1000,"c":1"#, "too thin"),
        ] {
            let err = draw("triangle", rest).unwrap_err();
            assert!(err.contains(want), "{rest}: {err}");
        }
        assert!(
            draw("right_triangle", r#""a":6,"c":5"#)
                .unwrap_err()
                .contains("shorter than the hypotenuse")
        );
        // A third side settles which of the two triangles is meant.
        draw("triangle", r#""a":6,"b":7,"A":50,"B":63.3"#).unwrap();
    }

    #[test]
    fn unknowns_are_not_given_away() {
        let fig = draw("right_triangle", r#""a":3,"b":4,"labels":{"c":"x"}"#).unwrap();
        assert!(
            fig.svg.contains(">x<") && !fig.alt.contains('5'),
            "{}",
            fig.alt
        );
        let fig = draw("angles", r#""angles":[130,{"degrees":50,"label":"x"}]"#).unwrap();
        assert!(!fig.svg.contains("50\u{b0}") && !fig.alt.contains("50"));
    }

    #[test]
    fn many_shapes_keep_their_labels_apart() {
        for (kind, rest) in [
            ("triangle", r#""a":3,"b":8,"c":10,"show_computed":true"#),
            (
                "triangle",
                r#""a":10,"b":10,"c":1.5,"unit":"cm","show_computed":true"#,
            ),
            (
                "triangle",
                r#""a":10,"b":3,"C":150,"unit":"meters","show_computed":true"#,
            ),
            ("right_triangle", r#""a":1,"b":9,"show_computed":true"#),
            ("right_triangle", r#""a":9,"b":1,"show_computed":true"#),
            ("rectangle", r#""width":1,"height":18"#),
            ("rectangle", r#""width":18,"height":1,"unit":"kilometers"#),
            (
                "rectangle",
                r#""width":4,"height":4,"diagonal":true,"show_computed":true"#,
            ),
            (
                "circle",
                r#""diameter":2000000,"unit":"nautical miles and some more words"#,
            ),
            ("circle", r#""radius":2,"center":"O","label":"r"#),
            ("angles", r#""angles":[5],"vertex":"B","rays":["C","A"]"#),
            ("angles", r#""angles":[90,90,90,90],"vertex":"O"#),
            ("angles", r#""angles":[20,30,40,50,60,70,45,45]"#),
            ("angles", r#""angles":[300]"#),
        ] {
            let quotes = rest.matches('"').count();
            let rest = if quotes % 2 == 1 {
                format!("{rest}\"")
            } else {
                rest.to_owned()
            };
            draw(kind, &rest).unwrap_or_else(|e| panic!("{kind} {rest}: {e}"));
        }
        for (kind, rest) in [
            ("rectangle", r#""width":1,"height":500"#),
            ("angles", r#""angles":[200,200]"#),
            ("angles", r#""angles":[0]"#),
            ("circle", r#""radius":1,"diameter":5"#),
        ] {
            assert!(draw(kind, rest).is_err(), "{kind} {rest}");
        }
    }

    #[test]
    fn solved_sides_hold_for_many_triangles() {
        for i in 1..30 {
            for j in 1..30 {
                let (a, b, ang) = (
                    f64::from(i),
                    f64::from(j),
                    f64::from((i * 7 + j * 11) % 170 + 5),
                );
                let g = Given {
                    sides: [Some(a), Some(b), None],
                    angles: [None, None, Some(ang)],
                };
                let t = solve(&g).unwrap();
                let c2 = a * a + b * b - 2.0 * a * b * cos_deg(ang);
                assert!((t.sides[2] * t.sides[2] - c2).abs() < 1e-6 * (c2 + 1.0));
                assert!((t.angles[2] - ang).abs() < 1e-5, "{a} {b} {ang} {t:?}");
            }
        }
    }
}
