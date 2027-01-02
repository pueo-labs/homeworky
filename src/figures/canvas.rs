//! Small SVG surface shared by every figure kind.
//!
//! All text goes through [`Canvas::text`] or [`Canvas::place`], which escape it and record the
//! space it takes. [`Canvas::finish`] refuses a drawing whose labels overlap or leave the page,
//! so a cramped figure is an error the writer can fix and never a picture nobody can read.

use std::fmt::Write as _;

/// Width of every figure in SVG user units.
pub(super) const WIDTH: f64 = 720.0;
/// Blank border around every figure.
pub(super) const MARGIN: f64 = 28.0;
/// Size of labels and tick labels.
pub(super) const SIZE: f64 = 17.0;
const TITLE_SIZE: f64 = 21.0;
const MAX_HEIGHT: f64 = 2_400.0;

/// Main ink color.
pub(super) const INK: &str = "#1a1a1a";
/// Color of helper lines such as leaders.
pub(super) const SOFT: &str = "#6b6b6b";
/// Color of grid lines.
pub(super) const GRID: &str = "#dcdcdc";

/// Look of one data series. Lightness, dash and marker all differ, so series stay apart in
/// grayscale and for color-blind readers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Style {
    pub(super) color: &'static str,
    pub(super) fill: &'static str,
    pub(super) striped: bool,
    pub(super) dash: &'static str,
}

/// Series styles, from darkest to lightest fill.
pub(super) const STYLES: [Style; 6] = [
    Style {
        color: "#0b4f8a",
        fill: "#0b4f8a",
        striped: false,
        dash: "",
    },
    Style {
        color: "#b34700",
        fill: "#f0a04b",
        striped: false,
        dash: "9 5",
    },
    Style {
        color: "#1a1a1a",
        fill: "#ffffff",
        striped: true,
        dash: "2 5",
    },
    Style {
        color: "#007a5e",
        fill: "#cfe8e0",
        striped: false,
        dash: "12 4 2 4",
    },
    Style {
        color: "#8a2b78",
        fill: "#8a2b78",
        striped: false,
        dash: "18 5",
    },
    Style {
        color: "#5c5c5c",
        fill: "#5c5c5c",
        striped: false,
        dash: "5 3",
    },
];

/// An axis-aligned box in SVG user units.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
}

impl Rect {
    pub(super) fn centered(cx: f64, cy: f64, w: f64, h: f64) -> Self {
        Self {
            x: cx - w / 2.0,
            y: cy - h / 2.0,
            w,
            h,
        }
    }

    pub(super) fn grown(self, by: f64) -> Self {
        Self {
            x: self.x - by,
            y: self.y - by,
            w: 2.0f64.mul_add(by, self.w),
            h: 2.0f64.mul_add(by, self.h),
        }
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    pub(super) fn contains(self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }

    pub(super) fn corners(self) -> [(f64, f64); 4] {
        [
            (self.x, self.y),
            (self.x + self.w, self.y),
            (self.x, self.y + self.h),
            (self.x + self.w, self.y + self.h),
        ]
    }
}

/// Horizontal anchor of a text line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Anchor {
    Start,
    Middle,
    End,
}

/// A figure being drawn.
#[derive(Debug)]
pub(super) struct Canvas {
    body: String,
    labels: Vec<(Rect, String)>,
    marks: Vec<Rect>,
    title: String,
    /// Outlines text in white, for labels that sit on grid lines or curves.
    pub(super) halo: bool,
    /// First free vertical position under the title.
    pub(super) top: f64,
}

impl Canvas {
    pub(super) fn new(title: &str) -> Self {
        let mut canvas = Self {
            body: String::new(),
            labels: Vec::new(),
            marks: Vec::new(),
            title: title.to_owned(),
            halo: false,
            top: MARGIN,
        };
        let lines = wrap(title, TITLE_SIZE * 1.07, 2.0f64.mul_add(-MARGIN, WIDTH));
        for line in lines {
            canvas.styled_text(
                WIDTH / 2.0,
                canvas.top + TITLE_SIZE * 0.8,
                TITLE_SIZE,
                Anchor::Middle,
                true,
                &line,
            );
            canvas.top += TITLE_SIZE * 1.3;
        }
        canvas.top += 14.0;
        canvas
    }

