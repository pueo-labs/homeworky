//! Figures, quotations and calculations of a draft that a reader should look at first.
//!
//! [`super::score_draft`] measures everything. This lists only what is accurate enough to put in
//! front of a parent: figures with a currency, percent sign or unit, and values that contradict a
//! pair stated in the assignment.

use std::collections::{HashMap, HashSet};

use super::text::{Norm, Number, numbers, scale_after, unit_after};
use super::{Draft, MAX_NUMBERS, QualityReport, Support, check_quotes, close, find_support};

/// Longest excerpt shown, in characters.
const MAX_EXCERPT: usize = 180;
const MAX_FIGURES: usize = 20;

/// A figure worth checking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Figure {
    /// The figure as written, such as `$1.50`.
    pub label: String,
    /// The words of the draft around it.
    pub excerpt: String,
    /// What the assignment says instead, such as `$1.00 for off-peak`.
    pub instead: Option<String>,
}

/// What could not be traced to the materials.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trace {
    /// Figures with a currency, percent sign or unit found nowhere and not worked out.
    pub figures: Vec<Figure>,
    /// Quotations not found in the materials.
    pub quotes: Vec<String>,
    /// Calculations whose two sides disagree.
    pub equations_wrong: Vec<String>,
    /// Every number without support, years and bare counts included.
    open: Vec<Number>,
}

impl Trace {
    /// Whether every figure and quotation of one statement is in the materials or was worked out.
    /// `None` when the statement holds nothing that could be compared.
    pub(crate) fn supports(&self, statement: &str) -> Option<bool> {
        let norm = Norm::new(statement);
        let nums: Vec<Number> = numbers(&norm).into_iter().filter(|n| !n.label).collect();
        let quoted = super::quotations(statement);
        if nums.is_empty() && quoted.is_empty() {
            return None;
        }
        let wrong = |w: &String| norm.slice(0, norm.cased.len()).contains(w.as_str());
        Some(
            !nums.iter().any(|n| {
                self.open
                    .iter()
                    .any(|m| m.same_value(n) && m.percent == n.percent)
            }) && !quoted.iter().any(|q| self.quotes.contains(q))
                && !self.equations_wrong.iter().any(wrong),
        )
    }
}

/// Traces the figures, quotations and calculations of `body` to the assignment and `sources`.
pub(crate) fn trace_draft(assignment: &str, sources: &[String], body: &str) -> Trace {
    let draft = Draft::new(body, &HashSet::new());
    let nums = &draft.numbers[..draft.numbers.len().min(MAX_NUMBERS)];
    let found = find_support(assignment, sources, body, &draft);
    let text = Text::new(body, &draft.norm, &draft.numbers);
    let mut out = Trace { ..Trace::default() };
    let task = Norm::new(assignment);
    let task_nums = numbers(&task);
    let task_text = Text::new(assignment, &task, &task_nums);
    let mut seen: Vec<&Number> = Vec::new();
    for (figure, at) in contradicted(assignment, &draft, &text, nums) {
        out.open.push(nums[at].clone());
        seen.push(&nums[at]);
        out.figures.push(figure);
    }
    for (n, support) in nums.iter().zip(&found.support) {
        if *support != Support::Unknown {
            continue;
        }
        out.open.push(n.clone());
        let repeated = seen
            .iter()
            .any(|m| m.same_value(n) && m.percent == n.percent);
        if repeated
            || !measured(&text, n)
            || well_known(&text, n)
            || is_decade(&draft.norm.low, n)
            || !n.percent && is_a_total(&task_nums, n)
            || is_a_change(&draft.norm.low, n.start, n.end)
                && is_gap_between(&task_text, &task_nums, &text, n)
        {
            continue;
        }
        seen.push(n);
        if out.figures.len() < MAX_FIGURES {
            out.figures.push(Figure {
                label: label(&text, n),
                excerpt: excerpt(&draft, &text, n),
                instead: None,
            });
        }
    }
    for e in found
        .equations
        .iter()
        .filter(|e| !e.holds)
        .take(MAX_FIGURES)
    {
        let line = text.slice(e.left.0, e.right.1);
        out.equations_wrong.push(line.trim().to_owned());
    }
    let mut report = QualityReport::default();
    check_quotes(assignment, sources, body, &mut report);
    let marked = super::quotations(body);
    for quote in loose_quotations(body) {
        // A block quote may hold quotation marks of its own, which are compared already.
        if !marked.iter().any(|m| quote.contains(m.as_str())) {
            let quoted = format!("\u{201c}{quote}\u{201d}");
            check_quotes(assignment, sources, &quoted, &mut report);
        }
    }
    out.quotes = report.quotes_missing;
    out
}

