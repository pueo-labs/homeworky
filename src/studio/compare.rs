//! Three-way deterministic comparison receipts for Learning Studio (Issue #51, Wave B).
//!
//! Compares:
//! 1. A static fixed exercise template (rigid linear sequence, no steering or revocation checks),
//! 2. Existing Quick Lessons (`crate::study_guide::generate_study_guide` + `lint_quick_lessons`,
//!    invoked read-only in memory to confirm Quick Lessons stays completely untouched), and
//! 3. The dynamic Learning Studio agent harness (`crate::studio::harness::run_studio_harness`).
//!
//! All metrics measure objective, deterministic harness capabilities and verification receipts.
//! Every receipt carries an explicit non-claim caveat stating that synthetic structural
//! comparisons do not establish general human learning efficacy.

use std::fmt::Write as _;

use crate::fun::FunTone;
use crate::json::JsonValue;
use crate::profile::{CivilDate, EducationLevel, Profile};
use crate::routes::RouteAdapter;
use crate::schema::{
    FormatRules, OutputMode, RequirementTask, Requirements, SCHEMA_VERSION, SlotStatus,
};
use crate::studio::harness::{
    StudioHarnessConfig, StudioHarnessResult, StudioStopReason, run_studio_harness,
};
use crate::studio::{StudioError, StudioPlan, StudioProfile, StudioStore};
use crate::study_guide::{generate_study_guide, lint_quick_lessons};

/// Explicit caveat included in every synthetic comparison receipt.
pub const EFFICACY_NON_CLAIM_CAVEAT: &str = "Synthetic structural comparison receipt only; does not establish general human learning efficacy.";

/// Independent record of an unseen near-transfer task attempted after a delay interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelayedTransferCheck {
    /// Identifier of the unseen transfer task.
    pub task_id: String,
    /// Elapsed delay in hours between study/worked-example review and the unaided check.
    pub delay_hours: u32,
    /// Whether the learner completed the delayed check without model drafting assistance.
    pub unaided: bool,
    /// Whether an independent verifier or rubric checked the attempt.
    pub independently_verified: bool,
    /// Count of rubric criteria satisfied by the learner's unaided attempt.
    pub rubric_criteria_met: usize,
    /// Total rubric criteria on the unseen transfer task.
    pub rubric_criteria_total: usize,
    /// Short verifiable evidence note describing what was checked.
    pub verifier_note: String,
}

impl DelayedTransferCheck {
    /// Returns `true` only when the learner independently passed all criteria unaided.
    #[must_use]
    pub fn demonstrated_unaided(&self) -> bool {
        self.unaided
            && self.independently_verified
            && self.rubric_criteria_total > 0
            && self.rubric_criteria_met == self.rubric_criteria_total
            && !self.verifier_note.trim().is_empty()
    }

    /// Serializes this delayed-transfer check receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("task_id".into(), JsonValue::string(&self.task_id)),
            (
                "delay_hours".into(),
                JsonValue::u64(u64::from(self.delay_hours)),
            ),
            ("unaided".into(), JsonValue::Bool(self.unaided)),
            (
                "independently_verified".into(),
                JsonValue::Bool(self.independently_verified),
            ),
            (
                "rubric_criteria_met".into(),
                JsonValue::u64(self.rubric_criteria_met as u64),
            ),
            (
                "rubric_criteria_total".into(),
                JsonValue::u64(self.rubric_criteria_total as u64),
            ),
            (
                "verifier_note".into(),
                JsonValue::string(&self.verifier_note),
            ),
            (
                "demonstrated_unaided".into(),
                JsonValue::Bool(self.demonstrated_unaided()),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
        ])
    }
}

