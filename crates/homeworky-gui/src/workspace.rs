//! Local workspace data loading, drag-and-drop file staging, clipboard/folder actions,
//! and profile/question updates for `homeworky-gui`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use homeworky::adaptive::{StageDigestManifest, read_adaptive_decisions};
use homeworky::coherence::read_coherence_summary;
use homeworky::courses::{CourseContext, CourseStore, read_course_bind_summary};
use homeworky::fun::FunTone;
use homeworky::harness::read_harness_session;
use homeworky::intake::{IntakeSource, UnreadSourceKind};
use homeworky::json;
use homeworky::passages::{
    ClaimSupportStatus, read_citation_support_summary, read_claim_check_sheet,
};
use homeworky::paths::{DataDir, JobLayout, validate_id, write_atomic};
use homeworky::planner::{
    CallOutcome, is_likely_embedding_model, read_ledger, read_stage_timing_summaries,
};
use homeworky::profile::{EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::quiz::{QuizBank, generate_quiz_bank};
use homeworky::retention::{Config, JobMeta, now_epoch_secs, resolve_local_url, set_job_pinned};
use homeworky::routes::{
    LocalOpenAiAdapter, RouteStatus, SystemProbeEnv, detect_routes, is_valid_opt_in_route,
    policy_notice_for,
};
use homeworky::schema::{OpenGap, OutputMode, QuestionsFile, Requirements};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record, read_source_records};
use homeworky::synthesis::read_conflict_resolution_summary;
use homeworky::vision::{LocalOpenAiVisionAdapter, transcribe_image_file};
use homeworky_docs::docx::{export_markdown_to_docx, fill_docx_form};
use homeworky_docs::odt::fill_odt_form;
use homeworky_docs::pdf_form::{PdfAnswers, WorksheetDraft};
use homeworky_docs::{DocError, ExtractOptions, extract_document, intake_sources_from_document};

/// Loaded snapshot of one local assignment job.
#[derive(Clone, Debug)]
pub struct GuiJob {
    /// Validated job identifier.
    pub job_id: String,
    /// Human-readable assignment title.
    pub title: String,
    /// Optional bound course name.
    pub course: Option<String>,
    /// Bound profile badge (`<effective level> (<source>) - <locale>`).
    pub profile_badge: String,
    /// Full effective level resolution line (including source and any conflict note).
    pub effective_level_line: String,
    /// Attached per-class context library summary line (`course-bind.json`), if bound.
    pub course_bind_line: String,
    /// Attached per-class identifier (`course-bind.json`), if bound.
    pub attached_course_id: Option<String>,
    /// Transparency summary of job-relevant context shared with routes vs kept local.
    pub route_context_summary: String,
    /// Bound education level (`Unspecified` when blank or unbound).
    pub level: EducationLevel,
    /// Number of completed pipeline stages (`0..=9`).
    pub completed_stages: usize,
    /// Whether this job recorded a terminal policy refusal.
    pub has_refusal: bool,
    /// Whether this job's `work/` folder is pinned against 180-day pruning.
    pub is_pinned: bool,
    /// Primary deliverable Markdown (or intake framing brief fallback before Stage 9).
    pub deliverable: String,
    /// Work directory path (`<data-dir>/work/<job-id>`).
    pub work_dir: PathBuf,
    /// Output directory path (`<data-dir>/output/<job-id>`).
    pub output_dir: PathBuf,
    /// Handoff Markdown.
    pub handoff: String,
    /// Study guide Markdown (with Quick lessons).
    pub study_guide: String,
    /// Concise QA summary line.
    pub qa_summary: String,
    /// Concise sources count line.
    pub qa_sources: String,
    /// Individual cited source entries (`[S1] Title (kind)`).
    pub qa_source_items: Vec<String>,
    /// Concise receipt audit summary (hosts, calls, spend, or refusal).
    pub qa_receipt_summary: String,
    /// ALCE citation-support summary line (`notes/citation-support.json`).
    pub citation_support_line: String,
    /// Whether all cited claims are grounded in their cited source passages.
    pub citation_support_ok: bool,
    /// Unsupported, unknown, or model-note-only citation lines for inspection.
    pub citation_issue_lines: Vec<String>,
    /// Claim Check Sheet counts line (`total / unsupported / uncited`).
    pub claim_check_line: String,
    /// The "Check these first" list of the handoff, one line per item.
    pub check_first: Vec<String>,
    /// Top formatted Claim Check Sheet rows (`[status] claim (source)`).
    pub claim_check_items: Vec<String>,
    /// Pi-style A+ agent harness session summary line (`harness-session.jsonl`).
    pub harness_session_line: String,
    /// Per-stage wall-clock timing summary line (`ledger.jsonl`).
    pub timing_summary_line: String,
    /// Cross-section document coherence summary (`notes/coherence-report.json`).
    pub coherence_line: String,
    /// Epistemic conflict-resolution audit summary (`notes/conflict-resolution.json`).
    pub conflict_resolution_line: String,
    /// Present `references.bib` / `references.csl.json` citation exports in `output/`.
    pub citation_exports_line: String,
    /// Digest-verified resume and adaptive decision summary line.
    pub adaptive_status_line: String,
    /// Concise adaptive decision log entries (`#1 [action] rationale`, no private reasoning).
    pub adaptive_decision_lines: Vec<String>,
    /// Formatted rubric check lines (never predicted grades).
    pub qa_rubric_lines: Vec<String>,
    /// Open intake questions from `questions.json`.
    pub open_questions: Vec<OpenGap>,
    /// Optional 20+ question Quiz Me bank.
    pub quiz: Option<QuizBank>,
}

/// Role assigned to a dropped or attached file in New Assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StagedFileRole {
    /// Governing assignment prompt, rubric, or worksheet.
    Assignment,
    /// Course book chapter, article, or lecture notes ingested as Stage 2 source `[S<n>]`.
    Reading,
    /// Non-governing prior example that never overrides the current rubric.
    PriorExample,
}

impl StagedFileRole {
    /// Short display label for the role toggle button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Assignment => "Assignment",
            Self::Reading => "Reading",
            Self::PriorExample => "Prior Example",
        }
    }

    /// Cycles to the next role on click.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Assignment => Self::Reading,
            Self::Reading => Self::PriorExample,
            Self::PriorExample => Self::Assignment,
        }
    }
}

/// One staged file dropped or attached in New Assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedFile {
    /// Local path on disk.
    pub path: PathBuf,
    /// Display filename.
    pub name: String,
    /// Short type label (`Markdown`, `Text`, `PDF`, `DOCX`, `ODT`, `Image`, `File`).
    pub kind_label: String,
    /// Whether this file has extractable text locally.
    pub is_text: bool,
    /// Role assigned to this file (`Assignment`, `Reading`, or `PriorExample`).
    pub role: StagedFileRole,
}

/// Structured route inventory entry for the Routes view.
#[derive(Clone, Debug)]
pub struct GuiRoute {
    /// Route ID (`local-openai`, `codex`, etc.).
    pub id: String,
    /// Route kind label.
    pub kind: String,
    /// Billing pool label.
    pub billing: String,
    /// Human-readable status label.
    pub status: String,
    /// Whether the route is currently ready to run.
    pub ready: bool,
    /// Whether this route is currently opted in via `config.enabled_routes`.
    pub enabled: bool,
    /// Whether the user can toggle opt-in status (`false` for `local-openai`).
    pub can_toggle: bool,
    /// Detail line (endpoint, PATH status, env var status).
    pub detail: String,
    /// Comma-separated detected model preview.
    pub models: String,
}

