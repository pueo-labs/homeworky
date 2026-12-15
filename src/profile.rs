//! Local user profiles, dynamic locale-aware date resolution, and job profile binding.
//!
//! Profiles live under `<data-dir>/profiles/`, never inside a prunable `work/` folder,
//! and are never written in full into `output/`. A profile is not a writing-style corpus;
//! voice matching stays in `retonr`.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{self, JsonError, JsonValue};
use crate::paths::{
    DataDir, JobLayout, PathError, validate_id, write_atomic, write_private_atomic,
};

/// Current profile and profile-bind schema version.
pub const PROFILE_SCHEMA_VERSION: u64 = 1;

/// Grade or education level used to pitch research depth, wording, examples, and QA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EducationLevel {
    /// Primary or secondary school grade (1 through 12).
    Grade(u8),
    /// Undergraduate / college level.
    Undergraduate,
    /// Master's level.
    Masters,
    /// Doctoral / `PhD` level.
    Phd,
    /// Named professional level (for example `"professional:policy"`).
    Professional(String),
}

impl EducationLevel {
    /// Canonical string representation stored in profile JSON.
    #[must_use]
    pub fn as_canonical(&self) -> String {
        match self {
            Self::Grade(n) => format!("grade-{n}"),
            Self::Undergraduate => "undergraduate".into(),
            Self::Masters => "masters".into(),
            Self::Phd => "phd".into(),
            Self::Professional(domain) if domain.is_empty() => "professional".into(),
            Self::Professional(domain) => format!("professional:{domain}"),
        }
    }

    /// Parses an [`EducationLevel`] from canonical or common human forms.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::InvalidLevel`] if the string cannot be parsed into a supported level.
    pub fn parse(raw: &str) -> Result<Self, ProfileError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ProfileError::InvalidLevel(raw.to_owned()));
        }
        let lower = trimmed.to_ascii_lowercase();

        if let Some(rest) = lower
            .strip_prefix("grade-")
            .or_else(|| lower.strip_prefix("grade "))
        {
            if let Ok(n) = rest.trim().parse::<u8>()
                && (1..=12).contains(&n)
            {
                return Ok(Self::Grade(n));
            }
            return Err(ProfileError::InvalidLevel(raw.to_owned()));
        }

        if let Some(grade) = parse_ordinal_grade(&lower) {
            return Ok(Self::Grade(grade));
        }

        match lower.as_str() {
            "undergrad" | "undergraduate" | "college" => Ok(Self::Undergraduate),
            "master" | "masters" | "master's" | "graduate" => Ok(Self::Masters),
            "phd" | "ph.d." | "doctorate" | "doctoral" => Ok(Self::Phd),
            "professional" => Ok(Self::Professional(String::new())),
            _ => {
                if let Some(domain) = lower.strip_prefix("professional:") {
                    let clean = domain.trim();
                    if clean.is_empty() {
                        return Ok(Self::Professional(String::new()));
                    }
                    return Ok(Self::Professional(clean.to_owned()));
                }
                Err(ProfileError::InvalidLevel(raw.to_owned()))
            }
        }
    }

    /// Proposes the next level in sequence without modifying anything.
    ///
    /// Returns `None` for `PhD` or Professional levels where there is no automatic next step.
    #[must_use]
    pub const fn propose_next(&self) -> Option<Self> {
        match self {
            Self::Grade(n) if *n >= 1 && *n < 12 => Some(Self::Grade(*n + 1)),
            Self::Grade(12) => Some(Self::Undergraduate),
            Self::Undergraduate => Some(Self::Masters),
            Self::Masters => Some(Self::Phd),
            Self::Grade(_) | Self::Phd | Self::Professional(_) => None,
        }
    }
}

impl fmt::Display for EducationLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_canonical())
    }
}

fn parse_ordinal_grade(lower: &str) -> Option<u8> {
    let trimmed = lower.trim();
    let without_grade = trimmed
        .strip_suffix(" grade")
        .or_else(|| trimmed.strip_suffix("-grade"))?;
    let numeric = without_grade
        .strip_suffix("st")
        .or_else(|| without_grade.strip_suffix("nd"))
        .or_else(|| without_grade.strip_suffix("rd"))
        .or_else(|| without_grade.strip_suffix("th"))
        .unwrap_or(without_grade);
    match numeric.trim() {
        "first" | "1" => Some(1),
        "second" | "2" => Some(2),
        "third" | "3" => Some(3),
        "fourth" | "4" => Some(4),
        "fifth" | "5" => Some(5),
        "sixth" | "6" => Some(6),
        "seventh" | "7" => Some(7),
        "eighth" | "8" => Some(8),
        "ninth" | "9" => Some(9),
        "tenth" | "10" => Some(10),
        "eleventh" | "11" => Some(11),
        "twelfth" | "12" => Some(12),
        _ => None,
    }
}

