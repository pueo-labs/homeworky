//! Draft measurements that a keyword list cannot satisfy.
//!
//! [`score_draft`] reports five separate things about one draft:
//!
//! - which planted facts from the assignment it holds, and how many only in copied text;
//! - which quantities appear in neither the assignment nor a cited source and cannot be worked out;
//! - which quotations really exist;
//! - which equations recompute;
//! - whether the word limit is met.
//!
//! The parts are never added up. None of them is a grade, and together they do not say whether an
//! essay is good. They say whether it used what it was given and got its numbers right.

mod text;
mod trace;
mod words;

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::helpers::{count_words, extract_length_bounds};
use crate::json::{self, JsonValue};
use crate::math::{MathDocument, recompute::recompute_formulas};
pub(crate) use text::is_cjk;
use text::{Equation, Norm, Number, close, equations, numbers, results, unit_after, written};
pub(crate) use trace::{Trace, trace_draft};

/// Schema label of [`QualityReport::to_json`].
pub const QUALITY_SCHEMA: &str = "homeworky.draft-quality.v1";

/// Consecutive tokens that count as copied from the assignment, for spaced and unspaced scripts.
const COPY_RUN: [usize; 2] = [6, 10];
/// Longest sentence accepted as prose. A word list has no sentence breaks and runs far past this.
const MAX_SENTENCE: [usize; 2] = [80, 200];
/// Tokens a sentence needs before it counts as stating a fact.
const MIN_SENTENCE: [usize; 2] = [6, 12];
/// Most numbers of one draft that are traced. Comparing them all takes quadratic time.
const MAX_NUMBERS: usize = 2_000;
/// Most numbers of the assignment and sources they are compared with.
const MAX_KNOWN: usize = 5_000;
/// Tokens searched on each side of an answer for the words that say what it answers.
const ANSWER_WINDOW: usize = 40;
/// Shortest quotation checked, in words or unspaced characters. Shorter ones are usually terms.
const MIN_QUOTE: [usize; 2] = [5, 15];
const MAX_LISTED: usize = 20;

/// How a planted fact has to appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactKind {
    /// Stated in the assignment. It counts when a sentence of the draft states it.
    Given,
    /// Has to be worked out or chosen. It counts anywhere near the words it answers.
    Answer,
    /// Letter of the right option in a multiple choice question.
    Choice,
}

/// One fact planted in an assignment, written down before any draft was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlantedFact {
    /// How it has to appear.
    pub kind: FactKind,
    /// Accepted values. A number matches in any notation; a trailing `*` accepts other endings.
    pub any: Vec<String>,
    /// Words of which at least one must be close by. Empty when the value speaks for itself.
    pub near: Vec<String>,
}

/// Facts planted in one of the bundled example assignments, by its two-digit number.
///
/// # Errors
///
/// Returns a message when the bundled list is malformed or has no entry for `example`.
pub fn example_facts(example: &str) -> Result<Vec<PlantedFact>, String> {
    let root = json::parse(include_str!("../examples/facts.json")).map_err(|e| e.to_string())?;
    let rows = root
        .get("examples")
        .and_then(|e| e.get_array(example))
        .ok_or_else(|| format!("no fact list for example '{example}'"))?;
    parse_facts(rows)
}

/// Reads fact rows such as `{"kind":"given","any":["34%"],"near":["fewer"]}`.
///
/// # Errors
///
/// Returns a message naming the first malformed row.
pub fn parse_facts(rows: &[JsonValue]) -> Result<Vec<PlantedFact>, String> {
    let list = |row: &JsonValue, key: &str| -> Vec<String> {
        row.get_array(key)
            .unwrap_or(&[])
            .iter()
            .filter_map(JsonValue::as_str)
            .map(str::to_owned)
            .collect()
    };
    rows.iter()
        .enumerate()
        .map(|(n, row)| {
            let kind = match row.get_str("kind") {
                Some("given") => FactKind::Given,
                Some("answer") => FactKind::Answer,
                Some("choice") => FactKind::Choice,
                _ => return Err(format!("fact {}: unknown kind", n + 1)),
            };
            let any = list(row, "any");
            if any.is_empty() {
                return Err(format!("fact {}: no accepted value", n + 1));
            }
            Ok(PlantedFact {
                kind,
                any,
                near: list(row, "near"),
            })
        })
        .collect()
}

/// Separate measurements of one draft. See the module documentation for what they do not show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QualityReport {
    /// Planted facts the draft states anywhere, in its own words or not.
    pub facts_present: usize,
    /// Those of them that stand only in text copied from the assignment, quoted or not.
    pub facts_copied: usize,
    /// Planted facts looked for. Zero when the assignment has no list.
    pub facts_total: usize,
    /// First accepted value of every fact that is not there.
    pub facts_missing: Vec<String>,
    /// Different quantities looked at. Bare whole numbers up to 10 are left out.
    pub quantities: usize,
    /// Quantities worked out from given ones, with the calculation where it is not in the draft.
    pub derived: Vec<String>,
    /// Quantities found in neither the assignment nor a cited source, and not worked out from them.
    pub unsupported: Vec<String>,
    /// Numbers beyond the first 2,000, which are not traced.
    pub numbers_skipped: usize,
    /// Years not in the assignment. Often correct general knowledge, so they are listed apart.
    pub outside_years: Vec<String>,
    /// Quotations found word for word in the assignment or a cited source.
    pub quotes_found: usize,
    /// Quotations found in neither.
    pub quotes_missing: Vec<String>,
    /// Equations that could be recomputed.
    pub equations: usize,
    /// Equations whose two sides disagree beyond rounding.
    pub equations_wrong: Vec<String>,
    /// Words in the draft body, without the name and date header.
    pub words: usize,
    /// Characters without spaces, the usual length measure for Japanese and Chinese.
    pub characters: usize,
    /// Fewest words allowed for the whole draft.
    pub words_min: Option<u64>,
    /// Most words allowed for the whole draft.
    pub words_max: Option<u64>,
    /// Percent of the draft that repeats the assignment's wording outside quotation marks.
    pub copied_pct: u8,
    /// The draft is the assignment's vocabulary out of order, so no fact counts as used.
    pub word_list: bool,
}

impl QualityReport {
    /// Whether the word limit is met. `None` when the assignment sets none.
    #[must_use]
    pub fn within_limit(&self) -> Option<bool> {
        let words = self.words as u64;
        (self.words_min.is_some() || self.words_max.is_some()).then(|| {
            self.words_min.is_none_or(|m| words >= m) && self.words_max.is_none_or(|m| words <= m)
        })
    }

