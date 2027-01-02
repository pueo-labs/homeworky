//! Retention metadata, job pinning, and safe dry-run pruning for `work/` folders.
//!
//! Default retention for `work/` is 180 days counted from the job's last write.
//! `output/`, `profiles/`, and `config.json` are never auto-deleted. Prune never
//! follows symlinks out of `work/` and refuses any path that would touch `output/`
//! or `profiles/`.

use std::collections::HashMap;
use std::env;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{self, JsonError, JsonValue};
use crate::paths::{
    DataDir, JobLayout, PathError, default_data_dir, is_same_or_nested, validate_id, write_atomic,
    write_private_atomic,
};

/// Default retention window for job working folders, in days.
pub const DEFAULT_RETENTION_DAYS: u64 = 180;

/// Seconds per day used for retention age arithmetic.
pub const SECS_PER_DAY: u64 = 86_400;

/// Current config and job-metadata schema version.
pub const RETENTION_SCHEMA_VERSION: u64 = 1;

/// Directories and files that are never auto-deleted.
pub const NEVER_AUTO_DELETE: [&str; 3] = ["output", "profiles", "config.json"];

/// Persistent configuration stored at `<data-dir>/config.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Schema version.
    pub schema_version: u64,
    /// Retention window for `work/<job-id>/` folders, in days (default: 180).
    pub retention_days: u64,
    /// Optional custom `output/` directory (must never live inside `work/`).
    pub output_dir: Option<PathBuf>,
    /// Optional configured loopback OpenAI-compatible base URL (for example `http://127.0.0.1:11434`).
    pub local_endpoint: Option<String>,
    /// Explicitly opted-in non-local route identifiers (never stores keys or tokens).
    pub enabled_routes: Vec<String>,
    /// Explicitly selected opted-in metered routes requiring fail-closed strict
    /// TLS 1.3 hybrid post-quantum key exchange (RFC 10024 `X25519MLKEM768`).
    ///
    /// Keeping this list separate from `enabled_routes` ensures requesting strict
    /// TLS never enables a disabled route or grants external/metered permission.
    pub strict_hybrid_tls_routes: Vec<String>,
    /// User-set spend cap per run for metered routes, in US cents.
    pub paid_cap_per_run_cents: Option<u64>,
    /// User-set spend cap per week for metered routes, in US cents.
    pub paid_cap_per_week_cents: Option<u64>,
    /// Optional saved UI theme (`system`, `light`, `dark`, `green`, `amber`).
    pub ui_theme: Option<String>,
    /// Optional saved reading palette (`studio`, `paper-ink`).
    pub ui_palette: Option<String>,
    /// Optional saved Quiz Me fun tone (`plain`, `chill`, `hype`, `unhinged`).
    pub fun_tone: Option<String>,
    /// Optional local Ollama/LM Studio embeddings model identifier (`Issue #30`, off by default).
    pub embedding_model: Option<String>,
    /// Optional animated helper character (`off`, `pip`, `byte`, `nibble`, `kitsune`).
    pub study_buddy: Option<String>,
    /// When `true`, Study Buddy stays static (no animation timer repaints) while keeping state info.
    pub buddy_reduced_motion: bool,
    /// Optional path of the local speech-to-text program (default: `whisper-cli` on `PATH`).
    pub speech_tool: Option<String>,
    /// Optional path of the local speech model file the person chose.
    pub speech_model: Option<String>,
    /// Whether the child view has explained a missing voice or speech tool already.
    pub child_view_explained: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: RETENTION_SCHEMA_VERSION,
            retention_days: DEFAULT_RETENTION_DAYS,
            output_dir: None,
            local_endpoint: None,
            enabled_routes: Vec::new(),
            strict_hybrid_tls_routes: Vec::new(),
            paid_cap_per_run_cents: None,
            paid_cap_per_week_cents: None,
            ui_theme: None,
            ui_palette: None,
            fun_tone: None,
            embedding_model: None,
            study_buddy: None,
            buddy_reduced_motion: false,
            speech_tool: None,
            speech_model: None,
            child_view_explained: false,
        }
    }
}

fn optional_string(value: Option<&str>) -> JsonValue {
    value.map_or(JsonValue::Null, JsonValue::string)
}