/// Quotations without double quotation marks: block quotes, and words in single quotation marks.
fn loose_quotations(body: &str) -> Vec<String> {
    const MIN_WORDS: usize = 4;
    const MIN_BLOCK: usize = 6;
    let mut out = Vec::new();
    let mut block = String::new();
    for line in body.lines().chain(Some("")) {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('>') {
            let rest = rest.trim();
            // The last line often names the author.
            if !rest.starts_with(['-', '\u{2013}', '\u{2014}']) {
                block.push_str(rest);
                block.push(' ');
            }
            continue;
        }
        let quote = std::mem::take(&mut block);
        // `> **Note:** ...` is a remark.
        if quote.split_whitespace().count() >= MIN_BLOCK && !quote.starts_with("**") {
            out.push(quote.trim().to_owned());
        }
        let mut open = None;
        let chars: Vec<(usize, char)> = t.char_indices().collect();
        for (k, (i, c)) in chars.iter().enumerate() {
            let before = k.checked_sub(1).map_or(' ', |p| chars[p].1);
            let after = chars.get(k + 1).map_or(' ', |n| n.1);
            if matches!(c, '\'' | '\u{2018}')
                && !before.is_alphanumeric()
                && after.is_alphanumeric()
            {
                open = Some(i + c.len_utf8());
            } else if matches!(c, '\'' | '\u{2019}')
                && !after.is_alphanumeric()
                && let Some(from) = open
            {
                // `the students' work` ends a word, not a quotation: the next mark decides.
                let inner = &t[from..*i];
                if inner.split_whitespace().count() >= MIN_WORDS {
                    out.push(inner.to_owned());
                }
                open = None;
            }
        }
    }
    out
}

/// Currency signs, which [`Norm`] removes because a dollar sign also delimits formulas, and what
/// stands in for each of them while the numbers are found.
const SIGNS: &[(char, char)] = &[
    ('$', '\u{e000}'),
    ('\u{20ac}', '\u{e001}'),
    ('\u{a3}', '\u{e002}'),
    ('\u{a5}', '\u{e003}'),
    ('\u{20a9}', '\u{e004}'),
];

/// A normalized text that still knows which numbers are amounts of money.
struct Text<'a> {
    norm: &'a Norm,
    /// The sign of each amount, by the position in front of which or after which it stands.
    before: HashMap<usize, char>,
    after: HashMap<usize, char>,
}

impl<'a> Text<'a> {
    fn new(raw: &str, norm: &'a Norm, nums: &[Number]) -> Self {
        let marked = Norm::new(&mark_money(raw));
        let same = numbers(&marked);
        let mut out = Self {
            norm,
            before: HashMap::new(),
            after: HashMap::new(),
        };
        if same.len() != nums.len() {
            return out;
        }
        let sign = |c: Option<&char>| {
            SIGNS
                .iter()
                .find(|(_, mark)| c == Some(mark))
                .map(|(sign, _)| *sign)
        };
        for (n, m) in nums.iter().zip(&same) {
            if let Some(c) = sign(m.start.checked_sub(1).and_then(|i| marked.low.get(i))) {
                out.before.insert(n.start, c);
            } else if let Some(c) = sign(marked.low[m.end..].iter().find(|c| **c != ' ')) {
                out.after.insert(n.end, c);
            }
        }
        out
    }

