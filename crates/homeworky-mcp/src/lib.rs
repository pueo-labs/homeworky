//! MCP 2026-07-28 server wrapper over the local `homeworky` engine.
//!
//! Design and security invariants:
//! - One engine: every verb operates strictly over `homeworky`'s `DataDir` and `JobLayout`.
//! - Pinned to MCP revision `2026-07-28` (`server/discover`, `outputSchema`, SEP-2640 Skills
//!   extension), with `2025-11-25` compatibility for legacy `initialize` clients.
//! - No sampling and no roots capabilities advertised.
//! - Bounded default tool grant: exposes only stateless job verbs (`plan`, `start`, `status`,
//!   `answer`, `resume`, `receipt`, read-only `check`, opt-in `quiz`, and stateless `tutor`).
//!   No profile admin, no credentials, no shell code execution, and no arbitrary filesystem access.
//! - Form-mode elicitation for non-secret gaps only, backed by `questions.json` shared with
//!   `homeworky answer`.
//! - All logs go strictly to `stderr`; `stdout` is reserved exclusively for MCP stdio framing.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::Router;
use homeworky::adaptive::{StageDigestManifest, read_adaptive_decisions};
use homeworky::checks::{ExactRat, convert_si_quantity, eval_exact_arithmetic};
use homeworky::code_verify::{CodeLanguage, extract_fenced_code_blocks, scan_code_safety};
use homeworky::coherence::{audit_document_coherence, read_coherence_summary};
use homeworky::courses::{attach_course_to_job, read_course_bind_summary};
use homeworky::data_checks::{analyze_table_full, parse_delimited_table, parse_markdown_table};
use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::fun::{FunTone, StudyBuddy};
use homeworky::harness::{MAX_HARNESS_TURNS_CEILING, read_harness_session};
use homeworky::http::LoopbackEndpoint;
use homeworky::intake::{IntakeRequest, IntakeSource, answer_question, run_intake};
use homeworky::passages::{
    ClaimSupportStatus, read_citation_support_summary, read_claim_check_sheet,
    verify_draft_citation_support,
};
use homeworky::paths::{DataDir, MAX_TEXT_FILE_BYTES, read_bounded_text_file, validate_id};
use homeworky::planner::{PlanInput, compute_plan, read_workspace_ledger};
use homeworky::profile::{CivilDate, EducationLevel, ProfileBind, ProfileStore};
use homeworky::quiz::{generate_quiz_bank, render_quiz_sheet};
use homeworky::retention::{Config, now_epoch_secs, resolve_local_url};
use homeworky::routes::{LocalOpenAiAdapter, SystemProbeEnv, detect_routes};
use homeworky::schema::{QuestionsFile, Requirements};
use homeworky::sources::read_source_records;
use homeworky::study_guide::lint_quick_lessons;
use homeworky::synthesis::{
    ConflictResolutionReport, audit_conflict_resolution, load_evidence_matrix,
    read_conflict_resolution_summary,
};
use homeworky::tutor::{
    TutorIntent, TutorPresentation, TutorReply, TutorSession, audit_tutor_pedagogy,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{
    ErrorData as McpError, GetSkillRequestParams, GetSkillResult, Implementation,
    ListResourcesResult, ListSkillsResult, PaginatedRequestParams, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ServerCapabilities, ServerConfig, Skill, SkillFrontmatter, SkillResource,
    SkillResources,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;

/// Resource URI for the bundled portable `homeworky` Agent Skill.
pub const SKILL_URI: &str = "homeworky://skills/homeworky/SKILL.md";

/// Embedded portable `SKILL.md` bytes served over SEP-2640 `skills/*` and `resources/read`.
pub const SKILL_MD: &str = include_str!("../../../skills/homeworky/SKILL.md");

/// Input for the `plan` tool (dry-run quota planner; makes zero model calls).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlanParams {
    /// Validated job identifier inside `work/<job-id>/`.
    pub job_id: String,
    /// Optional loopback OpenAI-compatible URL to probe (defaults to `http://127.0.0.1:11434`).
    pub local_url: Option<String>,
    /// When `true`, writes `work/<job-id>/plan.json`.
    #[serde(default)]
    pub write: bool,
}

/// Structured output for `plan` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PlanOutput {
    /// Job identifier.
    pub job_id: String,
    /// Path where `plan.json` was written (if `write=true`).
    pub plan_path: Option<String>,
    /// Structured quota plan payload matching `homeworky plan --json`.
    pub plan: serde_json::Value,
}

/// Maximum prompt text bytes accepted via MCP `start` (1 MiB).
const MAX_MCP_PROMPT_BYTES: usize = 1024 * 1024;
/// Maximum Stage 4 candidate versions accepted via MCP `resume`.
const MAX_MCP_VERSIONS: usize = 5;
/// Maximum Stage 6 refinement loops accepted via MCP `resume`.
const MAX_MCP_LOOPS: u64 = 10;

/// Input for the `start` tool (Stage 1 intake).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartParams {
    /// Validated new job identifier.
    pub job_id: String,
    /// Existing local profile identifier (profile creation stays outside MCP bounded grant).
    pub profile_id: String,
    /// Raw assignment prompt or brief text.
    pub prompt_text: String,
    /// Optional explicit date string for header/date formatting.
    pub explicit_date: Option<String>,
    /// Optional existing local class context ID to attach (read-only; never creates or mutates classes).
    pub course_id: Option<String>,
    /// Optional per-job education level override (for example `"undergrad"`, `"10th grade honors"`).
    pub level_override: Option<String>,
    /// When `true`, allows overwriting an existing `work/<job-id>/requirements.json`.
    #[serde(default)]
    pub overwrite: bool,
}

/// Non-secret form-mode elicitation gap backed by `questions.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ElicitationGap {
    /// Question identifier (for example `"Q1"`).
    pub id: String,
    /// Target requirement field (for example `"output_mode"`, `"rubric"`, `"due_date"`).
    pub field: String,
    /// Plain-language question to ask the user.
    pub question: String,
    /// Optional allowed choice list (matches `questions.json` choices).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Always `false`: MCP elicitation in homeworky never asks for secrets or credentials.
    pub secret: bool,
}

/// Structured output for `start` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct StartOutput {
    /// Job identifier.
    pub job_id: String,
    /// Working folder path (`work/<job-id>/`).
    pub work_dir: String,
    /// Sibling permanent output folder path (`output/<job-id>/`).
    pub output_dir: String,
    /// Attached local class context ID, if requested and bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_course: Option<String>,
    /// Detected output mode (`compose`, `fill`, `both`, or `missing`).
    pub output_mode: String,
    /// Number of extracted tasks.
    pub tasks: usize,
    /// Number of extracted rubric criteria.
    pub rubric_criteria: usize,
    /// Path to shared `questions.json` used by both CLI and MCP.
    pub questions_path: String,
    /// Non-secret form-mode elicitation gaps (also persisted in `questions.json`).
    pub open_questions: Vec<ElicitationGap>,
    /// Form-mode JSON Schema describing the non-secret elicitation fields when gaps exist.
    pub elicitation_form_schema: Option<serde_json::Value>,
}