    /// Draws one line of text with its baseline at `y`.
    pub(super) fn text(&mut self, x: f64, y: f64, anchor: Anchor, text: &str) {
        self.styled_text(x, y, SIZE, anchor, false, text);
    }

    /// Draws a centered label in the color of the line it belongs to.
    pub(super) fn text_in(&mut self, x: f64, y: f64, text: &str, color: &str) {
        let start = self.body.len();
        self.text(x, y, Anchor::Middle, text);
        if self.body.len() > start {
            self.body
                .insert_str(start + "<text".len(), &format!(" fill=\"{color}\""));
        }
    }

    pub(super) fn styled_text(
        &mut self,
        x: f64,
        y: f64,
        size: f64,
        anchor: Anchor,
        bold: bool,
        text: &str,
    ) {
        if text.is_empty() {
            return;
        }
        let w = text_width(text, size) * if bold { 1.07 } else { 1.0 };
        let (left, name) = match anchor {
            Anchor::Start => (x, "start"),
            Anchor::Middle => (x - w / 2.0, "middle"),
            Anchor::End => (x - w, "end"),
        };
        self.labels.push((
            Rect {
                x: left,
                y: y - size * 0.8,
                w,
                h: size * 1.05,
            },
            text.to_owned(),
        ));
        let weight = if bold { " font-weight=\"bold\"" } else { "" };
        let halo = if self.halo {
            " stroke=\"#ffffff\" stroke-width=\"4\" stroke-linejoin=\"round\" paint-order=\"stroke\""
        } else {
            ""
        };
        let _ = writeln!(
            self.body,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" text-anchor=\"{name}\"{weight}{halo}>{}</text>",
            px(x),
            px(y),
            px(size),
            escape(text)
        );
    }

    /// Draws lines of text centered on `(cx, cy)`.
    pub(super) fn centered_lines(&mut self, cx: f64, cy: f64, size: f64, lines: &[String]) {
        let step = size * 1.2;
        let first = cy - step * (lines.len() as f64 - 1.0) / 2.0 + size * 0.35;
        for (i, line) in lines.iter().enumerate() {
            self.styled_text(
                cx,
                step.mul_add(i as f64, first),
                size,
                Anchor::Middle,
                false,
                line,
            );
        }
    }

    /// Draws `text` at the first candidate center that touches no label or mark and, when
    /// possible, none of the `soft` points. Returns whether a place was found.
    pub(super) fn place(
        &mut self,
        text: &str,
        candidates: &[(f64, f64)],
        bounds: Rect,
        soft: &[(f64, f64)],
    ) -> bool {
        let size = label_box(text);
        for avoid_soft in [true, false] {
            for &(cx, cy) in candidates {
                let r = Rect::centered(cx, cy, size.0, size.1);
                let inside = r.corners().iter().all(|&c| bounds.contains(c));
                if inside
                    && self.is_free(r)
                    && !(avoid_soft && soft.iter().any(|&p| r.grown(2.0).contains(p)))
                {
                    self.centered_lines(cx, cy, SIZE, &[text.to_owned()]);
                    return true;
                }
            }
        }
        false
    }

    /// Whether `r` touches no label and no reserved mark.
    pub(super) fn is_free(&self, r: Rect) -> bool {
        !self.labels.iter().any(|(l, _)| l.overlaps(r)) && !self.marks.iter().any(|m| m.overlaps(r))
    }

    /// Where the lowest label ends.
    pub(super) fn lowest_label(&self) -> f64 {
        self.labels
            .iter()
            .map(|(r, _)| r.y + r.h)
            .fold(0.0, f64::max)
    }

    /// Keeps later placed labels away from `r`.
    pub(super) fn reserve(&mut self, r: Rect) {
        self.marks.push(r);
    }

    pub(super) fn line(&mut self, a: (f64, f64), b: (f64, f64), color: &str, width: f64) {
        self.dashed_line(a, b, color, width, "");
    }

