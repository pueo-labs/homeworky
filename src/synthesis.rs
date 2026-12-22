//! Structured thematic Evidence Matrix and deterministic cross-source contradiction
//! synthesis (`Issue #26`, zero external dependencies).
//!
//! Organizes retrieved source evidence across assignment tasks/themes and detects
//! cross-source numeric divergence (respecting exact SI unit equivalences via
//! [`crate::checks::convert_si_quantity`]), explicit negation polarity conflicts,
//! and opposing directional/modal claims before Stage 3 outlining and Stage 4 drafting.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::checks::{ExactRat, convert_si_quantity};
use crate::json::{self, JsonValue};
use crate::passages::{extract_si_quantities, retrieve_relevant_passages};
use crate::paths::{JobLayout, MAX_TEXT_FILE_BYTES, read_bounded_text_file, write_atomic};
use crate::schema::Requirements;
use crate::sources::{SourceRecord, extract_cited_source_ids};

/// Kind of cross-source disagreement identified within a thematic Evidence Matrix row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Two sources report non-equivalent non-year quantitative measurements on the same theme.
    NumericDivergence,
    /// One source explicitly negates a finding while another affirms positive support on the theme.
    PolarityConflict,
    /// Two sources assert opposite directional, modal, or temporal relations on the theme.
    DirectionalConflict,
}

impl ConflictKind {
    /// Stable lowercase identifier for JSON and Markdown artifacts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NumericDivergence => "numeric_divergence",
            Self::PolarityConflict => "polarity_conflict",
            Self::DirectionalConflict => "directional_conflict",
        }
    }

    /// Parses a serialized [`ConflictKind`] string back into an enum variant.
    #[must_use]
    pub fn from_str_name(raw: &str) -> Option<Self> {
        match raw.trim() {
            "numeric_divergence" => Some(Self::NumericDivergence),
            "polarity_conflict" => Some(Self::PolarityConflict),
            "directional_conflict" => Some(Self::DirectionalConflict),
            _ => None,
        }
    }
}

/// Extracted evidence from one source aligned to a theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceClaimCell {
    /// Source citation ID (for example `"S1"`).
    pub source_id: String,
    /// Section and paragraph locator within that source.
    pub locator: String,
    /// Bounded textual evidence snippet.
    pub snippet: String,
    /// Normalized non-year numeric tokens present in the snippet.
    pub numbers: Vec<String>,
    /// Extracted `(ExactRat, unit)` pairs when SI units are attached.
    pub si_quantities: Vec<(ExactRat, String)>,
    /// Coarse polarity: `-1` explicit negation finding, `+1` affirmative finding, `0` neutral.
    pub polarity: i8,
}

impl SourceClaimCell {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("source_id".into(), JsonValue::string(&self.source_id)),
            ("locator".into(), JsonValue::string(&self.locator)),
            ("snippet".into(), JsonValue::string(&self.snippet)),
            (
                "numbers".into(),
                JsonValue::Array(self.numbers.iter().map(JsonValue::string).collect()),
            ),
            ("polarity".into(), JsonValue::i64(i64::from(self.polarity))),
        ])
    }
}

/// One detected cross-source conflict within a thematic row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceConflict {
    /// Assignment task or theme where both sources appear.
    pub theme: String,
    /// First source ID.
    pub source_a: String,
    /// Second source ID.
    pub source_b: String,
    /// Disagreement category.
    pub kind: ConflictKind,
    /// Concise factual description of the conflict.
    pub detail: String,
}

impl EvidenceConflict {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("theme".into(), JsonValue::string(&self.theme)),
            ("source_a".into(), JsonValue::string(&self.source_a)),
            ("source_b".into(), JsonValue::string(&self.source_b)),
            ("kind".into(), JsonValue::string(self.kind.as_str())),
            ("detail".into(), JsonValue::string(&self.detail)),
        ])
    }
}

/// One thematic row pairing retrieved source cells with pairwise conflict checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceMatrixRow {
    /// Task or brief theme description.
    pub theme: String,
    /// Distinct per-source aligned cells.
    pub cells: Vec<SourceClaimCell>,
    /// Pairwise cross-source conflicts detected on this theme.
    pub conflicts: Vec<EvidenceConflict>,
}

