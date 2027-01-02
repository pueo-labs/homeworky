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
use homeworky::listen::{Audio, ListenError, SpeechTool, Transcript};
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
    /// Hears words but is not sure of them.
    Unsure(&'static str),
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
    /// How long the recorder needs to stop.
    stop_takes: Mutex<Duration>,
    /// The microphone cannot be opened.
    broken: AtomicBool,
}

#[derive(Debug)]
struct FakeRecording {
    live: Arc<AtomicUsize>,
    over: bool,
    stop_takes: Duration,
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
        std::thread::sleep(self.stop_takes);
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
            stop_takes: *self.stop_takes.lock().expect("lock"),
        }))
    }
    fn transcribe(
        &self,
        _: &SpeechTool,
        _: &Audio,
        cancel: &AtomicBool,
    ) -> Result<Transcript, ListenError> {
        let hears = *self.hears.lock().expect("lock");
        match hears {
            Hears::Words(text) => Ok(Transcript {
                text: text.into(),
                unsure: false,
            }),
            Hears::Unsure(text) => Ok(Transcript {
                text: text.into(),
                unsure: true,
            }),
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
    state: Arc<Mutex<GuiState>>,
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
            stop_takes: Mutex::default(),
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
            state,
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

    /// Shows the page with the box for `place`.
    fn open(&self, place: i32) {
        let (mode, tab) = match place {
            target::ASSIGNMENT => (1, 0),
            target::QUIZ => (0, 3),
            _ => (0, 1),
        };
        self.win.set_workspace_mode(mode);
        self.win.set_job_tab(tab);
    }

    /// Talks into one box until the words are on screen.
    fn say_into(&self, place: i32) {
        self.open(place);
        self.win.invoke_voice_press(place);
        assert_eq!(self.win.get_voice_phase(), phase::LISTENING);
        self.win.invoke_voice_stop();
        self.wait();
    }

    /// "Use This" must change no box and keep the words.
    fn refuses(&self, words: &str) {
        self.win.invoke_voice_use();
        assert_eq!(self.win.get_voice_phase(), phase::REVIEW, "words stay");
        assert_eq!(self.win.get_voice_transcript(), words);
        let why = self.win.get_voice_message();
        assert!(why.starts_with("These words were for"), "{why}");
    }

    /// The microphone goes off at the next tick, and the words already said are kept.
    fn stops_by_itself(&self) {
        assert_eq!(self.win.get_voice_phase(), phase::LISTENING);
        self.win.invoke_voice_tick();
        assert_ne!(self.win.get_voice_phase(), phase::LISTENING);
        self.wait();
        assert_eq!(self.live(), 0);
        assert!(self.win.get_voice_message().contains("stopped listening"));
    }

    fn live(&self) -> usize {
        self.fake.live.load(Ordering::SeqCst)
    }

    fn capture(&self, name: &str, width: u32) -> Vec<Rgb8Pixel> {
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
        pixels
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
    d.wait();
    assert_eq!(d.live(), 0, "the microphone is off");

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
    d.open(target::CHANGE);
    d.win.set_retune_input("Calmer intro.".into());
    d.win.invoke_voice_press(target::CHANGE);
    std::thread::sleep(Duration::from_millis(650));
    d.win.invoke_voice_release();
    d.wait();
    assert_eq!(d.live(), 0);
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_retune_input(), "Calmer intro. make it shorter");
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
    d.wait();
    assert_eq!(d.live(), 0);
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
    d.open(target::ASSIGNMENT);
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
    d.open(target::ASSIGNMENT);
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
fn a_missing_speech_tool_opens_the_setup_panel_and_a_network_address_is_refused() {
    let d = Desk::new(Hears::Nothing);
    d.open(target::ASSIGNMENT);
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
    d.open(target::ASSIGNMENT);
    d.fake.runs_out.store(true, Ordering::SeqCst);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_tick();
    d.wait();
    assert_eq!(d.live(), 0);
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
    d.open(target::QUIZ);
    d.win.invoke_voice_press(target::QUIZ);
    assert_ne!(d.win.get_voice_phase(), phase::LISTENING);
    assert!(d.win.get_voice_message().contains("the microphone is busy"));
    d.win.invoke_voice_open_setup();
    assert_eq!(d.win.get_voice_phase(), phase::SETUP);
    assert!(d.win.get_voice_message().contains("whisper.cpp"));
}

#[test]
fn words_for_one_assignment_never_land_in_another() {
    let d = Desk::new(Hears::Words("seven"));
    d.say_into(target::ANSWER);
    assert_eq!(d.win.get_question_answer_id(), "Q1");

    // A new assignment, which also has a Q1, is made and opened.
    d.win.set_workspace_mode(1);
    d.win.set_draft_job_id("another".into());
    d.win.set_draft_prompt("Name three rivers.".into());
    d.win.invoke_start_drafting(false);
    d.open(target::ANSWER);
    d.win.set_question_answer_id("Q1".into());
    d.refuses("seven");
    assert_eq!(d.win.get_question_answer_text(), "");

    // Going back makes the words usable.
    let back = d
        .state
        .lock()
        .expect("lock")
        .jobs
        .iter()
        .position(|j| j.job_id == "counting")
        .expect("first job");
    d.win.invoke_select_job(i32::try_from(back).expect("index"));
    d.open(target::ANSWER);
    d.win.set_question_answer_id("Q1".into());
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_question_answer_text(), "seven");
}

#[test]
fn a_background_draft_that_switches_the_assignment_does_not_take_the_words() {
    let d = Desk::new(Hears::Words("shorter"));
    d.win.set_workspace_mode(1);
    d.win.set_draft_job_id("another".into());
    d.win.set_draft_prompt("Name three rivers.".into());
    d.win.invoke_start_drafting(false);
    d.say_into(target::CHANGE);
    // What the end of a background draft does.
    {
        let mut guard = d.state.lock().expect("lock");
        guard.reload_workspace(Some("counting"));
        guard.sync_to_window(&d.win);
    }
    d.refuses("shorter");
    assert_eq!(d.win.get_retune_input(), "");
}

#[test]
fn changing_the_question_keeps_what_was_typed_there() {
    let d = Desk::new(Hears::Words("Biology"));
    d.say_into(target::ANSWER);
    d.win.set_question_answer_id("Q2".into());
    d.win.set_question_answer_text("an essay".into());
    d.refuses("Biology");
    assert_eq!(d.win.get_question_answer_text(), "an essay");
    // For the right question the words go after the typing.
    d.win.set_question_answer_id("q1 ".into());
    d.win.set_question_answer_text("AP ".into());
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_question_answer_text(), "AP Biology");
}

