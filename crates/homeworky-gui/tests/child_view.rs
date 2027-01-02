//! The child view, used headlessly the way a child uses it: by pressing what is on screen. A
//! stand-in voice, microphone and speech tool are used, so nothing makes a sound or listens.
//!
//! Set `HOMEWORKY_GUI_SHOTS=<dir>` to keep the captures and look at them.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use homeworky::early::{Answer, ChildWork, assignment_text, read_worksheet};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::listen::{Audio, ListenError, SpeechTool, Transcript};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky_gui::early::{Speaker, kind, mode};
use homeworky_gui::voice::{LiveRecording, VoiceBackend, phase};
use homeworky_gui::{ChildPage, GuiState, MainWindow, headless_software_window, wire_callbacks};
use i_slint_backend_testing::ElementHandle;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, Rgb8Pixel};

const EXAMPLE_01: &str =
    include_str!("../../../examples/01-kindergarten-counting-and-sorting-en.md");

static SEQ: AtomicU64 = AtomicU64::new(1);

/// Writes down what would be read out.
#[derive(Debug, Default)]
struct FakeSpeaker {
    missing: bool,
    /// Keeps talking until it is stopped.
    endless: AtomicBool,
    talking: Arc<AtomicUsize>,
    lines: Mutex<Vec<String>>,
}

impl Speaker for FakeSpeaker {
    fn ready(&self) -> bool {
        !self.missing
    }
    fn say(&self, text: &str, stop: &AtomicBool) {
        self.talking.fetch_add(1, Ordering::SeqCst);
        self.lines.lock().expect("lock").push(text.to_owned());
        while self.endless.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.talking.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A microphone and speech tool that "hear" the next line of a script.
#[derive(Debug, Default)]
struct FakeEars {
    missing: bool,
    /// What is heard next, and whether the tool is unsure. `None` is silence.
    next: Mutex<Option<(String, bool)>>,
    live: Arc<AtomicUsize>,
    /// How many voices were talking when the microphone opened.
    overheard: AtomicUsize,
    talking: Arc<AtomicUsize>,
}

#[derive(Debug)]
struct FakeRecording(Arc<AtomicUsize>);

impl Drop for FakeRecording {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl LiveRecording for FakeRecording {
    fn seconds(&self) -> f32 {
        1.0
    }
    fn level(&self) -> f32 {
        0.5
    }
    fn is_over(&self) -> bool {
        false
    }
    fn stop(self: Box<Self>) -> Audio {
        Audio {
            sample_rate: 16_000,
            samples: vec![0; 160],
        }
    }
}

impl VoiceBackend for FakeEars {
    fn prepare(&self, _: &DataDir, language: &str) -> Result<SpeechTool, ListenError> {
        if self.missing {
            return Err(ListenError::Refused("no speech tool".into()));
        }
        Ok(SpeechTool {
            binary: "unused".into(),
            model: "unused".into(),
            language: language.into(),
        })
    }
    fn record(&self) -> Result<Box<dyn LiveRecording>, ListenError> {
        self.overheard
            .fetch_add(self.talking.load(Ordering::SeqCst), Ordering::SeqCst);
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeRecording(Arc::clone(&self.live))))
    }
    fn transcribe(
        &self,
        _: &SpeechTool,
        _: &Audio,
        _: &AtomicBool,
    ) -> Result<Transcript, ListenError> {
        match self.next.lock().expect("lock").take() {
            Some((text, unsure)) => Ok(Transcript { text, unsure }),
            None => Err(ListenError::NothingHeard),
        }
    }
}

struct Desk {
    root: PathBuf,
    data: DataDir,
    win: MainWindow,
    state: Arc<Mutex<GuiState>>,
    speaker: Arc<FakeSpeaker>,
    ears: Arc<FakeEars>,
}

/// Which helpers this computer has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tools {
    All,
    None,
}

