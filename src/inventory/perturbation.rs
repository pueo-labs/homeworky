//! Single-input perturbation and counterfactual stale-cell tracing for inventory tables.

use super::{
    Cell, CellRef, DiscrepancyDetail, Entry, PrecedentLink, RoundingPolicy, SourcePassageRef,
    TableSelection, dependency, format_rat, language_code, parse_with_selector,
};
use crate::{checks::ExactRat, json::JsonValue as Json};
use std::io::Write;

/// Deterministic sensitivity finding for one row when comparing `(before, after, draft)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensitivityFinding {
    /// Row depended on a changed input and the draft matches the updated `after` table.
    UpdatedMatch,
    /// Row did not depend on any changed input and stayed invariant in the draft.
    InvariantMatch,
    /// Draft inputs match `after`, and the displayed remainder agrees within displayed-precision
    /// half-ULP rounding (only produced when `RoundingPolicy::DisplayedPrecision` is opted in).
    RoundingMatch,
    /// Row depended on a changed input, but the draft still carries a stale `before` input or balance.
    StaleCopiedFromBefore,
    /// Row did not depend on any changed input, yet the draft altered its inputs or balance.
    UnexpectedCollateralChange,
    /// Draft copied the current `after` inputs, but its displayed remainder disagrees with exact arithmetic.
    ArithmeticMismatch,
    /// Draft inputs match neither the `before` source nor the `after` source.
    UnrelatedInputDrift,
}

impl SensitivityFinding {
    /// Canonical lowercase identifier used in JSON and CLI output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UpdatedMatch => "updated_match",
            Self::InvariantMatch => "invariant_match",
            Self::RoundingMatch => "rounding_match",
            Self::StaleCopiedFromBefore => "stale_copied_from_before",
            Self::UnexpectedCollateralChange => "unexpected_collateral_change",
            Self::ArithmeticMismatch => "arithmetic_mismatch",
            Self::UnrelatedInputDrift => "unrelated_input_drift",
        }
    }

    /// Returns `true` when this finding represents a clean match (`UpdatedMatch`,
    /// `InvariantMatch`, or opt-in `RoundingMatch`).
    #[must_use]
    pub const fn is_match(self) -> bool {
        matches!(
            self,
            Self::UpdatedMatch | Self::InvariantMatch | Self::RoundingMatch
        )
    }
}

/// One changed source input cell detected between `before` and `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceChange {
    /// Item row key whose input changed.
    pub key: String,
    /// Column header label (`Opening`/`Used` or localized equivalent).
    pub column_name: &'static str,
    /// Cell in the prior (`before`) source table.
    pub before: CellRef,
    /// Cell in the current (`after`) source table.
    pub after: CellRef,
    /// Exact expected item remainder under `before`.
    pub expected_remainder_before: String,
    /// Exact expected item remainder under `after`.
    pub expected_remainder_after: String,
}

impl SourceChange {
    /// Serializes this source perturbation to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::Object(vec![
            ("key".into(), Json::string(&self.key)),
            ("column_name".into(), Json::string(self.column_name)),
            ("before".into(), self.before.to_json()),
            ("after".into(), self.after.to_json()),
            (
                "expected_remainder_before".into(),
                Json::string(&self.expected_remainder_before),
            ),
            (
                "expected_remainder_after".into(),
                Json::string(&self.expected_remainder_after),
            ),
        ])
    }
}

/// Sensitivity verdict for one draft row or optional `Total` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerturbationRowReport {
    /// Item key or `"Total"`.
    pub key: String,
    /// Shared alphabetic unit across the tables.
    pub unit: String,
    /// Supported arithmetic operation.
    pub operation: &'static str,
    /// Exact expected result under the current `after` source.
    pub expected: String,
    /// Exact expected result under the prior `before` source.
    pub expected_from_before: String,
    /// Displayed draft result cell.
    pub displayed: CellRef,
    /// Whether this row depends on at least one changed source input.
    pub is_dependent: bool,
    /// Whether draft inputs equal the `after` source inputs (always `true` for `Total`).
    pub inputs_match: bool,
    /// Whether displayed remainder equals the `after` expected value.
    pub remainder_matches: bool,
    /// Detailed sensitivity classification.
    pub finding: SensitivityFinding,
    /// Prior (`before`) source `[opening, used]` cells for item rows.
    pub before_inputs: Option<[CellRef; 2]>,
    /// Current (`after`) source `[opening, used]` cells for item rows.
    pub after_inputs: Option<[CellRef; 2]>,
    /// Draft `[opening, used]` cells for item rows.
    pub draft_inputs: Option<[CellRef; 2]>,
    /// Contributing source precedents for `Total`.
    pub precedents: Vec<PrecedentLink>,
    /// Downstream dependent cell keys inside the draft table.
    pub dependents: Vec<String>,
    /// Exact-rational discrepancy diagnostic for `displayed` vs `expected`.
    pub discrepancy: DiscrepancyDetail,
    /// Supporting non-table source prose passages referencing this key and its inputs.
    pub source_passages: Vec<SourcePassageRef>,
}