/// Input for the `status` tool.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct JobIdParams {
    /// Validated job identifier.
    pub job_id: String,
}

/// Compact ALCE citation-support status included in MCP [`StatusOutput`].
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CitationSupportStatus {
    /// Sentences carrying valid `[S<n>]` citation IDs.
    pub cited_claims: usize,
    /// Cited sentences whose cited source passage genuinely supports the claim.
    pub supported_claims: usize,
    /// Count of cited sentences not supported by their cited source passage.
    pub unsupported_count: usize,
    /// `true` when every cited claim is supported and zero unknown IDs exist.
    pub all_supported: bool,
    /// Concise single-line summary.
    pub summary: String,
}

/// Structured output for `status` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct StatusOutput {
    /// Job identifier.
    pub job_id: String,
    /// Effective level bound to this job, if a profile is bound.
    pub effective_level: Option<String>,
    /// Effective level source (`profile_default`, `job_override`, `assignment_stated`, `unspecified`).
    pub effective_level_source: Option<String>,
    /// Attached local class context summary (`<course-id> (<title>)`), if bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_course: Option<String>,
    /// Completed pipeline stages whose durable artifacts exist on disk.
    pub completed_stages: Vec<String>,
    /// Whether `receipt.json` exists.
    pub has_receipt: bool,
    /// Whether `stage-digests.json` input-digest manifest is recorded.
    pub stage_digests_present: bool,
    /// Count of recorded adaptive decision entries in `adaptive-decisions.jsonl`.
    pub adaptive_decisions_count: usize,
    /// ALCE citation-support audit summary when `notes/citation-support.json` exists.
    pub citation_support: Option<CitationSupportStatus>,
    /// Total rows in the persisted Claim Check Sheet (`notes/citation-support.json`).
    #[serde(default)]
    pub claim_check_sheet_count: usize,
    /// The "Check these first" list of the handoff, one plain line per item. Empty before delivery.
    #[serde(default)]
    pub check_first: Vec<String>,
    /// What that list does not cover.
    #[serde(default)]
    pub check_first_note: String,
    /// Unsupported or unknown-source claims in the Claim Check Sheet.
    #[serde(default)]
    pub unsupported_claims_count: usize,
    /// Number of Pi-style A+ harness turns recorded in `harness-session.jsonl` (`0` if unused).
    #[serde(default)]
    pub harness_turns: usize,
    /// Global coherence audit summary when `notes/coherence-report.json` exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coherence_summary: Option<String>,
    /// Epistemic conflict-resolution summary when `notes/conflict-resolution.json` exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_resolution_summary: Option<String>,
    /// Whether `references.bib` or `references.csl.json` exists in `output/<job-id>/`.
    #[serde(default)]
    pub has_citation_exports: bool,
    /// Number of potential echo/syndicated source pairs detected across `sources.jsonl`.
    #[serde(default)]
    pub echo_corroboration_count: usize,
    /// Number of portable Nemalo evidence references (`nemaloevidence2:` / `1:`) in `sources.jsonl`.
    #[serde(default)]
    pub nemalo_evidence_refs: usize,
    /// Count of unanswered questions remaining in `questions.json`.
    pub open_questions: usize,
    /// Remaining non-secret gaps in `questions.json`.
    pub pending_gaps: Vec<ElicitationGap>,
    /// Delivered primary file path inside `output/<job-id>/`, if delivered.
    pub deliverable_path: Option<String>,
    /// Delivered `study-guide.md` path, if delivered.
    pub study_guide_path: Option<String>,
    /// Delivered `handoff.md` path, if delivered.
    pub handoff_path: Option<String>,
    /// Quick lessons deterministic lint issue count (`0` when clean).
    pub quick_lessons_lint_issues: Option<usize>,
}

/// Input for the `answer` tool (writes to the shared `questions.json`).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AnswerParams {
    /// Validated job identifier.
    pub job_id: String,
    /// Question ID from `questions.json` (for example `"Q1"`).
    pub question_id: String,
    /// Non-secret answer value supplied by the user.
    pub value: String,
}

/// Structured output for `answer` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct AnswerOutput {
    /// Job identifier.
    pub job_id: String,
    /// Answered question ID.
    pub question_id: String,
    /// Updated requirement field.
    pub field: String,
    /// Recorded answer.
    pub value: String,
    /// Shared `questions.json` path.
    pub questions_path: String,
}

/// Input for the `resume` tool (executes or resumes Stages 2..=9 on a local loopback model).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ResumeParams {
    /// Validated job identifier.
    pub job_id: String,
    /// Model identifier on the loopback OpenAI-compatible server.
    pub model: String,
    /// Optional distinct-family judge model identifier.
    pub judge_model: Option<String>,
    /// Optional loopback URL (`http://127.0.0.1:<port>` or `http://localhost:<port>`).
    pub local_url: Option<String>,
    /// Number of candidate versions in Stage 4 (defaults to `1`).
    pub versions: Option<usize>,
    /// Maximum Stage 6 refinement loops (defaults to `1`).
    pub max_loops: Option<u64>,
    /// Optional fun tone dial (`plain`, `chill`, `hype`, `unhinged`).
    pub tone: Option<String>,
    /// Optional execution mode (`auto`, `fast`, `agent`, or `classic`; defaults to `auto`). `auto`
    /// answers a short school worksheet in one call; `fast` does so for any assignment.
    pub mode: Option<String>,
    /// Optional Pi-style A+ harness turn budget (`1..=24`, used when `mode == "agent"`).
    pub max_turns: Option<usize>,
}

/// Structured output for `resume` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ResumeOutput {
    /// Job identifier.
    pub job_id: String,
    /// Primary deliverable path inside `output/<job-id>/` (written FIRST).
    pub deliverable_path: String,
    /// Secondary `study-guide.md` path inside `output/<job-id>/`.
    pub study_guide_path: String,
    /// Operator `handoff.md` path inside `output/<job-id>/`.
    pub handoff_path: String,
    /// Receipt path (`work/<job-id>/receipt.json`).
    pub receipt_path: String,
    /// Stages skipped because durable outputs already existed.
    pub resumed_skipped_stages: Vec<String>,
    /// Quick lessons deterministic lint issues (`0` when clean).
    pub quick_lessons_lint_issues: usize,
    /// Reminder that output is a draft to consider.
    pub draft_notice: String,
}

/// Structured output for `receipt` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReceiptOutput {
    /// Job identifier.
    pub job_id: String,
    /// Path to `work/<job-id>/receipt.json`.
    pub receipt_path: String,
    /// Parsed `receipt.json` payload (host/model per call, refusals, `retonr` limits).
    pub receipt: serde_json::Value,
}

/// Maximum text input payload accepted by the stateless MCP `check` tool (256 KiB).
pub const MAX_MCP_CHECK_BYTES: usize = 256 * 1024;

