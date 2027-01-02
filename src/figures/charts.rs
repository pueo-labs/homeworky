//! Bar, line, scatter and histogram charts.

use std::fmt::Write as _;

use super::canvas::{
    Anchor, Canvas, INK, MARGIN, Rect, SIZE, SOFT, STYLES, WIDTH, splits_words, text_width, wrap,
};
use super::number::{show, show_rounded};
use super::plot::{Plot, Scale, Swatch, legend, x_title, y_title};
use super::spec::{Fields, label, number};
use super::{Drawn, top};
use crate::json::JsonValue;

const PLOT_HEIGHT: f64 = 330.0;
const MAX_POINTS: usize = 400;

// ---------------------------------------------------------------------------------------------
// Bars
// ---------------------------------------------------------------------------------------------

struct BarSeries {
    name: String,
    values: Vec<Option<f64>>,
    errors: Vec<Option<f64>>,
}

struct Bars {
    categories: Vec<String>,
    series: Vec<BarSeries>,
    has_errors: bool,
}

impl Bars {
    fn cells(&self) -> impl Iterator<Item = (usize, usize, f64, f64)> + '_ {
        self.series.iter().enumerate().flat_map(|(s, series)| {
            series
                .values
                .iter()
                .enumerate()
                .filter_map(move |(k, v)| v.map(|v| (s, k, v, series.errors[k].unwrap_or(0.0))))
        })
    }
}

/// Numbers of a series. `null` means there is no measurement, and stays a gap.
fn optional_numbers(items: &[JsonValue], at: &str) -> Result<Vec<Option<f64>>, String> {
    items
        .iter()
        .map(|v| {
            if *v == JsonValue::Null {
                Ok(None)
            } else {
                number(v, at).map(|n| Some(n.value))
            }
        })
        .collect()
}

fn values_for(f: &Fields<'_>, key: &str, at: &str, n: usize) -> Result<Vec<Option<f64>>, String> {
    let values = optional_numbers(f.need_list(key, MAX_POINTS)?, at)?;
    if values.len() != n {
        return Err(format!(
            "{at} has {} {key} for {n} categories",
            values.len()
        ));
    }
    Ok(values)
}

fn read_errors(f: &Fields<'_>, at: &str, n: usize) -> Result<Vec<Option<f64>>, String> {
    if !f.has("errors") {
        return Ok(vec![None; n]);
    }
    let errors = values_for(f, "errors", at, n)?;
    if errors.iter().flatten().any(|e| *e < 0.0) {
        return Err(format!("{at} has a negative error"));
    }
    Ok(errors)
}

fn categories(f: &Fields<'_>) -> Result<Vec<String>, String> {
    let names = f
        .need_list("categories", 30)?
        .iter()
        .map(|v| label(v, "a category"))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(i) = names.iter().position(String::is_empty) {
        return Err(format!("category {} has no name", i + 1));
    }
    Ok(names)
}

fn read_bars(f: &Fields<'_>) -> Result<Bars, String> {
    let categories = categories(f)?;
    let n = categories.len();
    let mut series = Vec::new();
    if f.has("values") == f.has("series") {
        return Err("give \"values\" for one set of bars, or \"series\" for several".into());
    }
    if f.has("values") {
        series.push(BarSeries {
            name: String::new(),
            values: values_for(f, "values", "the chart", n)?,
            errors: read_errors(f, "the chart", n)?,
        });
    } else {
        if f.has("errors") {
            return Err("put \"errors\" inside each series".into());
        }
        for (i, v) in f.need_list("series", 4)?.iter().enumerate() {
            let at = format!("series {}", i + 1);
            let s = Fields::new(v, &at, &["name", "values", "errors"])?;
            series.push(BarSeries {
                name: s.need_text("name")?,
                values: values_for(&s, "values", &at, n)?,
                errors: read_errors(&s, &at, n)?,
            });
        }
    }
    let has_errors = series.iter().any(|s| s.errors.iter().any(Option::is_some));
    if has_errors && !f.has("error_label") {
        return Err(
            "say what the error bars show in \"error_label\", for example \"Standard error\""
                .into(),
        );
    }
    let bars = Bars {
        categories,
        series,
        has_errors,
    };
    if bars.cells().next().is_none() {
        return Err("there is no value to draw".into());
    }
    Ok(bars)
}

pub(super) fn bar(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(
        value,
        &[
            "x_label",
            "y_label",
            "categories",
            "values",
            "series",
            "errors",
            "error_label",
            "horizontal",
        ],
    )?;
    let (x_label, y_label) = (f.need_text("x_label")?, f.need_text("y_label")?);
    let error_label = f.text("error_label")?;
    let bars = read_bars(&f)?;
    let low = bars.cells().map(|b| b.2 - b.3).fold(0.0, f64::min);
    let high = bars.cells().map(|b| b.2 + b.3).fold(0.0, f64::max);
    // Zero is always on the axis, so bar length is proportional to the value.
    let high = if low == 0.0 && high == 0.0 { 1.0 } else { high };
    let scale = if bars.cells().all(|b| b.2.fract() == 0.0) {
        Scale::counting(low, high, 6.0)?
    } else {
        Scale::covering(low, high, 6.0)?
    };

    let mut c = Canvas::new(title);
    c.halo = true;
    let mut entries: Vec<(usize, Swatch, String)> = bars
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.name.is_empty())
        .map(|(i, s)| (i, Swatch::Bar, s.name.clone()))
        .collect();
    if entries.len() == 1 {
        entries.clear();
    }
    let first = c.top;
    let y = legend(&mut c, first, &entries);

    let n = bars.categories.len() as f64;
    let band = (WIDTH - 2.0 * MARGIN - 90.0) / n;
    let cramped = band / bars.series.len() as f64 - 4.0 < 12.0
        || bars
            .categories
            .iter()
            .any(|t| splits_words(t, SIZE, band - 10.0) || wrap(t, SIZE, band - 10.0).len() > 3);
    let horizontal = f.flag("horizontal")?.unwrap_or(cramped);
    let mut bottom = if horizontal {
        horizontal_bars(&mut c, y, &bars, &scale, (&x_label, &y_label))
    } else {
        vertical_bars(&mut c, y, &bars, scale, (&x_label, &y_label))
    };
    if bars.has_errors {
        bottom = note(&mut c, bottom, &format!("Error bars: {error_label}"));
    }
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 18.0,
        alt: bar_alt(&bars, &x_label, &y_label, &error_label),
    })
}

