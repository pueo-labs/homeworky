//! Redoes the calculations written in math notation.
//!
//! Only an equality whose two sides are both plain calculations can be checked. Everything
//! else is listed as not checked, with the reason. A result is flagged only when rounding,
//! units and notation cannot explain the difference, because a false alarm costs the reader
//! more trust than a missed slip.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::text::joined_cells;
use super::{GridKind, MathDocument, MathNode, MathSpan, Piece, SymbolClass};
use crate::checks::{ExactRat, SiDimension, parse_si_unit};

/// Why an equation was not checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotChecked {
    /// It has a variable or an unknown value.
    Variable,
    /// The difference may come from rounding.
    Rounding,
    /// Units are missing, mixed or not known here.
    Units,
    /// It uses notation this check does not evaluate.
    Notation,
    /// Its decimal point or comma can be read two ways.
    NumberFormat,
    /// It adds a percent to a plain number, as in `200 - 20%`.
    Percent,
    /// It only states a value.
    NoCalculation,
    /// The text around it says that it is wrong, or uses another number system.
    Context,
}

impl NotChecked {
    /// Short reason for a person.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Variable => "has a variable",
            Self::Rounding => "could be rounding",
            Self::Units => "units need a person",
            Self::Notation => "notation not supported by this check",
            Self::NumberFormat => "the decimal mark can be read two ways",
            Self::Percent => "the percent can be read two ways",
            Self::NoCalculation => "only states a value",
            Self::Context => "the text around it changes what it means",
        }
    }
}

/// What was recomputed in one document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecomputeReport {
    /// Equations whose every calculation was recomputed.
    pub checked: usize,
    /// Equations where only some of the calculations were recomputed, with the reason for the rest.
    pub partly_checked: Vec<(String, NotChecked)>,
    /// Recomputed equalities that look wrong, in words a person can act on.
    pub mismatches: Vec<String>,
    /// Right calculations whose answer was cut off or rounded the wrong way, as in `2/3 = 0.66`.
    /// They count as checked and are not errors.
    pub rounding: Vec<String>,
    /// Equations that were not checked, as readable text with the reason.
    pub not_checked: Vec<(String, NotChecked)>,
}

impl RecomputeReport {
    /// Number of equations found.
    #[must_use]
    pub fn total(&self) -> usize {
        self.recomputed() + self.not_checked.len()
    }

    /// Number of equations that were recomputed, in full or in part.
    #[must_use]
    pub fn recomputed(&self) -> usize {
        self.checked + self.partly_checked.len()
    }

    /// Counts of unchecked equations by reason, such as `has a variable: 2`.
    #[must_use]
    pub fn not_checked_summary(&self) -> String {
        reason_counts(&self.not_checked)
    }

    /// Short Markdown summary, or `None` when there are no equations.
    #[must_use]
    pub fn to_markdown(&self) -> Option<String> {
        self.summary(false)
    }

    /// The same summary for a page that lists the wrong calculations somewhere else.
    #[must_use]
    pub fn to_markdown_listed_above(&self) -> Option<String> {
        self.summary(true)
    }

    fn summary(&self, listed_above: bool) -> Option<String> {
        if self.total() == 0 {
            return None;
        }
        let mut out = format!(
            "Recomputed {} of {} equation(s) written in math notation{}. {} to check{}.\n",
            self.checked,
            self.total(),
            match self.partly_checked.len() {
                0 => String::new(),
                n => format!(", and {n} more in part"),
            },
            self.mismatches.len(),
            if listed_above && !self.mismatches.is_empty() {
                ", listed at the top"
            } else {
                ""
            }
        );
        let shown = if listed_above {
            &[][..]
        } else {
            &self.mismatches[..]
        };
        for mismatch in shown.iter().take(20) {
            let _ = writeln!(out, "- Check: {mismatch}");
        }
        if shown.len() > 20 {
            let _ = writeln!(out, "- And {} more.", shown.len() - 20);
        }
        for note in self.rounding.iter().take(20) {
            let _ = writeln!(out, "- Rounding: {note}");
        }
        if self.rounding.len() > 20 {
            let _ = writeln!(
                out,
                "- And {} more about rounding.",
                self.rounding.len() - 20
            );
        }
        if !self.partly_checked.is_empty() {
            let _ = writeln!(
                out,
                "- Partly checked ({}).",
                reason_counts(&self.partly_checked)
            );
        }
        if !self.not_checked.is_empty() {
            let _ = writeln!(out, "- Not checked ({}).", self.not_checked_summary());
        }
        Some(out)
    }
}