/// Result of probing routes for the GUI.
#[derive(Clone, Debug)]
pub struct RouteSnapshot {
    /// All detected routes in display order.
    pub routes: Vec<GuiRoute>,
    /// Runnable route IDs (`local-openai` plus any opted-in CLI or metered route).
    pub runnable_routes: Vec<String>,
    /// Resolved local loopback endpoint URL.
    pub local_endpoint: String,
    /// Configured per-run paid spend cap in US cents, if set.
    pub paid_cap_per_run_cents: Option<u64>,
    /// Configured per-week paid spend cap in US cents, if set.
    pub paid_cap_per_week_cents: Option<u64>,
    /// First detected local model, if any.
    pub suggested_model: Option<String>,
    /// Short hint listing detected local models.
    pub models_hint: String,
}

/// Loads all local per-class context libraries from `<data-dir>/courses/`.
#[must_use]
pub fn load_courses(data_dir: &DataDir) -> Vec<CourseContext> {
    CourseStore::new(data_dir).list().unwrap_or_default()
}

/// Loads all local jobs under `data_dir` sorted alphabetically by `job_id`.
#[must_use]
pub fn load_jobs(data_dir: &DataDir) -> Vec<GuiJob> {
    let mut job_ids = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir.work_root()) {
        for entry in entries.flatten() {
            if entry.path().is_dir()
                && let Some(name) = entry.file_name().to_str()
                && validate_id(name).is_ok()
            {
                job_ids.push(name.to_owned());
            }
        }
    }
    job_ids.sort();
    job_ids
        .into_iter()
        .filter_map(|id| load_one_job(data_dir, &id))
        .collect()
}

fn resolve_job_profile_strings(
    bind: Option<&ProfileBind>,
    reqs: Option<&Requirements>,
) -> (String, String, String) {
    let profile_badge = bind.map_or_else(
        || "unbound".into(),
        |b| {
            let badge = b.level_resolution().short_badge();
            if b.locale.trim().is_empty() {
                badge
            } else {
                format!("{badge} - {}", b.locale)
            }
        },
    );
    let effective_level_line = bind.map_or_else(
        || "Effective level: unspecified".into(),
        |b| b.level_resolution().summary_line(),
    );
    let route_context_summary = bind.map_or_else(
        || "Shared with route: none (unbound).".into(),
        |b| {
            b.route_context_disclosure(reqs.and_then(|r| r.format_rules.citation_style.as_deref()))
                .summary_text()
        },
    );
    (profile_badge, effective_level_line, route_context_summary)
}

fn load_one_job(data_dir: &DataDir, job_id: &str) -> Option<GuiJob> {
    let layout = data_dir.job(job_id).ok()?;
    let reqs = Requirements::read_from_file(&layout.requirements_path()).ok();
    let bind = ProfileBind::read_from_job(&layout).ok();
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let completed_stages = count_completed_stages(&layout);
    let has_refusal = has_recorded_refusal(&layout);
    let is_pinned = JobMeta::read_from_job(&layout).is_ok_and(|m| m.pinned);

    let title = reqs
        .as_ref()
        .map_or_else(|| job_id.to_owned(), |r| r.title.clone());
    let course = bind.as_ref().and_then(|b| b.course.clone());
    let level = bind
        .as_ref()
        .map_or(EducationLevel::Unspecified, |b| b.effective_level().clone());
    let (profile_badge, effective_level_line, route_context_summary) =
        resolve_job_profile_strings(bind.as_ref(), reqs.as_ref());

    let deliverable = read_deliverable_or_brief(&layout);
    let handoff = fs::read_to_string(layout.handoff_path()).unwrap_or_else(|_| {
        if has_refusal {
            "# Run halted by route policy refusal\n\nThis job recorded a terminal policy refusal (`auto_rerouted: false`). Review the assignment prompt or choose another route manually.".into()
        } else {
            "# Draft not delivered yet\n\nStage 1 intake is saved. Click **Run / Resume** from the Document tab or run `homeworky run` to complete Stages 2 through 9.".into()
        }
    });
    let study_guide = fs::read_to_string(layout.study_guide_path()).unwrap_or_else(|_| {
        "### Quick lessons\n\nQuick lessons (2 min, 15 min) and the full study guide appear here once drafting finishes.".into()
    });

    let (qa_summary, qa_rubric_lines) = read_qa_summary(&layout);
    let qa_sources = if sources.is_empty() {
        "0 sources recorded in sources.jsonl".into()
    } else {
        format!("{} source(s) recorded in sources.jsonl", sources.len())
    };
    let qa_source_items: Vec<String> = sources
        .iter()
        .take(12)
        .map(|s| format!("[{}] {} ({})", s.id, s.title, s.kind.as_str()))
        .collect();
    let qa_receipt_summary = read_receipt_summary(&layout, has_refusal);
    let (citation_support_line, citation_support_ok, citation_issue_lines) =
        load_citation_support_tuple(&layout, &sources);
    let (claim_check_line, claim_check_items, harness_session_line, timing_summary_line) =
        read_wave81_audit_lines(&layout);
    let (coherence_line, conflict_resolution_line, citation_exports_line) =
        read_qa_parity_lines(&layout);
    let (adaptive_status_line, adaptive_decision_lines) = read_adaptive_summary(&layout);
    let (attached_course_id, course_bind_line) = read_course_bind_summary(&layout).map_or_else(
        || (None, String::new()),
        |cb| {
            let line = cb.status_line();
            (Some(cb.course_id), line)
        },
    );
    let open_questions =
        QuestionsFile::read_from_file(&layout.questions_path()).map_or_default(|qf| qf.questions);
    let quiz = reqs
        .as_ref()
        .zip(bind.as_ref())
        .map(|(r, b)| generate_quiz_bank(job_id, r, b, &sources, &deliverable, FunTone::Chill));

    Some(GuiJob {
        job_id: job_id.to_owned(),
        title,
        course,
        profile_badge,
        effective_level_line,
        course_bind_line,
        attached_course_id,
        route_context_summary,
        level,
        completed_stages,
        has_refusal,
        is_pinned,
        deliverable,
        work_dir: layout.work_dir().to_path_buf(),
        output_dir: layout.output_dir().to_path_buf(),
        handoff,
        study_guide,
        qa_summary,
        qa_sources,
        qa_source_items,
        qa_receipt_summary,
        citation_support_line,
        citation_support_ok,
        citation_issue_lines,
        claim_check_line,
        check_first: homeworky::trust::TrustReport::read(&layout).map_or_default(|t| t.lines()),
        claim_check_items,
        harness_session_line,
        timing_summary_line,
        coherence_line,
        conflict_resolution_line,
        citation_exports_line,
        adaptive_status_line,
        adaptive_decision_lines,
        qa_rubric_lines,
        open_questions,
        quiz,
    })
}

fn load_citation_support_tuple(
    layout: &JobLayout,
    sources: &[homeworky::sources::SourceRecord],
) -> (String, bool, Vec<String>) {
    let (mut line, ok, mut issues) = read_citation_support_summary(layout).map_or_else(
        || (String::new(), true, Vec::new()),
        |cs| {
            (
                cs.one_line_summary(),
                cs.all_cited_claims_supported,
                cs.issue_lines,
            )
        },
    );
    for w in homeworky::passages::detect_echo_corroboration(layout.work_dir(), sources) {
        issues.push(format!(
            "Source independence: [{}] and [{}] ({})",
            w.source_a, w.source_b, w.reason
        ));
    }
    let nemalo_refs = homeworky::sources::extract_nemalo_evidence_refs(sources).len();
    if nemalo_refs > 0 {
        use std::fmt::Write as _;
        if !line.is_empty() {
            line.push_str(" | ");
        }
        let _ = write!(line, "{nemalo_refs} Nemalo evidence token(s)");
    }
    (line, ok, issues)
}

fn read_qa_parity_lines(layout: &JobLayout) -> (String, String, String) {
    (
        read_coherence_summary(layout).unwrap_or_default(),
        read_conflict_resolution_summary(layout).unwrap_or_default(),
        format_citation_exports_line(layout),
    )
}