fn bar_alt(bars: &Bars, x_label: &str, y_label: &str, error_label: &str) -> String {
    let lists: Vec<String> = bars
        .series
        .iter()
        .map(|s| {
            let items: Vec<String> = bars
                .categories
                .iter()
                .enumerate()
                .map(|(k, name)| {
                    let value = s.values[k].map_or("no data".into(), show);
                    let error =
                        s.errors[k].map_or(String::new(), |e| format!(" \u{b1} {}", show(e)));
                    format!("{name}: {value}{error}")
                })
                .collect();
            if s.name.is_empty() {
                items.join("; ")
            } else {
                format!("{}: {}", s.name, items.join("; "))
            }
        })
        .collect();
    let errors = if bars.has_errors {
        format!(" Error bars: {error_label}.")
    } else {
        String::new()
    };
    format!(
        "Bar chart of {y_label} by {x_label}. {}.{errors}",
        lists.join(". ")
    )
}

fn note(c: &mut Canvas, top: f64, text: &str) -> f64 {
    let lines = wrap(text, SIZE, WIDTH - 2.0 * MARGIN);
    let height = lines.len() as f64 * SIZE * 1.2;
    c.centered_lines(WIDTH / 2.0, top + 4.0 + height / 2.0, SIZE, &lines);
    top + height + 6.0
}

fn vertical_bars(
    c: &mut Canvas,
    top: f64,
    bars: &Bars,
    scale: Scale,
    (x_label, y_label): (&str, &str),
) -> f64 {
    let y = y_title(c, top, y_label);
    let flat = Scale {
        low: 0.0,
        high: bars.categories.len() as f64,
        ticks: Vec::new(),
        log: false,
    };
    let plot = Plot::new(y, PLOT_HEIGHT, flat, scale);
    plot.draw_y_axis(c);
    let band = plot.area.w / bars.categories.len() as f64;
    let group = band
        * if bars.categories.len() == 1 {
            0.4
        } else {
            0.74
        };
    let w = (group / bars.series.len() as f64).min(90.0);
    let group = w * bars.series.len() as f64;
    let zero = plot.sy(0.0);
    let show_values = bars.cells().all(|b| {
        text_width(&show(b.2), SIZE) <= w.max(if bars.series.len() == 1 { band } else { 0.0 }) - 4.0
    });
    let center = |s: usize, k: usize| {
        band.mul_add(k as f64 + 0.5, plot.area.x) - group / 2.0 + w * (s as f64 + 0.5)
    };
    for (s, k, v, _) in bars.cells() {
        let y = plot.sy(v);
        let r = Rect {
            x: center(s, k) - w / 2.0,
            y: y.min(zero),
            w,
            h: (y - zero).abs(),
        };
        c.styled_rect(r, STYLES[s]);
    }
    c.line(
        (plot.area.x, zero),
        (plot.area.x + plot.area.w, zero),
        INK,
        2.0,
    );
    for (s, k, v, e) in bars.cells() {
        let x = center(s, k);
        if e > 0.0 {
            let (a, b) = (plot.sy(v + e), plot.sy(v - e));
            for (color, width) in [("#ffffff", 5.0), (INK, 1.8)] {
                c.line((x, a), (x, b), color, width);
                c.line((x - 6.0, a), (x + 6.0, a), color, width);
                c.line((x - 6.0, b), (x + 6.0, b), color, width);
            }
        }
        if show_values {
            let y = if v < 0.0 {
                plot.sy(v - e) + SIZE
            } else {
                plot.sy(v + e) - 6.0
            };
            c.text(x, y, Anchor::Middle, &show(v));
        }
    }
    let unclear = mark_missing(c, bars, |s, k| (center(s, k), zero - 8.0), w);

    let mut labels_end = plot.area.y + plot.area.h;
    // Values under the axis of a bar that reaches the bottom need room too.
    if show_values
        && bars
            .cells()
            .any(|b| plot.sy(b.2 - b.3) > labels_end - 20.0 && b.2 < 0.0)
    {
        labels_end += 20.0;
    }
    let start = labels_end + 10.0;
    for (k, name) in bars.categories.iter().enumerate() {
        let lines = wrap(name, SIZE, band - 10.0);
        let x = band.mul_add(k as f64 + 0.5, plot.area.x);
        let h = lines.len() as f64 * SIZE * 1.2;
        c.centered_lines(x, start + h / 2.0, SIZE, &lines);
        labels_end = labels_end.max(start + h);
    }
    let bottom = x_title(c, plot.area, labels_end + 2.0, x_label);
    if unclear {
        note(c, bottom, "? = no data")
    } else {
        bottom
    }
}

