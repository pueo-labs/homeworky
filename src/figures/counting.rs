//! Counting objects, ten frames and fraction pictures.

use std::f64::consts::TAU;

use super::canvas::{Anchor, Canvas, INK, MARGIN, Rect, SIZE, STYLES, WIDTH, px, text_width, wrap};
use super::number::{leading_number, show};
use super::spec::{Fields, number};
use super::{Drawn, top};
use crate::json::JsonValue;

const CELL: f64 = 46.0;
const SHAPES: [&str; 7] = [
    "circle", "square", "triangle", "star", "heart", "apple", "flower",
];

struct Group {
    count: u32,
    crossed: u32,
    label: String,
    shape: &'static str,
}

impl Group {
    fn alt(&self) -> String {
        let what = if self.label.is_empty() {
            format!("{}s", self.shape)
        } else {
            self.label.clone()
        };
        if self.crossed > 0 {
            format!("{} {what} with {} crossed out", self.count, self.crossed)
        } else {
            format!("{} {what}", self.count)
        }
    }

    fn caption(&self) -> String {
        let count = if self.label.is_empty() {
            self.count.to_string()
        } else {
            format!("{} {}", self.count, self.label)
        };
        if self.crossed > 0 {
            format!("{count}, {} crossed out", self.crossed)
        } else {
            count
        }
    }
}

fn read_groups(f: &Fields<'_>) -> Result<Vec<Group>, String> {
    let mut groups = Vec::new();
    for (i, item) in f.need_list("groups", 12)?.iter().enumerate() {
        let g = Fields::new(
            item,
            &format!("group {}", i + 1),
            &["count", "label", "shape", "crossed_out"],
        )?;
        let count = g.need_count("count", 0, 100)?;
        let crossed = g.count("crossed_out", 0, 100)?.unwrap_or(0);
        if crossed > count {
            return Err(format!(
                "group {} crosses out {crossed} of only {count} objects",
                i + 1
            ));
        }
        groups.push(Group {
            count,
            crossed,
            label: g.text("label")?,
            shape: g.choice("shape", &SHAPES)?,
        });
    }
    Ok(groups)
}

pub(super) fn objects(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["groups", "operator", "per_row", "show_counts"])?;
    let per_row = f.count("per_row", 1, 10)?;
    let operator = f.choice("operator", &["", "+", "-", "and"])?;
    let show_counts = f.flag("show_counts")?.unwrap_or(true);
    let groups = read_groups(&f)?;
    let total: u32 = groups.iter().map(|g| g.count).sum();
    if total > 200 {
        return Err(format!(
            "{total} objects are too many to count; the limit is 200"
        ));
    }
    let largest = groups.iter().map(|g| g.count).max().unwrap_or(0);
    let columns = per_row.unwrap_or(if largest > 25 { 10 } else { 5 });

    let mut c = Canvas::new(title);
    let (mut x, mut y, mut row_height) = (MARGIN, c.top, 0.0f64);
    let mut row: Vec<(f64, f64, usize)> = Vec::new();
    let mut rows = Vec::new();
    let gap = 44.0;
    for (i, g) in groups.iter().enumerate() {
        let used = f64::from(g.count.clamp(1, columns));
        let caption = text_width(&g.caption(), SIZE).min(260.0);
        let w = (used * CELL).max(if show_counts { caption } else { 0.0 });
        let lines = f64::from(g.count.div_ceil(columns).max(1));
        let text_lines = wrap(&g.caption(), SIZE, w.max(CELL)).len() as f64;
        let h = lines * CELL
            + if show_counts {
                12.0 + text_lines * SIZE * 1.2
            } else {
                0.0
            };
        if x > MARGIN && x + w > WIDTH - MARGIN {
            rows.push((x - gap, std::mem::take(&mut row)));
            x = MARGIN;
            y += row_height + 26.0;
            row_height = 0.0;
        }
        row.push((x, y, i));
        x += w + gap;
        row_height = row_height.max(h);
    }
    rows.push((x - gap, row));
    for (right, row) in rows {
        let shift = (WIDTH - MARGIN - right) / 2.0;
        for (x, y, i) in row {
            let g = &groups[i];
            let caption = text_width(&g.caption(), SIZE).min(260.0);
            let used = f64::from(g.count.clamp(1, columns)) * CELL;
            let w = used.max(if show_counts { caption } else { 0.0 });
            let left = x + shift + (w - used) / 2.0;
            draw_group(&mut c, g, i, columns, (left, y));
            let lines = f64::from(g.count.div_ceil(columns).max(1));
            if show_counts {
                let text = wrap(&g.caption(), SIZE, w.max(CELL));
                let cy = y + lines * CELL + 12.0 + text.len() as f64 * SIZE * 0.6;
                c.centered_lines(x + shift + w / 2.0, cy, SIZE, &text);
            }
            if i > 0 && !operator.is_empty() {
                let sign = if operator == "-" {
                    "\u{2212}"
                } else {
                    operator
                };
                let sx = (x + shift - gap / 2.0).max(14.0);
                c.centered_lines(
                    sx,
                    y + CELL / 2.0,
                    24.0_f64.min(44.0 / sign.len() as f64 * 1.3),
                    &[sign.to_owned()],
                );
            }
        }
    }
    let word = match operator {
        "+" => " plus ",
        "-" => " minus ",
        _ => ", ",
    };
    let parts: Vec<String> = groups.iter().map(Group::alt).collect();
    let alt = format!("{}.", parts.join(word));
    Ok(Drawn {
        canvas: c,
        bottom: y + row_height + MARGIN,
        alt,
    })
}

