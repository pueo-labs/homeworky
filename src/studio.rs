//! Optional, local-first Learning Studio for personal interests and aspirational roles (#51).
//!
//! Invariants:
//! - Strictly opt-in and separate from conventional homework (`work/`, `output/`, `profiles/`,
//!   and `courses/` are never modified by Learning Studio).
//! - Lives privately under `<data-dir>/learning-studio/<profile-id>/` with strict per-profile
//!   isolation, symlink refusal, and atomic `0o600` (on Unix) writes.
//! - Zero external dependencies, `$0` local-only default (`SourcePolicy::LocalOnly`,
//!   `max_cost_cents = 0`), no account, no school submission, no grade, and no credential claim.
//! - Separates `ArtifactAuthor::ModelWorkedExample` from `ArtifactAuthor::LearnerAttempt` and
//!   `ArtifactAuthor::LearnerNearTransfer`. A model-authored worked example or an unverified
//!   or assisted attempt can never earn `MasteryState::DemonstratedUnaided`.

pub mod cli;
pub mod compare;
pub mod harness;
pub mod visual_lab;

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::json::{self, JsonError, JsonValue};
use crate::passages::sha256_hex;
use crate::paths::{
    DataDir, MAX_TEXT_FILE_BYTES, PathError, read_bounded_text_file, validate_id,
    write_private_atomic,
};
use crate::retention::now_epoch_secs;

/// Schema version for persisted Learning Studio profiles, plans, and bundles.
pub const STUDIO_SCHEMA_VERSION: u64 = 1;

/// Minimum allowed session budget in minutes.
pub const MIN_SESSION_MINUTES: u32 = 5;

/// Maximum allowed session budget in minutes (4 hours).
pub const MAX_SESSION_MINUTES: u32 = 240;

/// Maximum allowed weekly time budget in minutes (40 hours).
pub const MAX_WEEKLY_MINUTES: u32 = 2_400;

/// Maximum number of interests stored on one Learning Studio profile.
pub const MAX_INTERESTS: usize = 12;

/// Maximum character length for a free-text aspiration, interest, or experience note.
pub const MAX_SHORT_TEXT_CHARS: usize = 160;

/// Maximum character length for an artifact summary or verifier note.
pub const MAX_SUMMARY_CHARS: usize = 600;

/// Maximum local source documents attached to one Learning Studio plan.
pub const MAX_STUDIO_SOURCES: usize = 16;

/// Maximum saved artifacts per Learning Studio profile.
pub const MAX_STUDIO_ARTIFACTS: usize = 128;

/// Maximum persisted steering history entries per profile.
pub const MAX_STEERING_HISTORY: usize = 128;

/// Errors returned by Learning Studio operations.
#[derive(Debug)]
pub enum StudioError {
    /// Invalid profile, milestone, or artifact identifier or path boundary error.
    Path(PathError),
    /// JSON parse failure while reading Learning Studio state.
    Json(JsonError),
    /// Underlying filesystem I/O error.
    Io(io::Error),
    /// Invalid Learning Studio profile field or time budget.
    InvalidProfile(String),
    /// Invalid steering action, source attachment, or visual lab parameter.
    InvalidInput(String),
    /// Requested Learning Studio profile or milestone was not found.
    NotFound(String),
    /// Stored state belongs to a different profile identifier than requested.
    ScopeMismatch {
        /// Expected profile identifier.
        expected: String,
        /// Actual profile identifier stored in the file.
        actual: String,
    },
    /// Attempted to claim unaided mastery without an independently verified unaided learner attempt.
    UnearnedMasteryClaim(String),
    /// Attempted to persist portfolio notes without explicit learner consent.
    PortfolioConsentRequired,
    /// Deletion requires explicit confirmation to prevent unrequested data loss.
    DeleteConfirmationRequired,
    /// Symlink or unsafe filesystem target rejected.
    UnsafePath(String),
    /// Paid or non-local route attempted when profile enforces `$0` local-only or cost ceiling.
    CostCeilingExceeded(String),
    /// Referenced local evidence source was revoked or altered since attachment.
    EvidenceRevoked(String),
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "learning studio JSON error: {err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::InvalidProfile(msg) => write!(f, "invalid learning studio profile: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid learning studio input: {msg}"),
            Self::NotFound(msg) => write!(f, "learning studio item not found: {msg}"),
            Self::ScopeMismatch { expected, actual } => write!(
                f,
                "learning studio profile mismatch: expected '{expected}', found '{actual}'"
            ),
            Self::UnearnedMasteryClaim(msg) => {
                write!(f, "unearned mastery claim rejected: {msg}")
            }
            Self::PortfolioConsentRequired => {
                write!(
                    f,
                    "saving portfolio notes requires explicit learner consent"
                )
            }
            Self::DeleteConfirmationRequired => {
                write!(
                    f,
                    "deleting learning studio state requires explicit confirmation"
                )
            }
            Self::UnsafePath(msg) => write!(f, "unsafe learning studio path: {msg}"),
            Self::CostCeilingExceeded(msg) => {
                write!(f, "learning studio cost ceiling exceeded: {msg}")
            }
            Self::EvidenceRevoked(msg) => {
                write!(f, "learning studio evidence revoked: {msg}")
            }
        }
    }
}

impl std::error::Error for StudioError {}

impl From<PathError> for StudioError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<JsonError> for StudioError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<io::Error> for StudioError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Bounded session and weekly time budget for adaptive scheduling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeBudget {
    /// Target minutes for a single focused study session (`5..=240`).
    pub session_minutes: u32,
    /// Total minutes available per week (`session_minutes..=2400`).
    pub weekly_minutes: u32,
}

impl TimeBudget {
    /// Creates and validates a bounded [`TimeBudget`].
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] when session or weekly minutes are out of range
    /// or when `weekly_minutes < session_minutes`.
    pub fn new(session_minutes: u32, weekly_minutes: u32) -> Result<Self, StudioError> {
        let budget = Self {
            session_minutes,
            weekly_minutes,
        };
        budget.validate()?;
        Ok(budget)
    }

    /// Validates time-budget bounds.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] on zero, over-limit, or contradictory budgets.
    pub fn validate(self) -> Result<(), StudioError> {
        if !(MIN_SESSION_MINUTES..=MAX_SESSION_MINUTES).contains(&self.session_minutes) {
            return Err(StudioError::InvalidProfile(format!(
                "session_minutes {} must be in {}..={}",
                self.session_minutes, MIN_SESSION_MINUTES, MAX_SESSION_MINUTES
            )));
        }
        if self.weekly_minutes < self.session_minutes || self.weekly_minutes > MAX_WEEKLY_MINUTES {
            return Err(StudioError::InvalidProfile(format!(
                "weekly_minutes {} must be in {}..={}",
                self.weekly_minutes, self.session_minutes, MAX_WEEKLY_MINUTES
            )));
        }
        Ok(())
    }

    /// Maximum whole sessions fitting in the weekly budget (at least 1).
    #[must_use]
    pub const fn max_sessions_per_week(self) -> u32 {
        match self.weekly_minutes.checked_div(self.session_minutes) {
            Some(n) => n,
            None => 0,
        }
    }
}

/// Learner's preferred study medium.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LearningMedium {
    /// Hands-on design, coding, or build exercises.
    HandsOnLab,
    /// Annotated worked examples before trying variations.
    WorkedExample,
    /// Concise source reading and structured notes.
    ReadingAndNotes,
    /// Interactive tutor Q&A and premise critique.
    GuidedDiscussion,
    /// Balanced mix of examples, labs, and reflection.
    #[default]
    Mixed,
}

impl LearningMedium {
    /// Stable lowercase identifier used in JSON and CLI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HandsOnLab => "hands-on",
            Self::WorkedExample => "worked-example",
            Self::ReadingAndNotes => "reading",
            Self::GuidedDiscussion => "discussion",
            Self::Mixed => "mixed",
        }
    }

    /// Parses a medium name from CLI or JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] on unrecognized medium names.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hands-on" | "hands_on" | "lab" => Ok(Self::HandsOnLab),
            "worked-example" | "worked_example" | "example" => Ok(Self::WorkedExample),
            "reading" | "notes" => Ok(Self::ReadingAndNotes),
            "discussion" | "tutor" => Ok(Self::GuidedDiscussion),
            "mixed" => Ok(Self::Mixed),
            other => Err(StudioError::InvalidProfile(format!(
                "unknown learning medium '{other}'"
            ))),
        }
    }
}

/// Evidence source policy for Learning Studio (`LocalOnly` by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourcePolicy {
    /// Strictly offline local corpus and user-supplied documents only.
    #[default]
    LocalOnly,
    /// Explicitly permitted public sources in addition to local documents (still opt-in).
    ExplicitPublicSources,
}

impl SourcePolicy {
    /// Stable lowercase identifier used in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalOnly => "local-only",
            Self::ExplicitPublicSources => "explicit-public",
        }
    }

    /// Parses a source policy string.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] on unrecognized policy names.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local-only" | "local" => Ok(Self::LocalOnly),
            "explicit-public" | "public" => Ok(Self::ExplicitPublicSources),
            other => Err(StudioError::InvalidProfile(format!(
                "unknown source policy '{other}'"
            ))),
        }
    }
}

/// Lifecycle state of a learner's private Learning Studio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudioStatus {
    /// Studio is active and ready for planning or practice.
    #[default]
    Active,
    /// Studio is paused by the learner; no plan pressure or streak penalties apply.
    Paused,
}

