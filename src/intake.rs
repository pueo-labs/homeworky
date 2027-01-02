//! Stage 1 (Intake): source preservation, deterministic framing brief, requirements extraction,
//! and minimal real-gap question generation.
//!
//! Wave 1 runs with zero model calls and zero external crates: it accepts text files and pasted
//! text directly, while preserving images, screenshots, unread PDFs, and unfetched links as
//! recorded sources and open gaps without parsing or fetching them.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::helpers::{
    detect_citation_styles, detect_header_slots, detect_output_mode, extract_course_and_unit,
    extract_due_date, extract_expected_level, extract_headings, extract_length_bounds,
    parse_rubric_table,
};
use crate::json::JsonValue;
use crate::paths::{DataDir, JobLayout, PathError, write_atomic};

/// Maximum single intake file size accepted into `brief/` (16 MiB).
const MAX_INTAKE_FILE_BYTES: u64 = 16 * 1024 * 1024;
use crate::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileError};
use crate::retention::{JobMeta, RetentionError, now_epoch_secs};
use crate::schema::{
    FormatRules, OpenGap, OutputMode, QuestionsFile, RequirementTask, Requirements,
    RubricCriterion, SCHEMA_VERSION, SchemaError, SlotStatus,
};

/// Kind of non-text attachment preserved in `brief/` without parsing in Wave 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnreadSourceKind {
    /// Photo or camera image.
    Photo,
    /// Screenshot image.
    Screenshot,
    /// PDF file (unread in Wave 1 until PDF extraction is enabled).
    Pdf,
    /// Scanned image-only PDF.
    ScannedPdf,
    /// Other non-plain-text attachment.
    OtherBinary,
}

impl UnreadSourceKind {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Screenshot => "screenshot",
            Self::Pdf => "pdf",
            Self::ScannedPdf => "scanned_pdf",
            Self::OtherBinary => "other_binary",
        }
    }

    /// Infers the unread source kind from a filename extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let name_lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_default(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("pdf") => {
                if name_lower.contains("scan") {
                    Self::ScannedPdf
                } else {
                    Self::Pdf
                }
            }
            Some("png" | "jpg" | "jpeg" | "webp" | "heic" | "bmp" | "gif") => {
                if name_lower.contains("screenshot") || name_lower.contains("screen") {
                    Self::Screenshot
                } else {
                    Self::Photo
                }
            }
            _ => Self::OtherBinary,
        }
    }
}

/// Input source passed to [`run_intake`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntakeSource {
    /// A UTF-8 text or Markdown file on disk representing the current assignment or rubric.
    TextFile(PathBuf),
    /// Pasted plain text provided via stdin or an API caller for the current assignment.
    PastedText {
        /// Short label for the saved file in `brief/`.
        label: String,
        /// Raw pasted text.
        content: String,
    },
    /// A prior work sample or example file on disk (preserved as context; never overrides
    /// the current assignment's rubric, citation style, or length constraints).
    PriorExampleFile(PathBuf),
    /// Pasted prior work sample or example text (preserved as context; never overrides
    /// the current assignment's rubric, citation style, or length constraints).
    PriorExampleText {
        /// Short label for the saved file in `brief/`.
        label: String,
        /// Raw pasted text.
        content: String,
    },
    /// A local UTF-8 reference reading / lab notes / data file attached alongside the brief.
    /// Preserved cleanly in `brief/` and auto-indexed into `sources.jsonl` as `[S2..Sn]`
    /// without polluting the assignment prompt's title, tasks, or unread-binary open questions.
    ReadingFile(PathBuf),
    /// An image, screenshot, or unread PDF preserved in `brief/` and recorded as a gap.
    UnreadFile {
        /// Original path on disk.
        path: PathBuf,
        /// Classification of the unread attachment.
        kind: UnreadSourceKind,
    },
    /// A URL recorded as a source reference without fetching in Wave 1.
    UnfetchedLink(String),
}

/// One structured slot in `framing-brief.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefSlot {
    /// Provenance status (`quoted`, `inferred`, or `missing`).
    pub status: SlotStatus,
    /// Extracted or inferred value, if available.
    pub value: Option<String>,
    /// Short explanation of where the value came from or why it is missing.
    pub note: Option<String>,
}

impl BriefSlot {
    /// Creates a `quoted` slot backed directly by assignment text.
    #[must_use]
    pub fn quoted(value: impl Into<String>, note: Option<String>) -> Self {
        Self {
            status: SlotStatus::Quoted,
            value: Some(value.into()),
            note,
        }
    }

    /// Creates an `inferred` slot backed by deterministic cues or the bound profile.
    #[must_use]
    pub fn inferred(value: impl Into<String>, note: Option<String>) -> Self {
        Self {
            status: SlotStatus::Inferred,
            value: Some(value.into()),
            note,
        }
    }

    /// Creates a `missing` slot when information cannot be derived without guessing.
    #[must_use]
    pub fn missing(note: impl Into<String>) -> Self {
        Self {
            status: SlotStatus::Missing,
            value: None,
            note: Some(note.into()),
        }
    }
}

/// Complete structured framing brief built during Stage 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramingBrief {
    /// Job identifier.
    pub job_id: String,
    /// Assignment title.
    pub title: String,
    /// Output mode (`fill`, `compose`, `both`, or `None` when missing).
    pub output_mode: Option<OutputMode>,
    /// Status of `output_mode`.
    pub output_mode_status: SlotStatus,
    /// Course and unit.
    pub course_and_unit: BriefSlot,
    /// What the instructor is actually asking for and why.
    pub instructor_ask_and_why: BriefSlot,
    /// Rubric summary or absence note.
    pub rubric: BriefSlot,
    /// Formatting rules (citations, headers, name/date slots).
    pub formatting_rules: BriefSlot,
    /// Expected level compared against the bound profile.
    pub expected_level: BriefSlot,
    /// Prior work or class materials referenced or attached.
    pub prior_materials: BriefSlot,
    /// Due date.
    pub due_date: BriefSlot,
    /// Word or page length constraints.
    pub length: BriefSlot,
    /// Implied but unstated requirements.
    pub implied_requirements: BriefSlot,
    /// Transparency summary of job-relevant profile context shared with routes vs kept local.
    pub route_context_disclosure: String,
    /// Real gaps left as concise questions for the user.
    pub open_gaps: Vec<OpenGap>,
}

impl FramingBrief {
    /// Renders `framing-brief.md` in a clean, deterministic Markdown structure.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::new();
        let _ = writeln!(out, "# Framing Brief: {}", self.title);
        let _ = writeln!(out);
        let _ = writeln!(out, "- Job ID: `{}`", self.job_id);
        match self.output_mode {
            Some(mode) => {
                let _ = writeln!(
                    out,
                    "- Output mode: `{}` [{}]",
                    mode.as_str(),
                    self.output_mode_status.as_str()
                );
            }
            None => {
                let _ = writeln!(out, "- Output mode: missing [missing]");
            }
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "## Brief slots");
        let _ = writeln!(out);

        write_slot(&mut out, "Course and unit", &self.course_and_unit);
        write_slot(
            &mut out,
            "What the instructor is asking for and why",
            &self.instructor_ask_and_why,
        );
        write_slot(&mut out, "Rubric", &self.rubric);
        write_slot(&mut out, "Formatting rules", &self.formatting_rules);
        write_slot(&mut out, "Expected level", &self.expected_level);
        write_slot(
            &mut out,
            "Prior work or class materials",
            &self.prior_materials,
        );
        write_slot(&mut out, "Due date", &self.due_date);
        write_slot(&mut out, "Length", &self.length);
        write_slot(
            &mut out,
            "Implied but unstated requirements",
            &self.implied_requirements,
        );