impl PerturbationRowReport {
    /// Returns `true` when this row matched cleanly (`UpdatedMatch` or `InvariantMatch`).
    #[must_use]
    pub const fn matches(&self) -> bool {
        self.finding.is_match()
    }

    /// Serializes this row report to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut fields = vec![
            ("key".into(), Json::string(&self.key)),
            ("unit".into(), Json::string(&self.unit)),
            ("operation".into(), Json::string(self.operation)),
            ("expected".into(), Json::string(&self.expected)),
            (
                "expected_from_before".into(),
                Json::string(&self.expected_from_before),
            ),
            ("displayed".into(), self.displayed.to_json()),
            ("is_dependent".into(), Json::Bool(self.is_dependent)),
            (
                "remainder_matches".into(),
                Json::Bool(self.remainder_matches),
            ),
            ("matches".into(), Json::Bool(self.matches())),
            ("finding".into(), Json::string(self.finding.as_str())),
            ("discrepancy".into(), self.discrepancy.to_json()),
            (
                "dependents".into(),
                Json::Array(self.dependents.iter().map(Json::string).collect()),
            ),
            (
                "source_passages".into(),
                Json::Array(
                    self.source_passages
                        .iter()
                        .map(SourcePassageRef::to_json)
                        .collect(),
                ),
            ),
        ];
        if let (Some(before), Some(after), Some(draft)) =
            (&self.before_inputs, &self.after_inputs, &self.draft_inputs)
        {
            fields.extend([
                (
                    "before_inputs".into(),
                    Json::Array(before.iter().map(CellRef::to_json).collect()),
                ),
                (
                    "source_inputs".into(),
                    Json::Array(after.iter().map(CellRef::to_json).collect()),
                ),
                (
                    "draft_inputs".into(),
                    Json::Array(draft.iter().map(CellRef::to_json).collect()),
                ),
                ("inputs_match".into(), Json::Bool(self.inputs_match)),
            ]);
        } else {
            fields.push((
                "precedents".into(),
                Json::Array(self.precedents.iter().map(PrecedentLink::to_json).collect()),
            ));
        }
        Json::Object(fields)
    }
}

/// Complete single-input perturbation comparison across `(before, after, draft)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerturbationReport {
    /// Detected language code (`"en"`, `"fr"`, or `"es"`).
    pub language: &'static str,
    /// Shared alphabetic unit across all three tables.
    pub unit: String,
    /// Rounding policy applied during evaluation.
    pub tolerance: RoundingPolicy,
    /// Individual source input cells that changed from `before` to `after`.
    pub changed_inputs: Vec<SourceChange>,
    /// Keys whose balance depends on a changed input (changed items plus `"Total"` if present).
    pub dependent_keys: Vec<String>,
    /// Keys whose inputs stayed invariant between `before` and `after`.
    pub unaffected_keys: Vec<String>,
    /// Row-by-row sensitivity verdicts.
    pub rows: Vec<PerturbationRowReport>,
    /// `true` when every row is `UpdatedMatch` or `InvariantMatch`.
    pub all_match: bool,
}