impl StudioStatus {
    /// Stable lowercase identifier used in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
        }
    }

    /// Parses a status string.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] on unrecognized status values.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim() {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            other => Err(StudioError::InvalidProfile(format!(
                "unknown studio status '{other}'"
            ))),
        }
    }
}

/// Private, learner-owned Learning Studio profile (strictly separate from school assignments).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioProfile {
    /// Schema version (`STUDIO_SCHEMA_VERSION`).
    pub schema_version: u64,
    /// Validated profile identifier isolating this studio from other profiles.
    pub profile_id: String,
    /// Optional aspirational role (for example `"AI systems architect"`, `"musician"`, or `None`).
    pub aspiration: Option<String>,
    /// Personal interests (may be empty for open `"surprise me"` exploration).
    pub interests: Vec<String>,
    /// Free-text current experience description (may be empty).
    pub experience: String,
    /// Bounded session and weekly time budget.
    pub time_budget: TimeBudget,
    /// Preferred learning medium.
    pub preferred_medium: LearningMedium,
    /// Source policy (`LocalOnly` by default).
    pub source_policy: SourcePolicy,
    /// Maximum allowed paid spend in USD cents (`0` by default: strictly `$0` local).
    pub max_cost_cents: u64,
    /// Whether learner consented to save portfolio/notes locally (`false` by default).
    pub consent_portfolio: bool,
    /// Whether remote profile sharing is authorized (must stay `false` in offline local mode).
    pub allow_remote_profile_sharing: bool,
    /// Current lifecycle state (`Active` or `Paused`).
    pub status: StudioStatus,
    /// Creation timestamp (Unix epoch seconds).
    pub created_epoch_secs: u64,
    /// Last modification timestamp (Unix epoch seconds).
    pub updated_epoch_secs: u64,
}

impl StudioProfile {
    /// Creates a validated `$0` local-only Learning Studio profile.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] if `profile_id`, free-text fields, interests, or `time_budget`
    /// violate validation bounds.
    pub fn new(
        profile_id: &str,
        aspiration: Option<String>,
        interests: Vec<String>,
        experience: &str,
        time_budget: TimeBudget,
        preferred_medium: LearningMedium,
        consent_portfolio: bool,
    ) -> Result<Self, StudioError> {
        let now = now_epoch_secs();
        let cleaned_aspiration = aspiration
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let cleaned_interests = normalize_interests(interests)?;
        let profile = Self {
            schema_version: STUDIO_SCHEMA_VERSION,
            profile_id: profile_id.to_owned(),
            aspiration: cleaned_aspiration,
            interests: cleaned_interests,
            experience: experience.trim().to_owned(),
            time_budget,
            preferred_medium,
            source_policy: SourcePolicy::LocalOnly,
            max_cost_cents: 0,
            consent_portfolio,
            allow_remote_profile_sharing: false,
            status: StudioStatus::Active,
            created_epoch_secs: now,
            updated_epoch_secs: now,
        };
        profile.validate()?;
        Ok(profile)
    }

    /// Validates all profile fields, privacy invariants, and time-budget bounds.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] or [`StudioError::Path`] on any invalid field.
    pub fn validate(&self) -> Result<(), StudioError> {
        if self.schema_version != STUDIO_SCHEMA_VERSION {
            return Err(StudioError::InvalidProfile(format!(
                "unsupported schema_version {}",
                self.schema_version
            )));
        }
        validate_id(&self.profile_id)?;
        if let Some(asp) = &self.aspiration {
            validate_short_text("aspiration", asp, false)?;
        }
        if self.interests.len() > MAX_INTERESTS {
            return Err(StudioError::InvalidProfile(format!(
                "interests count {} exceeds limit {MAX_INTERESTS}",
                self.interests.len()
            )));
        }
        let mut seen = HashSet::new();
        for item in &self.interests {
            validate_short_text("interest", item, false)?;
            let norm = item.to_ascii_lowercase();
            if !seen.insert(norm) {
                return Err(StudioError::InvalidProfile(format!(
                    "duplicate interest '{item}'"
                )));
            }
        }
        validate_short_text("experience", &self.experience, true)?;
        self.time_budget.validate()?;
        if self.source_policy == SourcePolicy::LocalOnly && self.allow_remote_profile_sharing {
            return Err(StudioError::InvalidProfile(
                "local-only profile cannot enable remote profile sharing".into(),
            ));
        }
        Ok(())
    }

    /// Serializes this profile into deterministic [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            (
                "aspiration".into(),
                self.aspiration
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "interests".into(),
                JsonValue::Array(self.interests.iter().map(JsonValue::string).collect()),
            ),
            ("experience".into(), JsonValue::string(&self.experience)),
            (
                "session_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.session_minutes)),
            ),
            (
                "weekly_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.weekly_minutes)),
            ),
            (
                "preferred_medium".into(),
                JsonValue::string(self.preferred_medium.as_str()),
            ),
            (
                "source_policy".into(),
                JsonValue::string(self.source_policy.as_str()),
            ),
            ("max_cost_cents".into(), JsonValue::u64(self.max_cost_cents)),
            (
                "consent_portfolio".into(),
                JsonValue::Bool(self.consent_portfolio),
            ),
            (
                "allow_remote_profile_sharing".into(),
                JsonValue::Bool(self.allow_remote_profile_sharing),
            ),
            ("status".into(), JsonValue::string(self.status.as_str())),
            (
                "created_epoch_secs".into(),
                JsonValue::u64(self.created_epoch_secs),
            ),
            (
                "updated_epoch_secs".into(),
                JsonValue::u64(self.updated_epoch_secs),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
            ("not_a_school_submission".into(), JsonValue::Bool(true)),
        ])
    }

    /// Parses and validates a [`StudioProfile`] from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidProfile`] when required fields are missing or invalid.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let schema_version = req_u64(val, "schema_version")?;
        let profile_id = req_str(val, "profile_id")?.to_owned();
        let aspiration = match val.get("aspiration") {
            Some(JsonValue::Null) | None => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| StudioError::InvalidProfile("aspiration must be string".into()))?
                    .to_owned(),
            ),
        };
        let interests_arr = val
            .get_array("interests")
            .ok_or_else(|| StudioError::InvalidProfile("missing interests array".into()))?;
        let mut interests = Vec::with_capacity(interests_arr.len());
        for item in interests_arr {
            let text = item
                .as_str()
                .ok_or_else(|| StudioError::InvalidProfile("interest must be string".into()))?;
            interests.push(text.to_owned());
        }
        let experience = req_str(val, "experience")?.to_owned();
        let session_minutes = u32::try_from(req_u64(val, "session_minutes")?)
            .map_err(|_| StudioError::InvalidProfile("session_minutes out of range".into()))?;
        let weekly_minutes = u32::try_from(req_u64(val, "weekly_minutes")?)
            .map_err(|_| StudioError::InvalidProfile("weekly_minutes out of range".into()))?;
        let preferred_medium = LearningMedium::parse(req_str(val, "preferred_medium")?)?;
        let source_policy = SourcePolicy::parse(req_str(val, "source_policy")?)?;
        let max_cost_cents = req_u64(val, "max_cost_cents")?;
        let consent_portfolio = req_bool(val, "consent_portfolio")?;
        let allow_remote_profile_sharing = req_bool(val, "allow_remote_profile_sharing")?;
        let status = StudioStatus::parse(req_str(val, "status")?)?;
        let created_epoch_secs = req_u64(val, "created_epoch_secs")?;
        let updated_epoch_secs = req_u64(val, "updated_epoch_secs")?;

        let profile = Self {
            schema_version,
            profile_id,
            aspiration,
            interests,
            experience,
            time_budget: TimeBudget {
                session_minutes,
                weekly_minutes,
            },
            preferred_medium,
            source_policy,
            max_cost_cents,
            consent_portfolio,
            allow_remote_profile_sharing,
            status,
            created_epoch_secs,
            updated_epoch_secs,
        };
        profile.validate()?;
        Ok(profile)
    }
}

/// Available dynamic Learning Studio operations (not compulsory linear stages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioOperation {
    /// Gather and check evidence from selected local documents.
    Research,
    /// Draft or revise editable learning objectives.
    Plan,
    /// Explain concepts, tradeoffs, and mistakes from actual work.
    Teach,
    /// Produce a clearly labeled model-authored worked example.
    WorkedExample,
    /// Hands-on original practice exercise attempted by the learner.
    Practice,
    /// Unseen near-transfer challenge evaluating unaided application.
    NearTransfer,
    /// Reflect on tradeoffs, open questions, and next direction.
    Reflect,
    /// Open-ended `"surprise me"` exploration across interests.
    Explore,
}

impl StudioOperation {
    /// Stable lowercase identifier used in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Research => "research",
            Self::Plan => "plan",
            Self::Teach => "teach",
            Self::WorkedExample => "worked-example",
            Self::Practice => "practice",
            Self::NearTransfer => "near-transfer",
            Self::Reflect => "reflect",
            Self::Explore => "explore",
        }
    }

    /// Parses an operation string.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on unknown operation names.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim() {
            "research" => Ok(Self::Research),
            "plan" => Ok(Self::Plan),
            "teach" => Ok(Self::Teach),
            "worked-example" => Ok(Self::WorkedExample),
            "practice" => Ok(Self::Practice),
            "near-transfer" => Ok(Self::NearTransfer),
            "reflect" => Ok(Self::Reflect),
            "explore" => Ok(Self::Explore),
            other => Err(StudioError::InvalidInput(format!(
                "unknown studio operation '{other}'"
            ))),
        }
    }
}