fn reason_counts(equations: &[(String, NotChecked)]) -> String {
    let mut counts: BTreeMap<NotChecked, usize> = BTreeMap::new();
    for (_, reason) in equations {
        *counts.entry(*reason).or_default() += 1;
    }
    counts
        .iter()
        .map(|(reason, n)| format!("{}: {n}", reason.reason()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Recomputes the equalities in every formula of `markdown`.
#[must_use]
pub fn recompute_markdown(markdown: &str) -> RecomputeReport {
    recompute_document(&MathDocument::parse(markdown))
}

/// Recomputes the equalities in an already parsed document.
#[must_use]
pub fn recompute_document(doc: &MathDocument) -> RecomputeReport {
    let mut total = RecomputeReport::default();
    for (_, report) in recompute_formulas(doc) {
        total.checked += report.checked;
        total.partly_checked.extend(report.partly_checked);
        total.mismatches.extend(report.mismatches);
        total.rounding.extend(report.rounding);
        total.not_checked.extend(report.not_checked);
    }
    total
}

/// One report for each formula, in reading order.
pub(crate) fn recompute_formulas(doc: &MathDocument) -> Vec<(&MathSpan, RecomputeReport)> {
    let mut found = Vec::new();
    if doc.spans.is_empty() {
        return found;
    }
    let all: Vec<&str> = doc.text.lines().map(str::trim).collect();
    let lines: Vec<(usize, &str)> = all
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, l)| !l.is_empty())
        .collect();
    // Whether the sentence that introduces the current list changes what its items mean.
    let mut list_lead = false;
    for (i, (number, line)) in lines.iter().enumerate() {
        let prev = if i > 0 { lines[i - 1].1 } else { "" };
        let item = is_list_item(line);
        if !item {
            list_lead = changes_meaning(line);
        }
        // A formula on its own line is explained by its neighbors.
        let context = if doc.display_line(line).is_some() {
            let next = lines.get(i + 1).map_or("", |l| l.1);
            changes_meaning(prev) || changes_meaning(next)
        } else {
            // A sentence may be wrapped over two lines.
            let wrapped = *number > 0 && !all[number - 1].is_empty() && !is_list_item(prev);
            changes_meaning(line)
                || (item && list_lead)
                || (!item && wrapped && changes_meaning(prev))
        };
        for piece in doc.pieces(line) {
            let Piece::Math(span) = piece else { continue };
            let mut report = RecomputeReport::default();
            match &span.math {
                Some(node) => check_formula(node, context, &mut report),
                None if span.raw.contains('=') => report.not_checked.push((
                    span.raw.split_whitespace().collect::<Vec<_>>().join(" "),
                    NotChecked::Notation,
                )),
                None => {}
            }
            found.push((span, report));
        }
    }
    found
}

fn is_list_item(line: &str) -> bool {
    let after_number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with(['-', '*', '+', '|'])
        || (after_number.len() < line.len() && after_number.starts_with(['.', ')']))
}

/// Phrases after which a false equality is intended, or digits are not base ten.
fn changes_meaning(line: &str) -> bool {
    const PHRASES: [&str; 18] = [
        "incorrect",
        "wrong",
        "false",
        "contradict",
        "no solution",
        "not true",
        "not equal",
        "mistake",
        "common error",
        "impossible",
        "misconception",
        "binary",
        "hexadecimal",
        "octal",
        "boolean",
        "modulo",
        "modular",
        "clock",
    ];
    let lower = line.to_lowercase();
    // `base 5` is another number system. `base 10` is the usual one.
    let other_base = lower.match_indices("base ").any(|(at, word)| {
        let digits: String = lower[at + word.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        !digits.is_empty() && digits != "10"
    });
    other_base || PHRASES.iter().any(|p| lower.contains(p))
}

fn check_formula(node: &MathNode, context: bool, report: &mut RecomputeReport) {
    // Each row, with whether its first column was left empty.
    let rows: Vec<(Vec<MathNode>, bool)> = match node {
        MathNode::Grid(GridKind::Aligned, rows) => rows
            .iter()
            .map(|r| {
                let empty = r.len() > 1 && r[0].items().iter().all(is_blank);
                (joined_cells(r), empty)
            })
            .collect(),
        other => vec![(other.items().to_vec(), false)],
    };
    // A step that starts with `=` or `+`, or follows one that ends with an operator, continues
    // the line above it.
    let mut statements: Vec<Vec<MathNode>> = Vec::new();
    let mut context = context;
    for (row, open_left) in rows {
        let first = row.iter().find(|n| !is_blank(n));
        let continues = match first {
            Some(node) if equality(node).is_some() => true,
            Some(MathNode::Symbol { text: "−", .. }) => {
                if !open_left && !statements.is_empty() && row.iter().any(is_relation) {
                    // `-2 + 3 = 1` may be a new step or the rest of the one above.
                    context = true;
                }
                open_left
            }
            Some(node) => is_operator(node),
            None => false,
        };
        match statements.last_mut() {
            Some(last)
                if continues
                    || last
                        .iter()
                        .rfind(|n| !is_blank(n))
                        .is_some_and(|n| is_operator(n) || is_relation(n)) =>
            {
                last.extend(row);
            }
            _ => statements.push(row),
        }
    }
    for statement in &statements {
        let split_number = statement.windows(3).any(is_split_number);
        for part in statement.split(|n| {
            matches!(
                n,
                MathNode::Symbol {
                    class: SymbolClass::Punctuation,
                    ..
                } | MathNode::Space(true)
            )
        }) {
            check_statement(part, context, split_number, report);
        }
    }
}

/// `1.234,56`, where the point separates thousands and the comma is the decimal mark.
fn is_split_number(items: &[MathNode]) -> bool {
    matches!(
        items,
        [MathNode::Number(whole), MathNode::Symbol { text: ",", .. }, MathNode::Number(_)]
            if whole.split_once('.').is_some_and(|(_, tail)| tail.len() == 3)
    )
}

/// Operator that needs something on both sides.
fn is_operator(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Symbol {
            class: SymbolClass::Binary | SymbolClass::Slash,
            ..
        }
    )
}

fn is_blank(node: &MathNode) -> bool {
    matches!(node, MathNode::Space(_)) || node.is_empty()
}

/// `Some(true)` for `≈`, `Some(false)` for `=`.
fn equality(node: &MathNode) -> Option<bool> {
    match node {
        MathNode::Symbol { text: "=", .. } => Some(false),
        MathNode::Symbol { text: "≈", .. } => Some(true),
        _ => None,
    }
}

fn is_relation(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol { class, .. } => *class == SymbolClass::Relation,
        MathNode::Over { base, .. } | MathNode::Script { base, .. } => is_relation(base),
        _ => false,
    }
}

fn check_statement(
    items: &[MathNode],
    context: bool,
    split_number: bool,
    report: &mut RecomputeReport,
) {
    let mut sides: Vec<&[MathNode]> = Vec::new();
    let mut links: Vec<&MathNode> = Vec::new();
    let mut start = 0usize;
    for (i, node) in items.iter().enumerate() {
        if is_relation(node) {
            sides.push(&items[start..i]);
            links.push(node);
            start = i + 1;
        }
    }
    sides.push(&items[start..]);
    if links.iter().all(|link| equality(link).is_none()) {
        return;
    }
    let readable = || MathNode::Row(items.to_vec()).to_unicode();
    if split_number {
        report
            .not_checked
            .push((readable(), NotChecked::NumberFormat));
        return;
    }
    if context {
        report.not_checked.push((readable(), NotChecked::Context));
        return;
    }
    // `1.234,56` was split at its comma, and `+ 4 + 5 = 15` is the end of a longer sum.
    let first = items.iter().find(|n| !is_blank(n));
    let fragment = first.is_some_and(is_operator)
        && !matches!(first, Some(MathNode::Symbol { text: "−", .. }));
    let values: Vec<Result<Side, NotChecked>> = sides
        .iter()
        .map(|s| evaluate_side(s, Format::Point))
        .collect();
    let outcomes = check_links(&sides, &values, &links, fragment);
    let mut recomputed = false;
    let mut name_reason: Option<NotChecked> = None;
    let mut reason: Option<NotChecked> = None;
    for (i, (link, outcome)) in links.iter().zip(outcomes).enumerate() {
        let Some(outcome) = outcome else {
            if is_comparison(link) {
                reason = reason.or(Some(NotChecked::Notation));
            }
            continue;
        };
        let equation = || {
            let text = |s: &[MathNode]| MathNode::Row(s.to_vec()).to_unicode();
            let sign = if equality(link) == Some(true) {
                "≈"
            } else {
                "="
            };
            format!("`{} {sign} {}`", text(sides[i]), text(sides[i + 1]))
        };
        match outcome {
            Ok(Verdict::Same) => recomputed = true,
            Ok(Verdict::Different { left, right }) => {
                recomputed = true;
                let detail = difference(&values[i], &values[i + 1], &left, &right);
                report.mismatches.push(format!("{}: {detail}", equation()));
            }
            Ok(Verdict::Misrounded { nearest }) => {
                recomputed = true;
                report
                    .rounding
                    .push(format!("{}: rounds to {nearest}", equation()));
            }
            // In `m = 8 / 4 = 2` the first link only gives the result a name.
            Err(why) if i == 0 && links.len() > 1 && is_name(sides[0]) => {
                name_reason = Some(why);
            }
            Err(why) => {
                // A plain value says less than a real obstacle does.
                if matches!(reason, None | Some(NotChecked::NoCalculation)) {
                    reason = Some(why);
                }
            }
        }
    }
    match (recomputed, reason.or(name_reason.filter(|_| !recomputed))) {
        (true, None) => report.checked += 1,
        (true, Some(why)) => report.partly_checked.push((readable(), why)),
        (false, Some(why)) => report.not_checked.push((readable(), why)),
        (false, None) => {}
    }
}

