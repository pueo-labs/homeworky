//! Local voice input (`homeworky listen`): speech to text through a tool the user installs.
//!
//! The same shape as [`crate::read_aloud`] in the other direction. homeworky drives
//! `whisper-cli` from whisper.cpp with a model file the user chose, and a recorder that is
//! already on the system. Zero audio crates and zero network calls.
//!
//! Privacy: a recording is held in memory and handed to the speech tool over a pipe. It is
//! never written to disk, so there is no file to leave behind on success, failure, cancel or a
//! crash. Settings that look like a network address are refused.
//!
//! Silence: whisper models write fluent sentences for silence and noise. Three checks stop
//! that: a loudness check before the tool runs, the tool's own options for non-speech audio,
//! and a check of the returned text against how much sound there was.

use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::paths::DataDir;
use crate::retention::Config;
use crate::routes::{find_in_path, strip_api_key_env};

/// Sample rate recorded and handed to the speech tool, which works at 16 kHz.
pub const SAMPLE_RATE: u32 = 16_000;
/// Longest recording, in seconds. Recording stops by itself at this point.
pub const MAX_RECORD_SECONDS: u32 = 120;
/// Largest audio file `listen --file` reads.
pub const MAX_AUDIO_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Longest transcript kept, in characters.
pub const MAX_TRANSCRIPT_CHARS: usize = 8_000;

const MAX_TOOL_OUTPUT_BYTES: u64 = 256 * 1024;
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(20);

/// What to install, in words a person can act on.
pub const SETUP_HELP: &str = "Voice input needs two free things on this computer: the whisper.cpp program `whisper-cli`, and one of its model files, such as ggml-base.bin. Get both from https://github.com/ggml-org/whisper.cpp. Everything you say stays on this computer.";

/// Errors from recording or transcribing.
#[derive(Debug)]
pub enum ListenError {
    /// `whisper-cli` is not installed or not at the given path.
    MissingTool(String),
    /// No model file is set, or it cannot be used.
    MissingModel(String),
    /// A setting was refused, such as a network address.
    Refused(String),
    /// No recording program was found, or none could start.
    NoRecorder(String),
    /// The audio file cannot be read.
    BadAudio(String),
    /// The recording holds silence or noise, not clear speech.
    NothingHeard,
    /// The person cancelled.
    Cancelled,
    /// The speech tool failed.
    ToolFailed(String),
    /// Process or file error.
    Io(io::Error),
}

impl ListenError {
    /// True when the person has to install or choose something first.
    #[must_use]
    pub const fn needs_setup(&self) -> bool {
        matches!(
            self,
            Self::MissingTool(_) | Self::MissingModel(_) | Self::Refused(_)
        )
    }
}

impl fmt::Display for ListenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTool(msg)
            | Self::MissingModel(msg)
            | Self::Refused(msg)
            | Self::NoRecorder(msg)
            | Self::BadAudio(msg)
            | Self::ToolFailed(msg) => f.write_str(msg),
            Self::NothingHeard => f.write_str(
                "I did not hear clear words, so nothing was written. Try again a little closer to the microphone.",
            ),
            Self::Cancelled => f.write_str("Cancelled. The recording is gone."),
            Self::Io(err) => write!(f, "voice input error: {err}"),
        }
    }
}

impl std::error::Error for ListenError {}

impl From<io::Error> for ListenError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Mono 16-bit audio held in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    /// Samples per second.
    pub sample_rate: u32,
    /// Mono samples.
    pub samples: Vec<i16>,
}