fn draw_group(c: &mut Canvas, g: &Group, index: usize, columns: u32, origin: (f64, f64)) {
    for k in 0..g.count {
        let col = f64::from(k % columns);
        let row = f64::from(k / columns);
        let center = (
            CELL.mul_add(col + 0.5, origin.0),
            CELL.mul_add(row + 0.5, origin.1),
        );
        draw_shape(c, g.shape, center, index);
        if k >= g.count - g.crossed {
            let (x, y) = center;
            for (stroke, w) in [("#ffffff", 7.0), (INK, 3.4)] {
                c.line((x - 19.0, y - 19.0), (x + 19.0, y + 19.0), stroke, w);
                c.line((x - 19.0, y + 19.0), (x + 19.0, y - 19.0), stroke, w);
            }
        }
    }
    if g.count == 0 {
        c.rect(
            Rect::centered(origin.0 + CELL / 2.0, origin.1 + CELL / 2.0, 40.0, 40.0),
            "#ffffff",
            "#9a9a9a",
            1.5,
            6.0,
        );
    }
}

fn draw_shape(c: &mut Canvas, shape: &str, (x, y): (f64, f64), index: usize) {
    // Light enough that a cross over a shape is easy to see.
    const FILLS: [&str; 4] = ["#8fc1e8", "#f0a04b", "#cfe8e0", "#d9a3cf"];
    const APPLES: [&str; 2] = ["#e5706a", "#b9da7c"];
    let fill = if shape == "apple" {
        APPLES[index % APPLES.len()]
    } else {
        FILLS[index % FILLS.len()]
    };
    let r = 17.0;
    match shape {
        "square" => c.rect(Rect::centered(x, y, 31.0, 31.0), fill, INK, 1.6, 2.0),
        "triangle" => c.polygon(
            &[(x, y - r), (x + r, y + 14.0), (x - r, y + 14.0)],
            fill,
            INK,
            1.6,
        ),
        "star" => {
            let points: Vec<(f64, f64)> = (0..10)
                .map(|k| {
                    let radius = if k % 2 == 0 { 19.0 } else { 8.0 };
                    let a = TAU * f64::from(k) / 10.0;
                    (x + radius * a.sin(), y + 1.0 - radius * a.cos())
                })
                .collect();
            c.polygon(&points, fill, INK, 1.6);
        }
        "heart" => c.path(
            &format!(
                "M{x0} {y1} C{x1} {y2} {x1} {y3} {x2} {y3} C{x3} {y3} {x0} {y4} {x0} {y5} C{x0} {y4} {x4} {y3} {x5} {y3} C{x6} {y3} {x6} {y2} {x0} {y1} Z",
                x0 = px(x),
                y1 = px(y + 17.0),
                x1 = px(x - 24.0),
                y2 = px(y),
                y3 = px(y - 16.0),
                x2 = px(x - 9.0),
                x3 = px(x - 4.0),
                y4 = px(y - 13.0),
                y5 = px(y - 8.0),
                x4 = px(x + 4.0),
                x5 = px(x + 9.0),
                x6 = px(x + 24.0),
            ),
            fill,
            INK,
            1.6,
        ),
        "apple" => {
            c.path(
                &format!(
                    "M{x0} {y1} C{a} {y2} {b} {y3} {b} {y4} C{b} {y5} {d} {y6} {x0} {y7} C{e} {y6} {g} {y5} {g} {y4} C{g} {y3} {h} {y2} {x0} {y1} Z",
                    x0 = px(x),
                    y1 = px(y - 9.0),
                    a = px(x - 8.0),
                    y2 = px(y - 16.0),
                    b = px(x - 17.0),
                    y3 = px(y - 10.0),
                    y4 = px(y + 1.0),
                    y5 = px(y + 12.0),
                    d = px(x - 9.0),
                    y6 = px(y + 21.0),
                    y7 = px(y + 15.0),
                    e = px(x + 9.0),
                    g = px(x + 17.0),
                    h = px(x + 8.0),
                ),
                fill,
                INK,
                1.6,
            );
            c.path(
                &format!("M{} {} q2 -7 7 -9", px(x), px(y - 9.0)),
                "none",
                INK,
                2.2,
            );
        }
        "flower" => {
            for k in 0..5 {
                let a = TAU * f64::from(k) / 5.0;
                c.circle((x + 10.0 * a.sin(), y - 10.0 * a.cos()), 7.5, fill, INK, 1.4);
            }
            c.circle((x, y), 6.0, "#ffffff", INK, 1.6);
        }
        _ => c.circle((x, y), r, fill, INK, 1.6),
    }
}

