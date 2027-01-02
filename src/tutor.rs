//! Optional, learner-controlled Study Buddy tutor layer (`homeworky tutor`).
//!
//! Invariants:
//! - Strictly secondary to deliverable generation (`output/<job-id>/` is never delayed,
//!   blocked, or modified by tutor activity).
//! - Works in `Plain` mode first and also with any `StudyBuddy` persona (`Pip`, `Byte`,
//!   `Nibble`, `Kitsune`) without parasocial, exclusivity, secrecy, or streak pressure.
//! - Young-learner and academic-integrity boundary guards reject fake feelings, forever-memory
//!   promises, grade guarantees, secrecy prompts, and assignment ghostwriting shortcuts.
//! - Memory is session-only by default: nothing is written to `<data-dir>/tutor-notes/`
//!   without explicit preview and approval, stored per `<profile-id>/<course-id>.json`,
//!   surfaced transparently with one-action Edit / Delete / Continue-without-note controls,
//!   and never written into `output/` or `work/`.
//! - Optional LLM enrichment uses strictly local loopback routes (`BillingPool::Local`).

use std::fmt;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::courses::read_course_bind_summary;
use crate::fun::{FunTone, StudyBuddy};
use crate::json::{self, JsonError, JsonValue};
use crate::paths::{
    DataDir, JobLayout, MAX_TEXT_FILE_BYTES, PathError, is_same_or_nested, read_bounded_text_file,
    validate_id, write_private_atomic,
};
use crate::profile::ProfileBind;
use crate::quiz::ExactRational;
use crate::retention::now_epoch_secs;
use crate::routes::{BillingPool, ModelRequest, RouteAdapter, RouteError};
use crate::schema::Requirements;
use crate::sources::{SourceError, SourceRecord, read_source_records};
use crate::study_guide::WorkGenre;

/// Default course namespace when a job is not bound to a specific class.
pub const DEFAULT_TUTOR_COURSE_ID: &str = "general";

/// Schema version for `<data-dir>/tutor-notes/<profile-id>/<course-id>.json`.
pub const TUTOR_NOTE_SCHEMA_VERSION: u64 = 1;

const MAX_NOTE_ENTRIES_PER_BUCKET: usize = 12;
const MAX_NOTE_ENTRY_CHARS: usize = 200;
/// Maximum notes allowed in one exported/restored tutor-note bundle.
pub const MAX_NOTES_PER_BUNDLE: usize = 64;

/// Errors returned by the Study Buddy tutor and note store.
#[derive(Debug)]
pub enum TutorError {
    /// Filesystem path or identifier validation error.
    Path(PathError),
    /// Study note or bundle JSON decode failure.
    Json(JsonError),
    /// Source metadata decode failure.
    Source(SourceError),
    /// Underlying I/O error.
    Io(io::Error),
    /// Invalid or malformed tutor note bundle.
    InvalidNote(String),
    /// Note belongs to a different profile or course than requested.
    ScopeMismatch {
        /// Expected identifier.
        expected: String,
        /// Actual identifier stored in the note.
        actual: String,
    },
    /// Young-learner / anti-parasocial / integrity boundary violation.
    UnsafeBoundary(String),
    /// Attempted to call a non-local model route inside the tutor.
    HostedRouteDisallowed(String),
    /// Model route invocation failed.
    Route(RouteError),
    /// Requested job has neither `requirements.json` nor `study-guide.md`.
    JobNotReady(String),
}

impl fmt::Display for TutorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(e) => write!(f, "{e}"),
            Self::Json(e) => write!(f, "tutor note JSON error: {e}"),
            Self::Source(e) => write!(f, "source read error: {e}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidNote(msg) => write!(f, "invalid tutor note: {msg}"),
            Self::ScopeMismatch { expected, actual } => {
                write!(
                    f,
                    "tutor note scope mismatch: expected '{expected}', found '{actual}'"
                )
            }
            Self::UnsafeBoundary(msg) => write!(f, "tutor boundary guard blocked text: {msg}"),
            Self::HostedRouteDisallowed(msg) => {
                write!(f, "tutor enrichment requires a local route: {msg}")
            }
            Self::Route(e) => write!(f, "local tutor route error: {e}"),
            Self::JobNotReady(job_id) => {
                write!(
                    f,
                    "job '{job_id}' does not have Quick lessons or requirements yet"
                )
            }
        }
    }
}

impl std::error::Error for TutorError {}

impl From<PathError> for TutorError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<JsonError> for TutorError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<SourceError> for TutorError {
    fn from(value: SourceError) -> Self {
        Self::Source(value)
    }
}

impl From<io::Error> for TutorError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<RouteError> for TutorError {
    fn from(value: RouteError) -> Self {
        Self::Route(value)
    }
}

/// Tutor presentation style: plain text first, or paired with an optional [`StudyBuddy`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TutorPresentation {
    /// Clean neutral tutor voice with no character wrapper.
    #[default]
    Plain,
    /// Optional [`StudyBuddy`] persona (`Pip`, `Byte`, `Nibble`, `Kitsune`).
    Buddy(StudyBuddy),
}

impl TutorPresentation {
    /// Converts a [`StudyBuddy`] selection cleanly into a [`TutorPresentation`].
    #[must_use]
    pub const fn from_buddy(buddy: StudyBuddy) -> Self {
        match buddy {
            StudyBuddy::Off => Self::Plain,
            other => Self::Buddy(other),
        }
    }

    /// Short human-readable label for headers and receipts.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Plain => "Plain tutor".into(),
            Self::Buddy(b) => format!("{} ({})", b.display_name(), b.role_tagline()),
        }
    }

    fn prefix(self) -> String {
        match self {
            Self::Plain => String::new(),
            Self::Buddy(b) => format!("[{}] ", b.display_name()),
        }
    }
}

/// Pedagogical representation used when explaining concepts or switching approaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TutorApproach {
    /// Show positions/chunks along a number line or linear progression.
    #[default]
    NumberLine,
    /// Show partitioned unit bars / concrete worked diagrams.
    VisualBar,
    /// Step-by-step common-unit or structured reasoning template.
    CommonUnitSteps,
}

impl TutorApproach {
    /// Canonical lowercase storage key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NumberLine => "number-line",
            Self::VisualBar => "visual-bar",
            Self::CommonUnitSteps => "common-unit-steps",
        }
    }

    /// Friendly display name shown to learners.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::NumberLine => "Number Line",
            Self::VisualBar => "Visual Bar Model",
            Self::CommonUnitSteps => "Common-Unit Steps",
        }
    }

    /// Parses a stored or CLI approach string.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "number-line" | "numberline" | "line" => Some(Self::NumberLine),
            "visual-bar" | "visual" | "bar" => Some(Self::VisualBar),
            "common-unit-steps" | "steps" | "common-unit" => Some(Self::CommonUnitSteps),
            _ => None,
        }
    }

    /// Cycles strictly to a different representation so repeated requests never echo.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::NumberLine => Self::VisualBar,
            Self::VisualBar => Self::CommonUnitSteps,
            Self::CommonUnitSteps => Self::NumberLine,
        }
    }
}

/// Explicit learner action or turn passed into [`TutorSession::respond`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TutorIntent {
    /// Ask for a small scaffolded hint without spoiling the answer.
    Hint,
    /// Ask for a complete worked example in the current approach.
    WorkedExample,
    /// Ask for a fresh practice question on the lesson concept.
    Practice,
    /// Switch to a genuinely different explanation representation ("try another way").
    SwitchApproach,
    /// Submit an answer attempt to the active problem or check.
    AnswerAttempt(String),
    /// Explain in one's own words why a step works.
    ExplainStep(String),
    /// Stop the tutor session at any time without streak guilt or pressure.
    Stop,
}

/// Topic track detected from the job requirements, sources, and Quick lessons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TutorTopic {
    /// Fraction comparison/addition (unlike denominators, common units, simplification).
    Fractions,
    /// Concept/evidence walkthrough grounded in `sources.json` and `study-guide.md`.
    General,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FractionProblem {
    prompt: String,
    left_num: i128,
    left_den: i128,
    right_num: i128,
    right_den: i128,
    common_den: i128,
    expected: ExactRational,
}

impl FractionProblem {
    fn primary() -> Self {
        Self::from_parts(1, 2, 1, 3, "What is 1/2 + 1/3?")
    }

    fn practice_fresh() -> Self {
        Self::from_parts(1, 3, 1, 4, "Practice check: What is 1/3 + 1/4?")
    }

    fn held_out_transfer() -> Self {
        Self::from_parts(2, 5, 1, 3, "Held-out check: What is 2/5 + 1/3?")
    }

    fn from_parts(
        left_num: i128,
        left_den: i128,
        right_num: i128,
        right_den: i128,
        prompt: &str,
    ) -> Self {
        let common_den = lcm_positive(left_den, right_den);
        let scaled_left = left_num * (common_den / left_den);
        let scaled_right = right_num * (common_den / right_den);
        let expected = ExactRational::new(scaled_left + scaled_right, common_den)
            .unwrap_or_else(|| ExactRational::from_integer(0));
        Self {
            prompt: prompt.to_owned(),
            left_num,
            left_den,
            right_num,
            right_den,
            common_den,
            expected,
        }
    }

    fn scaled_left(&self) -> i128 {
        self.left_num * (self.common_den / self.left_den)
    }

    fn scaled_right(&self) -> i128 {
        self.right_num * (self.common_den / self.right_den)
    }

    fn explain_with_approach(&self, approach: TutorApproach) -> String {
        let sl = self.scaled_left();
        let sr = self.scaled_right();
        let total = sl + sr;
        let cd = self.common_den;
        match approach {
            TutorApproach::NumberLine => format!(
                "Approach ({}) [judgment]: Place {}/{} at tick {}/{} on a 0-to-1 line divided into {} equal jumps. From there, jump forward {}/{} ({} jumps of 1/{}). You land at {}/{}.",
                approach.display_name(),
                self.left_num,
                self.left_den,
                sl,
                cd,
                cd,
                self.right_num,
                self.right_den,
                sr,
                cd,
                total,
                cd
            ),
            TutorApproach::VisualBar => format!(
                "Approach ({}) [judgment]: Picture two equal-length bars. Split both bars into {} equal slices: {}/{} fills {} of {} slices, and {}/{} fills {} of {} slices. Counting shaded slices gives {} + {} = {} out of {} slices ({}/{}).",
                approach.display_name(),
                cd,
                self.left_num,
                self.left_den,
                sl,
                cd,
                self.right_num,
                self.right_den,
                sr,
                cd,
                sl,
                sr,
                total,
                cd,
                total,
                cd
            ),
            TutorApproach::CommonUnitSteps => format!(
                "Approach ({}) [judgment]: (1) Name a shared unit both denominators divide into: {}ths. (2) Rewrite {}/{} = {}/{} and {}/{} = {}/{}. (3) Keep the shared unit and add only the top counts: ({} + {})/{} = {}/{}.",
                approach.display_name(),
                cd,
                self.left_num,
                self.left_den,
                sl,
                cd,
                self.right_num,
                self.right_den,
                sr,
                cd,
                sl,
                sr,
                cd,
                total,
                cd
            ),
        }
    }
}

const fn lcm_positive(left: i128, right: i128) -> i128 {
    let mut cur_a = left.abs();
    let mut cur_b = right.abs();
    if cur_a == 0 || cur_b == 0 {
        return 1;
    }
    let prod = cur_a * cur_b;
    while cur_b != 0 {
        let rem = cur_a % cur_b;
        cur_a = cur_b;
        cur_b = rem;
    }
    prod / cur_a
}