impl Desk {
    fn new(text: &str, level: EducationLevel, tools: Tools) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("homeworky-gui-child-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let data = DataDir::new(&root);
        let profile = Profile {
            id: "sam".into(),
            name: "Sam".into(),
            level,
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: "sheet".into(),
                sources: vec![IntakeSource::PastedText {
                    label: "sheet.txt".into(),
                    content: text.into(),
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
        let missing = tools == Tools::None;
        let talking = Arc::<AtomicUsize>::default();
        let speaker = Arc::new(FakeSpeaker {
            missing,
            talking: Arc::clone(&talking),
            ..FakeSpeaker::default()
        });
        let ears = Arc::new(FakeEars {
            missing,
            talking,
            ..FakeEars::default()
        });
        let window = headless_software_window();
        let win = MainWindow::new().expect("window");
        window.set_size(PhysicalSize::new(1024, 800));
        let state = Arc::new(Mutex::new(Self::state(&data, &speaker, &ears)));
        state.lock().expect("lock").sync_to_window(&win);
        wire_callbacks(&win, &state);
        win.set_theme_mode(1);
        win.show().expect("show");
        let desk = Self {
            root,
            data,
            win,
            state,
            speaker,
            ears,
        };
        desk.draw(1024);
        desk
    }

    fn state(data: &DataDir, speaker: &Arc<FakeSpeaker>, ears: &Arc<FakeEars>) -> GuiState {
        let mut state = GuiState::load(data.clone());
        state.child.speaker = Arc::clone(speaker) as Arc<dyn Speaker>;
        state.voice.backend = Arc::clone(ears) as Arc<dyn VoiceBackend>;
        state
    }

    fn page(&self) -> ChildPage<'_> {
        self.win.global::<ChildPage>()
    }

    /// Everything on screen with this label.
    fn all(&self, label: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.win, label).collect()
    }

    fn see(&self, label: &str) -> bool {
        !self.all(label).is_empty()
    }

    fn middle(&self, label: &str) -> LogicalPosition {
        let found = self.all(label);
        let element = found
            .first()
            .unwrap_or_else(|| panic!("nothing on screen says '{label}'"));
        let (at, size) = (element.absolute_position(), element.size());
        LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
    }

    fn pointer(&self, position: LogicalPosition, down: bool) {
        let button = PointerEventButton::Left;
        self.win.window().dispatch_event(if down {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    }

    /// Presses what has this label, as a finger does.
    fn tap(&self, label: &str) {
        self.draw(1024);
        let at = self.middle(label);
        assert!(
            (0.0..1024.0).contains(&at.x) && (0.0..800.0).contains(&at.y),
            "'{label}' is off the screen at {at:?}"
        );
        self.pointer(at, true);
        self.pointer(at, false);
    }

    /// Opens the view from the offer and starts.
    fn begin(&self) {
        self.tap("Open Child View");
        assert_eq!(self.page().get_mode(), mode::GROWN_UP);
        self.tap("Start");
        assert_eq!(self.page().get_mode(), mode::CHILD);
    }

    /// Presses Talk, says `words` and waits until they are written down.
    fn speak(&self, words: &str, unsure: bool) {
        *self.ears.next.lock().expect("lock") =
            (!words.is_empty()).then(|| (words.to_owned(), unsure));
        self.tap("Talk");
        assert_eq!(self.win.get_voice_phase(), phase::LISTENING);
        self.draw(1024);
        self.tap("Stop");
        let started = Instant::now();
        while self.win.get_voice_phase() != phase::IDLE {
            assert!(started.elapsed() < Duration::from_secs(30), "never done");
            std::thread::sleep(Duration::from_millis(3));
            self.win.invoke_voice_tick();
        }
        assert_eq!(self.ears.live.load(Ordering::SeqCst), 0, "microphone off");
    }

    /// Waits until something containing `part` was read out.
    fn hears(&self, part: &str) {
        let started = Instant::now();
        loop {
            let lines = self.speaker.lines.lock().expect("lock").clone();
            if lines.iter().any(|l| l.contains(part)) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "never heard '{part}': {lines:#?}"
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn work(&self) -> ChildWork {
        ChildWork::open(&self.data.job("sheet").expect("job")).expect("answers")
    }

    fn answers(&self) -> Vec<(String, Option<Answer>)> {
        let sheet = read_worksheet(&assignment_text(&self.data.job("sheet").expect("job")));
        let work = self.work();
        sheet
            .for_child()
            .map(|c| (c.id.clone(), work.answer(c).cloned()))
            .collect()
    }

    fn draw(&self, width: u32) -> Vec<Rgb8Pixel> {
        let window = headless_software_window();
        window.set_size(PhysicalSize::new(width, 800));
        slint::platform::update_timers_and_animations();
        self.win.window().request_redraw();
        let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * 800) as usize];
        window.draw_if_needed(|r| {
            r.render(&mut pixels, width as usize);
        });
        pixels
    }

    /// Draws the page in four widths, light and dark, and checks the size of every button.
    fn look(&self, name: &str) {
        for (theme, theme_name) in [(2, "dark"), (1, "light")] {
            self.win.set_theme_mode(theme);
            for width in [480, 640, 1280, 1024] {
                let pixels = self.draw(width);
                if self.page().get_mode() == mode::CHILD {
                    self.check_targets(name, width);
                }
                if let Some(dir) = std::env::var_os("HOMEWORKY_GUI_SHOTS") {
                    let dir = PathBuf::from(dir);
                    fs::create_dir_all(&dir).expect("shots dir");
                    let path = dir.join(format!("{name}-{theme_name}-{width}.png"));
                    let file = fs::File::create(path).expect("png");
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
    }

    /// Every button is at least 64 px each way, inside the window and on no other button.
    #[allow(clippy::cast_precision_loss)]
    fn check_targets(&self, name: &str, width: u32) {
        use i_slint_backend_testing::{AccessibleRole, ElementRoot};
        let buttons: Vec<_> = self
            .win
            .root_element()
            .query_descendants()
            .match_accessible_role(AccessibleRole::Button)
            .find_all()
            .iter()
            .map(|b| {
                let (at, size) = (b.absolute_position(), b.size());
                let label = b.accessible_label().unwrap_or_default();
                (label, at.x, at.y, size.width, size.height)
            })
            .collect();
        assert!(buttons.len() >= 2, "{name} {width}: {buttons:?}");
        for (i, (label, x, y, w, h)) in buttons.iter().enumerate() {
            let place = format!("{name} at {width}: '{label}' {x},{y} {w}x{h}");
            assert!(*w >= 63.9 && *h >= 63.9, "too small: {place}");
            assert!(*x >= 0.0 && x + w <= width as f32 + 0.5, "cut off: {place}");
            for (other, ox, oy, ow, oh) in &buttons[i + 1..] {
                let apart = x + w <= ox + 0.5
                    || ox + ow <= x + 0.5
                    || y + h <= oy + 0.5
                    || oy + oh <= y + 0.5;
                // The list can scroll under the bar at the bottom.
                let bar = ["Back", "Skip", "Next", "Talk", "Stop"];
                let scrolls = bar.contains(&other.as_str()) != bar.contains(&label.as_str());
                assert!(apart || scrolls, "{place} covers '{other}'");
            }
        }
    }

    /// Runs the clock of the window for `time`, as the event loop does.
    fn pass(time: Duration) {
        let started = Instant::now();
        while started.elapsed() < time {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Holds the way out until the grown-up page opens.
    fn hold_to_leave(&self) {
        self.draw(1024);
        let at = self.middle("Grown-up: hold to leave");
        self.pointer(at, true);
        let started = Instant::now();
        while self.page().get_mode() == mode::CHILD {
            assert!(started.elapsed() < Duration::from_secs(30), "never left");
            Self::pass(Duration::from_millis(20));
        }
        self.pointer(at, false);
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.win.hide();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn chosen(items: &[&str]) -> Answer {
    Answer::Chosen(items.iter().map(|&s| s.into()).collect())
}

fn named(ids: &[(&str, Option<Answer>)]) -> Vec<(String, Option<Answer>)> {
    ids.iter()
        .map(|(id, a)| ((*id).to_owned(), a.clone()))
        .collect()
}

#[test]
fn the_whole_of_example_01_by_tapping_alone() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::None);
    let draft = d.root.join("output/sheet/deliverable.md");
    fs::create_dir_all(draft.parent().expect("folder")).expect("folder");
    fs::write(&draft, "the draft").expect("draft");
    d.look("00-offer");
    d.tap("Open Child View");
    d.look("01-grown-up-before");
    d.tap("Start");
    assert!(
        !d.see("Talk") && !d.see("Hear It Again"),
        "nothing that cannot work"
    );

    d.look("02-count");
    assert!(d.page().get_has_picture(), "seven apples to look at");
    assert!(!d.page().get_answered());
    d.tap("Next");
    assert_eq!(d.page().get_page(), 0, "no answer yet, so Next waits");
    d.tap("6");
    d.look("03-count-chosen");
    d.tap("Next");
    // Six is not what the app counted, so it offers to count together.
    assert!(d.page().get_offer_count());
    d.look("04-offer-to-count");
    d.tap("Count Together");
    for n in 1..=7 {
        d.tap("Count this one");
        assert_eq!(d.page().get_counted(), n == 7);
        if n == 4 {
            d.look("05-counting");
        }
    }
    assert!(!d.see("Count this one"));
    assert_eq!(d.page().get_count_line(), "We counted 7.");
    d.look("06-counted");
    d.tap("Done Counting");
    d.look("07-pick-again");
    d.tap("7");
    d.tap("Next");
    assert_eq!(d.page().get_page(), 1);
    assert_eq!(d.page().get_thanks(), "Thank you. You chose 7.");

    d.look("08-add-more");
    d.tap("10");
    d.tap("Next");

    d.look("09-words");
    for word in ["rock", "mouse", "moon", "rock", "monkey", "mitten"] {
        d.tap(word);
    }
    d.look("10-words-chosen");
    d.tap("Next");
    for (i, pick) in ["Living", "Non-Living", "Living", "Non-Living"]
        .into_iter()
        .enumerate()
    {
        d.look(&format!("11-sort-{i}"));
        d.tap(pick);
        d.tap("Next");
    }
    assert_eq!(d.page().get_kind(), kind::END);
    d.look("12-end");

    assert_eq!(
        d.answers(),
        named(&[
            ("1a", Some(Answer::Number(7))),
            ("1b", Some(Answer::Number(10))),
            ("2", Some(chosen(&["mouse", "moon", "monkey", "mitten"]))),
            ("3a", Some(chosen(&["Living"]))),
            ("3b", Some(chosen(&["Non-Living"]))),
            ("3c", Some(chosen(&["Living"]))),
            ("3d", Some(chosen(&["Non-Living"]))),
        ])
    );
    assert_eq!(d.work().entries()[0].earlier, [Answer::Number(6)]);
    assert_eq!(fs::read_to_string(&draft).expect("draft"), "the draft");

    d.hold_to_leave();
    d.look("13-grown-up-after");
    let rows = d.page().get_rows();
    let first = rows.row_data(0).expect("row");
    assert!(first.child.contains("chose 7") && first.child.contains("Before that: 6"));
    assert!(d.page().get_summary().contains("Answered: 7 of 7"));
    d.tap("See The Questions Again");
    assert_eq!(d.page().get_page(), 0);
    d.hold_to_leave();
    // Once a draft is done, the way out leads to it.
    d.win.set_job_tab(3);
    d.page().set_finished(true);
    d.tap("See The Finished Worksheet");
    assert_eq!(d.page().get_mode(), mode::CLOSED);
    assert_eq!((d.win.get_workspace_mode(), d.win.get_job_tab()), (0, 0));
    assert!(d.speaker.lines.lock().expect("lock").is_empty());
}

#[test]
fn the_whole_of_example_01_by_talking_with_a_wrong_word_put_right() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::All);
    d.begin();
    d.hears("Count the apples");
    // The speech tool gets it wrong. The child sees another number and says it again.
    d.speak("eleven", false);
    assert!(!d.page().get_answered(), "no such number here");
    d.speak("five", false);
    assert_eq!(d.page().get_message(), "I heard 5.");
    d.hears("I heard 5.");
    d.look("20-heard-five");
    assert!(d.answers()[0].1.is_none(), "not saved before Next");
    d.speak("seven", true);
    assert!(d.page().get_message().contains("Did you say 7?"));
    assert!(!d.page().get_answered(), "the wrong five is gone");
    d.look("21-unsure");
    d.speak("seven", false);
    d.tap("Next");
    d.speak("10", false);
    d.tap("Next");

    d.speak("the spoon", false);
    assert!(!d.page().get_answered());
    assert!(d.page().get_message().starts_with("I am not sure"));
    d.hears("mouse, moon, rock");
    d.look("22-not-understood");
    d.speak("", false);
    assert!(d.page().get_message().starts_with("I did not hear"));
    d.speak("moon mouse and monkey", false);
    d.tap("mitten");
    d.tap("Next");
    for said in ["living", "not living", "living", "non living"] {
        d.speak(said, false);
        d.tap("Next");
    }
    assert_eq!(d.page().get_kind(), kind::END);
    assert_eq!(
        d.answers(),
        named(&[
            ("1a", Some(Answer::Number(7))),
            ("1b", Some(Answer::Number(10))),
            ("2", Some(chosen(&["mouse", "moon", "monkey", "mitten"]))),
            ("3a", Some(chosen(&["Living"]))),
            ("3b", Some(chosen(&["Non-Living"]))),
            ("3c", Some(chosen(&["Living"]))),
            ("3d", Some(chosen(&["Non-Living"]))),
        ])
    );
    assert!(d.work().entries().iter().all(|e| e.earlier.is_empty()));
}

#[test]
fn the_microphone_never_hears_the_reading_voice() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(1), Tools::All);
    d.speaker.endless.store(true, Ordering::SeqCst);
    d.begin();
    d.hears("Count the apples");
    assert_eq!(d.speaker.talking.load(Ordering::SeqCst), 1);
    // A tap cuts the question short and names the number.
    d.tap("7");
    d.hears("seven");
    assert_eq!(
        d.speaker.talking.load(Ordering::SeqCst),
        1,
        "one voice at a time"
    );
    d.speak("seven", false);
    assert_eq!(d.ears.overheard.load(Ordering::SeqCst), 0);
    // Leaving turns off both.
    d.tap("Talk");
    d.look("23-listening");
    d.hold_to_leave();
    assert_eq!(d.ears.live.load(Ordering::SeqCst), 0);
    let started = Instant::now();
    while d.speaker.talking.load(Ordering::SeqCst) > 0 {
        assert!(started.elapsed() < Duration::from_secs(10), "still talking");
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(
        d.answers()[0].1,
        Some(Answer::Number(7)),
        "the choice is kept"
    );
}

#[test]
fn a_tap_or_a_key_does_not_leave_the_child_view() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::All);
    d.begin();
    d.tap("Grown-up: hold to leave");
    // Letting go too soon starts over, however often it is tried.
    let way_out = d.middle("Grown-up: hold to leave");
    for _ in 0..4 {
        d.pointer(way_out, true);
        Desk::pass(Duration::from_millis(600));
        d.pointer(way_out, false);
        assert_eq!(d.page().get_mode(), mode::CHILD);
    }
    for text in [
        slint::SharedString::from(Key::Escape),
        Key::Return.into(),
        " ".into(),
        "n".into(),
    ] {
        d.win
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        d.win
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        assert_eq!(d.page().get_mode(), mode::CHILD);
    }
    assert!(
        !d.see("New Assignment"),
        "nothing behind the page can be reached"
    );
    d.hold_to_leave();
    assert_eq!(d.page().get_mode(), mode::GROWN_UP);
}

#[test]
fn skip_back_and_a_second_visit() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(2), Tools::All);
    d.begin();
    d.tap("Skip");
    assert_eq!(
        d.page().get_thanks(),
        "That is fine. You can come back to it."
    );
    d.tap("9");
    d.tap("Next");
    d.tap("Go On");
    assert_eq!(
        d.page().get_page(),
        2,
        "a different number never stops a child"
    );
    d.tap("moon");
    d.tap("Back");
    assert_eq!(d.page().get_page(), 1);
    assert_eq!(
        d.answers()[2].1,
        Some(chosen(&["moon"])),
        "kept when going back"
    );
    assert!(d.page().get_choices().row_data(9).expect("tile").chosen);
    d.tap("Next");
    assert_eq!(d.page().get_page(), 2, "counting together is offered once");
    d.hold_to_leave();
    let rows = d.page().get_rows();
    assert_eq!(rows.row_data(0).expect("row").child, "Skipped");
    assert!(
        rows.row_data(1)
            .expect("row")
            .child
            .contains("The app counted 10")
    );
    d.tap("Go On With The Questions");
    assert_eq!(d.page().get_page(), 3, "the first open question");
}

#[test]
fn the_grown_up_can_add_a_note_and_make_a_page_to_print() {
    let text = "1. Draw a cat.\n2. Is a cat an animal? (yes/no)\n3. What do cats eat? ____\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.begin();
    d.tap("Yes");
    d.tap("Next");
    assert_eq!(d.page().get_kind(), kind::SAY);
    d.look("30-say");
    d.speak("fish", false);
    assert!(!d.page().get_answered(), "the child says yes first");
    d.look("31-say-heard");
    d.tap("Yes");
    d.look("32-say-kept");
    d.tap("Next");
    d.tap("Back");
    assert_eq!(d.page().get_heard(), "fish");
    d.hold_to_leave();
    d.look("33-grown-up-mixed");
    let rows = d.page().get_rows();
    assert!(rows.row_data(0).expect("row").why.contains("pencil"));
    assert_eq!(
        rows.row_data(2).expect("row").child,
        "Your child said: fish"
    );

    d.page().invoke_save_note(2, "Fish and mice".into());
    d.look("34-note");
    let work = d.work();
    let entry = work.entries().last().expect("entry");
    assert_eq!(entry.answer, Some(Answer::Said("fish".into())));
    assert_eq!(entry.grown_up.as_deref(), Some("Fish and mice"));
    d.tap("Make A Page To Print");
    assert!(d.page().get_status().contains("child-worksheet.html"));
    let html = fs::read_to_string(d.root.join("output/sheet/child-worksheet.html")).expect("page");
    assert!(html.contains("fish") && html.contains("Fish and mice"));
}

#[test]
fn two_digit_numbers_and_telling_a_grown_up() {
    let text = "1. 23 + 14 = ___\n2. What did you like today? ____\n";
    let d = Desk::new(text, EducationLevel::Grade(2), Tools::None);
    d.begin();
    assert_eq!(d.page().get_kind(), kind::TENS_AND_ONES);
    d.tap("30");
    d.tap("7");
    d.look("40-tens-and-ones");
    d.tap("Next");
    d.tap("I Told My Grown-Up");
    d.look("41-told");
    d.tap("Next");
    assert_eq!(
        d.answers(),
        named(&[("1", Some(Answer::Number(37))), ("2", Some(Answer::Told))])
    );
}

#[test]
fn skip_and_leaving_keep_what_a_child_chose_or_said() {
    let text = "1. Is a cat an animal? (yes/no)\n2. What do cats eat? ____\n3. 2 + 2 = ___\n4. What do dogs eat? ____\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.begin();
    d.tap("Yes");
    d.tap("Skip");
    assert_eq!(d.page().get_thanks(), "Thank you. You chose Yes.");
    // Nobody taps "Yes" after these words.
    d.speak("fish", false);
    d.tap("Skip");
    d.speak("a lot", false);
    assert!(!d.page().get_answered());
    d.tap("Skip");
    d.speak("bones", false);
    d.hold_to_leave();
    let heard = |s: &str| Some(Answer::Heard(s.into()));
    assert_eq!(
        d.answers(),
        named(&[
            ("1", Some(chosen(&["Yes"]))),
            ("2", heard("fish")),
            ("3", heard("a lot")),
            ("4", heard("bones")),
        ])
    );
    d.look("60-not-confirmed");
    assert!(
        d.page()
            .get_summary()
            .contains("Answered: 1 of 4. Skipped: 0. To do with you: 0. Not confirmed: 3.")
    );
    let row = d.page().get_rows().row_data(1).expect("row");
    assert!(row.child.contains("fish") && row.child.contains("did not confirm"));
    // The child is asked again, and a yes keeps the words.
    d.tap("Go On With The Questions");
    assert_eq!(d.page().get_page(), 1);
    assert!(d.page().get_ask_heard() && !d.page().get_answered());
    d.tap("Yes");
    d.tap("Next");
    assert_eq!(d.answers()[1].1, Some(Answer::Said("fish".into())));
    assert_eq!(d.work().entries()[1].earlier.len(), 0);
}

#[test]
fn earlier_answers_are_listed_after_the_worksheet_changed() {
    let d = Desk::new("1. 2 + 2 = ___\n", EducationLevel::Grade(1), Tools::All);
    let old = read_worksheet("1. 2 + 3 = ___\n");
    d.work()
        .set_answer(&old.cards[0], Answer::Number(5))
        .expect("save");
    d.tap("Open Child View");
    let rows = d.page().get_rows();
    assert_eq!(rows.row_count(), 2);
    let row = rows.row_data(1).expect("row");
    assert!(row.old && row.source.contains("2 + 3") && row.child.contains("chose 5"));
    assert!(
        d.page()
            .get_summary()
            .contains("before the questions changed: 1")
    );
    d.look("61-earlier");
}

#[test]
fn page_dots_give_way_to_a_number_in_a_narrow_window() {
    let text = "1. 1 + 1 = ___\n".repeat(14);
    let d = Desk::new(&text, EducationLevel::Grade(0), Tools::All);
    d.begin();
    assert!(!d.see("1 of 15"));
    d.look("62-many-pages");
    d.draw(480);
    let place = d.all("1 of 15");
    let out = d.all("Grown-up: hold to leave");
    let (number, out) = (place.first().expect("a number"), &out[0]);
    assert!(number.absolute_position().x + number.size().width <= out.absolute_position().x);
    assert!(number.size().width >= 50.0, "{:?}", number.size());
}

#[test]
fn what_is_missing_is_explained_once() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::None);
    d.tap("Open Child View");
    let notice = d.page().get_notice();
    assert!(notice.contains("no voice") && notice.contains("No speech tool"));
    d.tap("Close");
    d.tap("Open Child View");
    assert_eq!(d.page().get_notice(), "");
    assert!(d.page().get_tools().contains("no voice found"));
    // Also after the app was closed and opened again.
    *d.state.lock().expect("lock") = Desk::state(&d.data, &d.speaker, &d.ears);
    d.tap("Close");
    d.tap("Open Child View");
    assert_eq!(d.page().get_notice(), "");
}