    /// Planted facts stated in the draft's own words.
    #[must_use]
    pub fn facts_own(&self) -> usize {
        self.facts_present.saturating_sub(self.facts_copied)
    }

    /// Serializes every component. There is deliberately no combined score.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let count = |n: usize| JsonValue::u64(n as u64);
        let list = |v: &[String]| JsonValue::Array(v.iter().map(JsonValue::string).collect());
        let limit = |v: Option<u64>| v.map_or(JsonValue::Null, JsonValue::u64);
        let object = |fields: Vec<(&str, JsonValue)>| {
            JsonValue::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
        };
        object(vec![
            ("schema", JsonValue::string(QUALITY_SCHEMA)),
            (
                "facts",
                object(vec![
                    ("present", count(self.facts_present)),
                    ("only_copied", count(self.facts_copied)),
                    ("total", count(self.facts_total)),
                    ("missing", list(&self.facts_missing)),
                ]),
            ),
            (
                "quantities",
                object(vec![
                    ("checked", count(self.quantities)),
                    ("derived", list(&self.derived)),
                    ("unsupported", list(&self.unsupported)),
                    ("outside_years", list(&self.outside_years)),
                    ("skipped", count(self.numbers_skipped)),
                ]),
            ),
            (
                "quotations",
                object(vec![
                    ("found", count(self.quotes_found)),
                    ("not_found", list(&self.quotes_missing)),
                ]),
            ),
            (
                "arithmetic",
                object(vec![
                    ("checked", count(self.equations)),
                    ("wrong", list(&self.equations_wrong)),
                ]),
            ),
            (
                "length",
                object(vec![
                    ("words", count(self.words)),
                    ("characters", count(self.characters)),
                    ("min", limit(self.words_min)),
                    ("max", limit(self.words_max)),
                    (
                        "within_limit",
                        self.within_limit().map_or(JsonValue::Null, JsonValue::Bool),
                    ),
                ]),
            ),
            ("copied_pct", JsonValue::u64(u64::from(self.copied_pct))),
            ("word_list", JsonValue::Bool(self.word_list)),
        ])
    }

    /// Plain-text report for the terminal.
    #[must_use]
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let listed = |v: &[String]| {
            if v.is_empty() {
                String::new()
            } else {
                format!(": {}", v.join("; "))
            }
        };
        if self.facts_total == 0 {
            out.push_str("Assignment facts present: no fact list for this assignment\n");
        } else {
            let _ = writeln!(
                out,
                "Assignment facts present: {} of {}",
                self.facts_present, self.facts_total
            );
            if self.facts_copied > 0 {
                let _ = writeln!(
                    out,
                    "  only in text copied from the assignment: {}",
                    self.facts_copied
                );
            }
            if !self.facts_missing.is_empty() {
                let _ = writeln!(out, "  not found{}", listed(&self.facts_missing));
            }
        }
        let _ = writeln!(
            out,
            "Quantities: {} checked, {} worked out, {} not supported{}",
            self.quantities,
            self.derived.len(),
            self.unsupported.len(),
            listed(&self.unsupported)
        );
        if self.numbers_skipped > 0 {
            let _ = writeln!(
                out,
                "  {} more numbers were not checked: the draft holds too many",
                self.numbers_skipped
            );
        }
        if !self.outside_years.is_empty() {
            let _ = writeln!(
                out,
                "  years not in the assignment{}",
                listed(&self.outside_years)
            );
        }
        let _ = writeln!(
            out,
            "Quotations: {} found in the sources, {} not found{}",
            self.quotes_found,
            self.quotes_missing.len(),
            listed(&self.quotes_missing)
        );
        let _ = writeln!(
            out,
            "Arithmetic: {} recomputed, {} wrong{}",
            self.equations,
            self.equations_wrong.len(),
            listed(&self.equations_wrong)
        );
        if self.word_list {
            out.push_str("This is a list of the assignment's own words, not an answer.\n");
        }
        let limit = match (self.words_min, self.words_max) {
            (None, None) => "no limit set".to_owned(),
            (min, max) => format!(
                "limit {} to {}, {}",
                min.map_or_else(|| "0".into(), |m| m.to_string()),
                max.map_or_else(|| "any".into(), |m| m.to_string()),
                if self.within_limit() == Some(true) {
                    "met"
                } else {
                    "not met"
                }
            ),
        };
        let _ = writeln!(out, "Length: {} words ({limit})", self.words);
        let _ = writeln!(
            out,
            "Copied from the assignment: {}% outside quotation marks",
            self.copied_pct
        );
        out.push_str("These are separate measurements, not a grade.\n");
        out
    }
}

struct Token {
    start: usize,
    end: usize,
    cjk: bool,
    copied: bool,
}

/// A sentence or line, as a token range.
struct Segment {
    first: usize,
    last: usize,
}

struct Draft {
    norm: Norm,
    tokens: Vec<Token>,
    segments: Vec<Segment>,
    numbers: Vec<Number>,
}

fn tokenize(norm: &Norm) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < norm.low.len() {
        let (start, c) = (i, norm.low[i]);
        i += 1;
        if !c.is_alphanumeric() {
            continue;
        }
        let cjk = is_cjk(c);
        if !cjk {
            while norm.low.get(i).is_some_and(|d| {
                d.is_alphanumeric() && !is_cjk(*d)
                    || matches!(d, '.' | ',')
                        && norm.low[i - 1].is_ascii_digit()
                        && norm.low.get(i + 1).is_some_and(char::is_ascii_digit)
            }) {
                i += 1;
            }
        }
        out.push(Token {
            start,
            end: i,
            cjk,
            copied: false,
        });
    }
    out
}

/// Every run of [`COPY_RUN`] tokens, joined so that spacing and punctuation do not matter.
fn runs(norm: &Norm, tokens: &[Token]) -> HashSet<String> {
    COPY_RUN
        .iter()
        .flat_map(|n| tokens.windows(*n).map(|w| run_key(norm, w)))
        .collect()
}

fn run_key(norm: &Norm, window: &[Token]) -> String {
    let mut key = String::new();
    for t in window {
        key.extend(&norm.low[t.start..t.end]);
        key.push(' ');
    }
    key
}