/// Compares every two neighbors in a chain. `None` stands for a link that is no equality.
fn check_links(
    sides: &[&[MathNode]],
    values: &[Result<Side, NotChecked>],
    links: &[&MathNode],
    fragment: bool,
) -> Vec<Option<Result<Verdict, NotChecked>>> {
    let mut outcomes: Vec<Option<Result<Verdict, NotChecked>>> = links
        .iter()
        .enumerate()
        .map(|(i, link)| {
            let pair = (&values[i], &values[i + 1]);
            Some(check_link(&sides[i..], pair, equality(link)?, fragment))
        })
        .collect();
    // Next to a calculated step, two plain numbers are an answer written twice.
    if outcomes.iter().flatten().any(Result::is_ok) {
        for (i, outcome) in outcomes.iter_mut().enumerate() {
            if let (Some(Err(NotChecked::NoCalculation)), Ok(left), Ok(right)) =
                (&outcome, &values[i], &values[i + 1])
            {
                let verdict = compare_answers(left, right);
                *outcome = Some(match verdict {
                    Ok(Verdict::Different { .. })
                        if other_format_agrees(sides[i], sides[i + 1], compare_answers) =>
                    {
                        Err(NotChecked::NumberFormat)
                    }
                    other => other,
                });
            }
        }
    }
    outcomes
}

/// Says what is wrong with an equality, for a person.
fn difference(
    a: &Result<Side, NotChecked>,
    b: &Result<Side, NotChecked>,
    left: &str,
    right: &str,
) -> String {
    let converted = [a, b].iter().all(|s| {
        s.as_ref()
            .is_ok_and(|s| !s.value.units.is_empty() || s.traits.percent)
    });
    match (is_literal(a), is_literal(b)) {
        (true, true) if !converted => "these are two different numbers".to_owned(),
        (_, true) => format!("the left side works out to {left}"),
        (true, false) => format!("the right side works out to {right}"),
        (false, false) => format!("the sides work out to {left} and {right}"),
    }
}

/// Compares the first two of `sides`, whose values are `pair`.
fn check_link(
    sides: &[&[MathNode]],
    pair: (&Result<Side, NotChecked>, &Result<Side, NotChecked>),
    approximate: bool,
    fragment: bool,
) -> Result<Verdict, NotChecked> {
    let (left, right) = match pair {
        (Ok(left), Ok(right)) => (left, right),
        (Err(why), _) | (_, Err(why)) => return Err(*why),
    };
    let verdict = compare(left, right, approximate)?;
    if matches!(verdict, Verdict::Same) {
        return Ok(verdict);
    }
    if fragment {
        return Err(NotChecked::Notation);
    }
    if other_format_agrees(sides[0], sides[1], |a, b| compare(a, b, approximate)) {
        return Err(NotChecked::NumberFormat);
    }
    Ok(verdict)
}

/// Compares two plain numbers in a chain, as in `2 + 2 = 4 = 5`.
fn compare_answers(left: &Side, right: &Side) -> Result<Verdict, NotChecked> {
    if left.value.plain.same_as(right.value.plain) {
        return Ok(Verdict::Same);
    }
    let (Some(a), Some(b)) = comparable(left, right)? else {
        return Ok(Verdict::Same);
    };
    if let Some(doubt) = left.traits.doubt.or(right.traits.doubt) {
        return Err(doubt);
    }
    // One of them may be the other with fewer places.
    let place = |s: &Side| s.last_place.unwrap_or(0.0);
    let (coarse, other) = if place(left) > place(right) {
        (left, b)
    } else {
        (right, a)
    };
    let (x, y) = (a.to_f64(), b.to_f64());
    if (place(left) - place(right)).abs() > f64::EPSILON * place(coarse)
        && other.to_f64().abs() >= place(coarse)
        && (x - y).abs() < place(coarse) * (1.0 - 1e-9)
    {
        return if (x - y).abs() <= place(coarse) * 0.5 * (1.0 + 1e-9) {
            Ok(Verdict::Same)
        } else {
            Err(NotChecked::Rounding)
        };
    }
    Ok(Verdict::Different {
        left: a.shown(),
        right: b.shown(),
    })
}

/// Inequality or other claim between two values, which is not recomputed.
fn is_comparison(node: &MathNode) -> bool {
    !matches!(
        node,
        MathNode::Symbol {
            text: "⇒" | "⇔" | "→" | "↔" | "⇐",
            ..
        }
    )
}

/// Whether the side only names a result, such as `A_1`, `f(2)` or `\text{Area}`.
fn is_name(items: &[MathNode]) -> bool {
    let mut visible = items.iter().filter(|n| !is_blank(n));
    let named = |n: &MathNode| match n {
        MathNode::Ident(_) | MathNode::Bold(_) | MathNode::Text(_) | MathNode::Accent(..) => true,
        MathNode::Script {
            base, sup: None, ..
        } => {
            matches!(
                **base,
                MathNode::Ident(_) | MathNode::Text(_) | MathNode::Bold(_)
            )
        }
        _ => false,
    };
    visible.next().is_some_and(named)
        && visible.all(|n| named(n) || matches!(n, MathNode::Fenced { open: "(", .. }))
}

/// Whether the equality holds when points and commas are read another way, as in
/// `1.000 + 500 = 1.500`, where the point separates thousands.
fn other_format_agrees(
    left: &[MathNode],
    right: &[MathNode],
    judge: impl Fn(&Side, &Side) -> Result<Verdict, NotChecked>,
) -> bool {
    [Format::Comma, Format::AllThousands, Format::AllDecimal]
        .into_iter()
        .any(|format| {
            let (Ok(left), Ok(right)) = (evaluate_side(left, format), evaluate_side(right, format))
            else {
                return false;
            };
            !matches!(
                judge(&left, &right),
                Ok(Verdict::Different { .. } | Verdict::Misrounded { .. })
                    | Err(NotChecked::Notation | NotChecked::Units)
            )
        })
}

fn is_literal(side: &Result<Side, NotChecked>) -> bool {
    side.as_ref().is_ok_and(|s| s.last_place.is_some())
}

#[derive(Clone, Copy, Debug)]
enum Number {
    Exact(ExactRat),
    Approximate(f64),
}

impl Number {
    fn integer(value: i128) -> Self {
        Self::Exact(ExactRat { num: value, den: 1 })
    }

    fn to_f64(self) -> f64 {
        match self {
            Self::Exact(r) => r.to_f64(),
            Self::Approximate(f) => f,
        }
    }

