//! Number lines with points, intervals and jumps.

use super::canvas::{Anchor, Canvas, INK, Rect, SIZE, SOFT, STYLES, WIDTH, text_width};
use super::number::{Num, Ticks, leading_number, show};
use super::spec::Fields;
use super::{Drawn, top};
use crate::json::JsonValue;

const LEFT: f64 = 58.0;
const RIGHT: f64 = WIDTH - 58.0;
const LANE: f64 = 23.0;

struct Point {
    value: Num,
    label: String,
    open: bool,
}

struct Interval {
    from: Option<Num>,
    to: Option<Num>,
    from_open: bool,
    to_open: bool,
    label: String,
}

impl Interval {
    fn alt(&self) -> String {
        let side = |open| if open { "not included" } else { "included" };
        let mut text = match (&self.from, &self.to) {
            (Some(a), Some(b)) => format!(
                "the interval from {} ({}) to {} ({})",
                a.show(),
                side(self.from_open),
                b.show(),
                side(self.to_open)
            ),
            (Some(a), None) => format!(
                "a ray from {} ({}) going right without end",
                a.show(),
                side(self.from_open)
            ),
            (None, Some(b)) => format!(
                "a ray from {} ({}) going left without end",
                b.show(),
                side(self.to_open)
            ),
            (None, None) => "the whole line".into(),
        };
        if !self.label.is_empty() {
            text = format!("{text}, labeled {}", self.label);
        }
        text
    }
}

struct Jump {
    from: Num,
    to: Num,
    label: String,
}

struct Content {
    points: Vec<Point>,
    intervals: Vec<Interval>,
    jumps: Vec<Jump>,
}

fn read(f: &Fields<'_>) -> Result<Content, String> {
    let mut points = Vec::new();
    for (i, v) in f.list("points", 20)?.iter().enumerate() {
        let at = format!("point {}", i + 1);
        points.push(if v.as_object().is_some() {
            let p = Fields::new(v, &at, &["value", "label", "open"])?;
            Point {
                value: p.need_num("value")?,
                label: p.text("label")?,
                open: p.flag("open")?.unwrap_or(false),
            }
        } else {
            Point {
                value: super::spec::number(v, &at)?,
                label: String::new(),
                open: false,
            }
        });
    }
    let mut intervals = Vec::new();
    for (i, v) in f.list("intervals", 6)?.iter().enumerate() {
        let p = Fields::new(
            v,
            &format!("interval {}", i + 1),
            &["from", "to", "from_open", "to_open", "label"],
        )?;
        let (from, to) = (p.num("from")?, p.num("to")?);
        if let (Some(a), Some(b)) = (&from, &to)
            && a.value >= b.value
        {
            return Err(format!("interval {} must go from low to high", i + 1));
        }
        intervals.push(Interval {
            from,
            to,
            from_open: p.flag("from_open")?.unwrap_or(false),
            to_open: p.flag("to_open")?.unwrap_or(false),
            label: p.text("label")?,
        });
    }
    let mut jumps = Vec::new();
    for (i, v) in f.list("jumps", 20)?.iter().enumerate() {
        let p = Fields::new(v, &format!("jump {}", i + 1), &["from", "to", "label"])?;
        let (from, to) = (p.need_num("from")?, p.need_num("to")?);
        let size = to.value - from.value;
        if size == 0.0 {
            return Err(format!("jump {} does not move", i + 1));
        }
        let mut label = p.text("label")?;
        if let Some(n) = leading_number(&label)
            && (n.abs() - size.abs()).abs() > size.abs() * 1e-6
        {
            return Err(format!(
                "jump {} is labeled {label} but moves {}",
                i + 1,
                show(size)
            ));
        }
        if label.is_empty() {
            label = if size > 0.0 {
                format!("+{}", show(size))
            } else {
                show(size)
            };
        }
        jumps.push(Jump { from, to, label });
    }
    Ok(Content {
        points,
        intervals,
        jumps,
    })
}

/// Tick positions and tick text.
type TickList = Vec<(f64, String)>;