impl EvidenceMatrixRow {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("theme".into(), JsonValue::string(&self.theme)),
            (
                "cells".into(),
                JsonValue::Array(self.cells.iter().map(SourceClaimCell::to_json).collect()),
            ),
            (
                "conflicts".into(),
                JsonValue::Array(
                    self.conflicts
                        .iter()
                        .map(EvidenceConflict::to_json)
                        .collect(),
                ),
            ),
        ])
    }
}

/// Complete multi-source Evidence Matrix for a job workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceMatrix {
    /// Thematic rows derived from requirements.
    pub rows: Vec<EvidenceMatrixRow>,
    /// Total cross-source conflicts across all themes.
    pub total_conflicts: usize,
}

impl EvidenceMatrix {
    /// Serializes to JSON for `research/evidence-matrix.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "total_conflicts".into(),
                JsonValue::u64(self.total_conflicts as u64),
            ),
            (
                "rows".into(),
                JsonValue::Array(self.rows.iter().map(EvidenceMatrixRow::to_json).collect()),
            ),
        ])
    }

    /// Renders a clean Markdown evidence table + conflict summary for `research/evidence-matrix.md`.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Thematic Evidence Matrix");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Themes analyzed: {} | Cross-source conflicts flagged: {}",
            self.rows.len(),
            self.total_conflicts
        );
        for row in &self.rows {
            let _ = writeln!(out);
            let _ = writeln!(out, "## {}", row.theme);
            for cell in &row.cells {
                let _ = writeln!(
                    out,
                    "- [{}] ({}): {}",
                    cell.source_id, cell.locator, cell.snippet
                );
            }
            for c in &row.conflicts {
                let _ = writeln!(
                    out,
                    "- CONFLICT [{}] [{}] vs [{}]: {}",
                    c.kind.as_str(),
                    c.source_a,
                    c.source_b,
                    c.detail
                );
            }
        }
        out
    }
}

/// Builds a deterministic thematic [`EvidenceMatrix`] from `reqs` and indexed `sources`.
#[must_use]
pub fn build_evidence_matrix(
    work_dir: &Path,
    reqs: &Requirements,
    sources: &[SourceRecord],
) -> EvidenceMatrix {
    const MAX_THEMES: usize = 8;
    const PASSAGE_BUDGET_CHARS: usize = 3_600;

    if sources.is_empty() {
        return EvidenceMatrix {
            rows: Vec::new(),
            total_conflicts: 0,
        };
    }

    let mut themes: Vec<String> = reqs
        .tasks
        .iter()
        .take(MAX_THEMES)
        .map(|t| t.description.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if themes.is_empty() && !reqs.title.trim().is_empty() {
        themes.push(reqs.title.trim().to_owned());
    }

    let mut rows = Vec::with_capacity(themes.len());
    let mut total_conflicts = 0usize;
    for theme in themes {
        let passages =
            retrieve_relevant_passages(work_dir, sources, &theme, PASSAGE_BUDGET_CHARS, true);
        let mut seen_ids = HashSet::new();
        let mut cells = Vec::new();
        for p in passages {
            if seen_ids.insert(p.source_id.clone()) {
                cells.push(build_cell(&p.source_id, &p.locator, &p.text));
            }
        }
        let conflicts = detect_row_conflicts(&theme, &cells);
        total_conflicts += conflicts.len();
        rows.push(EvidenceMatrixRow {
            theme,
            cells,
            conflicts,
        });
    }

    EvidenceMatrix {
        rows,
        total_conflicts,
    }
}

fn build_cell(source_id: &str, locator: &str, text: &str) -> SourceClaimCell {
    let snippet: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(220)
        .collect();
    let si_quantities: Vec<(ExactRat, String)> = extract_si_quantities(text)
        .into_iter()
        .map(|(_, val, unit)| (val, unit))
        .collect();
    let numbers = extract_non_year_numbers(text);
    let polarity = classify_polarity(text);
    SourceClaimCell {
        source_id: source_id.to_owned(),
        locator: locator.to_owned(),
        snippet,
        numbers,
        si_quantities,
        polarity,
    }
}

fn extract_non_year_numbers(text: &str) -> Vec<String> {
    let mut nums = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = String::new();
    let mut prev_char: Option<char> = None;
    let mut skip_unit_exp = false;
    let flush = |raw: &str, seen: &mut HashSet<String>, nums: &mut Vec<String>| {
        let clean = raw.trim_matches(|c| c == '.' || c == ',').replace(',', "");
        if clean.is_empty() || !clean.chars().any(|c| c.is_ascii_digit()) {
            return;
        }
        let norm = normalize_num_str(&clean);
        if norm.len() == 4
            && let Ok(yr) = norm.parse::<u16>()
            && (1900..=2100).contains(&yr)
        {
            return;
        }
        if seen.insert(norm.clone()) {
            nums.push(norm);
        }
    };
    for ch in text.chars() {
        if skip_unit_exp {
            if ch.is_ascii_digit() || (prev_char == Some('^') && ch == '-') {
                prev_char = Some(ch);
                continue;
            }
            skip_unit_exp = false;
        }
        if ch == '^' && prev_char.is_some_and(|c| c.is_ascii_alphabetic()) {
            if !cur.is_empty() {
                flush(&cur, &mut seen, &mut nums);
                cur.clear();
            }
            skip_unit_exp = true;
            prev_char = Some(ch);
            continue;
        }
        if ch.is_ascii_digit() || ((ch == '.' || ch == ',') && !cur.is_empty()) {
            cur.push(ch);
        } else if !cur.is_empty() {
            flush(&cur, &mut seen, &mut nums);
            cur.clear();
        }
        prev_char = Some(ch);
    }
    if !cur.is_empty() {
        flush(&cur, &mut seen, &mut nums);
    }
    nums
}

fn normalize_num_str(no_commas: &str) -> String {
    if let Some((whole, frac)) = no_commas.split_once('.') {
        let trimmed = frac.trim_end_matches('0');
        if trimmed.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{trimmed}")
        }
    } else {
        no_commas.to_owned()
    }
}