        if !self.route_context_disclosure.is_empty() {
            let _ = writeln!(out, "### Context shared with route [inferred]");
            let _ = writeln!(out, "{}", self.route_context_disclosure);
            let _ = writeln!(out);
        }

        let _ = writeln!(out, "## Open questions");
        let _ = writeln!(out);
        if self.open_gaps.is_empty() {
            let _ = writeln!(
                out,
                "None. All required brief items were found in the sources or profile."
            );
        } else {
            for gap in &self.open_gaps {
                let _ = writeln!(out, "- **{}** ({}): {}", gap.id, gap.field, gap.question);
                if !gap.context.is_empty() {
                    let _ = writeln!(out, "  - Context: {}", gap.context);
                }
                if !gap.choices.is_empty() {
                    let _ = writeln!(out, "  - Choices: {}", gap.choices.join(" | "));
                }
            }
        }
        out
    }
}

fn write_slot(out: &mut String, label: &str, slot: &BriefSlot) {
    use std::fmt::Write as _;

    let _ = writeln!(out, "### {label} [{}]", slot.status.as_str());
    match &slot.value {
        Some(val) => {
            let _ = writeln!(out, "{val}");
        }
        None => {
            let _ = writeln!(out, "_Missing (not guessed)._");
        }
    }
    if let Some(note) = &slot.note {
        let _ = writeln!(out, "- Note: {note}");
    }
    let _ = writeln!(out);
}

/// Request parameters for running Stage 1 intake.
#[derive(Clone, Debug)]
pub struct IntakeRequest {
    /// Target job identifier.
    pub job_id: String,
    /// Sources provided by the user.
    pub sources: Vec<IntakeSource>,
    /// Optional explicit date string override for this job.
    pub explicit_date: Option<String>,
    /// Optional explicit level override for this job (never mutates stored profile).
    pub level_override: Option<EducationLevel>,
    /// Civil date used when resolving a dynamic profile date.
    pub today: CivilDate,
}

/// Output produced by [`run_intake`].
#[derive(Clone, Debug)]
pub struct IntakeResult {
    /// Job filesystem layout.
    pub layout: JobLayout,
    /// Written framing brief.
    pub brief: FramingBrief,
    /// Written versioned requirements document.
    pub requirements: Requirements,
    /// Written profile bind snapshot.
    pub profile_bind: ProfileBind,
}

/// Executes Stage 1 intake deterministically with zero model calls and zero network requests.
///
/// Reads the assignment exactly as supplied (`brief/source-*.txt`), with line breaks, tables and
/// quoted documents intact. Prior examples (`example-*.txt`) and readings are never included.
///
/// Returns an empty string when the job has no readable assignment text.
#[must_use]
pub fn read_assignment_text(layout: &JobLayout) -> String {
    let Ok(entries) = fs::read_dir(layout.brief_dir()) else {
        return String::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("txt")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("source-"))
        })
        .collect();
    files.sort();
    let parts: Vec<String> = files
        .iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    parts.join("\n\n---\n\n")
}

/// Assignment text fitted to a token budget for one model call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignmentPacket {
    /// Assignment text, cut only at a line boundary.
    pub text: String,
    /// `true` when lines were left out to fit the budget.
    pub truncated: bool,
}

/// Assignment text included in single-call prompts (outline, fast path, QA), in estimated tokens.
/// Fixed so those stages make no extra probe call, and small enough to leave room in an 8K window.
pub const ASSIGNMENT_PROMPT_TOKENS: u64 = 2_400;

/// Keeps whole leading lines of `text` within `max_tokens` (estimated). The flag is `true` when
/// anything was left out.
#[must_use]
pub fn fit_lines_to_tokens(text: &str, max_tokens: u64) -> (String, bool) {
    if crate::routes::estimate_prompt_tokens(text) <= max_tokens {
        return (text.to_owned(), false);
    }
    let mut out = String::new();
    let mut used = 0u64;
    for line in text.lines() {
        let cost = crate::routes::estimate_prompt_tokens(line).saturating_add(1);
        if used.saturating_add(cost) > max_tokens {
            // A single oversized line still contributes its leading characters.
            if out.is_empty() {
                let keep = usize::try_from(max_tokens).unwrap_or(usize::MAX);
                out = line.chars().take(keep).collect();
            }
            break;
        }
        used = used.saturating_add(cost);
        out.push_str(line);
        out.push('\n');
    }
    (out.trim_end().to_owned(), true)
}

/// Fits [`read_assignment_text`] into `max_tokens` (estimated), keeping whole lines.
#[must_use]
pub fn read_assignment_packet(layout: &JobLayout, max_tokens: u64) -> AssignmentPacket {
    // Windows files use CRLF. Quotations and table rows must match whatever the line ending.
    let assignment = read_assignment_text(layout).replace("\r\n", "\n");
    let (text, truncated) = fit_lines_to_tokens(&assignment, max_tokens);
    AssignmentPacket { text, truncated }
}

/// Copies text and unread attachments into `brief/`, writes `framing-brief.md`,
/// `requirements.json`, `profile-bind.json`, `questions.json`, and `meta.json`.
///
/// # Errors
///
/// Returns [`IntakeError`] if no sources are provided, an identifier is invalid, or I/O fails.
pub fn run_intake(
    data_dir: &DataDir,
    profile: &Profile,
    request: &IntakeRequest,
) -> Result<IntakeResult, IntakeError> {
    if request.sources.is_empty() {
        return Err(IntakeError::NoSources);
    }

    preflight_sources(&request.sources)?;

    let layout = data_dir.job(&request.job_id)?;
    let work_existed = layout.work_dir().exists();
    layout.create_work_tree()?;

    match finish_intake(&layout, profile, request) {
        Ok(res) => Ok(res),
        Err(err) => {
            if !work_existed {
                let _ = fs::remove_dir_all(layout.work_dir());
            }
            Err(err)
        }
    }
}