pub(super) fn ten_frame(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["count", "counts"])?;
    let mut counts = Vec::new();
    if f.has("counts") && f.has("count") {
        return Err("give \"count\" or \"counts\", not both".into());
    }
    if f.has("count") {
        counts.push(f.need_count("count", 0, 100)?);
    } else {
        for v in f.need_list("counts", 2)? {
            counts.push(super::spec::whole(v, "\"counts\"", 0, 100)?);
        }
    }
    let total: u32 = counts.iter().sum();
    if total > 100 {
        return Err(format!(
            "{total} is more than ten ten frames; the limit is 100"
        ));
    }
    let frames = total.div_ceil(10).max(1);
    let cell = if frames > 4 { 38.0 } else { 52.0 };
    let per_row = if frames == 1 { 1 } else { 2 };
    let (fw, fh, gap) = (cell * 5.0, cell * 2.0, 32.0);
    let row_width = fw * f64::from(per_row) + gap * f64::from(per_row - 1);
    let left = (WIDTH - row_width) / 2.0;
    let mut c = Canvas::new(title);
    let start = c.top;
    for frame in 0..frames {
        let ox = (fw + gap).mul_add(f64::from(frame % per_row), left);
        let oy = (fh + 24.0).mul_add(f64::from(frame / per_row), start);
        for k in 0..10 {
            let r = Rect {
                x: cell.mul_add(f64::from(k % 5), ox),
                y: cell.mul_add(f64::from(k / 5), oy),
                w: cell,
                h: cell,
            };
            c.rect(r, "#ffffff", INK, 1.6, 0.0);
            let n = frame * 10 + k;
            if n < total {
                let center = (r.x + cell / 2.0, r.y + cell / 2.0);
                let fill = if n < counts[0] { "#0b4f8a" } else { "#f7c98f" };
                c.circle(center, cell * 0.36, fill, INK, 1.8);
            }
        }
        c.rect(
            Rect {
                x: ox,
                y: oy,
                w: fw,
                h: fh,
            },
            "none",
            INK,
            3.2,
            0.0,
        );
    }
    let rows = f64::from(frames.div_ceil(per_row));
    let mut bottom = (fh + 24.0).mul_add(rows, start);
    let alt = if let [first, second] = counts[..] {
        let legend = [(first, "#0b4f8a"), (second, "#f7c98f")];
        let mut x = WIDTH / 2.0 - 70.0;
        for (n, fill) in legend {
            c.circle((x, bottom + 12.0), 10.0, fill, INK, 1.6);
            c.text(x + 18.0, bottom + 18.0, Anchor::Start, &n.to_string());
            x += 100.0;
        }
        bottom += 30.0;
        format!("Ten frames with {first} dark counters and {second} light counters.")
    } else {
        format!(
            "{} with {total} of {} spaces filled.",
            if frames == 1 {
                "A ten frame"
            } else {
                "Ten frames"
            },
            frames * 10
        )
    };
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 10.0,
        alt,
    })
}

