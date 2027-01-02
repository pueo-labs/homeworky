//! Text normalization, number reading and arithmetic for the quality scorer.
//!
//! Drafts write the same quantity in many ways: `34%`, `34 %`, `34 pour cent`, `0,0494`, `4,800`,
//! `4 800`, full-width digits, or LaTeX. Everything here turns those into comparable values.

/// Longest text examined. Anything beyond it is ignored, so a huge file cannot stall the scorer.
const MAX_CHARS: usize = 400_000;
const MAX_LATEX_DEPTH: usize = 8;
const MAX_EXPR_DEPTH: usize = 24;

/// Normalized text. `low` is `cased` with case and Latin accents folded, index for index.
#[derive(Clone, Debug, Default)]
pub(super) struct Norm {
    pub cased: Vec<char>,
    pub low: Vec<char>,
}

impl Norm {
    pub fn new(text: &str) -> Self {
        // Keep code fences recognizable once backticks are gone.
        let text = text.replace("```", "~~~");
        let raw: Vec<char> = text.chars().take(MAX_CHARS).map(plain_char).collect();
        let cased = tidy(&unlatex(&raw, 0));
        let low = cased.iter().map(|c| fold(*c)).collect();
        Self { cased, low }
    }

    pub fn slice(&self, start: usize, end: usize) -> String {
        self.cased
            .get(start..end)
            .map_or_else(String::new, |s| s.iter().collect())
    }
}

/// Rewrites LaTeX math as plain text, for readers and models that would stumble over it. Text
/// without a backslash command comes back unchanged.
pub(super) fn plain_math(text: &str) -> String {
    if !text.contains('\\') {
        return text.to_owned();
    }
    let raw: Vec<char> = text.chars().take(MAX_CHARS).collect();
    unlatex(&raw, 0)
        .into_iter()
        .map(|c| if c == '\u{00d7}' { '*' } else { c })
        .filter(|c| *c != '$')
        .collect()
}

/// Maps full-width forms, special spaces and typographic signs to plain ones.
fn plain_char(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{00a0}' | '\u{2002}'..='\u{200a}' | '\u{202f}' | '\u{3000}' => ' ',
        '\u{2080}'..='\u{2089}' => char::from_u32(c as u32 - 0x2080 + 0x30).unwrap_or(c),
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{00ab}' | '\u{00bb}' => '"',
        '\u{00d7}' | '\u{00b7}' | '\u{22c5}' => '\u{00d7}',
        '\u{00f7}' => '/',
        '\u{2243}' | '\u{2252}' => '\u{2248}',
        other => other,
    }
}

fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    if c.is_ascii() {
        return c;
    }
    crate::helpers::fold_latin_diacritics(c.encode_utf8(&mut [0; 4]))
        .chars()
        .next()
        .unwrap_or(c)
}

pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
}

fn group(text: &[char], at: usize) -> Option<(usize, usize)> {
    let mut i = at;
    while text.get(i) == Some(&' ') {
        i += 1;
    }
    if text.get(i) != Some(&'{') {
        return None;
    }
    let (start, mut depth) = (i + 1, 0usize);
    while let Some(c) = text.get(i) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((start, i));
                }
            }
            '\n' if text.get(i + 1) == Some(&'\n') => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Adds parentheses when `inner` has a top-level sum, so `\frac{a+b}{2}` keeps its meaning.
fn push_operand(out: &mut Vec<char>, inner: &[char]) {
    let mut depth = 0i32;
    let sum = inner.iter().enumerate().any(|(i, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth == 0 && i > 0 && matches!(c, '+' | '-' | '/' | '\u{00d7}')
    });
    if sum {
        out.push('(');
    }
    let end = inner.len() - inner.iter().rev().take_while(|c| **c == ' ').count();
    out.extend(inner[..end].iter().skip_while(|c| **c == ' '));
    if sum {
        out.push(')');
    }
}

