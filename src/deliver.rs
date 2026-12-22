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

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::drafting::{
    DraftError, WriterRoute, contains_whole_task_id, run_build_stage, run_outline_stage,
};
use crate::fun::FunTone;
use crate::helpers::count_words;
use crate::json::JsonValue;
use crate::paths::{DataDir, JobLayout, write_atomic};
use crate::planner::{CallOutcome, PlanInput, compute_plan, read_ledger, read_workspace_ledger};
use crate::profile::ProfileBind;
use crate::qa::{
    GapItem, QaReport, read_checked_draft_digest, run_loop_stage, run_polish_stage, run_qa_stage,
    run_refine_stage, write_receipt_with_provenance,
};
use crate::retention::{Config, now_epoch_secs};
use crate::retonr::{
    RETONR_LIMITS_QUOTE, RetonrAdapter, RetonrInspectReport, RetonrLintReport, RetonrRewriteOutcome,
};
use crate::routes::{RouteAdapter, SystemProbeEnv, detect_routes, find_in_path, strip_api_key_env};
use crate::schema::{OutputMode, Requirements};
use crate::sources::{ResearchRequest, SourceError, read_source_records, run_research_stage};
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

/// Provenance binding a delivered artifact to the QA-checked revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryProvenance {
    /// SHA-256 digest (`sha256:<hex>`) of `work/<job-id>/draft/qa-checked-draft.md` when Stage 7 QA ran.
    pub checked_draft_digest: Option<String>,
    /// SHA-256 digest (`sha256:<hex>`) of `work/<job-id>/draft/full-draft.md` entering Stage 9.
    pub post_polish_digest: String,
    /// SHA-256 digest (`sha256:<hex>`) of the final prose body after any Stage 9 voice rewrite.
    pub delivered_body_digest: String,
    /// SHA-256 digest (`sha256:<hex>`) of the delivered file written under `output/<job-id>/`.
    pub deliverable_file_digest: String,
    /// Stage 8 polish disposition (`unchanged`, `non_material_edit`, `verified_polish`,
    /// `rejected_preserved_qa_draft`, `unverified_post_qa_edit`, or `not_run`).
    pub polish_status: String,
    /// `true` when optional Stage 9 `retonr rewrite` modified prose after QA.
    pub voice_pass_modified: bool,
    /// `true` when QA ran and the delivered body matches either the QA-checked draft verbatim or
    /// a deterministically verified claim/citation-preserving Stage 8 polish without post-QA edits.
    pub qa_bound_to_delivered: bool,
}

impl DeliveryProvenance {
    /// Serializes delivery provenance into JSON for `receipt.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let checked = self
            .checked_draft_digest
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("checked_draft_digest".into(), checked),
            (
                "post_polish_digest".into(),
                JsonValue::string(&self.post_polish_digest),
            ),
            (
                "delivered_body_digest".into(),
                JsonValue::string(&self.delivered_body_digest),
            ),
            (
                "deliverable_file_digest".into(),
                JsonValue::string(&self.deliverable_file_digest),
            ),
            (
                "polish_status".into(),
                JsonValue::string(&self.polish_status),
            ),
            (
                "voice_pass_modified".into(),
                JsonValue::Bool(self.voice_pass_modified),
            ),
            (
                "qa_bound_to_delivered".into(),
                JsonValue::Bool(self.qa_bound_to_delivered),
            ),
        ])
    }

    fn build(
        layout: &JobLayout,
        pre_voice_body: &str,
        final_body: &str,
        deliverable_path: &Path,
        qa_report: Option<&QaReport>,
        retonr_outcome: Option<&RetonrRewriteOutcome>,
    ) -> Self {
        let sha = |bytes: &[u8]| format!("sha256:{}", crate::passages::sha256_hex(bytes));
        let checked_draft_digest = if qa_report.is_some() {
            read_checked_draft_digest(layout)
        } else {
            None
        };
        let post_polish_digest = sha(pre_voice_body.as_bytes());
        let delivered_body_digest = sha(final_body.as_bytes());
        let deliverable_file_digest =
            fs::read(deliverable_path).map_or_else(|_| delivered_body_digest.clone(), |b| sha(&b));
        let voice_pass_modified =
            matches!(retonr_outcome, Some(RetonrRewriteOutcome::Accepted { .. }))
                && pre_voice_body != final_body;

        let polish_json = fs::read_to_string(layout.notes_dir().join("polish-report.json"))
            .ok()
            .and_then(|raw| crate::json::parse(&raw).ok());
        let recorded_edit_kind = polish_json
            .as_ref()
            .and_then(|v| v.get_str("edit_kind"))
            .map(str::to_owned);
        let recorded_after = polish_json
            .as_ref()
            .and_then(|v| v.get_str("after_digest"))
            .map(str::to_owned);

        let mut polish_status = recorded_edit_kind.unwrap_or_else(|| "not_run".to_owned());
        if let Some(ref checked) = checked_draft_digest {
            let matches_checked = *checked == post_polish_digest;
            let matches_recorded_polish =
                recorded_after.as_deref() == Some(post_polish_digest.as_str());
            if !matches_checked && !matches_recorded_polish {
                "unverified_post_qa_edit".clone_into(&mut polish_status);
            }
        }

        let qa_bound_to_delivered = checked_draft_digest.as_ref().is_some_and(|checked| {
            !voice_pass_modified
                && post_polish_digest == delivered_body_digest
                && polish_status != "unverified_post_qa_edit"
                && (*checked == delivered_body_digest
                    || matches!(
                        polish_status.as_str(),
                        "unchanged"
                            | "non_material_edit"
                            | "verified_polish"
                            | "rejected_preserved_qa_draft"
                    ))
        });

        Self {
            checked_draft_digest,
            post_polish_digest,
            delivered_body_digest,
            deliverable_file_digest,
            polish_status,
            voice_pass_modified,
            qa_bound_to_delivered,
        }
    }
}

fn short_digest(digest: &str) -> String {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    format!("sha256:{}", &hex[..hex.len().min(12)])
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
    run_voice_and_deliver_with_gaps(
        layout,
        reqs,
        profile,
        qa_report,
        loops_executed,
        &[],
        options,
    )
}

fn run_optional_retonr(
    layout: &JobLayout,
    staged_path: &Path,
    retonr_bin: Option<&Path>,
    final_body: &mut String,
) -> (
    Option<RetonrInspectReport>,
    Option<RetonrLintReport>,
    Option<RetonrRewriteOutcome>,
) {
    let Some(bin) = retonr_bin else {
        return (None, None, None);
    };
    let adapter = RetonrAdapter::new(bin);
    let inspect = adapter.inspect(staged_path).ok();
    let lint = adapter.lint(staged_path).ok();
    let rewritten_path = layout.staging_dir().join("draft.retonr.md");
    let outcome = match adapter.rewrite(staged_path, &rewritten_path) {
        Ok(outcome @ RetonrRewriteOutcome::Accepted { .. }) => {
            if let Ok(rewritten) = fs::read_to_string(&rewritten_path)
                && !rewritten.trim().is_empty()
            {
                *final_body = rewritten;
            }
            Some(outcome)
        }
        Ok(outcome @ RetonrRewriteOutcome::PolicyRefusal { .. }) => Some(outcome),
        Err(err) => Some(RetonrRewriteOutcome::PolicyRefusal {
            exit_code: -1,
            code: "retonr_invocation_error".into(),
            reason: sanitize_error_preview(&err.to_string(), 240),
        }),
    };
    (inspect, lint, outcome)
}