/// Range and ticks.
fn axis(f: &Fields<'_>, content: &Content) -> Result<(f64, f64, TickList), String> {
    let mut data: Vec<f64> = content.points.iter().map(|p| p.value.value).collect();
    for i in &content.intervals {
        data.extend(i.from.iter().chain(&i.to).map(|n| n.value));
    }
    for j in &content.jumps {
        data.extend([j.from.value, j.to.value]);
    }
    let low = data.iter().copied().fold(f64::INFINITY, f64::min);
    let high = data.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (min, max) = (f.num("min")?, f.num("max")?);
    if data.is_empty() && (min.is_none() || max.is_none()) {
        return Err("give \"min\" and \"max\", or something to show".into());
    }
    let pad = if high > low {
        (high - low) * 0.15
    } else {
        (low.abs() * 0.5).max(1.0)
    };
    let auto = min.is_none() && max.is_none();
    let mut lo = min.map_or(low - pad, |n| n.value);
    let mut hi = max.map_or(high + pad, |n| n.value);
    if lo >= hi {
        return Err("\"min\" must be less than \"max\"".into());
    }
    let step = f.num("step")?;
    let ticks = if let Some(step) = &step {
        if step.value <= 0.0 {
            return Err("\"step\" must be more than 0".into());
        }
        if auto {
            lo = (lo / step.value).floor() * step.value;
            hi = (hi / step.value).ceil() * step.value;
        }
        stepped(lo, hi, step)?
    } else {
        let ticks = if auto {
            let (ticks, low, high) = Ticks::covering(lo, hi, 16.0)?;
            (lo, hi) = (low, high);
            ticks
        } else {
            Ticks::nice(lo, hi, 16.0)?
        };
        ticks.labeled()
    };
    let slack = (hi - lo) * 1e-9;
    if let Some(out) = data.iter().find(|v| **v < lo - slack || **v > hi + slack) {
        return Err(format!(
            "{} is outside the line, which goes from {} to {}",
            show(*out),
            show(lo),
            show(hi)
        ));
    }
    Ok((lo, hi, ticks))
}

fn stepped(lo: f64, hi: f64, step: &Num) -> Result<Vec<(f64, String)>, String> {
    let count = ((hi - lo) / step.value + 1e-9).floor();
    if count > 200.0 {
        return Err("that \"step\" gives more than 200 ticks; use a larger one".into());
    }
    if count < 1.0 {
        return Err("\"step\" is larger than the line".into());
    }
    let mut out = Vec::new();
    let mut k = 0.0;
    while k <= count {
        let v = step.value.mul_add(k, lo);
        let text = step
            .denominator()
            .and_then(|d| as_fraction(v, d))
            .unwrap_or_else(|| show(round_noise(v, step.value)));
        out.push((v, text));
        k += 1.0;
    }
    Ok(out)
}

/// Removes floating point dust left by repeated steps, so a tick reads 0 and not 1e-17.
fn round_noise(v: f64, step: f64) -> f64 {
    if v.abs() < step * 1e-9 { 0.0 } else { v }
}

/// Writes `v` over the denominator of the step: 0, 1/4, 2/4, 3/4, 1.
fn as_fraction(v: f64, den: u32) -> Option<String> {
    let top = v * f64::from(den);
    if (top - top.round()).abs() > 1e-6 || top.abs() > 1e9 {
        return None;
    }
    let top = top.round();
    if top % f64::from(den) == 0.0 {
        return Some(show(top / f64::from(den)));
    }
    Some(format!("{}/{den}", show(top)))
}