    pub(super) fn dashed_line(
        &mut self,
        a: (f64, f64),
        b: (f64, f64),
        color: &str,
        width: f64,
        dash: &str,
    ) {
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{color}\" stroke-width=\"{}\"{}/>",
            px(a.0),
            px(a.1),
            px(b.0),
            px(b.1),
            px(width),
            dash_attr(dash)
        );
    }

    pub(super) fn polyline(&mut self, points: &[(f64, f64)], color: &str, width: f64, dash: &str) {
        if points.len() < 2 {
            return;
        }
        let _ = writeln!(
            self.body,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\" stroke-linejoin=\"round\"{}/>",
            point_list(points),
            px(width),
            dash_attr(dash)
        );
    }

    pub(super) fn polygon(&mut self, points: &[(f64, f64)], fill: &str, stroke: &str, width: f64) {
        let _ = writeln!(
            self.body,
            "<polygon points=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>",
            point_list(points),
            px(width)
        );
    }

    /// Fills a region with a light see-through tint, so two overlapping regions look darker.
    pub(super) fn tint(&mut self, points: &[(f64, f64)]) {
        let _ = writeln!(
            self.body,
            "<polygon points=\"{}\" fill=\"#0b4f8a\" fill-opacity=\"0.17\"/>",
            point_list(points)
        );
    }

    pub(super) fn rect(&mut self, r: Rect, fill: &str, stroke: &str, width: f64, radius: f64) {
        let _ = writeln!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\"/>",
            px(r.x),
            px(r.y),
            px(r.w.max(0.0)),
            px(r.h.max(0.0)),
            px(radius),
            px(width)
        );
    }

    /// Fills `r` in a series style, with stripes when the style has them.
    pub(super) fn styled_rect(&mut self, r: Rect, style: Style) {
        self.rect(r, style.fill, INK, 1.2, 0.0);
        if style.striped {
            let mut y = r.y + 5.0;
            while y < r.y + r.h - 1.0 {
                self.line((r.x, y), (r.x + r.w, y), INK, 1.2);
                y += 6.0;
            }
        }
    }

    pub(super) fn circle(&mut self, c: (f64, f64), r: f64, fill: &str, stroke: &str, width: f64) {
        let _ = writeln!(
            self.body,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\"/>",
            px(c.0),
            px(c.1),
            px(r),
            px(width)
        );
    }

    /// Draws a path from data built by our own code. `data` never holds user text.
    pub(super) fn path(&mut self, data: &str, fill: &str, stroke: &str, width: f64) {
        let _ = writeln!(
            self.body,
            "<path d=\"{data}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
            px(width)
        );
    }

    /// Draws an arrowhead with its tip at `tip`, coming from `from`.
    pub(super) fn arrowhead(&mut self, from: (f64, f64), tip: (f64, f64), color: &str) {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let len = dx.hypot(dy);
        if len <= 0.0 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (bx, by) = (ux.mul_add(-13.0, tip.0), uy.mul_add(-13.0, tip.1));
        self.polygon(
            &[
                tip,
                (uy.mul_add(-5.5, bx), ux.mul_add(5.5, by)),
                (uy.mul_add(5.5, bx), ux.mul_add(-5.5, by)),
            ],
            color,
            color,
            0.5,
        );
    }

    /// Draws the marker of series `index` at `c`.
    pub(super) fn marker(&mut self, index: usize, c: (f64, f64)) {
        let color = STYLES[index % STYLES.len()].color;
        let (x, y) = c;
        match index % STYLES.len() {
            0 => self.circle(c, 5.0, color, "#ffffff", 1.0),
            1 => self.rect(Rect::centered(x, y, 10.0, 10.0), "#ffffff", color, 2.2, 0.0),
            2 => self.polygon(
                &[(x, y - 7.0), (x + 6.5, y + 5.0), (x - 6.5, y + 5.0)],
                color,
                "#ffffff",
                1.0,
            ),
            3 => self.polygon(
                &[(x, y - 7.0), (x + 7.0, y), (x, y + 7.0), (x - 7.0, y)],
                "#ffffff",
                color,
                2.2,
            ),
            4 => {
                self.line((x - 5.0, y - 5.0), (x + 5.0, y + 5.0), color, 2.6);
                self.line((x - 5.0, y + 5.0), (x + 5.0, y - 5.0), color, 2.6);
            }
            _ => {
                self.line((x - 6.0, y), (x + 6.0, y), color, 2.6);
                self.line((x, y - 6.0), (x, y + 6.0), color, 2.6);
            }
        }
    }

    /// Closes the drawing at `bottom` and returns the SVG document.
    pub(super) fn finish(self, bottom: f64, alt: &str) -> Result<String, String> {
        let height = bottom.ceil();
        if !height.is_finite() || height > MAX_HEIGHT {
            return Err(
                "the figure would be too tall for a page; use fewer items or shorter labels".into(),
            );
        }
        let page = Rect {
            x: 4.0,
            y: 4.0,
            w: WIDTH - 8.0,
            h: height - 8.0,
        };
        for (i, (r, text)) in self.labels.iter().enumerate() {
            if r.corners().iter().any(|&c| !page.contains(c)) {
                return Err(format!(
                    "the label \"{}\" does not fit on the page; shorten it",
                    preview(text)
                ));
            }
            if let Some((_, other)) = self.labels[i + 1..].iter().find(|(o, _)| o.overlaps(*r)) {
                return Err(format!(
                    "the labels \"{}\" and \"{}\" would overlap; shorten them or show fewer",
                    preview(text),
                    preview(other)
                ));
            }
        }
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" data-figure=\"1\" role=\"img\" aria-label=\"{t}\" font-family=\"Arial, Helvetica, 'Liberation Sans', 'Noto Sans', 'DejaVu Sans', sans-serif\" fill=\"{INK}\">\n<title>{t}</title>\n<desc>{d}</desc>\n<rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\n{body}</svg>\n",
            w = px(WIDTH),
            h = px(height),
            t = escape(&self.title),
            d = escape(alt),
            body = self.body
        );
        Ok(seal(&svg))
    }
}