fn read_wave81_audit_lines(layout: &JobLayout) -> (String, Vec<String>, String, String) {
    let sheet = read_claim_check_sheet(layout);
    let claim_check_line = if sheet.is_empty() {
        String::new()
    } else {
        let unsupported = sheet
            .iter()
            .filter(|r| {
                matches!(
                    r.status,
                    ClaimSupportStatus::UnsupportedClaim | ClaimSupportStatus::UnknownSourceId
                )
            })
            .count();
        let uncited = sheet
            .iter()
            .filter(|r| r.status == ClaimSupportStatus::UncitedFactualClaim)
            .count();
        format!(
            "{} claim(s) ({unsupported} unsupported/unknown, {uncited} uncited)",
            sheet.len()
        )
    };
    let claim_check_items: Vec<String> = sheet
        .iter()
        .take(8)
        .map(|row| {
            let tag = match row.status {
                ClaimSupportStatus::Supported => "matched",
                ClaimSupportStatus::UnsupportedClaim => "unsupported",
                ClaimSupportStatus::UnknownSourceId => "unknown-source",
                ClaimSupportStatus::ModelNoteOnly => "model-note",
                ClaimSupportStatus::UncitedFactualClaim => "uncited",
            };
            let claim = homeworky::passages::bounded_unicode_excerpt(&row.sentence, 100);
            let loc = row
                .matched_locator
                .as_deref()
                .or(row.source_title.as_deref())
                .unwrap_or("unattributed");
            format!("[{tag}] {claim} ({loc})")
        })
        .collect();
    let entries = read_harness_session(layout);
    let harness_session_line = if entries.is_empty() {
        String::new()
    } else {
        let turns = entries.iter().map(|e| e.turn).max().unwrap_or(0);
        let tools = entries.iter().filter(|e| e.kind == "tool_call").count();
        let compactions = entries.iter().filter(|e| e.kind == "compaction").count();
        format!("{turns} turn(s), {tools} tool call(s), {compactions} compaction(s)")
    };
    let timings = read_stage_timing_summaries(&layout.ledger_path());
    let timing_summary_line = if timings.is_empty() {
        String::new()
    } else {
        let total_ms: u64 = timings
            .iter()
            .map(|t| t.total_elapsed_ms)
            .fold(0, u64::saturating_add);
        let total_calls: u64 = timings.iter().map(|t| t.calls).fold(0, u64::saturating_add);
        if total_ms > 0 {
            format!(
                "{total_calls} call(s) across {} stage(s) ({}.{}s)",
                timings.len(),
                total_ms / 1000,
                (total_ms % 1000) / 100
            )
        } else {
            format!("{total_calls} call(s) across {} stage(s)", timings.len())
        }
    };
    (
        claim_check_line,
        claim_check_items,
        harness_session_line,
        timing_summary_line,
    )
}

fn format_citation_exports_line(layout: &JobLayout) -> String {
    let has_bib = layout.output_dir().join("references.bib").is_file();
    let has_csl = layout.output_dir().join("references.csl.json").is_file();
    match (has_bib, has_csl) {
        (true, true) => "references.bib + references.csl.json".into(),
        (true, false) => "references.bib".into(),
        (false, true) => "references.csl.json".into(),
        (false, false) => String::new(),
    }
}

fn read_adaptive_summary(layout: &JobLayout) -> (String, Vec<String>) {
    let digest = StageDigestManifest::read_from_job(layout).map(|m| m.combined_digest());
    let decisions = read_adaptive_decisions(layout);
    let status = match (digest, decisions.len()) {
        (Some(d), 0) => format!(
            "Input-digest resume verified ({}...)",
            &d[..d.len().min(12)]
        ),
        (Some(d), n) => format!(
            "Input-digest verified ({}...) - {n} adaptive step(s)",
            &d[..d.len().min(12)]
        ),
        (None, n) if n > 0 => format!("{n} adaptive step(s) recorded"),
        (None, _) => String::new(),
    };
    let lines = decisions
        .into_iter()
        .take(6)
        .map(|d| format!("#{} [{}] {}", d.step, d.action, d.rationale))
        .collect();
    (status, lines)
}

fn read_deliverable_or_brief(layout: &JobLayout) -> String {
    let candidates = [
        layout.output_dir().join("deliverable.md"),
        layout.output_dir().join("filled-draft.md"),
        layout.draft_dir().join("full-draft.md"),
        layout.framing_brief_path(),
    ];
    for path in candidates {
        if let Ok(text) = fs::read_to_string(&path)
            && !text.trim().is_empty()
        {
            return text;
        }
    }
    "No deliverable text written yet.".into()
}

fn count_completed_stages(layout: &JobLayout) -> usize {
    let delivered = layout.output_dir().join("deliverable.md").is_file()
        || layout.output_dir().join("filled-draft.md").is_file();
    if delivered && layout.receipt_path().is_file() {
        return 9;
    }
    let checks = [
        layout.requirements_path().is_file(),
        layout.sources_path().is_file(),
        layout.outline_path().is_file(),
        layout.draft_dir().join("full-draft.md").is_file(),
        layout.notes_dir().join("readthrough.md").is_file(),
        layout.notes_dir().join("loop-log.md").is_file() || layout.qa_report_path().is_file(),
        layout.qa_report_path().is_file(),
        layout.notes_dir().join("polish-report.json").is_file() || layout.receipt_path().is_file(),
        delivered,
    ];
    checks.into_iter().filter(|&b| b).count()
}

fn has_recorded_refusal(layout: &JobLayout) -> bool {
    if let Ok(entries) = read_ledger(&layout.ledger_path())
        && entries
            .iter()
            .any(|e| e.job_id == layout.job_id() && e.outcome == CallOutcome::Refusal)
    {
        return true;
    }
    if let Ok(raw) = fs::read_to_string(layout.receipt_path())
        && let Ok(val) = json::parse(&raw)
        && val
            .get("refusals")
            .and_then(json::JsonValue::as_array)
            .is_some_and(|arr| !arr.is_empty())
    {
        return true;
    }
    false
}

fn read_receipt_summary(layout: &JobLayout, has_refusal: bool) -> String {
    if has_refusal {
        return "Receipt: terminal vendor policy refusal recorded (auto_rerouted: false).".into();
    }
    let entries = read_ledger(&layout.ledger_path()).unwrap_or_default();
    if !entries.is_empty() {
        let mut hosts: Vec<String> = entries.iter().map(|e| e.host.clone()).collect();
        hosts.sort();
        hosts.dedup();
        let total_cents: u64 = entries
            .iter()
            .map(|e| e.observed_cost_cents)
            .fold(0, u64::saturating_add);
        let cost = format!("${}.{:02}", total_cents / 100, total_cents % 100);
        return format!(
            "Receipt: {} call(s) via {} - spend {cost}",
            entries.len(),
            hosts.join(", ")
        );
    }
    if layout.receipt_path().is_file() {
        return "Receipt saved (0 external model calls; $0.00).".into();
    }
    "No model calls recorded yet ($0.00).".into()
}

fn read_qa_summary(layout: &JobLayout) -> (String, Vec<String>) {
    let Ok(raw) = fs::read_to_string(layout.qa_report_path()) else {
        return (
            "Stage 7 QA has not run yet for this job.".into(),
            Vec::new(),
        );
    };
    let Ok(val) = json::parse(&raw) else {
        return (
            "QA report exists but could not be parsed.".into(),
            Vec::new(),
        );
    };
    let words = val.get_u64("word_count").unwrap_or(0);
    let pages = val.get_u64("estimated_pages").unwrap_or(0);
    let unresolved = val
        .get("unresolved_citations")
        .and_then(json::JsonValue::as_array)
        .map_or(0, <[_]>::len);
    let det_ok = val.get_bool("deterministic_ok").unwrap_or(false);
    let summary = format!(
        "{words} words (~{pages} pages) - {} - {unresolved} unresolved citation(s)",
        if det_ok {
            "deterministic checks passed"
        } else {
            "needs review"
        }
    );

    let mut rubric_lines = Vec::new();
    if let Some(arr) = val
        .get("rubric_assessments")
        .and_then(json::JsonValue::as_array)
    {
        for item in arr {
            let name = item.get_str("criterion_name").unwrap_or("Criterion");
            let rating = item.get_str("rating").unwrap_or("partly");
            rubric_lines.push(format!("{name}: {rating}"));
        }
    }
    (summary, rubric_lines)
}

