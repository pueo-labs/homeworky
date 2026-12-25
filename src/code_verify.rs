//! Opt-in sandboxed local code verification harness (`Issue #31`, zero external dependencies).
//!
//! Security and privacy invariants:
//! - Opt-in only: code is NEVER executed unless `allow_execution` is explicitly `true`
//!   (`--allow-exec`). Without opt-in, returns [`CodeVerifyStatus::OptInRequired`].
//! - Static safety pre-scan: non-comment lines containing network, subprocess-spawn, or
//!   destructive filesystem patterns are blocked BEFORE any interpreter or compiler is invoked
//!   ([`CodeVerifyStatus::BlockedByStaticScan`]).
//! - Environment scrubbing & isolated scratch dir: execution uses `env_clear()` with only minimal
//!   OS runtime variables, points `HOME`/`TMP`/`TEMP`/`TMPDIR`/`USERPROFILE` to an RAII-cleaned
//!   ephemeral temp folder, sets `PYTHONNOUSERSITE=1` / `PYTHONSAFEPATH=1` / unreachable loopback
//!   proxy variables, and kills runaway processes on wall-clock timeout.

use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::json::JsonValue;
use crate::routes::{find_in_path, strip_api_key_env};

/// Maximum input source file size accepted for verification (256 KiB).
pub const MAX_CODE_FILE_BYTES: u64 = 256 * 1024;

/// Default wall-clock execution timeout in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 5;

/// Hard maximum wall-clock execution timeout in seconds.
pub const MAX_TIMEOUT_SECS: u64 = 30;

/// Maximum captured stdout/stderr bytes per stream before truncation (64 KiB).
pub const MAX_CAPTURE_BYTES: usize = 64 * 1024;

/// Maximum excerpt characters stored in [`CodeVerifyReport`].
const MAX_EXCERPT_CHARS: usize = 2_000;

static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(1);

/// Supported local verification runtimes discovered on the user's `PATH`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLanguage {
    /// Python script (`python3` or `python`).
    Python,
    /// Node.js JavaScript module/script (`node`).
    Node,
    /// Single-file Rust program compiled locally with `rustc`.
    Rust,
}

impl CodeLanguage {
    /// Parses a language selector (`python`, `py`, `node`, `js`, `rust`, `rs`).
    #[must_use]
    pub fn from_str_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "python" | "py" | "python3" => Some(Self::Python),
            "node" | "js" | "javascript" | "mjs" => Some(Self::Node),
            "rust" | "rs" => Some(Self::Rust),
            _ => None,
        }
    }

    /// Infers language from a filename extension (`py`, `js`, `mjs`, `rs`).
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "py" => Some(Self::Python),
            "js" | "mjs" => Some(Self::Node),
            "rs" => Some(Self::Rust),
            _ => None,
        }
    }

    /// Canonical lowercase language identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::Node => "node",
            Self::Rust => "rust",
        }
    }

    const fn file_name(self) -> &'static str {
        match self {
            Self::Python => "snippet.py",
            Self::Node => "snippet.js",
            Self::Rust => "snippet.rs",
        }
    }
}

/// Terminal outcome of verifying one local code snippet or file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeVerifyStatus {
    /// Executed within the timeout budget and exited with status `0`.
    Passed,
    /// Compilation or execution exited with non-zero status.
    Failed,
    /// Execution exceeded the wall-clock timeout and was terminated.
    TimedOut,
    /// Blocked before execution because static scanning found unsafe APIs.
    BlockedByStaticScan,
    /// Execution was not opted in (`allow_execution == false`).
    OptInRequired,
    /// Required local runtime (`python3`/`python`, `node`, or `rustc`) was not found on `PATH`.
    InterpreterUnavailable,
}

impl CodeVerifyStatus {
    /// Canonical lowercase status string for JSON receipts and CLI output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::BlockedByStaticScan => "blocked_by_static_scan",
            Self::OptInRequired => "opt_in_required",
            Self::InterpreterUnavailable => "interpreter_unavailable",
        }
    }

    /// Returns `true` strictly when execution completed cleanly with exit code `0`.
    #[must_use]
    pub const fn passed(self) -> bool {
        matches!(self, Self::Passed)
    }
}