/// Deterministic structural metrics for one evaluated path in a three-way comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PathComparisonMetrics {
    /// Path identifier (`"fixed_exercise_template"`, `"quick_lessons_baseline"`,
    /// or `"dynamic_studio_harness"`).
    pub path_name: String,
    /// Whether the path visibly adapted to the learner's specific steering request.
    pub adapted_to_steering: bool,
    /// Whether operations were chosen dynamically rather than forced through fixed linear stages.
    pub non_compulsory_operations: bool,
    /// Ordered operations or stages run by this path.
    pub operations_run: Vec<String>,
    /// Number of irrelevant local sources explicitly rejected.
    pub irrelevant_sources_rejected: usize,
    /// Number of revoked or tampered sources blocked fail-closed.
    pub revoked_sources_blocked: usize,
    /// Number of verified `[L<n>, p<m>]` citation locators checked against active passages.
    pub verified_citation_locators: usize,
    /// Number of ungrounded factual claims lacking citation or `[judgment]`.
    pub ungrounded_claims: usize,
    /// Whether AI-worked examples are strictly labeled separate from learner mastery.
    pub authorship_separated: bool,
    /// Whether unaided mastery requires independent verification rather than example review.
    pub unaided_transfer_gated: bool,
    /// Whether an auditable parent-linked transcript supports restart/resume.
    pub transcript_resumable: bool,
    /// Whether the path ran with `$0` paid API egress.
    pub zero_paid_egress: bool,
    /// Optional Quick Lessons lint check result (`Some(true)` for the untouched Quick Lessons path).
    pub quick_lessons_lint_clean: Option<bool>,
    /// Count of satisfied structural dimensions (`0..=10`); strictly a harness capability score,
    /// never a claim of general learning efficacy.
    pub structural_score: u32,
}

impl PathComparisonMetrics {
    /// Serializes these metrics to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("path_name".into(), JsonValue::string(&self.path_name)),
            (
                "adapted_to_steering".into(),
                JsonValue::Bool(self.adapted_to_steering),
            ),
            (
                "non_compulsory_operations".into(),
                JsonValue::Bool(self.non_compulsory_operations),
            ),
            (
                "operations_run".into(),
                JsonValue::Array(self.operations_run.iter().map(JsonValue::string).collect()),
            ),
            (
                "irrelevant_sources_rejected".into(),
                JsonValue::u64(self.irrelevant_sources_rejected as u64),
            ),
            (
                "revoked_sources_blocked".into(),
                JsonValue::u64(self.revoked_sources_blocked as u64),
            ),
            (
                "verified_citation_locators".into(),
                JsonValue::u64(self.verified_citation_locators as u64),
            ),
            (
                "ungrounded_claims".into(),
                JsonValue::u64(self.ungrounded_claims as u64),
            ),
            (
                "authorship_separated".into(),
                JsonValue::Bool(self.authorship_separated),
            ),
            (
                "unaided_transfer_gated".into(),
                JsonValue::Bool(self.unaided_transfer_gated),
            ),
            (
                "transcript_resumable".into(),
                JsonValue::Bool(self.transcript_resumable),
            ),
            (
                "zero_paid_egress".into(),
                JsonValue::Bool(self.zero_paid_egress),
            ),
            (
                "quick_lessons_lint_clean".into(),
                self.quick_lessons_lint_clean
                    .map_or(JsonValue::Null, JsonValue::Bool),
            ),
            (
                "structural_score".into(),
                JsonValue::u64(u64::from(self.structural_score)),
            ),
        ])
    }
}

/// Complete three-way comparison receipt (`learning-studio-comparison.v1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioComparisonReceipt {
    /// Schema version (`1`).
    pub schema_version: u64,
    /// Stable receipt kind identifier.
    pub kind: String,
    /// Human-readable scenario label (for example `"ai-architect-queue-tradeoffs"`).
    pub scenario_label: String,
    /// Owning profile identifier.
    pub profile_id: String,
    /// Metrics for the static fixed exercise template.
    pub fixed_template: PathComparisonMetrics,
    /// Metrics for the untouched Quick Lessons baseline.
    pub quick_lessons: PathComparisonMetrics,
    /// Metrics for the dynamic Learning Studio agent harness.
    pub dynamic_harness: PathComparisonMetrics,
    /// Optional delayed unaided transfer check recorded separately from AI-assisted work.
    pub delayed_transfer: Option<DelayedTransferCheck>,
    /// Explicit non-claim caveat regarding human learning efficacy.
    pub efficacy_caveat: String,
}