/// Marks gaps. Returns whether a mark needs explaining because "no data" did not fit.
fn mark_missing(
    c: &mut Canvas,
    bars: &Bars,
    at: impl Fn(usize, usize) -> (f64, f64),
    w: f64,
) -> bool {
    let mut unclear = false;
    for (s, series) in bars.series.iter().enumerate() {
        for (k, v) in series.values.iter().enumerate() {
            if v.is_none() {
                let (x, y) = at(s, k);
                let text = if text_width("no data", SIZE) < w {
                    "no data"
                } else {
                    unclear = true;
                    "?"
                };
                c.text(x, y, Anchor::Middle, text);
            }
        }
    }
    unclear
}

fn horizontal_bars(
    c: &mut Canvas,
    top: f64,
    bars: &Bars,
    scale: &Scale,
    (x_label, y_label): (&str, &str),
) -> f64 {
    let y = y_title(c, top, x_label);
    let limit = 230.0;
    let names: Vec<Vec<String>> = bars
        .categories
        .iter()
        .map(|t| wrap(t, SIZE, limit))
        .collect();
    let name_width = names
        .iter()
        .flatten()
        .map(|l| text_width(l, SIZE))
        .fold(0.0, f64::max);
    let thick = if bars.series.len() == 1 { 26.0 } else { 20.0 };
    let bands: Vec<f64> = names
        .iter()
        .map(|l| (bars.series.len() as f64 * thick).max(l.len() as f64 * SIZE * 1.2) + 14.0)
        .collect();
    let names_end = MARGIN + name_width;
    let plot_with = |left: f64, right: f64| Plot {
        area: Rect {
            x: names_end + 12.0 + left,
            y,
            w: WIDTH - MARGIN - right - (names_end + 12.0 + left),
            h: bands.iter().sum(),
        },
        x: scale.clone(),
        y: Scale {
            low: 0.0,
            high: 1.0,
            ticks: Vec::new(),
            log: false,
        },
    };
    // Give the value labels at the bar ends just the room they need on each side.
    let (mut left, mut right) = (0.0, 14.0);
    let plot = loop {
        let plot = plot_with(left, right);
        let (mut more_left, mut more_right) = (false, false);
        for (_, _, v, e) in bars.cells() {
            let w = text_width(&show(v), SIZE) + 10.0;
            more_left |= v < 0.0 && plot.sx(v - e) - w < names_end + 6.0;
            more_right |= v >= 0.0 && plot.sx(v + e) + w > WIDTH - 8.0;
        }
        if !(more_left || more_right) || left + right > 300.0 {
            break plot;
        }
        left += if more_left { 6.0 } else { 0.0 };
        right += if more_right { 6.0 } else { 0.0 };
    };
    let axis_end = plot.draw_x_axis(c, true);
    let zero = plot.sx(0.0);
    let mut tops = Vec::new();
    let mut ty = y;
    for (lines, band) in names.iter().zip(&bands) {
        tops.push(ty + (band - bars.series.len() as f64 * thick) / 2.0);
        let h = ty + band / 2.0;
        let first = h - lines.len() as f64 * SIZE * 0.6 + SIZE * 0.95;
        for (i, line) in lines.iter().enumerate() {
            let ly = (SIZE * 1.2).mul_add(i as f64, first);
            c.text(MARGIN + name_width, ly, Anchor::End, line);
        }
        ty += band;
    }
    for (s, k, v, e) in bars.cells() {
        let x = plot.sx(v);
        let r = Rect {
            x: x.min(zero),
            y: thick.mul_add(s as f64, tops[k]),
            w: (x - zero).abs(),
            h: thick,
        };
        c.styled_rect(r, STYLES[s]);
        let mid = r.y + thick / 2.0;
        if e > 0.0 {
            let (a, b) = (plot.sx(v - e), plot.sx(v + e));
            for (color, width) in [("#ffffff", 5.0), (INK, 1.8)] {
                c.line((a, mid), (b, mid), color, width);
                c.line((a, mid - 6.0), (a, mid + 6.0), color, width);
                c.line((b, mid - 6.0), (b, mid + 6.0), color, width);
            }
        }
        let base = mid + SIZE * 0.35;
        if v < 0.0 {
            c.text(plot.sx(v - e) - 6.0, base, Anchor::End, &show(v));
        } else {
            c.text(plot.sx(v + e) + 6.0, base, Anchor::Start, &show(v));
        }
    }
    for (s, series) in bars.series.iter().enumerate() {
        for (k, _) in series
            .values
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_none())
        {
            let mid = thick.mul_add(s as f64 + 0.5, tops[k]);
            c.text(zero + 8.0, mid + SIZE * 0.35, Anchor::Start, "no data");
        }
    }
    c.line((zero, y), (zero, plot.area.y + plot.area.h), INK, 2.0);
    x_title(c, plot.area, axis_end, y_label)
}

// ---------------------------------------------------------------------------------------------
// Lines and points
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Sample {
    x: f64,
    /// `None` is a gap in the line.
    y: Option<f64>,
    error: f64,
}

struct XySeries {
    name: String,
    samples: Vec<Sample>,
}

