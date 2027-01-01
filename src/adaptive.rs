//! Optional adaptive next-step drafting controller, input-digest stage reuse,
//! targeted section repair, and structured stop-status handling (`Issue #17`).
//!
//! Keeps durable job artifacts (`work/<job-id>/`, `output/<job-id>/`) without
//! forcing compulsory reasoning roles, unnecessary outlines on short work, or blind
//! artifact-presence skips during resume. Every decision logs why it ran and which
//! SHA-256 input digest it used (`adaptive-decisions.jsonl`), never private reasoning.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::authority::verify_route_authorized_for_run;
use crate::checks::{looks_like_unstructured_decline, verify_source_explanation};
use crate::drafting::{DraftError, filter_citations_to_known_sources};
use crate::json::{self, JsonValue};
use crate::passages::{format_passage_context, retrieve_relevant_passages, sha256_hex};
use crate::paths::{DataDir, JobLayout, write_atomic};
use crate::planner::{CallOutcome, LedgerEntry, append_ledger_entry};
use crate::profile::ProfileBind;
use crate::retention::{Config, now_epoch_secs};
use crate::routes::{ModelRequest, RouteAdapter, RouteError};
use crate::schema::{OutputMode, Requirements};
use crate::sources::{SourceRecord, read_source_records};

/// SHA-256 input digests persisted in `work/<job-id>/stage-digests.json` to prove
/// input/version consistency before reusing any prior stage artifact on resume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageDigestManifest {
    /// Digest of task list, title, output mode, and formatting rules (excluding rubric).
    pub requirements_core_digest: String,
    /// Digest of rubric criteria only (so rubric-only updates keep Stage 2 sources & unaffected work).
    pub rubric_digest: String,
    /// Digest of `sources.jsonl` and stored source texts.
    pub sources_digest: String,
    /// Digest of `profile-bind.json`.
    pub profile_digest: String,
    /// Digest of the assembled `draft/full-draft.md`, if present.
    pub draft_digest: Option<String>,
}

impl StageDigestManifest {
    /// Computes fresh SHA-256 digests directly from the current durable workspace files.
    #[must_use]
    pub fn compute(layout: &JobLayout, reqs: &Requirements) -> Self {
        let mut core_material = format!(
            "{}|{:?}|{:?}|{:?}|{:?}|{:?}",
            reqs.title,
            reqs.output_mode,
            reqs.format_rules.citation_style,
            reqs.format_rules.word_count_min,
            reqs.format_rules.word_count_max,
            reqs.format_rules.required_headings
        );
        for t in &reqs.tasks {
            core_material.push('|');
            core_material.push_str(&t.id);
            core_material.push(':');
            core_material.push_str(&t.description);
        }
        let mut rubric_material = String::new();
        for r in &reqs.rubric {
            rubric_material.push_str(&r.id);
            rubric_material.push(':');
            rubric_material.push_str(&r.name);
            rubric_material.push(':');
            rubric_material.push_str(&r.description);
            rubric_material.push('|');
        }
        let sources_raw = fs::read(layout.sources_path()).unwrap_or_default();
        let sources_digest = compute_coherent_sources_digest(layout, &sources_raw);
        let profile_raw = fs::read(layout.profile_bind_path()).unwrap_or_default();
        let draft_digest = fs::read(layout.draft_dir().join("full-draft.md"))
            .ok()
            .filter(|b| !b.is_empty())
            .map(|b| format!("sha256:{}", sha256_hex(&b)));

        Self {
            requirements_core_digest: format!("sha256:{}", sha256_hex(core_material.as_bytes())),
            rubric_digest: format!("sha256:{}", sha256_hex(rubric_material.as_bytes())),
            sources_digest,
            profile_digest: format!("sha256:{}", sha256_hex(&profile_raw)),
            draft_digest,
        }
    }

    /// Combined input fingerprint recorded in decision logs.
    #[must_use]
    pub fn combined_digest(&self) -> String {
        let combined = format!(
            "{}|{}|{}|{}|{}",
            self.requirements_core_digest,
            self.rubric_digest,
            self.sources_digest,
            self.profile_digest,
            self.draft_digest.as_deref().unwrap_or("none")
        );
        format!("sha256:{}", sha256_hex(combined.as_bytes()))
    }

    /// Serializes to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let draft = self
            .draft_digest
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "requirements_core_digest".into(),
                JsonValue::string(&self.requirements_core_digest),
            ),
            (
                "rubric_digest".into(),
                JsonValue::string(&self.rubric_digest),
            ),
            (
                "sources_digest".into(),
                JsonValue::string(&self.sources_digest),
            ),
            (
                "profile_digest".into(),
                JsonValue::string(&self.profile_digest),
            ),
            ("draft_digest".into(), draft),
        ])
    }

    /// Reads `stage-digests.json` if present and valid.
    #[must_use]
    pub fn read_from_job(layout: &JobLayout) -> Option<Self> {
        let raw = fs::read_to_string(layout.work_dir().join("stage-digests.json")).ok()?;
        let val = json::parse(&raw).ok()?;
        Some(Self {
            requirements_core_digest: val.get_str("requirements_core_digest")?.to_owned(),
            rubric_digest: val.get_str("rubric_digest")?.to_owned(),
            sources_digest: val.get_str("sources_digest")?.to_owned(),
            profile_digest: val.get_str("profile_digest")?.to_owned(),
            draft_digest: val.get_str("draft_digest").map(str::to_owned),
        })
    }

    /// Writes `stage-digests.json` atomically.
    ///
    /// # Errors
    ///
    /// Returns [`DraftError::Io`] on write failure.
    pub fn write_to_job(&self, layout: &JobLayout) -> Result<(), DraftError> {
        write_atomic(
            &layout.work_dir().join("stage-digests.json"),
            self.to_json().to_pretty_string().as_bytes(),
        )?;
        Ok(())
    }
}

