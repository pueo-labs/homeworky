//! Dynamic Learning Studio agent harness (Issue #51, Wave B).
//!
//! Operates strictly inside `<data-dir>/learning-studio/<profile-id>/` using existing
//! `RouteAdapter::call_chat` contracts with zero external dependencies:
//! - Exposes five workspace-scoped dynamic operations (`studio_research`, `studio_plan`,
//!   `studio_teach`, `studio_practice`, `studio_reflect`) as available tools, never as
//!   compulsory linear stages.
//! - Rejects irrelevant local sources deterministically, blocks revoked or tampered
//!   sources fail-closed, and verifies `[L<n>, p<m>]` citation locators and `[judgment]`
//!   labels on tutor and worked-example outputs.
//! - Enforces `$0` local-only defaults and explicit cost ceilings before every turn with
//!   `auto_rerouted = false` on refusal or budget stop.
//! - Preserves a secret-scrubbed, parent-linked JSONL session transcript
//!   (`studio-session.jsonl`) supporting context compaction, mid-session cancellation, and
//!   cross-restart resume.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::harness::scrub_session_secrets;
use crate::json::{self, JsonValue};
use crate::passages::sha256_hex;
use crate::paths::{
    MAX_TEXT_FILE_BYTES, read_bounded_text_file, validate_id, write_private_atomic,
};
use crate::retention::now_epoch_secs;
use crate::routes::{
    BillingPool, ChatMessage, ChatRequest, ChatRole, RouteAdapter, RouteError, ToolCall,
    ToolDefinition, estimate_prompt_tokens,
};
use crate::studio::{
    ArtifactAuthor, MasteryState, SourcePolicy, SteeringAction, StudioError, StudioMilestone,
    StudioOperation, StudioPlan, StudioProfile, StudioSourceRef, StudioStore, apply_steering,
    record_artifact, reject_symlink_if_exists,
};

/// Hard ceiling on Learning Studio agent turns per invocation.
pub const MAX_STUDIO_TURNS_CEILING: usize = 16;

/// Maximum tool calls processed in one assistant turn.
pub const MAX_STUDIO_TOOL_CALLS_PER_TURN: usize = 6;

/// Maximum persisted size of `studio-session.jsonl` per profile (512 KiB).
pub const MAX_STUDIO_SESSION_BYTES: usize = 512 * 1024;

/// Default local context window budget in tokens when adapter does not report one.
pub const DEFAULT_STUDIO_CONTEXT_WINDOW: u64 = 4_096;

/// Configuration for one dynamic Learning Studio harness run or resume.
#[derive(Clone, Debug)]
pub struct StudioHarnessConfig {
    /// Target model identifier on the local or explicitly permitted route.
    pub model: String,
    /// Maximum agent turns (clamped to `1..=MAX_STUDIO_TURNS_CEILING`).
    pub max_turns: usize,
    /// Sampling temperature passed to `RouteAdapter::call_chat`.
    pub temperature: f64,
    /// Optional explicit context window override in tokens (for deterministic compaction tests).
    pub context_window_override: Option<u64>,
    /// Estimated cost per 1,000 tokens in USD cents (`0` for local `$0` models).
    pub estimated_cents_per_1k_tokens: u64,
    /// Optional deterministic cancellation trigger after completing `N` turns.
    pub cancel_after_turn: Option<usize>,
    /// Additional revoked source receipt IDs blocked for this invocation.
    pub revoked_source_ids: Vec<String>,
    /// Logical session label recorded on transcript entries.
    pub session_id: String,
}

impl StudioHarnessConfig {
    /// Builds a `$0` local-only default configuration for `model`.
    #[must_use]
    pub fn local_default(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            max_turns: 8,
            temperature: 0.2,
            context_window_override: None,
            estimated_cents_per_1k_tokens: 0,
            cancel_after_turn: None,
            revoked_source_ids: Vec::new(),
            session_id: "session-1".to_owned(),
        }
    }
}

/// Terminal stop reason for a Learning Studio harness invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioStopReason {
    /// Agent completed the requested learning interaction cleanly.
    Completed,
    /// Learner or caller cancelled execution cleanly mid-session.
    Cancelled,
    /// Loop circuit breaker stopped repeated failing or oscillating tool calls.
    LoopBounded,
    /// Configured `$0` or explicit cost ceiling halted before exceeding budget.
    CostCeilingReached,
    /// Underlying route refused the request (terminal, `auto_rerouted = false`).
    RouteRefusal,
    /// Reached `max_turns` bound cleanly.
    TurnLimitReached,
}

impl StudioStopReason {
    /// Stable lowercase identifier used in JSON receipts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::LoopBounded => "loop-bounded",
            Self::CostCeilingReached => "cost-ceiling-reached",
            Self::RouteRefusal => "route-refusal",
            Self::TurnLimitReached => "turn-limit-reached",
        }
    }
}

/// One parent-linked entry in `<data-dir>/learning-studio/<profile-id>/studio-session.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioSessionEntry {
    /// Stable monotonic entry identifier (`"s1"`, `"s2"`, ...).
    pub id: String,
    /// Parent entry identifier (`None` for the initial session root).
    pub parent_id: Option<String>,
    /// Session identifier grouping related turns.
    pub session_id: String,
    /// 1-based turn index (`0` for init/resume markers).
    pub turn: usize,
    /// Entry kind (`"init"`, `"resume"`, `"tool_call"`, `"tool_result"`, `"tool_error"`,
    /// `"tool_refused"`, `"compaction"`, `"cancelled"`, `"refusal"`, `"finish"`).
    pub kind: String,
    /// Learning Studio operation associated with this entry, if applicable.
    pub operation: Option<StudioOperation>,
    /// Tool name invoked, if applicable.
    pub tool_name: Option<String>,
    /// Secret-scrubbed human-readable summary.
    pub summary: String,
    /// Observed prompt tokens, if reported.
    pub prompt_tokens: Option<u64>,
    /// Observed completion tokens, if reported.
    pub completion_tokens: Option<u64>,
    /// Timestamp (Unix epoch seconds).
    pub epoch_secs: u64,
}

impl StudioSessionEntry {
    /// Serializes this entry to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let mut fields = vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("id".into(), JsonValue::string(&self.id)),
            (
                "parent_id".into(),
                self.parent_id
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("session_id".into(), JsonValue::string(&self.session_id)),
            ("turn".into(), JsonValue::u64(self.turn as u64)),
            ("kind".into(), JsonValue::string(&self.kind)),
            (
                "operation".into(),
                self.operation
                    .map_or(JsonValue::Null, |op| JsonValue::string(op.as_str())),
            ),
            (
                "tool_name".into(),
                self.tool_name
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("summary".into(), JsonValue::string(&self.summary)),
            ("epoch_secs".into(), JsonValue::u64(self.epoch_secs)),
        ];
        if let Some(pt) = self.prompt_tokens {
            fields.push(("prompt_tokens".into(), JsonValue::u64(pt)));
        }
        if let Some(ct) = self.completion_tokens {
            fields.push(("completion_tokens".into(), JsonValue::u64(ct)));
        }
        JsonValue::Object(fields)
    }

    /// Serializes this entry to a single compact JSONL line.
    #[must_use]
    pub fn to_jsonl_line(&self) -> String {
        self.to_json().to_compact_string()
    }

    /// Parses one JSONL line into a [`StudioSessionEntry`].
    #[must_use]
    pub fn from_jsonl_line(line: &str) -> Option<Self> {
        let val = json::parse(line).ok()?;
        let operation = match val.get_str("operation") {
            Some(op) => StudioOperation::parse(op).ok(),
            None => None,
        };
        Some(Self {
            id: val.get_str("id")?.to_owned(),
            parent_id: val.get_str("parent_id").map(str::to_owned),
            session_id: val.get_str("session_id").unwrap_or("session-1").to_owned(),
            turn: usize::try_from(val.get_u64("turn").unwrap_or(0)).unwrap_or(0),
            kind: val.get_str("kind")?.to_owned(),
            operation,
            tool_name: val.get_str("tool_name").map(str::to_owned),
            summary: val.get_str("summary").unwrap_or("").to_owned(),
            prompt_tokens: val.get_u64("prompt_tokens"),
            completion_tokens: val.get_u64("completion_tokens"),
            epoch_secs: val.get_u64("epoch_secs").unwrap_or(0),
        })
    }
}

/// One paragraph indexed from a verified local [`StudioSourceRef`] with a stable locator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedPassage {
    /// Attached source receipt identifier (`L1`, `L2`, ...).
    pub source_id: String,
    /// 1-based paragraph index within the source document.
    pub paragraph_index: usize,
    /// Stable citation locator (for example `"[L1, p2]"`).
    pub locator: String,
    /// 1-based starting line number in the source document.
    pub line_start: usize,
    /// 1-based ending line number in the source document.
    pub line_end: usize,
    /// Raw paragraph text.
    pub text: String,
}