/// Input for the read-only deterministic `check` tool (`job`, `math`, `si_convert`, `table`).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CheckParams {
    /// Verification mode: `job`, `math`, `si_convert`, or `table`.
    pub mode: String,
    /// Validated job identifier (required when `mode == "job"`).
    pub job_id: Option<String>,
    /// Exact rational arithmetic expression (required when `mode == "math"`).
    pub expr: Option<String>,
    /// Numeric value string for `si_convert` (required when `mode == "si_convert"`).
    pub value: Option<String>,
    /// Source SI unit string (required when `mode == "si_convert"`).
    pub from_unit: Option<String>,
    /// Target SI unit string (required when `mode == "si_convert"`).
    pub to_unit: Option<String>,
    /// Bounded Markdown pipe table or RFC-4180 CSV/TSV text (required when `mode == "table"`).
    pub table_text: Option<String>,
    /// Predictor column name for optional `OLS` linear regression in `table` mode.
    pub x_col: Option<String>,
    /// Response column name for optional `OLS` linear regression in `table` mode.
    pub y_col: Option<String>,
    /// Group A numeric column for optional Welch two-sample t-test in `table` mode.
    pub welch_a: Option<String>,
    /// Group B numeric column for optional Welch two-sample t-test in `table` mode.
    pub welch_b: Option<String>,
}

/// Structured output for `check` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CheckOutput {
    /// Verification mode executed.
    pub mode: String,
    /// Whether deterministic verification checks succeeded.
    pub passed: bool,
    /// Concise human-readable verification summary.
    pub summary: String,
    /// Structured verification details (`citation_support`, `coherence`, `exact`, `regression`, etc.).
    pub details: serde_json::Value,
}

/// Input for the opt-in `quiz` tool.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuizParams {
    /// Validated job identifier.
    pub job_id: String,
    /// Optional fun tone dial (`plain`, `chill`, `hype`, `unhinged`; defaults to `chill`).
    pub tone: Option<String>,
}

/// Structured output for `quiz` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct QuizOutput {
    /// Job identifier.
    pub job_id: String,
    /// Total question count (20 or more, fewer for Kindergarten to grade 5).
    pub question_count: usize,
    /// Tone dial used.
    pub tone: String,
    /// Rendered Markdown study sheet with `<details><summary>Show answer</summary>` blocks.
    pub markdown_sheet: String,
}

/// Input for the stateless opt-in `tutor` tool (never reads or writes persistent `tutor-notes/`).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TutorParams {
    /// Validated job identifier.
    pub job_id: String,
    /// Single-turn tutor action: `open`, `hint`, `example`, `practice`, `switch`, `answer`, `explain`, or `stop`.
    pub action: String,
    /// Optional learner response required for `answer` or `explain`.
    pub input: Option<String>,
    /// Optional Study Buddy persona (`plain`, `pip`, `byte`, `nibble`, `kitsune`; defaults to `plain`).
    pub buddy: Option<String>,
}

/// Structured output for `tutor` (`outputSchema`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TutorOutput {
    /// Job identifier.
    pub job_id: String,
    /// Active presentation label (`Plain tutor` or `StudyBuddy`).
    pub presentation: String,
    /// Active pedagogical approach (`Number Line`, `Visual Bar Model`, or `Common-Unit Steps`).
    pub approach: String,
    /// Grounded tutor response text.
    pub message: String,
    /// Whether `stop` ended the session cleanly.
    pub stopped: bool,
    /// Whether the submitted attempt resolved the lesson check cleanly.
    pub resolved_check: bool,
    /// Current BKT mastery tier (`novice`, `developing`, `mastered`).
    pub mastery_band: String,
    /// Rounded BKT mastery probability percentage (`0..=100`).
    pub mastery_probability_pct: u8,
    /// Recommended spaced-review interval in days.
    pub recommended_review_days: u64,
    /// `LearnLM` 5-principle pedagogical score (`0..=5`).
    pub pedagogical_score: u8,
}

/// Stateless MCP `2026-07-28` server over a local `homeworky` [`DataDir`].
#[derive(Clone, Debug)]
pub struct HomeworkyMcpServer {
    data_dir: Arc<DataDir>,
    job_locks: Arc<Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>>,
    tool_router: ToolRouter<Self>,
    checks_only: bool,
}

impl HomeworkyMcpServer {
    /// Creates a new MCP server bound to `data_dir`.
    #[must_use]
    pub fn new(data_dir: DataDir) -> Self {
        Self {
            data_dir: Arc::new(data_dir),
            job_locks: Arc::new(Mutex::new(HashMap::new())),
            tool_router: Self::tool_router(),
            checks_only: false,
        }
    }

    fn checks_only() -> Self {
        // Do not resolve the user's configuration or open any assignment directory.
        let mut server = Self::new(DataDir::new(std::path::PathBuf::new()));
        server.checks_only = true;
        server.tool_router.map.retain(|name, _| name == "check");
        if let Some(route) = server.tool_router.map.get_mut("check") {
            route.attr.description =
                Some("Check supplied math, SI or table inputs only. No job access.".into());
            let schema = Arc::make_mut(&mut route.attr.input_schema);
            if let Some(props) = schema
                .get_mut("properties")
                .and_then(serde_json::Value::as_object_mut)
            {
                props.remove("job_id");
                props.insert(
                    "mode".into(),
                    serde_json::json!({"type":"string","enum":["math","si_convert","table"]}),
                );
            }
        }
        server
    }

