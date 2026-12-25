//! Local per-class context library (`<data-dir>/courses/<course-id>/`, zero external
//! dependencies, never auto-deleted).
//!
//! Lets a learner store a class syllabus, textbook chapters, lecture notes, formula sheets,
//! and factual continuity records of completed assignments ONCE per class, then opt-in attach
//! that class to new jobs (`--course <course-id>` or via the Desktop GUI).
//!
//! Security and authority invariants:
//! - `<data-dir>/courses/` lives outside prunable `work/` and is protected against `prune`
//!   right alongside `output/` and `profiles/`.
//! - Strict class isolation: materials from Class A are never loaded into Class B unless the
//!   user explicitly attaches Class A to that job.
//! - Precedence boundary: class syllabus defaults and `PriorWork` entries NEVER override an
//!   explicit current-assignment rubric, citation style, or word/rounding requirement.
//! - Grounded provenance: attached class readings are ingested as Stage 2 `[S<n>]` sources with
//!   SHA-256 digests so every claim citing a textbook or formula sheet stays verifiable.

use std::collections::HashSet;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::json::{JsonValue, parse as parse_json};
use crate::passages::sha256_hex;
use crate::paths::{
    DataDir, JobLayout, MAX_TEXT_FILE_BYTES, read_bounded_text_file, validate_id, write_atomic,
    write_private_atomic,
};
use crate::profile::{EducationLevel, sanitize_profile_note};
use crate::retention::now_epoch_secs;
use crate::schema::Requirements;
use crate::sources::{
    ProvidedReading, SourceKind, SourceRecord, append_source_record, read_source_records,
};

/// Current schema version for `<data-dir>/courses/<course-id>/course.json`.
pub const COURSE_SCHEMA_VERSION: u64 = 1;

const MAX_COURSE_TITLE_CHARS: usize = 200;
const MAX_COURSE_INSTRUCTOR_CHARS: usize = 200;
const MAX_COURSE_YEAR_CHARS: usize = 40;
const MAX_COURSE_TERM_CHARS: usize = 80;
const MAX_COURSE_STYLE_CHARS: usize = 80;
const MAX_COURSE_NOTES_CHARS: usize = 4_000;
const MAX_COURSE_MATERIAL_TITLE_CHARS: usize = 200;
const MAX_COURSE_HISTORY_LINE_CHARS: usize = 200;

/// Collapses a class field onto one line so it cannot inject Markdown headings.
fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() || ch.is_control() {
            pending_space = count > 0;
            continue;
        }
        if pending_space {
            if count + 1 >= max_chars {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= max_chars {
            break;
        }
        out.push(ch);
        count += 1;
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn nonempty_line(raw: &str, max_chars: usize) -> Option<String> {
    let clean = sanitize_single_line(raw, max_chars);
    (!clean.is_empty()).then_some(clean)
}

/// Keeps paragraph breaks in syllabus notes and drops every other control character.
fn sanitize_course_notes(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for ch in raw.chars() {
        if count >= max_chars {
            break;
        }
        if ch == '\n' || ch == '\t' || !(ch.is_control() || ch == '\u{2028}' || ch == '\u{2029}') {
            out.push(ch);
            count += 1;
        }
    }
    out.trim_matches(|c: char| c == '\n' || c == '\t' || c == ' ')
        .to_owned()
}

/// Role of one document stored inside a local class context library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CourseMaterialRole {
    /// Class syllabus or grading overview (background context; current assignment rubric always wins).
    Syllabus,
    /// Course textbook chapter or handbook (ingested as grounded Stage 2 reading `[S<n>]`).
    Textbook,
    /// Class lecture notes or seminar handouts (ingested as grounded Stage 2 reading `[S<n>]`).
    LectureNotes,
    /// Formula sheet, unit table, or reference sheet (ingested as grounded Stage 2 reading `[S<n>]`).
    FormulaSheet,
    /// Earlier completed work in this class (strictly non-governing `PriorExample` continuity).
    PriorWork,
}

impl CourseMaterialRole {
    /// Canonical lowercase name persisted in `course.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Syllabus => "syllabus",
            Self::Textbook => "textbook",
            Self::LectureNotes => "notes",
            Self::FormulaSheet => "formula-sheet",
            Self::PriorWork => "prior-work",
        }
    }

    /// Parses a role name from CLI or JSON.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "syllabus" => Some(Self::Syllabus),
            "textbook" | "book" | "reading" => Some(Self::Textbook),
            "notes" | "lecture-notes" | "lecture_notes" | "lectures" => Some(Self::LectureNotes),
            "formula-sheet" | "formula_sheet" | "formulas" | "reference" => {
                Some(Self::FormulaSheet)
            }
            "prior-work" | "prior_work" | "example" | "prior-example" => Some(Self::PriorWork),
            _ => None,
        }
    }

    /// Returns `true` when this document should be indexed as a citable Stage 2 source `[S<n>]`.
    #[must_use]
    pub const fn is_citable_reference(self) -> bool {
        !matches!(self, Self::PriorWork)
    }
}