fn segment(norm: &Norm, tokens: &[Token]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut first = 0;
    for k in 1..=tokens.len() {
        let ends = k == tokens.len() || {
            let gap = &norm.low[tokens[k - 1].end..tokens[k].start];
            gap.iter().enumerate().any(|(i, c)| match c {
                '\n' | '\u{3002}' => true,
                '.' | '!' | '?' => {
                    gap.get(i + 1).is_none_or(|n| !n.is_alphanumeric()) && gap.len() > 1
                }
                _ => false,
            })
        };
        if ends {
            out.push(Segment { first, last: k });
            first = k;
        }
    }
    out.retain(|s| s.last > s.first);
    out
}

impl Draft {
    fn new(draft: &str, known: &HashSet<String>) -> Self {
        let norm = Norm::new(draft);
        let mut tokens = tokenize(&norm);
        for n in COPY_RUN {
            for at in 0..(tokens.len() + 1).saturating_sub(n) {
                if known.contains(&run_key(&norm, &tokens[at..at + n])) {
                    tokens[at..at + n].iter_mut().for_each(|t| t.copied = true);
                }
            }
        }
        let segments = segment(&norm, &tokens);
        let numbers = numbers(&norm);
        Self {
            norm,
            tokens,
            segments,
            numbers,
        }
    }

    /// Index into the spaced and unspaced limits above.
    fn script(tokens: &[Token]) -> usize {
        usize::from(tokens.iter().filter(|t| t.cjk).count() * 2 > tokens.len())
    }

    fn token_at(&self, at: usize) -> usize {
        self.tokens.partition_point(|t| t.end <= at)
    }

    fn segment_at(&self, token: usize) -> Option<&Segment> {
        self.segments
            .get(self.segments.partition_point(|s| s.last <= token))
    }

    fn says(&self, first: usize, last: usize, terms: &[String]) -> bool {
        let (Some(a), Some(b)) = (
            self.tokens.get(first),
            last.checked_sub(1).and_then(|l| self.tokens.get(l)),
        ) else {
            return terms.is_empty();
        };
        // Include the punctuation just before and after, for terms such as `/hour`.
        let (from, to) = (
            a.start.saturating_sub(1),
            (b.end + 1).min(self.norm.low.len()),
        );
        let passage: String = self.norm.low[from..to]
            .iter()
            .filter(|c| **c != ' ')
            .collect();
        terms.is_empty()
            || terms.iter().any(|t| {
                let term: String = Norm::new(t).low.iter().filter(|c| **c != ' ').collect();
                passage.contains(&term)
            })
    }

    /// Whether the draft states `fact`, and if so whether in its own words.
    fn states(&self, fact: &PlantedFact) -> Option<bool> {
        fact.any
            .iter()
            .flat_map(|value| self.places(value, fact.kind))
            .filter_map(|(start, end)| {
                {
                    let (token, token_end) = (self.token_at(start), self.token_at(end - 1) + 1);
                    let seg = self.segment_at(token)?;
                    let inside = &self.tokens[seg.first..seg.last];
                    let script = Self::script(inside);
                    if inside.len() > MAX_SENTENCE[script] {
                        return None;
                    }
                    if fact.kind == FactKind::Given {
                        // A lead-in such as `I think that` does not make a copied sentence new.
                        let copied = inside.iter().filter(|t| t.copied).count();
                        return (inside.len() >= MIN_SENTENCE[script]
                            && self.says(seg.first, seg.last, &fact.near))
                        .then_some(copied * 2 <= inside.len());
                    }
                    let value_tokens = &self.tokens[token..token_end.min(self.tokens.len())];
                    let answers = (fact.kind == FactKind::Choice
                        || value_tokens.iter().any(|t| !t.copied))
                        && self.says(
                            token.saturating_sub(ANSWER_WINDOW),
                            (token + ANSWER_WINDOW).min(self.tokens.len()),
                            &fact.near,
                        );
                    answers.then_some(true)
                }
            })
            .max()
    }

    /// Character ranges where `value` is written, in any number notation.
    fn places(&self, value: &str, kind: FactKind) -> Vec<(usize, usize)> {
        if kind == FactKind::Choice {
            return self.chosen(value);
        }
        let wanted = Norm::new(value);
        if let [n] = numbers(&wanted).as_slice()
            && wanted.low[..n.start].iter().all(|c| matches!(c, '-' | '+'))
            && !wanted.low[n.end..]
                .iter()
                .any(|c| c.is_alphabetic() && n.scale <= 1.0)
        {
            return self
                .numbers
                .iter()
                .filter(|m| {
                    m.same_value(n)
                        && (!n.percent || m.percent)
                        && (!n.negative || self.norm.low.get(m.start.wrapping_sub(1)) == Some(&'-'))
                        && !m.label
                })
                .map(|m| (m.start, m.end))
                .collect();
        }
        let open_end = value.ends_with('*');
        let pattern: Vec<char> = wanted
            .low
            .iter()
            .copied()
            .filter(|c| *c != ' ' && !(open_end && *c == '*'))
            .collect();
        find_loose(&self.norm.low, &pattern, open_end)
    }

    /// Standalone uses of an option letter, outside lines that repeat the list of options.
    fn chosen(&self, letter: &str) -> Vec<(usize, usize)> {
        let Some(wanted) = letter.chars().next() else {
            return Vec::new();
        };
        let text = &self.norm.cased;
        self.tokens
            .iter()
            .filter(|t| t.end - t.start == 1 && text[t.start] == wanted)
            // `カップB` and `モデルB` are names.
            .filter(|t| t.start == 0 || !matches!(text[t.start - 1], '\u{30a0}'..='\u{30ff}'))
            .filter(|t| !self.in_option_list(t.start))
            .map(|t| (t.start, t.end))
            .collect()
    }

    fn in_option_list(&self, at: usize) -> bool {
        let line = |at: usize| {
            let text = &self.norm.low;
            let start = text[..at]
                .iter()
                .rposition(|c| *c == '\n')
                .map_or(0, |p| p + 1);
            let end = text[at..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(text.len(), |p| at + p);
            (start, end)
        };
        let option = |(start, end): (usize, usize)| {
            let text: String = self.norm.cased[start..end].iter().collect();
            let text = text.trim_start_matches([' ', '-', '(', '\u{00d7}']);
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c @ 'A'..='E'), Some(')' | '.' | ':')) => Some(c),
                _ => None,
            }
        };
        let here = line(at);
        if option(here).is_none() {
            return false;
        }
        let mut letters = HashSet::from([option(here)]);
        let (mut up, mut down) = (here.0, here.1);
        while up > 0 {
            let l = line(up - 1);
            let Some(c) = option(l) else { break };
            letters.insert(Some(c));
            up = l.0;
        }
        while down < self.norm.low.len() {
            let l = line(down + 1);
            let Some(c) = option(l) else { break };
            letters.insert(Some(c));
            down = l.1;
        }
        let (first, last) = (self.token_at(here.0), self.token_at(here.1));
        let added = self.tokens[first..last.min(self.tokens.len())]
            .iter()
            .filter(|t| !t.copied)
            .count();
        letters.len() >= 3 && added < 8
    }
}