/// Maximum characters kept for freeform profile personalization fields (`about_me`,
/// `writing_preferences`).
pub const MAX_PROFILE_NOTE_CHARS: usize = 2_000;

/// A local, private user profile stored under `<data-dir>/profiles/<id>.json`.
///
/// The profile deliberately does not store a calendar date: dates are generated dynamically
/// at output time in the profile's locale (or the assignment's date format), unless a job
/// supplies an explicit date override.
///
/// Optional personalization fields (`about_me`, `style_guide`, `writing_preferences`) help
/// pitch examples, framing, and formatting defaults to the learner without turning homeworky
/// into a voice-cloning style corpus (which remains owned by `retonr`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Validated profile identifier (filename stem).
    pub id: String,
    /// Display name placed in headers, title pages, and form fields.
    pub name: String,
    /// Current grade or education level.
    pub level: EducationLevel,
    /// Primary language code (for example `"en"`, `"es"`, `"fr"`, `"ja"`).
    pub language: String,
    /// Locale tag (for example `"en-US"`, `"fr-FR"`, `"es-MX"`, `"ja-JP"`).
    pub locale: String,
    /// Cultural conventions descriptor (for example `"US"`, `"France"`, `"Mexico"`, `"Japan"`).
    pub culture: String,
    /// Optional course or subject context.
    pub course: Option<String>,
    /// Optional learner bio and context ("a bit about you": background, interests, goals)
    /// used to personalize framing and examples; never copied verbatim into `output/`.
    pub about_me: Option<String>,
    /// Optional default citation or formatting style guide (for example `"APA"`, `"MLA"`,
    /// `"Chicago"`, `"IEEE"`). Explicit assignment rules always take precedence.
    pub style_guide: Option<String>,
    /// Optional concise writing and clarity preferences (for example `"active voice, concise
    /// paragraphs, concrete examples"`). Voice-matching corpora remain in `retonr`.
    pub writing_preferences: Option<String>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "me".into(),
            name: String::new(),
            level: EducationLevel::Grade(10),
            language: "en".into(),
            locale: "en-US".into(),
            culture: "US".into(),
            course: None,
            about_me: None,
            style_guide: None,
            writing_preferences: None,
        }
    }
}