fn finish_intake(
    layout: &JobLayout,
    profile: &Profile,
    request: &IntakeRequest,
) -> Result<IntakeResult, IntakeError> {
    let ingested = ingest_sources(layout, &request.sources)?;
    let (brief, requirements, profile_bind) =
        build_brief_and_requirements(profile, request, &ingested);

    // Deterministically validate the generated requirements before committing to disk.
    let _ = Requirements::from_json_str(&requirements.to_json_string())?;

    let questions_file = QuestionsFile {
        schema_version: SCHEMA_VERSION,
        job_id: request.job_id.clone(),
        questions: brief.open_gaps.clone(),
    };

    write_atomic(&layout.framing_brief_path(), brief.to_markdown().as_bytes())?;
    requirements.write_to_file(&layout.requirements_path())?;
    profile_bind.write_to_job(layout)?;
    questions_file.write_to_file(&layout.questions_path())?;
    JobMeta::new(&request.job_id, now_epoch_secs()).write_to_job(layout)?;

    Ok(IntakeResult {
        layout: layout.clone(),
        brief,
        requirements,
        profile_bind,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceRole {
    CurrentAssignment,
    PriorExample,
}

impl SourceRole {
    const fn as_str(self) -> &'static str {
        match self {
            Self::CurrentAssignment => "current_assignment",
            Self::PriorExample => "prior_example",
        }
    }
}

#[derive(Clone, Debug)]
struct IngestedTextDoc {
    label: String,
    content: String,
}

struct IngestedSources {
    current_docs: Vec<IngestedTextDoc>,
    prior_examples: Vec<IngestedTextDoc>,
    unread_notes: Vec<(String, UnreadSourceKind, String)>,
    link_notes: Vec<String>,
}

/// Splits a file name into lowercase words, also where a small letter meets a capital.
fn name_words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for c in name.chars() {
        if !c.is_alphabetic() || (after_small && c.is_uppercase()) {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words
                .last_mut()
                .expect("never empty")
                .extend(c.to_lowercase());
        }
        after_small = c.is_lowercase();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// What a file name alone says about a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameHint {
    /// The homework itself, or its rubric.
    Assignment,
    /// Earlier work or a sample, never the homework.
    Example,
    /// Background reading such as a chapter or an article.
    Reading,
    /// Nothing either way.
    None,
}

/// Reads a role from a file name by whole words, so "Spreading" is not a reading and
/// "Reading Comprehension Worksheet" is homework.
#[must_use]
pub fn hint_from_name(name: &str) -> NameHint {
    let lower = name.to_lowercase();
    let words = name_words(name);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    let contains = |list: &[&str]| list.iter().any(|part| lower.contains(part));
    if contains(&["rubric", "assignment", "worksheet", "syllabus"])
        || has(&["prompt", "prompts", "current"])
    {
        return NameHint::Assignment;
    }
    let earlier = has(&["prior", "previous"]) || contains(&["old-draft", "old_draft", "old draft"]);
    if !earlier
        && (contains(&[
            "homework",
            "comprehension",
            "problem set",
            "problem-set",
            "problem_set",
        ]) || has(&[
            "question",
            "questions",
            "quiz",
            "exercise",
            "exercises",
            "practice",
        ]))
    {
        return NameHint::Assignment;
    }
    if earlier
        || has(&["example", "examples", "sample", "samples"])
        || contains(&["model-essay", "model_essay", "model essay"])
    {
        return NameHint::Example;
    }
    if contains(&["chapter", "textbook"])
        || has(&[
            "reading", "readings", "article", "articles", "excerpt", "excerpts",
        ])
    {
        return NameHint::Reading;
    }
    NameHint::None
}

fn classify_text_source_role(label: &str, content: &str) -> SourceRole {
    if hint_from_name(label) == NameHint::Example {
        return SourceRole::PriorExample;
    }

    for line in content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
    {
        let lower = line.to_ascii_lowercase();
        if lower.contains("prior example")
            || lower.contains("older sample")
            || lower.contains("prior sample")
            || lower.contains("previous submission")
            || lower.contains("sample essay")
            || lower.contains("sample paper")
            || lower.contains("example essay")
            || lower.contains("example submission")
            || lower.contains("for reference only")
            || lower.starts_with("old draft")
        {
            return SourceRole::PriorExample;
        }
    }

    SourceRole::CurrentAssignment
}

fn concise_io_reason(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        _ => err.to_string(),
    }
}

fn verify_regular_bounded_file(path: &Path, flag: &'static str) -> Result<(), IntakeError> {
    let meta = fs::metadata(path).map_err(|err| IntakeError::SourceFile {
        flag,
        path: path.to_path_buf(),
        reason: concise_io_reason(&err),
    })?;
    if !meta.is_file() {
        return Err(IntakeError::SourceFile {
            flag,
            path: path.to_path_buf(),
            reason: "not a regular file".into(),
        });
    }
    if meta.len() > MAX_INTAKE_FILE_BYTES {
        return Err(IntakeError::SourceFile {
            flag,
            path: path.to_path_buf(),
            reason: format!("exceeds maximum size of {MAX_INTAKE_FILE_BYTES} bytes"),
        });
    }
    Ok(())
}

fn preflight_sources(sources: &[IntakeSource]) -> Result<(), IntakeError> {
    for src in sources {
        match src {
            IntakeSource::TextFile(path) => {
                verify_regular_bounded_file(path, "--file")?;
                let _ = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--file",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
            }
            IntakeSource::PriorExampleFile(path) => {
                verify_regular_bounded_file(path, "--example")?;
                let _ = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--example",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
            }
            IntakeSource::ReadingFile(path) => {
                verify_regular_bounded_file(path, "--reading")?;
                let _ = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--reading",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
            }
            IntakeSource::UnreadFile { path, .. } => {
                verify_regular_bounded_file(path, "--attach")?;
                let _ = fs::File::open(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--attach",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
            }
            IntakeSource::PastedText { .. }
            | IntakeSource::PriorExampleText { .. }
            | IntakeSource::UnfetchedLink(_) => {}
        }
    }
    Ok(())
}

struct IngestAccumulator<'a> {
    layout: &'a JobLayout,
    current_docs: Vec<IngestedTextDoc>,
    prior_examples: Vec<IngestedTextDoc>,
    manifest_items: Vec<JsonValue>,
    unread_notes: Vec<(String, UnreadSourceKind, String)>,
    link_notes: Vec<String>,
    text_index: usize,
}

impl IngestAccumulator<'_> {
    fn record_text(
        &mut self,
        kind: &str,
        role: SourceRole,
        key_name: &str,
        key_value: String,
        label: String,
        content: String,
    ) -> Result<(), IntakeError> {
        self.text_index += 1;
        let prefix = match role {
            SourceRole::CurrentAssignment => "source",
            SourceRole::PriorExample => "example",
        };
        let file_name = format!("{prefix}-{:02}.txt", self.text_index);
        write_atomic(
            &self.layout.brief_dir().join(&file_name),
            content.as_bytes(),
        )?;
        let doc = IngestedTextDoc { label, content };
        match role {
            SourceRole::CurrentAssignment => self.current_docs.push(doc),
            SourceRole::PriorExample => self.prior_examples.push(doc),
        }
        self.manifest_items.push(JsonValue::Object(vec![
            ("kind".into(), JsonValue::string(kind)),
            ("role".into(), JsonValue::string(role.as_str())),
            (key_name.into(), JsonValue::string(key_value)),
            ("stored_as".into(), JsonValue::string(file_name)),
            ("readable".into(), JsonValue::Bool(true)),
        ]));
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn ingest_one(&mut self, idx: usize, src: &IntakeSource) -> Result<(), IntakeError> {
        match src {
            IntakeSource::TextFile(path) => {
                verify_regular_bounded_file(path, "--file")?;
                let content = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--file",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
                let label = file_label(path, "source.txt");
                let role = classify_text_source_role(&label, &content);
                self.record_text(
                    "text_file",
                    role,
                    "original",
                    path.to_string_lossy().into_owned(),
                    label,
                    content,
                )
            }
            IntakeSource::PastedText { label, content } => {
                let role = classify_text_source_role(label, content);
                self.record_text(
                    "pasted_text",
                    role,
                    "label",
                    label.clone(),
                    label.clone(),
                    content.clone(),
                )
            }
            IntakeSource::PriorExampleFile(path) => {
                verify_regular_bounded_file(path, "--example")?;
                let content = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--example",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
                let label = file_label(path, "example.txt");
                self.record_text(
                    "prior_example_file",
                    SourceRole::PriorExample,
                    "original",
                    path.to_string_lossy().into_owned(),
                    label,
                    content,
                )
            }
            IntakeSource::PriorExampleText { label, content } => self.record_text(
                "prior_example_text",
                SourceRole::PriorExample,
                "label",
                label.clone(),
                label.clone(),
                content.clone(),
            ),
            IntakeSource::ReadingFile(path) => {
                verify_regular_bounded_file(path, "--reading")?;
                let content = fs::read_to_string(path).map_err(|err| IntakeError::SourceFile {
                    flag: "--reading",
                    path: path.clone(),
                    reason: concise_io_reason(&err),
                })?;
                let orig_name = file_label(path, "reading.txt");
                let safe_name = sanitize_attachment_name(idx + 1, &orig_name);
                let stored_name = format!("reading-{safe_name}");
                write_atomic(
                    &self.layout.brief_dir().join(&stored_name),
                    content.as_bytes(),
                )?;
                let title = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Provided Reading")
                    .replace(['_', '-'], " ");
                self.manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string("provided_reading")),
                    ("role".into(), JsonValue::string("provided_reading")),
                    ("title".into(), JsonValue::string(title)),
                    ("original".into(), JsonValue::string(orig_name)),
                    ("stored_as".into(), JsonValue::string(stored_name)),
                    ("readable".into(), JsonValue::Bool(true)),
                ]));
                Ok(())
            }
            IntakeSource::UnreadFile { path, kind } => {
                verify_regular_bounded_file(path, "--attach")?;
                let orig_name = file_label(path, "attachment");
                let safe_name = sanitize_attachment_name(idx + 1, &orig_name);
                fs::copy(path, self.layout.brief_dir().join(&safe_name)).map_err(|err| {
                    IntakeError::SourceFile {
                        flag: "--attach",
                        path: path.clone(),
                        reason: concise_io_reason(&err),
                    }
                })?;
                let orig_display = path.to_string_lossy().into_owned();
                self.unread_notes
                    .push((safe_name.clone(), *kind, orig_display.clone()));
                self.manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string(kind.as_str())),
                    ("original".into(), JsonValue::string(orig_display)),
                    ("stored_as".into(), JsonValue::string(safe_name)),
                    ("readable".into(), JsonValue::Bool(false)),
                ]));
                Ok(())
            }
            IntakeSource::UnfetchedLink(url) => {
                self.link_notes.push(url.clone());
                self.manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string("link")),
                    ("url".into(), JsonValue::string(url)),
                    ("fetched".into(), JsonValue::Bool(false)),
                ]));
                Ok(())
            }
        }
    }
}