    fn lock_for_job(&self, job_id: &str) -> Result<Arc<tokio::sync::Mutex<()>>, McpError> {
        validate_id(job_id).map_err(|e| McpError::invalid_params(e.to_string(), None))?;
        let mut guard = self
            .job_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.retain(|_, weak| weak.strong_count() > 0);
        if let Some(existing) = guard.get(job_id).and_then(Weak::upgrade) {
            return Ok(existing);
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        guard.insert(job_id.to_owned(), Arc::downgrade(&lock));
        Ok(lock)
    }

    /// Returns the underlying `DataDir`.
    #[must_use]
    pub fn data_dir(&self) -> &DataDir {
        &self.data_dir
    }

    /// Builds the SEP-2640 [`Skill`] descriptor for `skills/homeworky/SKILL.md`.
    #[must_use]
    pub fn bundled_skill() -> Skill {
        let fm = SkillFrontmatter::new(
            "homeworky",
            "Draft, research, refine, review, and study assignments, essays, book reports, lab reports, worksheets, and research papers using the local homeworky CLI pipeline; trigger when the user shares an assignment prompt, rubric, worksheet, brief, or study material, or asks for Quick lessons, Quiz me, or retuning a draft.",
        )
        .with_field("license", "Apache-2.0")
        .with_field("compatibility", "requires homeworky binary on PATH");
        let res = SkillResource::from_bytes(SKILL_URI, SKILL_MD.as_bytes());
        Skill::new(SKILL_URI, fm, SkillResources::Files(vec![res]))
    }

    /// Builds an Axum [`Router`] mounting Streamable HTTP at `/mcp` with strict loopback
    /// `Host` validation and enforced `Origin` validation (MCP Streamable HTTP security gate).
    pub fn into_streamable_http_router(self) -> Router {
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(["localhost", "127.0.0.1", "::1"])
            .enforce_origin_validation();
        let service = StreamableHttpService::new(
            move || Ok(self.clone()),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        Router::new().nest_service("/mcp", service)
    }
}

#[tool_router]
impl HomeworkyMcpServer {
    /// Dry-run quota planner (`homeworky plan`). Makes zero model calls.
    #[tool(
        name = "plan",
        description = "Dry-run quota planner over a job folder; makes zero model calls and optionally writes work/<job-id>/plan.json."
    )]
    pub async fn plan(
        &self,
        Parameters(params): Parameters<PlanParams>,
    ) -> Result<Json<PlanOutput>, McpError> {
        if let Some(ref url) = params.local_url {
            LoopbackEndpoint::parse(url)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
        }
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<PlanOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !layout.requirements_path().is_file() {
                return Err(McpError::invalid_params(
                    format!("job '{}' not found", params.job_id),
                    None,
                ));
            }
            let reqs = Requirements::read_from_file(&layout.requirements_path())
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let config = Config::load_or_default(&data_dir)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            let ledger = read_workspace_ledger(&data_dir);
            let env = SystemProbeEnv;
            let inv = detect_routes(
                &env,
                &config,
                params.local_url.as_deref(),
                Duration::from_secs(1),
            );
            let input = PlanInput::from_job(&reqs, &inv, config, ledger, now_epoch_secs());
            let mut plan = compute_plan(&input);
            if let Some(primary_model) =
                plan.stage_budgets.iter().find_map(|sb| sb.model.as_deref())
                && let Some(tp) =
                    homeworky::planner::observe_local_throughput(&data_dir, primary_model)
            {
                plan.estimated_wall_secs = Some(
                    plan.total_reserved_calls
                        .saturating_mul(tp.avg_secs_per_call),
                );
                plan.throughput_note = Some(format!(
                    "observed {:.1} tok/s across {} call(s) on {}",
                    tp.tokens_per_sec, tp.calls_observed, tp.model
                ));
            }
            let plan_path = if params.write {
                let p = layout.plan_path();
                plan.write_to_file(&p)
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                Some(p.to_string_lossy().into_owned())
            } else {
                None
            };
            let plan_val: serde_json::Value =
                serde_json::from_str(&plan.to_json().to_compact_string())
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            Ok(PlanOutput {
                job_id: params.job_id,
                plan_path,
                plan: plan_val,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Stage 1 intake (`homeworky intake`): writes `framing-brief.md`, `requirements.json`, and `questions.json`.
    #[tool(
        name = "start",
        description = "Run Stage 1 intake for a job against an existing local profile, writing framing-brief.md, requirements.json, and non-secret elicitation gaps in questions.json."
    )]
    pub async fn start(
        &self,
        Parameters(params): Parameters<StartParams>,
    ) -> Result<Json<StartOutput>, McpError> {
        if params.prompt_text.len() > MAX_MCP_PROMPT_BYTES {
            return Err(McpError::invalid_params(
                format!("prompt_text exceeds maximum size of {MAX_MCP_PROMPT_BYTES} bytes"),
                None,
            ));
        }
        let job_lock = self.lock_for_job(&params.job_id)?;
        let _guard = job_lock.lock().await;
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<StartOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !params.overwrite && layout.requirements_path().is_file() {
                return Err(McpError::invalid_params(
                    format!(
                        "job '{}' already exists; pass overwrite=true to re-run Stage 1 intake",
                        params.job_id
                    ),
                    None,
                ));
            }
            let store = ProfileStore::new(&data_dir);
            let profile = store
                .load(&params.profile_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let level_override = match params.level_override.as_deref() {
                Some(raw) if !raw.trim().is_empty() => {
                    let parsed = EducationLevel::parse(raw)
                        .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
                    (!parsed.is_unspecified()).then_some(parsed)
                }
                _ => None,
            };
            let req = IntakeRequest {
                job_id: params.job_id.clone(),
                sources: vec![IntakeSource::PastedText {
                    label: "mcp-prompt.txt".into(),
                    content: params.prompt_text,
                }],
                explicit_date: params.explicit_date,
                level_override,
                today: CivilDate::today_utc(),
            };
            let res = run_intake(&data_dir, &profile, &req)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let attached_course = match params.course_id.as_deref().map(str::trim) {
                Some(cid) if !cid.is_empty() => {
                    let bind = attach_course_to_job(&data_dir, cid, &res.layout)
                        .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
                    Some(bind.course_id)
                }
                _ => None,
            };
            let gaps: Vec<ElicitationGap> = res
                .requirements
                .open_gaps
                .iter()
                .filter(|g| g.answer.is_none())
                .map(|g| ElicitationGap {
                    id: g.id.clone(),
                    field: g.field.clone(),
                    question: g.question.clone(),
                    choices: g.choices.clone(),
                    secret: false,
                })
                .collect();
            let form_schema = build_form_elicitation_schema(&gaps);
            Ok(StartOutput {
                job_id: res.layout.job_id().to_owned(),
                work_dir: res.layout.work_dir().to_string_lossy().into_owned(),
                output_dir: res.layout.output_dir().to_string_lossy().into_owned(),
                attached_course,
                output_mode: res
                    .requirements
                    .output_mode
                    .map_or_else(|| "missing".into(), |m| m.as_str().to_owned()),
                tasks: res.requirements.tasks.len(),
                rubric_criteria: res.requirements.rubric.len(),
                questions_path: res.layout.questions_path().to_string_lossy().into_owned(),
                open_questions: gaps,
                elicitation_form_schema: form_schema,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Inspect job folder progress and deliverables.
    #[tool(
        name = "status",
        description = "Inspect the current state of a job folder (completed stages, open questions in questions.json, and sibling output/<job-id>/ deliverables)."
    )]
    pub async fn status(
        &self,
        Parameters(params): Parameters<JobIdParams>,
    ) -> Result<Json<StatusOutput>, McpError> {
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<StatusOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !layout.work_dir().exists() && !layout.output_dir().exists() {
                return Err(McpError::invalid_params(
                    format!("job '{}' not found", params.job_id),
                    None,
                ));
            }
            let reqs_opt = Requirements::read_from_file(&layout.requirements_path()).ok();
            let pending_gaps: Vec<ElicitationGap> =
                if let Ok(qf) = QuestionsFile::read_from_file(&layout.questions_path()) {
                    qf.questions
                        .iter()
                        .filter(|g| g.answer.is_none())
                        .map(|g| ElicitationGap {
                            id: g.id.clone(),
                            field: g.field.clone(),
                            question: g.question.clone(),
                            choices: g.choices.clone(),
                            secret: false,
                        })
                        .collect()
                } else {
                    reqs_opt.as_ref().map_or_default(|r| {
                        r.open_gaps
                            .iter()
                            .filter(|g| g.answer.is_none())
                            .map(|g| ElicitationGap {
                                id: g.id.clone(),
                                field: g.field.clone(),
                                question: g.question.clone(),
                                choices: g.choices.clone(),
                                secret: false,
                            })
                            .collect()
                    })
                };
            let deliverable_path = [
                layout.output_dir().join("deliverable.md"),
                layout.output_dir().join("filled-draft.md"),
            ]
            .into_iter()
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned());
            let study_guide_path = layout
                .study_guide_path()
                .is_file()
                .then(|| layout.study_guide_path().to_string_lossy().into_owned());
            let handoff_path = layout
                .handoff_path()
                .is_file()
                .then(|| layout.handoff_path().to_string_lossy().into_owned());

            let bind_opt = ProfileBind::read_from_job(&layout).ok();
            let (effective_level, effective_level_source) =
                bind_opt.as_ref().map_or((None, None), |b| {
                    let res = b.level_resolution();
                    (
                        Some(res.effective.as_canonical()),
                        Some(res.source.as_str().to_owned()),
                    )
                });
            let quick_lessons_lint_issues = if let (Some(reqs), Some(bind), Ok(guide)) = (
                reqs_opt.as_ref(),
                bind_opt.as_ref(),
                fs::read_to_string(layout.study_guide_path()),
            ) {
                Some(lint_quick_lessons(&guide, bind, reqs).len())
            } else {
                None
            };
            let stage_digests_present = StageDigestManifest::read_from_job(&layout).is_some();
            let adaptive_decisions_count = read_adaptive_decisions(&layout).len();
            let attached_course = read_course_bind_summary(&layout)
                .map(|cb| format!("{} ({})", cb.course_id, cb.course_title));
            let citation_support = read_citation_support_summary(&layout).map(|cs| {
                let summary = cs.one_line_summary();
                CitationSupportStatus {
                    cited_claims: cs.syntactically_cited_claims,
                    supported_claims: cs.supported_claims,
                    unsupported_count: cs.unsupported_count,
                    all_supported: cs.all_cited_claims_supported,
                    summary,
                }
            });
            let trust = homeworky::trust::TrustReport::read(&layout);
            let claim_sheet = read_claim_check_sheet(&layout);
            let claim_check_sheet_count = claim_sheet.len();
            let unsupported_claims_count = claim_sheet
                .iter()
                .filter(|r| {
                    matches!(
                        r.status,
                        ClaimSupportStatus::UnsupportedClaim | ClaimSupportStatus::UnknownSourceId
                    )
                })
                .count();
            let harness_turns = read_harness_session(&layout)
                .iter()
                .map(|e| e.turn)
                .max()
                .unwrap_or(0);
            let coherence_summary = read_coherence_summary(&layout);
            let conflict_resolution_summary = read_conflict_resolution_summary(&layout);
            let has_citation_exports = layout.output_dir().join("references.bib").is_file()
                || layout.output_dir().join("references.csl.json").is_file();
            let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
            let echo_corroboration_count =
                homeworky::passages::detect_echo_corroboration(layout.work_dir(), &sources).len();
            let nemalo_evidence_refs =
                homeworky::sources::extract_nemalo_evidence_refs(&sources).len();

            let mut completed_stages = Vec::new();
            if layout.requirements_path().is_file() {
                completed_stages.push("intake".into());
            }
            if layout.sources_path().is_file() {
                completed_stages.push("research".into());
            }
            if layout.outline_path().is_file() {
                completed_stages.push("outline".into());
            }
            if layout.draft_dir().join("full-draft.md").is_file() {
                completed_stages.push("build".into());
            }
            if layout.notes_dir().join("readthrough.md").is_file() {
                completed_stages.push("refine".into());
            }
            if layout.qa_report_path().is_file() {
                completed_stages.push("qa".into());
            }
            if deliverable_path.is_some() {
                completed_stages.push("voice".into());
            }

            Ok(StatusOutput {
                job_id: params.job_id,
                effective_level,
                effective_level_source,
                attached_course,
                completed_stages,
                has_receipt: layout.receipt_path().is_file(),
                stage_digests_present,
                adaptive_decisions_count,
                citation_support,
                claim_check_sheet_count,
                check_first: trust
                    .as_ref()
                    .map_or_default(homeworky::trust::TrustReport::items),
                check_first_note: trust.map_or_default(|t| t.note()),
                unsupported_claims_count,
                harness_turns,
                coherence_summary,
                conflict_resolution_summary,
                has_citation_exports,
                echo_corroboration_count,
                nemalo_evidence_refs,
                open_questions: pending_gaps.len(),
                pending_gaps,
                deliverable_path,
                study_guide_path,
                handoff_path,
                quick_lessons_lint_issues,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Answer an open non-secret question in shared `questions.json` (same file as `homeworky answer`).
    #[tool(
        name = "answer",
        description = "Record a non-secret user answer in work/<job-id>/questions.json (shared with the CLI `homeworky answer` command)."
    )]
    pub async fn answer(
        &self,
        Parameters(params): Parameters<AnswerParams>,
    ) -> Result<Json<AnswerOutput>, McpError> {
        let job_lock = self.lock_for_job(&params.job_id)?;
        let _guard = job_lock.lock().await;
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<AnswerOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let gap = answer_question(
                &data_dir,
                &params.job_id,
                &params.question_id,
                &params.value,
            )
            .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            Ok(AnswerOutput {
                job_id: params.job_id,
                question_id: gap.id,
                field: gap.field,
                value: gap.answer.unwrap_or_else(|| params.value.trim().to_owned()),
                questions_path: layout.questions_path().to_string_lossy().into_owned(),
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Run or resume Stages 2..=9 against a local loopback OpenAI-compatible endpoint.
    #[tool(
        name = "resume",
        description = "Run or resume Stages 2 through 9 for a job against a loopback OpenAI-compatible server, writing the deliverable to output/<job-id>/ first, then study-guide.md, handoff.md, and receipt.json."
    )]
    pub async fn resume(
        &self,
        Parameters(params): Parameters<ResumeParams>,
    ) -> Result<Json<ResumeOutput>, McpError> {
        let job_lock = self.lock_for_job(&params.job_id)?;
        let _guard = job_lock.lock().await;
        let tone = match params.tone.as_deref() {
            Some(raw) => FunTone::parse(raw).map_err(|e| McpError::invalid_params(e, None))?,
            None => FunTone::Chill,
        };
        let execution_mode = match params.mode.as_deref() {
            Some(raw) => {
                ExecutionMode::parse(raw).map_err(|e| McpError::invalid_params(e, None))?
            }
            None => ExecutionMode::Auto,
        };
        let max_turns = params
            .max_turns
            .map(|t| t.clamp(1, MAX_HARNESS_TURNS_CEILING));
        let versions = params.versions.unwrap_or(1).clamp(1, MAX_MCP_VERSIONS);
        let max_loops = params.max_loops.unwrap_or(1).min(MAX_MCP_LOOPS);
        let judge_model = params.judge_model.unwrap_or_else(|| params.model.clone());
        let data_dir = (*self.data_dir).clone();
        let job_id_bg = params.job_id.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<_, McpError> {
            let layout = data_dir
                .job(&job_id_bg)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let config = Config::load_or_default(&data_dir)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            let url = resolve_local_url(params.local_url.as_deref(), &config);
            let adapter = LocalOpenAiAdapter::from_url(&url, Duration::from_secs(120))
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let opts = PipelineRunOptions {
                writer: (&adapter, params.model),
                judge: (&adapter, judge_model),
                versions,
                max_loops,
                voice: VoiceOptions {
                    retonr_binary: None,
                    export_docx: false,
                    fun_tone: tone,
                },
                resume: true,
            };
            let policy_cfg = PipelinePolicyConfig {
                mode: execution_mode,
                max_turns,
                ..PipelinePolicyConfig::default()
            };
            run_pipeline_with_policy_and_progress(&data_dir, &layout, &opts, &policy_cfg, |_| {})
                .map_err(|e| McpError::internal_error(e.to_string(), None))
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;

        Ok(Json(ResumeOutput {
            job_id: params.job_id,
            deliverable_path: res.delivery.deliverable_path.to_string_lossy().into_owned(),
            study_guide_path: res.delivery.study_guide_path.to_string_lossy().into_owned(),
            handoff_path: res.delivery.handoff_path.to_string_lossy().into_owned(),
            receipt_path: res.delivery.receipt_path.to_string_lossy().into_owned(),
            resumed_skipped_stages: res
                .resumed_skipped_stages
                .into_iter()
                .map(str::to_owned)
                .collect(),
            quick_lessons_lint_issues: res.delivery.quick_lessons_lint.len(),
            draft_notice:
                "Output is a draft to consider. Review it, verify sources, edit it, and own it."
                    .into(),
        }))
    }

    /// Read `work/<job-id>/receipt.json` (hosts, models, refusals, and `retonr` limits).
    #[tool(
        name = "receipt",
        description = "Read work/<job-id>/receipt.json summarizing hosts, models, terminal refusals, QA checks, and retonr limits (never contains keys or tokens)."
    )]
    pub async fn receipt(
        &self,
        Parameters(params): Parameters<JobIdParams>,
    ) -> Result<Json<ReceiptOutput>, McpError> {
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<ReceiptOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !layout.work_dir().exists() && !layout.output_dir().exists() {
                return Err(McpError::invalid_params(
                    format!("job '{}' not found", params.job_id),
                    None,
                ));
            }
            let raw = read_bounded_text_file(&layout.receipt_path(), MAX_TEXT_FILE_BYTES).map_err(
                |e| {
                    McpError::invalid_params(
                        format!("receipt not found for '{}': {e}", params.job_id),
                        None,
                    )
                },
            )?;
            let val: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            Ok(ReceiptOutput {
                job_id: params.job_id,
                receipt_path: layout.receipt_path().to_string_lossy().into_owned(),
                receipt: val,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Opt-in `Quiz me` study sheet generator (20 or more questions, fewer for Kindergarten to grade 5, with click-to-show answers).
    #[tool(
        name = "quiz",
        description = "Opt-in Quiz me study sheet (20 or more mixed questions, fewer for Kindergarten to grade 5, with click-to-show answers) grounded in a job's sources, draft, and Quick lessons."
    )]
    pub async fn quiz(
        &self,
        Parameters(params): Parameters<QuizParams>,
    ) -> Result<Json<QuizOutput>, McpError> {
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<QuizOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !layout.requirements_path().is_file() {
                return Err(McpError::invalid_params(
                    format!("job '{}' not found", params.job_id),
                    None,
                ));
            }
            let reqs = Requirements::read_from_file(&layout.requirements_path())
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let bind = ProfileBind::read_from_job(&layout)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let tone = match params.tone.as_deref() {
                Some(raw) => FunTone::parse(raw).map_err(|e| McpError::invalid_params(e, None))?,
                None => FunTone::Chill,
            };
            let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
            let draft = fs::read_to_string(layout.output_dir().join("deliverable.md"))
                .or_else(|_| fs::read_to_string(layout.output_dir().join("filled-draft.md")))
                .or_else(|_| fs::read_to_string(layout.draft_dir().join("full-draft.md")))
                .unwrap_or_default();
            let bank = generate_quiz_bank(&params.job_id, &reqs, &bind, &sources, &draft, tone);
            let sheet = render_quiz_sheet(&bank, bind.effective_level());
            Ok(QuizOutput {
                job_id: params.job_id,
                question_count: bank.questions.len(),
                tone: tone.as_str().to_owned(),
                markdown_sheet: sheet,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Stateless session-only Study Buddy tutor turn over a job's Quick lessons (never touches `tutor-notes/`).
    #[tool(
        name = "tutor",
        description = "Stateless opt-in Study Buddy tutor over a job's Quick lessons (session-only; never reads or writes persistent tutor-notes/). Actions: open, hint, example, practice, switch, answer, explain, stop."
    )]
    pub async fn tutor(
        &self,
        Parameters(params): Parameters<TutorParams>,
    ) -> Result<Json<TutorOutput>, McpError> {
        let data_dir = (*self.data_dir).clone();
        let out = tokio::task::spawn_blocking(move || -> Result<TutorOutput, McpError> {
            let layout = data_dir
                .job(&params.job_id)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            if !layout.work_dir().exists() && !layout.output_dir().exists() {
                return Err(McpError::invalid_params(
                    format!("job '{}' not found", params.job_id),
                    None,
                ));
            }
            let pres = parse_mcp_tutor_presentation(params.buddy.as_deref())?;
            let mut session = TutorSession::open(&data_dir, &layout, pres, None, false)
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
            let reply = execute_mcp_tutor_action(&mut session, &params.action, params.input)?;
            let ped_score = session.last_pedagogical_audit().map_or_else(
                || audit_tutor_pedagogy(&TutorIntent::Practice, &reply, None).score_of_five(),
                homeworky::tutor::PedagogicalAudit::score_of_five,
            );
            let mastery = session.mastery();
            Ok(TutorOutput {
                job_id: params.job_id,
                presentation: pres.label(),
                approach: reply.approach.display_name().to_owned(),
                message: reply.message,
                stopped: reply.stopped,
                resolved_check: reply.resolved_check,
                mastery_band: mastery.mastery_band().as_str().to_owned(),
                mastery_probability_pct: mastery.probability_pct(),
                recommended_review_days: mastery.recommended_review_days(),
                pedagogical_score: ped_score,
            })
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }

    /// Read-only deterministic verification (`job`, `math`, `si_convert`, `table`; zero exec/network).
    #[tool(
        name = "check",
        description = "Read-only deterministic verification without code execution or network access. Modes: job (citation support, global coherence, evidence matrix, conflict resolution, citation exports, fenced-code static safety), math (exact arithmetic), si_convert (exact SI conversion), or table (Markdown/CSV/TSV stats + OLS 95% CI, Spearman rho, and Welch t-test via welch_a/welch_b)."
    )]
    pub async fn check(
        &self,
        Parameters(params): Parameters<CheckParams>,
    ) -> Result<Json<CheckOutput>, McpError> {
        let data_dir = (*self.data_dir).clone();
        let mode = params.mode.trim().to_ascii_lowercase();
        if self.checks_only
            && (params.job_id.is_some()
                || !matches!(mode.as_str(), "math" | "si_convert" | "table"))
        {
            return Err(McpError::invalid_params(
                "checks-only profile does not accept jobs",
                None,
            ));
        }
        let out = tokio::task::spawn_blocking(move || match mode.as_str() {
            "job" => run_mcp_check_job(&data_dir, &params),
            "math" => run_mcp_check_math(&params),
            "si_convert" => run_mcp_check_si_convert(&params),
            "table" => run_mcp_check_table(&params),
            other => Err(McpError::invalid_params(
                format!("unknown check mode '{other}' (expected job|math|si_convert|table)"),
                None,
            )),
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))??;
        Ok(Json(out))
    }
}

fn format_exact_rat(rat: ExactRat) -> String {
    if rat.den == 1 {
        rat.num.to_string()
    } else {
        format!("{}/{}", rat.num, rat.den)
    }
}

fn run_mcp_check_job(data_dir: &DataDir, params: &CheckParams) -> Result<CheckOutput, McpError> {
    let job_id = params
        .job_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| McpError::invalid_params("mode 'job' requires job_id", None))?;
    let layout = data_dir
        .job(job_id)
        .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
    if !layout.work_dir().exists() && !layout.output_dir().exists() {
        return Err(McpError::invalid_params(
            format!("job '{job_id}' not found"),
            None,
        ));
    }

    let draft_path = [
        layout.output_dir().join("deliverable.md"),
        layout.output_dir().join("filled-draft.md"),
        layout.draft_dir().join("full-draft.md"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| McpError::invalid_params(format!("no draft found for '{job_id}'"), None))?;
    let draft = read_bounded_text_file(&draft_path, MAX_TEXT_FILE_BYTES)
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let citation_report = verify_draft_citation_support(layout.work_dir(), &draft, &sources);
    let citation = citation_report.to_summary();
    let coherence = audit_document_coherence(&draft);
    let conflict_report =
        load_evidence_matrix(&layout).map(|m| audit_conflict_resolution(&m, &draft));
    let has_citation_exports = layout.output_dir().join("references.bib").is_file()
        || layout.output_dir().join("references.csl.json").is_file();
    let echo_warnings = homeworky::passages::detect_echo_corroboration(layout.work_dir(), &sources);
    let echo_json: Vec<serde_json::Value> = echo_warnings
        .iter()
        .map(|w| {
            serde_json::json!({
                "source_a": w.source_a,
                "source_b": w.source_b,
                "reason": w.reason,
            })
        })
        .collect();
    let nemalo_evidence_refs = homeworky::sources::extract_nemalo_evidence_refs(&sources).len();
    let code_safety_findings: usize = extract_fenced_code_blocks(&draft)
        .iter()
        .filter_map(|blk| {
            CodeLanguage::from_str_name(&blk.language)
                .map(|lang| scan_code_safety(lang, &blk.code).len())
        })
        .sum();
    let matrix_json: serde_json::Value = read_bounded_text_file(
        &layout.research_dir().join("evidence-matrix.json"),
        MAX_TEXT_FILE_BYTES,
    )
    .ok()
    .and_then(|raw| serde_json::from_str(&raw).ok())
    .unwrap_or(serde_json::Value::Null);

    let citation_val: serde_json::Value =
        serde_json::from_str(&citation.to_json().to_compact_string())
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
    let coherence_val: serde_json::Value =
        serde_json::from_str(&coherence.to_json().to_compact_string())
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
    let conflict_val: serde_json::Value = conflict_report
        .as_ref()
        .map(ConflictResolutionReport::to_json)
        .and_then(|v| serde_json::from_str(&v.to_compact_string()).ok())
        .unwrap_or(serde_json::Value::Null);

    let passed = citation_report.all_cited_claims_supported()
        && coherence.coherence_score_pct >= 70
        && code_safety_findings == 0;
    let summary = format!(
        "{}; coherence={}%, {} finding(s); code_safety_findings={}",
        citation.one_line_summary(),
        coherence.coherence_score_pct,
        coherence.findings.len(),
        code_safety_findings
    );
    Ok(CheckOutput {
        mode: "job".into(),
        passed,
        summary,
        details: serde_json::json!({
            "job_id": job_id,
            "citation_support": citation_val,
            "coherence": coherence_val,
            "evidence_matrix": matrix_json,
            "conflict_resolution": conflict_val,
            "has_citation_exports": has_citation_exports,
            "echo_corroboration_warnings": echo_json,
            "nemalo_evidence_refs": nemalo_evidence_refs,
            "code_safety_findings": code_safety_findings,
        }),
    })
}

fn run_mcp_check_math(params: &CheckParams) -> Result<CheckOutput, McpError> {
    let expr = params
        .expr
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| McpError::invalid_params("mode 'math' requires non-empty expr", None))?;
    if expr.len() > MAX_MCP_CHECK_BYTES {
        return Err(McpError::invalid_params("expr exceeds maximum size", None));
    }
    let rat = eval_exact_arithmetic(expr).ok_or_else(|| {
        McpError::invalid_params(format!("could not evaluate expression '{expr}'"), None)
    })?;
    let exact = format_exact_rat(rat);
    let approx = rat.to_f64();
    Ok(CheckOutput {
        mode: "math".into(),
        passed: true,
        summary: format!("{expr} = {exact} ({approx:.6})"),
        details: serde_json::json!({
            "expression": expr,
            "exact": exact,
            "approx": approx,
        }),
    })
}

fn run_mcp_check_si_convert(params: &CheckParams) -> Result<CheckOutput, McpError> {
    let val_str = params
        .value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| McpError::invalid_params("mode 'si_convert' requires value", None))?;
    let from_u = params
        .from_unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| McpError::invalid_params("mode 'si_convert' requires from_unit", None))?;
    let to_u = params
        .to_unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| McpError::invalid_params("mode 'si_convert' requires to_unit", None))?;
    let parsed_val = ExactRat::parse(val_str).ok_or_else(|| {
        McpError::invalid_params(format!("invalid rational value '{val_str}'"), None)
    })?;
    let converted = convert_si_quantity(parsed_val, from_u, to_u).ok_or_else(|| {
        McpError::invalid_params(
            format!("incompatible or unknown SI units: '{from_u}' -> '{to_u}'"),
            None,
        )
    })?;
    let exact = format_exact_rat(converted);
    let approx = converted.to_f64();
    Ok(CheckOutput {
        mode: "si_convert".into(),
        passed: true,
        summary: format!("{val_str} {from_u} = {exact} {to_u} ({approx:.6})"),
        details: serde_json::json!({
            "input_value": val_str,
            "from_unit": from_u,
            "to_unit": to_u,
            "exact": exact,
            "approx": approx,
        }),
    })
}

fn run_mcp_check_table(params: &CheckParams) -> Result<CheckOutput, McpError> {
    let text = params
        .table_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            McpError::invalid_params("mode 'table' requires non-empty table_text", None)
        })?;
    if text.len() > MAX_MCP_CHECK_BYTES {
        return Err(McpError::invalid_params(
            format!("table_text exceeds maximum size of {MAX_MCP_CHECK_BYTES} bytes"),
            None,
        ));
    }
    if params.x_col.is_some() ^ params.y_col.is_some() {
        return Err(McpError::invalid_params(
            "x_col and y_col must be supplied together",
            None,
        ));
    }
    if params.welch_a.is_some() ^ params.welch_b.is_some() {
        return Err(McpError::invalid_params(
            "welch_a and welch_b must be supplied together",
            None,
        ));
    }

    let table_data = if let Some(md) = parse_markdown_table(text) {
        md
    } else {
        let first_line = text.lines().next().unwrap_or("");
        let delim = if first_line.contains('\t') && !first_line.contains(',') {
            '\t'
        } else {
            ','
        };
        parse_delimited_table(text, delim).map_err(|e| McpError::invalid_params(e, None))?
    };

    let report = analyze_table_full(
        &table_data,
        params.x_col.as_deref(),
        params.y_col.as_deref(),
        params.welch_a.as_deref(),
        params.welch_b.as_deref(),
    );
    let ok = (params.x_col.is_none() || report.regression.is_some())
        && (params.welch_a.is_none() || report.welch_test.is_some());
    let details: serde_json::Value = serde_json::from_str(&report.to_json().to_compact_string())
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
    Ok(CheckOutput {
        mode: "table".into(),
        passed: ok,
        summary: report.format_verified_summary().trim().to_owned(),
        details,
    })
}