/// Authorship label separating model worked examples from learner work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactAuthor {
    /// AI-authored worked example; never counts as learner mastery.
    ModelWorkedExample,
    /// Learner's own attempt on a practice exercise.
    LearnerAttempt,
    /// Learner's unaided attempt on an unseen near-transfer problem.
    LearnerNearTransfer,
}

impl ArtifactAuthor {
    /// Stable lowercase identifier used in JSON and CLI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelWorkedExample => "model-example",
            Self::LearnerAttempt => "learner-attempt",
            Self::LearnerNearTransfer => "learner-transfer",
        }
    }

    /// Parses an authorship label from CLI or JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on unrecognized labels.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "model-example" | "model_example" | "model" => Ok(Self::ModelWorkedExample),
            "learner-attempt" | "learner_attempt" | "attempt" => Ok(Self::LearnerAttempt),
            "learner-transfer" | "learner_transfer" | "transfer" => Ok(Self::LearnerNearTransfer),
            other => Err(StudioError::InvalidInput(format!(
                "unknown artifact author '{other}'"
            ))),
        }
    }
}

/// Honest checkpoint mastery state with explicit unattempted and unverified states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MasteryState {
    /// Checkpoint has not been attempted yet.
    #[default]
    Unattempted,
    /// Learner reviewed a model-authored worked example; explicitly NOT demonstrated mastery.
    WorkedExampleReviewed,
    /// Learner submitted an attempt that has not been independently verified.
    AttemptedUnverified,
    /// Learner attempt is in progress or partially verified.
    InProgress,
    /// Independently verified unaided learner performance on practice or near-transfer.
    DemonstratedUnaided,
    /// Learner explicitly skipped this milestone.
    Skipped,
}

impl MasteryState {
    /// Stable lowercase identifier used in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unattempted => "unattempted",
            Self::WorkedExampleReviewed => "worked-example-reviewed",
            Self::AttemptedUnverified => "attempted-unverified",
            Self::InProgress => "in-progress",
            Self::DemonstratedUnaided => "demonstrated-unaided",
            Self::Skipped => "skipped",
        }
    }

    /// Parses a mastery state string.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on unknown state names.
    pub fn parse(raw: &str) -> Result<Self, StudioError> {
        match raw.trim() {
            "unattempted" => Ok(Self::Unattempted),
            "worked-example-reviewed" => Ok(Self::WorkedExampleReviewed),
            "attempted-unverified" => Ok(Self::AttemptedUnverified),
            "in-progress" => Ok(Self::InProgress),
            "demonstrated-unaided" => Ok(Self::DemonstratedUnaided),
            "skipped" => Ok(Self::Skipped),
            other => Err(StudioError::InvalidInput(format!(
                "unknown mastery state '{other}'"
            ))),
        }
    }
}

/// Hash-pinned receipt for a local document attached to a Learning Studio plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioSourceRef {
    /// Stable source receipt ID (`L1`, `L2`, ...).
    pub id: String,
    /// Display title derived from filename.
    pub title: String,
    /// Local path provided by the learner.
    pub path: String,
    /// Lowercase SHA-256 hex digest of the file bytes.
    pub sha256: String,
    /// File size in bytes.
    pub bytes: u64,
    /// Extracted top keywords from the document for deterministic relevance matching.
    pub keywords: Vec<String>,
}

impl StudioSourceRef {
    /// Reads and hashes a regular, non-symlink local UTF-8 text file into a source receipt.
    ///
    /// # Errors
    ///
    /// Refuses symlinks, missing files, non-regular files, empty files, or files exceeding
    /// [`MAX_TEXT_FILE_BYTES`].
    pub fn from_local_file(id: &str, path: &Path) -> Result<Self, StudioError> {
        validate_id(id)?;
        let sym_meta = fs::symlink_metadata(path).map_err(|err| {
            StudioError::InvalidInput(format!("cannot inspect source '{}': {err}", path.display()))
        })?;
        if sym_meta.file_type().is_symlink() {
            return Err(StudioError::UnsafePath(format!(
                "symlink source refused: '{}'",
                path.display()
            )));
        }
        let text = read_bounded_text_file(path, MAX_TEXT_FILE_BYTES)?;
        if text.trim().is_empty() {
            return Err(StudioError::InvalidInput(format!(
                "source '{}' is empty",
                path.display()
            )));
        }
        let bytes = text.len() as u64;
        let digest = sha256_hex(text.as_bytes());
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("local-source")
            .to_owned();
        let keywords = extract_top_keywords(&text, 6);
        Ok(Self {
            id: id.to_owned(),
            title,
            path: path.display().to_string(),
            sha256: digest,
            bytes,
            keywords,
        })
    }

    /// Serializes this source receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("path".into(), JsonValue::string(&self.path)),
            ("sha256".into(), JsonValue::string(&self.sha256)),
            ("bytes".into(), JsonValue::u64(self.bytes)),
            (
                "keywords".into(),
                JsonValue::Array(self.keywords.iter().map(JsonValue::string).collect()),
            ),
        ])
    }

    /// Parses a source receipt from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on missing fields.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let id = req_str(val, "id")?.to_owned();
        validate_id(&id)?;
        let title = req_str(val, "title")?.to_owned();
        let path = req_str(val, "path")?.to_owned();
        let sha256 = req_str(val, "sha256")?.to_owned();
        let bytes = req_u64(val, "bytes")?;
        let kw_arr = val
            .get_array("keywords")
            .ok_or_else(|| StudioError::InvalidInput("missing source keywords".into()))?;
        let mut keywords = Vec::with_capacity(kw_arr.len());
        for kw in kw_arr {
            let s = kw
                .as_str()
                .ok_or_else(|| StudioError::InvalidInput("keyword must be string".into()))?;
            keywords.push(s.to_owned());
        }
        Ok(Self {
            id,
            title,
            path,
            sha256,
            bytes,
            keywords,
        })
    }
}

/// One editable, time-bounded milestone in a Learning Studio study plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioMilestone {
    /// Stable milestone identifier (`M1`, `M2`, ...).
    pub id: String,
    /// Clear, editable objective title tailored to the learner's role/interests.
    pub title: String,
    /// Primary operation chosen for this milestone.
    pub operation: StudioOperation,
    /// Scheduled duration in minutes (`<= time_budget.session_minutes`).
    pub duration_minutes: u32,
    /// Rationale explaining why this milestone fits the learner's goals and evidence.
    pub rationale: String,
    /// Local source receipt IDs grounding this milestone.
    pub source_ids: Vec<String>,
    /// Honest mastery state (starts `Unattempted`).
    pub mastery_state: MasteryState,
    /// Explicit note that this milestone is not a school grade or credential.
    pub uncertainty_note: String,
}

impl StudioMilestone {
    /// Serializes this milestone to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("title".into(), JsonValue::string(&self.title)),
            (
                "operation".into(),
                JsonValue::string(self.operation.as_str()),
            ),
            (
                "duration_minutes".into(),
                JsonValue::u64(u64::from(self.duration_minutes)),
            ),
            ("rationale".into(), JsonValue::string(&self.rationale)),
            (
                "source_ids".into(),
                JsonValue::Array(self.source_ids.iter().map(JsonValue::string).collect()),
            ),
            (
                "mastery_state".into(),
                JsonValue::string(self.mastery_state.as_str()),
            ),
            (
                "uncertainty_note".into(),
                JsonValue::string(&self.uncertainty_note),
            ),
        ])
    }

    /// Parses a milestone from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on missing or invalid fields.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let id = req_str(val, "id")?.to_owned();
        validate_id(&id)?;
        let title = req_str(val, "title")?.to_owned();
        let operation = StudioOperation::parse(req_str(val, "operation")?)?;
        let duration_minutes = u32::try_from(req_u64(val, "duration_minutes")?)
            .map_err(|_| StudioError::InvalidInput("duration_minutes out of range".into()))?;
        let rationale = req_str(val, "rationale")?.to_owned();
        let src_arr = val
            .get_array("source_ids")
            .ok_or_else(|| StudioError::InvalidInput("missing source_ids".into()))?;
        let mut source_ids = Vec::with_capacity(src_arr.len());
        for s in src_arr {
            let sid = s
                .as_str()
                .ok_or_else(|| StudioError::InvalidInput("source_id must be string".into()))?;
            source_ids.push(sid.to_owned());
        }
        let mastery_state = MasteryState::parse(req_str(val, "mastery_state")?)?;
        let uncertainty_note = req_str(val, "uncertainty_note")?.to_owned();
        Ok(Self {
            id,
            title,
            operation,
            duration_minutes,
            rationale,
            source_ids,
            mastery_state,
            uncertainty_note,
        })
    }
}

/// Independent verification evidence required before recording `DemonstratedUnaided`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationReceipt {
    /// Whether the learner completed the task without model drafting assistance.
    pub unaided: bool,
    /// Whether an independent check or rubric verified the artifact.
    pub independently_verified: bool,
    /// Short verifiable evidence note describing what was checked.
    pub verifier_note: String,
}