/// One stored reference file inside `<data-dir>/courses/<course-id>/materials/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseMaterial {
    /// Stable material identifier (`M1`, `M2`, ...).
    pub id: String,
    /// Human-readable title.
    pub title: String,
    /// Authority/provenance role.
    pub role: CourseMaterialRole,
    /// Relative path inside `<data-dir>/courses/<course-id>/`.
    pub stored_rel_path: String,
    /// Lowercase SHA-256 hex digest of the stored content.
    pub sha256: String,
    /// UNIX epoch timestamp when added.
    pub added_epoch_secs: u64,
    /// Optional earlier material ID (`M1`, ...) superseded by this updated version.
    pub replaces: Option<String>,
    /// Optional start of validity window (`YYYY-MM-DD`).
    pub valid_from: Option<String>,
    /// Optional end of validity window (`YYYY-MM-DD`).
    pub valid_until: Option<String>,
}

impl CourseMaterial {
    fn to_json(&self) -> JsonValue {
        let mut fields = vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("role".into(), JsonValue::string(self.role.as_str())),
            (
                "stored_rel_path".into(),
                JsonValue::string(&self.stored_rel_path),
            ),
            ("sha256".into(), JsonValue::string(&self.sha256)),
            (
                "added_epoch_secs".into(),
                JsonValue::u64(self.added_epoch_secs),
            ),
        ];
        if let Some(ref rep) = self.replaces {
            fields.push(("replaces".into(), JsonValue::string(rep)));
        }
        if let Some(ref vf) = self.valid_from {
            fields.push(("valid_from".into(), JsonValue::string(vf)));
        }
        if let Some(ref vu) = self.valid_until {
            fields.push(("valid_until".into(), JsonValue::string(vu)));
        }
        JsonValue::Object(fields)
    }

    fn from_json(val: &JsonValue) -> Option<Self> {
        let id = val.get("id")?.as_str()?.to_owned();
        let title = val.get("title")?.as_str()?.to_owned();
        let role = CourseMaterialRole::parse(val.get("role")?.as_str()?)?;
        let stored_rel_path = val.get("stored_rel_path")?.as_str()?.to_owned();
        let sha256 = val
            .get("sha256")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_owned();
        let added_epoch_secs = val
            .get("added_epoch_secs")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let replaces = val
            .get("replaces")
            .and_then(JsonValue::as_str)
            .and_then(|s| nonempty_line(s, 32));
        let valid_from = val
            .get("valid_from")
            .and_then(JsonValue::as_str)
            .and_then(|s| nonempty_line(s, 32));
        let valid_until = val
            .get("valid_until")
            .and_then(JsonValue::as_str)
            .and_then(|s| nonempty_line(s, 32));
        Some(Self {
            id,
            title,
            role,
            stored_rel_path,
            sha256,
            added_epoch_secs,
            replaces,
            valid_from,
            valid_until,
        })
    }
}

/// Factual summary of a previous completed assignment in the same class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseHistoryEntry {
    /// Previous job identifier.
    pub job_id: String,
    /// Assignment title.
    pub title: String,
    /// UNIX epoch seconds when recorded into class memory.
    pub recorded_epoch_secs: u64,
    /// Key concepts covered (from `research/concept-notes.md` or task titles).
    pub key_concepts: Vec<String>,
    /// Source titles used in that assignment.
    pub source_titles: Vec<String>,
    /// Optional filename of the delivered artifact inside `output/<job-id>/`.
    pub deliverable_file: Option<String>,
}