impl Audio {
    /// Length in seconds.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        count_f32(self.samples.len()) / count_f32(self.sample_rate.max(1) as usize)
    }

    /// Reads a 16-bit PCM WAV file, mixing channels down to one.
    ///
    /// # Errors
    ///
    /// Returns [`ListenError::BadAudio`] when the file is missing, too big or another format.
    pub fn read_wav(path: &Path) -> Result<Self, ListenError> {
        let bad = |why: &str| ListenError::BadAudio(format!("'{}' {why}", path.display()));
        let meta = fs::metadata(path).map_err(|_| bad("was not found"))?;
        if !meta.is_file() {
            return Err(bad("is not a file"));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_AUDIO_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_AUDIO_FILE_BYTES {
            return Err(bad("is larger than 32 MB. Use a shorter recording"));
        }
        let audio = Self::parse_wav(&bytes)
            .ok_or_else(|| bad("is not a 16-bit PCM WAV file. Save the recording as WAV first"))?;
        if audio.samples.len() > audio.sample_rate as usize * MAX_RECORD_SECONDS as usize {
            return Err(ListenError::BadAudio(format!(
                "'{}' is longer than {MAX_RECORD_SECONDS} seconds. Use a shorter recording",
                path.display()
            )));
        }
        Ok(audio)
    }

    /// Parses WAV bytes. Returns `None` for anything but 16-bit PCM with a sane header.
    #[must_use]
    pub fn parse_wav(bytes: &[u8]) -> Option<Self> {
        if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
            return None;
        }
        let mut at = 12usize;
        let mut format: Option<(u32, usize)> = None;
        loop {
            let id = bytes.get(at..at + 4)?;
            let size = u32_at(bytes, at + 4)? as usize;
            let body = at + 8;
            if id == b"fmt " {
                let kind = u16_at(bytes, body)?;
                let channels = usize::from(u16_at(bytes, body + 2)?);
                let rate = u32_at(bytes, body + 4)?;
                let bits = u16_at(bytes, body + 14)?;
                // 0xFFFE is the extensible header, whose real kind sits in the sub-format.
                let pcm = kind == 1 || (kind == 0xFFFE && u16_at(bytes, body + 24)? == 1);
                if !pcm
                    || bits != 16
                    || !(1..=8).contains(&channels)
                    || !(8_000..=192_000).contains(&rate)
                {
                    return None;
                }
                format = Some((rate, channels));
            } else if id == b"data" {
                let (sample_rate, channels) = format?;
                // Recorders that were stopped early leave a wrong size, so take what is there.
                let end = body.saturating_add(size).min(bytes.len());
                let samples = bytes
                    .get(body..end)?
                    .chunks_exact(2 * channels)
                    .map(|frame| {
                        let sum: i32 = frame
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])))
                            .sum();
                        let mean = sum / i32::try_from(channels).unwrap_or(1);
                        i16::try_from(mean).unwrap_or_default()
                    })
                    .collect();
                return Some(Self {
                    sample_rate,
                    samples,
                });
            }
            at = body.checked_add(size)?.checked_add(size % 2)?;
        }
    }

    /// Encodes as a 16-bit mono PCM WAV.
    #[must_use]
    pub fn to_wav(&self) -> Vec<u8> {
        let data_len = u32::try_from(self.samples.len() * 2).unwrap_or(u32::MAX - 36);
        let mut out = Vec::with_capacity(self.samples.len() * 2 + 44);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&(self.sample_rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &self.samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    /// Seconds of sound that could be speech: clearly louder than this recording's own
    /// background, and above a floor that no one speaks under.
    ///
    /// Silence and steady noise such as a fan or hum give zero, because nothing in them stands
    /// out from the background.
    #[must_use]
    pub fn speech_like_seconds(&self) -> f32 {
        const FRAME_MS: usize = 30;
        const QUIETEST_SPEECH_DB: f32 = -50.0;
        const ABOVE_BACKGROUND_DB: f32 = 9.0;
        let frame = self.sample_rate as usize * FRAME_MS / 1000;
        if frame == 0 {
            return 0.0;
        }
        let levels: Vec<f32> = self.samples.chunks_exact(frame).map(level_db).collect();
        if levels.is_empty() {
            return 0.0;
        }
        let mut sorted = levels.clone();
        sorted.sort_by(f32::total_cmp);
        let background = sorted[sorted.len() / 10];
        let bar = QUIETEST_SPEECH_DB.max(background + ABOVE_BACKGROUND_DB);
        let loud = levels.iter().filter(|db| **db > bar).count();
        count_f32(loud * FRAME_MS) / 1000.0
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let b = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[allow(clippy::cast_precision_loss)]
const fn count_f32(n: usize) -> f32 {
    n as f32
}

/// Loudness of one stretch of samples in decibels below full scale, with its offset removed.
fn level_db(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return -120.0;
    }
    let n = count_f32(samples.len());
    let mean = samples.iter().map(|s| f32::from(*s)).sum::<f32>() / n;
    let power = samples
        .iter()
        .map(|s| (f32::from(*s) - mean).powi(2))
        .sum::<f32>()
        / n;
    (20.0 * (power.sqrt() / 32_768.0).max(1e-6).log10()).max(-120.0)
}

/// The installed speech tool and how to run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechTool {
    /// Path of `whisper-cli`.
    pub binary: PathBuf,
    /// Path of a whisper.cpp model file.
    pub model: PathBuf,
    /// Spoken language, such as `en` or `es`.
    pub language: String,
}

/// Locates `whisper-cli` on `PATH` without running it.
#[must_use]
pub fn detect_whisper_cli() -> Option<PathBuf> {
    find_in_path("whisper-cli")
}

/// True for anything that names another computer: a URL, a network share or `host:port`.
#[must_use]
pub fn is_network_address(raw: &str) -> bool {
    let value = raw.trim();
    if value.contains("://") || value.starts_with("//") || value.starts_with(r"\\") {
        return true;
    }
    let lower = value.to_ascii_lowercase();
    if ["http:", "https:", "ws:", "wss:", "tcp:", "file:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return true;
    }
    // `host:8080` or `host:8080/path`. A Windows drive has one letter and then no digits.
    value.split_once(':').is_some_and(|(host, rest)| {
        let port = rest.split('/').next().unwrap_or_default();
        host.len() > 1
            && !host.contains(['/', '\\'])
            && !port.is_empty()
            && port.len() <= 5
            && port.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Turns a profile language such as `en-US` or `Spanish` into what the speech tool takes.
/// An empty or unusable value means English, and never automatic detection, which makes the
/// tool more likely to invent text.
#[must_use]
pub fn speech_language(raw: &str) -> String {
    let word: String = raw
        .trim()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_lowercase();
    if (2..=20).contains(&word.len()) && word != "auto" {
        word
    } else {
        "en".into()
    }
}

impl SpeechTool {
    /// Finds and checks the tool and model. `binary` falls back to `whisper-cli` on `PATH`.
    ///
    /// # Errors
    ///
    /// Returns an error that says what to install or fix.
    pub fn resolve(
        binary: Option<&Path>,
        model: Option<&Path>,
        language: &str,
    ) -> Result<Self, ListenError> {
        for (what, value) in [("speech tool", binary), ("speech model", model)] {
            if let Some(path) = value
                && is_network_address(&path.to_string_lossy())
            {
                return Err(ListenError::Refused(format!(
                    "The {what} '{}' is a network address. Voice input only uses a program and a model file on this computer.",
                    path.display()
                )));
            }
        }
        let binary = match binary {
            Some(path) if !path.is_file() => {
                return Err(ListenError::MissingTool(format!(
                    "The speech tool '{}' was not found. {SETUP_HELP}",
                    path.display()
                )));
            }
            Some(path) => path.to_path_buf(),
            None => detect_whisper_cli().ok_or_else(|| {
                ListenError::MissingTool(format!("whisper-cli is not installed. {SETUP_HELP}"))
            })?,
        };
        let model = model.ok_or_else(|| {
            ListenError::MissingModel(format!("Choose a speech model file first. {SETUP_HELP}"))
        })?;
        check_model(model)?;
        Ok(Self {
            binary,
            model: model.to_path_buf(),
            language: speech_language(language),
        })
    }

    /// The exact arguments passed to `whisper-cli`. Audio comes in on standard input.
    ///
    /// The language is pinned, non-speech tokens are suppressed and the retry at a higher
    /// temperature is off, as the tool's own documentation advises against invented text.
    #[must_use]
    pub fn arguments(&self) -> Vec<std::ffi::OsString> {
        let mut args: Vec<std::ffi::OsString> = vec!["--model".into(), self.model.clone().into()];
        for a in [
            "--language",
            &self.language,
            "--no-timestamps",
            "--no-prints",
            "--suppress-nst",
            "--no-fallback",
            "--print-confidence",
            "--file",
            "-",
            // Without a name here the program takes `-` as the output too and then prints no
            // text. No output format is asked for, so nothing is written under this name.
            "--output-file",
            "unused",
        ] {
            args.push(a.into());
        }
        args
    }

    /// Writes down what was said. Blocks until the tool is done or `cancel` is set.
    ///
    /// # Errors
    ///
    /// Returns [`ListenError::NothingHeard`] for silence and noise, and other errors when the
    /// tool fails, runs too long or is cancelled.
    pub fn transcribe(&self, audio: &Audio, cancel: &AtomicBool) -> Result<String, ListenError> {
        let speech = audio.speech_like_seconds();
        if speech < MIN_SPEECH_SECONDS {
            return Err(ListenError::NothingHeard);
        }
        let raw = self.run(audio.to_wav(), cancel)?;
        clean_transcript(&raw, speech).ok_or(ListenError::NothingHeard)
    }

    fn run(&self, wav: Vec<u8>, cancel: &AtomicBool) -> Result<Vec<u8>, ListenError> {
        let mut cmd = Command::new(&self.binary);
        strip_api_key_env(&mut cmd);
        hide_console(&mut cmd);
        let mut child = cmd
            .args(self.arguments())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| {
                ListenError::MissingTool(format!(
                    "'{}' could not be started ({err}). {SETUP_HELP}",
                    self.binary.display()
                ))
            })?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            stop_child(&mut child);
            return Err(ListenError::ToolFailed(
                "The speech tool did not start properly.".into(),
            ));
        };
        let out = read_in_background(stdout);
        let err = read_in_background(stderr);
        // A tool that exits early closes the pipe. Its exit status says why.
        thread::spawn(move || {
            let _ = stdin.write_all(&wav);
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            let late = started.elapsed() > TRANSCRIBE_TIMEOUT;
            if late || cancel.load(Ordering::Acquire) {
                stop_child(&mut child);
                return Err(if late {
                    ListenError::ToolFailed(
                        "The speech tool took too long and was stopped. Try a smaller model."
                            .into(),
                    )
                } else {
                    ListenError::Cancelled
                });
            }
            thread::sleep(POLL);
        };
        let text = out.join().unwrap_or_default();
        let complaint = err.join().unwrap_or_default();
        if String::from_utf8_lossy(&complaint).contains("unknown argument") {
            return Err(ListenError::ToolFailed(
                "This whisper-cli is too old. Install whisper.cpp 1.7.6 or newer.".into(),
            ));
        }
        if !status.success() {
            return Err(ListenError::ToolFailed(format!(
                "The speech tool stopped with an error: {}",
                reason(&complaint, true)
            )));
        }
        Ok(text)
    }
}

/// Checks that a model path is a local whisper.cpp model, so a wrong file fails with a reason.
fn check_model(path: &Path) -> Result<(), ListenError> {
    let missing = |why: &str| {
        ListenError::MissingModel(format!("The speech model '{}' {why}", path.display()))
    };
    if !path.is_file() {
        return Err(missing("was not found. Choose the model file again."));
    }
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map_err(|_| missing("cannot be read."))?;
    // whisper.cpp writes the number 0x67676d6c, lowest byte first.
    if &magic != b"lmgg" {
        return Err(missing(
            "is not a whisper.cpp model. Its name usually looks like ggml-base.bin.",
        ));
    }
    Ok(())
}

fn read_in_background<R: Read + Send + 'static>(source: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut limited = source.take(MAX_TOOL_OUTPUT_BYTES);
        let _ = limited.read_to_end(&mut bytes);
        // Keep draining so a chatty tool never blocks on a full pipe.
        let _ = io::copy(&mut limited.into_inner(), &mut io::sink());
        bytes
    })
}

