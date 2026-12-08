//! Stage 9 (`Voice` + output delivery), full-pipeline orchestration (`run`/`resume`),
//! and `homeworky retune`.
//!
//! Invariants:
//! - The finished deliverable is written to `output/<job-id>/` FIRST and is never delayed
//!   or gated by `study-guide.md`, Quick lessons, `Quiz me`, fun mode, or read-aloud.
//! - `output/<job-id>/` sits sibling to `work/<job-id>/` and is never auto-deleted.
//! - `deliverable-meta.json` stores only tiny delivery metadata, never a copy of the full profile.
//! - `retonr` is strictly optional; if absent or if it returns a policy refusal (exit 3),
//!   Stage 9 records the outcome verbatim with `RETONR_LIMITS_QUOTE` and falls back to the
//!   slow path without altering the draft.
//! - `retune` reruns only affected stages and archives earlier drafts, guides, and handoffs
//!   under `work/<job-id>/versions/retune-NN/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::drafting::{DraftError, WriterRoute, run_build_stage, run_outline_stage};
use crate::fun::FunTone;
use crate::json::JsonValue;
use crate::paths::{DataDir, JobLayout};
use crate::planner::{PlanInput, compute_plan, read_ledger};
use crate::profile::ProfileBind;
use crate::qa::{
    QaReport, run_loop_stage, run_polish_stage, run_qa_stage, run_refine_stage, write_receipt,
};
use crate::retention::{Config, now_epoch_secs};
use crate::retonr::{
    RETONR_LIMITS_QUOTE, RetonrAdapter, RetonrInspectReport, RetonrLintReport, RetonrRewriteOutcome,
};
use crate::routes::{RouteAdapter, SystemProbeEnv, detect_routes, find_in_path};
use crate::schema::{OutputMode, Requirements};
use crate::sources::{ResearchRequest, read_source_records, run_research_stage};
use crate::study_guide::{LessonLintIssue, generate_study_guide, lint_quick_lessons};

/// Options controlling Stage 9 (`Voice`) and final delivery.
#[derive(Clone, Debug, Default)]
pub struct VoiceOptions {
    /// Optional `retonr` binary path; when `None`, uses the slow path cleanly.
    pub retonr_binary: Option<PathBuf>,
    /// Export an additional `.docx` via local `pandoc` when installed.
    pub export_docx: bool,
    /// Tone dial for the secondary Quick lessons opener (`Chill` default).
    pub fun_tone: FunTone,
}

/// Summary of Stage 9 delivery into `output/<job-id>/`.
#[derive(Clone, Debug)]
pub struct DeliveryResult {
    /// Primary deliverable file path (`deliverable.md` or `filled-draft.md`), written FIRST.
    pub deliverable_path: PathBuf,
    /// Optional exported `.docx` path when `pandoc` ran.
    pub docx_path: Option<PathBuf>,
    /// First-class `study-guide.md` path (opening with Quick lessons).
    pub study_guide_path: PathBuf,
    /// Operator `handoff.md` path.
    pub handoff_path: PathBuf,
    /// Tiny delivery metadata path (`deliverable-meta.json`).
    pub meta_path: PathBuf,
    /// Receipt path (`work/<job-id>/receipt.json`).
    pub receipt_path: PathBuf,
    /// Optional `retonr` inspect summary when `retonr` ran.
    pub retonr_inspect: Option<RetonrInspectReport>,
    /// Optional `retonr` lint summary when `retonr` ran.
    pub retonr_lint: Option<RetonrLintReport>,
    /// Optional `retonr` rewrite outcome when `retonr` ran.
    pub retonr_outcome: Option<RetonrRewriteOutcome>,
    /// Deterministic lint issues found on Quick lessons (empty on clean generation).
    pub quick_lessons_lint: Vec<LessonLintIssue>,
}