#[test]
fn it_is_only_an_offer_and_only_for_young_learners() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::All);
    assert_eq!(d.page().get_mode(), mode::CLOSED, "never starts by itself");
    d.tap("Not Now");
    assert!(!d.page().get_offer());
    d.tap("Child View");
    assert_eq!(
        d.page().get_mode(),
        mode::GROWN_UP,
        "still there for anyone"
    );
    drop(d);

    let older = Desk::new(EXAMPLE_01, EducationLevel::Grade(5), Tools::All);
    assert!(!older.page().get_offer());
    older.tap("Child View");
    older.tap("Start");
    assert_eq!(older.page().get_mode(), mode::CHILD);
    drop(older);

    let essay = "Write an essay about the causes of the war. Use three sources.";
    let d = Desk::new(essay, EducationLevel::Grade(1), Tools::All);
    assert!(!d.page().get_offer(), "nothing here to tap");
    d.tap("Child View");
    assert!(!d.page().get_can_start() && !d.see("Start"));
    d.look("50-nothing-to-tap");
}

#[test]
fn an_answer_that_cannot_be_saved_is_said_and_not_lost() {
    let d = Desk::new(EXAMPLE_01, EducationLevel::Grade(0), Tools::All);
    d.begin();
    let output = d.root.join("output/sheet");
    let _ = fs::remove_dir_all(&output);
    fs::create_dir_all(d.root.join("output")).expect("folder");
    fs::write(&output, "a file where the folder should be").expect("block");
    d.tap("7");
    d.tap("Next");
    assert_eq!(d.page().get_page(), 0);
    assert!(d.page().get_message().contains("could not save"));
    fs::remove_file(&output).expect("unblock");
    d.tap("Next");
    assert_eq!(d.page().get_page(), 1);
    assert_eq!(d.answers()[0].1, Some(Answer::Number(7)));
}