/// Runs Stage 9 (`Voice` + delivery) while recording any unresolved `remaining_gaps` in `receipt.json`.
///
/// # Errors
///
/// Returns [`DraftError`] on missing draft or filesystem I/O failure.
pub fn run_voice_and_deliver_with_gaps(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    qa_report: Option<&QaReport>,
    loops_executed: u64,
    remaining_gaps: &[GapItem],
    options: &VoiceOptions,
) -> Result<DeliveryResult, DraftError> {
    let draft_path = layout.draft_dir().join("full-draft.md");
    let polished = fs::read_to_string(&draft_path)?;
    fs::create_dir_all(layout.staging_dir())?;
    let staged_path = layout.staging_dir().join("draft.md");
    write_atomic(&staged_path, polished.as_bytes())?;

    let pre_voice_body = polished.clone();
    let mut final_body = polished;
    let (retonr_inspect, retonr_lint, retonr_outcome) = run_optional_retonr(
        layout,
        &staged_path,
        options.retonr_binary.as_deref(),
        &mut final_body,
    );

    // 1. Write finished deliverable FIRST into sibling output/<job-id>/.
    layout.create_output_dir().map_err(DraftError::Path)?;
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

    let provenance = DeliveryProvenance::build(
        layout,
        &pre_voice_body,
        &final_body,
        &deliverable_path,
        qa_report,
        retonr_outcome.as_ref(),
    );

    let meta_path =
        write_deliverable_meta(layout, mode, &deliverable_path, profile, Some(&provenance))?;

    // 2. Write secondary study-guide.md (opens with Quick lessons) AFTER deliverable,
    //    plus optional publication bibliography exports (references.bib / references.csl.json).
    let sources = read_source_records(&layout.sources_path())?;
    let _ = crate::citations::write_citation_exports(layout.output_dir(), &sources)?;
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
    write_atomic(&study_guide_path, study_guide_md.as_bytes())?;

    // 3. Write concise operator handoff.md bound to actual QA & revision provenance.
    let handoff_md = build_handoff_md(
        layout,
        reqs,
        profile,
        &deliverable_path,
        &final_body,
        &sources,
        qa_report,
        retonr_outcome.as_ref(),
        Some(&provenance),
    );
    let handoff_path = layout.handoff_path();
    write_atomic(&handoff_path, handoff_md.as_bytes())?;

    // 4. Write receipt.json in work/<job-id>/.
    let ledger = read_ledger(&layout.ledger_path())?;
    let prov_json = provenance.to_json();
    let receipt_path = write_receipt_with_provenance(
        layout,
        &ledger,
        loops_executed,
        remaining_gaps,
        qa_report,
        retonr_outcome.as_ref(),
        Some(&prov_json),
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

/// Deterministically cleans common local-LLM formatting artifacts from the final deliverable
/// body without altering facts, quotes, or citations:
/// - Strips internal `[T<n>]` / `[R<n>]` / `[T1, T2]` outline tags from Markdown headings.
/// - Strips the same tags when they prefix a body line (`[T1] Answer text`).
/// - Drops multilingual placeholder header-slot sections (`Name: [Your Name]`, `작성자: [학생 이름]`).
/// - Unwraps ```` ```markdown ```` / ```` ```md ```` fences wrapped around native Markdown tables.
/// - Removes duplicate leading `## <Title>` matching `# <Title>` and duplicate `**Heading**` lines,
///   including a bold repeat that still carries an outline tag.
/// - Strips accidentally generated bibliography bullets naming internal `Research synthesis (...)`.
#[must_use]
pub fn sanitize_deliverable_markdown(body: &str, title: &str) -> String {
    let unwrapped = unwrap_markdown_table_fences(body);
    let mut out_lines: Vec<String> = Vec::new();
    let mut skipping_header_slot = false;
    let mut last_heading: Option<String> = None;
    let clean_title = crate::drafting::clean_display_heading(title);

    for raw_line in unwrapped.lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let hashes = trimmed.chars().take_while(|&c| c == '#').count();
            let heading_raw = rest.trim_start_matches('#').trim();
            if crate::drafting::is_header_slot_section(heading_raw) {
                skipping_header_slot = true;
                last_heading = None;
                continue;
            }
            skipping_header_slot = false;
            let cleaned_h = crate::drafting::clean_display_heading(heading_raw);
            if hashes <= 2
                && out_lines.iter().all(|l| l.trim().is_empty())
                && cleaned_h.eq_ignore_ascii_case(&clean_title)
            {
                last_heading = Some(cleaned_h);
                continue;
            }
            let prefix = "#".repeat(hashes);
            out_lines.push(format!("{prefix} {cleaned_h}"));
            last_heading = Some(cleaned_h);
            continue;
        }
        if skipping_header_slot {
            continue;
        }
        if trimmed.contains("Research synthesis (") {
            continue;
        }
        if let Some(ref lh) = last_heading
            && !trimmed.is_empty()
        {
            let bold_inner = trimmed
                .strip_prefix("**")
                .and_then(|s| s.strip_suffix("**"))
                .map(str::trim);
            if bold_inner
                .is_some_and(|b| crate::drafting::clean_display_heading(b).eq_ignore_ascii_case(lh))
            {
                last_heading = None;
                continue;
            }
            last_heading = None;
        }
        let body_line = crate::drafting::strip_line_leading_outline_tag(raw_line);
        if body_line.trim().is_empty() && !raw_line.trim().is_empty() {
            continue;
        }
        out_lines.push(body_line);
    }

    // If stripping `Research synthesis (...)` left an empty trailing bibliography heading, drop it.
    while let Some(last) = out_lines.last() {
        let t = last.trim();
        if t.is_empty() {
            out_lines.pop();
            continue;
        }
        let lower = t.trim_start_matches('#').trim().to_ascii_lowercase();
        if t.starts_with('#')
            && matches!(
                lower.as_str(),
                "quellenverzeichnis" | "references" | "bibliography" | "sources"
            )
        {
            out_lines.pop();
            continue;
        }
        break;
    }

    out_lines.join("\n").trim().to_owned()
}

fn unwrap_markdown_table_fences(input: &str) -> String {
    let lines: Vec<&str> = input.lines().collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim().to_ascii_lowercase();
        if t == "```markdown" || t == "```md" {
            let mut end = None;
            let mut has_table_row = false;
            for (j, line) in lines.iter().enumerate().skip(i + 1) {
                let lt = line.trim();
                if lt == "```" {
                    end = Some(j);
                    break;
                }
                if lt.starts_with('|') && lt.ends_with('|') {
                    has_table_row = true;
                }
            }
            if let Some(close_idx) = end
                && has_table_row
            {
                out.extend_from_slice(&lines[i + 1..close_idx]);
                i = close_idx + 1;
                continue;
            }
        }
        out.push(lines[i]);
        i += 1;
    }
    out.join("\n")
}