fn read_points(f: &Fields<'_>, at: &str) -> Result<Vec<Sample>, String> {
    f.need_list("points", MAX_POINTS)?
        .iter()
        .map(|v| {
            let bad = || format!("a point in {at} must be [x, y] or [x, y, error]");
            let parts = v.as_array().ok_or_else(bad)?;
            if !(2..=3).contains(&parts.len()) {
                return Err(bad());
            }
            let name = format!("a point in {at}");
            let y = if parts[1] == JsonValue::Null {
                None
            } else {
                Some(number(&parts[1], &name)?.value)
            };
            let error = match parts.get(2) {
                Some(e) => number(e, &name)?.value,
                None => 0.0,
            };
            if error < 0.0 {
                return Err(format!("{at} has a negative error"));
            }
            Ok(Sample {
                x: number(&parts[0], &name)?.value,
                y,
                error,
            })
        })
        .collect()
}

fn read_xy(f: &Fields<'_>, names: &[String]) -> Result<Vec<XySeries>, String> {
    let by_name = |f: &Fields<'_>, at: &str| -> Result<Vec<Sample>, String> {
        Ok(values_for(f, "values", at, names.len())?
            .into_iter()
            .enumerate()
            .map(|(i, y)| Sample {
                x: i as f64,
                y,
                error: 0.0,
            })
            .collect())
    };
    let key = if names.is_empty() { "points" } else { "values" };
    let read = |f: &Fields<'_>, at: &str| {
        if names.is_empty() {
            read_points(f, at)
        } else {
            by_name(f, at)
        }
    };
    let mut out = Vec::new();
    if f.has(key) == f.has("series") {
        return Err(format!(
            "give \"{key}\" for one set of data, or \"series\" for several"
        ));
    }
    if f.has(key) {
        out.push(XySeries {
            name: String::new(),
            samples: read(f, "the chart")?,
        });
    } else {
        for (i, v) in f.need_list("series", 6)?.iter().enumerate() {
            let at = format!("series {}", i + 1);
            let s = Fields::new(v, &at, &["name", key])?;
            out.push(XySeries {
                name: s.need_text("name")?,
                samples: read(&s, &at)?,
            });
        }
    }
    if out.iter().all(|s| s.samples.iter().all(|p| p.y.is_none())) {
        return Err("there is no value to draw".into());
    }
    Ok(out)
}

/// Picks the axis for `values`, honoring a requested range only when it shows all the data.
fn pick_scale(
    f: &Fields<'_>,
    range_key: &str,
    scale_key: &str,
    values: &[f64],
    zero_based: bool,
) -> Result<Scale, String> {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let log = f.choice(scale_key, &["linear", "log"])? == "log";
    if let Some((a, b)) = f.range(range_key)? {
        if log {
            return Err(format!("\"{range_key}\" cannot be used with a log scale"));
        }
        if low < a || high > b {
            return Err(format!(
                "\"{range_key}\" would hide data; the values go from {} to {}",
                show(low),
                show(high)
            ));
        }
        return Scale::exact(a, b, 7.0);
    }
    if log {
        return Scale::decades(low, high);
    }
    let low = if zero_based && low > 0.0 && low <= high * 0.5 {
        0.0
    } else {
        low
    };
    Scale::covering(low, high, 7.0)
}

pub(super) fn line(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    xy_chart(value, title, true)
}

pub(super) fn scatter(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    xy_chart(value, title, false)
}

struct Fit {
    slope: f64,
    intercept: f64,
    /// `None` when all y values are the same, because there is no variation to explain.
    r2: Option<f64>,
}

/// Ordinary least squares.
fn least_squares(samples: &[Sample]) -> Result<Fit, String> {
    let points: Vec<(f64, f64)> = samples
        .iter()
        .filter_map(|s| s.y.map(|y| (s.x, y)))
        .collect();
    let n = points.len() as f64;
    if points.len() < 2 {
        return Err("a best fit line needs at least two points".into());
    }
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let syy: f64 = points.iter().map(|p| (p.1 - my).powi(2)).sum();
    if sxx <= 0.0 {
        return Err("a best fit line needs points with different x values".into());
    }
    // Adding up equal values leaves a tiny remainder, which is not variation.
    if syy <= n * my * my * 1e-24 {
        return Ok(Fit {
            slope: 0.0,
            intercept: points[0].1,
            r2: None,
        });
    }
    let slope = sxy / sxx;
    Ok(Fit {
        slope,
        intercept: slope.mul_add(-mx, my),
        r2: Some(sxy * sxy / (sxx * syy)),
    })
}

impl Fit {
    /// The equation, with R squared when there is one.
    fn describe(&self) -> String {
        let equation = self.equation();
        self.r2.map_or(equation.clone(), |r2| {
            format!("{equation}, R\u{b2} {}", equals_rounded(r2))
        })
    }

    fn equation(&self) -> String {
        let short = |v: f64| show(format!("{v:.3e}").parse().unwrap_or(v));
        if self.r2.is_none() {
            return format!("y = {}", show(self.intercept));
        }
        let sign = if self.intercept < 0.0 {
            "\u{2212}"
        } else {
            "+"
        };
        format!(
            "y \u{2248} {}x {sign} {}",
            short(self.slope),
            short(self.intercept.abs())
        )
    }
}

