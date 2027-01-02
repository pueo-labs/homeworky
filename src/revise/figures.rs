//! Figures in a text, compared by value, and corrections from one figure to another.

use super::{share, words_of};

/// Sentences and words compared, so that a huge paragraph stays cheap.
const MAX_SENTENCES: usize = 40;
const MAX_WORDS: usize = 80;

/// Assignment figures that `after` puts in the place of another figure, by the figure replaced.
/// `known` says whether the assignment gives a figure.
pub(super) fn corrected_figures(
    before: &str,
    after: &str,
    known: impl Fn(&Figure) -> bool,
) -> Vec<Figure> {
    let (olds, news) = (sentences(before), sentences(after));
    let changed: Vec<&str> = news.iter().copied().filter(|s| !olds.contains(s)).collect();
    let mut out = Vec::new();
    for a in olds.iter().filter(|s| !news.contains(s)) {
        let Some(b) = counterpart(a, &changed) else {
            continue;
        };
        let (fa, fb) = (sentence_figures(a), sentence_figures(b));
        let (gone, added) = (missing(&fa, &fb), missing(&fb, &fa));
        if !gone.is_empty() && gone.len() == added.len() && added.iter().all(|f| known(f)) {
            out.extend(gone.into_iter().cloned());
        }
    }
    out
}

/// The sentence of `pool` that shares most of its words with `sentence`, in the same order.
fn counterpart<'a>(sentence: &str, pool: &[&'a str]) -> Option<&'a str> {
    let a = bounded_words(sentence);
    pool.iter()
        .filter_map(|s| {
            let b = bounded_words(s);
            let shared = common_words(&a, &b);
            let close = shared >= 2 && share(shared, a.len().min(b.len())) >= 0.6;
            close.then_some((shared, *s))
        })
        .max_by_key(|(shared, _)| *shared)
        .map(|(_, s)| s)
}

fn bounded_words(text: &str) -> Vec<String> {
    let mut words = words_of(text);
    words.truncate(MAX_WORDS);
    words
}

/// Number of words that two texts have in common, in order.
fn common_words(a: &[String], b: &[String]) -> usize {
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                diagonal + 1
            } else {
                above.max(row[j])
            };
            diagonal = above;
        }
    }
    row[b.len()]
}

fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, n)| *n);
        let ends = c == '\n'
            || matches!(c, '\u{3002}' | '\u{ff01}' | '\u{ff1f}')
            || (matches!(c, '.' | '!' | '?') && next.is_none_or(char::is_whitespace));
        if ends {
            let end = at + c.len_utf8();
            out.push(text[start..end].trim());
            start = end;
        }
    }
    out.push(text[start..].trim());
    out.retain(|s| !s.is_empty());
    out.truncate(MAX_SENTENCES);
    out
}

/// A number in a text and the values it can stand for: `$14.4M` is 14.4 in a table of millions
/// and 14400000 elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Figure {
    pub(super) written: String,
    values: Vec<String>,
}

impl Figure {
    pub(super) fn is_in(&self, figures: &[Self]) -> bool {
        figures
            .iter()
            .any(|f| f.values.iter().any(|v| self.values.contains(v)))
    }
}

fn missing<'a>(from: &'a [Figure], other: &[Figure]) -> Vec<&'a Figure> {
    from.iter().filter(|f| !f.is_in(other)).collect()
}

/// Start and end of each number in `chars`.
fn number_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || (matches!(chars[i], '.' | ',')
                    && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
        {
            i += 1;
        }
        // `H2` and `S1` are names, not figures.
        if start == 0 || !chars[start - 1].is_ascii_alphabetic() {
            out.push((start, i));
        }
    }
    out
}

