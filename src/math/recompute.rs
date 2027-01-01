//! Redoes the calculations written in math notation.
//!
//! Only an equality whose two sides are both plain calculations can be checked. Everything
//! else is listed as not checked, with the reason. A result is flagged only when rounding,
//! units and notation cannot explain the difference, because a false alarm costs the reader
//! more trust than a missed slip.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::text::joined_cells;
use super::{GridKind, MathDocument, MathNode, Piece, SymbolClass};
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
            Self::NoCalculation => "only states a value",
            Self::Context => "the text around it changes what it means",
        }
    }
}

/// What was recomputed in one document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecomputeReport {
    /// Equations with at least one equality that was recomputed.
    pub checked: usize,
    /// Recomputed equalities that look wrong, in words a person can act on.
    pub mismatches: Vec<String>,
    /// Equations that were not checked, as readable text with the reason.
    pub not_checked: Vec<(String, NotChecked)>,
}

impl RecomputeReport {
    /// Number of equations found.
    #[must_use]
    pub fn total(&self) -> usize {
        self.checked + self.not_checked.len()
    }

    /// Counts of unchecked equations by reason, such as `has a variable: 2`.
    #[must_use]
    pub fn not_checked_summary(&self) -> String {
        let mut counts: BTreeMap<NotChecked, usize> = BTreeMap::new();
        for (_, reason) in &self.not_checked {
            *counts.entry(*reason).or_default() += 1;
        }
        counts
            .iter()
            .map(|(reason, n)| format!("{}: {n}", reason.reason()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Short Markdown summary, or `None` when there are no equations.
    #[must_use]
    pub fn to_markdown(&self) -> Option<String> {
        if self.total() == 0 {
            return None;
        }
        let mut out = format!(
            "Recomputed {} of {} equation(s) written in math notation. {} to check.\n",
            self.checked,
            self.total(),
            self.mismatches.len()
        );
        for mismatch in self.mismatches.iter().take(20) {
            let _ = writeln!(out, "- Check: {mismatch}");
        }
        if self.mismatches.len() > 20 {
            let _ = writeln!(out, "- And {} more.", self.mismatches.len() - 20);
        }
        if !self.not_checked.is_empty() {
            let _ = writeln!(out, "- Not checked ({}).", self.not_checked_summary());
        }
        Some(out)
    }
}

/// Recomputes the equalities in every formula of `markdown`.
#[must_use]
pub fn recompute_markdown(markdown: &str) -> RecomputeReport {
    recompute_document(&MathDocument::parse(markdown))
}

/// Recomputes the equalities in an already parsed document.
#[must_use]
pub fn recompute_document(doc: &MathDocument) -> RecomputeReport {
    let mut report = RecomputeReport::default();
    if doc.spans.is_empty() {
        return report;
    }
    let lines: Vec<&str> = doc.text.lines().filter(|l| !l.trim().is_empty()).collect();
    for (i, line) in lines.iter().enumerate() {
        // A formula on its own line is explained by its neighbors.
        let context = if doc.display_line(line).is_some() {
            let next = lines.get(i + 1).copied().unwrap_or_default();
            let prev = if i > 0 { lines[i - 1] } else { "" };
            changes_meaning(prev) || changes_meaning(next)
        } else {
            changes_meaning(line)
        };
        for piece in doc.pieces(line) {
            let Piece::Math(span) = piece else { continue };
            match &span.math {
                Some(node) => check_formula(node, context, &mut report),
                None if span.raw.contains('=') => report.not_checked.push((
                    span.raw.split_whitespace().collect::<Vec<_>>().join(" "),
                    NotChecked::Notation,
                )),
                None => {}
            }
        }
    }
    report
}

/// Phrases after which a false equality is intended, or digits are not base ten.
fn changes_meaning(line: &str) -> bool {
    const PHRASES: [&str; 20] = [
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
        "base 2",
        "base 8",
        "base 16",
    ];
    let lower = line.to_lowercase();
    PHRASES.iter().any(|p| lower.contains(p))
}

fn check_formula(node: &MathNode, context: bool, report: &mut RecomputeReport) {
    let rows: Vec<Vec<MathNode>> = match node {
        MathNode::Grid(GridKind::Aligned, rows) => rows.iter().map(|r| joined_cells(r)).collect(),
        other => vec![other.items().to_vec()],
    };
    // A step that starts with `=` continues the line above it.
    let mut statements: Vec<Vec<MathNode>> = Vec::new();
    for row in rows {
        let continues = row
            .iter()
            .find(|n| !is_blank(n))
            .is_some_and(|n| equality(n).is_some());
        match statements.last_mut() {
            Some(last) if continues => last.extend(row),
            _ => statements.push(row),
        }
    }
    for statement in &statements {
        for part in statement.split(|n| {
            matches!(
                n,
                MathNode::Symbol {
                    class: SymbolClass::Punctuation,
                    ..
                } | MathNode::Space(true)
            )
        }) {
            check_statement(part, context, report);
        }
    }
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

fn check_statement(items: &[MathNode], context: bool, report: &mut RecomputeReport) {
    let mut sides: Vec<&[MathNode]> = Vec::new();
    let mut links: Vec<Option<bool>> = Vec::new();
    let mut start = 0usize;
    for (i, node) in items.iter().enumerate() {
        if is_relation(node) {
            sides.push(&items[start..i]);
            links.push(equality(node));
            start = i + 1;
        }
    }
    sides.push(&items[start..]);
    if links.iter().all(Option::is_none) {
        return;
    }
    let readable = || MathNode::Row(items.to_vec()).to_unicode();
    if context {
        report.not_checked.push((readable(), NotChecked::Context));
        return;
    }
    let values: Vec<Result<Side, NotChecked>> = sides.iter().map(|s| evaluate_side(s)).collect();
    let mut checked = false;
    let mut reason: Option<NotChecked> = None;
    for (i, link) in links.iter().enumerate() {
        let Some(approximate) = *link else { continue };
        let outcome = match (&values[i], &values[i + 1]) {
            (Ok(left), Ok(right)) => compare(left, right, approximate),
            (Err(why), _) | (_, Err(why)) => Err(*why),
        };
        match outcome {
            Ok(Verdict::Same) => checked = true,
            Ok(Verdict::Different { left, right }) => {
                checked = true;
                let text = |s: &[MathNode]| MathNode::Row(s.to_vec()).to_unicode();
                let sign = if approximate { "≈" } else { "=" };
                let (shown_left, shown_right) = (text(sides[i]), text(sides[i + 1]));
                let detail = if is_literal(&values[i + 1]) {
                    format!("the left side works out to {left}")
                } else if is_literal(&values[i]) {
                    format!("the right side works out to {right}")
                } else {
                    format!("the sides work out to {left} and {right}")
                };
                report
                    .mismatches
                    .push(format!("`{shown_left} {sign} {shown_right}`: {detail}"));
            }
            Err(why) => {
                // A named value such as `m = ...` says less than a real obstacle does.
                let weaker = matches!(reason, None | Some(NotChecked::NoCalculation));
                if weaker {
                    reason = Some(why);
                }
            }
        }
    }
    if checked {
        report.checked += 1;
    } else if let Some(reason) = reason {
        report.not_checked.push((readable(), reason));
    }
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
}

impl Quantity {
    fn number(value: Number) -> Self {
        Self {
            plain: value,
            si: Some((value, SiDimension::dimensionless())),
            units: Vec::new(),
            mixed: false,
        }
    }

    fn times(self, rhs: &Self) -> Result<Self, NotChecked> {
        self.product(rhs, Number::times, SiDimension::checked_mul, "")
    }

    fn over(self, rhs: &Self) -> Result<Self, NotChecked> {
        if rhs.plain.to_f64() == 0.0 {
            return Err(NotChecked::Notation);
        }
        self.product(rhs, Number::over, SiDimension::checked_div, "per ")
    }

    fn product(
        mut self,
        rhs: &Self,
        number: fn(Number, Number) -> Result<Number, NotChecked>,
        dimension: fn(SiDimension, SiDimension) -> Option<SiDimension>,
        prefix: &str,
    ) -> Result<Self, NotChecked> {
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
        self.units.sort();
        self.mixed |= rhs.mixed;
        Ok(self)
    }

    fn plus(mut self, rhs: &Self) -> Result<Self, NotChecked> {
        self.mixed |= rhs.mixed || self.units != rhs.units;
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
    decimals: bool,
    percent: bool,
    mixed_number: bool,
    /// Combined relative uncertainty of the decimals, if they were rounded.
    spread: f64,
    /// Fewest significant figures of a decimal.
    figures: usize,
    numbers: usize,
}

enum Verdict {
    Same,
    Different { left: String, right: String },
}

fn evaluate_side(items: &[MathNode]) -> Result<Side, NotChecked> {
    let visible: Vec<&MathNode> = items.iter().filter(|n| !is_blank(n)).collect();
    if visible.is_empty() {
        return Err(NotChecked::Notation);
    }
    let mut eval = Evaluator {
        traits: Traits::default(),
    };
    let value = eval.row(&visible)?;
    if eval.traits.numbers == 0 {
        return Err(NotChecked::Variable);
    }
    let (last_place, figures) = match literal_place(&visible) {
        Some((place, figures)) => (Some(place), figures),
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
            self.traits.mixed_number = true;
            *at += 1;
        }
        while let Some(MathNode::Symbol {
            class: SymbolClass::Postfix,
            text,
        }) = items.get(*at)
        {
            value = match *text {
                "%" => {
                    self.traits.percent = true;
                    value
                }
                "!" => Quantity::number(factorial(value.plain).ok_or(NotChecked::Notation)?),
                _ => return Err(NotChecked::Notation),
            };
            *at += 1;
        }
        Ok(value)
    }

    fn single(&mut self, node: &MathNode) -> Result<Quantity, NotChecked> {
        if let Some(unit) = unit_text(node) {
            return unit_quantity(&unit);
        }
        match node {
            MathNode::Number(text) => {
                let value = number_value(text).ok_or(NotChecked::Notation)?;
                self.traits.numbers += 1;
                if let Some((_, fraction)) = text.split_once('.') {
                    self.traits.decimals = true;
                    let places = i32::try_from(fraction.len()).unwrap_or(30);
                    let size = value.to_f64().abs();
                    if size > 0.0 {
                        self.traits.spread += 0.5 * 10_f64.powi(-places) / size;
                    }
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
                Ok(Quantity::number(value))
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

fn number_value(text: &str) -> Option<Number> {
    if text.contains(',') {
        // `3,5` is a list or a decimal comma; only `1,234` is a thousands comma.
        let whole = text.split('.').next().unwrap_or(text);
        let mut groups = whole.split(',');
        let first = groups.next()?;
        if first.is_empty() || first.len() > 3 || !groups.all(|g| g.len() == 3) {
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
        return Ok(Quantity::number(Number::Exact(root)));
    }
    Ok(Quantity::number(Number::Approximate(size.sqrt())))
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
        units: vec![words.join(" ")],
        mixed: false,
    })
}

fn compare(left: &Side, right: &Side, approximate: bool) -> Result<Verdict, NotChecked> {
    if left.last_place.is_some() && right.last_place.is_some() {
        let converts = !left.value.units.is_empty() && !right.value.units.is_empty();
        if !converts || left.value.units == right.value.units {
            return Err(NotChecked::NoCalculation);
        }
    }
    let (a, b) = comparable(left, right)?;
    let Some((a, b)) = a.zip(b) else {
        return Ok(Verdict::Same);
    };
    if left.traits.percent || right.traits.percent {
        let hundred = Number::integer(100);
        let scaled = a.times(hundred).is_ok_and(|v| v.same_as(b))
            || b.times(hundred).is_ok_and(|v| v.same_as(a));
        return if scaled {
            Ok(Verdict::Same)
        } else {
            Err(NotChecked::Notation)
        };
    }
    if left.traits.mixed_number || right.traits.mixed_number {
        return Err(NotChecked::Notation);
    }
    match rounding(left, right, a, b, approximate) {
        Some(true) => Ok(Verdict::Same),
        Some(false) => Err(NotChecked::Rounding),
        None => Ok(Verdict::Different {
            left: a.shown(),
            right: b.shown(),
        }),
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
        if plain_same {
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
    if plain_same {
        return Ok((None, None));
    }
    if l.mixed || r.mixed || (both_units && l.units != r.units) {
        return Err(NotChecked::Units);
    }
    // `5 × 3 = 16 cm²` leaves the units off the work. The reverse may hide a conversion.
    let unit_on_answer =
        |work: &Side, answer: &Side| work.value.units.is_empty() && answer.last_place.is_some();
    let same_units = l.units == r.units;
    if same_units || unit_on_answer(left, right) || unit_on_answer(right, left) {
        Ok((Some(l.plain), Some(r.plain)))
    } else {
        Err(NotChecked::Units)
    }
}

/// `Some(true)` when the numbers agree to the written places, `Some(false)` when rounding may
/// explain the gap, `None` when it cannot.
fn rounding(left: &Side, right: &Side, a: Number, b: Number, approximate: bool) -> Option<bool> {
    let (x, y) = (a.to_f64(), b.to_f64());
    let gap = (x - y).abs();
    let relative = relative_gap(x, y);
    let inexact = |n: Number| matches!(n, Number::Approximate(_));
    let decimals = left.traits.decimals || right.traits.decimals;
    let (work, answer) = if right.last_place.is_some() {
        (left, right)
    } else {
        (right, left)
    };
    let work_value = if right.last_place.is_some() { a } else { b };
    let may_round = approximate || decimals || inexact(a) || inexact(b) || !work_value.is_whole();
    if !may_round {
        return None;
    }
    if let Some(place) = answer.last_place {
        if gap <= place * 0.5 * (1.0 + 1e-9) {
            // `10/3 = 3` may be rounding or a slip, so leave whole numbers to the reader.
            return Some(place < 1.0 || approximate);
        }
        if gap < place * (1.0 - 1e-9) {
            return Some(false);
        }
        // More figures than the inputs carry means the writer kept unrounded values.
        if answer.figures > work.traits.figures && relative <= work.traits.spread {
            return Some(false);
        }
    } else if relative < 0.01 && !(a.is_whole() && b.is_whole()) {
        return Some(false);
    }
    // A hand value of pi such as 3.14 is off by about a twentieth of a percent.
    if (inexact(a) || inexact(b)) && relative <= 0.001 {
        return Some(false);
    }
    if approximate && relative < 0.1 {
        return Some(false);
    }
    None
}