pub(super) fn draw(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(
        value,
        &["min", "max", "step", "points", "intervals", "jumps", "unit"],
    )?;
    let mut content = read(&f)?;
    let unit = f.text("unit")?;
    let (lo, hi, ticks) = axis(&f, &content)?;
    let sx = |v: f64| LEFT + (v - lo) / (hi - lo) * (RIGHT - LEFT);
    if stride(&ticks, &sx) == 1 {
        // The tick under the point already says this number.
        for p in &mut content.points {
            if ticks.iter().any(|(_, t)| *t == p.label) && p.label == p.value.show() {
                p.label.clear();
            }
        }
    }

    let mut c = Canvas::new(title);
    c.halo = true;
    let arcs = jump_layout(&content.jumps, &sx);
    let above = content.jumps.is_empty();
    let labels = point_lanes(&content.points, &sx)?;
    let lanes = labels.iter().map(|l| l.2 + 1).max().unwrap_or(0);
    let on_axis = content.intervals.len() == 1 && above && !content.intervals[0].label.is_empty();
    let mut y = c.top + 12.0;
    if above {
        y += lanes as f64 * LANE + if on_axis { LANE } else { 0.0 } + 12.0;
    } else {
        y += arcs.iter().map(|a| a.3).fold(0.0, f64::max) + 12.0;
    }

    draw_axis(&mut c, y, &ticks, &sx, &unit);
    let mut below = y + 42.0;

    // One interval is drawn on the line itself. Several get a lane each, so they stay readable.
    if let [only] = &content.intervals[..] {
        draw_interval(&mut c, only, y, &sx);
        if !only.label.is_empty() {
            let (a, b) = interval_ends(only, &sx);
            let cx = clamp_center(f64::midpoint(a, b), &only.label);
            if above {
                let ly = y - 22.0 - lanes as f64 * LANE;
                c.text(cx, ly, Anchor::Middle, &only.label);
            } else {
                c.text(cx, below + 14.0, Anchor::Middle, &only.label);
                below += LANE + 4.0;
            }
        }
    } else {
        for i in &content.intervals {
            let (a, b) = interval_ends(i, &sx);
            let ly = below + 30.0;
            for (end, x) in [(&i.from, a), (&i.to, b)] {
                if end.is_some() {
                    c.dashed_line((x, y + 36.0), (x, ly), SOFT, 1.2, "3 4");
                }
            }
            draw_interval(&mut c, i, ly, &sx);
            if !i.label.is_empty() {
                let cx = clamp_center(f64::midpoint(a, b), &i.label);
                c.text(cx, ly - 14.0, Anchor::Middle, &i.label);
            }
            below = ly + 18.0;
        }
    }

    for (jump, arc) in content.jumps.iter().zip(&arcs) {
        draw_jump(&mut c, jump, arc, y);
    }
    for p in &content.points {
        let fill = if p.open { "#ffffff" } else { STYLES[1].color };
        c.circle((sx(p.value.value), y), 7.0, fill, STYLES[1].color, 2.8);
    }
    for (index, cx, lane) in labels {
        let p = &content.points[index];
        let x = sx(p.value.value);
        let level = lane as f64 * LANE;
        let baseline = if above {
            y - 18.0 - level
        } else {
            below + 14.0 + level
        };
        if above && (lane > 0 || (cx - x).abs() > 4.0) {
            c.line((x, y - 9.0), (cx, baseline + 4.0), SOFT, 1.1);
        } else if !above {
            c.dashed_line((x, y + 9.0), (x, y + 13.0), SOFT, 1.1, "");
        }
        c.text(cx, baseline, Anchor::Middle, &p.label);
    }
    if !above && lanes > 0 {
        below += lanes as f64 * LANE;
    }
    Ok(Drawn {
        canvas: c,
        bottom: below + 16.0,
        alt: alt_text(lo, hi, &content, &unit),
    })
}

fn alt_text(lo: f64, hi: f64, content: &Content, unit: &str) -> String {
    let mut parts = Vec::new();
    for p in &content.points {
        let kind = if p.open { "open point" } else { "point" };
        let label = if p.label.is_empty() || p.label == p.value.show() {
            String::new()
        } else {
            format!(" labeled {}", p.label)
        };
        parts.push(format!("{kind} at {}{label}", p.value.show()));
    }
    parts.extend(content.intervals.iter().map(Interval::alt));
    for j in &content.jumps {
        parts.push(format!(
            "jump from {} to {} ({})",
            j.from.show(),
            j.to.show(),
            j.label
        ));
    }
    let unit = if unit.is_empty() {
        String::new()
    } else {
        format!(" in {unit}")
    };
    let shown = if parts.is_empty() {
        String::new()
    } else {
        format!(" showing {}", parts.join("; "))
    };
    format!(
        "Number line{unit} from {} to {}{shown}.",
        show(lo),
        show(hi)
    )
}

/// Labels every tick when there is room, otherwise every 2nd, 5th, 10th and so on.
fn stride(ticks: &[(f64, String)], sx: &impl Fn(f64) -> f64) -> usize {
    let widest = ticks
        .iter()
        .map(|(_, t)| text_width(t, SIZE))
        .fold(0.0, f64::max);
    let spacing = if ticks.len() > 1 {
        sx(ticks[1].0) - sx(ticks[0].0)
    } else {
        RIGHT - LEFT
    };
    super::plot::stride(widest, spacing)
}

fn draw_axis(
    c: &mut Canvas,
    y: f64,
    ticks: &[(f64, String)],
    sx: &impl Fn(f64) -> f64,
    unit: &str,
) {
    c.line((LEFT - 26.0, y), (RIGHT + 26.0, y), INK, 2.4);
    c.arrowhead((LEFT, y), (LEFT - 34.0, y), INK);
    c.arrowhead((RIGHT, y), (RIGHT + 34.0, y), INK);
    let every = stride(ticks, sx);
    for (i, (v, text)) in ticks.iter().enumerate() {
        let labeled = i % every == 0;
        let half = if labeled { 9.0 } else { 6.0 };
        c.line((sx(*v), y - half), (sx(*v), y + half), INK, 1.8);
        if labeled {
            c.text(sx(*v), y + 29.0, Anchor::Middle, text);
        }
    }
    if !unit.is_empty() {
        c.text(WIDTH - 12.0, y - 16.0, Anchor::End, unit);
    }
}

