//! Versioned JSON schemas for `requirements.json` and `questions.json`.
//!
//! Validation is deterministic at the trust boundary: unknown schema versions,
//! unknown output modes, and missing required fields are rejected explicitly.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::json::{self, JsonError, JsonValue};
use crate::paths::{PathError, validate_id, write_atomic};

/// Current supported `requirements.json` and `questions.json` schema version.
pub const SCHEMA_VERSION: u64 = 1;

/// Shape of the deliverable requested by an assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputMode {
    /// Fill in answers inside a worksheet, form, or template.
    Fill,
    /// Compose a new essay, paper, report, or structured write-up.
    Compose,
    /// Both a filled form/worksheet component and a composed write-up.
    Both,
}

impl OutputMode {
    /// Canonical lowercase string form used in `requirements.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Compose => "compose",
            Self::Both => "both",
        }
    }

    /// Parses an [`OutputMode`] strictly from its canonical lowercase name.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::InvalidValue`] for any unrecognized mode string.
    pub fn parse(raw: &str) -> Result<Self, SchemaError> {
        match raw {
            "fill" => Ok(Self::Fill),
            "compose" => Ok(Self::Compose),
            "both" => Ok(Self::Both),
            other => Err(SchemaError::InvalidValue {
                field: "output_mode",
                message: format!("unknown output mode '{other}' (expected fill, compose, or both)"),
            }),
        }
    }
}

impl fmt::Display for OutputMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provenance status of an extracted brief or requirement item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotStatus {
    /// Directly quoted or explicitly stated in the assignment sources.
    Quoted,
    /// Deterministically inferred from explicit structural cues or the profile.
    Inferred,
    /// Not present in sources and cannot be determined without guessing.
    Missing,
}

impl SlotStatus {
    /// Canonical lowercase string form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quoted => "quoted",
            Self::Inferred => "inferred",
            Self::Missing => "missing",
        }
    }

    /// Parses a [`SlotStatus`] strictly.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::InvalidValue`] for unknown status strings.
    pub fn parse(raw: &str) -> Result<Self, SchemaError> {
        match raw {
            "quoted" => Ok(Self::Quoted),
            "inferred" => Ok(Self::Inferred),
            "missing" => Ok(Self::Missing),
            other => Err(SchemaError::InvalidValue {
                field: "status",
                message: format!(
                    "unknown status '{other}' (expected quoted, inferred, or missing)"
                ),
            }),
        }
    }
}

impl fmt::Display for SlotStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Longest text kept for one piece of a printed label.
const MAX_LABEL_CHARS: usize = 80;

/// The label a question has on the sheet, such as `Part B`, `2` and `a`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskLabel {
    /// Part or section, as printed. Set when the sheet has lettered or numbered parts, or when
    /// its numbering starts again under another heading.
    pub part: Option<String>,
    /// Printed number. It is text because numbers such as `5.1` are common.
    pub number: Option<String>,
    /// Letter of a part of the question, in lower case.
    pub sub: Option<String>,
}

impl TaskLabel {
    /// Number and letter without the part, such as `2a`.
    #[must_use]
    pub fn short(&self) -> String {
        format!(
            "{}{}",
            self.number.as_deref().unwrap_or_default(),
            self.sub.as_deref().unwrap_or_default()
        )
    }

    /// Serializes this label to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("part".into(), opt_str_to_json(self.part.as_deref())),
            ("number".into(), opt_str_to_json(self.number.as_deref())),
            ("sub".into(), opt_str_to_json(self.sub.as_deref())),
        ])
    }

    /// Reads a label. Jobs saved before labels existed have none.
    fn from_json(value: &JsonValue) -> Result<Option<Self>, SchemaError> {
        if value.as_object().is_none() {
            return Err(SchemaError::InvalidValue {
                field: "label",
                message: "task label must be an object".into(),
            });
        }
        let piece = |field: &'static str| -> Result<Option<String>, SchemaError> {
            Ok(optional_str(value, field)?
                .map(|t| t.trim().chars().take(MAX_LABEL_CHARS).collect::<String>())
                .filter(|t| !t.is_empty()))
        };
        let label = Self {
            part: piece("part")?,
            number: piece("number")?,
            sub: piece("sub")?,
        };
        Ok((label.number.is_some() || label.sub.is_some()).then_some(label))
    }
}