/// The first or last thing a program said about its failure, short and without control codes.
fn reason(bytes: &[u8], last: bool) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let line = if last {
        lines.next_back()
    } else {
        lines.next()
    };
    line.unwrap_or("it gave no reason.")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Keeps Windows from flashing a console window when the desktop app starts a tool.
#[cfg_attr(not(windows), allow(clippy::missing_const_for_fn, unused_variables))]
fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Shortest sound taken for a word. A spoken "no" is about a fifth of a second.
const MIN_SPEECH_SECONDS: f32 = 0.15;

/// Whole transcripts whisper models are known to write when nobody spoke. They come from the
/// endings of subtitled videos.
const VIDEO_ENDINGS: &[&str] = &[
    "thanks for watching",
    "thank you for watching",
    "thank you so much for watching",
    "please subscribe",
    "please subscribe to my channel",
    "like and subscribe",
    "see you next time",
    "see you in the next video",
    "ill see you in the next video",
    "well see you in the next video",
];

/// Short words the models also write for noise. Someone may really say them, so they are only
/// dropped when there was barely any sound.
const NOISE_WORDS: &[&str] = &[
    "you",
    "thank you",
    "thank you very much",
    "thanks",
    "bye",
    "bye bye",
    "oh",
    "so",
    "okay",
    "hmm",
    "um",
    "uh",
    "the",
    "i",
    "a",
];