fn classify_polarity(text: &str) -> i8 {
    let lower = text.to_ascii_lowercase();
    let has_neg = [
        "no effect",
        "not observed",
        "not detected",
        "not found",
        "no significant",
        "no difference",
        "never",
        "cannot",
        "prohibited",
        "forbidden",
    ]
    .iter()
    .any(|cue| lower.contains(cue));
    if has_neg {
        return -1;
    }
    let words: HashSet<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has_pos = [
        "increase",
        "increased",
        "increases",
        "allowed",
        "permitted",
        "showed",
        "found",
        "measured",
        "reached",
        "rose",
        "confirmed",
    ]
    .iter()
    .any(|w| words.contains(w));
    i8::from(has_pos)
}

fn detect_row_conflicts(theme: &str, cells: &[SourceClaimCell]) -> Vec<EvidenceConflict> {
    let mut conflicts = Vec::new();
    for i in 0..cells.len() {
        for j in (i + 1)..cells.len() {
            let a = &cells[i];
            let b = &cells[j];
            if a.source_id == b.source_id {
                continue;
            }
            if (a.polarity == -1 && b.polarity == 1) || (a.polarity == 1 && b.polarity == -1) {
                conflicts.push(EvidenceConflict {
                    theme: theme.to_owned(),
                    source_a: a.source_id.clone(),
                    source_b: b.source_id.clone(),
                    kind: ConflictKind::PolarityConflict,
                    detail: format!(
                        "[{}] and [{}] report opposing affirmative/negated findings.",
                        a.source_id, b.source_id
                    ),
                });
            }
            if let Some(dir_detail) = directional_mismatch(&a.snippet, &b.snippet) {
                conflicts.push(EvidenceConflict {
                    theme: theme.to_owned(),
                    source_a: a.source_id.clone(),
                    source_b: b.source_id.clone(),
                    kind: ConflictKind::DirectionalConflict,
                    detail: format!(
                        "[{}] vs [{}] directional reversal ({dir_detail}).",
                        a.source_id, b.source_id
                    ),
                });
            }
            if let Some(num_detail) = numeric_divergence_detail(a, b) {
                conflicts.push(EvidenceConflict {
                    theme: theme.to_owned(),
                    source_a: a.source_id.clone(),
                    source_b: b.source_id.clone(),
                    kind: ConflictKind::NumericDivergence,
                    detail: num_detail,
                });
            }
        }
    }
    conflicts
}