impl Profile {
    /// Serializes this profile to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let opt_str = |s: &Option<String>| match s {
            Some(v) if !v.trim().is_empty() => JsonValue::string(v),
            _ => JsonValue::Null,
        };
        JsonValue::Object(vec![
            (
                "schema_version".into(),
                JsonValue::u64(PROFILE_SCHEMA_VERSION),
            ),
            ("id".into(), JsonValue::string(&self.id)),
            ("name".into(), JsonValue::string(&self.name)),
            ("level".into(), JsonValue::string(self.level.as_canonical())),
            ("language".into(), JsonValue::string(&self.language)),
            ("locale".into(), JsonValue::string(&self.locale)),
            ("culture".into(), JsonValue::string(&self.culture)),
            ("course".into(), opt_str(&self.course)),
            ("about_me".into(), opt_str(&self.about_me)),
            ("style_guide".into(), opt_str(&self.style_guide)),
            (
                "writing_preferences".into(),
                opt_str(&self.writing_preferences),
            ),
        ])
    }

    /// Parses and validates a [`Profile`] from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if JSON is malformed, the version is unsupported, or required
    /// fields are missing.
    pub fn from_json_str(raw: &str) -> Result<Self, ProfileError> {
        let val = json::parse(raw)?;
        let version = val
            .get_u64("schema_version")
            .ok_or(ProfileError::MissingField("schema_version"))?;
        if version != PROFILE_SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedVersion(version));
        }
        let id = req_str(&val, "id")?;
        validate_id(&id)?;
        let name = req_str(&val, "name")?;
        let level_raw = req_str(&val, "level")?;
        let level = EducationLevel::parse(&level_raw)?;
        let language = req_str(&val, "language")?;
        let locale = req_str(&val, "locale")?;
        let culture = req_str(&val, "culture")?;
        let course = opt_profile_str(&val, "course")?;
        let about_me = opt_profile_str(&val, "about_me")?;
        let style_guide = opt_profile_str(&val, "style_guide")?;
        let writing_preferences = opt_profile_str(&val, "writing_preferences")?;
        Ok(Self {
            id,
            name,
            level,
            language,
            locale,
            culture,
            course,
            about_me,
            style_guide,
            writing_preferences,
        })
    }

    /// Formats a civil date dynamically for this profile's locale, honoring an optional
    /// assignment-requested date format when provided.
    #[must_use]
    pub fn format_date(&self, date: CivilDate, assignment_format: Option<&str>) -> String {
        format_civil_date(date, &self.locale, assignment_format)
    }

    /// Creates a [`ProfileBind`] snapshot for a job.
    #[must_use]
    pub fn bind(
        &self,
        date: CivilDate,
        explicit_date: Option<&str>,
        assignment_date_format: Option<&str>,
        course_override: Option<&str>,
        level_override: Option<EducationLevel>,
    ) -> ProfileBind {
        let clean_explicit = explicit_date
            .map(sanitize_header_field)
            .filter(|s| !s.is_empty());
        let (resolved_date, date_source) = match clean_explicit {
            Some(d) => (d, DateSource::Explicit),
            None => (
                self.format_date(date, assignment_date_format),
                DateSource::Dynamic,
            ),
        };
        let course = course_override
            .map(sanitize_header_field)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.course
                    .as_deref()
                    .map(sanitize_header_field)
                    .filter(|s| !s.is_empty())
            });
        let about_me = self
            .about_me
            .as_deref()
            .map(sanitize_profile_note)
            .filter(|s| !s.is_empty());
        let style_guide = self
            .style_guide
            .as_deref()
            .map(sanitize_header_field)
            .filter(|s| !s.is_empty());
        let writing_preferences = self
            .writing_preferences
            .as_deref()
            .map(sanitize_profile_note)
            .filter(|s| !s.is_empty());
        ProfileBind {
            schema_version: PROFILE_SCHEMA_VERSION,
            profile_id: self.id.clone(),
            display_name: sanitize_header_field(&self.name),
            resolved_date,
            date_source,
            level: self.level.clone(),
            level_override,
            language: sanitize_header_field(&self.language),
            locale: sanitize_header_field(&self.locale),
            culture: sanitize_header_field(&self.culture),
            course,
            about_me,
            style_guide,
            writing_preferences,
        }
    }
}

fn opt_profile_str(val: &JsonValue, field: &'static str) -> Result<Option<String>, ProfileError> {
    match val.get(field) {
        Some(JsonValue::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        None | Some(JsonValue::Null | JsonValue::String(_)) => Ok(None),
        Some(_) => Err(ProfileError::InvalidField(field)),
    }
}

/// Sanitizes freeform profile guidance (`about_me`, `writing_preferences`), stripping control
/// characters, collapsing excess whitespace, and enforcing [`MAX_PROFILE_NOTE_CHARS`].
#[must_use]
pub fn sanitize_profile_note(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_PROFILE_NOTE_CHARS)
        .collect()
}

/// Collapses control characters (including newlines, tabs, and ANSI escapes) so single-line
/// profile metadata fields can never inject extra header lines or break TSV output.
#[must_use]
pub fn sanitize_header_field(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a job's bound date was filled dynamically or set explicitly for the assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateSource {
    /// Filled automatically at run/output time from the current date and locale.
    Dynamic,
    /// Explicitly specified for a particular assignment.
    Explicit,
}

impl DateSource {
    /// Canonical lowercase string form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dynamic => "dynamic",
            Self::Explicit => "explicit",
        }
    }

    /// Parses a [`DateSource`] string.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::InvalidField`] on unrecognized values.
    pub fn parse(raw: &str) -> Result<Self, ProfileError> {
        match raw {
            "dynamic" => Ok(Self::Dynamic),
            "explicit" => Ok(Self::Explicit),
            _ => Err(ProfileError::InvalidField("date_source")),
        }
    }
}

