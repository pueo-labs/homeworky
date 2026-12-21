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

    /// Parses an integer, decimal (`"3.14"`), fraction (`"3/4"`), or scientific notation
    /// (`"1.5e-3"`, `"6.02E23"`) into an exact rational.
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
        let (mantissa, sci_exp) = match body.split_once(['e', 'E']) {
            Some((m, e_str)) => {
                if m.is_empty() || e_str.is_empty() {
                    return None;
                }
                let exp = e_str.parse::<i32>().ok()?;
                if !(-30..=30).contains(&exp) {
                    return None;
                }
                (m, exp)
            }
            None => (body, 0),
        };
        let (int_part, frac_part) = match mantissa.split_once('.') {
            Some((a, b)) => (a, b),
            None => (mantissa, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let frac_len = i32::try_from(frac_part.len()).ok()?;
        let combined = format!("{int_part}{frac_part}");
        let mut mag: i128 = combined.parse().ok()?;
        if neg {
            mag = mag.checked_neg()?;
        }
        let net_exp = sci_exp.checked_sub(frac_len)?;
        if net_exp >= 0 {
            let mul = 10_i128.checked_pow(u32::try_from(net_exp).ok()?)?;
            Self::new(mag.checked_mul(mul)?, 1)
        } else {
            let scale = 10_i128.checked_pow(u32::try_from(-net_exp).ok()?)?;
            Self::new(mag, scale)
        }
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

    /// Checked integer exponentiation (`|exp| <= 32`; returns `None` on `0^neg` or overflow).
    #[must_use]
    pub fn checked_pow_i32(self, exp: i32) -> Option<Self> {
        if exp.unsigned_abs() > 32 {
            return None;
        }
        let abs_e = exp.unsigned_abs();
        let base = if exp >= 0 {
            self
        } else {
            if self.num == 0 {
                return None;
            }
            Self::new(self.den, self.num)?
        };
        let num = base.num.checked_pow(abs_e)?;
        let den = base.den.checked_pow(abs_e)?;
        Self::new(num, den)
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

/// Evaluates an arithmetic expression (`+`, `-`, `*`, `/`, `^`, `**`, parentheses, unary minus,
/// decimals, and scientific notation) using exact checked rational arithmetic.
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
    Caret,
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
            if matches!(bytes.get(i), Some(b'e' | b'E')) && sci_digits_follow(bytes, i + 1) {
                i += 1;
                if matches!(bytes.get(i), Some(b'+' | b'-')) {
                    i += 1;
                }
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let num = ExactRat::parse(&expr[start..i])?;
            out.push(Tok::Num(num));
            continue;
        }
        if b == b'*' && bytes.get(i + 1) == Some(&b'*') {
            out.push(Tok::Caret);
            i += 2;
            continue;
        }
        let tok = match b {
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'/' => Tok::Slash,
            b'^' => Tok::Caret,
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            _ => return None,
        };
        out.push(tok);
        i += 1;
    }
    Some(out)
}

fn sci_digits_follow(bytes: &[u8], idx: usize) -> bool {
    match bytes.get(idx) {
        Some(b) if b.is_ascii_digit() => true,
        Some(b'+' | b'-') => bytes.get(idx + 1).is_some_and(u8::is_ascii_digit),
        _ => false,
    }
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
        _ => parse_power(tokens, pos),
    }
}

fn parse_power(tokens: &[Tok], pos: &mut usize) -> Option<ExactRat> {
    let base = parse_primary(tokens, pos)?;
    if tokens.get(*pos) == Some(&Tok::Caret) {
        *pos += 1;
        let rhs = parse_unary(tokens, pos)?;
        if rhs.den != 1 {
            return None;
        }
        let exp = i32::try_from(rhs.num).ok()?;
        return base.checked_pow_i32(exp);
    }
    Some(base)
}