/// Recorded Learning Studio artifact separating model examples from learner attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioArtifact {
    /// Unique artifact identifier (`A1`, `A2`, ...).
    pub id: String,
    /// Target milestone identifier (`M1`, ...).
    pub milestone_id: String,
    /// Strict authorship label (`ModelWorkedExample`, `LearnerAttempt`, or `LearnerNearTransfer`).
    pub author: ArtifactAuthor,
    /// Concise summary of the artifact or attempt.
    pub summary: String,
    /// Resulting mastery state recorded for the milestone after this artifact.
    pub resulting_mastery: MasteryState,
    /// Whether this artifact was completed unaided by the learner.
    pub unaided: bool,
    /// Whether an independent verification check passed.
    pub independently_verified: bool,
    /// Optional verifier note.
    pub verifier_note: Option<String>,
    /// Source receipt IDs cited by this artifact.
    pub source_ids: Vec<String>,
    /// Timestamp (Unix epoch seconds).
    pub recorded_epoch_secs: u64,
}

impl StudioArtifact {
    /// Serializes this artifact to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("milestone_id".into(), JsonValue::string(&self.milestone_id)),
            ("author".into(), JsonValue::string(self.author.as_str())),
            ("summary".into(), JsonValue::string(&self.summary)),
            (
                "resulting_mastery".into(),
                JsonValue::string(self.resulting_mastery.as_str()),
            ),
            ("unaided".into(), JsonValue::Bool(self.unaided)),
            (
                "independently_verified".into(),
                JsonValue::Bool(self.independently_verified),
            ),
            (
                "verifier_note".into(),
                self.verifier_note
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "source_ids".into(),
                JsonValue::Array(self.source_ids.iter().map(JsonValue::string).collect()),
            ),
            (
                "recorded_epoch_secs".into(),
                JsonValue::u64(self.recorded_epoch_secs),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
        ])
    }

    /// Parses an artifact from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on invalid fields.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let id = req_str(val, "id")?.to_owned();
        validate_id(&id)?;
        let milestone_id = req_str(val, "milestone_id")?.to_owned();
        validate_id(&milestone_id)?;
        let author = ArtifactAuthor::parse(req_str(val, "author")?)?;
        let summary = req_str(val, "summary")?.to_owned();
        let resulting_mastery = MasteryState::parse(req_str(val, "resulting_mastery")?)?;
        let unaided = req_bool(val, "unaided")?;
        let independently_verified = req_bool(val, "independently_verified")?;
        let verifier_note = match val.get("verifier_note") {
            Some(JsonValue::Null) | None => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| {
                        StudioError::InvalidInput("verifier_note must be string".into())
                    })?
                    .to_owned(),
            ),
        };
        let src_arr = val
            .get_array("source_ids")
            .ok_or_else(|| StudioError::InvalidInput("missing artifact source_ids".into()))?;
        let mut source_ids = Vec::with_capacity(src_arr.len());
        for s in src_arr {
            let sid = s
                .as_str()
                .ok_or_else(|| StudioError::InvalidInput("source_id must be string".into()))?;
            source_ids.push(sid.to_owned());
        }
        let recorded_epoch_secs = req_u64(val, "recorded_epoch_secs")?;
        Ok(Self {
            id,
            milestone_id,
            author,
            summary,
            resulting_mastery,
            unaided,
            independently_verified,
            verifier_note,
            source_ids,
            recorded_epoch_secs,
        })
    }
}

/// Steering actions allowing the learner to redirect, pause, skip, or explore dynamically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteeringAction {
    /// Pause the Learning Studio without penalties.
    Pause,
    /// Resume a paused Learning Studio.
    Resume,
    /// Skip a specific milestone by ID without blocking progress.
    SkipMilestone(String),
    /// Ask for an open-ended `"surprise me"` exploration milestone.
    SurpriseMe,
    /// Request an explicitly labeled model-authored worked example.
    RequestWorkedExample,
    /// Request an unseen near-transfer practice problem for unaided testing.
    TryNearTransfer,
    /// Request tutor critique and premise challenge on the current focus.
    AskCritique,
    /// Change aspiration and/or interests, visibly adapting future milestones while keeping provenance.
    ChangeDirection {
        /// Optional replacement aspiration.
        new_aspiration: Option<String>,
        /// Optional replacement interests.
        new_interests: Option<Vec<String>>,
    },
}

/// Provenance record for one learner steering event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteeringRecord {
    /// Plan revision after this steering event.
    pub revision: u32,
    /// Human-readable steering action name.
    pub action: String,
    /// Concise detail describing what changed.
    pub detail: String,
    /// Previous plan digest before this edit/fork.
    pub parent_plan_sha256: String,
    /// Timestamp (Unix epoch seconds).
    pub epoch_secs: u64,
}

impl SteeringRecord {
    /// Serializes this steering record to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("revision".into(), JsonValue::u64(u64::from(self.revision))),
            ("action".into(), JsonValue::string(&self.action)),
            ("detail".into(), JsonValue::string(&self.detail)),
            (
                "parent_plan_sha256".into(),
                JsonValue::string(&self.parent_plan_sha256),
            ),
            ("epoch_secs".into(), JsonValue::u64(self.epoch_secs)),
        ])
    }

    /// Parses a steering record from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] on invalid fields.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let revision = u32::try_from(req_u64(val, "revision")?)
            .map_err(|_| StudioError::InvalidInput("steering revision out of range".into()))?;
        Ok(Self {
            revision,
            action: req_str(val, "action")?.to_owned(),
            detail: req_str(val, "detail")?.to_owned(),
            parent_plan_sha256: req_str(val, "parent_plan_sha256")?.to_owned(),
            epoch_secs: req_u64(val, "epoch_secs")?,
        })
    }
}

/// Editable, time-bounded adaptive study plan with full provenance and mastery honesty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioPlan {
    /// Schema version (`STUDIO_SCHEMA_VERSION`).
    pub schema_version: u64,
    /// Profile identifier owning this plan.
    pub profile_id: String,
    /// Monotonic plan revision (`1`, `2`, ...).
    pub revision: u32,
    /// Digest of the previous plan revision when edited/steered/forked.
    pub parent_plan_sha256: Option<String>,
    /// Canonical SHA-256 digest of this plan's focus, budget, sources, and milestones.
    pub plan_sha256: String,
    /// Current focus summary derived from aspiration, interests, or `"surprise me"`.
    pub focus_label: String,
    /// Time budget applied to this plan.
    pub time_budget: TimeBudget,
    /// Total minutes scheduled across active (non-skipped) milestones (`<= weekly_minutes`).
    pub scheduled_minutes: u32,
    /// Recommended next dynamic operation (never a compulsory rigid stage).
    pub next_recommended_operation: StudioOperation,
    /// Why the recommended next action fits the learner's state and evidence.
    pub recommendation_reason: String,
    /// Attached hash-verified local source receipts.
    pub sources: Vec<StudioSourceRef>,
    /// Ordered, editable milestones.
    pub milestones: Vec<StudioMilestone>,
    /// Recorded artifacts separating model examples from learner attempts.
    pub artifacts: Vec<StudioArtifact>,
    /// Provenance trail of learner steering actions.
    pub steering_history: Vec<SteeringRecord>,
}

impl StudioPlan {
    /// Computes the deterministic SHA-256 digest over this plan's canonical structure.
    #[must_use]
    pub fn compute_digest(&self) -> String {
        let canonical = JsonValue::Object(vec![
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("revision".into(), JsonValue::u64(u64::from(self.revision))),
            ("focus_label".into(), JsonValue::string(&self.focus_label)),
            (
                "session_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.session_minutes)),
            ),
            (
                "weekly_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.weekly_minutes)),
            ),
            (
                "sources".into(),
                JsonValue::Array(self.sources.iter().map(StudioSourceRef::to_json).collect()),
            ),
            (
                "milestones".into(),
                JsonValue::Array(
                    self.milestones
                        .iter()
                        .map(StudioMilestone::to_json)
                        .collect(),
                ),
            ),
        ]);
        sha256_hex(canonical.to_compact_string().as_bytes())
    }

    /// Validates time-budget bounds, milestone invariants, and canonical plan digest.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] if budgets are exceeded, mastery invariants are violated, or the
    /// digest does not match.
    pub fn validate(&self) -> Result<(), StudioError> {
        if self.schema_version != STUDIO_SCHEMA_VERSION {
            return Err(StudioError::InvalidInput(format!(
                "unsupported studio plan schema_version {}",
                self.schema_version
            )));
        }
        validate_id(&self.profile_id)?;
        self.time_budget.validate()?;
        if self.milestones.is_empty() {
            return Err(StudioError::InvalidInput(
                "studio plan must contain at least one milestone".into(),
            ));
        }
        let mut active_minutes = 0_u32;
        let mut ids = HashSet::new();
        for m in &self.milestones {
            if !ids.insert(m.id.as_str()) {
                return Err(StudioError::InvalidInput(format!(
                    "duplicate milestone id '{}'",
                    m.id
                )));
            }
            if m.duration_minutes == 0 || m.duration_minutes > self.time_budget.session_minutes {
                return Err(StudioError::InvalidInput(format!(
                    "milestone '{}' duration {} exceeds session budget {}",
                    m.id, m.duration_minutes, self.time_budget.session_minutes
                )));
            }
            if m.mastery_state != MasteryState::Skipped {
                active_minutes = active_minutes.saturating_add(m.duration_minutes);
            }
        }
        if active_minutes > self.time_budget.weekly_minutes {
            return Err(StudioError::InvalidInput(format!(
                "scheduled minutes {active_minutes} exceed weekly budget {}",
                self.time_budget.weekly_minutes
            )));
        }
        if self.scheduled_minutes != active_minutes {
            return Err(StudioError::InvalidInput(
                "scheduled_minutes does not match active milestones sum".into(),
            ));
        }
        for artifact in &self.artifacts {
            if artifact.author == ArtifactAuthor::ModelWorkedExample
                && artifact.resulting_mastery == MasteryState::DemonstratedUnaided
            {
                return Err(StudioError::UnearnedMasteryClaim(
                    "model worked example cannot carry demonstrated-unaided mastery".into(),
                ));
            }
            if artifact.resulting_mastery == MasteryState::DemonstratedUnaided
                && (!artifact.unaided || !artifact.independently_verified)
            {
                return Err(StudioError::UnearnedMasteryClaim(
                    "demonstrated-unaided requires unaided=true and independently_verified=true"
                        .into(),
                ));
            }
        }
        if self.compute_digest() != self.plan_sha256 {
            return Err(StudioError::InvalidInput(
                "studio plan digest mismatch".into(),
            ));
        }
        Ok(())
    }