impl fmt::Display for TaskLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(part) = &self.part {
            write!(f, "{part}, ")?;
        }
        f.write_str(&self.short())
    }
}

/// One numbered task or explicit requirement extracted from an assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequirementTask {
    /// Stable requirement identifier (for example `"T1"`).
    pub id: String,
    /// Position in the list, from 1. It is not the number printed on the sheet: see `label`.
    pub number: u64,
    /// Label printed on the sheet, or `None` when the question has none.
    pub label: Option<TaskLabel>,
    /// Text of the task or requirement.
    pub description: String,
    /// Whether the requirement is mandatory.
    pub required: bool,
    /// Provenance status (`quoted`, `inferred`, or `missing`).
    pub status: SlotStatus,
}

impl RequirementTask {
    /// Serializes this task to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let mut fields = vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("number".into(), JsonValue::u64(self.number)),
            ("description".into(), JsonValue::string(&self.description)),
            ("required".into(), JsonValue::Bool(self.required)),
            ("status".into(), JsonValue::string(self.status.as_str())),
        ];
        if let Some(label) = &self.label {
            fields.push(("label".into(), label.to_json()));
        }
        JsonValue::Object(fields)
    }

    /// Deserializes and validates a [`RequirementTask`] from a [`JsonValue`].
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if required fields are missing or malformed.
    pub fn from_json(value: &JsonValue) -> Result<Self, SchemaError> {
        let id = require_non_empty_str(value, "id")?;
        let number = require_u64(value, "number")?;
        if number == 0 {
            return Err(SchemaError::InvalidValue {
                field: "number",
                message: "task number must be >= 1".into(),
            });
        }
        let description = require_non_empty_str(value, "description")?;
        let required = require_bool(value, "required")?;
        let status_raw = require_non_empty_str(value, "status")?;
        let status = SlotStatus::parse(&status_raw)?;
        let label = match value.get("label") {
            None | Some(JsonValue::Null) => None,
            Some(label) => TaskLabel::from_json(label)?,
        };
        Ok(Self {
            id,
            number,
            label,
            description,
            required,
            status,
        })
    }
}

/// One rubric criterion extracted from the assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RubricCriterion {
    /// Stable criterion identifier (for example `"R1"`).
    pub id: String,
    /// Criterion label or category.
    pub name: String,
    /// Optional weight or points (for example `"25%"` or `"20 pts"`).
    pub weight: Option<String>,
    /// Description of what satisfies the criterion.
    pub description: String,
    /// Provenance status.
    pub status: SlotStatus,
}

impl RubricCriterion {
    /// Serializes this rubric criterion to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("name".into(), JsonValue::string(&self.name)),
            ("weight".into(), opt_str_to_json(self.weight.as_deref())),
            ("description".into(), JsonValue::string(&self.description)),
            ("status".into(), JsonValue::string(self.status.as_str())),
        ])
    }

    /// Deserializes and validates a [`RubricCriterion`].
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if required fields are missing or malformed.
    pub fn from_json(value: &JsonValue) -> Result<Self, SchemaError> {
        let id = require_non_empty_str(value, "id")?;
        let name = require_non_empty_str(value, "name")?;
        let weight = optional_str(value, "weight")?;
        let description = require_str(value, "description")?;
        let status_raw = require_non_empty_str(value, "status")?;
        let status = SlotStatus::parse(&status_raw)?;
        Ok(Self {
            id,
            name,
            weight,
            description,
            status,
        })
    }
}

/// Formatting and structural constraints extracted from an assignment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormatRules {
    /// Detected or specified citation style (for example `"APA"`, `"MLA"`, `"Chicago"`).
    pub citation_style: Option<String>,
    /// Minimum word count, if specified.
    pub word_count_min: Option<u64>,
    /// Maximum word count, if specified.
    pub word_count_max: Option<u64>,
    /// Minimum page count, if specified.
    pub page_count_min: Option<u64>,
    /// Maximum page count, if specified.
    pub page_count_max: Option<u64>,
    /// Whether a header block is requested.
    pub header_required: bool,
    /// Whether a student/author name slot is requested.
    pub name_slot: bool,
    /// Whether a date slot is requested.
    pub date_slot: bool,
    /// Explicit date format string requested by the assignment, if any.
    pub date_format: Option<String>,
    /// Required section headings, if specified.
    pub required_headings: Vec<String>,
}