fn parse_primary(tokens: &[Tok], pos: &mut usize) -> Option<ExactRat> {
    match tokens.get(*pos)? {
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

/// Seven-base SI dimensional vector (`M`, `L`, `T`, `I`, `Theta`, `N`, `J_v`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiDimension {
    /// Mass exponent (`kg`).
    pub mass: i8,
    /// Length exponent (`m`).
    pub length: i8,
    /// Time exponent (`s`).
    pub time: i8,
    /// Electric current exponent (`A`).
    pub current: i8,
    /// Thermodynamic temperature exponent (`K`).
    pub temp: i8,
    /// Amount of substance exponent (`mol`).
    pub amount: i8,
    /// Luminous intensity exponent (`cd`).
    pub luminous: i8,
}

impl SiDimension {
    /// Dimensionless zero vector.
    #[must_use]
    pub const fn dimensionless() -> Self {
        Self {
            mass: 0,
            length: 0,
            time: 0,
            current: 0,
            temp: 0,
            amount: 0,
            luminous: 0,
        }
    }

    /// Combines two unit dimensions under multiplication.
    #[must_use]
    pub fn checked_mul(self, rhs: Self) -> Option<Self> {
        Some(Self {
            mass: self.mass.checked_add(rhs.mass)?,
            length: self.length.checked_add(rhs.length)?,
            time: self.time.checked_add(rhs.time)?,
            current: self.current.checked_add(rhs.current)?,
            temp: self.temp.checked_add(rhs.temp)?,
            amount: self.amount.checked_add(rhs.amount)?,
            luminous: self.luminous.checked_add(rhs.luminous)?,
        })
    }

    /// Combines two unit dimensions under division.
    #[must_use]
    pub fn checked_div(self, rhs: Self) -> Option<Self> {
        Some(Self {
            mass: self.mass.checked_sub(rhs.mass)?,
            length: self.length.checked_sub(rhs.length)?,
            time: self.time.checked_sub(rhs.time)?,
            current: self.current.checked_sub(rhs.current)?,
            temp: self.temp.checked_sub(rhs.temp)?,
            amount: self.amount.checked_sub(rhs.amount)?,
            luminous: self.luminous.checked_sub(rhs.luminous)?,
        })
    }

    /// Scales every dimensional exponent by `exp`.
    #[must_use]
    pub fn checked_pow(self, exp: i8) -> Option<Self> {
        Some(Self {
            mass: self.mass.checked_mul(exp)?,
            length: self.length.checked_mul(exp)?,
            time: self.time.checked_mul(exp)?,
            current: self.current.checked_mul(exp)?,
            temp: self.temp.checked_mul(exp)?,
            amount: self.amount.checked_mul(exp)?,
            luminous: self.luminous.checked_mul(exp)?,
        })
    }
}

/// Parsed compound SI unit with exact dimensional signature and conversion factor to base SI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUnit {
    /// Dimensional exponents across base SI dimensions.
    pub dimension: SiDimension,
    /// Exact multiplicative scale factor converting 1 unit of this expression into base SI.
    pub scale_to_si: ExactRat,
    /// Canonical SI base-unit expression string (for example `"kg*m^2/s^2"`).
    pub canonical: String,
}

/// Parses an SI or compound derived unit string (`kg*m^2/s^2`, `g/cm^3`, `m s^-2`, `mL`, `N*m`).
#[must_use]
pub fn parse_si_unit(raw: &str) -> Option<ParsedUnit> {
    let cleaned = raw.trim().replace(['\u{00b7}', '\u{22c5}'], "*");
    if cleaned.is_empty() {
        return None;
    }

    let (num_parts, den_parts) = split_unit_num_den(&cleaned)?;
    let mut dim = SiDimension::dimensionless();
    let mut scale = ExactRat { num: 1, den: 1 };

    for (factor, is_den) in num_parts
        .into_iter()
        .map(|s| (s, false))
        .chain(den_parts.into_iter().map(|s| (s, true)))
    {
        let (f_dim, f_scale) = parse_unit_factor(&factor)?;
        if is_den {
            dim = dim.checked_div(f_dim)?;
            scale = scale.checked_div(f_scale)?;
        } else {
            dim = dim.checked_mul(f_dim)?;
            scale = scale.checked_mul(f_scale)?;
        }
    }

    Some(ParsedUnit {
        canonical: format_canonical_si(dim),
        dimension: dim,
        scale_to_si: scale,
    })
}