    /// Serializes this plan to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("revision".into(), JsonValue::u64(u64::from(self.revision))),
            (
                "parent_plan_sha256".into(),
                self.parent_plan_sha256
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("plan_sha256".into(), JsonValue::string(&self.plan_sha256)),
            ("focus_label".into(), JsonValue::string(&self.focus_label)),
            (
                "session_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.session_minutes)),
            ),
            (
                "weekly_minutes".into(),
                JsonValue::u64(u64::from(self.time_budget.weekly_minutes)),
            ),
            (
                "scheduled_minutes".into(),
                JsonValue::u64(u64::from(self.scheduled_minutes)),
            ),
            (
                "next_recommended_operation".into(),
                JsonValue::string(self.next_recommended_operation.as_str()),
            ),
            (
                "recommendation_reason".into(),
                JsonValue::string(&self.recommendation_reason),
            ),
            (
                "sources".into(),
                JsonValue::Array(self.sources.iter().map(StudioSourceRef::to_json).collect()),
            ),
            (
                "milestones".into(),
                JsonValue::Array(
                    self.milestones
                        .iter()
                        .map(StudioMilestone::to_json)
                        .collect(),
                ),
            ),
            (
                "artifacts".into(),
                JsonValue::Array(self.artifacts.iter().map(StudioArtifact::to_json).collect()),
            ),
            (
                "steering_history".into(),
                JsonValue::Array(
                    self.steering_history
                        .iter()
                        .map(SteeringRecord::to_json)
                        .collect(),
                ),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
            ("not_a_school_submission".into(), JsonValue::Bool(true)),
        ])
    }

    /// Parses and validates a [`StudioPlan`] from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] on malformed JSON or violated plan invariants.
    pub fn from_json(val: &JsonValue) -> Result<Self, StudioError> {
        let schema_version = req_u64(val, "schema_version")?;
        let profile_id = req_str(val, "profile_id")?.to_owned();
        let revision = u32::try_from(req_u64(val, "revision")?)
            .map_err(|_| StudioError::InvalidInput("revision out of range".into()))?;
        let parent_plan_sha256 = match val.get("parent_plan_sha256") {
            Some(JsonValue::Null) | None => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| {
                        StudioError::InvalidInput("parent_plan_sha256 must be string".into())
                    })?
                    .to_owned(),
            ),
        };
        let plan_sha256 = req_str(val, "plan_sha256")?.to_owned();
        let focus_label = req_str(val, "focus_label")?.to_owned();
        let session_minutes = u32::try_from(req_u64(val, "session_minutes")?)
            .map_err(|_| StudioError::InvalidInput("session_minutes out of range".into()))?;
        let weekly_minutes = u32::try_from(req_u64(val, "weekly_minutes")?)
            .map_err(|_| StudioError::InvalidInput("weekly_minutes out of range".into()))?;
        let scheduled_minutes = u32::try_from(req_u64(val, "scheduled_minutes")?)
            .map_err(|_| StudioError::InvalidInput("scheduled_minutes out of range".into()))?;
        let next_recommended_operation =
            StudioOperation::parse(req_str(val, "next_recommended_operation")?)?;
        let recommendation_reason = req_str(val, "recommendation_reason")?.to_owned();

        let src_arr = val
            .get_array("sources")
            .ok_or_else(|| StudioError::InvalidInput("missing sources".into()))?;
        let mut sources = Vec::with_capacity(src_arr.len());
        for s in src_arr {
            sources.push(StudioSourceRef::from_json(s)?);
        }

        let ms_arr = val
            .get_array("milestones")
            .ok_or_else(|| StudioError::InvalidInput("missing milestones".into()))?;
        let mut milestones = Vec::with_capacity(ms_arr.len());
        for m in ms_arr {
            milestones.push(StudioMilestone::from_json(m)?);
        }

        let art_arr = val
            .get_array("artifacts")
            .ok_or_else(|| StudioError::InvalidInput("missing artifacts".into()))?;
        let mut artifacts = Vec::with_capacity(art_arr.len());
        for a in art_arr {
            artifacts.push(StudioArtifact::from_json(a)?);
        }

        let steer_arr = val
            .get_array("steering_history")
            .ok_or_else(|| StudioError::InvalidInput("missing steering_history".into()))?;
        let mut steering_history = Vec::with_capacity(steer_arr.len());
        for st in steer_arr {
            steering_history.push(SteeringRecord::from_json(st)?);
        }

        let plan = Self {
            schema_version,
            profile_id,
            revision,
            parent_plan_sha256,
            plan_sha256,
            focus_label,
            time_budget: TimeBudget {
                session_minutes,
                weekly_minutes,
            },
            scheduled_minutes,
            next_recommended_operation,
            recommendation_reason,
            sources,
            milestones,
            artifacts,
            steering_history,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// Builds a deterministic, time-budget-bounded adaptive [`StudioPlan`] for `profile`.
///
/// Responds visibly to `profile.aspiration`, `profile.interests`, `profile.preferred_medium`,
/// `profile.time_budget`, attached local `sources`, and `surprise_mode`.
///
/// # Errors
///
/// Returns [`StudioError`] if `profile` is invalid or too many sources are supplied.
pub fn build_adaptive_plan(
    profile: &StudioProfile,
    sources: Vec<StudioSourceRef>,
    surprise_mode: bool,
) -> Result<StudioPlan, StudioError> {
    profile.validate()?;
    if sources.len() > MAX_STUDIO_SOURCES {
        return Err(StudioError::InvalidInput(format!(
            "source count {} exceeds limit {MAX_STUDIO_SOURCES}",
            sources.len()
        )));
    }

    let focus_label = resolve_focus_label(profile, &sources, surprise_mode);
    let source_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
    let templates = plan_templates(profile, &focus_label, &sources, surprise_mode);

    let mut milestones = Vec::new();
    let mut remaining = profile.time_budget.weekly_minutes;
    let session_cap = profile.time_budget.session_minutes;

    for (idx, (op, title, rationale, base_mins)) in templates.into_iter().enumerate() {
        if remaining < MIN_SESSION_MINUTES {
            break;
        }
        let duration = base_mins.min(session_cap).min(remaining);
        if duration < MIN_SESSION_MINUTES {
            break;
        }
        remaining = remaining.saturating_sub(duration);
        milestones.push(StudioMilestone {
            id: format!("M{}", idx + 1),
            title,
            operation: op,
            duration_minutes: duration,
            rationale,
            source_ids: source_ids.clone(),
            mastery_state: MasteryState::Unattempted,
            uncertainty_note:
                "Unattempted objective; reading examples never establishes unaided mastery."
                    .to_owned(),
        });
    }

    let scheduled_minutes: u32 = milestones.iter().map(|m| m.duration_minutes).sum();
    let next_op = milestones
        .first()
        .map_or(StudioOperation::Explore, |m| m.operation);
    let recommendation_reason = format!(
        "Fits {} min/session within {} min/week for '{}' using {} mode (0 USD local).",
        profile.time_budget.session_minutes,
        profile.time_budget.weekly_minutes,
        focus_label,
        profile.preferred_medium.as_str()
    );

    let mut plan = StudioPlan {
        schema_version: STUDIO_SCHEMA_VERSION,
        profile_id: profile.profile_id.clone(),
        revision: 1,
        parent_plan_sha256: None,
        plan_sha256: String::new(),
        focus_label,
        time_budget: profile.time_budget,
        scheduled_minutes,
        next_recommended_operation: next_op,
        recommendation_reason,
        sources,
        milestones,
        artifacts: Vec::new(),
        steering_history: Vec::new(),
    };
    plan.plan_sha256 = plan.compute_digest();
    plan.validate()?;
    Ok(plan)
}

/// Applies a learner [`SteeringAction`], updating profile/plan while preserving provenance.
///
/// # Errors
///
/// Returns [`StudioError`] if a referenced milestone does not exist or new profile fields are
/// invalid.
#[allow(clippy::too_many_lines)]
pub fn apply_steering(
    profile: &mut StudioProfile,
    plan: &mut StudioPlan,
    action: SteeringAction,
) -> Result<(), StudioError> {
    profile.validate()?;
    plan.validate()?;
    if profile.profile_id != plan.profile_id {
        return Err(StudioError::ScopeMismatch {
            expected: profile.profile_id.clone(),
            actual: plan.profile_id.clone(),
        });
    }
    let parent_digest = plan.plan_sha256.clone();
    let now = now_epoch_secs();
    let (action_name, detail) = match action {
        SteeringAction::Pause => {
            profile.status = StudioStatus::Paused;
            profile.updated_epoch_secs = now;
            plan.recommendation_reason =
                "Learning Studio paused by learner; resume anytime with zero penalties.".into();
            ("pause".to_owned(), "paused learning studio".to_owned())
        }
        SteeringAction::Resume => {
            profile.status = StudioStatus::Active;
            profile.updated_epoch_secs = now;
            plan.recommendation_reason =
                "Resumed Learning Studio from last saved milestone.".into();
            ("resume".to_owned(), "resumed learning studio".to_owned())
        }
        SteeringAction::SkipMilestone(ms_id) => {
            let ms = plan
                .milestones
                .iter_mut()
                .find(|m| m.id == ms_id)
                .ok_or_else(|| StudioError::NotFound(format!("milestone '{ms_id}'")))?;
            ms.mastery_state = MasteryState::Skipped;
            ms.uncertainty_note = "Skipped by learner steering.".into();
            recompute_schedule_and_next(plan);
            ("skip".to_owned(), format!("skipped milestone {ms_id}"))
        }
        SteeringAction::SurpriseMe => {
            let rebuilt = build_adaptive_plan(profile, plan.sources.clone(), true)?;
            plan.focus_label = rebuilt.focus_label;
            plan.milestones = rebuilt.milestones;
            plan.scheduled_minutes = rebuilt.scheduled_minutes;
            plan.next_recommended_operation = StudioOperation::Explore;
            plan.recommendation_reason =
                "Switched to surprise exploration bounded to your local time budget.".into();
            (
                "surprise-me".to_owned(),
                "generated open exploration plan".to_owned(),
            )
        }
        SteeringAction::RequestWorkedExample => {
            plan.next_recommended_operation = StudioOperation::WorkedExample;
            plan.recommendation_reason =
                "Model-authored worked example queued; labeled separately from learner mastery."
                    .into();
            (
                "worked-example".to_owned(),
                "selected worked-example next operation".to_owned(),
            )
        }
        SteeringAction::TryNearTransfer => {
            plan.next_recommended_operation = StudioOperation::NearTransfer;
            plan.recommendation_reason =
                "Unseen near-transfer challenge queued to test unaided application.".into();
            (
                "near-transfer".to_owned(),
                "selected near-transfer next operation".to_owned(),
            )
        }
        SteeringAction::AskCritique => {
            plan.next_recommended_operation = StudioOperation::Teach;
            plan.recommendation_reason =
                "Tutor premise critique and tradeoff review queued for current focus.".into();
            (
                "critique".to_owned(),
                "selected tutor critique next operation".to_owned(),
            )
        }
        SteeringAction::ChangeDirection {
            new_aspiration,
            new_interests,
        } => {
            if let Some(asp) = new_aspiration {
                let trimmed = asp.trim().to_owned();
                if trimmed.is_empty() {
                    profile.aspiration = None;
                } else {
                    validate_short_text("aspiration", &trimmed, false)?;
                    profile.aspiration = Some(trimmed);
                }
            }
            if let Some(ints) = new_interests {
                profile.interests = normalize_interests(ints)?;
            }
            profile.status = StudioStatus::Active;
            profile.updated_epoch_secs = now;
            let rebuilt = build_adaptive_plan(profile, plan.sources.clone(), false)?;
            let new_focus = rebuilt.focus_label.clone();
            plan.focus_label = rebuilt.focus_label;
            plan.milestones = rebuilt.milestones;
            plan.scheduled_minutes = rebuilt.scheduled_minutes;
            plan.next_recommended_operation = rebuilt.next_recommended_operation;
            plan.recommendation_reason = format!(
                "Adapted plan to new direction '{new_focus}' while preserving prior provenance."
            );
            (
                "change-direction".to_owned(),
                format!("redirected focus to '{new_focus}'"),
            )
        }
    };

    plan.revision = plan.revision.saturating_add(1);
    plan.parent_plan_sha256 = Some(parent_digest.clone());
    if plan.steering_history.len() >= MAX_STEERING_HISTORY {
        let drop_n = plan.steering_history.len() - MAX_STEERING_HISTORY + 1;
        plan.steering_history.drain(..drop_n);
    }
    plan.steering_history.push(SteeringRecord {
        revision: plan.revision,
        action: action_name,
        detail,
        parent_plan_sha256: parent_digest,
        epoch_secs: now,
    });
    plan.plan_sha256 = plan.compute_digest();
    plan.validate()?;
    Ok(())
}

/// Records an artifact against a milestone while enforcing strict mastery honesty.
///
/// Rules (fail closed):
/// - `ModelWorkedExample` can ONLY result in `MasteryState::WorkedExampleReviewed`. Requesting
///   `claim_demonstrated = true` on a model-authored example fails closed with
///   [`StudioError::UnearnedMasteryClaim`].
/// - `LearnerAttempt` or `LearnerNearTransfer` can earn `MasteryState::DemonstratedUnaided`
///   ONLY when `verification` proves `unaided == true && independently_verified == true` with a
///   non-empty `verifier_note`. Otherwise `claim_demonstrated = true` fails closed with
///   [`StudioError::UnearnedMasteryClaim`], and unverified attempts stay
///   `MasteryState::AttemptedUnverified`.
///
/// # Errors
///
/// Returns [`StudioError`] on missing milestone, invalid summary, artifact cap overflow, or
/// unearned mastery claims.
#[allow(clippy::too_many_arguments)]
pub fn record_artifact(
    profile: &StudioProfile,
    plan: &mut StudioPlan,
    milestone_id: &str,
    author: ArtifactAuthor,
    summary: &str,
    claim_demonstrated: bool,
    verification: Option<VerificationReceipt>,
    save_to_portfolio: bool,
) -> Result<StudioArtifact, StudioError> {
    profile.validate()?;
    plan.validate()?;
    if save_to_portfolio && !profile.consent_portfolio {
        return Err(StudioError::PortfolioConsentRequired);
    }
    if plan.artifacts.len() >= MAX_STUDIO_ARTIFACTS {
        return Err(StudioError::InvalidInput(format!(
            "artifact count exceeds limit {MAX_STUDIO_ARTIFACTS}"
        )));
    }
    validate_summary(summary)?;

    let ms_idx = plan
        .milestones
        .iter()
        .position(|m| m.id == milestone_id)
        .ok_or_else(|| StudioError::NotFound(format!("milestone '{milestone_id}'")))?;

    let (resulting_mastery, unaided, independently_verified, verifier_note) = match author {
        ArtifactAuthor::ModelWorkedExample => {
            if claim_demonstrated {
                return Err(StudioError::UnearnedMasteryClaim(
                    "a model-authored worked example cannot establish learner mastery".into(),
                ));
            }
            (MasteryState::WorkedExampleReviewed, false, false, None)
        }
        ArtifactAuthor::LearnerAttempt | ArtifactAuthor::LearnerNearTransfer => {
            if let Some(v) = verification {
                let note = v.verifier_note.trim().to_owned();
                if v.independently_verified {
                    validate_summary(&note)?;
                }
                if v.unaided && v.independently_verified {
                    (MasteryState::DemonstratedUnaided, true, true, Some(note))
                } else if claim_demonstrated {
                    return Err(StudioError::UnearnedMasteryClaim(
                        "demonstrated-unaided requires both unaided=true and independent verification".into(),
                    ));
                } else if v.independently_verified {
                    (MasteryState::InProgress, false, true, Some(note))
                } else {
                    (
                        MasteryState::AttemptedUnverified,
                        v.unaided,
                        false,
                        (!note.is_empty()).then_some(note),
                    )
                }
            } else {
                if claim_demonstrated {
                    return Err(StudioError::UnearnedMasteryClaim(
                        "cannot claim demonstrated-unaided without verification evidence".into(),
                    ));
                }
                (MasteryState::AttemptedUnverified, false, false, None)
            }
        }
    };

    let artifact_id = format!("A{}", plan.artifacts.len() + 1);
    let source_ids = plan.milestones[ms_idx].source_ids.clone();
    let artifact = StudioArtifact {
        id: artifact_id,
        milestone_id: milestone_id.to_owned(),
        author,
        summary: summary.trim().to_owned(),
        resulting_mastery,
        unaided,
        independently_verified,
        verifier_note,
        source_ids,
        recorded_epoch_secs: now_epoch_secs(),
    };

    let ms = &mut plan.milestones[ms_idx];
    // Never downgrade an already verified unaided demonstration when reviewing an extra example.
    if ms.mastery_state != MasteryState::DemonstratedUnaided {
        ms.mastery_state = resulting_mastery;
        ms.uncertainty_note = match resulting_mastery {
            MasteryState::WorkedExampleReviewed => {
                "Worked example reviewed; learner unaided transfer not yet demonstrated.".into()
            }
            MasteryState::AttemptedUnverified => {
                "Learner attempt recorded; independent verification pending.".into()
            }
            MasteryState::InProgress => {
                "Assisted attempt checked; try an unseen unaided near-transfer problem.".into()
            }
            MasteryState::DemonstratedUnaided => {
                "Independently verified unaided attempt (local studio note, not a credential)."
                    .into()
            }
            MasteryState::Unattempted | MasteryState::Skipped => ms.uncertainty_note.clone(),
        };
    }

    plan.artifacts.push(artifact.clone());
    recompute_schedule_and_next(plan);
    plan.plan_sha256 = plan.compute_digest();
    plan.validate()?;
    Ok(artifact)
}

/// Local, private, per-profile isolated storage under `<data-dir>/learning-studio/<profile-id>/`.
#[derive(Clone, Debug)]
pub struct StudioStore {
    root: PathBuf,
}

impl StudioStore {
    /// Creates a [`StudioStore`] anchored at `<data-dir>/learning-studio/`.
    #[must_use]
    pub fn new(data_dir: &DataDir) -> Self {
        Self {
            root: data_dir.learning_studio_dir(),
        }
    }

    /// Root directory `<data-dir>/learning-studio/`.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn profile_dir(&self, profile_id: &str) -> Result<PathBuf, StudioError> {
        validate_id(profile_id)?;
        let dir = self.root.join(profile_id);
        reject_symlink_if_exists(&self.root)?;
        reject_symlink_if_exists(&dir)?;
        Ok(dir)
    }

    /// Persists a Learning Studio profile atomically with private permissions.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] on validation, symlink, or I/O failures.
    pub fn save_profile(&self, profile: &StudioProfile) -> Result<PathBuf, StudioError> {
        profile.validate()?;
        let dir = self.profile_dir(&profile.profile_id)?;
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        let path = dir.join("profile.json");
        reject_symlink_if_exists(&path)?;
        let body = profile.to_json().to_pretty_string();
        write_private_atomic(&path, body.as_bytes())?;
        Ok(path)
    }

    /// Loads and verifies a Learning Studio profile, refusing cross-profile scope mismatches.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::NotFound`], [`StudioError::ScopeMismatch`], or validation errors.
    pub fn load_profile(&self, profile_id: &str) -> Result<StudioProfile, StudioError> {
        let dir = self.profile_dir(profile_id)?;
        let path = dir.join("profile.json");
        if !path.exists() {
            return Err(StudioError::NotFound(format!(
                "studio profile '{profile_id}'"
            )));
        }
        reject_symlink_if_exists(&path)?;
        let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
        let val = json::parse(&raw)?;
        let profile = StudioProfile::from_json(&val)?;
        if profile.profile_id != profile_id {
            return Err(StudioError::ScopeMismatch {
                expected: profile_id.to_owned(),
                actual: profile.profile_id,
            });
        }
        Ok(profile)
    }

    /// Persists a validated Learning Studio plan atomically under the profile's isolated folder.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] on validation, symlink, or I/O failures.
    pub fn save_plan(&self, plan: &StudioPlan) -> Result<PathBuf, StudioError> {
        plan.validate()?;
        let dir = self.profile_dir(&plan.profile_id)?;
        fs::create_dir_all(&dir)?;
        let path = dir.join("plan.json");
        reject_symlink_if_exists(&path)?;
        let body = plan.to_json().to_pretty_string();
        write_private_atomic(&path, body.as_bytes())?;
        Ok(path)
    }

    /// Loads and validates a Learning Studio plan, enforcing strict profile scope isolation.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::NotFound`], [`StudioError::ScopeMismatch`], or validation errors.
    pub fn load_plan(&self, profile_id: &str) -> Result<StudioPlan, StudioError> {
        let dir = self.profile_dir(profile_id)?;
        let path = dir.join("plan.json");
        if !path.exists() {
            return Err(StudioError::NotFound(format!(
                "studio plan for '{profile_id}'"
            )));
        }
        reject_symlink_if_exists(&path)?;
        let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
        let val = json::parse(&raw)?;
        let plan = StudioPlan::from_json(&val)?;
        if plan.profile_id != profile_id {
            return Err(StudioError::ScopeMismatch {
                expected: profile_id.to_owned(),
                actual: plan.profile_id,
            });
        }
        Ok(plan)
    }

    /// Records a revoked local source identifier for `profile_id` so subsequent harness turns
    /// and evidence checks refuse to read or cite that source.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] on invalid identifiers, missing profile, symlink, or I/O failures.
    pub fn revoke_source(
        &self,
        profile_id: &str,
        source_id: &str,
        reason: &str,
    ) -> Result<Vec<String>, StudioError> {
        let _ = self.load_profile(profile_id)?;
        validate_id(source_id)?;
        validate_short_text("revocation reason", reason, true)?;
        let mut revoked = self.load_revoked_sources(profile_id)?;
        if !revoked.iter().any(|s| s == source_id) {
            revoked.push(source_id.to_owned());
            revoked.sort();
        }
        let dir = self.profile_dir(profile_id)?;
        fs::create_dir_all(&dir)?;
        let path = dir.join("revoked-sources.json");
        reject_symlink_if_exists(&path)?;
        let payload = JsonValue::Object(vec![
            (
                "schema_version".into(),
                JsonValue::u64(STUDIO_SCHEMA_VERSION),
            ),
            ("profile_id".into(), JsonValue::string(profile_id)),
            (
                "revoked_source_ids".into(),
                JsonValue::Array(revoked.iter().map(JsonValue::string).collect()),
            ),
            ("last_reason".into(), JsonValue::string(reason.trim())),
            (
                "updated_epoch_secs".into(),
                JsonValue::u64(now_epoch_secs()),
            ),
        ]);
        write_private_atomic(&path, payload.to_pretty_string().as_bytes())?;
        Ok(revoked)
    }

    /// Loads revoked source identifiers for `profile_id`, enforcing strict profile isolation.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::ScopeMismatch`], symlink, JSON, or I/O errors.
    pub fn load_revoked_sources(&self, profile_id: &str) -> Result<Vec<String>, StudioError> {
        let dir = self.profile_dir(profile_id)?;
        let path = dir.join("revoked-sources.json");
        if !path.exists() {
            return Ok(Vec::new());
        }
        reject_symlink_if_exists(&path)?;
        let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
        let val = json::parse(&raw)?;
        let stored_pid = req_str(&val, "profile_id")?;
        if stored_pid != profile_id {
            return Err(StudioError::ScopeMismatch {
                expected: profile_id.to_owned(),
                actual: stored_pid.to_owned(),
            });
        }
        let arr = val
            .get_array("revoked_source_ids")
            .ok_or_else(|| StudioError::InvalidInput("missing revoked_source_ids".into()))?;
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let sid = item.as_str().ok_or_else(|| {
                StudioError::InvalidInput("revoked source id must be string".into())
            })?;
            validate_id(sid)?;
            out.push(sid.to_owned());
        }
        Ok(out)
    }

    /// Exports the learner-owned Learning Studio state for `profile_id` as a self-contained JSON
    /// bundle without touching other profiles or conventional homework jobs.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError`] if the profile does not exist or fails scope checks.
    pub fn export_bundle(&self, profile_id: &str) -> Result<JsonValue, StudioError> {
        let profile = self.load_profile(profile_id)?;
        let plan = match self.load_plan(profile_id) {
            Ok(p) => Some(p),
            Err(StudioError::NotFound(_)) => None,
            Err(err) => return Err(err),
        };
        let revoked_sources = self.load_revoked_sources(profile_id)?;
        let session_entries = harness::read_studio_session(self, profile_id)?;
        Ok(JsonValue::Object(vec![
            (
                "schema_version".into(),
                JsonValue::u64(STUDIO_SCHEMA_VERSION),
            ),
            ("kind".into(), JsonValue::string("learning-studio-export")),
            ("profile".into(), profile.to_json()),
            (
                "plan".into(),
                plan.as_ref().map_or(JsonValue::Null, StudioPlan::to_json),
            ),
            (
                "revoked_sources".into(),
                JsonValue::Array(revoked_sources.iter().map(JsonValue::string).collect()),
            ),
            (
                "session_entries".into(),
                JsonValue::Array(
                    session_entries
                        .iter()
                        .map(harness::StudioSessionEntry::to_json)
                        .collect(),
                ),
            ),
            ("not_a_credential".into(), JsonValue::Bool(true)),
            ("not_a_school_submission".into(), JsonValue::Bool(true)),
        ]))
    }

    /// Deletes one profile's Learning Studio folder only when `confirmed` is `true`.
    ///
    /// Never touches other profiles, `profiles/`, `work/`, `output/`, or `courses/`.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::DeleteConfirmationRequired`] when `confirmed == false`, or
    /// [`StudioError::NotFound`] when no studio exists for `profile_id`.
    pub fn delete_studio(&self, profile_id: &str, confirmed: bool) -> Result<(), StudioError> {
        if !confirmed {
            return Err(StudioError::DeleteConfirmationRequired);
        }
        let dir = self.profile_dir(profile_id)?;
        if !dir.exists() {
            return Err(StudioError::NotFound(format!(
                "studio profile '{profile_id}'"
            )));
        }
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}