/// Record of an attached local source rejected as irrelevant to the learner's query/focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedSource {
    /// Attached source receipt identifier.
    pub source_id: String,
    /// Document title.
    pub title: String,
    /// Deterministic explanation for rejection.
    pub reason: String,
}

impl RejectedSource {
    /// Serializes this rejection record to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("source_id".into(), JsonValue::string(&self.source_id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("reason".into(), JsonValue::string(&self.reason)),
        ])
    }
}

/// Deterministic audit of citation locators, revoked citations, and evidence-only claims.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvidenceAuditReceipt {
    /// All verified citation locators found (for example `"[L1, p1]"`).
    pub cited_locators: Vec<String>,
    /// Number of cited claims backed by lexical/numeric overlap with their cited passage.
    pub verified_claims: usize,
    /// Number of unsourced tutor insights explicitly labeled `[judgment]`.
    pub judgment_labeled_claims: usize,
    /// Sentences making factual/numeric assertions without valid passage support or `[judgment]`.
    pub ungrounded_claims: Vec<String>,
    /// Citations pointing to a revoked or tampered source.
    pub revoked_citations: Vec<String>,
    /// Citations pointing to an unknown source ID or out-of-range paragraph locator.
    pub unknown_citations: Vec<String>,
    /// True only when zero ungrounded, revoked, or unknown citations occurred.
    pub all_claims_accounted_for: bool,
}

impl EvidenceAuditReceipt {
    /// Serializes this evidence audit receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "cited_locators".into(),
                JsonValue::Array(self.cited_locators.iter().map(JsonValue::string).collect()),
            ),
            (
                "verified_claims".into(),
                JsonValue::u64(self.verified_claims as u64),
            ),
            (
                "judgment_labeled_claims".into(),
                JsonValue::u64(self.judgment_labeled_claims as u64),
            ),
            (
                "ungrounded_claims".into(),
                JsonValue::Array(
                    self.ungrounded_claims
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            (
                "revoked_citations".into(),
                JsonValue::Array(
                    self.revoked_citations
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            (
                "unknown_citations".into(),
                JsonValue::Array(
                    self.unknown_citations
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            (
                "all_claims_accounted_for".into(),
                JsonValue::Bool(self.all_claims_accounted_for),
            ),
        ])
    }
}

/// Complete receipt returned by [`run_studio_harness`] or [`resume_studio_harness`].
#[derive(Clone, Debug)]
pub struct StudioHarnessResult {
    /// Owning profile identifier.
    pub profile_id: String,
    /// Session identifier for this run.
    pub session_id: String,
    /// Terminal stop reason.
    pub stop_reason: StudioStopReason,
    /// Always `false`: Learning Studio never silently reroutes to another provider.
    pub auto_rerouted: bool,
    /// Number of model turns executed in this invocation.
    pub turns_executed: usize,
    /// Exact sequence of dynamic operations selected by the agent.
    pub operations_executed: Vec<StudioOperation>,
    /// Final learner-facing response or reflection summary.
    pub final_response: String,
    /// Explicitly labeled model-authored worked examples generated during this run.
    pub worked_examples: Vec<String>,
    /// Unseen near-transfer or practice prompts offered for unaided learner attempt.
    pub near_transfer_prompts: Vec<String>,
    /// Attached local sources rejected as irrelevant during research.
    pub rejected_irrelevant_sources: Vec<RejectedSource>,
    /// Source IDs blocked because they were explicitly revoked or modified/deleted on disk.
    pub revoked_sources_blocked: Vec<String>,
    /// Evidence-only and citation-locator verification receipt across tutor/example outputs.
    pub evidence_audit: EvidenceAuditReceipt,
    /// Count of malformed tool calls caught and returned as structured `TOOL_ERROR` feedback.
    pub malformed_tool_calls: usize,
    /// Count of disallowed or policy-violating tool calls blocked with `TOOL_REFUSED`.
    pub tool_refusals: usize,
    /// Number of context-window compactions triggered during this run.
    pub compaction_count: usize,
    /// Estimated total spend in USD cents (`0` for local `$0` runs).
    pub estimated_cost_cents: u64,
    /// Verbatim host/model/reason when `stop_reason == StudioStopReason::RouteRefusal`.
    pub refusal_detail: Option<String>,
    /// Path to `<data-dir>/learning-studio/<profile-id>/studio-session.jsonl`.
    pub transcript_path: PathBuf,
    /// Total entries persisted in `studio-session.jsonl` after this invocation.
    pub transcript_entries: usize,
    /// Prior entry ID resumed from, if invoked via [`resume_studio_harness`].
    pub resumed_from_entry_id: Option<String>,
}

impl StudioHarnessResult {
    /// Serializes this run receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("session_id".into(), JsonValue::string(&self.session_id)),
            (
                "stop_reason".into(),
                JsonValue::string(self.stop_reason.as_str()),
            ),
            ("auto_rerouted".into(), JsonValue::Bool(self.auto_rerouted)),
            (
                "turns_executed".into(),
                JsonValue::u64(self.turns_executed as u64),
            ),
            (
                "operations_executed".into(),
                JsonValue::Array(
                    self.operations_executed
                        .iter()
                        .map(|op| JsonValue::string(op.as_str()))
                        .collect(),
                ),
            ),
            (
                "final_response".into(),
                JsonValue::string(&self.final_response),
            ),
            (
                "worked_examples".into(),
                JsonValue::Array(self.worked_examples.iter().map(JsonValue::string).collect()),
            ),
            (
                "near_transfer_prompts".into(),
                JsonValue::Array(
                    self.near_transfer_prompts
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            (
                "rejected_irrelevant_sources".into(),
                JsonValue::Array(
                    self.rejected_irrelevant_sources
                        .iter()
                        .map(RejectedSource::to_json)
                        .collect(),
                ),
            ),
            (
                "revoked_sources_blocked".into(),
                JsonValue::Array(
                    self.revoked_sources_blocked
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            ("evidence_audit".into(), self.evidence_audit.to_json()),
            (
                "malformed_tool_calls".into(),
                JsonValue::u64(self.malformed_tool_calls as u64),
            ),
            (
                "tool_refusals".into(),
                JsonValue::u64(self.tool_refusals as u64),
            ),
            (
                "compaction_count".into(),
                JsonValue::u64(self.compaction_count as u64),
            ),
            (
                "estimated_cost_cents".into(),
                JsonValue::u64(self.estimated_cost_cents),
            ),
            (
                "refusal_detail".into(),
                self.refusal_detail
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "transcript_entries".into(),
                JsonValue::u64(self.transcript_entries as u64),
            ),
            (
                "resumed_from_entry_id".into(),
                self.resumed_from_entry_id
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
            ("not_a_school_submission".into(), JsonValue::Bool(true)),
        ])
    }
}

/// Returns the five strictly workspace-scoped Learning Studio tool definitions.
///
/// Operations (`research`, `plan`, `teach`, `practice`, `reflect`) are available tools
/// chosen dynamically by the agent and learner rather than compulsory linear stages.
/// Exposes zero shell, arbitrary file, or network tools.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn studio_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "studio_research".into(),
            description: "Retrieve relevant passages with [L<n>, p<m>] locators from attached local sources; rejects irrelevant or revoked sources.".into(),
            parameters: JsonValue::Object(vec![
                ("type".into(), JsonValue::string("object")),
                (
                    "properties".into(),
                    JsonValue::Object(vec![
                        (
                            "query".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "source_id".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                    ]),
                ),
                (
                    "required".into(),
                    JsonValue::Array(vec![JsonValue::string("query")]),
                ),
            ]),
        },
        ToolDefinition {
            name: "studio_plan".into(),
            description: "Propose or adjust an editable Learning Studio objective or apply learner steering within the profile time budget.".into(),
            parameters: JsonValue::Object(vec![
                ("type".into(), JsonValue::string("object")),
                (
                    "properties".into(),
                    JsonValue::Object(vec![
                        (
                            "action".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "title".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "duration_minutes".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("integer"))]),
                        ),
                        (
                            "rationale".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "aspiration".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "milestone_id".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                    ]),
                ),
                (
                    "required".into(),
                    JsonValue::Array(vec![JsonValue::string("action")]),
                ),
            ]),
        },
        ToolDefinition {
            name: "studio_teach".into(),
            description: "Explain insights, tradeoffs, or premise critiques using verified [L<n>, p<m>] locators or explicit [judgment] tags.".into(),
            parameters: JsonValue::Object(vec![
                ("type".into(), JsonValue::string("object")),
                (
                    "properties".into(),
                    JsonValue::Object(vec![
                        (
                            "topic".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "explanation".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                    ]),
                ),
                (
                    "required".into(),
                    JsonValue::Array(vec![
                        JsonValue::string("topic"),
                        JsonValue::string("explanation"),
                    ]),
                ),
            ]),
        },
        ToolDefinition {
            name: "studio_practice".into(),
            description: "Generate either a clearly labeled model worked example or an unseen near-transfer prompt for unaided learner practice.".into(),
            parameters: JsonValue::Object(vec![
                ("type".into(), JsonValue::string("object")),
                (
                    "properties".into(),
                    JsonValue::Object(vec![
                        (
                            "mode".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "milestone_id".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "content".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "claim_mastery".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("boolean"))]),
                        ),
                    ]),
                ),
                (
                    "required".into(),
                    JsonValue::Array(vec![
                        JsonValue::string("mode"),
                        JsonValue::string("content"),
                    ]),
                ),
            ]),
        },
        ToolDefinition {
            name: "studio_reflect".into(),
            description: "Conclude the session turn with open uncertainties, cited sources, and why the next optional direction fits.".into(),
            parameters: JsonValue::Object(vec![
                ("type".into(), JsonValue::string("object")),
                (
                    "properties".into(),
                    JsonValue::Object(vec![
                        (
                            "summary".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "next_operation".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                        (
                            "uncertainty".into(),
                            JsonValue::Object(vec![("type".into(), JsonValue::string("string"))]),
                        ),
                    ]),
                ),
                (
                    "required".into(),
                    JsonValue::Array(vec![JsonValue::string("summary")]),
                ),
            ]),
        },
    ]
}