fn split_unit_num_den(cleaned: &str) -> Option<(Vec<String>, Vec<String>)> {
    let slash_count = cleaned.bytes().filter(|&b| b == b'/').count();
    if slash_count == 0 {
        return Some((split_unit_product_terms(cleaned)?, Vec::new()));
    }
    if slash_count == 1 {
        let (num_raw, den_raw) = cleaned.split_once('/')?;
        let num = split_unit_product_terms(num_raw.trim())?;
        let den_trimmed = den_raw.trim();
        let den_unwrapped = den_trimmed
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(den_trimmed);
        let den = split_unit_product_terms(den_unwrapped)?;
        return Some((num, den));
    }

    let mut num = Vec::new();
    let mut den = Vec::new();
    let mut first = true;
    for seg in cleaned.split('/') {
        let terms = split_unit_product_terms(seg.trim())?;
        if first {
            num.extend(terms);
            first = false;
        } else {
            den.extend(terms);
        }
    }
    Some((num, den))
}

fn split_unit_product_terms(s: &str) -> Option<Vec<String>> {
    if s.is_empty() {
        return None;
    }
    let mut terms = Vec::new();
    for chunk in s.split('*') {
        let t = chunk.trim();
        if t.is_empty() {
            return None;
        }
        for ws_tok in t.split_whitespace() {
            terms.push(ws_tok.to_owned());
        }
    }
    if terms.is_empty() { None } else { Some(terms) }
}

fn parse_unit_factor(factor: &str) -> Option<(SiDimension, ExactRat)> {
    let (sym, exp) = if let Some((left, right)) = factor.split_once('^') {
        let e = right.trim().parse::<i8>().ok()?;
        if e == 0 || e.unsigned_abs() > 6 {
            return None;
        }
        (left.trim(), e)
    } else {
        (factor.trim(), 1_i8)
    };
    let (base_dim, base_scale) = lookup_si_unit(sym)?;
    let dim = base_dim.checked_pow(exp)?;
    let scale = base_scale.checked_pow_i32(i32::from(exp))?;
    Some((dim, scale))
}

const fn si_dim(
    mass: i8,
    length: i8,
    time: i8,
    current: i8,
    temp: i8,
    amount: i8,
    luminous: i8,
) -> SiDimension {
    SiDimension {
        mass,
        length,
        time,
        current,
        temp,
        amount,
        luminous,
    }
}