pub(crate) fn reject_symlink_if_exists(path: &Path) -> Result<(), StudioError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(StudioError::UnsafePath(format!(
            "refusing symlink '{}'",
            path.display()
        )));
    }
    Ok(())
}

fn normalize_interests(raw: Vec<String>) -> Result<Vec<String>, StudioError> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in raw {
        let trimmed = item.trim().to_owned();
        if trimmed.is_empty() {
            continue;
        }
        validate_short_text("interest", &trimmed, false)?;
        let norm = trimmed.to_ascii_lowercase();
        if seen.insert(norm) {
            out.push(trimmed);
        }
    }
    if out.len() > MAX_INTERESTS {
        return Err(StudioError::InvalidProfile(format!(
            "interests count {} exceeds limit {MAX_INTERESTS}",
            out.len()
        )));
    }
    Ok(out)
}

fn validate_short_text(field: &str, text: &str, allow_empty: bool) -> Result<(), StudioError> {
    if !allow_empty && text.trim().is_empty() {
        return Err(StudioError::InvalidProfile(format!(
            "{field} cannot be empty"
        )));
    }
    if text.chars().any(char::is_control) {
        return Err(StudioError::InvalidProfile(format!(
            "{field} cannot contain control characters"
        )));
    }
    if text.chars().count() > MAX_SHORT_TEXT_CHARS {
        return Err(StudioError::InvalidProfile(format!(
            "{field} exceeds {MAX_SHORT_TEXT_CHARS} characters"
        )));
    }
    Ok(())
}