/// How sure the tool was, counted in letters, from the styles `--print-confidence` puts around
/// each piece of text: inverse below 33 percent, underlined below 66, and dim above that.
#[derive(Clone, Copy, Debug, Default)]
struct Sureness {
    low: usize,
    medium: usize,
    high: usize,
}

/// Splits the tool's output into plain text and how sure it was. Works on bytes, because one
/// character can be split between two styled pieces.
fn read_styles(raw: &[u8]) -> (String, Sureness) {
    let mut plain = Vec::with_capacity(raw.len());
    let mut sure = Sureness::default();
    let mut style = 0u8;
    let mut at = 0;
    while let Some(&byte) = raw.get(at) {
        if byte == 0x1b && raw.get(at + 1) == Some(&b'[') {
            let code = &raw[at + 2..];
            let Some(len) = code.iter().position(u8::is_ascii_alphabetic) else {
                break;
            };
            style = match &code[..=len] {
                b"7m" => b'7',
                b"4m" => b'4',
                b"2m" => b'2',
                _ => 0,
            };
            at += len + 3;
            continue;
        }
        if byte.is_ascii_alphanumeric() || !byte.is_ascii() {
            match style {
                b'7' => sure.low += 1,
                b'4' => sure.medium += 1,
                b'2' => sure.high += 1,
                _ => {}
            }
        }
        plain.push(byte);
        at += 1;
    }
    (String::from_utf8_lossy(&plain).into_owned(), sure)
}

