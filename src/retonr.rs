//! Conformance-tested adapter for the sibling `retonr` CLI.
//!
//! Pinned against `retonr` 0.1.0 (`snapshot-2026-10-20.2`, commit `6bc5a7fbfe79`).
//! `homeworky` never duplicates `retonr`'s voice/style/mark logic, never claims
//! detection results, and quotes `retonr`'s own stated limits verbatim in receipts.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::{self, JsonError, JsonValue};
use crate::routes::strip_api_key_env;

/// Pinned `retonr` snapshot verified during Wave 2 conformance testing.
pub const PINNED_RETONR_SNAPSHOT: &str = "snapshot-2026-10-20.2";

/// Verbatim scope and limits quoted from `retonr --help` / README for inclusion in receipts.
pub const RETONR_LIMITS_QUOTE: &str = "Retonr makes small, checked copy edits toward your own style. It adds no watermark, tracking, or attribution. It does not test text against detectors and makes no claim about detection results, authorship, or disclosure duties.";

/// Parsed `retonr -f json version` payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetonrVersion {
    /// Product version string (for example `"0.1.0"`).
    pub product_version: String,
    /// Snapshot tag (for example `"snapshot-2026-10-20.2"`).
    pub snapshot: String,
    /// Git commit SHA.
    pub commit: String,
    /// Whether `retonr` reports local-only execution.
    pub local_only: bool,
}

/// Parsed `retonr -f json inspect <file>` report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetonrInspectReport {
    /// Detected file encoding (for example `"utf8"`).
    pub encoding: String,
    /// File digest reported by `retonr`.
    pub digest: String,
    /// Whether `retonr` requires a derivative decision (`"not_required"`, etc.).
    pub derivative: String,
    /// Provenance notice quoted by `retonr`.
    pub provenance_notice: String,
    /// Statistical watermark notice quoted by `retonr`.
    pub statistical_watermark_notice: String,
}

/// One editorial finding reported by `retonr -f json lint <file>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetonrLintFinding {
    /// Stable rule identifier (for example `"throat_clearing"`).
    pub rule_id: String,
    /// Matched excerpt.
    pub evidence: String,
    /// Human-readable description.
    pub message: String,
}

/// Parsed `retonr -f json lint <file>` report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetonrLintReport {
    /// Status reported by `retonr` (`"clean"` or `"findings_detected"`).
    pub status: String,
    /// Count of findings.
    pub findings_count: u64,
    /// Individual findings.
    pub findings: Vec<RetonrLintFinding>,
}

/// Outcome of `retonr -f json rewrite <source> -o <dest>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetonrRewriteOutcome {
    /// Rewrite succeeded and wrote the accepted draft to `output_path`.
    Accepted {
        /// Destination file written by `retonr`.
        output_path: PathBuf,
    },
    /// `retonr` refused the rewrite (for example exit code 3, `no_qualified_artifact`).
    /// Reported verbatim; stage 9 falls back to the slow path without altering the draft.
    PolicyRefusal {
        /// Exit status returned by `retonr`.
        exit_code: i32,
        /// Machine-readable error code (for example `"policy_refusal"`).
        code: String,
        /// Machine-readable reason (for example `"no_qualified_artifact"`).
        reason: String,
    },
}

impl RetonrRewriteOutcome {
    /// Serializes the rewrite outcome for `receipt.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        match self {
            Self::Accepted { output_path } => JsonValue::Object(vec![
                ("outcome".into(), JsonValue::string("accepted")),
                (
                    "output_path".into(),
                    JsonValue::string(output_path.to_string_lossy().into_owned()),
                ),
                (
                    "retonr_limits".into(),
                    JsonValue::string(RETONR_LIMITS_QUOTE),
                ),
            ]),
            Self::PolicyRefusal {
                exit_code,
                code,
                reason,
            } => JsonValue::Object(vec![
                ("outcome".into(), JsonValue::string("policy_refusal")),
                ("exit_code".into(), JsonValue::i64(i64::from(*exit_code))),
                ("code".into(), JsonValue::string(code)),
                ("reason".into(), JsonValue::string(reason)),
                (
                    "retonr_limits".into(),
                    JsonValue::string(RETONR_LIMITS_QUOTE),
                ),
            ]),
        }
    }
}

/// Wrapper over a `retonr` executable path.
#[derive(Clone, Debug)]
pub struct RetonrAdapter {
    binary: PathBuf,
}

impl RetonrAdapter {
    /// Creates an adapter targeting a specific `retonr` binary path.
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// Returns the path of the wrapped `retonr` binary.
    #[must_use]
    pub fn binary(&self) -> &Path {
        &self.binary
    }

