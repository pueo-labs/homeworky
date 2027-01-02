//! Push to talk in the desktop app, driven headlessly with a stand-in microphone and speech
//! tool. No test here opens a real microphone or makes a sound.
//!
//! Set `HOMEWORKY_GUI_SHOTS=<dir>` to keep the captures and look at them.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::listen::{Audio, ListenError, SpeechTool};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::retention::Config;
use homeworky::schema::QuestionsFile;
use homeworky_gui::voice::{LiveRecording, SystemVoice, VoiceBackend, phase, target};
use homeworky_gui::{GuiState, MainWindow, headless_software_window, wire_callbacks};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel};

static SEQ: AtomicU64 = AtomicU64::new(1);

/// What the stand-in tool says it heard.
#[derive(Clone, Copy, Debug)]
enum Hears {
    Words(&'static str),
    Nothing,
    /// Works until cancelled.
    Forever,
}

#[derive(Debug)]
struct FakeVoice {
    hears: Mutex<Hears>,
    live: Arc<AtomicUsize>,
    started: AtomicUsize,
    cancelled: Arc<AtomicBool>,
    language: Mutex<String>,
    /// The recorder stops by itself, as at the time limit.
    runs_out: AtomicBool,
    /// The microphone cannot be opened.
    broken: AtomicBool,
}

#[derive(Debug)]
struct FakeRecording {
    live: Arc<AtomicUsize>,
    over: bool,
}

impl Drop for FakeRecording {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

impl LiveRecording for FakeRecording {
    fn seconds(&self) -> f32 {
        3.4
    }
    fn level(&self) -> f32 {
        0.6
    }
    fn is_over(&self) -> bool {
        self.over
    }
    fn stop(self: Box<Self>) -> Audio {
        Audio {
            sample_rate: 16_000,
            samples: vec![0; 160],
        }
    }
}

impl VoiceBackend for FakeVoice {
    fn prepare(&self, _: &DataDir, language: &str) -> Result<SpeechTool, ListenError> {
        language.clone_into(&mut self.language.lock().expect("lock"));
        Ok(SpeechTool {
            binary: "unused".into(),
            model: "unused".into(),
            language: language.into(),
        })
    }
    fn record(&self) -> Result<Box<dyn LiveRecording>, ListenError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(ListenError::NoRecorder("the microphone is busy".into()));
        }
        self.started.fetch_add(1, Ordering::SeqCst);
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeRecording {
            live: Arc::clone(&self.live),
            over: self.runs_out.load(Ordering::SeqCst),
        }))
    }
    fn transcribe(
        &self,
        _: &SpeechTool,
        _: &Audio,
        cancel: &AtomicBool,
    ) -> Result<String, ListenError> {
        let hears = *self.hears.lock().expect("lock");
        match hears {
            Hears::Words(text) => Ok(text.into()),
            Hears::Nothing => Err(ListenError::NothingHeard),
            Hears::Forever => {
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                self.cancelled.store(true, Ordering::SeqCst);
                Err(ListenError::Cancelled)
            }
        }
    }
}

struct Desk {
    root: PathBuf,
    data: DataDir,
    win: MainWindow,
    fake: Arc<FakeVoice>,
}