#[allow(clippy::too_many_lines)]
fn xy_chart(value: &JsonValue, title: &str, joined: bool) -> Result<Drawn, String> {
    let mut allowed = vec![
        "x_label",
        "y_label",
        "points",
        "series",
        "error_label",
        "x_range",
        "y_range",
        "y_scale",
        "x_scale",
    ];
    if joined {
        allowed.extend(["categories", "values"]);
    } else {
        allowed.push("fit");
    }
    let f = top(value, &allowed)?;
    let (x_label, y_label) = (f.need_text("x_label")?, f.need_text("y_label")?);
    let names = if joined && f.has("categories") {
        if f.has("x_range") || f.has("x_scale") {
            return Err("\"x_range\" and \"x_scale\" do not apply to named categories".into());
        }
        categories(&f)?
    } else {
        Vec::new()
    };
    let mut series = read_xy(&f, &names)?;
    if joined {
        for s in &mut series {
            s.samples.sort_by(|a, b| a.x.total_cmp(&b.x));
            if s.samples
                .windows(2)
                .any(|w| w[0].x.total_cmp(&w[1].x).is_eq())
            {
                return Err(
                    "a line chart needs one value per x; use \"scatter\" for repeated x values"
                        .into(),
                );
            }
        }
    }
    let error_label = f.text("error_label")?;
    let has_errors = series
        .iter()
        .any(|s| s.samples.iter().any(|p| p.error > 0.0));
    if has_errors && error_label.is_empty() {
        return Err(
            "say what the error bars show in \"error_label\", for example \"Standard error\""
                .into(),
        );
    }
    let fit = if !joined && f.choice("fit", &["none", "linear"])? == "linear" {
        if series.len() > 1 || f.has("x_scale") || f.has("y_scale") {
            return Err("\"fit\" works with one set of points on linear axes".into());
        }
        Some(least_squares(&series[0].samples)?)
    } else {
        None
    };

    let all = || series.iter().flat_map(|s| &s.samples);
    let xs: Vec<f64> = all().map(|p| p.x).collect();
    let ys: Vec<f64> = all()
        .filter_map(|p| p.y.map(|y| [y - p.error, y + p.error]))
        .flatten()
        .collect();
    let x = if names.is_empty() {
        pick_scale(&f, "x_range", "x_scale", &xs, true)?
    } else {
        let n = names.len() as f64;
        Scale {
            low: -0.5,
            high: n - 0.5,
            ticks: Vec::new(),
            log: false,
        }
    };
    let y = pick_scale(&f, "y_range", "y_scale", &ys, true)?;
    let cut = if y.log {
        None
    } else if y.low > 0.0 {
        Some(format!(
            "The vertical axis starts at {}, not 0.",
            show(y.low)
        ))
    } else if y.high < 0.0 {
        Some("The vertical axis does not include 0.".to_owned())
    } else {
        None
    };

    let mut c = Canvas::new(title);
    c.halo = true;
    let swatch = if joined {
        Swatch::LineAndMarker
    } else {
        Swatch::Marker
    };
    let mut entries: Vec<(usize, Swatch, String)> = Vec::new();
    if series.len() > 1 || fit.is_some() {
        for (i, s) in series.iter().enumerate() {
            let name = if s.name.is_empty() { "Data" } else { &s.name };
            entries.push((i, swatch, name.to_owned()));
        }
    }
    if let Some(fit) = &fit {
        entries.push((
            0,
            Swatch::DashedLine,
            format!("Best fit: {}", fit.describe()),
        ));
    }
    let first = c.top;
    let top = legend(&mut c, first, &entries);
    let top = y_title(&mut c, top, &y_label);
    let plot = Plot::new(top, PLOT_HEIGHT, x, y);
    plot.draw_y_axis(&mut c);
    let labels_end = if names.is_empty() {
        plot.draw_x_axis(&mut c, true)
    } else {
        category_axis(&mut c, &plot, &names)?
    };
    if plot.y.low < 0.0 && plot.y.high > 0.0 {
        let y = plot.sy(0.0);
        c.line((plot.area.x, y), (plot.area.x + plot.area.w, y), INK, 1.8);
    }
    for (i, s) in series.iter().enumerate() {
        draw_series(&mut c, &plot, i, s, joined);
    }
    if let Some(fit) = &fit {
        let (a, b) = xs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(*v), b.max(*v))
            });
        let at = |x: f64| plot.point(x, fit.slope.mul_add(x, fit.intercept));
        if let Some((p, q)) = super::plot::clip(at(a), at(b), plot.area) {
            c.dashed_line(p, q, INK, 2.2, "7 5");
        }
    }
    let mut bottom = x_title(&mut c, plot.area, labels_end, &x_label);
    if has_errors {
        bottom = note(&mut c, bottom, &format!("Error bars: {error_label}"));
    }
    if let Some(cut) = &cut {
        bottom = note(&mut c, bottom, cut);
    }
    let mut alt = xy_alt(&series, &names, joined, &x_label, &y_label);
    if has_errors {
        let _ = write!(alt, " Error bars: {error_label}.");
    }
    if let Some(fit) = &fit {
        let _ = write!(alt, " Calculated best fit line: {}.", fit.describe());
    }
    if plot.y.log || plot.x.log {
        alt.push_str(" Logarithmic scale.");
    }
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 18.0,
        alt,
    })
}

fn equals_rounded(v: f64) -> String {
    let text = show_rounded(v, 3);
    if text.starts_with('\u{2248}') {
        text
    } else {
        format!("= {text}")
    }
}