/// Cleans up the tool's output, or returns `None` when it does not look like something said in
/// `speech_seconds` of sound.
#[must_use]
pub fn clean_transcript(raw: &[u8], speech_seconds: f32) -> Option<String> {
    let (raw, sure) = read_styles(raw);
    let mut text = String::new();
    // Sound notes such as [BLANK_AUDIO], (wind blowing) or *music* are not words anyone said.
    let mut closing: Option<char> = None;
    for c in raw.chars().take(MAX_TRANSCRIPT_CHARS * 2) {
        match closing {
            Some(end) if c == end => closing = None,
            Some(_) => {}
            None => match c {
                '[' => closing = Some(']'),
                '(' => closing = Some(')'),
                '*' => closing = Some('*'),
                '\u{266a}' | '\u{266b}' => {}
                c if c.is_whitespace() => text.push(' '),
                c if c.is_control() => {}
                c => text.push(c),
            },
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().take(MAX_TRANSCRIPT_CHARS).collect();
    let spoken: String = text
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let words: Vec<&str> = spoken.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let plain = words.join(" ");
    if VIDEO_ENDINGS.contains(&plain.as_str())
        || plain.contains("amara org")
        || plain.contains("amaraorg")
        || plain.starts_with("subtitles by")
        || (speech_seconds < 0.5 && NOISE_WORDS.contains(&plain.as_str()))
    {
        return None;
    }
    // In an invented sentence the small words look sure and the words that matter do not. A real
    // one-word answer can be in between, so that alone does not drop it: it is shown to check.
    let only_a_noise_word = sure.high == 0 && NOISE_WORDS.contains(&plain.as_str());
    if sure.low > sure.high || (sure.medium > 0 && only_a_noise_word) {
        return None;
    }
    // Fast speech is about 20 letters a second. Far more text than sound was made up.
    let letters = count_f32(spoken.chars().filter(|c| c.is_alphanumeric()).count());
    if letters > 12.0 + 35.0 * speech_seconds || is_a_loop(&words) {
        return None;
    }
    Some(text)
}

/// True when the same few words repeat over and over, another known way the models fail.
fn is_a_loop(words: &[&str]) -> bool {
    (2..=12).any(|len| {
        words.len() >= len * 4
            && words
                .chunks_exact(len)
                .take(words.len() / len)
                .all(|chunk| chunk == &words[..len])
    })
}

/// A recording program already on the system.
///
/// - Linux: `pw-record` (`PipeWire`), then `arecord` (ALSA). Most desktops have one.
/// - macOS: `sox`, then `ffmpeg`. The system has no command-line recorder.
/// - Windows: `sox`. The system has no command-line recorder.
///
/// Each writes raw samples to a pipe, so stopping is exact and no file is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorder {
    /// `PipeWire` `pw-record`.
    PwRecord,
    /// ALSA `arecord`.
    Arecord,
    /// `SoX`, using the default input.
    Sox,
    /// `ffmpeg` with the macOS default input.
    FfmpegMac,
}

impl Recorder {
    /// Recorders to try on this system, best first.
    #[must_use]
    pub const fn candidates() -> &'static [Self] {
        if cfg!(target_os = "macos") {
            &[Self::Sox, Self::FfmpegMac]
        } else if cfg!(windows) {
            &[Self::Sox]
        } else {
            &[Self::PwRecord, Self::Arecord, Self::Sox]
        }
    }

    /// Program name.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::PwRecord => "pw-record",
            Self::Arecord => "arecord",
            Self::Sox => "sox",
            Self::FfmpegMac => "ffmpeg",
        }
    }

    /// Arguments that write raw 16 kHz mono 16-bit samples to standard output.
    #[must_use]
    pub const fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::PwRecord => &[
                "--raw",
                "--rate",
                "16000",
                "--channels",
                "1",
                "--format",
                "s16",
                "-",
            ],
            Self::Arecord => &[
                "-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1", "-",
            ],
            Self::Sox if cfg!(windows) => &[
                "-q",
                "-t",
                "waveaudio",
                "default",
                "-t",
                "raw",
                "-r",
                "16000",
                "-c",
                "1",
                "-b",
                "16",
                "-e",
                "signed-integer",
                "-L",
                "-",
            ],
            Self::Sox => &[
                "-q",
                "-d",
                "-t",
                "raw",
                "-r",
                "16000",
                "-c",
                "1",
                "-b",
                "16",
                "-e",
                "signed-integer",
                "-L",
                "-",
            ],
            Self::FfmpegMac => &[
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "avfoundation",
                "-i",
                ":default",
                "-ar",
                "16000",
                "-ac",
                "1",
                "-f",
                "s16le",
                "-",
            ],
        }
    }

    const fn install_help() -> &'static str {
        if cfg!(target_os = "macos") {
            "No recording program was found. Install SoX (brew install sox), then try again."
        } else if cfg!(windows) {
            "No recording program was found. Install SoX and put sox.exe on your PATH, then try again."
        } else {
            "No recording program was found. Install pw-record (PipeWire) or arecord (alsa-utils), then try again."
        }
    }
}