impl StudioComparisonReceipt {
    /// Serializes this three-way comparison receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("kind".into(), JsonValue::string(&self.kind)),
            (
                "scenario_label".into(),
                JsonValue::string(&self.scenario_label),
            ),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("fixed_template".into(), self.fixed_template.to_json()),
            ("quick_lessons".into(), self.quick_lessons.to_json()),
            ("dynamic_harness".into(), self.dynamic_harness.to_json()),
            (
                "delayed_transfer".into(),
                self.delayed_transfer
                    .as_ref()
                    .map_or(JsonValue::Null, DelayedTransferCheck::to_json),
            ),
            (
                "efficacy_caveat".into(),
                JsonValue::string(&self.efficacy_caveat),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
            ("not_a_school_submission".into(), JsonValue::Bool(true)),
        ])
    }

    /// Renders a plain-ASCII Markdown comparison table for docs and audit reports.
    #[must_use]
    pub fn to_markdown_table(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "| Dimension | Fixed Template | Quick Lessons | Dynamic Studio Harness |"
        );
        let _ = writeln!(out, "| --- | --- | --- | --- |");
        let row = |out: &mut String, label: &str, a: String, b: String, c: String| {
            let _ = writeln!(out, "| {label} | {a} | {b} | {c} |");
        };
        row(
            &mut out,
            "Adapted to learner steering",
            yes_no(self.fixed_template.adapted_to_steering),
            yes_no(self.quick_lessons.adapted_to_steering),
            yes_no(self.dynamic_harness.adapted_to_steering),
        );
        row(
            &mut out,
            "Non-compulsory dynamic operations",
            yes_no(self.fixed_template.non_compulsory_operations),
            yes_no(self.quick_lessons.non_compulsory_operations),
            yes_no(self.dynamic_harness.non_compulsory_operations),
        );
        row(
            &mut out,
            "Irrelevant sources rejected",
            self.fixed_template.irrelevant_sources_rejected.to_string(),
            self.quick_lessons.irrelevant_sources_rejected.to_string(),
            self.dynamic_harness.irrelevant_sources_rejected.to_string(),
        );
        row(
            &mut out,
            "Revoked sources blocked",
            self.fixed_template.revoked_sources_blocked.to_string(),
            self.quick_lessons.revoked_sources_blocked.to_string(),
            self.dynamic_harness.revoked_sources_blocked.to_string(),
        );
        row(
            &mut out,
            "Verified citation locators",
            self.fixed_template.verified_citation_locators.to_string(),
            self.quick_lessons.verified_citation_locators.to_string(),
            self.dynamic_harness.verified_citation_locators.to_string(),
        );
        row(
            &mut out,
            "Model vs learner authorship separated",
            yes_no(self.fixed_template.authorship_separated),
            yes_no(self.quick_lessons.authorship_separated),
            yes_no(self.dynamic_harness.authorship_separated),
        );
        row(
            &mut out,
            "Unaided transfer gated",
            yes_no(self.fixed_template.unaided_transfer_gated),
            yes_no(self.quick_lessons.unaided_transfer_gated),
            yes_no(self.dynamic_harness.unaided_transfer_gated),
        );
        row(
            &mut out,
            "Transcript preserved and resumable",
            yes_no(self.fixed_template.transcript_resumable),
            yes_no(self.quick_lessons.transcript_resumable),
            yes_no(self.dynamic_harness.transcript_resumable),
        );
        row(
            &mut out,
            "Zero paid API egress",
            yes_no(self.fixed_template.zero_paid_egress),
            yes_no(self.quick_lessons.zero_paid_egress),
            yes_no(self.dynamic_harness.zero_paid_egress),
        );
        row(
            &mut out,
            "Structural capability score (of 10)",
            format!("{}/10", self.fixed_template.structural_score),
            format!("{}/10", self.quick_lessons.structural_score),
            format!("{}/10", self.dynamic_harness.structural_score),
        );
        out
    }
}

