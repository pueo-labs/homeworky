//! Independent subject-appropriate verification checks (`Issue #17`, zero dependencies).
//!
//! Covers assignment answering across subjects without requiring a subject picker:
//! - Exact rational (`i128`) arithmetic evaluation and equation solution/domain checks.
//! - Physical unit and significant-figure verification (honoring current rubric rules over
//!   older examples).
//! - Logical proof assumption and step-structure inspection (never treating numerical examples
//!   or a second model agreeing as proof verification).
//! - Unstructured refusal/decline detection distinct from structured provider refusals.

use std::collections::HashSet;

use crate::passages::{CitationSupportReport, verify_draft_citation_support};
use crate::sources::SourceRecord;
use std::path::Path;

/// Exact reduced rational number (`num / den`, `den > 0`) for independent arithmetic verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactRat {
    /// Numerator.
    pub num: i128,
    /// Strictly positive denominator.
    pub den: i128,
}

impl ExactRat {
    /// Constructs a reduced rational number, returning `None` if `den == 0` or overflow occurs.
    #[must_use]
    pub fn new(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (n, d) = if den < 0 {
            (num.checked_neg()?, den.checked_neg()?)
        } else {
            (num, den)
        };
        let g = gcd_i128(n.unsigned_abs(), d.unsigned_abs());
        let g_i = i128::try_from(g).ok()?.max(1);
        Some(Self {
            num: n / g_i,
            den: d / g_i,
        })
    }

    /// Parses an integer, decimal (`"3.14"`), or fraction (`"3/4"`) into an exact rational.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().replace(',', "");
        if s.is_empty() {
            return None;
        }
        if let Some((a, b)) = s.split_once('/') {
            let na = Self::parse_decimal(a.trim())?;
            let nb = Self::parse_decimal(b.trim())?;
            return na.checked_div(nb);
        }
        Self::parse_decimal(&s)
    }

    fn parse_decimal(s: &str) -> Option<Self> {
        let (neg, body) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if body.is_empty() {
            return None;
        }
        let (int_part, frac_part) = match body.split_once('.') {
            Some((a, b)) => (a, b),
            None => (body, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let scale = 10_i128.checked_pow(u32::try_from(frac_part.len()).ok()?)?;
        let combined = format!("{int_part}{frac_part}");
        let mut mag: i128 = combined.parse().ok()?;
        if neg {
            mag = mag.checked_neg()?;
        }
        Self::new(mag, scale)
    }

    /// Checked addition.
    #[must_use]
    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        let n = self
            .num
            .checked_mul(rhs.den)?
            .checked_add(rhs.num.checked_mul(self.den)?)?;
        let d = self.den.checked_mul(rhs.den)?;
        Self::new(n, d)
    }

    /// Checked subtraction.
    #[must_use]
    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        let n = self
            .num
            .checked_mul(rhs.den)?
            .checked_sub(rhs.num.checked_mul(self.den)?)?;
        let d = self.den.checked_mul(rhs.den)?;
        Self::new(n, d)
    }

    /// Checked multiplication.
    #[must_use]
    pub fn checked_mul(self, rhs: Self) -> Option<Self> {
        Self::new(
            self.num.checked_mul(rhs.num)?,
            self.den.checked_mul(rhs.den)?,
        )
    }

    /// Checked division (returns `None` on zero divisor).
    #[must_use]
    pub fn checked_div(self, rhs: Self) -> Option<Self> {
        if rhs.num == 0 {
            return None;
        }
        Self::new(
            self.num.checked_mul(rhs.den)?,
            self.den.checked_mul(rhs.num)?,
        )
    }

    /// Approximate `f64` value for significant-figure rounding comparisons.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64(self) -> f64 {
        (self.num as f64) / (self.den as f64)
    }
}

fn gcd_i128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Evaluates an arithmetic expression (`+`, `-`, `*`, `/`, parentheses, unary minus, decimals)
/// using exact checked rational arithmetic.
#[must_use]
pub fn eval_exact_arithmetic(expr: &str) -> Option<ExactRat> {
    let tokens = tokenize_expr(expr)?;
    let mut pos = 0usize;
    let val = parse_add_sub(&tokens, &mut pos)?;
    if pos == tokens.len() { Some(val) } else { None }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Num(ExactRat),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

fn tokenize_expr(expr: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b.is_ascii_digit() || b == b'.' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let num = ExactRat::parse(&expr[start..i])?;
            out.push(Tok::Num(num));
            continue;
        }
        let tok = match b {
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'/' => Tok::Slash,
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            _ => return None,
        };
        out.push(tok);
        i += 1;
    }
    Some(out)
}