/// A recording in progress. Dropping it stops the recorder and forgets the audio.
#[derive(Debug)]
pub struct Recording {
    child: Child,
    reader: Option<thread::JoinHandle<()>>,
    bytes: Arc<Mutex<Vec<u8>>>,
    level: Arc<AtomicU32>,
    full: Arc<AtomicBool>,
    complaint: Option<thread::JoinHandle<Vec<u8>>>,
}

impl Recording {
    /// Starts the first recorder on this system that works.
    ///
    /// Call this only for a deliberate press. `seconds` is capped at [`MAX_RECORD_SECONDS`].
    ///
    /// # Errors
    ///
    /// Returns [`ListenError::NoRecorder`] with what to install or what went wrong.
    pub fn start(seconds: u32) -> Result<Self, ListenError> {
        let mut problem = None;
        for recorder in Recorder::candidates() {
            let Some(program) = find_in_path(recorder.program()) else {
                continue;
            };
            let mut cmd = Command::new(program);
            cmd.args(recorder.arguments());
            match Self::start_command(cmd, seconds) {
                Ok(recording) => return Ok(recording),
                Err(err) => problem = Some(err),
            }
        }
        Err(problem.unwrap_or_else(|| ListenError::NoRecorder(Recorder::install_help().to_owned())))
    }

