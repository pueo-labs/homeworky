//! Push to talk in the desktop app: record, write down, let the person check, then fill a box.
//!
//! The speech work lives in [`homeworky::listen`]. This module holds the small state machine
//! between the Talk buttons and the panel that shows what was heard. Nothing here submits
//! anything: "Use this" only puts words in the box the person pressed Talk beside.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use homeworky::listen::{Audio, ListenError, MAX_RECORD_SECONDS, Recording, SpeechTool};
use homeworky::paths::DataDir;
use homeworky::read_aloud::{LocalTtsBackend, SpeechSegment, detect_local_tts, speak_local};
use homeworky::retention::Config;
use slint::{ComponentHandle, SharedString};

use crate::{GuiState, MainWindow, lock_state};

/// Panel states, matching `voice-phase` in `app.slint`.
pub mod phase {
    /// Nothing going on.
    pub const IDLE: i32 = 0;
    /// The microphone is on.
    pub const LISTENING: i32 = 1;
    /// The speech tool is writing down what was said.
    pub const WORKING: i32 = 2;
    /// The words are on screen to check and edit.
    pub const REVIEW: i32 = 3;
    /// Something went wrong, in plain words.
    pub const PROBLEM: i32 = 4;
    /// The speech tool or its model still has to be chosen.
    pub const SETUP: i32 = 5;
}

/// The box a transcript is meant for, matching `voice-target` in `app.slint`.
pub mod target {
    /// The assignment prompt on the New Assignment page.
    pub const ASSIGNMENT: i32 = 1;
    /// The answer to an open question.
    pub const ANSWER: i32 = 2;
    /// A change request for a finished draft.
    pub const CHANGE: i32 = 3;
    /// A Quiz Me answer.
    pub const QUIZ: i32 = 4;
}

/// Holding the button at least this long means "stop when I let go". A shorter press leaves
/// the microphone on until the next press, for people who cannot hold a button down.
const HOLD: Duration = Duration::from_millis(600);

/// A recording in progress.
pub trait LiveRecording: Debug + Send {
    /// Seconds so far.
    fn seconds(&self) -> f32;
    /// Loudness from 0 to 1.
    fn level(&self) -> f32;
    /// True at the time limit, or when the recorder stopped by itself.
    fn is_over(&self) -> bool;
    /// Stops and returns the audio.
    fn stop(self: Box<Self>) -> Audio;
}

impl LiveRecording for Recording {
    fn seconds(&self) -> f32 {
        self.seconds()
    }
    fn level(&self) -> f32 {
        self.level()
    }
    fn is_over(&self) -> bool {
        self.is_over()
    }
    fn stop(self: Box<Self>) -> Audio {
        (*self).stop()
    }
}

/// The microphone and speech tool. Tests use a stand-in, so they never touch either.
pub trait VoiceBackend: Debug + Send + Sync {
    /// Checks the speech tool and model before the microphone is opened.
    ///
    /// # Errors
    ///
    /// Returns what is missing or refused.
    fn prepare(&self, data_dir: &DataDir, language: &str) -> Result<SpeechTool, ListenError>;
    /// Opens the microphone.
    ///
    /// # Errors
    ///
    /// Returns why it could not be opened.
    fn record(&self) -> Result<Box<dyn LiveRecording>, ListenError>;
    /// Writes down what was said.
    ///
    /// # Errors
    ///
    /// Returns why there is no text.
    fn transcribe(
        &self,
        tool: &SpeechTool,
        audio: &Audio,
        cancel: &AtomicBool,
    ) -> Result<String, ListenError>;
}

/// The real microphone and `whisper-cli`.
#[derive(Debug)]
pub struct SystemVoice;

impl VoiceBackend for SystemVoice {
    fn prepare(&self, data_dir: &DataDir, language: &str) -> Result<SpeechTool, ListenError> {
        let config = Config::load_or_default(data_dir)
            .map_err(|err| ListenError::Refused(err.to_string()))?;
        SpeechTool::resolve(
            config.speech_tool.as_deref().map(Path::new),
            config.speech_model.as_deref().map(Path::new),
            language,
        )
    }

    fn record(&self) -> Result<Box<dyn LiveRecording>, ListenError> {
        Ok(Box::new(Recording::start(MAX_RECORD_SECONDS)?))
    }

    fn transcribe(
        &self,
        tool: &SpeechTool,
        audio: &Audio,
        cancel: &AtomicBool,
    ) -> Result<String, ListenError> {
        tool.transcribe(audio, cancel)
    }
}

/// Where the background thread leaves its result.
type Outcome = Arc<Mutex<Option<Result<String, ListenError>>>>;

/// One press of a Talk button, from the microphone to the finished text.
#[derive(Debug, Default)]
struct Session {
    recording: Option<(Box<dyn LiveRecording>, SpeechTool, Instant)>,
    /// Set while the speech tool runs. Dropping the session cancels the work.
    work: Option<(Arc<AtomicBool>, Outcome)>,
}