fn parse_mcp_tutor_presentation(raw: Option<&str>) -> Result<TutorPresentation, McpError> {
    match raw.map(str::trim) {
        None | Some("" | "plain" | "off") => Ok(TutorPresentation::Plain),
        Some(name) => {
            let buddy = StudyBuddy::parse(name);
            if buddy == StudyBuddy::Off {
                Err(McpError::invalid_params(
                    format!("unknown buddy '{name}' (expected plain|pip|byte|nibble|kitsune)"),
                    None,
                ))
            } else {
                Ok(TutorPresentation::from_buddy(buddy))
            }
        }
    }
}

fn execute_mcp_tutor_action(
    session: &mut TutorSession,
    action: &str,
    input: Option<String>,
) -> Result<TutorReply, McpError> {
    match action.trim().to_ascii_lowercase().as_str() {
        "open" => Ok(session.opener()),
        "hint" => Ok(session.respond(TutorIntent::Hint)),
        "example" => Ok(session.respond(TutorIntent::WorkedExample)),
        "practice" => Ok(session.respond(TutorIntent::Practice)),
        "switch" => Ok(session.respond(TutorIntent::SwitchApproach)),
        "stop" => Ok(session.respond(TutorIntent::Stop)),
        "answer" => {
            let text = input.unwrap_or_default();
            if text.trim().is_empty() {
                return Err(McpError::invalid_params(
                    "action 'answer' requires non-empty input",
                    None,
                ));
            }
            Ok(session.respond(TutorIntent::AnswerAttempt(text)))
        }
        "explain" => {
            let text = input.unwrap_or_default();
            if text.trim().is_empty() {
                return Err(McpError::invalid_params(
                    "action 'explain' requires non-empty input",
                    None,
                ));
            }
            Ok(session.respond(TutorIntent::ExplainStep(text)))
        }
        other => Err(McpError::invalid_params(
            format!(
                "unknown tutor action '{other}' (expected open|hint|example|practice|switch|answer|explain|stop)"
            ),
            None,
        )),
    }
}

