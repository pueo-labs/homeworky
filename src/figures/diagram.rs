//! Cycles, chains of steps, and timelines.

use std::f64::consts::TAU;
use std::fmt::Write as _;

use super::canvas::{
    Anchor, Canvas, INK, MARGIN, Rect, SIZE, SOFT, STYLES, WIDTH, splits_words, text_width, wrap,
};
use super::number::{Num, show};
use super::spec::{Fields, label};
use super::{Drawn, join_words, top};
use crate::json::JsonValue;

const LINE: f64 = SIZE * 1.2;
const FILL: &str = "#eaf1f8";

struct Step {
    label: String,
    note: String,
}

impl Step {
    fn alt(&self) -> String {
        if self.note.is_empty() {
            self.label.clone()
        } else {
            format!("{} ({})", self.label, self.note)
        }
    }

    /// Text lines at box width `w`, and how many of them are the label.
    fn lines(&self, w: f64) -> (Vec<String>, usize) {
        let mut lines = wrap(&self.label, SIZE * 1.07, w - 22.0);
        let count = lines.len();
        lines.extend(wrap(&self.note, SIZE, w - 22.0));
        (lines, count)
    }

    fn height(&self, w: f64) -> f64 {
        (self.lines(w).0.len() as f64).mul_add(LINE, 22.0)
    }

    fn splits(&self, w: f64) -> bool {
        splits_words(&self.label, SIZE * 1.07, w - 22.0) || splits_words(&self.note, SIZE, w - 22.0)
    }
}

fn read_steps(f: &Fields<'_>, max: usize) -> Result<Vec<Step>, String> {
    let steps = f
        .need_list("steps", max)?
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let at = format!("step {}", i + 1);
            let step = if v.as_object().is_some() {
                let p = Fields::new(v, &at, &["label", "note"])?;
                Step {
                    label: p.need_text("label")?,
                    note: p.text("note")?,
                }
            } else {
                Step {
                    label: label(v, &at)?,
                    note: String::new(),
                }
            };
            if step.label.is_empty() {
                return Err(format!("{at} has no text"));
            }
            Ok(step)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if steps.len() < 2 {
        return Err("\"steps\" needs at least two".into());
    }
    Ok(steps)
}

fn draw_step(c: &mut Canvas, step: &Step, r: Rect) {
    c.rect(r, FILL, INK, 2.2, 9.0);
    let (lines, labels) = step.lines(r.w);
    let first = r.y + r.h / 2.0 - lines.len() as f64 * LINE / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let y = LINE.mul_add(i as f64, first) + SIZE * 0.95;
        c.styled_text(
            r.x + r.w / 2.0,
            y,
            SIZE,
            Anchor::Middle,
            i < labels && labels < lines.len(),
            line,
        );
    }
}

fn arrow(c: &mut Canvas, from: (f64, f64), to: (f64, f64)) {
    let len = (to.0 - from.0).hypot(to.1 - from.1);
    let t = (len - 9.0) / len;
    let stop = (
        t.mul_add(to.0 - from.0, from.0),
        t.mul_add(to.1 - from.1, from.1),
    );
    c.line(from, stop, STYLES[0].color, 2.8);
    c.arrowhead(from, to, STYLES[0].color);
}

fn caption(c: &mut Canvas, top: f64, text: &str) -> f64 {
    if text.is_empty() {
        return top;
    }
    let lines = wrap(&format!("Arrow means: {text}"), SIZE, WIDTH - 2.0 * MARGIN);
    let h = lines.len() as f64 * LINE;
    c.centered_lines(WIDTH / 2.0, top + 14.0 + h / 2.0, SIZE, &lines);
    top + h + 18.0
}