/// Record stored in `work/<job-id>/profile-bind.json` tying one profile to one job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileBind {
    /// Schema version.
    pub schema_version: u64,
    /// Bound profile identifier.
    pub profile_id: String,
    /// Display name for headers/forms.
    pub display_name: String,
    /// Date formatted for the deliverable.
    pub resolved_date: String,
    /// Whether `resolved_date` is dynamic or explicit.
    pub date_source: DateSource,
    /// Profile's stored grade or level.
    pub level: EducationLevel,
    /// Optional per-job level override without mutating the stored profile.
    pub level_override: Option<EducationLevel>,
    /// Profile language.
    pub language: String,
    /// Profile locale.
    pub locale: String,
    /// Profile culture.
    pub culture: String,
    /// Optional course/subject context.
    pub course: Option<String>,
    /// Optional learner bio/context for personalized framing (never copied into `output/`).
    pub about_me: Option<String>,
    /// Optional default citation/style guide preference (assignment rubric takes precedence).
    pub style_guide: Option<String>,
    /// Optional concise writing preferences for drafting stages.
    pub writing_preferences: Option<String>,
}

impl ProfileBind {
    /// Effective level used by the job (per-job override if set, otherwise profile level).
    #[must_use]
    pub fn effective_level(&self) -> &EducationLevel {
        self.level_override.as_ref().unwrap_or(&self.level)
    }

    /// Serializes to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let override_val = match &self.level_override {
            Some(lvl) => JsonValue::string(lvl.as_canonical()),
            None => JsonValue::Null,
        };
        let opt_str = |s: &Option<String>| match s {
            Some(v) if !v.trim().is_empty() => JsonValue::string(v),
            _ => JsonValue::Null,
        };
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("profile_id".into(), JsonValue::string(&self.profile_id)),
            ("display_name".into(), JsonValue::string(&self.display_name)),
            (
                "resolved_date".into(),
                JsonValue::string(&self.resolved_date),
            ),
            (
                "date_source".into(),
                JsonValue::string(self.date_source.as_str()),
            ),
            ("level".into(), JsonValue::string(self.level.as_canonical())),
            ("level_override".into(), override_val),
            ("language".into(), JsonValue::string(&self.language)),
            ("locale".into(), JsonValue::string(&self.locale)),
            ("culture".into(), JsonValue::string(&self.culture)),
            ("course".into(), opt_str(&self.course)),
            ("about_me".into(), opt_str(&self.about_me)),
            ("style_guide".into(), opt_str(&self.style_guide)),
            (
                "writing_preferences".into(),
                opt_str(&self.writing_preferences),
            ),
        ])
    }

    /// Parses and validates a [`ProfileBind`] from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if parsing or validation fails.
    pub fn from_json_str(raw: &str) -> Result<Self, ProfileError> {
        let val = json::parse(raw)?;
        let schema_version = val
            .get_u64("schema_version")
            .ok_or(ProfileError::MissingField("schema_version"))?;
        if schema_version != PROFILE_SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedVersion(schema_version));
        }
        let profile_id = req_str(&val, "profile_id")?;
        validate_id(&profile_id)?;
        let display_name = req_str(&val, "display_name")?;
        let resolved_date = req_str(&val, "resolved_date")?;
        let date_source = DateSource::parse(&req_str(&val, "date_source")?)?;
        let level = EducationLevel::parse(&req_str(&val, "level")?)?;
        let level_override = match val.get("level_override") {
            None | Some(JsonValue::Null) => None,
            Some(JsonValue::String(s)) => Some(EducationLevel::parse(s)?),
            Some(_) => return Err(ProfileError::InvalidField("level_override")),
        };
        let language = req_str(&val, "language")?;
        let locale = req_str(&val, "locale")?;
        let culture = req_str(&val, "culture")?;
        let course = opt_profile_str(&val, "course")?;
        let about_me = opt_profile_str(&val, "about_me")?;
        let style_guide = opt_profile_str(&val, "style_guide")?;
        let writing_preferences = opt_profile_str(&val, "writing_preferences")?;
        Ok(Self {
            schema_version,
            profile_id,
            display_name,
            resolved_date,
            date_source,
            level,
            level_override,
            language,
            locale,
            culture,
            course,
            about_me,
            style_guide,
            writing_preferences,
        })
    }

    /// Writes `profile-bind.json` into a job's working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::Io`] on write failure.
    pub fn write_to_job(&self, job: &JobLayout) -> Result<(), ProfileError> {
        write_atomic(
            &job.profile_bind_path(),
            self.to_json().to_pretty_string().as_bytes(),
        )?;
        Ok(())
    }

    /// Reads `profile-bind.json` from a job's working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] on read or validation failure.
    pub fn read_from_job(job: &JobLayout) -> Result<Self, ProfileError> {
        let raw = fs::read_to_string(job.profile_bind_path())?;
        Self::from_json_str(&raw)
    }
}