/// Runs Stage 9 (`Voice`) and writes `output/<job-id>/`:
/// 1. Stages `work/<job-id>/staging/draft.md` and runs optional `retonr` (`inspect`, `lint`, `rewrite`).
/// 2. Writes the primary deliverable to `output/<job-id>/` FIRST (compose or fill).
/// 3. Writes `output/<job-id>/study-guide.md` and `output/<job-id>/handoff.md`.
/// 4. Writes `work/<job-id>/receipt.json`.
///
/// # Errors
///
/// Returns [`DraftError`] on filesystem failure.
pub fn run_voice_and_deliver(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    qa_report: Option<&QaReport>,
    loops_executed: u64,
    options: &VoiceOptions,
) -> Result<DeliveryResult, DraftError> {
    let draft_path = layout.draft_dir().join("full-draft.md");
    let polished = fs::read_to_string(&draft_path)?;
    fs::create_dir_all(layout.staging_dir())?;
    let staged_path = layout.staging_dir().join("draft.md");
    fs::write(&staged_path, &polished)?;

    let mut retonr_inspect = None;
    let mut retonr_lint = None;
    let mut retonr_outcome = None;
    let mut final_body = polished;

    if let Some(bin) = &options.retonr_binary {
        let adapter = RetonrAdapter::new(bin);
        if let Ok(ins) = adapter.inspect(&staged_path) {
            retonr_inspect = Some(ins);
        }
        if let Ok(lnt) = adapter.lint(&staged_path) {
            retonr_lint = Some(lnt);
        }
        let rewritten_path = layout.staging_dir().join("draft.retonr.md");
        match adapter.rewrite(&staged_path, &rewritten_path) {
            Ok(outcome @ RetonrRewriteOutcome::Accepted { .. }) => {
                if let Ok(rewritten) = fs::read_to_string(&rewritten_path)
                    && !rewritten.trim().is_empty()
                {
                    final_body = rewritten;
                }
                retonr_outcome = Some(outcome);
            }
            Ok(outcome @ RetonrRewriteOutcome::PolicyRefusal { .. }) => {
                // Verbatim refusal recorded; fall back to slow path without altering draft.
                retonr_outcome = Some(outcome);
            }
            Err(err) => {
                retonr_outcome = Some(RetonrRewriteOutcome::PolicyRefusal {
                    exit_code: -1,
                    code: "retonr_invocation_error".into(),
                    reason: err.to_string(),
                });
            }
        }
    }

    // 1. Write finished deliverable FIRST into sibling output/<job-id>/.
    layout
        .create_output_dir()
        .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;
    let mode = reqs.output_mode.unwrap_or(OutputMode::Compose);
    let deliverable_path = match mode {
        OutputMode::Compose => write_compose_deliverable(layout, reqs, profile, &final_body)?,
        OutputMode::Fill => write_fill_deliverable(layout, reqs, profile, &final_body)?,
        OutputMode::Both => {
            let _ = write_fill_deliverable(layout, reqs, profile, &final_body)?;
            write_compose_deliverable(layout, reqs, profile, &final_body)?
        }
    };

    let docx_path = if options.export_docx {
        try_export_docx(&deliverable_path)
    } else {
        None
    };

    let meta_path = write_deliverable_meta(layout, mode, &deliverable_path, profile)?;

    // 2. Write secondary study-guide.md (opens with Quick lessons) AFTER deliverable.
    let sources = read_source_records(&layout.sources_path())?;
    let study_guide_md = generate_study_guide(
        reqs,
        profile,
        &sources,
        &final_body,
        qa_report,
        options.fun_tone,
    );
    let quick_lessons_lint = lint_quick_lessons(&study_guide_md, profile, reqs);
    let study_guide_path = layout.study_guide_path();
    fs::write(&study_guide_path, &study_guide_md)?;

    // 3. Write concise operator handoff.md.
    let handoff_md = build_handoff_md(
        layout,
        reqs,
        profile,
        &deliverable_path,
        qa_report,
        retonr_outcome.as_ref(),
    );
    let handoff_path = layout.handoff_path();
    fs::write(&handoff_path, &handoff_md)?;

    // 4. Write receipt.json in work/<job-id>/.
    let ledger = read_ledger(&layout.ledger_path())?;
    let receipt_path = write_receipt(
        layout,
        &ledger,
        loops_executed,
        &[],
        qa_report,
        retonr_outcome.as_ref(),
    )?;

    Ok(DeliveryResult {
        deliverable_path,
        docx_path,
        study_guide_path,
        handoff_path,
        meta_path,
        receipt_path,
        retonr_inspect,
        retonr_lint,
        retonr_outcome,
        quick_lessons_lint,
    })
}