    fn combine(
        self,
        rhs: Self,
        exact: fn(ExactRat, ExactRat) -> Option<ExactRat>,
        rough: fn(f64, f64) -> f64,
    ) -> Result<Self, NotChecked> {
        if let (Self::Exact(a), Self::Exact(b)) = (self, rhs) {
            return exact(a, b).map(Self::Exact).ok_or(NotChecked::Notation);
        }
        let value = rough(self.to_f64(), rhs.to_f64());
        if value.is_finite() {
            Ok(Self::Approximate(value))
        } else {
            Err(NotChecked::Notation)
        }
    }

    fn times(self, rhs: Self) -> Result<Self, NotChecked> {
        self.combine(rhs, ExactRat::checked_mul, |a, b| a * b)
    }

    fn over(self, rhs: Self) -> Result<Self, NotChecked> {
        self.combine(rhs, ExactRat::checked_div, |a, b| a / b)
    }

    fn plus(self, rhs: Self) -> Result<Self, NotChecked> {
        self.combine(rhs, ExactRat::checked_add, |a, b| a + b)
    }

    fn negated(self) -> Result<Self, NotChecked> {
        self.times(Self::integer(-1))
    }

    fn absolute(self) -> Result<Self, NotChecked> {
        if self.to_f64() < 0.0 {
            self.negated()
        } else {
            Ok(self)
        }
    }

    fn same_as(self, rhs: Self) -> bool {
        match (self, rhs) {
            (Self::Exact(a), Self::Exact(b)) => a == b,
            _ => relative_gap(self.to_f64(), rhs.to_f64()) < 1e-9,
        }
    }

    fn is_whole(self) -> bool {
        matches!(self, Self::Exact(r) if r.den == 1)
    }

    /// Exact text when it is short, otherwise a decimal.
    fn shown(self) -> String {
        match self {
            Self::Exact(r) if r.den == 1 => r.num.to_string().replace('-', "−"),
            _ => {
                let text = format!("{:.6}", self.to_f64());
                let text = text.trim_end_matches('0').trim_end_matches('.');
                let about = match self {
                    Self::Exact(r) => {
                        let shown = ExactRat::parse(text);
                        shown != Some(r)
                    }
                    Self::Approximate(_) => true,
                };
                format!(
                    "{}{}",
                    if about { "about " } else { "" },
                    text.replace('-', "−")
                )
            }
        }
    }
}

fn relative_gap(a: f64, b: f64) -> f64 {
    let size = a.abs().max(b.abs());
    if size == 0.0 {
        0.0
    } else {
        (a - b).abs() / size
    }
}

/// Value with its units.
#[derive(Clone, Debug)]
struct Quantity {
    /// Numbers as written, ignoring units.
    plain: Number,
    /// Value in base SI units, when every unit is known.
    si: Option<(Number, SiDimension)>,
    /// Unit names as written, sorted. Empty without units.
    units: Vec<String>,
    /// Units were added that do not match.
    mixed: bool,
    /// Largest error that rounding the written decimals can cause in `plain`.
    slack: f64,
    /// A percent that was not applied to anything yet.
    percent: bool,
}

impl Quantity {
    fn number(value: Number) -> Self {
        Self {
            plain: value,
            si: Some((value, SiDimension::dimensionless())),
            units: Vec::new(),
            mixed: false,
            slack: 0.0,
            percent: false,
        }
    }

    fn times(self, rhs: &Self) -> Result<Self, NotChecked> {
        let (a, b) = (self.plain.to_f64().abs(), rhs.plain.to_f64().abs());
        let slack = a * rhs.slack + b * self.slack + self.slack * rhs.slack;
        self.product(rhs, Number::times, SiDimension::checked_mul, "", slack)
    }

    fn over(self, rhs: &Self) -> Result<Self, NotChecked> {
        if rhs.plain.to_f64() == 0.0 {
            return Err(NotChecked::Notation);
        }
        let (a, b) = (self.plain.to_f64().abs(), rhs.plain.to_f64().abs());
        let slack = (self.slack + a * rhs.slack / b) / b;
        self.product(rhs, Number::over, SiDimension::checked_div, "per ", slack)
    }

    fn product(
        mut self,
        rhs: &Self,
        number: fn(Number, Number) -> Result<Number, NotChecked>,
        dimension: fn(SiDimension, SiDimension) -> Option<SiDimension>,
        prefix: &str,
        slack: f64,
    ) -> Result<Self, NotChecked> {
        self.slack = slack;
        self.percent = false;
        self.plain = number(self.plain, rhs.plain)?;
        self.si = match (self.si, rhs.si) {
            (Some((a, da)), Some((b, db))) => match (number(a, b), dimension(da, db)) {
                (Ok(value), Some(dim)) => Some((value, dim)),
                _ => None,
            },
            _ => None,
        };
        self.units
            .extend(rhs.units.iter().map(|u| format!("{prefix}{u}")));
        self.units = simplified_units(&self.units);
        self.mixed |= rhs.mixed;
        Ok(self)
    }

    fn plus(mut self, rhs: &Self) -> Result<Self, NotChecked> {
        self.mixed |= rhs.mixed || self.units != rhs.units;
        self.slack += rhs.slack;
        self.plain = self.plain.plus(rhs.plain)?;
        self.si = match (self.si, rhs.si) {
            (Some((a, da)), Some((b, db))) if da == db => a.plus(b).ok().map(|v| (v, da)),
            _ => None,
        };
        Ok(self)
    }

    fn negated(mut self) -> Result<Self, NotChecked> {
        self.plain = self.plain.negated()?;
        self.si = match self.si {
            Some((v, d)) => Some((v.negated()?, d)),
            None => None,
        };
        Ok(self)
    }
}

/// Cancels and groups unit names: `in` times `in` is `in^2`, and `mi/h` times `h` is `mi`.
fn simplified_units(units: &[String]) -> Vec<String> {
    let mut powers: BTreeMap<String, i32> = BTreeMap::new();
    for unit in units {
        let (mut sign, mut name) = (1, unit.as_str());
        while let Some(rest) = name.strip_prefix("per ") {
            sign = -sign;
            name = rest;
        }
        for (i, part) in name.split('/').enumerate() {
            let sign = if i == 0 { sign } else { -sign };
            let part = part.replace('²', "^2").replace('³', "^3");
            let (base, power) = part.split_once('^').unwrap_or((&part, "1"));
            let Ok(power @ -9..=9) = power.parse::<i32>() else {
                *powers.entry(part.clone()).or_default() += sign;
                continue;
            };
            let base = if base.len() > 3 {
                base.strip_suffix('s').unwrap_or(base)
            } else {
                base
            };
            *powers.entry(base.to_owned()).or_default() += sign * power;
        }
    }
    powers
        .into_iter()
        .filter(|(_, power)| *power != 0)
        .map(|(name, power)| match power {
            1 => name,
            p if p > 0 => format!("{name}^{p}"),
            p => format!("per {name}^{}", -p),
        })
        .collect()
}

/// One evaluated side of an equality.
struct Side {
    value: Quantity,
    /// Size of one unit in the last written place, when the side is a single number.
    last_place: Option<f64>,
    /// Significant figures of that single number.
    figures: usize,
    traits: Traits,
}

