//! Axes, scales and legends shared by charts and the coordinate plane.

use super::canvas::{
    Anchor, Canvas, GRID, INK, MARGIN, Rect, SIZE, STYLES, WIDTH, text_width, wrap,
};
use super::number::{Ticks, power_of_ten, show};

/// One axis: the range it covers, its ticks, and whether it is logarithmic.
#[derive(Clone, Debug)]
pub(super) struct Scale {
    pub(super) low: f64,
    pub(super) high: f64,
    pub(super) ticks: Vec<(f64, String)>,
    pub(super) log: bool,
}

impl Scale {
    /// A linear axis over exactly `low..=high`.
    pub(super) fn exact(low: f64, high: f64, target: f64) -> Result<Self, String> {
        Ok(Self {
            low,
            high,
            ticks: Ticks::nice(low, high, target)?.labeled(),
            log: false,
        })
    }

    /// A linear axis over exactly `low..=high` with ticks at multiples of `step`.
    pub(super) fn with_step(low: f64, high: f64, step: f64, label: impl Fn(f64) -> String) -> Self {
        let mut ticks = Vec::new();
        let mut k = (low / step - 1e-6).ceil();
        while k <= high / step + 1e-6 && ticks.len() < 200 {
            ticks.push((k * step, label(k)));
            k += 1.0;
        }
        Self {
            low,
            high,
            ticks,
            log: false,
        }
    }

    /// Distance between ticks.
    pub(super) fn step(&self) -> f64 {
        match &self.ticks[..] {
            [a, b, ..] => b.0 - a.0,
            _ => self.high - self.low,
        }
    }

    /// A linear axis rounded outward so every value fits between the first and last tick.
    pub(super) fn covering(low: f64, high: f64, target: f64) -> Result<Self, String> {
        Self::rounded_out(low, high, target, false)
    }

    /// Like [`Scale::covering`], with ticks at whole numbers only.
    pub(super) fn counting(low: f64, high: f64, target: f64) -> Result<Self, String> {
        Self::rounded_out(low, high, target, true)
    }

    fn rounded_out(low: f64, high: f64, target: f64, whole: bool) -> Result<Self, String> {
        let (low, high) = if low < high {
            (low, high)
        } else {
            let pad = if low == 0.0 { 1.0 } else { low.abs() * 0.5 };
            (low - pad, high + pad)
        };
        let (ticks, low, high) = Ticks::covering(low, high, target, whole)?;
        Ok(Self {
            low,
            high,
            ticks: ticks.labeled(),
            log: false,
        })
    }

    /// A base 10 logarithmic axis over whole decades.
    pub(super) fn decades(low: f64, high: f64) -> Result<Self, String> {
        if low <= 0.0 {
            return Err("a log scale needs every value to be more than 0".into());
        }
        let first = (low.log10() + 1e-9).floor();
        let mut last = (high.log10() - 1e-9).ceil();
        if last <= first {
            last = first + 1.0;
        }
        let every = ((last - first) / 10.0).ceil().max(1.0);
        // Plain numbers while they are short, powers of ten otherwise, and never a mix.
        let plain = first >= -3.0 && last <= 4.0;
        let mut ticks = Vec::new();
        let mut k = first;
        while k <= last {
            #[allow(clippy::cast_possible_truncation)]
            let v = 10f64.powi(k as i32);
            ticks.push((v, if plain { show(v) } else { power_of_ten(k) }));
            k += every;
        }
        #[allow(clippy::cast_possible_truncation)]
        Ok(Self {
            low: 10f64.powi(first as i32),
            high: 10f64.powi(last as i32),
            ticks,
            log: true,
        })
    }

    /// Position of `v` along the axis, 0 at the low end and 1 at the high end.
    pub(super) fn at(&self, v: f64) -> f64 {
        if self.log {
            (v / self.low).log10() / (self.high / self.low).log10()
        } else {
            (v - self.low) / (self.high - self.low)
        }
    }

    fn widest(&self) -> f64 {
        self.ticks
            .iter()
            .map(|(_, t)| text_width(t, SIZE))
            .fold(0.0, f64::max)
    }
}

/// A plotting area with its two scales.
#[derive(Clone, Debug)]
pub(super) struct Plot {
    pub(super) area: Rect,
    pub(super) x: Scale,
    pub(super) y: Scale,
}