impl fmt::Display for CodeVerifyStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One extracted fenced code block from a Markdown draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FencedCodeBlock {
    /// Fence language tag (trimmed lowercase; empty when untagged).
    pub language: String,
    /// Source body inside the fence.
    pub code: String,
    /// 1-based line number in the Markdown document where the block body starts.
    pub start_line: usize,
}

/// Extracts fenced code blocks (` ``` ` or `~~~`) from a Markdown draft in document order.
#[must_use]
pub fn extract_fenced_code_blocks(markdown: &str) -> Vec<FencedCodeBlock> {
    let mut blocks = Vec::new();
    let mut active_fence: Option<char> = None;
    let mut lang = String::new();
    let mut body = String::new();
    let mut body_start = 1usize;

    for (idx, line) in markdown.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim_start();
        if let Some(fence_ch) = active_fence {
            let marker = if fence_ch == '`' { "```" } else { "~~~" };
            if trimmed.starts_with(marker) && trimmed.trim_end() == marker {
                blocks.push(FencedCodeBlock {
                    language: std::mem::take(&mut lang),
                    code: std::mem::take(&mut body),
                    start_line: body_start,
                });
                active_fence = None;
            } else {
                if !body.is_empty() {
                    body.push('\n');
                }
                body.push_str(line);
            }
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("```")
            .map(|r| ('`', r))
            .or_else(|| trimmed.strip_prefix("~~~").map(|r| ('~', r)))
        {
            let (ch, info) = rest;
            active_fence = Some(ch);
            lang = info
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            body.clear();
            body_start = line_no + 1;
        }
    }
    blocks
}

fn strip_python_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut in_comment = false;

    for ch in source.chars() {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
                out.push('\n');
            }
            continue;
        }
        if let Some(q) = quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q || ch == '\n' {
                quote = None;
            }
            continue;
        }
        if ch == '#' {
            in_comment = true;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
        }
        out.push(ch);
    }
    out
}

fn strip_c_style_comments(source: &str, track_single_quotes: bool) -> String {
    #[derive(Clone, Copy)]
    enum State {
        Code,
        LineComment,
        BlockComment,
        Str(char),
    }

    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    let mut state = State::Code;

    while let Some(ch) = chars.next() {
        match state {
            State::LineComment => {
                if ch == '\n' {
                    out.push('\n');
                    state = State::Code;
                }
            }
            State::BlockComment => {
                if ch == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    out.push(' ');
                    state = State::Code;
                } else if ch == '\n' {
                    out.push('\n');
                }
            }
            State::Str(q) => {
                out.push(ch);
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                } else if ch == q {
                    state = State::Code;
                }
            }
            State::Code => {
                if ch == '/' && chars.peek() == Some(&'/') {
                    chars.next();
                    state = State::LineComment;
                } else if ch == '/' && chars.peek() == Some(&'*') {
                    chars.next();
                    state = State::BlockComment;
                } else if ch == '"' || (track_single_quotes && (ch == '\'' || ch == '`')) {
                    out.push(ch);
                    state = State::Str(ch);
                } else {
                    out.push(ch);
                }
            }
        }
    }
    out
}

const COMMON_FORBIDDEN_TOKENS: &[&str] = &["rm -rf", "http://", "https://", "fetch("];

const PYTHON_FORBIDDEN_TOKENS: &[&str] = &[
    "import socket",
    "from socket",
    "socket.",
    "import urllib",
    "from urllib",
    "import requests",
    "from requests",
    "import http.client",
    "from http",
    "import httpx",
    "import aiohttp",
    "import subprocess",
    "from subprocess",
    "subprocess.",
    "os.system",
    "os.popen",
    "os.remove",
    "os.unlink",
    "os.rmdir",
    "shutil.rmtree",
    "pathlib.path",
    "__import__(",
    "import importlib",
    "from importlib",
    "importlib.",
    "import ctypes",
    "from ctypes",
    "ctypes.",
    "exec(",
    "eval(",
    "compile(",
    "open(",
];
const NODE_FORBIDDEN_TOKENS: &[&str] = &[
    "child_process",
    "node:child_process",
    "node:fs",
    "node:http",
    "node:https",
    "node:net",
    "http.request",
    "https.request",
    "net.connect",
    "net.createconnection",
    "require('http')",
    "require(\"http\")",
    "require('https')",
    "require(\"https\")",
    "require('fs')",
    "require(\"fs\")",
    "from 'fs'",
    "from \"fs\"",
    "eval(",
    "new function(",
    "process.env",
    "deno.",
];
const RUST_FORBIDDEN_TOKENS: &[&str] = &[
    "std::net",
    "tcpstream",
    "tcplistener",
    "udpsocket",
    "std::process::command",
    "process::command",
    "fs::remove_dir_all",
    "std::fs",
    "include_str!",
    "include_bytes!",
    "option_env!",
    "env!(",
];