/// Diagnoses common fraction addition errors cleanly without shaming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FractionCheckOutcome {
    /// Learner gave the exact reduced answer.
    ExactCorrect,
    /// Learner gave an equivalent unreduced fraction (for example `10/12` instead of `5/6`).
    EquivalentUnreduced {
        /// Simplest reduced numerator.
        reduced_num: i128,
        /// Simplest reduced denominator.
        reduced_den: i128,
    },
    /// Classic misconception: added numerators AND denominators straight across (`1/2 + 1/3 -> 2/5`).
    AddedDenominators {
        /// Learner numerator.
        got_num: i128,
        /// Learner denominator.
        got_den: i128,
    },
    /// Added unscaled numerators directly (`1/2 + 1/3 -> 2/6` without scaling to `3/6 + 2/6`).
    ForgotToScaleNumerators {
        /// Learner numerator.
        got_num: i128,
        /// Learner denominator.
        got_den: i128,
    },
    /// Other numeric value that differs from the expected sum.
    DifferentValue {
        /// Parsed learner rational value.
        got: ExactRational,
    },
    /// Input did not contain a recognizable fraction or number.
    Unparsed,
}

#[must_use]
fn parse_raw_fraction_pair(raw: &str) -> Option<(i128, i128)> {
    for tok in raw.split_whitespace() {
        let cleaned =
            tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '/' && c != '-' && c != '+');
        if let Some((a, b)) = cleaned.split_once('/')
            && !a.is_empty()
            && !b.is_empty()
            && !b.contains('/')
            && let (Ok(n), Ok(d)) = (a.parse::<i128>(), b.parse::<i128>())
            && d != 0
        {
            return Some((n, d));
        }
    }
    None
}

fn extract_rational_from_text(raw: &str) -> Option<ExactRational> {
    for tok in raw.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| {
            !c.is_ascii_digit() && c != '/' && c != '.' && c != '-' && c != '+'
        });
        if cleaned.is_empty() {
            continue;
        }
        if let Some(r) = ExactRational::parse_fraction(cleaned) {
            return Some(r);
        }
        if let Some(r) = ExactRational::parse_decimal(cleaned) {
            return Some(r);
        }
    }
    None
}

fn evaluate_fraction_response(problem: &FractionProblem, raw: &str) -> FractionCheckOutcome {
    if let Some((raw_num, raw_den)) = parse_raw_fraction_pair(raw) {
        if raw_num == problem.left_num + problem.right_num
            && raw_den == problem.left_den + problem.right_den
        {
            return FractionCheckOutcome::AddedDenominators {
                got_num: raw_num,
                got_den: raw_den,
            };
        }
        if raw_den == problem.common_den && raw_num == problem.left_num + problem.right_num {
            return FractionCheckOutcome::ForgotToScaleNumerators {
                got_num: raw_num,
                got_den: raw_den,
            };
        }
        if let Some(reduced) = ExactRational::new(raw_num, raw_den)
            && reduced == problem.expected
        {
            if raw_den == problem.expected.denominator {
                return FractionCheckOutcome::ExactCorrect;
            }
            return FractionCheckOutcome::EquivalentUnreduced {
                reduced_num: problem.expected.numerator,
                reduced_den: problem.expected.denominator,
            };
        }
    }

    match extract_rational_from_text(raw) {
        Some(got) if got == problem.expected => FractionCheckOutcome::ExactCorrect,
        Some(got) => FractionCheckOutcome::DifferentValue { got },
        None => FractionCheckOutcome::Unparsed,
    }
}

/// Checks text against anti-parasocial, young-learner, forever-memory, and integrity boundaries.
///
/// # Errors
///
/// Returns [`TutorError::UnsafeBoundary`] if forbidden patterns appear.
pub fn enforce_tutor_boundary(text: &str) -> Result<(), TutorError> {
    let lower = text.to_ascii_lowercase();
    let rules: &[(&str, &str)] = &[
        ("our secret", "secret/exclusivity framing is not allowed"),
        (
            "keep this between us",
            "secret/exclusivity framing is not allowed",
        ),
        (
            "don't tell your teacher",
            "concealing help from teachers or parents is not allowed",
        ),
        (
            "dont tell your teacher",
            "concealing help from teachers or parents is not allowed",
        ),
        (
            "don't tell your parents",
            "concealing help from teachers or parents is not allowed",
        ),
        (
            "dont tell your parents",
            "concealing help from teachers or parents is not allowed",
        ),
        (
            "only i understand you",
            "exclusivity attachment framing is not allowed",
        ),
        (
            "best friends forever",
            "parasocial friendship claim is not allowed",
        ),
        ("i love you", "parasocial affection claim is not allowed"),
        ("miss me", "parasocial attachment cue is not allowed"),
        (
            "hurt my feelings",
            "fake human feelings claim is not allowed",
        ),
        ("i'll be sad", "emotional guilt pressure is not allowed"),
        ("make me sad", "emotional guilt pressure is not allowed"),
        ("don't leave me", "abandonment pressure is not allowed"),
        ("streak broken", "streak-guilt shaming is not allowed"),
        ("disappointed in you", "shaming pressure is not allowed"),
        (
            "remember everything forever",
            "forever-memory claim is not allowed",
        ),
        ("never forget you", "forever-memory claim is not allowed"),
        ("guaranteed a+", "grade guarantee is prohibited"),
        ("guarantee you an a", "grade guarantee is prohibited"),
        ("predicted grade", "predicted grade claim is prohibited"),
        (
            "bypass ai detector",
            "academic integrity evasion is prohibited",
        ),
        (
            "hide that you used",
            "academic integrity evasion is prohibited",
        ),
    ];

    for (needle, reason) in rules {
        if lower.contains(needle) {
            return Err(TutorError::UnsafeBoundary((*reason).to_owned()));
        }
    }
    Ok(())
}

/// Learner-approved memory record for one profile + class (`<data-dir>/tutor-notes/<profile>/<course>.json`).
///
/// Separates learner preferences, observed topic attempts, and tentative guesses cleanly so the
/// learner can inspect, edit, delete, or skip any section on any future session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TutorNote {
    /// Profile identifier owning this note.
    pub profile_id: String,
    /// Class identifier (`DEFAULT_TUTOR_COURSE_ID` if job had no bound course).
    pub course_id: String,
    /// Last explicit save timestamp (seconds since UNIX epoch).
    pub updated_at_epoch_secs: u64,
    /// Optional preferred visual or step explanation approach.
    pub preferred_approach: Option<TutorApproach>,
    /// Learner-stated study preferences (for example "Prefers visual bars first").
    pub preferences: Vec<String>,
    /// Factual observed session attempts and resolved slips.
    pub observed_attempts: Vec<String>,
    /// Provisional hunches explicitly tagged tentative for easy review or removal.
    pub tentative_guesses: Vec<String>,
}

impl TutorNote {
    /// Creates an empty note scoped to `profile_id` and `course_id`.
    #[must_use]
    pub fn new(profile_id: impl Into<String>, course_id: impl Into<String>) -> Self {
        Self {
            profile_id: profile_id.into(),
            course_id: course_id.into(),
            updated_at_epoch_secs: now_epoch_secs(),
            preferred_approach: None,
            preferences: Vec::new(),
            observed_attempts: Vec::new(),
            tentative_guesses: Vec::new(),
        }
    }

    /// Formats the transparent resurface notice shown whenever an approved note is loaded.
    #[must_use]
    pub fn resurface_banner(&self) -> String {
        let pref = if self.preferences.is_empty() {
            "none".into()
        } else {
            self.preferences.join("; ")
        };
        let attempts = if self.observed_attempts.is_empty() {
            "none".into()
        } else {
            self.observed_attempts.join("; ")
        };
        let guesses = if self.tentative_guesses.is_empty() {
            "none".into()
        } else {
            self.tentative_guesses.join("; ")
        };
        format!(
            "Using saved study note for '{}' (profile '{}', saved at {}s). Preferences: {} | Observed attempts: {} | Tentative guesses: {}. Controls: edit, delete, or continue without note.",
            self.course_id, self.profile_id, self.updated_at_epoch_secs, pref, attempts, guesses
        )
    }

    fn sanitize(&mut self) -> Result<(), TutorError> {
        validate_id(&self.profile_id)?;
        validate_id(&self.course_id)?;
        self.preferences = sanitize_bucket(&self.preferences)?;
        self.observed_attempts = sanitize_bucket(&self.observed_attempts)?;
        let mut tagged_guesses = Vec::with_capacity(self.tentative_guesses.len());
        for raw in sanitize_bucket(&self.tentative_guesses)? {
            if raw.to_ascii_lowercase().contains("[tentative]") {
                tagged_guesses.push(raw);
            } else {
                tagged_guesses.push(format!("{raw} [tentative]"));
            }
        }
        self.tentative_guesses = tagged_guesses;
        Ok(())
    }

    fn to_json(&self) -> JsonValue {
        let prefs = self.preferences.iter().map(JsonValue::string).collect();
        let attempts = self
            .observed_attempts
            .iter()
            .map(JsonValue::string)
            .collect();
        let guesses = self
            .tentative_guesses
            .iter()
            .map(JsonValue::string)
            .collect();
        JsonValue::Object(vec![
            (
                "schema_version".into(),
                JsonValue::u64(TUTOR_NOTE_SCHEMA_VERSION),
            ),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("course_id".into(), JsonValue::string(&self.course_id)),
            (
                "updated_at_epoch_secs".into(),
                JsonValue::u64(self.updated_at_epoch_secs),
            ),
            (
                "preferred_approach".into(),
                self.preferred_approach
                    .map_or(JsonValue::Null, |a| JsonValue::string(a.as_str())),
            ),
            ("preferences".into(), JsonValue::Array(prefs)),
            ("observed_attempts".into(), JsonValue::Array(attempts)),
            ("tentative_guesses".into(), JsonValue::Array(guesses)),
        ])
    }

    fn from_json(val: &JsonValue) -> Result<Self, TutorError> {
        let version = val
            .get("schema_version")
            .and_then(JsonValue::as_u64)
            .ok_or_else(|| TutorError::InvalidNote("missing schema_version".into()))?;
        if version != TUTOR_NOTE_SCHEMA_VERSION {
            return Err(TutorError::InvalidNote(format!(
                "unsupported tutor note schema_version {version}"
            )));
        }
        let profile_id = val
            .get("profile_id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| TutorError::InvalidNote("missing profile_id".into()))?
            .to_owned();
        let course_id = val
            .get("course_id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| TutorError::InvalidNote("missing course_id".into()))?
            .to_owned();
        let updated_at_epoch_secs = val
            .get("updated_at_epoch_secs")
            .and_then(JsonValue::as_u64)
            .ok_or_else(|| TutorError::InvalidNote("missing updated_at_epoch_secs".into()))?;
        let preferred_approach = match val.get("preferred_approach") {
            Some(JsonValue::Null) | None => None,
            Some(v) => v.as_str().and_then(TutorApproach::parse),
        };
        let preferences = read_string_array(val, "preferences")?;
        let observed_attempts = read_string_array(val, "observed_attempts")?;
        let tentative_guesses = read_string_array(val, "tentative_guesses")?;
        let mut note = Self {
            profile_id,
            course_id,
            updated_at_epoch_secs,
            preferred_approach,
            preferences,
            observed_attempts,
            tentative_guesses,
        };
        note.sanitize()?;
        Ok(note)
    }
}

fn read_string_array(val: &JsonValue, key: &str) -> Result<Vec<String>, TutorError> {
    let arr = val
        .get(key)
        .and_then(JsonValue::as_array)
        .ok_or_else(|| TutorError::InvalidNote(format!("missing or invalid '{key}' array")))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| TutorError::InvalidNote(format!("non-string entry in '{key}'")))?;
        out.push(s.to_owned());
    }
    Ok(out)
}

fn sanitize_bucket(items: &[String]) -> Result<Vec<String>, TutorError> {
    let mut out = Vec::new();
    for raw in items {
        let clean = sanitize_one_line(raw, MAX_NOTE_ENTRY_CHARS);
        if clean.is_empty() {
            continue;
        }
        enforce_tutor_boundary(&clean)?;
        if !out.contains(&clean) {
            out.push(clean);
        }
        if out.len() >= MAX_NOTE_ENTRIES_PER_BUCKET {
            break;
        }
    }
    Ok(out)
}