impl CourseHistoryEntry {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("job_id".into(), JsonValue::string(&self.job_id)),
            ("title".into(), JsonValue::string(&self.title)),
            (
                "recorded_epoch_secs".into(),
                JsonValue::u64(self.recorded_epoch_secs),
            ),
            (
                "key_concepts".into(),
                JsonValue::Array(self.key_concepts.iter().map(JsonValue::string).collect()),
            ),
            (
                "source_titles".into(),
                JsonValue::Array(self.source_titles.iter().map(JsonValue::string).collect()),
            ),
            (
                "deliverable_file".into(),
                self.deliverable_file
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
        ])
    }

    fn from_json(val: &JsonValue) -> Option<Self> {
        let job_id = val.get("job_id")?.as_str()?.to_owned();
        let title = val.get("title")?.as_str()?.to_owned();
        let recorded_epoch_secs = val
            .get("recorded_epoch_secs")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0);
        let read_str_list = |key: &str| {
            val.get(key)
                .and_then(JsonValue::as_array)
                .map_or_default(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
        };
        let deliverable_file = val
            .get("deliverable_file")
            .and_then(JsonValue::as_str)
            .map(str::to_owned);
        Some(Self {
            job_id,
            title,
            recorded_epoch_secs,
            key_concepts: read_str_list("key_concepts"),
            source_titles: read_str_list("source_titles"),
            deliverable_file,
        })
    }
}

/// Persistent local record for one class (`<data-dir>/courses/<id>/course.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseContext {
    /// Schema version (`1`).
    pub schema_version: u64,
    /// Validated safe class identifier (`chem-201`, `hist-101`, etc.).
    pub id: String,
    /// Human-readable class title (`"Chemistry 201"`).
    pub title: String,
    /// Optional instructor name.
    pub instructor: Option<String>,
    /// Optional academic year label (for example `"2026-2027"`, `"2025-2026"`).
    pub academic_year: Option<String>,
    /// Optional term label (`"Fall 2026"`).
    pub term: Option<String>,
    /// Optional default education level for this class.
    pub default_level: Option<EducationLevel>,
    /// Optional default citation/style guide for this class (current assignment always wins).
    pub default_style_guide: Option<String>,
    /// Optional concise class/syllabus notes kept locally.
    pub syllabus_notes: Option<String>,
    /// Stored class materials (textbooks, syllabus, lecture notes, formula sheets, prior work).
    pub materials: Vec<CourseMaterial>,
    /// Factual continuity entries from earlier assignments in this class.
    pub history: Vec<CourseHistoryEntry>,
}

