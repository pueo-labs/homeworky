//! Cell dependency tracing, non-table source passage anchoring, and exact-rational
//! display-rounding vs real-discrepancy classification for inventory tables.

use super::{
    CellRef, PrecedentLink, TableSelection, compare_tables_with_policy, fence_marker, format_rat,
    is_pipe_table_line,
};
use crate::{checks::ExactRat, json::JsonValue as Json};

/// Maximum prose passages attached to one inspected cell.
const MAX_PASSAGES_PER_CELL: usize = 8;
/// Maximum display characters in a passage excerpt.
const MAX_EXCERPT_CHARS: usize = 160;

/// Policy controlling whether displayed-precision half-ULP rounding is accepted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoundingPolicy {
    /// Require exact rational equality (default contract).
    #[default]
    Exact,
    /// Accept genuine rounding from higher exact precision to fewer displayed decimal places
    /// (`|displayed - expected| <= 0.5 * 10^(-displayed_places)`), while still surfacing
    /// `exact_match: false` and rejecting same-precision off-by-one or stale discrepancies.
    DisplayedPrecision,
}

impl RoundingPolicy {
    /// Canonical lowercase label used in CLI flags and JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::DisplayedPrecision => "display-rounding",
        }
    }

    /// Parses a `--tolerance` CLI argument value.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "exact" => Some(Self::Exact),
            "display-rounding" => Some(Self::DisplayedPrecision),
            _ => None,
        }
    }
}

/// Classification of the numeric relationship between a displayed cell and its exact expected value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscrepancyKind {
    /// Displayed value equals exact rational expected value (`delta == 0`).
    ExactMatch,
    /// Displayed value has fewer decimal places than the exact expected value and lies
    /// within half an ULP of the displayed precision (`|delta| <= 0.5 * 10^(-places)`).
    WithinDisplayRounding,
    /// Displayed value diverges beyond display rounding or disagrees at the same/higher precision.
    RealDiscrepancy,
}

impl DiscrepancyKind {
    /// Canonical lowercase identifier used in JSON and text output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExactMatch => "exact_match",
            Self::WithinDisplayRounding => "within_display_rounding",
            Self::RealDiscrepancy => "real_discrepancy",
        }
    }
}

/// Exact-rational discrepancy diagnostic for one displayed result cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscrepancyDetail {
    /// Exact classification (`exact_match`, `within_display_rounding`, or `real_discrepancy`).
    pub kind: DiscrepancyKind,
    /// Signed exact difference `displayed - expected`, formatted in the table's decimal mark.
    pub delta: String,
    /// Exact fractional places needed to represent the unrounded expected value (`0..=6`).
    pub expected_decimal_places: usize,
    /// Fractional places displayed in the draft cell (`0..=6`).
    pub displayed_decimal_places: usize,
}

impl DiscrepancyDetail {
    /// Returns `true` when `displayed == expected` exactly.
    #[must_use]
    pub const fn is_exact(&self) -> bool {
        matches!(self.kind, DiscrepancyKind::ExactMatch)
    }

    /// Returns `true` when `displayed != expected` yet falls strictly within display rounding.
    #[must_use]
    pub const fn is_within_display_rounding(&self) -> bool {
        matches!(self.kind, DiscrepancyKind::WithinDisplayRounding)
    }

    /// Returns `true` when this result is accepted under `policy`.
    #[must_use]
    pub const fn accepted_by(&self, policy: RoundingPolicy) -> bool {
        match policy {
            RoundingPolicy::Exact => self.is_exact(),
            RoundingPolicy::DisplayedPrecision => {
                self.is_exact() || self.is_within_display_rounding()
            }
        }
    }

    /// Serializes this discrepancy diagnostic to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::Object(vec![
            ("kind".into(), Json::string(self.kind.as_str())),
            ("delta".into(), Json::string(&self.delta)),
            ("exact_match".into(), Json::Bool(self.is_exact())),
            (
                "within_display_rounding".into(),
                Json::Bool(self.is_within_display_rounding()),
            ),
            (
                "expected_decimal_places".into(),
                Json::u64(self.expected_decimal_places as u64),
            ),
            (
                "displayed_decimal_places".into(),
                Json::u64(self.displayed_decimal_places as u64),
            ),
        ])
    }
}

