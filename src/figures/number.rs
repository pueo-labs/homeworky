//! Number formatting, axis ticks and the numbers a spec may contain.

use super::expr::Expr;

const MINUS: char = '\u{2212}';

/// Largest magnitude a spec may use.
pub(super) const MAX_ABS: f64 = 1e15;
/// Smallest nonzero magnitude a spec may use.
const MIN_ABS: f64 = 1e-12;

/// A number from a spec, with the way it was written when that is worth keeping (`3/4`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Num {
    pub(super) value: f64,
    written: Option<String>,
}

impl Num {
    pub(super) fn plain(value: f64) -> Self {
        Self {
            value,
            written: None,
        }
    }

    /// Text for a label: as written for fractions and expressions, otherwise formatted.
    pub(super) fn show(&self) -> String {
        self.written.clone().unwrap_or_else(|| show(self.value))
    }

    /// The denominator when the number was written as a fraction such as `3/4`.
    pub(super) fn denominator(&self) -> Option<u32> {
        let (_, den) = self.written.as_deref()?.split_once('/')?;
        den.trim().parse().ok().filter(|d| (2..=1000).contains(d))
    }
}

/// Checks that a number is finite and of a size that can be drawn.
pub(super) fn check_size(value: f64) -> Result<f64, String> {
    if !value.is_finite() {
        return Err("is not a finite number".into());
    }
    if value.abs() > MAX_ABS {
        return Err("is larger than 1e15, which is the limit".into());
    }
    if value != 0.0 && value.abs() < MIN_ABS {
        return Err("is smaller than 1e-12, which is the limit".into());
    }
    Ok(value)
}

/// Parses a number written as text: `12`, `-2/3`, `1 1/2`, `sqrt(2)`, `3*pi/4`.
pub(super) fn parse_written(raw: &str) -> Result<Num, String> {
    let text = raw.trim();
    let normal = text.replace(MINUS, "-");
    if let Ok(v) = normal.parse::<f64>() {
        return check_size(v).map(Num::plain);
    }
    let value = if let Some(v) = mixed_number(&normal) {
        v
    } else {
        let parsed =
            Expr::parse(&normal).map_err(|e| format!("\"{text}\" is not a number ({e})"))?;
        if parsed.uses_variable() {
            return Err(format!("\"{text}\" is not a number"));
        }
        parsed.eval(0.0)
    };
    let value = check_size(value).map_err(|e| format!("\"{text}\" {e}"))?;
    Ok(Num {
        value,
        written: Some(pretty_math(&normal)),
    })
}

fn mixed_number(text: &str) -> Option<f64> {
    let (negative, body) = text
        .strip_prefix('-')
        .map_or((false, text), |rest| (true, rest.trim_start()));
    let (whole, frac) = body.split_once(' ').unwrap_or(("0", body));
    let (num, den) = frac.trim().split_once('/')?;
    let whole: u32 = whole.parse().ok()?;
    let num: u32 = num.trim().parse().ok()?;
    let den: u32 = den.trim().parse().ok().filter(|d| *d > 0)?;
    let value = f64::from(whole) + f64::from(num) / f64::from(den);
    Some(if negative { -value } else { value })
}