/// Persistent store for local profiles under `<data-dir>/profiles/`.
#[derive(Clone, Debug)]
pub struct ProfileStore {
    dir: PathBuf,
}

impl ProfileStore {
    /// Creates a store backed by `<data-dir>/profiles/`.
    #[must_use]
    pub fn new(data_dir: &DataDir) -> Self {
        Self {
            dir: data_dir.profiles_dir(),
        }
    }

    /// Returns the directory holding profile files.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns the path for a validated profile identifier.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::Path`] if `id` is invalid.
    pub fn profile_path(&self, id: &str) -> Result<PathBuf, ProfileError> {
        validate_id(id)?;
        Ok(self.dir.join(format!("{id}.json")))
    }

    /// Saves a profile to `<data-dir>/profiles/<id>.json`.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if `profile.id` is invalid or writing fails.
    pub fn save(&self, profile: &Profile) -> Result<PathBuf, ProfileError> {
        let path = self.profile_path(&profile.id)?;
        fs::create_dir_all(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
        }
        write_private_atomic(&path, profile.to_json().to_pretty_string().as_bytes())?;
        Ok(path)
    }

    /// Loads a profile by identifier.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::NotFound`] if the profile does not exist, or another
    /// [`ProfileError`] if reading or parsing fails.
    pub fn load(&self, id: &str) -> Result<Profile, ProfileError> {
        let path = self.profile_path(id)?;
        if !path.exists() {
            return Err(ProfileError::NotFound(id.to_owned()));
        }
        let raw = fs::read_to_string(&path)?;
        Profile::from_json_str(&raw)
    }

    /// Lists all stored profiles in sorted order by identifier.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if reading the directory or any profile file fails.
    pub fn list(&self) -> Result<Vec<Profile>, ProfileError> {
        if !self.dir.exists() {
            return Ok(Vec::new());
        }
        let mut profiles = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                let raw = fs::read_to_string(&path)?;
                profiles.push(Profile::from_json_str(&raw)?);
            }
        }
        profiles.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(profiles)
    }

    /// Proposes the next level for a stored profile. Applies the change only when `confirmed` is `true`.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if the profile does not exist or saving fails.
    pub fn advance(&self, id: &str, confirmed: bool) -> Result<AdvanceProposal, ProfileError> {
        let mut profile = self.load(id)?;
        let current = profile.level.clone();
        let proposed = current.propose_next();
        let applied = if confirmed {
            if let Some(next) = &proposed {
                profile.level = next.clone();
                self.save(&profile)?;
                true
            } else {
                false
            }
        } else {
            false
        };
        Ok(AdvanceProposal {
            profile_id: profile.id,
            current,
            proposed,
            applied,
        })
    }
}

/// Result of `homeworky profile advance`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvanceProposal {
    /// Target profile identifier.
    pub profile_id: String,
    /// Level before the proposal.
    pub current: EducationLevel,
    /// Proposed next level, if one exists.
    pub proposed: Option<EducationLevel>,
    /// Whether the advancement was persisted (`true` only after explicit confirmation).
    pub applied: bool,
}

/// Simple Gregorian calendar date (`year`, `month` 1..=12, `day` 1..=31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDate {
    /// Four-digit year.
    pub year: i32,
    /// Month (1..=12).
    pub month: u8,
    /// Day of month (1..=31).
    pub day: u8,
}

impl CivilDate {
    /// Computes today's UTC civil date from [`SystemTime::now()`].
    #[must_use]
    pub fn today_utc() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::from_unix_secs(secs)
    }

    /// Converts Unix epoch seconds (UTC) into a Gregorian [`CivilDate`].
    #[must_use]
    #[allow(
        clippy::cast_possible_wrap,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn from_unix_secs(secs: u64) -> Self {
        // Howard Hinnant's civil_from_days algorithm (exact for proleptic Gregorian calendar).
        let z = (secs / 86_400) as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097; // [0, 146096]
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
        let mp = (5 * doy + 2) / 153; // [0, 11]
        let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
        let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
        let year = y + i64::from(m <= 2);
        Self {
            year: year as i32,
            month: m as u8,
            day: d as u8,
        }
    }
}