/// Returns `true` when `path` has a plain-text, Markdown, structured data, or source-code
/// extension that can be auto-ingested as a readable `ProvidedReading` during intake.
#[must_use]
pub fn is_plain_text_reading_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        ext.as_deref(),
        Some(
            "txt"
                | "md"
                | "markdown"
                | "csv"
                | "tsv"
                | "json"
                | "html"
                | "htm"
                | "tex"
                | "rst"
                | "py"
                | "rs"
                | "js"
                | "ts"
                | "c"
                | "cpp"
                | "h"
                | "hpp"
                | "java"
                | "sql"
                | "yaml"
                | "yml"
                | "toml"
        )
    )
}

fn file_label(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback)
        .to_owned()
}

fn ingest_sources(
    layout: &JobLayout,
    sources: &[IntakeSource],
) -> Result<IngestedSources, IntakeError> {
    let mut acc = IngestAccumulator {
        layout,
        current_docs: Vec::new(),
        prior_examples: Vec::new(),
        manifest_items: Vec::new(),
        unread_notes: Vec::new(),
        link_notes: Vec::new(),
        text_index: 0,
    };

    for (idx, src) in sources.iter().enumerate() {
        acc.ingest_one(idx, src)?;
    }

    let manifest = JsonValue::Object(vec![
        ("schema_version".into(), JsonValue::u64(SCHEMA_VERSION)),
        ("sources".into(), JsonValue::Array(acc.manifest_items)),
    ]);
    write_atomic(
        &layout.brief_dir().join("sources-manifest.json"),
        manifest.to_pretty_string().as_bytes(),
    )?;

    Ok(IngestedSources {
        current_docs: acc.current_docs,
        prior_examples: acc.prior_examples,
        unread_notes: acc.unread_notes,
        link_notes: acc.link_notes,
    })
}

fn append_source_text(combined: &mut String, part: &str) {
    if !combined.is_empty() {
        combined.push_str("\n\n");
    }
    combined.push_str(part);
}

fn rubric_signature(criteria: &[RubricCriterion]) -> Vec<(String, String, String)> {
    criteria
        .iter()
        .map(|c| {
            (
                c.name.trim().to_ascii_lowercase(),
                c.weight
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase(),
                c.description.trim().to_ascii_lowercase(),
            )
        })
        .collect()
}