    /// Starts one command that writes raw 16 kHz mono 16-bit samples to its standard output.
    ///
    /// # Errors
    ///
    /// Returns [`ListenError::NoRecorder`] when it cannot start or stops at once.
    pub fn start_command(mut cmd: Command, seconds: u32) -> Result<Self, ListenError> {
        let name = Path::new(cmd.get_program())
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        strip_api_key_env(&mut cmd);
        hide_console(&mut cmd);
        let failed = |why: &str| {
            ListenError::NoRecorder(format!(
                "The microphone could not be opened with {name}: {why}"
            ))
        };
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| failed(&err.to_string()))?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            stop_child(&mut child);
            return Err(failed("it did not start properly."));
        };
        let limit = SAMPLE_RATE as usize * 2 * seconds.clamp(1, MAX_RECORD_SECONDS) as usize;
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let level = Arc::new(AtomicU32::new(0));
        let full = Arc::new(AtomicBool::new(false));
        let reader = {
            let (bytes, level, full) = (Arc::clone(&bytes), Arc::clone(&level), Arc::clone(&full));
            thread::spawn(move || collect_samples(stdout, limit, &bytes, &level, &full))
        };
        let mut recording = Self {
            child,
            reader: Some(reader),
            bytes,
            level,
            full,
            complaint: Some(read_in_background(stderr)),
        };
        // A missing microphone ends the program at once. Say so now, not after the person spoke.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(300) {
            if recording.byte_count() > 0 {
                break;
            }
            if recording.child.try_wait()?.is_some() && recording.byte_count() == 0 {
                let why = recording
                    .complaint
                    .take()
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                return Err(failed(&reason(&why, false)));
            }
            thread::sleep(POLL);
        }
        Ok(recording)
    }

    fn byte_count(&self) -> usize {
        self.bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Seconds recorded so far.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        count_f32(self.byte_count()) / count_f32(SAMPLE_RATE as usize * 2)
    }

    /// Current loudness from 0 (silent) to 1, so the person can see they are being heard.
    #[must_use]
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// True when the time limit was reached or the recorder stopped by itself.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.full.load(Ordering::Acquire)
            || self
                .reader
                .as_ref()
                .is_none_or(thread::JoinHandle::is_finished)
    }

    /// Stops the recorder and returns what was recorded.
    #[must_use]
    pub fn stop(mut self) -> Audio {
        self.shut_down();
        let bytes = std::mem::take(&mut *self.bytes.lock().unwrap_or_else(PoisonError::into_inner));
        Audio {
            sample_rate: SAMPLE_RATE,
            samples: bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect(),
        }
    }

    fn shut_down(&mut self) {
        stop_child(&mut self.child);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.shut_down();
    }
}

fn collect_samples<R: Read>(
    mut source: R,
    limit: usize,
    bytes: &Mutex<Vec<u8>>,
    level: &AtomicU32,
    full: &AtomicBool,
) {
    let mut chunk = [0u8; 2048];
    loop {
        let Ok(n @ 1..) = source.read(&mut chunk) else {
            return;
        };
        let samples: Vec<i16> = chunk[..n]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let loud = ((level_db(&samples) + 60.0) / 50.0).clamp(0.0, 1.0);
        level.store(loud.to_bits(), Ordering::Relaxed);
        let mut held = bytes.lock().unwrap_or_else(PoisonError::into_inner);
        let room = limit - held.len();
        held.extend_from_slice(&chunk[..n.min(room)]);
        if held.len() == limit {
            // Returning closes the pipe, which ends the recorder.
            full.store(true, Ordering::Release);
            return;
        }
    }
}