/// Formats a [`CivilDate`] according to an assignment format (if given) or locale conventions.
#[must_use]
pub fn format_civil_date(date: CivilDate, locale: &str, assignment_format: Option<&str>) -> String {
    if let Some(fmt) = assignment_format {
        let norm = fmt.trim();
        match norm {
            "YYYY-MM-DD" | "ISO" | "iso" => {
                return format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
            }
            "MM/DD/YYYY" => {
                return format!("{:02}/{:02}/{:04}", date.month, date.day, date.year);
            }
            "DD/MM/YYYY" => {
                return format!("{:02}/{:02}/{:04}", date.day, date.month, date.year);
            }
            "DD.MM.YYYY" => {
                return format!("{:02}.{:02}.{:04}", date.day, date.month, date.year);
            }
            "D Month YYYY" | "MLA" | "mla" => {
                return format!(
                    "{} {} {:04}",
                    date.day,
                    month_name_en(date.month),
                    date.year
                );
            }
            "Month D, YYYY" => {
                return format!(
                    "{} {}, {:04}",
                    month_name_en(date.month),
                    date.day,
                    date.year
                );
            }
            _ => {}
        }
    }

    let loc = locale.to_ascii_lowercase();
    if loc.starts_with("ja") {
        format!(
            "{:04}\u{5e74}{}\u{6708}{}\u{65e5}",
            date.year, date.month, date.day
        )
    } else if loc.starts_with("fr") {
        format!(
            "{} {} {:04}",
            date.day,
            month_name_fr(date.month),
            date.year
        )
    } else if loc.starts_with("es") {
        format!(
            "{} de {} de {:04}",
            date.day,
            month_name_es(date.month),
            date.year
        )
    } else if loc.starts_with("de") {
        format!(
            "{}. {} {:04}",
            date.day,
            month_name_de(date.month),
            date.year
        )
    } else if loc == "en-gb" || loc == "en-au" || loc == "en-nz" {
        format!(
            "{} {} {:04}",
            date.day,
            month_name_en(date.month),
            date.year
        )
    } else if loc.starts_with("en") {
        format!(
            "{} {}, {:04}",
            month_name_en(date.month),
            date.day,
            date.year
        )
    } else {
        format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
    }
}

fn month_name_en(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    NAMES
        .get(usize::from(month.saturating_sub(1)))
        .copied()
        .unwrap_or("January")
}

fn month_name_fr(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "janvier",
        "f\u{00e9}vrier",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "ao\u{00fb}t",
        "septembre",
        "octobre",
        "novembre",
        "d\u{00e9}cembre",
    ];
    NAMES
        .get(usize::from(month.saturating_sub(1)))
        .copied()
        .unwrap_or("janvier")
}

fn month_name_es(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    NAMES
        .get(usize::from(month.saturating_sub(1)))
        .copied()
        .unwrap_or("enero")
}

fn month_name_de(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "Januar",
        "Februar",
        "M\u{00e4}rz",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ];
    NAMES
        .get(usize::from(month.saturating_sub(1)))
        .copied()
        .unwrap_or("Januar")
}