fn lookup_si_unit(sym: &str) -> Option<(SiDimension, ExactRat)> {
    let rat = |n: i128, d: i128| ExactRat::new(n, d);
    let (dim, scale_opt) = match sym {
        "1" => (SiDimension::dimensionless(), rat(1, 1)),
        "kg" | "KG" => (si_dim(1, 0, 0, 0, 0, 0, 0), rat(1, 1)),
        "g" => (si_dim(1, 0, 0, 0, 0, 0, 0), rat(1, 1_000)),
        "mg" => (si_dim(1, 0, 0, 0, 0, 0, 0), rat(1, 1_000_000)),
        "ug" => (si_dim(1, 0, 0, 0, 0, 0, 0), rat(1, 1_000_000_000)),
        "m" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1, 1)),
        "km" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1_000, 1)),
        "cm" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1, 100)),
        "mm" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1, 1_000)),
        "um" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1, 1_000_000)),
        "nm" => (si_dim(0, 1, 0, 0, 0, 0, 0), rat(1, 1_000_000_000)),
        "s" | "sec" => (si_dim(0, 0, 1, 0, 0, 0, 0), rat(1, 1)),
        "ms" => (si_dim(0, 0, 1, 0, 0, 0, 0), rat(1, 1_000)),
        "us" => (si_dim(0, 0, 1, 0, 0, 0, 0), rat(1, 1_000_000)),
        "min" => (si_dim(0, 0, 1, 0, 0, 0, 0), rat(60, 1)),
        "h" | "hr" => (si_dim(0, 0, 1, 0, 0, 0, 0), rat(3_600, 1)),
        "L" | "l" => (si_dim(0, 3, 0, 0, 0, 0, 0), rat(1, 1_000)),
        "mL" | "ml" => (si_dim(0, 3, 0, 0, 0, 0, 0), rat(1, 1_000_000)),
        "uL" | "ul" => (si_dim(0, 3, 0, 0, 0, 0, 0), rat(1, 1_000_000_000)),
        "N" => (si_dim(1, 1, -2, 0, 0, 0, 0), rat(1, 1)),
        "kN" => (si_dim(1, 1, -2, 0, 0, 0, 0), rat(1_000, 1)),
        "J" => (si_dim(1, 2, -2, 0, 0, 0, 0), rat(1, 1)),
        "kJ" | "kj" => (si_dim(1, 2, -2, 0, 0, 0, 0), rat(1_000, 1)),
        "W" => (si_dim(1, 2, -3, 0, 0, 0, 0), rat(1, 1)),
        "kW" | "kw" => (si_dim(1, 2, -3, 0, 0, 0, 0), rat(1_000, 1)),
        "MW" | "mw" => (si_dim(1, 2, -3, 0, 0, 0, 0), rat(1_000_000, 1)),
        "Pa" | "pa" => (si_dim(1, -1, -2, 0, 0, 0, 0), rat(1, 1)),
        "kPa" | "kpa" => (si_dim(1, -1, -2, 0, 0, 0, 0), rat(1_000, 1)),
        "MPa" | "mpa" => (si_dim(1, -1, -2, 0, 0, 0, 0), rat(1_000_000, 1)),
        "Hz" | "hz" => (si_dim(0, 0, -1, 0, 0, 0, 0), rat(1, 1)),
        "kHz" | "khz" => (si_dim(0, 0, -1, 0, 0, 0, 0), rat(1_000, 1)),
        "MHz" | "mhz" => (si_dim(0, 0, -1, 0, 0, 0, 0), rat(1_000_000, 1)),
        "mol" => (si_dim(0, 0, 0, 0, 0, 1, 0), rat(1, 1)),
        "mmol" => (si_dim(0, 0, 0, 0, 0, 1, 0), rat(1, 1_000)),
        "K" => (si_dim(0, 0, 0, 0, 1, 0, 0), rat(1, 1)),
        "A" => (si_dim(0, 0, 0, 1, 0, 0, 0), rat(1, 1)),
        "mA" => (si_dim(0, 0, 0, 1, 0, 0, 0), rat(1, 1_000)),
        "C" => (si_dim(0, 0, 1, 1, 0, 0, 0), rat(1, 1)),
        "V" => (si_dim(1, 2, -3, -1, 0, 0, 0), rat(1, 1)),
        "mV" => (si_dim(1, 2, -3, -1, 0, 0, 0), rat(1, 1_000)),
        "Ohm" | "ohm" | "\u{03a9}" => (si_dim(1, 2, -3, -2, 0, 0, 0), rat(1, 1)),
        "cd" => (si_dim(0, 0, 0, 0, 0, 0, 1), rat(1, 1)),
        _ => return None,
    };
    Some((dim, scale_opt?))
}

fn format_canonical_si(dim: SiDimension) -> String {
    let axes = [
        ("kg", dim.mass),
        ("m", dim.length),
        ("s", dim.time),
        ("A", dim.current),
        ("K", dim.temp),
        ("mol", dim.amount),
        ("cd", dim.luminous),
    ];
    let mut num = Vec::new();
    let mut den = Vec::new();
    for (name, exp) in axes {
        if exp > 0 {
            if exp == 1 {
                num.push(name.to_owned());
            } else {
                num.push(format!("{name}^{exp}"));
            }
        } else if exp < 0 {
            let abs_e = -exp;
            if abs_e == 1 {
                den.push(name.to_owned());
            } else {
                den.push(format!("{name}^{abs_e}"));
            }
        }
    }
    if num.is_empty() && den.is_empty() {
        return "1".into();
    }
    let left = if num.is_empty() {
        "1".into()
    } else {
        num.join("*")
    };
    if den.is_empty() {
        left
    } else if den.len() == 1 {
        format!("{left}/{}", den[0])
    } else {
        format!("{left}/({})", den.join("*"))
    }
}