/// Usage line for `homeworky listen`.
pub const LISTEN_USAGE: &str = "usage: homeworky listen (--file <speech.wav> | --record [--seconds <n>]) [--model <ggml-model.bin>] [--whisper-bin <path>] [--language <en>] [--remember]";

#[derive(Debug, Default)]
struct ListenArgs {
    file: Option<PathBuf>,
    record: bool,
    seconds: Option<u32>,
    model: Option<PathBuf>,
    binary: Option<PathBuf>,
    language: String,
    remember: bool,
}

impl ListenArgs {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut rest = args.iter();
        while let Some(flag) = rest.next() {
            match flag.as_str() {
                "--record" => parsed.record = true,
                "--remember" => parsed.remember = true,
                "--file" | "--seconds" | "--model" | "--whisper-bin" | "--language" => {
                    let value = rest
                        .next()
                        .ok_or_else(|| format!("error: missing value for {flag}"))?;
                    match flag.as_str() {
                        "--file" => parsed.file = Some(value.into()),
                        "--model" => parsed.model = Some(value.into()),
                        "--whisper-bin" => parsed.binary = Some(value.into()),
                        "--language" => parsed.language.clone_from(value),
                        _ => {
                            parsed.seconds = Some(
                                value
                                    .parse()
                                    .ok()
                                    .filter(|n| (1..=MAX_RECORD_SECONDS).contains(n))
                                    .ok_or_else(|| {
                                        format!("error: --seconds takes 1 to {MAX_RECORD_SECONDS}")
                                    })?,
                            );
                        }
                    }
                }
                other => return Err(format!("error: unknown flag '{other}'\n{LISTEN_USAGE}")),
            }
        }
        if parsed.file.is_some() == parsed.record || (parsed.seconds.is_some() && !parsed.record) {
            return Err(LISTEN_USAGE.to_owned());
        }
        Ok(parsed)
    }
}

/// Runs `homeworky listen`. The transcript goes to standard output and everything else to
/// standard error, so it can be piped only on purpose.
pub(crate) fn run_listen_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match ListenArgs::parse(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "{msg}");
            return 2;
        }
    };
    match listen(data_dir, &parsed, stderr) {
        Ok(text) => {
            let _ = writeln!(stdout, "{text}");
            let _ = writeln!(
                stderr,
                "Check this before you use it. Speech tools mishear names and numbers."
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn listen<E: Write>(
    data_dir: &DataDir,
    args: &ListenArgs,
    stderr: &mut E,
) -> Result<String, ListenError> {
    let refused = |err: crate::retention::RetentionError| ListenError::Refused(err.to_string());
    let mut config = Config::load_or_default(data_dir).map_err(refused)?;
    let saved_tool = config.speech_tool.as_deref().map(Path::new);
    let saved_model = config.speech_model.as_deref().map(Path::new);
    // Check the setup first, so nobody talks to a program that is not there.
    let tool = SpeechTool::resolve(
        args.binary.as_deref().or(saved_tool),
        args.model.as_deref().or(saved_model),
        &args.language,
    )?;
    if args.remember {
        // Save the full path, so it still works from another folder.
        let full = |p: &Path| std::path::absolute(p).map(|p| p.to_string_lossy().into_owned());
        config.speech_model = Some(full(&tool.model)?);
        if let Some(binary) = &args.binary {
            config.speech_tool = Some(full(binary)?);
        }
        config.save(data_dir).map_err(refused)?;
    }
    let audio = if let Some(path) = &args.file {
        Audio::read_wav(path)?
    } else {
        let seconds = args.seconds.unwrap_or(10);
        let recording = Recording::start(seconds)?;
        let _ = writeln!(stderr, "Listening for {seconds} seconds. Talk now.");
        while !recording.is_over() {
            thread::sleep(POLL);
        }
        let _ = writeln!(stderr, "Stopped listening.");
        recording.stop()
    };
    tool.transcribe(&audio, &AtomicBool::new(false))
}
