//! The child view, used headlessly the way a child uses it: by pressing what is on screen. A
//! stand-in voice, microphone and speech tool are used, so nothing makes a sound or listens.
//!
//! Set `HOMEWORKY_GUI_SHOTS=<dir>` to keep the captures and look at them.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use homeworky::early::{
    Answer, ChildWork, Stand, assignment_text, decided, proposed, read_worksheet,
};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::listen::{Audio, ListenError, SpeechTool, Transcript};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::ModelRequest;
use homeworky_gui::early::{Helper, Speaker, kind, mode};
use homeworky_gui::voice::{LiveRecording, VoiceBackend, phase};
use homeworky_gui::{
    ChildPage, ChildRow, GuiState, MainWindow, headless_software_window, wire_callbacks,
};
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
        // A model server on the computer that runs the tests must not change them.
        state.route_snapshot.suggested_model = None;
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

    /// Opens the view from the offer and starts with the one main button.
    fn begin(&self) {
        self.tap("Open Child View");
        assert_eq!(self.page().get_mode(), mode::GROWN_UP);
        self.tap(&self.page().get_go());
        assert_eq!(self.page().get_mode(), mode::CHILD);
    }

    /// The groups of the grown-up page: title, reason and the names of the questions.
    fn groups(&self) -> Vec<(String, String, Vec<String>)> {
        let groups = self.page().get_groups();
        groups
            .iter()
            .map(|g| {
                let ids = g.rows.iter().map(|r| r.id.to_string()).collect();
                (g.title.into(), g.why.into(), ids)
            })
            .collect()
    }

    fn rows(&self) -> Vec<ChildRow> {
        let groups = self.page().get_groups();
        groups
            .iter()
            .flat_map(|g| g.rows.iter().collect::<Vec<_>>())
            .collect()
    }

    fn row(&self, id: &str) -> ChildRow {
        let found = self.rows().into_iter().find(|r| !r.old && r.id == id);
        found.unwrap_or_else(|| panic!("no question {id}"))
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
        let text = assignment_text(&self.data.job("sheet").expect("job"));
        let work = self.work();
        let sheet = decided(&proposed(&text, work.checked()), work.checked());
        sheet
            .cards
            .iter()
            .filter(|c| !matches!(c.stand, Stand::Kept(_)))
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
    d.tap("I Checked These. Start");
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
    let first = d.row("1a");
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
    assert_eq!(d.row("1a").child, "Skipped");
    assert!(d.row("1b").child.contains("The app counted 10"));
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
    let groups = d.groups();
    assert_eq!(groups[0].0, "Your child gets these: 2");
    assert_eq!(groups[1].0, "You keep these: 1");
    assert!(groups[1].1.contains("pencil"));
    assert_eq!(d.row("3").child, "Your child said: fish");

    d.page().set_noting("3".into());
    d.page().set_note_text("Fish and mice".into());
    d.look("35-noting");
    d.tap("Save");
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
            .contains("Answered: 1 of 4. Skipped: 0. Not confirmed: 3.")
    );
    let row = d.row("2");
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
    let rows = d.rows();
    assert_eq!(rows.len(), 2);
    let row = &rows[1];
    assert!(row.old && row.source.contains("2 + 3") && row.child.contains("chose 5"));
    assert!(d.groups()[1].0.contains("before the questions changed"));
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
    older.tap("I Checked These. Start");
    assert_eq!(older.page().get_mode(), mode::CHILD);
    drop(older);

    let essay = "Write an essay about the causes of the war. Use three sources.";
    let d = Desk::new(essay, EducationLevel::Grade(1), Tools::All);
    assert!(!d.page().get_offer(), "nothing here to tap");
    d.tap("Child View");
    assert_eq!(d.page().get_go(), "");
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
5. Which pencil is the longest?   red   blue
6. Which pencil is the shortest?   red   blue
";