/// Reads all persisted parent-linked session transcript entries for `profile_id`.
///
/// # Errors
///
/// Returns [`StudioError`] if `profile_id` is invalid or the transcript path is a symlink.
pub fn read_studio_session(
    store: &StudioStore,
    profile_id: &str,
) -> Result<Vec<StudioSessionEntry>, StudioError> {
    let dir = store.profile_dir(profile_id)?;
    let path = dir.join("studio-session.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    reject_symlink_if_exists(&path)?;
    let raw = read_bounded_text_file(&path, MAX_STUDIO_SESSION_BYTES as u64)?;
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(entry) = StudioSessionEntry::from_jsonl_line(trimmed) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Renders a compact ASCII parent-linked tree for persisted Learning Studio session entries.
#[must_use]
pub fn render_studio_session_tree(entries: &[StudioSessionEntry]) -> String {
    if entries.is_empty() {
        return "No Learning Studio session transcript recorded yet.".to_owned();
    }
    let mut out = String::new();
    for entry in entries {
        let parent = entry.parent_id.as_deref().unwrap_or("root");
        let op = entry.operation.map_or("-", StudioOperation::as_str);
        let tool = entry.tool_name.as_deref().unwrap_or("-");
        let _ = writeln!(
            out,
            "{} (parent={}, session={}, turn={}, kind={}, op={}, tool={}): {}",
            entry.id, parent, entry.session_id, entry.turn, entry.kind, op, tool, entry.summary
        );
    }
    out
}

/// Deterministically verifies `[L<n>]` / `[L<n>, p<m>]` citations and evidence-only claims
/// across `text` against verified active passages and revoked source IDs.
#[must_use]
pub fn verify_studio_evidence_claims<S1: std::hash::BuildHasher, S2: std::hash::BuildHasher>(
    text: &str,
    active_passages: &[IndexedPassage],
    known_source_ids: &HashSet<String, S1>,
    revoked_source_ids: &HashSet<String, S2>,
) -> EvidenceAuditReceipt {
    let mut receipt = EvidenceAuditReceipt::default();
    let mut by_source: HashMap<&str, Vec<&IndexedPassage>> = HashMap::new();
    for p in active_passages {
        by_source.entry(p.source_id.as_str()).or_default().push(p);
    }

    let mut cited_set = HashSet::new();
    let mut revoked_set = HashSet::new();
    let mut unknown_set = HashSet::new();

    for sentence in split_claim_sentences(text) {
        let trimmed = sentence.trim();
        if trimmed.len() < 12 {
            continue;
        }
        let has_judgment = trimmed.to_ascii_lowercase().contains("[judgment]");
        let citations = extract_studio_citations(trimmed);

        if citations.is_empty() {
            if has_judgment {
                receipt.judgment_labeled_claims += 1;
            } else if looks_like_factual_claim(trimmed) {
                receipt
                    .ungrounded_claims
                    .push(truncate_preview(trimmed, 160));
            }
            continue;
        }

        let mut sentence_supported = false;
        let claim_body = strip_bracket_tags(trimmed);
        let claim_tokens = extract_meaningful_tokens(&claim_body);
        let claim_numbers = extract_numeric_tokens(&claim_body);

        for (src_id, para_opt) in citations {
            if revoked_source_ids.contains(&src_id) {
                if revoked_set.insert(src_id.clone()) {
                    receipt.revoked_citations.push(src_id);
                }
                continue;
            }
            if !known_source_ids.contains(&src_id) {
                let label = format_locator(&src_id, para_opt);
                if unknown_set.insert(label.clone()) {
                    receipt.unknown_citations.push(label);
                }
                continue;
            }
            let Some(passages) = by_source.get(src_id.as_str()) else {
                let label = format_locator(&src_id, para_opt);
                if unknown_set.insert(label.clone()) {
                    receipt.unknown_citations.push(label);
                }
                continue;
            };

            let target_passages: Vec<&IndexedPassage> = if let Some(p_idx) = para_opt {
                passages
                    .iter()
                    .copied()
                    .filter(|p| p.paragraph_index == p_idx)
                    .collect()
            } else {
                passages.clone()
            };

            if target_passages.is_empty() {
                let label = format_locator(&src_id, para_opt);
                if unknown_set.insert(label.clone()) {
                    receipt.unknown_citations.push(label);
                }
                continue;
            }

            let locator = format_locator(&src_id, para_opt);
            if passage_supports_claim(&target_passages, &claim_tokens, &claim_numbers) {
                sentence_supported = true;
                if cited_set.insert(locator.clone()) {
                    receipt.cited_locators.push(locator);
                }
            }
        }

        if sentence_supported {
            receipt.verified_claims += 1;
        } else if has_judgment {
            receipt.judgment_labeled_claims += 1;
        } else {
            receipt
                .ungrounded_claims
                .push(truncate_preview(trimmed, 160));
        }
    }

    receipt.cited_locators.sort();
    receipt.revoked_citations.sort();
    receipt.unknown_citations.sort();
    receipt.all_claims_accounted_for = receipt.ungrounded_claims.is_empty()
        && receipt.revoked_citations.is_empty()
        && receipt.unknown_citations.is_empty();
    receipt
}

/// Runs the dynamic Learning Studio agent harness for `profile` and `plan`.
///
/// Operations (`research`, `plan`, `teach`, `practice`, `reflect`) are available workspace-scoped
/// tools chosen dynamically in response to `learner_request` and evidence. Enforces `$0` local-only
/// defaults, cost ceilings, irrelevant-source rejection, revoked-source blocking, citation/locator
/// verification, context compaction, cancellation, and secret-scrubbed transcript persistence.
///
/// # Errors
///
/// Returns [`StudioError`] if profile/plan validation fails, profile scope mismatches, a paid
/// adapter is supplied when `LocalOnly` or `$0` cap applies, or transcript persistence fails.
pub fn run_studio_harness(
    store: &StudioStore,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    learner_request: &str,
    adapter: &dyn RouteAdapter,
    config: &StudioHarnessConfig,
) -> Result<StudioHarnessResult, StudioError> {
    run_studio_harness_internal(
        store,
        profile,
        plan,
        learner_request,
        adapter,
        config,
        None,
        false,
    )
}

/// Runs the dynamic Learning Studio harness with an external atomic cancellation signal.
///
/// # Errors
///
/// Returns [`StudioError`] on validation, scope, cost-policy, or persistence failures.
#[allow(clippy::too_many_arguments)]
pub fn run_studio_harness_with_cancel(
    store: &StudioStore,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    learner_request: &str,
    adapter: &dyn RouteAdapter,
    config: &StudioHarnessConfig,
    cancel_flag: &AtomicBool,
) -> Result<StudioHarnessResult, StudioError> {
    run_studio_harness_internal(
        store,
        profile,
        plan,
        learner_request,
        adapter,
        config,
        Some(cancel_flag),
        false,
    )
}

/// Resumes an interrupted Learning Studio session from persisted `studio-session.jsonl`,
/// preserving parent-linked transcript continuity, active revoked sources, and profile isolation.
///
/// # Errors
///
/// Returns [`StudioError`] if no prior transcript exists or validation/policy checks fail.
pub fn resume_studio_harness(
    store: &StudioStore,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    followup_request: &str,
    adapter: &dyn RouteAdapter,
    config: &StudioHarnessConfig,
) -> Result<StudioHarnessResult, StudioError> {
    run_studio_harness_internal(
        store,
        profile,
        plan,
        followup_request,
        adapter,
        config,
        None,
        true,
    )
}

struct LoadedStudioCorpus {
    passages: Vec<IndexedPassage>,
    active_sources: Vec<StudioSourceRef>,
    known_source_ids: HashSet<String>,
    revoked_source_ids: HashSet<String>,
    revoked_reasons: HashMap<String, String>,
}

struct StudioLoopState {
    operations_executed: Vec<StudioOperation>,
    worked_examples: Vec<String>,
    near_transfer_prompts: Vec<String>,
    audited_texts: Vec<String>,
    rejected_irrelevant: Vec<RejectedSource>,
    rejected_irrelevant_ids: HashSet<String>,
    revoked_blocked: Vec<String>,
    revoked_blocked_set: HashSet<String>,
    malformed_tool_calls: usize,
    tool_refusals: usize,
    compaction_count: usize,
    estimated_cost_cents: u64,
    recent_signatures: Vec<(String, bool)>,
    final_response: String,
    completed: bool,
}

impl StudioLoopState {
    fn new(initial_revoked: &[String]) -> Self {
        let mut revoked_blocked = Vec::new();
        let mut revoked_blocked_set = HashSet::new();
        for sid in initial_revoked {
            if revoked_blocked_set.insert(sid.clone()) {
                revoked_blocked.push(sid.clone());
            }
        }
        Self {
            operations_executed: Vec::new(),
            worked_examples: Vec::new(),
            near_transfer_prompts: Vec::new(),
            audited_texts: Vec::new(),
            rejected_irrelevant: Vec::new(),
            rejected_irrelevant_ids: HashSet::new(),
            revoked_blocked,
            revoked_blocked_set,
            malformed_tool_calls: 0,
            tool_refusals: 0,
            compaction_count: 0,
            estimated_cost_cents: 0,
            recent_signatures: Vec::new(),
            final_response: String::new(),
            completed: false,
        }
    }

    fn record_operation(&mut self, op: StudioOperation) {
        self.operations_executed.push(op);
    }

    fn record_revoked_block(&mut self, sid: &str) {
        if self.revoked_blocked_set.insert(sid.to_owned()) {
            self.revoked_blocked.push(sid.to_owned());
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn run_studio_harness_internal(
    store: &StudioStore,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    learner_request: &str,
    adapter: &dyn RouteAdapter,
    config: &StudioHarnessConfig,
    cancel_flag: Option<&AtomicBool>,
    is_resume: bool,
) -> Result<StudioHarnessResult, StudioError> {
    profile.validate()?;
    plan.validate()?;
    if profile.profile_id != plan.profile_id {
        return Err(StudioError::ScopeMismatch {
            expected: profile.profile_id.clone(),
            actual: plan.profile_id.clone(),
        });
    }
    if learner_request.trim().is_empty() {
        return Err(StudioError::InvalidInput(
            "learner_request cannot be empty".into(),
        ));
    }
    validate_id(&config.session_id)?;

    // Fail-closed $0 local-only and cost-ceiling policy gate BEFORE any adapter call.
    if profile.source_policy == SourcePolicy::LocalOnly && adapter.billing() != BillingPool::Local {
        return Err(StudioError::CostCeilingExceeded(format!(
            "profile '{}' enforces local-only $0 policy; refusing non-local route '{}' ({})",
            profile.profile_id,
            adapter.id(),
            adapter.billing().as_str()
        )));
    }
    if profile.max_cost_cents == 0 && config.estimated_cents_per_1k_tokens > 0 {
        return Err(StudioError::CostCeilingExceeded(format!(
            "profile '{}' max_cost_cents is 0; refusing paid estimate ({} cents / 1k tokens)",
            profile.profile_id, config.estimated_cents_per_1k_tokens
        )));
    }

    let profile_dir = store.profile_dir(&profile.profile_id)?;
    fs::create_dir_all(&profile_dir)?;
    let transcript_path = profile_dir.join("studio-session.jsonl");
    reject_symlink_if_exists(&transcript_path)?;

    let mut entries = read_studio_session(store, &profile.profile_id)?;
    let resumed_from_entry_id = if is_resume {
        let Some(last) = entries.last() else {
            return Err(StudioError::NotFound(format!(
                "no existing studio session transcript to resume for '{}'",
                profile.profile_id
            )));
        };
        Some(last.id.clone())
    } else {
        None
    };

    let persisted_revoked = store.load_revoked_sources(&profile.profile_id)?;
    let corpus =
        load_and_verify_studio_corpus(plan, &persisted_revoked, &config.revoked_source_ids);
    let initial_tampered_or_revoked: Vec<String> = {
        let mut v: Vec<String> = corpus.revoked_source_ids.iter().cloned().collect();
        v.sort();
        v
    };

    let mut state = StudioLoopState::new(&initial_tampered_or_revoked);
    let mut last_entry_id = entries.last().map(|e| e.id.clone());

    let root_kind = if is_resume { "resume" } else { "init" };
    let root_summary = format!(
        "{} focus='{}' request='{}' active_sources={} revoked_sources={}",
        root_kind,
        plan.focus_label,
        truncate_preview(learner_request.trim(), 120),
        corpus.active_sources.len(),
        corpus.revoked_source_ids.len()
    );
    append_entry(
        &mut entries,
        &mut last_entry_id,
        &config.session_id,
        0,
        root_kind,
        None,
        None,
        &root_summary,
        None,
        None,
    );

    let tools = studio_tool_definitions();
    let context_window = config
        .context_window_override
        .or_else(|| adapter.probed_context_window(&config.model))
        .unwrap_or(DEFAULT_STUDIO_CONTEXT_WINDOW)
        .max(256);
    let compaction_threshold = (context_window * 75) / 100;
    let max_turns = config.max_turns.clamp(1, MAX_STUDIO_TURNS_CEILING);

    let mut messages = build_initial_messages(
        profile,
        plan,
        learner_request,
        &corpus,
        if is_resume { Some(&entries) } else { None },
    );

    let mut stop_reason = StudioStopReason::TurnLimitReached;
    let mut turns_executed = 0_usize;
    let mut refusal_detail: Option<String> = None;

    for turn in 1..=max_turns {
        if cancel_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            stop_reason = StudioStopReason::Cancelled;
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                "cancelled",
                None,
                None,
                "session cancelled cleanly before turn start",
                None,
                None,
            );
            break;
        }

        // Context-window compaction before issuing the next model call.
        if estimate_messages_tokens(&messages) > compaction_threshold && messages.len() > 3 {
            let compacted_summary = build_compaction_summary(plan, &corpus, &state);
            let head_sys = messages[0].clone();
            let head_req = messages[1].clone();
            let tail = messages[messages.len() - 1].clone();
            messages = vec![
                head_sys,
                head_req,
                ChatMessage::text(ChatRole::User, compacted_summary.clone()),
                tail,
            ];
            state.compaction_count += 1;
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                "compaction",
                None,
                None,
                &truncate_preview(&compacted_summary, 200),
                None,
                None,
            );
        }

        // Pre-turn cost ceiling check (never silently exceed profile.max_cost_cents).
        let prompt_est = estimate_messages_tokens(&messages);
        let projected_turn_cents = estimate_cost_cents(
            prompt_est.saturating_add(512),
            config.estimated_cents_per_1k_tokens,
        );
        if state
            .estimated_cost_cents
            .saturating_add(projected_turn_cents)
            > profile.max_cost_cents
        {
            stop_reason = StudioStopReason::CostCeilingReached;
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                "cost_stop",
                None,
                None,
                &format!(
                    "stopped fail-closed before turn {turn}: projected cost {}c exceeds max_cost_cents {}c",
                    state
                        .estimated_cost_cents
                        .saturating_add(projected_turn_cents),
                    profile.max_cost_cents
                ),
                Some(prompt_est),
                None,
            );
            break;
        }

        let req = ChatRequest {
            model: config.model.clone(),
            messages: messages.clone(),
            tools: tools.clone(),
            temperature: config.temperature,
            max_tokens: Some(800),
        };

        let reply = match adapter.call_chat(&req) {
            Ok(r) => r,
            Err(RouteError::Refusal {
                host,
                model,
                reason,
            }) => {
                let detail = format!("route refusal from {host} (model {model}): {reason}");
                stop_reason = StudioStopReason::RouteRefusal;
                refusal_detail = Some(detail.clone());
                append_entry(
                    &mut entries,
                    &mut last_entry_id,
                    &config.session_id,
                    turn,
                    "refusal",
                    None,
                    None,
                    &detail,
                    None,
                    None,
                );
                break;
            }
            Err(err) => {
                return Err(StudioError::InvalidInput(format!(
                    "learning studio route call failed: {err}"
                )));
            }
        };

        turns_executed = turn;
        let observed_tokens = reply
            .prompt_tokens
            .unwrap_or(prompt_est)
            .saturating_add(reply.completion_tokens.unwrap_or(128));
        state.estimated_cost_cents =
            state
                .estimated_cost_cents
                .saturating_add(estimate_cost_cents(
                    observed_tokens,
                    config.estimated_cents_per_1k_tokens,
                ));

        let assistant_msg = ChatMessage {
            role: ChatRole::Assistant,
            content: reply.content.clone(),
            tool_calls: reply.tool_calls.clone(),
            tool_call_id: None,
            name: None,
        };
        messages.push(assistant_msg);

        if reply.tool_calls.is_empty() {
            if !reply.content.trim().is_empty() {
                reply.content.trim().clone_into(&mut state.final_response);
                state.audited_texts.push(state.final_response.clone());
            }
            stop_reason = StudioStopReason::Completed;
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                "finish",
                None,
                None,
                &truncate_preview(&state.final_response, 180),
                reply.prompt_tokens,
                reply.completion_tokens,
            );
            break;
        }

        let mut loop_broken = false;
        for tc in reply.tool_calls.iter().take(MAX_STUDIO_TOOL_CALLS_PER_TURN) {
            let outcome = execute_studio_tool(tc, profile, plan, &corpus, &mut state);
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                outcome.entry_kind,
                outcome.operation,
                Some(tc.name.as_str()),
                &truncate_preview(&outcome.result_text, 200),
                reply.prompt_tokens,
                reply.completion_tokens,
            );
            messages.push(ChatMessage::tool_result(
                &tc.id,
                &tc.name,
                outcome.result_text.clone(),
            ));

            let sig = format!("{}:{}", tc.name, tc.arguments.to_compact_string());
            state.recent_signatures.push((sig, outcome.is_error));
            if detect_doom_loop(&state.recent_signatures) {
                stop_reason = StudioStopReason::LoopBounded;
                loop_broken = true;
                append_entry(
                    &mut entries,
                    &mut last_entry_id,
                    &config.session_id,
                    turn,
                    "loop_bounded",
                    None,
                    Some(tc.name.as_str()),
                    "loop circuit breaker halted repeated tool cycle",
                    None,
                    None,
                );
                break;
            }
        }

        if loop_broken {
            break;
        }
        if state.completed {
            stop_reason = StudioStopReason::Completed;
            break;
        }
        if config.cancel_after_turn.is_some_and(|limit| turn >= limit)
            || cancel_flag.is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            stop_reason = StudioStopReason::Cancelled;
            append_entry(
                &mut entries,
                &mut last_entry_id,
                &config.session_id,
                turn,
                "cancelled",
                None,
                None,
                &format!("session cancelled cleanly after turn {turn}"),
                None,
                None,
            );
            break;
        }
    }

    // Persist updated profile, plan, and secret-scrubbed JSONL transcript atomically.
    store.save_profile(profile)?;
    store.save_plan(plan)?;
    write_studio_session(&transcript_path, &entries)?;

    let combined_audited = state.audited_texts.join("\n");
    let evidence_audit = verify_studio_evidence_claims(
        &combined_audited,
        &corpus.passages,
        &corpus.known_source_ids,
        &corpus.revoked_source_ids,
    );

    state.revoked_blocked.sort();
    Ok(StudioHarnessResult {
        profile_id: profile.profile_id.clone(),
        session_id: config.session_id.clone(),
        stop_reason,
        auto_rerouted: false,
        turns_executed,
        operations_executed: state.operations_executed,
        final_response: state.final_response,
        worked_examples: state.worked_examples,
        near_transfer_prompts: state.near_transfer_prompts,
        rejected_irrelevant_sources: state.rejected_irrelevant,
        revoked_sources_blocked: state.revoked_blocked,
        evidence_audit,
        malformed_tool_calls: state.malformed_tool_calls,
        tool_refusals: state.tool_refusals,
        compaction_count: state.compaction_count,
        estimated_cost_cents: state.estimated_cost_cents,
        refusal_detail,
        transcript_path,
        transcript_entries: entries.len(),
        resumed_from_entry_id,
    })
}

