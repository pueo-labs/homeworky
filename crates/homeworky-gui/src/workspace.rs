//! Local workspace data loading, drag-and-drop file staging, clipboard/folder actions,
//! and profile/question updates for `homeworky-gui`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use homeworky::fun::FunTone;
use homeworky::intake::{IntakeSource, UnreadSourceKind};
use homeworky::json;
use homeworky::paths::{DataDir, JobLayout, validate_id};
use homeworky::planner::{CallOutcome, read_ledger};
use homeworky::profile::{EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::quiz::{QuizBank, generate_quiz_bank};
use homeworky::retention::{Config, resolve_local_url};
use homeworky::routes::{RouteStatus, SystemProbeEnv, detect_routes};
use homeworky::schema::{OpenGap, QuestionsFile, Requirements};
use homeworky::sources::read_source_records;

/// Loaded snapshot of one local assignment job.
#[derive(Clone, Debug)]
pub struct GuiJob {
    /// Validated job identifier.
    pub job_id: String,
    /// Human-readable assignment title.
    pub title: String,
    /// Optional bound course name.
    pub course: Option<String>,
    /// Bound profile badge (`grade-10 - en-US`).
    pub profile_badge: String,
    /// Bound education level.
    pub level: EducationLevel,
    /// Number of completed pipeline stages (`0..=9`).
    pub completed_stages: usize,
    /// Whether this job recorded a terminal policy refusal.
    pub has_refusal: bool,
    /// Primary deliverable Markdown (or intake framing brief fallback before Stage 9).
    pub deliverable: String,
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
    /// Formatted rubric check lines (never predicted grades).
    pub qa_rubric_lines: Vec<String>,
    /// Open intake questions from `questions.json`.
    pub open_questions: Vec<OpenGap>,
    /// Optional 20+ question Quiz Me bank.
    pub quiz: Option<QuizBank>,
}

/// One staged file dropped or attached in New Assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedFile {
    /// Local path on disk.
    pub path: PathBuf,
    /// Display filename.
    pub name: String,
    /// Short type label (`Markdown`, `Text`, `PDF`, `Image`, `File`).
    pub kind_label: String,
    /// Whether this file should be treated as readable UTF-8 text.
    pub is_text: bool,
    /// Whether the user marked this file as a non-governing prior example.
    pub is_prior_example: bool,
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
    /// Runnable route IDs (`local-openai` plus any opted-in CLI route).
    pub runnable_routes: Vec<String>,
    /// Resolved local loopback endpoint URL.
    pub local_endpoint: String,
    /// First detected local model, if any.
    pub suggested_model: Option<String>,
    /// Short hint listing detected local models.
    pub models_hint: String,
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

fn load_one_job(data_dir: &DataDir, job_id: &str) -> Option<GuiJob> {
    let layout = data_dir.job(job_id).ok()?;
    let reqs = Requirements::read_from_file(&layout.requirements_path()).ok();
    let bind = ProfileBind::read_from_job(&layout).ok();
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let completed_stages = count_completed_stages(&layout);
    let has_refusal = has_recorded_refusal(&layout);

    let title = reqs
        .as_ref()
        .map_or_else(|| job_id.to_owned(), |r| r.title.clone());
    let course = bind.as_ref().and_then(|b| b.course.clone());
    let level = bind
        .as_ref()
        .map_or(EducationLevel::Grade(10), |b| b.effective_level().clone());
    let profile_badge = bind.as_ref().map_or_else(
        || "unbound".into(),
        |b| format!("{} - {}", b.effective_level().as_canonical(), b.locale),
    );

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
        level,
        completed_stages,
        has_refusal,
        deliverable,
        output_dir: layout.output_dir().to_path_buf(),
        handoff,
        study_guide,
        qa_summary,
        qa_sources,
        qa_rubric_lines,
        open_questions,
        quiz,
    })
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
            suggested_model = r.models.first().cloned();
            let preview: Vec<&str> = r.models.iter().take(4).map(String::as_str).collect();
            let extra = r.models.len().saturating_sub(preview.len());
            models_hint = if extra > 0 {
                format!(
                    "Detected local models: {} (+{extra} more)",
                    preview.join(", ")
                )
            } else {
                format!("Detected local models: {}", preview.join(", "))
            };
        }
        if matches!(r.id.as_str(), "codex" | "claude" | "gemini" | "grok") && ready {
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
        suggested_model,
        models_hint,
    }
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
        Some("pdf") => ("PDF", false),
        Some("png" | "jpg" | "jpeg" | "webp" | "heic" | "bmp" | "gif") => ("Image", false),
        _ => ("File", false),
    };
    let lower = name.to_ascii_lowercase();
    let is_prior_example = is_text
        && (lower.contains("prior") || lower.contains("example") || lower.contains("sample"))
        && !(lower.contains("rubric") || lower.contains("assignment") || lower.contains("prompt"));

    Ok(StagedFile {
        path: path.to_path_buf(),
        name,
        kind_label: kind_label.into(),
        is_text,
        is_prior_example,
    })
}

/// Converts staged files plus optional pasted prompt text into [`IntakeSource`] entries.
#[must_use]
pub fn build_intake_sources(staged: &[StagedFile], prompt: &str) -> Vec<IntakeSource> {
    let mut sources = Vec::new();
    for file in staged {
        if file.is_text {
            if file.is_prior_example {
                sources.push(IntakeSource::PriorExampleFile(file.path.clone()));
            } else {
                sources.push(IntakeSource::TextFile(file.path.clone()));
            }
        } else {
            sources.push(IntakeSource::UnreadFile {
                path: file.path.clone(),
                kind: UnreadSourceKind::from_path(&file.path),
            });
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
    #[cfg(target_os = "windows")]
    let status = Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(dir).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let status = Command::new("xdg-open").arg(dir).spawn();

    status
        .map(|_| ())
        .map_err(|e| format!("Could not open folder '{}': {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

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
        assert!(f1.is_text && !f1.is_prior_example);
        assert!(f2.is_text && f2.is_prior_example);
        assert!(!f3.is_text && f3.kind_label == "PDF");

        let sources = build_intake_sources(&[f1.clone(), f2, f3], "Extra note");
        assert_eq!(sources.len(), 4);
        assert!(matches!(sources[0], IntakeSource::TextFile(_)));
        assert!(matches!(sources[1], IntakeSource::PriorExampleFile(_)));
        assert!(matches!(sources[2], IntakeSource::UnreadFile { .. }));
        assert!(matches!(sources[3], IntakeSource::PastedText { .. }));
        assert_eq!(suggest_job_id(&[f1], ""), "urban-green-roofs");

        let _ = fs::remove_dir_all(&dir);
    }
}