fn unlatex(text: &[char], depth: usize) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    if depth > MAX_LATEX_DEPTH {
        return out;
    }
    let inner = |range: (usize, usize)| unlatex(&text[range.0..range.1], depth + 1);
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == '{' && text.get(i + 1) == Some(&',') && text.get(i + 2) == Some(&'}') {
            out.push(',');
            i += 3;
            continue;
        }
        if matches!(c, '^' | '_')
            && text.get(i + 1) == Some(&'{')
            && let Some(g) = group(text, i + 1)
        {
            out.push(c);
            push_operand(&mut out, &inner(g));
            i = g.1 + 1;
            continue;
        }
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let name: String = text[i + 1..]
            .iter()
            .take(24)
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        i += 1 + name.len();
        match name.as_str() {
            "" => {
                match text.get(i) {
                    Some('%') => out.push('%'),
                    Some('\\') => out.push('\n'),
                    Some(c @ ('$' | '_' | '#' | '&' | '{' | '}' | '*' | '(' | ')' | '[' | ']')) => {
                        out.push(*c);
                    }
                    Some(_) => out.push(' '),
                    None => {}
                }
                i += 1;
            }
            "frac" | "dfrac" | "tfrac" => {
                if let Some(a) = group(text, i)
                    && let Some(b) = group(text, a.1 + 1)
                {
                    if out.last().is_some_and(char::is_ascii_digit) {
                        out.push(' ');
                    }
                    push_operand(&mut out, &inner(a));
                    out.push('/');
                    push_operand(&mut out, &inner(b));
                    i = b.1 + 1;
                }
            }
            "sqrt" => {
                out.extend("sqrt".chars());
                if let Some(g) = group(text, i) {
                    out.push('(');
                    out.extend(inner(g));
                    out.push(')');
                    i = g.1 + 1;
                }
            }
            "text" | "textbf" | "textit" | "mathbf" | "mathrm" | "mathit" | "operatorname"
            | "boxed" | "underline" | "ce" => {
                if let Some(g) = group(text, i) {
                    out.extend(inner(g));
                    i = g.1 + 1;
                }
            }
            "times" | "cdot" | "ast" => out.push('\u{00d7}'),
            "div" => out.push('/'),
            "approx" | "simeq" | "sim" => out.push('\u{2248}'),
            "ne" | "neq" => out.push('\u{2260}'),
            "rightarrow" | "to" | "implies" | "Rightarrow" => out.push('\u{2192}'),
            "left" | "right" | "displaystyle" => {}
            "quad" | "qquad" => out.push(' '),
            other => out.extend(other.chars()),
        }
    }
    out
}

fn superscript(c: char) -> Option<char> {
    match c {
        '\u{2070}' => Some('0'),
        '\u{00b9}' => Some('1'),
        '\u{00b2}' => Some('2'),
        '\u{00b3}' => Some('3'),
        '\u{2074}'..='\u{2079}' => char::from_u32(c as u32 - 0x2070 + 0x30),
        '\u{207a}' => Some('+'),
        '\u{207b}' => Some('-'),
        _ => None,
    }
}

/// Removes Markdown and math delimiters and expands signs that stand for several characters.
fn tidy(text: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let (c, next) = (text[i], text.get(i + 1).copied().unwrap_or(' '));
        let prev = out.last().copied().unwrap_or(' ');
        match c {
            '*' if next == '*' => i += 1,
            // A multiplication sign has the same spacing on both sides. Emphasis does not.
            '*' if prev == ' ' && next == ' '
                || prev.is_alphanumeric() && next.is_alphanumeric() =>
            {
                out.push('\u{00d7}');
            }
            // Every currency sign is left out like the dollar, so that `\u{a3}2 + \u{a3}7` is a sum.
            '$' | '\u{20ac}' | '\u{a3}' | '\u{a5}' | '\u{20a9}' | '`' | '\r' | '\u{200b}' | '*' => {
            }
            '_' if !(prev.is_alphanumeric() && next.is_alphanumeric()) => {}
            _ if superscript(c).is_some() => {
                out.push('^');
                out.extend(superscript(c));
                while let Some(d) = text.get(i + 1).copied().and_then(superscript) {
                    out.push(d);
                    i += 1;
                }
            }
            '\u{00bc}' | '\u{00bd}' | '\u{00be}' => {
                if prev.is_ascii_digit() {
                    out.push(' ');
                }
                out.extend(match c {
                    '\u{00bc}' => ['1', '/', '4'],
                    '\u{00bd}' => ['1', '/', '2'],
                    _ => ['3', '/', '4'],
                });
            }
            '\u{221a}' => {
                out.extend("sqrt".chars());
                if next != '(' {
                    out.push('(');
                    while let Some(d) = text.get(i + 1).filter(|d| d.is_ascii_digit()) {
                        out.push(*d);
                        i += 1;
                    }
                    out.push(')');
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    out
}

/// How a number is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Digits,
    Words,
}

/// One written number with every reasonable reading of it.
#[derive(Clone, Debug)]
pub(super) struct Number {
    pub start: usize,
    /// End of the digits. Percent signs and scale words may follow.
    pub end: usize,
    /// Value and displayed decimals when `.` marks decimals, then when `,` does.
    pub readings: [Option<(f64, i32)>; 2],
    pub scale: f64,
    pub percent: bool,
    pub negative: bool,
    /// Part of a date, clock time, page reference, label or list marker, so not a quantity.
    pub label: bool,
    pub form: Form,
}

impl Number {
    pub fn spelled(&self) -> bool {
        self.form == Form::Words
    }

    /// Whether a scale word or a power of ten belongs to the number.
    pub fn scaled(&self) -> bool {
        self.scale.to_bits() != 1f64.to_bits()
    }

    pub fn values(&self) -> impl Iterator<Item = (f64, i32)> + '_ {
        self.readings
            .iter()
            .flatten()
            .map(|(v, d)| (v * self.scale, *d))
    }

    pub fn same_value(&self, other: &Self) -> bool {
        self.values()
            .any(|(a, _)| other.values().any(|(b, _)| close(a, b)))
    }

    /// Whether `value`, rounded as this number is written, gives this number.
    pub fn rounds(&self, value: f64) -> bool {
        self.values()
            .any(|(v, d)| (v - value).abs() <= self.half_unit(d) * 1.02)
    }

    /// Rounding allowance for the written precision, in the number's own scale.
    pub fn half_unit(&self, decimals: i32) -> f64 {
        0.5 * 10f64.powi(-decimals) * self.scale
    }
}

pub(super) fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-12)
}