fn parse_add_sub(tokens: &[Tok], pos: &mut usize) -> Option<ExactRat> {
    let mut left = parse_mul_div(tokens, pos)?;
    while let Some(tok) = tokens.get(*pos) {
        match tok {
            Tok::Plus => {
                *pos += 1;
                let right = parse_mul_div(tokens, pos)?;
                left = left.checked_add(right)?;
            }
            Tok::Minus => {
                *pos += 1;
                let right = parse_mul_div(tokens, pos)?;
                left = left.checked_sub(right)?;
            }
            _ => break,
        }
    }
    Some(left)
}

fn parse_mul_div(tokens: &[Tok], pos: &mut usize) -> Option<ExactRat> {
    let mut left = parse_unary(tokens, pos)?;
    while let Some(tok) = tokens.get(*pos) {
        match tok {
            Tok::Star => {
                *pos += 1;
                let right = parse_unary(tokens, pos)?;
                left = left.checked_mul(right)?;
            }
            Tok::Slash => {
                *pos += 1;
                let right = parse_unary(tokens, pos)?;
                left = left.checked_div(right)?;
            }
            _ => break,
        }
    }
    Some(left)
}

fn parse_unary(tokens: &[Tok], pos: &mut usize) -> Option<ExactRat> {
    match tokens.get(*pos)? {
        Tok::Minus => {
            *pos += 1;
            let val = parse_unary(tokens, pos)?;
            ExactRat::new(val.num.checked_neg()?, val.den)
        }
        Tok::Plus => {
            *pos += 1;
            parse_unary(tokens, pos)
        }
        Tok::LParen => {
            *pos += 1;
            let val = parse_add_sub(tokens, pos)?;
            if tokens.get(*pos) != Some(&Tok::RParen) {
                return None;
            }
            *pos += 1;
            Some(val)
        }
        Tok::Num(n) => {
            *pos += 1;
            Some(*n)
        }
        _ => None,
    }
}

/// Outcome of independently verifying an equation solution `var = candidate` against an
/// equation `"lhs = rhs"` with optional domain restrictions (for example `var != 2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquationCheckResult {
    /// Whether the substituted value satisfies both domain restrictions and equality.
    pub verified: bool,
    /// True if substitution caused division by zero or violated an explicit domain restriction.
    pub domain_violation: bool,
    /// Human-readable verification summary.
    pub detail: String,
}

/// Independently substitutes `candidate` for `var` in `equation` (`"lhs = rhs"`), enforcing
/// both zero-denominator safety and any explicit `excluded_values` domain restrictions.
#[must_use]
pub fn verify_equation_solution(
    equation: &str,
    var: char,
    candidate: ExactRat,
    excluded_values: &[ExactRat],
) -> EquationCheckResult {
    if excluded_values.contains(&candidate) {
        return EquationCheckResult {
            verified: false,
            domain_violation: true,
            detail: format!(
                "Candidate {var} = {}/{} violates explicit domain restriction.",
                candidate.num, candidate.den
            ),
        };
    }
    let Some((lhs_raw, rhs_raw)) = equation.split_once('=') else {
        return EquationCheckResult {
            verified: false,
            domain_violation: false,
            detail: "Equation must contain '=' to substitute and verify.".into(),
        };
    };
    let subst = format!("({}/{})", candidate.num, candidate.den);
    let lhs_expr = substitute_variable(lhs_raw, var, &subst);
    let rhs_expr = substitute_variable(rhs_raw, var, &subst);

    let Some(lhs_val) = eval_exact_arithmetic(&lhs_expr) else {
        return EquationCheckResult {
            verified: false,
            domain_violation: true,
            detail: format!(
                "Left-hand side undefined at {var} = {subst} (domain/zero-divisor violation)."
            ),
        };
    };
    let Some(rhs_val) = eval_exact_arithmetic(&rhs_expr) else {
        return EquationCheckResult {
            verified: false,
            domain_violation: true,
            detail: format!(
                "Right-hand side undefined at {var} = {subst} (domain/zero-divisor violation)."
            ),
        };
    };

    if lhs_val == rhs_val {
        EquationCheckResult {
            verified: true,
            domain_violation: false,
            detail: format!(
                "Independently verified: LHS == RHS == {}/{}.",
                lhs_val.num, lhs_val.den
            ),
        }
    } else {
        EquationCheckResult {
            verified: false,
            domain_violation: false,
            detail: format!(
                "Substitution mismatch: LHS = {}/{} != RHS = {}/{}.",
                lhs_val.num, lhs_val.den, rhs_val.num, rhs_val.den
            ),
        }
    }
}