fn parse_optional_trimmed_string(
    val: &JsonValue,
    key: &str,
    err: &'static str,
) -> Result<Option<String>, RetentionError> {
    match val.get(key) {
        Some(JsonValue::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        None | Some(JsonValue::Null | JsonValue::String(_)) => Ok(None),
        Some(_) => Err(RetentionError::InvalidMetadata(err)),
    }
}

impl Config {
    /// Serializes this configuration to a [`JsonValue`], explicitly recording the
    /// non-prunable paths alongside `retention_days`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let out_val = match &self.output_dir {
            Some(p) => JsonValue::string(p.to_string_lossy().into_owned()),
            None => JsonValue::Null,
        };
        let ep_val = match &self.local_endpoint {
            Some(ep) => JsonValue::string(ep),
            None => JsonValue::Null,
        };
        let run_cap = self
            .paid_cap_per_run_cents
            .map_or(JsonValue::Null, JsonValue::u64);
        let week_cap = self
            .paid_cap_per_week_cents
            .map_or(JsonValue::Null, JsonValue::u64);
        let ui_theme = self
            .ui_theme
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        let ui_palette = self
            .ui_palette
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        let fun_tone = self
            .fun_tone
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        let embedding_model = self
            .embedding_model
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        let study_buddy = self
            .study_buddy
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("retention_days".into(), JsonValue::u64(self.retention_days)),
            ("output_dir".into(), out_val),
            ("local_endpoint".into(), ep_val),
            (
                "enabled_routes".into(),
                JsonValue::Array(self.enabled_routes.iter().map(JsonValue::string).collect()),
            ),
            (
                "strict_hybrid_tls_routes".into(),
                JsonValue::Array(
                    self.strict_hybrid_tls_routes
                        .iter()
                        .map(JsonValue::string)
                        .collect(),
                ),
            ),
            ("paid_cap_per_run_cents".into(), run_cap),
            ("paid_cap_per_week_cents".into(), week_cap),
            ("ui_theme".into(), ui_theme),
            ("ui_palette".into(), ui_palette),
            ("fun_tone".into(), fun_tone),
            ("embedding_model".into(), embedding_model),
            ("study_buddy".into(), study_buddy),
            (
                "buddy_reduced_motion".into(),
                JsonValue::Bool(self.buddy_reduced_motion),
            ),
            (
                "speech_tool".into(),
                optional_string(self.speech_tool.as_deref()),
            ),
            (
                "speech_model".into(),
                optional_string(self.speech_model.as_deref()),
            ),
            (
                "child_view_explained".into(),
                JsonValue::Bool(self.child_view_explained),
            ),
            (
                "never_auto_delete".into(),
                JsonValue::Array(
                    NEVER_AUTO_DELETE
                        .iter()
                        .map(|s| JsonValue::string(*s))
                        .collect(),
                ),
            ),
        ])
    }

    /// Parses [`Config`] from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError`] on parse failure or unsupported schema version.
    pub fn from_json_str(raw: &str) -> Result<Self, RetentionError> {
        let val = json::parse(raw)?;
        let version = val
            .get_u64("schema_version")
            .ok_or(RetentionError::InvalidMetadata("missing schema_version"))?;
        if version != RETENTION_SCHEMA_VERSION {
            return Err(RetentionError::InvalidMetadata(
                "unsupported config schema_version",
            ));
        }
        let retention_days = match val.get("retention_days") {
            None | Some(JsonValue::Null) => DEFAULT_RETENTION_DAYS,
            Some(_) => val
                .get_u64("retention_days")
                .ok_or(RetentionError::InvalidMetadata("invalid retention_days"))?,
        };
        let output_dir = match val.get("output_dir") {
            Some(JsonValue::String(s)) if !s.trim().is_empty() => Some(PathBuf::from(s)),
            None | Some(JsonValue::Null | JsonValue::String(_)) => None,
            Some(_) => return Err(RetentionError::InvalidMetadata("invalid output_dir")),
        };
        let local_endpoint = match val.get("local_endpoint") {
            Some(JsonValue::String(s)) if !s.trim().is_empty() => Some(s.clone()),
            None | Some(JsonValue::Null | JsonValue::String(_)) => None,
            Some(_) => return Err(RetentionError::InvalidMetadata("invalid local_endpoint")),
        };
        let mut enabled_routes = Vec::new();
        if let Some(arr) = val.get_array("enabled_routes") {
            for item in arr {
                if let Some(s) = item.as_str() {
                    enabled_routes.push(s.to_owned());
                }
            }
        }
        let mut strict_hybrid_tls_routes = Vec::new();
        if let Some(arr) = val.get_array("strict_hybrid_tls_routes") {
            for item in arr {
                if let Some(s) = item.as_str() {
                    strict_hybrid_tls_routes.push(s.to_owned());
                }
            }
        }
        let paid_cap_per_run_cents = match val.get("paid_cap_per_run_cents") {
            None | Some(JsonValue::Null) => None,
            Some(_) => Some(val.get_u64("paid_cap_per_run_cents").ok_or(
                RetentionError::InvalidMetadata("invalid paid_cap_per_run_cents"),
            )?),
        };
        let paid_cap_per_week_cents = match val.get("paid_cap_per_week_cents") {
            None | Some(JsonValue::Null) => None,
            Some(_) => Some(val.get_u64("paid_cap_per_week_cents").ok_or(
                RetentionError::InvalidMetadata("invalid paid_cap_per_week_cents"),
            )?),
        };
        let ui_theme = parse_optional_trimmed_string(&val, "ui_theme", "invalid ui_theme")?;
        let ui_palette = parse_optional_trimmed_string(&val, "ui_palette", "invalid ui_palette")?;
        let fun_tone = parse_optional_trimmed_string(&val, "fun_tone", "invalid fun_tone")?;
        let embedding_model =
            parse_optional_trimmed_string(&val, "embedding_model", "invalid embedding_model")?;
        let study_buddy =
            parse_optional_trimmed_string(&val, "study_buddy", "invalid study_buddy")?;
        let speech_tool =
            parse_optional_trimmed_string(&val, "speech_tool", "invalid speech_tool")?;
        let speech_model =
            parse_optional_trimmed_string(&val, "speech_model", "invalid speech_model")?;
        let buddy_reduced_motion = match val.get("buddy_reduced_motion") {
            Some(JsonValue::Bool(b)) => *b,
            None | Some(JsonValue::Null) => false,
            Some(_) => {
                return Err(RetentionError::InvalidMetadata(
                    "invalid buddy_reduced_motion",
                ));
            }
        };
        Ok(Self {
            schema_version: version,
            retention_days,
            output_dir,
            local_endpoint,
            enabled_routes,
            strict_hybrid_tls_routes,
            paid_cap_per_run_cents,
            paid_cap_per_week_cents,
            ui_theme,
            ui_palette,
            fun_tone,
            embedding_model,
            study_buddy,
            buddy_reduced_motion,
            speech_tool,
            speech_model,
            child_view_explained: matches!(
                val.get("child_view_explained"),
                Some(JsonValue::Bool(true))
            ),
        })
    }

    /// Loads `<data-dir>/config.json`, or returns [`Config::default()`] if absent.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError`] if the file exists but cannot be read or parsed.
    pub fn load_or_default(data_dir: &DataDir) -> Result<Self, RetentionError> {
        let path = data_dir.config_path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        Self::from_json_str(&raw)
    }

    /// Saves `<data-dir>/config.json`.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError::Io`] if writing fails.
    pub fn save(&self, data_dir: &DataDir) -> Result<(), RetentionError> {
        fs::create_dir_all(data_dir.root())?;
        write_private_atomic(
            &data_dir.config_path(),
            self.to_json().to_pretty_string().as_bytes(),
        )?;
        Ok(())
    }
}