/// Reads digits with `decimal` as the decimal mark. `None` when the grouping does not fit.
fn read_digits(raw: &str, decimal: char) -> Option<(f64, i32)> {
    let grouping = if decimal == '.' { ',' } else { '.' };
    let (whole, frac) = match raw.split_once(decimal) {
        Some((w, f)) if !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()) => (w, f),
        Some(_) => return None,
        None => (raw, ""),
    };
    let parts: Vec<&str> = whole.split([grouping, ' ', '\'']).collect();
    let grouped = parts.len() == 1
        || (parts[0].len() <= 3 && parts[0] != "0" && parts[1..].iter().all(|p| p.len() == 3));
    if !grouped || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let digits: String = parts.concat();
    let value = format!("{digits}.{frac}0").parse::<f64>().ok()?;
    Some((value, i32::try_from(frac.len()).ok()?))
}

fn word_at(low: &[char], mut i: usize) -> (String, usize) {
    while low.get(i) == Some(&' ') {
        i += 1;
    }
    let word: String = low[i.min(low.len())..]
        .iter()
        .take(16)
        .take_while(|c| c.is_alphabetic())
        .collect();
    let end = i + word.chars().count();
    (word, end)
}

pub(super) fn scale_after(text: &Norm, end: usize) -> (f64, usize) {
    if text.cased.get(end) == Some(&'M')
        && !text.cased.get(end + 1).is_some_and(|c| c.is_alphanumeric())
    {
        return (1e6, end + 1);
    }
    match text.low.get(end) {
        Some('\u{4e07}' | '\u{842c}' | '\u{b9cc}') => return (1e4, end + 1),
        Some('\u{5104}' | '\u{c5b5}') => return (1e8, end + 1),
        Some('\u{5146}' | '\u{c870}') => return (1e12, end + 1),
        _ => {}
    }
    if let Some(found) = power_of_ten_after(&text.low, end) {
        return found;
    }
    let (word, word_end) = word_at(&text.low, end);
    let scale = match word.as_str() {
        "thousand" | "tausend" => 1e3,
        "million" | "millions" | "millon" | "millones" | "millionen" | "mio" => 1e6,
        "billion" | "billions" | "milliard" | "milliards" | "milliarden" => 1e9,
        _ => return (1.0, end),
    };
    (scale, word_end)
}

/// Scientific notation after a number, as in `4.94 x 10^-2` or `4.94e-2`.
fn power_of_ten_after(low: &[char], end: usize) -> Option<(f64, usize)> {
    let skip = |mut i: usize| {
        while low.get(i) == Some(&' ') {
            i += 1;
        }
        i
    };
    let mut i = if low.get(end) == Some(&'e') {
        end + 1
    } else {
        let at = skip(end);
        if !matches!(low.get(at), Some('\u{00d7}' | 'x')) {
            return None;
        }
        let ten = skip(at + 1);
        if low.get(ten..ten + 3) != Some(&['1', '0', '^']) {
            return None;
        }
        ten + 3
    };
    let wrapped = low.get(i) == Some(&'(');
    i += usize::from(wrapped);
    let negative = low.get(i) == Some(&'-');
    i += usize::from(matches!(low.get(i), Some('-' | '+')));
    let digits: String = low[i.min(low.len())..]
        .iter()
        .take(3)
        .take_while(|c| c.is_ascii_digit())
        .collect();
    i += digits.len();
    let power = digits.parse::<i32>().ok().filter(|p| *p <= 99)?;
    if wrapped && low.get(i) != Some(&')') || low.get(i).is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    let scale = 10f64.powi(if negative { -power } else { power });
    Some((scale, i + usize::from(wrapped)))
}