/// Scans comment-stripped source lines for disallowed network, subprocess, dynamic code
/// loading, and destructive filesystem tokens before opt-in execution.
#[must_use]
pub fn scan_code_safety(lang: CodeLanguage, source: &str) -> Vec<String> {
    let lang_tokens = match lang {
        CodeLanguage::Python => PYTHON_FORBIDDEN_TOKENS,
        CodeLanguage::Node => NODE_FORBIDDEN_TOKENS,
        CodeLanguage::Rust => RUST_FORBIDDEN_TOKENS,
    };

    let stripped = match lang {
        CodeLanguage::Python => strip_python_comments(source),
        CodeLanguage::Node => strip_c_style_comments(source, true),
        CodeLanguage::Rust => strip_c_style_comments(source, false),
    };

    let mut warnings = Vec::new();
    for (idx, line) in stripped.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let compact = compact_operator_whitespace(&lower);
        if lang == CodeLanguage::Rust && contains_standalone_keyword(&lower, "unsafe") {
            warnings.push(format!("line {}: blocked unsafe token 'unsafe'", idx + 1));
            continue;
        }
        for pat in COMMON_FORBIDDEN_TOKENS.iter().chain(lang_tokens.iter()) {
            if lower.contains(pat) || compact.contains(pat) {
                warnings.push(format!("line {}: blocked unsafe token '{pat}'", idx + 1));
                break;
            }
        }
    }
    warnings
}