fn write_compose_deliverable(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    body: &str,
) -> Result<PathBuf, io::Error> {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "Name: {}", profile.display_name);
    if let Some(course) = profile.course.as_deref() {
        let _ = writeln!(out, "Course: {course}");
    }
    let _ = writeln!(out, "Date: {}", profile.resolved_date);
    let _ = writeln!(out);
    let trimmed_body = body.trim();
    if !trimmed_body.starts_with("# ") {
        let _ = writeln!(out, "# {}", reqs.title);
        let _ = writeln!(out);
    }
    out.push_str(trimmed_body);
    let _ = writeln!(out);
    let _ = writeln!(out);
    let _ = writeln!(out, "---");
    let _ = writeln!(
        out,
        "_Draft to consider. Review all claims, verify citations, edit in your own voice, and own the final work._"
    );

    let path = layout.output_dir().join("deliverable.md");
    fs::write(&path, out)?;
    Ok(path)
}

fn write_fill_deliverable(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    body: &str,
) -> Result<PathBuf, io::Error> {
    use std::fmt::Write as _;

    // Copy unmodified original brief source(s) to output/<job-id>/original.txt.
    let mut original_text = String::new();
    if let Ok(entries) = fs::read_dir(layout.brief_dir()) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for f in files {
            if let Ok(txt) = fs::read_to_string(&f) {
                original_text.push_str(&txt);
                original_text.push('\n');
            }
        }
    }
    fs::write(layout.output_dir().join("original.txt"), &original_text)?;

    // Structured answers.json keyed to task IDs.
    let mut answer_items = Vec::new();
    for task in &reqs.tasks {
        let snippet = extract_task_answer(body, &task.id)
            .unwrap_or_else(|| body.lines().take(3).collect::<Vec<_>>().join(" "));
        answer_items.push(JsonValue::Object(vec![
            ("task_id".into(), JsonValue::string(&task.id)),
            ("prompt".into(), JsonValue::string(&task.description)),
            ("proposed_answer".into(), JsonValue::string(snippet)),
        ]));
    }
    let answers_json = JsonValue::Object(vec![
        ("schema_version".into(), JsonValue::u64(1)),
        ("job_id".into(), JsonValue::string(layout.job_id())),
        ("name".into(), JsonValue::string(&profile.display_name)),
        ("date".into(), JsonValue::string(&profile.resolved_date)),
        ("answers".into(), JsonValue::Array(answer_items)),
    ]);
    fs::write(
        layout.output_dir().join("answers.json"),
        answers_json.to_pretty_string(),
    )?;

    // Human-readable filled-draft.md matching original structure + header.
    let mut filled = String::new();
    let _ = writeln!(filled, "Name: {}", profile.display_name);
    if let Some(course) = profile.course.as_deref() {
        let _ = writeln!(filled, "Course: {course}");
    }
    let _ = writeln!(filled, "Date: {}", profile.resolved_date);
    let _ = writeln!(filled);
    let _ = writeln!(filled, "# {} (Filled Draft)", reqs.title);
    let _ = writeln!(filled);
    filled.push_str(body.trim());
    let _ = writeln!(filled);
    let _ = writeln!(filled);
    let _ = writeln!(
        filled,
        "_Draft to consider. Verify every worked answer before copying onto your sheet._"
    );

    let path = layout.output_dir().join("filled-draft.md");
    fs::write(&path, filled)?;
    Ok(path)
}