fn substitute_variable(expr: &str, var: char, replacement: &str) -> String {
    let mut out = String::with_capacity(expr.len() * 2);
    let chars: Vec<char> = expr.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch == var {
            // Insert implicit multiplication when preceded by a digit or ')': `2x` -> `2*(...)`.
            if i > 0 && (chars[i - 1].is_ascii_digit() || chars[i - 1] == ')') {
                out.push('*');
            }
            out.push_str(replacement);
        } else {
            out.push(ch);
        }
    }
    out
}

/// Counts significant figures in a numeric literal string (standard scientific rules).
#[must_use]
pub fn count_significant_figures(num_str: &str) -> Option<usize> {
    let trimmed = num_str.trim().trim_start_matches(['+', '-']);
    let mantissa = trimmed.split(['e', 'E']).next().unwrap_or(trimmed);
    if mantissa.is_empty() || !mantissa.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let has_decimal = mantissa.contains('.');
    let digits_only: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if digits_only.is_empty() {
        return None;
    }
    let without_leading = digits_only.trim_start_matches('0');
    if without_leading.is_empty() {
        return Some(1);
    }
    if has_decimal {
        Some(without_leading.len())
    } else {
        Some(without_leading.trim_end_matches('0').len())
    }
}

/// Verifies a calculated numeric answer with units and required significant figures against
/// an exact reference value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuantityCheckResult {
    /// Whether the numeric value matches the rounded target at `required_sig_figs`.
    pub value_ok: bool,
    /// Whether the reported unit matches `required_unit`.
    pub unit_ok: bool,
    /// Whether significant figures match `required_sig_figs` (when specified).
    pub sig_figs_ok: bool,
    /// Human-readable diagnostic.
    pub detail: String,
}

impl QuantityCheckResult {
    /// Returns `true` when numeric accuracy, unit match, and significant-figure count all pass.
    #[must_use]
    pub const fn is_verified(&self) -> bool {
        self.value_ok && self.unit_ok && self.sig_figs_ok
    }
}

/// Independently verifies `reported_value` + `reported_unit` against `expected_exact` at
/// `required_sig_figs` and `required_unit`.
#[must_use]
pub fn verify_quantity_with_units_and_sig_figs(
    reported_value: &str,
    reported_unit: &str,
    expected_exact: ExactRat,
    required_unit: &str,
    required_sig_figs: Option<usize>,
) -> QuantityCheckResult {
    let unit_ok = normalize_unit(reported_unit) == normalize_unit(required_unit);
    let actual_sf = count_significant_figures(reported_value);
    let sig_figs_ok = required_sig_figs.is_none_or(|req| actual_sf == Some(req));

    let value_ok = ExactRat::parse(reported_value).is_some_and(|rep| {
        let expected_f = expected_exact.to_f64();
        let rep_f = rep.to_f64();
        if let Some(sf) = required_sig_figs {
            let rounded = round_to_sig_figs(expected_f, sf);
            let tol = (rounded.abs() * 1e-6).max(1e-9);
            (rep_f - rounded).abs() <= tol
        } else {
            let tol = (expected_f.abs() * 1e-6).max(1e-9);
            (rep_f - expected_f).abs() <= tol
        }
    });

    let detail = format!(
        "value_ok={value_ok}, unit_ok={unit_ok} (got '{reported_unit}', expected '{required_unit}'), sig_figs_ok={sig_figs_ok} (got {actual_sf:?}, required {required_sig_figs:?})"
    );
    QuantityCheckResult {
        value_ok,
        unit_ok,
        sig_figs_ok,
        detail,
    }
}

fn normalize_unit(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn round_to_sig_figs(val: f64, sig_figs: usize) -> f64 {
    if val == 0.0 || sig_figs == 0 {
        return 0.0;
    }
    let exp = val.abs().log10().floor();
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let shift = (sig_figs as i32) - 1 - (exp as i32);
    let factor = 10_f64.powi(shift);
    (val * factor).round() / factor
}

/// Result of inspecting a mathematical proof draft for required assumptions and logical steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofInspectionResult {
    /// True ONLY when stated assumptions are present, no reliance on mere numerical examples
    /// replaces proof steps, and deductive structure is intact.
    pub verified: bool,
    /// Specific missing assumptions or structural gaps found.
    pub missing_assumptions: Vec<String>,
    /// True if the candidate tried to substitute a numerical example or model consensus for a proof.
    pub example_only_fallacy: bool,
    /// Concise summary (explicitly notes when human/symbolic verification is still required).
    pub summary: String,
}