/// Reference to a non-table prose passage in the source document that mentions a cell's key
/// alongside one of its numeric input values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePassageRef {
    /// 1-based line number in the source document.
    pub line: usize,
    /// Matched numeric tokens on that line (verbatim from the source prose).
    pub matched_values: Vec<String>,
    /// Sanitized bounded excerpt of the source prose line.
    pub excerpt: String,
}

impl SourcePassageRef {
    /// Serializes this source passage reference to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::Object(vec![
            ("line".into(), Json::u64(self.line as u64)),
            (
                "matched_values".into(),
                Json::Array(self.matched_values.iter().map(Json::string).collect()),
            ),
            ("excerpt".into(), Json::string(&self.excerpt)),
        ])
    }
}

/// Focused dependency trace for one selected draft cell (`--cell KEY`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellDependencyTrace {
    /// Selected item key or `"Total"`.
    pub key: String,
    /// Detected language code (`"en"`, `"fr"`, or `"es"`).
    pub language: &'static str,
    /// Shared alphabetic unit.
    pub unit: String,
    /// Supported arithmetic operation.
    pub operation: &'static str,
    /// Rounding policy applied when evaluating `matches`.
    pub tolerance: RoundingPolicy,
    /// Exact expected value formatted in the table's decimal style.
    pub expected: String,
    /// Displayed draft result cell.
    pub displayed: CellRef,
    /// Discrepancy diagnostic separating exact match, display rounding, and real discrepancy.
    pub discrepancy: DiscrepancyDetail,
    /// Whether draft inputs match source inputs.
    pub inputs_match: bool,
    /// Whether the selected cell satisfies the relation under `tolerance`.
    pub matches: bool,
    /// Direct source `[opening, used]` cells for an item row.
    pub source_inputs: Option<[CellRef; 2]>,
    /// Draft `[opening, used]` cells for an item row.
    pub draft_inputs: Option<[CellRef; 2]>,
    /// Contributing source item precedents for a `Total` row.
    pub precedents: Vec<PrecedentLink>,
    /// Downstream dependent cell keys inside the draft table (for example `["Total"]`).
    pub dependents: Vec<String>,
    /// Supporting non-table prose passages in the source document.
    pub source_passages: Vec<SourcePassageRef>,
}

/// Evaluates exact-rational discrepancy and half-ULP display rounding between `expected`
/// and `displayed`.
#[must_use]
pub(crate) fn classify_discrepancy(
    expected: ExactRat,
    displayed: ExactRat,
    displayed_places: usize,
    language: usize,
) -> DiscrepancyDetail {
    let expected_places = effective_decimal_places(expected);
    let Some(diff) = displayed.checked_sub(expected) else {
        return DiscrepancyDetail {
            kind: DiscrepancyKind::RealDiscrepancy,
            delta: "overflow".into(),
            expected_decimal_places: expected_places,
            displayed_decimal_places: displayed_places,
        };
    };
    if diff.num == 0 {
        return DiscrepancyDetail {
            kind: DiscrepancyKind::ExactMatch,
            delta: "0".into(),
            expected_decimal_places: expected_places,
            displayed_decimal_places: displayed_places,
        };
    }

    let abs_diff = ExactRat {
        num: diff.num.abs(),
        den: diff.den,
    };
    let sign = if diff.num < 0 { "-" } else { "+" };
    let delta = format!("{sign}{}", format_rat(abs_diff, language));

    let within_rounding = if displayed_places < expected_places && displayed_places <= 6 {
        let scale = 10_i128.pow(u32::try_from(displayed_places).unwrap_or(0));
        abs_diff
            .num
            .checked_mul(2 * scale)
            .is_some_and(|lhs| lhs <= abs_diff.den)
    } else {
        false
    };

    let kind = if within_rounding {
        DiscrepancyKind::WithinDisplayRounding
    } else {
        DiscrepancyKind::RealDiscrepancy
    };

    DiscrepancyDetail {
        kind,
        delta,
        expected_decimal_places: expected_places,
        displayed_decimal_places: displayed_places,
    }
}

fn effective_decimal_places(value: ExactRat) -> usize {
    let scaled = (value.num.abs() * 1_000_000) / value.den;
    let frac = format!("{:06}", scaled % 1_000_000);
    frac.trim_end_matches('0').len()
}