/// Whether the number at `start` is a page: `p. 87`, `S. 214`, `pages 31-33`.
fn is_page(text: &Norm, start: usize, end: usize) -> bool {
    let low = &text.low;
    if matches!(low.get(end), Some('\u{9801}' | '\u{cabd}')) {
        return true;
    }
    let mut i = start;
    while i > 0 && matches!(low[i - 1], ' ' | '.') {
        i -= 1;
    }
    let dotted = low[i..start].contains(&'.');
    let mut from = i;
    while from > 0 && low[from - 1].is_alphabetic() {
        from -= 1;
    }
    let word: String = low[from..i].iter().collect();
    match word.as_str() {
        "page" | "pages" | "seite" | "seiten" | "pagina" | "paginas" => true,
        "p" | "pp" | "pag" | "pg" => dotted,
        // A sentence can end in `S.` too, so a capital and no counted thing after the number.
        "s" => dotted && text.cased[from] == 'S' && word_at(low, end).0.is_empty(),
        _ => false,
    }
}

fn percent_after(text: &Norm, end: usize) -> bool {
    let mut i = end;
    while text.low.get(i) == Some(&' ') {
        i += 1;
    }
    if text.low.get(i) == Some(&'%') {
        return true;
    }
    let rest: String = text.low[i.min(text.low.len())..].iter().take(12).collect();
    [
        "percent",
        "per cent",
        "pour cent",
        "por ciento",
        "prozent",
        "\u{30d1}\u{30fc}\u{30bb}\u{30f3}\u{30c8}",
        "\u{d37c}\u{c13c}\u{d2b8}",
        "\u{d504}\u{b85c}",
    ]
    .iter()
    .any(|w| rest.starts_with(w))
}

/// Finds every written number. When the text clearly uses one decimal mark, ambiguous numbers such
/// as `4,800` are read that way only.
pub(super) fn numbers(text: &Norm) -> Vec<Number> {
    let low = &text.low;
    let digit = |i: usize| low.get(i).is_some_and(char::is_ascii_digit);
    let mut found = Vec::new();
    let mut i = 0;
    while i < low.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let start = i;
        let run = |from: usize| (from..low.len()).take_while(|k| digit(*k)).count();
        i += run(i);
        let mut spaced = i - start <= 3;
        while let Some(sep) = low.get(i) {
            let width = run(i + 1);
            let joins = match sep {
                '.' | ',' => width > 0,
                ' ' | '\'' => spaced && width == 3,
                _ => false,
            };
            if !joins {
                break;
            }
            // `12 400,5` may follow groups with a decimal mark, but not the other way round.
            spaced &= matches!(sep, ' ' | '\'');
            i += 1 + width;
        }
        let raw: String = low[start..i].iter().collect();
        let before = start.checked_sub(1).map(|k| low[k]);
        let minus = before == Some('-');
        let sign_lead = start.checked_sub(2).map(|k| low[k]);
        let negative = minus && !sign_lead.is_some_and(|c| c.is_alphanumeric() || c == ')');
        let latin = |c: char| c.is_alphabetic() && !is_cjk(c);
        let line_start = low[..start]
            .iter()
            .rev()
            .take_while(|c| **c != '\n')
            .all(|c| matches!(c, ' ' | '#' | '>' | '(' | '-' | '\u{00d7}'));
        let marker = line_start
            && (matches!(low.get(i), Some('.' | ')' | ':')) && !digit(i + 1)
                || low[..start]
                    .iter()
                    .rev()
                    .take_while(|c| **c != '\n')
                    .any(|c| *c == '#'));
        let clock = before == Some(':') && start >= 2 && digit(start - 2)
            || low.get(i) == Some(&':') && digit(i + 1);
        let date = raw.len() == 4
            && low.get(i) == Some(&'-')
            && digit(i + 1)
            && low.get(i + 3) == Some(&'-')
            || minus
                && start >= 5
                && digit(start - 2)
                && (low.get(i) == Some(&'-') || low[start - 4] == '-');
        let label =
            before.is_some_and(|c| latin(c) || c == '_' || c == '^') || marker || clock || date;
        let (mut scale, mut scale_end) = scale_after(text, i);
        let has_power = low[i..scale_end].iter().any(char::is_ascii_digit);
        if has_power && matches!(before, Some('^' | '/')) {
            // `2^3 x 10^2` multiplies two powers. It is not two to the three hundredth.
            (scale, scale_end) = (1.0, i);
        }
        // The second page of `31-33`.
        let page = is_page(text, start, i)
            || minus
                && found.last().is_some_and(|n: &Number| {
                    n.label && n.end + 1 == start && is_page(text, n.start, i)
                });
        found.push(Number {
            start,
            end: i,
            readings: [read_digits(&raw, '.'), read_digits(&raw, ',')],
            scale,
            percent: percent_after(text, scale_end),
            negative,
            label: label || page,
            form: Form::Digits,
        });
        // The `10` and the exponent belong to the number before them.
        if has_power {
            i = scale_end;
        }
    }
    settle_decimal_mark(&mut found);
    found.retain(|n| n.readings.iter().any(Option::is_some));
    add_spelled(text, &mut found);
    found
}

