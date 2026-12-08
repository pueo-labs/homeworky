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
    extract_numbered_tasks, parse_rubric_table,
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
    /// A UTF-8 text or Markdown file on disk.
    TextFile(PathBuf),
    /// Pasted plain text provided via stdin or an API caller.
    PastedText {
        /// Short label for the saved file in `brief/`.
        label: String,
        /// Raw pasted text.
        content: String,
    },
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

    let layout = data_dir.job(&request.job_id)?;
    layout.create_work_tree()?;

    let ingested = ingest_sources(&layout, &request.sources)?;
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
    profile_bind.write_to_job(&layout)?;
    questions_file.write_to_file(&layout.questions_path())?;
    JobMeta::new(&request.job_id, now_epoch_secs()).write_to_job(&layout)?;

    Ok(IntakeResult {
        layout,
        brief,
        requirements,
        profile_bind,
    })
}

struct IngestedSources {
    combined_text: String,
    unread_notes: Vec<(String, UnreadSourceKind, String)>,
    link_notes: Vec<String>,
}

fn verify_regular_bounded_file(path: &Path) -> Result<(), IntakeError> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(IntakeError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("intake source '{}' is not a regular file", path.display()),
        )));
    }
    if meta.len() > MAX_INTAKE_FILE_BYTES {
        return Err(IntakeError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "intake source '{}' exceeds maximum size of {} bytes",
                path.display(),
                MAX_INTAKE_FILE_BYTES
            ),
        )));
    }
    Ok(())
}

fn ingest_sources(
    layout: &JobLayout,
    sources: &[IntakeSource],
) -> Result<IngestedSources, IntakeError> {
    let mut combined_text = String::new();
    let mut manifest_items = Vec::new();
    let mut unread_notes = Vec::new();
    let mut link_notes = Vec::new();
    let mut text_index: usize = 0;

    for (idx, src) in sources.iter().enumerate() {
        match src {
            IntakeSource::TextFile(path) => {
                verify_regular_bounded_file(path)?;
                let content = fs::read_to_string(path)?;
                text_index += 1;
                let file_name = format!("source-{text_index:02}.txt");
                write_atomic(&layout.brief_dir().join(&file_name), content.as_bytes())?;
                append_source_text(&mut combined_text, &content);
                manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string("text_file")),
                    (
                        "original".into(),
                        JsonValue::string(path.to_string_lossy().into_owned()),
                    ),
                    ("stored_as".into(), JsonValue::string(file_name)),
                    ("readable".into(), JsonValue::Bool(true)),
                ]));
            }
            IntakeSource::PastedText { label, content } => {
                text_index += 1;
                let file_name = format!("source-{text_index:02}.txt");
                write_atomic(&layout.brief_dir().join(&file_name), content.as_bytes())?;
                append_source_text(&mut combined_text, content);
                manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string("pasted_text")),
                    ("label".into(), JsonValue::string(label)),
                    ("stored_as".into(), JsonValue::string(file_name)),
                    ("readable".into(), JsonValue::Bool(true)),
                ]));
            }
            IntakeSource::UnreadFile { path, kind } => {
                verify_regular_bounded_file(path)?;
                let orig_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("attachment");
                let safe_name = sanitize_attachment_name(idx + 1, orig_name);
                fs::copy(path, layout.brief_dir().join(&safe_name))?;
                let orig_display = path.to_string_lossy().into_owned();
                unread_notes.push((safe_name.clone(), *kind, orig_display.clone()));
                manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string(kind.as_str())),
                    ("original".into(), JsonValue::string(orig_display)),
                    ("stored_as".into(), JsonValue::string(safe_name)),
                    ("readable".into(), JsonValue::Bool(false)),
                ]));
            }
            IntakeSource::UnfetchedLink(url) => {
                link_notes.push(url.clone());
                manifest_items.push(JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string("link")),
                    ("url".into(), JsonValue::string(url)),
                    ("fetched".into(), JsonValue::Bool(false)),
                ]));
            }
        }
    }

    let manifest = JsonValue::Object(vec![
        ("schema_version".into(), JsonValue::u64(SCHEMA_VERSION)),
        ("sources".into(), JsonValue::Array(manifest_items)),
    ]);
    write_atomic(
        &layout.brief_dir().join("sources-manifest.json"),
        manifest.to_pretty_string().as_bytes(),
    )?;

    Ok(IngestedSources {
        combined_text,
        unread_notes,
        link_notes,
    })
}