impl Plot {
    /// Lays out an area under `top` that leaves room for the vertical tick labels.
    pub(super) fn new(top: f64, height: f64, x: Scale, y: Scale) -> Self {
        let left = MARGIN + y.widest() + 12.0;
        Self {
            area: Rect {
                x: left,
                y: top,
                w: WIDTH - MARGIN - 14.0 - left,
                h: height,
            },
            x,
            y,
        }
    }

    pub(super) fn sx(&self, v: f64) -> f64 {
        self.area.w.mul_add(self.x.at(v), self.area.x)
    }

    pub(super) fn sy(&self, v: f64) -> f64 {
        self.area
            .h
            .mul_add(-self.y.at(v), self.area.y + self.area.h)
    }

    pub(super) fn point(&self, x: f64, y: f64) -> (f64, f64) {
        (self.sx(x), self.sy(y))
    }

    /// Horizontal grid lines and vertical tick labels.
    pub(super) fn draw_y_axis(&self, c: &mut Canvas) {
        let a = self.area;
        let spacing = if self.y.ticks.len() > 1 {
            self.sy(self.y.ticks[0].0) - self.sy(self.y.ticks[1].0)
        } else {
            a.h
        };
        let every = stride(SIZE, spacing);
        for (i, (v, text)) in self.y.ticks.iter().enumerate() {
            let y = self.sy(*v);
            c.line((a.x, y), (a.x + a.w, y), GRID, 1.2);
            c.line((a.x - 5.0, y), (a.x, y), INK, 1.5);
            if i % every == 0 {
                c.text(a.x - 9.0, y + SIZE * 0.35, Anchor::End, text);
            }
        }
        c.line((a.x, a.y), (a.x, a.y + a.h), INK, 1.8);
    }

    /// Horizontal tick labels, and vertical grid lines when `grid` is set.
    /// Returns where the labels end.
    pub(super) fn draw_x_axis(&self, c: &mut Canvas, grid: bool) -> f64 {
        let a = self.area;
        let base = a.y + a.h;
        let spacing = if self.x.ticks.len() > 1 {
            self.sx(self.x.ticks[1].0) - self.sx(self.x.ticks[0].0)
        } else {
            a.w
        };
        let every = stride(self.x.widest(), spacing);
        for (i, (v, text)) in self.x.ticks.iter().enumerate() {
            let x = self.sx(*v);
            if grid && x > a.x + 1.0 {
                c.line((x, a.y), (x, base), GRID, 1.2);
            }
            c.line((x, base), (x, base + 5.0), INK, 1.5);
            if i % every == 0 {
                let half = text_width(text, SIZE) / 2.0;
                let x = x.min(WIDTH - 6.0 - half);
                c.text(x, base + 26.0, Anchor::Middle, text);
            }
        }
        c.line((a.x, base), (a.x + a.w, base), INK, 1.8);
        base + 32.0
    }
}

/// Labels every n-th tick so that labels of width `widest` stay apart.
pub(super) fn stride(widest: f64, spacing: f64) -> usize {
    [1usize, 2, 5, 10, 20, 50, 100]
        .into_iter()
        .find(|k| spacing * *k as f64 >= widest + 7.0)
        .unwrap_or(100)
}

/// Writes the vertical axis name above the axis, where it reads without turning the page.
pub(super) fn y_title(c: &mut Canvas, top: f64, text: &str) -> f64 {
    let mut y = top;
    for line in wrap(text, SIZE, 2.0f64.mul_add(-MARGIN, WIDTH)) {
        c.text(MARGIN, y + SIZE * 0.8, Anchor::Start, &line);
        y += SIZE * 1.2;
    }
    y + 20.0
}

/// Writes the horizontal axis name centered under the plot.
pub(super) fn x_title(c: &mut Canvas, area: Rect, top: f64, text: &str) -> f64 {
    // A name wider than a narrow plot uses the whole page instead of a tall column.
    let (center, width) = if text_width(text, SIZE) <= area.w {
        (area.x + area.w / 2.0, area.w)
    } else {
        (WIDTH / 2.0, 2.0f64.mul_add(-MARGIN, WIDTH))
    };
    let lines = wrap(text, SIZE, width);
    let height = lines.len() as f64 * SIZE * 1.2;
    c.centered_lines(center, top + 6.0 + height / 2.0, SIZE, &lines);
    top + height + 8.0
}