fn validate_summary(text: &str) -> Result<(), StudioError> {
    if text.trim().is_empty() {
        return Err(StudioError::InvalidInput(
            "summary or verifier note cannot be empty".into(),
        ));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(StudioError::InvalidInput(
            "summary cannot contain control characters".into(),
        ));
    }
    if text.chars().count() > MAX_SUMMARY_CHARS {
        return Err(StudioError::InvalidInput(format!(
            "summary exceeds {MAX_SUMMARY_CHARS} characters"
        )));
    }
    Ok(())
}

fn resolve_focus_label(
    profile: &StudioProfile,
    sources: &[StudioSourceRef],
    surprise_mode: bool,
) -> String {
    if surprise_mode {
        if let Some(first) = profile.interests.first() {
            return format!("Surprise exploration around {first}");
        }
        return "Open curiosity sprint: systems thinking and mental models".to_owned();
    }
    match (&profile.aspiration, profile.interests.first()) {
        (Some(asp), Some(int)) => format!("{asp}: {int}"),
        (Some(asp), None) => asp.clone(),
        (None, Some(int)) => int.clone(),
        (None, None) => {
            if let Some(src) = sources.first() {
                format!("Guided study from {}", src.title)
            } else {
                "Open self-directed exploration".to_owned()
            }
        }
    }
}