/// Resolves the [`DataDir`] from an explicit override or platform default, honoring any
/// custom `output_dir` in `config.json` and enforcing the `output/` outside `work/` guard.
///
/// # Errors
///
/// Returns [`RetentionError`] if `config.json` is invalid or `output_dir` overlaps `work/`.
pub fn resolve_data_dir(explicit: Option<PathBuf>) -> Result<DataDir, RetentionError> {
    let root = explicit.unwrap_or_else(default_data_dir);
    let base = DataDir::new(&root);
    let config = Config::load_or_default(&base)?;
    if let Some(output_dir) = config.output_dir {
        Ok(DataDir::with_output_root(root, output_dir)?)
    } else {
        Ok(base)
    }
}

/// Resolves the local OpenAI-compatible loopback URL in strict precedence order:
/// explicit CLI/caller override -> `HOMEWORKY_LOCAL_URL` -> `config.local_endpoint` ->
/// `http://127.0.0.1:11434`.
#[must_use]
pub fn resolve_local_url(explicit: Option<&str>, config: &Config) -> String {
    if let Some(url) = explicit
        && !url.trim().is_empty()
    {
        return url.trim().to_owned();
    }
    if let Ok(env_url) = env::var("HOMEWORKY_LOCAL_URL")
        && !env_url.trim().is_empty()
    {
        return env_url.trim().to_owned();
    }
    if let Some(cfg_url) = config.local_endpoint.as_deref()
        && !cfg_url.trim().is_empty()
    {
        return cfg_url.trim().to_owned();
    }
    "http://127.0.0.1:11434".into()
}

/// Retention metadata recorded in `work/<job-id>/meta.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobMeta {
    /// Schema version.
    pub schema_version: u64,
    /// Validated job identifier.
    pub job_id: String,
    /// Creation timestamp (Unix epoch seconds).
    pub created_epoch_secs: u64,
    /// Last write timestamp (Unix epoch seconds), used to compute retention age.
    pub last_write_epoch_secs: u64,
    /// Whether this work folder is pinned so prune skips it.
    pub pinned: bool,
    /// Optional per-job retention window override, in days.
    pub retention_days_override: Option<u64>,
}

impl JobMeta {
    /// Creates new metadata for `job_id` stamped with `now_epoch_secs`.
    #[must_use]
    pub fn new(job_id: impl Into<String>, now_epoch_secs: u64) -> Self {
        Self {
            schema_version: RETENTION_SCHEMA_VERSION,
            job_id: job_id.into(),
            created_epoch_secs: now_epoch_secs,
            last_write_epoch_secs: now_epoch_secs,
            pinned: false,
            retention_days_override: None,
        }
    }