fn directional_mismatch(text_a: &str, text_b: &str) -> Option<&'static str> {
    const PAIRS: &[(&str, &[&str], &[&str])] = &[
        (
            "increase/decrease",
            &[
                "increase",
                "increased",
                "increases",
                "rose",
                "higher",
                "grew",
            ],
            &[
                "decrease",
                "decreased",
                "decreases",
                "fell",
                "dropped",
                "declined",
                "lower",
                "reduced",
            ],
        ),
        (
            "allowed/prohibited",
            &["allowed", "allows", "permitted", "permits", "legal"],
            &["prohibited", "prohibits", "banned", "forbidden", "illegal"],
        ),
        (
            "before/after",
            &["before", "prior", "preceded"],
            &["after", "subsequent"],
        ),
    ];

    let words = |s: &str| -> HashSet<String> {
        s.to_ascii_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let wa = words(text_a);
    let wb = words(text_b);
    for (label, side_a, side_b) in PAIRS {
        let a_hi = side_a.iter().any(|w| wa.contains(*w));
        let a_lo = side_b.iter().any(|w| wa.contains(*w));
        let b_hi = side_a.iter().any(|w| wb.contains(*w));
        let b_lo = side_b.iter().any(|w| wb.contains(*w));
        if (a_hi && !a_lo && b_lo && !b_hi) || (a_lo && !a_hi && b_hi && !b_lo) {
            return Some(label);
        }
    }
    None
}

fn numeric_divergence_detail(a: &SourceClaimCell, b: &SourceClaimCell) -> Option<String> {
    if a.numbers.is_empty() || b.numbers.is_empty() {
        return None;
    }
    let direct_overlap = a.numbers.iter().any(|na| {
        let ra = ExactRat::parse(na);
        b.numbers
            .iter()
            .any(|nb| na == nb || (ra.is_some() && ra == ExactRat::parse(nb)))
    });
    if direct_overlap {
        return None;
    }
    let si_match = a.si_quantities.iter().any(|(va, ua)| {
        b.si_quantities
            .iter()
            .any(|(vb, ub)| convert_si_quantity(*va, ua, ub) == Some(*vb))
    });
    if si_match {
        return None;
    }
    Some(format!(
        "[{}] reports ({}) vs [{}] reports ({}).",
        a.source_id,
        a.numbers.join(", "),
        b.source_id,
        b.numbers.join(", ")
    ))
}

/// Writes `research/evidence-matrix.json` and `research/evidence-matrix.md` atomically.
///
/// # Errors
///
/// Returns an `io::Error` if writing to `work/<job-id>/research/` fails.
pub fn write_evidence_matrix(
    layout: &JobLayout,
    matrix: &EvidenceMatrix,
) -> io::Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(layout.research_dir())?;
    let json_path = layout.research_dir().join("evidence-matrix.json");
    let md_path = layout.research_dir().join("evidence-matrix.md");
    write_atomic(&json_path, matrix.to_json().to_pretty_string().as_bytes())?;
    write_atomic(&md_path, matrix.to_markdown().as_bytes())?;
    Ok((json_path, md_path))
}