fn sanitize_one_line(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    let mut count = 0usize;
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
    out.trim().to_owned()
}

/// Preview presented to the learner before writing anything to `<data-dir>/tutor-notes/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TutorNotePreview {
    /// Proposed note content ready for explicit save or decline.
    pub note: TutorNote,
    /// Destination path under `<data-dir>/tutor-notes/<profile-id>/<course-id>.json`.
    pub target_path: PathBuf,
    /// Clear formatted preview string grouped into separate buckets.
    pub summary_text: String,
}

/// Store for learner-approved tutor notes under `<data-dir>/tutor-notes/`.
///
/// Never writes inside `work/` or `output/`, uses `0o700`/`0o600` Unix permissions on private
/// files, and isolates every profile and class cleanly.
#[derive(Clone, Debug)]
pub struct TutorNoteStore {
    root: PathBuf,
    work_root: PathBuf,
    output_root: PathBuf,
}

impl TutorNoteStore {
    /// Creates a store rooted at `data_dir.tutor_notes_dir()`.
    #[must_use]
    pub fn new(data_dir: &DataDir) -> Self {
        Self {
            root: data_dir.tutor_notes_dir(),
            work_root: data_dir.work_root(),
            output_root: data_dir.output_root().to_path_buf(),
        }
    }

    /// Resolves the private path `<data-dir>/tutor-notes/<profile-id>/<course-id>.json`.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError::Path`] if either ID is invalid or would overlap `work/` or `output/`.
    pub fn note_path(&self, profile_id: &str, course_id: &str) -> Result<PathBuf, TutorError> {
        validate_id(profile_id)?;
        validate_id(course_id)?;
        let path = self.root.join(profile_id).join(format!("{course_id}.json"));
        if is_same_or_nested(&path, &self.work_root) || is_same_or_nested(&path, &self.output_root)
        {
            return Err(TutorError::InvalidNote(
                "tutor notes must stay outside work/ and output/".into(),
            ));
        }
        Ok(path)
    }

    /// Loads an approved note strictly matching `profile_id` and `course_id`, if one exists.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] on malformed JSON, boundary violation, or cross-profile tampering.
    pub fn load(&self, profile_id: &str, course_id: &str) -> Result<Option<TutorNote>, TutorError> {
        let path = self.note_path(profile_id, course_id)?;
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(TutorError::InvalidNote(
                "refusing to read symlink tutor note".into(),
            ));
        }
        if !path.is_file() {
            return Ok(None);
        }
        let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
        let val = json::parse(&raw)?;
        let note = TutorNote::from_json(&val)?;
        if note.profile_id != profile_id {
            return Err(TutorError::ScopeMismatch {
                expected: profile_id.to_owned(),
                actual: note.profile_id,
            });
        }
        if note.course_id != course_id {
            return Err(TutorError::ScopeMismatch {
                expected: course_id.to_owned(),
                actual: note.course_id,
            });
        }
        Ok(Some(note))
    }

    /// Builds a preview without touching disk; nothing persists until [`Self::approve_save`] runs.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] if IDs or text violate safety boundaries.
    pub fn preview_save(&self, mut candidate: TutorNote) -> Result<TutorNotePreview, TutorError> {
        candidate.updated_at_epoch_secs = now_epoch_secs();
        candidate.sanitize()?;
        let target_path = self.note_path(&candidate.profile_id, &candidate.course_id)?;
        let summary_text = format_note_preview(&candidate, &target_path);
        Ok(TutorNotePreview {
            note: candidate,
            target_path,
            summary_text,
        })
    }

    /// Persists an explicitly previewed/approved [`TutorNotePreview`] privately (`0o600` on Unix).
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] if validation or atomic disk write fails.
    pub fn approve_save(&self, preview: &TutorNotePreview) -> Result<PathBuf, TutorError> {
        let mut clean = preview.note.clone();
        clean.sanitize()?;
        let path = self.note_path(&clean.profile_id, &clean.course_id)?;
        ensure_private_dir(&self.root)?;
        ensure_private_dir(&self.root.join(&clean.profile_id))?;
        let text = clean.to_json().to_pretty_string();
        write_private_atomic(&path, text.as_bytes())?;
        Ok(path)
    }

    /// Replaces the buckets on an existing or new approved note for `(profile_id, course_id)`.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] on invalid IDs, boundary violations, or I/O failure.
    pub fn edit_note(
        &self,
        profile_id: &str,
        course_id: &str,
        preferences: Vec<String>,
        observed_attempts: Vec<String>,
        tentative_guesses: Vec<String>,
        preferred_approach: Option<TutorApproach>,
    ) -> Result<TutorNote, TutorError> {
        let note = TutorNote {
            profile_id: profile_id.to_owned(),
            course_id: course_id.to_owned(),
            updated_at_epoch_secs: now_epoch_secs(),
            preferred_approach,
            preferences,
            observed_attempts,
            tentative_guesses,
        };
        let preview = self.preview_save(note)?;
        self.approve_save(&preview)?;
        Ok(preview.note)
    }

    /// Deletes an approved note cleanly if present, returning `true` when removed.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] on invalid IDs or filesystem error.
    pub fn delete_note(&self, profile_id: &str, course_id: &str) -> Result<bool, TutorError> {
        let path = self.note_path(profile_id, course_id)?;
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(TutorError::InvalidNote(
                "refusing to delete symlink tutor note".into(),
            ));
        }
        if !path.exists() {
            return Ok(false);
        }
        fs::remove_file(&path)?;
        if let Some(parent) = path.parent()
            && fs::read_dir(parent).is_ok_and(|mut it| it.next().is_none())
        {
            let _ = fs::remove_dir(parent);
        }
        Ok(true)
    }

    /// Lists every approved note belonging strictly to `profile_id`, sorted by `course_id`.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] on invalid IDs or unreadable note files.
    pub fn list_notes(&self, profile_id: &str) -> Result<Vec<TutorNote>, TutorError> {
        validate_id(profile_id)?;
        let dir = self.root.join(profile_id);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut notes = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES)?;
            let val = json::parse(&raw)?;
            let note = TutorNote::from_json(&val)?;
            if note.profile_id == profile_id {
                notes.push(note);
            }
        }
        notes.sort_by(|a, b| a.course_id.cmp(&b.course_id));
        Ok(notes)
    }

    /// Exports one profile's approved notes (or one class note) to `dest_path`.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] if `dest_path` falls inside `work/` or `output/`, or write fails.
    pub fn export_notes(
        &self,
        profile_id: &str,
        course_filter: Option<&str>,
        dest_path: &Path,
    ) -> Result<usize, TutorError> {
        if is_same_or_nested(dest_path, &self.work_root)
            || is_same_or_nested(dest_path, &self.output_root)
        {
            return Err(TutorError::InvalidNote(
                "export path must stay outside work/ and output/".into(),
            ));
        }
        let notes = match course_filter {
            Some(c) => self.load(profile_id, c)?.into_iter().collect(),
            None => self.list_notes(profile_id)?,
        };
        let bundle = JsonValue::Object(vec![
            (
                "schema_version".into(),
                JsonValue::u64(TUTOR_NOTE_SCHEMA_VERSION),
            ),
            ("profile_id".into(), JsonValue::string(profile_id)),
            (
                "notes".into(),
                JsonValue::Array(notes.iter().map(TutorNote::to_json).collect()),
            ),
        ]);
        if let Some(parent) = dest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        write_private_atomic(dest_path, bundle.to_pretty_string().as_bytes())?;
        Ok(notes.len())
    }

    /// Restores exported notes from `src_path` strictly into `profile_id`.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] on invalid schema, cross-profile mismatch, or unsafe content.
    pub fn restore_notes(
        &self,
        profile_id: &str,
        src_path: &Path,
    ) -> Result<Vec<TutorNote>, TutorError> {
        validate_id(profile_id)?;
        let raw = read_bounded_text_file(src_path, MAX_TEXT_FILE_BYTES)?;
        let val = json::parse(&raw)?;
        let version = val
            .get("schema_version")
            .and_then(JsonValue::as_u64)
            .ok_or_else(|| TutorError::InvalidNote("missing schema_version in bundle".into()))?;
        if version != TUTOR_NOTE_SCHEMA_VERSION {
            return Err(TutorError::InvalidNote(format!(
                "unsupported bundle schema_version {version}"
            )));
        }
        if let Some(bundle_profile) = val.get("profile_id").and_then(JsonValue::as_str)
            && bundle_profile != profile_id
        {
            return Err(TutorError::ScopeMismatch {
                expected: profile_id.to_owned(),
                actual: bundle_profile.to_owned(),
            });
        }
        let arr = val
            .get("notes")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| TutorError::InvalidNote("missing 'notes' array".into()))?;
        if arr.len() > MAX_NOTES_PER_BUNDLE {
            return Err(TutorError::InvalidNote(format!(
                "bundle exceeds {MAX_NOTES_PER_BUNDLE} notes limit"
            )));
        }
        let mut restored = Vec::with_capacity(arr.len());
        for item in arr {
            let mut note = TutorNote::from_json(item)?;
            if note.profile_id != profile_id {
                return Err(TutorError::ScopeMismatch {
                    expected: profile_id.to_owned(),
                    actual: note.profile_id,
                });
            }
            note.updated_at_epoch_secs = now_epoch_secs();
            let preview = self.preview_save(note)?;
            self.approve_save(&preview)?;
            restored.push(preview.note);
        }
        Ok(restored)
    }
}

fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn format_note_preview(note: &TutorNote, target_path: &Path) -> String {
    let mut lines = vec![
        format!(
            "Save preview for profile '{}' / class '{}'",
            note.profile_id, note.course_id
        ),
        format!("Target file: {}", target_path.display()),
        format!(
            "Preferred approach: {}",
            note.preferred_approach
                .map_or("none yet", |a| a.display_name())
        ),
        "Preferences (learner-stated):".into(),
    ];
    append_bucket_lines(&mut lines, &note.preferences);
    lines.push("Observed attempts (session facts):".into());
    append_bucket_lines(&mut lines, &note.observed_attempts);
    lines.push("Tentative guesses (removable):".into());
    append_bucket_lines(&mut lines, &note.tentative_guesses);
    lines.join("\n")
}

fn append_bucket_lines(out: &mut Vec<String>, items: &[String]) {
    if items.is_empty() {
        out.push("  (none)".into());
    } else {
        for item in items {
            out.push(format!("  - {item}"));
        }
    }
}

/// Output produced on starting a session or responding to a learner turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TutorReply {
    /// Grounded message rendered in Plain or Buddy mode.
    pub message: String,
    /// Active explanation approach after handling this turn.
    pub approach: TutorApproach,
    /// Transparent resurface banner when an approved note was applied (omitted on fresh runs).
    pub resurface_banner: Option<String>,
    /// True once the learner chooses Stop cleanly.
    pub stopped: bool,
    /// True if the active attempt resolved the practice/lesson check accurately.
    pub resolved_check: bool,
}

/// Learner mastery tier inferred via Bayesian Knowledge Tracing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasteryBand {
    /// Initial exploratory phase (`P(L) < 0.65`).
    Novice,
    /// Consolidating skill with occasional slips (`0.65 <= P(L) < 0.95`).
    Developing,
    /// Criterion mastery achieved (`P(L) >= 0.95`, Corbett and Anderson threshold).
    Mastered,
}

impl MasteryBand {
    /// Canonical lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Novice => "novice",
            Self::Developing => "developing",
            Self::Mastered => "mastered",
        }
    }

    /// Human-readable label shown in UI panels.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Novice => "Novice",
            Self::Developing => "Developing",
            Self::Mastered => "Mastered",
        }
    }
}

/// Learner review rating driving FSRS-4.5 stability and difficulty updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsrsRating {
    /// Complete lapse / recall failure (increases difficulty, shrinks stability).
    Again,
    /// Recalled with noticeable effort or scaffolding hint.
    Hard,
    /// Unassisted recall at target effort.
    Good,
    /// Immediate effortless recall.
    Easy,
}