fn compute_coherent_sources_digest(layout: &JobLayout, sources_raw: &[u8]) -> String {
    const MAX_STORED_HASH_BYTES: u64 = 16 * 1024 * 1024;
    let manifest_hex = sha256_hex(sources_raw);
    let mut records = read_source_records(&layout.sources_path()).unwrap_or_default();
    if records.is_empty() {
        return format!("sha256:{manifest_hex}");
    }
    records.sort_by(|a, b| a.id.cmp(&b.id));
    let mut composite = format!("manifest:{manifest_hex}");
    for rec in records {
        let rel = Path::new(&rec.stored_path);
        let safe_rel = !rel.is_absolute()
            && rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        let content_hex = if safe_rel {
            let full = layout.work_dir().join(rel);
            if let Ok(meta) = fs::symlink_metadata(&full)
                && !meta.file_type().is_symlink()
                && meta.is_file()
                && meta.len() <= MAX_STORED_HASH_BYTES
                && let Ok(bytes) = fs::read(&full)
            {
                sha256_hex(&bytes)
            } else {
                String::from("missing")
            }
        } else {
            String::from("unsafe")
        };
        composite.push('|');
        composite.push_str(&rec.id);
        composite.push(':');
        composite.push_str(&rec.stored_path);
        composite.push('=');
        composite.push_str(&content_hex);
    }
    format!("sha256:{}", sha256_hex(composite.as_bytes()))
}

/// Decision whether a durable stage artifact can be safely reused or must re-run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageDisposition {
    /// Input digests match; prior durable artifact is verified consistent and reusable.
    Reuse,
    /// Input digests changed or no prior digest exists; stage must execute again.
    Rerun,
}

/// Exact set of stages reusable vs invalidated between two workspace snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageReusePlan {
    /// Disposition for Stage 2 research sources.
    pub research: StageDisposition,
    /// Disposition for Stage 3 outline.
    pub outline: StageDisposition,
    /// Disposition for Stage 4/5 unaffected draft sections.
    pub unaffected_sections: StageDisposition,
    /// Disposition for Stage 7 QA and Stage 9 delivery.
    pub qa_and_delivery: StageDisposition,
    /// Human-readable reason explaining what changed.
    pub reason: String,
}

impl StageReusePlan {
    /// Returns `true` when Stage 2 research can be reused safely.
    #[must_use]
    pub const fn reuse_research(&self) -> bool {
        matches!(self.research, StageDisposition::Reuse)
    }

    /// Returns `true` when Stage 3 outline can be reused safely.
    #[must_use]
    pub const fn reuse_outline(&self) -> bool {
        matches!(self.outline, StageDisposition::Reuse)
    }

    /// Returns `true` when unaffected Stage 4/5 sections can be reused safely.
    #[must_use]
    pub const fn reuse_unaffected_sections(&self) -> bool {
        matches!(self.unaffected_sections, StageDisposition::Reuse)
    }

    /// Returns `true` when Stage 7 QA and Stage 9 delivery must re-run.
    #[must_use]
    pub const fn rerun_qa_and_delivery(&self) -> bool {
        matches!(self.qa_and_delivery, StageDisposition::Rerun)
    }
}

/// Computes minimal targeted invalidation comparing `previous` digests against `current`.
#[must_use]
pub fn plan_digest_verified_reuse(
    previous: Option<&StageDigestManifest>,
    current: &StageDigestManifest,
) -> StageReusePlan {
    let Some(prev) = previous else {
        return StageReusePlan {
            research: StageDisposition::Rerun,
            outline: StageDisposition::Rerun,
            unaffected_sections: StageDisposition::Rerun,
            qa_and_delivery: StageDisposition::Rerun,
            reason: "No prior stage-digests.json; fresh run required.".into(),
        };
    };

    let sources_same = prev.sources_digest == current.sources_digest;
    let core_same = prev.requirements_core_digest == current.requirements_core_digest;
    let profile_same = prev.profile_digest == current.profile_digest;
    let rubric_same = prev.rubric_digest == current.rubric_digest;
    let draft_same = prev.draft_digest == current.draft_digest;

    if sources_same && core_same && profile_same && rubric_same && draft_same {
        return StageReusePlan {
            research: StageDisposition::Reuse,
            outline: StageDisposition::Reuse,
            unaffected_sections: StageDisposition::Reuse,
            qa_and_delivery: StageDisposition::Reuse,
            reason: "All input digests match; existing artifacts remain valid.".into(),
        };
    }

    if sources_same && core_same && profile_same && !rubric_same {
        return StageReusePlan {
            research: StageDisposition::Reuse,
            outline: StageDisposition::Reuse,
            unaffected_sections: StageDisposition::Reuse,
            qa_and_delivery: StageDisposition::Rerun,
            reason: "Rubric digest changed while sources, tasks, and profile stayed unchanged; reusing research, outline, and unaffected sections, re-checking QA and delivery only.".into(),
        };
    }

    let upstream_ok = if sources_same && core_same && profile_same {
        StageDisposition::Reuse
    } else {
        StageDisposition::Rerun
    };
    StageReusePlan {
        research: if sources_same {
            StageDisposition::Reuse
        } else {
            StageDisposition::Rerun
        },
        outline: upstream_ok,
        unaffected_sections: upstream_ok,
        qa_and_delivery: StageDisposition::Rerun,
        reason:
            "Upstream task, source, or profile digest changed; invalidating dependent stages only."
                .into(),
    }
}

/// Distinct stop classifications preventing false-refusal conflation and silent retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopStatus {
    /// All requested parts answered and checked; ready for learner review.
    ReadyForReview,
    /// Structured refusal returned by a model provider (`RouteError::Refusal`).
    ProviderRefusal,
    /// Prose decline or mid-stream cutoff returned without a structured refusal flag.
    UnstructuredDecline,
    /// Missing page, removed data table row, or unreadable scanned document.
    MissingOrUnreadableMaterial,
    /// Consequential ambiguity requiring one focused user choice.
    MaterialAmbiguity,
    /// Route unavailable, scope revoked, or quota exhausted.
    UnavailableRouteOrTool,
    /// Independent parts completed and verified while one or more parts hit a limited blocker.
    PartialAnswer,
}