/// Numbers in `text` with at least `min_digits` digits.
pub(super) fn digits_in(text: &str, min_digits: usize) -> Vec<Figure> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    for (start, end) in number_spans(&chars) {
        let raw: String = chars[start..end].iter().collect();
        if raw.chars().filter(char::is_ascii_digit).count() >= min_digits {
            let written = canonical_figure(&raw);
            let mut values = vec![written.clone()];
            if let Some(places) = scale_after(&chars[end..]) {
                values.push(shifted(&written, places));
            }
            out.push(Figure { written, values });
        }
    }
    out
}

/// Every figure of a draft, numbers written as words included.
pub(super) fn all_figures(text: &str) -> Vec<Figure> {
    let mut out = digits_in(text, 1);
    out.extend(words_of(text).iter().filter_map(|w| {
        let value = number_word(w)?.to_string();
        Some(Figure {
            written: value.clone(),
            values: vec![value],
        })
    }));
    out
}

/// Figures that tell two sentences apart. `first` and `second` count, `one` is usually a pronoun.
fn sentence_figures(text: &str) -> Vec<Figure> {
    let mut out = all_figures(text);
    for word in words_of(text) {
        let value = match word.as_str() {
            "first" => "1",
            "second" => "2",
            "third" => "3",
            "fourth" => "4",
            _ => continue,
        };
        out.push(Figure {
            written: value.into(),
            values: vec![value.into()],
        });
    }
    out
}

fn number_word(word: &str) -> Option<usize> {
    const SMALL: &[&str] = &[
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: &[&str] = &[
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    SMALL
        .iter()
        .position(|w| *w == word)
        .map(|at| at + 2)
        .or_else(|| TENS.iter().position(|w| *w == word).map(|at| at * 10 + 20))
}

/// Decimal places that the unit after a number moves it: 6 for `M` and `million`, -2 for `%`.
fn scale_after(rest: &[char]) -> Option<i32> {
    let gap = usize::from(matches!(rest.first(), Some(' ' | '\u{a0}' | '\u{202f}')));
    if rest.get(gap) == Some(&'%') {
        return Some(-2);
    }
    let unit: String = rest[gap..]
        .iter()
        .take(12)
        .take_while(|c| c.is_alphabetic())
        .collect();
    if gap == 0 {
        match unit.as_str() {
            "M" => return Some(6),
            "k" | "K" => return Some(3),
            "B" | "bn" => return Some(9),
            _ => {}
        }
    }
    let unit = unit.to_lowercase();
    let starts = |stems: &[&str]| stems.iter().any(|s| unit.starts_with(s));
    if starts(&["milliard", "billion"]) {
        Some(9)
    } else if starts(&["million", "millon", "mill\u{f3}n", "milione", "milh"]) {
        Some(6)
    } else if starts(&["thousand", "tausend"]) {
        Some(3)
    } else if starts(&["percent", "prozent"]) {
        Some(-2)
    } else {
        None
    }
}

/// `number` with its decimal point moved `places` to the right.
fn shifted(number: &str, places: i32) -> String {
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let mut digits = format!("{whole}{fraction}");
    let by = usize::try_from(places.unsigned_abs()).unwrap_or(0);
    let point = if places >= 0 {
        let point = whole.len() + by;
        while digits.len() < point {
            digits.push('0');
        }
        point
    } else {
        while digits.len() <= by + fraction.len() {
            digits.insert(0, '0');
        }
        digits.len() - fraction.len() - by
    };
    let whole = digits[..point].trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = digits[point..].trim_end_matches('0');
    if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    }
}

fn canonical_figure(raw: &str) -> String {
    let groups: Vec<&str> = raw.split(',').collect();
    let thousands = groups.len() > 1
        && groups[0].len() <= 3
        && groups[0] != "0"
        && groups[1..]
            .iter()
            .all(|g| g.split('.').next().is_some_and(|d| d.len() == 3));
    let plain = if thousands {
        groups.concat()
    } else {
        raw.replace(',', ".")
    };
    if plain.matches('.').count() == 1 {
        plain.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        plain
    }
}

// ---------------------------------------------------------------------------------------------
// Figures that a revision dropped
// ---------------------------------------------------------------------------------------------

const PERCENT: &str = "%";
const CURRENCIES: &[char] = &['$', '\u{20ac}', '\u{a3}', '\u{a5}'];
const UNITS: &[&str] = &[
    "mg", "g", "kg", "ml", "l", "mm", "cm", "m", "km", "mol", "mmol", "s", "ms", "min", "h", "j",
    "kj", "n", "pa", "kpa", "w", "kw", "v", "hz", "\u{b0}c", "\u{b0}f",
];

/// A number as the reader sees it, with its unit.
struct Measured {
    /// For example `60%`, `$60.0 million` or `25 mL`.
    shown: String,
    unit: Option<String>,
    values: Vec<String>,
}

impl Measured {
    /// Whether `other` states the same amount. A percentage is never the same as another number,
    /// and a number without a known unit may stand for the same number with one.
    fn same_as(&self, other: &Self) -> bool {
        let units = match (&self.unit, &other.unit) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            (Some(u), None) | (None, Some(u)) => u != PERCENT,
        };
        units && self.values.iter().any(|v| other.values.contains(v))
    }
}