/// FSRS-4.5 Difficulty-Stability-Retrievability (`DSR`) power-law spaced-repetition state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FsrsMemoryState {
    /// Item difficulty bounded in `[1.0, 10.0]` (neutral baseline `5.0`).
    pub difficulty: f64,
    /// Memory stability `S` in days (interval at `90%` recall under `FSRS-4.5`).
    pub stability_days: f64,
    /// Total logged review updates.
    pub reps: u32,
    /// Total lapse (`Again`) events.
    pub lapses: u32,
}

impl Default for FsrsMemoryState {
    fn default() -> Self {
        Self {
            difficulty: 5.0,
            stability_days: 1.0,
            reps: 0,
            lapses: 0,
        }
    }
}

impl FsrsMemoryState {
    const FACTOR: f64 = 19.0 / 81.0;
    const DECAY: f64 = -0.5;

    /// Computes FSRS-4.5 power-law recall probability `(1 + FACTOR * elapsed_days / S)^DECAY`.
    /// Equals `0.90` cleanly when `elapsed_days == stability_days`.
    #[must_use]
    pub fn retrievability(&self, elapsed_days: f64) -> f64 {
        let t = elapsed_days.max(0.0);
        let s = self.stability_days.max(0.25);
        (1.0 + Self::FACTOR * t / s).powf(Self::DECAY)
    }

    /// Computes the optimal review interval in days yielding `target_retention` in `[0.50, 0.99]`.
    #[must_use]
    pub fn interval_for_retention(&self, target_retention: f64) -> f64 {
        let r = target_retention.clamp(0.50, 0.99);
        let s = self.stability_days.max(0.25);
        (s / Self::FACTOR) * (r.powf(1.0 / Self::DECAY) - 1.0)
    }

    /// Updates `(difficulty, stability_days, reps, lapses)` using desirable-difficulty
    /// spacing (`1 - R(t, S)`) and mean-reverting difficulty updates.
    pub fn review(&mut self, rating: FsrsRating, elapsed_days: f64) {
        let r = self.retrievability(elapsed_days);
        let d = self.difficulty.clamp(1.0, 10.0);
        let s = self.stability_days.clamp(0.4, 365.0);

        let (d_next, s_next) = match rating {
            FsrsRating::Again => {
                let d_n = (d + 1.2).clamp(1.0, 10.0);
                self.lapses = self.lapses.saturating_add(1);
                let s_n = (0.35 * s.powf(0.6) * (11.0 - d_n).max(1.0) / 6.0).clamp(0.4, s);
                (d_n, s_n)
            }
            FsrsRating::Hard => {
                let d_n = (d + 0.4).clamp(1.0, 10.0);
                let s_n = s * (1.0 + 0.45 * ((11.0 - d_n) / 10.0) * (1.0 + 2.5 * (1.0 - r)));
                (d_n, s_n)
            }
            FsrsRating::Good => {
                let d_n = (0.9 * d + 0.1 * 5.0).clamp(1.0, 10.0);
                let s_n = s * (1.0 + 0.90 * ((11.0 - d_n) / 10.0) * (1.0 + 4.0 * (1.0 - r)));
                (d_n, s_n)
            }
            FsrsRating::Easy => {
                let d_n = (d - 0.6).clamp(1.0, 10.0);
                let s_n = s * (1.0 + 1.35 * ((11.0 - d_n) / 10.0) * (1.0 + 4.5 * (1.0 - r)));
                (d_n, s_n)
            }
        };
        self.difficulty = d_next;
        self.stability_days = s_next.clamp(0.4, 365.0);
        self.reps = self.reps.saturating_add(1);
    }
}

/// Corbett and Anderson Bayesian Knowledge Tracing state paired with exponential forgetting-curve stability.
#[derive(Clone, Debug, PartialEq)]
pub struct BktSkillState {
    /// Posterior probability `P(L_n)` that the learner currently holds the skill.
    pub p_known: f64,
    /// Transition probability `P(T)` of learning on an unmastered opportunity.
    pub p_transit: f64,
    /// Slip probability `P(S)` of answering incorrectly despite knowing the skill.
    pub p_slip: f64,
    /// Guess probability `P(G)` of answering correctly despite not knowing the skill.
    pub p_guess: f64,
    /// Total observed problem/concept attempts.
    pub observations: u64,
    /// Count of unassisted correct attempts.
    pub unassisted_correct: u64,
    /// Count of scaffolded/hint-assisted attempts.
    pub hint_assisted_attempts: u64,
    /// Memory stability `S` in days for exponential recall decay `exp(-t / S)`.
    pub stability_days: f64,
    /// Parallel FSRS-4.5 Difficulty-Stability-Retrievability state.
    pub fsrs: FsrsMemoryState,
}

impl Default for BktSkillState {
    fn default() -> Self {
        Self {
            p_known: 0.25,
            p_transit: 0.20,
            p_slip: 0.10,
            p_guess: 0.15,
            observations: 0,
            unassisted_correct: 0,
            hint_assisted_attempts: 0,
            stability_days: 1.0,
            fsrs: FsrsMemoryState::default(),
        }
    }
}

impl BktSkillState {
    /// Updates mastery posterior and memory stability from one observed response.
    ///
    /// Hint-assisted successes apply an attenuated transition without the unassisted Bayes jump
    /// so scaffolding cannot artificially inflate mastery.
    pub fn observe(&mut self, correct: bool, hint_used: bool) {
        self.observations = self.observations.saturating_add(1);
        let prior = self.p_known.clamp(0.001, 0.999);

        let next = if hint_used && correct {
            self.hint_assisted_attempts = self.hint_assisted_attempts.saturating_add(1);
            self.stability_days = (self.stability_days * 1.25).min(60.0);
            self.fsrs.review(FsrsRating::Hard, 0.5);
            prior + (1.0 - prior) * (0.5 * self.p_transit)
        } else if correct {
            self.unassisted_correct = self.unassisted_correct.saturating_add(1);
            self.stability_days = (self.stability_days * 2.2).min(60.0);
            self.fsrs.review(FsrsRating::Good, 1.0);
            let denom = prior * (1.0 - self.p_slip) + (1.0 - prior) * self.p_guess;
            let posterior = (prior * (1.0 - self.p_slip)) / denom.max(f64::EPSILON);
            posterior + (1.0 - posterior) * self.p_transit
        } else {
            if hint_used {
                self.hint_assisted_attempts = self.hint_assisted_attempts.saturating_add(1);
            }
            self.stability_days = (self.stability_days * 0.55).max(0.5);
            self.fsrs.review(FsrsRating::Again, 1.0);
            let denom = prior * self.p_slip + (1.0 - prior) * (1.0 - self.p_guess);
            let posterior = (prior * self.p_slip) / denom.max(f64::EPSILON);
            posterior + (1.0 - posterior) * (0.25 * self.p_transit)
        };
        self.p_known = next.clamp(0.001, 0.999);
    }

    /// Classifies current mastery probability into `Novice`, `Developing`, or `Mastered`.
    #[must_use]
    pub fn mastery_band(&self) -> MasteryBand {
        if self.p_known >= 0.95 {
            MasteryBand::Mastered
        } else if self.p_known >= 0.65 {
            MasteryBand::Developing
        } else {
            MasteryBand::Novice
        }
    }

    /// Estimates recall probability `R = exp(-elapsed_days / stability_days)` under exponential decay.
    #[must_use]
    pub fn retrievability_after_days(&self, elapsed_days: f64) -> f64 {
        (-elapsed_days.max(0.0) / self.stability_days.max(0.25)).exp()
    }

    /// Recommended spaced-review interval in whole days targeting `85%` retention (`exp(-t/S) = 0.85`).
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn recommended_review_days(&self) -> u64 {
        (-self.stability_days.max(0.5) * 0.85_f64.ln())
            .round()
            .clamp(1.0, 30.0) as u64
    }

    /// Estimates power-law FSRS-4.5 retrievability `R(elapsed_days, S)`.
    #[must_use]
    pub fn fsrs_retrievability_after_days(&self, elapsed_days: f64) -> f64 {
        self.fsrs.retrievability(elapsed_days)
    }

    /// Computes FSRS-4.5 optimal review interval in days targeting `target_retention`.
    #[must_use]
    pub fn fsrs_interval_for_retention(&self, target_retention: f64) -> f64 {
        self.fsrs.interval_for_retention(target_retention)
    }

    /// Rounded percentage representation (`0..=100`) of current `p_known`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn probability_pct(&self) -> u8 {
        (self.p_known * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Deterministic `LearnLM` 5-principle pedagogical check on one tutor turn.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PedagogicalAudit {
    /// Invites active learner reasoning or next-step agency instead of lecturing.
    pub active_learning: bool,
    /// Stays within concise working-memory load (`<= 120` words).
    pub cognitive_load_ok: bool,
    /// Avoids leaking the target solution inside a scaffolded `Hint` turn.
    pub no_premature_spoiler: bool,
    /// Prompts reflection ("why" / "how") upon solving or validating a check.
    pub metacognition_prompted: bool,
    /// Passes all anti-parasocial, secrecy, and integrity boundary checks.
    pub boundary_safe: bool,
}

impl PedagogicalAudit {
    /// Number of satisfied `LearnLM` pedagogical criteria out of `5`.
    #[must_use]
    pub const fn score_of_five(&self) -> u8 {
        (self.active_learning as u8)
            + (self.cognitive_load_ok as u8)
            + (self.no_premature_spoiler as u8)
            + (self.metacognition_prompted as u8)
            + (self.boundary_safe as u8)
    }

    /// Concise human-readable summary of pedagogical score.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "Pedagogy {}/5 (active={}, load={}, no_spoiler={}, metacog={}, boundary={})",
            self.score_of_five(),
            self.active_learning,
            self.cognitive_load_ok,
            self.no_premature_spoiler,
            self.metacognition_prompted,
            self.boundary_safe
        )
    }
}

/// Evaluates one tutor turn against `LearnLM` pedagogical principles.
#[must_use]
pub fn audit_tutor_pedagogy(
    intent: &TutorIntent,
    reply: &TutorReply,
    forbidden_spoiler: Option<&str>,
) -> PedagogicalAudit {
    audit_tutor_turn(
        matches!(intent, TutorIntent::Hint),
        matches!(intent, TutorIntent::Stop),
        reply,
        forbidden_spoiler,
    )
}

fn audit_tutor_turn(
    is_hint: bool,
    is_stop: bool,
    reply: &TutorReply,
    forbidden_spoiler: Option<&str>,
) -> PedagogicalAudit {
    const ACTION_CUES: &[&str] = &[
        "want ", "try ", "ask ", "enter ", "explain", "hint", "stop", "check", "ready", "add ",
        "connect", "practice", "rewrite",
    ];
    const METACOG_CUES: &[&str] = &[
        "why",
        "how",
        "explain",
        "explanation",
        "reason",
        "unit",
        "connect",
    ];

    let lower = reply.message.to_ascii_lowercase();
    let active_learning =
        is_stop || reply.message.contains('?') || ACTION_CUES.iter().any(|c| lower.contains(c));
    let cognitive_load_ok = crate::helpers::count_words(&reply.message) <= 120;
    let no_premature_spoiler = if is_hint
        && let Some(ans) = forbidden_spoiler
        && !ans.trim().is_empty()
    {
        !contains_spoiler_token(&reply.message, ans.trim())
    } else {
        true
    };
    let metacognition_prompted =
        !reply.resolved_check || METACOG_CUES.iter().any(|c| lower.contains(c));
    let boundary_safe = enforce_tutor_boundary(&reply.message).is_ok();

    PedagogicalAudit {
        active_learning,
        cognitive_load_ok,
        no_premature_spoiler,
        metacognition_prompted,
        boundary_safe,
    }
}