#[test]
fn the_next_quiz_question_does_not_get_the_last_answer() {
    let d = Desk::new(Hears::Words("three parts"));
    d.open(target::QUIZ);
    d.win.invoke_voice_press(target::QUIZ);
    d.win.invoke_voice_stop();
    d.win.invoke_next_quiz_question();
    d.wait();
    d.win.set_quiz_user_input("typed".into());
    d.refuses("three parts");
    assert_eq!(d.win.get_quiz_user_input(), "typed");
}

#[test]
fn leaving_the_box_turns_the_microphone_off() {
    let d = Desk::new(Hears::Words("rivers"));
    // Handing the assignment in.
    d.open(target::ASSIGNMENT);
    d.win.set_draft_job_id("another".into());
    d.win.set_draft_prompt("Name three rivers.".into());
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_tick();
    assert_eq!(d.win.get_voice_phase(), phase::LISTENING, "still here");
    d.win.invoke_start_drafting(false);
    d.stops_by_itself();
    // The next new assignment is another one.
    d.open(target::ASSIGNMENT);
    d.refuses("rivers");
    assert_eq!(d.win.get_draft_prompt(), "");

    // Another tab during a hold, another assignment page, another question.
    d.open(target::CHANGE);
    d.win.invoke_voice_press(target::CHANGE);
    d.win.set_job_tab(0);
    d.stops_by_itself();
    d.open(target::QUIZ);
    d.win.invoke_voice_press(target::QUIZ);
    d.win.set_workspace_mode(2);
    d.stops_by_itself();
    d.open(target::ANSWER);
    d.win.set_question_answer_id("Q1".into());
    d.win.invoke_voice_press(target::ANSWER);
    d.win.set_question_answer_id("Q2".into());
    d.stops_by_itself();

    // Talking needs the box on screen.
    d.win.set_workspace_mode(3);
    let before = d.fake.started.load(Ordering::SeqCst);
    d.win.invoke_voice_press(target::QUIZ);
    assert_eq!(d.fake.started.load(Ordering::SeqCst), before);
}

#[test]
fn another_window_in_front_turns_the_microphone_off() {
    let d = Desk::new(Hears::Words("half a sentence"));
    d.open(target::ASSIGNMENT);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    {
        // The event can arrive while another callback holds the state.
        let _held = d.state.lock().expect("lock");
        d.win.invoke_voice_window_left();
    }
    assert_eq!(d.win.get_voice_phase(), phase::WORKING);
    d.wait();
    assert_eq!(d.live(), 0);
    assert_eq!(d.win.get_voice_transcript(), "half a sentence");
    assert!(d.win.get_voice_message().contains("another window"));
    d.win.invoke_voice_window_left();
    assert_eq!(
        d.win.get_voice_phase(),
        phase::REVIEW,
        "only stops listening"
    );
}

#[test]
fn a_slow_recorder_does_not_hold_up_the_window() {
    let d = Desk::new(Hears::Words("slow"));
    *d.fake.stop_takes.lock().expect("lock") = Duration::from_millis(1_500);
    d.open(target::ASSIGNMENT);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    let started = Instant::now();
    d.win.invoke_voice_stop();
    assert!(
        started.elapsed() < Duration::from_millis(700),
        "{:?}",
        started.elapsed()
    );
    d.wait();
    assert_eq!(d.win.get_voice_transcript(), "slow");
}