fn xy_alt(
    series: &[XySeries],
    names: &[String],
    joined: bool,
    x_label: &str,
    y_label: &str,
) -> String {
    let lists: Vec<String> = series
        .iter()
        .map(|s| {
            let items: Vec<String> = s
                .samples
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let y = p.y.map_or("no data".into(), show);
                    let error = if p.error > 0.0 {
                        format!(" \u{b1} {}", show(p.error))
                    } else {
                        String::new()
                    };
                    match names.get(i) {
                        Some(name) => format!("{name}: {y}{error}"),
                        None => format!("({}, {y}{error})", show(p.x)),
                    }
                })
                .collect();
            let sep = if names.is_empty() { ", " } else { "; " };
            if s.name.is_empty() {
                items.join(sep)
            } else {
                format!("{}: {}", s.name, items.join(sep))
            }
        })
        .collect();
    let kind = if joined { "Line chart" } else { "Scatter plot" };
    format!(
        "{kind} of {y_label} against {x_label}. {}.",
        lists.join(". ")
    )
}

fn category_axis(c: &mut Canvas, plot: &Plot, names: &[String]) -> Result<f64, String> {
    let band = plot.area.w / names.len() as f64;
    let base = plot.area.y + plot.area.h;
    c.line(
        (plot.area.x, base),
        (plot.area.x + plot.area.w, base),
        INK,
        1.8,
    );
    let mut end = base;
    for (i, name) in names.iter().enumerate() {
        let lines = wrap(name, SIZE, band - 6.0);
        if splits_words(name, SIZE, band - 6.0) || lines.len() > 4 {
            return Err(format!(
                "the category names are too long for {} places on a line chart; shorten them",
                names.len()
            ));
        }
        let x = plot.sx(i as f64);
        c.line((x, base), (x, base + 5.0), INK, 1.5);
        let h = lines.len() as f64 * SIZE * 1.2;
        c.centered_lines(x, base + 9.0 + h / 2.0, SIZE, &lines);
        end = end.max(base + 9.0 + h);
    }
    Ok(end)
}

fn draw_series(c: &mut Canvas, plot: &Plot, index: usize, s: &XySeries, joined: bool) {
    let style = STYLES[index];
    if joined {
        let mut run = Vec::new();
        for p in &s.samples {
            if let Some(y) = p.y {
                run.push(plot.point(p.x, y));
            } else {
                c.polyline(&run, style.color, 2.6, style.dash);
                run.clear();
            }
        }
        c.polyline(&run, style.color, 2.6, style.dash);
    }
    for p in &s.samples {
        let Some(y) = p.y else { continue };
        let at = plot.point(p.x, y);
        if p.error > 0.0 {
            // On a log axis the low end can fall below the axis; it then stops at the edge.
            let (hi, lo) = (plot.sy(y + p.error), plot.sy(y - p.error));
            c.line((at.0, hi), (at.0, lo), SOFT, 1.8);
            for cap in [hi, lo] {
                c.line((at.0 - 6.0, cap), (at.0 + 6.0, cap), SOFT, 1.8);
            }
        }
        c.marker(index, at);
    }
}

// ---------------------------------------------------------------------------------------------
// Histogram
// ---------------------------------------------------------------------------------------------

pub(super) fn histogram(value: &JsonValue, title: &str) -> Result<Drawn, String> {
    let f = top(
        value,
        &[
            "x_label",
            "y_label",
            "data",
            "bin_width",
            "bin_start",
            "edges",
            "counts",
        ],
    )?;
    let x_label = f.need_text("x_label")?;
    let y_label = match f.text("y_label")? {
        t if t.is_empty() => "Count".to_owned(),
        t => t,
    };
    let (start, width, counts) = if f.has("data") {
        if f.has("edges") || f.has("counts") {
            return Err("give \"data\", or \"edges\" with \"counts\", not both".into());
        }
        bin_data(&f)?
    } else {
        given_bins(&f)?
    };
    let n = counts.len() as f64;
    let edge = |i: usize| {
        let v = width.mul_add(i as f64, start);
        if v.abs() < width * 1e-9 { 0.0 } else { v }
    };
    let most = counts.iter().copied().fold(0.0, f64::max);
    let y = Scale::counting(0.0, most.max(1.0), 6.0)?;
    let x = Scale {
        low: start,
        high: width.mul_add(n, start),
        ticks: (0..=counts.len())
            .map(|i| (edge(i), show(edge(i))))
            .collect(),
        log: false,
    };
    let mut c = Canvas::new(title);
    c.halo = true;
    let first = c.top;
    let top = y_title(&mut c, first, &y_label);
    let plot = Plot::new(top, PLOT_HEIGHT, x, y);
    plot.draw_y_axis(&mut c);
    let base = plot.sy(0.0);
    for (i, count) in counts.iter().enumerate() {
        let (a, b) = (plot.sx(edge(i)), plot.sx(edge(i + 1)));
        let y = plot.sy(*count);
        c.rect(
            Rect {
                x: a,
                y,
                w: b - a,
                h: base - y,
            },
            "#7fb2dc",
            INK,
            1.4,
            0.0,
        );
    }
    let widest = counts
        .iter()
        .map(|v| text_width(&show(*v), SIZE))
        .fold(0.0, f64::max);
    if widest + 4.0 <= plot.area.w / n {
        for (i, count) in counts.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let x = f64::midpoint(plot.sx(edge(i)), plot.sx(edge(i + 1)));
            c.text(x, plot.sy(*count) - 6.0, Anchor::Middle, &show(*count));
        }
    }
    let labels_end = plot.draw_x_axis(&mut c, false);
    let bottom = x_title(&mut c, plot.area, labels_end, &x_label);
    let bottom = note(
        &mut c,
        bottom,
        "Each bar includes its left edge and not its right edge.",
    );
    let items: Vec<String> = counts
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{} to {}: {}", show(edge(i)), show(edge(i + 1)), show(*v)))
        .collect();
    Ok(Drawn {
        canvas: c,
        bottom: bottom + 18.0,
        alt: format!("Histogram of {x_label}. {y_label} {}.", items.join("; ")),
    })
}