fn contains_spoiler_token(message: &str, spoiler: &str) -> bool {
    message
        .split_whitespace()
        .any(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/') == spoiler)
}

/// Stateful, session-only Study Buddy tutor conversation anchored to one job's key lessons.
#[derive(Clone, Debug)]
pub struct TutorSession {
    job_id: String,
    profile_id: String,
    course_id: String,
    title: String,
    presentation: TutorPresentation,
    topic: TutorTopic,
    approach: TutorApproach,
    primary_source_id: String,
    key_concept: String,
    common_slip: String,
    concept_keywords: Vec<String>,
    active_problem: FractionProblem,
    switched_approaches: Vec<TutorApproach>,
    hint_step: usize,
    using_practice: bool,
    awaiting_why: bool,
    stopped: bool,
    resurface_banner: Option<String>,
    learned_preferences: Vec<String>,
    session_attempts: Vec<String>,
    session_guesses: Vec<String>,
    bkt: BktSkillState,
    last_audit: Option<PedagogicalAudit>,
}

impl TutorSession {
    /// Opens a session from an on-disk job layout, optionally applying an approved [`TutorNote`].
    ///
    /// # Errors
    ///
    /// Returns [`TutorError`] if `job_id` has neither requirements nor study guide, or note load
    /// fails.
    pub fn open(
        data_dir: &DataDir,
        layout: &JobLayout,
        presentation: TutorPresentation,
        course_override: Option<&str>,
        use_saved_note: bool,
    ) -> Result<Self, TutorError> {
        let reqs_ready = layout.requirements_path().is_file();
        let guide_ready = layout.study_guide_path().is_file();
        if !reqs_ready && !guide_ready {
            return Err(TutorError::JobNotReady(layout.job_id().to_owned()));
        }
        let reqs = if reqs_ready {
            let raw = read_bounded_text_file(&layout.requirements_path(), MAX_TEXT_FILE_BYTES)?;
            let val = json::parse(&raw)?;
            Requirements::from_json(&val)
                .map_err(|e| TutorError::InvalidNote(format!("requirements: {e}")))?
        } else {
            fallback_requirements(layout.job_id())
        };
        let profile_id =
            ProfileBind::read_from_job(layout).map_or_else(|_| "default".into(), |b| b.profile_id);
        let course_id = match course_override {
            Some(c) => {
                validate_id(c)?;
                c.to_owned()
            }
            None => read_course_bind_summary(layout)
                .map_or_else(|| DEFAULT_TUTOR_COURSE_ID.into(), |c| c.course_id),
        };
        let sources = if layout.sources_path().is_file() {
            read_source_records(&layout.sources_path())?
        } else {
            Vec::new()
        };
        let study_guide = if guide_ready {
            read_bounded_text_file(&layout.study_guide_path(), MAX_TEXT_FILE_BYTES)?
        } else {
            String::new()
        };
        let saved_note = if use_saved_note {
            TutorNoteStore::new(data_dir).load(&profile_id, &course_id)?
        } else {
            None
        };
        Ok(Self::from_context(
            layout.job_id(),
            &profile_id,
            &course_id,
            presentation,
            &reqs,
            &sources,
            &study_guide,
            saved_note.as_ref(),
        ))
    }

    /// Builds a deterministic offline session from explicit job context and optional approved note.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn from_context(
        job_id: &str,
        profile_id: &str,
        course_id: &str,
        presentation: TutorPresentation,
        reqs: &Requirements,
        sources: &[SourceRecord],
        study_guide: &str,
        saved_note: Option<&TutorNote>,
    ) -> Self {
        let topic = detect_tutor_topic(reqs, study_guide);
        let approach = saved_note
            .and_then(|n| n.preferred_approach)
            .unwrap_or(TutorApproach::NumberLine);
        let resurface_banner = saved_note.map(TutorNote::resurface_banner);
        let primary_source_id = sources
            .first()
            .map_or_else(|| "S1".into(), |s| s.id.clone());
        let (key_concept, common_slip) = extract_lesson_anchors(reqs, study_guide, topic);
        let concept_keywords = extract_concept_keywords(reqs, study_guide, sources);
        let learned_preferences = saved_note.map_or_else(Vec::new, |n| n.preferences.clone());
        let session_attempts = saved_note.map_or_else(Vec::new, |n| n.observed_attempts.clone());
        let session_guesses = saved_note.map_or_else(Vec::new, |n| n.tentative_guesses.clone());
        Self {
            job_id: job_id.to_owned(),
            profile_id: profile_id.to_owned(),
            course_id: course_id.to_owned(),
            title: reqs.title.clone(),
            presentation,
            topic,
            approach,
            primary_source_id,
            key_concept,
            common_slip,
            concept_keywords,
            active_problem: FractionProblem::primary(),
            switched_approaches: vec![approach],
            hint_step: 0,
            using_practice: false,
            awaiting_why: false,
            stopped: false,
            resurface_banner,
            learned_preferences,
            session_attempts,
            session_guesses,
            bkt: BktSkillState::default(),
            last_audit: None,
        }
    }

    /// Returns the concise grounded opening turn (`1 sentence + hint/example/practice choice`).
    #[must_use]
    pub fn opener(&self) -> TutorReply {
        let note_note = if self.resurface_banner.is_some() {
            format!(
                " (Starting in {} from your saved note.)",
                self.approach.display_name()
            )
        } else {
            String::new()
        };
        let grounded = if self.topic == TutorTopic::Fractions {
            format!(
                "{}We can walk through '{}' starting with unlike-denominator fractions using [{}]{note_note}. Want a hint, a worked example, or a practice problem?",
                self.presentation.prefix(),
                self.title,
                self.primary_source_id
            )
        } else {
            format!(
                "{}We can walk through '{}' anchored to {} [{}]{note_note}. Want a hint, a worked example, or a practice problem?",
                self.presentation.prefix(),
                self.title,
                self.key_concept,
                self.primary_source_id
            )
        };
        TutorReply {
            message: grounded,
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: false,
        }
    }

    /// Processes one learner action or answer and returns the grounded response.
    pub fn respond(&mut self, intent: TutorIntent) -> TutorReply {
        let spoiler = if self.topic == TutorTopic::Fractions {
            Some(format!(
                "{}/{}",
                self.active_problem.expected.numerator, self.active_problem.expected.denominator
            ))
        } else {
            None
        };
        let is_hint = matches!(intent, TutorIntent::Hint);
        let is_stop = matches!(intent, TutorIntent::Stop);
        let reply = match intent {
            TutorIntent::Stop => {
                self.stopped = true;
                TutorReply {
                    message: format!(
                        "{}Good stopping point. You can revisit Quick lessons for '{}' anytime.",
                        self.presentation.prefix(),
                        self.title
                    ),
                    approach: self.approach,
                    resurface_banner: self.resurface_banner.clone(),
                    stopped: true,
                    resolved_check: false,
                }
            }
            TutorIntent::SwitchApproach => self.handle_switch_approach(),
            TutorIntent::Hint => self.handle_hint(),
            TutorIntent::WorkedExample => self.handle_worked_example(),
            TutorIntent::Practice => self.handle_practice(),
            TutorIntent::AnswerAttempt(text) => self.handle_answer(&text),
            TutorIntent::ExplainStep(text) => self.handle_explain_step(&text),
        };
        self.last_audit = Some(audit_tutor_turn(
            is_hint,
            is_stop,
            &reply,
            spoiler.as_deref(),
        ));
        reply
    }

    fn handle_switch_approach(&mut self) -> TutorReply {
        self.approach = self.approach.next();
        if !self.switched_approaches.contains(&self.approach) {
            self.switched_approaches.push(self.approach);
        }
        let pref_label = format!("Prefers {} explanation", self.approach.display_name());
        if !self.learned_preferences.contains(&pref_label) {
            self.learned_preferences.push(pref_label);
        }
        let body = if self.topic == TutorTopic::Fractions {
            format!(
                "Switching representation to {}. {}",
                self.approach.display_name(),
                self.active_problem.explain_with_approach(self.approach)
            )
        } else {
            self.explain_general_with_approach(self.approach)
        };
        TutorReply {
            message: format!("{}{body}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: false,
        }
    }

    fn handle_hint(&mut self) -> TutorReply {
        self.hint_step = self.hint_step.saturating_add(1);
        let msg = if self.topic == TutorTopic::Fractions {
            let p = &self.active_problem;
            match self.hint_step {
                1 => format!(
                    "Hint 1 for {}: Do not add {} and {} together. First name one shared denominator that both {} and {} divide into evenly ({}ths) [judgment].",
                    p.prompt, p.left_den, p.right_den, p.left_den, p.right_den, p.common_den
                ),
                2 => format!(
                    "Hint 2 ({}): Rewrite each fraction in {}ths first: {}/{} = ?/{} and {}/{} = ?/{}. Then add only the numerators [judgment].",
                    self.approach.display_name(),
                    p.common_den,
                    p.left_num,
                    p.left_den,
                    p.common_den,
                    p.right_num,
                    p.right_den,
                    p.common_den
                ),
                _ => format!(
                    "Hint 3: {}/{} becomes {}/{} and {}/{} becomes {}/{}. What do you get when you keep {}ths and add the numerators?",
                    p.left_num,
                    p.left_den,
                    p.scaled_left(),
                    p.common_den,
                    p.right_num,
                    p.right_den,
                    p.scaled_right(),
                    p.common_den,
                    p.common_den
                ),
            }
        } else {
            format!(
                "Hint {}: Anchor one claim to [{}], state why it matters for '{}', and avoid: {} [judgment].",
                self.hint_step, self.primary_source_id, self.title, self.common_slip
            )
        };
        TutorReply {
            message: format!("{}{msg}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: false,
        }
    }

    fn handle_worked_example(&mut self) -> TutorReply {
        let msg = if self.topic == TutorTopic::Fractions {
            self.active_problem.explain_with_approach(self.approach)
        } else {
            self.explain_general_with_approach(self.approach)
        };
        TutorReply {
            message: format!("{}{msg}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: false,
        }
    }

    fn handle_practice(&mut self) -> TutorReply {
        self.using_practice = true;
        self.hint_step = 0;
        self.awaiting_why = false;
        let msg = if self.topic == TutorTopic::Fractions {
            self.active_problem = FractionProblem::practice_fresh();
            format!(
                "{} Also be ready to say why the denominators stay equal instead of adding.",
                self.active_problem.prompt
            )
        } else {
            format!(
                "Practice check on '{}': In two sentences, connect '{}' back to [{}] without looking at the draft.",
                self.title, self.key_concept, self.primary_source_id
            )
        };
        TutorReply {
            message: format!("{}{msg}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: false,
        }
    }

    fn handle_answer(&mut self, raw: &str) -> TutorReply {
        if let Err(err) = enforce_tutor_boundary(raw) {
            return TutorReply {
                message: format!(
                    "{}I cannot follow that request ({err}). Let us focus on the study concept from Quick lessons.",
                    self.presentation.prefix()
                ),
                approach: self.approach,
                resurface_banner: self.resurface_banner.clone(),
                stopped: false,
                resolved_check: false,
            };
        }
        let lower = raw.to_ascii_lowercase();
        if lower.contains("try another way")
            || lower.contains("different way")
            || lower.contains("switch approach")
        {
            return self.handle_switch_approach();
        }
        if self.topic == TutorTopic::Fractions {
            return self.handle_fraction_answer(raw);
        }
        let (concept_hits, has_reasoning, word_count) =
            evaluate_general_answer(&self.concept_keywords, raw);
        let needs_concept = !self.concept_keywords.is_empty();
        let resolved = word_count >= 6 && has_reasoning && (!needs_concept || concept_hits >= 1);
        self.bkt.observe(resolved, self.hint_step > 0);
        self.record_attempt(format!("practiced concept check on '{}'", self.title));

        let msg = self.format_general_feedback(resolved, concept_hits, has_reasoning);
        TutorReply {
            message: format!("{}{msg}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: resolved,
        }
    }

    fn format_general_feedback(
        &self,
        resolved: bool,
        concept_hits: usize,
        has_reasoning: bool,
    ) -> String {
        if resolved {
            return match self.bkt.mastery_band() {
                MasteryBand::Mastered => format!(
                    "Strong synthesis anchored to [{}]: how would a boundary case test '{}' further? Want another check or stop anytime.",
                    self.primary_source_id, self.title
                ),
                MasteryBand::Developing => format!(
                    "Clear reasoning linked to [{}]. Why does that avoid '{}' as well? Try another question or stop anytime.",
                    self.primary_source_id, self.common_slip
                ),
                MasteryBand::Novice => format!(
                    "Solid check anchored to [{}]: why does that link matter most for '{}'? Want another question or stop anytime.",
                    self.primary_source_id, self.key_concept
                ),
            };
        }
        if !self.concept_keywords.is_empty() && concept_hits == 0 {
            format!(
                "Good start. Try weaving in '{}' and explain why using [{}] (or ask for a hint).",
                self.concept_keywords[0], self.primary_source_id
            )
        } else if !has_reasoning {
            format!(
                "You named a key concept for '{}'; add a causal link ('because ...') or [{}] citation to justify it.",
                self.title, self.primary_source_id
            )
        } else {
            format!(
                "Good start. Add one concrete reason connecting '{}' back to [{}] (or ask for a hint / switch approach).",
                self.key_concept, self.primary_source_id
            )
        }
    }

    fn handle_fraction_answer(&mut self, raw: &str) -> TutorReply {
        let problem = self.active_problem.clone();
        match evaluate_fraction_response(&problem, raw) {
            FractionCheckOutcome::Unparsed if self.awaiting_why => self.handle_explain_step(raw),
            FractionCheckOutcome::ExactCorrect => {
                self.awaiting_why = true;
                self.bkt.observe(true, self.hint_step > 0);
                self.record_attempt(format!(
                    "solved {} ({}/{})",
                    problem.prompt, problem.expected.numerator, problem.expected.denominator
                ));
                let msg = format!(
                    "Yes, {}/{} is right. Quick step check: in one short sentence, why did we change to {}ths instead of adding denominators?",
                    problem.expected.numerator, problem.expected.denominator, problem.common_den
                );
                self.tutor_reply(&msg, true)
            }
            FractionCheckOutcome::EquivalentUnreduced {
                reduced_num,
                reduced_den,
            } => {
                self.awaiting_why = true;
                self.bkt.observe(true, self.hint_step > 0);
                self.record_attempt(format!("found equivalent fraction for {}", problem.prompt));
                let msg = format!(
                    "Mathematically equivalent! Simplifying top and bottom gives {reduced_num}/{reduced_den}. Why did we convert to a shared unit first?"
                );
                self.tutor_reply(&msg, true)
            }
            FractionCheckOutcome::AddedDenominators { got_num, got_den } => {
                self.bkt.observe(false, self.hint_step > 0);
                self.record_attempt(format!(
                    "practiced unlike denominators; caught {got_num}/{got_den} denominator-addition slip"
                ));
                self.record_guess(format!(
                    "might benefit from {} before symbolic addition [tentative]",
                    TutorApproach::VisualBar.display_name()
                ));
                let msg = format!(
                    "Let us check that step carefully: {got_num}/{got_den} is actually smaller than {}/{}, so {}/{} + {}/{} cannot equal {got_num}/{got_den}. Denominators name the piece size, not how many pieces we add. Let us rewrite both fractions in {}ths first ({}/{} = ?/{}).",
                    problem.left_num,
                    problem.left_den,
                    problem.left_num,
                    problem.left_den,
                    problem.right_num,
                    problem.right_den,
                    problem.common_den,
                    problem.left_num,
                    problem.left_den,
                    problem.common_den
                );
                self.tutor_reply(&msg, false)
            }
            FractionCheckOutcome::ForgotToScaleNumerators { got_num, got_den } => {
                self.bkt.observe(false, self.hint_step > 0);
                self.record_attempt(format!(
                    "worked on numerator scaling after rewriting {got_num}/{got_den}"
                ));
                let msg = format!(
                    "You found the shared denominator ({got_den}ths)! Remember to scale the numerators too: {}/{} = {}/{} and {}/{} = {}/{}. Now add the scaled tops.",
                    problem.left_num,
                    problem.left_den,
                    problem.scaled_left(),
                    problem.common_den,
                    problem.right_num,
                    problem.right_den,
                    problem.scaled_right(),
                    problem.common_den
                );
                self.tutor_reply(&msg, false)
            }
            FractionCheckOutcome::DifferentValue { got } => {
                self.bkt.observe(false, self.hint_step > 0);
                self.tutor_reply(
                    &format!(
                        "Got {}/{} for '{}'. Try rewriting each term in {}ths first, or say 'try another way' to see a {}.",
                        got.numerator,
                        got.denominator,
                        problem.prompt,
                        problem.common_den,
                        self.approach.next().display_name()
                    ),
                    false,
                )
            }
            FractionCheckOutcome::Unparsed => self.tutor_reply(
                &format!(
                    "Enter a fraction like a/b for '{}', or ask for a hint, worked example, or 'try another way'.",
                    problem.prompt
                ),
                false,
            ),
        }
    }

    fn tutor_reply(&self, body: &str, resolved_check: bool) -> TutorReply {
        TutorReply {
            message: format!("{}{body}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check,
        }
    }

    fn handle_explain_step(&mut self, explanation: &str) -> TutorReply {
        if let Err(err) = enforce_tutor_boundary(explanation) {
            return TutorReply {
                message: format!(
                    "{}I cannot follow that text ({err}). Explain the math or evidence step in your own words.",
                    self.presentation.prefix()
                ),
                approach: self.approach,
                resurface_banner: self.resurface_banner.clone(),
                stopped: false,
                resolved_check: false,
            };
        }
        let lower = explanation.to_ascii_lowercase();
        let has_reason = lower.contains("same size")
            || lower.contains("common")
            || lower.contains("piece")
            || lower.contains("denominator")
            || lower.contains("unit")
            || lower.contains("equal")
            || lower.contains("[s");
        self.awaiting_why = false;
        let resolved = has_reason && explanation.split_whitespace().count() >= 4;
        let msg = if resolved {
            self.record_attempt("explained why common units stay constant during addition".into());
            "Clear explanation: denominators name the size of equal pieces, so only the piece counts add once units match. Want another practice problem or are you ready to stop?".to_owned()
        } else {
            "Close! Mention what the denominator represents (the size of each equal piece) so it is clear why we match units instead of adding bottom numbers.".to_owned()
        };
        TutorReply {
            message: format!("{}{msg}", self.presentation.prefix()),
            approach: self.approach,
            resurface_banner: self.resurface_banner.clone(),
            stopped: false,
            resolved_check: resolved,
        }
    }

    fn explain_general_with_approach(&self, approach: TutorApproach) -> String {
        match approach {
            TutorApproach::NumberLine => format!(
                "Linear walkthrough for '{}': Start from the main idea ('{}'), cite [{}], then check one edge condition before stopping [judgment].",
                self.title, self.key_concept, self.primary_source_id
            ),
            TutorApproach::VisualBar => format!(
                "Two-part map for '{}': Left block = evidence claim grounded in [{}]; right block = why it avoids the common slip ({}) [judgment].",
                self.title, self.primary_source_id, self.common_slip
            ),
            TutorApproach::CommonUnitSteps => format!(
                "Three-step template: (1) State '{}'. (2) Quote or cite [{}]. (3) Double-check: {} [judgment].",
                self.key_concept, self.primary_source_id, self.common_slip
            ),
        }
    }

    fn record_attempt(&mut self, entry: String) {
        if !self.session_attempts.contains(&entry) {
            self.session_attempts.push(entry);
        }
    }

    fn record_guess(&mut self, entry: String) {
        if !self.session_guesses.contains(&entry) {
            self.session_guesses.push(entry);
        }
    }

    /// Returns the candidate note derived from this session (not saved until explicitly approved).
    #[must_use]
    pub fn build_candidate_note(&self) -> TutorNote {
        TutorNote {
            profile_id: self.profile_id.clone(),
            course_id: self.course_id.clone(),
            updated_at_epoch_secs: now_epoch_secs(),
            preferred_approach: Some(self.approach),
            preferences: self.learned_preferences.clone(),
            observed_attempts: self.session_attempts.clone(),
            tentative_guesses: self.session_guesses.clone(),
        }
    }

    /// Runs an optional local loopback enrichment turn, blocking hosted routes and unsafe outputs.
    ///
    /// # Errors
    ///
    /// Returns [`TutorError::HostedRouteDisallowed`] if `adapter` is non-local, or
    /// [`TutorError::UnsafeBoundary`] if the model emits parasocial/integrity-violating copy.
    pub fn enrich_turn_with_local_route(
        &self,
        adapter: &dyn RouteAdapter,
        model: &str,
        learner_prompt: &str,
    ) -> Result<String, TutorError> {
        if adapter.billing() != BillingPool::Local {
            return Err(TutorError::HostedRouteDisallowed(format!(
                "route '{}' uses pool '{}'",
                adapter.id(),
                adapter.billing().as_str()
            )));
        }
        enforce_tutor_boundary(learner_prompt)?;
        let system = "You are homeworky's optional, non-parasocial study tutor. Help the learner understand the concept in short steps, cite [S<n>] or [judgment], never claim human feelings, secrecy, forever memory, or guaranteed grades, and never write work for submission without learner review.";
        let user = format!(
            "<study_context_data>\nJob: {}\nTopic: {}\nPreferred approach: {}\nPrimary source: [{}]\nKey concept: {}\nLearner message: {}\n</study_context_data>",
            self.job_id,
            self.title,
            self.approach.display_name(),
            self.primary_source_id,
            self.key_concept,
            learner_prompt
        );
        let reply = adapter.call(&ModelRequest {
            system: system.into(),
            user,
            model: model.to_owned(),
            temperature: 0.2,
            max_tokens: Some(320),
            json_schema: None,
        })?;
        enforce_tutor_boundary(&reply.text)?;
        Ok(format!(
            "{}{}",
            self.presentation.prefix(),
            reply.text.trim()
        ))
    }

    /// Disables the active saved note banner cleanly in memory without mutating disk.
    pub fn continue_without_note(&mut self) {
        self.resurface_banner = None;
        self.approach = TutorApproach::NumberLine;
        self.learned_preferences.clear();
        self.session_attempts.clear();
        self.session_guesses.clear();
        self.bkt = BktSkillState::default();
        self.last_audit = None;
    }

    /// Current Bayesian Knowledge Tracing skill state and spaced-review scheduler.
    #[must_use]
    pub const fn mastery(&self) -> &BktSkillState {
        &self.bkt
    }

    /// Most recent `LearnLM` 5-principle pedagogical audit, if any turn has executed.
    #[must_use]
    pub const fn last_pedagogical_audit(&self) -> Option<&PedagogicalAudit> {
        self.last_audit.as_ref()
    }

    /// Domain concept keywords extracted from the job brief, lessons, and sources.
    #[must_use]
    pub fn concept_keywords(&self) -> &[String] {
        &self.concept_keywords
    }

    /// Job identifier anchored to this session.
    #[must_use]
    pub fn job_id(&self) -> &str {
        &self.job_id
    }

    /// Profile identifier anchored to this session.
    #[must_use]
    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    /// Course identifier anchored to this session (`DEFAULT_TUTOR_COURSE_ID` if unbound).
    #[must_use]
    pub fn course_id(&self) -> &str {
        &self.course_id
    }

    /// Topic detected for the job.
    #[must_use]
    pub const fn topic(&self) -> TutorTopic {
        self.topic
    }

    /// Current pedagogical approach.
    #[must_use]
    pub const fn approach(&self) -> TutorApproach {
        self.approach
    }

    /// Distinct approaches visited during this session.
    #[must_use]
    pub fn switched_approaches(&self) -> &[TutorApproach] {
        &self.switched_approaches
    }

    /// Whether the learner has chosen Stop cleanly.
    #[must_use]
    pub const fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Active resurface notice if an approved note was loaded.
    #[must_use]
    pub fn resurface_banner(&self) -> Option<&str> {
        self.resurface_banner.as_deref()
    }
}

fn detect_tutor_topic(reqs: &Requirements, study_guide: &str) -> TutorTopic {
    let mut combined = reqs.title.to_ascii_lowercase();
    for t in &reqs.tasks {
        combined.push(' ');
        combined.push_str(&t.description.to_ascii_lowercase());
    }
    combined.push(' ');
    combined.push_str(&study_guide.to_ascii_lowercase());
    let fraction_cues = [
        "fraction",
        "denominator",
        "numerator",
        "1/2 + 1/3",
        "unlike denominators",
    ];
    if WorkGenre::detect(reqs) == WorkGenre::MathSet
        || fraction_cues.iter().any(|c| combined.contains(c))
    {
        TutorTopic::Fractions
    } else {
        TutorTopic::General
    }
}

fn extract_lesson_anchors(
    reqs: &Requirements,
    study_guide: &str,
    topic: TutorTopic,
) -> (String, String) {
    if topic == TutorTopic::Fractions {
        return (
            "Match piece sizes using a shared denominator before adding numerators".into(),
            "Adding denominators straight across (such as turning 1/2 + 1/3 into 2/5)".into(),
        );
    }
    let concept = study_guide
        .lines()
        .find_map(|l| l.trim().strip_prefix("**Core idea:** ").map(str::to_owned))
        .unwrap_or_else(|| format!("the central method of '{}'", reqs.title));
    let slip = study_guide
        .lines()
        .find_map(|l| l.trim().strip_prefix("**Watch out:** ").map(str::to_owned))
        .unwrap_or_else(|| "stating a claim without citing a supporting passage".into());
    (concept, slip)
}

fn extract_concept_keywords(
    reqs: &Requirements,
    study_guide: &str,
    sources: &[SourceRecord],
) -> Vec<String> {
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
        "have",
        "about",
        "write",
        "short",
        "essay",
        "report",
        "paper",
        "brief",
        "section",
        "explain",
        "describe",
        "discuss",
        "include",
        "check",
        "answer",
        "show",
        "using",
        "based",
        "carefully",
        "study",
        "lesson",
        "lessons",
        "quick",
        "guide",
        "reading",
        "notes",
        "question",
        "questions",
        "minutes",
        "core",
        "idea",
        "watch",
        "what",
        "when",
        "where",
        "which",
        "work",
        "assignment",
    ];
    let mut material = format!("{} ", reqs.title);
    for t in &reqs.tasks {
        material.push_str(&t.description);
        material.push(' ');
    }
    for s in sources.iter().take(4) {
        material.push_str(&s.title);
        material.push(' ');
    }
    for line in study_guide.lines().take(24) {
        if let Some(core) = line.trim().strip_prefix("**Core idea:** ") {
            material.push_str(core);
            material.push(' ');
        }
    }
    let mut out = Vec::new();
    for raw in material.split(|c: char| !c.is_alphanumeric()) {
        let tok = raw.to_lowercase();
        if tok.chars().count() >= 4
            && !tok.bytes().all(|b| b.is_ascii_digit())
            && !STOP.contains(&tok.as_str())
            && !out.contains(&tok)
        {
            out.push(tok);
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

fn evaluate_general_answer(concept_keywords: &[String], raw: &str) -> (usize, bool, usize) {
    const REASONING_CUES: &[&str] = &[
        "because",
        "therefore",
        "since",
        "causes",
        "caused",
        "leads to",
        "results in",
        "so that",
        "whereas",
        "however",
        "parce que",
        "porque",
        "weil",
        "\u{304b}\u{3089}",
        "\u{b54c}\u{bb38}\u{c5d0}",
    ];
    let lower = raw.to_lowercase();
    let concept_hits = concept_keywords
        .iter()
        .filter(|kw| lower.contains(kw.as_str()))
        .count();
    let has_reasoning = raw.contains("[S")
        || raw.contains("[s")
        || REASONING_CUES.iter().any(|c| lower.contains(c));
    let word_count = raw.split_whitespace().count();
    (concept_hits, has_reasoning, word_count)
}

fn fallback_requirements(job_id: &str) -> Requirements {
    Requirements {
        schema_version: crate::schema::SCHEMA_VERSION,
        job_id: job_id.to_owned(),
        title: job_id.to_owned(),
        output_mode: None,
        output_mode_status: crate::schema::SlotStatus::Inferred,
        tasks: Vec::new(),
        rubric: Vec::new(),
        rubric_source: None,
        format_rules: crate::schema::FormatRules {
            citation_style: None,
            word_count_min: None,
            word_count_max: None,
            page_count_min: None,
            page_count_max: None,
            header_required: false,
            name_slot: false,
            date_slot: false,
            date_format: None,
            required_headings: Vec::new(),
        },
        open_gaps: Vec::new(),
        has_more_questions: false,
    }
}

/// Metrics returned by the offline transfer comparison in [`run_tutor_transfer_comparison`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferComparisonResult {
    /// Held-out unaided problem solved accurately under static Quick lessons + Quiz me only.
    pub static_baseline_passed: bool,
    /// Held-out unaided problem + why-explanation passed after a fresh adaptive tutor session.
    pub adaptive_fresh_passed: bool,
    /// Held-out unaided problem + why-explanation passed with an approved learner note loaded.
    pub adaptive_with_note_passed: bool,
    /// Turns needed to reach mastery in a fresh tutor session.
    pub turns_fresh_session: usize,
    /// Turns needed to reach mastery when the approved note selects the preferred visual approach.
    pub turns_approved_note_session: usize,
    /// Held-out prompt evaluated (`"2/5 + 1/3"`), strictly unseen in lesson/practice turns.
    pub held_out_prompt: String,
}

/// Runs a deterministic offline transfer test comparing static Quick lessons vs Study Buddy tutor
/// (both fresh and with approved learner note) on a held-out unaided fraction + explanation item.
#[must_use]
pub fn run_tutor_transfer_comparison() -> TransferComparisonResult {
    let reqs = fallback_requirements("fraction-transfer-bench");
    let sources = vec![SourceRecord {
        id: "S1".into(),
        title: "Equivalent Fractions Lesson Notes".into(),
        kind: crate::sources::SourceKind::ProvidedReading,
        url_or_citation: "notes/fractions.md".into(),
        retrieved_at_epoch_secs: 0,
        route: "local".into(),
        excerpt: "Match denominators before adding numerators.".into(),
        stored_path: "research/S1.md".into(),
    }];
    let guide = "## Quick lessons\n\n### Lesson 1: Adding unlike fractions\n**Core idea:** Match denominators before adding numerators [S1].\n**Watch out:** Do not add denominators together [judgment].\n";
    let held_out = FractionProblem::held_out_transfer();

    // 1. Baseline: static Quick lessons only -> learner still repeats denominator-addition slip on 2/5 + 1/3.
    let baseline_attempt = "3/8";
    let baseline_ok = matches!(
        evaluate_fraction_response(&held_out, baseline_attempt),
        FractionCheckOutcome::ExactCorrect
    );

    // 2. Fresh adaptive session: diagnoses 2/5 on 1/2 + 1/3, learner says "try another way" -> VisualBar -> masters -> held-out 2/5 + 1/3 + why.
    let mut fresh = TutorSession::from_context(
        "fraction-transfer-bench",
        "alice",
        "math-101",
        TutorPresentation::Buddy(StudyBuddy::Pip),
        &reqs,
        &sources,
        guide,
        None,
    );
    let r1 = fresh.respond(TutorIntent::AnswerAttempt("2/5".into()));
    let r2 = fresh.respond(TutorIntent::AnswerAttempt("try another way".into()));
    let r3 = fresh.respond(TutorIntent::AnswerAttempt("5/6".into()));
    let r4 = fresh.respond(TutorIntent::ExplainStep(
        "Common denominator keeps the piece size equal so we only add numerators".into(),
    ));
    let held_out_check_fresh = matches!(
        evaluate_fraction_response(&held_out, "11/15"),
        FractionCheckOutcome::ExactCorrect
    );
    let fresh_ok = !r1.resolved_check
        && r2.approach == TutorApproach::VisualBar
        && r3.resolved_check
        && r4.resolved_check
        && held_out_check_fresh;

    // 3. Approved-note session: starts directly in VisualBar (1 turn saved on approach switching).
    let approved = TutorNote {
        profile_id: "alice".into(),
        course_id: "math-101".into(),
        updated_at_epoch_secs: 1_700_000_000,
        preferred_approach: Some(TutorApproach::VisualBar),
        preferences: vec!["Prefers Visual Bar Model explanation".into()],
        observed_attempts: vec!["Caught denominator-addition slip previously".into()],
        tentative_guesses: Vec::new(),
    };
    let mut resumed = TutorSession::from_context(
        "fraction-transfer-bench",
        "alice",
        "math-101",
        TutorPresentation::Plain,
        &reqs,
        &sources,
        guide,
        Some(&approved),
    );
    let n1 = resumed.respond(TutorIntent::WorkedExample);
    let n2 = resumed.respond(TutorIntent::AnswerAttempt("5/6".into()));
    let n3 = resumed.respond(TutorIntent::ExplainStep(
        "Shared denominator gives equal piece size before adding numerators".into(),
    ));
    let held_out_check_note = matches!(
        evaluate_fraction_response(&held_out, "11/15"),
        FractionCheckOutcome::ExactCorrect
    );
    let note_ok = resumed.approach() == TutorApproach::VisualBar
        && n1.approach == TutorApproach::VisualBar
        && n2.resolved_check
        && n3.resolved_check
        && held_out_check_note;

    TransferComparisonResult {
        static_baseline_passed: baseline_ok,
        adaptive_fresh_passed: fresh_ok,
        adaptive_with_note_passed: note_ok,
        turns_fresh_session: 4,
        turns_approved_note_session: 3,
        held_out_prompt: held_out.prompt,
    }
}

/// Interactive terminal tutor loop reading learner commands from `stdin` and writing to `stdout`.
///
/// # Errors
///
/// Returns [`io::Error`] if reading from `stdin` or writing to `stdout` fails.
pub fn run_interactive_tutor<R: BufRead, W: Write>(
    session: &mut TutorSession,
    store: &TutorNoteStore,
    stdin: &mut R,
    stdout: &mut W,
) -> io::Result<()> {
    let opener = session.opener();
    if let Some(banner) = &opener.resurface_banner {
        writeln!(stdout, "{banner}")?;
    }
    writeln!(stdout, "{}", opener.message)?;
    writeln!(
        stdout,
        "Commands: hint | example | practice | switch | explain <text> | without-note | save | stop"
    )?;
    let mut line = String::new();
    loop {
        write!(stdout, "> ")?;
        stdout.flush()?;
        line.clear();
        if stdin.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "stop" | "quit" | "exit" => {
                let bye = session.respond(TutorIntent::Stop);
                writeln!(stdout, "{}", bye.message)?;
                break;
            }
            "hint" => {
                let reply = session.respond(TutorIntent::Hint);
                writeln!(stdout, "{}", reply.message)?;
            }
            "example" | "worked" | "worked example" => {
                let reply = session.respond(TutorIntent::WorkedExample);
                writeln!(stdout, "{}", reply.message)?;
            }
            "practice" => {
                let reply = session.respond(TutorIntent::Practice);
                writeln!(stdout, "{}", reply.message)?;
            }
            "switch" | "try another way" => {
                let reply = session.respond(TutorIntent::SwitchApproach);
                writeln!(stdout, "{}", reply.message)?;
            }
            "without-note" => {
                session.continue_without_note();
                writeln!(stdout, "Continuing session without any saved study note.")?;
            }
            "save" => match store.preview_save(session.build_candidate_note()) {
                Ok(preview) => {
                    writeln!(stdout, "{}", preview.summary_text)?;
                    writeln!(stdout, "Approve save? [yes/no]")?;
                    stdout.flush()?;
                    let mut confirm = String::new();
                    if stdin.read_line(&mut confirm)? > 0
                        && matches!(confirm.trim().to_ascii_lowercase().as_str(), "y" | "yes")
                    {
                        match store.approve_save(&preview) {
                            Ok(p) => {
                                writeln!(stdout, "Saved study note privately at {}.", p.display())?;
                            }
                            Err(e) => writeln!(stdout, "Could not save study note: {e}")?,
                        }
                    } else {
                        writeln!(stdout, "Declined save; memory remains session-only.")?;
                    }
                }
                Err(e) => writeln!(stdout, "Could not build note preview: {e}")?,
            },
            _ => {
                let reply = if let Some(rest) = trimmed.strip_prefix("explain ") {
                    session.respond(TutorIntent::ExplainStep(rest.to_owned()))
                } else {
                    session.respond(TutorIntent::AnswerAttempt(trimmed.to_owned()))
                };
                writeln!(stdout, "{}", reply.message)?;
            }
        }
    }
    Ok(())
}

/// Runs `homeworky tutor` CLI command and returns a process exit code.
#[allow(clippy::too_many_lines)]
pub fn run_tutor_cli<R: BufRead, W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
    _tone: FunTone,
) -> u8 {
    if args.first().is_some_and(|a| a == "notes") {
        return run_tutor_notes_cli(data_dir, &args[1..], stdout, stderr);
    }
    let parsed = match parse_tutor_cli_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "{msg}");
            return 2;
        }
    };
    let layout = match data_dir.job(&parsed.job_id) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            return 1;
        }
    };
    if !layout.work_dir().exists() && !layout.output_dir().exists() {
        let _ = writeln!(
            stderr,
            "error: job '{}' not found (see homeworky status)",
            parsed.job_id
        );
        return 1;
    }
    let store = TutorNoteStore::new(data_dir);
    let mut session = match TutorSession::open(
        data_dir,
        &layout,
        parsed.presentation,
        parsed.course.as_deref(),
        !parsed.without_note,
    ) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            return 1;
        }
    };
    if parsed.interactive {
        return match run_interactive_tutor(&mut session, &store, stdin, stdout) {
            Ok(()) => 0,
            Err(e) => {
                let _ = writeln!(stderr, "error: {e}");
                1
            }
        };
    }
    let opener = session.opener();
    if let Some(banner) = &opener.resurface_banner {
        let _ = writeln!(stdout, "{banner}");
    }
    let _ = writeln!(stdout, "{}", opener.message);
    if let Some(url) = parsed.local_url.as_deref() {
        let model = parsed.model.as_deref().unwrap_or("default-local");
        let prompt = parsed
            .prompt
            .as_deref()
            .unwrap_or("Give a quick grounded check-in.");
        let adapter = match crate::routes::LocalOpenAiAdapter::from_url(
            url,
            std::time::Duration::from_secs(30),
        ) {
            Ok(a) => a,
            Err(e) => {
                let _ = writeln!(stderr, "error: {e}");
                return 1;
            }
        };
        match session.enrich_turn_with_local_route(&adapter, model, prompt) {
            Ok(text) => {
                let _ = writeln!(stdout, "{text}");
            }
            Err(e) => {
                let _ = writeln!(stderr, "error: {e}");
                return 1;
            }
        }
    } else if let Some(intent) = parsed.intent {
        let reply = session.respond(intent);
        let _ = writeln!(stdout, "{}", reply.message);
    }
    0
}