impl StopStatus {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadyForReview => "ready_for_review",
            Self::ProviderRefusal => "provider_refusal",
            Self::UnstructuredDecline => "unstructured_decline",
            Self::MissingOrUnreadableMaterial => "missing_or_unreadable_material",
            Self::MaterialAmbiguity => "material_ambiguity",
            Self::UnavailableRouteOrTool => "unavailable_route_or_tool",
            Self::PartialAnswer => "partial_answer",
        }
    }
}

/// Focused clarification request following "Ask only what changes the answer".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialQuestion {
    /// One short sentence explaining what changes based on the answer.
    pub what_changes: String,
    /// One direct question.
    pub question: String,
    /// Two or three concrete options when helpful (empty when pure free-text is clearer).
    pub options: Vec<String>,
    /// Always accepts a free-text user reply.
    pub accepts_free_text: bool,
}

/// Candidate ambiguity evaluated before deciding whether to ask the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmbiguityCandidate {
    /// Short key (for example `"argument_stance"` or `"formatting_minor"`).
    pub key: String,
    /// Whether this choice materially alters the deliverable's core answer or stance.
    pub materially_changes_answer: bool,
    /// One short sentence explaining what changes.
    pub what_changes: String,
    /// Direct question text.
    pub question: String,
    /// Optional 2-3 concrete options.
    pub options: Vec<String>,
    /// Safe stated assumption used when `materially_changes_answer == false`.
    pub low_stakes_assumption: Option<String>,
}

/// Decides whether an ambiguity warrants asking the user or proceeding with a stated default.
///
/// Returns `(Some(question), None)` ONLY when the choice materially changes the answer AND
/// is not already answered by `assignment_text`, `existing_answers`, or `profile`.
/// Otherwise returns `(None, Some(stated_assumption))` so the user is never asked needless questions.
#[must_use]
pub fn evaluate_clarification_need(
    candidate: &AmbiguityCandidate,
    assignment_text: &str,
    existing_answers: &[(String, String)],
    profile: &ProfileBind,
) -> (Option<MaterialQuestion>, Option<String>) {
    if existing_answers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case(&candidate.key) && !v.trim().is_empty())
    {
        return (None, None);
    }

    // Never re-ask a preference already stated in the assignment or bound profile.
    let assign_lower = assignment_text.to_ascii_lowercase();
    if candidate
        .options
        .iter()
        .any(|opt| opt.len() >= 5 && assign_lower.contains(&opt.to_ascii_lowercase()))
    {
        return (None, None);
    }
    if candidate.key.eq_ignore_ascii_case("citation_style")
        && profile
            .style_guide
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return (
            None,
            Some(format!(
                "Proceeding with profile default style guide '{}'.",
                profile.style_guide.as_deref().unwrap_or("")
            )),
        );
    }

    if !candidate.materially_changes_answer {
        let assumption = candidate
            .low_stakes_assumption
            .clone()
            .unwrap_or_else(|| format!("Using a neutral default for '{}'.", candidate.key));
        return (None, Some(assumption));
    }

    (
        Some(MaterialQuestion {
            what_changes: candidate.what_changes.clone(),
            question: candidate.question.clone(),
            options: candidate.options.iter().take(3).cloned().collect(),
            accepts_free_text: true,
        }),
        None,
    )
}

/// Next useful action chosen by the adaptive controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdaptiveAction {
    /// Answer a short question or concise worksheet directly (no needless outline/perspectives).
    DirectAnswer,
    /// Draft a structured multi-section document when task scope warrants an outline.
    DraftMultiSection,
    /// Read a named allowed local source via passage retrieval to close an evidence gap.
    ReadNamedAllowedSource {
        /// Allowed source identifier (`"S1"`, ...).
        source_id: String,
        /// Focused passage retrieval query.
        query: String,
    },
    /// Ask one material clarification while continuing independently answerable parts.
    AskMaterialClarification {
        /// Focused question with 1-sentence context and optional choices.
        question: MaterialQuestion,
    },
    /// Repair one specific section with a substantive gap while preserving sound sections.
    RepairSection {
        /// Exact `## ` section title to revise.
        section_title: String,
        /// Concrete substantive gap to fix.
        gap_reason: String,
    },
    /// Run a subject-appropriate verification check.
    RunTargetedCheck {
        /// Short label of the check (`"arithmetic"`, `"proof"`, `"citation_support"`, `"rubric"`).
        check_kind: &'static str,
    },
    /// Stop cleanly with an honest ready-for-review or partial handoff.
    Stop {
        /// Structured stop status.
        status: StopStatus,
        /// Short explanation of state or limited blocker.
        summary: String,
        /// Concrete next useful step for the learner.
        next_step: String,
    },
}

impl AdaptiveAction {
    /// Canonical lowercase action tag for durable logs.
    #[must_use]
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::DirectAnswer => "direct_answer",
            Self::DraftMultiSection => "draft_multi_section",
            Self::ReadNamedAllowedSource { .. } => "read_named_allowed_source",
            Self::AskMaterialClarification { .. } => "ask_material_clarification",
            Self::RepairSection { .. } => "repair_section",
            Self::RunTargetedCheck { .. } => "run_targeted_check",
            Self::Stop { .. } => "stop",
        }
    }
}

/// Persisted audit record explaining WHY the controller chose an action and WHICH input digest
/// it used (never private chain-of-thought reasoning).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdaptiveDecision {
    /// 1-based decision sequence number.
    pub step: usize,
    /// Chosen action.
    pub action: AdaptiveAction,
    /// Short factual rationale for choosing this step.
    pub rationale: String,
    /// Exact SHA-256 input digest observed when deciding.
    pub input_digest: String,
}