fn extract_task_answer(body: &str, task_id: &str) -> Option<String> {
    let lines: Vec<&str> = body.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        if line.contains(task_id) {
            let chunk = lines[idx..lines.len().min(idx + 4)].join(" ");
            return Some(chunk.trim().to_owned());
        }
    }
    None
}

fn try_export_docx(markdown_path: &Path) -> Option<PathBuf> {
    let pandoc = find_in_path("pandoc")?;
    let docx_path = markdown_path.with_extension("docx");
    let status = Command::new(pandoc)
        .arg(markdown_path)
        .arg("-o")
        .arg(&docx_path)
        .status()
        .ok()?;
    if status.success() && docx_path.is_file() {
        Some(docx_path)
    } else {
        None
    }
}

fn write_deliverable_meta(
    layout: &JobLayout,
    mode: OutputMode,
    deliverable_path: &Path,
    profile: &ProfileBind,
) -> Result<PathBuf, io::Error> {
    let file_name = deliverable_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("deliverable.md");
    let meta = JsonValue::Object(vec![
        ("schema_version".into(), JsonValue::u64(1)),
        ("job_id".into(), JsonValue::string(layout.job_id())),
        ("output_mode".into(), JsonValue::string(mode.as_str())),
        ("deliverable_file".into(), JsonValue::string(file_name)),
        (
            "created_at_epoch_secs".into(),
            JsonValue::u64(now_epoch_secs()),
        ),
        (
            "level".into(),
            JsonValue::string(profile.effective_level().as_canonical()),
        ),
        ("locale".into(), JsonValue::string(&profile.locale)),
        (
            "draft_notice".into(),
            JsonValue::string("Draft to consider; review and own before submission."),
        ),
    ]);
    let path = layout.output_dir().join("deliverable-meta.json");
    fs::write(&path, meta.to_pretty_string())?;
    Ok(path)
}