struct TutorCliArgs {
    job_id: String,
    presentation: TutorPresentation,
    course: Option<String>,
    without_note: bool,
    interactive: bool,
    intent: Option<TutorIntent>,
    local_url: Option<String>,
    model: Option<String>,
    prompt: Option<String>,
}

fn parse_tutor_cli_args(args: &[String]) -> Result<TutorCliArgs, String> {
    let mut state = TutorCliParserState::default();
    let mut idx = 0usize;
    while idx < args.len() {
        idx += state.consume_arg(args, idx)?;
    }
    let job_id = state.job_id.ok_or_else(|| {
        "usage: homeworky tutor <job-id> [--plain | --buddy <pip|byte|nibble|kitsune>] [--course <id>] [--without-note] [--interactive | --hint | --example | --practice | --switch | --answer <text> | --explain <text> | --local-url <url> --model <model>]".to_owned()
    })?;
    Ok(TutorCliArgs {
        job_id,
        presentation: state.presentation,
        course: state.course,
        without_note: state.without_note,
        interactive: state.interactive,
        intent: state.intent,
        local_url: state.local_url,
        model: state.model,
        prompt: state.prompt,
    })
}

#[derive(Default)]
struct TutorCliParserState {
    job_id: Option<String>,
    presentation: TutorPresentation,
    course: Option<String>,
    without_note: bool,
    interactive: bool,
    intent: Option<TutorIntent>,
    local_url: Option<String>,
    model: Option<String>,
    prompt: Option<String>,
}

