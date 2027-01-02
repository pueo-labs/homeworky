//! What a label says about the value it names.
//!
//! A label such as `9 cm`, `x = 5`, `2 1/2` or `75%` states a number, and the figure is refused
//! when that is not the number drawn. A label such as `x`, `3x + 2` or `Day 7` states none.

use super::expr::Expr;

const UNITS: [&str; 30] = [
    "mm", "cm", "dm", "m", "km", "in", "ft", "yd", "mi", "g", "kg", "mg", "lb", "oz", "s", "ms",
    "min", "h", "hr", "l", "L", "ml", "mL", "N", "J", "W", "V", "A", "K", "C",
];

/// A number stated by a label. Some ways of writing can be read in two ways, such as `1,500`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Claim {
    /// Every reading, with how far the true value may be when the number is rounded.
    readings: Vec<(f64, f64)>,
    /// Whether the label has a plus or minus sign.
    signed: bool,
    /// Whether it can be an angle in radians.
    with_pi: bool,
}

impl Claim {
    pub(super) fn allows(&self, value: f64) -> bool {
        self.readings.iter().any(|(n, slack)| {
            (n - value).abs() <= slack.min(value.abs() * 0.0105) + value.abs() * 1e-9 + 1e-12
        })
    }

    /// For an angle in degrees, which may be labeled in radians.
    pub(super) fn allows_angle(&self, degrees: f64) -> bool {
        self.allows(degrees) || self.with_pi && self.allows(degrees.to_radians())
    }

    /// For a move, where a label without a sign gives the distance.
    pub(super) fn allows_move(&self, by: f64) -> bool {
        self.allows(if self.signed { by } else { by.abs() })
    }
}

/// Whether `label` states a number other than `value`.
pub(super) fn contradicts(label: &str, value: f64) -> bool {
    claim(label).is_some_and(|c| !c.allows(value))
}

/// The number `label` states, if it is one that can be judged.
pub(super) fn claim(label: &str) -> Option<Claim> {
    let text = label
        .replace('\u{2212}', "-")
        .replace(['\u{a0}', '\u{202f}', '\u{2009}'], " ");
    // In `c = 9 cm` the number is on the right.
    let stated = text.rsplit(['=', '\u{2248}']).next().unwrap_or("").trim();
    let stated = stated.strip_prefix('~').unwrap_or(stated).trim_start();
    let (negative, signed, body) = if let Some(rest) = stated.strip_prefix('-') {
        (true, true, rest.trim_start())
    } else if let Some(rest) = stated.strip_prefix('+') {
        (false, true, rest.trim_start())
    } else {
        (false, false, stated)
    };
    let (mut readings, with_pi) = match plain_number(body) {
        Some(readings) => (readings, false),
        None => (vec![(formula(body)?, 0.0)], body.contains(['\u{3c0}', 'p'])),
    };
    if negative {
        for r in &mut readings {
            r.0 = -r.0;
        }
    }
    Some(Claim {
        readings,
        signed,
        with_pi,
    })
}

/// Reads `5`, `2.50`, `1,500`, `12 345`, `3/4`, `1 1/2`, each with an optional unit.
fn plain_number(text: &str) -> Option<Vec<(f64, f64)>> {
    let (first, mut rest) = digits(text)?;
    let mut readings = Vec::new();
    let whole = first.parse::<f64>().ok()?;
    if let Some((den, after)) = denominator(rest) {
        readings.push((whole / den, 0.0));
        rest = after;
    } else if let Some((num, after)) = digits(rest.trim_start()).filter(|_| rest.starts_with(' '))
        && let Some((den, after)) = denominator(after)
    {
        readings.push((whole + num.parse::<f64>().ok()? / den, 0.0));
        rest = after;
    } else {
        // Groups of three digits after a space or a comma.
        let mut grouped = first.to_owned();
        let mut groups = rest;
        let mut commas = 0;
        while first.len() <= 3
            && let Some(after) = groups.strip_prefix([',', ' '])
            && let Some((three, left)) = digits(after).filter(|(d, _)| d.len() == 3)
        {
            commas += usize::from(groups.starts_with(','));
            grouped.push_str(three);
            groups = left;
        }
        if grouped.len() > first.len() {
            let (text, left) = with_decimals(&grouped, groups, '.');
            readings.push(rounded(&text)?);
            if commas == 1 && left == groups {
                // `1,500` is also one and a half.
                readings.push(rounded(&with_decimals(first, rest, ',').0)?);
            }
            rest = left;
        } else {
            let mark = if rest.starts_with(',') { ',' } else { '.' };
            let (text, left) = with_decimals(first, rest, mark);
            readings.push(rounded(&text)?);
            rest = left;
        }
    }
    if rest.trim_start().starts_with('%') {
        let parts: Vec<_> = readings
            .iter()
            .map(|(n, s)| (n / 100.0, s / 100.0))
            .collect();
        readings.extend(parts);
    }
    is_unit(rest).then_some(readings)
}