pub(super) fn chain(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["steps", "arrows", "arrows_mean"])?;
    let steps = read_steps(&f, 12)?;
    let arrows = f
        .list("arrows", 11)?
        .iter()
        .map(|v| label(v, "an arrow label"))
        .collect::<Result<Vec<_>, _>>()?;
    if !arrows.is_empty() && arrows.len() != steps.len() - 1 {
        return Err(format!(
            "{} steps have {} arrows between them, but \"arrows\" has {} labels",
            steps.len(),
            steps.len() - 1,
            arrows.len()
        ));
    }
    let meaning = f.text("arrows_mean")?;
    let mut c = Canvas::new(title);
    let n = steps.len() as f64;
    let gap = 44.0;
    let w = ((WIDTH - 2.0 * MARGIN - gap * (n - 1.0)) / n).min(190.0);
    let in_a_row = arrows.is_empty()
        && w >= 84.0
        && steps
            .iter()
            .all(|s| !s.splits(w) && s.lines(w).0.len() <= 5);
    let bottom = if in_a_row {
        let h = steps.iter().map(|s| s.height(w)).fold(64.0, f64::max);
        let left = (WIDTH - w * n - gap * (n - 1.0)) / 2.0;
        for (i, s) in steps.iter().enumerate() {
            let x = (w + gap).mul_add(i as f64, left);
            let r = Rect { x, y: c.top, w, h };
            draw_step(&mut c, s, r);
            if i > 0 {
                let y = c.top + h / 2.0;
                arrow(&mut c, (x - gap + 4.0, y), (x - 4.0, y));
            }
        }
        c.top + h
    } else {
        let widest = steps
            .iter()
            .flat_map(|s| [&s.label, &s.note])
            .map(|t| text_width(t, SIZE * 1.07) + 44.0)
            .fold(0.0, f64::max);
        let w = widest.clamp(220.0, 420.0);
        let x = (WIDTH - w) / 2.0;
        let mut y = c.top;
        for (i, s) in steps.iter().enumerate() {
            let h = s.height(w);
            draw_step(&mut c, s, Rect { x, y, w, h });
            y += h;
            if i + 1 < steps.len() {
                let lines = arrows
                    .get(i)
                    .map_or_else(Vec::new, |t| wrap(t, SIZE, WIDTH / 2.0 - MARGIN - 20.0));
                let room = (lines.len() as f64).mul_add(LINE, 18.0).max(42.0);
                arrow(
                    &mut c,
                    (WIDTH / 2.0, y + 4.0),
                    (WIDTH / 2.0, y + room - 4.0),
                );
                let first = y + room / 2.0 - lines.len() as f64 * LINE / 2.0 + SIZE * 0.95;
                for (k, line) in lines.iter().enumerate() {
                    let ly = LINE.mul_add(k as f64, first);
                    c.text(WIDTH / 2.0 + 16.0, ly, Anchor::Start, line);
                }
                y += room;
            }
        }
        y
    };
    let bottom = caption(&mut c, bottom, &meaning);
    let mut alt = format!("Diagram of {} steps in order: ", steps.len());
    for (i, s) in steps.iter().enumerate() {
        if i > 0 {
            match arrows.get(i - 1).filter(|a| !a.is_empty()) {
                Some(a) => {
                    let _ = write!(alt, ", then ({a}) ");
                }
                None => alt.push_str(", then "),
            }
        }
        alt.push_str(&s.alt());
    }
    alt.push('.');
    if !meaning.is_empty() {
        let _ = write!(alt, " Each arrow means: {meaning}.");
    }
    Ok(Drawn {
        canvas: c,
        bottom: bottom + MARGIN,
        alt,
    })
}