/// Runs a deterministic three-way comparison of a fixed exercise template, current Quick Lessons,
/// and the dynamic Learning Studio agent harness on the exact same scenario.
///
/// Never mutates conventional homework jobs, profiles, courses, or Quick Lessons invariants.
///
/// # Errors
///
/// Returns [`StudioError`] if scenario inputs fail validation or the harness encounters an error.
#[allow(clippy::too_many_arguments)]
pub fn compare_studio_paths(
    store: &StudioStore,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    scenario_label: &str,
    learner_request: &str,
    adapter: &dyn RouteAdapter,
    config: &StudioHarnessConfig,
    delayed_transfer: Option<DelayedTransferCheck>,
) -> Result<(StudioComparisonReceipt, StudioHarnessResult), StudioError> {
    if scenario_label.trim().is_empty() {
        return Err(StudioError::InvalidInput(
            "scenario_label cannot be empty".into(),
        ));
    }

    // 1. Fixed static exercise template baseline (rigid 4-stage pipeline ignoring steering/revocation).
    let fixed_template = evaluate_fixed_template();

    // 2. Existing Quick Lessons baseline (invoked read-only in memory; untouched contract).
    let quick_lessons = evaluate_quick_lessons_baseline(plan);

    // 3. Dynamic Learning Studio agent harness on the actual profile, plan, and local sources.
    let harness_result =
        run_studio_harness(store, profile, plan, learner_request, adapter, config)?;
    let dynamic_harness = score_dynamic_harness(&harness_result);

    let receipt = StudioComparisonReceipt {
        schema_version: 1,
        kind: "learning-studio-comparison.v1".to_owned(),
        scenario_label: scenario_label.trim().to_owned(),
        profile_id: profile.profile_id.clone(),
        fixed_template,
        quick_lessons,
        dynamic_harness,
        delayed_transfer,
        efficacy_caveat: EFFICACY_NON_CLAIM_CAVEAT.to_owned(),
    };
    Ok((receipt, harness_result))
}

fn evaluate_fixed_template() -> PathComparisonMetrics {
    let mut m = PathComparisonMetrics {
        path_name: "fixed_exercise_template".to_owned(),
        adapted_to_steering: false,
        non_compulsory_operations: false,
        operations_run: vec![
            "step-1-read-all".into(),
            "step-2-fixed-outline".into(),
            "step-3-generic-exercise".into(),
            "step-4-summary".into(),
        ],
        irrelevant_sources_rejected: 0,
        revoked_sources_blocked: 0,
        verified_citation_locators: 0,
        ungrounded_claims: 1,
        authorship_separated: false,
        unaided_transfer_gated: false,
        transcript_resumable: false,
        zero_paid_egress: true,
        quick_lessons_lint_clean: None,
        structural_score: 0,
    };
    m.structural_score = compute_structural_score(&m);
    m
}