impl Desk {
    fn new(hears: Hears) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("homeworky-gui-voice-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let data = DataDir::new(&root);
        let profile = Profile {
            id: "sam".into(),
            name: "Sam".into(),
            level: EducationLevel::Grade(1),
            language: "es".into(),
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: "counting".into(),
                sources: vec![IntakeSource::PastedText {
                    label: "prompt.txt".into(),
                    content: "Explain how many apples are in the basket.".into(),
                }],
                explicit_date: None,
                level_override: None,
                today: CivilDate {
                    year: 2027,
                    month: 1,
                    day: 1,
                },
            },
        )
        .expect("intake");
        let fake = Arc::new(FakeVoice {
            hears: Mutex::new(hears),
            live: Arc::default(),
            started: AtomicUsize::new(0),
            cancelled: Arc::default(),
            language: Mutex::default(),
            runs_out: AtomicBool::default(),
            broken: AtomicBool::default(),
        });
        let mut state = GuiState::load(data.clone());
        state.voice.backend = Arc::clone(&fake) as Arc<dyn VoiceBackend>;
        let window = headless_software_window();
        let win = MainWindow::new().expect("window");
        window.set_size(PhysicalSize::new(1280, 800));
        let state = Arc::new(Mutex::new(state));
        state.lock().expect("lock").sync_to_window(&win);
        wire_callbacks(&win, &state);
        win.set_draft_profile_id("sam".into());
        win.set_theme_mode(1);
        win.show().expect("show");
        Self {
            root,
            data,
            win,
            fake,
        }
    }

    /// Ticks the panel until it leaves the "writing down" state.
    fn wait(&self) {
        let started = Instant::now();
        while self.win.get_voice_phase() == phase::WORKING {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "never finished"
            );
            std::thread::sleep(Duration::from_millis(5));
            self.win.invoke_voice_tick();
        }
    }

    fn live(&self) -> usize {
        self.fake.live.load(Ordering::SeqCst)
    }

    fn capture(&self, name: &str, width: u32) {
        let window = headless_software_window();
        window.set_size(PhysicalSize::new(width, 800));
        slint::platform::update_timers_and_animations();
        self.win.window().request_redraw();
        let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * 800) as usize];
        window.draw_if_needed(|r| {
            r.render(&mut pixels, width as usize);
        });
        if let Some(dir) = std::env::var_os("HOMEWORKY_GUI_SHOTS") {
            let dir = PathBuf::from(dir);
            fs::create_dir_all(&dir).expect("shots dir");
            let file = fs::File::create(dir.join(format!("{name}-{width}.png"))).expect("png");
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, 800);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let raw: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            enc.write_header()
                .expect("header")
                .write_image_data(&raw)
                .expect("pixels");
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.win.hide();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_wrong_word_is_fixed_before_it_is_used_and_nothing_is_submitted() {
    let d = Desk::new(Hears::Words("There are four apples"));
    d.win.set_workspace_mode(1);
    d.win.set_draft_prompt("Count the apples.".into());
    d.capture("voice-idle", 1280);
    assert_eq!(
        d.fake.started.load(Ordering::SeqCst),
        0,
        "no press, no recording"
    );

    d.win.invoke_voice_press(target::ASSIGNMENT);
    assert_eq!(d.win.get_voice_phase(), phase::LISTENING);
    assert_eq!(d.live(), 1);
    d.win.invoke_voice_tick();
    assert_eq!(d.win.get_voice_seconds(), 3);
    // A short press leaves the microphone on until the next press.
    d.win.invoke_voice_release();
    assert_eq!(d.win.get_voice_phase(), phase::LISTENING);
    for width in [640, 1280] {
        d.capture("voice-listening", width);
    }
    d.win.invoke_voice_press(target::ASSIGNMENT);
    assert_eq!(
        d.live(),
        0,
        "the microphone is off as soon as it is stopped"
    );
    d.wait();

    assert_eq!(d.win.get_voice_phase(), phase::REVIEW);
    assert_eq!(d.win.get_voice_transcript(), "There are four apples");
    assert_eq!(
        d.win.get_draft_prompt(),
        "Count the apples.",
        "not used yet"
    );
    assert_eq!(
        *d.fake.language.lock().expect("lock"),
        "es",
        "the profile's language"
    );
    for width in [640, 1280] {
        d.capture("voice-review", width);
    }

    d.win.set_voice_transcript("There are five apples".into());
    d.win.invoke_voice_use();
    assert_eq!(
        d.win.get_draft_prompt(),
        "Count the apples.\nThere are five apples"
    );
    assert_eq!(d.win.get_voice_phase(), phase::IDLE);
    assert_eq!(d.win.get_workspace_mode(), 1, "still on the form");
    assert!(!d.win.get_is_cooking(), "nothing started");
}