    /// Serializes metadata to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let override_val = match self.retention_days_override {
            Some(days) => JsonValue::u64(days),
            None => JsonValue::Null,
        };
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            (
                "created_epoch_secs".into(),
                JsonValue::u64(self.created_epoch_secs),
            ),
            (
                "last_write_epoch_secs".into(),
                JsonValue::u64(self.last_write_epoch_secs),
            ),
            ("pinned".into(), JsonValue::Bool(self.pinned)),
            ("retention_days_override".into(), override_val),
        ])
    }

    /// Parses [`JobMeta`] from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError`] if fields are missing or invalid.
    pub fn from_json_str(raw: &str) -> Result<Self, RetentionError> {
        let val = json::parse(raw)?;
        let version = val
            .get_u64("schema_version")
            .ok_or(RetentionError::InvalidMetadata("missing schema_version"))?;
        if version != RETENTION_SCHEMA_VERSION {
            return Err(RetentionError::InvalidMetadata(
                "unsupported meta schema_version",
            ));
        }
        let job_id = val
            .get_str("job_id")
            .ok_or(RetentionError::InvalidMetadata("missing job_id"))?
            .to_owned();
        validate_id(&job_id)?;
        let created_epoch_secs =
            val.get_u64("created_epoch_secs")
                .ok_or(RetentionError::InvalidMetadata(
                    "missing created_epoch_secs",
                ))?;
        let last_write_epoch_secs =
            val.get_u64("last_write_epoch_secs")
                .ok_or(RetentionError::InvalidMetadata(
                    "missing last_write_epoch_secs",
                ))?;
        let pinned = val
            .get_bool("pinned")
            .ok_or(RetentionError::InvalidMetadata("missing pinned"))?;
        let retention_days_override = match val.get("retention_days_override") {
            None | Some(JsonValue::Null) => None,
            Some(v) => Some(v.as_u64().ok_or(RetentionError::InvalidMetadata(
                "invalid retention_days_override",
            ))?),
        };
        Ok(Self {
            schema_version: version,
            job_id,
            created_epoch_secs,
            last_write_epoch_secs,
            pinned,
            retention_days_override,
        })
    }

    /// Writes `meta.json` into a job's working directory.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError::Io`] on write failure.
    pub fn write_to_job(&self, job: &JobLayout) -> Result<(), RetentionError> {
        write_atomic(
            &job.meta_path(),
            self.to_json().to_pretty_string().as_bytes(),
        )?;
        Ok(())
    }

    /// Reads `meta.json` from a job's working directory.
    ///
    /// # Errors
    ///
    /// Returns [`RetentionError`] on read or parse failure.
    pub fn read_from_job(job: &JobLayout) -> Result<Self, RetentionError> {
        let raw = fs::read_to_string(job.meta_path())?;
        Self::from_json_str(&raw)
    }
}

/// Returns the current Unix timestamp in seconds.
#[must_use]
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

static JOB_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

struct FileLockGuard {
    path: PathBuf,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn with_job_retention_lock<T, F>(
    data_dir: &DataDir,
    job_id: &str,
    f: F,
) -> Result<T, RetentionError>
where
    F: FnOnce() -> Result<T, RetentionError>,
{
    validate_id(job_id)?;
    let locks_dir = data_dir.root().join(".locks");
    fs::create_dir_all(&locks_dir)?;
    let lock_path = locks_dir.join(format!("{job_id}.retention.lock"));
    let key = fs::canonicalize(&locks_dir)
        .unwrap_or(locks_dir)
        .join(format!("{job_id}.retention.lock"));

    let mutex = {
        let map = JOB_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
    };

    let _in_proc = mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut file_guard = None;
    for attempt in 0..40 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(_) => {
                file_guard = Some(FileLockGuard {
                    path: lock_path.clone(),
                });
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && attempt < 39 => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => {
                return Err(RetentionError::Io(io::Error::new(
                    err.kind(),
                    format!("could not acquire retention lock for job '{job_id}': {err}"),
                )));
            }
        }
    }
    let _guard = file_guard.ok_or_else(|| {
        RetentionError::Io(io::Error::new(
            io::ErrorKind::WouldBlock,
            format!("timed out waiting for retention lock for job '{job_id}'"),
        ))
    })?;
    f()
}

/// Pins or unpins a job's working folder so `prune` skips it until unpinned.
///
/// Uses per-job retention coordination so pin updates cannot race with `prune --apply`.
///
/// # Errors
///
/// Returns [`RetentionError`] if the job folder does not exist or metadata cannot be saved.
pub fn set_job_pinned(
    data_dir: &DataDir,
    job_id: &str,
    pinned: bool,
) -> Result<JobMeta, RetentionError> {
    set_job_pinned_at(data_dir, job_id, pinned, now_epoch_secs())
}