impl Session {
    fn clear(&mut self) {
        self.recording = None;
        if let Some((cancel, _)) = self.work.take() {
            cancel.store(true, Ordering::Release);
        }
    }
}

/// Voice input state kept in [`GuiState`].
#[derive(Clone, Debug)]
pub struct VoiceDesk {
    /// Microphone and speech tool.
    pub backend: Arc<dyn VoiceBackend>,
    session: Arc<Mutex<Session>>,
}

impl Default for VoiceDesk {
    fn default() -> Self {
        Self {
            backend: Arc::new(SystemVoice),
            session: Arc::default(),
        }
    }
}

impl VoiceDesk {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, win: &MainWindow, data_dir: &DataDir, language: &str, for_box: i32) {
        let mut session = self.session();
        session.clear();
        win.set_voice_target(for_box);
        win.set_voice_transcript(SharedString::default());
        win.set_voice_message(SharedString::default());
        win.set_voice_seconds(0);
        win.set_voice_level(0.0);
        let pressed = Instant::now();
        let started = self
            .backend
            .prepare(data_dir, language)
            .and_then(|tool| Ok((self.backend.record()?, tool)));
        match started {
            Ok((recording, tool)) => {
                session.recording = Some((recording, tool, pressed));
                win.set_voice_phase(phase::LISTENING);
            }
            Err(err) => show_problem(win, data_dir, &err),
        }
    }

    fn finish(&self, win: &MainWindow) {
        let mut session = self.session();
        let Some((recording, tool, _)) = session.recording.take() else {
            return;
        };
        let audio = recording.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        session.work = Some((Arc::clone(&cancel), Arc::clone(&outcome)));
        drop(session);
        win.set_voice_phase(phase::WORKING);
        let backend = Arc::clone(&self.backend);
        std::thread::spawn(move || {
            let result = backend.transcribe(&tool, &audio, &cancel);
            *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
        });
    }

    /// Stops the microphone or the speech tool, forgets the audio and hides the panel.
    pub fn cancel(&self, win: &MainWindow) {
        self.session().clear();
        win.set_voice_transcript(SharedString::default());
        win.set_voice_message(SharedString::default());
        win.set_voice_phase(phase::IDLE);
    }

    fn tick(&self, win: &MainWindow, data_dir: &DataDir) {
        let mut session = self.session();
        if let Some((recording, _, _)) = &session.recording {
            #[allow(clippy::cast_possible_truncation)]
            win.set_voice_seconds(recording.seconds() as i32);
            win.set_voice_level(recording.level());
            if recording.is_over() {
                drop(session);
                self.finish(win);
            }
            return;
        }
        let done = session.work.as_ref().and_then(|(_, outcome)| {
            outcome
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
        });
        if let Some(result) = done {
            session.work = None;
            match result {
                Ok(text) => {
                    win.set_voice_transcript(SharedString::from(text));
                    win.set_voice_phase(phase::REVIEW);
                }
                Err(err) => show_problem(win, data_dir, &err),
            }
        }
    }
}

fn show_problem(win: &MainWindow, data_dir: &DataDir, err: &ListenError) {
    win.set_voice_message(SharedString::from(err.to_string()));
    if err.needs_setup() {
        show_setup(win, data_dir);
    } else {
        win.set_voice_phase(phase::PROBLEM);
    }
}

fn show_setup(win: &MainWindow, data_dir: &DataDir) {
    let config = Config::load_or_default(data_dir).unwrap_or_default();
    win.set_voice_tool_path(config.speech_tool.unwrap_or_default().into());
    win.set_voice_model_path(config.speech_model.unwrap_or_default().into());
    win.set_voice_phase(phase::SETUP);
}

fn save_setup(data_dir: &DataDir, tool: &str, model: &str) -> Result<(), ListenError> {
    let chosen = |raw: &str| (!raw.trim().is_empty()).then(|| PathBuf::from(raw.trim()));
    let (tool, model) = (chosen(tool), chosen(model));
    SpeechTool::resolve(tool.as_deref(), model.as_deref(), "en")?;
    let refused = |err: homeworky::retention::RetentionError| ListenError::Refused(err.to_string());
    let text = |path: Option<PathBuf>| path.map(|p| p.to_string_lossy().into_owned());
    let mut config = Config::load_or_default(data_dir).map_err(refused)?;
    config.speech_tool = text(tool);
    config.speech_model = text(model);
    config.save(data_dir).map_err(refused)
}

/// Language spoken by the person whose profile is in use.
fn spoken_language(guard: &GuiState, win: &MainWindow) -> String {
    let id = win.get_draft_profile_id();
    guard
        .profiles
        .iter()
        .find(|p| p.id == id.as_str())
        .or_else(|| guard.profiles.get(guard.selected_profile))
        .map_or_else(String::new, |p| p.language.clone())
}