/// Loads all saved local profiles sorted by ID.
#[must_use]
pub fn load_profiles(data_dir: &DataDir) -> Vec<Profile> {
    ProfileStore::new(data_dir).list().unwrap_or_default()
}

/// Probes routes locally (zero outbound network calls) and returns structured UI data.
#[must_use]
pub fn probe_routes_snapshot(data_dir: &DataDir) -> RouteSnapshot {
    let config = Config::load_or_default(data_dir).unwrap_or_default();
    let local_endpoint = resolve_local_url(None, &config);
    let env = SystemProbeEnv;
    let inv = detect_routes(&env, &config, None, Duration::from_millis(450));

    let mut routes = Vec::new();
    let mut runnable_routes = vec!["local-openai".to_owned()];
    let mut suggested_model = None;
    let mut models_hint = String::new();

    for r in inv.routes {
        let ready = r.status == RouteStatus::Ready;
        if r.id == "local-openai" && !r.models.is_empty() {
            // Skip embedding/reranker models when choosing the default drafting model.
            let chat_models: Vec<&str> = r
                .models
                .iter()
                .map(String::as_str)
                .filter(|m| !is_likely_embedding_model(m))
                .collect();
            let chosen_pool: Vec<&str> = if chat_models.is_empty() {
                r.models.iter().map(String::as_str).collect()
            } else {
                chat_models
            };
            suggested_model = chosen_pool.first().map(|s| (*s).to_owned());
            let ctx_suffix = suggested_model
                .as_deref()
                .and_then(|m| {
                    LocalOpenAiAdapter::from_url(&local_endpoint, Duration::from_millis(250))
                        .ok()
                        .and_then(|a| a.probe_served_context_window(m))
                })
                .map_or_else(String::new, |info| {
                    if info.context_length <= 4_096 {
                        format!(
                            " [context: {} tokens - set OLLAMA_CONTEXT_LENGTH=16384 for long papers]",
                            info.context_length
                        )
                    } else {
                        format!(" [context: {} tokens]", info.context_length)
                    }
                });
            let preview: Vec<&str> = chosen_pool.iter().take(4).copied().collect();
            let extra = chosen_pool.len().saturating_sub(preview.len());
            models_hint = if extra > 0 {
                format!(
                    "Detected local models: {} (+{extra} more){ctx_suffix}",
                    preview.join(", ")
                )
            } else {
                format!("Detected local models: {}{ctx_suffix}", preview.join(", "))
            };
        }
        let opted_in = config.enabled_routes.iter().any(|en| en == &r.id);
        let can_toggle = is_valid_opt_in_route(&r.id);
        if can_toggle && (ready || opted_in) {
            runnable_routes.push(r.id.clone());
        }
        let models = if r.models.is_empty() {
            String::new()
        } else {
            let preview: Vec<&str> = r.models.iter().take(5).map(String::as_str).collect();
            let more = r.models.len().saturating_sub(preview.len());
            if more > 0 {
                format!("{} (+{more} more)", preview.join(", "))
            } else {
                preview.join(", ")
            }
        };
        routes.push(GuiRoute {
            id: r.id,
            kind: r.kind.as_str().into(),
            billing: r.billing.as_str().into(),
            status: format_route_status(r.status),
            ready,
            enabled: opted_in,
            can_toggle,
            detail: r.detail,
            models,
        });
    }

    if models_hint.is_empty() {
        models_hint = format!(
            "No local model server responded on {local_endpoint}. Start Ollama or LM Studio, or save Intake only."
        );
    }

    RouteSnapshot {
        routes,
        runnable_routes,
        local_endpoint,
        paid_cap_per_run_cents: config.paid_cap_per_run_cents,
        paid_cap_per_week_cents: config.paid_cap_per_week_cents,
        suggested_model,
        models_hint,
    }
}

/// Formats US cents cleanly as a decimal USD string (for example `50` -> `"0.50"`).
#[must_use]
pub fn format_cents_usd(cents: Option<u64>) -> String {
    match cents {
        Some(c) => format!("{}.{:02}", c / 100, c % 100),
        None => String::new(),
    }
}

/// Parses a decimal USD string (for example `"0.50"`, `"$5"`, `"2.5"`) into exact US cents.
///
/// # Errors
///
/// Returns a human-readable error on negative or malformed dollar amounts.
pub fn parse_usd_to_cents(raw: &str) -> Result<Option<u64>, String> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('-') {
        return Err("Spend cap cannot be negative.".into());
    }
    let mut parts = trimmed.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some() {
        return Err(format!("Invalid USD amount '{raw}'."));
    }
    let whole: u64 = if whole_str.is_empty() {
        0
    } else {
        whole_str
            .parse()
            .map_err(|_| format!("Invalid USD amount '{raw}'."))?
    };
    let frac_cents: u64 = match frac_str {
        None | Some("") => 0,
        Some(f) if f.len() == 1 => {
            f.parse::<u64>()
                .map_err(|_| format!("Invalid USD amount '{raw}'."))?
                * 10
        }
        Some(f) if f.len() == 2 => f
            .parse::<u64>()
            .map_err(|_| format!("Invalid USD amount '{raw}'."))?,
        Some(_) => {
            return Err(format!(
                "Use up to 2 decimal places for USD amount '{raw}'."
            ));
        }
    };
    let total = whole
        .checked_mul(100)
        .and_then(|v| v.checked_add(frac_cents))
        .ok_or_else(|| "USD spend cap overflow.".to_owned())?;
    Ok(Some(total))
}

/// Persists updated local endpoint and optional paid spend caps into `<data-dir>/config.json`.
///
/// # Errors
///
/// Returns a descriptive error string on invalid input or disk failure.
pub fn save_route_settings_to_config(
    data_dir: &DataDir,
    local_url: &str,
    run_cap_usd: &str,
    week_cap_usd: &str,
) -> Result<String, String> {
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    let clean_url = local_url.trim();
    config.local_endpoint = if clean_url.is_empty() {
        None
    } else {
        Some(clean_url.to_owned())
    };
    config.paid_cap_per_run_cents = parse_usd_to_cents(run_cap_usd)?;
    config.paid_cap_per_week_cents = parse_usd_to_cents(week_cap_usd)?;
    config.save(data_dir).map_err(|e| e.to_string())?;
    Ok("Saved local endpoint and spend cap settings.".into())
}

/// Returns the vendor policy notice for an opt-in route, or a general notice if none is registered.
#[must_use]
pub fn route_policy_notice(route_id: &str) -> String {
    policy_notice_for(route_id)
        .unwrap_or("Enable this external route only for permitted workflows.")
        .to_owned()
}

/// Adds or removes `route_id` in `config.enabled_routes` and persists `config.json`.
///
/// # Errors
///
/// Returns an error string if the route ID is not a recognized opt-in route or saving fails.
pub fn set_route_opt_in(
    data_dir: &DataDir,
    route_id: &str,
    enable: bool,
) -> Result<String, String> {
    if !is_valid_opt_in_route(route_id) {
        return Err(format!("'{route_id}' is not an opt-in route."));
    }
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    if enable {
        if !config.enabled_routes.iter().any(|r| r == route_id) {
            config.enabled_routes.push(route_id.to_owned());
            config.enabled_routes.sort();
        }
        config.save(data_dir).map_err(|e| e.to_string())?;
        Ok(format!("Enabled route '{route_id}'."))
    } else {
        config.enabled_routes.retain(|r| r != route_id);
        config.save(data_dir).map_err(|e| e.to_string())?;
        Ok(format!("Disabled route '{route_id}'."))
    }
}