#[test]
fn nothing_reaches_the_child_before_the_grown_up_looks() {
    let d = Desk::new(PASSAGE, EducationLevel::Grade(1), Tools::All);
    d.tap("Open Child View");
    d.look("70-check-first");
    assert!(d.page().get_advice().contains("Compare with the paper."));
    assert!(d.page().get_notes().contains("The Big Storm"));
    let groups = d.groups();
    assert_eq!(groups.len(), 3, "each reason is said once: {groups:?}");
    assert_eq!(groups[0].0, "Your child gets these: 3");
    assert_eq!(groups[0].2, ["1", "2", "3"]);
    assert_eq!(groups[1].0, "You keep these: 3");
    assert!(groups[1].1.contains("pencil"));
    assert_eq!(groups[2].2, ["5", "6"]);
    let first = d.row("1");
    assert_eq!(first.asks, "Where did Sam run?");
    assert_eq!(first.answers, "Taps one: the barn, the school. No picture");
    assert!(first.story.contains("dog Max"));
    assert_eq!(d.row("2").story, "", "the story stands there once");
    assert!(d.work().entries().is_empty() && d.work().checked().cards.is_empty());

    // One press gives the child all that is not kept, and nothing else.
    d.tap("I Checked These. Start");
    assert_eq!(d.page().get_pages(), 4, "three questions and the end");
    d.hears("They ran to the barn.");
    d.look("73-question-with-story");
    d.tap("the barn");
    d.tap("Next");
    d.hold_to_leave();

    // Two more at once, one for the grown-up, and one written anew.
    d.page().invoke_ask_all("5".into());
    assert_eq!(d.groups()[0].2, ["1", "2", "3", "5", "6"]);
    d.page().invoke_keep_for_me("3".into());
    assert!(d.row("3").kept);
    d.page().invoke_change("4".into());
    assert_eq!(d.page().get_edit_text(), "Draw the storm.");
    d.page().set_edit_text("What falls in a storm?".into());
    d.page().set_edit_options("rain\npens\n".into());
    d.look("74-change");
    d.page().invoke_save_change();
    assert!(d.row("4").changed);
    assert_eq!(d.groups()[0].2, ["1", "2", "4", "5", "6"]);

    // All of it is still there after the app was closed.
    *d.state.lock().expect("lock") = Desk::state(&d.data, &d.speaker, &d.ears);
    d.page().invoke_close();
    d.tap("Open Child View");
    assert_eq!(d.groups()[0].2, ["1", "2", "4", "5", "6"]);
    assert!(d.row("1").child.contains("chose the barn"));
    // Undo is for one question, and takes nothing else away.
    d.page().invoke_undo("4".into());
    assert!(d.row("4").kept && d.row("3").kept && !d.row("5").kept);
    assert!(d.row("1").child.contains("chose the barn"));
}

#[test]
fn the_check_works_by_tapping_what_is_on_screen() {
    let d = Desk::new(
        "Winter Fun Sheet\n\n1. 2 + 2 = ___\n",
        EducationLevel::Grade(1),
        Tools::All,
    );
    d.tap("Open Child View");
    assert!(d.see("I Checked These. Start"));
    d.tap("Keep For Me");
    assert!(!d.see("I Checked These. Start") && !d.see("Start"));
    d.look("75-nothing-left");
    d.tap("Ask It");
    assert!(d.see("Start"), "this one was looked at");
    d.tap("Change");
    d.look("76-change");
    d.tap("One choice");
    d.look("77-change-choices");
    d.tap("Ask This");
    assert!(d.see("Please write two choices or more, each on its own line."));
    d.look("78-change-problem");
    // Another decision, or the list being read again, closes no open change.
    d.page().invoke_keep_for_me("1".into());
    assert!(d.see("Ask This"));
    d.tap("A number");
    d.tap("Ask This");
    assert!(!d.see("Ask This"));
    d.tap("Undo");
    assert!(!d.see("Undo"));
    d.tap("I Checked These. Start");
    d.tap("4");
    d.tap("Next");
    assert_eq!(d.page().get_kind(), kind::END);
}

#[test]
fn a_page_of_plain_sums_starts_without_a_check() {
    let text = "Solve.\n1. 2 + 2 = ___\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.tap("Open Child View");
    assert_eq!(
        d.page().get_mode(),
        mode::GROWN_UP,
        "this page is always first"
    );
    assert!(d.page().get_advice().contains("plain sums"));
    d.tap("Start");
    assert_eq!(d.page().get_question(), "2 + 2 = ?");
}

