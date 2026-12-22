//! Strictly local, opt-in layout-preserving PDF and formula extraction sidecar
//! (`Docling` or `Marker` CLI) isolated in `crates/homeworky-docs` (`Issue #31`).
//!
//! Security and privacy invariants:
//! - Opt-in only: off by default; falls back gracefully to the built-in pure-Rust PDF
//!   extractor when no local sidecar binary is installed.
//! - Zero network credentials or silent API fallback: child subprocesses run via
//!   `strip_api_key_env(&mut cmd)` with closed stdin, symlink/size/magic-byte checks,
//!   isolated ephemeral output directories, and bounded wall-clock timeouts.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use homeworky::routes::{find_in_path, strip_api_key_env};

use crate::DocError;

/// Maximum input PDF size accepted for sidecar extraction (50 MiB).
pub const MAX_SIDECAR_PDF_BYTES: u64 = 50 * 1024 * 1024;

/// Maximum Markdown bytes accepted from a local sidecar output file or stdout (8 MiB).
pub const MAX_SIDECAR_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Default wall-clock timeout for a local PDF layout/formula extraction sidecar (seconds).
pub const DEFAULT_SIDECAR_TIMEOUT_SECS: u64 = 60;

static SIDECAR_SEQ: AtomicU64 = AtomicU64::new(1);

/// Selector for an optional locally installed layout/formula PDF sidecar CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfSidecarKind {
    /// Prefer `docling` if present on `PATH`, else `marker_single` / `marker`.
    Auto,
    /// IBM Docling CLI (`docling <pdf> --to md --output <dir>`).
    Docling,
    /// Marker PDF-to-Markdown CLI (`marker_single`/`marker <pdf> --output_dir <dir>`).
    Marker,
}

impl PdfSidecarKind {
    /// Canonical lowercase label for logs and diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Docling => "docling",
            Self::Marker => "marker",
        }
    }
}

/// Structured Markdown output extracted by a local PDF layout/formula sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarExtraction {
    /// Sidecar backend that executed.
    pub backend: PdfSidecarKind,
    /// Extracted Markdown content preserving sections, tables, and LaTeX math.
    pub markdown: String,
    /// Count of detected display (`$$...$$`, `\[...\]`) and inline LaTeX formulas.
    pub formula_count: usize,
    /// Count of detected GFM pipe tables in the extracted Markdown.
    pub table_count: usize,
}

/// Detects an installed local `docling` or `marker` binary on `PATH` without executing it.
#[must_use]
pub fn detect_pdf_sidecar(kind: PdfSidecarKind) -> Option<(PdfSidecarKind, PathBuf)> {
    match kind {
        PdfSidecarKind::Docling => find_in_path("docling").map(|p| (PdfSidecarKind::Docling, p)),
        PdfSidecarKind::Marker => find_in_path("marker_single")
            .or_else(|| find_in_path("marker"))
            .map(|p| (PdfSidecarKind::Marker, p)),
        PdfSidecarKind::Auto => find_in_path("docling")
            .map(|p| (PdfSidecarKind::Docling, p))
            .or_else(|| {
                find_in_path("marker_single")
                    .or_else(|| find_in_path("marker"))
                    .map(|p| (PdfSidecarKind::Marker, p))
            }),
    }
}

/// Counts display (`$$...$$`, `\[...\]`) and inline LaTeX math spans while skipping currency amounts.
#[must_use]
pub fn count_latex_formulas(markdown: &str) -> usize {
    let mut count = 0usize;
    let mut rest = markdown;
    while let Some(start) = rest.find("$$") {
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("$$") {
            if !after_open[..end].trim().is_empty() {
                count += 1;
            }
            rest = &after_open[end + 2..];
        } else {
            break;
        }
    }

    let mut bracket_rest = markdown;
    while let Some(start) = bracket_rest.find("\\[") {
        let after_open = &bracket_rest[start + 2..];
        if let Some(end) = after_open.find("\\]") {
            if !after_open[..end].trim().is_empty() {
                count += 1;
            }
            bracket_rest = &after_open[end + 2..];
        } else {
            break;
        }
    }

    for line in markdown.lines() {
        let cleaned = line.replace("$$", " ");
        count += count_inline_line_dollars(&cleaned);
    }
    count
}

fn count_inline_line_dollars(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut count = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        if let Some(rel_end) = find_closing_inline_dollar(&bytes[i + 1..]) {
            let inner = &line[i + 1..i + 1 + rel_end];
            if looks_like_inline_latex(inner) {
                count += 1;
            }
            i = i + 1 + rel_end + 1;
        } else {
            i += 1;
        }
    }
    count
}