/// Puts checked text into the box it was spoken for. The person still presses the button there.
fn use_transcript(guard: &GuiState, win: &MainWindow) {
    let said = win.get_voice_transcript().trim().to_owned();
    if said.is_empty() {
        win.set_voice_message("There are no words to use yet.".into());
        return;
    }
    let next = match win.get_voice_target() {
        target::ASSIGNMENT => {
            let before = win.get_draft_prompt().trim_end().to_owned();
            let joined = if before.is_empty() {
                said
            } else {
                format!("{before}\n{said}")
            };
            win.set_draft_prompt(joined.into());
            "Added to the assignment. Press Start Drafting when it is ready."
        }
        target::ANSWER => {
            if win.get_question_answer_id().trim().is_empty()
                && let Some(job) = guard.jobs.get(guard.selected_job)
                && let Some(open) = job.open_questions.iter().find(|q| q.answer.is_none())
            {
                win.set_question_answer_id(SharedString::from(&open.id));
            }
            win.set_question_answer_text(said.into());
            "Your answer is in the box. Check the question number, then press Save."
        }
        target::CHANGE => {
            win.set_retune_input(said.into());
            "Your change is in the box. Press Retune to use it."
        }
        target::QUIZ => {
            win.set_quiz_user_input(said.into());
            "Your answer is in the box. Press Check Answer to use it."
        }
        _ => return,
    };
    guard.voice.cancel(win);
    win.set_status_message(next.into());
}

/// Says `text` through the system voice without blocking the window.
pub(crate) fn say(guard: &GuiState, win: &MainWindow, text: &str) -> Result<(), &'static str> {
    let backend = detect_local_tts();
    if backend == LocalTtsBackend::Unavailable {
        return Err(
            "This computer has no voice installed. On Linux, install speech-dispatcher (spd-say).",
        );
    }
    let busy = Arc::clone(&guard.tts_busy);
    if busy.swap(true, Ordering::AcqRel) {
        return Err("Already reading. Wait for it to finish.");
    }
    let segment = SpeechSegment {
        text: text.to_owned(),
        pause_after_ms: 0,
    };
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let result = speak_local(&[segment], backend);
        busy.store(false, Ordering::Release);
        if let Err(err) = result {
            let _ = weak.upgrade_in_event_loop(move |w| {
                w.set_voice_message(SharedString::from(err.to_string()));
            });
        }
    });
    Ok(())
}

pub(crate) fn wire_voice_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    /// Connects one callback to a function of the state, the window and its arguments.
    macro_rules! wire {
        ($setter:ident, |$guard:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let (st, weak) = (Arc::clone(state), win.as_weak());
            win.$setter(move |$($arg),*| {
                if let Some($w) = weak.upgrade() {
                    let $guard = lock_state(&st);
                    $body;
                }
            });
        }};
    }

    wire!(on_voice_press, |guard, w, for_box| {
        if w.get_voice_phase() == phase::LISTENING {
            guard.voice.finish(&w);
        } else {
            let language = spoken_language(&guard, &w);
            guard.voice.begin(&w, &guard.data_dir, &language, for_box);
        }
    });
    wire!(on_voice_release, |guard, w| {
        let held = matches!(
            &guard.voice.session().recording,
            Some((_, _, pressed)) if pressed.elapsed() >= HOLD
        );
        if held {
            guard.voice.finish(&w);
        }
    });
    wire!(on_voice_stop, |guard, w| guard.voice.finish(&w));
    wire!(on_voice_cancel, |guard, w| guard.voice.cancel(&w));
    wire!(on_voice_tick, |guard, w| guard
        .voice
        .tick(&w, &guard.data_dir));
    wire!(on_voice_use, |guard, w| use_transcript(&guard, &w));
    wire!(on_voice_read_back, |guard, w| {
        let text = w.get_voice_transcript();
        if let Err(why) = say(&guard, &w, text.as_str()) {
            w.set_voice_message(why.into());
        }
    });
    wire!(on_voice_open_setup, |guard, w| {
        w.set_voice_message(homeworky::listen::SETUP_HELP.into());
        show_setup(&w, &guard.data_dir);
    });
    wire!(on_voice_save_setup, |guard, w| {
        let (tool, model) = (w.get_voice_tool_path(), w.get_voice_model_path());
        match save_setup(&guard.data_dir, &tool, &model) {
            Ok(()) => {
                guard.voice.cancel(&w);
                w.set_status_message("Voice input is ready. Hold Talk and speak.".into());
            }
            Err(err) => w.set_voice_message(SharedString::from(err.to_string())),
        }
    });
    {
        // No state lock here: the file window stays open as long as the person likes.
        let weak = win.as_weak();
        win.on_voice_browse_model(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Choose a speech model")
                .add_filter("whisper.cpp model", &["bin"])
                .pick_file();
            if let (Some(path), Some(w)) = (picked, weak.upgrade()) {
                w.set_voice_model_path(SharedString::from(path.to_string_lossy().as_ref()));
            }
        });
    }
}