fn summarize_rubric_criteria(rubric: &[RubricCriterion]) -> String {
    rubric
        .iter()
        .map(|r| match &r.weight {
            Some(w) => format!("{} ({w})", r.name),
            None => r.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn resolve_authoritative_rubric(
    docs: &[IngestedTextDoc],
    open_gaps: &mut Vec<OpenGap>,
) -> (Vec<RubricCriterion>, Option<String>, BriefSlot) {
    let mut found: Vec<(String, Vec<RubricCriterion>)> = Vec::new();
    for doc in docs {
        let parsed = parse_rubric_table(&doc.content);
        if !parsed.is_empty() {
            found.push((doc.label.clone(), parsed));
        }
    }
    if found.is_empty() {
        let slot = build_rubric_slot(open_gaps, &[], None);
        return (Vec::new(), None, slot);
    }

    let mut distinct: Vec<(Vec<String>, Vec<RubricCriterion>)> = Vec::new();
    for (label, criteria) in found {
        let sig = rubric_signature(&criteria);
        if let Some((labels, _)) = distinct
            .iter_mut()
            .find(|(_, existing)| rubric_signature(existing) == sig)
        {
            if !labels.contains(&label) {
                labels.push(label);
            }
        } else {
            distinct.push((vec![label], criteria));
        }
    }

    if let [(labels, criteria)] = distinct.as_slice() {
        let source_label = labels.join(", ");
        let slot = build_rubric_slot(open_gaps, criteria, Some(&source_label));
        return (criteria.clone(), Some(source_label), slot);
    }

    let choices: Vec<String> = distinct
        .iter()
        .map(|(labels, criteria)| {
            format!(
                "{}: {}",
                labels.join("/"),
                summarize_rubric_criteria(criteria)
            )
        })
        .collect();
    push_gap(
        open_gaps,
        "rubric_conflict",
        "Conflicting rubrics were found across current assignment sources. Which exact rubric governs this assignment?"
            .into(),
        format!(
            "Multiple authoritative sources define different rubric criteria ({}). Neither was silently preferred.",
            choices.join(" vs. ")
        ),
        choices.clone(),
    );
    let slot = BriefSlot::missing(format!(
        "Conflicting rubrics across current sources ({}); resolve before QA.",
        choices.join(" vs. ")
    ));
    (Vec::new(), None, slot)
}

fn resolve_authoritative_citations(
    docs: &[IngestedTextDoc],
    open_gaps: &mut Vec<OpenGap>,
) -> (Option<String>, bool) {
    let mut per_doc: Vec<(String, String)> = Vec::new();
    for doc in docs {
        let styles = detect_citation_styles(&doc.content);
        for style in styles {
            let s = style.as_str().to_owned();
            if !per_doc.iter().any(|(l, st)| l == &doc.label && st == &s) {
                per_doc.push((doc.label.clone(), s));
            }
        }
    }
    let mut unique_styles: Vec<String> = Vec::new();
    for (_, st) in &per_doc {
        if !unique_styles.contains(st) {
            unique_styles.push(st.clone());
        }
    }
    unique_styles.sort();

    if unique_styles.is_empty() {
        return (None, false);
    }
    if unique_styles.len() == 1 {
        return (unique_styles.into_iter().next(), false);
    }

    // Multiple distinct citation styles across authoritative current sources -> surface conflict.
    let mut choices: Vec<String> = per_doc
        .iter()
        .map(|(label, style)| format!("{style} (from {label})"))
        .collect();
    choices.sort();
    choices.dedup();
    push_gap(
        open_gaps,
        "citation_style_conflict",
        "Conflicting citation styles were found across current assignment sources. Which citation style applies?"
            .into(),
        format!(
            "Current sources disagree on citation format ({}). Confirm which style governs.",
            choices.join(" vs. ")
        ),
        choices,
    );
    (None, true)
}

fn intervals_conflict(a: (Option<u64>, Option<u64>), b: (Option<u64>, Option<u64>)) -> bool {
    let a_lo = a.0.unwrap_or(0);
    let a_hi = a.1.unwrap_or(u64::MAX);
    let b_lo = b.0.unwrap_or(0);
    let b_hi = b.1.unwrap_or(u64::MAX);
    a_lo > b_hi || b_lo > a_hi
}

fn merge_compatible_range(
    a: (Option<u64>, Option<u64>),
    b: (Option<u64>, Option<u64>),
) -> (Option<u64>, Option<u64>) {
    let lo = match (a.0, b.0) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    };
    let hi = match (a.1, b.1) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    };
    (lo, hi)
}

fn describe_numeric_range(lo: Option<u64>, hi: Option<u64>, unit: &str) -> String {
    match (lo, hi) {
        (Some(a), Some(b)) if a == b => format!("{a} {unit}"),
        (Some(a), Some(b)) => format!("{a}-{b} {unit}"),
        (Some(a), None) => format!("at least {a} {unit}"),
        (None, Some(b)) => format!("up to {b} {unit}"),
        (None, None) => format!("unspecified {unit}"),
    }
}

fn resolve_authoritative_bounds(
    docs: &[IngestedTextDoc],
    open_gaps: &mut Vec<OpenGap>,
) -> (crate::helpers::LengthBounds, bool) {
    let mut word_entries: Vec<(String, Option<u64>, Option<u64>)> = Vec::new();
    let mut page_entries: Vec<(String, Option<u64>, Option<u64>)> = Vec::new();
    for doc in docs {
        let b = extract_length_bounds(&doc.content);
        if b.word_min.is_some() || b.word_max.is_some() {
            word_entries.push((doc.label.clone(), b.word_min, b.word_max));
        }
        if b.page_min.is_some() || b.page_max.is_some() {
            page_entries.push((doc.label.clone(), b.page_min, b.page_max));
        }
    }

    let mut word_conflict = false;
    let mut resolved_word: (Option<u64>, Option<u64>) = (None, None);
    for (_, lo, hi) in &word_entries {
        if resolved_word.0.is_none() && resolved_word.1.is_none() {
            resolved_word = (*lo, *hi);
        } else if intervals_conflict(resolved_word, (*lo, *hi)) {
            word_conflict = true;
            break;
        } else {
            resolved_word = merge_compatible_range(resolved_word, (*lo, *hi));
        }
    }

    let mut page_conflict = false;
    let mut resolved_page: (Option<u64>, Option<u64>) = (None, None);
    for (_, lo, hi) in &page_entries {
        if resolved_page.0.is_none() && resolved_page.1.is_none() {
            resolved_page = (*lo, *hi);
        } else if intervals_conflict(resolved_page, (*lo, *hi)) {
            page_conflict = true;
            break;
        } else {
            resolved_page = merge_compatible_range(resolved_page, (*lo, *hi));
        }
    }

    if word_conflict {
        resolved_word = (None, None);
        let choices: Vec<String> = word_entries
            .iter()
            .map(|(l, lo, hi)| format!("{} (from {l})", describe_numeric_range(*lo, *hi, "words")))
            .collect();
        push_gap(
            open_gaps,
            "length_conflict",
            "Conflicting word-count requirements were found across current assignment sources. Which length governs?"
                .into(),
            format!(
                "Current sources specify incompatible word limits ({}). Neither was silently preferred.",
                choices.join(" vs. ")
            ),
            choices,
        );
    }
    if page_conflict {
        resolved_page = (None, None);
        let choices: Vec<String> = page_entries
            .iter()
            .map(|(l, lo, hi)| format!("{} (from {l})", describe_numeric_range(*lo, *hi, "pages")))
            .collect();
        push_gap(
            open_gaps,
            "length_conflict",
            "Conflicting page-count requirements were found across current assignment sources. Which length governs?"
                .into(),
            format!(
                "Current sources specify incompatible page limits ({}). Neither was silently preferred.",
                choices.join(" vs. ")
            ),
            choices,
        );
    }

    (
        crate::helpers::LengthBounds {
            word_min: resolved_word.0,
            word_max: resolved_word.1,
            page_min: resolved_page.0,
            page_max: resolved_page.1,
        },
        word_conflict || page_conflict,
    )
}

fn push_gap(
    open_gaps: &mut Vec<OpenGap>,
    field: &str,
    question: String,
    context: String,
    choices: Vec<String>,
) {
    let id = format!("Q{}", open_gaps.len() + 1);
    open_gaps.push(OpenGap {
        id,
        field: field.to_owned(),
        question,
        context,
        choices,
        answer: None,
    });
}

fn canonical_authoritative_docs(ingested: &IngestedSources) -> (Vec<IngestedTextDoc>, String) {
    let mut sorted_current = ingested.current_docs.clone();
    sorted_current.sort_by(|a, b| {
        a.label
            .cmp(&b.label)
            .then_with(|| a.content.cmp(&b.content))
    });
    let mut authoritative_text = String::new();
    for doc in &sorted_current {
        append_source_text(&mut authoritative_text, &doc.content);
    }
    (sorted_current, authoritative_text)
}

fn resolve_format_and_bounds(
    text: &str,
    headings: &[crate::helpers::Heading],
    sorted_current: &[IngestedTextDoc],
    header_slots: &crate::helpers::HeaderSlots,
    profile_bind: &ProfileBind,
    open_gaps: &mut Vec<OpenGap>,
) -> (FormatRules, BriefSlot, crate::helpers::LengthBounds, bool) {
    let (citation_from_docs, citation_conflict) =
        resolve_authoritative_citations(sorted_current, open_gaps);
    let (citation_style, style_from_profile) = if citation_from_docs.is_some() || citation_conflict
    {
        (citation_from_docs, false)
    } else if let Some(pref) = profile_bind.style_guide.clone() {
        (Some(pref), true)
    } else {
        (None, false)
    };
    let (bounds, length_conflict) = resolve_authoritative_bounds(sorted_current, open_gaps);
    let (format_rules, mut formatting_slot) = extract_format_rules_and_slot(
        text,
        headings,
        citation_style,
        citation_conflict,
        header_slots,
        bounds,
    );
    if style_from_profile {
        let note = "Default style guide inferred from bound profile (assignment was silent).";
        formatting_slot.note = Some(match formatting_slot.note {
            Some(existing) => format!("{existing} {note}"),
            None => note.into(),
        });
    }
    (format_rules, formatting_slot, bounds, length_conflict)
}

fn build_brief_and_requirements(
    profile: &Profile,
    request: &IntakeRequest,
    ingested: &IngestedSources,
) -> (FramingBrief, Requirements, ProfileBind) {
    let (sorted_current, authoritative_text) = canonical_authoritative_docs(ingested);
    let text = authoritative_text.as_str();
    let headings = extract_headings(text);
    let title = infer_title(&headings, text, &request.job_id);
    let crate::questions::Sheet { tasks, has_more } = crate::questions::find(text);
    let header_slots = detect_header_slots(text);
    let (course_from_text, unit_from_text) = extract_course_and_unit(text);
    let output_mode = detect_output_mode(text);
    let output_mode_status = if output_mode.is_some() {
        SlotStatus::Inferred
    } else {
        SlotStatus::Missing
    };
    let doc_level = extract_expected_level(text);
    let profile_bind = profile.bind_with_assignment_level(
        request.today,
        request.explicit_date.as_deref(),
        header_slots.detected_date_format.as_deref(),
        course_from_text.as_deref(),
        doc_level.clone(),
        request.level_override.clone(),
    );

    let mut open_gaps = Vec::new();
    record_unread_and_link_gaps(&mut open_gaps, &ingested.unread_notes, &ingested.link_notes);
    let course_and_unit = build_course_slot(
        &mut open_gaps,
        course_from_text.as_deref(),
        unit_from_text.as_deref(),
        profile.course.as_deref(),
    );
    if output_mode.is_none() {
        push_gap(
            &mut open_gaps,
            "output_mode",
            "Should the deliverable be a filled worksheet/form, a composed essay/paper, or both?"
                .into(),
            "No explicit fill or compose cues were found in the assignment text.".into(),
            vec!["fill".into(), "compose".into(), "both".into()],
        );
    }

    let instructor_ask_and_why = build_ask_slot(&mut open_gaps, extract_explicit_ask(text, &tasks));
    let (rubric, rubric_source, rubric_slot) =
        resolve_authoritative_rubric(&sorted_current, &mut open_gaps);
    let (format_rules, formatting_slot, bounds, length_conflict) = resolve_format_and_bounds(
        text,
        &headings,
        &sorted_current,
        &header_slots,
        &profile_bind,
        &mut open_gaps,
    );
    let expected_level =
        build_level_slot(&mut open_gaps, doc_level.as_ref(), profile, &profile_bind);
    let prior_materials = build_prior_materials_slot(text, &ingested.prior_examples);
    let due_date_slot = build_due_date_slot(&mut open_gaps, extract_due_date(text));
    let length_slot = if length_conflict {
        BriefSlot::missing(
            "Conflicting length limits across current assignment sources; confirm which applies.",
        )
    } else {
        build_length_slot(&mut open_gaps, bounds, output_mode, tasks.len())
    };
    let implied_requirements =
        build_implied_slot(output_mode, &format_rules, &profile_bind, &rubric);
    let route_context_disclosure = profile_bind
        .route_context_disclosure(format_rules.citation_style.as_deref())
        .summary_text();

    let brief = FramingBrief {
        job_id: request.job_id.clone(),
        title: title.clone(),
        output_mode,
        output_mode_status,
        course_and_unit,
        instructor_ask_and_why,
        rubric: rubric_slot,
        formatting_rules: formatting_slot,
        expected_level,
        prior_materials,
        due_date: due_date_slot,
        length: length_slot,
        implied_requirements,
        route_context_disclosure,
        open_gaps: open_gaps.clone(),
    };
    let requirements = Requirements {
        schema_version: SCHEMA_VERSION,
        job_id: request.job_id.clone(),
        title,
        output_mode,
        output_mode_status,
        tasks,
        rubric,
        rubric_source,
        format_rules,
        open_gaps,
        has_more_questions: has_more,
    };
    (brief, requirements, profile_bind)
}

fn build_prior_materials_slot(text: &str, prior_examples: &[IngestedTextDoc]) -> BriefSlot {
    let mut parts = Vec::new();
    if !prior_examples.is_empty() {
        let mut labels: Vec<&str> = prior_examples.iter().map(|d| d.label.as_str()).collect();
        labels.sort_unstable();
        parts.push(format!(
            "Attached prior example(s) (non-governing): {}",
            labels.join(", ")
        ));
    }
    if let Some(m) = extract_prior_materials(text) {
        parts.push(m);
    }
    if parts.is_empty() {
        BriefSlot::missing("No prior work or course reading named in the prompt.")
    } else {
        BriefSlot::quoted(
            parts.join("; "),
            Some(
                "Prior examples stay informational and never override the current assignment rubric or format rules."
                    .into(),
            ),
        )
    }
}

fn extract_format_rules_and_slot(
    text: &str,
    headings: &[crate::helpers::Heading],
    citation_style: Option<String>,
    citation_conflict: bool,
    header_slots: &crate::helpers::HeaderSlots,
    bounds: crate::helpers::LengthBounds,
) -> (FormatRules, BriefSlot) {
    let format_rules = FormatRules {
        citation_style,
        word_count_min: bounds.word_min,
        word_count_max: bounds.word_max,
        page_count_min: bounds.page_min,
        page_count_max: bounds.page_max,
        header_required: header_slots.has_header_block,
        name_slot: header_slots.has_name_slot,
        date_slot: header_slots.has_date_slot,
        date_format: header_slots.detected_date_format.clone(),
        required_headings: extract_required_headings(text, headings),
    };
    let mut slot = build_formatting_slot(&format_rules, &header_slots.slots);
    if citation_conflict {
        let note =
            "Citation style conflict across current assignment sources requires confirmation.";
        slot.note = Some(match slot.note {
            Some(existing) => format!("{existing} {note}"),
            None => note.into(),
        });
    }
    (format_rules, slot)
}

fn build_implied_slot(
    output_mode: Option<OutputMode>,
    format_rules: &FormatRules,
    profile_bind: &ProfileBind,
    rubric: &[RubricCriterion],
) -> BriefSlot {
    let implied_items =
        collect_implied_requirements(output_mode, format_rules, profile_bind, rubric);
    if implied_items.is_empty() {
        BriefSlot::missing("None deterministically inferred in Wave 1.")
    } else {
        BriefSlot::inferred(
            implied_items.join("; "),
            Some("Derived deterministically from formatting cues and profile locale.".into()),
        )
    }
}

fn record_unread_and_link_gaps(
    open_gaps: &mut Vec<OpenGap>,
    unread_notes: &[(String, UnreadSourceKind, String)],
    link_notes: &[String],
) {
    for (stored_as, kind, original) in unread_notes {
        push_gap(
            open_gaps,
            "unread_source",
            format!(
                "Provide text or a transcription for unread {} source '{stored_as}'.",
                kind.as_str()
            ),
            format!(
                "Saved unmodified copy of '{original}' in brief/{stored_as}; Wave 1 does not parse images or PDFs."
            ),
            vec![],
        );
    }
    for url in link_notes {
        push_gap(
            open_gaps,
            "unfetched_link",
            format!("Paste the relevant assignment text from link '{url}'."),
            "Recorded link in brief/sources-manifest.json without fetching (network fetch is off in Wave 1).".into(),
            vec![],
        );
    }
}

fn build_course_slot(
    open_gaps: &mut Vec<OpenGap>,
    course: Option<&str>,
    unit: Option<&str>,
    profile_course: Option<&str>,
) -> BriefSlot {
    match (course, unit) {
        (Some(c), Some(u)) => BriefSlot::quoted(
            format!("Course: {c}; Unit: {u}"),
            Some("Quoted from assignment headers.".into()),
        ),
        (Some(c), None) => BriefSlot::quoted(
            format!("Course: {c}"),
            Some("Course quoted from assignment; unit not stated.".into()),
        ),
        (None, Some(u)) => profile_course.map_or_else(
            || {
                BriefSlot::quoted(
                    format!("Unit: {u}"),
                    Some("Unit quoted from assignment; course not stated.".into()),
                )
            },
            |pc| {
                BriefSlot::inferred(
                    format!("Course: {pc} (from profile); Unit: {u} (quoted)"),
                    Some("Course filled from bound profile; unit quoted from assignment.".into()),
                )
            },
        ),
        (None, None) => {
            if let Some(pc) = profile_course {
                BriefSlot::inferred(
                    format!("Course: {pc}"),
                    Some("Filled from bound profile; no unit stated in assignment.".into()),
                )
            } else {
                push_gap(
                    open_gaps,
                    "course_and_unit",
                    "What course and unit is this assignment for?".into(),
                    "Neither the assignment text nor the bound profile names a course.".into(),
                    vec![],
                );
                BriefSlot::missing("Not stated in assignment or profile.")
            }
        }
    }
}

fn build_ask_slot(open_gaps: &mut Vec<OpenGap>, explicit_ask: Option<String>) -> BriefSlot {
    if let Some(ask) = explicit_ask {
        BriefSlot::quoted(
            ask,
            Some("Prompt wording quoted directly; underlying instructor intent requires model framing or user clarification if unclear.".into()),
        )
    } else {
        push_gap(
            open_gaps,
            "instructor_ask_and_why",
            "What is the main task or question the instructor wants answered?".into(),
            "No explicit prompt sentence or numbered tasks could be extracted from the readable text.".into(),
            vec![],
        );
        BriefSlot::missing("No readable prompt task found.")
    }
}

fn build_rubric_slot(
    open_gaps: &mut Vec<OpenGap>,
    rubric: &[RubricCriterion],
    rubric_source: Option<&str>,
) -> BriefSlot {
    if rubric.is_empty() {
        push_gap(
            open_gaps,
            "rubric",
            "Is there a grading rubric or scoring breakdown you can share?".into(),
            "No rubric table or criteria list was found in the assignment text.".into(),
            vec!["No rubric provided".into(), "Will paste rubric".into()],
        );
        BriefSlot::missing("No rubric found in sources (never invented).")
    } else {
        let summary = summarize_rubric_criteria(rubric);
        let note = match rubric_source {
            Some(src) => format!("Extracted deterministically from current rubric source '{src}'."),
            None => "Extracted deterministically from rubric table/list.".into(),
        };
        BriefSlot::quoted(format!("{} criteria: {summary}", rubric.len()), Some(note))
    }
}

fn build_level_slot(
    open_gaps: &mut Vec<OpenGap>,
    doc_level: Option<&EducationLevel>,
    profile: &Profile,
    profile_bind: &ProfileBind,
) -> BriefSlot {
    let resolution = profile_bind.level_resolution();

    if resolution.job_override.is_some() {
        let note = resolution.conflict.clone().unwrap_or_else(|| {
            format!(
                "Using explicit per-job override; saved profile '{}' (default: {}) is unchanged.",
                profile.id,
                profile.level.as_canonical()
            )
        });
        return BriefSlot::quoted(resolution.summary_line(), Some(note));
    }

    let Some(doc_level) = doc_level.filter(|l| !l.is_unspecified()) else {
        if resolution.effective.is_unspecified() {
            return BriefSlot::missing(format!(
                "Neither the assignment nor profile '{}' states a level (left unspecified; never defaulted to grade-10).",
                profile.id
            ));
        }
        return BriefSlot::inferred(
            format!(
                "{} (profile default from '{}')",
                resolution.effective.as_canonical(),
                profile.id
            ),
            Some("Assignment did not state a level; using saved profile default.".into()),
        );
    };

    if profile.level.is_unspecified() {
        return BriefSlot::quoted(
            format!(
                "{} (assignment requirement; profile '{}' default is unspecified)",
                doc_level.as_canonical(),
                profile.id
            ),
            Some(
                "Using assignment-stated level for this job without changing the saved profile."
                    .into(),
            ),
        );
    }

    if doc_level.is_equivalent_to(&profile.level) {
        BriefSlot::quoted(
            format!(
                "{} (matches profile '{}' default '{}')",
                doc_level.as_canonical(),
                profile.id,
                profile.level.as_canonical()
            ),
            Some("Stated in assignment and aligned with saved profile default.".into()),
        )
    } else {
        push_gap(
            open_gaps,
            "expected_level",
            format!(
                "Assignment states '{}' while saved profile '{}' defaults to '{}'. Keep the profile default or apply a per-job override?",
                doc_level.as_canonical(),
                profile.id,
                profile.level.as_canonical()
            ),
            "Setting a per-job override applies to this assignment only and never modifies your saved profile.".into(),
            vec![
                format!("Use profile ({})", profile.level.as_canonical()),
                format!("Override to assignment ({})", doc_level.as_canonical()),
            ],
        );
        BriefSlot::quoted(
            resolution.summary_line(),
            Some("Level conflict flagged for confirmation; saved profile is unchanged.".into()),
        )
    }
}

fn build_due_date_slot(open_gaps: &mut Vec<OpenGap>, due_date: Option<String>) -> BriefSlot {
    if let Some(due) = due_date {
        BriefSlot::quoted(due, Some("Quoted from explicit due-date line.".into()))
    } else {
        push_gap(
            open_gaps,
            "due_date",
            "When is this assignment due?".into(),
            "No due date was stated in the assignment text.".into(),
            vec![],
        );
        BriefSlot::missing("No due date found in sources.")
    }
}

fn build_length_slot(
    open_gaps: &mut Vec<OpenGap>,
    bounds: crate::helpers::LengthBounds,
    output_mode: Option<OutputMode>,
    task_count: usize,
) -> BriefSlot {
    if let Some(desc) = format_length_summary(bounds) {
        BriefSlot::quoted(
            desc,
            Some("Quoted from explicit length specification.".into()),
        )
    } else if matches!(output_mode, Some(OutputMode::Fill | OutputMode::Both)) && task_count > 0 {
        BriefSlot::inferred(
            format!("{task_count} numbered worksheet/problem items to complete"),
            Some("Length follows the exact numbered items rather than an essay word quota.".into()),
        )
    } else {
        push_gap(
            open_gaps,
            "length",
            "Is there a target word count, page count, or length requirement?".into(),
            "No word or page limit was found in the assignment text.".into(),
            vec![],
        );
        BriefSlot::missing("No length requirement found in sources.")
    }
}

/// Records a user answer for a question ID in `questions.json` and updates `requirements.json`
/// (including setting `output_mode` if answering an `output_mode` gap).
///
/// # Errors
///
/// Returns [`IntakeError`] if the job or question ID does not exist or the answer is invalid.
pub fn answer_question(
    data_dir: &DataDir,
    job_id: &str,
    question_id: &str,
    answer: &str,
) -> Result<OpenGap, IntakeError> {
    let layout = data_dir.job(job_id)?;
    if !layout.work_dir().exists() || !layout.requirements_path().is_file() {
        return Err(IntakeError::JobNotFound(job_id.to_owned()));
    }
    let mut qfile = QuestionsFile::read_from_file(&layout.questions_path())?;
    let mut reqs = Requirements::read_from_file(&layout.requirements_path())?;

    let mut updated: Option<OpenGap> = None;
    for q in &mut qfile.questions {
        if q.id == question_id {
            q.answer = Some(answer.trim().to_owned());
            updated = Some(q.clone());
            break;
        }
    }
    let Some(answered) = updated else {
        return Err(IntakeError::QuestionNotFound(question_id.to_owned()));
    };

    for gap in &mut reqs.open_gaps {
        if gap.id == question_id {
            gap.answer = Some(answer.trim().to_owned());
        }
    }

    if answered.field == "output_mode" {
        let mode = OutputMode::parse(&answer.trim().to_ascii_lowercase())?;
        reqs.output_mode = Some(mode);
        reqs.output_mode_status = SlotStatus::Quoted;
    } else if answered.field == "citation_style_conflict" {
        let chosen = detect_citation_styles(answer)
            .into_iter()
            .next()
            .map_or_else(|| answer.trim().to_owned(), |c| c.as_str().to_owned());
        if !chosen.is_empty() {
            reqs.format_rules.citation_style = Some(chosen);
        }
    } else if answered.field == "expected_level"
        && let Ok(mut bind) = ProfileBind::read_from_job(&layout)
    {
        let trimmed = answer.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("use profile") {
            bind.level_override = None;
        } else if lower.starts_with("override to assignment") {
            bind.level_override = bind.assignment_level.clone();
        } else {
            let parsed = EducationLevel::parse(trimmed)?;
            bind.level_override = (!parsed.is_unspecified()).then_some(parsed);
        }
        bind.write_to_job(&layout)?;
    }

    qfile.write_to_file(&layout.questions_path())?;
    reqs.write_to_file(&layout.requirements_path())?;
    if layout.meta_path().exists() {
        let _ = crate::retention::refresh_job_meta(data_dir, job_id, now_epoch_secs());
    }

    Ok(answered)
}

fn sanitize_attachment_name(index: usize, raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_start_matches('.');
    if trimmed.is_empty() {
        return format!("attachment-{index:02}.bin");
    }
    let (stem, ext) = match trimmed.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 16 => (s, Some(e)),
        _ => (trimmed, None),
    };
    let short_stem: String = stem.chars().take(120).collect();
    match ext {
        Some(e) => format!("attachment-{index:02}-{short_stem}.{e}"),
        None => format!("attachment-{index:02}-{short_stem}"),
    }
}