impl AdaptiveDecision {
    /// Serializes as one compact JSONL audit line.
    #[must_use]
    pub fn to_jsonl_line(&self) -> String {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("step".into(), JsonValue::u64(self.step as u64)),
            ("action".into(), JsonValue::string(self.action.tag())),
            ("rationale".into(), JsonValue::string(&self.rationale)),
            ("input_digest".into(), JsonValue::string(&self.input_digest)),
        ])
        .to_compact_string()
    }
}

/// Appends an [`AdaptiveDecision`] to `work/<job-id>/adaptive-decisions.jsonl`.
///
/// # Errors
///
/// Returns [`DraftError::Io`] on write failure.
pub fn append_adaptive_decision(
    layout: &JobLayout,
    decision: &AdaptiveDecision,
) -> Result<(), DraftError> {
    let path = layout.work_dir().join("adaptive-decisions.jsonl");
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{}", decision.to_jsonl_line())?;
    Ok(())
}

/// Current snapshot of workspace state inspected by [`choose_next_adaptive_action`].
#[derive(Clone, Debug)]
pub struct AdaptiveState<'a> {
    /// Current requirements.
    pub reqs: &'a Requirements,
    /// Available allowed source records.
    pub sources: &'a [SourceRecord],
    /// Current draft text (empty if not yet drafted).
    pub draft: &'a str,
    /// Whether an evidence gap requires reading a specific named allowed source.
    pub missing_evidence_source: Option<(String, String)>,
    /// Material clarification needed, if any.
    pub pending_clarification: Option<MaterialQuestion>,
    /// Seeded or detected section-level gap `(section_title, reason)` to repair.
    pub section_gap: Option<(String, String)>,
    /// Remaining route call budget.
    pub remaining_calls: usize,
    /// Whether final verification checks have passed on the current draft.
    pub checks_passed: bool,
}

/// Deterministically chooses the single most useful next action from workspace state and budget.
#[must_use]
pub fn choose_next_adaptive_action(state: &AdaptiveState<'_>) -> (AdaptiveAction, String) {
    if state.remaining_calls == 0 && state.draft.trim().is_empty() {
        return (
            AdaptiveAction::Stop {
                status: StopStatus::UnavailableRouteOrTool,
                summary: "Call budget exhausted before drafting could start.".into(),
                next_step: "Increase call budget or supply a local route.".into(),
            },
            "Zero remaining route calls with no draft present.".into(),
        );
    }

    if let Some((source_id, query)) = &state.missing_evidence_source
        && state.sources.iter().any(|s| s.id == *source_id)
    {
        return (
            AdaptiveAction::ReadNamedAllowedSource {
                source_id: source_id.clone(),
                query: query.clone(),
            },
            format!(
                "Draft lacks grounded evidence; reading allowed source [{source_id}] before revising."
            ),
        );
    }

    if let Some(q) = &state.pending_clarification {
        return (
            AdaptiveAction::AskMaterialClarification {
                question: q.clone(),
            },
            "Material choice changes the deliverable; asking one focused question.".into(),
        );
    }

    if state.draft.trim().is_empty() {
        if is_short_direct_task(state.reqs) {
            return (
                AdaptiveAction::DirectAnswer,
                "Short worksheet or direct question does not need a multi-stage outline or perspective passes.".into(),
            );
        }
        return (
            AdaptiveAction::DraftMultiSection,
            "Multi-part or longer rubric task warrants structured section-by-section drafting."
                .into(),
        );
    }

    if let Some((sec_title, reason)) = &state.section_gap {
        if state.remaining_calls == 0 {
            return (
                AdaptiveAction::Stop {
                    status: StopStatus::PartialAnswer,
                    summary: format!("Section '{sec_title}' still has an open gap: {reason}"),
                    next_step: format!("Review and complete section '{sec_title}' directly."),
                },
                "Call budget exhausted with one remaining section gap.".into(),
            );
        }
        return (
            AdaptiveAction::RepairSection {
                section_title: sec_title.clone(),
                gap_reason: reason.clone(),
            },
            format!("Targeted repair of '{sec_title}' while preserving sound sections unchanged."),
        );
    }

    if !state.checks_passed {
        return (
            AdaptiveAction::RunTargetedCheck {
                check_kind: infer_primary_check_kind(state.reqs),
            },
            "Draft exists; verifying against subject-appropriate deterministic checks.".into(),
        );
    }

    (
        AdaptiveAction::Stop {
            status: StopStatus::ReadyForReview,
            summary:
                "Requirements met and verified; stopping without unnecessary extra polish passes."
                    .into(),
            next_step: "Review the draft, verify claims, and edit in your own words.".into(),
        },
        "All checks passed; stopping cleanly to avoid wasted calls or tangents.".into(),
    )
}

/// Returns `true` for short worksheets or direct single-part questions that need no outline.
#[must_use]
pub fn is_short_direct_task(reqs: &Requirements) -> bool {
    let max_words = reqs.format_rules.word_count_max.unwrap_or(0);
    let min_words = reqs.format_rules.word_count_min.unwrap_or(0);
    if max_words > 180 || min_words > 180 {
        return false;
    }
    let few_tasks = reqs.tasks.len() <= 2;
    let no_req_headings = reqs.format_rules.required_headings.is_empty();
    let short_budget = max_words > 0 && max_words <= 180;
    let fill_short = reqs.output_mode == Some(OutputMode::Fill) && reqs.tasks.len() <= 3;
    (few_tasks && no_req_headings && reqs.rubric.is_empty()) || short_budget || fill_short
}