#[allow(clippy::unused_async_trait_impl)]
#[tool_handler(router = self.tool_router)]
impl ServerHandler for HomeworkyMcpServer {
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25])
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_skills()
                .build(),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
        .with_server_info(Implementation::new(
            "homeworky-mcp",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(
            if self.checks_only {
                "Checks only. No job access or model calls."
            } else {
                "Stateless MCP 2026-07-28 server over local homeworky job folders. Bounded grant: job verbs only (no profile admin, credentials, or arbitrary filesystem access)."
            },
        )
    }

    fn list_skills(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListSkillsResult, McpError>> + Send + '_ {
        std::future::ready(Ok(ListSkillsResult::with_all_items(vec![
            Self::bundled_skill(),
        ])))
    }

    fn get_skill(
        &self,
        request: GetSkillRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<GetSkillResult, McpError>> + Send + '_ {
        std::future::ready(if request.uri == SKILL_URI {
            Ok(GetSkillResult::new(Self::bundled_skill()))
        } else {
            Err(McpError::invalid_params(
                format!("unknown skill uri '{}'", request.uri),
                None,
            ))
        })
    }

    fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListResourcesResult, McpError>> + Send + '_ {
        let res = Resource::new(SKILL_URI, "homeworky SKILL.md")
            .with_mime_type("text/markdown")
            .with_description("Portable homeworky Agent Skill wrapper over the CLI.");
        std::future::ready(Ok(ListResourcesResult::with_all_items(vec![res])))
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ReadResourceResponse, McpError>> + Send + '_ {
        std::future::ready(if request.uri == SKILL_URI {
            let content = ResourceContents::text(SKILL_MD, SKILL_URI);
            Ok(ReadResourceResult::new(vec![content]).into())
        } else {
            Err(McpError::resource_not_found(
                format!("resource '{}' not found", request.uri),
                None,
            ))
        })
    }
}