    /// Runs `retonr -f json version`.
    ///
    /// # Errors
    ///
    /// Returns [`RetonrError`] if the binary fails or emits unexpected JSON.
    pub fn version(&self) -> Result<RetonrVersion, RetonrError> {
        let out = Command::new(&self.binary)
            .args(["-f", "json", "version"])
            .output()?;
        if !out.status.success() {
            return Err(RetonrError::UnexpectedExit {
                command: "version",
                code: out.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        parse_version_json(&String::from_utf8_lossy(&out.stdout))
    }

    /// Runs `retonr -f json inspect <source>` without mutating the source file.
    ///
    /// # Errors
    ///
    /// Returns [`RetonrError`] if invocation or JSON parsing fails.
    pub fn inspect(&self, source: &Path) -> Result<RetonrInspectReport, RetonrError> {
        let mut cmd = Command::new(&self.binary);
        strip_api_key_env(&mut cmd);
        let out = cmd
            .args(["-f", "json", "inspect", "--"])
            .arg(source)
            .output()?;
        if !out.status.success() {
            return Err(RetonrError::UnexpectedExit {
                command: "inspect",
                code: out.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        parse_inspect_json(&String::from_utf8_lossy(&out.stdout))
    }

    /// Runs `retonr -f json lint <source>` without mutating the source file.
    ///
    /// # Errors
    ///
    /// Returns [`RetonrError`] if invocation or JSON parsing fails.
    pub fn lint(&self, source: &Path) -> Result<RetonrLintReport, RetonrError> {
        let mut cmd = Command::new(&self.binary);
        strip_api_key_env(&mut cmd);
        let out = cmd
            .args(["-f", "json", "lint", "--"])
            .arg(source)
            .output()?;
        let code = out.status.code().unwrap_or(-1);
        // Exit 0 (ok) or 3 (findings when --fail-on-findings is used) both emit JSON on stdout.
        if code != 0 && code != 3 {
            return Err(RetonrError::UnexpectedExit {
                command: "lint",
                code,
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        parse_lint_json(&String::from_utf8_lossy(&out.stdout))
    }

    /// Runs `retonr -f json rewrite <source> -o <output_path>`.
    ///
    /// A policy refusal (exit code 3, `no_qualified_artifact`) is returned cleanly as
    /// [`RetonrRewriteOutcome::PolicyRefusal`] rather than an error, so Stage 9 records
    /// the refusal verbatim and falls back to the slow path.
    ///
    /// # Errors
    ///
    /// Returns [`RetonrError`] if spawning fails or output JSON is malformed.
    pub fn rewrite(
        &self,
        source: &Path,
        output_path: &Path,
    ) -> Result<RetonrRewriteOutcome, RetonrError> {
        let mut cmd = Command::new(&self.binary);
        strip_api_key_env(&mut cmd);
        let out = cmd
            .args(["-f", "json", "rewrite"])
            .arg("-o")
            .arg(output_path)
            .arg("--")
            .arg(source)
            .output()?;
        let code = out.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&out.stdout);
        parse_rewrite_output(
            code,
            &stdout,
            &String::from_utf8_lossy(&out.stderr),
            output_path,
        )
    }
}

/// Parses `retonr -f json version` output.
///
/// # Errors
///
/// Returns [`RetonrError`] if JSON is malformed or required fields are absent.
pub fn parse_version_json(raw: &str) -> Result<RetonrVersion, RetonrError> {
    let val = json::parse(raw)?;
    let res = val
        .get("result")
        .ok_or(RetonrError::MalformedJson("missing result"))?;
    Ok(RetonrVersion {
        product_version: res
            .get_str("product_version")
            .ok_or(RetonrError::MalformedJson("missing product_version"))?
            .to_owned(),
        snapshot: res.get_str("snapshot").unwrap_or("unknown").to_owned(),
        commit: res.get_str("commit").unwrap_or("unknown").to_owned(),
        local_only: res.get_bool("local_only").unwrap_or(true),
    })
}

/// Parses `retonr -f json inspect` output.
///
/// # Errors
///
/// Returns [`RetonrError`] if JSON is malformed or required fields are absent.
pub fn parse_inspect_json(raw: &str) -> Result<RetonrInspectReport, RetonrError> {
    let val = json::parse(raw)?;
    let res = val
        .get("result")
        .ok_or(RetonrError::MalformedJson("missing result"))?;
    Ok(RetonrInspectReport {
        encoding: res
            .get_str("encoding")
            .ok_or(RetonrError::MalformedJson("missing encoding"))?
            .to_owned(),
        digest: res
            .get_str("digest")
            .ok_or(RetonrError::MalformedJson("missing digest"))?
            .to_owned(),
        derivative: res.get_str("derivative").unwrap_or("unknown").to_owned(),
        provenance_notice: res.get_str("provenance_notice").unwrap_or("").to_owned(),
        statistical_watermark_notice: res
            .get_str("statistical_watermark_notice")
            .unwrap_or("")
            .to_owned(),
    })
}

/// Parses `retonr -f json lint` output.
///
/// # Errors
///
/// Returns [`RetonrError`] if JSON is malformed or required fields are absent.
pub fn parse_lint_json(raw: &str) -> Result<RetonrLintReport, RetonrError> {
    let val = json::parse(raw)?;
    let res = val
        .get("result")
        .ok_or(RetonrError::MalformedJson("missing result"))?;
    let status = res
        .get_str("status")
        .ok_or(RetonrError::MalformedJson("missing lint status"))?
        .to_owned();
    let findings_count = res.get_u64("findings_count").unwrap_or(0);
    let mut findings = Vec::new();
    if let Some(arr) = res.get_array("findings") {
        for item in arr {
            findings.push(RetonrLintFinding {
                rule_id: item.get_str("rule_id").unwrap_or("unknown").to_owned(),
                evidence: item.get_str("evidence").unwrap_or("").to_owned(),
                message: item.get_str("message").unwrap_or("").to_owned(),
            });
        }
    }
    Ok(RetonrLintReport {
        status,
        findings_count,
        findings,
    })
}

/// Parses `retonr -f json rewrite` exit status and JSON envelope.
///
/// # Errors
///
/// Returns [`RetonrError`] if an unexpected exit code or invalid JSON occurs.
pub fn parse_rewrite_output(
    exit_code: i32,
    stdout: &str,
    stderr: &str,
    output_path: &Path,
) -> Result<RetonrRewriteOutcome, RetonrError> {
    let candidate = if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    };
    let parsed = json::parse(candidate);
    if exit_code == 0 {
        let val = parsed?;
        if val.get_str("status") == Some("ok") {
            return Ok(RetonrRewriteOutcome::Accepted {
                output_path: output_path.to_path_buf(),
            });
        }
        return Err(RetonrError::MalformedJson(
            "retonr rewrite exited 0 without status=ok",
        ));
    }

    if let Ok(val) = parsed
        && val.get_str("status") == Some("error")
        && let Some(err_obj) = val.get("error")
    {
        let code = err_obj
            .get_str("code")
            .unwrap_or("policy_refusal")
            .to_owned();
        let reason = err_obj
            .get_str("reason")
            .unwrap_or("unspecified")
            .to_owned();
        if exit_code == 3 || err_obj.get_str("category") == Some("policy") {
            return Ok(RetonrRewriteOutcome::PolicyRefusal {
                exit_code,
                code,
                reason,
            });
        }
    }

    Err(RetonrError::UnexpectedExit {
        command: "rewrite",
        code: exit_code,
        stderr: stderr.to_owned(),
    })
}

/// Errors produced when invoking or parsing `retonr`.
#[derive(Debug)]
pub enum RetonrError {
    /// Subcommand exited with an unexpected non-zero code.
    UnexpectedExit {
        /// Subcommand name.
        command: &'static str,
        /// Process exit code.
        code: i32,
        /// Captured stderr.
        stderr: String,
    },
    /// Output JSON did not match the expected contract.
    MalformedJson(&'static str),
    /// JSON syntax error.
    Json(JsonError),
    /// Process spawn I/O error.
    Io(io::Error),
}

impl fmt::Display for RetonrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedExit {
                command,
                code,
                stderr,
            } => write!(f, "retonr {command} failed with exit code {code}: {stderr}"),
            Self::MalformedJson(msg) => write!(f, "malformed retonr JSON: {msg}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "failed to run retonr: {err}"),
        }
    }
}

impl std::error::Error for RetonrError {}

impl From<JsonError> for RetonrError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<io::Error> for RetonrError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pinned_retonr_json_envelopes() {
        let ver = parse_version_json(
            r#"{"schema_version":1,"command":"version","status":"ok","result":{"product_version":"0.1.0","snapshot":"snapshot-2026-10-20.2","commit":"6bc5a7f","local_only":true}}"#,
        )
        .expect("version");
        assert_eq!(ver.product_version, "0.1.0");
        assert_eq!(ver.snapshot, PINNED_RETONR_SNAPSHOT);
        assert!(ver.local_only);

        let inspect = parse_inspect_json(
            r#"{"schema_version":1,"command":"inspect","status":"ok","result":{"encoding":"utf8","digest":"abc","derivative":"not_required","provenance_notice":"p","statistical_watermark_notice":"w"}}"#,
        )
        .expect("inspect");
        assert_eq!(inspect.encoding, "utf8");
        assert_eq!(inspect.digest, "abc");

        let lint = parse_lint_json(
            r#"{"schema_version":1,"command":"lint","status":"ok","result":{"status":"findings_detected","findings_count":1,"findings":[{"rule_id":"throat_clearing","evidence":"it is important to note","message":"preamble"}]}}"#,
        )
        .expect("lint");
        assert_eq!(lint.findings_count, 1);
        assert_eq!(lint.findings[0].rule_id, "throat_clearing");

        let refusal = parse_rewrite_output(
            3,
            r#"{"schema_version":1,"command":"rewrite","status":"error","error":{"category":"policy","code":"policy_refusal","retryable":false,"reason":"no_qualified_artifact"}}"#,
            "",
            Path::new("out.txt"),
        )
        .expect("refusal");
        assert_eq!(
            refusal,
            RetonrRewriteOutcome::PolicyRefusal {
                exit_code: 3,
                code: "policy_refusal".into(),
                reason: "no_qualified_artifact".into(),
            }
        );
        let receipt_json = refusal.to_json().to_compact_string();
        assert!(receipt_json.contains("no_qualified_artifact"));
        assert!(receipt_json.contains("small, checked copy edits"));
    }
}
