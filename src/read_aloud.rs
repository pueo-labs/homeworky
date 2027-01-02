//! Local-first read-aloud (`homeworky read`) for the study guide and Quick lessons.
//!
//! Uses only operating-system speech tools (`say` on macOS, Windows SAPI via PowerShell,
//! `spd-say` on Linux) or a user-installed local TTS binary. Zero TTS crates and zero
//! cloud calls unless explicitly opted in.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::routes::{find_in_path, strip_api_key_env};
use crate::tool_group::ToolGroup;

/// Section slice to read aloud from `study-guide.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadSlice {
    /// Only the 2-minute Quick lessons.
    TwoMinutes,
    /// Only the 15-minute Quick lessons.
    FifteenMinutes,
    /// The entire study guide.
    FullGuide,
}

/// One spoken segment in the ear-first read-aloud script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechSegment {
    /// Spoken plain text (raw formulas replaced by `read as:` gloss, Markdown stripped).
    pub text: String,
    /// Milliseconds of pause after speaking this segment.
    pub pause_after_ms: u64,
}

/// Detected local speech backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalTtsBackend {
    /// macOS `say`.
    MacOsSay,
    /// Windows SAPI via `powershell` `System.Speech.Synthesis`.
    WindowsSapi,
    /// Linux speech-dispatcher `spd-say`.
    LinuxSpdSay,
    /// Local neural voice synthesis via `piper` ONNX models.
    Piper,
    /// No OS TTS binary detected.
    Unavailable,
}