/// Builds a non-secret JSON Schema form descriptor for MCP form-mode elicitation.
#[must_use]
pub fn build_form_elicitation_schema(gaps: &[ElicitationGap]) -> Option<serde_json::Value> {
    if gaps.is_empty() {
        return None;
    }
    let mut props = serde_json::Map::new();
    for g in gaps {
        let mut field_schema = serde_json::json!({
            "type": "string",
            "title": g.field,
            "description": g.question
        });
        if !g.choices.is_empty()
            && let Some(obj) = field_schema.as_object_mut()
        {
            obj.insert("enum".into(), serde_json::json!(g.choices));
        }
        props.insert(g.id.clone(), field_schema);
    }
    Some(serde_json::json!({
        "type": "object",
        "properties": props,
        "additionalProperties": false
    }))
}

/// Serves MCP over `stdio` (all diagnostic logging stays strictly on `stderr`).
///
/// # Errors
///
/// Returns an error if the stdio MCP transport fails to initialize or serve.
pub async fn serve_stdio(data_dir: DataDir) -> Result<(), Box<dyn std::error::Error>> {
    let server = HomeworkyMcpServer::new(data_dir);
    let running = server.serve(rmcp::transport::stdio()).await?;
    let _ = running.waiting().await?;
    Ok(())
}

/// Serve only deterministic checks on caller-supplied inputs over stdio.
///
/// # Errors
/// Returns an error if the stdio service fails.
pub async fn serve_checks_only() -> Result<(), Box<dyn std::error::Error>> {
    let running = HomeworkyMcpServer::checks_only()
        .serve(rmcp::transport::stdio())
        .await?;
    let _ = running.waiting().await?;
    Ok(())
}

/// Serves MCP Streamable HTTP strictly on a loopback address (`127.0.0.1` or `::1`).
///
/// # Errors
///
/// Returns an error if `addr` is not loopback or binding fails.
pub async fn serve_http_loopback(
    data_dir: DataDir,
    addr: SocketAddr,
) -> Result<(), Box<dyn std::error::Error>> {
    if !addr.ip().is_loopback() {
        return Err(
            format!("refusing to bind MCP Streamable HTTP on non-loopback address {addr}").into(),
        );
    }
    let router = HomeworkyMcpServer::new(data_dir).into_streamable_http_router();
    let listener = TcpListener::bind(addr).await?;
    eprintln!("homeworky-mcp listening on http://{addr}/mcp (MCP 2026-07-28, loopback-only)");
    axum::serve(listener, router).await?;
    Ok(())
}