pub(super) fn cycle(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["steps", "center", "arrows_mean"])?;
    let steps = read_steps(&f, 8)?;
    let center = f.text("center")?;
    let meaning = f.text("arrows_mean")?;
    let n = steps.len();
    let w = if n <= 6 { 180.0 } else { 158.0 };
    if let Some(s) = steps.iter().find(|s| s.splits(w)) {
        return Err(format!(
            "a word in the step \"{}\" is too long for a cycle; shorten it or use \"chain\"",
            s.label
        ));
    }
    let tallest = steps.iter().map(|s| s.height(w)).fold(54.0, f64::max);
    let rx = (WIDTH - 2.0 * MARGIN - w) / 2.0;
    let angle = |k: f64| TAU * k / n as f64;
    // Grow the ring until neighbors leave room for a clear arrow between them.
    let mut ry = 120.0;
    let boxes = loop {
        let boxes: Vec<Rect> = (0..n)
            .map(|i| {
                let a = angle(i as f64);
                Rect::centered(rx * a.sin(), -ry * a.cos(), w, steps[i].height(w))
            })
            .collect();
        let clear = (0..n).all(|i| {
            boxes
                .iter()
                .skip(i + 1)
                .all(|o| !boxes[i].grown(20.0).overlaps(o.grown(20.0)))
                || n == 2
        });
        if clear && (n != 2 || ry >= tallest) {
            break boxes;
        }
        ry += 12.0;
        if ry > 700.0 {
            return Err("the steps are too long for a cycle; shorten them or use \"chain\"".into());
        }
    };
    let mut c = Canvas::new(title);
    let low = boxes.iter().map(|b| b.y).fold(f64::MAX, f64::min);
    let high = boxes.iter().map(|b| b.y + b.h).fold(f64::MIN, f64::max);
    let o = (WIDTH / 2.0, c.top - low);
    for (i, s) in steps.iter().enumerate() {
        let b = boxes[i];
        draw_step(
            &mut c,
            s,
            Rect {
                x: b.x + o.0,
                y: b.y + o.1,
                ..b
            },
        );
    }
    for i in 0..n {
        let (from, to) = (boxes[i].grown(5.0), boxes[(i + 1) % n].grown(5.0));
        // Two steps need arcs that bow out, or both arrows would share one line.
        let bow = if n == 2 { 0.45 } else { 1.0 };
        let arc: Vec<(f64, f64)> = (0..=240)
            .map(|k| angle(f64::from(k) / 240.0 + i as f64))
            .map(|a| (rx * bow * a.sin(), -ry * a.cos()))
            .filter(|p| !from.contains(*p) && !to.contains(*p))
            .map(|p| (p.0 + o.0, p.1 + o.1))
            .collect();
        let (Some(&tip), true) = (arc.last(), arc.len() > 8) else {
            return Err("there is no room for the arrows; shorten the steps".into());
        };
        // Aim the head along the last stretch of the curve, and stop the line inside it.
        let back = arc
            .iter()
            .rposition(|p| (p.0 - tip.0).hypot(p.1 - tip.1) >= 11.0)
            .unwrap_or(0);
        c.polyline(&arc[..=back], STYLES[0].color, 2.8, "");
        c.arrowhead(arc[back], tip, STYLES[0].color);
    }
    if !center.is_empty() {
        let lines = wrap(&center, SIZE, 190.0);
        let h = lines.len() as f64 * LINE;
        let spot = Rect::centered(0.0, 0.0, 190.0, h);
        if boxes.iter().any(|b| b.grown(8.0).overlaps(spot)) {
            return Err("there is no room for the \"center\" text; shorten it".into());
        }
        c.centered_lines(o.0, o.1, SIZE, &lines);
    }
    let bottom = caption(&mut c, o.1 + high, &meaning);
    let names: Vec<String> = steps.iter().map(Step::alt).collect();
    let mut alt = format!(
        "Cycle diagram with {n} steps, clockwise: {}, then back to {}.",
        names.join(", then "),
        steps[0].label
    );
    if !center.is_empty() {
        let _ = write!(alt, " In the center: {center}.");
    }
    if !meaning.is_empty() {
        let _ = write!(alt, " Each arrow means: {meaning}.");
    }
    Ok(Drawn {
        canvas: c,
        bottom: bottom + MARGIN,
        alt,
    })
}

// ---------------------------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------------------------

struct Event {
    /// Position on the time axis.
    at: f64,
    when: String,
    label: String,
}

const MONTH_DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Reads `1903`, `1903-12` or `1903-12-17` as a position in years.
fn read_date(text: &str) -> Option<Result<(f64, String), String>> {
    let parts: Vec<&str> = text.split('-').collect();
    if !(2..=3).contains(&parts.len())
        || parts[0].len() != 4
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let year: u32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let day: Option<u32> = parts.get(2).and_then(|d| d.parse().ok());
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let name = usize::try_from(month.wrapping_sub(1))
        .ok()
        .and_then(|m| Some((m, *MONTHS.get(m)?)));
    let Some((m, name)) = name else {
        return Some(Err(format!("\"{text}\" has no month {month}")));
    };
    let days = MONTH_DAYS[m] + u32::from(leap && m == 1);
    if parts.len() == 3 && !day.is_some_and(|d| (1..=days).contains(&d)) {
        return Some(Err(format!("\"{text}\" is not a date that exists")));
    }
    let before: u32 = MONTH_DAYS[..m].iter().sum::<u32>() + u32::from(leap && m > 1);
    let length = if leap { 366.0 } else { 365.0 };
    let at = f64::from(year) + f64::from(before + day.unwrap_or(1) - 1) / length;
    let shown = match day {
        Some(d) => format!("{d} {name} {year}"),
        None => format!("{name} {year}"),
    };
    Some(Ok((at, shown)))
}