    fn sign(&self, n: &Number) -> Option<char> {
        let signs = self.before.get(&n.start).or(self.after.get(&n.end));
        signs.copied()
    }

    /// The text of a range with its currency signs.
    fn slice(&self, from: usize, to: usize) -> String {
        let mut out = String::new();
        for i in from..=to.min(self.norm.cased.len()) {
            if let Some(c) = self.after.get(&i).filter(|_| i > from) {
                out.push(' ');
                out.push(*c);
            }
            if i < to.min(self.norm.cased.len()) {
                out.extend(self.before.get(&i));
                out.push(self.norm.cased[i]);
            }
        }
        out
    }
}

/// Replaces the currency signs of prices. Dollar signs around a formula such as `$0.5 x$` stay.
fn mark_money(raw: &str) -> String {
    let mark = |c: char| SIGNS.iter().find(|(s, _)| *s == c).map_or(c, |(_, m)| *m);
    let mut out = String::with_capacity(raw.len());
    for line in raw.split_inclusive('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut in_formula = false;
        for (i, c) in chars.iter().enumerate() {
            let at = |k: usize| chars.get(k).copied().unwrap_or(' ');
            let before = if i == 0 { ' ' } else { at(i - 1) };
            if *c != '$' || before == '\\' && !at(i + 1).is_ascii_digit() {
                out.push(mark(*c));
                continue;
            }
            let next = (i + 1..chars.len()).find(|k| chars[*k] == '$');
            let closes =
                next.is_some_and(|k| !at(k - 1).is_whitespace() && !at(k + 1).is_ascii_digit());
            if !in_formula && at(i + 1).is_ascii_digit() && !(closes && before != '\\') {
                if before == '\\' {
                    out.pop();
                }
                out.push(mark('$'));
            } else {
                in_formula = !in_formula;
                out.push('$');
            }
        }
    }
    out
}

/// Units that [`unit_after`] does not convert but that still make a number a measurement.
const UNITS: &[&str] = &[
    "feet",
    "foot",
    "ft",
    "inches",
    "inch",
    "miles",
    "mile",
    "mph",
    "lb",
    "lbs",
    "pounds",
    "oz",
    "tons",
    "tonnes",
    "toneladas",
    "tonnen",
    "kwh",
    "mwh",
    "gwh",
    "twh",
    "kw",
    "mw",
    "gw",
    "w",
    "n",
    "pa",
    "kpa",
    "hpa",
    "atm",
    "hz",
    "khz",
    "mhz",
    "ghz",
    "v",
    "mv",
    "ppm",
    "ppb",
    "k",
    "\u{b0}",
    "\u{b0}c",
    "\u{b0}f",
    "ha",
    "hectares",
    "dollars",
    "euros",
    "pesos",
    "cents",
    "usd",
    "eur",
    "meters",
    "metres",
    "metros",
    "meter",
    "kilometers",
    "kilometres",
    "kilometros",
    "kilometer",
    "grams",
    "grammes",
    "gramos",
    "gramm",
    "liters",
    "litres",
    "litros",
    "liter",
    "g/mol",
    "g/cm",
    "kj/mol",
    "mol/l",
    "gb",
    "mb",
    "tb",
];
const CJK_UNITS: &[&str] = &[
    "\u{5186}",
    "\u{30c9}\u{30eb}",
    "\u{c6d0}",
    "\u{b2ec}\u{b7ec}",
    "\u{5ea6}",
];

fn word_after(low: &[char], end: usize) -> String {
    low[end.min(low.len())..]
        .iter()
        .skip_while(|c| **c == ' ')
        .take(14)
        .take_while(|c| c.is_alphabetic() || matches!(c, '/' | '\u{b0}'))
        .collect()
}