const UNSEALED: &str = "data-figure=\"1\"";

/// Puts a checksum of the drawing in its first tag, so a later edit by hand can be noticed.
fn seal(svg: &str) -> String {
    let sum = crate::passages::sha256_hex(svg.as_bytes());
    svg.replacen(UNSEALED, &format!("data-figure=\"{}\"", &sum[..16]), 1)
}

/// Whether `svg` is a drawing of ours that nobody changed since.
pub(super) fn is_untouched(svg: &str) -> bool {
    const NAME: &str = "data-figure=\"";
    let Some(start) = svg.find(NAME).map(|i| i + NAME.len()) else {
        return false;
    };
    let Some(end) = svg[start..].find('"').map(|i| i + start) else {
        return false;
    };
    seal(&format!("{}1{}", &svg[..start], &svg[end..])) == svg
}

fn preview(text: &str) -> String {
    text.chars().take(40).collect()
}

fn dash_attr(dash: &str) -> String {
    if dash.is_empty() {
        String::new()
    } else {
        format!(" stroke-dasharray=\"{dash}\"")
    }
}

fn point_list(points: &[(f64, f64)]) -> String {
    points
        .iter()
        .map(|p| format!("{},{}", px(p.0), px(p.1)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Formats a coordinate with at most two decimals.
pub(super) fn px(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// Width and height a one-line label takes.
pub(super) fn label_box(text: &str) -> (f64, f64) {
    (text_width(text, SIZE), SIZE * 1.1)
}

/// Escapes text for SVG element content and attribute values.
pub(super) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Advance widths of printable ASCII in a common sans-serif face, per thousand of the font size.
const ASCII_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// Estimates text width on the wide side, so a different font on the reader's machine still fits.
pub(super) fn text_width(text: &str, size: f64) -> f64 {
    text.chars().map(char_width).sum::<f64>() * size * 1.1
}

fn char_width(c: char) -> f64 {
    let code = u32::from(c);
    if let Some(w) = code
        .checked_sub(32)
        .and_then(|i| ASCII_WIDTHS.get(i as usize))
    {
        return f64::from(*w) / 1000.0;
    }
    match code {
        // Combining marks, joiners and variation selectors take no room of their own.
        0x0300..=0x036F
        | 0x0591..=0x05C7
        | 0x0610..=0x061A
        | 0x064B..=0x065F
        | 0x200B..=0x200F
        | 0x20D0..=0x20FF
        | 0xFE00..=0xFE0F => 0.0,
        0x00B2 | 0x00B3 | 0x00B9 | 0x2070..=0x207E | 0x2080..=0x208E | 0x00B0 => 0.4,
        0x00A0 | 0x2009 | 0x202F | 0x00B7 => 0.33,
        // Hangul, Han, kana and full-width forms.
        0x1100..=0x11FF | 0x2E80..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 => 1.0,
        0x1_F000.. => 1.25,
        0x0900..=0x0FFF | 0x1000..=0x10FF | 0x1780..=0x17FF => 0.8,
        _ => 0.7,
    }
}

/// Splits `text` into lines no wider than `max`. Words that are too long are split.
pub(super) fn wrap(text: &str, size: f64, max: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for (word, spaced) in words(text) {
        let joined = if line.is_empty() {
            word.to_owned()
        } else if spaced {
            format!("{line} {word}")
        } else {
            format!("{line}{word}")
        };
        if text_width(&joined, size) <= max {
            line = joined;
            continue;
        }
        // Scripts without spaces continue on the same line; other long words start a new one.
        if !line.is_empty() && !word.chars().any(is_unspaced) {
            lines.push(std::mem::take(&mut line));
        } else if !line.is_empty() && spaced {
            line.push(' ');
        }
        for c in word.chars() {
            let next = text_width(&line, size) + char_width(c) * size * 1.1;
            if next > max && !line.trim().is_empty() && char_width(c) > 0.0 {
                lines.push(std::mem::take(&mut line).trim().to_owned());
            }
            line.push(c);
        }
    }
    if !line.trim().is_empty() {
        lines.push(line);
    }
    lines
}

/// Splits text where a line may end: at spaces, and after a hyphen inside a long word. The flag
/// says whether a space comes before the piece.
fn words(text: &str) -> impl Iterator<Item = (&str, bool)> {
    text.split_whitespace().flat_map(|word| {
        let hyphenated = word.chars().filter(|c| c.is_alphabetic()).count() > 7;
        let mut first = true;
        word.split_inclusive(move |c| hyphenated && c == '-')
            .map(move |piece| (piece, std::mem::take(&mut first)))
    })
}

/// Whether wrapping `text` at `max` would have to split a word.
pub(super) fn splits_words(text: &str, size: f64, max: f64) -> bool {
    words(text)
        .map(|(w, _)| w)
        .any(|w| text_width(w, size) > max && !w.chars().any(is_unspaced))
}

fn is_unspaced(c: char) -> bool {
    matches!(u32::from(c), 0x0E00..=0x0EFF | 0x2E80..=0xA4CF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_refuses_overlapping_and_clipped_labels() {
        let mut c = Canvas::new("Title");
        c.text(100.0, 200.0, Anchor::Start, "first label");
        c.text(120.0, 204.0, Anchor::Start, "second label");
        assert!(c.finish(300.0, "x").unwrap_err().contains("overlap"));
        let mut c = Canvas::new("Title");
        c.text(700.0, 200.0, Anchor::Start, "runs off the page");
        assert!(c.finish(300.0, "x").unwrap_err().contains("does not fit"));
    }

    #[test]
    fn wrapping_keeps_every_character_and_the_width() {
        for text in [
            "a short line and another one that is longer",
            "Donaudampfschifffahrtsgesellschaftskapitaen sagt hallo",
            "\u{6c34}\u{306e}\u{5faa}\u{74b0}\u{306f}\u{592a}\u{967d}\u{306e}\u{71b1}\u{3067}\u{52d5}\u{304f}",
        ] {
            let lines = wrap(text, 17.0, 90.0);
            assert!(lines.len() > 1, "{text}");
            assert!(
                lines.iter().all(|l| text_width(l, 17.0) <= 90.5),
                "{lines:?}"
            );
            let squash = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(squash(&lines.concat()), squash(text));
        }
        assert_eq!(wrap("   ", 17.0, 90.0), Vec::<String>::new());
    }

    #[test]
    fn escape_covers_markup_characters() {
        assert_eq!(
            escape("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }
}