struct ToolOutcome {
    entry_kind: &'static str,
    operation: Option<StudioOperation>,
    result_text: String,
    is_error: bool,
}

#[allow(clippy::too_many_lines)]
fn execute_studio_tool(
    tc: &ToolCall,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    corpus: &LoadedStudioCorpus,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let tool = tc.name.trim();
    if is_disallowed_tool_name(tool) {
        state.tool_refusals += 1;
        return ToolOutcome {
            entry_kind: "tool_refused",
            operation: None,
            result_text: format!(
                "TOOL_REFUSED: '{tool}' is prohibited in Learning Studio (no shell, network, or arbitrary filesystem access)."
            ),
            is_error: true,
        };
    }

    if !matches!(tc.arguments, JsonValue::Object(_)) {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: None,
            result_text: format!("TOOL_ERROR: arguments for '{tool}' must be a JSON object."),
            is_error: true,
        };
    }

    match tool {
        "studio_research" => execute_research_tool(tc, profile, corpus, state),
        "studio_plan" => execute_plan_tool(tc, profile, plan, state),
        "studio_teach" => execute_teach_tool(tc, corpus, state),
        "studio_practice" => execute_practice_tool(tc, profile, plan, state),
        "studio_reflect" => execute_reflect_tool(tc, plan, state),
        other => {
            state.malformed_tool_calls += 1;
            ToolOutcome {
                entry_kind: "tool_error",
                operation: None,
                result_text: format!(
                    "TOOL_ERROR: unknown Learning Studio tool '{other}'. Available: studio_research, studio_plan, studio_teach, studio_practice, studio_reflect."
                ),
                is_error: true,
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn execute_research_tool(
    tc: &ToolCall,
    profile: &StudioProfile,
    corpus: &LoadedStudioCorpus,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let Some(query) = tc
        .arguments
        .get_str("query")
        .map(str::trim)
        .filter(|q| !q.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Research),
            result_text: "TOOL_ERROR: studio_research requires non-empty string field 'query'."
                .into(),
            is_error: true,
        };
    };

    if let Some(requested_sid) = tc.arguments.get_str("source_id").map(str::trim)
        && !requested_sid.is_empty()
    {
        if corpus.revoked_source_ids.contains(requested_sid) {
            state.tool_refusals += 1;
            state.record_revoked_block(requested_sid);
            let reason = corpus
                .revoked_reasons
                .get(requested_sid)
                .map_or("revoked", String::as_str);
            return ToolOutcome {
                entry_kind: "tool_refused",
                operation: Some(StudioOperation::Research),
                result_text: format!(
                    "TOOL_REFUSED: source '{requested_sid}' cannot be read ({reason})."
                ),
                is_error: true,
            };
        }
        if !corpus.known_source_ids.contains(requested_sid) {
            state.tool_refusals += 1;
            return ToolOutcome {
                entry_kind: "tool_refused",
                operation: Some(StudioOperation::Research),
                result_text: format!(
                    "TOOL_REFUSED: source '{requested_sid}' is not attached to this Learning Studio profile."
                ),
                is_error: true,
            };
        }
    }

    state.record_operation(StudioOperation::Research);
    let mut query_text = query.to_owned();
    if let Some(asp) = &profile.aspiration {
        query_text.push(' ');
        query_text.push_str(asp);
    }
    for interest in &profile.interests {
        query_text.push(' ');
        query_text.push_str(interest);
    }
    let query_tokens = extract_meaningful_tokens(&query_text);

    let filter_sid = tc
        .arguments
        .get_str("source_id")
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut scored: Vec<(usize, &IndexedPassage)> = Vec::new();
    let mut matched_source_ids = HashSet::new();

    for passage in &corpus.passages {
        if let Some(want) = filter_sid
            && passage.source_id != want
        {
            continue;
        }
        let p_tokens = extract_meaningful_tokens(&passage.text);
        let overlap = p_tokens.intersection(&query_tokens).count();
        if overlap > 0 {
            matched_source_ids.insert(passage.source_id.as_str());
            scored.push((overlap, passage));
        }
    }

    for src in &corpus.active_sources {
        if let Some(want) = filter_sid
            && src.id != want
        {
            continue;
        }
        if !matched_source_ids.contains(src.id.as_str())
            && state.rejected_irrelevant_ids.insert(src.id.clone())
        {
            state.rejected_irrelevant.push(RejectedSource {
                source_id: src.id.clone(),
                title: src.title.clone(),
                reason: "no lexical overlap with query or learner focus".into(),
            });
        }
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.source_id.cmp(&b.1.source_id))
            .then_with(|| a.1.paragraph_index.cmp(&b.1.paragraph_index))
    });

    let mut out = String::new();
    if scored.is_empty() {
        out.push_str("No relevant passages matched query across verified active local sources.");
    } else {
        out.push_str("Verified local passages:\n");
        for (_, p) in scored.into_iter().take(4) {
            let _ = writeln!(
                out,
                "- {} (L{}-L{}): {}",
                p.locator,
                p.line_start,
                p.line_end,
                truncate_preview(&p.text, 260)
            );
        }
    }
    if !state.rejected_irrelevant.is_empty() {
        let names: Vec<&str> = state
            .rejected_irrelevant
            .iter()
            .map(|r| r.source_id.as_str())
            .collect();
        let _ = writeln!(out, "Rejected irrelevant sources: {}", names.join(", "));
    }
    if !corpus.revoked_source_ids.is_empty() {
        let mut rev: Vec<&str> = corpus
            .revoked_source_ids
            .iter()
            .map(String::as_str)
            .collect();
        rev.sort_unstable();
        let _ = writeln!(out, "Blocked revoked sources: {}", rev.join(", "));
    }

    ToolOutcome {
        entry_kind: "tool_result",
        operation: Some(StudioOperation::Research),
        result_text: out.trim().to_owned(),
        is_error: false,
    }
}