fn infer_title(headings: &[crate::helpers::Heading], text: &str, fallback_id: &str) -> String {
    if let Some(first) = headings.first() {
        return first.text.clone();
    }
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("title:") {
            let offset = trimmed.len() - rest.len();
            let val = trimmed[offset..].trim();
            if !val.is_empty() {
                return val.to_owned();
            }
        }
        if let Some(rest) = lower.strip_prefix("assignment:") {
            let offset = trimmed.len() - rest.len();
            let val = trimmed[offset..].trim();
            if !val.is_empty() {
                return val.to_owned();
            }
        }
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.contains(':') && trimmed.len() <= 100 {
            return trimmed.to_owned();
        }
    }
    fallback_id.to_owned()
}

fn extract_prior_materials(text: &str) -> Option<String> {
    let mut refs = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("readings:")
            || lower.starts_with("reading:")
            || lower.starts_with("textbook:")
            || lower.starts_with("materials:")
            || lower.starts_with("prior work:")
            || lower.starts_with("sources:")
        {
            refs.push(trimmed.to_owned());
        }
    }
    if refs.is_empty() {
        None
    } else {
        Some(refs.join(" | "))
    }
}

fn extract_explicit_ask(text: &str, tasks: &[RequirementTask]) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        for prefix in [
            "prompt:",
            "instructions:",
            "directions:",
            "objective:",
            "goal:",
        ] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let offset = trimmed.len() - rest.len();
                let val = trimmed[offset..].trim();
                if !val.is_empty() {
                    return Some(val.to_owned());
                }
            }
        }
    }
    if !tasks.is_empty() {
        let list = tasks
            .iter()
            .take(3)
            .map(|t| {
                let label = t
                    .label
                    .as_ref()
                    .map_or_else(|| t.number.to_string(), ToString::to_string);
                format!("{label}. {}", t.description)
            })
            .collect::<Vec<_>>()
            .join(" ");
        return Some(list);
    }
    // Fallback: first substantive prose line (> 25 chars, not a key-value header or table row).
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.len() > 25
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('|')
            && !trimmed.contains("____")
            && !is_metadata_line(trimmed)
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