fn add_spelled(text: &Norm, found: &mut Vec<Number>) {
    let words = super::words::spelled(text);
    if !words.is_empty() {
        found.extend(
            words
                .into_iter()
                .map(|(start, end, value, decimals)| Number {
                    start,
                    end,
                    readings: [Some((value, decimals)), None],
                    scale: 1.0,
                    percent: percent_after(text, end),
                    negative: false,
                    label: is_page(text, start, end),
                    form: Form::Words,
                }),
        );
        found.sort_by_key(|n| n.start);
    }
}

/// The numbers written in digits. Only those take part in equations.
pub(super) fn written(nums: &[Number]) -> Vec<Number> {
    nums.iter().filter(|n| !n.spelled()).cloned().collect()
}

/// Kind and size of the unit after a number, for units that convert by a fixed factor.
pub(super) fn unit_after(low: &[char], end: usize) -> Option<(char, f64)> {
    let rest = low.get(end..)?;
    let lead = rest.iter().take_while(|c| **c == ' ').count();
    let unit: String = rest[lead..]
        .iter()
        .take(8)
        .take_while(|c| c.is_alphabetic() || **c == '/')
        .collect();
    Some(match unit.as_str() {
        "mm" => ('l', 1e-3),
        "cm" => ('l', 1e-2),
        "m" => ('l', 1.0),
        "km" => ('l', 1e3),
        "mg" => ('g', 1e-3),
        "g" => ('g', 1.0),
        "kg" => ('g', 1e3),
        "ms" => ('s', 1e-3),
        "s" => ('s', 1.0),
        "min" => ('s', 60.0),
        "h" => ('s', 3600.0),
        "ml" => ('v', 1e-3),
        "cl" => ('v', 1e-2),
        "l" => ('v', 1.0),
        "m/s" => ('/', 1.0),
        "km/h" | "km/std" => ('/', 1.0 / 3.6),
        "mmol" => ('n', 1e-3),
        "mol" => ('n', 1.0),
        "j" => ('j', 1.0),
        "kj" => ('j', 1e3),
        _ => return None,
    })
}

fn settle_decimal_mark(found: &mut [Number]) {
    let only = |k: usize| {
        found
            .iter()
            .any(|n| n.readings[k].is_some_and(|r| r.1 > 0) && n.readings[1 - k].is_none())
    };
    let (point, comma) = (only(0), only(1));
    for n in found {
        if n.readings[0] == n.readings[1] {
            n.readings[1] = None;
        } else if n.readings.iter().all(Option::is_some) && point != comma {
            n.readings[usize::from(point)] = None;
        }
    }
}

/// One equation found in running text, with ranges into the normalized text.
#[derive(Clone, Debug)]
pub(super) struct Equation {
    pub left: (usize, usize),
    pub right: (usize, usize),
    pub holds: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Num(usize),
    Op(char),
    Open,
    Close,
    Root,
    /// Prose or punctuation: an expression may start or stop here.
    Gap,
    /// A variable: the expression next to it has no number value.
    Variable,
}

struct Placed {
    piece: Piece,
    at: (usize, usize),
}

