//! Strictly local, opt-in OCR bridge invoking a user-installed `tesseract` binary.
//!
//! Zero network calls, zero model downloads, and zero API keys passed to the child process.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use homeworky::routes::{find_in_path, strip_api_key_env};

use crate::DocError;

/// Maximum UTF-8 OCR stdout accepted from a single image invocation (4 MiB).
const MAX_OCR_STDOUT_BYTES: usize = 4 * 1024 * 1024;

/// Detects a local `tesseract` binary on `PATH` without executing it.
#[must_use]
pub fn detect_local_tesseract() -> Option<PathBuf> {
    find_in_path("tesseract")
}

/// Validates a Tesseract language spec (e.g. `"eng"`, `"fra"`, `"eng+spa"`).
#[must_use]
pub fn is_safe_ocr_lang(lang: &str) -> bool {
    let t = lang.trim();
    !t.is_empty()
        && t.len() <= 32
        && !t.starts_with('-')
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+'))
}

/// Runs local `tesseract` OCR on `image_path` when `binary` is available.
///
/// # Errors
///
/// Returns [`DocError::OcrUnavailable`] if `tesseract` is missing or [`DocError::Format`]
/// when the language code is invalid or OCR execution fails.
pub fn ocr_image_with_binary(
    binary: &Path,
    image_path: &Path,
    lang: &str,
) -> Result<String, DocError> {
    if !is_safe_ocr_lang(lang) {
        return Err(DocError::Format(format!("invalid OCR language '{lang}'")));
    }
    let meta = fs::symlink_metadata(image_path).map_err(|_| {
        DocError::Format(format!("image '{}' does not exist", image_path.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(DocError::Format(format!(
            "refusing symlink OCR image '{}'",
            image_path.display()
        )));
    }
    if !meta.is_file() {
        return Err(DocError::Format(format!(
            "image '{}' does not exist or is not a regular file",
            image_path.display()
        )));
    }

    let safe_image_arg =
        if image_path.is_relative() && image_path.to_string_lossy().starts_with('-') {
            Path::new(".").join(image_path)
        } else {
            image_path.to_path_buf()
        };

    let mut cmd = Command::new(binary);
    cmd.arg(&safe_image_arg)
        .arg("stdout")
        .arg("-l")
        .arg(lang.trim())
        .arg("--psm")
        .arg("3")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    strip_api_key_env(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|err| DocError::Format(format!("failed to spawn local tesseract: {err}")))?;

    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.take(64 * 1024).read_to_end(&mut buf);
            buf
        })
    });
    let mut out = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout
            .by_ref()
            .take((MAX_OCR_STDOUT_BYTES + 1) as u64)
            .read_to_end(&mut out)?;
    }
    let err_buf = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let status = child.wait()?;
    if out.len() > MAX_OCR_STDOUT_BYTES {
        return Err(DocError::Format(
            "local OCR output exceeded 4 MiB safety limit".into(),
        ));
    }
    if !status.success() {
        let stderr_text = String::from_utf8_lossy(&err_buf);
        return Err(DocError::Format(format!(
            "local tesseract exited with status {}: {}",
            status.code().unwrap_or(-1),
            stderr_text.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// Runs local OCR on `image_path` using `tesseract` discovered on `PATH`.
///
/// # Errors
///
/// Returns [`DocError::OcrUnavailable`] when `tesseract` is not installed locally.
pub fn ocr_image_local(image_path: &Path, lang: &str) -> Result<String, DocError> {
    let Some(bin) = detect_local_tesseract() else {
        return Err(DocError::OcrUnavailable);
    };
    ocr_image_with_binary(&bin, image_path, lang)
}