fn is_metadata_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "course:",
        "class:",
        "unit:",
        "due:",
        "due date:",
        "name:",
        "date:",
        "instructor:",
        "teacher:",
        "level:",
        "grade:",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn extract_required_headings(text: &str, headings: &[crate::helpers::Heading]) -> Vec<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        for prefix in ["required sections:", "sections:", "required headings:"] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let offset = trimmed.len() - rest.len();
                let vals: Vec<String> = trimmed[offset..]
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if !vals.is_empty() {
                    return vals;
                }
            }
        }
    }
    headings
        .iter()
        .filter(|h| h.level >= 2 && !h.text.to_ascii_lowercase().contains("rubric"))
        .map(|h| h.text.clone())
        .collect()
}

fn build_formatting_slot(rules: &FormatRules, slots: &[String]) -> BriefSlot {
    let mut parts = Vec::new();
    if let Some(style) = &rules.citation_style {
        parts.push(format!("Citation style: {style}"));
    }
    if rules.header_required {
        parts.push("Header required".into());
    }
    if !slots.is_empty() {
        parts.push(format!("Header/form slots: {}", slots.join(", ")));
    }
    if let Some(df) = &rules.date_format {
        parts.push(format!("Date format: {df}"));
    }
    if !rules.required_headings.is_empty() {
        parts.push(format!("Sections: {}", rules.required_headings.join(", ")));
    }

    if parts.is_empty() {
        BriefSlot::missing("No explicit formatting rules detected.")
    } else {
        BriefSlot::quoted(
            parts.join("; "),
            Some("Detected deterministically from assignment text.".into()),
        )
    }
}