#[allow(clippy::too_many_lines)]
fn pieces(text: &Norm, nums: &[Number], range: (usize, usize)) -> Vec<Vec<Placed>> {
    let low = &text.low;
    let mut sides = vec![Vec::new()];
    let mut i = range.0;
    let mut next_num = nums.partition_point(|n| n.start < range.0);
    let mut in_unit = false;
    while i < range.1 {
        let c = low[i];
        let Some(side) = sides.last_mut() else { break };
        if let Some(n) = nums.get(next_num).filter(|n| n.start == i) {
            if in_unit {
                // `-43 and 2(-16)`: a word, not a unit, when a value follows without a sign.
                side.push(Placed {
                    piece: Piece::Gap,
                    at: (i, i),
                });
            }
            // The digit in `H2` or `x_1` names something.
            let named = i > 0 && (low[i - 1].is_ascii_alphabetic() || low[i - 1] == '_');
            let piece = if named {
                Piece::Variable
            } else {
                Piece::Num(next_num)
            };
            side.push(Placed {
                piece,
                at: (n.start, n.end),
            });
            next_num += 1;
            i = if n.scaled() {
                scale_after(text, n.end).1
            } else {
                n.end
            };
            in_unit = false;
            if low.get(i).is_some_and(char::is_ascii_alphabetic)
                && !low.get(i + 1).is_some_and(|c| c.is_alphabetic())
                && !matches!(low[i], 'g' | 'm' | 's' | 'l' | 'j' | 'k' | 'h')
            {
                side.push(Placed {
                    piece: Piece::Variable,
                    at: (i, i + 1),
                });
                i += 1;
            }
            continue;
        }
        let after_value = matches!(
            side.last().map(|p| &p.piece),
            Some(Piece::Num(_) | Piece::Close)
        );
        let after_op = matches!(side.last().map(|p| &p.piece), Some(Piece::Op(_)));
        let mut put = |piece: Piece, to: usize| side.push(Placed { piece, at: (i, to) });
        match c {
            ' ' | '%' => i += 1,
            '=' | '\u{2248}' => {
                sides.push(Vec::new());
                in_unit = false;
                i += 1;
            }
            '(' => {
                if in_unit {
                    put(Piece::Gap, i);
                }
                put(Piece::Open, i + 1);
                in_unit = false;
                i += 1;
            }
            ')' => {
                put(Piece::Close, i + 1);
                i += 1;
            }
            '/' | '\u{00d7}' | '^'
                if in_unit
                    && word_at(low, i + 1).1 > i + 1
                    && !word_at(low, i + 1).0.is_empty() =>
            {
                i = word_at(low, i + 1).1;
            }
            '^' if in_unit => {
                // `cm^2`: the exponent belongs to the unit.
                i += 1;
                while low.get(i).is_some_and(|c| c.is_ascii_digit() || *c == '-') {
                    i += 1;
                }
                next_num = nums.partition_point(|n| n.start < i);
            }
            '+' | '-' | '/' | '\u{00d7}' | '^' => {
                put(Piece::Op(c), i + 1);
                in_unit = false;
                i += 1;
            }
            c if c.is_alphabetic() => {
                let (word, end) = word_at(low, i);
                let end = end.max(i + 1);
                let letters = word.chars().count();
                if word == "sqrt" {
                    put(Piece::Root, end);
                } else if word == "x" && after_value && next_is_value(low, end) {
                    put(Piece::Op('\u{00d7}'), end);
                } else if (after_value || in_unit)
                    && (letters > 1 || matches!(c, 'g' | 'm' | 's' | 'l' | 'j' | 'n' | 'k' | 'h'))
                {
                    in_unit = true;
                } else if letters > 1 && !after_op && low.get(end) != Some(&'(') {
                    put(Piece::Gap, end);
                } else {
                    put(Piece::Variable, end);
                }
                i = end;
            }
            _ => {
                put(Piece::Gap, i + 1);
                in_unit = false;
                i += 1;
            }
        }
    }
    sides
}

fn next_is_value(low: &[char], mut i: usize) -> bool {
    while low.get(i) == Some(&' ') {
        i += 1;
    }
    low.get(i).is_some_and(|c| c.is_ascii_digit() || *c == '(')
}

/// Keeps the expression that touches the equals sign, or nothing when a variable is part of it.
fn touching(side: &[Placed], from_right: bool) -> &[Placed] {
    let stop = |p: &Placed| matches!(p.piece, Piece::Gap | Piece::Variable);
    let part = if from_right {
        let cut = side.iter().rposition(stop).map_or(0, |k| k + 1);
        let part = &side[cut..];
        if cut > 0
            && side[cut - 1].piece == Piece::Variable
            && !matches!(part.first().map(|p| &p.piece), Some(Piece::Num(_)))
        {
            return &[];
        }
        part
    } else {
        let cut = side.iter().position(stop).unwrap_or(side.len());
        let part = &side[..cut];
        if side.get(cut).is_some_and(|p| p.piece == Piece::Variable) {
            return &[];
        }
        part
    };
    let (mut open, mut lead, mut tail) = (0usize, 0usize, part.len());
    for (k, p) in part.iter().enumerate() {
        match p.piece {
            Piece::Open => open += 1,
            Piece::Close if open == 0 => {
                if from_right {
                    lead = k + 1;
                } else {
                    tail = k;
                    break;
                }
            }
            Piece::Close => open -= 1,
            _ => {}
        }
    }
    let mut part = &part[lead..tail.max(lead)];
    while open > 0 && part.first().is_some_and(|p| p.piece == Piece::Open) {
        part = &part[1..];
        open -= 1;
    }
    if open > 0 { &[] } else { part }
}