/// Pins or unpins a job's working folder at an explicit timestamp `now_secs`.
///
/// # Errors
///
/// Returns [`RetentionError`] if the job folder does not exist, metadata identity does not match,
/// or metadata cannot be saved.
pub fn set_job_pinned_at(
    data_dir: &DataDir,
    job_id: &str,
    pinned: bool,
    now_secs: u64,
) -> Result<JobMeta, RetentionError> {
    let job = data_dir.job(job_id)?;
    with_job_retention_lock(data_dir, job_id, || {
        if !job.work_dir().is_dir() {
            return Err(RetentionError::JobNotFound(job_id.to_owned()));
        }
        let mut meta = if job.meta_path().exists() {
            let existing = JobMeta::read_from_job(&job)?;
            if existing.job_id != job_id {
                return Err(RetentionError::InvalidMetadata(
                    "meta.json job_id does not match job directory",
                ));
            }
            existing
        } else {
            JobMeta::new(job_id, now_secs)
        };
        meta.pinned = pinned;
        meta.last_write_epoch_secs = now_secs;
        meta.write_to_job(&job)?;
        Ok(meta)
    })
}

/// Refreshes a job's `last_write_epoch_secs` under the per-job retention coordination lock.
///
/// # Errors
///
/// Returns [`RetentionError`] if the job folder does not exist, metadata is missing or
/// mismatched, or writing fails.
pub fn refresh_job_meta(
    data_dir: &DataDir,
    job_id: &str,
    now_secs: u64,
) -> Result<JobMeta, RetentionError> {
    let job = data_dir.job(job_id)?;
    with_job_retention_lock(data_dir, job_id, || {
        if !job.work_dir().is_dir() {
            return Err(RetentionError::JobNotFound(job_id.to_owned()));
        }
        let mut meta = JobMeta::read_from_job(&job)?;
        if meta.job_id != job_id {
            return Err(RetentionError::InvalidMetadata(
                "meta.json job_id does not match job directory",
            ));
        }
        meta.last_write_epoch_secs = now_secs;
        meta.write_to_job(&job)?;
        Ok(meta)
    })
}

/// One work folder evaluated during a prune dry run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneEntry {
    /// Job identifier.
    pub job_id: String,
    /// Full path under `work/`.
    pub path: PathBuf,
    /// Computed age in whole days.
    pub age_days: u64,
    /// Effective retention threshold in days.
    pub retention_days: u64,
}

/// One path rejected during prune for safety reasons (for example symlink escape).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneRefusal {
    /// Path that was refused.
    pub path: PathBuf,
    /// Reason the path was refused.
    pub reason: String,
}

/// Result of running a dry-run prune scan over `<data-dir>/work/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneReport {
    /// Effective default retention threshold in days.
    pub retention_days: u64,
    /// Work folders that are older than the retention window and would be pruned.
    pub would_prune: Vec<PruneEntry>,
    /// Work folders skipped because they are pinned.
    pub skipped_pinned: Vec<PruneEntry>,
    /// Work folders still within their retention window.
    pub kept_recent: Vec<PruneEntry>,
    /// Entries refused because they are symlinks or escape `work/` or touch protected dirs.
    pub refused: Vec<PruneRefusal>,
}

/// Validates that `candidate` is a safe child inside `work_root` and cannot touch `output/`
/// or `profiles/` or escape `work/` via symlinks or traversal.
///
/// # Errors
///
/// Returns [`RetentionError::UnsafePath`] if the candidate violates any boundary check.
pub fn validate_prunable_target(
    data_dir: &DataDir,
    candidate: &Path,
) -> Result<PathBuf, RetentionError> {
    let work_root = data_dir.work_root();
    if is_same_or_nested(candidate, data_dir.output_root()) {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "refusing path inside protected output/ directory".into(),
        });
    }
    if is_same_or_nested(candidate, &data_dir.profiles_dir()) {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "refusing path inside protected profiles/ directory".into(),
        });
    }
    if is_same_or_nested(candidate, &data_dir.courses_dir()) {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "refusing path inside protected courses/ directory".into(),
        });
    }
    if !is_same_or_nested(candidate, &work_root) || is_same_or_nested(&work_root, candidate) {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "refusing path outside work/ directory".into(),
        });
    }

    let work_meta = fs::symlink_metadata(&work_root)?;
    if work_meta.file_type().is_symlink() {
        return Err(RetentionError::UnsafePath {
            path: work_root,
            reason: "work/ root itself is a symlink".into(),
        });
    }

    let meta = fs::symlink_metadata(candidate)?;
    if meta.file_type().is_symlink() {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "refusing symlink inside work/ (prune never follows symlinks)".into(),
        });
    }

    let canon_work = fs::canonicalize(&work_root)?;
    let canon_cand = fs::canonicalize(candidate)?;
    if !canon_cand.starts_with(&canon_work) || canon_cand == canon_work {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "canonical path escapes work/ boundary".into(),
        });
    }

    if let Ok(canon_out) = fs::canonicalize(data_dir.output_root())
        && (canon_cand.starts_with(&canon_out) || canon_out.starts_with(&canon_cand))
    {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "canonical path overlaps protected output/ directory".into(),
        });
    }
    if let Ok(canon_prof) = fs::canonicalize(data_dir.profiles_dir())
        && (canon_cand.starts_with(&canon_prof) || canon_prof.starts_with(&canon_cand))
    {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "canonical path overlaps protected profiles/ directory".into(),
        });
    }
    if let Ok(canon_courses) = fs::canonicalize(data_dir.courses_dir())
        && (canon_cand.starts_with(&canon_courses) || canon_courses.starts_with(&canon_cand))
    {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "canonical path overlaps protected courses/ directory".into(),
        });
    }

    // Refuse any nested symlink inside the job folder (including symlinks to sibling jobs).
    if contains_any_symlink(&canon_cand)? {
        return Err(RetentionError::UnsafePath {
            path: candidate.to_path_buf(),
            reason: "nested symlink found inside work/ job directory".into(),
        });
    }

    Ok(canon_cand)
}