/// What the side contains that limits a strict comparison.
#[derive(Clone, Copy, Default)]
struct Traits {
    percent: bool,
    /// Why a difference on this side is not certain to be an error.
    doubt: Option<NotChecked>,
    /// Factor of a percent sign or a word such as `million`.
    scale: Option<f64>,
    /// Size of the last written place of the finest decimal.
    finest: Option<f64>,
    /// Fewest significant figures of a decimal.
    figures: usize,
    numbers: usize,
    /// Has the number 100.
    hundred: bool,
}

enum Verdict {
    Same,
    Different {
        left: String,
        right: String,
    },
    /// The calculation is right, but its answer was not rounded to the nearest value.
    Misrounded {
        nearest: String,
    },
}

/// How well a written answer fits the calculated value.
enum Fit {
    Rounded,
    /// Cut off, or rounded up when down is nearer. Holds the nearest value.
    Misrounded(f64),
    /// Rounding may explain the gap.
    Unclear,
    Off,
}

/// How points and commas in numbers are read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    /// `1,234.5`, the only one that can confirm or flag an answer.
    Point,
    /// `1.234,5`
    Comma,
    /// `1.234` and `1,234` are both one thousand.
    AllThousands,
    /// `1.234` and `1,234` are both a little over one.
    AllDecimal,
}

fn evaluate_side(items: &[MathNode], format: Format) -> Result<Side, NotChecked> {
    let visible: Vec<&MathNode> = items.iter().filter(|n| !is_blank(n)).collect();
    if visible.is_empty() {
        return Err(NotChecked::Notation);
    }
    let mut eval = Evaluator {
        format,
        traits: Traits::default(),
    };
    let value = eval.row(&visible)?;
    if eval.traits.numbers == 0 {
        return Err(NotChecked::Variable);
    }
    let (last_place, figures) = match literal_place(&visible) {
        Some((place, figures)) => (Some(place * eval.traits.scale.unwrap_or(1.0)), figures),
        None => (None, 0),
    };
    Ok(Side {
        value,
        last_place,
        figures,
        traits: eval.traits,
    })
}

/// Last written place and significant figures when the side is `-12.5 cm` or `3.0 × 10^8`.
fn literal_place(visible: &[&MathNode]) -> Option<(f64, usize)> {
    let mut items: Vec<&MathNode> = visible.to_vec();
    if let Some(MathNode::Symbol {
        text: "−" | "+", ..
    }) = items.first()
    {
        items.remove(0);
    }
    while let Some(last) = items.last() {
        let unit = match last {
            MathNode::Text(_) | MathNode::Symbol { text: "%", .. } => true,
            MathNode::Script { base, .. } => matches!(**base, MathNode::Text(_)),
            _ => false,
        };
        if !unit {
            break;
        }
        items.pop();
    }
    let number = |text: &str, power: i32| {
        let digits = text.replace(',', "");
        let place = match digits.split_once('.') {
            Some((_, fraction)) => -i32::try_from(fraction.len()).ok()?,
            None => i32::try_from(digits.len() - digits.trim_end_matches('0').len()).ok()?,
        };
        let figures = digits
            .trim_start_matches(['0', '.'])
            .chars()
            .filter(char::is_ascii_digit)
            .count();
        Some((10_f64.powi(place.checked_add(power)?), figures))
    };
    match items.as_slice() {
        [MathNode::Number(text)] => number(text, 0),
        [
            MathNode::Number(text),
            MathNode::Symbol {
                text: "×" | "·", ..
            },
            MathNode::Script {
                base,
                sub: None,
                sup: Some(power),
            },
        ] if matches!(&**base, MathNode::Number(ten) if ten == "10") => {
            let mut eval = Evaluator {
                format: Format::Point,
                traits: Traits::default(),
            };
            let refs: Vec<&MathNode> = power.items().iter().collect();
            let Number::Exact(power) = eval.row(&refs).ok()?.plain else {
                return None;
            };
            (power.den == 1)
                .then(|| i32::try_from(power.num).ok())
                .flatten()
                .filter(|p| p.abs() <= 40)
                .and_then(|p| number(text, p))
        }
        _ => None,
    }
}

struct Evaluator {
    format: Format,
    traits: Traits,
}

impl Evaluator {
    fn row(&mut self, items: &[&MathNode]) -> Result<Quantity, NotChecked> {
        let mut at = 0usize;
        let mut total = self.term(items, &mut at)?;
        while let Some(MathNode::Symbol { text, .. }) = items.get(at) {
            let minus = match *text {
                "+" => false,
                "−" => true,
                _ => return Err(NotChecked::Notation),
            };
            at += 1;
            let next = self.term(items, &mut at)?;
            // `200 - 20%` is a discount to most writers, and 199.8 to a calculator.
            let is_one = |q: &Quantity| q.plain.same_as(Number::integer(1));
            if total.percent != next.percent && !is_one(&total) {
                self.traits.doubt = Some(NotChecked::Percent);
            }
            total = total.plus(&if minus { next.negated()? } else { next })?;
        }
        if at < items.len() {
            return Err(NotChecked::Notation);
        }
        Ok(total)
    }

    fn nested(&mut self, node: &MathNode) -> Result<Quantity, NotChecked> {
        let items: Vec<&MathNode> = node.items().iter().filter(|n| !is_blank(n)).collect();
        if items.is_empty() {
            return Err(NotChecked::Notation);
        }
        self.row(&items)
    }

    fn term(&mut self, items: &[&MathNode], at: &mut usize) -> Result<Quantity, NotChecked> {
        let mut value = self.signed_factor(items, at)?;
        let mut divided = false;
        while let Some(node) = items.get(*at) {
            match node {
                MathNode::Symbol {
                    text: "×" | "·" | "∗",
                    ..
                } => {
                    *at += 1;
                    value = value.times(&self.signed_factor(items, at)?)?;
                }
                MathNode::Symbol {
                    text: "÷" | "/", ..
                } => {
                    *at += 1;
                    value = value.over(&self.signed_factor(items, at)?)?;
                    divided = true;
                }
                MathNode::Symbol { .. } => break,
                _ => {
                    // `6 / 2(3)` can be read two ways.
                    let unit = unit_text(node).is_some();
                    let after_number =
                        matches!(items[*at - 1], MathNode::Number(_) | MathNode::Text(_))
                            && matches!(node, MathNode::Number(_));
                    if (divided && !unit) || after_number {
                        return Err(NotChecked::Notation);
                    }
                    value = value.times(&self.factor(items, at)?)?;
                }
            }
        }
        Ok(value)
    }

    fn signed_factor(
        &mut self,
        items: &[&MathNode],
        at: &mut usize,
    ) -> Result<Quantity, NotChecked> {
        let mut negative = false;
        while let Some(MathNode::Symbol {
            text: text @ ("+" | "−"),
            ..
        }) = items.get(*at)
        {
            negative ^= *text == "−";
            *at += 1;
        }
        let value = self.factor(items, at)?;
        if negative { value.negated() } else { Ok(value) }
    }