impl FormatRules {
    /// Serializes format rules to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "citation_style".into(),
                opt_str_to_json(self.citation_style.as_deref()),
            ),
            (
                "word_count_min".into(),
                opt_u64_to_json(self.word_count_min),
            ),
            (
                "word_count_max".into(),
                opt_u64_to_json(self.word_count_max),
            ),
            (
                "page_count_min".into(),
                opt_u64_to_json(self.page_count_min),
            ),
            (
                "page_count_max".into(),
                opt_u64_to_json(self.page_count_max),
            ),
            (
                "header_required".into(),
                JsonValue::Bool(self.header_required),
            ),
            ("name_slot".into(), JsonValue::Bool(self.name_slot)),
            ("date_slot".into(), JsonValue::Bool(self.date_slot)),
            (
                "date_format".into(),
                opt_str_to_json(self.date_format.as_deref()),
            ),
            (
                "required_headings".into(),
                JsonValue::Array(
                    self.required_headings
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
        ])
    }

    /// Deserializes and validates [`FormatRules`].
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if fields have wrong types or invalid ranges.
    pub fn from_json(value: &JsonValue) -> Result<Self, SchemaError> {
        if value.as_object().is_none() {
            return Err(SchemaError::InvalidValue {
                field: "format_rules",
                message: "format_rules must be an object".into(),
            });
        }
        let citation_style = optional_str(value, "citation_style")?;
        let word_count_min = optional_u64(value, "word_count_min")?;
        let word_count_max = optional_u64(value, "word_count_max")?;
        if let (Some(min), Some(max)) = (word_count_min, word_count_max)
            && min > max
        {
            return Err(SchemaError::InvalidValue {
                field: "word_count_min",
                message: "word_count_min cannot exceed word_count_max".into(),
            });
        }
        let page_count_min = optional_u64(value, "page_count_min")?;
        let page_count_max = optional_u64(value, "page_count_max")?;
        if let (Some(min), Some(max)) = (page_count_min, page_count_max)
            && min > max
        {
            return Err(SchemaError::InvalidValue {
                field: "page_count_min",
                message: "page_count_min cannot exceed page_count_max".into(),
            });
        }
        let header_required = require_bool(value, "header_required")?;
        let name_slot = require_bool(value, "name_slot")?;
        let date_slot = require_bool(value, "date_slot")?;
        let date_format = optional_str(value, "date_format")?;
        let required_headings = require_str_array(value, "required_headings")?;
        Ok(Self {
            citation_style,
            word_count_min,
            word_count_max,
            page_count_min,
            page_count_max,
            header_required,
            name_slot,
            date_slot,
            date_format,
            required_headings,
        })
    }
}

/// A real gap that homeworky could not infer from sources or the profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenGap {
    /// Stable question identifier (for example `"Q1"`).
    pub id: String,
    /// Brief or schema field this gap relates to.
    pub field: String,
    /// Concise question for the user.
    pub question: String,
    /// Short context explaining why this matters.
    pub context: String,
    /// Optional multiple-choice options for a quick reply.
    pub choices: Vec<String>,
    /// User-provided answer once resolved.
    pub answer: Option<String>,
}

impl OpenGap {
    /// Serializes an [`OpenGap`] to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("field".into(), JsonValue::string(&self.field)),
            ("question".into(), JsonValue::string(&self.question)),
            ("context".into(), JsonValue::string(&self.context)),
            (
                "choices".into(),
                JsonValue::Array(self.choices.iter().map(JsonValue::string).collect()),
            ),
            ("answer".into(), opt_str_to_json(self.answer.as_deref())),
        ])
    }

    /// Deserializes and validates an [`OpenGap`].
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if required fields are missing or malformed.
    pub fn from_json(value: &JsonValue) -> Result<Self, SchemaError> {
        let id = require_non_empty_str(value, "id")?;
        let field = require_non_empty_str(value, "field")?;
        let question = require_non_empty_str(value, "question")?;
        let context = require_str(value, "context")?;
        let choices = require_str_array(value, "choices")?;
        let answer = optional_str(value, "answer")?;
        Ok(Self {
            id,
            field,
            question,
            context,
            choices,
            answer,
        })
    }
}