/// Formats a bounded `<evidence_matrix_data>` XML block for Stage 3/4 prompts when
/// multi-source synthesis rows or conflicts exist.
#[must_use]
pub fn format_evidence_matrix_prompt_block(matrix: &EvidenceMatrix, max_chars: usize) -> String {
    let has_multi_source = matrix.rows.iter().any(|r| r.cells.len() >= 2);
    if !has_multi_source && matrix.total_conflicts == 0 {
        return String::new();
    }
    let mut body = String::new();
    for row in &matrix.rows {
        if row.cells.len() < 2 && row.conflicts.is_empty() {
            continue;
        }
        let ids: Vec<&str> = row.cells.iter().map(|c| c.source_id.as_str()).collect();
        let _ = writeln!(body, "- Theme: {} (sources: {})", row.theme, ids.join(", "));
        for c in &row.conflicts {
            let _ = writeln!(body, "  * Conflict [{}]: {}", c.kind.as_str(), c.detail);
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let capped: String = trimmed.chars().take(max_chars).collect();
    format!(
        "\n\n<evidence_matrix_data>\nSynthesize across sources by theme and reconcile flagged discrepancies explicitly with [S<n>] citations:\n{capped}\n</evidence_matrix_data>"
    )
}

/// Reads persisted `research/evidence-matrix.md` cleanly as a bounded `<evidence_matrix_data>`
/// prompt block for Stage 4 drafting without re-running retrieval.
#[must_use]
pub fn load_bounded_evidence_matrix_prompt(layout: &JobLayout, max_chars: usize) -> String {
    let md_path = layout.research_dir().join("evidence-matrix.md");
    let Ok(raw) = read_bounded_text_file(&md_path, MAX_TEXT_FILE_BYTES) else {
        return String::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.contains("## ") {
        return String::new();
    }
    let capped: String = trimmed.chars().take(max_chars).collect();
    format!(
        "\n\n<evidence_matrix_data>\nReference this thematic alignment when synthesizing multi-source claims:\n{capped}\n</evidence_matrix_data>"
    )
}

/// Resolution outcome for one flagged [`EvidenceConflict`] evaluated against a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictResolutionStatus {
    /// Draft cites both conflicting sources alongside explicit reconciliation/contrast framing.
    Reconciled,
    /// Draft cites both conflicting sources without explicit contrast or caveat language.
    BothCitedUnhedged,
    /// Draft cites only one conflicting source while omitting its contradicting counterpart.
    CherryPickedSingleSide,
    /// Draft cites neither conflicting source.
    NeitherCited,
}

impl ConflictResolutionStatus {
    /// Stable lowercase identifier serialized to `notes/conflict-resolution.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reconciled => "reconciled",
            Self::BothCitedUnhedged => "both_cited_unhedged",
            Self::CherryPickedSingleSide => "cherry_picked_single_side",
            Self::NeitherCited => "neither_cited",
        }
    }
}

/// Epistemic audit outcome for one cross-source conflict pair in a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictResolutionItem {
    /// Assignment task or theme of the conflict.
    pub theme: String,
    /// First conflicting source ID.
    pub source_a: String,
    /// Second conflicting source ID.
    pub source_b: String,
    /// Conflict classification from the Evidence Matrix.
    pub kind: ConflictKind,
    /// Resolution status verified in the draft.
    pub status: ConflictResolutionStatus,
    /// Human-readable audit note naming any omitted source or reconciliation status.
    pub detail: String,
}

impl ConflictResolutionItem {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("theme".into(), JsonValue::string(&self.theme)),
            ("source_a".into(), JsonValue::string(&self.source_a)),
            ("source_b".into(), JsonValue::string(&self.source_b)),
            ("kind".into(), JsonValue::string(self.kind.as_str())),
            ("status".into(), JsonValue::string(self.status.as_str())),
            ("detail".into(), JsonValue::string(&self.detail)),
        ])
    }
}

/// Aggregate conflict-resolution audit persisted to `notes/conflict-resolution.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConflictResolutionReport {
    /// Total conflicts inspected from `research/evidence-matrix.json`.
    pub total_conflicts: usize,
    /// Conflicts cited on both sides with explicit reconciliation/contrast language.
    pub reconciled: usize,
    /// Conflicts cited on both sides without explicit reconciliation language.
    pub both_cited_unhedged: usize,
    /// Conflicts where only one conflicting source appears in the draft.
    pub cherry_picked: usize,
    /// Conflicts omitted completely from draft citations.
    pub neither_cited: usize,
    /// Per-conflict audit items.
    pub items: Vec<ConflictResolutionItem>,
}