const PASSAGE: &str = "The Big Storm

Sam and his dog Max were at the park. The sky got dark. They ran to the barn.

1. Where did Sam run?
   A. the barn
   B. the school
2. Was the sky dark?   yes   no
3. 2 + 2 = ___
4. Draw the storm.
5. Which animal can fly? Pick one.   bird   cow
";

#[test]
fn nothing_uncertain_reaches_the_child_before_the_grown_up_looks() {
    let d = Desk::new(PASSAGE, EducationLevel::Grade(1), Tools::All);
    assert!(d.page().get_offer(), "one tap makes some of it ready");
    d.tap("Open Child View");
    d.look("70-check-first");
    assert!(!d.see("Start"), "nothing is ready yet");
    assert_eq!(d.page().get_lines().row_count(), 2);
    let summary = d.page().get_summary();
    assert!(
        summary.starts_with("Ready for your child: 0. Please look: 3. For you: 2."),
        "{summary}"
    );

    // The title, then the story.
    d.page().invoke_settle_line(0, 0);
    d.look("71-check-story");
    d.page().invoke_settle_line(0, 1);
    assert_eq!(d.page().get_lines().row_count(), 0);
    d.look("72-check-ready");
    let rows = d.page().get_rows();
    let states: Vec<i32> = rows.iter().map(|r| r.state).collect();
    assert_eq!(states, [0, 0, 0, 2, 2]);
    let first = rows.row_data(0).expect("row");
    assert_eq!(first.asks, "Where did Sam run?");
    assert_eq!(first.answers, "Choices: the barn, the school");
    assert!(first.story.contains("dog Max"));
    assert_eq!(
        rows.row_data(1).expect("row").story,
        "",
        "the story stands there once"
    );

    // One for the grown-up, and one written anew.
    d.page().invoke_keep_for_me(2);
    let summary = d.page().get_summary();
    assert!(
        summary.starts_with("Ready for your child: 2. Please look: 0. For you: 3."),
        "{summary}"
    );
    let wrong = d
        .page()
        .invoke_change_question(4, "Which one can fly?".into(), 0, "bird".into());
    assert!(wrong.contains("two choices"), "{wrong}");
    let fine =
        d.page()
            .invoke_change_question(4, "Which one can fly?".into(), 0, "bird\ncow\n".into());
    assert_eq!(fine, "");
    assert!(d.page().get_changed());
    d.tap("Start");
    assert_eq!(d.page().get_pages(), 4, "three questions and the end");
    d.hears("They ran to the barn.");
    d.look("73-question-with-story");
    d.tap("the barn");
    d.tap("Next");
    d.tap("Yes");
    d.tap("Next");
    assert_eq!(d.page().get_question(), "Which one can fly?");
    d.tap("bird");
    d.tap("Next");
    d.hold_to_leave();
    d.look("74-check-answered");
    let rows = d.page().get_rows();
    assert!(rows.row_data(4).expect("row").child.contains("chose bird"));
    assert_eq!(rows.row_count(), 5, "no answer is left over");

    // All of it is still there after the app was closed.
    *d.state.lock().expect("lock") = Desk::state(&d.data, &d.speaker, &d.ears);
    d.tap("Close");
    d.tap("Open Child View");
    let states: Vec<i32> = d.page().get_rows().iter().map(|r| r.state).collect();
    assert_eq!(states, [0, 0, 1, 2, 0]);
    assert!(d.page().get_rows().row_data(2).expect("row").kept);
    d.tap("Undo My Changes");
    assert_eq!(d.page().get_lines().row_count(), 2);
    assert!(!d.page().get_changed());
}