/// Checks whether two unit expressions have identical SI base dimensions.
#[must_use]
pub fn are_dimensionally_compatible(unit_a: &str, unit_b: &str) -> Option<bool> {
    let a = parse_si_unit(unit_a)?;
    let b = parse_si_unit(unit_b)?;
    Some(a.dimension == b.dimension)
}

/// Converts an exact rational `value` from `from_unit` into `to_unit` when dimensionally compatible.
#[must_use]
pub fn convert_si_quantity(value: ExactRat, from_unit: &str, to_unit: &str) -> Option<ExactRat> {
    let from = parse_si_unit(from_unit)?;
    let to = parse_si_unit(to_unit)?;
    if from.dimension != to.dimension {
        return None;
    }
    value
        .checked_mul(from.scale_to_si)?
        .checked_div(to.scale_to_si)
}

/// Dimensional + significant-figure verification outcome for [`verify_quantity_dimensional`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DimensionalCheckResult {
    /// Whether the numeric quantity (converted when needed) matches `expected_exact`.
    pub value_ok: bool,
    /// Whether unit string matched `required_unit` directly up to spacing/case.
    pub unit_exact: bool,
    /// Whether `reported_unit` and `required_unit` share identical SI base dimensions.
    pub dimension_ok: bool,
    /// Whether significant figures match `required_sig_figs` when required.
    pub sig_figs_ok: bool,
    /// Exact converted value in `required_unit`, if dimensionally valid.
    pub converted_value: Option<ExactRat>,
    /// Human-readable verification diagnostic.
    pub detail: String,
}

impl DimensionalCheckResult {
    /// Returns `true` when value, SI dimensions, and significant figures all pass.
    #[must_use]
    pub const fn is_verified(&self) -> bool {
        self.value_ok && self.dimension_ok && self.sig_figs_ok
    }
}

/// Verifies `reported_value` + `reported_unit` against `expected_exact` in `required_unit`
/// while performing exact SI dimensional conversion when units differ cleanly (for example `g/cm^3`
/// vs `kg/m^3`, or `N*m` vs `J`).
#[must_use]
pub fn verify_quantity_dimensional(
    reported_value: &str,
    reported_unit: &str,
    expected_exact: ExactRat,
    required_unit: &str,
    required_sig_figs: Option<usize>,
) -> DimensionalCheckResult {
    let unit_exact = normalize_unit(reported_unit) == normalize_unit(required_unit);
    let actual_sf = count_significant_figures(reported_value);
    let sig_figs_ok = required_sig_figs.is_none_or(|req| actual_sf == Some(req));
    let Some(rep) = ExactRat::parse(reported_value) else {
        return DimensionalCheckResult {
            value_ok: false,
            unit_exact,
            dimension_ok: unit_exact,
            sig_figs_ok,
            converted_value: None,
            detail: format!("could not parse numeric quantity '{reported_value}'"),
        };
    };

    let (dimension_ok, converted_value) = if unit_exact {
        (true, Some(rep))
    } else if let Some(conv) = convert_si_quantity(rep, reported_unit, required_unit) {
        (true, Some(conv))
    } else {
        (false, None)
    };

    let value_ok = converted_value.is_some_and(|conv| {
        let expected_f = expected_exact.to_f64();
        let target = required_sig_figs.map_or(expected_f, |sf| round_to_sig_figs(expected_f, sf));
        let tol = (target.abs() * 1e-6).max(1e-9);
        (conv.to_f64() - target).abs() <= tol
    });

    let detail = format!(
        "value_ok={value_ok}, unit_exact={unit_exact}, dimension_ok={dimension_ok} ('{reported_unit}' vs '{required_unit}'), sig_figs_ok={sig_figs_ok}"
    );
    DimensionalCheckResult {
        value_ok,
        unit_exact,
        dimension_ok,
        sig_figs_ok,
        converted_value,
        detail,
    }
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