/// Finds `pattern` while ignoring spaces, with a word boundary at the start and, unless
/// `open_end`, at the end.
fn find_loose(text: &[char], pattern: &[char], open_end: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let Some(first) = pattern.first() else {
        return out;
    };
    let wordy = |c: &char| c.is_alphanumeric() && !is_cjk(*c);
    for start in 0..text.len() {
        if text[start] != *first || wordy(first) && start > 0 && wordy(&text[start - 1]) {
            continue;
        }
        let (mut i, mut k) = (start, 0);
        while k < pattern.len() && i < text.len() {
            if text[i] == pattern[k] {
                k += 1;
            } else if text[i] != ' ' {
                break;
            }
            i += 1;
        }
        if k == pattern.len()
            && (open_end || !pattern.last().is_some_and(wordy) || !text.get(i).is_some_and(wordy))
        {
            out.push((start, i));
        }
    }
    out
}

/// The assignment without its rubric table: a criterion's weight supports nothing in a draft.
fn without_rubric(assignment: &str) -> String {
    let mut in_rubric = false;
    assignment
        .lines()
        .filter(|line| {
            let row = line.trim_start().starts_with('|');
            let lower = line.to_lowercase();
            in_rubric =
                row && (in_rubric || lower.contains("criterion") && lower.contains("weight"));
            !in_rubric
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const HEADER_LABELS: &[&str] = &["name:", "course:", "date:", "level:", "title:"];

/// The draft without the name and date header and the closing review notice that delivery adds.
fn body_of(draft: &str) -> String {
    let mut lines: Vec<&str> = draft
        .lines()
        .filter(|l| {
            let plain = l.trim_start_matches(['*', '#', ' ']).to_lowercase();
            !HEADER_LABELS.iter().any(|h| plain.starts_with(h))
                && !l.starts_with("_Draft to consider")
                && !l.starts_with(crate::finish::NOTE_START)
        })
        .collect();
    while lines
        .last()
        .is_some_and(|l| l.trim().is_empty() || l.trim() == "---")
    {
        lines.pop();
    }
    lines.join("\n")
}

/// Measures `draft` against its assignment.
///
/// `sources` holds the text of the sources the draft cites, apart from the assignment itself.
#[must_use]
pub fn score_draft(
    assignment: &str,
    facts: &[PlantedFact],
    sources: &[String],
    draft: &str,
) -> QualityReport {
    let task = Norm::new(assignment);
    let known = runs(&task, &tokenize(&task));
    let body = body_of(draft);
    let parsed = Draft::new(&body, &known);
    let mut report = QualityReport {
        facts_total: facts.len(),
        ..QualityReport::default()
    };
    report.word_list = is_word_list(&task, &parsed);
    for fact in facts {
        match parsed.states(fact).filter(|_| !report.word_list) {
            Some(own) => {
                report.facts_present += 1;
                report.facts_copied += usize::from(!own);
            }
            None => report
                .facts_missing
                .push(fact.any[0].trim_end_matches('*').to_owned()),
        }
    }
    check_numbers(assignment, sources, &body, &parsed, &mut report);
    check_quotes(assignment, sources, &body, &mut report);

    let bounds = extract_length_bounds(assignment);
    report.words_min = bounds.word_min;
    report.words_max = bounds.word_max;
    report.words = count_words(&body);
    report.characters = crate::helpers::count_chars_no_space(&body);
    let share = |part: usize| {
        u8::try_from((part * 100).checked_div(parsed.tokens.len()).unwrap_or(0)).unwrap_or(100)
    };
    let quoted: usize = quotations(&body)
        .iter()
        .map(|q| tokenize(&Norm::new(q)).len())
        .sum();
    let copied = parsed.tokens.iter().filter(|t| t.copied).count();
    report.copied_pct = share(copied.saturating_sub(quoted));
    report
}

/// Whether the draft holds the assignment's vocabulary but almost none of its word order, and next
/// to nothing of its own. Real answers add words, keep phrases, or repeat only a small part.
fn is_word_list(task: &Norm, draft: &Draft) -> bool {
    let task_tokens = tokenize(task);
    let pairs = |norm: &Norm, tokens: &[Token]| -> Vec<String> {
        tokens.windows(2).map(|w| run_key(norm, w)).collect()
    };
    let words = |norm: &Norm, tokens: &[Token]| -> HashSet<String> {
        tokens.chunks(1).map(|w| run_key(norm, w)).collect()
    };
    let (known, used) = (words(task, &task_tokens), words(&draft.norm, &draft.tokens));
    let shared = used.intersection(&known).count();
    let known_pairs: HashSet<String> = pairs(task, &task_tokens).into_iter().collect();
    let draft_pairs = pairs(&draft.norm, &draft.tokens);
    let kept = draft_pairs
        .iter()
        .filter(|p| known_pairs.contains(*p))
        .count();
    shared * 100 >= used.len() * 85
        && shared * 2 >= known.len()
        && kept * 100 <= draft_pairs.len() * 40
}

/// Where a power of ten after `n` ends, or the end of `n` when it has none.
fn scale_end(text: &Norm, n: &Number) -> usize {
    let (_, end) = text::scale_after(text, n.end);
    let has_power = text.low[n.end..end].iter().any(char::is_ascii_digit);
    if has_power && n.scaled() { end } else { n.end }
}

fn number_label(draft: &Draft, n: &Number) -> String {
    let text = &draft.norm;
    let mut end = scale_end(text, n);
    if n.scale > 1.0 && end == n.end || n.percent {
        while text.cased.get(end) == Some(&' ') {
            end += 1;
        }
        end += text.cased[end.min(text.cased.len())..]
            .iter()
            .take(12)
            .take_while(|c| **c == '%' || c.is_alphabetic())
            .count();
    }
    text.slice(n.start, end)
}

/// Whether the text has `n`. A percentage needs a percentage, unless it stands in a table whose
/// header carries the unit.
fn stated(n: &Number, pool: &[(Number, bool)]) -> bool {
    pool.iter()
        .any(|(m, in_table)| n.same_value(m) && (!n.percent || m.percent || *in_table))
}

fn number_pool(text: &str) -> Vec<(Number, bool)> {
    let norm = Norm::new(text);
    numbers(&norm)
        .into_iter()
        .map(|n| {
            let line = norm.low[..n.start]
                .iter()
                .rposition(|c| *c == '\n')
                .map_or(0, |p| p + 1);
            let in_table = norm.low[line..n.start].iter().find(|c| **c != ' ') == Some(&'|');
            (n, in_table)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Support {
    /// Small whole number, label or round 100: not looked at.
    Ignored,
    Given,
    Derived,
    Unknown,
}

/// Whether `n` is a plain whole number up to `max`.
fn whole_to(n: &Number, max: f64) -> bool {
    n.values().any(|(v, d)| d == 0 && v <= max) && !n.scaled()
}

/// What supports each number before any of them are worked out from others, and how it was reached.
fn first_support(
    assignment: &str,
    nums: &[Number],
    pool: &[(Number, bool)],
) -> (Vec<Support>, Vec<Option<String>>) {
    // Results of the sums that the assignment writes out or sets up in a table.
    let given = without_rubric(assignment);
    let norm = Norm::new(&given);
    let mut known = results(&norm, &written(&numbers(&norm)));
    known.extend(table_results(&given));
    let mut how: Vec<Option<String>> = vec![None; nums.len()];
    let support = nums
        .iter()
        .zip(&mut how)
        .map(|(n, how)| {
            if n.label
                || whole_to(n, 10.0) && !n.percent
                || n.values().any(|(v, _)| v == 0.0 || close(v, 100.0))
            {
                Support::Ignored
            } else if stated(n, pool) {
                Support::Given
            } else if let Some((_, steps)) = known.iter().find(|(v, _)| !n.percent && n.rounds(*v))
            {
                *how = Some(steps.clone());
                Support::Derived
            } else {
                Support::Unknown
            }
        })
        .collect();

    (support, how)
}

/// What supports each number of a draft, and the equations the draft writes out.
struct Supports {
    support: Vec<Support>,
    how: Vec<Option<String>>,
    equations: Vec<Equation>,
    /// Formulas that only the formula check found wrong.
    flagged: Vec<String>,
}

fn find_support(assignment: &str, sources: &[String], body: &str, draft: &Draft) -> Supports {
    let mut pool = number_pool(&without_rubric(assignment));
    for s in sources {
        pool.extend(number_pool(s));
    }
    pool.truncate(MAX_KNOWN);
    let nums = &draft.numbers[..draft.numbers.len().min(MAX_NUMBERS)];
    let (mut support, mut how) = first_support(assignment, nums, &pool);
    let (eqs, flagged) = settled_equations(body, &draft.norm, &written(nums));
    let within = |range: (usize, usize)| {
        let first = nums.partition_point(|n| n.start < range.0);
        first..nums.partition_point(|n| n.start < range.1)
    };
    // A result is supported once everything it was worked out from is.
    // Found once: looking for them from every number takes quadratic time.
    let breaks: Vec<usize> = (1..draft.norm.low.len())
        .filter(|i| draft.norm.low[i - 1] == '\n' && draft.norm.low[*i] == '\n')
        .map(|i| i - 1)
        .collect();
    // With enough steps any figure can be reached, so only two may lack a written equation.
    let mut silent_steps = 2;
    for _ in 0..10 {
        let before = support.clone();
        for e in eqs.iter().filter(|e| e.holds) {
            for (from, to) in [(e.left, e.right), (e.right, e.left)] {
                if within(from).all(|k| support[k] != Support::Unknown) {
                    for k in within(to).filter(|k| before[*k] == Support::Unknown) {
                        support[k] = Support::Derived;
                    }
                }
            }
        }
        if support == before && silent_steps > 0 {
            silent_steps -= 1;
            for k in 0..nums.len() {
                if support[k] == Support::Unknown
                    && let Some(steps) = worked_out(draft, nums, &before, &pool, &breaks, k)
                {
                    support[k] = Support::Derived;
                    how[k] = Some(steps);
                }
            }
        }
        // The same value written again needs no second derivation.
        for k in 0..nums.len() {
            if support[k] == Support::Unknown
                && (0..nums.len())
                    .any(|j| support[j] == Support::Derived && nums[k].same_value(&nums[j]))
            {
                support[k] = Support::Derived;
            }
        }
        if support == before {
            break;
        }
    }
    Supports {
        support,
        how,
        equations: eqs,
        flagged,
    }
}

fn check_numbers(
    assignment: &str,
    sources: &[String],
    body: &str,
    draft: &Draft,
    report: &mut QualityReport,
) {
    let nums = &draft.numbers[..draft.numbers.len().min(MAX_NUMBERS)];
    report.numbers_skipped = draft.numbers.len() - nums.len();
    let Supports {
        support,
        how,
        equations: eqs,
        flagged,
    } = find_support(assignment, sources, body, draft);
    report.equations = eqs.len() + flagged.len();
    for e in eqs.iter().filter(|e| !e.holds).take(MAX_LISTED) {
        let line = draft.norm.slice(e.left.0, e.right.1);
        report.equations_wrong.push(line.trim().to_owned());
    }
    let room = MAX_LISTED.saturating_sub(report.equations_wrong.len());
    report
        .equations_wrong
        .extend(flagged.into_iter().take(room));

    let mut seen: Vec<&Number> = Vec::new();
    for (k, n) in nums.iter().enumerate() {
        if support[k] == Support::Ignored
            || seen
                .iter()
                .any(|m| m.same_value(n) && m.percent == n.percent)
        {
            continue;
        }
        seen.push(n);
        report.quantities += 1;
        let label = number_label(draft, n);
        match support[k] {
            Support::Derived => report.derived.push(match &how[k] {
                Some(steps) => format!("{label} = {steps}"),
                None => label,
            }),
            Support::Unknown
                if !n.percent && whole_to(n, 2100.0) && n.values().any(|(v, _)| v >= 1000.0) =>
            {
                report.outside_years.push(label);
            }
            Support::Unknown => report.unsupported.push(label),
            _ => {}
        }
    }
}

/// Sums and averages of the number columns in Markdown tables: of a whole column, and of the rows
/// that share a word in another column.
fn table_results(text: &str) -> Vec<(f64, String)> {
    const MAX_ROWS: usize = 200;
    const MAX_COLUMNS: usize = 10;
    let mut out = Vec::new();
    let mut table: Vec<Vec<&str>> = Vec::new();
    for line in text.lines().chain([""]) {
        let line = line.trim();
        if line.starts_with('|') {
            if table.len() < MAX_ROWS {
                table.push(
                    line.trim_matches('|')
                        .split('|')
                        .map(str::trim)
                        .take(MAX_COLUMNS)
                        .collect(),
                );
            }
            continue;
        }
        column_results(&table, &mut out);
        table.clear();
    }
    out.truncate(MAX_NUMBERS);
    out
}

fn column_results(table: &[Vec<&str>], out: &mut Vec<(f64, String)>) {
    let value = |row: &[&str], c: usize| -> Option<f64> {
        let norm = Norm::new(row.get(c)?);
        match numbers(&norm).as_slice() {
            [n] if !norm.low.iter().any(|c| c.is_alphabetic()) => n.values().next().map(|v| v.0),
            _ => None,
        }
    };
    let columns = table.iter().map(Vec::len).max().unwrap_or(0);
    for c in 0..columns {
        let rows: Vec<(&Vec<&str>, f64)> = table
            .iter()
            .filter_map(|r| value(r, c).map(|v| (r, v)))
            .collect();
        // A column that only counts the rows has no meaningful sum.
        if rows.len() < 2 || rows.windows(2).all(|w| close(w[1].1 - w[0].1, 1.0)) {
            continue;
        }
        let mut add = |values: &[f64]| {
            if let Ok(count) = u32::try_from(values.len())
                && count >= 2
            {
                let sum: f64 = values.iter().sum();
                let terms: Vec<String> = values.iter().take(8).map(f64::to_string).collect();
                let more = if count > 8 { " + ..." } else { "" };
                let terms = format!("{}{more}", terms.join(" + "));
                out.push((sum, terms.clone()));
                out.push((sum / f64::from(count), format!("({terms}) / {count}")));
            }
        };
        let all: Vec<f64> = rows.iter().map(|(_, v)| *v).collect();
        add(&all);
        for other in (0..columns).filter(|o| *o != c) {
            let mut names: Vec<&str> = rows
                .iter()
                .filter_map(|(r, _)| r.get(other).copied())
                .filter(|name| name.chars().any(char::is_alphabetic))
                .collect();
            names.sort_unstable();
            names.dedup();
            if names.len() * 2 > rows.len() {
                continue;
            }
            for name in names {
                let same: Vec<f64> = rows
                    .iter()
                    .filter(|(r, _)| r.get(other) == Some(&name))
                    .map(|(_, v)| *v)
                    .collect();
                add(&same);
            }
        }
    }
}

/// How far back a calculation may reach past its own paragraph, in characters. Worked solutions
/// put each step in a paragraph of its own. Essay paragraphs are longer than this.
const STEP_REACH: usize = 300;

/// Looks for one calculation on two supported numbers near number `k` that gives it.
fn worked_out(
    draft: &Draft,
    nums: &[Number],
    support: &[Support],
    pool: &[(Number, bool)],
    breaks: &[usize],
    k: usize,
) -> Option<String> {
    let target = &nums[k];
    let text = &draft.norm.low;
    // First paragraph break at or after a place, and the last one before it.
    let after = breaks.partition_point(|at| *at < target.end);
    let before = breaks.partition_point(|at| *at + 2 <= target.start);
    let own = before.checked_sub(1).map_or(0, |k| breaks[k] + 2);
    let reach = target.start.saturating_sub(STEP_REACH);
    let from = breaks[breaks.partition_point(|at| *at < reach)..]
        .first()
        .filter(|at| **at < own)
        .map_or(own, |at| at + 2);
    let to = breaks.get(after).copied().unwrap_or(text.len());
    let usable: Vec<&Number> = nums
        .iter()
        .enumerate()
        .filter(|(j, n)| {
            *j != k
                && n.start >= from
                && n.end <= to
                && !n.label
                && match support[*j] {
                    Support::Given | Support::Derived => true,
                    Support::Ignored => stated(n, pool),
                    Support::Unknown => false,
                }
        })
        .map(|(_, n)| n)
        .take(24)
        .collect();
    let fits = |value: f64| target.rounds(value);
    // A fraction written out, such as the 1/4 before 25%.
    for (j, pair) in nums.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        let between = text[a.end..b.start]
            .iter()
            .filter(|c| !matches!(c, ' ' | '(' | ')'));
        if a.start >= from
            && b.end <= to
            && between.eq(['/'].iter())
            && support[j] != Support::Unknown
            && support[j + 1] != Support::Unknown
            && let (Some((x, _)), Some((y, _))) = (a.values().next(), b.values().next())
            && y != 0.0
            && fits(x / y * if target.percent { 100.0 } else { 1.0 })
        {
            return Some(format!("{x} / {y}"));
        }
    }
    let unit = unit_after(text, scale_end(&draft.norm, target));
    for a in &usable {
        let (x, _) = a.values().next()?;
        // `35.6 km/h` from `9.9 m/s`.
        if let (Some(to), Some(from)) = (unit, unit_after(text, scale_end(&draft.norm, a)))
            && to.0 == from.0
            && !close(to.1, from.1)
            && fits(x * from.1 / to.1)
        {
            return Some(format!("{x} in another unit"));
        }
        if target.percent && a.percent && fits(100.0 - x) {
            return Some(format!("100 - {x}"));
        }
        for b in &usable {
            let (y, _) = b.values().next()?;
            if std::ptr::eq(*a, *b) {
                continue;
            }
            let same_unit = a.percent == b.percent;
            let options = [
                (same_unit && a.percent == target.percent, x - y, "-"),
                (same_unit && a.percent == target.percent, x + y, "+"),
                (!target.percent && same_unit && y != 0.0, x / y, "/"),
                (!target.percent && !same_unit, x * y / 100.0, "x"),
                (
                    target.percent && !a.percent && !b.percent && y != 0.0,
                    x / y * 100.0,
                    "/",
                ),
                (
                    target.percent && !a.percent && !b.percent && y != 0.0,
                    ((x - y) / y * 100.0).abs(),
                    "change from",
                ),
            ];
            if let Some((_, _, op)) = options.iter().find(|(ok, v, _)| *ok && fits(*v)) {
                return Some(format!("{x} {op} {y}"));
            }
        }
    }
    None
}

/// Text between quotation marks, longest useful ones only, outside code blocks.
fn quotations(text: &str) -> Vec<String> {
    const PAIRS: &[(char, &[char])] = &[
        ('\u{201c}', &['\u{201d}']),
        ('\u{201e}', &['\u{201c}', '\u{201d}']),
        ('\u{00ab}', &['\u{00bb}']),
        ('\u{300c}', &['\u{300d}']),
        ('\u{300e}', &['\u{300f}']),
        ('"', &['"']),
    ];
    let mut out = Vec::new();
    let mut fenced = false;
    for paragraph in text.lines() {
        if paragraph.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        let mut rest = paragraph;
        while let Some((at, open)) = rest
            .char_indices()
            .find(|(_, c)| PAIRS.iter().any(|(o, _)| o == c))
        {
            let after = &rest[at + open.len_utf8()..];
            let closers = PAIRS
                .iter()
                .find(|(o, _)| *o == open)
                .map_or(&[][..], |(_, c)| *c);
            let Some(end) = after.find(closers) else {
                rest = after;
                continue;
            };
            let inner = &after[..end];
            let close_len = after[end..].chars().next().map_or(1, char::len_utf8);
            rest = &after[end + close_len..];
            let tokens = tokenize(&Norm::new(inner));
            if tokens.len() >= MIN_QUOTE[Draft::script(&tokens)] {
                out.push(inner.trim().to_owned());
            }
        }
    }
    out
}

fn word_stream(text: &str) -> String {
    let norm = Norm::new(text);
    let mut out = String::from(" ");
    out.push_str(&run_key(&norm, &tokenize(&norm)));
    out
}

fn check_quotes(assignment: &str, sources: &[String], body: &str, report: &mut QualityReport) {
    let known: Vec<String> = std::iter::once(assignment)
        .chain(sources.iter().map(String::as_str))
        .map(word_stream)
        .collect();
    let mut seen = HashSet::new();
    for quote in quotations(body) {
        if !seen.insert(word_stream(&quote)) {
            continue;
        }
        // An ellipsis or a bracketed insertion splits a quotation into parts that must all exist.
        let real = quote
            .replace("...", "\u{2026}")
            .split(['\u{2026}', '[', ']'])
            .map(word_stream)
            .filter(|part| part.split_whitespace().count() > 1)
            .all(|part| known.iter().any(|k| k.contains(&part)));
        if real {
            report.quotes_found += 1;
        } else if report.quotes_missing.len() < MAX_LISTED {
            report.quotes_missing.push(quote);
        }
    }
}

/// One text prepared for the draft reviewer, which checks a model's claims against it.
pub(crate) struct Evidence {
    low: String,
    norm: Norm,
    words: HashSet<String>,
    pool: Vec<(Number, bool)>,
}

impl Evidence {
    pub(crate) fn new(text: &str) -> Self {
        let norm = Norm::new(text);
        let tokens = tokenize(&norm);
        Self {
            low: collapse(&norm),
            words: stems(&norm, &tokens).collect(),
            pool: number_pool(text),
            norm,
        }
    }

    /// Whether the text holds `quote`, whatever its formatting, case or math notation.
    pub(crate) fn holds(&self, quote: &str, min_alphanumeric: usize) -> bool {
        let quote = collapse(&Norm::new(quote)).replace('\u{2026}', "...");
        // Readers shorten long quotations with dots. Every part has to be there.
        quote.chars().filter(|c| c.is_alphanumeric()).count() >= min_alphanumeric
            && quote
                .split("...")
                .map(|part| part.trim_matches(|c: char| matches!(c, '"' | '.' | ' ')))
                .all(|part| self.low.contains(part))
    }

    /// Quantities of `part` as `(found here, not found here)`. Labels are left out.
    pub(crate) fn quantities(&self, part: &str) -> (usize, usize) {
        let norm = Norm::new(part);
        let nums = numbers(&norm);
        // `two sources` is a way of speaking, not a figure.
        let small = |n: &Number| n.spelled() && n.values().any(|(v, _)| v <= 10.0);
        let all = nums.iter().filter(|n| !n.label && !small(n));
        let missing = all.clone().filter(|n| !stated(n, &self.pool)).count();
        (all.count() - missing, missing)
    }

    /// Whether one of the quantities in `part` is here or follows from two that are.
    pub(crate) fn supports_a_quantity(&self, part: &str) -> bool {
        let nums = numbers(&Norm::new(part));
        nums.iter().filter(|n| !n.label).any(|n| {
            let fits = |v: f64| {
                n.values()
                    .any(|(x, d)| (x - v).abs() <= n.half_unit(d) * 1.02)
            };
            stated(n, &self.pool)
                || self.pool.iter().enumerate().take(60).any(|(i, (a, _))| {
                    self.pool.iter().enumerate().take(60).any(|(j, (b, _))| {
                        i != j
                            && a.values().any(|(x, _)| {
                                b.values().any(|(y, _)| {
                                    fits(x + y)
                                        || fits(x - y)
                                        || fits(x * y)
                                        || y != 0.0 && (fits(x / y) || fits(x / y * 100.0))
                                })
                            })
                    })
                })
        })
    }

    /// Whether one sentence says all of `part`: its figures and most of its words. A sentence that
    /// only announces what is left out does not count.
    pub(crate) fn states(&self, part: &str) -> bool {
        let wanted = numbers(&Norm::new(part));
        let figures: Vec<&Number> = wanted.iter().filter(|n| !n.label && !n.spelled()).collect();
        let tokens = tokenize(&self.norm);
        !figures.is_empty()
            && segment(&self.norm, &tokens).iter().any(|s| {
                let text = self.norm.slice(
                    tokens[s.first].start,
                    (tokens[s.last - 1].end + 2).min(self.norm.low.len()),
                );
                let here = Self::new(&text);
                figures.iter().all(|n| stated(n, &here.pool))
                    && here.word_overlap(part) >= 60
                    && !denies(&here.low)
            })
    }

    /// Percent of the longer words of `part` that occur here.
    pub(crate) fn word_overlap(&self, part: &str) -> usize {
        let norm = Norm::new(part);
        let wanted: HashSet<String> = stems(&norm, &tokenize(&norm)).collect();
        let found = wanted.intersection(&self.words).count();
        (found * 100).checked_div(wanted.len()).unwrap_or(0)
    }
}

/// Whether a sentence holds a negation, in any of the example languages.
fn denies(low: &str) -> bool {
    const WORDS: &[&str] = &[
        "not", "no", "never", "without", "omits", "omitted", "lacks", "ignores", "cannot", "sin",
        "nunca", "omite", "ne", "pas", "sans", "nicht", "kein", "keine", "ohne",
    ];
    low.contains("n't")
        || [
            "\u{306a}\u{3044}",
            "\u{307e}\u{305b}\u{3093}",
            "\u{c54a}",
            "\u{c5c6}",
        ]
        .iter()
        .any(|w| low.contains(w))
        || low
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| WORDS.contains(&w))
}

fn collapse(norm: &Norm) -> String {
    let text: String = norm.low.iter().collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Word beginnings long enough to carry meaning, or character pairs in unspaced scripts.
fn stems<'a>(norm: &'a Norm, tokens: &'a [Token]) -> impl Iterator<Item = String> + 'a {
    let word = |t: &Token| norm.low[t.start..t.end].iter().take(6).collect::<String>();
    let long = tokens
        .iter()
        .filter(|t| !t.cjk && t.end - t.start >= 4)
        .map(word);
    let pairs = tokens
        .windows(2)
        .filter(|w| w[0].cjk && w[1].cjk && w[0].end == w[1].start)
        .map(|w| norm.low[w[0].start..w[1].end].iter().collect::<String>());
    long.chain(pairs)
}

/// Figures of the assignment that the draft never states, each with the words that follow it. Rubric
/// weights, labels, length limits, small whole numbers and recent years are left out.
pub(crate) fn unused_figures(assignment: &str, draft: &str) -> Vec<String> {
    let task = without_rubric(assignment);
    let norm = Norm::new(&task);
    let drafted = number_pool(draft);
    let limits = crate::helpers::extract_length_bounds(&task);
    let mut out: Vec<String> = Vec::new();
    for n in numbers(&norm) {
        let limit = n.values().any(|(v, _)| {
            [limits.word_min, limits.word_max]
                .into_iter()
                .flatten()
                .any(|w| u32::try_from(w).is_ok_and(|w| close(v, f64::from(w))))
        });
        // Small counts, and years, which mostly say when a source was published.
        let plain = n.values().any(|(v, d)| {
            d == 0 && (v <= 10.0 || !n.percent && n.scale <= 1.0 && (1900.0..2100.0).contains(&v))
        });
        if n.label || n.spelled() || limit || plain || stated(&n, &drafted) {
            continue;
        }
        let stop = (n.end + 30).min(norm.low.len());
        let tail = norm.low[n.end..stop]
            .iter()
            .position(|c| matches!(c, '\n' | '"' | '|' | '`'))
            .map_or(stop, |p| n.end + p);
        let label = norm.slice(n.start, tail).trim().to_owned();
        if !out.contains(&label) && out.len() < 8 {
            out.push(label);
        }
    }
    out
}

/// Whether the text says that one number is smaller or larger than another and has it backwards.
pub(crate) fn compares_wrongly(text: &str) -> bool {
    const SMALLER: [&str; 4] = [" less than ", " smaller than ", " lower than ", " < "];
    const LARGER: [&str; 4] = [" greater than ", " larger than ", " higher than ", " > "];
    let norm = Norm::new(text);
    // A divisor such as the 2 in `n(HCl)/2 (0.04)` names the quantity. It is not its value.
    let nums: Vec<Number> = numbers(&norm)
        .into_iter()
        .filter(|n| !n.spelled() && (n.start == 0 || norm.low[n.start - 1] != '/'))
        .collect();
    let at = |words: &str| {
        let pattern: Vec<char> = words.chars().collect();
        norm.low
            .windows(pattern.len())
            .enumerate()
            .filter(|(_, w)| *w == pattern.as_slice())
            .map(|(i, _)| (i, i + pattern.len()))
            .collect::<Vec<_>>()
    };
    let backwards = |(start, end): (usize, usize), smaller: bool| {
        let left = nums.iter().rfind(|n| n.end <= start);
        let right = nums.iter().find(|n| n.start >= end);
        let (Some(a), Some(b)) = (left, right) else {
            return false;
        };
        start - a.end <= 8
            && b.start - end <= 24
            && a.percent == b.percent
            && !a.values().any(|(x, _)| {
                b.values()
                    .any(|(y, _)| if smaller { x <= y } else { x >= y })
            })
    };
    SMALLER
        .iter()
        .flat_map(|w| at(w))
        .any(|p| backwards(p, true))
        || LARGER
            .iter()
            .flat_map(|w| at(w))
            .any(|p| backwards(p, false))
}

/// The draft with LaTeX math written as plain text.
pub(crate) fn plain_math(text: &str) -> String {
    text::plain_math(text)
}

/// Equations in `text` as `(all, wrong)`. Used by the draft reviewer.
#[must_use]
pub(crate) fn equation_counts(text: &str) -> (usize, usize) {
    let norm = Norm::new(text);
    let (eqs, flagged) = settled_equations(text, &norm, &written(&numbers(&norm)));
    let wrong = eqs.iter().filter(|e| !e.holds).count() + flagged.len();
    (eqs.len() + flagged.len(), wrong)
}

/// The equations in `text`, where the formula check has the last word on LaTeX: it knows units,
/// percents and context, and its verdict is the one the learner reads in the handoff. Also returns
/// the formulas that only it found wrong.
fn settled_equations(text: &str, norm: &Norm, nums: &[Number]) -> (Vec<Equation>, Vec<String>) {
    let mut eqs = equations(norm, nums);
    let mut flagged = Vec::new();
    for (span, report) in recompute_formulas(&MathDocument::parse(text)) {
        let own = Norm::new(&span.raw);
        let inside = equations(&own, &written(&numbers(&own)));
        let wrong_here = inside.iter().any(|e| !e.holds);
        if wrong_here != report.mismatches.is_empty() {
            continue;
        }
        // The two disagree, so this check's own reading of the formula is dropped.
        let same = |e: &Equation| {
            let words = norm.slice(e.left.0, e.right.1);
            inside
                .iter()
                .any(|i| i.holds == e.holds && own.slice(i.left.0, i.right.1) == words)
        };
        eqs.retain(|e| (wrong_here && e.holds) || !same(e));
        flagged.extend(report.mismatches);
    }
    (eqs, flagged)
}

#[cfg(test)]
mod tests;