impl CourseContext {
    /// Creates a new minimal class record.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            schema_version: COURSE_SCHEMA_VERSION,
            id: id.into(),
            title: title.into(),
            instructor: None,
            academic_year: None,
            term: None,
            default_level: None,
            default_style_guide: None,
            syllabus_notes: None,
            materials: Vec::new(),
            history: Vec::new(),
        }
    }

    /// Serializes this class context to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let opt = |v: &Option<String>| v.as_deref().map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("id".into(), JsonValue::string(&self.id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("instructor".into(), opt(&self.instructor)),
            ("academic_year".into(), opt(&self.academic_year)),
            ("term".into(), opt(&self.term)),
            (
                "default_level".into(),
                self.default_level
                    .as_ref()
                    .map_or(JsonValue::Null, |l| JsonValue::string(l.as_canonical())),
            ),
            ("default_style_guide".into(), opt(&self.default_style_guide)),
            ("syllabus_notes".into(), opt(&self.syllabus_notes)),
            (
                "materials".into(),
                JsonValue::Array(self.materials.iter().map(CourseMaterial::to_json).collect()),
            ),
            (
                "history".into(),
                JsonValue::Array(
                    self.history
                        .iter()
                        .map(CourseHistoryEntry::to_json)
                        .collect(),
                ),
            ),
        ])
    }

    /// Parses a class context from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError::InvalidFormat`] if required fields are missing or corrupt.
    pub fn from_json(val: &JsonValue) -> Result<Self, CourseError> {
        let id = val
            .get("id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| CourseError::InvalidFormat("missing 'id'".into()))?
            .to_owned();
        validate_id(&id).map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        let title = val
            .get("title")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| CourseError::InvalidFormat("missing 'title'".into()))?
            .to_owned();
        let opt_str = |k: &str| {
            val.get(k)
                .and_then(JsonValue::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
        };
        let default_level = opt_str("default_level")
            .map(|raw| EducationLevel::parse(&raw))
            .transpose()
            .map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        let materials = val
            .get("materials")
            .and_then(JsonValue::as_array)
            .map_or_default(|arr| arr.iter().filter_map(CourseMaterial::from_json).collect());
        let history = val
            .get("history")
            .and_then(JsonValue::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(CourseHistoryEntry::from_json)
                    .collect()
            });

        Self {
            schema_version: val
                .get("schema_version")
                .and_then(JsonValue::as_u64)
                .unwrap_or(COURSE_SCHEMA_VERSION),
            id,
            title,
            instructor: opt_str("instructor"),
            academic_year: opt_str("academic_year"),
            term: opt_str("term"),
            default_level,
            default_style_guide: opt_str("default_style_guide"),
            syllabus_notes: opt_str("syllabus_notes"),
            materials,
            history,
        }
        .sanitized()
    }

    /// Returns a copy safe to store and to interpolate into the class brief.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError::InvalidFormat`] when the title is empty after cleaning.
    fn sanitized(&self) -> Result<Self, CourseError> {
        let title = sanitize_single_line(&self.title, MAX_COURSE_TITLE_CHARS);
        if title.is_empty() {
            return Err(CourseError::InvalidFormat("title is empty".into()));
        }
        let mut course = self.clone();
        course.title = title;
        course.instructor = course
            .instructor
            .as_deref()
            .and_then(|value| nonempty_line(value, MAX_COURSE_INSTRUCTOR_CHARS));
        course.academic_year = course
            .academic_year
            .as_deref()
            .and_then(|value| nonempty_line(value, MAX_COURSE_YEAR_CHARS));
        course.term = course
            .term
            .as_deref()
            .and_then(|value| nonempty_line(value, MAX_COURSE_TERM_CHARS));
        course.default_style_guide = course
            .default_style_guide
            .as_deref()
            .and_then(|value| nonempty_line(value, MAX_COURSE_STYLE_CHARS));
        course.syllabus_notes = course.syllabus_notes.as_deref().and_then(|value| {
            let clean = sanitize_course_notes(value, MAX_COURSE_NOTES_CHARS);
            (!clean.is_empty()).then_some(clean)
        });
        for mat in &mut course.materials {
            let cleaned = sanitize_single_line(&mat.title, MAX_COURSE_MATERIAL_TITLE_CHARS);
            mat.title = if cleaned.is_empty() {
                mat.id.clone()
            } else {
                cleaned
            };
        }
        for entry in &mut course.history {
            let cleaned = sanitize_single_line(&entry.title, MAX_COURSE_HISTORY_LINE_CHARS);
            entry.title = if cleaned.is_empty() {
                entry.job_id.clone()
            } else {
                cleaned
            };
            entry.key_concepts = entry
                .key_concepts
                .iter()
                .filter_map(|item| nonempty_line(item, MAX_COURSE_HISTORY_LINE_CHARS))
                .collect();
            entry.source_titles = entry
                .source_titles
                .iter()
                .filter_map(|item| nonempty_line(item, MAX_COURSE_HISTORY_LINE_CHARS))
                .collect();
        }
        Ok(course)
    }
}

/// Errors returned by local class context operations.
#[derive(Debug)]
pub enum CourseError {
    /// Filesystem I/O failure.
    Io(io::Error),
    /// Invalid ID or corrupt `course.json`.
    InvalidFormat(String),
    /// Requested class does not exist.
    NotFound(String),
}

impl fmt::Display for CourseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "course I/O error: {e}"),
            Self::InvalidFormat(msg) => write!(f, "invalid course data: {msg}"),
            Self::NotFound(id) => write!(f, "class '{id}' not found"),
        }
    }
}

impl std::error::Error for CourseError {}

impl From<io::Error> for CourseError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Local storage manager for `<data-dir>/courses/`.
pub struct CourseStore<'a> {
    data_dir: &'a DataDir,
}

impl<'a> CourseStore<'a> {
    /// Creates a store rooted at `<data-dir>/courses/`.
    #[must_use]
    pub const fn new(data_dir: &'a DataDir) -> Self {
        Self { data_dir }
    }