impl LocalTtsBackend {
    /// Canonical lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacOsSay => "macos-say",
            Self::WindowsSapi => "windows-sapi",
            Self::LinuxSpdSay => "linux-spd-say",
            Self::Piper => "piper",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Configuration for local neural speech synthesis via `piper`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PiperVoiceConfig {
    /// Executable path for `piper` (from `detect_local_piper()` or explicit CLI `--piper-bin`).
    pub binary: PathBuf,
    /// Local ONNX voice model file path (`.onnx`).
    pub model_path: PathBuf,
}

/// Locates a user-installed local `piper` CLI binary on `PATH` without executing it.
#[must_use]
pub fn detect_local_piper() -> Option<PathBuf> {
    find_in_path("piper")
}

/// Validates a local Piper `.onnx` model file (no symlinks, regular file only).
///
/// # Errors
///
/// Returns [`ReadAloudError::InvalidConfig`] or [`ReadAloudError::Io`] on invalid paths.
pub fn validate_piper_model_path(path: &Path) -> Result<(), ReadAloudError> {
    let meta = fs::symlink_metadata(path).map_err(|_| {
        ReadAloudError::InvalidConfig(format!("piper model '{}' not found", path.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(ReadAloudError::InvalidConfig(format!(
            "refusing symlink piper model '{}'",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(ReadAloudError::InvalidConfig(format!(
            "piper model '{}' is not a regular file",
            path.display()
        )));
    }
    let has_onnx = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("onnx"));
    if !has_onnx {
        return Err(ReadAloudError::InvalidConfig(format!(
            "piper model '{}' must use a .onnx extension",
            path.display()
        )));
    }
    Ok(())
}

/// Synthesizes [`SpeechSegment`]s offline to a WAV file using local `piper`.
///
/// Strips metered API key environment variables, validates the `.onnx` model and non-symlink
/// target path, pipes cleaned UTF-8 text via `stdin`, and verifies non-empty WAV output.
///
/// # Errors
///
/// Returns [`ReadAloudError`] on invalid model/output paths or subprocess failure.
pub fn synthesize_piper_wav(
    segments: &[SpeechSegment],
    config: &PiperVoiceConfig,
    output_wav: &Path,
) -> Result<PathBuf, ReadAloudError> {
    validate_piper_model_path(&config.model_path)?;
    if output_wav.exists()
        && fs::symlink_metadata(output_wav).is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(ReadAloudError::InvalidConfig(format!(
            "refusing symlink WAV destination '{}'",
            output_wav.display()
        )));
    }
    if let Some(parent) = output_wav.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut joined = String::new();
    for seg in segments {
        let clean: String = seg
            .text
            .chars()
            .filter(|&c| c != '\0' && (!c.is_control() || c == ' '))
            .collect();
        let t = clean.trim();
        if !t.is_empty() {
            if !joined.is_empty() {
                joined.push('\n');
            }
            joined.push_str(t);
        }
    }
    if joined.is_empty() {
        return Err(ReadAloudError::InvalidConfig(
            "nothing readable found in selected study guide slice".into(),
        ));
    }

    let mut cmd = Command::new(&config.binary);
    strip_api_key_env(&mut cmd);
    let mut child = cmd
        .arg("--model")
        .arg(&config.model_path)
        .arg("--output_file")
        .arg(output_wav)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(joined.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let err_tail = String::from_utf8_lossy(&output.stderr);
        return Err(ReadAloudError::InvalidConfig(format!(
            "piper exited with {}: {}",
            output.status.code().unwrap_or(-1),
            err_tail.trim()
        )));
    }
    let size = fs::metadata(output_wav).map_or(0, |m| m.len());
    if size == 0 {
        return Err(ReadAloudError::InvalidConfig(
            "piper produced an empty WAV output file".into(),
        ));
    }
    Ok(output_wav.to_path_buf())
}

/// Detects the preferred local OS TTS engine without making any network call.
#[must_use]
pub fn detect_local_tts() -> LocalTtsBackend {
    #[cfg(target_os = "macos")]
    {
        if find_in_path("say").is_some() {
            return LocalTtsBackend::MacOsSay;
        }
    }
    #[cfg(target_os = "windows")]
    {
        if find_in_path("powershell").is_some() || find_in_path("pwsh").is_some() {
            return LocalTtsBackend::WindowsSapi;
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if find_in_path("spd-say").is_some() {
            return LocalTtsBackend::LinuxSpdSay;
        }
    }
    LocalTtsBackend::Unavailable
}

/// Converts `study-guide.md` into ear-first [`SpeechSegment`]s:
/// - Says formulas in words, and prefers a `read as:` spoken gloss when the guide has one.
/// - For `<details><summary>Show answer</summary>...</details>` check answers, inserts a
///   spoken cue (`"Optional. Pause here if you want to try it."`) and a 3-second pause
///   before speaking the answer.
#[must_use]
pub fn build_read_aloud_script(study_guide_md: &str, slice: ReadSlice) -> Vec<SpeechSegment> {
    // Formulas become words first, before underscores and backticks are stripped.
    let selected = crate::math::markdown_math_to_speech(select_slice(study_guide_md, slice));
    let mut segments = Vec::new();

    for raw in selected.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Click-to-show check answer block -> pause before speaking the answer!
        if let Some(answer) = extract_details_answer(trimmed) {
            segments.push(SpeechSegment {
                text: "Optional. Pause here if you want to try it.".into(),
                pause_after_ms: 3_000,
            });
            let clean_ans = prefer_spoken_gloss(&strip_markdown(answer));
            if !clean_ans.is_empty() {
                segments.push(SpeechSegment {
                    text: format!("Answer: {clean_ans}"),
                    pause_after_ms: 800,
                });
            }
            continue;
        }

        let cleaned = prefer_spoken_gloss(&strip_markdown(trimmed));
        if !cleaned.is_empty() {
            let pause = if trimmed.starts_with('#') { 700 } else { 400 };
            segments.push(SpeechSegment {
                text: cleaned,
                pause_after_ms: pause,
            });
        }
    }

    segments
}

fn select_slice(md: &str, slice: ReadSlice) -> &str {
    match slice {
        ReadSlice::FullGuide => md,
        ReadSlice::TwoMinutes => {
            if let Some(start) = md.find("### 2 minutes") {
                let rest = &md[start..];
                if let Some(end) = rest.find("### 15 minutes") {
                    &rest[..end]
                } else {
                    rest
                }
            } else {
                md
            }
        }
        ReadSlice::FifteenMinutes => {
            if let Some(start) = md.find("### 15 minutes") {
                let rest = &md[start..];
                if let Some(end) = rest.find("\n## ") {
                    &rest[..end]
                } else {
                    rest
                }
            } else {
                md
            }
        }
    }
}

fn extract_details_answer(line: &str) -> Option<&str> {
    let prefix = "<details><summary>Show answer</summary>";
    let start = line.find(prefix)?;
    let rest = &line[start + prefix.len()..];
    let end = rest.find("</details>")?;
    Some(rest[..end].trim())
}

/// Replaces raw formula notation preceding `, read as:` with the spoken `ClearSpeak` gloss.
#[must_use]
pub fn prefer_spoken_gloss(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let Some(pos) = lower.find("read as:") else {
        return line.to_owned();
    };
    let before = line[..pos].trim_end_matches([',', ' ', ';']);
    let after = line[pos + "read as:".len()..].trim();
    // Keep any descriptive prose before a colon (e.g. "Parallel example:") and drop the raw formula.
    if let Some(colon) = before.rfind(':') {
        let lead = before[..=colon].trim();
        format!("{lead} {after}")
    } else {
        after.to_owned()
    }
}

fn strip_markdown(line: &str) -> String {
    line.trim_start_matches('#')
        .trim_start_matches("- ")
        .trim_start_matches("* ")
        .replace("**", "")
        .replace(['`', '_'], "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// Speaks a list of segments using the detected local OS TTS engine (never calls cloud TTS).
///
/// Honors each segment's `pause_after_ms` between spoken segments and passes all text on
/// standard input, so it is never in the process list and cannot be taken for an option.
///
/// # Errors
///
/// Returns [`ReadAloudError`] if no local TTS backend is installed or the OS command fails.
pub fn speak_local(
    segments: &[SpeechSegment],
    backend: LocalTtsBackend,
) -> Result<(), ReadAloudError> {
    speak_local_until(segments, backend, &AtomicBool::new(false))
}

/// Like [`speak_local`], and falls silent soon after `stop` is set.
///
/// # Errors
///
/// Returns [`ReadAloudError`] if no local TTS backend is installed or the OS command fails.
/// Being stopped is not an error.
pub fn speak_local_until(
    segments: &[SpeechSegment],
    backend: LocalTtsBackend,
    stop: &AtomicBool,
) -> Result<(), ReadAloudError> {
    if backend == LocalTtsBackend::Unavailable {
        return Err(ReadAloudError::NoLocalEngine);
    }

    for seg in segments {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let clean: String = seg
            .text
            .chars()
            .filter(|&c| c != '\0' && (!c.is_control() || c == ' '))
            .collect();
        let trimmed = clean.trim();
        if !trimmed.is_empty() {
            speak_one_segment(trimmed, backend, stop)?;
        }
        if seg.pause_after_ms > 0 {
            let pause = Duration::from_millis(seg.pause_after_ms.min(10_000));
            crate::tool_group::wait_for(pause, || stop.load(Ordering::Acquire));
        }
    }
    // spd-say hands the text to a speech service, which goes on without it.
    if backend == LocalTtsBackend::LinuxSpdSay && stop.load(Ordering::Acquire) {
        let mut cmd = Command::new("spd-say");
        strip_api_key_env(&mut cmd);
        cmd.arg("--stop").stdin(Stdio::null());
        let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    Ok(())
}

fn speak_one_segment(
    text: &str,
    backend: LocalTtsBackend,
    stop: &AtomicBool,
) -> Result<(), ReadAloudError> {
    match backend {
        // Text goes in on standard input. Arguments are visible to every user of the computer.
        LocalTtsBackend::MacOsSay | LocalTtsBackend::LinuxSpdSay => {
            let (program, args): (_, &[&str]) = if backend == LocalTtsBackend::MacOsSay {
                ("say", &["-f", "-"])
            } else {
                ("spd-say", &["--pipe-mode", "--wait"])
            };
            let mut cmd = Command::new(program);
            cmd.args(args);
            if !speak_on_stdin_until(cmd, text, stop)? {
                return Err(ReadAloudError::CommandFailed(program));
            }
        }
        LocalTtsBackend::WindowsSapi => {
            let shell = if find_in_path("powershell").is_some() {
                "powershell"
            } else if find_in_path("pwsh").is_some() {
                "pwsh"
            } else {
                return Err(ReadAloudError::NoLocalEngine);
            };
            // Pass text over stdin so untrusted text can never inject PowerShell code or hit env limits.
            let script = "Add-Type -AssemblyName System.Speech; $t = [Console]::In.ReadToEnd(); $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak($t)";
            let mut cmd = Command::new(shell);
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
            if !speak_on_stdin_until(cmd, text, stop)? {
                return Err(ReadAloudError::CommandFailed("powershell SAPI"));
            }
        }
        LocalTtsBackend::Piper => {
            return Err(ReadAloudError::InvalidConfig(
                "use synthesize_piper_wav with a Piper .onnx voice model".into(),
            ));
        }
        LocalTtsBackend::Unavailable => return Err(ReadAloudError::NoLocalEngine),
    }
    Ok(())
}

/// Runs a speech program that reads its text from standard input, and returns whether it
/// succeeded. The text is never an argument.
///
/// `spd-say --pipe-mode` takes a line that starts with `!-!` as a command and splits lines at
/// 16 KB, so those marks are removed and the text is sent in shorter lines.
///
/// # Errors
///
/// Returns [`ReadAloudError`] when the program cannot be started.
pub fn speak_on_stdin(cmd: Command, text: &str) -> Result<bool, ReadAloudError> {
    speak_on_stdin_until(cmd, text, &AtomicBool::new(false))
}

/// Like [`speak_on_stdin`], and ends the program soon after `stop` is set. Being stopped counts
/// as success.
///
/// # Errors
///
/// Returns [`ReadAloudError`] when the program cannot be started.
pub fn speak_on_stdin_until(
    mut cmd: Command,
    text: &str,
    stop: &AtomicBool,
) -> Result<bool, ReadAloudError> {
    strip_api_key_env(&mut cmd);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::listen::hide_console(&mut cmd);
    let mut group = ToolGroup::spawn(&mut cmd)?;
    if let Some(mut stdin) = group.child().and_then(|c| c.stdin.take()) {
        let lines = speech_lines(text);
        // Ends by itself: the pipe breaks when the program is gone.
        thread::spawn(move || {
            let _ = stdin.write_all(lines.as_bytes());
        });
    }
    loop {
        if let Some(status) = group.status()? {
            return Ok(status.success());
        }
        if stop.load(Ordering::Acquire) {
            group.end();
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn speech_lines(text: &str) -> String {
    const LONGEST: usize = 4_000;
    let mut out = String::with_capacity(text.len() + 2);
    let mut line = 0;
    for word in text.replace("!-!", " ").split_whitespace() {
        if line > 0 && line + word.len() > LONGEST {
            out.push('\n');
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += word.len();
    }
    out.push('\n');
    out
}

/// Errors produced by local read-aloud.
#[derive(Debug)]
pub enum ReadAloudError {
    /// No local OS TTS engine was found.
    NoLocalEngine,
    /// Invalid Piper model path, destination, or TTS configuration.
    InvalidConfig(String),
    /// Local OS TTS command returned a non-zero exit status.
    CommandFailed(&'static str),
    /// Process I/O error.
    Io(io::Error),
}

impl fmt::Display for ReadAloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLocalEngine => write!(
                f,
                "no local OS speech engine found (install speech-dispatcher `spd-say` on Linux, enable `say` on macOS, or SAPI on Windows)"
            ),
            Self::InvalidConfig(msg) => write!(f, "TTS config error: {msg}"),
            Self::CommandFailed(cmd) => write!(f, "local TTS command '{cmd}' failed"),
            Self::Io(err) => write!(f, "TTS I/O error: {err}"),
        }
    }
}

impl std::error::Error for ReadAloudError {}

impl From<io::Error> for ReadAloudError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