struct Fraction {
    shaded: u32,
    parts: u32,
    label: String,
}

impl Fraction {
    fn name(&self) -> String {
        format!("{}/{}", self.shaded, self.parts)
    }

    /// How many whole shapes are needed to show the shaded parts.
    fn wholes(&self) -> u32 {
        self.shaded.div_ceil(self.parts).max(1)
    }
}

fn read_fraction(item: &JsonValue, at: &str) -> Result<Fraction, String> {
    let fraction = if let Some(text) = item.as_str() {
        let (a, b) = text
            .split_once('/')
            .ok_or_else(|| format!("{at} must look like \"3/4\""))?;
        let read = |s: &str, low| {
            number(&JsonValue::string(s.trim()), at)
                .and_then(|n| super::spec::whole(&JsonValue::f64(n.value), at, low, 1000))
        };
        Fraction {
            shaded: read(a, 0)?,
            parts: read(b, 1)?,
            label: String::new(),
        }
    } else {
        let f = Fields::new(item, at, &["shaded", "parts", "label"])?;
        Fraction {
            shaded: f.need_count("shaded", 0, 1000)?,
            parts: f.need_count("parts", 1, 1000)?,
            label: f.text("label")?,
        }
    };
    if fraction.parts > 24 {
        return Err(format!(
            "{at} has {} parts; more than 24 cannot be counted in a picture",
            fraction.parts
        ));
    }
    if fraction.wholes() > 6 {
        return Err(format!("{at} needs more than 6 wholes"));
    }
    if let Some((a, b)) = fraction.label.split_once('/')
        && let (Ok(a), Ok(b)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>())
        && u64::from(a) * u64::from(fraction.parts) != u64::from(b) * u64::from(fraction.shaded)
    {
        return Err(format!(
            "{at} is labeled {} but shows {}",
            fraction.label,
            fraction.name()
        ));
    }
    if let Some(n) = leading_number(&fraction.label)
        && (n - f64::from(fraction.shaded) / f64::from(fraction.parts)).abs() > 1e-6
    {
        return Err(format!(
            "{at} is labeled {} but shows {}",
            show(n),
            fraction.name()
        ));
    }
    Ok(fraction)
}