fn measured(text: &str) -> Vec<Measured> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Measured> = Vec::new();
    for (start, end) in number_spans(&chars) {
        let raw: String = chars[start..end].iter().collect();
        let value = canonical_figure(&raw);
        let rest = &chars[end..];
        let gap = usize::from(matches!(rest.first(), Some(' ' | '\u{a0}' | '\u{202f}')));
        let word: String = rest[gap.min(rest.len())..]
            .iter()
            .take(12)
            .take_while(|c| c.is_alphabetic() || **c == '%' || **c == '\u{b0}')
            .collect();
        let scale = scale_after(rest);
        let currency = start
            .checked_sub(1)
            .map(|at| chars[at])
            .filter(|c| CURRENCIES.contains(c));
        let known_unit = UNITS.contains(&word.to_lowercase().as_str());
        let unit = if scale == Some(-2) {
            Some(PERCENT.to_owned())
        } else if let Some(sign) = currency {
            Some(sign.to_string())
        } else {
            known_unit.then(|| word.to_lowercase())
        };
        let mut shown: String = currency.into_iter().collect();
        shown.push_str(&raw);
        if scale.is_some() || known_unit {
            shown.extend(&rest[..gap]);
            shown.push_str(&word);
        }
        let mut values = vec![value.clone()];
        // A percentage keeps its own number: 60% is not 0.6 of something else.
        if let Some(places) = scale.filter(|p| *p > 0) {
            let full = shifted(&value, places);
            if unit.is_some() {
                values = vec![full];
            } else {
                values.push(full);
            }
        }
        out.push(Measured {
            shown,
            unit,
            values,
        });
    }
    let words = words_of(text);
    out.extend(words.iter().enumerate().filter_map(|(i, w)| {
        let value = number_word(w)?.to_string();
        let percent = words
            .get(i + 1)
            .is_some_and(|n| n.starts_with("percent") || n.starts_with("prozent"));
        Some(Measured {
            shown: w.clone(),
            unit: percent.then(|| PERCENT.to_owned()),
            values: vec![value],
        })
    }));
    out
}

/// Figures of `before` that `after` no longer states, as they were written. Small bare numbers
/// are left out, because they mostly count or order things.
pub(super) fn dropped_figures(before: &str, after: &str) -> Vec<String> {
    let now = measured(after);
    let mut out: Vec<String> = Vec::new();
    for old in measured(before) {
        let telling = old.shown.starts_with(|c: char| !c.is_alphabetic())
            && (old.unit.is_some() || old.values[0].len() >= 2);
        if telling && !now.iter().any(|new| old.same_as(new)) && !out.contains(&old.shown) {
            out.push(old.shown);
        }
    }
    out
}
