//! Data-directory layout, job working folders, and sibling `output/` separation.
//!
//! Working files live under `<data-dir>/work/<job-id>/` and are eligible for retention
//! pruning. Finished deliverables live under `<output-root>/<job-id>/` (defaulting to
//! `<data-dir>/output/<job-id>/`) and are never auto-deleted.

use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Reserved Windows device names rejected as job or profile identifiers on all platforms.
const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Errors related to path validation and directory layout invariants.
#[derive(Debug)]
pub enum PathError {
    /// An identifier failed safety validation.
    InvalidId {
        /// The rejected identifier.
        id: String,
        /// Reason the identifier was rejected.
        reason: &'static str,
    },
    /// The configured `output/` directory is nested inside `work/`, violating the retention boundary.
    OutputInsideWork {
        /// The `work/` root path.
        work_root: PathBuf,
        /// The rejected `output/` root path.
        output_root: PathBuf,
    },
    /// Underlying filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId { id, reason } => write!(f, "invalid identifier '{id}': {reason}"),
            Self::OutputInsideWork {
                work_root,
                output_root,
            } => write!(
                f,
                "output directory '{}' cannot live inside prunable work directory '{}'",
                output_root.display(),
                work_root.display()
            ),
            Self::Io(err) => write!(f, "filesystem error: {err}"),
        }
    }
}

impl std::error::Error for PathError {}

impl From<io::Error> for PathError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Validates a job or profile identifier against path traversal and cross-platform filename rules.
///
/// Allowed characters: ASCII letters, digits, hyphens (`-`), and underscores (`_`).
/// Length: 1 to 64 characters. Cannot start with `-` or `.`, and cannot be a reserved device name.
///
/// # Errors
///
/// Returns [`PathError::InvalidId`] if the identifier violates any safety rule.
pub fn validate_id(id: &str) -> Result<(), PathError> {
    if id.is_empty() {
        return Err(PathError::InvalidId {
            id: id.to_owned(),
            reason: "identifier cannot be empty",
        });
    }
    if id.len() > 64 {
        return Err(PathError::InvalidId {
            id: id.to_owned(),
            reason: "identifier exceeds 64 characters",
        });
    }
    if id.starts_with('-') || id.starts_with('.') {
        return Err(PathError::InvalidId {
            id: id.to_owned(),
            reason: "identifier must start with an ASCII letter, digit, or underscore",
        });
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(PathError::InvalidId {
            id: id.to_owned(),
            reason: "identifier may contain only ASCII letters, digits, '-', and '_'",
        });
    }
    let lower = id.to_ascii_lowercase();
    if RESERVED_NAMES.contains(&lower.as_str()) {
        return Err(PathError::InvalidId {
            id: id.to_owned(),
            reason: "identifier is a reserved filesystem name",
        });
    }
    Ok(())
}

/// Normalizes a path lexically without requiring it to exist on disk.
#[must_use]
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Returns `true` if `candidate` is equal to or lexically nested under `parent`.
#[must_use]
pub fn is_same_or_nested(candidate: &Path, parent: &Path) -> bool {
    let cand = normalize_lexical(candidate);
    let par = normalize_lexical(parent);
    cand == par || cand.starts_with(&par)
}

/// Resolves the default platform data directory for homeworky.
///
/// Checks `HOMEWORKY_DATA_DIR` first, then standard platform user data directories,
/// falling back to `.homeworky` inside the current working directory.
#[must_use]
pub fn default_data_dir() -> PathBuf {
    if let Ok(explicit) = env::var("HOMEWORKY_DATA_DIR")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app_data) = env::var("LOCALAPPDATA")
            && !local_app_data.trim().is_empty()
        {
            return PathBuf::from(local_app_data).join("homeworky");
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("homeworky");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join("homeworky");
        }
        if let Ok(home) = env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("homeworky");
        }
    }

    PathBuf::from(".homeworky")
}

/// Top-level homeworky data directory containing `profiles/`, `work/`, `output/`, and `config.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
    output_root: PathBuf,
}