/// The currency or unit that belongs to a number.
fn unit_of(text: &Text, n: &Number) -> Option<String> {
    if let Some(sign) = text.sign(n) {
        return Some(sign.to_string());
    }
    let text = text.norm;
    let (_, end) = scale_after(text, n.end);
    let word = word_after(&text.low, end);
    let known = unit_after(&text.low, end).is_some()
        || UNITS.contains(&word.as_str())
        || CJK_UNITS.iter().any(|u| word.starts_with(u));
    known.then_some(word)
}

fn measured(text: &Text, n: &Number) -> bool {
    n.percent || unit_of(text, n).is_some()
}

/// `1920s` is a date, not a number of seconds.
fn is_decade(low: &[char], n: &Number) -> bool {
    n.end - n.start == 4
        && low.get(n.end) == Some(&'s')
        && n.values()
            .all(|(v, _)| (1000.0..2100.0).contains(&v) && v % 10.0 == 0.0)
}

/// Whether an amount follows from the few numbers of a word problem: a product of up to three of
/// them, with one more added or taken away. With many numbers almost any amount would.
fn is_a_total(given: &[Number], n: &Number) -> bool {
    const MAX_GIVEN: usize = 6;
    let mut values: Vec<f64> = Vec::new();
    for v in given
        .iter()
        .filter(|g| !g.label)
        .flat_map(|g| g.values().map(|(v, _)| v))
    {
        if v > 1.0 && !values.iter().any(|o| close(*o, v)) {
            values.push(v);
        }
    }
    if values.len() > MAX_GIVEN {
        return false;
    }
    // What is left of each, as in `sells them at $210 and buys them at $150`.
    let gaps: Vec<f64> = values
        .iter()
        .flat_map(|a| values.iter().map(move |b| a - b))
        .filter(|gap| *gap > 0.0)
        .collect();
    let mut products = gaps.clone();
    products.extend(gaps.iter().flat_map(|g| values.iter().map(move |v| g * v)));
    for (i, a) in values.iter().enumerate() {
        for (j, b) in values.iter().enumerate().skip(i + 1) {
            products.push(a * b);
            products.extend(values.iter().skip(j + 1).map(|c| a * b * c));
        }
    }
    products
        .iter()
        .any(|p| n.rounds(*p) || values.iter().any(|v| n.rounds(p - v) || n.rounds(p + v)))
}

/// Conversions, angles and constants that nobody cites.
fn well_known(text: &Text, n: &Number) -> bool {
    const ANY: &[f64] = &[
        24.0,
        60.0,
        90.0,
        180.0,
        270.0,
        360.0,
        365.0,
        1000.0,
        3600.0,
        9.8,
        9.81,
        273.15,
        273.0,
        298.0,
        298.15,
        8.314,
        22.4,
        96485.0,
        343.0,
        299_792_458.0,
    ];
    let low = &text.norm.low;
    let (_, end) = scale_after(text.norm, n.end);
    let tail: String = low[end.min(low.len())..].iter().take(16).collect();
    let confidence = n.percent && tail.contains("conf") && n.values().any(|(v, _)| v >= 90.0);
    let constant = !n.percent && n.values().any(|(v, _)| ANY.iter().any(|a| close(*a, v)));
    // Powers of ten that large or small are constants such as the speed of light.
    let physical = n.scaled() && n.values().all(|(v, _)| v.abs() > 1e18 || v.abs() < 1e-12);
    let priced = text.sign(n).is_some();
    confidence || (constant || physical) && !priced
}

fn label(text: &Text, n: &Number) -> String {
    let low = &text.norm.low;
    let (_, mut end) = scale_after(text.norm, n.end);
    let word = word_after(low, end);
    if n.percent || unit_of(text, n).is_some_and(|u| u == word) {
        while low.get(end) == Some(&' ') {
            end += 1;
        }
        end += if low.get(end) == Some(&'%') {
            1
        } else {
            word.chars().count()
        };
        // `diez por ciento`, `ten per cent`.
        if matches!(word.as_str(), "por" | "per" | "pour") {
            let more = word_after(low, end);
            end += low[end..].iter().take_while(|c| **c == ' ').count() + more.chars().count();
        }
    }
    let mut start = n.start;
    while start > 0 && (n.negative && low[start - 1] == '-') {
        start -= 1;
    }
    text.slice(start, end).trim().to_owned()
}