/// Loads saved `(theme_choice_idx, tone_mode_idx)` preferences from `<data-dir>/config.json`.
/// Theme choice: `0`=System, `1`=Light, `2`=Dark.
#[must_use]
pub fn load_ui_prefs_from_config(data_dir: &DataDir) -> (i32, i32) {
    let config = Config::load_or_default(data_dir).unwrap_or_default();
    let theme = match config.ui_theme.as_deref() {
        Some("light") => 1,
        Some("dark" | "green" | "amber") => 2,
        _ => 0,
    };
    let tone = match config.fun_tone.as_deref() {
        Some("plain") => 0,
        Some("hype") => 2,
        Some("unhinged") => 3,
        _ => 1,
    };
    (theme, tone)
}

/// Persists the chosen UI theme (`0`=System, `1`=Light, `2`=Dark) and/or Quiz tone into `config.json`.
///
/// # Errors
///
/// Returns a descriptive error string if saving `config.json` fails.
pub fn save_ui_prefs_to_config(
    data_dir: &DataDir,
    theme_mode: Option<i32>,
    tone_mode: Option<i32>,
) -> Result<(), String> {
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    if let Some(t) = theme_mode {
        config.ui_theme = Some(
            match t {
                1 => "light",
                2 => "dark",
                _ => "system",
            }
            .into(),
        );
    }
    if let Some(tn) = tone_mode {
        config.fun_tone = Some(
            match tn {
                0 => "plain",
                2 => "hype",
                3 => "unhinged",
                _ => "chill",
            }
            .into(),
        );
    }
    config.save(data_dir).map_err(|e| e.to_string())
}

/// Loads the optional saved reading palette from `<data-dir>/config.json`.
/// Palette choice: `0`=Studio (default), `1`=Paper & Ink (Warm Paper / Late-Night Ink).
#[must_use]
pub fn load_ui_palette_from_config(data_dir: &DataDir) -> i32 {
    let config = Config::load_or_default(data_dir).unwrap_or_default();
    match config.ui_palette.as_deref() {
        Some("paper-ink") => 1,
        _ => 0,
    }
}

/// Persists the chosen reading palette (`0`=Studio, `1`=Paper & Ink) into `config.json`.
///
/// # Errors
///
/// Returns a descriptive error string if saving `config.json` fails.
pub fn save_ui_palette_to_config(data_dir: &DataDir, palette_mode: i32) -> Result<(), String> {
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    config.ui_palette = Some(if palette_mode == 1 {
        "paper-ink".into()
    } else {
        "studio".into()
    });
    config.save(data_dir).map_err(|e| e.to_string())
}

/// Loads the optional saved [`homeworky::fun::StudyBuddy`] from `<data-dir>/config.json` (default `Off`).
#[must_use]
pub fn load_study_buddy_from_config(data_dir: &DataDir) -> homeworky::fun::StudyBuddy {
    Config::load_or_default(data_dir)
        .ok()
        .and_then(|c| c.study_buddy)
        .map_or(homeworky::fun::StudyBuddy::Off, |raw| {
            homeworky::fun::StudyBuddy::parse(&raw)
        })
}

/// Persists the chosen optional [`homeworky::fun::StudyBuddy`] into `<data-dir>/config.json`.
///
/// # Errors
///
/// Returns an error string if saving `config.json` fails.
pub fn save_study_buddy_to_config(
    data_dir: &DataDir,
    buddy: homeworky::fun::StudyBuddy,
) -> Result<(), String> {
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    config.study_buddy = Some(buddy.as_str().to_owned());
    config.save(data_dir).map_err(|e| e.to_string())
}

/// Loads the saved Study Buddy reduced-motion preference from `<data-dir>/config.json`.
#[must_use]
pub fn load_buddy_reduced_motion_from_config(data_dir: &DataDir) -> bool {
    Config::load_or_default(data_dir).is_ok_and(|c| c.buddy_reduced_motion)
}

/// Persists the Study Buddy reduced-motion preference into `<data-dir>/config.json`.
///
/// # Errors
///
/// Returns an error string if saving `config.json` fails.
pub fn save_buddy_reduced_motion_to_config(
    data_dir: &DataDir,
    reduced_motion: bool,
) -> Result<(), String> {
    let mut config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    config.buddy_reduced_motion = reduced_motion;
    config.save(data_dir).map_err(|e| e.to_string())
}

/// Copies or extracts a local document (`.md`, `.txt`, `.pdf`, `.docx`, `.odt`) into a
/// permanent `<data-dir>/courses/<course-id>/materials/` library with SHA-256 deduplication.
///
/// # Errors
///
/// Returns an error string if the file is unreadable, unsupported, or cannot be saved.
pub fn add_document_to_course(
    data_dir: &DataDir,
    course_id: &str,
    path: &Path,
    role: homeworky::courses::CourseMaterialRole,
) -> Result<String, String> {
    let store = CourseStore::new(data_dir);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);
    let title = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("class-doc");

    if matches!(ext.as_str(), "pdf" | "docx" | "odt") {
        let extracted =
            extract_document(path, &ExtractOptions::default()).map_err(|e| e.to_string())?;
        let text = extracted.text.unwrap_or_default();
        if text.trim().is_empty() {
            return Err(format!(
                "Could not extract readable text from '{title}' (scanned or empty file)."
            ));
        }
        let temp_path = std::env::temp_dir().join(format!(
            "homeworky-course-doc-{}-{}.md",
            std::process::id(),
            homeworky::retention::now_epoch_secs()
        ));
        fs::write(&temp_path, text.as_bytes()).map_err(|e| e.to_string())?;
        let res = store.add_material_file(course_id, &temp_path, Some(title), role);
        let _ = fs::remove_file(&temp_path);
        let mat = res.map_err(|e| e.to_string())?;
        Ok(format!(
            "Added '{}' ({}) to class '{course_id}'.",
            mat.title, mat.id
        ))
    } else {
        let mat = store
            .add_material_file(course_id, path, Some(title), role)
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "Added '{}' ({}) to class '{course_id}'.",
            mat.title, mat.id
        ))
    }
}

/// Toggles retention pin protection on `work/<job-id>/` so 180-day pruning skips it.
///
/// # Errors
///
/// Returns an error string if the job metadata cannot be updated.
pub fn toggle_job_pin(data_dir: &DataDir, job_id: &str, pinned: bool) -> Result<bool, String> {
    let meta = set_job_pinned(data_dir, job_id, pinned).map_err(|e| e.to_string())?;
    Ok(meta.pinned)
}

/// Exports the selected job to a native Office document inside `output/<job-id>/` in pure Rust:
/// - For Fill-mode jobs with an original `.docx` or `.odt` form template in `brief/` and matching
///   `answers.json` entries, produces a filled copy preserving the original template layout.
/// - For Fill-mode jobs with an original `.pdf`, produces a filled copy of that PDF and a notes
///   file that lists anything not written at its place.
/// - Otherwise composes a clean Word-compatible `.docx` from `deliverable.md` (zero `pandoc`).
///
/// # Errors
///
/// Returns an error string if exporting fails.
pub fn export_job_docx(job: &GuiJob) -> Result<PathBuf, String> {
    match start_export(job)? {
        Export::Done(path) | Export::Draft(path) => Ok(path),
        Export::Review(draft) => save_worksheet(job, &draft),
    }
}

/// What came of an export.
#[derive(Debug)]
pub enum Export {
    /// The file is saved.
    Done(PathBuf),
    /// The draft is saved as a Word file, as no answer has a clear place on the PDF.
    Draft(PathBuf),
    /// A filled PDF that the student should look over first. Nothing is saved yet.
    Review(Box<WorksheetDraft>),
}

