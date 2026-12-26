//! Static diagnostics for one local code file or in-memory snippet.
//!
//! No compiler, interpreter or submitted program is started. Matching source
//! patterns can explain warnings but cannot establish that code is safe.

use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use crate::json::JsonValue;

/// Maximum input source file size accepted for verification (256 KiB).
pub const MAX_CODE_FILE_BYTES: u64 = 256 * 1024;

/// Legacy request default. Static checks have no execution budget.
pub const DEFAULT_TIMEOUT_SECS: u64 = 5;

/// Historical timeout ceiling retained for compatibility with older clients.
pub const MAX_TIMEOUT_SECS: u64 = 30;

/// Historical output cap retained for compatibility. No program output is captured.
pub const MAX_CAPTURE_BYTES: usize = 64 * 1024;

/// Supported source languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLanguage {
    /// Python script (`python3` or `python`).
    Python,
    /// Node.js JavaScript module/script (`node`).
    Node,
    /// Rust source.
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
    /// Static check completed without a flagged pattern.
    StaticOnly,
    /// A caller requested execution on a platform without a supported isolation backend.
    ExecutionUnavailable,
    /// Historical receipt from earlier versions.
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
            Self::StaticOnly => "static_only",
            Self::ExecutionUnavailable => "execution_unavailable",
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
/// loading, and destructive filesystem tokens during static review.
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

/// Parameters controlling one static code review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeVerifyRequest {
    /// Target runtime language.
    pub language: CodeLanguage,
    /// UTF-8 snippet source text.
    pub source: String,
    /// Legacy execution request. Always refused, even for clean input.
    pub allow_execution: bool,
    /// Legacy timeout. No process is started, regardless of its value.
    pub timeout_secs: u64,
}

/// Structured audit report emitted by [`verify_code_source`] or [`verify_code_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeVerifyReport {
    /// Whether the caller requested execution.
    pub execution_requested: bool,
    /// UTF-8 size of the single source unit reviewed.
    pub source_bytes: usize,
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
            ("schema_version".into(), JsonValue::u64(2)),
            ("mode".into(), JsonValue::string("static_only")),
            ("scope".into(), JsonValue::string("single_source")),
            (
                "source_bytes".into(),
                JsonValue::u64(self.source_bytes as u64),
            ),
            (
                "execution_requested".into(),
                JsonValue::Bool(self.execution_requested),
            ),
            ("execution_allowed".into(), JsonValue::Bool(false)),
            ("process_started".into(), JsonValue::Bool(false)),
            ("isolation_backend".into(), JsonValue::Null),
            ("runtime_budget_ms".into(), JsonValue::u64(0)),
            ("program_output_limit_bytes".into(), JsonValue::u64(0)),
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

/// Scan a source unit without evaluating it. A clean scan never grants permission.
#[must_use]
pub fn verify_code_source(req: &CodeVerifyRequest) -> CodeVerifyReport {
    let warnings = scan_code_safety(req.language, &req.source);
    let (status, reason) = if !warnings.is_empty() {
        (
            CodeVerifyStatus::BlockedByStaticScan,
            format!("Static check only. No code ran. {}", warnings.join(", ")),
        )
    } else if req.allow_execution {
        (CodeVerifyStatus::ExecutionUnavailable,
         "Execution refused. No supported OS isolation backend. Review the source independently.".into())
    } else {
        (
            CodeVerifyStatus::StaticOnly,
            "Static check only. No patterns flagged. Safety and correctness remain unverified."
                .into(),
        )
    };
    CodeVerifyReport {
        language: req.language,
        source_bytes: req.source.len(),
        execution_requested: req.allow_execution,
        status,
        exit_code: None,
        elapsed_ms: 0,
        stdout_excerpt: String::new(),
        stderr_excerpt: reason,
        static_warnings: warnings,
    }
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