type Bins = (f64, f64, Vec<f64>);

fn bin_data(f: &Fields<'_>) -> Result<Bins, String> {
    let data = f
        .need_list("data", 5_000)?
        .iter()
        .map(|v| number(v, "a value in \"data\"").map(|n| n.value))
        .collect::<Result<Vec<_>, _>>()?;
    let low = data.iter().copied().fold(f64::INFINITY, f64::min);
    let high = data.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let width = if let Some(w) = f.length("bin_width")? {
        w
    } else {
        // Sturges' rule for the number of bins. Rounding to an easy width can only make bins
        // wider, so aim for more of them first.
        let bins = ((data.len() as f64).log2().ceil() + 1.0) * 1.5;
        let s = Scale::covering(low, high, bins)?;
        s.ticks[1].0 - s.ticks[0].0
    };
    let start = match f.num("bin_start")? {
        Some(s) if s.value > low => {
            return Err("\"bin_start\" is above the smallest value".into());
        }
        Some(s) => s.value,
        None => (low / width + 1e-9).floor() * width,
    };
    // The small slack puts 0.3 in the bin that starts at 0.3 despite binary rounding.
    let bin = |v: f64| ((v - start) / width + 1e-9).floor();
    let bins = bin(high) + 1.0;
    if bins > 60.0 {
        return Err("that gives more than 60 bins; use a larger \"bin_width\"".into());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut counts = vec![0.0; bins as usize];
    for v in data {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let i = bin(v).max(0.0) as usize;
        counts[i] += 1.0;
    }
    Ok((start, width, counts))
}

fn given_bins(f: &Fields<'_>) -> Result<Bins, String> {
    if f.has("bin_width") || f.has("bin_start") {
        return Err("\"bin_width\" and \"bin_start\" go with \"data\"".into());
    }
    let read = |key: &str| -> Result<Vec<f64>, String> {
        f.need_list(key, 61)?
            .iter()
            .map(|v| number(v, key).map(|n| n.value))
            .collect()
    };
    let (edges, counts) = (read("edges")?, read("counts")?);
    if edges.len() != counts.len() + 1 {
        return Err(format!(
            "{} counts need {} edges, not {}",
            counts.len(),
            counts.len() + 1,
            edges.len()
        ));
    }
    if counts.iter().any(|v| *v < 0.0 || v.fract() != 0.0) {
        return Err("\"counts\" must be whole numbers from 0 up".into());
    }
    let width = edges[1] - edges[0];
    if width <= 0.0
        || edges
            .windows(2)
            .any(|w| ((w[1] - w[0]) - width).abs() > width * 1e-6)
    {
        return Err(
            "the bins must go up in equal steps; unequal bins make the bar heights misleading"
                .into(),
        );
    }
    Ok((edges[0], width, counts))
}

#[cfg(test)]
mod tests {
    use super::STYLES;
    use crate::figures::{Figure, render};

    fn chart(kind: &str, rest: &str) -> Result<Figure, String> {
        render(&format!(
            "{{\"kind\":\"{kind}\",\"title\":\"t\",\"x_label\":\"Thing\",\"y_label\":\"Amount (g)\",{rest}}}"
        ))
    }

    /// `(y, height)` of every filled bar.
    fn bars(svg: &str) -> Vec<(f64, f64)> {
        let attr = |l: &str, name: &str| -> f64 {
            let at = l.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
            l[at..].split('"').next().unwrap().parse().unwrap()
        };
        svg.lines()
            .filter(|l| l.starts_with("<rect x=") && l.contains("stroke=\"#1a1a1a\""))
            .map(|l| (attr(l, "y"), attr(l, "height")))
            .collect()
    }

    #[test]
    fn bar_length_is_proportional_from_zero() {
        let fig = chart(
            "bar_chart",
            r#""categories":["A","B","C"],"values":[50,100,-25]"#,
        )
        .unwrap();
        let b = bars(&fig.svg);
        assert_eq!(b.len(), 3);
        assert!((b[1].1 / b[0].1 - 2.0).abs() < 0.01);
        assert!((b[0].1 / b[2].1 - 2.0).abs() < 0.01);
        // The positive bar ends where the negative one starts.
        assert!((b[0].0 + b[0].1 - b[2].0).abs() < 0.02);
    }

    #[test]
    fn missing_values_stay_gaps() {
        let fig = chart("bar_chart", r#""categories":["A","B"],"values":[5,null]"#).unwrap();
        assert_eq!(bars(&fig.svg).len(), 1);
        assert!(fig.alt.contains("B: no data") && fig.svg.contains("no data"));
        let fig = chart("line_chart", r#""points":[[1,1],[2,null],[3,3],[4,4]]"#).unwrap();
        // Only 3 to 4 is joined; the line never crosses the gap at 2.
        assert_eq!(fig.svg.matches("<polyline").count(), 1);
    }

    #[test]
    fn histogram_bins_hold_every_value_once() {
        let fig = chart(
            "histogram",
            r#""data":[0.1,0.2,0.3,0.3,0.6,0.7],"bin_width":0.1"#,
        )
        .unwrap();
        for part in [
            "0.1 to 0.2: 1",
            "0.3 to 0.4: 2",
            "0.6 to 0.7: 1",
            "0.7 to 0.8: 1",
        ] {
            assert!(fig.alt.contains(part), "{part}: {}", fig.alt);
        }
        assert!(
            chart("histogram", r#""edges":[0,1,5],"counts":[3,4]"#)
                .unwrap_err()
                .contains("equal")
        );
        assert!(chart("histogram", r#""edges":[0,1],"counts":[3,4]"#).is_err());
        assert!(chart("histogram", r#""data":[1,1000],"bin_width":1"#).is_err());
    }

    #[test]
    fn best_fit_matches_a_known_line() {
        let fig = chart("scatter", r#""points":[[0,1],[1,3],[2,5]],"fit":"linear""#).unwrap();
        assert!(
            fig.alt.contains("2x + 1") && fig.alt.contains("= 1"),
            "{}",
            fig.alt
        );
        assert!(chart("scatter", r#""points":[[1,1],[1,3]],"fit":"linear""#).is_err());
    }

    #[test]
    fn misleading_or_broken_charts_are_refused() {
        for (kind, rest, want) in [
            (
                "bar_chart",
                r#""categories":["A","B"],"values":[1]"#,
                "2 categories",
            ),
            (
                "bar_chart",
                r#""categories":["A"],"values":[null]"#,
                "no value",
            ),
            (
                "bar_chart",
                r#""categories":["A"],"values":[1],"errors":[1]"#,
                "error_label",
            ),
            ("line_chart", r#""points":[[1,2],[1,3]]"#, "one value per x"),
            (
                "line_chart",
                r#""points":[[1,2],[2,9]],"y_range":[0,5]"#,
                "hide data",
            ),
            (
                "line_chart",
                r#""points":[[1,0],[2,9]],"y_scale":"log""#,
                "more than 0",
            ),
            ("scatter", r#""points":[[1,2],[3]]"#, "[x, y]"),
            ("scatter", r#""points":[["1e999",2]]"#, "finite"),
        ] {
            let err = chart(kind, rest).unwrap_err();
            assert!(err.contains(want), "{rest}: {err}");
        }
        let unlabeled = r#"{"kind":"bar_chart","title":"t","categories":["A"],"values":[1]}"#;
        assert!(render(unlabeled).unwrap_err().contains("x_label"));
    }

    #[test]
    fn hard_data_still_gives_a_readable_chart() {
        let long = "A category name that is a good deal longer than usual for a chart";
        for (kind, rest) in [
            ("bar_chart", format!("\"categories\":[\"{long}\",\"B\"],\"values\":[1,2]")),
            ("bar_chart", r#""categories":["A"],"values":[0]"#.to_owned()),
            ("bar_chart", r#""categories":["A","B"],"values":[-1e14,2e-3]"#.to_owned()),
            (
                "bar_chart",
                r#""categories":["A","B"],"series":[{"name":"p","values":[-4,2],"errors":[1,0.5]},{"name":"q","values":[3,1]}],"error_label":"SE""#.to_owned(),
            ),
            ("line_chart", r#""points":[[5,7]]"#.to_owned()),
            ("line_chart", r#""points":[[0,1e-9],[1,1e12]],"y_scale":"log""#.to_owned()),
            ("line_chart", r#""categories":["Jan","Feb"],"values":[1000000,1000001]"#.to_owned()),
            ("scatter", r#""points":[[0,0]]"#.to_owned()),
            ("histogram", r#""data":[4]"#.to_owned()),
        ] {
            chart(kind, &rest).unwrap_or_else(|e| panic!("{rest}: {e}"));
        }
        let many: Vec<String> = (0..30).map(|i| format!("\"Item {i}\"")).collect();
        let values: Vec<String> = (0..30).map(|i| (i * 7 % 13).to_string()).collect();
        let rest = format!(
            "\"categories\":[{}],\"values\":[{}]",
            many.join(","),
            values.join(",")
        );
        chart("bar_chart", &rest).unwrap();
    }

    #[test]
    fn bar_length_is_proportional_to_the_value() {
        for (extra, side) in [("", "height"), (",\"horizontal\":true", "width")] {
            let fig = render(&format!(
                r#"{{"kind":"bar_chart","title":"t","x_label":"x","y_label":"y","categories":["a","b"],"values":[90,100]{extra}}}"#
            ))
            .unwrap();
            let sizes: Vec<f64> = fig
                .svg
                .lines()
                .filter(|l| l.starts_with("<rect") && l.contains(STYLES[0].color))
                .filter_map(|l| {
                    l.split(&format!(" {side}=\""))
                        .nth(1)?
                        .split('"')
                        .next()?
                        .parse()
                        .ok()
                })
                .collect();
            assert_eq!(sizes.len(), 2, "{}", fig.svg);
            assert!((sizes[0] / sizes[1] - 0.9).abs() < 0.01, "{sizes:?}");
        }
    }

    #[test]
    fn a_cut_axis_is_announced() {
        let fig = chart("line_chart", r#""points":[[0,90],[1,95]]"#).unwrap();
        assert!(fig.svg.contains("not 0."));
        let fig = chart("line_chart", r#""points":[[0,10],[1,95]]"#).unwrap();
        assert!(!fig.svg.contains("not 0."));
    }
}