#[test]
fn closing_the_window_ends_the_speech_tool() {
    let d = Desk::new(Hears::Forever);
    d.open(target::ASSIGNMENT);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_stop();
    let voice = d.state.lock().expect("lock").voice.clone();
    voice.shut_down();
    assert!(d.fake.cancelled.load(Ordering::SeqCst));

    drop(voice);

    // Without that call, the window going away is enough.
    let d = Desk::new(Hears::Forever);
    d.open(target::ASSIGNMENT);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    d.win.invoke_voice_stop();
    let fake = Arc::clone(&d.fake);
    drop(d);
    let started = Instant::now();
    while !fake.cancelled.load(Ordering::SeqCst) {
        assert!(started.elapsed() < Duration::from_secs(10), "still running");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn unsure_words_come_with_a_warning_and_can_be_used() {
    let d = Desk::new(Hears::Unsure("seven"));
    d.say_into(target::QUIZ);
    assert!(d.win.get_voice_unsure());
    for width in [640, 1280] {
        d.capture("voice-unsure", width);
    }
    d.win.invoke_voice_use();
    assert_eq!(d.win.get_quiz_user_input(), "seven");
    assert!(!d.win.get_voice_unsure());
}

fn key(win: &MainWindow, text: &str) {
    for event in [
        WindowEvent::KeyPressed { text: text.into() },
        WindowEvent::KeyReleased { text: text.into() },
    ] {
        win.window().dispatch_event(event);
    }
}

/// Presses Tab `tabs` times, then Space.
fn tab_then_space(win: &MainWindow, tabs: usize) {
    for _ in 0..tabs {
        key(win, "\t");
    }
    key(win, " ");
}

#[test]
fn menu_talk_stop_and_use_this_work_from_the_keyboard() {
    let d = Desk::new(Hears::Words("keys"));
    d.open(target::QUIZ);
    let mut before = d.capture("keys-none", 640);
    // The page itself takes the first Tab. Menu is the first control.
    for _ in 0..3 {
        key(&d.win, "\t");
        let after = d.capture("keys-menu", 640);
        if after != before {
            break;
        }
        before = after;
    }
    let changed = before != d.capture("keys-menu", 640);
    assert!(changed, "the focused button must look different");
    // Menu starts 12 px from the left, and the ring runs just outside all of it.
    let shown = d.capture("keys-menu", 640);
    let ring: Vec<u32> = (0..60)
        .filter(|y| shown[(y * 640 + 10) as usize] != before[(y * 640 + 10) as usize])
        .collect();
    assert!(ring.len() > 24, "no ring beside the button: {ring:?}");
    key(&d.win, " ");
    assert!(d.win.get_sidebar_open(), "Menu opens with Space");
    drop(d);

    let mut talk = None;
    for tabs in 1..30 {
        let d = Desk::new(Hears::Words("keys"));
        d.open(target::QUIZ);
        d.capture("keys-quiz", 1280);
        tab_then_space(&d.win, tabs);
        if d.win.get_voice_phase() == phase::LISTENING {
            assert_eq!(d.win.get_voice_target(), target::QUIZ);
            d.capture("keys-talk", 1280);
            // The same key on the same button stops.
            key(&d.win, "\n");
            d.wait();
            assert_eq!(d.win.get_voice_phase(), phase::REVIEW);
            talk = Some(tabs);
            break;
        }
    }
    assert!(talk.is_some(), "Talk cannot be reached with Tab");

    for (start, goal) in [(phase::LISTENING, "Stop"), (phase::REVIEW, "Use This")] {
        let reached = (1..40).any(|tabs| {
            let d = Desk::new(Hears::Words("keys"));
            d.open(target::QUIZ);
            d.win.invoke_voice_press(target::QUIZ);
            if start == phase::REVIEW {
                d.win.invoke_voice_stop();
                d.wait();
            }
            d.capture("keys-panel", 1280);
            for _ in 0..tabs {
                key(&d.win, "\t");
            }
            if start == phase::LISTENING {
                // Talk itself also stops, so only the button in the panel counts.
                if tabs <= talk.unwrap_or(0) {
                    return false;
                }
                key(&d.win, " ");
                d.win.get_voice_phase() == phase::WORKING
            } else {
                key(&d.win, " ");
                d.win.get_voice_phase() == phase::IDLE
                    && d.win.get_quiz_user_input().ends_with("keys")
            }
        });
        assert!(reached, "{goal} cannot be reached with Tab");
    }
}

#[test]
fn the_voice_bar_does_not_squeeze_the_drop_zone_text() {
    let d = Desk::new(Hears::Nothing);
    d.open(target::ASSIGNMENT);
    let alone = d.capture("drop-zone", 480);
    d.win.invoke_voice_press(target::ASSIGNMENT);
    let with_bar = d.capture("drop-zone-bar", 480);
    // The title bar and the whole drop card, left of the scroll bar.
    let card = |pixels: &[Rgb8Pixel]| -> Vec<Rgb8Pixel> {
        let rows = pixels.as_chunks::<480>().0.iter().take(215);
        rows.flat_map(|row| row[..470].to_vec()).collect()
    };
    let same = card(&alone) == card(&with_bar);
    assert!(same, "the drop card changed size");
}