    fn factor(&mut self, items: &[&MathNode], at: &mut usize) -> Result<Quantity, NotChecked> {
        let node = *items.get(*at).ok_or(NotChecked::Notation)?;
        *at += 1;
        let mut value = self.single(node)?;
        if let (MathNode::Number(whole), Some(MathNode::Fraction(num, den))) =
            (node, items.get(*at))
            && let (MathNode::Number(n), MathNode::Number(d)) = (&**num, &**den)
        {
            let parts = (number_value(n), number_value(d));
            let proper = matches!(parts, (Some(n), Some(d)) if n.to_f64() < d.to_f64());
            if whole.contains('.') || !proper {
                return Err(NotChecked::Notation);
            }
            let fraction = self.single(items[*at])?;
            value = value.plus(&fraction)?;
            // `2 1/2` can also be a product.
            self.traits.doubt = self.traits.doubt.or(Some(NotChecked::Notation));
            *at += 1;
        }
        while let Some(MathNode::Symbol {
            class: SymbolClass::Postfix,
            text,
        }) = items.get(*at)
        {
            value = match *text {
                "%" => self.percent(&value)?,
                "!" => Quantity::number(factorial(value.plain).ok_or(NotChecked::Notation)?),
                _ => return Err(NotChecked::Notation),
            };
            *at += 1;
        }
        Ok(value)
    }

    /// Applies a percent sign.
    fn percent(&mut self, value: &Quantity) -> Result<Quantity, NotChecked> {
        self.traits.percent = true;
        let mut value = value
            .clone()
            .over(&Quantity::number(Number::integer(100)))?;
        value.percent = true;
        self.scaled(0.01);
        Ok(value)
    }

    fn scaled(&mut self, factor: f64) {
        self.traits.scale = Some(self.traits.scale.unwrap_or(1.0) * factor);
    }

    /// Value of a unit, a percent, or a number word such as `million`.
    fn unit(&mut self, text: &str) -> Result<Quantity, NotChecked> {
        let lower = text.trim().to_lowercase();
        let (first, rest) = lower.split_once(' ').unwrap_or((&lower, ""));
        if matches!(first, "percent" | "pct") && rest.is_empty() {
            return self.percent(&Quantity::number(Number::integer(1)));
        }
        let Some((num, den)) = number_word(first) else {
            return unit_quantity(text);
        };
        let size = ExactRat::new(num, den).ok_or(NotChecked::Notation)?;
        self.scaled(size.to_f64());
        let size = Quantity::number(Number::Exact(size));
        if rest.is_empty() {
            Ok(size)
        } else {
            size.times(&unit_quantity(rest)?)
        }
    }

    fn single(&mut self, node: &MathNode) -> Result<Quantity, NotChecked> {
        if let Some(unit) = unit_text(node) {
            return self.unit(&unit);
        }
        match node {
            MathNode::Number(text) => {
                let text = &in_point_format(text, self.format).ok_or(NotChecked::NumberFormat)?;
                let value = number_value(text).ok_or(NotChecked::NumberFormat)?;
                self.traits.numbers += 1;
                self.traits.hundred |= text == "100";
                let mut quantity = Quantity::number(value);
                if let Some((_, fraction)) = text.split_once('.') {
                    let places = i32::try_from(fraction.len()).unwrap_or(30);
                    let place = 10_f64.powi(-places);
                    quantity.slack = 0.5 * place;
                    self.traits.finest =
                        Some(self.traits.finest.map_or(place, |finest| finest.min(place)));
                    let figures = text
                        .trim_start_matches(['0', '.', ','])
                        .chars()
                        .filter(char::is_ascii_digit)
                        .count();
                    self.traits.figures = match self.traits.figures {
                        0 => figures,
                        least => least.min(figures),
                    };
                }
                Ok(quantity)
            }
            MathNode::Ident(name) if name == "π" => {
                self.traits.numbers += 1;
                Ok(Quantity::number(Number::Approximate(std::f64::consts::PI)))
            }
            MathNode::Ident(_) | MathNode::Bold(_) => Err(NotChecked::Variable),
            MathNode::Row(_) => self.nested(node),
            MathNode::Accent(super::AccentKind::Boxed, body) => self.nested(body),
            MathNode::Fraction(num, den) => self.nested(num)?.over(&self.nested(den)?),
            MathNode::Root { index: None, body } => square_root(&self.nested(body)?),
            MathNode::Fenced { open, close, body } => match (*open, *close) {
                ("(", ")") | ("[", "]") | ("{", "}") => self.nested(body),
                ("|", "|") => {
                    let mut value = self.nested(body)?;
                    value.plain = value.plain.absolute()?;
                    if let Some((v, d)) = value.si {
                        value.si = Some((v.absolute()?, d));
                    }
                    Ok(value)
                }
                _ => Err(NotChecked::Notation),
            },
            MathNode::Script {
                base,
                sub: None,
                sup: Some(sup),
            } => {
                // `{2x}^2` shows the power on the last item only, so a group is ambiguous.
                if matches!(**base, MathNode::Row(_) | MathNode::Symbol { .. }) {
                    return Err(NotChecked::Notation);
                }
                let base = self.single(base)?;
                let power = self.nested(sup)?;
                raise(&base, &power)
            }
            MathNode::Script { base, .. } if matches!(**base, MathNode::Ident(_)) => {
                Err(NotChecked::Variable)
            }
            _ => Err(NotChecked::Notation),
        }
    }
}

/// Rewrites a number from `format` to `1,234.5`.
fn in_point_format(text: &str, format: Format) -> Option<String> {
    let grouped = |mark: char| {
        let mut parts = text.split(mark);
        let first = parts.next().unwrap_or_default();
        let mut rest = parts.peekable();
        rest.peek().is_some()
            && (1..=3).contains(&first.len())
            && !first.starts_with('0')
            && rest.all(|g| g.len() == 3)
    };
    match format {
        Format::Point => Some(text.to_owned()),
        _ if !text.contains([',', '.']) => Some(text.to_owned()),
        // A number with both marks is not read another way.
        _ if text.contains(',') && text.contains('.') => None,
        Format::Comma if text.contains(',') => Some(text.replace(',', ".")),
        Format::Comma | Format::AllThousands if grouped('.') => Some(text.replace('.', "")),
        Format::AllDecimal => Some(text.replace(',', ".")),
        Format::AllThousands => Some(text.to_owned()),
        Format::Comma => None,
    }
    .filter(|t| t.matches('.').count() <= 1)
}

/// Value of a counting word, as a fraction.
fn number_word(word: &str) -> Option<(i128, i128)> {
    Some(match word {
        "ones" => (1, 1),
        "tens" => (10, 1),
        "dozen" | "dozens" => (12, 1),
        "hundred" | "hundreds" => (100, 1),
        "thousand" | "thousands" => (1_000, 1),
        "million" | "millions" => (1_000_000, 1),
        "billion" | "billions" => (1_000_000_000, 1),
        "trillion" | "trillions" => (1_000_000_000_000, 1),
        "tenth" | "tenths" => (1, 10),
        "hundredth" | "hundredths" => (1, 100),
        "thousandth" | "thousandths" => (1, 1_000),
        _ => return None,
    })
}