    /// Directory path for one class (`<data-dir>/courses/<course-id>/`).
    ///
    /// # Errors
    ///
    /// Returns [`CourseError::InvalidFormat`] if `course_id` fails ID validation.
    pub fn course_dir(&self, course_id: &str) -> Result<PathBuf, CourseError> {
        validate_id(course_id).map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        Ok(self.data_dir.courses_dir().join(course_id))
    }

    /// Saves `course` atomically to `<data-dir>/courses/<id>/course.json`.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError`] on invalid ID or write failure.
    pub fn save(&self, course: &CourseContext) -> Result<PathBuf, CourseError> {
        let course = course.sanitized()?;
        let dir = self.course_dir(&course.id)?;
        fs::create_dir_all(dir.join("materials"))?;
        let path = dir.join("course.json");
        write_private_atomic(&path, course.to_json().to_pretty_string().as_bytes())?;
        Ok(path)
    }

    /// Loads one class context from `<data-dir>/courses/<id>/course.json`.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError::NotFound`] if the class does not exist, or [`CourseError::InvalidFormat`].
    pub fn load(&self, course_id: &str) -> Result<CourseContext, CourseError> {
        let dir = self.course_dir(course_id)?;
        let path = dir.join("course.json");
        if !path.is_file() {
            return Err(CourseError::NotFound(course_id.to_owned()));
        }
        let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
        let val = parse_json(&raw).map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        CourseContext::from_json(&val)
    }

    /// Lists all saved classes sorted by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError::Io`] only on unexpected read errors (missing `courses/` returns empty).
    pub fn list(&self) -> Result<Vec<CourseContext>, CourseError> {
        let root = self.data_dir.courses_dir();
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in fs::read_dir(root)?.flatten() {
            if entry.path().is_dir()
                && let Some(name) = entry.file_name().to_str()
                && validate_id(name).is_ok()
            {
                ids.push(name.to_owned());
            }
        }
        ids.sort();
        Ok(ids
            .into_iter()
            .filter_map(|id| self.load(&id).ok())
            .collect())
    }

    /// Copies a local text/Markdown document into `<data-dir>/courses/<course-id>/materials/`
    /// with SHA-256 deduplication so all future assignments in that class can reuse it.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError`] if the class does not exist or the file cannot be read/written.
    pub fn add_material_file(
        &self,
        course_id: &str,
        src_path: &Path,
        title_override: Option<&str>,
        role: CourseMaterialRole,
    ) -> Result<CourseMaterial, CourseError> {
        self.add_material_file_with_meta(
            course_id,
            src_path,
            title_override,
            role,
            None,
            None,
            None,
        )
    }

    /// Copies a local text/Markdown document into `<data-dir>/courses/<course-id>/materials/`
    /// with optional supersession (`replaces` an earlier `M<n>` ID) and validity dates
    /// (`valid_from`, `valid_until`). Superseded materials are automatically skipped when
    /// attaching the class to new jobs so updated syllabi or errata take clean precedence.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError`] if the class does not exist or the file cannot be read/written.
    #[allow(clippy::too_many_arguments)]
    pub fn add_material_file_with_meta(
        &self,
        course_id: &str,
        src_path: &Path,
        title_override: Option<&str>,
        role: CourseMaterialRole,
        replaces: Option<&str>,
        valid_from: Option<&str>,
        valid_until: Option<&str>,
    ) -> Result<CourseMaterial, CourseError> {
        let mut course = self.load(course_id)?;
        let content = read_bounded_text_file(src_path, MAX_TEXT_FILE_BYTES)?;
        let digest = sha256_hex(content.as_bytes());
        if let Some(existing) = course.materials.iter().find(|m| m.sha256 == digest) {
            return Ok(existing.clone());
        }

        let seq = course.materials.len() + 1;
        let mat_id = format!("M{seq}");
        let stem = src_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("material");
        let safe_stem: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(48)
            .collect();
        let rel = format!("materials/{mat_id}-{safe_stem}.md");
        let dest = self.course_dir(course_id)?.join(&rel);
        write_atomic(&dest, content.as_bytes())?;

        let title = title_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(stem)
            .to_owned();
        let clean_replaces = replaces
            .and_then(|s| nonempty_line(s, 32))
            .filter(|r| !r.eq_ignore_ascii_case(&mat_id));
        let mat = CourseMaterial {
            id: mat_id,
            title,
            role,
            stored_rel_path: rel,
            sha256: digest,
            added_epoch_secs: now_epoch_secs(),
            replaces: clean_replaces,
            valid_from: valid_from.and_then(|s| nonempty_line(s, 32)),
            valid_until: valid_until.and_then(|s| nonempty_line(s, 32)),
        };
        course.materials.push(mat.clone());
        self.save(&course)?;
        Ok(mat)
    }