/// Versioned `requirements.json` document stored in `work/<job-id>/requirements.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirements {
    /// Schema version (must equal [`SCHEMA_VERSION`]).
    pub schema_version: u64,
    /// Validated job identifier.
    pub job_id: String,
    /// Assignment title or short label.
    pub title: String,
    /// Deliverable output mode (`fill`, `compose`, `both`), or `None` when genuinely undetermined
    /// and listed in `open_gaps` (never guessed).
    pub output_mode: Option<OutputMode>,
    /// Provenance status of `output_mode`.
    pub output_mode_status: SlotStatus,
    /// Numbered tasks and explicit requirements.
    pub tasks: Vec<RequirementTask>,
    /// Rubric criteria extracted from the assignment.
    pub rubric: Vec<RubricCriterion>,
    /// Source label/filename that supplied the authoritative rubric, when known.
    pub rubric_source: Option<String>,
    /// Formatting rules and header/name/date slots.
    pub format_rules: FormatRules,
    /// Open gaps requiring user input.
    pub open_gaps: Vec<OpenGap>,
    /// The worksheet shows more numbered questions or blanks than `tasks` holds.
    pub has_more_questions: bool,
}

impl Requirements {
    /// Serializes this document to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let mode_val = match self.output_mode {
            Some(mode) => JsonValue::string(mode.as_str()),
            None => JsonValue::Null,
        };
        let mut fields = vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("output_mode".into(), mode_val),
            (
                "output_mode_status".into(),
                JsonValue::string(self.output_mode_status.as_str()),
            ),
            (
                "tasks".into(),
                JsonValue::Array(self.tasks.iter().map(RequirementTask::to_json).collect()),
            ),
            (
                "rubric".into(),
                JsonValue::Array(self.rubric.iter().map(RubricCriterion::to_json).collect()),
            ),
            (
                "rubric_source".into(),
                opt_str_to_json(self.rubric_source.as_deref()),
            ),
            ("format_rules".into(), self.format_rules.to_json()),
            (
                "open_gaps".into(),
                JsonValue::Array(self.open_gaps.iter().map(OpenGap::to_json).collect()),
            ),
        ];
        if self.has_more_questions {
            fields.push(("has_more_questions".into(), JsonValue::Bool(true)));
        }
        JsonValue::Object(fields)
    }

    /// Serializes this document to pretty JSON text.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        self.to_json().to_pretty_string()
    }

    /// Parses and validates a `requirements.json` document from a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if JSON parsing fails, the schema version is unsupported,
    /// required fields are missing, or `output_mode` is unrecognized.
    pub fn from_json_str(raw: &str) -> Result<Self, SchemaError> {
        let value = json::parse(raw)?;
        Self::from_json(&value)
    }

    /// Validates and builds [`Requirements`] from a parsed [`JsonValue`].
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if any required field is missing or invalid.
    pub fn from_json(value: &JsonValue) -> Result<Self, SchemaError> {
        if value.as_object().is_none() {
            return Err(SchemaError::InvalidValue {
                field: "root",
                message: "requirements document must be a JSON object".into(),
            });
        }
        let schema_version = require_u64(value, "schema_version")?;
        if schema_version != SCHEMA_VERSION {
            return Err(SchemaError::UnsupportedVersion {
                found: schema_version,
                supported: SCHEMA_VERSION,
            });
        }
        let job_id = require_non_empty_str(value, "job_id")?;
        validate_id(&job_id)?;
        let title = require_non_empty_str(value, "title")?;

        let Some(mode_val) = value.get("output_mode") else {
            return Err(SchemaError::MissingField("output_mode"));
        };
        let output_mode = match mode_val {
            JsonValue::String(s) => Some(OutputMode::parse(s)?),
            JsonValue::Null => None,
            _ => {
                return Err(SchemaError::InvalidValue {
                    field: "output_mode",
                    message: "output_mode must be 'fill', 'compose', 'both', or null".into(),
                });
            }
        };

        let output_mode_status = match value.get("output_mode_status") {
            Some(JsonValue::String(s)) => SlotStatus::parse(s)?,
            Some(_) => {
                return Err(SchemaError::InvalidValue {
                    field: "output_mode_status",
                    message: "output_mode_status must be a string".into(),
                });
            }
            None => {
                if output_mode.is_some() {
                    SlotStatus::Quoted
                } else {
                    SlotStatus::Missing
                }
            }
        };

        if output_mode.is_none() && output_mode_status != SlotStatus::Missing {
            return Err(SchemaError::InvalidValue {
                field: "output_mode_status",
                message: "output_mode_status must be 'missing' when output_mode is null".into(),
            });
        }

        let tasks_arr = require_array(value, "tasks")?;
        let mut tasks = Vec::with_capacity(tasks_arr.len());
        for item in tasks_arr {
            tasks.push(RequirementTask::from_json(item)?);
        }

        let rubric_arr = require_array(value, "rubric")?;
        let mut rubric = Vec::with_capacity(rubric_arr.len());
        for item in rubric_arr {
            rubric.push(RubricCriterion::from_json(item)?);
        }
        let rubric_source = optional_str(value, "rubric_source")?;

        let Some(format_val) = value.get("format_rules") else {
            return Err(SchemaError::MissingField("format_rules"));
        };
        let format_rules = FormatRules::from_json(format_val)?;

        let gaps_arr = require_array(value, "open_gaps")?;
        let mut open_gaps = Vec::with_capacity(gaps_arr.len());
        for item in gaps_arr {
            open_gaps.push(OpenGap::from_json(item)?);
        }

        Ok(Self {
            schema_version,
            job_id,
            title,
            output_mode,
            output_mode_status,
            tasks,
            rubric,
            rubric_source,
            format_rules,
            open_gaps,
            has_more_questions: matches!(
                value.get("has_more_questions"),
                Some(JsonValue::Bool(true))
            ),
        })
    }

    /// Writes this document to `path` as pretty JSON.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::Io`] if writing fails.
    pub fn write_to_file(&self, path: &Path) -> Result<(), SchemaError> {
        write_atomic(path, self.to_json_string().as_bytes())?;
        Ok(())
    }

    /// Reads and validates a `requirements.json` file from disk.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if reading or parsing fails.
    pub fn read_from_file(path: &Path) -> Result<Self, SchemaError> {
        let raw = fs::read_to_string(path)?;
        Self::from_json_str(&raw)
    }
}