/// The sentence around a number, shortened to its surroundings when it is long.
fn excerpt(draft: &Draft, text: &Text, n: &Number) -> String {
    let low = &text.norm.low;
    let (sentence_from, sentence_to) = draft
        .segments
        .iter()
        .map(|s| (draft.tokens[s.first].start, draft.tokens[s.last - 1].end))
        .find(|(from, to)| *from <= n.start && n.end <= *to)
        .unwrap_or((n.start, n.end));
    let (mut from, mut to) = (sentence_from, sentence_to);
    if to - from > MAX_EXCERPT {
        from = from.max(n.start.saturating_sub(MAX_EXCERPT / 2));
        to = to.min(n.end + MAX_EXCERPT / 2);
        while from > sentence_from && from < n.start && low[from - 1].is_alphanumeric() {
            from += 1;
        }
        while to < sentence_to && to > n.end && low[to].is_alphanumeric() {
            to -= 1;
        }
    }
    let mut out = text.slice(from, to).trim().to_owned();
    if from > sentence_from {
        out.insert_str(0, "... ");
    }
    if to < sentence_to {
        out.push_str(" ...");
    }
    out
}

/// One value with the word that says what it is.
struct Named<'a> {
    number: &'a Number,
    at: usize,
    unit: String,
    name: String,
}

/// Words that do not say what a price is for.
const FILLERS: &[&str] = &[
    "the", "for", "per", "during", "hours", "hour", "each", "fare", "fares", "price", "are", "was",
    "were", "is", "at", "in", "on", "of", "a", "an", "durante", "las", "los", "por", "para",
    "horas", "pendant", "les", "des", "pour", "par", "heures", "aux", "en", "der", "die", "das",
    "pro", "waehrend", "im", "zur", "de", "el", "la", "le", "un", "una", "une",
];
/// Words after which another value is being described.
const BREAKS: &[&str] = &[
    "and", "or", "to", "from", "versus", "vs", "while", "but", "instead", "than", "und", "oder",
    "et", "ou", "y", "o", "a", "mais", "pero", "als",
];
/// Words that mark a difference between two values, not one of them.
const DIFFERENCE: &[&str] = &[
    "more",
    "less",
    "lower",
    "higher",
    "saving",
    "savings",
    "subsidy",
    "discount",
    "reduction",
    "cut",
    "increase",
    "difference",
    "cheaper",
    "extra",
    "gap",
];

/// Whether `n` is the difference of two figures of the assignment in the same unit.
fn is_gap_between(task: &Text, given: &[Number], text: &Text, n: &Number) -> bool {
    const MAX_GIVEN: usize = 60;
    let unit = unit_of(text, n);
    let values: Vec<f64> = given
        .iter()
        .filter(|g| !g.label && g.percent == n.percent && unit_of(task, g) == unit)
        .take(MAX_GIVEN)
        .flat_map(|g| g.values().map(|(v, _)| v))
        .collect();
    values
        .iter()
        .any(|a| values.iter().any(|b| a > b && n.rounds(a - b)))
}