struct Calc<'a> {
    parts: &'a [Placed],
    nums: &'a [Number],
    at: usize,
    /// `0` reads `.` as the decimal mark, `1` reads `,`.
    mark: usize,
    percent_as_fraction: bool,
}

impl Calc<'_> {
    fn peek(&self) -> Option<&Piece> {
        self.parts.get(self.at).map(|p| &p.piece)
    }

    fn sum(&mut self, depth: usize) -> Option<f64> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let mut total = self.product(depth)?;
        while let Some(Piece::Op(op @ ('+' | '-'))) = self.peek().cloned() {
            self.at += 1;
            let rhs = self.product(depth)?;
            total += if op == '+' { rhs } else { -rhs };
        }
        Some(total)
    }

    fn product(&mut self, depth: usize) -> Option<f64> {
        let mut total = self.power(depth)?;
        loop {
            match self.peek() {
                Some(Piece::Op('\u{00d7}')) => {
                    self.at += 1;
                    total *= self.power(depth)?;
                }
                Some(Piece::Op('/')) => {
                    self.at += 1;
                    let rhs = self.power(depth)?;
                    if rhs == 0.0 {
                        return None;
                    }
                    total /= rhs;
                }
                // `3(4 + 5)` multiplies. Two numbers side by side are not an expression.
                Some(Piece::Open | Piece::Root) => total *= self.power(depth)?,
                _ => return Some(total),
            }
        }
    }

    fn power(&mut self, depth: usize) -> Option<f64> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        if let Some(Piece::Op(sign @ ('-' | '+'))) = self.peek().cloned() {
            self.at += 1;
            let value = self.power(depth + 1)?;
            return Some(if sign == '-' { -value } else { value });
        }
        let base = self.atom(depth)?;
        if self.peek() == Some(&Piece::Op('^')) {
            self.at += 1;
            let exp = self.power(depth + 1)?;
            return Some(base.powf(exp)).filter(|v| v.is_finite());
        }
        Some(base)
    }

    fn atom(&mut self, depth: usize) -> Option<f64> {
        let piece = self.peek()?.clone();
        self.at += 1;
        match piece {
            Piece::Num(k) => {
                let n = &self.nums[k];
                let (value, _) = n.readings[self.mark].or(n.readings[1 - self.mark])?;
                let value = value * n.scale;
                Some(if n.percent && self.percent_as_fraction {
                    value / 100.0
                } else {
                    value
                })
            }
            Piece::Open => {
                let value = self.sum(depth + 1)?;
                (self.peek() == Some(&Piece::Close)).then(|| {
                    self.at += 1;
                    value
                })
            }
            Piece::Root => Some(self.power(depth + 1)?.sqrt()).filter(|v| v.is_finite()),
            _ => None,
        }
    }
}

fn evaluate(parts: &[Placed], nums: &[Number], mark: usize, fraction: bool) -> Option<f64> {
    let mut calc = Calc {
        parts,
        nums,
        at: 0,
        mark,
        percent_as_fraction: fraction,
    };
    let value = calc.sum(0)?;
    (calc.at == parts.len()).then_some(value)
}

/// The single number a side consists of, when it is one.
fn literal<'a>(parts: &[Placed], nums: &'a [Number]) -> Option<&'a Number> {
    match parts {
        [p]
        | [
            Placed {
                piece: Piece::Op('-' | '+'),
                ..
            },
            p,
        ] => match p.piece {
            Piece::Num(k) => nums.get(k),
            _ => None,
        },
        _ => None,
    }
}

fn agrees(left: &[Placed], right: &[Placed], nums: &[Number], approx: bool) -> Option<bool> {
    let mut seen = false;
    for mark in 0..2 {
        for (lf, rf) in [(false, false), (true, false), (false, true), (true, true)] {
            let (Some(a), Some(b)) = (
                evaluate(left, nums, mark, lf),
                evaluate(right, nums, mark, rf),
            ) else {
                continue;
            };
            seen = true;
            let mut slack = 1e-6 * a.abs().max(b.abs());
            let mut rounded = false;
            for (side, fraction) in [(left, lf), (right, rf)] {
                if let Some(n) = literal(side, nums)
                    && let Some((value, decimals)) = n.readings[mark].or(n.readings[1 - mark])
                {
                    rounded = true;
                    let mut unit = n.half_unit(decimals);
                    if approx && decimals == 0 && value != 0.0 {
                        while value % (unit * 20.0 / n.scale) == 0.0 {
                            unit *= 10.0;
                        }
                    }
                    slack =
                        slack.max(unit * 1.02 / if n.percent && fraction { 100.0 } else { 1.0 });
                }
            }
            if !rounded {
                // Two worked sides, each possibly using an already rounded value.
                slack = slack.max(0.005 * a.abs().max(b.abs()));
            }
            if (a - b).abs() <= slack {
                return Some(true);
            }
        }
    }
    seen.then_some(false)
}