fn plan_templates(
    profile: &StudioProfile,
    focus: &str,
    sources: &[StudioSourceRef],
    surprise_mode: bool,
) -> Vec<(StudioOperation, String, String, u32)> {
    let source_hint = if sources.is_empty() {
        "local notes and first principles".to_owned()
    } else {
        let names: Vec<&str> = sources.iter().map(|s| s.title.as_str()).collect();
        format!("attached local sources ({})", names.join(", "))
    };
    let s = profile.time_budget.session_minutes;
    let first_dur = (s * 2 / 3).max(MIN_SESSION_MINUTES).min(s);
    let full_dur = s;

    if surprise_mode {
        return vec![
            (
                StudioOperation::Explore,
                format!("Explore a surprising core question in {focus}"),
                format!("Open exploration grounded in {source_hint}; zero rigid syllabus."),
                first_dur,
            ),
            (
                StudioOperation::WorkedExample,
                format!("Inspect an AI-worked example on {focus}"),
                "Labeled model example to inspect tradeoffs before attempting your own version."
                    .to_owned(),
                first_dur,
            ),
            (
                StudioOperation::NearTransfer,
                format!("Optional unseen near-transfer mini-challenge on {focus}"),
                "Unaided transfer check kept optional and separate from worked examples."
                    .to_owned(),
                full_dur,
            ),
        ];
    }

    let first_step = match StudioMediumKey::from(profile.preferred_medium) {
        StudioMediumKey::Worked => (
            StudioOperation::WorkedExample,
            format!("Study a labeled worked example for {focus}"),
            format!("Starts with a concrete example grounded in {source_hint}."),
            first_dur,
        ),
        StudioMediumKey::Lab => (
            StudioOperation::Practice,
            format!("Hands-on design or build exercise for {focus}"),
            format!("Starts with active construction using {source_hint}."),
            full_dur,
        ),
        StudioMediumKey::Discussion => (
            StudioOperation::Teach,
            format!("Premise critique and tradeoff discussion on {focus}"),
            format!("Uses tutor dialogue to probe assumptions in {source_hint}."),
            first_dur,
        ),
        StudioMediumKey::Reading => (
            StudioOperation::Research,
            format!("Compare key evidence and architecture tradeoffs for {focus}"),
            format!("Builds grounded mental models directly from {source_hint}."),
            first_dur,
        ),
    };

    vec![
        first_step,
        (
            StudioOperation::WorkedExample,
            format!("Compare an alternative worked solution and failure modes for {focus}"),
            "Explicitly labeled model example; inspect differences without confusing with mastery."
                .to_owned(),
            first_dur,
        ),
        (
            StudioOperation::NearTransfer,
            format!("Unaided near-transfer problem in {focus}"),
            "Unseen scenario verifying independent application after working through tradeoffs."
                .to_owned(),
            full_dur,
        ),
        (
            StudioOperation::Reflect,
            format!("Reflect on open questions and steer next focus beyond {focus}"),
            "Captures remaining uncertainty and lets you pivot, pause, or go deeper.".to_owned(),
            MIN_SESSION_MINUTES.max(s / 3),
        ),
    ]
}

enum StudioMediumKey {
    Worked,
    Lab,
    Discussion,
    Reading,
}

impl From<LearningMedium> for StudioMediumKey {
    fn from(value: LearningMedium) -> Self {
        match value {
            LearningMedium::WorkedExample => Self::Worked,
            LearningMedium::HandsOnLab => Self::Lab,
            LearningMedium::GuidedDiscussion => Self::Discussion,
            LearningMedium::ReadingAndNotes | LearningMedium::Mixed => Self::Reading,
        }
    }
}

fn recompute_schedule_and_next(plan: &mut StudioPlan) {
    plan.scheduled_minutes = plan
        .milestones
        .iter()
        .filter(|m| m.mastery_state != MasteryState::Skipped)
        .map(|m| m.duration_minutes)
        .sum();
    if let Some(next_ms) = plan.milestones.iter().find(|m| {
        !matches!(
            m.mastery_state,
            MasteryState::DemonstratedUnaided | MasteryState::Skipped
        )
    }) {
        plan.next_recommended_operation = next_ms.operation;
        plan.recommendation_reason = format!(
            "Next open milestone is {} ({}, {} min).",
            next_ms.id,
            next_ms.mastery_state.as_str(),
            next_ms.duration_minutes
        );
    } else {
        plan.next_recommended_operation = StudioOperation::Reflect;
        plan.recommendation_reason =
            "All milestones addressed or skipped; reflect or choose a new direction.".into();
    }
}

fn extract_top_keywords(text: &str, max_count: usize) -> Vec<String> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        let lower = raw.trim_matches('-').to_ascii_lowercase();
        if lower.len() < 4 || is_stopword(&lower) {
            continue;
        }
        *counts.entry(lower).or_insert(0) += 1;
    }
    let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs.into_iter().take(max_count).map(|(k, _)| k).collect()
}

fn is_stopword(word: &str) -> bool {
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
    )
}

fn req_str<'a>(val: &'a JsonValue, key: &str) -> Result<&'a str, StudioError> {
    val.get_str(key)
        .ok_or_else(|| StudioError::InvalidInput(format!("missing string field '{key}'")))
}

fn req_u64(val: &JsonValue, key: &str) -> Result<u64, StudioError> {
    val.get_u64(key)
        .ok_or_else(|| StudioError::InvalidInput(format!("missing integer field '{key}'")))
}

fn req_bool(val: &JsonValue, key: &str) -> Result<bool, StudioError> {
    val.get_bool(key)
        .ok_or_else(|| StudioError::InvalidInput(format!("missing boolean field '{key}'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_budget_rejects_zero_and_contradictory_bounds() {
        assert!(TimeBudget::new(0, 60).is_err());
        assert!(TimeBudget::new(4, 60).is_err());
        assert!(TimeBudget::new(241, 300).is_err());
        assert!(TimeBudget::new(45, 30).is_err());
        assert!(TimeBudget::new(60, 2_401).is_err());
        let ok = TimeBudget::new(30, 120).expect("valid budget");
        assert_eq!(ok.max_sessions_per_week(), 4);
    }

    #[test]
    fn model_example_cannot_claim_unaided_mastery() {
        let profile = StudioProfile::new(
            "learner-a",
            Some("AI systems architect".into()),
            vec!["queues".into(), "workers".into()],
            "intermediate Rust",
            TimeBudget::new(30, 120).expect("budget"),
            LearningMedium::Mixed,
            true,
        )
        .expect("profile");
        let mut plan = build_adaptive_plan(&profile, Vec::new(), false).expect("plan");

        let err = record_artifact(
            &profile,
            &mut plan,
            "M1",
            ArtifactAuthor::ModelWorkedExample,
            "AI worked solution comparing pull vs push worker queues.",
            true,
            None,
            false,
        )
        .expect_err("model example must not claim mastery");
        assert!(matches!(err, StudioError::UnearnedMasteryClaim(_)));

        let art = record_artifact(
            &profile,
            &mut plan,
            "M1",
            ArtifactAuthor::ModelWorkedExample,
            "AI worked solution comparing pull vs push worker queues.",
            false,
            None,
            false,
        )
        .expect("worked example recorded");
        assert_eq!(art.resulting_mastery, MasteryState::WorkedExampleReviewed);
        assert_eq!(
            plan.milestones[0].mastery_state,
            MasteryState::WorkedExampleReviewed
        );
    }
}