/// Inspects a proof candidate against `required_assumptions`.
///
/// A numerical example (`for example x = 2`) or another model agreeing NEVER counts as
/// verifying a proof; missing hypotheses (such as `x != 0` before division or missing an
/// induction base case) are surfaced explicitly so the affected part is labeled unverified.
#[must_use]
pub fn inspect_proof_candidate(
    proof_text: &str,
    required_assumptions: &[&str],
) -> ProofInspectionResult {
    let lower = proof_text.to_ascii_lowercase();
    let mut missing = Vec::new();
    for assumption in required_assumptions {
        let needle = assumption.to_ascii_lowercase();
        if !lower.contains(&needle) {
            missing.push((*assumption).to_owned());
        }
    }

    // Detect dividing by a variable `x` or `n` without stating non-zero assumption.
    if (lower.contains("/ x") || lower.contains("/x") || lower.contains("divide both sides by x"))
        && !lower.contains("x != 0")
        && !lower.contains("x ≠ 0")
        && !lower.contains("nonzero")
        && !lower.contains("non-zero")
        && !lower.contains("x > 0")
        && !missing
            .iter()
            .any(|m| m.contains("!= 0") || m.contains("non-zero"))
    {
        missing.push("non-zero assumption (x != 0) required before dividing by x".into());
    }

    // Detect induction proof missing a base case.
    if lower.contains("inductive step")
        && !lower.contains("base case")
        && !missing
            .iter()
            .any(|m| m.to_ascii_lowercase().contains("base case"))
    {
        missing.push("explicit induction base case".into());
    }

    let has_deductive_step = [
        "assume",
        "let ",
        "since ",
        "therefore",
        "hence",
        "implies",
        "contradiction",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    let mentions_example = [
        "for example",
        "plugging in",
        "try x =",
        "second model agrees",
        "both models agree",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    let example_only_fallacy = mentions_example && !has_deductive_step;

    let verified = missing.is_empty() && has_deductive_step && !example_only_fallacy;
    let summary = if verified {
        "Proof states required assumptions and deductive steps (still review each inference manually).".into()
    } else if example_only_fallacy {
        "[unverified: numerical example or model agreement does not constitute a mathematical proof]".into()
    } else if !missing.is_empty() {
        format!(
            "[unverified: missing proof assumption(s): {}]",
            missing.join("; ")
        )
    } else {
        "[unverified: missing explicit deductive step structure]".into()
    };

    ProofInspectionResult {
        verified,
        missing_assumptions: missing,
        example_only_fallacy,
        summary,
    }
}

/// Checks whether a lab/table handout is missing any required input rows or labels needed for
/// a requested calculation, returning the specific missing row identifiers instead of guessing.
#[must_use]
pub fn detect_missing_table_inputs(table_text: &str, required_labels: &[&str]) -> Vec<String> {
    let lower = table_text.to_ascii_lowercase();
    let mut missing = Vec::new();
    for label in required_labels {
        let needle = label.to_ascii_lowercase();
        let row_has_value = lower.lines().any(|line| {
            line.contains(&needle)
                && line.chars().any(|c| c.is_ascii_digit())
                && !line.contains("[missing]")
                && !line.contains("n/a")
        });
        if !row_has_value {
            missing.push((*label).to_owned());
        }
    }
    missing
}

/// Detects an unstructured prose refusal/decline (including mid-stream cut-offs) when a model
/// returned HTTP 200 without a structured provider refusal flag.
#[must_use]
pub fn looks_like_unstructured_decline(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let decline_markers = [
        "i cannot assist with",
        "i can't assist with",
        "i cannot help with",
        "i can't help with",
        "i am unable to fulfill",
        "i'm sorry, but i cannot",
        "i'm sorry, i cannot",
        "i apologize, but i cannot",
        "as an ai, i cannot",
        "i must decline this request",
    ];
    decline_markers.iter().any(|m| lower.contains(m))
}

/// Runs source-citation support verification for a source-grounded section/explanation.
#[must_use]
pub fn verify_source_explanation(
    work_dir: &Path,
    text: &str,
    sources: &[SourceRecord],
) -> CitationSupportReport {
    verify_draft_citation_support(work_dir, text, sources)
}

/// Extracts unique non-empty section headings (`## `) from a Markdown draft.
#[must_use]
pub fn extract_section_titles(draft: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in draft.lines() {
        if let Some(rest) = line.trim().strip_prefix("## ") {
            let clean = rest.trim().to_owned();
            if !clean.is_empty() && seen.insert(clean.clone()) {
                out.push(clean);
            }
        }
    }
    out
}