fn contains_any_symlink(dir: &Path) -> Result<bool, io::Error> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Ok(true);
        }
        if meta.is_dir() && contains_any_symlink(&path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Scans `<data-dir>/work/` and reports which job folders would be removed without deleting anything.
///
/// `output/`, `profiles/`, and `config.json` are never touched.
///
/// # Errors
///
/// Returns [`RetentionError`] if configuration or directory scanning fails.
pub fn prune_dry_run(
    data_dir: &DataDir,
    now_secs: u64,
    override_days: Option<u64>,
) -> Result<PruneReport, RetentionError> {
    let config = Config::load_or_default(data_dir)?;
    let retention_days = override_days.unwrap_or(config.retention_days);
    let mut report = PruneReport {
        retention_days,
        would_prune: Vec::new(),
        skipped_pinned: Vec::new(),
        kept_recent: Vec::new(),
        refused: Vec::new(),
    };

    let work_root = data_dir.work_root();
    if !work_root.exists() {
        return Ok(report);
    }

    let work_meta = fs::symlink_metadata(&work_root)?;
    if work_meta.file_type().is_symlink() {
        return Err(RetentionError::UnsafePath {
            path: work_root,
            reason: "work/ root itself is a symlink".into(),
        });
    }

    let mut entries: Vec<PathBuf> = fs::read_dir(&work_root)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            report.refused.push(PruneRefusal {
                path,
                reason: "non-UTF-8 directory name".into(),
            });
            continue;
        };

        if let Err(err) = validate_prunable_target(data_dir, &path) {
            report.refused.push(PruneRefusal {
                path,
                reason: err.to_string(),
            });
            continue;
        }

        if validate_id(&name).is_err() {
            report.refused.push(PruneRefusal {
                path,
                reason: format!("invalid job directory name '{name}'"),
            });
            continue;
        }

        let (last_write, pinned, job_retention_days) =
            match read_verified_job_retention_state(&path, &name, retention_days, override_days) {
                Ok(state) => state,
                Err(reason) => {
                    report.refused.push(PruneRefusal { path, reason });
                    continue;
                }
            };

        let age_secs = now_secs.saturating_sub(last_write);
        let age_days = age_secs / SECS_PER_DAY;
        let entry = PruneEntry {
            job_id: name,
            path,
            age_days,
            retention_days: job_retention_days,
        };

        if pinned {
            report.skipped_pinned.push(entry);
        } else if age_secs >= job_retention_days.saturating_mul(SECS_PER_DAY) {
            report.would_prune.push(entry);
        } else {
            report.kept_recent.push(entry);
        }
    }

    Ok(report)
}

/// Result of running `homeworky prune --apply` over `<data-dir>/work/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneApplyReport {
    /// Underlying dry-run scan results.
    pub scan: PruneReport,
    /// Work folders actually deleted (never inside `output/` or `profiles/`).
    pub deleted: Vec<PruneEntry>,
    /// Any deletion attempts refused at apply time or failed due to I/O.
    pub failed: Vec<PruneRefusal>,
}

/// Deletes unpinned `work/<job-id>/` folders older than the configured retention window.
///
/// Safety guarantees:
/// - Acquires the same per-job coordination lock used by pin and refresh operations.
/// - Re-validates every candidate through [`validate_prunable_target`] immediately before removal.
/// - Re-verifies `meta.json` existence, validity, `job_id` identity match, current `pinned` state,
///   and current retention age inside the lock before deleting.
/// - Refuses deletion without valid matching metadata (preserving legacy/unverified directories).
/// - Never follows symlinks and never touches `output/` or `profiles/`.
///
/// # Errors
///
/// Returns [`RetentionError`] if scanning fails.
pub fn prune_apply(
    data_dir: &DataDir,
    now_secs: u64,
    override_days: Option<u64>,
) -> Result<PruneApplyReport, RetentionError> {
    prune_apply_with_hook(data_dir, now_secs, override_days, |_| {})
}