fn number_value(text: &str) -> Option<Number> {
    if text.contains(',') {
        // `3,5` is a list or a decimal comma; only `1,234` is a thousands comma.
        let whole = text.split('.').next().unwrap_or(text);
        let mut groups = whole.split(',');
        let first = groups.next()?;
        if first.starts_with('0')
            || first.is_empty()
            || first.len() > 3
            || !groups.all(|g| g.len() == 3)
        {
            return None;
        }
    }
    ExactRat::parse(text).map(Number::Exact)
}

fn factorial(value: Number) -> Option<Number> {
    let Number::Exact(r) = value else { return None };
    if r.den != 1 || !(0..=25).contains(&r.num) {
        return None;
    }
    Some(Number::integer((1..=r.num).product()))
}

fn square_root(value: &Quantity) -> Result<Quantity, NotChecked> {
    if !value.units.is_empty() {
        return Err(NotChecked::Units);
    }
    let size = value.plain.to_f64();
    if size < 0.0 {
        return Err(NotChecked::Notation);
    }
    if let Number::Exact(r) = value.plain
        && let (Some(num), Some(den)) = (whole_root(r.num), whole_root(r.den))
        && let Some(root) = ExactRat::new(num, den)
    {
        return Ok(rooted(Number::Exact(root), value.slack));
    }
    Ok(rooted(Number::Approximate(size.sqrt()), value.slack))
}

fn rooted(root: Number, slack: f64) -> Quantity {
    let size = root.to_f64();
    let mut out = Quantity::number(root);
    out.slack = if size > 0.0 {
        slack / (2.0 * size)
    } else {
        slack
    };
    out
}

fn whole_root(value: i128) -> Option<i128> {
    let root = value.checked_isqrt()?;
    (root.checked_mul(root)? == value).then_some(root)
}

fn raise(base: &Quantity, power: &Quantity) -> Result<Quantity, NotChecked> {
    if !power.units.is_empty() {
        return Err(NotChecked::Notation);
    }
    let Number::Exact(p) = power.plain else {
        return Err(NotChecked::Notation);
    };
    if p.num == 1 && p.den == 2 {
        return square_root(base);
    }
    let whole = i32::try_from(p.num).ok().filter(|_| p.den == 1);
    let Some(whole) = whole.filter(|w| w.abs() <= 64) else {
        return Err(NotChecked::Notation);
    };
    let mut result = Quantity::number(Number::integer(1));
    for _ in 0..whole.unsigned_abs() {
        result = result.times(base)?;
    }
    if whole < 0 {
        result = Quantity::number(Number::integer(1)).over(&result)?;
    }
    Ok(result)
}

/// Unit name for upright text such as `cm` or `m/s` with its power.
fn unit_text(node: &MathNode) -> Option<String> {
    match node {
        MathNode::Text(text) => Some(text.trim().to_owned()),
        MathNode::Script {
            base,
            sub: None,
            sup: Some(sup),
        } => {
            let MathNode::Text(text) = &**base else {
                return None;
            };
            let power = match sup.items() {
                [MathNode::Number(n)] => n.clone(),
                [MathNode::Symbol { text: "−", .. }, MathNode::Number(n)] => format!("-{n}"),
                _ => return None,
            };
            Some(format!("{}^{power}", text.trim()))
        }
        _ => None,
    }
}

fn unit_quantity(unit: &str) -> Result<Quantity, NotChecked> {
    const NOT_UNITS: [&str; 24] = [
        "and",
        "or",
        "so",
        "if",
        "of",
        "to",
        "the",
        "is",
        "when",
        "where",
        "for",
        "with",
        "then",
        "remainder",
        "r",
        "rounded",
        "approximately",
        "about",
        "by",
        "since",
        "because",
        "check",
        "total",
        "correct",
    ];
    let words: Vec<String> = unit.split_whitespace().map(str::to_lowercase).collect();
    let plausible = !words.is_empty()
        && words.len() <= 2
        && unit.len() <= 24
        && unit
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '/' | '^' | '-' | '·' | '²' | '³'))
        && unit.starts_with(char::is_alphabetic)
        && !words.iter().any(|w| NOT_UNITS.contains(&w.as_str()));
    if !plausible {
        return Err(NotChecked::Notation);
    }
    let one = Number::integer(1);
    Ok(Quantity {
        plain: one,
        si: parse_si_unit(unit).map(|u| (Number::Exact(u.scale_to_si), u.dimension)),
        units: simplified_units(&[words.join(" ")]),
        mixed: false,
        slack: 0.0,
        percent: false,
    })
}

fn compare(left: &Side, right: &Side, approximate: bool) -> Result<Verdict, NotChecked> {
    if left.last_place.is_some() && right.last_place.is_some() {
        let converts = (!left.value.units.is_empty() && !right.value.units.is_empty())
            || left.traits.scale != right.traits.scale;
        if !converts
            || (left.value.units == right.value.units && left.traits.scale == right.traits.scale)
        {
            return Err(NotChecked::NoCalculation);
        }
    }
    let (a, b) = comparable(left, right)?;
    let Some((a, b)) = a.zip(b) else {
        return Ok(Verdict::Same);
    };
    if let Some(doubt) = left.traits.doubt.or(right.traits.doubt) {
        return Err(doubt);
    }
    // `3/5 × 100 = 60%` multiplies by 100 and also writes the sign.
    let twice = |work: &Side, answer: &Side| {
        work.traits.hundred
            && !work.traits.percent
            && answer.traits.percent
            && answer.last_place.is_some()
    };
    if twice(left, right) || twice(right, left) {
        let hundred = Number::integer(100);
        let (work, answer, x, y) = if twice(left, right) {
            (left, right, a, b)
        } else {
            (right, left, b, a)
        };
        let answer = Side {
            last_place: answer.last_place.map(|p| p * 100.0),
            value: answer.value.clone(),
            traits: Traits {
                percent: false,
                ..answer.traits
            },
            ..*answer
        };
        return decide(work, &answer, x, y.times(hundred)?, approximate);
    }
    decide(left, right, a, b, approximate)
}

/// Compares two numbers, where either side may be rounded.
fn decide(
    left: &Side,
    right: &Side,
    a: Number,
    b: Number,
    approximate: bool,
) -> Result<Verdict, NotChecked> {
    if a.same_as(b) {
        return Ok(Verdict::Same);
    }
    match rounding(left, right, a, b, approximate) {
        Fit::Rounded => Ok(Verdict::Same),
        Fit::Unclear => Err(NotChecked::Rounding),
        Fit::Misrounded(nearest) => {
            let answer = if right.last_place.is_some() {
                right
            } else {
                left
            };
            let (size, sign) = if answer.traits.percent {
                (100.0, "%")
            } else {
                (1.0, "")
            };
            let place = answer.last_place.unwrap_or(1.0) * size;
            // A longer decimal than this is hard to read, and no help.
            let Some(places) = (0..=9).find(|p| 10_f64.powi(-p) <= place * 1.5) else {
                return Err(NotChecked::Rounding);
            };
            let places = usize::try_from(places).unwrap_or(0);
            let nearest = format!("{:.places$}{sign}", nearest * size).replace('-', "−");
            Ok(Verdict::Misrounded { nearest })
        }
        Fit::Off => {
            let percent = [left, right]
                .iter()
                .any(|s| s.last_place.is_some() && s.traits.percent);
            let show = |n: Number| match n.times(Number::integer(100)) {
                Ok(hundredfold) if percent => format!("{}%", hundredfold.shown()),
                _ => n.shown(),
            };
            Ok(Verdict::Different {
                left: show(a),
                right: show(b),
            })
        }
    }
}