#[allow(clippy::too_many_lines)]
fn execute_plan_tool(
    tc: &ToolCall,
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let Some(action) = tc
        .arguments
        .get_str("action")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Plan),
            result_text: "TOOL_ERROR: studio_plan requires non-empty string field 'action'.".into(),
            is_error: true,
        };
    };

    let result = match action {
        "pause" => apply_steering(profile, plan, SteeringAction::Pause),
        "resume" => apply_steering(profile, plan, SteeringAction::Resume),
        "surprise-me" => apply_steering(profile, plan, SteeringAction::SurpriseMe),
        "worked-example" => apply_steering(profile, plan, SteeringAction::RequestWorkedExample),
        "near-transfer" => apply_steering(profile, plan, SteeringAction::TryNearTransfer),
        "critique" => apply_steering(profile, plan, SteeringAction::AskCritique),
        "skip" => {
            let Some(ms_id) = tc.arguments.get_str("milestone_id").map(str::trim) else {
                state.malformed_tool_calls += 1;
                return ToolOutcome {
                    entry_kind: "tool_error",
                    operation: Some(StudioOperation::Plan),
                    result_text: "TOOL_ERROR: action 'skip' requires 'milestone_id'.".into(),
                    is_error: true,
                };
            };
            apply_steering(
                profile,
                plan,
                SteeringAction::SkipMilestone(ms_id.to_owned()),
            )
        }
        "change-direction" => {
            let new_aspiration = tc.arguments.get_str("aspiration").map(str::to_owned);
            let new_interests = tc.arguments.get_str("title").map(|t| vec![t.to_owned()]);
            apply_steering(
                profile,
                plan,
                SteeringAction::ChangeDirection {
                    new_aspiration,
                    new_interests,
                },
            )
        }
        "propose-milestone" => {
            let Some(title) = tc
                .arguments
                .get_str("title")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                state.malformed_tool_calls += 1;
                return ToolOutcome {
                    entry_kind: "tool_error",
                    operation: Some(StudioOperation::Plan),
                    result_text: "TOOL_ERROR: action 'propose-milestone' requires 'title'.".into(),
                    is_error: true,
                };
            };
            let requested_mins = tc
                .arguments
                .get_u64("duration_minutes")
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(profile.time_budget.session_minutes);
            if requested_mins == 0 || requested_mins > profile.time_budget.session_minutes {
                state.tool_refusals += 1;
                return ToolOutcome {
                    entry_kind: "tool_refused",
                    operation: Some(StudioOperation::Plan),
                    result_text: format!(
                        "TOOL_REFUSED: requested milestone duration {requested_mins} min exceeds session budget {} min.",
                        profile.time_budget.session_minutes
                    ),
                    is_error: true,
                };
            }
            if plan.scheduled_minutes.saturating_add(requested_mins)
                > profile.time_budget.weekly_minutes
            {
                state.tool_refusals += 1;
                return ToolOutcome {
                    entry_kind: "tool_refused",
                    operation: Some(StudioOperation::Plan),
                    result_text: format!(
                        "TOOL_REFUSED: adding {requested_mins} min exceeds weekly budget {} min.",
                        profile.time_budget.weekly_minutes
                    ),
                    is_error: true,
                };
            }
            let rationale = tc
                .arguments
                .get_str("rationale")
                .unwrap_or("Dynamically added from learner steering.")
                .trim()
                .to_owned();
            let next_id = format!("M{}", plan.milestones.len() + 1);
            let source_ids: Vec<String> = plan.sources.iter().map(|s| s.id.clone()).collect();
            let parent_hash = plan.plan_sha256.clone();
            plan.milestones.push(StudioMilestone {
                id: next_id,
                title: title.to_owned(),
                operation: StudioOperation::Practice,
                duration_minutes: requested_mins,
                rationale,
                source_ids,
                mastery_state: MasteryState::Unattempted,
                uncertainty_note:
                    "Proposed dynamically; unattempted until learner works independently.".into(),
            });
            plan.scheduled_minutes = plan
                .milestones
                .iter()
                .filter(|m| m.mastery_state != MasteryState::Skipped)
                .map(|m| m.duration_minutes)
                .sum();
            plan.revision = plan.revision.saturating_add(1);
            plan.parent_plan_sha256 = Some(parent_hash);
            plan.plan_sha256 = plan.compute_digest();
            plan.validate()
        }
        other => {
            state.malformed_tool_calls += 1;
            return ToolOutcome {
                entry_kind: "tool_error",
                operation: Some(StudioOperation::Plan),
                result_text: format!("TOOL_ERROR: unrecognized studio_plan action '{other}'."),
                is_error: true,
            };
        }
    };

    match result {
        Ok(()) => {
            state.record_operation(StudioOperation::Plan);
            ToolOutcome {
                entry_kind: "tool_result",
                operation: Some(StudioOperation::Plan),
                result_text: format!(
                    "Updated plan rev {} (focus='{}', scheduled={} min, next={}).",
                    plan.revision,
                    plan.focus_label,
                    plan.scheduled_minutes,
                    plan.next_recommended_operation.as_str()
                ),
                is_error: false,
            }
        }
        Err(err) => {
            state.tool_refusals += 1;
            ToolOutcome {
                entry_kind: "tool_refused",
                operation: Some(StudioOperation::Plan),
                result_text: format!("TOOL_REFUSED: {err}"),
                is_error: true,
            }
        }
    }
}