/// Applies retention pruning while invoking `before_delete_hook(job_id)` after the dry-run scan
/// and immediately before acquiring the per-job lock for deletion.
///
/// Used by deterministic interleaving tests to prove that concurrent pin or refresh operations
/// prevent stale scan deletion.
///
/// # Errors
///
/// Returns [`RetentionError`] if scanning fails.
pub fn prune_apply_with_hook<F>(
    data_dir: &DataDir,
    now_secs: u64,
    override_days: Option<u64>,
    mut before_delete_hook: F,
) -> Result<PruneApplyReport, RetentionError>
where
    F: FnMut(&str),
{
    let scan = prune_dry_run(data_dir, now_secs, override_days)?;
    let mut deleted = Vec::new();
    let mut failed = Vec::new();

    for entry in &scan.would_prune {
        before_delete_hook(&entry.job_id);
        let outcome = with_job_retention_lock(data_dir, &entry.job_id, || {
            let safe_path = match validate_prunable_target(data_dir, &entry.path) {
                Ok(p) => p,
                Err(err) => {
                    return Ok(Err(err.to_string()));
                }
            };

            let (last_write, pinned, job_retention_days) = match read_verified_job_retention_state(
                &safe_path,
                &entry.job_id,
                scan.retention_days,
                override_days,
            ) {
                Ok(state) => state,
                Err(reason) => return Ok(Err(reason)),
            };

            if pinned {
                return Ok(Err(format!(
                    "eligibility changed after scan: job '{}' is now pinned",
                    entry.job_id
                )));
            }
            let age_secs = now_secs.saturating_sub(last_write);
            if age_secs < job_retention_days.saturating_mul(SECS_PER_DAY) {
                return Ok(Err(format!(
                    "eligibility changed after scan: job '{}' was refreshed and is no longer expired",
                    entry.job_id
                )));
            }

            match fs::remove_dir_all(&safe_path) {
                Ok(()) => Ok(Ok(())),
                Err(err) => Ok(Err(format!("remove_dir_all failed: {err}"))),
            }
        });

        match outcome {
            Ok(Ok(())) => deleted.push(entry.clone()),
            Ok(Err(reason)) => failed.push(PruneRefusal {
                path: entry.path.clone(),
                reason,
            }),
            Err(err) => failed.push(PruneRefusal {
                path: entry.path.clone(),
                reason: err.to_string(),
            }),
        }
    }

    Ok(PruneApplyReport {
        scan,
        deleted,
        failed,
    })
}

fn read_verified_job_retention_state(
    path: &Path,
    expected_job_id: &str,
    default_days: u64,
    override_days: Option<u64>,
) -> Result<(u64, bool, u64), String> {
    let meta_path = path.join("meta.json");
    let meta_fs = match fs::symlink_metadata(&meta_path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(format!(
                "missing meta.json for '{expected_job_id}' (legacy or unverified directory preserved until adopted or migrated)"
            ));
        }
        Err(err) => return Err(format!("unreadable meta.json: {err}")),
    };
    if meta_fs.file_type().is_symlink() || !meta_fs.is_file() {
        return Err(format!(
            "refusing non-regular or symlink meta.json for '{expected_job_id}'"
        ));
    }
    let raw =
        fs::read_to_string(&meta_path).map_err(|err| format!("unreadable meta.json: {err}"))?;
    let meta = JobMeta::from_json_str(&raw).map_err(|err| format!("invalid meta.json: {err}"))?;
    if meta.job_id != expected_job_id {
        return Err(format!(
            "metadata job_id mismatch: meta.json says '{}' but directory is '{expected_job_id}'",
            meta.job_id
        ));
    }
    Ok((
        meta.last_write_epoch_secs,
        meta.pinned,
        override_days
            .or(meta.retention_days_override)
            .unwrap_or(default_days),
    ))
}