/// Errors produced by profile parsing, storage, or binding.
#[derive(Debug)]
pub enum ProfileError {
    /// Profile identifier not found on disk.
    NotFound(String),
    /// Invalid education level string.
    InvalidLevel(String),
    /// Required JSON field missing.
    MissingField(&'static str),
    /// Field had an invalid type or value.
    InvalidField(&'static str),
    /// Unsupported schema version.
    UnsupportedVersion(u64),
    /// Invalid identifier or path rule violation.
    Path(PathError),
    /// JSON parse error.
    Json(JsonError),
    /// Filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "profile '{id}' not found"),
            Self::InvalidLevel(raw) => write!(f, "invalid education level '{raw}'"),
            Self::MissingField(field) => write!(f, "missing required profile field '{field}'"),
            Self::InvalidField(field) => write!(f, "invalid profile field '{field}'"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported profile schema version {v}"),
            Self::Path(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<PathError> for ProfileError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<JsonError> for ProfileError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<io::Error> for ProfileError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

fn req_str(val: &JsonValue, field: &'static str) -> Result<String, ProfileError> {
    let Some(s) = val.get_str(field) else {
        return Err(ProfileError::MissingField(field));
    };
    if s.trim().is_empty() {
        return Err(ProfileError::InvalidField(field));
    }
    Ok(s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn parses_and_advances_levels_without_silent_mutation() {
        assert_eq!(
            EducationLevel::parse("10th grade").expect("grade 10"),
            EducationLevel::Grade(10)
        );
        assert_eq!(
            EducationLevel::parse("grade-2").expect("grade 2"),
            EducationLevel::Grade(2)
        );
        assert_eq!(
            EducationLevel::parse("PhD").expect("phd"),
            EducationLevel::Phd
        );
        assert_eq!(
            EducationLevel::Grade(10).propose_next(),
            Some(EducationLevel::Grade(11))
        );
        assert_eq!(
            EducationLevel::Grade(12).propose_next(),
            Some(EducationLevel::Undergraduate)
        );
        assert_eq!(EducationLevel::Phd.propose_next(), None);
        assert!(EducationLevel::parse("grade-99").is_err());
    }

    #[test]
    fn formats_dynamic_dates_by_locale_and_assignment_format() {
        let d = CivilDate {
            year: 2026,
            month: 12,
            day: 7,
        };
        assert_eq!(format_civil_date(d, "en-US", None), "December 7, 2026");
        assert_eq!(format_civil_date(d, "en-GB", None), "7 December 2026");
        assert_eq!(
            format_civil_date(d, "fr-FR", None),
            "7 d\u{00e9}cembre 2026"
        );
        assert_eq!(
            format_civil_date(d, "es-MX", None),
            "7 de diciembre de 2026"
        );
        assert_eq!(format_civil_date(d, "de-DE", None), "7. Dezember 2026");
        assert_eq!(
            format_civil_date(d, "ja-JP", None),
            "2026\u{5e74}12\u{6708}7\u{65e5}"
        );
        assert_eq!(
            format_civil_date(d, "en-US", Some("YYYY-MM-DD")),
            "2026-12-07"
        );
        assert_eq!(
            format_civil_date(d, "en-US", Some("MLA")),
            "7 December 2026"
        );

        // 2026-12-07T00:00:00Z = 1796601600
        assert_eq!(CivilDate::from_unix_secs(1_796_601_600), d);
    }

    #[test]
    fn saves_loads_advances_and_binds_profile() {
        let tmp = env::temp_dir().join(format!("homeworky-profile-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data = DataDir::new(&tmp);
        let store = ProfileStore::new(&data);

        let profile = Profile {
            id: "alex".into(),
            name: "Alex Rivera".into(),
            level: EducationLevel::Grade(10),
            language: "en".into(),
            locale: "en-US".into(),
            culture: "US".into(),
            course: Some("World History".into()),
            about_me: Some("High school debater interested in environmental policy.".into()),
            style_guide: Some("APA".into()),
            writing_preferences: Some("Direct thesis statements, active voice.".into()),
        };
        store.save(&profile).expect("save profile");
        let loaded = store.load("alex").expect("load profile");
        assert_eq!(loaded, profile);

        // Advance without confirmation must NOT change stored profile.
        let proposal = store.advance("alex", false).expect("propose advance");
        assert_eq!(proposal.proposed, Some(EducationLevel::Grade(11)));
        assert!(!proposal.applied);
        assert_eq!(
            store.load("alex").expect("reload").level,
            EducationLevel::Grade(10)
        );

        // Advance WITH confirmation applies.
        let applied = store.advance("alex", true).expect("apply advance");
        assert!(applied.applied);
        assert_eq!(
            store.load("alex").expect("reload").level,
            EducationLevel::Grade(11)
        );

        // Bind to job.
        let job = data.job("essay-1").expect("job layout");
        job.create_work_tree().expect("work tree");
        let bind = loaded.bind(
            CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
            None,
            None,
            None,
            None,
        );
        bind.write_to_job(&job).expect("write bind");
        let read_bind = ProfileBind::read_from_job(&job).expect("read bind");
        assert_eq!(read_bind, bind);
        assert!(!job.output_dir().exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