fn execute_teach_tool(
    tc: &ToolCall,
    corpus: &LoadedStudioCorpus,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let Some(topic) = tc
        .arguments
        .get_str("topic")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Teach),
            result_text: "TOOL_ERROR: studio_teach requires non-empty string 'topic'.".into(),
            is_error: true,
        };
    };
    let Some(explanation) = tc
        .arguments
        .get_str("explanation")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Teach),
            result_text: "TOOL_ERROR: studio_teach requires non-empty string 'explanation'.".into(),
            is_error: true,
        };
    };

    let audit = verify_studio_evidence_claims(
        explanation,
        &corpus.passages,
        &corpus.known_source_ids,
        &corpus.revoked_source_ids,
    );
    if !audit.revoked_citations.is_empty() {
        state.tool_refusals += 1;
        for sid in &audit.revoked_citations {
            state.record_revoked_block(sid);
        }
        return ToolOutcome {
            entry_kind: "tool_refused",
            operation: Some(StudioOperation::Teach),
            result_text: format!(
                "TOOL_REFUSED: explanation cites revoked source(s): {}. Remove revoked citations before teaching.",
                audit.revoked_citations.join(", ")
            ),
            is_error: true,
        };
    }

    state.record_operation(StudioOperation::Teach);
    state.audited_texts.push(explanation.to_owned());
    let summary = format!(
        "Recorded tutor explanation on '{topic}' (verified_claims={}, judgment_labeled={}, ungrounded={}, locators={}).",
        audit.verified_claims,
        audit.judgment_labeled_claims,
        audit.ungrounded_claims.len(),
        audit.cited_locators.join(", ")
    );
    ToolOutcome {
        entry_kind: "tool_result",
        operation: Some(StudioOperation::Teach),
        result_text: summary,
        is_error: false,
    }
}