impl ConflictResolutionReport {
    /// Serializes to JSON for `work/<job-id>/notes/conflict-resolution.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "total_conflicts".into(),
                JsonValue::u64(self.total_conflicts as u64),
            ),
            ("reconciled".into(), JsonValue::u64(self.reconciled as u64)),
            (
                "both_cited_unhedged".into(),
                JsonValue::u64(self.both_cited_unhedged as u64),
            ),
            (
                "cherry_picked".into(),
                JsonValue::u64(self.cherry_picked as u64),
            ),
            (
                "neither_cited".into(),
                JsonValue::u64(self.neither_cited as u64),
            ),
            ("summary".into(), JsonValue::string(self.one_line_summary())),
            (
                "items".into(),
                JsonValue::Array(
                    self.items
                        .iter()
                        .map(ConflictResolutionItem::to_json)
                        .collect(),
                ),
            ),
        ])
    }

    /// Formats a concise one-line summary for `handoff.md` and `status` views.
    #[must_use]
    pub fn one_line_summary(&self) -> String {
        format!(
            "{}/{} reconciled ({} unhedged, {} cherry-picked, {} uncited)",
            self.reconciled,
            self.total_conflicts,
            self.both_cited_unhedged,
            self.cherry_picked,
            self.neither_cited
        )
    }
}

/// Audits whether cross-source conflicts flagged in `matrix` are transparently reconciled,
/// cited without hedging, cherry-picked on one side, or omitted in `draft`.
#[must_use]
pub fn audit_conflict_resolution(matrix: &EvidenceMatrix, draft: &str) -> ConflictResolutionReport {
    let cited: HashSet<String> = extract_cited_source_ids(draft).into_iter().collect();
    let paragraphs: Vec<&str> = draft
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();

    let mut report = ConflictResolutionReport::default();
    for row in &matrix.rows {
        for c in &row.conflicts {
            let item = classify_conflict_item(c, &cited, &paragraphs);
            report.total_conflicts += 1;
            match item.status {
                ConflictResolutionStatus::Reconciled => report.reconciled += 1,
                ConflictResolutionStatus::BothCitedUnhedged => report.both_cited_unhedged += 1,
                ConflictResolutionStatus::CherryPickedSingleSide => report.cherry_picked += 1,
                ConflictResolutionStatus::NeitherCited => report.neither_cited += 1,
            }
            report.items.push(item);
        }
    }
    report
}

fn classify_conflict_item(
    conflict: &EvidenceConflict,
    cited: &HashSet<String>,
    paragraphs: &[&str],
) -> ConflictResolutionItem {
    let has_a = cited.contains(&conflict.source_a);
    let has_b = cited.contains(&conflict.source_b);
    let (status, detail) = match (has_a, has_b) {
        (true, true) => {
            let same_para_reconciled = paragraphs.iter().any(|para| {
                let ids = extract_cited_source_ids(para);
                ids.contains(&conflict.source_a)
                    && ids.contains(&conflict.source_b)
                    && contains_reconciliation_cue(&para.to_ascii_lowercase())
            });
            let adj_para_reconciled = paragraphs.windows(2).any(|pair| {
                let ids0 = extract_cited_source_ids(pair[0]);
                let ids1 = extract_cited_source_ids(pair[1]);
                let covers_across = (ids0.contains(&conflict.source_a)
                    && ids1.contains(&conflict.source_b))
                    || (ids0.contains(&conflict.source_b) && ids1.contains(&conflict.source_a));
                covers_across
                    && (contains_reconciliation_cue(&pair[1].to_ascii_lowercase())
                        || contains_reconciliation_cue(&pair[0].to_ascii_lowercase()))
            });
            if same_para_reconciled || adj_para_reconciled {
                (
                    ConflictResolutionStatus::Reconciled,
                    format!(
                        "[{}] and [{}] both cited with explicit reconciliation/contrast framing.",
                        conflict.source_a, conflict.source_b
                    ),
                )
            } else {
                (
                    ConflictResolutionStatus::BothCitedUnhedged,
                    format!(
                        "[{}] and [{}] are both cited, but discrepancy lacks explicit contrast framing.",
                        conflict.source_a, conflict.source_b
                    ),
                )
            }
        }
        (true, false) => (
            ConflictResolutionStatus::CherryPickedSingleSide,
            format!(
                "Draft cites [{}] while omitting conflicting [{}].",
                conflict.source_a, conflict.source_b
            ),
        ),
        (false, true) => (
            ConflictResolutionStatus::CherryPickedSingleSide,
            format!(
                "Draft cites [{}] while omitting conflicting [{}].",
                conflict.source_b, conflict.source_a
            ),
        ),
        (false, false) => (
            ConflictResolutionStatus::NeitherCited,
            format!(
                "Neither conflicting source ([{}] nor [{}]) was cited.",
                conflict.source_a, conflict.source_b
            ),
        ),
    };

    ConflictResolutionItem {
        theme: conflict.theme.clone(),
        source_a: conflict.source_a.clone(),
        source_b: conflict.source_b.clone(),
        kind: conflict.kind,
        status,
        detail,
    }
}