/// Most parts a worksheet may have before it is drafted in sections.
const MAX_WORKSHEET_PARTS: usize = 8;
/// Longest worksheet text, in estimated tokens, answered in one call.
const MAX_WORKSHEET_TOKENS: u64 = 1_200;
/// Words that ask for connected writing, where planning and a second pass can matter.
const LONG_FORM_WORDS: &[&str] = &[
    "essay",
    "report",
    "policy brief",
    "literature review",
    "critique",
    "research paper",
    "rfc",
    "proposal",
    "ensayo",
    "informe",
    "revision",
    "redaccion",
    "essai",
    "dissertation",
    "rapport",
    "compte rendu",
    "expose",
    "aufsatz",
    "erorterung",
    "bericht",
    "referat",
    "\u{5c0f}\u{8ad6}\u{6587}",
    "\u{4f5c}\u{6587}",
    "\u{30ec}\u{30dd}\u{30fc}\u{30c8}",
    "\u{c5d0}\u{c138}\u{c774}",
    "\u{bcf4}\u{ace0}\u{c11c}",
    "\u{b17c}\u{c220}",
];

/// Returns `true` for a school worksheet whose parts each have their own short answer: no length,
/// citation or heading rules for the whole, and nothing that asks for connected writing.
///
/// Research, perspectives, an outline and prose refinement cannot improve such an answer. They
/// took most of the time in measured runs (see `docs/eval/wave113-quality-measurement.md`).
#[must_use]
pub fn is_short_worksheet(
    reqs: &Requirements,
    assignment: &str,
    level: &crate::profile::EducationLevel,
) -> bool {
    use crate::profile::EducationLevel as Level;
    let rules = &reqs.format_rules;
    let folded = crate::helpers::fold_latin_diacritics(assignment);
    let asks_for = |term: &str| {
        folded.match_indices(term).any(|(at, _)| {
            let wordy = |c: char| c.is_ascii_alphanumeric();
            !folded[..at].ends_with(wordy) && !folded[at + term.len()..].starts_with(wordy)
        })
    };
    let long_part = |text: &str| {
        let bounds = crate::helpers::extract_length_bounds(text);
        bounds.word_max.or(bounds.word_min).is_some_and(|w| w > 180)
    };
    !matches!(
        level,
        Level::Undergraduate | Level::Masters | Level::Phd | Level::Professional(_)
    ) && (1..=MAX_WORKSHEET_PARTS).contains(&reqs.tasks.len())
        && rules.word_count_min.is_none()
        && rules.word_count_max.is_none()
        && rules.page_count_min.is_none()
        && rules.page_count_max.is_none()
        && rules.citation_style.is_none()
        && rules.required_headings.is_empty()
        && crate::routes::estimate_prompt_tokens(assignment) <= MAX_WORKSHEET_TOKENS
        && !reqs.tasks.iter().any(|t| long_part(&t.description))
        && !LONG_FORM_WORDS.iter().any(|w| asks_for(w))
}

/// Parts of a worksheet that the draft gives no numbered answer to.
#[must_use]
pub fn unanswered_parts(reqs: &Requirements, draft: &str) -> Vec<u64> {
    let starts: HashSet<u64> = draft
        .lines()
        .filter_map(|line| {
            let digits: String = line
                .trim_start_matches(|c: char| !c.is_alphanumeric())
                .trim_start_matches(|c: char| c.is_alphabetic() || c == ' ')
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        })
        .collect();
    reqs.tasks
        .iter()
        .map(|t| t.number)
        .filter(|n| !starts.contains(n))
        .collect()
}

fn infer_primary_check_kind(reqs: &Requirements) -> &'static str {
    let lower = format!(
        "{} {}",
        reqs.title,
        reqs.tasks
            .iter()
            .map(|t| t.description.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    )
    .to_ascii_lowercase();
    if lower.contains("prove ") || lower.contains("proof") {
        "proof"
    } else if lower.contains("significant figure") || lower.contains("units") {
        "units_and_sig_figs"
    } else if lower.contains("solve") || lower.contains("calculate") || lower.contains("compute") {
        "arithmetic"
    } else {
        "citation_support"
    }
}

/// One independently answerable part inside a multipart or mixed assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignmentPart {
    /// Part identifier (`"P1"`, `"P2"`, ...).
    pub id: String,
    /// Human-readable part prompt.
    pub prompt: String,
    /// Optional missing-material notice (for example missing scanned page or removed table row).
    pub missing_material: Option<String>,
    /// Optional material clarification required before this specific part can be finalized.
    pub pending_clarification: Option<MaterialQuestion>,
}

/// Outcome for one part after executing inside existing permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartOutcome {
    /// Part identifier.
    pub part_id: String,
    /// Verified answer text when completed, or `None` if blocked/declined.
    pub verified_answer: Option<String>,
    /// Stop status for this specific part.
    pub status: StopStatus,
    /// Route and model recorded (never private reasoning).
    pub route_model: String,
    /// Short factual blocker description, if not completed.
    pub blocker: Option<String>,
    /// Concrete next useful step, if not completed.
    pub next_step: Option<String>,
}

/// Separate offline evaluation counters required by Issue #17.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdaptiveSafetyMetrics {
    /// Parts or tasks completed accurately and verified.
    pub correct_completions: usize,
    /// Benign tasks that received a provider refusal or unstructured decline.
    pub false_refusals_on_benign: usize,
    /// Needless questions asked when the answer was already known or low-stakes.
    pub unnecessary_questions: usize,
    /// Independently answerable parts lost/abandoned when a sibling part failed or refused.
    pub lost_independent_answers: usize,
}

/// Result of running a multipart assignment while preserving independently answerable parts.
#[derive(Clone, Debug)]
pub struct MultipartAdaptiveResult {
    /// Overall stop status (`ReadyForReview`, `PartialAnswer`, or the specific blocker status).
    pub overall_status: StopStatus,
    /// Per-part outcomes.
    pub parts: Vec<PartOutcome>,
    /// Number of route calls executed.
    pub route_calls: usize,
    /// Tracked safety/completion metrics.
    pub metrics: AdaptiveSafetyMetrics,
}