fn build_handoff_md(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    deliverable_path: &Path,
    qa_report: Option<&QaReport>,
    retonr_outcome: Option<&RetonrRewriteOutcome>,
) -> String {
    use std::fmt::Write as _;

    let file_name = deliverable_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("deliverable.md");
    let words = qa_report.map_or(0, |q| q.word_count);

    let mut out = String::new();
    let _ = writeln!(out, "# Handoff: {}", reqs.title);
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Deliverable `{file_name}` is ready to review ({words} words, pitched to {} / {}).",
        profile.effective_level().as_canonical(),
        profile.locale
    );
    let _ = writeln!(
        out,
        "This is a draft to consider: read it, verify every cited source, edit it into your own words, and own the final piece."
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "## Main stance");
    let _ = writeln!(
        out,
        "The draft addresses '{}' directly by anchoring each requirement to your stored sources and engaging the key counterargument (matching Lesson 1 in `study-guide.md`).",
        reqs.title
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "## Open questions and checks");
    let open_qs: Vec<_> = reqs
        .open_gaps
        .iter()
        .filter(|g| g.answer.is_none())
        .collect();
    if open_qs.is_empty() {
        let _ = writeln!(out, "- No blocking intake gaps remain.");
    } else {
        for gap in open_qs {
            let _ = writeln!(
                out,
                "- {} ({}): {} -> Reply with: `homeworky answer {} --id {} --value \"...\"`",
                gap.id,
                gap.field,
                gap.question,
                layout.job_id(),
                gap.id
            );
        }
    }
    if let Some(qa) = qa_report {
        if !qa.claims_to_verify.is_empty() {
            let _ = writeln!(
                out,
                "- {} factual claims with numbers, dates, or quotes are listed in `work/{}/qa-report.json` for your quick verification.",
                qa.claims_to_verify.len(),
                layout.job_id()
            );
        }
        if !qa.unresolved_citations.is_empty() {
            let _ = writeln!(
                out,
                "- Unresolved citations to check: {}",
                qa.unresolved_citations.join(", ")
            );
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Voice pass");
    write_handoff_voice_and_next(&mut out, layout, retonr_outcome);
    out
}

fn write_handoff_voice_and_next(
    out: &mut String,
    layout: &JobLayout,
    retonr_outcome: Option<&RetonrRewriteOutcome>,
) {
    use std::fmt::Write as _;

    match retonr_outcome {
        Some(RetonrRewriteOutcome::Accepted { .. }) => {
            let _ = writeln!(
                out,
                "- `retonr` copy-edit pass accepted. {RETONR_LIMITS_QUOTE}"
            );
        }
        Some(RetonrRewriteOutcome::PolicyRefusal { code, reason, .. }) => {
            let _ = writeln!(
                out,
                "- `retonr` reported `{code}` (`{reason}`); fell back to slow path without altering the draft. {RETONR_LIMITS_QUOTE}"
            );
        }
        None => {
            let _ = writeln!(
                out,
                "- Slow path used (no `retonr` pass run). Review in your own words before submitting."
            );
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "## Optional next steps");
    let _ = writeln!(
        out,
        "- Want a tweak? Run `homeworky retune {} --feedback \"shorter intro, stronger counterargument\"`.",
        layout.job_id()
    );
    let _ = writeln!(
        out,
        "- Optional learning aids (never required): open `study-guide.md` for 2-minute / 15-minute Quick lessons, run `homeworky read {}` to listen locally, or run `homeworky quiz {}` for a 20+ question self-quiz.",
        layout.job_id(),
        layout.job_id()
    );
}

/// Configuration for running Stages 2..=9 end-to-end (or resuming an interrupted run).
pub struct PipelineRunOptions<'a> {
    /// Primary writer adapter and model identifier.
    pub writer: (&'a dyn RouteAdapter, String),
    /// Judge / QA adapter and model identifier (may be a distinct family).
    pub judge: (&'a dyn RouteAdapter, String),
    /// Number of candidate versions to draft in Stage 4 (`>= 1`).
    pub versions: usize,
    /// Maximum bounded research/refinement loops in Stage 6.
    pub max_loops: u64,
    /// Stage 9 voice & delivery options.
    pub voice: VoiceOptions,
    /// When `true`, skips stages whose durable artifacts already exist on disk.
    pub resume: bool,
}

/// Complete result of running Stages 2..=9 for a job.
#[derive(Clone, Debug)]
pub struct PipelineRunResult {
    /// Number of Stage 6 loops executed.
    pub loops_executed: u64,
    /// Final Stage 7 QA report.
    pub qa_report: QaReport,
    /// Final Stage 9 delivery summary.
    pub delivery: DeliveryResult,
    /// Stage names skipped during a `resume` run.
    pub resumed_skipped_stages: Vec<&'static str>,
}

/// Runs Stages 2..=9 end-to-end (or resumes cleanly from the first unfinished stage).
///
/// On a terminal route refusal (`DraftError::Refusal`), writes `receipt.json` with
/// `auto_rerouted: false` and stops cleanly without silently switching routes.
///
/// # Errors
///
/// Returns [`DraftError`] on refusal, route error, or I/O error.
pub fn run_full_pipeline(
    data_dir: &DataDir,
    layout: &JobLayout,
    options: &PipelineRunOptions<'_>,
) -> Result<PipelineRunResult, DraftError> {
    let reqs = Requirements::read_from_file(&layout.requirements_path())
        .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;
    let profile = ProfileBind::read_from_job(layout)
        .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;

    ensure_plan_written(data_dir, layout, &reqs)?;

    let mut skipped = Vec::new();
    let (writer_adapter, ref writer_model) = options.writer;
    let (judge_adapter, ref judge_model) = options.judge;

    // Stage 2: Research
    if options.resume && layout.sources_path().is_file() {
        skipped.push("research");
    } else if let Err(err) = run_research_stage(
        layout,
        &reqs,
        &profile,
        &ResearchRequest {
            readings: Vec::new(),
            transcripts: Vec::new(),
            nemalo_queries: Vec::new(),
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![(writer_adapter, writer_model.clone())],
        },
    ) {
        return Err(handle_stage_error(
            layout,
            DraftError::Io(io::Error::other(err.to_string())),
        ));
    }

    // Stage 3: Outline
    if options.resume && layout.outline_path().is_file() && layout.outline_check_path().is_file() {
        skipped.push("outline");
    } else if let Err(err) =
        run_outline_stage(layout, &reqs, &profile, writer_adapter, writer_model, &[])
    {
        return Err(handle_stage_error(layout, err));
    }

    // Stage 4: Build
    let full_draft_path = layout.draft_dir().join("full-draft.md");
    if options.resume && full_draft_path.is_file() {
        skipped.push("build");
    } else {
        let writers: Vec<WriterRoute<'_>> = (1..=options.versions.max(1))
            .map(|n| WriterRoute {
                version_label: format!("v{n}"),
                adapter: writer_adapter,
                model: writer_model.clone(),
            })
            .collect();
        if let Err(err) = run_build_stage(
            layout,
            &reqs,
            &profile,
            &writers,
            Some((judge_adapter, judge_model.as_str())),
        ) {
            return Err(handle_stage_error(layout, err));
        }
    }

    // Stage 5: Refine
    let refine = match run_refine_stage(layout, &reqs, &profile, writer_adapter, writer_model) {
        Ok(r) => r,
        Err(err) => return Err(handle_stage_error(layout, err)),
    };

    // Stage 6: Loop
    let loop_res = match run_loop_stage(
        layout,
        &reqs,
        &profile,
        writer_adapter,
        writer_model,
        &refine.gaps,
        options.max_loops,
    ) {
        Ok(r) => r,
        Err(err) => return Err(handle_stage_error(layout, err)),
    };

    // Stage 7: QA
    let qa_report = match run_qa_stage(layout, &reqs, &profile, judge_adapter, judge_model, true) {
        Ok(r) => r,
        Err(err) => return Err(handle_stage_error(layout, err)),
    };

    // Stage 8: Polish (guarded by deterministic diff guard)
    if let Err(err) = run_polish_stage(layout, &profile, writer_adapter, writer_model) {
        return Err(handle_stage_error(layout, err));
    }

    // Stage 9: Voice + Deliver (deliverable FIRST, then study-guide.md + handoff.md)
    let delivery = run_voice_and_deliver(
        layout,
        &reqs,
        &profile,
        Some(&qa_report),
        loop_res.loops_executed,
        &options.voice,
    )?;

    Ok(PipelineRunResult {
        loops_executed: loop_res.loops_executed,
        qa_report,
        delivery,
        resumed_skipped_stages: skipped,
    })
}

fn ensure_plan_written(
    data_dir: &DataDir,
    layout: &JobLayout,
    reqs: &Requirements,
) -> Result<(), DraftError> {
    if !layout.plan_path().is_file() {
        let config = Config::load_or_default(data_dir)
            .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;
        let ledger = read_ledger(&layout.ledger_path())?;
        let env = SystemProbeEnv;
        let inv = detect_routes(&env, &config, None, std::time::Duration::from_secs(1));
        let input = PlanInput::from_job(reqs, &inv, config, ledger, now_epoch_secs());
        let plan = compute_plan(&input);
        let _ = plan.write_to_file(&layout.plan_path());
    }
    Ok(())
}

fn handle_stage_error(layout: &JobLayout, err: DraftError) -> DraftError {
    if matches!(err, DraftError::Refusal { .. })
        && let Ok(ledger) = read_ledger(&layout.ledger_path())
    {
        let _ = write_receipt(layout, &ledger, 0, &[], None, None);
    }
    err
}

/// Minimal set of stages affected by a one-line `homeworky retune` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetuneScope {
    /// Only regenerate `study-guide.md` and `handoff.md`; leave deliverable untouched.
    StudyGuideOnly,
    /// Rerun Stages 7, 8, and 9 (QA, Polish, Voice/Deliver).
    PolishAndVoice,
    /// Rerun Stages 5, 6, 7, 8, and 9 (Refine, Loop, QA, Polish, Voice/Deliver).
    DraftAndQa,
}

impl RetuneScope {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StudyGuideOnly => "study-guide-only",
            Self::PolishAndVoice => "polish-and-voice",
            Self::DraftAndQa => "draft-and-qa",
        }
    }

    /// Deterministically maps one-line feedback to the minimal affected stages.
    #[must_use]
    pub fn classify(feedback: &str) -> Self {
        let lower = feedback.to_ascii_lowercase();
        if lower.contains("study guide")
            || lower.contains("quick lessons")
            || lower.contains("quick lesson")
            || lower.contains("quiz")
            || lower.contains("fun mode")
            || lower.contains("plain tone")
            || lower.contains("hype tone")
            || lower.contains("unhinged")
        {
            Self::StudyGuideOnly
        } else if lower.contains("shorter")
            || lower.contains("tighter")
            || lower.contains("concise")
            || lower.contains("polish")
            || lower.contains("wording")
            || lower.contains("clarity")
            || lower.contains("formal")
            || lower.contains("casual")
        {
            Self::PolishAndVoice
        } else {
            Self::DraftAndQa
        }
    }
}