/// Makes typed math easier to read without changing its meaning.
pub(super) fn pretty_math(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '^' => {
                let end = (i + 1..chars.len())
                    .find(|&j| !chars[j].is_ascii_digit())
                    .unwrap_or(chars.len());
                let plain = end > i + 1 && chars.get(end).is_none_or(|c| *c != '.');
                if plain {
                    out.extend(chars[i + 1..end].iter().map(|c| superscript(*c)));
                    i = end;
                    continue;
                }
                out.push('^');
            }
            '*' => out.push('\u{b7}'),
            '-' => out.push(MINUS),
            'p' if chars.get(i + 1) == Some(&'i')
                && !chars.get(i + 2).is_some_and(char::is_ascii_alphabetic)
                && !(i > 0 && chars[i - 1].is_ascii_alphabetic()) =>
            {
                out.push('\u{3c0}');
                i += 1;
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

fn superscript(c: char) -> char {
    match c {
        '0' => '\u{2070}',
        '1' => '\u{b9}',
        '2' => '\u{b2}',
        '3' => '\u{b3}',
        '4' => '\u{2074}',
        '5' => '\u{2075}',
        '6' => '\u{2076}',
        '7' => '\u{2077}',
        '8' => '\u{2078}',
        '9' => '\u{2079}',
        '-' => '\u{207b}',
        c => c,
    }
}

/// Formats a data value exactly, up to ten significant digits.
pub(super) fn show(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let exponent = exponent_of(value);
    if exponent >= 7 {
        let digits = format!("{:.9e}", value.abs());
        let mantissa = digits.split('e').next().unwrap_or("").trim_end_matches('0');
        // Short mantissas read better in scientific form; 12345678 does not.
        if mantissa.len() <= 5 {
            return scientific(value, mantissa.len().saturating_sub(2));
        }
    }
    if exponent < -4 {
        let digits = format!("{:.9e}", value.abs());
        let mantissa = digits.split('e').next().unwrap_or("");
        let decimals = mantissa.trim_end_matches('0').len().saturating_sub(2);
        return scientific(value, decimals);
    }
    let decimals = usize::try_from(9 - exponent).unwrap_or(0);
    trimmed(value, decimals)
}

/// Formats a computed value with at most `decimals` decimals, marked when it was rounded.
pub(super) fn show_rounded(value: f64, decimals: usize) -> String {
    let text = trimmed(value, decimals);
    let shown: f64 = trimmed_raw(value, decimals).parse().unwrap_or(value);
    if (shown - value).abs() <= value.abs() * 1e-9 {
        text
    } else {
        format!("\u{2248} {text}")
    }
}

fn exponent_of(value: f64) -> i32 {
    // Reading the exponent from the printed form avoids log10 rounding at exact powers of ten.
    format!("{:.9e}", value.abs())
        .split('e')
        .nth(1)
        .and_then(|e| e.parse().ok())
        .unwrap_or(0)
}

fn scientific(value: f64, decimals: usize) -> String {
    let raw = format!("{value:.decimals$e}");
    let (mantissa, exponent) = raw.split_once('e').unwrap_or((&raw, "0"));
    let power: String = exponent.chars().map(superscript).collect();
    format!("{} \u{d7} 10{power}", mantissa.replace('-', "\u{2212}"))
}

/// Writes a power of ten, such as 10 with a raised 6.
pub(super) fn power_of_ten(exponent: f64) -> String {
    let raised: String = format!("{exponent:.0}").chars().map(superscript).collect();
    format!("10{raised}")
}

fn trimmed_raw(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" { "0".into() } else { s.to_owned() }
}

fn trimmed(value: f64, decimals: usize) -> String {
    group(&trimmed_raw(value, decimals))
}

/// Groups digits with a space from 10 000 up, which reads the same in every locale.
fn group(raw: &str) -> String {
    let (sign, body) = raw.strip_prefix('-').map_or(("", raw), |b| ("\u{2212}", b));
    let (whole, frac) = body.split_once('.').unwrap_or((body, ""));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && whole.len() > 4 && (whole.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// Evenly spaced axis ticks and the text for each.
#[derive(Clone, Debug)]
pub(super) struct Ticks {
    values: Vec<f64>,
    step: f64,
}

impl Ticks {
    /// Picks a 1, 2 or 5 step that gives about `target` ticks inside `min..=max`.
    pub(super) fn nice(min: f64, max: f64, target: f64) -> Result<Self, String> {
        let span = max - min;
        if span <= 0.0 || span < min.abs().max(max.abs()) * 1e-9 {
            return Err("the values are too close together to draw on one axis".into());
        }
        let rough = span / target.max(1.0);
        let base = 10f64.powi(exponent_of(rough));
        let step = [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .map(|m| m * base)
            .find(|s| *s >= rough * 0.999)
            .unwrap_or(10.0 * base);
        let first = (min / step - 1e-6).ceil();
        let last = (max / step + 1e-6).floor();
        Ok(Self::from_count(first, last - first, step))
    }

    /// Ticks that start at or below `min` and end at or above `max`, with the range they cover.
    pub(super) fn covering(min: f64, max: f64, target: f64) -> Result<(Self, f64, f64), String> {
        let step = Self::nice(min, max, target)?.step;
        let first = (min / step + 1e-6).floor();
        let last = (max / step - 1e-6).ceil();
        let ticks = Self::from_count(first, last - first, step);
        Ok((ticks, first * step, last * step))
    }

    /// Each tick with its text.
    pub(super) fn labeled(self) -> Vec<(f64, String)> {
        let labels = self.labels();
        self.values.into_iter().zip(labels).collect()
    }

    fn from_count(first: f64, count: f64, step: f64) -> Self {
        let mut values = Vec::new();
        let mut k = 0.0;
        while k <= count && values.len() < 400 {
            values.push((first + k) * step);
            k += 1.0;
        }
        Self { values, step }
    }

    /// Text for every tick, written the same way along the axis.
    fn labels(&self) -> Vec<String> {
        let largest = self.values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let step_exponent = exponent_of(self.step);
        let extra = usize::try_from(exponent_of(largest) - step_exponent).unwrap_or(0);
        let use_scientific =
            largest > 0.0 && extra <= 4 && (exponent_of(largest) >= 7 || step_exponent < -4);
        self.values
            .iter()
            .map(|&v| {
                if v.abs() < self.step * 1e-6 {
                    "0".into()
                } else if use_scientific {
                    let own = exponent_of(v) - step_exponent;
                    scientific(v, usize::try_from(own).unwrap_or(0))
                } else {
                    let decimals = usize::try_from(-step_exponent).unwrap_or(0);
                    group(&format!("{v:.decimals$}"))
                }
            })
            .collect()
    }
}

/// Reads a label as a number when it starts with one, as in `5`, `-3`, `+4` or `5 cm`.
pub(super) fn leading_number(label: &str) -> Option<f64> {
    let text = label.trim().replace(MINUS, "-");
    let text = text.strip_prefix('+').unwrap_or(&text);
    let end = text
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*c == '-' && *i == 0)))
        .map_or(text.len(), |(i, _)| i);
    let rest = text[end..].trim_start();
    // `3x`, `2(x + 1)` and `3/4` are not the plain number in front of them.
    let spaced = rest.len() < text.len() - end;
    let is_unit = rest.is_empty()
        || rest.starts_with(['\u{b0}', '%'])
        || (spaced && rest.starts_with(char::is_alphabetic))
        || ["mm", "cm", "m", "km", "in", "ft", "yd", "mi"].contains(&rest);
    if is_unit {
        text[..end].parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_well_at_every_size() {
        for (value, want) in [
            (0.1 + 0.2, "0.3"),
            (-3.0, "\u{2212}3"),
            (1000.0, "1000"),
            (12_345.5, "12\u{a0}345.5"),
            (12_345_678.0, "12\u{a0}345\u{a0}678"),
            (2e9, "2 \u{d7} 10\u{2079}"),
            (2.5e-7, "2.5 \u{d7} 10\u{207b}\u{2077}"),
            (0.001, "0.001"),
            (1_234_567.0, "1\u{a0}234\u{a0}567"),
        ] {
            assert_eq!(show(value), want);
        }
        assert_eq!(show_rounded(5.0, 2), "5");
        assert_eq!(show_rounded(2f64.sqrt(), 2), "\u{2248} 1.41");
    }

    #[test]
    fn written_numbers_keep_their_form_and_value() {
        for (raw, value) in [
            ("3/4", 0.75),
            ("-1 1/2", -1.5),
            ("pi/2", std::f64::consts::FRAC_PI_2),
            ("0.5", 0.5),
        ] {
            let n = parse_written(raw).expect(raw);
            assert!((n.value - value).abs() < 1e-12, "{raw}");
        }
        assert_eq!(parse_written("3/4").unwrap().show(), "3/4");
        assert_eq!(parse_written("3/4").unwrap().denominator(), Some(4));
        for bad in ["x", "1/0", "1e400", "", "1e-20", "abc"] {
            assert!(parse_written(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ticks_have_distinct_labels_over_huge_and_tiny_ranges() {
        for (a, b) in [
            (0.0, 1.0),
            (-1e15, 1e15),
            (0.0, 2.3e9),
            (1e9, 1e9 + 10.0),
            (0.0, 3e-9),
            (0.999, 1.001),
            (-7.0, 3.0),
        ] {
            let t = Ticks::nice(a, b, 6.0).unwrap();
            assert!((2..=12).contains(&t.values.len()), "{a} {b} {t:?}");
            let labels = t.labels();
            let unique: std::collections::HashSet<_> = labels.iter().collect();
            assert_eq!(unique.len(), labels.len(), "{labels:?}");
        }
        assert!(Ticks::nice(1e15, 1e15 + 1.0, 6.0).is_err());
    }

    #[test]
    fn leading_numbers_ignore_algebra() {
        assert_eq!(leading_number("5 cm"), Some(5.0));
        assert_eq!(leading_number("+4"), Some(4.0));
        assert_eq!(leading_number("40\u{b0}"), Some(40.0));
        for algebra in ["x", "3x", "2(x+1)", "3/4", ""] {
            assert_eq!(leading_number(algebra), None, "{algebra}");
        }
    }
}