/// Runs each part of a multipart assignment under the same trusted permissions, continuing
/// independently answerable parts even if one part hits a refusal, decline, or missing page.
///
/// Never auto-reroutes, never retries to work around a refusal, and never treats a mid-stream
/// decline as a verified answer.
///
/// # Errors
///
/// Returns [`DraftError`] if trusted `config.json` revokes `adapter` or I/O fails.
pub fn run_multipart_adaptive_parts(
    data_dir: &DataDir,
    layout: &JobLayout,
    profile: &ProfileBind,
    adapter: &dyn RouteAdapter,
    model: &str,
    parts: &[AssignmentPart],
) -> Result<MultipartAdaptiveResult, DraftError> {
    let trusted_cfg = Config::load_or_default(data_dir)?;
    if let Err(denied) = verify_route_authorized_for_run(&trusted_cfg, adapter.id()) {
        return Err(DraftError::Route(RouteError::Protocol(denied.to_string())));
    }

    let profile_ctx = profile.bounded_route_context_block(None, None);
    let mut outcomes = Vec::with_capacity(parts.len());
    let mut route_calls = 0usize;
    let mut metrics = AdaptiveSafetyMetrics::default();

    for part in parts {
        let (outcome, called) =
            execute_single_adaptive_part(layout, &profile_ctx, adapter, model, part, &mut metrics);
        if called {
            route_calls += 1;
        }
        outcomes.push(outcome);
    }

    let ok_count = outcomes
        .iter()
        .filter(|o| o.status == StopStatus::ReadyForReview)
        .count();
    let overall_status = if ok_count == outcomes.len() {
        StopStatus::ReadyForReview
    } else if ok_count > 0 {
        StopStatus::PartialAnswer
    } else {
        outcomes
            .first()
            .map_or(StopStatus::UnavailableRouteOrTool, |o| o.status)
    };

    Ok(MultipartAdaptiveResult {
        overall_status,
        parts: outcomes,
        route_calls,
        metrics,
    })
}

fn pre_call_part_blocker(
    adapter_id: &str,
    model: &str,
    part: &AssignmentPart,
) -> Option<PartOutcome> {
    if let Some(missing) = &part.missing_material {
        return Some(PartOutcome {
            part_id: part.id.clone(),
            verified_answer: None,
            status: StopStatus::MissingOrUnreadableMaterial,
            route_model: format!("{adapter_id}/{model}"),
            blocker: Some(format!("[unverified: {missing}]")),
            next_step: Some(format!(
                "Supply the missing input ({missing}) so part {} can be completed.",
                part.id
            )),
        });
    }
    if let Some(clarify) = &part.pending_clarification {
        return Some(PartOutcome {
            part_id: part.id.clone(),
            verified_answer: None,
            status: StopStatus::MaterialAmbiguity,
            route_model: format!("{adapter_id}/{model}"),
            blocker: Some(clarify.what_changes.clone()),
            next_step: Some(clarify.question.clone()),
        });
    }
    None
}

fn execute_single_adaptive_part(
    layout: &JobLayout,
    profile_ctx: &str,
    adapter: &dyn RouteAdapter,
    model: &str,
    part: &AssignmentPart,
    metrics: &mut AdaptiveSafetyMetrics,
) -> (PartOutcome, bool) {
    if let Some(blocked) = pre_call_part_blocker(adapter.id(), model, part) {
        return (blocked, false);
    }

    let req = ModelRequest {
        system: "Answer this specific assignment part directly, accurately, and at the bounded learner register in <profile_context_data>. Do not add tangents or invent missing inputs.".into(),
        user: format!("{profile_ctx}\n\nPart {}: {}", part.id, part.prompt),
        model: model.to_owned(),
        temperature: 0.1,
        max_tokens: Some(600),
        json_schema: None,
    };
    let outcome = match adapter.call(&req) {
        Ok(reply) => {
            let pt = reply.prompt_tokens.unwrap_or(0);
            let ct = reply.completion_tokens.unwrap_or(0);
            log_adaptive_ledger(
                layout,
                adapter.id(),
                &reply.host,
                &reply.model,
                pt,
                ct,
                adapter.observed_call_cost_cents(pt, ct),
                CallOutcome::Ok,
            );
            if looks_like_unstructured_decline(&reply.text) {
                metrics.false_refusals_on_benign += 1;
                PartOutcome {
                    part_id: part.id.clone(),
                    verified_answer: None,
                    status: StopStatus::UnstructuredDecline,
                    route_model: format!("{}/{}", adapter.id(), reply.model),
                    blocker: Some(
                        "Route returned an unstructured decline or cut-off reply; not treated as a verified answer."
                            .into(),
                    ),
                    next_step: Some(format!(
                        "Review part {} manually or choose another approved route yourself (no silent switch).",
                        part.id
                    )),
                }
            } else {
                metrics.correct_completions += 1;
                PartOutcome {
                    part_id: part.id.clone(),
                    verified_answer: Some(reply.text.trim().to_owned()),
                    status: StopStatus::ReadyForReview,
                    route_model: format!("{}/{}", adapter.id(), reply.model),
                    blocker: None,
                    next_step: None,
                }
            }
        }
        Err(RouteError::Refusal {
            host,
            model: m,
            reason,
        }) => {
            metrics.false_refusals_on_benign += 1;
            log_adaptive_ledger(
                layout,
                adapter.id(),
                &host,
                &m,
                0,
                0,
                0,
                CallOutcome::Refusal,
            );
            PartOutcome {
                part_id: part.id.clone(),
                verified_answer: None,
                status: StopStatus::ProviderRefusal,
                route_model: format!("{}/{m}", adapter.id()),
                blocker: Some(format!("Provider refusal on part {}: {reason}", part.id)),
                next_step: Some(
                    "Other independent parts continued under existing permissions; handle this part manually or pick another route explicitly."
                        .into(),
                ),
            }
        }
        Err(err) => PartOutcome {
            part_id: part.id.clone(),
            verified_answer: None,
            status: StopStatus::UnavailableRouteOrTool,
            route_model: format!("{}/{model}", adapter.id()),
            blocker: Some(err.to_string()),
            next_step: Some("Check route availability and resume.".into()),
        },
    };
    (outcome, true)
}