impl DataDir {
    /// Creates a [`DataDir`] using the default sibling `output/` directory under `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let output_root = root.join("output");
        Self { root, output_root }
    }

    /// Creates a [`DataDir`] with a custom `output/` directory, enforcing that `output/`
    /// is never placed inside the prunable `work/` tree.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::OutputInsideWork`] if `output_root` is equal to or nested under `work/`.
    pub fn with_output_root(
        root: impl Into<PathBuf>,
        output_root: impl Into<PathBuf>,
    ) -> Result<Self, PathError> {
        let root = root.into();
        let output_root = output_root.into();
        let work_root = root.join("work");
        if is_same_or_nested(&output_root, &work_root) {
            return Err(PathError::OutputInsideWork {
                work_root,
                output_root,
            });
        }
        Ok(Self { root, output_root })
    }

    /// Root data directory path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Profiles directory (`<data-dir>/profiles/`), never auto-deleted.
    #[must_use]
    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }

    /// Config file path (`<data-dir>/config.json`), never auto-deleted.
    #[must_use]
    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// Prunable job working root (`<data-dir>/work/`).
    #[must_use]
    pub fn work_root(&self) -> PathBuf {
        self.root.join("work")
    }

    /// Finished output root (`<data-dir>/output/` by default), never auto-deleted.
    #[must_use]
    pub fn output_root(&self) -> &Path {
        &self.output_root
    }

    /// Builds a validated [`JobLayout`] for `job_id`.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::InvalidId`] if `job_id` is invalid, or [`PathError::OutputInsideWork`]
    /// if the output path would overlap `work/`.
    pub fn job(&self, job_id: &str) -> Result<JobLayout, PathError> {
        validate_id(job_id)?;
        let work_dir = self.work_root().join(job_id);
        let output_dir = self.output_root.join(job_id);
        if is_same_or_nested(&output_dir, &self.work_root()) {
            return Err(PathError::OutputInsideWork {
                work_root: self.work_root(),
                output_root: output_dir,
            });
        }
        Ok(JobLayout {
            job_id: job_id.to_owned(),
            work_dir,
            output_dir,
        })
    }

    /// Ensures the base directories (`profiles/`, `work/`, `output/`) exist.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::Io`] if directory creation fails.
    pub fn ensure_base_dirs(&self) -> Result<(), PathError> {
        fs::create_dir_all(self.profiles_dir())?;
        fs::create_dir_all(self.work_root())?;
        fs::create_dir_all(&self.output_root)?;
        Ok(())
    }
}

/// Complete per-job filesystem layout for `work/<job-id>/` and sibling `output/<job-id>/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobLayout {
    job_id: String,
    work_dir: PathBuf,
    output_dir: PathBuf,
}

impl JobLayout {
    /// Returns the validated job identifier.
    #[must_use]
    pub fn job_id(&self) -> &str {
        &self.job_id
    }

    /// Returns `<data-dir>/work/<job-id>/`.
    #[must_use]
    pub fn work_dir(&self) -> &Path {
        &self.work_dir
    }

    /// Returns `<output-root>/<job-id>/`.
    #[must_use]
    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    /// Subdirectory holding unmodified intake sources (`brief/`).
    #[must_use]
    pub fn brief_dir(&self) -> PathBuf {
        self.work_dir.join("brief")
    }

    /// Framing brief Markdown path (`framing-brief.md`).
    #[must_use]
    pub fn framing_brief_path(&self) -> PathBuf {
        self.work_dir.join("framing-brief.md")
    }

    /// Versioned requirements schema path (`requirements.json`).
    #[must_use]
    pub fn requirements_path(&self) -> PathBuf {
        self.work_dir.join("requirements.json")
    }

    /// Bound profile record path (`profile-bind.json`).
    #[must_use]
    pub fn profile_bind_path(&self) -> PathBuf {
        self.work_dir.join("profile-bind.json")
    }

    /// Research documents directory (`research/`).
    #[must_use]
    pub fn research_dir(&self) -> PathBuf {
        self.work_dir.join("research")
    }

    /// Source records JSONL path (`sources.jsonl`).
    #[must_use]
    pub fn sources_path(&self) -> PathBuf {
        self.work_dir.join("sources.jsonl")
    }

    /// Authorized lecture transcripts directory (`transcripts/`).
    #[must_use]
    pub fn transcripts_dir(&self) -> PathBuf {
        self.work_dir.join("transcripts")
    }

    /// Outline document path (`outline.md`).
    #[must_use]
    pub fn outline_path(&self) -> PathBuf {
        self.work_dir.join("outline.md")
    }

    /// Deterministic outline check path (`outline-check.json`).
    #[must_use]
    pub fn outline_check_path(&self) -> PathBuf {
        self.work_dir.join("outline-check.json")
    }

    /// Multi-perspective notes directory (`perspectives/`).
    #[must_use]
    pub fn perspectives_dir(&self) -> PathBuf {
        self.work_dir.join("perspectives")
    }

    /// Section/field draft directory (`draft/`).
    #[must_use]
    pub fn draft_dir(&self) -> PathBuf {
        self.work_dir.join("draft")
    }

    /// Alternate and historical draft versions directory (`versions/`).
    #[must_use]
    pub fn versions_dir(&self) -> PathBuf {
        self.work_dir.join("versions")
    }

    /// Read-through notes and gap items directory (`notes/`).
    #[must_use]
    pub fn notes_dir(&self) -> PathBuf {
        self.work_dir.join("notes")
    }