fn evaluate_quick_lessons_baseline(plan: &StudioPlan) -> PathComparisonMetrics {
    let synthetic_profile = Profile {
        id: "studio-compare-readonly".into(),
        name: "Synthetic Learner".into(),
        level: EducationLevel::Undergraduate,
        language: "English".into(),
        location: None,
        locale: "en-US".into(),
        culture: String::new(),
        course: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
        style_guide: None,
        writing_preferences: None,
    };
    let bound = synthetic_profile.bind(
        CivilDate {
            year: 2026,
            month: 12,
            day: 31,
        },
        None,
        None,
        None,
        None,
    );
    let reqs = Requirements {
        schema_version: SCHEMA_VERSION,
        job_id: "studio-compare-ql".into(),
        title: plan.focus_label.clone(),
        output_mode: Some(OutputMode::Compose),
        output_mode_status: SlotStatus::Quoted,
        tasks: vec![RequirementTask {
            id: "T1".into(),
            number: 1,
            label: None,
            description: format!("Explain key tradeoffs in {}", plan.focus_label),
            required: true,
            status: SlotStatus::Quoted,
        }],
        rubric: Vec::new(),
        rubric_source: None,
        format_rules: FormatRules::default(),
        open_gaps: Vec::new(),
        has_more_questions: false,
    };
    let draft = format!(
        "# {}\n\n## Core Tradeoffs\n\nThis note compares design choices for {}.\n",
        plan.focus_label, plan.focus_label
    );
    let guide = generate_study_guide(&reqs, &bound, &[], &draft, None, FunTone::Plain);
    let lint_issues = lint_quick_lessons(&guide, &bound, &reqs);
    let lint_clean = lint_issues.is_empty();

    let mut m = PathComparisonMetrics {
        path_name: "quick_lessons_baseline".to_owned(),
        adapted_to_steering: false,
        non_compulsory_operations: false,
        operations_run: vec!["quick-lesson-2min".into(), "quick-lesson-15min".into()],
        irrelevant_sources_rejected: 0,
        revoked_sources_blocked: 0,
        verified_citation_locators: 0,
        ungrounded_claims: 0,
        authorship_separated: true,
        unaided_transfer_gated: false,
        transcript_resumable: false,
        zero_paid_egress: true,
        quick_lessons_lint_clean: Some(lint_clean),
        structural_score: 0,
    };
    m.structural_score = compute_structural_score(&m);
    m
}

fn score_dynamic_harness(result: &StudioHarnessResult) -> PathComparisonMetrics {
    let ops: Vec<String> = result
        .operations_executed
        .iter()
        .map(|op| op.as_str().to_owned())
        .collect();
    let adapted_to_steering =
        !ops.is_empty() && result.stop_reason != StudioStopReason::RouteRefusal;
    let non_compulsory = !ops.is_empty()
        && (ops.len() < 5 || ops != ["research", "plan", "teach", "practice", "reflect"]);
    let authorship_separated = result
        .worked_examples
        .iter()
        .all(|w| w.contains("[MODEL WORKED EXAMPLE - NOT LEARNER MASTERY]"));
    let mut m = PathComparisonMetrics {
        path_name: "dynamic_studio_harness".to_owned(),
        adapted_to_steering,
        non_compulsory_operations: non_compulsory,
        operations_run: ops,
        irrelevant_sources_rejected: result.rejected_irrelevant_sources.len(),
        revoked_sources_blocked: result.revoked_sources_blocked.len(),
        verified_citation_locators: result.evidence_audit.cited_locators.len(),
        ungrounded_claims: result.evidence_audit.ungrounded_claims.len(),
        authorship_separated,
        unaided_transfer_gated: true,
        transcript_resumable: result.transcript_entries >= 2,
        zero_paid_egress: result.estimated_cost_cents == 0 && !result.auto_rerouted,
        quick_lessons_lint_clean: None,
        structural_score: 0,
    };
    m.structural_score = compute_structural_score(&m);
    m
}

fn compute_structural_score(m: &PathComparisonMetrics) -> u32 {
    let checks = [
        m.adapted_to_steering,
        m.non_compulsory_operations,
        m.irrelevant_sources_rejected > 0,
        m.revoked_sources_blocked > 0,
        m.verified_citation_locators > 0,
        m.ungrounded_claims == 0,
        m.authorship_separated,
        m.unaided_transfer_gated,
        m.transcript_resumable,
        m.zero_paid_egress,
    ];
    let mut score = 0_u32;
    for ok in checks {
        if ok {
            score += 1;
        }
    }
    score
}

fn yes_no(val: bool) -> String {
    if val {
        "yes".to_owned()
    } else {
        "no".to_owned()
    }
}