fn read_event(v: &JsonValue, i: usize, unit: &str) -> Result<Event, String> {
    let at = format!("event {}", i + 1);
    let p = Fields::new(v, &at, &["when", "label", "date"])?;
    let label = p.need_text("label")?;
    let date = p
        .raw("when")
        .and_then(JsonValue::as_str)
        .and_then(|t| read_date(t.trim()));
    let (position, mut when) = if let Some(date) = date {
        date.map_err(|e| format!("{at}: {e}"))?
    } else {
        let n: Num = p.need_num("when").map_err(|e| {
            format!("{e}; use a year such as 1776 or -44, or a date such as 1903-12-17")
        })?;
        let whole_year = n.value.fract() == 0.0 && n.value.abs() <= 99_999.0;
        let shown = if !unit.is_empty() {
            format!("{} {unit}", show(n.value))
        } else if n.value < 0.0 && whole_year {
            format!("{:.0} BCE", -n.value)
        } else if whole_year {
            // Years are names, not amounts, so they are never grouped as 10 000.
            format!("{:.0}", n.value)
        } else {
            show(n.value)
        };
        (n.value, shown)
    };
    let written = p.text("date")?;
    if !written.is_empty() {
        when = written;
    }
    Ok(Event {
        at: position,
        when,
        label,
    })
}

/// Text wants to sit beside its dot. Push it down past the one before, then back up from the
/// end, which keeps the order and never overlaps.
fn settle(wanted: &[f64], heights: &[f64], end: f64) -> Vec<f64> {
    let mut centers: Vec<f64> = Vec::with_capacity(wanted.len());
    for (i, y) in wanted.iter().enumerate() {
        let free = if i == 0 {
            f64::MIN
        } else {
            centers[i - 1] + f64::midpoint(heights[i - 1], heights[i])
        };
        centers.push(y.max(free));
    }
    for i in (0..centers.len()).rev() {
        let limit = if i + 1 == centers.len() {
            end
        } else {
            centers[i + 1] - f64::midpoint(heights[i + 1], heights[i])
        };
        centers[i] = centers[i].min(limit);
    }
    centers
}

pub(super) fn timeline(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["events", "unit"])?;
    let unit = f.text("unit")?;
    let mut events = f
        .need_list("events", 20)?
        .iter()
        .enumerate()
        .map(|(i, v)| read_event(v, i, &unit))
        .collect::<Result<Vec<_>, _>>()?;
    events.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut c = Canvas::new(title);
    let axis = MARGIN + 18.0;
    let text_x = axis + 74.0;
    let limit = WIDTH - MARGIN - text_x;
    let blocks: Vec<(Vec<String>, Vec<String>)> = events
        .iter()
        .map(|e| {
            (
                wrap(&e.when, SIZE * 1.07, limit),
                wrap(&e.label, SIZE, limit),
            )
        })
        .collect();
    let gap = 16.0;
    let heights: Vec<f64> = blocks
        .iter()
        .map(|(a, b)| (a.len() + b.len()) as f64 * LINE + gap)
        .collect();
    let needed: f64 = heights.iter().sum();
    let (first, last) = (events[0].at, events[events.len() - 1].at);
    let span = last - first;
    let length = if span > 0.0 { needed.max(260.0) } else { 0.0 };
    let top_y = c.top + heights[0] / 2.0;
    let dot = |e: &Event| {
        if span > 0.0 {
            (e.at - first) / span * length + top_y
        } else {
            top_y
        }
    };
    let end = (top_y + length).max(c.top + needed - heights[heights.len() - 1] / 2.0);
    let wanted: Vec<f64> = events.iter().map(dot).collect();
    let centers = settle(&wanted, &heights, end);
    c.line(
        (axis, top_y - 16.0),
        (axis, top_y + length + 16.0),
        INK,
        3.0,
    );
    for (i, e) in events.iter().enumerate() {
        let (y, ty) = (dot(e), centers[i]);
        c.polyline(
            &[
                (axis, y),
                (axis + 24.0, y),
                (text_x - 24.0, ty),
                (text_x - 8.0, ty),
            ],
            SOFT,
            1.5,
            "",
        );
    }
    for e in &events {
        c.circle((axis, dot(e)), 7.0, STYLES[0].color, "#ffffff", 2.0);
    }
    for (i, (when, text)) in blocks.iter().enumerate() {
        let mut y = centers[i] - (heights[i] - gap) / 2.0 + SIZE * 0.9;
        for line in when {
            c.styled_text(text_x, y, SIZE, Anchor::Start, true, line);
            y += LINE;
        }
        for line in text {
            c.text(text_x, y, Anchor::Start, line);
            y += LINE;
        }
    }
    let mut bottom =
        (centers[centers.len() - 1] + heights[heights.len() - 1] / 2.0).max(top_y + length + 20.0);
    if span > 0.0 && events.len() > 2 {
        let note = "The dots on the line are spaced to scale.";
        debug_assert!(text_width(note, SIZE) < WIDTH);
        c.text(MARGIN, bottom + 22.0, Anchor::Start, note);
        bottom += 30.0;
    }
    let items: Vec<String> = events
        .iter()
        .map(|e| format!("{}: {}", e.when, e.label))
        .collect();
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 16.0,
        alt: format!(
            "Timeline with {} events in order: {}.",
            events.len(),
            join_words(&items)
        ),
    })
}