fn clamp_center(cx: f64, text: &str) -> f64 {
    let half = text_width(text, SIZE) / 2.0 + 10.0;
    if half * 2.0 >= WIDTH {
        return WIDTH / 2.0;
    }
    cx.clamp(half, WIDTH - half)
}

fn interval_ends(i: &Interval, sx: &impl Fn(f64) -> f64) -> (f64, f64) {
    (
        i.from.as_ref().map_or(LEFT - 24.0, |n| sx(n.value)),
        i.to.as_ref().map_or(RIGHT + 24.0, |n| sx(n.value)),
    )
}

fn draw_interval(c: &mut Canvas, i: &Interval, y: f64, sx: &impl Fn(f64) -> f64) {
    let color = STYLES[0].color;
    let (a, b) = interval_ends(i, sx);
    c.line((a, y), (b, y), color, 6.0);
    for (end, x, open, out) in [(&i.from, a, i.from_open, -1.0), (&i.to, b, i.to_open, 1.0)] {
        if end.is_some() {
            let fill = if open { "#ffffff" } else { color };
            c.circle((x, y), 7.0, fill, color, 2.8);
        } else {
            let tip = out * 12.0 + x;
            c.polygon(
                &[(tip, y), (x - out * 6.0, y - 9.0), (x - out * 6.0, y + 9.0)],
                color,
                color,
                0.5,
            );
        }
    }
}

/// Puts point labels on as few lanes as keep them apart: `(point, center, lane)`.
fn point_lanes(
    points: &[Point],
    sx: &impl Fn(f64) -> f64,
) -> Result<Vec<(usize, f64, usize)>, String> {
    let mut order: Vec<usize> = (0..points.len())
        .filter(|&i| !points[i].label.is_empty())
        .collect();
    order.sort_by(|&a, &b| points[a].value.value.total_cmp(&points[b].value.value));
    let mut ends: Vec<f64> = Vec::new();
    let mut out = Vec::new();
    for i in order {
        let p = &points[i];
        if let Some(n) = leading_number(&p.label)
            && (n - p.value.value).abs() > p.value.value.abs() * 1e-3 + 1e-9
        {
            return Err(format!(
                "the point at {} is labeled {}",
                p.value.show(),
                p.label
            ));
        }
        let w = text_width(&p.label, SIZE);
        let cx = clamp_center(sx(p.value.value), &p.label);
        let lane = ends
            .iter()
            .position(|end| cx - w / 2.0 > end + 8.0)
            .unwrap_or(ends.len());
        if lane == ends.len() {
            ends.push(0.0);
        }
        ends[lane] = cx + w / 2.0;
        out.push((i, cx, lane));
    }
    Ok(out)
}

/// Arc start, end, height, and the label's top above the axis.
type Arc = (f64, f64, f64, f64);

fn jump_layout(jumps: &[Jump], sx: &impl Fn(f64) -> f64) -> Vec<Arc> {
    let shapes: Vec<(f64, f64, f64)> = jumps
        .iter()
        .map(|j| {
            let (a, b) = (sx(j.from.value), sx(j.to.value));
            (a, b, ((b - a).abs() * 0.38).clamp(20.0, 84.0))
        })
        .collect();
    let curves: Vec<(f64, f64)> = shapes
        .iter()
        .flat_map(|&(a, b, height)| {
            (0..=40).map(move |k| {
                let t = f64::from(k) / 40.0;
                (
                    t.mul_add(b - a, a),
                    -8.0 - 4.0 * t * (1.0 - t) * (height - 8.0),
                )
            })
        })
        .collect();
    let mut boxes: Vec<Rect> = Vec::new();
    jumps
        .iter()
        .zip(&shapes)
        .map(|(j, &(a, b, height))| {
            let w = text_width(&j.label, SIZE) + 6.0;
            let cx = clamp_center(f64::midpoint(a, b), &j.label);
            let mut lift = height + 6.0;
            // Raise the label until it is clear of every arc and of the labels already placed.
            loop {
                let r = Rect::centered(cx, -lift - SIZE / 2.0, w, SIZE * 1.15);
                let clear =
                    !boxes.iter().any(|o| o.overlaps(r)) && !curves.iter().any(|p| r.contains(*p));
                if clear {
                    boxes.push(r);
                    break;
                }
                lift += 3.0;
            }
            (a, b, height, lift + SIZE)
        })
        .collect()
}