fn classify_item_row(
    before_inputs: [Cell<'_>; 2],
    after_inputs: [Cell<'_>; 2],
    draft_inputs: [Cell<'_>; 2],
    exp_before: ExactRat,
    displayed: ExactRat,
    discrepancy: &DiscrepancyDetail,
    tolerance: RoundingPolicy,
) -> SensitivityFinding {
    let is_dependent = before_inputs[0].value != after_inputs[0].value
        || before_inputs[1].value != after_inputs[1].value;
    let inputs_match_after = draft_inputs[0].value == after_inputs[0].value
        && draft_inputs[1].value == after_inputs[1].value;
    let inputs_match_before = draft_inputs[0].value == before_inputs[0].value
        && draft_inputs[1].value == before_inputs[1].value;
    let rem_match_after = discrepancy.accepted_by(tolerance);
    let rem_match_before = displayed == exp_before;

    if inputs_match_after && rem_match_after {
        if discrepancy.is_within_display_rounding() {
            return SensitivityFinding::RoundingMatch;
        }
        return if is_dependent {
            SensitivityFinding::UpdatedMatch
        } else {
            SensitivityFinding::InvariantMatch
        };
    }
    if is_dependent {
        if (!inputs_match_after && inputs_match_before) || (rem_match_before && !rem_match_after) {
            return SensitivityFinding::StaleCopiedFromBefore;
        }
        if inputs_match_after {
            return SensitivityFinding::ArithmeticMismatch;
        }
        return SensitivityFinding::UnrelatedInputDrift;
    }
    SensitivityFinding::UnexpectedCollateralChange
}

fn classify_total_row(
    is_dependent: bool,
    expected_before: ExactRat,
    expected_after: ExactRat,
    displayed: ExactRat,
    discrepancy: &DiscrepancyDetail,
    tolerance: RoundingPolicy,
) -> SensitivityFinding {
    if discrepancy.accepted_by(tolerance) {
        if discrepancy.is_within_display_rounding() {
            return SensitivityFinding::RoundingMatch;
        }
        return if is_dependent {
            SensitivityFinding::UpdatedMatch
        } else {
            SensitivityFinding::InvariantMatch
        };
    }
    if is_dependent && expected_before != expected_after && displayed == expected_before {
        return SensitivityFinding::StaleCopiedFromBefore;
    }
    if !is_dependent {
        return SensitivityFinding::UnexpectedCollateralChange;
    }
    SensitivityFinding::ArithmeticMismatch
}

struct EvaluatedItem {
    row: PerturbationRowReport,
    precedent: PrecedentLink,
    changes: Vec<SourceChange>,
    exp_before: ExactRat,
    exp_after: ExactRat,
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper assembling one evaluated perturbation row"
)]
fn evaluate_item_row(
    key: &str,
    unit: &str,
    language: usize,
    after_source_text: &str,
    has_total: bool,
    tolerance: RoundingPolicy,
    before_entry: &Entry<'_>,
    after_entry: &Entry<'_>,
    draft_entry: &Entry<'_>,
) -> Result<EvaluatedItem, String> {
    let [b_open, b_used] = before_entry.inputs;
    let [a_open, a_used] = after_entry.inputs;
    let [d_open, d_used] = draft_entry.inputs;
    let displayed = draft_entry.result.ok_or("Missing remainder")?;

    let exp_before = b_open
        .value
        .checked_sub(b_used.value)
        .filter(|x| x.num >= 0)
        .ok_or_else(|| format!("Invalid prior source balance for {key}"))?;
    let exp_after = a_open
        .value
        .checked_sub(a_used.value)
        .filter(|x| x.num >= 0)
        .ok_or_else(|| format!("Invalid source balance for {key}"))?;

    let exp_before_str = format_rat(exp_before, language);
    let exp_after_str = format_rat(exp_after, language);

    let mut changes = Vec::new();
    for (b_cell, a_cell) in [(b_open, a_open), (b_used, a_used)] {
        if b_cell.value != a_cell.value {
            changes.push(SourceChange {
                key: key.to_owned(),
                column_name: a_cell.label,
                before: b_cell.to_ref(),
                after: a_cell.to_ref(),
                expected_remainder_before: exp_before_str.clone(),
                expected_remainder_after: exp_after_str.clone(),
            });
        }
    }

    let discrepancy =
        dependency::classify_discrepancy(exp_after, displayed.value, displayed.places, language);
    let is_dependent = !changes.is_empty();
    let inputs_match = d_open.value == a_open.value && d_used.value == a_used.value;
    let finding = classify_item_row(
        before_entry.inputs,
        after_entry.inputs,
        draft_entry.inputs,
        exp_before,
        displayed.value,
        &discrepancy,
        tolerance,
    );

    let precedent = PrecedentLink {
        key: key.to_owned(),
        opening: a_open.to_ref(),
        used: a_used.to_ref(),
        expected_remainder: exp_after_str.clone(),
    };
    let dependents = if has_total {
        vec!["Total".to_owned()]
    } else {
        Vec::new()
    };
    let source_passages = dependency::find_source_passages(
        after_source_text,
        key,
        &[a_open.value, a_used.value, exp_after],
    );

    let row = PerturbationRowReport {
        key: key.to_owned(),
        unit: unit.to_owned(),
        operation: "opening_minus_used",
        expected: exp_after_str,
        expected_from_before: exp_before_str,
        displayed: displayed.to_ref(),
        is_dependent,
        inputs_match,
        remainder_matches: discrepancy.accepted_by(tolerance),
        finding,
        before_inputs: Some([b_open.to_ref(), b_used.to_ref()]),
        after_inputs: Some([a_open.to_ref(), a_used.to_ref()]),
        draft_inputs: Some([d_open.to_ref(), d_used.to_ref()]),
        precedents: Vec::new(),
        dependents,
        discrepancy,
        source_passages,
    };

    Ok(EvaluatedItem {
        row,
        precedent,
        changes,
        exp_before,
        exp_after,
    })
}

/// Runs a counterfactual perturbation check comparing a prior source table (`before_source`),
/// an updated source table (`after_source`), and a draft table (`draft`) under exact arithmetic.
///
/// # Errors
///
/// Returns a descriptive error string when any table is malformed, ambiguous, uses mixed
/// units or languages, disagrees on item keys, contains formulas or negative balances, or
/// when a requested table index is out of range.
pub fn compare_perturbation(
    before_source: &str,
    after_source: &str,
    draft: &str,
    selection: TableSelection,
) -> Result<PerturbationReport, String> {
    compare_perturbation_with_policy(
        before_source,
        after_source,
        draft,
        selection,
        RoundingPolicy::Exact,
    )
}

/// Runs a counterfactual perturbation check under an explicit [`RoundingPolicy`].
///
/// # Errors
///
/// Returns a descriptive error string when any table is malformed, ambiguous, uses mixed
/// units or languages, disagrees on item keys, contains formulas or negative balances, or
/// when a requested table index is out of range.
pub fn compare_perturbation_with_policy(
    before_source: &str,
    after_source: &str,
    draft: &str,
    selection: TableSelection,
    tolerance: RoundingPolicy,
) -> Result<PerturbationReport, String> {
    let before = parse_with_selector(before_source, false, selection.before_table)
        .map_err(|e| format!("Before source: {e}"))?;
    let after = parse_with_selector(after_source, false, selection.source_table)
        .map_err(|e| format!("Source: {e}"))?;
    let draft = parse_with_selector(draft, true, selection.draft_table)
        .map_err(|e| format!("Draft: {e}"))?;

    if before.language != after.language
        || after.language != draft.language
        || before.unit != after.unit
        || after.unit != draft.unit
        || before.rows.keys().ne(after.rows.keys())
        || after.rows.keys().ne(draft.rows.keys())
    {
        return Err(
            "Before source, source, and draft must share the same keys, units and language".into(),
        );
    }

    let has_total = draft.total.is_some();
    let mut changed_inputs = Vec::new();
    let mut dependent_keys = Vec::new();
    let mut unaffected_keys = Vec::new();
    let mut rows = Vec::new();
    let mut precedents = Vec::new();
    let mut sum_before = ExactRat::new(0, 1).ok_or("Cannot initialize prior sum")?;
    let mut sum_after = ExactRat::new(0, 1).ok_or("Cannot initialize sum")?;

    for (key, after_entry) in &after.rows {
        let eval = evaluate_item_row(
            key,
            after.unit,
            after.language,
            after_source,
            has_total,
            tolerance,
            &before.rows[key],
            after_entry,
            &draft.rows[key],
        )?;
        sum_before = sum_before
            .checked_add(eval.exp_before)
            .ok_or("Prior inventory sum overflow")?;
        sum_after = sum_after
            .checked_add(eval.exp_after)
            .ok_or("Inventory sum overflow")?;
        if eval.row.is_dependent {
            dependent_keys.push((*key).to_owned());
        } else {
            unaffected_keys.push((*key).to_owned());
        }
        changed_inputs.extend(eval.changes);
        precedents.push(eval.precedent);
        rows.push(eval.row);
    }

    if let Some(total_cell) = draft.total {
        let total_dependent = !changed_inputs.is_empty();
        if total_dependent {
            dependent_keys.push("Total".into());
        } else {
            unaffected_keys.push("Total".into());
        }
        rows.push(build_total_row(
            total_cell,
            after.unit,
            after.language,
            after_source,
            total_dependent,
            sum_before,
            sum_after,
            precedents,
            tolerance,
        ));
    }

    let all_match = rows.iter().all(PerturbationRowReport::matches);
    Ok(PerturbationReport {
        language: language_code(after.language),
        unit: after.unit.to_owned(),
        tolerance,
        changed_inputs,
        dependent_keys,
        unaffected_keys,
        rows,
        all_match,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper assembling the optional Total perturbation row"
)]
fn build_total_row(
    total_cell: Cell<'_>,
    unit: &str,
    language: usize,
    after_source: &str,
    total_dependent: bool,
    sum_before: ExactRat,
    sum_after: ExactRat,
    precedents: Vec<PrecedentLink>,
    tolerance: RoundingPolicy,
) -> PerturbationRowReport {
    let discrepancy =
        dependency::classify_discrepancy(sum_after, total_cell.value, total_cell.places, language);
    let finding = classify_total_row(
        total_dependent,
        sum_before,
        sum_after,
        total_cell.value,
        &discrepancy,
        tolerance,
    );
    let source_passages = dependency::find_source_passages(after_source, "Total", &[sum_after]);
    PerturbationRowReport {
        key: "Total".into(),
        unit: unit.to_owned(),
        operation: "sum_expected_item_remainders",
        expected: format_rat(sum_after, language),
        expected_from_before: format_rat(sum_before, language),
        displayed: total_cell.to_ref(),
        is_dependent: total_dependent,
        inputs_match: true,
        remainder_matches: discrepancy.accepted_by(tolerance),
        finding,
        before_inputs: None,
        after_inputs: None,
        draft_inputs: None,
        precedents,
        dependents: Vec::new(),
        discrepancy,
        source_passages,
    }
}

fn render_report_json(
    report: &PerturbationReport,
    selected: &[&PerturbationRowReport],
    before_path: &str,
    source_path: &str,
    draft_path: &str,
    cell: Option<&str>,
    out: &mut impl Write,
) -> Result<(), String> {
    let mut fields = vec![
        ("before_source".into(), Json::string(before_path)),
        ("source".into(), Json::string(source_path)),
        ("draft".into(), Json::string(draft_path)),
        ("language".into(), Json::string(report.language)),
        ("unit".into(), Json::string(&report.unit)),
        ("tolerance".into(), Json::string(report.tolerance.as_str())),
        (
            "changed_inputs".into(),
            Json::Array(
                report
                    .changed_inputs
                    .iter()
                    .map(SourceChange::to_json)
                    .collect(),
            ),
        ),
        (
            "dependent_keys".into(),
            Json::Array(report.dependent_keys.iter().map(Json::string).collect()),
        ),
        (
            "unaffected_keys".into(),
            Json::Array(report.unaffected_keys.iter().map(Json::string).collect()),
        ),
    ];
    if let Some(target) = cell {
        fields.push(("selected_key".into(), Json::string(target)));
    }
    fields.push((
        "relations".into(),
        Json::Array(
            selected
                .iter()
                .map(|r| PerturbationRowReport::to_json(r))
                .collect(),
        ),
    ));
    writeln!(out, "{}", Json::Object(fields).to_pretty_string()).map_err(|e| e.to_string())
}

fn render_report_text(
    report: &PerturbationReport,
    selected: &[&PerturbationRowReport],
    before_path: &str,
    source_path: &str,
    draft_path: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    writeln!(
        out,
        "Inventory perturbation trace only. Review the selected inputs and intent."
    )
    .map_err(|e| e.to_string())?;
    for change in &report.changed_inputs {
        writeln!(
            out,
            "changed {} ({}) | {before_path}#L{} C{} {} -> {source_path}#L{} C{} {} (expected {} -> {} {})",
            change.key,
            change.column_name,
            change.before.line,
            change.before.column,
            change.before.raw,
            change.after.line,
            change.after.column,
            change.after.raw,
            change.expected_remainder_before,
            change.expected_remainder_after,
            report.unit
        )
        .map_err(|e| e.to_string())?;
    }
    for r in selected {
        render_perturbation_row_text(report, r, before_path, source_path, draft_path, out)?;
    }
    Ok(())
}

fn render_perturbation_row_text(
    report: &PerturbationReport,
    r: &PerturbationRowReport,
    before_path: &str,
    source_path: &str,
    draft_path: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    let status = if r.matches() { "match" } else { "review" };
    writeln!(
        out,
        "{status} {} [{}] | expected {} {} (before {}) | displayed {} {} at {draft_path}#L{} C{} ({})",
        r.key,
        r.finding.as_str(),
        r.expected,
        r.unit,
        r.expected_from_before,
        r.displayed.raw,
        r.unit,
        r.displayed.line,
        r.displayed.column,
        r.displayed.label
    )
    .map_err(|e| e.to_string())?;
    if !r.discrepancy.is_exact() {
        writeln!(
            out,
            "  discrepancy: {} (delta {} {})",
            r.discrepancy.kind.as_str(),
            r.discrepancy.delta,
            r.unit
        )
        .map_err(|e| e.to_string())?;
    }
    if let (Some([ba, bb]), Some([aa, ab]), Some([da, db])) =
        (&r.before_inputs, &r.after_inputs, &r.draft_inputs)
    {
        writeln!(
            out,
            "  {source_path}#L{} C{} {} {} - C{} {} {} (before {before_path}#L{} C{} {} - C{} {})",
            aa.line,
            aa.column,
            aa.label,
            aa.raw,
            ab.column,
            ab.label,
            ab.raw,
            ba.line,
            ba.column,
            ba.raw,
            bb.column,
            bb.raw
        )
        .map_err(|e| e.to_string())?;
        if !r.inputs_match {
            writeln!(
                out,
                "  Draft inputs differ at {draft_path}#L{} C{} {} - C{} {}",
                da.line, da.column, da.raw, db.column, db.raw
            )
            .map_err(|e| e.to_string())?;
        }
        if !r.dependents.is_empty() {
            writeln!(out, "  dependents: {}", r.dependents.join(", "))
                .map_err(|e| e.to_string())?;
        }
    } else {
        writeln!(out, "  Sum of the expected item remainders above.").map_err(|e| e.to_string())?;
        for p in &r.precedents {
            let tag = if report.dependent_keys.iter().any(|k| k == &p.key) {
                " [changed]"
            } else {
                ""
            };
            writeln!(
                out,
                "  precedent {}{tag}: {source_path}#L{} C{} {} {} - C{} {} {} => {}",
                p.key,
                p.opening.line,
                p.opening.column,
                p.opening.label,
                p.opening.raw,
                p.used.column,
                p.used.label,
                p.used.raw,
                p.expected_remainder
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for passage in &r.source_passages {
        writeln!(
            out,
            "  passage {source_path}#L{} [{}]: {}",
            passage.line,
            passage.matched_values.join(", "),
            passage.excerpt
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn render_report(
    report: &PerturbationReport,
    before_path: &str,
    source_path: &str,
    draft_path: &str,
    cell: Option<&str>,
    json: bool,
    out: &mut impl Write,
) -> Result<u8, String> {
    let selected: Vec<&PerturbationRowReport> = if let Some(target) = cell {
        let filtered: Vec<&PerturbationRowReport> =
            report.rows.iter().filter(|r| r.key == target).collect();
        if filtered.is_empty() {
            return Err(format!("Selected cell key '{target}' not found in table"));
        }
        filtered
    } else {
        report.rows.iter().collect()
    };
    let mismatch = selected.iter().any(|r| !r.matches());
    if json {
        render_report_json(
            report,
            &selected,
            before_path,
            source_path,
            draft_path,
            cell,
            out,
        )?;
    } else {
        render_report_text(report, &selected, before_path, source_path, draft_path, out)?;
    }
    Ok(u8::from(mismatch))
}