fn write_compose_deliverable(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    body: &str,
) -> Result<PathBuf, io::Error> {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "Name: {}",
        crate::profile::sanitize_header_field(&profile.display_name)
    );
    if let Some(course) = profile.course.as_deref() {
        let clean_course = crate::profile::sanitize_header_field(course);
        if !clean_course.is_empty() {
            let _ = writeln!(out, "Course: {clean_course}");
        }
    }
    let _ = writeln!(
        out,
        "Date: {}",
        crate::profile::sanitize_header_field(&profile.resolved_date)
    );
    let _ = writeln!(out);
    let trimmed_body = sanitize_deliverable_markdown(body, &reqs.title);
    if !trimmed_body.starts_with("# ") {
        let _ = writeln!(out, "# {}", reqs.title);
        let _ = writeln!(out);
    }
    out.push_str(&trimmed_body);
    let _ = writeln!(out);
    let _ = writeln!(out);
    let _ = writeln!(out, "---");
    let _ = writeln!(
        out,
        "_Draft to consider. Review all claims, verify citations, edit in your own voice, and own the final work._"
    );

    let path = layout.output_dir().join("deliverable.md");
    write_atomic(&path, out.as_bytes())?;
    Ok(path)
}

fn write_fill_deliverable(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    body: &str,
) -> Result<PathBuf, io::Error> {
    use std::fmt::Write as _;

    // Copy ONLY unmodified user text sources (`source-*.txt`, regular non-symlink files)
    // to `output/<job-id>/original.txt`, never leaking internal `sources-manifest.json`.
    let mut original_text = String::new();
    if let Ok(entries) = fs::read_dir(layout.brief_dir()) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                let name_ok = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with("source-")
                        && Path::new(n)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
                });
                let safe_regular = fs::symlink_metadata(p)
                    .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file());
                name_ok && safe_regular
            })
            .collect();
        files.sort();
        for f in files {
            if let Ok(txt) = fs::read_to_string(&f) {
                original_text.push_str(&txt);
                original_text.push('\n');
            }
        }
    }
    write_atomic(
        &layout.output_dir().join("original.txt"),
        original_text.as_bytes(),
    )?;

    // Structured answers.json keyed to task IDs (after deterministic formatting cleanup).
    let sanitized_fill = sanitize_deliverable_markdown(body, &reqs.title);
    let parsed_sections = parse_markdown_h2_sections(&sanitized_fill);
    let mut answer_items = Vec::new();
    for (task_idx, task) in reqs.tasks.iter().enumerate() {
        let snippet = extract_task_answer_for_task(
            &sanitized_fill,
            &parsed_sections,
            task,
            task_idx,
            reqs.tasks.len(),
        );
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
    write_atomic(
        &layout.output_dir().join("answers.json"),
        answers_json.to_pretty_string().as_bytes(),
    )?;

    // Human-readable filled-draft.md matching original structure + header.
    let mut filled = String::new();
    let _ = writeln!(
        filled,
        "Name: {}",
        crate::profile::sanitize_header_field(&profile.display_name)
    );
    if let Some(course) = profile.course.as_deref() {
        let clean_course = crate::profile::sanitize_header_field(course);
        if !clean_course.is_empty() {
            let _ = writeln!(filled, "Course: {clean_course}");
        }
    }
    let _ = writeln!(
        filled,
        "Date: {}",
        crate::profile::sanitize_header_field(&profile.resolved_date)
    );
    let _ = writeln!(filled);
    let _ = writeln!(filled, "# {} (Filled Draft)", reqs.title);
    let _ = writeln!(filled);
    let clean_body = strip_leading_h1_title(&sanitized_fill);
    filled.push_str(&clean_body);
    let _ = writeln!(filled);
    let _ = writeln!(filled);
    let _ = writeln!(
        filled,
        "_Draft to consider. Verify every worked answer before copying onto your sheet._"
    );

    let path = layout.output_dir().join("filled-draft.md");
    write_atomic(&path, filled.as_bytes())?;
    Ok(path)
}

fn strip_leading_h1_title(body: &str) -> String {
    let trimmed = body.trim();
    let mut lines = trimmed.lines();
    if let Some(first) = lines.next()
        && first.trim().starts_with("# ")
    {
        return lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    }
    trimmed.to_owned()
}

fn parse_markdown_h2_sections(body: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |sections: &mut Vec<(String, String)>,
                 heading: &mut Option<String>,
                 lines: &mut Vec<String>| {
        if let Some(h) = heading.take() {
            let clean = compact_answer_lines(lines);
            sections.push((h, clean));
            lines.clear();
        }
    };

    for raw in body.lines() {
        let trimmed = raw.trim();
        if let Some(h) = trimmed.strip_prefix("## ") {
            flush(&mut sections, &mut current_heading, &mut current_lines);
            current_heading = Some(h.trim().to_owned());
        } else if current_heading.is_some() {
            current_lines.push(trimmed.to_owned());
        }
    }
    flush(&mut sections, &mut current_heading, &mut current_lines);
    sections
}

fn compact_answer_lines(lines: &[String]) -> String {
    let joined = lines
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|l| !l.is_empty() && !is_rule_only(l))
        .collect::<Vec<_>>()
        .join(" | ");
    bound_chars(&joined, 600)
}

fn is_rule_only(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 3
        && trimmed
            .bytes()
            .all(|b| matches!(b, b'-' | b'*' | b'_' | b'='))
}

fn bound_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let prefix: String = text.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{}...", prefix.trim_end())
    }
}

fn task_match_keywords(description: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "that",
        "this",
        "from",
        "into",
        "your",
        "each",
        "item",
        "write",
        "answer",
        "show",
        "work",
        "using",
        "what",
        "which",
        "following",
    ];
    let first_line = description.lines().next().unwrap_or(description);
    first_line
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .collect()
}