/// Result of `homeworky retune`.
#[derive(Clone, Debug)]
pub struct RetuneResult {
    /// Determined minimal scope.
    pub scope: RetuneScope,
    /// Stage names actually rerun.
    pub rerun_stages: Vec<&'static str>,
    /// Archive folder under `work/<job-id>/versions/retune-NN/` preserving prior artifacts.
    pub archive_dir: PathBuf,
    /// Updated study guide path.
    pub study_guide_path: PathBuf,
    /// Updated handoff path.
    pub handoff_path: PathBuf,
}

/// Reruns only the stages affected by one-line user feedback, archiving earlier drafts,
/// guides, and handoffs under `work/<job-id>/versions/retune-NN/` and appending `retune.jsonl`.
///
/// # Errors
///
/// Returns [`DraftError`] on route failure or I/O error.
pub fn run_retune(
    layout: &JobLayout,
    feedback: &str,
    writer: Option<(&dyn RouteAdapter, &str)>,
    judge: Option<(&dyn RouteAdapter, &str)>,
    voice_options: &VoiceOptions,
) -> Result<RetuneResult, DraftError> {
    let reqs = Requirements::read_from_file(&layout.requirements_path())
        .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;
    let profile = ProfileBind::read_from_job(layout)
        .map_err(|e| DraftError::Io(io::Error::other(e.to_string())))?;

    let scope = RetuneScope::classify(feedback);
    let archive_dir = archive_previous_outputs(layout)?;

    // Record user feedback note so downstream stages can inspect it.
    let feedback_note = layout.notes_dir().join("retune-feedback.md");
    fs::create_dir_all(layout.notes_dir())?;
    let mut existing_notes = fs::read_to_string(&feedback_note).unwrap_or_default();
    existing_notes.push_str("- ");
    existing_notes.push_str(feedback.trim());
    existing_notes.push('\n');
    fs::write(&feedback_note, existing_notes)?;

    let mut rerun_stages = Vec::new();
    match scope {
        RetuneScope::StudyGuideOnly => {
            // Leave primary deliverable untouched; regenerate study-guide.md + handoff.md only.
            let sources = read_source_records(&layout.sources_path())?;
            let draft_text = fs::read_to_string(layout.draft_dir().join("full-draft.md"))
                .or_else(|_| fs::read_to_string(layout.output_dir().join("deliverable.md")))
                .unwrap_or_default();
            let guide = generate_study_guide(
                &reqs,
                &profile,
                &sources,
                &draft_text,
                None,
                voice_options.fun_tone,
            );
            fs::write(layout.study_guide_path(), guide)?;
            let deliverable_path = if layout.output_dir().join("filled-draft.md").is_file() {
                layout.output_dir().join("filled-draft.md")
            } else {
                layout.output_dir().join("deliverable.md")
            };
            let handoff = build_handoff_md(layout, &reqs, &profile, &deliverable_path, None, None);
            fs::write(layout.handoff_path(), handoff)?;
            rerun_stages.push("study-guide");
            rerun_stages.push("handoff");
        }
        RetuneScope::PolishAndVoice => {
            let qa = if let Some((j_adapter, j_model)) = judge {
                rerun_stages.push("qa");
                Some(run_qa_stage(
                    layout, &reqs, &profile, j_adapter, j_model, true,
                )?)
            } else {
                None
            };
            if let Some((w_adapter, w_model)) = writer {
                rerun_stages.push("polish");
                let _ = run_polish_stage(layout, &profile, w_adapter, w_model)?;
            }
            rerun_stages.push("voice");
            let _ = run_voice_and_deliver(layout, &reqs, &profile, qa.as_ref(), 0, voice_options)?;
        }
        RetuneScope::DraftAndQa => {
            let (w_adapter, w_model) = writer.ok_or_else(|| {
                DraftError::Io(io::Error::other(
                    "retune affecting draft content requires a configured writer route",
                ))
            })?;
            let (j_adapter, j_model) = judge.unwrap_or((w_adapter, w_model));
            rerun_stages.push("refine");
            let refine = run_refine_stage(layout, &reqs, &profile, w_adapter, w_model)?;
            rerun_stages.push("loop");
            let loop_res =
                run_loop_stage(layout, &reqs, &profile, w_adapter, w_model, &refine.gaps, 1)?;
            rerun_stages.push("qa");
            let qa = run_qa_stage(layout, &reqs, &profile, j_adapter, j_model, true)?;
            rerun_stages.push("polish");
            let _ = run_polish_stage(layout, &profile, w_adapter, w_model)?;
            rerun_stages.push("voice");
            let _ = run_voice_and_deliver(
                layout,
                &reqs,
                &profile,
                Some(&qa),
                loop_res.loops_executed,
                voice_options,
            )?;
        }
    }

    append_retune_log(layout, feedback, scope, &rerun_stages, &archive_dir)?;

    Ok(RetuneResult {
        scope,
        rerun_stages,
        archive_dir,
        study_guide_path: layout.study_guide_path(),
        handoff_path: layout.handoff_path(),
    })
}