/// Leading digits, also of `.5`, and the text after them.
fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if end == 0 {
        // `.5` is read as `0` with decimals after it.
        let decimals = text.strip_prefix('.')?;
        return decimals
            .starts_with(|c: char| c.is_ascii_digit())
            .then_some(("0", text));
    }
    Some((&text[..end], &text[end..]))
}

fn denominator(rest: &str) -> Option<(f64, &str)> {
    let (den, after) = digits(rest.trim_start().strip_prefix('/')?.trim_start())?;
    let den: f64 = den.parse().ok()?;
    (den > 0.0 && !after.starts_with('.')).then_some((den, after))
}

/// Joins decimals written with `mark` to `whole`.
fn with_decimals<'a>(whole: &str, rest: &'a str, mark: char) -> (String, &'a str) {
    match rest.strip_prefix(mark).and_then(digits) {
        Some((decimals, left)) => (format!("{whole}.{decimals}"), left),
        None => (whole.to_owned(), rest),
    }
}

/// A decimal number and half a unit of its last digit.
fn rounded(text: &str) -> Option<(f64, f64)> {
    let decimals = text.split_once('.').map_or(0, |(_, d)| d.len());
    let places = i32::try_from(decimals).ok()?;
    Some((text.parse().ok()?, 0.500_001 * 10f64.powi(-places)))
}

/// Whether the text after a number leaves it a plain number, as `cm` does and `x` does not.
fn is_unit(rest: &str) -> bool {
    let spaced = rest.starts_with(' ');
    let text = rest.trim();
    if text.is_empty() {
        return true;
    }
    let sign = text.trim_start_matches(['%', '\u{b0}']);
    if sign.len() < text.len() {
        // `30° 15'` is more than 30.
        return !sign.contains(|c: char| c.is_ascii_digit());
    }
    let word = text.trim_end_matches(['\u{b2}', '\u{b3}']);
    if UNITS.contains(&word) {
        return true;
    }
    // `5 apples`, but not `5 x`, `5 to 7` or `5 + y`.
    let letters = text.chars().take_while(|c| c.is_alphabetic()).count();
    (spaced && letters > 1 || text.starts_with('('))
        && !text.contains(|c: char| c.is_ascii_digit() || "=+*/<>".contains(c))
}

/// Value of a label with a root or pi, such as `5√2 cm` or `3π/4`.
fn formula(text: &str) -> Option<f64> {
    if !(text.contains(['\u{3c0}', '\u{221a}']) || text.contains("pi") || text.contains("sqrt")) {
        return None;
    }
    let (number, unit) = text.split_once(' ').unwrap_or((text, ""));
    let text = if UNITS.contains(&unit) || unit.is_empty() {
        number
    } else {
        text
    };
    // `√2` needs parentheses to be read as a formula.
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\u{221a}' && chars.peek().is_some_and(char::is_ascii_digit) {
            out.push('(');
            while let Some(d) = chars.next_if(|d| d.is_ascii_digit() || *d == '.') {
                out.push(d);
            }
            out.push(')');
        }
    }
    let parsed = Expr::parse(&out).ok().filter(|e| !e.uses_variable())?;
    Some(parsed.eval(0.0)).filter(|v| v.is_finite())
}

/// How an equation in a label compares with the curve it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Equation {
    /// The label has no equation.
    None,
    Agrees,
    Differs,
    /// An equation in a form that is not read, such as `2x + 3y = 6`.
    Unread,
}