fn extract_task_answer_for_task(
    body: &str,
    sections: &[(String, String)],
    task: &crate::schema::RequirementTask,
    task_idx: usize,
    total_tasks: usize,
) -> String {
    // 1. Direct section heading match by explicit task ID (`## ... [T1]`).
    if let Some((_, content)) = sections
        .iter()
        .find(|(h, c)| !c.is_empty() && contains_whole_task_id(h, &task.id))
    {
        return content.clone();
    }

    // 2. Section heading keyword overlap against the task's prompt line (preferred over
    //    a summary `## Conclusion` section whose body mentions multiple task IDs together).
    if !sections.is_empty() {
        let keywords = task_match_keywords(&task.description);
        let first_label = task
            .description
            .lines()
            .next()
            .and_then(|l| l.split_once(':'))
            .map(|(head, _)| head.trim().to_lowercase());
        let mut best: Option<(usize, usize)> = None;
        for (idx, (heading, content)) in sections.iter().enumerate() {
            if content.is_empty() {
                continue;
            }
            let h_lower = heading.to_lowercase();
            let mut score = keywords
                .iter()
                .filter(|kw| h_lower.contains(kw.as_str()))
                .count();
            if let Some(ref lbl) = first_label
                && lbl.chars().count() >= 3
                && (h_lower.contains(lbl.as_str()) || lbl.contains(h_lower.as_str()))
            {
                score += 4;
            }
            if score > 0 && best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((idx, score));
            }
        }
        if let Some((best_idx, _)) = best {
            return sections[best_idx].1.clone();
        }

        // 3. Dedicated section body match when this task ID appears in a section body.
        if let Some((_, content)) = sections
            .iter()
            .find(|(_, c)| !c.is_empty() && contains_whole_task_id(c, &task.id))
        {
            return content.clone();
        }

        // 4. 1-to-1 section order correspondence when section count matches task count.
        if sections.len() == total_tasks
            && let Some((_, content)) = sections.get(task_idx)
            && !content.is_empty()
        {
            return content.clone();
        }
    }

    // 5. Direct line match by explicit task ID when no `## ` sections matched.
    if let Some(snippet) = extract_task_answer_by_id(body, &task.id) {
        return snippet;
    }

    // 5. Numbered item prefix match (`1. `, `1) `, `**1.`).
    if let Some(snippet) = extract_numbered_line_answer(body, task.number) {
        return snippet;
    }

    // 6. Clean substantive fallback (never returns bare horizontal rules `---`).
    let clean_lines: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !is_rule_only(l))
        .take(3)
        .map(str::to_owned)
        .collect();
    compact_answer_lines(&clean_lines)
}

fn extract_task_answer_by_id(body: &str, task_id: &str) -> Option<String> {
    let lines: Vec<&str> = body.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        if contains_whole_task_id(line, task_id) {
            let chunk: Vec<String> = lines[idx..lines.len().min(idx + 5)]
                .iter()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty() && !is_rule_only(l))
                .collect();
            let joined = compact_answer_lines(&chunk);
            if !joined.is_empty() {
                return Some(joined);
            }
        }
    }
    None
}

fn extract_numbered_line_answer(body: &str, number: u64) -> Option<String> {
    let prefixes = [
        format!("{number}. "),
        format!("{number}) "),
        format!("**{number}."),
        format!("**{number})"),
    ];
    let lines: Vec<&str> = body.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if prefixes.iter().any(|p| trimmed.starts_with(p)) {
            let chunk: Vec<String> = lines[idx..lines.len().min(idx + 4)]
                .iter()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty() && !is_rule_only(l))
                .collect();
            let joined = compact_answer_lines(&chunk);
            if !joined.is_empty() {
                return Some(joined);
            }
        }
    }
    None
}

fn try_export_docx(markdown_path: &Path) -> Option<PathBuf> {
    let pandoc = find_in_path("pandoc")?;
    let docx_path = markdown_path.with_extension("docx");
    let mut out_arg = OsString::from("--output=");
    out_arg.push(&docx_path);

    let mut cmd = Command::new(pandoc);
    strip_api_key_env(&mut cmd);
    let out = cmd
        .args(["--sandbox", "--from=markdown-raw_html"])
        .arg(&out_arg)
        .arg("--")
        .arg(markdown_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if out.status.success() && docx_path.is_file() {
        Some(docx_path)
    } else {
        None
    }
}

fn sanitize_error_preview(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn write_deliverable_meta(
    layout: &JobLayout,
    mode: OutputMode,
    deliverable_path: &Path,
    profile: &ProfileBind,
    provenance: Option<&DeliveryProvenance>,
) -> Result<PathBuf, io::Error> {
    let file_name = deliverable_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("deliverable.md");
    let level_res = profile.level_resolution();
    let mut fields = vec![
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
            JsonValue::string(level_res.effective.as_canonical()),
        ),
        (
            "level_source".into(),
            JsonValue::string(level_res.source.as_str()),
        ),
        ("locale".into(), JsonValue::string(&profile.locale)),
        (
            "draft_notice".into(),
            JsonValue::string("Draft to consider; review and own before submission."),
        ),
    ];
    if let Some(prov) = provenance {
        fields.push((
            "checked_draft_digest".into(),
            prov.checked_draft_digest
                .as_deref()
                .map_or(JsonValue::Null, JsonValue::string),
        ));
        fields.push((
            "delivered_body_digest".into(),
            JsonValue::string(&prov.delivered_body_digest),
        ));
        fields.push((
            "deliverable_file_digest".into(),
            JsonValue::string(&prov.deliverable_file_digest),
        ));
        fields.push((
            "polish_status".into(),
            JsonValue::string(&prov.polish_status),
        ));
        fields.push((
            "qa_bound_to_delivered".into(),
            JsonValue::Bool(prov.qa_bound_to_delivered),
        ));
    }
    let meta = JsonValue::Object(fields);
    let path = layout.output_dir().join("deliverable-meta.json");
    write_atomic(&path, meta.to_pretty_string().as_bytes())?;
    Ok(path)
}

#[allow(clippy::too_many_arguments)]
fn build_handoff_md(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    deliverable_path: &Path,
    draft_text: &str,
    sources: &[crate::sources::SourceRecord],
    qa_report: Option<&QaReport>,
    retonr_outcome: Option<&RetonrRewriteOutcome>,
    provenance: Option<&DeliveryProvenance>,
) -> String {
    use std::fmt::Write as _;

    let file_name = deliverable_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("deliverable.md");
    let words = if provenance.is_some_and(|p| p.voice_pass_modified) {
        count_words(draft_text)
    } else {
        qa_report.map_or_else(|| count_words(draft_text), |q| q.word_count)
    };
    let mode = reqs.output_mode.unwrap_or(OutputMode::Compose);

    let level_res = profile.level_resolution();
    let locale_label = if profile.locale.trim().is_empty() {
        "locale unspecified"
    } else {
        profile.locale.as_str()
    };
    let mut out = String::new();
    let _ = writeln!(out, "# Handoff: {}", reqs.title);
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Deliverable `{file_name}` is ready to review ({words} words, mode: {}, effective level: {} [{}] / {locale_label}).",
        mode.as_str(),
        level_res.effective.as_canonical(),
        level_res.source.as_str()
    );
    if let Some(conflict) = &level_res.conflict {
        let _ = writeln!(out, "Level note: {conflict}");
    }
    let _ = writeln!(
        out,
        "{}",
        profile
            .route_context_disclosure(reqs.format_rules.citation_style.as_deref())
            .summary_text()
    );
    let _ = writeln!(
        out,
        "This is a draft to consider: read it, verify every claim and citation, edit it into your own words, and own the final piece."
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "## Coverage and status");
    write_handoff_coverage(&mut out, layout, reqs, mode, sources, qa_report, provenance);
    let _ = writeln!(out);

    let _ = writeln!(out, "## Open questions and review work");
    write_handoff_review_items(&mut out, layout, reqs, qa_report, sources.len());
    let _ = writeln!(out);

    let _ = writeln!(out, "## Voice pass");
    write_handoff_voice_and_next(&mut out, layout, mode, retonr_outcome);
    out
}