    /// Records a factual continuity entry from a completed or in-progress job into class memory
    /// so later assignments in the same class remember covered concepts and readings.
    ///
    /// # Errors
    ///
    /// Returns [`CourseError`] if the class or job requirements cannot be loaded.
    pub fn record_job_history(
        &self,
        course_id: &str,
        layout: &JobLayout,
    ) -> Result<CourseHistoryEntry, CourseError> {
        let mut course = self.load(course_id)?;
        let reqs = Requirements::read_from_file(&layout.requirements_path())
            .map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        let sources = read_source_records(&layout.sources_path()).unwrap_or_default();

        let mut key_concepts = Vec::new();
        if let Ok(notes) = fs::read_to_string(layout.research_dir().join("concept-notes.md")) {
            for line in notes.lines() {
                if let Some(item) = line.trim().strip_prefix("- ")
                    && !item.is_empty()
                    && key_concepts.len() < 6
                {
                    key_concepts.push(sanitize_profile_note(item));
                }
            }
        }
        if key_concepts.is_empty() {
            for task in reqs.tasks.iter().take(4) {
                key_concepts.push(sanitize_profile_note(&task.description));
            }
        }

        let source_titles: Vec<String> = sources.iter().take(8).map(|s| s.title.clone()).collect();
        let deliverable_file = ["deliverable.md", "filled-draft.md"]
            .into_iter()
            .find(|name| layout.output_dir().join(name).is_file())
            .map(str::to_owned);

        let entry = CourseHistoryEntry {
            job_id: layout.job_id().to_owned(),
            title: reqs.title,
            recorded_epoch_secs: now_epoch_secs(),
            key_concepts,
            source_titles,
            deliverable_file,
        };
        course.history.retain(|h| h.job_id != entry.job_id);
        course.history.push(entry.clone());
        self.save(&course)?;
        Ok(entry)
    }
}

/// Summary of attaching a local class context library to a specific job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedCourseReport {
    /// Attached class identifier.
    pub course_id: String,
    /// Attached class title.
    pub course_title: String,
    /// Number of class reference docs ingested as citable `[S<n>]` sources.
    pub citable_sources_added: usize,
    /// Number of `PriorWork` files noted strictly as non-governing continuity examples.
    pub prior_work_referenced: usize,
    /// Number of earlier assignment history entries summarized in `research/course-context.md`.
    pub history_entries_referenced: usize,
    /// Path to `work/<job-id>/research/course-context.md`.
    pub context_brief_path: PathBuf,
}

/// Persisted `work/<job-id>/course-bind.json` record inspected by CLI, GUI, TUI, and MCP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseBindSummary {
    /// Bound class ID.
    pub course_id: String,
    /// Bound class title.
    pub course_title: String,
    /// Academic year recorded on the class when the job was attached, if any.
    pub academic_year: Option<String>,
    /// Count of class reference sources attached to this job.
    pub attached_docs: usize,
    /// Count of prior assignment history entries referenced.
    pub history_entries: usize,
}

impl CourseBindSummary {
    /// One status line shared by the terminal UI and the desktop app.
    ///
    /// The year is included only when this bind recorded one, so older job files
    /// keep the original wording.
    #[must_use]
    pub fn status_line(&self) -> String {
        match self.academic_year.as_deref() {
            Some(year) => format!(
                "Class context: {} ({}, {} doc(s), {} remembered job(s))",
                self.course_title, year, self.attached_docs, self.history_entries
            ),
            None => format!(
                "Class context: {} ({} doc(s), {} remembered job(s))",
                self.course_title, self.attached_docs, self.history_entries
            ),
        }
    }
}