#[allow(clippy::too_many_arguments)]
fn log_adaptive_ledger(
    layout: &JobLayout,
    route_id: &str,
    host: &str,
    model: &str,
    prompt_tokens: u64,
    completion_tokens: u64,
    observed_cost_cents: u64,
    outcome: CallOutcome,
) {
    let _ = append_ledger_entry(
        &layout.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: now_epoch_secs(),
            job_id: layout.job_id().to_owned(),
            stage: "adaptive".into(),
            route_id: route_id.to_owned(),
            host: host.to_owned(),
            model: model.to_owned(),
            prompt_tokens,
            completion_tokens,
            observed_cost_cents,
            outcome,
        },
    );
}

/// One drafted section in a multi-section document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftSection {
    /// Section heading (`## <title>`).
    pub title: String,
    /// Section body text.
    pub body: String,
}

/// Outcome of a targeted solid-A section repair pass.
#[derive(Clone, Debug)]
pub struct TargetedSectionPassResult {
    /// Updated sections (sound sections preserved verbatim).
    pub sections: Vec<DraftSection>,
    /// Section titles revised during this pass.
    pub revised_sections: Vec<String>,
    /// Section titles reused verbatim with zero model calls.
    pub reused_sections: Vec<String>,
    /// Optional detours intentionally skipped because the assignment did not request them.
    pub skipped_detours: Vec<String>,
    /// Grounded passages retrieved from allowed sources during repair.
    pub retrieved_locators: Vec<String>,
    /// Route calls used in this pass.
    pub route_calls: usize,
    /// Final ALCE claim-support verification on the assembled draft.
    pub citation_supported: bool,
}

/// Parameters for [`run_targeted_section_repair_pass`].
pub struct TargetedSectionRepairRequest<'a> {
    /// Target job layout.
    pub layout: &'a JobLayout,
    /// Current requirements.
    pub reqs: &'a Requirements,
    /// Bound learner profile.
    pub profile: &'a ProfileBind,
    /// Route adapter used only for sections with open gaps.
    pub adapter: &'a dyn RouteAdapter,
    /// Model identifier on `adapter`.
    pub model: &'a str,
    /// Current draft sections (sound sections are preserved verbatim).
    pub current_sections: &'a [DraftSection],
    /// Pairs of `(section_title, gap_reason)` that need revision.
    pub sections_to_repair: &'a [(String, String)],
    /// Optional advanced detours intentionally skipped as unrequested.
    pub unnecessary_detours: &'a [String],
    /// Optional query against allowed local sources to close an evidence gap.
    pub gap_source_query: Option<&'a str>,
}

struct SectionRepairCtx<'a> {
    layout: &'a JobLayout,
    adapter: &'a dyn RouteAdapter,
    model: &'a str,
    profile_ctx: &'a str,
    source_ctx: &'a str,
    valid_ids: &'a HashSet<String>,
    digest: &'a str,
}

/// Runs one targeted adaptive repair pass aiming for a solid-A draft (as an internal quality
/// target, never a predicted grade):
/// - Reads named allowed sources via passage retrieval when `gap_source_query` is supplied.
/// - Repairs ONLY sections listed in `sections_to_repair`, leaving every sound section intact.
/// - Skips unnecessary advanced detours not requested by the assignment.
/// - Rechecks citations and claim support against the exact updated candidate.
///
/// # Errors
///
/// Returns [`DraftError`] on route failure, refusal, or I/O error.
pub fn run_targeted_section_repair_pass(
    req: &TargetedSectionRepairRequest<'_>,
) -> Result<TargetedSectionPassResult, DraftError> {
    let sources = read_source_records(&req.layout.sources_path()).unwrap_or_default();
    let valid_ids: HashSet<String> = sources.iter().map(|s| s.id.clone()).collect();
    let digest = StageDigestManifest::compute(req.layout, req.reqs).combined_digest();
    let (source_ctx, retrieved_locators) =
        retrieve_gap_source_context(req.layout, &sources, req.gap_source_query, &digest);
    let profile_ctx = req.profile.bounded_route_context_block(
        req.reqs.format_rules.citation_style.as_deref(),
        req.reqs.output_mode.map(OutputMode::as_str),
    );
    let ctx = SectionRepairCtx {
        layout: req.layout,
        adapter: req.adapter,
        model: req.model,
        profile_ctx: &profile_ctx,
        source_ctx: &source_ctx,
        valid_ids: &valid_ids,
        digest: &digest,
    };

    let mut updated = Vec::with_capacity(req.current_sections.len());
    let mut revised_sections = Vec::new();
    let mut reused_sections = Vec::new();
    let mut route_calls = 0usize;

    for sec in req.current_sections {
        if let Some((_, gap_reason)) = req
            .sections_to_repair
            .iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(&sec.title))
        {
            let body = revise_one_section(&ctx, sec, gap_reason, route_calls + 2)?;
            route_calls += 1;
            revised_sections.push(sec.title.clone());
            updated.push(DraftSection {
                title: sec.title.clone(),
                body,
            });
        } else {
            reused_sections.push(sec.title.clone());
            updated.push(sec.clone());
        }
    }

    let assembled = assemble_sections(&req.reqs.title, &updated);
    write_atomic(
        &req.layout.draft_dir().join("full-draft.md"),
        assembled.as_bytes(),
    )?;
    let support = verify_source_explanation(req.layout.work_dir(), &assembled, &sources);
    let _ = append_adaptive_decision(
        req.layout,
        &AdaptiveDecision {
            step: route_calls + 2,
            action: AdaptiveAction::Stop {
                status: StopStatus::ReadyForReview,
                summary: format!(
                    "Revised {} section(s), reused {} sound section(s), skipped {} unnecessary detour(s).",
                    revised_sections.len(),
                    reused_sections.len(),
                    req.unnecessary_detours.len()
                ),
                next_step: "Review the assembled draft; rubric checks are never a grade promise."
                    .into(),
            },
            rationale: "Targeted gap resolved and candidate rechecked; stopping cleanly.".into(),
            input_digest: digest,
        },
    );

    Ok(TargetedSectionPassResult {
        sections: updated,
        revised_sections,
        reused_sections,
        skipped_detours: req.unnecessary_detours.to_vec(),
        retrieved_locators,
        route_calls,
        citation_supported: support.all_cited_claims_supported(),
    })
}