/// Shared `questions.json` file used by CLI and MCP for open gaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionsFile {
    /// Schema version (must equal [`SCHEMA_VERSION`]).
    pub schema_version: u64,
    /// Validated job identifier.
    pub job_id: String,
    /// Open or answered gap questions.
    pub questions: Vec<OpenGap>,
}

impl QuestionsFile {
    /// Serializes to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            (
                "questions".into(),
                JsonValue::Array(self.questions.iter().map(OpenGap::to_json).collect()),
            ),
        ])
    }

    /// Parses and validates a [`QuestionsFile`] from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] if the document is invalid.
    pub fn from_json_str(raw: &str) -> Result<Self, SchemaError> {
        let value = json::parse(raw)?;
        let schema_version = require_u64(&value, "schema_version")?;
        if schema_version != SCHEMA_VERSION {
            return Err(SchemaError::UnsupportedVersion {
                found: schema_version,
                supported: SCHEMA_VERSION,
            });
        }
        let job_id = require_non_empty_str(&value, "job_id")?;
        validate_id(&job_id)?;
        let arr = require_array(&value, "questions")?;
        let mut questions = Vec::with_capacity(arr.len());
        for item in arr {
            questions.push(OpenGap::from_json(item)?);
        }
        Ok(Self {
            schema_version,
            job_id,
            questions,
        })
    }

    /// Writes `questions.json` to disk.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::Io`] on write failure.
    pub fn write_to_file(&self, path: &Path) -> Result<(), SchemaError> {
        write_atomic(path, self.to_json().to_pretty_string().as_bytes())?;
        Ok(())
    }

    /// Reads and validates `questions.json` from disk.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError`] on read or validation failure.
    pub fn read_from_file(path: &Path) -> Result<Self, SchemaError> {
        let raw = fs::read_to_string(path)?;
        Self::from_json_str(&raw)
    }
}