fn write_handoff_review_items(
    out: &mut String,
    layout: &JobLayout,
    reqs: &Requirements,
    qa_report: Option<&QaReport>,
    total_sources: usize,
) {
    use std::fmt::Write as _;

    let mut review_items = 0usize;
    for gap in reqs.open_gaps.iter().filter(|g| g.answer.is_none()) {
        review_items += 1;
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
    if let Some(qa) = qa_report {
        review_items += write_handoff_qa_review_items(out, layout, qa, total_sources);
    } else {
        review_items += 1;
        let _ = writeln!(
            out,
            "- QA was not run (no `work/{}/qa-report.json` evidence available): inspect task coverage, formatting, and accuracy directly.",
            layout.job_id()
        );
    }
    if review_items == 0 {
        let _ = writeln!(
            out,
            "- No open intake gaps or deterministic QA issues were flagged; still verify factual accuracy and wording yourself."
        );
    }
}

fn write_handoff_qa_review_items(
    out: &mut String,
    layout: &JobLayout,
    qa: &QaReport,
    total_sources: usize,
) -> usize {
    use std::fmt::Write as _;

    let mut count = 0usize;
    if !qa.unresolved_citations.is_empty() {
        count += 1;
        let _ = writeln!(
            out,
            "- Unresolved citations needing source verification: {} (not matched in `work/{}/sources.jsonl`).",
            qa.unresolved_citations.join(", "),
            layout.job_id()
        );
    }
    if !qa.length_ok {
        count += 1;
        let _ = writeln!(
            out,
            "- Length check flagged ({} words, ~{} pages): review against the assignment limit.",
            qa.word_count, qa.estimated_pages
        );
    }
    if !qa.missing_headings.is_empty() {
        count += 1;
        let _ = writeln!(
            out,
            "- Missing required headings to add: {}.",
            qa.missing_headings.join(", ")
        );
    }
    if !qa.header_fields_ok {
        count += 1;
        let _ = writeln!(
            out,
            "- Required header, name, or date fields need verification."
        );
    }
    if !qa.stock_phrasing_hits.is_empty() {
        count += 1;
        let _ = writeln!(
            out,
            "- Editorial wording check flagged stock phrasing to tighten: {}.",
            qa.stock_phrasing_hits.join(", ")
        );
    }
    if !qa.unused_sources.is_empty()
        && qa.unused_sources.len() >= total_sources
        && total_sources > 0
    {
        count += 1;
        let _ = writeln!(
            out,
            "- None of the {total_sources} stored source record(s) in `sources.jsonl` are cited in the draft yet; add `[S<n>]` citations where evidence applies."
        );
    }
    if !qa.claims_to_verify.is_empty() {
        count += 1;
        let _ = writeln!(
            out,
            "- {} factual claims with numbers, dates, or quotes are listed in `work/{}/qa-report.json` for your verification.",
            qa.claims_to_verify.len(),
            layout.job_id()
        );
    }
    for assessment in &qa.rubric_assessments {
        if assessment.rating != crate::qa::RubricRating::Met {
            count += 1;
            let detail = assessment
                .critique
                .as_deref()
                .unwrap_or("needs closer check against rubric wording");
            let _ = writeln!(
                out,
                "- Rubric criterion {} ({}) marked `{}`: {detail}",
                assessment.criterion_id,
                assessment.criterion_name,
                assessment.rating.as_str()
            );
        }
    }
    count
}

fn write_handoff_coverage(
    out: &mut String,
    layout: &JobLayout,
    reqs: &Requirements,
    mode: OutputMode,
    sources: &[crate::sources::SourceRecord],
    qa_report: Option<&QaReport>,
    provenance: Option<&DeliveryProvenance>,
) {
    use std::fmt::Write as _;

    match mode {
        OutputMode::Fill => {
            let _ = writeln!(
                out,
                "- Deliverable shape: filled worksheet draft (`{}` extracted task(s)); inspect each worked answer before copying onto your sheet.",
                reqs.tasks.len()
            );
        }
        OutputMode::Compose => {
            let _ = writeln!(
                out,
                "- Deliverable shape: composed draft addressing '{}' (`{}` extracted task(s)).",
                reqs.title,
                reqs.tasks.len()
            );
        }
        OutputMode::Both => {
            let _ = writeln!(
                out,
                "- Deliverable shape: filled worksheet plus composed draft addressing '{}' (`{}` extracted task(s)).",
                reqs.title,
                reqs.tasks.len()
            );
        }
    }

    match qa_report {
        None => {
            let _ = writeln!(
                out,
                "- QA status: QA was not run for this delivery (evidence unavailable). Source support and rubric coverage were not checked automatically."
            );
        }
        Some(qa) => {
            if !qa.unresolved_citations.is_empty() {
                let _ = writeln!(
                    out,
                    "- Source support: incomplete; {} unresolved citation(s) ({}) require manual review against `work/{}/sources.jsonl`.",
                    qa.unresolved_citations.len(),
                    qa.unresolved_citations.join(", "),
                    layout.job_id()
                );
            } else if sources.is_empty() {
                let _ = writeln!(
                    out,
                    "- Source support: no external source records are stored in `work/{}/sources.jsonl`; verify any factual claims directly.",
                    layout.job_id()
                );
            } else {
                let cited_count = sources.len().saturating_sub(qa.unused_sources.len());
                let _ = writeln!(
                    out,
                    "- Source support: {cited_count} of {} stored source record(s) cited in draft with 0 unresolved citation tags in QA (still verify every cited claim for accuracy).",
                    sources.len()
                );
            }

            if qa.rubric_assessments.is_empty() {
                let _ = writeln!(
                    out,
                    "- Checked rubric criteria: none (no rubric criteria were evaluated in QA)."
                );
            } else {
                let summary: Vec<String> = qa
                    .rubric_assessments
                    .iter()
                    .map(|r| {
                        format!(
                            "{} {} [{}]",
                            r.criterion_id,
                            r.criterion_name,
                            r.rating.as_str()
                        )
                    })
                    .collect();
                let _ = writeln!(
                    out,
                    "- Checked rubric criteria (for revision ranking only, not a grade or proof of truth): {}.",
                    summary.join("; ")
                );
            }
        }
    }

    if let Some(prov) = provenance {
        write_handoff_provenance_line(out, prov);
    }
    if let Some(coh) = crate::coherence::read_coherence_summary(layout) {
        let _ = writeln!(out, "- Global coherence: {coh}.");
    }
    if let Some(cr) = crate::synthesis::read_conflict_resolution_summary(layout) {
        let _ = writeln!(out, "- Conflict resolution: {cr}.");
    }
    if layout.output_dir().join("references.bib").is_file() {
        let _ = writeln!(
            out,
            "- Citation exports: `references.bib` and `references.csl.json` written alongside the deliverable."
        );
    }
    if let Some(web_status) = crate::sources::read_web_lookup_status(layout) {
        let _ = writeln!(out, "- Web evidence check: {}.", web_status.summary_line());
    }
}

fn write_handoff_provenance_line(out: &mut String, prov: &DeliveryProvenance) {
    use std::fmt::Write as _;

    let delivered = short_digest(&prov.delivered_body_digest);
    match &prov.checked_draft_digest {
        None => {
            let _ = writeln!(
                out,
                "- QA provenance: unverified (no QA-checked draft snapshot recorded; delivered body {delivered})."
            );
        }
        Some(checked_full) => {
            let checked = short_digest(checked_full);
            if prov.voice_pass_modified {
                let _ = writeln!(
                    out,
                    "- QA provenance: QA checked {checked}, then optional `retonr` voice rewrite modified prose to {delivered}; review rewritten wording directly."
                );
            } else if prov.polish_status == "unverified_post_qa_edit" {
                let _ = writeln!(
                    out,
                    "- QA provenance: unverified post-QA modification (QA checked {checked}, delivered {delivered}); verify edited claims directly."
                );
            } else if prov.polish_status == "rejected_preserved_qa_draft" {
                let _ = writeln!(
                    out,
                    "- QA provenance: delivered body ({delivered}) preserves QA-checked revision ({checked}) verbatim after rejecting an unsafe polish edit."
                );
            } else if prov.polish_status == "non_material_edit" {
                let _ = writeln!(
                    out,
                    "- QA provenance: QA checked {checked}; delivered {delivered} after punctuation/whitespace-only polish."
                );
            } else if prov.polish_status == "verified_polish" {
                let _ = writeln!(
                    out,
                    "- QA provenance: QA checked {checked}; delivered {delivered} after verified claim/citation-preserving polish."
                );
            } else {
                let _ = writeln!(
                    out,
                    "- QA provenance: delivered body ({delivered}) matches QA-checked revision ({checked}) identically."
                );
            }
        }
    }
}

fn write_handoff_voice_and_next(
    out: &mut String,
    layout: &JobLayout,
    mode: OutputMode,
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
    let retune_example = match mode {
        OutputMode::Fill => "show steps more clearly on item 2",
        OutputMode::Compose | OutputMode::Both => "tighten the intro and clarify the main evidence",
    };
    let _ = writeln!(
        out,
        "- Want a tweak? Run `homeworky retune {} --feedback \"{retune_example}\"`.",
        layout.job_id()
    );
    let _ = writeln!(
        out,
        "- Optional learning aids (never required): `study-guide.md`, `homeworky read {}`, or `homeworky quiz {}`.",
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

/// Live stage progress event emitted during [`run_full_pipeline_with_progress`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageProgress {
    /// 1-based pipeline stage number (`2..=9`).
    pub stage_number: usize,
    /// Canonical lowercase stage name (`"research"` through `"voice"`).
    pub stage_name: &'static str,
    /// Short human-readable status message.
    pub detail: String,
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

fn file_non_empty(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn check_prior_terminal_refusal(layout: &JobLayout) -> Result<(), DraftError> {
    if let Ok(entries) = read_ledger(&layout.ledger_path())
        && let Some(refusal) = entries
            .iter()
            .find(|e| e.job_id == layout.job_id() && e.outcome == CallOutcome::Refusal)
    {
        return Err(DraftError::Refusal {
            host: refusal.host.clone(),
            model: refusal.model.clone(),
            reason:
                "halted by prior recorded policy refusal in ledger.jsonl (no automatic reroute)"
                    .into(),
        });
    }
    Ok(())
}

fn map_source_error(err: SourceError) -> DraftError {
    match err {
        SourceError::RouteRefusal {
            host,
            model,
            reason,
        } => DraftError::Refusal {
            host,
            model,
            reason,
        },
        other => DraftError::Source(other),
    }
}

fn brief_has_substantive_primary_material(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    trimmed.contains('"')
        || trimmed.contains('|')
        || lower.contains("excerpt")
        || lower.contains("passage")
        || lower.contains("document ")
        || lower.contains("quellentext")
        || lower.contains("data table")
        || lower.contains("trial")
        || lower.contains("ablation")
        || lower.contains("scenario")
        || trimmed.chars().count() >= 260
}

fn index_assignment_brief_as_primary_source(
    layout: &JobLayout,
    reqs: &Requirements,
) -> io::Result<()> {
    let existing = read_source_records(&layout.sources_path()).unwrap_or_default();
    if existing
        .iter()
        .any(|s| s.url_or_citation == "assignment-brief")
    {
        return Ok(());
    }

    // Read governing brief files (skipping any files marked `prior_example` in manifest).
    let mut prior_files: std::collections::HashSet<String> = std::collections::HashSet::new();
    let manifest_path = layout.brief_dir().join("sources-manifest.json");
    if let Ok(raw) = fs::read_to_string(&manifest_path)
        && let Ok(val) = crate::json::parse(&raw)
        && let Some(arr) = val.get("sources").and_then(JsonValue::as_array)
    {
        for item in arr {
            if item.get("role").and_then(JsonValue::as_str) == Some("prior_example")
                && let Some(f) = item.get("stored_file").and_then(JsonValue::as_str)
            {
                prior_files.insert(f.to_owned());
            }
        }
    }

    let mut brief_files: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(layout.brief_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with("source-")
                && path.extension().and_then(|e| e.to_str()) == Some("txt")
                && !prior_files.contains(name)
                && path.is_file()
            {
                brief_files.push(path);
            }
        }
    }
    brief_files.sort();

    let mut combined = String::new();
    for path in brief_files {
        if let Ok(text) = fs::read_to_string(&path)
            && !text.trim().is_empty()
        {
            if !combined.is_empty() {
                combined.push_str("\n\n---\n\n");
            }
            combined.push_str(text.trim());
        }
    }
    if !brief_has_substantive_primary_material(&combined) {
        return Ok(());
    }

    let seq = existing.len() + 1;
    let sid = format!("S{seq}");
    let rel = "research/assignment-brief.md".to_owned();
    let doc = format!(
        "# Primary Assignment Packet [{sid}]: {}\n\n{}\n",
        reqs.title,
        combined.trim()
    );
    fs::create_dir_all(layout.research_dir())?;
    write_atomic(&layout.work_dir().join(&rel), doc.as_bytes())?;
    let excerpt: String = combined.trim().chars().take(240).collect();
    let rec = crate::sources::SourceRecord {
        id: sid,
        kind: crate::sources::SourceKind::ProvidedReading,
        title: format!("Assignment Packet: {}", reqs.title),
        url_or_citation: "assignment-brief".into(),
        retrieved_at_epoch_secs: now_epoch_secs(),
        route: "assignment-brief".into(),
        excerpt,
        stored_path: rel,
    };
    crate::sources::append_source_record(&layout.sources_path(), &rec)
        .map_err(|e| io::Error::other(e.to_string()))
}

fn run_early_stages<F>(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    options: &PipelineRunOptions<'_>,
    reuse_plan: Option<&crate::adaptive::StageReusePlan>,
    progress: &mut F,
) -> Result<Vec<&'static str>, DraftError>
where
    F: FnMut(StageProgress),
{
    let mut skipped = Vec::new();
    let (writer_adapter, ref writer_model) = options.writer;
    let (judge_adapter, ref judge_model) = options.judge;
    let allow_research = reuse_plan.is_none_or(crate::adaptive::StageReusePlan::reuse_research);
    let allow_outline = reuse_plan.is_none_or(crate::adaptive::StageReusePlan::reuse_outline);
    let allow_build =
        reuse_plan.is_none_or(crate::adaptive::StageReusePlan::reuse_unaffected_sections);

    progress(StageProgress {
        stage_number: 2,
        stage_name: "research",
        detail: "Gathering sources and research notes".into(),
    });
    if options.resume && allow_research && file_non_empty(&layout.sources_path()) {
        skipped.push("research");
    } else {
        // Index governing assignment brief files (verbatim reading excerpts, lab data tables,
        // DBQ documents, or problem packets) as a primary `[S<n>]` ProvidedReading BEFORE
        // model research runs so downstream drafting and ALCE cite primary text directly.
        let _ = index_assignment_brief_as_primary_source(layout, reqs);
        if let Err(err) = run_research_stage(
            layout,
            reqs,
            profile,
            &ResearchRequest {
                readings: Vec::new(),
                transcripts: Vec::new(),
                nemalo_queries: Vec::new(),
                nemalo_enabled: false,
                nemalo: None,
                routes: vec![(writer_adapter, writer_model.clone())],
            },
        ) {
            return Err(handle_stage_error(layout, map_source_error(err)));
        }
    }
    // A+ Student study-first habit: deterministically distill `research/concept-notes.md`
    // from stored sources before outlining or drafting (zero extra model calls).
    if let Ok(sources) = read_source_records(&layout.sources_path())
        && !sources.is_empty()
    {
        let _ = crate::student_workflow::build_concept_notes_from_sources(layout, reqs, &sources);
    }

    progress(StageProgress {
        stage_number: 3,
        stage_name: "outline",
        detail: "Planning structure from multiple perspectives".into(),
    });
    if options.resume
        && allow_outline
        && file_non_empty(&layout.outline_path())
        && file_non_empty(&layout.outline_check_path())
    {
        skipped.push("outline");
    } else if let Err(err) =
        run_outline_stage(layout, reqs, profile, writer_adapter, writer_model, &[])
    {
        return Err(handle_stage_error(layout, err));
    }

    progress(StageProgress {
        stage_number: 4,
        stage_name: "build",
        detail: "Drafting sections pitched to profile".into(),
    });
    let full_draft_path = layout.draft_dir().join("full-draft.md");
    if options.resume && allow_build && file_non_empty(&full_draft_path) {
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
            reqs,
            profile,
            &writers,
            Some((judge_adapter, judge_model.as_str())),
        ) {
            return Err(handle_stage_error(layout, err));
        }
    }
    Ok(skipped)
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
    run_full_pipeline_with_progress(data_dir, layout, options, |_| {})
}

fn prepare_pipeline_run(
    data_dir: &DataDir,
    layout: &JobLayout,
    options: &PipelineRunOptions<'_>,
) -> Result<
    (
        Requirements,
        ProfileBind,
        Option<crate::adaptive::StageReusePlan>,
    ),
    DraftError,
> {
    if !layout.work_dir().exists() || !layout.requirements_path().is_file() {
        return Err(DraftError::JobNotFound(layout.job_id().to_owned()));
    }
    let reqs = Requirements::read_from_file(&layout.requirements_path())?;
    let profile = ProfileBind::read_from_job(layout)?;

    check_prior_terminal_refusal(layout)?;
    let trusted_cfg = Config::load_or_default(data_dir)?;
    for route_id in [options.writer.0.id(), options.judge.0.id()] {
        if let Err(denied) =
            crate::authority::verify_route_authorized_for_run(&trusted_cfg, route_id)
        {
            return Err(DraftError::Route(crate::routes::RouteError::Protocol(
                denied.to_string(),
            )));
        }
    }
    ensure_plan_written(data_dir, layout, &reqs)?;

    let prev_digests = crate::adaptive::StageDigestManifest::read_from_job(layout);
    let curr_digests = crate::adaptive::StageDigestManifest::compute(layout, &reqs);
    let reuse_plan = prev_digests
        .as_ref()
        .map(|prev| crate::adaptive::plan_digest_verified_reuse(Some(prev), &curr_digests));
    Ok((reqs, profile, reuse_plan))
}

/// Runs Stages 2..=9 end-to-end while emitting [`StageProgress`] updates before each stage.
///
/// # Errors
///
/// Returns [`DraftError`] on refusal, route error, or I/O error.
pub fn run_full_pipeline_with_progress<F>(
    data_dir: &DataDir,
    layout: &JobLayout,
    options: &PipelineRunOptions<'_>,
    mut progress: F,
) -> Result<PipelineRunResult, DraftError>
where
    F: FnMut(StageProgress),
{
    let (reqs, profile, reuse_plan) = prepare_pipeline_run(data_dir, layout, options)?;
    let mut skipped = run_early_stages(
        layout,
        &reqs,
        &profile,
        options,
        reuse_plan.as_ref(),
        &mut progress,
    )?;
    let (loop_res, qa_report) = run_late_stages(
        layout,
        &reqs,
        &profile,
        options,
        reuse_plan.as_ref(),
        &mut skipped,
        &mut progress,
    )?;

    progress(StageProgress {
        stage_number: 9,
        stage_name: "voice",
        detail: "Writing deliverable, study guide, and handoff".into(),
    });
    // Stage 9: Voice + Deliver (deliverable FIRST, then study-guide.md + handoff.md)
    let delivery = run_voice_and_deliver_with_gaps(
        layout,
        &reqs,
        &profile,
        Some(&qa_report),
        loop_res.loops_executed,
        &loop_res.remaining_gaps,
        &options.voice,
    )?;
    let _ = crate::adaptive::record_stage_digests(layout, &reqs);

    Ok(PipelineRunResult {
        loops_executed: loop_res.loops_executed,
        qa_report,
        delivery,
        resumed_skipped_stages: skipped,
    })
}

fn run_late_stages<F>(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    options: &PipelineRunOptions<'_>,
    reuse_plan: Option<&crate::adaptive::StageReusePlan>,
    skipped: &mut Vec<&'static str>,
    progress: &mut F,
) -> Result<(crate::qa::LoopResult, QaReport), DraftError>
where
    F: FnMut(StageProgress),
{
    let (writer_adapter, ref writer_model) = options.writer;
    let (judge_adapter, ref judge_model) = options.judge;
    let allow_refine =
        reuse_plan.is_none_or(crate::adaptive::StageReusePlan::reuse_unaffected_sections);
    let allow_qa_reuse = reuse_plan.is_some_and(|p| !p.rerun_qa_and_delivery());

    progress(StageProgress {
        stage_number: 5,
        stage_name: "refine",
        detail: "Reading full draft for flow and gaps".into(),
    });
    let refine_gaps = if options.resume
        && allow_refine
        && file_non_empty(&layout.notes_dir().join("readthrough.md"))
    {
        skipped.push("refine");
        let draft =
            fs::read_to_string(layout.draft_dir().join("full-draft.md")).unwrap_or_default();
        let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
        let valid_ids: std::collections::HashSet<String> =
            sources.into_iter().map(|s| s.id).collect();
        crate::qa::detect_draft_gaps(&draft, reqs, &valid_ids)
    } else {
        match run_refine_stage(layout, reqs, profile, writer_adapter, writer_model) {
            Ok(r) => r.gaps,
            Err(err) => return Err(handle_stage_error(layout, err)),
        }
    };

    progress(StageProgress {
        stage_number: 6,
        stage_name: "loop",
        detail: "Closing targeted gaps within budget".into(),
    });
    let loop_res = if options.resume
        && allow_qa_reuse
        && layout.receipt_path().is_file()
        && layout.qa_report_path().is_file()
    {
        skipped.push("loop");
        crate::qa::LoopResult {
            loops_executed: 0,
            resolved_gaps: Vec::new(),
            remaining_gaps: refine_gaps,
        }
    } else {
        match run_loop_stage(
            layout,
            reqs,
            profile,
            writer_adapter,
            writer_model,
            &refine_gaps,
            options.max_loops,
        ) {
            Ok(r) => r,
            Err(err) => return Err(handle_stage_error(layout, err)),
        }
    };

    progress(StageProgress {
        stage_number: 7,
        stage_name: "qa",
        detail: "Checking citations, rubric, and formatting".into(),
    });
    let qa_report = if options.resume
        && allow_qa_reuse
        && layout.draft_dir().join("qa-checked-draft.md").is_file()
        && let Some(existing_qa) = QaReport::read_from_file(&layout.qa_report_path())
    {
        skipped.push("qa");
        existing_qa
    } else {
        match run_qa_stage(layout, reqs, profile, judge_adapter, judge_model, true) {
            Ok(r) => r,
            Err(err) => return Err(handle_stage_error(layout, err)),
        }
    };

    progress(StageProgress {
        stage_number: 8,
        stage_name: "polish",
        detail: "Polishing wording under diff guard".into(),
    });
    if options.resume
        && allow_qa_reuse
        && skipped.contains(&"qa")
        && layout.notes_dir().join("polish-report.json").is_file()
    {
        skipped.push("polish");
    } else if let Err(err) = run_polish_stage(layout, profile, writer_adapter, writer_model) {
        return Err(handle_stage_error(layout, err));
    }
    Ok((loop_res, qa_report))
}

fn ensure_plan_written(
    data_dir: &DataDir,
    layout: &JobLayout,
    reqs: &Requirements,
) -> Result<(), DraftError> {
    if !layout.plan_path().is_file() {
        let config = Config::load_or_default(data_dir)?;
        let ledger = read_workspace_ledger(data_dir);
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
        let _ = write_receipt_with_provenance(layout, &ledger, 0, &[], None, None, None);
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

fn rerun_study_guide_only(
    layout: &JobLayout,
    reqs: &Requirements,
    profile: &ProfileBind,
    voice_options: &VoiceOptions,
) -> Result<(), DraftError> {
    let sources = read_source_records(&layout.sources_path())?;
    let draft_text = fs::read_to_string(layout.draft_dir().join("full-draft.md"))
        .or_else(|_| fs::read_to_string(layout.output_dir().join("deliverable.md")))
        .unwrap_or_default();
    let existing_qa = QaReport::read_from_file(&layout.qa_report_path());
    let guide = generate_study_guide(
        reqs,
        profile,
        &sources,
        &draft_text,
        existing_qa.as_ref(),
        voice_options.fun_tone,
    );
    write_atomic(&layout.study_guide_path(), guide.as_bytes())?;
    let mode = reqs.output_mode.unwrap_or(OutputMode::Compose);
    let deliverable_path = match mode {
        OutputMode::Fill => layout.output_dir().join("filled-draft.md"),
        OutputMode::Compose | OutputMode::Both => layout.output_dir().join("deliverable.md"),
    };
    let provenance = DeliveryProvenance::build(
        layout,
        &draft_text,
        &draft_text,
        &deliverable_path,
        existing_qa.as_ref(),
        None,
    );
    let handoff = build_handoff_md(
        layout,
        reqs,
        profile,
        &deliverable_path,
        &draft_text,
        &sources,
        existing_qa.as_ref(),
        None,
        Some(&provenance),
    );
    write_atomic(&layout.handoff_path(), handoff.as_bytes())?;
    Ok(())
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
    let clean_feedback = crate::profile::sanitize_header_field(feedback);
    if clean_feedback.is_empty() {
        return Err(DraftError::InvalidInput(
            "retune feedback must not be empty",
        ));
    }
    if !layout.work_dir().exists() || !layout.requirements_path().is_file() {
        return Err(DraftError::JobNotFound(layout.job_id().to_owned()));
    }
    let reqs = Requirements::read_from_file(&layout.requirements_path())?;
    let profile = ProfileBind::read_from_job(layout)?;

    check_prior_terminal_refusal(layout)?;
    let scope = RetuneScope::classify(&clean_feedback);
    if scope == RetuneScope::DraftAndQa && writer.is_none() {
        return Err(DraftError::InvalidInput(
            "retune affecting draft content requires a configured writer route",
        ));
    }
    let archive_dir = archive_previous_outputs(layout)?;

    // Record user feedback note so downstream stages can inspect it.
    let feedback_note = layout.notes_dir().join("retune-feedback.md");
    fs::create_dir_all(layout.notes_dir())?;
    let mut existing_notes = fs::read_to_string(&feedback_note).unwrap_or_default();
    existing_notes.push_str("- ");
    existing_notes.push_str(&clean_feedback);
    existing_notes.push('\n');
    write_atomic(&feedback_note, existing_notes.as_bytes())?;

    let mut rerun_stages = Vec::new();
    match scope {
        RetuneScope::StudyGuideOnly => {
            rerun_study_guide_only(layout, &reqs, &profile, voice_options)?;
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
                QaReport::read_from_file(&layout.qa_report_path())
            };
            if let Some((w_adapter, w_model)) = writer {
                rerun_stages.push("polish");
                let _ = run_polish_stage(layout, &profile, w_adapter, w_model)?;
            }
            rerun_stages.push("voice");
            let _ = run_voice_and_deliver_with_gaps(
                layout,
                &reqs,
                &profile,
                qa.as_ref(),
                0,
                &[],
                voice_options,
            )?;
        }
        RetuneScope::DraftAndQa => {
            let (w_adapter, w_model) = writer.ok_or(DraftError::InvalidInput(
                "retune affecting draft content requires a configured writer route",
            ))?;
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
            let _ = run_voice_and_deliver_with_gaps(
                layout,
                &reqs,
                &profile,
                Some(&qa),
                loop_res.loops_executed,
                &loop_res.remaining_gaps,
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
                if fs::symlink_metadata(&src)
                    .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
                {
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