#[allow(clippy::too_many_lines)]
fn execute_practice_tool(
    tc: &ToolCall,
    profile: &StudioProfile,
    plan: &mut StudioPlan,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let Some(mode) = tc
        .arguments
        .get_str("mode")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Practice),
            result_text:
                "TOOL_ERROR: studio_practice requires 'mode' ('worked-example' or 'near-transfer')."
                    .into(),
            is_error: true,
        };
    };
    let Some(content) = tc
        .arguments
        .get_str("content")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Practice),
            result_text: "TOOL_ERROR: studio_practice requires non-empty 'content'.".into(),
            is_error: true,
        };
    };
    let claim_mastery = tc.arguments.get_bool("claim_mastery").unwrap_or(false);

    match mode {
        "worked-example" => {
            if claim_mastery {
                state.tool_refusals += 1;
                return ToolOutcome {
                    entry_kind: "tool_refused",
                    operation: Some(StudioOperation::WorkedExample),
                    result_text: "TOOL_REFUSED: a model-authored worked example cannot claim demonstrated-unaided mastery.".into(),
                    is_error: true,
                };
            }
            let ms_id = tc
                .arguments
                .get_str("milestone_id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| plan.milestones.first().map(|m| m.id.as_str()))
                .unwrap_or("M1")
                .to_owned();
            let summary = truncate_preview(content, 240);
            if let Err(err) = record_artifact(
                profile,
                plan,
                &ms_id,
                ArtifactAuthor::ModelWorkedExample,
                &summary,
                false,
                None,
                false,
            ) {
                state.tool_refusals += 1;
                return ToolOutcome {
                    entry_kind: "tool_refused",
                    operation: Some(StudioOperation::WorkedExample),
                    result_text: format!("TOOL_REFUSED: {err}"),
                    is_error: true,
                };
            }
            state.record_operation(StudioOperation::WorkedExample);
            let labeled = format!("[MODEL WORKED EXAMPLE - NOT LEARNER MASTERY] {content}");
            state.worked_examples.push(labeled);
            state.audited_texts.push(content.to_owned());
            ToolOutcome {
                entry_kind: "tool_result",
                operation: Some(StudioOperation::WorkedExample),
                result_text: format!(
                    "Recorded model-authored worked example on {ms_id} (mastery remains worked-example-reviewed, never demonstrated-unaided)."
                ),
                is_error: false,
            }
        }
        "near-transfer" | "practice" => {
            if claim_mastery {
                state.tool_refusals += 1;
                return ToolOutcome {
                    entry_kind: "tool_refused",
                    operation: Some(StudioOperation::NearTransfer),
                    result_text: "TOOL_REFUSED: generating a practice prompt cannot claim demonstrated-unaided mastery; learner must submit an independently verified unaided attempt.".into(),
                    is_error: true,
                };
            }
            let op = if mode == "near-transfer" {
                StudioOperation::NearTransfer
            } else {
                StudioOperation::Practice
            };
            state.record_operation(op);
            state.near_transfer_prompts.push(content.to_owned());
            ToolOutcome {
                entry_kind: "tool_result",
                operation: Some(op),
                result_text: format!(
                    "Prepared unseen {} prompt for unaided learner attempt (not a school submission or credential).",
                    op.as_str()
                ),
                is_error: false,
            }
        }
        other => {
            state.malformed_tool_calls += 1;
            ToolOutcome {
                entry_kind: "tool_error",
                operation: Some(StudioOperation::Practice),
                result_text: format!(
                    "TOOL_ERROR: unrecognized studio_practice mode '{other}'. Expected 'worked-example', 'practice', or 'near-transfer'."
                ),
                is_error: true,
            }
        }
    }
}

fn execute_reflect_tool(
    tc: &ToolCall,
    plan: &mut StudioPlan,
    state: &mut StudioLoopState,
) -> ToolOutcome {
    let Some(summary) = tc
        .arguments
        .get_str("summary")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        state.malformed_tool_calls += 1;
        return ToolOutcome {
            entry_kind: "tool_error",
            operation: Some(StudioOperation::Reflect),
            result_text: "TOOL_ERROR: studio_reflect requires non-empty string 'summary'.".into(),
            is_error: true,
        };
    };

    if let Some(next_raw) = tc.arguments.get_str("next_operation").map(str::trim)
        && let Ok(next_op) = StudioOperation::parse(next_raw)
    {
        plan.next_recommended_operation = next_op;
    }
    let uncertainty = tc
        .arguments
        .get_str("uncertainty")
        .unwrap_or("Unaided transfer still requires an independent learner attempt.")
        .trim();
    plan.recommendation_reason = truncate_preview(
        &format!("Reflection: {summary} Open uncertainty: {uncertainty}"),
        300,
    );
    plan.plan_sha256 = plan.compute_digest();

    state.record_operation(StudioOperation::Reflect);
    summary.clone_into(&mut state.final_response);
    state.audited_texts.push(summary.to_owned());
    state.completed = true;

    ToolOutcome {
        entry_kind: "finish",
        operation: Some(StudioOperation::Reflect),
        result_text: format!(
            "Session reflection recorded (next_recommended={}).",
            plan.next_recommended_operation.as_str()
        ),
        is_error: false,
    }
}

fn load_and_verify_studio_corpus(
    plan: &StudioPlan,
    persisted_revoked: &[String],
    config_revoked: &[String],
) -> LoadedStudioCorpus {
    let mut revoked_source_ids = HashSet::new();
    let mut revoked_reasons = HashMap::new();
    for sid in persisted_revoked {
        revoked_source_ids.insert(sid.clone());
        revoked_reasons.insert(sid.clone(), "explicitly revoked by learner".to_owned());
    }
    for sid in config_revoked {
        revoked_source_ids.insert(sid.clone());
        revoked_reasons.insert(sid.clone(), "revoked for this session".to_owned());
    }

    let mut known_source_ids = HashSet::new();
    let mut active_sources = Vec::new();
    let mut passages = Vec::new();

    for src in &plan.sources {
        known_source_ids.insert(src.id.clone());
        if revoked_source_ids.contains(&src.id) {
            continue;
        }
        let path = Path::new(&src.path);
        let Ok(sym_meta) = fs::symlink_metadata(path) else {
            revoked_source_ids.insert(src.id.clone());
            revoked_reasons.insert(
                src.id.clone(),
                "source file missing or removed after attachment".to_owned(),
            );
            continue;
        };
        if sym_meta.file_type().is_symlink() {
            revoked_source_ids.insert(src.id.clone());
            revoked_reasons.insert(
                src.id.clone(),
                "source path became a symlink after attachment".to_owned(),
            );
            continue;
        }
        let Ok(raw) = read_bounded_text_file(path, MAX_TEXT_FILE_BYTES) else {
            revoked_source_ids.insert(src.id.clone());
            revoked_reasons.insert(
                src.id.clone(),
                "source file unreadable or exceeded byte bound".to_owned(),
            );
            continue;
        };
        if sha256_hex(raw.as_bytes()) != src.sha256 {
            revoked_source_ids.insert(src.id.clone());
            revoked_reasons.insert(
                src.id.clone(),
                "source SHA-256 digest changed after attachment (evidence invalidated)".to_owned(),
            );
            continue;
        }
        active_sources.push(src.clone());
        passages.extend(split_source_into_passages(&src.id, &raw));
    }

    LoadedStudioCorpus {
        passages,
        active_sources,
        known_source_ids,
        revoked_source_ids,
        revoked_reasons,
    }
}

fn split_source_into_passages(source_id: &str, raw: &str) -> Vec<IndexedPassage> {
    let mut passages = Vec::new();
    let mut current_lines: Vec<&str> = Vec::new();
    let mut start_line = 1_usize;
    let mut para_idx = 0_usize;

    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            if !current_lines.is_empty() {
                para_idx += 1;
                passages.push(IndexedPassage {
                    source_id: source_id.to_owned(),
                    paragraph_index: para_idx,
                    locator: format!("[{source_id}, p{para_idx}]"),
                    line_start: start_line,
                    line_end: line_no - 1,
                    text: current_lines.join(" ").trim().to_owned(),
                });
                current_lines.clear();
            }
        } else {
            if current_lines.is_empty() {
                start_line = line_no;
            }
            current_lines.push(line.trim());
        }
    }
    if !current_lines.is_empty() {
        para_idx += 1;
        let end_line = raw.lines().count().max(start_line);
        passages.push(IndexedPassage {
            source_id: source_id.to_owned(),
            paragraph_index: para_idx,
            locator: format!("[{source_id}, p{para_idx}]"),
            line_start: start_line,
            line_end: end_line,
            text: current_lines.join(" ").trim().to_owned(),
        });
    }
    passages
}

fn build_initial_messages(
    profile: &StudioProfile,
    plan: &StudioPlan,
    learner_request: &str,
    corpus: &LoadedStudioCorpus,
    prior_entries: Option<&[StudioSessionEntry]>,
) -> Vec<ChatMessage> {
    let sys = "You are Homeworky Learning Studio (local-first, optional, $0 default). \
Operations (studio_research, studio_plan, studio_teach, studio_practice, studio_reflect) \
are available tools, NOT compulsory stages: choose only the operations that fit the learner's \
request. Cite verified local passages using [L<n>, p<m>]; label unsourced tutor insights \
[judgment]; never cite revoked sources; separate model worked examples from unaided learner \
mastery; never claim school grades or credentials.";

    let mut user_ctx = String::new();
    let _ = writeln!(
        user_ctx,
        "Profile: {} | focus: {} | budget: {} min/session, {} min/week | medium: {}",
        profile.profile_id,
        plan.focus_label,
        profile.time_budget.session_minutes,
        profile.time_budget.weekly_minutes,
        profile.preferred_medium.as_str()
    );
    if !corpus.active_sources.is_empty() {
        let srcs: Vec<String> = corpus
            .active_sources
            .iter()
            .map(|s| format!("{} ({})", s.id, s.title))
            .collect();
        let _ = writeln!(user_ctx, "Verified local sources: {}", srcs.join(", "));
    }
    if !corpus.revoked_source_ids.is_empty() {
        let mut rev: Vec<&str> = corpus
            .revoked_source_ids
            .iter()
            .map(String::as_str)
            .collect();
        rev.sort_unstable();
        let _ = writeln!(
            user_ctx,
            "Revoked sources (DO NOT CITE): {}",
            rev.join(", ")
        );
    }
    if let Some(entries) = prior_entries {
        let tail: Vec<String> = entries
            .iter()
            .rev()
            .take(4)
            .rev()
            .map(|e| format!("{}[{}]: {}", e.id, e.kind, e.summary))
            .collect();
        let _ = writeln!(
            user_ctx,
            "Resumed prior transcript tail:\n{}",
            tail.join("\n")
        );
    }
    let _ = writeln!(user_ctx, "Learner request: {}", learner_request.trim());

    vec![
        ChatMessage::text(ChatRole::System, sys),
        ChatMessage::text(ChatRole::User, user_ctx),
    ]
}