/// How a legend entry is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Swatch {
    Bar,
    LineAndMarker,
    Marker,
    Line,
    DashedLine,
    /// Edge of a region: dashed means the edge is not included. Width tells edges apart.
    Edge {
        dashed: bool,
        thick: bool,
    },
}

/// Width and dash of a region edge.
pub(super) fn edge_look(dashed: bool, thick: bool) -> (f64, &'static str) {
    (
        if thick { 4.6 } else { 2.6 },
        if dashed { "9 7" } else { "" },
    )
}

/// Draws legend entries in rows and returns where they end.
pub(super) fn legend(c: &mut Canvas, top: f64, entries: &[(usize, Swatch, String)]) -> f64 {
    if entries.is_empty() {
        return top;
    }
    let (mut x, mut y, mut height) = (MARGIN, top, 0.0f64);
    let sample = 40.0;
    for (index, swatch, name) in entries {
        let limit = WIDTH - 2.0 * MARGIN - sample - 8.0;
        let lines = wrap(name, SIZE, limit);
        let text = lines
            .iter()
            .map(|l| text_width(l, SIZE))
            .fold(0.0, f64::max);
        let w = sample + 8.0 + text;
        if x > MARGIN && x + w > WIDTH - MARGIN {
            x = MARGIN;
            y += height + 4.0;
            height = 0.0;
        }
        let style = STYLES[index % STYLES.len()];
        let mid = y + SIZE * 0.55;
        let (a, b) = ((x, mid), (x + sample, mid));
        match swatch {
            Swatch::Bar => c.styled_rect(Rect::centered(x + 22.0, mid, 30.0, 17.0), style),
            Swatch::LineAndMarker => {
                c.dashed_line(a, b, style.color, 2.6, style.dash);
                c.marker(*index, (x + sample / 2.0, mid));
            }
            Swatch::Marker => c.marker(*index, (x + 26.0, mid)),
            Swatch::Line => c.dashed_line(a, b, style.color, 2.8, style.dash),
            Swatch::Edge { dashed, thick } => {
                let (width, dash) = edge_look(*dashed, *thick);
                c.dashed_line(a, b, style.color, width, dash);
            }
            Swatch::DashedLine => c.dashed_line(a, b, INK, 2.2, "7 5"),
        }
        for (i, line) in lines.iter().enumerate() {
            let line_y = (SIZE * 1.2).mul_add(i as f64, mid + SIZE * 0.35);
            c.text(x + sample + 8.0, line_y, Anchor::Start, line);
        }
        height = height.max(lines.len() as f64 * SIZE * 1.2 + 2.0);
        x += w + 26.0;
    }
    y + height + 14.0
}

/// Clips the segment `a`-`b` to `r`.
pub(super) fn clip(a: (f64, f64), b: (f64, f64), r: Rect) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, a.0 - r.x),
        (dx, r.x + r.w - a.0),
        (-dy, a.1 - r.y),
        (dy, r.y + r.h - a.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    (t0 <= t1).then(|| {
        (
            (t0.mul_add(dx, a.0), t0.mul_add(dy, a.1)),
            (t1.mul_add(dx, a.0), t1.mul_add(dy, a.1)),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_keeps_only_the_inside_part() {
        let r = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let (a, b) = clip((-5.0, 5.0), (15.0, 5.0), r).unwrap();
        assert!((a.0 - 0.0).abs() < 1e-9 && (b.0 - 10.0).abs() < 1e-9);
        assert!(clip((-5.0, 20.0), (15.0, 20.0), r).is_none());
        assert!(clip((2.0, 2.0), (3.0, 3.0), r).is_some());
    }

    #[test]
    fn scales_cover_their_data() {
        for (a, b) in [
            (0.0, 9.0),
            (-3.0, 7.0),
            (5.0, 5.0),
            (0.0, 0.0),
            (1e14, 9e14),
        ] {
            let s = Scale::covering(a, b, 6.0).unwrap();
            assert!(s.low <= a && s.high >= b && s.low < s.high, "{a} {b}");
        }
        let s = Scale::decades(0.02, 4000.0).unwrap();
        assert_eq!(s.ticks.len(), 7);
        assert!((s.at(1.0) - 2.0 / 6.0).abs() < 1e-9);
        assert!(Scale::decades(0.0, 1.0).is_err());
    }
}