/// Finds and recomputes every equation whose two sides have number values. Code blocks are skipped.
pub(super) fn equations(text: &Norm, nums: &[Number]) -> Vec<Equation> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut fenced = false;
    for line in text.low.split(|c| *c == '\n') {
        let end = start + line.len();
        let lead: String = line.iter().filter(|c| **c != ' ').take(3).collect();
        if lead == "~~~" {
            fenced = !fenced;
        }
        if !fenced && line.iter().any(|c| matches!(c, '=' | '\u{2248}')) {
            let mut from = start;
            // A list marker is not part of the sum.
            let first = nums.partition_point(|n| n.start < start);
            if let Some(n) = nums[first..]
                .iter()
                .take_while(|n| n.start < end)
                .find(|n| n.label)
                && text.low[start..n.start]
                    .iter()
                    .all(|c| matches!(c, ' ' | '('))
            {
                from = (n.end + 1).min(end);
            } else if text.low[start..end].iter().take(2).eq(['-', ' '].iter()) {
                from = start + 2;
            }
            let sides = pieces(text, nums, (from, end));
            for pair in sides.windows(2) {
                let (left, right) = (touching(&pair[0], true), touching(&pair[1], false));
                let (Some(a), Some(b)) = (left.first(), right.first()) else {
                    continue;
                };
                let works = |side: &[Placed]| {
                    literal(side, nums).is_none()
                        && side
                            .iter()
                            .any(|p| matches!(p.piece, Piece::Op(_) | Piece::Root))
                };
                if !works(left) && !works(right) {
                    continue;
                }
                let span = |side: &[Placed], first: &Placed| {
                    (first.at.0, side.last().map_or(first.at.1, |p| p.at.1))
                };
                let (l, r) = (span(left, a), span(right, b));
                let approx = text.low[l.1..r.0].contains(&'\u{2248}');
                if let Some(holds) = agrees(left, right, nums, approx) {
                    found.push(Equation {
                        left: l,
                        right: r,
                        holds,
                    });
                }
            }
        }
        start = end + 1;
    }
    found
}

/// Values of every calculation the text writes out, such as `(84 + 88 + 92 + 80) / 4`, and of each
/// part of it in parentheses.
pub(super) fn results(text: &Norm, nums: &[Number]) -> Vec<(f64, String)> {
    const MAX_RESULTS: usize = 400;
    const MAX_PIECES: usize = 60;
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.low.split(|c| *c == '\n') {
        let end = start + line.len();
        let busy = line
            .iter()
            .any(|c| matches!(c, '+' | '-' | '/' | '\u{00d7}'));
        for side in pieces(text, nums, (start, end)).iter().filter(|_| busy) {
            for run in side.split(|p| matches!(p.piece, Piece::Gap | Piece::Variable)) {
                if out.len() >= MAX_RESULTS {
                    return out;
                }
                if run.len() > MAX_PIECES {
                    continue;
                }
                for (k, p) in run.iter().enumerate() {
                    // The whole run, then whatever each parenthesis encloses.
                    let part = match p.piece {
                        Piece::Open => enclosed(&run[k..]),
                        _ if k == 0 => Some(run),
                        _ => None,
                    };
                    out.extend(part.and_then(|part| result(text, nums, part)));
                }
                if run.first().is_some_and(|p| p.piece == Piece::Open) {
                    out.extend(result(text, nums, run));
                }
            }
        }
        start = end + 1;
    }
    out
}

/// What stands between the parenthesis `run` starts with and the one that closes it.
fn enclosed(run: &[Placed]) -> Option<&[Placed]> {
    let mut open = 0usize;
    for (k, p) in run.iter().enumerate() {
        match p.piece {
            Piece::Open => open += 1,
            Piece::Close => open = open.checked_sub(1)?,
            _ => {}
        }
        if open == 0 {
            return run.get(1..k);
        }
    }
    None
}

fn result(text: &Norm, nums: &[Number], part: &[Placed]) -> Option<(f64, String)> {
    let count = |wanted: fn(&Piece) -> bool| part.iter().filter(|p| wanted(&p.piece)).count();
    let written = text.slice(part.first()?.at.0, part.last()?.at.1);
    // `1808-1824` is a range.
    let range = part.len() == 3 && !written.contains(' ') && written.contains('-');
    if count(|p| matches!(p, Piece::Num(_))) < 2
        || count(|p| matches!(p, Piece::Op(_))) == 0
        || range
    {
        return None;
    }
    let value = evaluate(part, nums, 0, false)?;
    Some((value, written))
}