/// Like [`export_job_docx`], but a filled PDF worksheet is handed back before it is saved.
///
/// # Errors
///
/// Returns an error string if exporting fails.
pub fn start_export(job: &GuiJob) -> Result<Export, String> {
    let pdf_takes_none = match try_fill_original_worksheet(job)? {
        Original::Filled(filled) => return Ok(filled),
        Original::NoPlace => true,
        Original::None => false,
    };
    let dst = job.output_dir.join(format!("{}.docx", job.job_id));
    export_markdown_to_docx(&job.deliverable, &job.title, &dst).map_err(|e| e.to_string())?;
    Ok(if pdf_takes_none {
        Export::Draft(dst)
    } else {
        Export::Done(dst)
    })
}

/// What became of the worksheet that came with the assignment.
enum Original {
    Filled(Export),
    /// There is a PDF, but no answer can be written on it.
    NoPlace,
    /// There is nothing to fill in.
    None,
}

/// Saves a worksheet that was looked over.
///
/// # Errors
///
/// Returns an error string that says why the PDF was not saved. The draft is then saved as a
/// Word file instead.
pub fn save_worksheet(job: &GuiJob, draft: &WorksheetDraft) -> Result<PathBuf, String> {
    draft
        .save()
        .map(|saved| saved.path)
        .map_err(|problem| save_as_word_instead(job, &problem))
}

/// Writes the worksheet with a frame around each answer to the job's work folder, and returns
/// where it is. The next preview replaces it.
///
/// # Errors
///
/// Returns an error string if the file cannot be written.
pub fn write_worksheet_preview(job: &GuiJob, draft: &WorksheetDraft) -> Result<PathBuf, String> {
    let bytes = draft.preview().map_err(|e| e.to_string())?;
    let path = job.work_dir.join("worksheet-preview.pdf");
    write_atomic(&path, &bytes).map_err(|e| format!("The pages could not be shown: {e}"))?;
    Ok(path)
}

/// Says why there is no PDF, and still leaves the draft in a form that can be printed.
fn save_as_word_instead(job: &GuiJob, problem: &DocError) -> String {
    let name = format!("{}.docx", job.job_id);
    match export_markdown_to_docx(&job.deliverable, &job.title, &job.output_dir.join(&name)) {
        Ok(()) => format!("{problem} The draft was saved as {name} instead."),
        Err(err) => format!("{problem} ({err})"),
    }
}

fn try_fill_original_worksheet(job: &GuiJob) -> Result<Original, String> {
    let reqs_path = job.work_dir.join("requirements.json");
    let Ok(reqs) = Requirements::read_from_file(&reqs_path) else {
        return Ok(Original::None);
    };
    if !matches!(reqs.output_mode, Some(OutputMode::Fill | OutputMode::Both)) {
        return Ok(Original::None);
    }
    let answers_path = job.output_dir.join("answers.json");
    let Ok(raw_answers) = fs::read_to_string(&answers_path) else {
        return Ok(Original::None);
    };
    let answers = parse_answers_map(&raw_answers);
    if answers.is_empty() {
        return Ok(Original::None);
    }
    // A Word form with silent gaps looks finished. The whole draft shows what is missing. A
    // filled PDF says so in its name and its notes.
    let has_gap = has_missing_answer(&raw_answers);

    let brief_dir = job.work_dir.join("brief");
    let Ok(entries) = fs::read_dir(&brief_dir) else {
        return Ok(Original::None);
    };
    let mut pdfs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("pdf") => pdfs.push(path),
            Some("docx" | "odt") if has_gap || !takes_every_answer(&path, &raw_answers) => {}
            Some("docx") => {
                let dst = job.output_dir.join(format!("{}-filled.docx", job.job_id));
                let report = fill_docx_form(&path, &dst, &answers).map_err(|e| e.to_string())?;
                if report.fields_filled > 0 {
                    return Ok(Original::Filled(Export::Done(dst)));
                }
            }
            Some("odt") => {
                let dst = job.output_dir.join(format!("{}-filled.odt", job.job_id));
                let report = fill_odt_form(&path, &dst, &answers).map_err(|e| e.to_string())?;
                if report.fields_filled > 0 {
                    return Ok(Original::Filled(Export::Done(dst)));
                }
            }
            _ => {}
        }
    }
    if pdfs.is_empty() {
        return Ok(Original::None);
    }
    pdfs.sort();
    // A PDF with nothing but the name and the date on it is of no use. The draft is.
    let filled = PdfAnswers::from_answers_json(&raw_answers)
        .and_then(|a| WorksheetDraft::prepare(&pdfs, &job.output_dir, &job.job_id, &a, true))
        .map_err(|problem| save_as_word_instead(job, &problem))?;
    Ok(filled.map_or(Original::NoPlace, |draft| {
        Original::Filled(Export::Review(Box::new(draft)))
    }))
}

/// Whether a Word or `OpenDocument` worksheet has a field for every answer. If it does not, a
/// filled copy would leave answers out, so the whole draft is exported instead.
fn takes_every_answer(path: &Path, raw_answers: &str) -> bool {
    let fields = match extract_document(path, &ExtractOptions::default()) {
        Ok(doc) => doc.form_fields,
        Err(_) => return false,
    };
    let Ok(parsed) = PdfAnswers::from_answers_json(raw_answers) else {
        return false;
    };
    !parsed.answers.is_empty()
        && parsed.answers.iter().enumerate().all(|(index, answer)| {
            let n = index + 1;
            let keys = [
                answer.id.clone(),
                answer.prompt.clone(),
                format!("q{n}"),
                format!("question {n}"),
                format!("answer_{n}"),
            ];
            fields.iter().any(|field| {
                [Some(&field.name), field.label.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|name| {
                        keys.iter()
                            .any(|k| !k.is_empty() && k.eq_ignore_ascii_case(name))
                    })
            })
        })
}

/// Number and letter printed on the sheet, such as `2a`.
fn printed_label(item: &json::JsonValue) -> Option<String> {
    let label = item.get("label")?;
    Some(format!(
        "{}{}",
        label.get_str("number").unwrap_or_default(),
        label.get_str("sub").unwrap_or_default()
    ))
}

/// Whether the draft has no answer for some question, or the same number stands in two parts of
/// the sheet, so that a field such as `Question 2` could mean either.
fn has_missing_answer(raw: &str) -> bool {
    json::parse(raw).is_ok_and(|val| {
        val.get("answers")
            .and_then(json::JsonValue::as_array)
            .is_some_and(|items| {
                let mut seen = BTreeSet::new();
                items
                    .iter()
                    .any(|item| printed_label(item).is_some_and(|label| !seen.insert(label)))
                    || items.iter().any(|item| {
                        item.get_str("proposed_answer")
                            .is_none_or(|answer| answer.trim().is_empty())
                    })
            })
    })
}

fn parse_answers_map(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(val) = json::parse(raw) else {
        return map;
    };
    if let Some(name) = val.get_str("name") {
        map.insert("name".into(), name.to_owned());
        map.insert("student_name".into(), name.to_owned());
        map.insert("Student Name".into(), name.to_owned());
    }
    if let Some(date) = val.get_str("date") {
        map.insert("date".into(), date.to_owned());
        map.insert("Date".into(), date.to_owned());
    }
    if let Some(arr) = val.get("answers").and_then(json::JsonValue::as_array) {
        // Fields such as `Question 3` mean the number printed on the sheet.
        let labels: Vec<Option<String>> = arr.iter().map(printed_label).collect();
        let labelled = labels.iter().any(Option::is_some);
        for (idx, item) in arr.iter().enumerate() {
            let Some(ans) = item.get_str("proposed_answer") else {
                continue;
            };
            let n = match &labels[idx] {
                Some(label) => Some(label.clone()),
                None if labelled => None,
                None => Some((idx + 1).to_string()),
            };
            // `T3` counts from the top of the sheet, so it is left out where the sheet counts
            // differently.
            if let Some(tid) = item.get_str("task_id")
                && n.as_deref().is_some_and(|n| tid == format!("T{n}"))
            {
                map.insert(tid.to_owned(), ans.to_owned());
            }
            if let Some(prompt) = item.get_str("prompt") {
                let twins = arr.iter().filter(|a| a.get_str("prompt") == Some(prompt));
                if twins.count() == 1 {
                    map.insert(prompt.to_owned(), ans.to_owned());
                }
            }
            let Some(n) = n else { continue };
            map.insert(format!("q{n}"), ans.to_owned());
            map.insert(format!("Q{n}"), ans.to_owned());
            map.insert(format!("Question {n}"), ans.to_owned());
            map.insert(format!("answer_{n}"), ans.to_owned());
        }
    }
    map
}