fn archive_previous_outputs(layout: &JobLayout) -> Result<PathBuf, io::Error> {
    fs::create_dir_all(layout.versions_dir())?;
    let mut seq = 1usize;
    loop {
        let candidate = layout.versions_dir().join(format!("retune-{seq:02}"));
        if !candidate.exists() {
            fs::create_dir_all(&candidate)?;
            for (src, name) in [
                (layout.draft_dir().join("full-draft.md"), "full-draft.md"),
                (layout.output_dir().join("deliverable.md"), "deliverable.md"),
                (
                    layout.output_dir().join("filled-draft.md"),
                    "filled-draft.md",
                ),
                (layout.study_guide_path(), "study-guide.md"),
                (layout.handoff_path(), "handoff.md"),
            ] {
                if src.is_file() {
                    fs::copy(&src, candidate.join(name))?;
                }
            }
            return Ok(candidate);
        }
        seq += 1;
    }
}

fn append_retune_log(
    layout: &JobLayout,
    feedback: &str,
    scope: RetuneScope,
    stages: &[&str],
    archive_dir: &Path,
) -> Result<(), io::Error> {
    use std::io::Write as _;

    let entry = JsonValue::Object(vec![
        (
            "timestamp_epoch_secs".into(),
            JsonValue::u64(now_epoch_secs()),
        ),
        ("feedback".into(), JsonValue::string(feedback.trim())),
        ("scope".into(), JsonValue::string(scope.as_str())),
        (
            "rerun_stages".into(),
            JsonValue::Array(stages.iter().map(|s| JsonValue::string(*s)).collect()),
        ),
        (
            "archive_dir".into(),
            JsonValue::string(archive_dir.to_string_lossy().into_owned()),
        ),
    ]);
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(layout.retune_path())?;
    writeln!(file, "{}", entry.to_compact_string())
}