#[test]
fn the_check_works_by_tapping_what_is_on_screen() {
    let d = Desk::new(
        "Winter Fun Sheet\n\n1. 2 + 2 = ___\n",
        EducationLevel::Grade(1),
        Tools::All,
    );
    d.tap("Open Child View");
    d.tap("Ask It Like This");
    assert!(d.see("Start"));
    d.tap("Keep It For Me");
    assert!(!d.see("Start"));
    d.tap("Ask It Like This");
    d.tap("Change It");
    d.look("75-change");
    d.tap("One choice");
    d.look("76-change-choices");
    d.tap("Ask This");
    assert!(d.see("Please write two choices or more, each on its own line."));
    d.look("77-change-problem");
    d.tap("A number");
    d.tap("Ask This");
    assert!(!d.see("Ask This"));
    d.tap("It Changes No Question");
    d.tap("Start");
    d.tap("4");
    d.tap("Next");
    assert_eq!(d.page().get_kind(), kind::END);
}

#[test]
fn a_sheet_that_is_understood_needs_no_check() {
    let d = Desk::new(
        "Solve.\n1. 2 + 2 = ___\n",
        EducationLevel::Grade(1),
        Tools::All,
    );
    d.tap("Open Child View");
    assert_eq!(d.page().get_lines().row_count(), 0);
    assert_eq!(
        d.page().get_summary(),
        "Ready for your child: 1. Please look: 0. For you: 0."
    );
    d.tap("Start");
    assert_eq!(d.page().get_question(), "2 + 2 = ?");
}

#[test]
fn a_long_question_is_on_screen_to_its_last_word() {
    let text = "1. On Saturday morning Grandma took Rosa and her little brother to the farm on the hill to pick big red apples from the old trees. Rosa put 12 apples in her basket and her little brother put 7 apples in his own small basket before lunch. How many apples did they pick?";
    let d = Desk::new(text, EducationLevel::Grade(2), Tools::All);
    d.begin();
    assert!(
        d.page()
            .get_question()
            .ends_with("How many apples did they pick?")
    );
    d.hears("How many apples did they pick?");
    d.look("78-long");
}