/// A model that gives back what the test wrote, once it may.
#[derive(Debug, Default)]
struct FakeHelper {
    reply: Mutex<Option<Result<String, String>>>,
    asked: Mutex<Vec<String>>,
}

impl Helper for FakeHelper {
    fn ask(&self, endpoint: &str, request: &ModelRequest) -> Result<String, String> {
        self.asked
            .lock()
            .expect("lock")
            .push(format!("{endpoint} {} {}", request.model, request.user));
        loop {
            if let Some(reply) = self.reply.lock().expect("lock").take() {
                return reply;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn a_local_model_writes_more_questions_and_the_grown_up_checks_them() {
    let text = "1. 2 + 2 = ___\n2. The sky is ___ and blue.\n3. Draw a cat.\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    let helper = Arc::new(FakeHelper::default());
    let model = |name: Option<&str>| {
        let mut state = d.state.lock().expect("lock");
        state.child.helper = Arc::clone(&helper) as Arc<dyn Helper>;
        state.route_snapshot.suggested_model = name.map(str::to_owned);
    };
    model(None);
    d.tap("Open Child View");
    assert!(!d.see("Let My Local Model Write More"), "there is none");
    model(Some("small:1b"));
    d.tap("Close");
    d.tap("Open Child View");
    d.look("80-with-model");
    assert!(d.row("2").kept);
    d.tap("Let My Local Model Write More");
    assert!(d.page().get_helping() && !d.see("Let My Local Model Write More"));
    d.look("81-model-at-work");

    // The reply waits while a question is being changed.
    d.page().invoke_change("3".into());
    d.page().set_edit_text("Half a sen".into());
    *helper.reply.lock().expect("lock") = Some(Ok(
        "{\"questions\":[{\"id\":\"2\",\"source\":\"The sky is ___ and blue.\",\"ask\":\"The sky is ___ and blue.\",\"way\":\"say\",\"choices\":[],\"needs\":\"nothing\"}]}".into(),
    ));
    let arrived = || {
        let started = Instant::now();
        while helper.reply.lock().expect("lock").is_some() {
            assert!(started.elapsed() < Duration::from_secs(10), "never asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        Desk::pass(Duration::from_millis(600));
    };
    arrived();
    assert!(d.page().get_helping());
    assert_eq!(d.page().get_edit_text(), "Half a sen");
    d.tap("Cancel");
    Desk::pass(Duration::from_millis(600));
    assert!(!d.page().get_helping());
    assert!(!d.row("2").kept, "offered now");
    assert_eq!(d.page().get_go(), "I Checked These. Start");
    assert!(d.work().checked().cards.is_empty(), "nobody agreed yet");
    d.look("82-model-wrote");
    let asked = helper.asked.lock().expect("lock").clone();
    assert!(asked.len() == 1 && asked[0].contains("small:1b") && asked[0].contains("The sky"));
    assert!(asked[0].starts_with("http://127.0.0.1"), "{asked:?}");
    d.tap("I Checked These. Start");
    assert_eq!(d.page().get_pages(), 3);
}

#[test]
fn a_local_model_that_does_not_answer_changes_nothing() {
    let text = "1. 2 + 2 = ___\n2. The sky is ___ and blue.\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    let helper = Arc::new(FakeHelper::default());
    *helper.reply.lock().expect("lock") = Some(Err("it is not running".into()));
    {
        let mut state = d.state.lock().expect("lock");
        state.child.helper = Arc::clone(&helper) as Arc<dyn Helper>;
        state.route_snapshot.suggested_model = Some("small:1b".into());
    }
    d.tap("Open Child View");
    let before = d.groups();
    d.tap("Let My Local Model Write More");
    let started = Instant::now();
    while d.page().get_helping() {
        assert!(started.elapsed() < Duration::from_secs(10), "never done");
        Desk::pass(Duration::from_millis(50));
    }
    assert!(d.page().get_status().contains("it is not running"));
    assert_eq!(d.groups(), before);
    assert!(
        d.see("Let My Local Model Write More"),
        "it can be tried again"
    );
}

#[test]
fn a_long_sheet_says_each_reason_once() {
    let sums: Vec<String> = (1..=24)
        .map(|n| format!("{n}. {} + {} = ___", n % 6 + 1, n % 4 + 1))
        .collect();
    let chart: Vec<String> = (25..=40)
        .map(|n| format!("{n}. How many children like pet {n}? ___"))
        .collect();
    let text = format!(
        "Spring Math\n\nAdd.\n\n{}\n\nUse the chart.\n\n{}\n",
        sums.join("\n"),
        chart.join("\n")
    );
    let d = Desk::new(&text, EducationLevel::Grade(2), Tools::All);
    d.tap("Open Child View");
    let groups = d.groups();
    assert_eq!(groups.len(), 2, "{groups:?}");
    assert_eq!((groups[0].2.len(), groups[1].2.len()), (24, 16));
    assert!(groups[1].1.contains("Use the chart."));
    d.look("83-long-sheet");
    d.tap("I Checked These. Start");
    assert_eq!(d.page().get_pages(), 25);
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

#[test]
fn every_question_says_whether_the_child_sees_a_picture() {
    let text = "1. 2 + 2 = ___\n2. What color is the sky?\n3. How many apples?   3   4   5\n4. Draw a cat.\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.tap("Open Child View");
    assert!(d.see("Taps a number up to 10. With a picture"));
    assert_eq!(d.row("2").answers, "Says the answer. No picture");
    assert_eq!(d.row("3").answers, "Taps one: 3, 4, 5. No picture");
    assert!(d.row("3").kept && d.row("4").answers.is_empty());
}

#[test]
fn start_never_undoes_what_another_window_decided() {
    let text = "Winter\n\n1. 2 + 2 = ___\n2. 3 + 1 = ___\n3. 4 + 1 = ___\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.tap("Open Child View");
    let sheet = read_worksheet(text);
    let mine = Some(homeworky::early::Choice::Mine);
    d.work()
        .check(|c| c.set(&sheet.cards[1], mine.clone()))
        .expect("the other window");
    d.tap("I Checked These. Start");
    assert_eq!(
        d.page().get_mode(),
        mode::GROWN_UP,
        "the list is not as it was"
    );
    assert!(d.see("Another window has changed this list. Please look at it again, then start."));
    assert_eq!(d.work().checked().choice(&sheet.cards[1]), mine.as_ref());
    assert!(d.row("2").kept && !d.row("1").kept);
    d.tap("Start");
    assert_eq!(d.page().get_pages(), 3);
}

#[test]
fn one_press_for_all_stands_out_when_nothing_is_ready() {
    let text = "Use the chart.\n\n1. How many children like cats? ___\n2. How many children like dogs? ___\n3. Draw a cat.\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    d.tap("Open Child View");
    let groups = d.page().get_groups();
    let main: Vec<String> = groups
        .iter()
        .filter(|g| g.ask_first)
        .map(|g| g.ask_all.into())
        .collect();
    assert_eq!(main, ["Ask These 2 Too"]);
    assert!(d.page().get_advice().contains("press Ask These 2 Too"));
    d.look("84-nothing-ready");
    d.tap("Ask These 2 Too");
    assert!(d.page().get_groups().iter().all(|g| !g.ask_first));
    d.tap("Start");
    assert_eq!(d.page().get_pages(), 3);
}

#[test]
fn a_model_that_helps_with_nothing_says_so() {
    let text = "1. 2 + 2 = ___\n2. The sky is ___ and blue.\n";
    let d = Desk::new(text, EducationLevel::Grade(1), Tools::All);
    let helper = Arc::new(FakeHelper::default());
    *helper.reply.lock().expect("lock") = Some(Ok("{\"questions\":[]}".into()));
    {
        let mut state = d.state.lock().expect("lock");
        state.child.helper = Arc::clone(&helper) as Arc<dyn Helper>;
        state.route_snapshot.suggested_model = Some("small:1b".into());
    }
    d.tap("Open Child View");
    d.tap("Let My Local Model Write More");
    let started = Instant::now();
    while d.page().get_helping() {
        assert!(started.elapsed() < Duration::from_secs(10), "never done");
        Desk::pass(Duration::from_millis(50));
    }
    assert!(d.see("Your local model wrote nothing that I can use. The list is as before."));
    assert!(d.see("Let My Local Model Write More"), "for another try");
}