/// Whether the words next to a number say that it is a difference, as in `save $1.50 off-peak`
/// or `a $1.50 discount`.
/// `lower the fare to $1.50` states a value.
fn is_a_change(low: &[char], start: usize, end: usize) -> bool {
    const CHANGES: &[&str] = &[
        "save",
        "saves",
        "saved",
        "saving",
        "savings",
        "drop",
        "drops",
        "dropped",
        "falls",
        "fell",
        "extra",
        "additional",
        "difference",
        "discount",
        "reduction",
        "cut",
        "cuts",
        "gain",
        "gains",
        "ahorra",
        "ahorran",
        "ahorro",
        "diferencia",
        "descuento",
        "economise",
        "economisent",
        "economie",
        "reduction",
        "sparen",
        "spart",
        "ersparnis",
        "unterschied",
        "rabatt",
    ];
    let after: String = low[end.min(low.len())..]
        .iter()
        .take(40)
        .take_while(|c| !matches!(c, '.' | ';' | ',' | '\n'))
        .collect();
    let mut next = after.split_whitespace().take(4);
    if next.any(|w| DIFFERENCE.contains(&w)) {
        return true;
    }
    let before: String = low[start.saturating_sub(40)..start].iter().collect();
    let words: Vec<&str> = before
        .rsplit(['.', ';', ','])
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    let near = &words[words.len().saturating_sub(4)..];
    !matches!(near.last(), Some(&("to" | "at" | "a" | "auf" | "zu")))
        && near.iter().any(|w| CHANGES.contains(w))
}

/// The word right after a value, when it stands in the same clause.
fn named<'a>(text: &Text, nums: &'a [Number]) -> Vec<Named<'a>> {
    nums.iter()
        .enumerate()
        .filter_map(|(at, number)| {
            let unit = unit_of(text, number).filter(|_| !number.percent && !number.label)?;
            let low = &text.norm.low;
            let (_, mut end) = scale_after(text.norm, number.end);
            if word_after(low, end) == unit {
                end += low[end..].iter().take_while(|c| **c == ' ').count();
                end += unit.chars().count();
            }
            let clause: String = low[end.min(low.len())..]
                .iter()
                .take(60)
                .take_while(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\''))
                .collect();
            let words: Vec<&str> = clause.split_whitespace().collect();
            let stop = words
                .iter()
                .position(|w| BREAKS.contains(w))
                .unwrap_or(words.len());
            let words = &words[..stop];
            if words.iter().any(|w| DIFFERENCE.contains(w)) {
                return None;
            }
            if is_a_change(low, number.start, number.end) {
                return None;
            }
            let name = words
                .iter()
                .take(5)
                .find(|w| w.chars().count() >= 3 && !FILLERS.contains(w))?;
            Some(Named {
                number,
                at,
                unit,
                name: (*name).to_owned(),
            })
        })
        .collect()
}