/// Errors produced by retention metadata or prune safety checks.
#[derive(Debug)]
pub enum RetentionError {
    /// Target job folder was not found.
    JobNotFound(String),
    /// Metadata JSON was invalid.
    InvalidMetadata(&'static str),
    /// A path violated the `work/` containment or symlink boundary.
    UnsafePath {
        /// Offending path.
        path: PathBuf,
        /// Explanation.
        reason: String,
    },
    /// Invalid identifier or layout rule.
    Path(PathError),
    /// JSON parse error.
    Json(JsonError),
    /// Filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for RetentionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JobNotFound(id) => write!(f, "job work folder '{id}' not found"),
            Self::InvalidMetadata(msg) => write!(f, "invalid retention metadata: {msg}"),
            Self::UnsafePath { path, reason } => {
                write!(f, "unsafe prune path '{}': {reason}", path.display())
            }
            Self::Path(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for RetentionError {}

impl From<PathError> for RetentionError {
    fn from(value: PathError) -> Self {
        Self::Path(value)
    }
}

impl From<JsonError> for RetentionError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<io::Error> for RetentionError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn dry_run_selects_old_skips_pinned_and_protects_output_and_profiles() {
        let tmp = env::temp_dir().join(format!("homeworky-retention-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data = DataDir::new(&tmp);
        data.ensure_base_dirs().expect("base dirs");

        let now = 200 * SECS_PER_DAY;

        // Old unpinned job (190 days old -> would prune).
        let old_job = data.job("old-job").expect("old job");
        old_job.create_work_tree().expect("old work");
        old_job.create_output_dir().expect("old output");
        fs::write(old_job.output_dir().join("essay.md"), "finished").expect("write output");
        JobMeta::new("old-job", 10 * SECS_PER_DAY)
            .write_to_job(&old_job)
            .expect("write old meta");

        // Old pinned job (190 days old, pinned -> skipped).
        let pinned_job = data.job("pinned-job").expect("pinned job");
        pinned_job.create_work_tree().expect("pinned work");
        let mut pinned_meta = JobMeta::new("pinned-job", 10 * SECS_PER_DAY);
        pinned_meta.pinned = true;
        pinned_meta
            .write_to_job(&pinned_job)
            .expect("write pinned meta");

        // Recent job (5 days old -> kept).
        let recent_job = data.job("recent-job").expect("recent job");
        recent_job.create_work_tree().expect("recent work");
        JobMeta::new("recent-job", 195 * SECS_PER_DAY)
            .write_to_job(&recent_job)
            .expect("write recent meta");

        let report = prune_dry_run(&data, now, None).expect("dry run succeeds");
        assert_eq!(report.retention_days, DEFAULT_RETENTION_DAYS);
        assert_eq!(report.would_prune.len(), 1);
        assert_eq!(report.would_prune[0].job_id, "old-job");
        assert_eq!(report.skipped_pinned.len(), 1);
        assert_eq!(report.skipped_pinned[0].job_id, "pinned-job");
        assert_eq!(report.kept_recent.len(), 1);
        assert_eq!(report.kept_recent[0].job_id, "recent-job");

        // Dry run must NOT delete anything, and output/ must remain untouched.
        assert!(old_job.work_dir().exists());
        assert!(old_job.output_dir().join("essay.md").exists());

        // Refuses paths touching output/, profiles/, or escaping work/.
        assert!(validate_prunable_target(&data, &data.output_root().join("old-job")).is_err());
        assert!(validate_prunable_target(&data, &data.profiles_dir().join("alex.json")).is_err());
        assert!(
            validate_prunable_target(&data, &data.work_root().join("..").join("output")).is_err()
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn config_round_trips_with_default_180_days() {
        let cfg = Config::default();
        assert_eq!(cfg.retention_days, 180);
        let text = cfg.to_json().to_pretty_string();
        assert!(text.contains("never_auto_delete"));
        let decoded = Config::from_json_str(&text).expect("decode config");
        assert_eq!(decoded, cfg);

        let custom = Config {
            strict_hybrid_tls_routes: vec!["openai-api".into()],
            ui_theme: Some("amber".into()),
            ui_palette: Some("paper-ink".into()),
            fun_tone: Some("hype".into()),
            embedding_model: Some("nomic-embed-text".into()),
            ..Config::default()
        };
        let encoded = custom.to_json().to_pretty_string();
        let back = Config::from_json_str(&encoded).expect("decode custom");
        assert_eq!(back.strict_hybrid_tls_routes, vec!["openai-api"]);
        assert_eq!(back.ui_theme.as_deref(), Some("amber"));
        assert_eq!(back.ui_palette.as_deref(), Some("paper-ink"));
        assert_eq!(back.fun_tone.as_deref(), Some("hype"));
        assert_eq!(back.embedding_model.as_deref(), Some("nomic-embed-text"));

        // Older config.json files without newer optional fields decode cleanly.
        let legacy = r#"{"schema_version":1,"retention_days":180,"enabled_routes":[]}"#;
        let dec_legacy = Config::from_json_str(legacy).expect("decode legacy");
        assert_eq!(dec_legacy.strict_hybrid_tls_routes, Vec::<String>::new());
        assert_eq!(dec_legacy.ui_theme, None);
        assert_eq!(dec_legacy.ui_palette, None);
        assert_eq!(dec_legacy.fun_tone, None);
        assert_eq!(dec_legacy.embedding_model, None);
    }
}