/// Reads `work/<job-id>/course-bind.json` if a class was attached to `layout`.
#[must_use]
pub fn read_course_bind_summary(layout: &JobLayout) -> Option<CourseBindSummary> {
    let raw = fs::read_to_string(layout.work_dir().join("course-bind.json")).ok()?;
    let val = parse_json(&raw).ok()?;
    let course_id = val.get("course_id")?.as_str()?.to_owned();
    let course_title =
        sanitize_single_line(val.get("course_title")?.as_str()?, MAX_COURSE_TITLE_CHARS);
    if course_title.is_empty() {
        return None;
    }
    let academic_year = val
        .get("academic_year")
        .and_then(JsonValue::as_str)
        .and_then(|year| nonempty_line(year, MAX_COURSE_YEAR_CHARS));
    let attached_docs = val
        .get("attached_docs")
        .and_then(JsonValue::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let history_entries = val
        .get("history_entries")
        .and_then(JsonValue::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    Some(CourseBindSummary {
        course_id,
        course_title,
        academic_year,
        attached_docs,
        history_entries,
    })
}

fn superseded_material_ids(materials: &[CourseMaterial]) -> HashSet<String> {
    materials
        .iter()
        .filter_map(|m| {
            m.replaces
                .as_ref()
                .filter(|r| !r.eq_ignore_ascii_case(&m.id))
                .map(|r| r.to_ascii_uppercase())
        })
        .collect()
}

fn write_course_bind_json(layout: &JobLayout, course: &CourseContext) -> Result<(), CourseError> {
    let bind_doc = JsonValue::Object(vec![
        ("schema_version".into(), JsonValue::u64(1)),
        ("course_id".into(), JsonValue::string(&course.id)),
        ("course_title".into(), JsonValue::string(&course.title)),
        (
            "academic_year".into(),
            course
                .academic_year
                .as_deref()
                .map_or(JsonValue::Null, JsonValue::string),
        ),
        (
            "attached_docs".into(),
            JsonValue::u64(course.materials.len() as u64),
        ),
        (
            "history_entries".into(),
            JsonValue::u64(course.history.len() as u64),
        ),
    ]);
    write_atomic(
        &layout.work_dir().join("course-bind.json"),
        bind_doc.to_pretty_string().as_bytes(),
    )?;
    Ok(())
}

/// Attaches ONE explicitly selected class context library to `layout`:
/// - Ingests citable class materials (`Syllabus`, `Textbook`, `LectureNotes`, `FormulaSheet`) as
///   Stage 2 `ProvidedReading` sources in `sources.jsonl` (deduplicating identical stored digests).
/// - Keeps `PriorWork` strictly non-governing (`PriorExample` boundary: never overrides current rubric).
/// - Writes `work/<job-id>/research/course-context.md` and `work/<job-id>/course-bind.json`.
///
/// # Errors
///
/// Returns [`CourseError`] if the class does not exist or reading/writing job files fails.
pub fn attach_course_to_job(
    data_dir: &DataDir,
    course_id: &str,
    layout: &JobLayout,
) -> Result<AttachedCourseReport, CourseError> {
    let store = CourseStore::new(data_dir);
    let course = store.load(course_id)?;
    let course_dir = store.course_dir(course_id)?;
    layout
        .create_work_tree()
        .map_err(|e| CourseError::InvalidFormat(e.to_string()))?;

    let mut existing_sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let mut existing_citations: HashSet<String> = existing_sources
        .iter()
        .map(|s| s.url_or_citation.clone())
        .collect();

    let mut citable_sources_added = 0usize;
    let mut prior_work_titles = Vec::new();
    let superseded_ids = superseded_material_ids(&course.materials);

    for mat in &course.materials {
        if superseded_ids.contains(&mat.id.to_ascii_uppercase()) {
            continue;
        }
        let src_file = course_dir.join(&mat.stored_rel_path);
        if !src_file.is_file() {
            continue;
        }
        if !mat.role.is_citable_reference() {
            prior_work_titles.push(format!("{} ({})", mat.title, mat.id));
            continue;
        }
        let citation_key = format!("course:{}:{}", course.id, mat.id);
        if existing_citations.contains(&citation_key) {
            continue;
        }
        let content = read_bounded_text_file(&src_file, MAX_TEXT_FILE_BYTES)?;
        let seq = existing_sources.len() + 1;
        let sid = format!("S{seq}");
        let rel = format!(
            "research/course-{}-{}.md",
            course.id,
            mat.id.to_ascii_lowercase()
        );
        let header = format!(
            "# Class Source [{sid}]: {} ({} - {})\n\nClass: {} ({})\nNote: Class reference material; explicit current-assignment instructions always take precedence.\n\n{}\n",
            mat.title,
            mat.role.as_str(),
            mat.id,
            course.title,
            course.id,
            content.trim()
        );
        write_atomic(&layout.work_dir().join(&rel), header.as_bytes())?;
        let excerpt: String = content.trim().chars().take(200).collect();
        let rec = SourceRecord {
            id: sid,
            kind: SourceKind::ProvidedReading,
            title: format!("{} [{}]", mat.title, course.title),
            url_or_citation: citation_key.clone(),
            retrieved_at_epoch_secs: now_epoch_secs(),
            route: format!("course-library:{}", course.id),
            excerpt,
            stored_path: rel,
        };
        append_source_record(&layout.sources_path(), &rec)
            .map_err(|e| CourseError::InvalidFormat(e.to_string()))?;
        existing_sources.push(rec);
        existing_citations.insert(citation_key);
        citable_sources_added += 1;
    }

    let brief = render_course_context_brief(&course, &prior_work_titles);
    let context_brief_path = layout.research_dir().join("course-context.md");
    write_atomic(&context_brief_path, brief.as_bytes())?;
    write_course_bind_json(layout, &course)?;

    Ok(AttachedCourseReport {
        course_id: course.id,
        course_title: course.title,
        citable_sources_added,
        prior_work_referenced: prior_work_titles.len(),
        history_entries_referenced: course.history.len(),
        context_brief_path,
    })
}

/// Converts a class's citable materials into [`ProvidedReading`] descriptors for direct Stage 2 use.
#[must_use]
pub fn course_readings_for_research(data_dir: &DataDir, course_id: &str) -> Vec<ProvidedReading> {
    let store = CourseStore::new(data_dir);
    let Ok(course) = store.load(course_id) else {
        return Vec::new();
    };
    let Ok(dir) = store.course_dir(course_id) else {
        return Vec::new();
    };
    let superseded_ids = superseded_material_ids(&course.materials);
    course
        .materials
        .into_iter()
        .filter(|m| {
            m.role.is_citable_reference() && !superseded_ids.contains(&m.id.to_ascii_uppercase())
        })
        .filter_map(|m| {
            let p = dir.join(&m.stored_rel_path);
            p.is_file().then(|| ProvidedReading {
                title: format!("{} [{}]", m.title, course.title),
                path: p,
            })
        })
        .collect()
}

fn render_course_context_brief(course: &CourseContext, prior_work_titles: &[String]) -> String {
    let mut out = format!(
        "# Attached Class Context: {} ({})\n\n",
        course.title, course.id
    );
    out.push_str(
        "> Authority note: Class materials provide factual background and continuity only. Explicit current-assignment instructions and rubrics always take precedence.\n\n",
    );
    if let Some(inst) = &course.instructor {
        let _ = writeln!(out, "- Instructor: {inst}");
    }
    if let Some(year) = &course.academic_year {
        let _ = writeln!(out, "- Academic year: {year}");
    }
    if let Some(term) = &course.term {
        let _ = writeln!(out, "- Term: {term}");
    }
    if let Some(sg) = &course.default_style_guide {
        let _ = writeln!(out, "- Class default style guide: {sg}");
    }
    if let Some(notes) = &course.syllabus_notes {
        let _ = writeln!(out, "\n## Syllabus & Class Notes\n{notes}");
    }
    if !prior_work_titles.is_empty() {
        out.push_str("\n## Prior Work Continuity (Non-Governing Examples Only)\n");
        for item in prior_work_titles {
            let _ = writeln!(out, "- {item}");
        }
    }
    if !course.history.is_empty() {
        out.push_str("\n## Earlier Assignments Covered in This Class\n");
        for h in &course.history {
            let _ = writeln!(out, "- **{}** (`{}`)", h.title, h.job_id);
            if !h.key_concepts.is_empty() {
                let _ = writeln!(out, "  - Concepts: {}", h.key_concepts.join("; "));
            }
            if !h.source_titles.is_empty() {
                let _ = writeln!(out, "  - Sources used: {}", h.source_titles.join(", "));
            }
        }
    }
    out
}