type Pair = (Option<Number>, Option<Number>);

/// Picks the two numbers to compare. Returns an empty pair when the sides already agree.
fn comparable(left: &Side, right: &Side) -> Result<Pair, NotChecked> {
    let (l, r) = (&left.value, &right.value);
    let plain_same = l.plain.same_as(r.plain);
    let both_units = !l.units.is_empty() && !r.units.is_empty();
    if both_units && let (Some((a, da)), Some((b, db))) = (l.si, r.si) {
        if da != db {
            return Err(NotChecked::Units);
        }
        if a.same_as(b) {
            return Ok((None, None));
        }
        if plain_same && !l.mixed && !r.mixed {
            return Err(NotChecked::Units);
        }
        // Use the written numbers when both sides share a scale, so rounding can be judged.
        let (scale_a, scale_b) = (a.over(l.plain), b.over(r.plain));
        if let (Ok(x), Ok(y)) = (scale_a, scale_b)
            && x.same_as(y)
        {
            return Ok((Some(l.plain), Some(r.plain)));
        }
        // Different scales: express the left side in the units of the right side.
        let scale = b.over(r.plain)?;
        return Ok((Some(a.over(scale)?), Some(r.plain)));
    }
    if l.mixed || r.mixed {
        // `5 km + 300 m = 305` adds the numbers and forgets the units.
        let (sum, answer) = if l.mixed { (l, r) } else { (r, l) };
        return match sum.si {
            Some((value, _)) if plain_same && answer.units.is_empty() => {
                Ok((Some(value), Some(answer.plain)))
            }
            _ => Err(NotChecked::Units),
        };
    }
    if both_units && l.units != r.units {
        return Err(NotChecked::Units);
    }
    if plain_same {
        return Ok((None, None));
    }
    // `5 × 3 = 16 cm²` leaves the units off the work. The reverse may hide a conversion.
    let unit_on_answer =
        |work: &Side, answer: &Side| work.value.units.is_empty() && answer.last_place.is_some();
    let same_units = l.units == r.units;
    if same_units {
        Ok((Some(l.plain), Some(r.plain)))
    } else if unit_on_answer(left, right) || unit_on_answer(right, left) {
        if may_convert(l.plain.to_f64(), r.plain.to_f64()) {
            return Err(NotChecked::Units);
        }
        Ok((Some(l.plain), Some(r.plain)))
    } else {
        Err(NotChecked::Units)
    }
}

/// Whether two sizes may differ by a unit, as in `1/4 = 25 cents` or `1/4 = 15 minutes`.
fn may_convert(a: f64, b: f64) -> bool {
    let (small, large) = (a.abs().min(b.abs()), a.abs().max(b.abs()));
    if small == 0.0 {
        return false;
    }
    let ratio = large / small;
    ratio >= 10.0 || (ratio > 1.5 && (ratio - ratio.round()).abs() <= 0.01 * ratio)
}

/// Judges whether rounding explains the gap between two sides.
fn rounding(left: &Side, right: &Side, a: Number, b: Number, approximate: bool) -> Fit {
    let (x, y) = (a.to_f64(), b.to_f64());
    let gap = (x - y).abs();
    let relative = relative_gap(x, y);
    let inexact = |n: Number| matches!(n, Number::Approximate(_));
    let decimals = left.traits.finest.is_some() || right.traits.finest.is_some();
    let (work, answer) = if right.last_place.is_some() {
        (left, right)
    } else {
        (right, left)
    };
    let work_value = if right.last_place.is_some() { a } else { b };
    let may_round = approximate || decimals || inexact(a) || inexact(b) || !work_value.is_whole();
    if !may_round {
        return Fit::Off;
    }
    if let Some(place) = answer.last_place {
        // More figures or places than the inputs carry means the writer kept unrounded values.
        let size = work.value.plain.to_f64().abs();
        let scale = if size > 0.0 {
            work_value.to_f64().abs() / size
        } else {
            1.0
        };
        let finer = work
            .traits
            .finest
            .is_some_and(|finest| place < finest * scale * (1.0 - 1e-9));
        let carried = |gap: f64| {
            (finer || answer.figures > work.traits.figures)
                && gap <= work.value.slack * scale * (1.0 + 1e-9)
        };
        if gap < place * (1.0 - 1e-9) {
            let written = if right.last_place.is_some() { y } else { x };
            let fit = nearest_fit(work_value.to_f64(), written, place, approximate);
            let explained = carried((gap - place * 0.5).max(0.0))
                || ((inexact(a) || inexact(b)) && relative <= 0.001);
            return match fit {
                Fit::Rounded => fit,
                _ if explained => Fit::Unclear,
                _ => fit,
            };
        }
        if carried(gap) {
            return Fit::Unclear;
        }
    } else if relative < 0.01 && !(a.is_whole() && b.is_whole()) {
        return Fit::Unclear;
    }
    // A hand value of pi such as 3.14 is off by about a twentieth of a percent.
    if (inexact(a) || inexact(b)) && relative <= 0.001 {
        return Fit::Unclear;
    }
    if approximate && relative < 0.1 {
        return Fit::Unclear;
    }
    Fit::Off
}

/// Fit of an answer that is less than one unit of its last place away from the exact value.
fn nearest_fit(exact: f64, written: f64, place: f64, approximate: bool) -> Fit {
    let gap = (exact - written).abs();
    let half = place * 0.5;
    if gap < half * (1.0 - 1e-7) {
        // `10/3 = 3` may be rounding or a slip, so leave whole numbers to the reader.
        return if place < 1.0 || approximate {
            Fit::Rounded
        } else {
            Fit::Unclear
        };
    }
    if place >= 1.0 {
        return if approximate && gap <= half * (1.0 + 1e-7) {
            Fit::Rounded
        } else {
            Fit::Unclear
        };
    }
    let away = if exact < 0.0 { -place } else { place };
    if gap > half * (1.0 + 1e-7) {
        // The neighbor on the other side of the exact value is nearer.
        let step = if exact > written { place } else { -place };
        return Fit::Misrounded(written + step);
    }
    // Exactly halfway, 0.75 may go up to 0.8 and 0.125 may also go to the even 0.12.
    let even = ((written / place).round() % 2.0).abs() < 0.5;
    if written.abs() > exact.abs() || even {
        Fit::Rounded
    } else if approximate {
        Fit::Misrounded(written + away)
    } else {
        Fit::Off
    }
}