fn compact_operator_whitespace(lower: &str) -> String {
    let single_ws = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = single_ws.chars().collect();
    let mut out = String::with_capacity(chars.len());
    let is_tight_op = |c: char| matches!(c, ':' | '!' | '(' | ')' | '.');
    for (i, &ch) in chars.iter().enumerate() {
        if ch == ' ' {
            let prev_op = i > 0 && is_tight_op(chars[i - 1]);
            let next_op = i + 1 < chars.len() && is_tight_op(chars[i + 1]);
            if prev_op || next_op {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn contains_standalone_keyword(lower: &str, keyword: &str) -> bool {
    let bytes = lower.as_bytes();
    let kw = keyword.as_bytes();
    let mut offset = 0usize;
    while let Some(pos) = lower[offset..].find(keyword) {
        let start = offset + pos;
        let end = start + kw.len();
        let left_ok =
            start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let right_ok =
            end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

/// Parameters controlling one opt-in local code verification request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeVerifyRequest {
    /// Target runtime language.
    pub language: CodeLanguage,
    /// UTF-8 snippet source text.
    pub source: String,
    /// Must be `true` (`--allow-exec`) to spawn an interpreter or compiled binary.
    pub allow_execution: bool,
    /// Wall-clock timeout budget in seconds (clamped to `1..=MAX_TIMEOUT_SECS`).
    pub timeout_secs: u64,
}

/// Structured audit report emitted by [`verify_code_source`] or [`verify_code_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeVerifyReport {
    /// Language evaluated.
    pub language: CodeLanguage,
    /// Terminal verification outcome.
    pub status: CodeVerifyStatus,
    /// Process exit code when terminated normally.
    pub exit_code: Option<i32>,
    /// Wall-clock duration across compile (if Rust) and execution in milliseconds.
    pub elapsed_ms: u64,
    /// Bounded stdout excerpt.
    pub stdout_excerpt: String,
    /// Bounded stderr excerpt.
    pub stderr_excerpt: String,
    /// Static safety findings blocking execution, if any.
    pub static_warnings: Vec<String>,
}

impl CodeVerifyReport {
    /// Serializes the verification outcome to structured JSON for CLI `--json` or logs.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let code_val = self
            .exit_code
            .map_or(JsonValue::Null, |c| JsonValue::i64(i64::from(c)));
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("language".into(), JsonValue::string(self.language.as_str())),
            ("status".into(), JsonValue::string(self.status.as_str())),
            ("passed".into(), JsonValue::Bool(self.status.passed())),
            ("exit_code".into(), code_val),
            ("elapsed_ms".into(), JsonValue::u64(self.elapsed_ms)),
            (
                "stdout_excerpt".into(),
                JsonValue::string(&self.stdout_excerpt),
            ),
            (
                "stderr_excerpt".into(),
                JsonValue::string(&self.stderr_excerpt),
            ),
            (
                "static_warnings".into(),
                JsonValue::Array(self.static_warnings.iter().map(JsonValue::string).collect()),
            ),
        ])
    }

    /// Formats a concise one-line human summary for terminal output.
    #[must_use]
    pub fn one_line_summary(&self) -> String {
        let exit_str = self
            .exit_code
            .map_or_else(|| "none".to_owned(), |c| c.to_string());
        format!(
            "code_check[{}]: status={} exit={} elapsed={}ms warnings={}",
            self.language.as_str(),
            self.status.as_str(),
            exit_str,
            self.elapsed_ms,
            self.static_warnings.len()
        )
    }
}

struct ScratchDirGuard {
    path: PathBuf,
}

impl ScratchDirGuard {
    fn create() -> Result<Self, String> {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("homeworky-codecheck-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir)
            .map_err(|err| format!("failed to create scratch directory: {err}"))?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Verifies a code snippet deterministically using static safety scanning first and optional,
/// scrubbed-env, timeout-bounded local execution only when `req.allow_execution` is `true`.
#[must_use]
pub fn verify_code_source(req: &CodeVerifyRequest) -> CodeVerifyReport {
    let warnings = scan_code_safety(req.language, &req.source);
    if !warnings.is_empty() {
        return CodeVerifyReport {
            language: req.language,
            status: CodeVerifyStatus::BlockedByStaticScan,
            exit_code: None,
            elapsed_ms: 0,
            stdout_excerpt: String::new(),
            stderr_excerpt: warnings.join("; "),
            static_warnings: warnings,
        };
    }

    if !req.allow_execution {
        return CodeVerifyReport {
            language: req.language,
            status: CodeVerifyStatus::OptInRequired,
            exit_code: None,
            elapsed_ms: 0,
            stdout_excerpt: String::new(),
            stderr_excerpt: "execution disabled (pass --allow-exec to run locally)".into(),
            static_warnings: Vec::new(),
        };
    }

    let Some(runtime_bin) = detect_runtime(req.language) else {
        return CodeVerifyReport {
            language: req.language,
            status: CodeVerifyStatus::InterpreterUnavailable,
            exit_code: None,
            elapsed_ms: 0,
            stdout_excerpt: String::new(),
            stderr_excerpt: format!("local {} runtime not found on PATH", req.language.as_str()),
            static_warnings: Vec::new(),
        };
    };

    let scratch = match ScratchDirGuard::create() {
        Ok(g) => g,
        Err(msg) => {
            return CodeVerifyReport {
                language: req.language,
                status: CodeVerifyStatus::Failed,
                exit_code: None,
                elapsed_ms: 0,
                stdout_excerpt: String::new(),
                stderr_excerpt: msg,
                static_warnings: Vec::new(),
            };
        }
    };

    let src_path = scratch.path().join(req.language.file_name());
    if let Err(err) = fs::write(&src_path, req.source.as_bytes()) {
        return CodeVerifyReport {
            language: req.language,
            status: CodeVerifyStatus::Failed,
            exit_code: None,
            elapsed_ms: 0,
            stdout_excerpt: String::new(),
            stderr_excerpt: format!("failed to write snippet file: {err}"),
            static_warnings: Vec::new(),
        };
    }

    let timeout = Duration::from_secs(req.timeout_secs.clamp(1, MAX_TIMEOUT_SECS));
    execute_in_scratch(
        req.language,
        &runtime_bin,
        &src_path,
        scratch.path(),
        timeout,
    )
}

/// Validates and verifies a local code file (rejecting symlinks, non-regular files, and files
/// larger than `MAX_CODE_FILE_BYTES`).
///
/// # Errors
///
/// Returns an error string when metadata cannot be read, the path is a symlink or directory, the
/// file exceeds size limits, text is non-UTF-8, or language cannot be determined.
pub fn verify_code_file(
    path: &Path,
    lang_override: Option<CodeLanguage>,
    allow_execution: bool,
    timeout_secs: u64,
) -> Result<CodeVerifyReport, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot inspect '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "refusing symlink or non-regular code file '{}'",
            path.display()
        ));
    }
    if meta.len() > MAX_CODE_FILE_BYTES {
        return Err(format!(
            "code file '{}' exceeds {} byte cap ({} bytes)",
            path.display(),
            MAX_CODE_FILE_BYTES,
            meta.len()
        ));
    }
    let language = lang_override
        .or_else(|| {
            path.extension()
                .and_then(|e| e.to_str())
                .and_then(CodeLanguage::from_extension)
        })
        .ok_or_else(|| {
            format!(
                "could not determine language for '{}' (pass --lang python|node|rust)",
                path.display()
            )
        })?;

    let mut file =
        File::open(path).map_err(|e| format!("failed to open '{}': {e}", path.display()))?;
    let mut buf = Vec::new();
    file.by_ref()
        .take(MAX_CODE_FILE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
    if buf.len() as u64 > MAX_CODE_FILE_BYTES {
        return Err(format!(
            "code file '{}' grew past {} byte cap while reading",
            path.display(),
            MAX_CODE_FILE_BYTES
        ));
    }
    let source = String::from_utf8(buf)
        .map_err(|_| format!("code file '{}' is not valid UTF-8", path.display()))?;

    Ok(verify_code_source(&CodeVerifyRequest {
        language,
        source,
        allow_execution,
        timeout_secs,
    }))
}

fn detect_runtime(lang: CodeLanguage) -> Option<PathBuf> {
    match lang {
        CodeLanguage::Python => {
            if cfg!(windows) {
                // On Windows, `python3.exe` often resolves to the broken Microsoft Store
                // `WindowsApps` stub; prefer real `python` first and skip `WindowsApps` aliases.
                let is_store_stub = |p: &Path| {
                    p.to_string_lossy()
                        .to_ascii_lowercase()
                        .contains("windowsapps")
                };
                find_in_path("python")
                    .filter(|p| !is_store_stub(p))
                    .or_else(|| find_in_path("python3").filter(|p| !is_store_stub(p)))
            } else {
                find_in_path("python3").or_else(|| find_in_path("python"))
            }
        }
        CodeLanguage::Node => find_in_path("node"),
        CodeLanguage::Rust => find_in_path("rustc"),
    }
}

fn execute_in_scratch(
    lang: CodeLanguage,
    runtime_bin: &Path,
    src_path: &Path,
    scratch_dir: &Path,
    timeout: Duration,
) -> CodeVerifyReport {
    let overall_start = Instant::now();

    if lang == CodeLanguage::Rust {
        let bin_name = if cfg!(windows) {
            "snippet_bin.exe"
        } else {
            "snippet_bin"
        };
        let bin_path = scratch_dir.join(bin_name);
        let mut compile_cmd = Command::new(runtime_bin);
        strip_api_key_env(&mut compile_cmd);
        compile_cmd
            .arg(src_path)
            .arg("-o")
            .arg(&bin_path)
            .current_dir(scratch_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let compile_run = run_command_bounded(&mut compile_cmd, timeout);
        if compile_run.timed_out || compile_run.exit_code != Some(0) {
            return CodeVerifyReport {
                language: lang,
                status: if compile_run.timed_out {
                    CodeVerifyStatus::TimedOut
                } else {
                    CodeVerifyStatus::Failed
                },
                exit_code: compile_run.exit_code,
                elapsed_ms: u64::try_from(overall_start.elapsed().as_millis()).unwrap_or(u64::MAX),
                stdout_excerpt: compile_run.stdout,
                stderr_excerpt: compile_run.stderr,
                static_warnings: Vec::new(),
            };
        }

        let remaining = timeout
            .saturating_sub(overall_start.elapsed())
            .max(Duration::from_millis(50));
        let mut exec_cmd = Command::new(&bin_path);
        apply_sandboxed_env(&mut exec_cmd, scratch_dir);
        let run = run_command_bounded(&mut exec_cmd, remaining);
        return build_run_report(lang, &run, overall_start);
    }

    let mut exec_cmd = Command::new(runtime_bin);
    apply_sandboxed_env(&mut exec_cmd, scratch_dir);
    if lang == CodeLanguage::Python {
        exec_cmd.arg("-I").arg(src_path);
    } else {
        exec_cmd.arg(src_path);
    }
    let run = run_command_bounded(&mut exec_cmd, timeout);
    build_run_report(lang, &run, overall_start)
}

fn apply_sandboxed_env(cmd: &mut Command, scratch_dir: &Path) {
    cmd.env_clear();
    for var in ["PATH", "SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT"] {
        if let Some(val) = env::var_os(var) {
            cmd.env(var, val);
        }
    }
    cmd.env("HOME", scratch_dir)
        .env("TMP", scratch_dir)
        .env("TEMP", scratch_dir)
        .env("TMPDIR", scratch_dir)
        .env("USERPROFILE", scratch_dir)
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONSAFEPATH", "1")
        .env("NO_PROXY", "*")
        .env("HTTP_PROXY", "http://127.0.0.1:0")
        .env("HTTPS_PROXY", "http://127.0.0.1:0")
        .current_dir(scratch_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
}

struct BoundedRunOutput {
    timed_out: bool,
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn build_run_report(
    lang: CodeLanguage,
    run: &BoundedRunOutput,
    overall_start: Instant,
) -> CodeVerifyReport {
    let elapsed_ms = u64::try_from(overall_start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let status = if run.timed_out {
        CodeVerifyStatus::TimedOut
    } else if run.exit_code == Some(0) {
        CodeVerifyStatus::Passed
    } else {
        CodeVerifyStatus::Failed
    };
    CodeVerifyReport {
        language: lang,
        status,
        exit_code: run.exit_code,
        elapsed_ms,
        stdout_excerpt: run.stdout.clone(),
        stderr_excerpt: run.stderr.clone(),
        static_warnings: Vec::new(),
    }
}

fn run_command_bounded(cmd: &mut Command, timeout: Duration) -> BoundedRunOutput {
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            return BoundedRunOutput {
                timed_out: false,
                exit_code: None,
                stdout: String::new(),
                stderr: format!("failed to spawn runtime: {err}"),
            };
        }
    };

    let stdout_handle = child.stdout.take().map(spawn_bounded_reader);
    let stderr_handle = child.stderr.take().map(spawn_bounded_reader);

    let (timed_out, exit_code) = wait_with_timeout(&mut child, timeout);
    let stdout = join_reader_excerpt(stdout_handle);
    let stderr = join_reader_excerpt(stderr_handle);
    let stderr_final = if timed_out && stderr.is_empty() {
        format!("terminated after {}ms timeout", timeout.as_millis())
    } else {
        stderr
    };

    BoundedRunOutput {
        timed_out,
        exit_code,
        stdout,
        stderr: stderr_final,
    }
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut reader: R,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader
            .by_ref()
            .take((MAX_CAPTURE_BYTES + 1) as u64)
            .read_to_end(&mut buf);
        buf
    })
}

fn join_reader_excerpt(handle: Option<std::thread::JoinHandle<Vec<u8>>>) -> String {
    let bytes = handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let truncated = bytes.len() > MAX_CAPTURE_BYTES;
    let slice = &bytes[..bytes.len().min(MAX_CAPTURE_BYTES)];
    let text = String::from_utf8_lossy(slice);
    let mut excerpt: String = text.trim().chars().take(MAX_EXCERPT_CHARS).collect();
    if truncated {
        excerpt.push_str("...");
    }
    excerpt
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> (bool, Option<i32>) {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (false, status.code()),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return (true, None);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => return (false, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_scan_distinguishes_safe_math_from_unsafe_primitives() {
        let safe = "# import subprocess in comment is ignored\ndef harmonic(n):\n    return sum(1.0 / i for i in range(1, n + 1))\nprint(round(harmonic(5), 4))\n";
        assert_eq!(
            scan_code_safety(CodeLanguage::Python, safe),
            Vec::<String>::new()
        );

        let unsafe_py = "import subprocess\nsubprocess.run(['id'])\n";
        assert_eq!(scan_code_safety(CodeLanguage::Python, unsafe_py).len(), 2);

        let unsafe_rs = "use std::net::TcpStream;\nfn main() {}\n";
        assert_eq!(scan_code_safety(CodeLanguage::Rust, unsafe_rs).len(), 1);
    }
}