/// Errors produced when reading, parsing, or validating schema documents.
#[derive(Debug)]
pub enum SchemaError {
    /// Underlying JSON syntax error.
    Json(JsonError),
    /// Invalid identifier.
    Path(PathError),
    /// Unsupported schema version.
    UnsupportedVersion {
        /// Version found in the document.
        found: u64,
        /// Version supported by this binary.
        supported: u64,
    },
    /// Required field is absent.
    MissingField(&'static str),
    /// Field exists but has an invalid type or value.
    InvalidValue {
        /// Name of the offending field.
        field: &'static str,
        /// Explanation of the validation failure.
        message: String,
    },
    /// Filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "{err}"),
            Self::Path(err) => write!(f, "{err}"),
            Self::UnsupportedVersion { found, supported } => write!(
                f,
                "unsupported schema_version {found} (supported: {supported})"
            ),
            Self::MissingField(field) => write!(f, "missing required field '{field}'"),
            Self::InvalidValue { field, message } => {
                write!(f, "invalid value for field '{field}': {message}")
            }
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for SchemaError {}

impl From<JsonError> for SchemaError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<PathError> for SchemaError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<io::Error> for SchemaError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

fn opt_str_to_json(val: Option<&str>) -> JsonValue {
    match val {
        Some(s) => JsonValue::string(s),
        None => JsonValue::Null,
    }
}

fn opt_u64_to_json(val: Option<u64>) -> JsonValue {
    match val {
        Some(n) => JsonValue::u64(n),
        None => JsonValue::Null,
    }
}

fn require_u64(obj: &JsonValue, field: &'static str) -> Result<u64, SchemaError> {
    let Some(val) = obj.get(field) else {
        return Err(SchemaError::MissingField(field));
    };
    val.as_u64().ok_or_else(|| SchemaError::InvalidValue {
        field,
        message: "expected non-negative integer".into(),
    })
}

fn require_bool(obj: &JsonValue, field: &'static str) -> Result<bool, SchemaError> {
    let Some(val) = obj.get(field) else {
        return Err(SchemaError::MissingField(field));
    };
    val.as_bool().ok_or_else(|| SchemaError::InvalidValue {
        field,
        message: "expected boolean".into(),
    })
}

fn require_str(obj: &JsonValue, field: &'static str) -> Result<String, SchemaError> {
    let Some(val) = obj.get(field) else {
        return Err(SchemaError::MissingField(field));
    };
    val.as_str()
        .map(str::to_owned)
        .ok_or_else(|| SchemaError::InvalidValue {
            field,
            message: "expected string".into(),
        })
}

fn require_non_empty_str(obj: &JsonValue, field: &'static str) -> Result<String, SchemaError> {
    let s = require_str(obj, field)?;
    if s.trim().is_empty() {
        return Err(SchemaError::InvalidValue {
            field,
            message: "must not be empty".into(),
        });
    }
    Ok(s)
}

fn optional_str(obj: &JsonValue, field: &'static str) -> Result<Option<String>, SchemaError> {
    match obj.get(field) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(SchemaError::InvalidValue {
            field,
            message: "expected string or null".into(),
        }),
    }
}

fn optional_u64(obj: &JsonValue, field: &'static str) -> Result<Option<u64>, SchemaError> {
    match obj.get(field) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(val) => val
            .as_u64()
            .map(Some)
            .ok_or_else(|| SchemaError::InvalidValue {
                field,
                message: "expected non-negative integer or null".into(),
            }),
    }
}