/// Backward jumps are dashed and have their own color, so their label is easy to match.
fn draw_jump(c: &mut Canvas, jump: &Jump, &(a, b, height, top): &Arc, y: f64) {
    let base = y - 8.0;
    let (color, dash) = if b > a {
        (STYLES[0].color, "")
    } else {
        (STYLES[1].color, "6 4")
    };
    let mid = f64::midpoint(a, b);
    let points: Vec<(f64, f64)> = (0..=40)
        .map(|k| {
            let t = f64::from(k) / 40.0;
            (
                t.mul_add(b - a, a),
                base - 4.0 * t * (1.0 - t) * (height - 8.0),
            )
        })
        .collect();
    let stop = points
        .iter()
        .rposition(|p| (p.0 - b).hypot(p.1 - base) >= 10.0)
        .unwrap_or(0);
    c.polyline(&points[..=stop], color, 2.4, dash);
    c.arrowhead(points[stop], (b, base), color);
    let cx = clamp_center(mid, &jump.label);
    c.text_in(cx, y - top + SIZE * 0.85, &jump.label, color);
}

#[cfg(test)]
mod tests {
    use crate::figures::render;

    fn line(rest: &str) -> Result<crate::figures::Figure, String> {
        render(&format!(
            "{{\"kind\":\"number_line\",\"title\":\"t\",{rest}}}"
        ))
    }

    #[test]
    fn points_land_on_their_value() {
        let fig = line(r#""min":0,"max":10,"step":1,"points":[5]"#).unwrap();
        // The middle of the line is the middle of the page.
        assert!(fig.svg.contains("<circle cx=\"360\""), "{}", fig.svg);
        let fig = line(r#""min":0,"max":1,"step":"1/4","points":["3/4"]"#).unwrap();
        for tick in [">0<", ">1/4<", ">2/4<", ">3/4<", ">1<"] {
            assert!(fig.svg.contains(tick), "{tick}");
        }
    }

    #[test]
    fn intervals_state_open_and_closed_ends() {
        let fig =
            line(r#""min":-5,"max":5,"intervals":[{"from":-2,"to":3,"from_open":true}]"#).unwrap();
        assert!(
            fig.alt
                .contains("from \u{2212}2 (not included) to 3 (included)"),
            "{}",
            fig.alt
        );
        let fig = line(r#""min":-5,"max":5,"intervals":[{"from":1}]"#).unwrap();
        assert!(fig.alt.contains("going right without end"));
    }

    #[test]
    fn contradictions_are_refused() {
        for (bad, want) in [
            (r#""min":0,"max":5,"points":[9]"#, "outside"),
            (r#""min":5,"max":1"#, "less than"),
            (
                r#""min":0,"max":9,"jumps":[{"from":3,"to":8,"label":"+4"}]"#,
                "moves 5",
            ),
            (
                r#""min":0,"max":9,"points":[{"value":3,"label":"4"}]"#,
                "labeled 4",
            ),
            (r#""min":0,"max":1000,"step":1"#, "200 ticks"),
            (r#""min":0,"max":5,"step":0"#, "more than 0"),
            (r#""points":[]"#, "min"),
        ] {
            let err = line(bad).unwrap_err();
            assert!(err.contains(want), "{bad}: {err}");
        }
    }

    #[test]
    fn crowded_lines_still_have_no_overlap() {
        // `render` fails on any overlap, so success is the check.
        for spec in [
            r#""min":0,"max":20,"step":1,"jumps":[{"from":0,"to":1},{"from":1,"to":2},{"from":2,"to":3},{"from":3,"to":13,"label":"+10"},{"from":13,"to":3}]"#,
            r#""points":[{"value":1,"label":"first long label"},{"value":1.1,"label":"second long label"},{"value":1.2,"label":"third long label"}]"#,
            r#""min":-1000000,"max":1000000,"points":[-999999]"#,
            r#""points":[3]"#,
            r#""min":0,"max":100,"step":1"#,
            r#""min":0,"max":10,"intervals":[{"from":1,"to":4,"label":"x"},{"to":3,"label":"y"},{"from":8,"from_open":true}],"points":[2]"#,
        ] {
            line(spec).unwrap_or_else(|e| panic!("{spec}: {e}"));
        }
    }
}