fn contains_reconciliation_cue(lower: &str) -> bool {
    const CUES: &[&str] = &[
        "however",
        "whereas",
        "although",
        "while ",
        "in contrast",
        "conversely",
        "discrepancy",
        "differs",
        "differ",
        "conflict",
        "contrasting",
        "on the other hand",
        "reconcil",
        "versus",
        "vs.",
        "compared with",
        "unlike",
    ];
    CUES.iter().any(|cue| lower.contains(cue))
}

/// Reads persisted `work/<job-id>/research/evidence-matrix.json` safely into an [`EvidenceMatrix`].
#[must_use]
pub fn load_evidence_matrix(layout: &JobLayout) -> Option<EvidenceMatrix> {
    let path = layout.research_dir().join("evidence-matrix.json");
    let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES).ok()?;
    let val = json::parse(&raw).ok()?;
    let row_arr = val.get_array("rows")?;
    let mut rows = Vec::with_capacity(row_arr.len());
    let mut total_conflicts = 0usize;

    for row_val in row_arr {
        let theme = row_val.get_str("theme").unwrap_or("").to_owned();
        let cells = row_val
            .get_array("cells")
            .into_iter()
            .flatten()
            .filter_map(parse_cell_json)
            .collect();
        let conflicts: Vec<EvidenceConflict> = row_val
            .get_array("conflicts")
            .into_iter()
            .flatten()
            .filter_map(|cv| parse_conflict_json(cv, &theme))
            .collect();
        total_conflicts += conflicts.len();
        rows.push(EvidenceMatrixRow {
            theme,
            cells,
            conflicts,
        });
    }

    Some(EvidenceMatrix {
        rows,
        total_conflicts,
    })
}

fn parse_cell_json(val: &JsonValue) -> Option<SourceClaimCell> {
    let source_id = val.get_str("source_id")?.to_owned();
    let locator = val.get_str("locator").unwrap_or("").to_owned();
    let snippet = val.get_str("snippet").unwrap_or("").to_owned();
    let numbers = val
        .get_array("numbers")
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_owned))
        .collect();
    let polarity = val
        .get("polarity")
        .and_then(JsonValue::as_i64)
        .and_then(|n| i8::try_from(n).ok())
        .unwrap_or(0);
    Some(SourceClaimCell {
        source_id,
        locator,
        snippet,
        numbers,
        si_quantities: Vec::new(),
        polarity,
    })
}

fn parse_conflict_json(val: &JsonValue, row_theme: &str) -> Option<EvidenceConflict> {
    let source_a = val.get_str("source_a")?.to_owned();
    let source_b = val.get_str("source_b")?.to_owned();
    let kind = ConflictKind::from_str_name(val.get_str("kind")?)?;
    let detail = val.get_str("detail").unwrap_or("").to_owned();
    let theme = val.get_str("theme").unwrap_or(row_theme).to_owned();
    Some(EvidenceConflict {
        theme,
        source_a,
        source_b,
        kind,
        detail,
    })
}

/// Writes `work/<job-id>/notes/conflict-resolution.json` atomically.
///
/// # Errors
///
/// Returns an `io::Error` if writing to `notes/` fails.
pub fn write_conflict_resolution_report(
    layout: &JobLayout,
    report: &ConflictResolutionReport,
) -> io::Result<PathBuf> {
    fs::create_dir_all(layout.notes_dir())?;
    let path = layout.notes_dir().join("conflict-resolution.json");
    write_atomic(&path, report.to_json().to_pretty_string().as_bytes())?;
    Ok(path)
}

/// Reads `work/<job-id>/notes/conflict-resolution.json` into a one-line summary when present.
#[must_use]
pub fn read_conflict_resolution_summary(layout: &JobLayout) -> Option<String> {
    let path = layout.notes_dir().join("conflict-resolution.json");
    let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES).ok()?;
    let val = json::parse(&raw).ok()?;
    val.get_str("summary").map(str::to_owned)
}