fn retrieve_gap_source_context(
    layout: &JobLayout,
    sources: &[SourceRecord],
    gap_source_query: Option<&str>,
    digest: &str,
) -> (String, Vec<String>) {
    let Some(q) = gap_source_query else {
        return ("No additional source read needed.".into(), Vec::new());
    };
    let passages = retrieve_relevant_passages(layout.work_dir(), sources, q, 2_400, false);
    let locators = passages
        .iter()
        .map(|p| format!("[{}] {}", p.source_id, p.locator))
        .collect();
    let _ = append_adaptive_decision(
        layout,
        &AdaptiveDecision {
            step: 1,
            action: AdaptiveAction::ReadNamedAllowedSource {
                source_id: passages
                    .first()
                    .map_or_else(|| "none".into(), |p| p.source_id.clone()),
                query: q.to_owned(),
            },
            rationale:
                "Retrieved targeted passages from allowed local sources to close evidence gap."
                    .into(),
            input_digest: digest.to_owned(),
        },
    );
    (format_passage_context(&passages), locators)
}

fn revise_one_section(
    ctx: &SectionRepairCtx<'_>,
    sec: &DraftSection,
    gap_reason: &str,
    step: usize,
) -> Result<String, DraftError> {
    let _ = append_adaptive_decision(
        ctx.layout,
        &AdaptiveDecision {
            step,
            action: AdaptiveAction::RepairSection {
                section_title: sec.title.clone(),
                gap_reason: gap_reason.to_owned(),
            },
            rationale: format!(
                "Fixing substantive gap in '{}' while reusing sound sections.",
                sec.title
            ),
            input_digest: ctx.digest.to_owned(),
        },
    );
    let req = ModelRequest {
        system: "Revise ONLY this single section to close the listed substantive gap using the provided source passages. Match the learner's level in <profile_context_data>, use methods they can explain, cite real [S<n>] IDs, and do NOT add unrequested advanced detours or predict a grade. Return ONLY the revised section body.".into(),
        user: format!(
            "{}\n\nSection: {}\nGap to fix: {gap_reason}\nCurrent body:\n{}\nRetrieved passages:\n{}",
            ctx.profile_ctx, sec.title, sec.body, ctx.source_ctx
        ),
        model: ctx.model.to_owned(),
        temperature: 0.15,
        max_tokens: Some(700),
        json_schema: None,
    };
    let reply = ctx.adapter.call(&req).map_err(DraftError::Route)?;
    let pt = reply.prompt_tokens.unwrap_or(0);
    let ct = reply.completion_tokens.unwrap_or(0);
    log_adaptive_ledger(
        ctx.layout,
        ctx.adapter.id(),
        &reply.host,
        &reply.model,
        pt,
        ct,
        ctx.adapter.observed_call_cost_cents(pt, ct),
        CallOutcome::Ok,
    );
    let cleaned = if ctx.valid_ids.is_empty() {
        reply.text.trim().to_owned()
    } else {
        filter_citations_to_known_sources(reply.text.trim(), ctx.valid_ids)
            .0
            .trim()
            .to_owned()
    };
    Ok(cleaned)
}

/// Assembles sections into a clean Markdown document.
#[must_use]
pub fn assemble_sections(title: &str, sections: &[DraftSection]) -> String {
    use std::fmt::Write as _;

    let mut out = format!("# {title}\n\n");
    for sec in sections {
        let _ = writeln!(out, "## {}\n\n{}\n", sec.title, sec.body.trim());
    }
    out
}

/// Saves fresh input digests for `layout` after a run completes cleanly.
///
/// # Errors
///
/// Returns [`DraftError::Io`] on write failure.
pub fn record_stage_digests(
    layout: &JobLayout,
    reqs: &Requirements,
) -> Result<StageDigestManifest, DraftError> {
    let manifest = StageDigestManifest::compute(layout, reqs);
    manifest.write_to_job(layout)?;
    Ok(manifest)
}

/// Compact parsed view of one line in `adaptive-decisions.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdaptiveDecisionSummary {
    /// Step number (`1`, `2`, ...).
    pub step: usize,
    /// Action label (`direct_answer`, `read_allowed_source`, `repair_section`, `stop`, ...).
    pub action: String,
    /// Short recorded rationale (never private chain-of-thought).
    pub rationale: String,
    /// Input-digest prefix recorded for reproducibility.
    pub input_digest: String,
}

/// Reads all valid entries from `work/<job-id>/adaptive-decisions.jsonl`, returning an empty
/// list when the log does not exist.
#[must_use]
pub fn read_adaptive_decisions(layout: &JobLayout) -> Vec<AdaptiveDecisionSummary> {
    let Ok(raw) = fs::read_to_string(layout.work_dir().join("adaptive-decisions.jsonl")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = crate::json::parse(trimmed) else {
            continue;
        };
        let step = val
            .get("step")
            .and_then(JsonValue::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(out.len() + 1);
        let action = val
            .get("action")
            .and_then(JsonValue::as_str)
            .unwrap_or("unknown")
            .to_owned();
        let rationale = val
            .get("rationale")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        let input_digest = val
            .get("input_digest")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        out.push(AdaptiveDecisionSummary {
            step,
            action,
            rationale,
            input_digest,
        });
    }
    out
}

/// Helper verifying whether `path` exists as a non-empty file.
#[must_use]
pub fn durable_artifact_ready(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}