#[cfg(test)]
mod tests {
    use crate::figures::{Figure, render};

    fn draw(kind: &str, rest: &str) -> Result<Figure, String> {
        render(&format!("{{\"kind\":\"{kind}\",\"title\":\"t\",{rest}}}"))
    }

    #[test]
    fn steps_of_every_count_and_length_draw() {
        let long = "A step whose text runs on for a while so that it must wrap onto lines";
        for kind in ["cycle", "chain"] {
            for n in 2..=8 {
                for text in ["Egg", long] {
                    let steps = vec![format!("\"{text}\""); n].join(",");
                    let fig = draw(kind, &format!("\"steps\":[{steps}]"))
                        .unwrap_or_else(|e| panic!("{kind} {n} {text}: {e}"));
                    let arrows = if kind == "cycle" { n } else { n - 1 };
                    assert_eq!(fig.svg.matches("<polygon").count(), arrows);
                }
            }
        }
        assert!(draw("cycle", r#""steps":["one"]"#).is_err());
        assert!(draw("chain", r#""steps":["a","b"],"arrows":["x","y"]"#).is_err());
        draw("chain", r#""steps":["a","b"],"arrows":["heat is added"]"#).unwrap();
    }

    #[test]
    fn timelines_are_ordered_and_to_scale() {
        let fig = draw(
            "timeline",
            r#""events":[{"when":2000,"label":"c"},{"when":1000,"label":"a"},{"when":1500,"label":"b"}]"#,
        )
        .unwrap();
        let y: Vec<f64> = fig
            .svg
            .lines()
            .filter(|l| l.starts_with("<circle"))
            .map(|l| {
                l.split("cy=\"")
                    .nth(1)
                    .unwrap()
                    .split('"')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert!((y[1] - y[0] - (y[2] - y[1])).abs() < 0.02, "{y:?}");
        assert!(
            fig.alt.contains("1000: a, 1500: b and 2000: c"),
            "{}",
            fig.alt
        );
    }

    #[test]
    fn dates_are_checked() {
        for (when, want) in [
            ("\"1900-02-29\"", "not a date"),
            ("\"1900-13-01\"", "no month"),
            ("\"last year\"", "use a year"),
        ] {
            let err = draw(
                "timeline",
                &format!("\"events\":[{{\"when\":{when},\"label\":\"x\"}}]"),
            )
            .unwrap_err();
            assert!(err.contains(want), "{when}: {err}");
        }
        let fig = draw(
            "timeline",
            r#""events":[{"when":-44,"label":"x"},{"when":"2000-02-29","label":"y"}]"#,
        )
        .unwrap();
        assert!(fig.svg.contains("44 BCE") && fig.svg.contains("29 Feb 2000"));
    }

    #[test]
    fn crowded_timelines_do_not_overlap() {
        let events: Vec<String> = (0..20)
            .map(|i| {
                format!(
                    "{{\"when\":{},\"label\":\"Event number {i} with a longer text beside it\"}}",
                    if i == 0 { -100_000 } else { 1990 + i }
                )
            })
            .collect();
        draw("timeline", &format!("\"events\":[{}]", events.join(","))).unwrap();
        draw("timeline", r#""events":[{"when":1,"label":"only one"}]"#).unwrap();
        draw(
            "timeline",
            r#""events":[{"when":1,"label":"a"},{"when":1,"label":"b"}]"#,
        )
        .unwrap();
    }
}