fn find_closing_inline_dollar(slice: &[u8]) -> Option<usize> {
    let mut idx = 0usize;
    while idx < slice.len() {
        if slice[idx] == b'\\' {
            idx += 2;
            continue;
        }
        if slice[idx] == b'$' {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

fn looks_like_inline_latex(inner: &str) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() || inner.starts_with(' ') || inner.ends_with(' ') {
        return false;
    }
    let starts_with_digit = trimmed.chars().next().is_some_and(|c| c.is_ascii_digit());
    let has_math_signal = trimmed.contains('\\')
        || trimmed.contains('=')
        || trimmed.contains('^')
        || trimmed.contains('_')
        || trimmed.contains('+')
        || trimmed.contains('*')
        || trimmed.contains('/');
    if starts_with_digit && !has_math_signal {
        return false;
    }
    trimmed.chars().any(char::is_alphabetic) || has_math_signal
}

/// Counts GFM Markdown pipe tables identified by a header row followed by a `|---|` separator row.
#[must_use]
pub fn count_markdown_tables(markdown: &str) -> usize {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut tables = 0usize;
    let mut idx = 0usize;
    while idx + 1 < lines.len() {
        if lines[idx].contains('|') && is_table_separator_row(lines[idx + 1]) {
            tables += 1;
            idx += 2;
            while idx < lines.len() && lines[idx].contains('|') {
                idx += 1;
            }
        } else {
            idx += 1;
        }
    }
    tables
}

fn is_table_separator_row(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.contains('|')
        && trimmed.contains('-')
        && trimmed
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

struct SidecarOutGuard {
    path: PathBuf,
}

impl SidecarOutGuard {
    fn create() -> Result<Self, DocError> {
        let seq = SIDECAR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("homeworky-sidecar-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SidecarOutGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Executes an explicit `binary` sidecar against `pdf_path` inside an isolated ephemeral output
/// folder with API keys scrubbed and a strict wall-clock timeout.
///
/// # Errors
///
/// Returns [`DocError`] on symlink/non-PDF/oversize guards, spawn failures, timeouts, non-zero
/// exits, or empty sidecar outputs.
pub fn extract_pdf_with_sidecar_binary(
    kind: PdfSidecarKind,
    binary: &Path,
    pdf_path: &Path,
    timeout: Duration,
) -> Result<SidecarExtraction, DocError> {
    validate_sidecar_pdf(pdf_path)?;
    let out_guard = SidecarOutGuard::create()?;
    let concrete = resolve_concrete_kind(kind, binary);

    let safe_pdf = if pdf_path.is_relative() && pdf_path.to_string_lossy().starts_with('-') {
        Path::new(".").join(pdf_path)
    } else {
        pdf_path.to_path_buf()
    };

    let mut cmd = Command::new(binary);
    strip_api_key_env(&mut cmd);
    match concrete {
        PdfSidecarKind::Marker => {
            cmd.arg(&safe_pdf).arg("--output_dir").arg(out_guard.path());
        }
        PdfSidecarKind::Docling | PdfSidecarKind::Auto => {
            cmd.arg(&safe_pdf)
                .arg("--to")
                .arg("md")
                .arg("--output")
                .arg(out_guard.path());
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| DocError::Format(format!("failed to spawn PDF sidecar: {e}")))?;

    let stdout_handle = child
        .stdout
        .take()
        .map(|s| spawn_limited_reader(s, MAX_SIDECAR_OUTPUT_BYTES));
    let stderr_handle = child
        .stderr
        .take()
        .map(|s| spawn_limited_reader(s, 64 * 1024));

    let effective_timeout = timeout.max(Duration::from_millis(50));
    let (timed_out, status_opt) = wait_sidecar(&mut child, effective_timeout);
    let out_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let err_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if timed_out {
        return Err(DocError::Format(format!(
            "local PDF sidecar '{}' timed out after {}ms",
            concrete.label(),
            effective_timeout.as_millis()
        )));
    }
    if out_bytes.len() > MAX_SIDECAR_OUTPUT_BYTES {
        return Err(DocError::Format(
            "local PDF sidecar stdout exceeded 8 MiB safety limit".into(),
        ));
    }
    let exit_ok = status_opt.is_some_and(|s| s.success());
    if !exit_ok {
        let code = status_opt.and_then(|s| s.code()).unwrap_or(-1);
        let stderr_msg = String::from_utf8_lossy(&err_bytes);
        return Err(DocError::Format(format!(
            "local PDF sidecar '{}' exited with status {code}: {}",
            concrete.label(),
            stderr_msg.trim()
        )));
    }

    let markdown = if let Some(file_md) = collect_first_markdown_file(out_guard.path(), 0)? {
        file_md
    } else {
        String::from_utf8_lossy(&out_bytes).trim().to_owned()
    };

    if markdown.trim().is_empty() {
        return Err(DocError::Format(format!(
            "local PDF sidecar '{}' produced no Markdown output",
            concrete.label()
        )));
    }

    let formula_count = count_latex_formulas(&markdown);
    let table_count = count_markdown_tables(&markdown);
    Ok(SidecarExtraction {
        backend: concrete,
        markdown,
        formula_count,
        table_count,
    })
}

/// Runs an installed local `docling` or `marker` sidecar found on `PATH` against `pdf_path`.
///
/// # Errors
///
/// Returns [`DocError::SidecarUnavailable`] when no matching sidecar binary is installed, or
/// [`DocError`] on validation, timeout, or execution failure.
pub fn extract_pdf_with_sidecar(
    kind: PdfSidecarKind,
    pdf_path: &Path,
    timeout: Duration,
) -> Result<SidecarExtraction, DocError> {
    let Some((detected_kind, bin)) = detect_pdf_sidecar(kind) else {
        return Err(DocError::SidecarUnavailable);
    };
    extract_pdf_with_sidecar_binary(detected_kind, &bin, pdf_path, timeout)
}

fn resolve_concrete_kind(kind: PdfSidecarKind, binary: &Path) -> PdfSidecarKind {
    if kind != PdfSidecarKind::Auto {
        return kind;
    }
    let stem = binary
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if stem.contains("marker") {
        PdfSidecarKind::Marker
    } else {
        PdfSidecarKind::Docling
    }
}

fn validate_sidecar_pdf(pdf_path: &Path) -> Result<(), DocError> {
    let meta = fs::symlink_metadata(pdf_path)
        .map_err(|_| DocError::Format(format!("PDF '{}' does not exist", pdf_path.display())))?;
    if meta.file_type().is_symlink() {
        return Err(DocError::Format(format!(
            "refusing symlink PDF '{}'",
            pdf_path.display()
        )));
    }
    if !meta.is_file() {
        return Err(DocError::Format(format!(
            "PDF '{}' is not a regular file",
            pdf_path.display()
        )));
    }
    if meta.len() > MAX_SIDECAR_PDF_BYTES {
        return Err(DocError::Format(format!(
            "PDF '{}' exceeds {} byte cap ({} bytes)",
            pdf_path.display(),
            MAX_SIDECAR_PDF_BYTES,
            meta.len()
        )));
    }
    let mut header = [0_u8; 5];
    let mut file = File::open(pdf_path)?;
    let n = file.read(&mut header)?;
    if n < 5 || &header != b"%PDF-" {
        return Err(DocError::Format(format!(
            "file '{}' does not start with %PDF- magic header",
            pdf_path.display()
        )));
    }
    Ok(())
}

fn collect_first_markdown_file(dir: &Path, depth: usize) -> Result<Option<String>, DocError> {
    if depth > 3 {
        return Ok(None);
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();

    for path in entries {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if let Some(found) = collect_first_markdown_file(&path, depth + 1)? {
                return Ok(Some(found));
            }
            continue;
        }
        let is_md = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"));
        if is_md && meta.is_file() {
            if meta.len() > MAX_SIDECAR_OUTPUT_BYTES as u64 {
                return Err(DocError::Format(
                    "sidecar Markdown output exceeded 8 MiB safety limit".into(),
                ));
            }
            let text = fs::read_to_string(&path)?;
            if !text.trim().is_empty() {
                return Ok(Some(text));
            }
        }
    }
    Ok(None)
}

fn spawn_limited_reader<R: Read + Send + 'static>(
    mut reader: R,
    max_bytes: usize,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader
            .by_ref()
            .take((max_bytes + 1) as u64)
            .read_to_end(&mut buf);
        buf
    })
}

fn wait_sidecar(child: &mut Child, timeout: Duration) -> (bool, Option<std::process::ExitStatus>) {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (false, Some(status)),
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
    fn formula_and_table_counters_avoid_currency_false_positives() {
        let md = "Costs were $5 and $12 today.\n\nEquation: $E = mc^2$ and $$\\int_0^1 x^2 dx = \\frac{1}{3}$$\n\n\\[a^2 + b^2 = c^2\\]\n\n| X | Y |\n|---|---|\n| 1 | 2 |\n";
        assert_eq!(count_latex_formulas(md), 3);
        assert_eq!(count_markdown_tables(md), 1);
    }
}