/// Values that contradict a pair such as `$1.00 off-peak, $2.50 peak` in the assignment.
///
/// Both names have to stand in one sentence of the draft with the same unit. That also catches the
/// two values swapped, and it leaves alone a value that only shares a word with the assignment.
fn contradicted(
    assignment: &str,
    draft: &Draft,
    text: &Text,
    nums: &[Number],
) -> Vec<(Figure, usize)> {
    const MAX_PAIRS: usize = 40;
    let task = Norm::new(assignment);
    let task_nums = numbers(&task);
    let task_text = Text::new(assignment, &task, &task_nums);
    let given = named(&task_text, &task_nums);
    let mut pairs: Vec<(&Named, &Named)> = given
        .windows(2)
        .filter(|w| {
            let gap = &task.low[w[0].number.end..w[1].number.start];
            w[0].unit == w[1].unit
                && w[0].name != w[1].name
                && gap.len() <= 60
                && !gap.contains(&'\n')
        })
        .map(|w| (&w[0], &w[1]))
        .collect();
    pairs.truncate(MAX_PAIRS);
    // A name that stands for several values says nothing.
    pairs.retain(|(a, b)| {
        [a, b].iter().all(|x| {
            given
                .iter()
                .filter(|g| g.name == x.name && g.unit == x.unit)
                .all(|g| g.number.same_value(x.number))
        })
    });
    if pairs.is_empty() {
        return Vec::new();
    }
    let stated_here = named(text, nums);
    let mut out: Vec<(Figure, usize)> = Vec::new();
    for s in &draft.segments {
        let (from, to) = (draft.tokens[s.first].start, draft.tokens[s.last - 1].end);
        let here: Vec<&Named> = stated_here
            .iter()
            .filter(|n| n.number.start >= from && n.number.end <= to)
            .collect();
        for (a, b) in &pairs {
            let only = |g: &Named| {
                let mut same = here.iter().filter(|n| n.name == g.name && n.unit == g.unit);
                same.next().filter(|_| same.next().is_none())
            };
            let (Some(x), Some(y)) = (only(a), only(b)) else {
                continue;
            };
            for (mine, given) in [(x, a), (y, b)] {
                if mine.number.same_value(given.number)
                    || out.iter().any(|(_, at)| nums[*at].same_value(mine.number))
                {
                    continue;
                }
                out.push((
                    Figure {
                        label: label(text, mine.number),
                        excerpt: excerpt(draft, text, mine.number),
                        instead: Some(format!(
                            "{} for {}",
                            label(&task_text, given.number),
                            given.name
                        )),
                    },
                    mine.at,
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRIEF: &str = include_str!("../../examples/18-undergrad-economics-policy-brief-en.md");

    fn labels(assignment: &str, draft: &str) -> Vec<String> {
        trace_draft(assignment, &[], draft)
            .figures
            .into_iter()
            .map(|f| f.label)
            .collect()
    }

    #[test]
    fn a_price_that_contradicts_the_assignment_is_listed_with_the_right_one() {
        // The wrong fare is also 2.50 - 1.00, so a check for derivable numbers accepts it.
        let draft = "I recommend a subsidy, charging $2.50 during peak hours and $1.50 during off-peak hours, rather than free transit.";
        let trace = trace_draft(BRIEF, &[], draft);
        assert_eq!(trace.figures.len(), 1, "{:?}", trace.figures);
        assert_eq!(trace.figures[0].label, "$1.50");
        assert_eq!(
            trace.figures[0].instead.as_deref(),
            Some("$1.00 for off-peak")
        );
        assert!(trace.figures[0].excerpt.contains("during off-peak hours"));
        assert_eq!(trace.supports(draft), Some(false));
    }

    #[test]
    fn swapped_prices_are_listed_and_right_ones_are_not() {
        assert_eq!(
            labels(
                BRIEF,
                "The fare is $2.50 off-peak and $1.00 during peak hours."
            ),
            ["$2.50", "$1.00"]
        );
        // Calling a number a saving does not make it right.
        assert_eq!(labels(BRIEF, "Riders save $1.70 off-peak."), ["$1.70"]);
        assert_eq!(
            labels(
                BRIEF,
                "Keep $2.50 for peak rides and cut the fare to $1.50 for off-peak rides."
            ),
            ["$1.50"]
        );
        for right in [
            "The fare is $1.00 off-peak and $2.50 during peak hours.",
            "Riders pay $2.50 at peak times and save $1.50 off-peak.",
            "A rider pays $2.50 for peak trips, a $1.50 off-peak discount applies later.",
            "Lowering the fare from $2.50 to $1.00 costs $1.50 per ride.",
        ] {
            assert_eq!(labels(BRIEF, right), Vec::<String>::new(), "{right}");
        }
    }

    #[test]
    fn every_currency_is_treated_like_the_dollar() {
        let given = "Ana has \u{a3}40 and 40 \u{20ac}. A ticket costs \u{a3}12 or \u{a5}500.";
        for right in [
            "\u{a3}40 - \u{a3}10 = \u{a3}30 after a \u{a3}10 ticket of 10.",
            "\u{a3}12 \u{d7} 3 = \u{a3}36",
            "\u{a5}500 + \u{a5}500 = \u{a5}1000",
        ] {
            let t = trace_draft(given, &[], right);
            assert_eq!(t.equations_wrong, Vec::<String>::new(), "{right}");
            assert!(
                !t.figures.iter().any(|f| right.ends_with(&f.label)),
                "{right}: {:?}",
                t.figures
            );
        }
        for (wrong, shown) in [
            (
                "\u{a3}2 + \u{a3}7 = \u{a3}10",
                "\u{a3}2 + \u{a3}7 = \u{a3}10",
            ),
            ("$2 + $7 = $10", "$2 + $7 = $10"),
            (
                "\u{20ac}23 + \u{20ac}71 = \u{20ac}99",
                "\u{20ac}23 + \u{20ac}71 = \u{20ac}99",
            ),
            (
                "40 \u{20ac} - 10 \u{20ac} = 20 \u{20ac}",
                "40 \u{20ac} - 10 \u{20ac} = 20 \u{20ac}",
            ),
        ] {
            let t = trace_draft(given, &[], wrong);
            assert_eq!(t.equations_wrong.len(), 1, "{wrong}");
            let squeezed = t.equations_wrong[0]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(squeezed, shown);
        }
    }

    #[test]
    fn a_decade_is_a_date_and_a_total_of_a_word_problem_is_worked_out() {
        let task = "A class of 30 sells cakes at \u{a3}2 each and spends \u{a3}15 on flour. Each pupil sells 3 cakes.";
        let labels = |body: &str| -> Vec<String> {
            let t = trace_draft(task, &[], body);
            t.figures.into_iter().map(|f| f.label).collect()
        };
        let none = Vec::<String>::new();
        assert_eq!(labels("In the 1920s jazz moved north."), none);
        assert_eq!(labels("It took 1920 s to cool."), ["1920 s"]);
        assert_eq!(
            labels("The gross income was \u{a3}180. The profit is \u{a3}165."),
            none
        );
        assert_eq!(labels("The profit is 165 pounds (\u{a3}165)."), none);
        assert_eq!(
            labels("Hay el diez por ciento de todas."),
            ["diez por ciento"]
        );
        let garden = trace_draft(
            "Each of 8 beds gives 15 kg at $4 per kg.",
            &[],
            "That is 120 kg, not 130 kg.",
        );
        let garden: Vec<String> = garden.figures.into_iter().map(|f| f.label).collect();
        assert_eq!(garden, ["130 kg"]);
        let shop = "A shop buys 12 bikes at $150 each and sells them at $210 each.";
        let t = trace_draft(
            shop,
            &[],
            "Each bike earns $60. The profit is $720, not $735.",
        );
        let t: Vec<String> = t.figures.into_iter().map(|f| f.label).collect();
        assert_eq!(t, ["$735"]);
        assert_eq!(labels("The profit is \u{a3}172."), ["\u{a3}172"]);
    }

    #[test]
    fn only_measured_figures_are_listed() {
        let task = "Explain why cities build light rail.";
        assert_eq!(
            labels(
                task,
                "Ridership rose 23% and the line cost $19.4 million over 35 km."
            ),
            ["23%", "$19.4 million", "35 km"]
        );
        for fine in [
            "Staff watch patients 24 hours a day.",
            "\u{898b}\u{5b88}\u{308a}\u{306f}24\u{6642}\u{9593}\u{5fc5}\u{8981}\u{3060}\u{3002}",
            "There are 48 stations and 43 stops.",
            "The angles add up to 180\u{b0}, and g is 9.81 m/s\u{b2}.",
            "The 95% confidence interval is wide.",
            "The line opened in 1987.",
        ] {
            assert_eq!(labels(task, fine), Vec::<String>::new(), "{fine}");
        }
    }

    #[test]
    fn a_statement_is_supported_only_when_all_its_figures_are() {
        let draft = "Peak buses run at 94% capacity. Ridership rose 77%. The act passed in 1987.";
        let trace = trace_draft(BRIEF, &[], draft);
        assert_eq!(
            trace.supports("Peak buses run at 94% capacity."),
            Some(true)
        );
        assert_eq!(trace.supports("Ridership rose 77%."), Some(false));
        assert_eq!(trace.supports("The act passed in 1987."), Some(false));
        assert_eq!(trace.supports("Transit matters."), None);
    }
}