#[test]
fn holding_the_button_stops_on_release() {
    let d = Desk::new(Hears::Words("make it shorter"));
    d.win.invoke_voice_press(target::CHANGE);
    std::thread::sleep(Duration::from_millis(650));
    d.win.invoke_voice_release();
    assert_eq!(d.live(), 0);
    d.wait();
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_retune_input(), "make it shorter");
    assert!(
        !d.win.get_is_cooking(),
        "a change request waits for its own button"
    );
}

#[test]
fn the_talk_button_itself_starts_and_stops_with_a_pointer() {
    let d = Desk::new(Hears::Words("hello"));
    d.win.set_workspace_mode(0);
    d.win.set_job_tab(3);
    d.capture("voice-quiz", 1280);
    let button = PointerEventButton::Left;
    let press = |down: bool, x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        d.win.window().dispatch_event(if down {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    };
    // Look for the button by pressing; only Talk turns the microphone on.
    let mut found = None;
    'search: for y in (110_u16..420).step_by(12) {
        for x in (240_u16..1270).step_by(20) {
            press(true, f32::from(x), f32::from(y));
            if d.win.get_voice_phase() == phase::LISTENING {
                found = Some((f32::from(x), f32::from(y)));
                break 'search;
            }
            press(false, f32::from(x), f32::from(y));
            d.win.set_workspace_mode(0);
            d.win.set_job_tab(3);
            d.win.set_show_about_modal(false);
            d.win.set_show_buddy_picker_modal(false);
        }
    }
    let (x, y) = found.expect("a Talk button on the quiz page");
    assert_eq!(d.win.get_voice_target(), target::QUIZ);
    std::thread::sleep(Duration::from_millis(650));
    press(false, x, y);
    assert_eq!(d.live(), 0);
    d.wait();
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_quiz_user_input(), "hello");
    assert_eq!(
        d.win.get_quiz_feedback(),
        "",
        "not checked until the person asks"
    );
}

#[test]
fn a_spoken_answer_goes_to_the_first_open_question_but_is_not_saved() {
    let d = Desk::new(Hears::Words("Science"));
    d.win.set_workspace_mode(0);
    d.win.set_job_tab(1);
    d.capture("voice-answer", 1280);
    d.win.invoke_voice_press(target::ANSWER);
    d.win.invoke_voice_stop();
    d.wait();
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_question_answer_text(), "Science");
    let id = d.win.get_question_answer_id();
    assert!(!id.is_empty());
    let questions = || {
        let layout = d.data.job("counting").expect("job");
        QuestionsFile::read_from_file(&layout.questions_path()).expect("questions")
    };
    assert!(questions().questions.iter().all(|q| q.answer.is_none()));
    d.win
        .invoke_submit_question_answer(id, d.win.get_question_answer_text());
    assert_eq!(questions().questions[0].answer.as_deref(), Some("Science"));
}

#[test]
fn silence_gives_a_message_and_no_words() {
    let d = Desk::new(Hears::Nothing);
    d.win.set_workspace_mode(1);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_stop();
    d.wait();
    assert_eq!(d.win.get_voice_phase(), phase::PROBLEM);
    assert!(
        d.win
            .get_voice_message()
            .contains("did not hear clear words")
    );
    d.capture("voice-nothing", 640);
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_draft_prompt(), "");
}

#[test]
fn cancel_turns_everything_off() {
    let d = Desk::new(Hears::Forever);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_cancel();
    assert_eq!((d.live(), d.win.get_voice_phase()), (0, phase::IDLE));

    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_stop();
    assert_eq!(d.win.get_voice_phase(), phase::WORKING);
    d.win.invoke_voice_cancel();
    let started = Instant::now();
    while !d.fake.cancelled.load(Ordering::SeqCst) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the tool was not told to stop"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    d.win.invoke_voice_tick();
    assert_eq!(d.win.get_voice_phase(), phase::IDLE);
}