/// Compares a label such as `y = 2x + 1` or `f(x) = x²` with the curve `y = at(x)`.
pub(super) fn equation(label: &str, at: impl Fn(f64) -> f64) -> Equation {
    let text = label.rsplit(':').next().unwrap_or(label).trim();
    let Some((left, right)) = text.split_once('=') else {
        return Equation::None;
    };
    let names_y = |side: &str| {
        let s: String = side.chars().filter(|c| !c.is_whitespace()).collect();
        s == "y" || s.len() == 4 && s.ends_with("(x)") && s.starts_with(char::is_alphabetic)
    };
    let body = if names_y(left) {
        right
    } else if names_y(right) {
        left
    } else {
        return Equation::Unread;
    };
    let Ok(stated) = Expr::parse(body) else {
        return Equation::Unread;
    };
    let pairs: Vec<(f64, f64)> = [-7.3, -2.1, -0.6, 0.0, 0.4, 1.7, 3.2, 8.9]
        .iter()
        .map(|x| (stated.eval(*x), at(*x)))
        .collect();
    // Room for coefficients that are rounded in the label.
    let share = if body.contains('.') { 0.0105 } else { 1e-9 };
    let largest = pairs
        .iter()
        .map(|p| p.1.abs())
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);
    let differs = pairs.iter().any(|(a, b)| {
        if a.is_finite() && b.is_finite() {
            (a - b).abs() > largest * share + 1e-9
        } else {
            a.is_finite() != b.is_finite()
        }
    });
    if differs {
        Equation::Differs
    } else {
        Equation::Agrees
    }
}

/// The pair in a label such as `(2, 5)` or `P(2, 5)`.
pub(super) fn stated_pair(label: &str) -> Option<(f64, f64)> {
    let inside = label.rsplit_once('(')?.1.trim_end().strip_suffix(')')?;
    let (a, b) = inside.split_once(',')?;
    let read = |s: &str| super::number::parse_written(s).ok().map(|n| n.value);
    Some((read(a)?, read(b)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_state_the_number_a_reader_sees() {
        for (label, value) in [
            ("5", 5.0),
            ("5 cm", 5.0),
            ("5cm", 5.0),
            ("5 m\u{b2}", 5.0),
            ("+4", 4.0),
            ("\u{2212}3", -3.0),
            ("40\u{b0}", 40.0),
            ("x = 5", 5.0),
            ("c \u{2248} 8.6 cm", 8.602),
            ("1/4", 0.25),
            ("2 1/2 cups", 2.5),
            ("75%", 0.75),
            ("75%", 75.0),
            (".5", 0.5),
            ("2,5", 2.5),
            ("1,500", 1500.0),
            ("1,500.25", 1500.25),
            ("12 345", 12_345.0),
            ("\u{3c0}/2", std::f64::consts::FRAC_PI_2),
            ("5\u{221a}2 cm", 50f64.sqrt()),
            ("7 (start)", 7.0),
        ] {
            let c = claim(label).unwrap_or_else(|| panic!("{label}"));
            assert!(c.allows(value), "{label}: {c:?}");
            assert!(!c.allows(value * 1.03 + 0.04), "{label}: {c:?}");
        }
    }

    #[test]
    fn names_and_algebra_state_nothing() {
        for label in [
            "",
            "x",
            "3x",
            "3 x",
            "2(x+1)",
            "x + 5",
            "Day 7",
            "2nd",
            "5 to 7",
            "30\u{b0} 15'",
            "?",
            "e",
            "3 \u{d7} 10\u{2075}",
            "5 + y",
            "x > 5",
            "3:15",
        ] {
            assert_eq!(claim(label), None, "{label}");
        }
    }

    #[test]
    fn equations_are_compared_where_they_can_be_read() {
        let line = |x: f64| 2.0 * x + 1.0;
        for (label, want) in [
            ("m", Equation::None),
            ("y = 2x + 1", Equation::Agrees),
            ("m: f(x) = 1 + 2x", Equation::Agrees),
            ("2x + 1 = y", Equation::Agrees),
            ("y = 5x + 1", Equation::Differs),
            ("y = ln(x)", Equation::Differs),
            ("2x - y = -1", Equation::Unread),
            ("y = mx + b", Equation::Unread),
        ] {
            assert_eq!(equation(label, line), want, "{label}");
        }
        assert_eq!(stated_pair("P(2, -1/2)"), Some((2.0, -0.5)));
        assert_eq!(stated_pair("f(x)"), None);
    }
}