/// Finds non-table prose lines in `source_text` referencing `key` alongside any of `target_values`.
#[must_use]
pub(crate) fn find_source_passages(
    source_text: &str,
    key: &str,
    target_values: &[ExactRat],
) -> Vec<SourcePassageRef> {
    let folded_key = fold_key_for_search(key);
    if folded_key.is_empty() || target_values.is_empty() {
        return Vec::new();
    }
    let is_total = key == "Total";
    let mut passages = Vec::new();
    let mut open_fence: Option<(u8, usize)> = None;

    for (idx, line) in source_text.lines().enumerate() {
        let line_no = idx + 1;
        if let Some((ch, min_len)) = open_fence {
            let trimmed = line.trim();
            if trimmed.len() >= min_len && trimmed.bytes().all(|b| b == ch) {
                open_fence = None;
            }
            continue;
        }
        if let Some(fence) = fence_marker(line) {
            open_fence = Some(fence);
            continue;
        }
        if is_pipe_table_line(line) || line.trim().is_empty() {
            continue;
        }

        let folded_line = fold_key_for_search(line);
        let key_hit = if is_total {
            contains_whole_token(&folded_line, "total")
                || contains_whole_token(&folded_line, "somme")
                || contains_whole_token(&folded_line, "bilan")
        } else {
            contains_whole_token(&folded_line, &folded_key)
        };
        if !key_hit {
            continue;
        }

        let matched_values = extract_matching_numeric_tokens(line, target_values);
        if matched_values.is_empty() {
            continue;
        }

        passages.push(SourcePassageRef {
            line: line_no,
            matched_values,
            excerpt: sanitize_excerpt(line),
        });
        if passages.len() >= MAX_PASSAGES_PER_CELL {
            break;
        }
    }
    passages
}

/// Traces upstream input cells, downstream dependents, discrepancy classification, and
/// supporting non-table source passages for one selected draft cell (`target_key`).
///
/// # Errors
///
/// Returns an error string when either table is invalid/ambiguous or `target_key` does not exist.
pub fn trace_cell_dependencies(
    source: &str,
    draft: &str,
    selection: TableSelection,
    target_key: &str,
    tolerance: RoundingPolicy,
) -> Result<CellDependencyTrace, String> {
    let report = compare_tables_with_policy(source, draft, selection, tolerance)?;
    let row = report
        .relations
        .into_iter()
        .find(|r| r.key == target_key)
        .ok_or_else(|| format!("Selected cell key '{target_key}' not found in table"))?;
    Ok(CellDependencyTrace {
        key: row.key,
        language: report.language,
        unit: report.unit,
        operation: row.operation,
        tolerance,
        expected: row.expected,
        displayed: row.displayed,
        discrepancy: row.discrepancy,
        inputs_match: row.inputs_match,
        matches: row.matches,
        source_inputs: row.source_inputs,
        draft_inputs: row.draft_inputs,
        precedents: row.precedents,
        dependents: row.dependents,
        source_passages: row.source_passages,
    })
}

fn fold_key_for_search(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let mapped = match ch {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => {
                'a'
            }
            'Ç' | 'ç' => 'c',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ñ' | 'ñ' => 'n',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
            other => other.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

fn contains_whole_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let left_ok = haystack[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let right_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn extract_matching_numeric_tokens(line: &str, targets: &[ExactRat]) -> Vec<String> {
    let mut matched = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i + 1 < bytes.len()
            && (bytes[i] == b'.' || bytes[i] == b',')
            && bytes[i + 1].is_ascii_digit()
        {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
        let token = &line[start..i];
        let normalized = token.replace(',', ".");
        let places = normalized.split_once('.').map_or(0, |(_, frac)| frac.len());
        if let Some(parsed) = ExactRat::parse(&normalized)
            && targets.iter().any(|&t| {
                parsed == t
                    || classify_discrepancy(t, parsed, places, 0).is_within_display_rounding()
            })
            && !matched.iter().any(|m| m == token)
        {
            matched.push(token.to_owned());
        }
    }
    matched
}

fn sanitize_excerpt(line: &str) -> String {
    let cleaned: String = line
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if cleaned.chars().count() <= MAX_EXCERPT_CHARS {
        cleaned
    } else {
        let mut prefix: String = cleaned.chars().take(MAX_EXCERPT_CHARS - 3).collect();
        prefix.push_str("...");
        prefix
    }
}