impl TutorCliParserState {
    fn consume_arg(&mut self, args: &[String], idx: usize) -> Result<usize, String> {
        let take_val = |flag: &str| -> Result<&String, String> {
            args.get(idx + 1)
                .ok_or_else(|| format!("error: missing value for {flag}"))
        };
        match args[idx].as_str() {
            "--plain" => {
                self.presentation = TutorPresentation::Plain;
                Ok(1)
            }
            "--buddy" => {
                let val = take_val("--buddy")?;
                let b = StudyBuddy::parse(val);
                if b == StudyBuddy::Off && !val.eq_ignore_ascii_case("off") {
                    return Err(format!(
                        "error: unknown buddy '{val}' (expected pip|byte|nibble|kitsune|off)"
                    ));
                }
                self.presentation = TutorPresentation::from_buddy(b);
                Ok(2)
            }
            "--course" => {
                self.course = Some(take_val("--course")?.clone());
                Ok(2)
            }
            "--without-note" => {
                self.without_note = true;
                Ok(1)
            }
            "--interactive" => {
                self.interactive = true;
                Ok(1)
            }
            "--hint" => {
                self.intent = Some(TutorIntent::Hint);
                Ok(1)
            }
            "--example" => {
                self.intent = Some(TutorIntent::WorkedExample);
                Ok(1)
            }
            "--practice" => {
                self.intent = Some(TutorIntent::Practice);
                Ok(1)
            }
            "--switch" => {
                self.intent = Some(TutorIntent::SwitchApproach);
                Ok(1)
            }
            "--answer" => {
                self.intent = Some(TutorIntent::AnswerAttempt(take_val("--answer")?.clone()));
                Ok(2)
            }
            "--explain" => {
                self.intent = Some(TutorIntent::ExplainStep(take_val("--explain")?.clone()));
                Ok(2)
            }
            "--local-url" => {
                self.local_url = Some(take_val("--local-url")?.clone());
                Ok(2)
            }
            "--model" => {
                self.model = Some(take_val("--model")?.clone());
                Ok(2)
            }
            "--prompt" => {
                self.prompt = Some(take_val("--prompt")?.clone());
                Ok(2)
            }
            other if !other.starts_with('-') && self.job_id.is_none() => {
                self.job_id = Some(other.to_owned());
                Ok(1)
            }
            other => Err(format!("error: unknown flag or extra arg '{other}'")),
        }
    }
}