fn append_source_text(combined: &mut String, part: &str) {
    if !combined.is_empty() {
        combined.push_str("\n\n");
    }
    combined.push_str(part);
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

fn build_brief_and_requirements(
    profile: &Profile,
    request: &IntakeRequest,
    ingested: &IngestedSources,
) -> (FramingBrief, Requirements, ProfileBind) {
    let text = &ingested.combined_text;
    let headings = extract_headings(text);
    let title = infer_title(&headings, text, &request.job_id);
    let tasks = extract_numbered_tasks(text);
    let rubric = parse_rubric_table(text);
    let citations = detect_citation_styles(text);
    let header_slots = detect_header_slots(text);
    let bounds = extract_length_bounds(text);
    let (course_from_text, unit_from_text) = extract_course_and_unit(text);
    let output_mode = detect_output_mode(text);
    let output_mode_status = if output_mode.is_some() {
        SlotStatus::Inferred
    } else {
        SlotStatus::Missing
    };

    let profile_bind = profile.bind(
        request.today,
        request.explicit_date.as_deref(),
        header_slots.detected_date_format.as_deref(),
        course_from_text.as_deref(),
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
    let rubric_slot = build_rubric_slot(&mut open_gaps, &rubric);
    let (format_rules, formatting_slot) =
        extract_format_rules_and_slot(text, &headings, &citations, &header_slots, bounds);
    let expected_level = build_level_slot(
        &mut open_gaps,
        extract_expected_level(text).as_ref(),
        profile,
        &profile_bind,
    );
    let prior_materials = extract_prior_materials(text).map_or_else(
        || BriefSlot::missing("No prior work or course reading named in the prompt."),
        |m| {
            BriefSlot::quoted(
                m,
                Some("Referenced explicitly in the assignment text.".into()),
            )
        },
    );
    let due_date_slot = build_due_date_slot(&mut open_gaps, extract_due_date(text));
    let length_slot = build_length_slot(&mut open_gaps, bounds, output_mode, tasks.len());
    let implied_requirements =
        build_implied_slot(output_mode, &format_rules, &profile_bind, &rubric);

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
        format_rules,
        open_gaps,
    };

    (brief, requirements, profile_bind)
}

fn extract_format_rules_and_slot(
    text: &str,
    headings: &[crate::helpers::Heading],
    citations: &[crate::helpers::CitationStyle],
    header_slots: &crate::helpers::HeaderSlots,
    bounds: crate::helpers::LengthBounds,
) -> (FormatRules, BriefSlot) {
    let format_rules = FormatRules {
        citation_style: citations.first().map(|c| c.as_str().to_owned()),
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
    let slot = build_formatting_slot(&format_rules, &header_slots.slots);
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

fn build_rubric_slot(open_gaps: &mut Vec<OpenGap>, rubric: &[RubricCriterion]) -> BriefSlot {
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
        let summary = rubric
            .iter()
            .map(|r| match &r.weight {
                Some(w) => format!("{} ({w})", r.name),
                None => r.name.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        BriefSlot::quoted(
            format!("{} criteria: {summary}", rubric.len()),
            Some("Extracted deterministically from rubric table/list.".into()),
        )
    }
}

fn build_level_slot(
    open_gaps: &mut Vec<OpenGap>,
    doc_level: Option<&EducationLevel>,
    profile: &Profile,
    profile_bind: &ProfileBind,
) -> BriefSlot {
    let Some(doc_level) = doc_level else {
        return BriefSlot::inferred(
            format!(
                "{} (from bound profile '{}')",
                profile_bind.effective_level().as_canonical(),
                profile.id
            ),
            Some("Assignment did not state a level; using bound profile.".into()),
        );
    };

    if doc_level == profile_bind.effective_level() {
        BriefSlot::quoted(
            format!(
                "{} (matches profile '{}')",
                doc_level.as_canonical(),
                profile.id
            ),
            Some("Stated in assignment and matches bound profile.".into()),
        )
    } else {
        push_gap(
            open_gaps,
            "expected_level",
            format!(
                "Assignment mentions '{}' while profile '{}' is '{}'. Pitch to the profile or override for this job?",
                doc_level.as_canonical(),
                profile.id,
                profile_bind.effective_level().as_canonical()
            ),
            "By default homeworky pitches to the bound profile without changing it.".into(),
            vec![
                format!(
                    "Use profile ({})",
                    profile_bind.effective_level().as_canonical()
                ),
                format!("Override to assignment ({})", doc_level.as_canonical()),
            ],
        );
        BriefSlot::quoted(
            format!(
                "Assignment states {}; bound profile is {} (pitching to profile by default)",
                doc_level.as_canonical(),
                profile_bind.effective_level().as_canonical()
            ),
            Some("Level mismatch flagged for confirmation.".into()),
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
    } else if output_mode == Some(OutputMode::Fill) && task_count > 0 {
        BriefSlot::inferred(
            format!("{task_count} worksheet items/questions to fill"),
            Some("Worksheet fill length follows the number of items.".into()),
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
    }

    qfile.write_to_file(&layout.questions_path())?;
    reqs.write_to_file(&layout.requirements_path())?;
    if layout.meta_path().exists() {
        let mut meta = JobMeta::read_from_job(&layout)?;
        meta.last_write_epoch_secs = now_epoch_secs();
        meta.write_to_job(&layout)?;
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
            .map(|t| format!("{}. {}", t.number, t.description))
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
        items.push("Include a Works Cited / References section matching the citation style".into());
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