fn require_array<'a>(
    obj: &'a JsonValue,
    field: &'static str,
) -> Result<&'a [JsonValue], SchemaError> {
    let Some(val) = obj.get(field) else {
        return Err(SchemaError::MissingField(field));
    };
    val.as_array().ok_or_else(|| SchemaError::InvalidValue {
        field,
        message: "expected array".into(),
    })
}

fn require_str_array(obj: &JsonValue, field: &'static str) -> Result<Vec<String>, SchemaError> {
    let arr = require_array(obj, field)?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(SchemaError::InvalidValue {
                field,
                message: "array items must be strings".into(),
            });
        };
        out.push(s.to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_requirements(mode: OutputMode) -> Requirements {
        Requirements {
            schema_version: SCHEMA_VERSION,
            job_id: "sample-job-1".into(),
            title: "Sample Assignment".into(),
            output_mode: Some(mode),
            output_mode_status: SlotStatus::Quoted,
            tasks: vec![RequirementTask {
                id: "T1".into(),
                number: 1,
                label: None,
                description: "Explain the thesis".into(),
                required: true,
                status: SlotStatus::Quoted,
            }],
            rubric: vec![RubricCriterion {
                id: "R1".into(),
                name: "Thesis".into(),
                weight: Some("30%".into()),
                description: "Clear central claim".into(),
                status: SlotStatus::Quoted,
            }],
            rubric_source: Some("rubric.txt".into()),
            format_rules: FormatRules {
                citation_style: Some("MLA".into()),
                word_count_min: Some(500),
                word_count_max: Some(750),
                page_count_min: None,
                page_count_max: None,
                header_required: true,
                name_slot: true,
                date_slot: true,
                date_format: Some("Month D, YYYY".into()),
                required_headings: vec!["Introduction".into(), "Conclusion".into()],
            },
            open_gaps: vec![],
            has_more_questions: false,
        }
    }

    #[test]
    fn round_trips_all_output_modes() {
        for mode in [OutputMode::Fill, OutputMode::Compose, OutputMode::Both] {
            let doc = sample_requirements(mode);
            let encoded = doc.to_json_string();
            let decoded = Requirements::from_json_str(&encoded).expect("valid requirements JSON");
            assert_eq!(decoded, doc);
        }
    }

    #[test]
    fn rejects_unknown_output_mode() {
        let raw = r#"{
            "schema_version": 1,
            "job_id": "bad-mode",
            "title": "Test",
            "output_mode": "slideshow",
            "output_mode_status": "quoted",
            "tasks": [],
            "rubric": [],
            "format_rules": {
                "citation_style": null,
                "word_count_min": null,
                "word_count_max": null,
                "page_count_min": null,
                "page_count_max": null,
                "header_required": false,
                "name_slot": false,
                "date_slot": false,
                "date_format": null,
                "required_headings": []
            },
            "open_gaps": []
        }"#;
        let err = Requirements::from_json_str(raw).expect_err("must reject unknown output_mode");
        assert!(matches!(
            err,
            SchemaError::InvalidValue {
                field: "output_mode",
                ..
            }
        ));
    }

    #[test]
    fn rejects_missing_required_fields_and_bad_version() {
        let missing_title = r#"{
            "schema_version": 1,
            "job_id": "missing-title",
            "output_mode": "compose",
            "tasks": [],
            "rubric": [],
            "format_rules": {
                "header_required": false,
                "name_slot": false,
                "date_slot": false,
                "required_headings": []
            },
            "open_gaps": []
        }"#;
        let err = Requirements::from_json_str(missing_title).expect_err("missing title must fail");
        assert!(matches!(err, SchemaError::MissingField("title")));

        let bad_version = r#"{
            "schema_version": 99,
            "job_id": "v99",
            "title": "Future",
            "output_mode": "compose",
            "tasks": [],
            "rubric": [],
            "format_rules": {
                "header_required": false,
                "name_slot": false,
                "date_slot": false,
                "required_headings": []
            },
            "open_gaps": []
        }"#;
        let err = Requirements::from_json_str(bad_version).expect_err("unsupported version fails");
        assert!(matches!(
            err,
            SchemaError::UnsupportedVersion {
                found: 99,
                supported: 1
            }
        ));
    }
}