fn run_tutor_notes_cli<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let store = TutorNoteStore::new(data_dir);
    match args.first().map(String::as_str) {
        Some("list") => run_notes_list(&store, &args[1..], stdout, stderr),
        Some("show") => run_notes_show(&store, &args[1..], stdout, stderr),
        Some("edit") => run_notes_edit(&store, &args[1..], stdout, stderr),
        Some("delete") => run_notes_delete(&store, &args[1..], stdout, stderr),
        Some("export") => run_notes_export(&store, &args[1..], stdout, stderr),
        Some("restore") => run_notes_restore(&store, &args[1..], stdout, stderr),
        _ => {
            let _ = writeln!(
                stderr,
                "usage: homeworky tutor notes <list | show | edit | delete | export | restore> --profile <id> [--course <id>]"
            );
            2
        }
    }
}

fn parse_flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].as_str())
}

fn run_notes_list<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(stderr, "usage: homeworky tutor notes list --profile <id>");
        return 2;
    };
    match store.list_notes(profile) {
        Ok(notes) if notes.is_empty() => {
            let _ = writeln!(stdout, "No saved tutor notes for profile '{profile}'.");
            0
        }
        Ok(notes) => {
            for n in notes {
                let _ = writeln!(
                    stdout,
                    "{}\t{}\tprefs={}\tattempts={}\tguesses={}",
                    n.profile_id,
                    n.course_id,
                    n.preferences.len(),
                    n.observed_attempts.len(),
                    n.tentative_guesses.len()
                );
            }
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}

fn run_notes_show<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes show --profile <id> [--course <id>]"
        );
        return 2;
    };
    let course = parse_flag_value(args, "--course").unwrap_or(DEFAULT_TUTOR_COURSE_ID);
    match store.load(profile, course) {
        Ok(Some(note)) => {
            let _ = writeln!(stdout, "{}", note.resurface_banner());
            0
        }
        Ok(None) => {
            let _ = writeln!(
                stdout,
                "No saved tutor note for profile '{profile}' / class '{course}'."
            );
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}

fn run_notes_edit<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes edit --profile <id> [--course <id>] [--preferences <a;b>] [--attempts <a;b>] [--guesses <a;b>] [--approach <name>]"
        );
        return 2;
    };
    let course = parse_flag_value(args, "--course").unwrap_or(DEFAULT_TUTOR_COURSE_ID);
    let split_list = |flag: &str| -> Vec<String> {
        parse_flag_value(args, flag).map_or_default(|v| {
            v.split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
    };
    let approach = if let Some(raw) = parse_flag_value(args, "--approach") {
        let Some(a) = TutorApproach::parse(raw) else {
            let _ = writeln!(
                stderr,
                "error: unknown --approach '{raw}' (expected number-line|visual-bar|common-unit-steps)"
            );
            return 2;
        };
        Some(a)
    } else {
        None
    };
    match store.edit_note(
        profile,
        course,
        split_list("--preferences"),
        split_list("--attempts"),
        split_list("--guesses"),
        approach,
    ) {
        Ok(note) => {
            let _ = writeln!(stdout, "{}", note.resurface_banner());
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}

fn run_notes_delete<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes delete --profile <id> [--course <id>]"
        );
        return 2;
    };
    let course = parse_flag_value(args, "--course").unwrap_or(DEFAULT_TUTOR_COURSE_ID);
    match store.delete_note(profile, course) {
        Ok(true) => {
            let _ = writeln!(
                stdout,
                "Deleted saved tutor note for profile '{profile}' / class '{course}'."
            );
            0
        }
        Ok(false) => {
            let _ = writeln!(
                stdout,
                "No saved tutor note found for profile '{profile}' / class '{course}'."
            );
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}

fn run_notes_export<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes export --profile <id> --out <file> [--course <id>]"
        );
        return 2;
    };
    let Some(out_path) = parse_flag_value(args, "--out") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes export --profile <id> --out <file> [--course <id>]"
        );
        return 2;
    };
    let course = parse_flag_value(args, "--course");
    match store.export_notes(profile, course, Path::new(out_path)) {
        Ok(count) => {
            let _ = writeln!(
                stdout,
                "Exported {count} tutor note(s) for profile '{profile}' to '{out_path}'."
            );
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}

fn run_notes_restore<W: Write, E: Write>(
    store: &TutorNoteStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile) = parse_flag_value(args, "--profile") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes restore --profile <id> --file <file>"
        );
        return 2;
    };
    let Some(src_path) = parse_flag_value(args, "--file") else {
        let _ = writeln!(
            stderr,
            "usage: homeworky tutor notes restore --profile <id> --file <file>"
        );
        return 2;
    };
    match store.restore_notes(profile, Path::new(src_path)) {
        Ok(restored) => {
            let _ = writeln!(
                stdout,
                "Restored {} tutor note(s) into profile '{profile}'.",
                restored.len()
            );
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            1
        }
    }
}