fn format_length_summary(bounds: crate::helpers::LengthBounds) -> Option<String> {
    let mut parts = Vec::new();
    match (bounds.word_min, bounds.word_max) {
        (Some(min), Some(max)) if min == max => parts.push(format!("{min} words")),
        (Some(min), Some(max)) => parts.push(format!("{min}-{max} words")),
        (Some(min), None) => parts.push(format!("at least {min} words")),
        (None, Some(max)) => parts.push(format!("up to {max} words")),
        (None, None) => {}
    }
    match (bounds.page_min, bounds.page_max) {
        (Some(min), Some(max)) if min == max => parts.push(format!("{min} pages")),
        (Some(min), Some(max)) => parts.push(format!("{min}-{max} pages")),
        (Some(min), None) => parts.push(format!("at least {min} pages")),
        (None, Some(max)) => parts.push(format!("up to {max} pages")),
        (None, None) => {}
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

fn collect_implied_requirements(
    mode: Option<OutputMode>,
    rules: &FormatRules,
    bind: &ProfileBind,
    rubric: &[RubricCriterion],
) -> Vec<String> {
    let mut items = Vec::new();
    if rules.name_slot || rules.header_required {
        items.push(format!(
            "Fill name as '{}' from bound profile",
            bind.display_name
        ));
    }
    if rules.date_slot || rules.header_required {
        items.push(format!(
            "Fill date as '{}' ({})",
            bind.resolved_date,
            bind.date_source.as_str()
        ));
    }
    if mode == Some(OutputMode::Compose) && rules.citation_style.is_some() {
        // Readings can be added after intake. With none, a model asked for a list invents entries.
        items.push(
            "If readings were supplied, add a Works Cited / References section in the citation style that lists only them. If none were, leave it out and write [add your source] where a source is needed"
                .into(),
        );
    }
    if !rubric.is_empty() {
        items.push(format!(
            "Address all {} rubric criteria with traceable evidence",
            rubric.len()
        ));
    }
    items
}

/// Errors returned by Stage 1 intake and question answering.
#[derive(Debug)]
pub enum IntakeError {
    /// No input sources were provided.
    NoSources,
    /// Target job was not found on disk.
    JobNotFound(String),
    /// Missing or unreadable input source file.
    SourceFile {
        /// CLI flag associated with the source (`--file`, `--example`, `--attach`).
        flag: &'static str,
        /// Path provided by the caller.
        path: PathBuf,
        /// Concise failure description.
        reason: String,
    },
    /// Question ID not found in `questions.json`.
    QuestionNotFound(String),
    /// Invalid identifier or layout rule.
    Path(PathError),
    /// Schema validation error.
    Schema(SchemaError),
    /// Profile error.
    Profile(ProfileError),
    /// Retention metadata error.
    Retention(RetentionError),
    /// Filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for IntakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSources => write!(f, "intake requires at least one source"),
            Self::JobNotFound(id) => write!(f, "job '{id}' not found (see homeworky status)"),
            Self::SourceFile { flag, path, reason } => {
                write!(f, "cannot read {flag} '{}': {reason}", path.display())
            }
            Self::QuestionNotFound(id) => write!(f, "question '{id}' not found in questions.json"),
            Self::Path(err) => write!(f, "{err}"),
            Self::Schema(err) => write!(f, "{err}"),
            Self::Profile(err) => write!(f, "{err}"),
            Self::Retention(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for IntakeError {}

impl From<PathError> for IntakeError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<SchemaError> for IntakeError {
    fn from(value: SchemaError) -> Self {
        Self::Schema(value)
    }
}

impl From<ProfileError> for IntakeError {
    fn from(value: ProfileError) -> Self {
        Self::Profile(value)
    }
}

impl From<RetentionError> for IntakeError {
    fn from(value: RetentionError) -> Self {
        Self::Retention(value)
    }
}

impl From<io::Error> for IntakeError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