#[test]
fn opening_another_assignment_drops_words_meant_for_this_one() {
    let d = Desk::new(Hears::Words("seven"));
    d.win.invoke_voice_press(target::ANSWER);
    d.win.invoke_voice_stop();
    d.wait();
    assert_eq!(d.win.get_voice_phase(), phase::REVIEW);
    d.win.invoke_select_job(0);
    assert_eq!(d.win.get_voice_phase(), phase::IDLE);
    assert_eq!(d.win.get_voice_transcript(), "");
}

#[test]
fn a_missing_speech_tool_opens_the_setup_panel_and_a_network_address_is_refused() {
    let d = Desk::new(Hears::Nothing);
    // The real backend, pointed at a program that is not there.
    let mut config = Config::load_or_default(&d.data).expect("config");
    config.speech_tool = Some(d.root.join("gone").display().to_string());
    config.save(&d.data).expect("save");
    let state = Arc::new(Mutex::new(GuiState::load(d.data.clone())));
    wire_callbacks(&d.win, &state);

    d.win.invoke_voice_press(target::ASSIGNMENT);
    assert_eq!(d.win.get_voice_phase(), phase::SETUP);
    let message = d.win.get_voice_message();
    assert!(
        message.contains("was not found") && message.contains("whisper.cpp"),
        "{message}"
    );
    for width in [640, 1280] {
        d.capture("voice-setup", width);
    }

    let tool = d.root.join("whisper-cli");
    let model = d.root.join("ggml-base.bin");
    fs::write(&tool, "x").expect("tool");
    fs::write(&model, b"lmgg-and-the-rest").expect("model");
    d.win.set_voice_tool_path(tool.display().to_string().into());
    d.win
        .set_voice_model_path("https://example.com/ggml-base.bin".into());
    d.win.invoke_voice_save_setup();
    assert!(d.win.get_voice_message().contains("network address"));
    assert_eq!(
        Config::load_or_default(&d.data)
            .expect("config")
            .speech_model,
        None
    );

    d.win
        .set_voice_model_path(model.display().to_string().into());
    d.win.invoke_voice_save_setup();
    assert_eq!(d.win.get_voice_phase(), phase::IDLE);
    let saved = Config::load_or_default(&d.data).expect("config");
    assert_eq!(saved.speech_model, Some(model.display().to_string()));

    // With both files chosen the real backend is ready, and silence never reaches the program.
    let ready = SystemVoice.prepare(&d.data, "es").expect("ready");
    assert_eq!((ready.language.as_str(), &ready.model), ("es", &model));
    let silence = Audio {
        sample_rate: 16_000,
        samples: vec![0; 16_000],
    };
    assert!(matches!(
        SystemVoice.transcribe(&ready, &silence, &AtomicBool::new(false)),
        Err(ListenError::NothingHeard)
    ));
}

#[test]
fn the_time_limit_stops_the_microphone_and_keeps_the_words() {
    let d = Desk::new(Hears::Words("a long story"));
    d.fake.runs_out.store(true, Ordering::SeqCst);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_tick();
    assert_eq!(d.live(), 0);
    d.wait();
    assert_eq!(d.win.get_voice_transcript(), "a long story");

    d.win.set_voice_transcript("  ".into());
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_voice_phase(), phase::REVIEW);
    assert!(d.win.get_voice_message().contains("no words"));
}

#[test]
fn a_busy_microphone_says_so_and_settings_stay_reachable() {
    let d = Desk::new(Hears::Nothing);
    d.fake.broken.store(true, Ordering::SeqCst);
    d.win.invoke_voice_press(target::QUIZ);
    assert_ne!(d.win.get_voice_phase(), phase::LISTENING);
    assert!(d.win.get_voice_message().contains("the microphone is busy"));
    d.win.invoke_voice_open_setup();
    assert_eq!(d.win.get_voice_phase(), phase::SETUP);
    assert!(d.win.get_voice_message().contains("whisper.cpp"));
}