/// Opens the native OS multi-file picker dialog (`rfd`: Windows Explorer / macOS Finder / Linux Portal).
#[must_use]
pub fn pick_homework_files_native() -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Attach Homework Files")
        .add_filter(
            "Homework Documents",
            &[
                "md", "txt", "pdf", "docx", "odt", "png", "jpg", "jpeg", "webp",
            ],
        )
        .add_filter("All Files", &["*"])
        .pick_files()
        .unwrap_or_default()
}

fn format_route_status(status: RouteStatus) -> String {
    match status {
        RouteStatus::Ready => "Ready".into(),
        RouteStatus::DisabledOptInRequired => "Opt-in required".into(),
        RouteStatus::NotFound => "Not found".into(),
        RouteStatus::Unreachable => "Offline".into(),
    }
}

/// Validates and classifies a local file dropped or attached by the user.
///
/// # Errors
///
/// Returns a human-readable error if the path does not exist or is not a regular file.
pub fn classify_dropped_path(path: &Path) -> Result<StagedFile, String> {
    let meta =
        fs::metadata(path).map_err(|err| format!("Cannot read '{}': {err}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("attachment")
        .to_owned();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let (kind_label, is_text) = match ext.as_deref() {
        Some("md" | "markdown") => ("Markdown", true),
        Some("txt" | "text" | "csv" | "tsv" | "json" | "yaml" | "yml" | "rst") => ("Text", true),
        Some("pdf") => ("PDF", true),
        Some("docx") => ("DOCX", true),
        Some("odt") => ("ODT", true),
        Some("png" | "jpg" | "jpeg" | "webp" | "heic" | "bmp" | "gif") => ("Image", false),
        _ => ("File", false),
    };
    let lower = name.to_ascii_lowercase();
    let is_assignment_hint =
        lower.contains("rubric") || lower.contains("assignment") || lower.contains("prompt");
    let role = if is_text
        && !is_assignment_hint
        && (lower.contains("prior") || lower.contains("example") || lower.contains("sample"))
    {
        StagedFileRole::PriorExample
    } else if is_text
        && !is_assignment_hint
        && (lower.contains("chapter")
            || lower.contains("reading")
            || lower.contains("textbook")
            || lower.contains("article")
            || lower.contains("excerpt"))
    {
        StagedFileRole::Reading
    } else {
        StagedFileRole::Assignment
    };

    Ok(StagedFile {
        path: path.to_path_buf(),
        name,
        kind_label: kind_label.into(),
        is_text,
        role,
    })
}

/// Converts staged `Assignment` and `PriorExample` files plus optional pasted prompt text into
/// [`IntakeSource`] entries, extracting text from readable `.pdf`, `.docx`, and `.odt` documents
/// locally via `homeworky-docs` (with optional local `tesseract` OCR when opted in).
///
/// Files tagged [`StagedFileRole::Reading`] are excluded here and ingested into Stage 2
/// `research/` + `sources.jsonl` by [`ingest_staged_readings`].
#[must_use]
pub fn build_intake_sources(
    staged: &[StagedFile],
    prompt: &str,
    use_local_ocr: bool,
) -> Vec<IntakeSource> {
    let mut sources = Vec::new();
    let opts = ExtractOptions {
        enable_local_ocr: use_local_ocr,
        ..ExtractOptions::default()
    };
    for file in staged {
        if file.role == StagedFileRole::Reading {
            continue;
        }
        let is_prior = file.role == StagedFileRole::PriorExample;
        match intake_sources_from_document(&file.path, is_prior, &opts) {
            Ok(extracted) => sources.extend(extracted),
            Err(_) => sources.push(IntakeSource::UnreadFile {
                path: file.path.clone(),
                kind: UnreadSourceKind::from_path(&file.path),
            }),
        }
    }
    if !prompt.trim().is_empty() {
        sources.push(IntakeSource::PastedText {
            label: "gui-prompt.txt".into(),
            content: prompt.to_owned(),
        });
    }
    sources
}

/// Builds intake sources cleanly while optionally invoking a strictly local vision model
/// for staged image files (gracefully preserving raw files on fallback without fabricating text).
#[must_use]
pub fn build_intake_sources_with_vision(
    data_dir: &DataDir,
    staged: &[StagedFile],
    prompt: &str,
    use_local_ocr: bool,
    vision_model: Option<&str>,
) -> (Vec<IntakeSource>, Option<String>) {
    let mut sources = build_intake_sources(staged, prompt, use_local_ocr);
    let Some(clean_model) = vision_model.map(str::trim).filter(|m| !m.is_empty()) else {
        return (sources, None);
    };
    let image_files: Vec<&StagedFile> = staged
        .iter()
        .filter(|f| {
            f.role != StagedFileRole::Reading
                && matches!(
                    UnreadSourceKind::from_path(&f.path),
                    UnreadSourceKind::Photo | UnreadSourceKind::Screenshot
                )
        })
        .collect();
    if image_files.is_empty() {
        return (sources, None);
    }

    let config = Config::load_or_default(data_dir).unwrap_or_default();
    let local_url = resolve_local_url(None, &config);
    let adapter = match LocalOpenAiVisionAdapter::from_url(&local_url, Duration::from_secs(60)) {
        Ok(a) => a,
        Err(err) => {
            return (
                sources,
                Some(format!(
                    "Vision model skipped (non-loopback endpoint: {err}); raw image kept in brief/."
                )),
            );
        }
    };

    let mut warning: Option<String> = None;
    for img in image_files {
        match transcribe_image_file(&adapter, clean_model, &img.path) {
            Ok(ext) if !ext.extracted_text.trim().is_empty() => {
                sources.push(IntakeSource::PastedText {
                    label: format!("{} (local vision via {})", ext.label, ext.model),
                    content: ext.extracted_text,
                });
            }
            Ok(_) => {}
            Err(err) => {
                warning = Some(format!(
                    "Local vision fallback for '{}': {err}; raw image kept in brief/.",
                    img.name
                ));
            }
        }
    }
    (sources, warning)
}

/// Extracts and ingests any staged [`StagedFileRole::Reading`] files directly into Stage 2
/// `work/<job-id>/research/` and `sources.jsonl` as `[S<n>]` `provided_reading` records.
///
/// Returns the number of reading sources successfully ingested.
#[must_use]
pub fn ingest_staged_readings(
    layout: &JobLayout,
    staged: &[StagedFile],
    use_local_ocr: bool,
) -> usize {
    let opts = ExtractOptions {
        enable_local_ocr: use_local_ocr,
        ..ExtractOptions::default()
    };
    let existing = read_source_records(&layout.sources_path()).unwrap_or_default();
    let mut next_num = existing.len() + 1;
    let mut ingested = 0usize;
    let now = now_epoch_secs();

    for file in staged.iter().filter(|f| f.role == StagedFileRole::Reading) {
        let Ok(extracted) = extract_document(&file.path, &opts) else {
            continue;
        };
        let Some(text) = extracted.text.filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let id = format!("S{next_num}");
        let rel_path = format!("research/reading-{next_num:02}.md");
        let full_path = layout.work_dir().join(&rel_path);
        if write_atomic(&full_path, text.as_bytes()).is_err() {
            continue;
        }
        let excerpt: String = text
            .split_whitespace()
            .take(40)
            .collect::<Vec<_>>()
            .join(" ");
        let rec = SourceRecord {
            id,
            kind: SourceKind::ProvidedReading,
            title: file.name.clone(),
            url_or_citation: file.path.display().to_string(),
            retrieved_at_epoch_secs: now,
            route: "user".into(),
            excerpt,
            stored_path: rel_path,
        };
        if append_source_record(&layout.sources_path(), &rec).is_ok() {
            next_num += 1;
            ingested += 1;
        }
    }
    ingested
}

/// Suggests a clean validated job ID slug from attached files or prompt text.
#[must_use]
pub fn suggest_job_id(staged: &[StagedFile], prompt: &str) -> String {
    let seed = staged
        .first()
        .and_then(|f| f.path.file_stem())
        .and_then(|s| s.to_str())
        .or_else(|| prompt.lines().find(|l| !l.trim().is_empty()))
        .unwrap_or("assignment-01");
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in seed.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let clean = slug.trim_matches('-').to_owned();
    if clean.is_empty() || validate_id(&clean).is_err() {
        "assignment-01".into()
    } else {
        clean
    }
}

/// Extracts the requested slice (`0`=2 min, `1`=15 min, `2`=Full guide) from `study-guide.md`
/// while preserving `<details>` blocks for inline disclosure rendering.
#[must_use]
pub fn slice_study_guide(md: &str, slice: usize) -> &str {
    match slice {
        0 => md.find("### 2 minutes").map_or(md, |s| {
            let rest = &md[s..];
            rest.find("### 15 minutes").map_or(rest, |e| &rest[..e])
        }),
        1 => md.find("### 15 minutes").map_or(md, |s| {
            let rest = &md[s..];
            rest.find("\n## ").map_or(rest, |e| &rest[..e])
        }),
        _ => md,
    }
}

/// Saves a user's answer to an open intake question in both `questions.json` and `requirements.json`.
///
/// # Errors
///
/// Returns an error message if the question ID is not found or saving fails.
pub fn save_question_answer(
    data_dir: &DataDir,
    job_id: &str,
    question_id: &str,
    answer: &str,
) -> Result<(), String> {
    let clean_q = question_id.trim();
    let clean_a = answer.trim();
    if clean_q.is_empty() || clean_a.is_empty() {
        return Err("Enter both a question ID (e.g. Q1) and an answer.".into());
    }
    let layout = data_dir.job(job_id).map_err(|e| e.to_string())?;
    let mut qf =
        QuestionsFile::read_from_file(&layout.questions_path()).map_err(|e| e.to_string())?;
    let mut found = false;
    for q in &mut qf.questions {
        if q.id.eq_ignore_ascii_case(clean_q) {
            q.answer = Some(clean_a.to_owned());
            found = true;
        }
    }
    if !found {
        return Err(format!(
            "Question '{clean_q}' was not found for job '{job_id}'."
        ));
    }
    qf.write_to_file(&layout.questions_path())
        .map_err(|e| e.to_string())?;

    if let Ok(mut reqs) = Requirements::read_from_file(&layout.requirements_path()) {
        for g in &mut reqs.open_gaps {
            if g.id.eq_ignore_ascii_case(clean_q) {
                g.answer = Some(clean_a.to_owned());
            }
        }
        let _ = reqs.write_to_file(&layout.requirements_path());
    }
    Ok(())
}

/// Copies `text` to the OS clipboard using `arboard`.
///
/// # Errors
///
/// Returns an error string when no system clipboard is available (for example headless CI).
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut clip = arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    clip.set_text(text.to_owned())
        .map_err(|e| format!("Clipboard copy failed: {e}"))
}

/// Opens an existing local output directory in the native OS file manager.
///
/// # Errors
///
/// Returns an error string if the directory does not exist or launching the file manager fails.
pub fn open_folder_in_os(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!(
            "Output folder '{}' does not exist yet.",
            dir.display()
        ));
    }
    open_in_os(dir).map_err(|e| format!("Could not open folder '{}': {e}", dir.display()))
}

