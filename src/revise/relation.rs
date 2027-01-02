//! Tells a rewrite of a text from new text that is only worded alike.
//!
//! Similar is not the same. Two trials of one experiment, or two verses, share most of their words
//! and still say different things. Text counts as a rewrite only when it carries the same facts.

use std::collections::{BTreeSet, HashMap};

use super::{share, words_of};

/// Sentences and words compared, so that a huge paragraph stays cheap.
const MAX_SENTENCES: usize = 40;
const MAX_WORDS: usize = 80;
/// Words that carry no subject, so swapping them says nothing.
const COMMON: &[&str] = &[
    "the", "and", "this", "that", "these", "those", "with", "for", "but", "its", "can", "may",
    "was", "were", "are", "has", "had", "have", "will", "would", "could", "should", "which",
    "from", "into", "they", "their", "also", "been", "it", "a", "an", "of", "in", "on", "to",
];

/// How a text relates to another one that is worded alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relation {
    /// The same facts, said again.
    Rewrite,
    /// Single words differ in a way that may be a new subject or only a synonym.
    Unsure,
    /// Other figures, names or labels.
    NewText,
}

/// Compares `new` with `old`, sentence by sentence.
pub(super) fn relation(old: &str, new: &str) -> Relation {
    let (olds, news) = (sentences(old), sentences(new));
    let names = !capitalizes_nouns(old) && !capitalizes_nouns(new);
    let (old_all, new_all): (BTreeSet<String>, BTreeSet<String>) = (
        words_of(old).into_iter().collect(),
        words_of(new).into_iter().collect(),
    );
    let mut swaps: HashMap<(String, String), usize> = HashMap::new();
    let mut only_swaps = true;
    for a in &olds {
        let Some((b, hunks)) = counterpart(a, &news, 4) else {
            only_swaps = false;
            continue;
        };
        let (fa, fb) = (sentence_figures(a), sentence_figures(b));
        if !missing(&fa, &fb).is_empty() && !missing(&fb, &fa).is_empty() {
            return Relation::NewText;
        }
        if names {
            let (na, nb) = (names_in(a), names_in(b));
            if na.difference(&nb).next().is_some() && nb.difference(&na).next().is_some() {
                return Relation::NewText;
            }
        }
        for (gone, added) in hunks {
            if gone.is_empty() || added.is_empty() || gone.len().max(added.len()) > 3 {
                only_swaps = false;
                continue;
            }
            let telling = |words: &[String], other: &BTreeSet<String>| {
                words
                    .iter()
                    .find(|w| {
                        w.chars().count() >= 3
                            && !COMMON.contains(&w.as_str())
                            && !other.contains(*w)
                    })
                    .cloned()
            };
            if let (Some(x), Some(y)) = (telling(&gone, &new_all), telling(&added, &old_all)) {
                *swaps.entry((x, y)).or_default() += 1;
            }
        }
    }
    // One subject that takes the place of another every time, or a text that is the same but for
    // single words.
    if swaps.values().any(|n| *n >= 2) || (only_swaps && !swaps.is_empty()) {
        Relation::Unsure
    } else {
        Relation::Rewrite
    }
}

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
        let Some((b, _)) = counterpart(a, &changed, 2) else {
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

/// The sentence of `pool` that says the same as `sentence`, and the words that differ.
#[allow(clippy::type_complexity)]
fn counterpart<'a>(
    sentence: &str,
    pool: &[&'a str],
    min_shared: usize,
) -> Option<(&'a str, Vec<(Vec<String>, Vec<String>)>)> {
    let a = bounded_words(sentence);
    pool.iter()
        .filter_map(|s| {
            let b = bounded_words(s);
            let (shared, hunks) = diff(&a, &b);
            let close = shared >= min_shared && share(shared, a.len().min(b.len())) >= 0.6;
            close.then_some((shared, *s, hunks))
        })
        .max_by_key(|(shared, _, _)| *shared)
        .map(|(_, s, hunks)| (s, hunks))
}

fn bounded_words(text: &str) -> Vec<String> {
    let mut words = words_of(text);
    words.truncate(MAX_WORDS);
    words
}

/// Length of the longest common run of words in order, and the differing stretches between them.
#[allow(clippy::type_complexity)]
fn diff(a: &[String], b: &[String]) -> (usize, Vec<(Vec<String>, Vec<String>)>) {
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut hunks = Vec::new();
    let (mut gone, mut added) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            if !gone.is_empty() || !added.is_empty() {
                hunks.push((std::mem::take(&mut gone), std::mem::take(&mut added)));
            }
            i += 1;
            j += 1;
        } else if j == b.len() || (i < a.len() && table[i + 1][j] >= table[i][j + 1]) {
            gone.push(a[i].clone());
            i += 1;
        } else {
            added.push(b[j].clone());
            j += 1;
        }
    }
    if !gone.is_empty() || !added.is_empty() {
        hunks.push((gone, added));
    }
    (table[0][0], hunks)
}

pub(super) fn sentences(text: &str) -> Vec<&str> {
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

/// Names and single-letter labels, such as `Berlin` or the `B` of `Plant B`. The first word of a
/// sentence is capitalized anyway.
fn names_in(sentence: &str) -> BTreeSet<&str> {
    raw_words(sentence)
        .skip(1)
        .filter(|w| *w != "I" && w.chars().next().is_some_and(char::is_uppercase))
        .collect()
}

fn raw_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// German capitalizes every noun, so a capital letter says nothing about names there.
fn capitalizes_nouns(text: &str) -> bool {
    let (mut inner, mut capital) = (0, 0);
    for sentence in sentences(text) {
        inner += raw_words(sentence).skip(1).count();
        capital += names_in(sentence).len();
    }
    inner >= 12 && share(capital, inner) > 0.2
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

/// Numbers in `text` with at least `min_digits` digits.
pub(super) fn digits_in(text: &str, min_digits: usize) -> Vec<Figure> {
    let chars: Vec<char> = text.chars().collect();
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
        if start > 0 && chars[start - 1].is_alphabetic() && chars[start - 1].is_ascii() {
            continue;
        }
        let raw: String = chars[start..i].iter().collect();
        if raw.chars().filter(char::is_ascii_digit).count() >= min_digits {
            let written = canonical_figure(&raw);
            let mut values = vec![written.clone()];
            if let Some(places) = scale_after(&chars[i..]) {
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