pub(super) fn fractions(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(value, &["style", "items"])?;
    let style = f.choice("style", &["bar", "circle"])?;
    let items = f
        .need_list("items", 8)?
        .iter()
        .enumerate()
        .map(|(i, v)| read_fraction(v, &format!("item {}", i + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut c = Canvas::new(title);
    let bottom = if style == "bar" {
        fraction_bars(&mut c, &items)
    } else {
        fraction_circles(&mut c, &items)
    };
    let parts: Vec<String> = items
        .iter()
        .map(|i| {
            let note = if i.label.is_empty() || i.label == i.name() {
                String::new()
            } else {
                format!(" ({})", i.label)
            };
            format!(
                "{}{note}: {} of the {} equal parts of {} shaded",
                i.name(),
                i.shaded,
                i.parts,
                if i.wholes() > 1 {
                    format!("each whole, over {} wholes,", i.wholes())
                } else {
                    format!("one {style}")
                }
            )
        })
        .collect();
    Ok(Drawn {
        canvas: c,
        bottom,
        alt: format!("Fraction {style}s. {}.", parts.join("; ")),
    })
}

fn fraction_label(item: &Fraction) -> String {
    if item.label.is_empty() {
        item.name()
    } else {
        item.label.clone()
    }
}

fn fraction_bars(c: &mut Canvas, items: &[Fraction]) -> f64 {
    let widest = items
        .iter()
        .map(|i| text_width(&fraction_label(i), SIZE))
        .fold(0.0, f64::max)
        .min(190.0);
    let left = MARGIN + widest + 16.0;
    let width = WIDTH - MARGIN - left;
    let height = 46.0;
    let mut y = c.top;
    for item in items {
        let wholes = item.wholes();
        let block = f64::from(wholes) * (height + 8.0) - 8.0;
        let lines = wrap(&fraction_label(item), SIZE, widest + 1.0);
        let block = block.max(lines.len() as f64 * SIZE * 1.2);
        c.centered_lines(MARGIN + widest / 2.0, y + block / 2.0, SIZE, &lines);
        for whole in 0..wholes {
            let wy = (height + 8.0).mul_add(f64::from(whole), y);
            for part in 0..item.parts {
                let filled = whole * item.parts + part < item.shaded;
                let pw = width / f64::from(item.parts);
                c.rect(
                    Rect {
                        x: pw.mul_add(f64::from(part), left),
                        y: wy,
                        w: pw,
                        h: height,
                    },
                    if filled { STYLES[0].fill } else { "#ffffff" },
                    if filled { "#ffffff" } else { INK },
                    1.5,
                    0.0,
                );
            }
            c.rect(
                Rect {
                    x: left,
                    y: wy,
                    w: width,
                    h: height,
                },
                "none",
                INK,
                2.4,
                0.0,
            );
        }
        y += block + 22.0;
    }
    y + 6.0
}

fn fraction_circles(c: &mut Canvas, items: &[Fraction]) -> f64 {
    let (r, gap) = (62.0, 18.0);
    // Each item is a block of its own circles with one label under them.
    let blocks: Vec<(f64, Vec<String>)> = items
        .iter()
        .map(|i| {
            let columns = f64::from(i.wholes().min(4));
            let w = columns * (2.0 * r + gap) - gap;
            (w, wrap(&fraction_label(i), SIZE, w))
        })
        .collect();
    let mut y = c.top;
    let mut i = 0;
    while i < items.len() {
        let mut j = i;
        let mut w = 0.0;
        while j < items.len() && (j == i || w + 30.0 + blocks[j].0 <= WIDTH - 2.0 * MARGIN) {
            w += blocks[j].0 + if j > i { 30.0 } else { 0.0 };
            j += 1;
        }
        let mut x = (WIDTH - w) / 2.0;
        let mut tallest = 0.0f64;
        for (item, (bw, lines)) in items[i..j].iter().zip(&blocks[i..j]) {
            let rows = f64::from(item.wholes().div_ceil(4));
            for whole in 0..item.wholes() {
                let center = (
                    (2.0 * r + gap).mul_add(f64::from(whole % 4), x + r),
                    (2.0 * r + gap).mul_add(f64::from(whole / 4), y + r),
                );
                pie(c, center, r, item, whole);
            }
            let h = rows * (2.0 * r + gap);
            let text = lines.len() as f64 * SIZE * 1.2;
            c.centered_lines(x + bw / 2.0, y + h + text / 2.0, SIZE, lines);
            tallest = tallest.max(h + text);
            x += bw + 30.0;
        }
        y += tallest + 24.0;
        i = j;
    }
    y
}

fn pie(c: &mut Canvas, center: (f64, f64), r: f64, item: &Fraction, whole: u32) {
    c.circle(center, r, "#ffffff", INK, 2.0);
    let at = |k: u32| {
        let a = TAU * f64::from(k) / f64::from(item.parts);
        (center.0 + r * a.sin(), center.1 - r * a.cos())
    };
    for part in 0..item.parts {
        if whole * item.parts + part >= item.shaded {
            break;
        }
        if item.parts == 1 {
            c.circle(center, r, STYLES[0].fill, INK, 2.0);
            break;
        }
        let (a, b) = (at(part), at(part + 1));
        c.path(
            &format!(
                "M{} {} L{} {} A{r} {r} 0 0 1 {} {} Z",
                px(center.0),
                px(center.1),
                px(a.0),
                px(a.1),
                px(b.0),
                px(b.1)
            ),
            STYLES[0].fill,
            "#ffffff",
            1.6,
        );
    }
    if item.parts > 1 {
        for part in 0..item.parts {
            let filled = |p: u32| whole * item.parts + p < item.shaded;
            let before = (part + item.parts - 1) % item.parts;
            if !(filled(part) && filled(before)) {
                c.line(center, at(part), INK, 1.5);
            }
        }
    }
    c.circle(center, r, "none", INK, 2.4);
}

#[cfg(test)]
mod tests {
    use crate::figures::render;

    fn svg(spec: &str) -> crate::figures::Figure {
        render(spec).unwrap_or_else(|e| panic!("{spec}: {e}"))
    }

    #[test]
    fn the_picture_holds_exactly_the_counted_objects() {
        let fig = svg(
            r#"{"kind":"objects","title":"t","groups":[{"count":7,"crossed_out":3},{"count":4,"shape":"square"}]}"#,
        );
        assert_eq!(fig.svg.matches("<circle").count(), 7);
        // Page background plus four squares.
        assert_eq!(fig.svg.matches("<rect").count(), 5);
        // Two strokes, each with a halo, per crossed-out object.
        assert_eq!(fig.svg.matches("<line").count(), 12);
        assert!(
            fig.alt.contains("7 circles with 3 crossed out"),
            "{}",
            fig.alt
        );
        assert!(
            render(r#"{"kind":"objects","title":"t","groups":[{"count":2,"crossed_out":3}]}"#)
                .is_err()
        );
    }

    #[test]
    fn ten_frames_fill_the_right_number_of_cells() {
        for (spec, dots) in [
            (r#"{"kind":"ten_frame","title":"t","count":0}"#, 0),
            (r#"{"kind":"ten_frame","title":"t","count":10}"#, 10),
            (r#"{"kind":"ten_frame","title":"t","count":100}"#, 100),
            // Two legend dots.
            (r#"{"kind":"ten_frame","title":"t","counts":[8,5]}"#, 15),
        ] {
            assert_eq!(svg(spec).svg.matches("<circle").count(), dots, "{spec}");
        }
        assert!(render(r#"{"kind":"ten_frame","title":"t","counts":[80,50]}"#).is_err());
    }

    #[test]
    fn fraction_pictures_match_and_wrong_labels_are_refused() {
        let fig = svg(r#"{"kind":"fractions","title":"t","items":["3/4"]}"#);
        assert_eq!(fig.svg.matches("fill=\"#0b4f8a\"").count(), 3);
        let fig = svg(r#"{"kind":"fractions","title":"t","style":"circle","items":["7/4"]}"#);
        assert_eq!(fig.svg.matches("fill=\"#0b4f8a\"").count(), 7);
        assert!(fig.alt.contains("over 2 wholes"));
        svg(r#"{"kind":"fractions","title":"t","items":[{"shaded":2,"parts":4,"label":"1/2"}]}"#);
        for bad in [
            r#"[{"shaded":2,"parts":4,"label":"3/4"}]"#,
            r#"["1/0"]"#,
            r#"["1/300"]"#,
            r#"["half"]"#,
            r#"["-1/2"]"#,
        ] {
            assert!(
                render(&format!(
                    "{{\"kind\":\"fractions\",\"title\":\"t\",\"items\":{bad}}}"
                ))
                .is_err(),
                "{bad}"
            );
        }
    }
}