    /// QA report path (`qa-report.json`).
    #[must_use]
    pub fn qa_report_path(&self) -> PathBuf {
        self.work_dir.join("qa-report.json")
    }

    /// Retune feedback log path (`retune.jsonl`).
    #[must_use]
    pub fn retune_path(&self) -> PathBuf {
        self.work_dir.join("retune.jsonl")
    }

    /// Quota plan path (`plan.json`).
    #[must_use]
    pub fn plan_path(&self) -> PathBuf {
        self.work_dir.join("plan.json")
    }

    /// Observed call usage ledger path (`ledger.jsonl`).
    #[must_use]
    pub fn ledger_path(&self) -> PathBuf {
        self.work_dir.join("ledger.jsonl")
    }

    /// Open questions file shared between CLI and MCP (`questions.json`).
    #[must_use]
    pub fn questions_path(&self) -> PathBuf {
        self.work_dir.join("questions.json")
    }

    /// Run receipt path (`receipt.json`).
    #[must_use]
    pub fn receipt_path(&self) -> PathBuf {
        self.work_dir.join("receipt.json")
    }

    /// Post-voice staging directory (`staging/`).
    #[must_use]
    pub fn staging_dir(&self) -> PathBuf {
        self.work_dir.join("staging")
    }

    /// Job retention metadata path (`meta.json`).
    #[must_use]
    pub fn meta_path(&self) -> PathBuf {
        self.work_dir.join("meta.json")
    }

    /// Study guide path inside `output/<job-id>/` (`study-guide.md`).
    #[must_use]
    pub fn study_guide_path(&self) -> PathBuf {
        self.output_dir.join("study-guide.md")
    }

    /// Operator handoff card inside `output/<job-id>/` (`handoff.md`).
    #[must_use]
    pub fn handoff_path(&self) -> PathBuf {
        self.output_dir.join("handoff.md")
    }

    /// Creates the full documented working-folder directory tree under `work/<job-id>/`.
    ///
    /// Does not create `output/<job-id>/` until output is explicitly initialized, keeping
    /// unfinished runs out of `output/` unless requested.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::Io`] if any directory cannot be created.
    pub fn create_work_tree(&self) -> Result<(), PathError> {
        for dir in [
            self.brief_dir(),
            self.research_dir(),
            self.transcripts_dir(),
            self.perspectives_dir(),
            self.draft_dir(),
            self.versions_dir(),
            self.notes_dir(),
            self.staging_dir(),
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Creates the sibling `output/<job-id>/` directory.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::Io`] if directory creation fails.
    pub fn create_output_dir(&self) -> Result<(), PathError> {
        fs::create_dir_all(&self.output_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_and_unsafe_ids() {
        assert!(validate_id("essay-01").is_ok());
        assert!(validate_id("bio_lab_2026").is_ok());
        assert!(validate_id("_leading_underscore").is_ok());

        assert!(validate_id("").is_err());
        assert!(validate_id("../escape").is_err());
        assert!(validate_id("a/b").is_err());
        assert!(validate_id("a\\b").is_err());
        assert!(validate_id("-leading-hyphen").is_err());
        assert!(validate_id(".hidden").is_err());
        assert!(validate_id("CON").is_err());
        assert!(validate_id("nul").is_err());
        assert!(validate_id(&"a".repeat(65)).is_err());
    }

    #[test]
    fn rejects_output_nested_inside_work() {
        let base = PathBuf::from("/tmp/homeworky-test");
        let nested = base.join("work").join("output");
        let err = DataDir::with_output_root(&base, nested).expect_err("must reject nested output");
        assert!(matches!(err, PathError::OutputInsideWork { .. }));

        let traversal = base.join("work").join("job1").join("..").join("out");
        assert!(DataDir::with_output_root(&base, traversal).is_err());
    }

    #[test]
    fn creates_documented_job_layout_with_sibling_output() {
        let tmp = env::temp_dir().join(format!("homeworky-paths-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data = DataDir::new(&tmp);
        let job = data.job("history-essay-1").expect("valid job id");
        job.create_work_tree().expect("work tree created");
        job.create_output_dir().expect("output dir created");

        assert!(job.brief_dir().is_dir());
        assert!(job.research_dir().is_dir());
        assert!(job.transcripts_dir().is_dir());
        assert!(job.perspectives_dir().is_dir());
        assert!(job.draft_dir().is_dir());
        assert!(job.versions_dir().is_dir());
        assert!(job.notes_dir().is_dir());
        assert!(job.staging_dir().is_dir());
        assert!(job.output_dir().is_dir());
        assert!(!is_same_or_nested(job.output_dir(), &data.work_root()));

        let _ = fs::remove_dir_all(&tmp);
    }
}