/// Opens a file in the program the system uses for it.
///
/// # Errors
///
/// Returns an error string that names the file if no program could be started.
pub fn open_file_in_os(path: &Path) -> Result<(), String> {
    open_in_os(path).map_err(|e| format!("Could not open '{}': {e}", path.display()))
}

fn open_in_os(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let status = Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(path).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let status = Command::new("xdg-open").arg(path).spawn();
    status.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn form_fields_are_filled_by_the_printed_number() {
        // Two odd problems: the field `Question 3` is the second one.
        let raw = r#"{"answers": [
            {"task_id": "T1", "label": {"part": null, "number": "1", "sub": null}, "prompt": "2 + 2 =", "proposed_answer": "4"},
            {"task_id": "T2", "label": {"part": null, "number": "3", "sub": "b"}, "prompt": "3 + 3 =", "proposed_answer": "6"}
        ]}"#;
        let map = parse_answers_map(raw);
        assert_eq!(map.get("Question 1").map(String::as_str), Some("4"));
        assert_eq!(map.get("Question 3b").map(String::as_str), Some("6"));
        assert!(!map.contains_key("Question 2") && !map.contains_key("T2"));
        assert!(!has_missing_answer(raw));

        // The same number in two parts: a field named after it could be either.
        let twice = raw.replace(r#""3", "sub": "b""#, r#""1", "sub": null"#);
        assert!(has_missing_answer(&twice));

        // Answers that were written before labels existed are counted.
        let old = r#"{"answers": [{"task_id": "T1", "prompt": "a", "proposed_answer": "x"}, {"task_id": "T2", "prompt": "b", "proposed_answer": "y"}]}"#;
        let map = parse_answers_map(old);
        assert_eq!(map.get("q2").map(String::as_str), Some("y"));
        assert_eq!(map.get("T2").map(String::as_str), Some("y"));
    }

    #[test]
    fn classifies_dropped_files_and_builds_sources() {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("homeworky-gui-drop-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).expect("mkdir");
        let essay = dir.join("urban-green-roofs.md");
        let sample = dir.join("prior-sample.txt");
        let pdf = dir.join("rubric-scan.pdf");
        fs::write(&essay, "Write an essay.").expect("write");
        fs::write(&sample, "Prior Example").expect("write");
        fs::write(&pdf, b"%PDF-1.4").expect("write");

        let f1 = classify_dropped_path(&essay).expect("md");
        let f2 = classify_dropped_path(&sample).expect("prior");
        let f3 = classify_dropped_path(&pdf).expect("pdf");
        assert!(f1.is_text && f1.role == StagedFileRole::Assignment);
        assert!(f2.is_text && f2.role == StagedFileRole::PriorExample);
        assert_eq!(f3.kind_label, "PDF");

        let sources = build_intake_sources(&[f1.clone(), f2, f3], "Extra note", false);
        assert_eq!(sources.len(), 4);
        assert!(matches!(sources[0], IntakeSource::TextFile(_)));
        assert!(matches!(sources[1], IntakeSource::PriorExampleFile(_)));
        assert!(matches!(sources[2], IntakeSource::UnreadFile { .. }));
        assert!(matches!(sources[3], IntakeSource::PastedText { .. }));
        assert_eq!(suggest_job_id(&[f1], ""), "urban-green-roofs");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_usd_spend_caps_accurately() {
        assert_eq!(parse_usd_to_cents("").expect("empty"), None);
        assert_eq!(parse_usd_to_cents("0.50").expect("50c"), Some(50));
        assert_eq!(parse_usd_to_cents("$5").expect("500c"), Some(500));
        assert_eq!(parse_usd_to_cents("2.5").expect("250c"), Some(250));
        assert!(parse_usd_to_cents("-1.00").is_err());
        assert!(parse_usd_to_cents("1.234").is_err());
        assert_eq!(format_cents_usd(Some(50)), "0.50");
        assert_eq!(format_cents_usd(None), "");
    }
}