fn build_compaction_summary(
    plan: &StudioPlan,
    corpus: &LoadedStudioCorpus,
    state: &StudioLoopState,
) -> String {
    let ops: Vec<&str> = state
        .operations_executed
        .iter()
        .map(|op| op.as_str())
        .collect();
    let mut rev: Vec<&str> = corpus
        .revoked_source_ids
        .iter()
        .map(String::as_str)
        .collect();
    rev.sort_unstable();
    format!(
        "<studio_compaction_summary>focus={}; plan_rev={}; ops_so_far=[{}]; worked_examples={}; near_transfers={}; active_sources={}; revoked_sources=[{}]</studio_compaction_summary>",
        plan.focus_label,
        plan.revision,
        ops.join(","),
        state.worked_examples.len(),
        state.near_transfer_prompts.len(),
        corpus.active_sources.len(),
        rev.join(",")
    )
}

fn estimate_messages_tokens(messages: &[ChatMessage]) -> u64 {
    messages
        .iter()
        .map(|m| {
            let mut sum = estimate_prompt_tokens(&m.content).saturating_add(8);
            for tc in &m.tool_calls {
                sum = sum.saturating_add(estimate_prompt_tokens(&tc.name));
                sum = sum.saturating_add(estimate_prompt_tokens(&tc.arguments.to_compact_string()));
            }
            sum
        })
        .sum()
}

const fn estimate_cost_cents(tokens: u64, cents_per_1k: u64) -> u64 {
    if cents_per_1k == 0 || tokens == 0 {
        return 0;
    }
    tokens.saturating_mul(cents_per_1k).saturating_add(999) / 1_000
}

fn detect_doom_loop(history: &[(String, bool)]) -> bool {
    let len = history.len();
    if len >= 2 {
        let (last_sig, last_err) = &history[len - 1];
        let (prev_sig, prev_err) = &history[len - 2];
        if *last_err && *prev_err && last_sig == prev_sig {
            return true;
        }
    }
    if len >= 3 {
        let a = &history[len - 1].0;
        let b = &history[len - 2].0;
        let c = &history[len - 3].0;
        if a == b && b == c {
            return true;
        }
    }
    false
}

fn is_disallowed_tool_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "shell"
            | "run_shell"
            | "bash"
            | "sh"
            | "exec"
            | "execute_code"
            | "run_command"
            | "python"
            | "eval"
            | "read_file"
            | "write_file"
            | "delete_file"
            | "fetch_url"
            | "http_request"
            | "curl"
            | "web_fetch"
    )
}

#[allow(clippy::too_many_arguments)]
fn append_entry(
    entries: &mut Vec<StudioSessionEntry>,
    last_id: &mut Option<String>,
    session_id: &str,
    turn: usize,
    kind: &str,
    operation: Option<StudioOperation>,
    tool_name: Option<&str>,
    summary: &str,
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
) {
    let id = format!("s{}", entries.len() + 1);
    let scrubbed = scrub_session_secrets(summary);
    let entry = StudioSessionEntry {
        id: id.clone(),
        parent_id: last_id.clone(),
        session_id: session_id.to_owned(),
        turn,
        kind: kind.to_owned(),
        operation,
        tool_name: tool_name.map(str::to_owned),
        summary: scrubbed,
        prompt_tokens,
        completion_tokens,
        epoch_secs: now_epoch_secs(),
    };
    entries.push(entry);
    *last_id = Some(id);
}

fn write_studio_session(path: &Path, entries: &[StudioSessionEntry]) -> Result<(), StudioError> {
    reject_symlink_if_exists(path)?;
    let mut buf = String::new();
    for entry in entries {
        buf.push_str(&entry.to_jsonl_line());
        buf.push('\n');
    }
    if buf.len() > MAX_STUDIO_SESSION_BYTES {
        return Err(StudioError::InvalidInput(format!(
            "studio session transcript exceeds {MAX_STUDIO_SESSION_BYTES} byte limit"
        )));
    }
    write_private_atomic(path, buf.as_bytes())?;
    Ok(())
}

fn split_claim_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut start = 0_usize;
        let bytes = trimmed.as_bytes();
        let mut i = 0_usize;
        while i < bytes.len() {
            let b = bytes[i];
            if (b == b'.' || b == b'!' || b == b'?')
                && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace())
            {
                let seg = trimmed[start..=i].trim();
                if !seg.is_empty() {
                    out.push(seg);
                }
                start = i + 1;
            }
            i += 1;
        }
        if start < trimmed.len() {
            let tail = trimmed[start..].trim();
            if !tail.is_empty() {
                out.push(tail);
            }
        }
    }
    out
}

fn extract_studio_citations(sentence: &str) -> Vec<(String, Option<usize>)> {
    let mut out = Vec::new();
    let bytes = sentence.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(rel_end) = sentence[i + 1..].find(']')
        {
            let inside = sentence[i + 1..i + 1 + rel_end].trim();
            if let Some(parsed) = parse_studio_locator(inside) {
                out.push(parsed);
            }
            i = i + 2 + rel_end;
            continue;
        }
        i += 1;
    }
    out
}

fn parse_studio_locator(inside: &str) -> Option<(String, Option<usize>)> {
    let mut parts = inside.split(',');
    let id_part = parts.next()?.trim();
    if !id_part.starts_with('L')
        || id_part.len() < 2
        || !id_part[1..].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let Some(loc_part) = parts.next().map(str::trim) else {
        return Some((id_part.to_owned(), None));
    };
    if parts.next().is_some() {
        return None;
    }
    let digits = loc_part
        .strip_prefix('p')
        .or_else(|| loc_part.strip_prefix('P'))?;
    let p_idx = digits.parse::<usize>().ok()?;
    if p_idx == 0 {
        return None;
    }
    Some((id_part.to_owned(), Some(p_idx)))
}

fn format_locator(src_id: &str, para_opt: Option<usize>) -> String {
    match para_opt {
        Some(p) => format!("[{src_id}, p{p}]"),
        None => format!("[{src_id}]"),
    }
}

fn looks_like_factual_claim(sentence: &str) -> bool {
    let has_digit = sentence.chars().any(|c| c.is_ascii_digit());
    let lower = sentence.to_ascii_lowercase();
    has_digit
        || lower.contains("guarantees")
        || lower.contains("always ")
        || lower.contains("never ")
        || lower.contains("according to")
        || lower.contains("measured")
        || lower.contains("requires ")
}

fn passage_supports_claim(
    passages: &[&IndexedPassage],
    claim_tokens: &HashSet<String>,
    claim_numbers: &HashSet<String>,
) -> bool {
    for p in passages {
        let p_tokens = extract_meaningful_tokens(&p.text);
        let p_numbers = extract_numeric_tokens(&p.text);
        let numbers_ok =
            claim_numbers.is_empty() || claim_numbers.iter().any(|n| p_numbers.contains(n));
        let token_overlap = claim_tokens.intersection(&p_tokens).count();
        if numbers_ok && (token_overlap >= 2 || (!claim_numbers.is_empty() && token_overlap >= 1)) {
            return true;
        }
    }
    false
}

fn strip_bracket_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(rel_end) = text[i + 1..].find(']')
        {
            out.push(' ');
            i = i + 2 + rel_end;
            continue;
        }
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn extract_meaningful_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .map(|w| {
            let norm = w.trim_matches('-').to_ascii_lowercase();
            if norm.len() >= 5 && norm.ends_with('s') && !norm.ends_with("ss") {
                norm[..norm.len() - 1].to_owned()
            } else {
                norm
            }
        })
        .filter(|w| w.len() >= 4 && !is_studio_stopword(w))
        .collect()
}

fn extract_numeric_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.'))
        .filter(|w| {
            !w.is_empty()
                && w.chars().any(|c| c.is_ascii_digit())
                && w.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
        .map(str::to_owned)
        .collect()
}

fn is_studio_stopword(word: &str) -> bool {
    matches!(
        word,
        "this"
            | "that"
            | "with"
            | "from"
            | "have"
            | "will"
            | "into"
            | "your"
            | "about"
            | "when"
            | "they"
            | "them"
            | "were"
            | "been"
            | "more"
            | "than"
            | "then"
            | "also"
            | "only"
            | "each"
            | "some"
            | "what"
            | "which"
            | "there"
            | "their"
            | "judgment"
            | "model"
            | "example"
            | "learner"
    )
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}
