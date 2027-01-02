//! The child view: one worksheet question on a page, for children who cannot read yet.
//!
//! [`homeworky::early`] turns the worksheet into questions, matches spoken words and keeps the
//! child's answers. This module moves between the pages, reads them out and fills the grown-up
//! page. Every step works by tapping alone; a voice and a speech tool only add to it.

use std::collections::HashSet;
use std::fmt::{Debug, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use homeworky::early::{
    Answer, Card, ChildWork, Entry, Picture, Task, Worksheet, aloud, assignment_text, is_early,
    number_word, read_worksheet, understand,
};
use homeworky::paths::JobLayout;
use homeworky::read_aloud::{LocalTtsBackend, SpeechSegment, detect_local_tts, speak_local_until};
use homeworky::retention::Config;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::voice::{phase, target};
use crate::{ChildChoice, ChildPage, ChildRow, GuiState, MainWindow, lock_state};

/// Values of `ChildPage.mode`.
pub mod mode {
    /// The normal window.
    pub const CLOSED: i32 = 0;
    /// One question on a page.
    pub const CHILD: i32 = 1;
    /// The list for the grown-up.
    pub const GROWN_UP: i32 = 2;
}

/// Values of `ChildPage.kind`.
pub mod kind {
    /// A grid of choices or numbers.
    pub const CHOICES: i32 = 1;
    /// Tens and ones.
    pub const TENS_AND_ONES: i32 = 2;
    /// A spoken answer.
    pub const SAY: i32 = 3;
    /// After the last question.
    pub const END: i32 = 4;
}

/// How long Talk waits for the voice to fall silent, so the microphone does not hear it.
const QUIET_WAIT: Duration = Duration::from_millis(400);

const NO_VOICE: &str = "This computer has no voice, so nothing is read out. Please read each question to your child. On Linux, the package speech-dispatcher adds a voice.";
const NO_SPEECH_TOOL: &str = "No speech tool is set up, so there is no Talk button. Everything works by tapping. To add one, press Talk on the New Assignment page.";

/// The system voice. Tests use a stand-in, so they never make a sound.
pub trait Speaker: Debug + Send + Sync {
    /// Whether this computer can read text out.
    fn ready(&self) -> bool;
    /// Reads `text` out and returns when it is finished, or soon after `stop` is set.
    fn say(&self, text: &str, stop: &AtomicBool);
}

/// The voice that comes with the operating system.
#[derive(Debug)]
pub struct SystemSpeaker;

impl Speaker for SystemSpeaker {
    fn ready(&self) -> bool {
        detect_local_tts() != LocalTtsBackend::Unavailable
    }

    fn say(&self, text: &str, stop: &AtomicBool) {
        let segment = SpeechSegment {
            text: text.to_owned(),
            pause_after_ms: 0,
        };
        // The words stay on screen, and Hear It Again tries once more.
        let _ = speak_local_until(&[segment], detect_local_tts(), stop);
    }
}

/// State of the child view kept in [`GuiState`].
#[derive(Clone, Debug)]
pub struct ChildDesk {
    /// Reads the questions out.
    pub speaker: Arc<dyn Speaker>,
    /// Set to silence what is being read now.
    stop: Arc<AtomicBool>,
    /// Held while something is read, so two voices never talk at once.
    mouth: Arc<Mutex<()>>,
    /// Assignments for which the offer was turned down.
    declined: HashSet<String>,
    job_id: String,
    title: String,
    sheet: Worksheet,
    /// The questions for the child, from `sheet`.
    cards: Vec<Card>,
    work: Option<ChildWork>,
    page: usize,
    /// What is chosen on this page and not saved yet.
    pending: Option<Answer>,
    /// Whether `pending` came from the speech tool and not from a tap.
    by_voice: bool,
    /// Spoken words that are not an answer yet: waiting for "Yes", unsure or not understood.
    heard: Option<String>,
    /// Questions for which counting together was offered already.
    offered: HashSet<String>,
}

impl Default for ChildDesk {
    fn default() -> Self {
        Self {
            speaker: Arc::new(SystemSpeaker),
            stop: Arc::default(),
            mouth: Arc::default(),
            declined: HashSet::new(),
            job_id: String::new(),
            title: String::new(),
            sheet: Worksheet::default(),
            cards: Vec::new(),
            work: None,
            page: 0,
            pending: None,
            by_voice: false,
            heard: None,
            offered: HashSet::new(),
        }
    }
}

impl ChildDesk {
    /// Reads `text` out in the background, in place of whatever is being read.
    fn say(&mut self, text: &str) {
        self.stop.store(true, Ordering::Release);
        self.stop = Arc::default();
        if text.is_empty() || !self.speaker.ready() {
            return;
        }
        let (speaker, stop, mouth) = (
            Arc::clone(&self.speaker),
            Arc::clone(&self.stop),
            Arc::clone(&self.mouth),
        );
        let text = aloud(text);
        std::thread::spawn(move || {
            let _turn = mouth.lock().unwrap_or_else(PoisonError::into_inner);
            if !stop.load(Ordering::Acquire) {
                speaker.say(&text, &stop);
            }
        });
    }

    /// Falls silent, and waits a moment until it is.
    fn hush(&self) {
        self.stop.store(true, Ordering::Release);
        let started = Instant::now();
        while self.mouth.try_lock().is_err() && started.elapsed() < QUIET_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn card(&self) -> Option<&Card> {
        self.cards.get(self.page)
    }

    /// Names the page on screen, so spoken words never land on another one.
    pub(crate) fn place(&self) -> Option<(String, String)> {
        let card = self.card()?;
        Some((
            format!("{}/{}", self.job_id, card.id),
            format!("question {} of '{}'", card.id, self.title),
        ))
    }

    /// Saves what is chosen on this page, or the words that were not confirmed yet.
    fn keep(&mut self) -> Result<(), String> {
        if self.pending.is_none() {
            self.pending = self.heard.take().map(Answer::Heard);
        }
        let (Some(card), Some(answer)) = (self.cards.get(self.page), self.pending.clone()) else {
            return Ok(());
        };
        let Some(work) = self.work.as_mut() else {
            return Ok(());
        };
        work.set_answer(card, answer).map_err(|e| e.to_string())?;
        self.pending = None;
        Ok(())
    }

    /// Keeps words that are no answer yet, unless something is chosen already.
    fn remember(&mut self, text: &str) {
        if self.pending.is_none() && !text.is_empty() {
            self.heard = Some(text.to_owned());
        }
    }

    /// Saves a choice that was not handed in and falls silent before the app exits.
    pub fn shut_down(&mut self) {
        let _ = self.keep();
        self.hush();
    }
}

fn layout_of(guard: &GuiState, job_id: &str) -> Result<JobLayout, String> {
    guard.data_dir.job(job_id).map_err(|e| e.to_string())
}

/// Whether the open assignment gets the offer: a young learner, not turned down, and something
/// on the page for a child.
pub(crate) fn sync_offer(guard: &GuiState, win: &MainWindow) {
    let offer = guard.jobs.get(guard.selected_job).is_some_and(|job| {
        is_early(&job.level)
            && !guard.child.declined.contains(&job.job_id)
            && layout_of(guard, &job.job_id).is_ok_and(|layout| {
                read_worksheet(&assignment_text(&layout))
                    .for_child()
                    .next()
                    .is_some()
            })
    });
    win.global::<ChildPage>().set_offer(offer);
}

/// Opens the grown-up page of the selected assignment.
fn open(guard: &mut GuiState, win: &MainWindow) {
    let Some(job) = guard.jobs.get(guard.selected_job) else {
        win.set_status_message("Save a worksheet first. Then open Child View.".into());
        return;
    };
    let (job_id, title, finished) = (
        job.job_id.clone(),
        job.title.clone(),
        job.completed_stages >= 9,
    );
    let opened = layout_of(guard, &job_id).and_then(|layout| {
        let work = ChildWork::open(&layout).map_err(|e| e.to_string())?;
        Ok((read_worksheet(&assignment_text(&layout)), work))
    });
    let (sheet, work) = match opened {
        Ok(found) => found,
        Err(why) => {
            win.set_status_message(SharedString::from(why));
            return;
        }
    };
    // Neither a guide being read aloud nor a recording for another box goes on behind this view.
    guard.tts_stop.store(true, Ordering::Release);
    guard.voice.cancel(win);
    let desk = &mut guard.child;
    desk.cards = sheet.for_child().cloned().collect();
    (desk.job_id, desk.title, desk.sheet, desk.work) = (job_id, title, sheet, Some(work));
    (desk.page, desk.pending, desk.heard) = (0, None, None);
    desk.offered.clear();
    let ui = win.global::<ChildPage>();
    ui.set_finished(finished);
    ui.set_status(SharedString::default());
    tell_what_is_missing(guard, win);
    show_grown_up(guard, win);
}

/// Checks the voice and the speech tool. What is missing is explained the first time only;
/// after that one short line says it.
fn tell_what_is_missing(guard: &GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    let can_hear = guard.child.speaker.ready();
    let can_talk = guard
        .voice
        .backend
        .prepare(&guard.data_dir, &crate::voice::spoken_language(guard, win))
        .is_ok();
    ui.set_can_hear(can_hear);
    ui.set_can_talk(can_talk);
    ui.set_tools(SharedString::from(format!(
        "Reading aloud: {}. Talking: {}.",
        if can_hear { "ready" } else { "no voice found" },
        if can_talk { "ready" } else { "not set up" },
    )));
    let mut missing = Vec::new();
    if !can_hear {
        missing.push(NO_VOICE);
    }
    if !can_talk {
        missing.push(NO_SPEECH_TOOL);
    }
    ui.set_notice(SharedString::default());
    if missing.is_empty() {
        return;
    }
    if let Ok(mut config) = Config::load_or_default(&guard.data_dir)
        && !config.child_view_explained
    {
        ui.set_notice(SharedString::from(missing.join("\n")));
        config.child_view_explained = true;
        let _ = config.save(&guard.data_dir);
    }
}

/// What the child did with one question, in words.
fn in_words(entry: Option<&Entry>) -> String {
    match entry.and_then(|e| e.answer.as_ref()) {
        None => "Not answered yet".to_owned(),
        Some(Answer::Skipped) => "Skipped".to_owned(),
        Some(Answer::Told) => "Your child told you the answer".to_owned(),
        Some(Answer::Said(text)) => format!("Your child said: {text}"),
        Some(Answer::Heard(text)) => {
            format!("The app heard: {text}. Your child did not confirm it")
        }
        Some(answer) => format!("Your child chose {}", answer.words()),
    }
}

fn before_that(entry: Option<&Entry>) -> String {
    let earlier: Vec<String> =
        entry.map_or_default(|e| e.earlier.iter().map(Answer::words).collect());
    if earlier.is_empty() {
        String::new()
    } else {
        format!(". Before that: {}", earlier.join(", then "))
    }
}

/// An answer to a question that is no longer on the worksheet.
fn old_row(entry: &Entry) -> ChildRow {
    ChildRow {
        question: format!(
            "From before the worksheet changed: {}. {}",
            entry.id, entry.question
        )
        .into(),
        child: format!("{}{}", in_words(Some(entry)), before_that(Some(entry))).into(),
        why: SharedString::default(),
        note: entry.grown_up.as_deref().unwrap_or_default().into(),
        old: true,
    }
}

/// What the grown-up reads about one question.
fn row_for(desk: &ChildDesk, card: &Card) -> ChildRow {
    let entry = desk.work.as_ref().and_then(|w| w.entry(card));
    let mut child = in_words(entry);
    if let (Some(Answer::Number(n)), Some(known)) =
        (entry.and_then(|e| e.answer.as_ref()), card.answer)
        && *n != known
    {
        child = format!("{child}. The app counted {known}");
    }
    child.push_str(&before_that(entry));
    ChildRow {
        question: format!("{}. {}", card.id, card.source).into(),
        child: child.into(),
        why: match &card.task {
            Task::GrownUp { why } => why.into(),
            _ => SharedString::default(),
        },
        note: entry
            .and_then(|e| e.grown_up.as_deref())
            .unwrap_or_default()
            .into(),
        old: false,
    }
}

fn show_grown_up(guard: &GuiState, win: &MainWindow) {
    let desk = &guard.child;
    let ui = win.global::<ChildPage>();
    let answer = |c: &&Card| desk.work.as_ref().and_then(|w| w.answer(c)).cloned();
    let given: Vec<Answer> = desk.cards.iter().filter_map(|c| answer(&c)).collect();
    let skipped = given.iter().filter(|a| **a == Answer::Skipped).count();
    let unsure = given
        .iter()
        .filter(|a| matches!(a, Answer::Heard(_)))
        .count();
    let answered = given.len() - skipped - unsure;
    let for_you = desk.sheet.cards.len() - desk.cards.len();
    let mut summary = if desk.cards.is_empty() {
        "There is no question here that a child can tap.".to_owned()
    } else {
        format!(
            "Answered: {answered} of {}. Skipped: {skipped}. To do with you: {for_you}.",
            desk.cards.len()
        )
    };
    if unsure > 0 {
        let _ = write!(summary, " Not confirmed: {unsure}.");
    }
    let old: Vec<ChildRow> = desk
        .work
        .as_ref()
        .map_or_default(|w| w.left_over(&desk.sheet).into_iter().map(old_row).collect());
    if !old.is_empty() {
        let _ = write!(
            summary,
            "\nAnswers from before the worksheet changed: {}. They are at the end of the list.",
            old.len()
        );
    }
    for note in &desk.sheet.notes {
        summary.push('\n');
        summary.push_str(note);
    }
    ui.set_title(SharedString::from(&desk.title));
    ui.set_summary(summary.into());
    ui.set_can_start(!desk.cards.is_empty());
    ui.set_started(!given.is_empty());
    ui.set_all_done(answered + skipped == desk.cards.len());
    let mut rows: Vec<ChildRow> = desk.sheet.cards.iter().map(|c| row_for(desk, c)).collect();
    rows.extend(old);
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_mode(mode::GROWN_UP);
}

/// The drawing of a figure without its title and margins, as large as it can be.
fn cropped(spec: &str) -> Option<(Image, String)> {
    let figure = homeworky::figures::render(spec).ok()?;
    let drawn = Image::load_from_svg_data(figure.svg.as_bytes()).ok()?;
    let pixels = drawn.to_rgba8()?;
    let (width, height) = (pixels.width(), pixels.height());
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (y, row) in (0..height).zip(pixels.as_slice().chunks(width.max(1) as usize)) {
        if y < figure.content_top {
            continue;
        }
        for (x, p) in (0..width).zip(row) {
            if p.a > 0 && (p.r < 250 || p.g < 250 || p.b < 250) {
                (left, right) = (left.min(x), right.max(x + 1));
                (top, bottom) = (top.min(y), bottom.max(y + 1));
            }
        }
    }
    if right <= left || bottom <= top {
        return None;
    }
    let (w, h) = (right - left + 4, bottom - top + 4);
    let (x, y) = (i64::from(left) - 2, i64::from(top) - 2);
    let tag_end = figure.svg.find('>')?;
    let body = figure.svg.get(tag_end + 1..)?;
    // Three times the size, so it stays sharp when it is scaled to the page.
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{x} {y} {w} {h}\">{body}",
        w * 3,
        h * 3
    );
    let image = Image::load_from_svg_data(svg.as_bytes()).ok()?;
    Some((image, figure.alt))
}

/// Numbers on one grid: all of them in rows that are easy to follow.
const fn number_columns(highest: u32) -> i32 {
    if highest <= 10 { 6 } else { 7 }
}

/// Shows the page `desk.page` and reads it out, after `before`.
fn show_page(guard: &mut GuiState, win: &MainWindow, before: &str) {
    let ui = win.global::<ChildPage>();
    let desk = &mut guard.child;
    (desk.pending, desk.heard) = (None, None);
    let as_int = |n: usize| i32::try_from(n).unwrap_or(0);
    ui.set_page(as_int(desk.page));
    ui.set_pages(as_int(desk.cards.len() + 1));
    ui.set_thanks(before.into());
    ui.set_message(SharedString::default());
    ui.set_heard(SharedString::default());
    ui.set_ask_heard(false);
    ui.set_told(false);
    ui.set_offer_count(false);
    ui.set_counting(false);
    ui.set_has_picture(false);
    ui.set_has_story(false);
    ui.set_mode(mode::CHILD);
    let Some(card) = desk.card().cloned() else {
        let text = "This is the last page. Show your grown-up.";
        ui.set_kind(kind::END);
        ui.set_question(text.into());
        desk.say(&join(before, text));
        return;
    };
    ui.set_question(SharedString::from(&card.show));
    if let Some((image, alt)) = card.picture.as_ref().and_then(|p| cropped(&p.spec())) {
        ui.set_picture(image);
        ui.set_picture_alt(alt.into());
        ui.set_has_picture(true);
    }
    if let Some(story) = &card.story {
        ui.set_story(story.into());
        ui.set_has_story(true);
    }
    ui.set_numbers(false);
    match &card.task {
        Task::Number { highest } if *highest <= 20 => {
            ui.set_kind(kind::CHOICES);
            ui.set_numbers(true);
            ui.set_columns(number_columns(*highest));
        }
        Task::Number { .. } => ui.set_kind(kind::TENS_AND_ONES),
        Task::Choose { options, .. } => {
            ui.set_kind(kind::CHOICES);
            let long = options.iter().any(|o| o.chars().count() > 22);
            ui.set_columns(if long {
                1
            } else if options.len() == 4 {
                2
            } else {
                3
            });
        }
        Task::Say | Task::GrownUp { .. } => ui.set_kind(kind::SAY),
    }
    let saved = desk.work.as_ref().and_then(|w| w.answer(&card)).cloned();
    match saved {
        Some(Answer::Heard(text)) if card.task == Task::Say => {
            show_answer(guard, win, None);
            ask_heard(guard, win, &text);
        }
        Some(Answer::Heard(_) | Answer::Skipped) | None => show_answer(guard, win, None),
        answer => show_answer(guard, win, answer),
    }
    // A new story is read before its first question. The Story button reads it again.
    let desk = &mut guard.child;
    let told = desk.page > 0
        && desk.cards.get(desk.page - 1).and_then(|c| c.story.as_ref()) == card.story.as_ref();
    let story = card.story.as_deref().filter(|_| !told).unwrap_or_default();
    desk.say(&join(&join(before, story), &card.say));
}

/// Shows spoken words with the question whether they are right.
fn ask_heard(guard: &mut GuiState, win: &MainWindow, text: &str) {
    let ui = win.global::<ChildPage>();
    guard.child.heard = Some(text.to_owned());
    ui.set_heard(text.into());
    ui.set_ask_heard(true);
    ui.set_message("Is this what you said?".into());
}

fn join(a: &str, b: &str) -> String {
    format!("{a} {b}").trim().to_owned()
}

/// Marks `answer` on the page as the one Next will save.
fn show_answer(guard: &mut GuiState, win: &MainWindow, answer: Option<Answer>) {
    let ui = win.global::<ChildPage>();
    let desk = &mut guard.child;
    let Some(card) = desk.card().cloned() else {
        return;
    };
    let choices: Vec<ChildChoice> = match &card.task {
        Task::Number { highest } if *highest <= 20 => (0..=*highest)
            .map(|n| ChildChoice {
                label: n.to_string().into(),
                chosen: answer == Some(Answer::Number(n)),
            })
            .collect(),
        Task::Number { .. } => {
            let digit = |n: u32| i32::try_from(n).unwrap_or(-1);
            let (tens, ones) = match answer {
                Some(Answer::Number(n)) => (digit(n / 10), digit(n % 10)),
                _ => (-1, -1),
            };
            ui.set_tens(tens);
            ui.set_ones(ones);
            Vec::new()
        }
        Task::Choose { options, .. } => options
            .iter()
            .map(|o| ChildChoice {
                label: o.into(),
                chosen: matches!(&answer, Some(Answer::Chosen(items)) if items.contains(o)),
            })
            .collect(),
        Task::Say | Task::GrownUp { .. } => {
            ui.set_told(answer == Some(Answer::Told));
            ui.set_heard(match &answer {
                Some(Answer::Said(text)) => text.into(),
                _ => SharedString::default(),
            });
            ui.set_ask_heard(false);
            Vec::new()
        }
    };
    // Changing the rows in place keeps the keyboard focus on the tile.
    let old = ui.get_choices();
    if old.row_count() == choices.len() && old.iter().zip(&choices).all(|(a, b)| a.label == b.label)
    {
        for (i, choice) in choices.into_iter().enumerate() {
            old.set_row_data(i, choice);
        }
    } else {
        ui.set_choices(ModelRc::new(VecModel::from(choices)));
    }
    ui.set_answered(answer.is_some());
    if answer.is_some() {
        desk.heard = None;
    }
    desk.pending = answer;
    desk.by_voice = false;
}

fn tap_choice(guard: &mut GuiState, win: &MainWindow, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let desk = &guard.child;
    let Some(card) = desk.card().cloned() else {
        return;
    };
    let (answer, label) = match &card.task {
        Task::Number { highest } => {
            let Some(n) = u32::try_from(index).ok().filter(|n| n <= highest) else {
                return;
            };
            (Some(Answer::Number(n)), number_word(n))
        }
        Task::Choose { options, many } => {
            let Some(label) = options.get(index).cloned() else {
                return;
            };
            let mut chosen = match (&desk.pending, many) {
                (Some(Answer::Chosen(items)), true) => items.clone(),
                _ => Vec::new(),
            };
            if let Some(at) = chosen.iter().position(|c| *c == label) {
                chosen.remove(at);
            } else {
                chosen.push(label.clone());
            }
            // In the order of the page, whatever the order of the taps.
            let chosen: Vec<String> = options
                .iter()
                .filter(|o| chosen.contains(o))
                .cloned()
                .collect();
            (
                (!chosen.is_empty()).then_some(Answer::Chosen(chosen)),
                label,
            )
        }
        Task::Say | Task::GrownUp { .. } => return,
    };
    win.global::<ChildPage>()
        .set_message(SharedString::default());
    show_answer(guard, win, answer);
    guard.child.say(&label);
}

fn tap_digit(guard: &mut GuiState, win: &MainWindow, digit: i32, is_tens: bool) {
    let ui = win.global::<ChildPage>();
    let (tens, ones) = if is_tens {
        (digit, ui.get_ones())
    } else {
        (ui.get_tens(), digit)
    };
    let Ok(n) = u32::try_from(tens.max(0) * 10 + ones.max(0)) else {
        return;
    };
    ui.set_message(SharedString::default());
    show_answer(guard, win, Some(Answer::Number(n)));
    guard.child.say(&number_word(n));
}

/// Saves the page. When that fails the child is told to fetch someone, and the page stays.
fn saved(guard: &mut GuiState, win: &MainWindow) -> bool {
    let Err(why) = guard.child.keep() else {
        return true;
    };
    let ui = win.global::<ChildPage>();
    let text = "I could not save that. Please get your grown-up.";
    ui.set_message(text.into());
    ui.set_status(SharedString::from(why));
    guard.child.say(text);
    false
}

fn next(guard: &mut GuiState, win: &MainWindow) {
    let Some(card) = guard.child.card().cloned() else {
        return;
    };
    let Some(answer) = guard.child.pending.clone() else {
        return;
    };
    if !saved(guard, win) {
        return;
    }
    if card.count_together(&answer) && guard.child.offered.insert(card.id.clone()) {
        let text = "I counted a different number. We can count together.";
        let ui = win.global::<ChildPage>();
        ui.set_thanks(SharedString::default());
        ui.set_message(text.into());
        ui.set_offer_count(true);
        guard.child.pending = Some(answer);
        guard.child.say(text);
        return;
    }
    guard.child.page += 1;
    show_page(guard, win, &card.thanks(&answer));
}

fn skip(guard: &mut GuiState, win: &MainWindow) {
    let Some(card) = guard.child.card().cloned() else {
        return;
    };
    // Skip means "go on". What is chosen or said already is kept.
    let desk = &mut guard.child;
    let heard = desk.heard.take().map(Answer::Heard);
    let answer = desk.pending.take().or(heard).unwrap_or(Answer::Skipped);
    desk.pending = Some(answer.clone());
    if saved(guard, win) {
        guard.child.page += 1;
        show_page(guard, win, &card.thanks(&answer));
    }
}

fn back(guard: &mut GuiState, win: &MainWindow) {
    if guard.child.page > 0 && saved(guard, win) {
        guard.child.page -= 1;
        show_page(guard, win, "");
    }
}

fn hear(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    let text = if ui.get_counting() {
        "Tap each one. We count together.".to_owned()
    } else if ui.get_offer_count() {
        ui.get_message().to_string()
    } else {
        guard
            .child
            .card()
            .map_or_else(|| ui.get_question().to_string(), |c| c.say.clone())
    };
    guard.child.say(&text);
}

/// Uses what the speech tool heard. Words that fit no choice are never guessed.
fn heard(guard: &mut GuiState, win: &MainWindow, text: &str, unsure: bool) {
    let Some(card) = guard.child.card().cloned() else {
        return;
    };
    let ui = win.global::<ChildPage>();
    let choices_again = |lead: String| match &card.task {
        Task::Choose { options, .. } => format!("{lead} {}.", options.join(", ")),
        _ => lead,
    };
    let (shown, spoken) = if card.task == Task::Say {
        let text = text.trim();
        show_answer(guard, win, None);
        ask_heard(guard, win, text);
        let shown = "Is this what you said?";
        (shown.to_owned(), format!("{text}. {shown}"))
    } else {
        let found = understand(&card, text);
        // Talking again means the last words were wrong, so they must not stay chosen.
        if guard.child.by_voice && (unsure || found.is_none()) {
            show_answer(guard, win, None);
        }
        match found {
            Some(answer) if !unsure => {
                let words = answer.words();
                show_answer(guard, win, Some(answer));
                guard.child.by_voice = true;
                let line = format!("I heard {words}.");
                (
                    line.clone(),
                    format!("{line} If that is not right, tap your answer."),
                )
            }
            Some(answer) => {
                guard.child.remember(&answer.words());
                let line = format!("Did you say {}? Tap it, or talk again.", answer.words());
                (line.clone(), line)
            }
            None => {
                guard.child.remember(text.trim());
                let line = "I am not sure what I heard. Tap your answer, or talk again.";
                (line.to_owned(), choices_again(line.to_owned()))
            }
        }
    };
    ui.set_message(shown.into());
    guard.child.say(&spoken);
}

fn keep_heard(guard: &mut GuiState, win: &MainWindow) {
    if let Some(text) = guard.child.heard.take() {
        show_answer(guard, win, Some(Answer::Said(text)));
        win.global::<ChildPage>()
            .set_message(SharedString::default());
    }
}

fn told(guard: &mut GuiState, win: &MainWindow) {
    guard.child.heard = None;
    show_answer(guard, win, Some(Answer::Told));
    win.global::<ChildPage>()
        .set_message(SharedString::default());
    guard.child.say("You told your grown-up.");
}

/// Runs after each tick of the microphone and hands the words to this page.
pub(crate) fn after_voice_tick(guard: &mut GuiState, win: &MainWindow) {
    if win.global::<ChildPage>().get_mode() != mode::CHILD
        || win.get_voice_target() != target::CHILD
    {
        return;
    }
    let ui = win.global::<ChildPage>();
    match win.get_voice_phase() {
        phase::REVIEW => {
            let (text, unsure) = (win.get_voice_transcript(), win.get_voice_unsure());
            guard.voice.cancel(win);
            heard(guard, win, &text, unsure);
        }
        phase::PROBLEM => {
            guard.voice.cancel(win);
            let text = "I did not hear that. Talk again, or tap.";
            ui.set_message(text.into());
            guard.child.say(text);
        }
        phase::SETUP => {
            guard.voice.cancel(win);
            ui.set_can_talk(false);
            let text = "Talking does not work now. You can tap.";
            ui.set_message(text.into());
            guard.child.say(text);
        }
        _ => {}
    }
}

fn talk(guard: &mut GuiState, win: &MainWindow) {
    if win.get_voice_phase() == phase::IDLE {
        guard.child.hush();
        win.global::<ChildPage>()
            .set_message(SharedString::default());
    }
    crate::voice::press_or_finish(guard, win, target::CHILD);
    // The microphone may not have opened.
    after_voice_tick(guard, win);
}

/// A single object, for counting one by one.
fn one_thing(picture: &Picture) -> Option<Image> {
    let one = Picture {
        shape: picture.shape,
        groups: vec![1],
        taken: 0,
        frame: false,
    };
    cropped(&one.spec()).map(|(image, _)| image)
}

fn count_together(guard: &mut GuiState, win: &MainWindow) {
    let Some(picture) = guard.child.card().and_then(|c| c.picture.clone()) else {
        return;
    };
    let ui = win.global::<ChildPage>();
    let things = vec![0; picture.total() as usize];
    ui.set_things(ModelRc::new(VecModel::from(things)));
    ui.set_thing(one_thing(&picture).unwrap_or_default());
    ui.set_count_line(SharedString::default());
    ui.set_counted(false);
    ui.set_counting(true);
    guard.child.say("Tap each one. We count together.");
}

fn tap_thing(guard: &mut GuiState, win: &MainWindow, index: i32) {
    let ui = win.global::<ChildPage>();
    let things = ui.get_things();
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    // Each object counts once, however often it is tapped.
    if things.row_data(index) != Some(0) {
        return;
    }
    let count = things.iter().filter(|n| *n > 0).count() + 1;
    things.set_row_data(index, i32::try_from(count).unwrap_or(0));
    let word = number_word(u32::try_from(count).unwrap_or(0));
    let all = count == things.row_count();
    ui.set_counted(all);
    let line = if all {
        format!("We counted {count}.")
    } else {
        count.to_string()
    };
    ui.set_count_line(line.into());
    guard.child.say(&if all {
        format!("{word}. We counted {word}.")
    } else {
        word
    });
}

fn done_counting(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    ui.set_counting(false);
    ui.set_offer_count(false);
    let text = "You can pick a number again, or go on.";
    ui.set_message(text.into());
    guard.child.say(text);
}

/// Shows the grown-up page after the held button.
fn leave(guard: &mut GuiState, win: &MainWindow) {
    guard.voice.cancel(win);
    let kept = guard.child.keep();
    guard.child.say("");
    win.global::<ChildPage>().set_status(match kept {
        Ok(()) => SharedString::default(),
        Err(why) => why.into(),
    });
    show_grown_up(guard, win);
}

fn close(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    if ui.get_finished() {
        win.set_workspace_mode(0);
        win.set_job_tab(0);
    }
    ui.set_mode(mode::CLOSED);
    sync_offer(guard, win);
}

fn start(guard: &mut GuiState, win: &MainWindow) {
    let desk = &mut guard.child;
    if desk.cards.is_empty() {
        return;
    }
    let open = desk.cards.iter().position(|c| {
        desk.work
            .as_ref()
            .is_none_or(|w| matches!(w.answer(c), None | Some(Answer::Heard(_))))
    });
    desk.page = open.unwrap_or(0);
    show_page(guard, win, "");
}

fn save_note(guard: &mut GuiState, win: &MainWindow, index: i32, text: &str) {
    let desk = &mut guard.child;
    let card = usize::try_from(index)
        .ok()
        .and_then(|i| desk.sheet.cards.get(i));
    let (Some(card), Some(work)) = (card, desk.work.as_mut()) else {
        return;
    };
    let status = match work.set_grown_up(card, text) {
        Ok(()) => "Saved beside your child's answer.".to_owned(),
        Err(err) => err.to_string(),
    };
    win.global::<ChildPage>().set_status(status.into());
    show_grown_up(guard, win);
}

fn print_page(guard: &GuiState, win: &MainWindow) {
    let desk = &guard.child;
    let Some(work) = &desk.work else {
        return;
    };
    let status = match work.write_page(&desk.sheet, &desk.title) {
        Ok(path) => format!(
            "Saved as {}. Open the folder, open the page in a browser and print it there.",
            path.display()
        ),
        Err(err) => err.to_string(),
    };
    win.global::<ChildPage>().set_status(status.into());
}

pub(crate) fn wire_child_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    /// Connects one callback of the page to a function of the state and the window.
    macro_rules! wire {
        ($setter:ident, |$guard:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let (st, weak) = (Arc::clone(state), win.as_weak());
            win.global::<ChildPage>().$setter(move |$($arg),*| {
                if let Some($w) = weak.upgrade() {
                    let $guard = &mut *lock_state(&st);
                    $body;
                }
            });
        }};
    }
    wire!(on_open, |guard, w| open(guard, &w));
    wire!(on_decline, |guard, w| {
        if let Some(job) = guard.jobs.get(guard.selected_job) {
            guard.child.declined.insert(job.job_id.clone());
        }
        sync_offer(guard, &w);
    });
    wire!(on_start, |guard, w| start(guard, &w));
    wire!(on_close, |guard, w| close(guard, &w));
    wire!(on_leave, |guard, w| leave(guard, &w));
    wire!(on_tap_choice, |guard, w, i| tap_choice(guard, &w, i));
    wire!(on_tap_tens, |guard, w, n| tap_digit(guard, &w, n, true));
    wire!(on_tap_ones, |guard, w, n| tap_digit(guard, &w, n, false));
    wire!(on_next, |guard, w| next(guard, &w));
    wire!(on_go_on, |guard, w| next(guard, &w));
    wire!(on_back, |guard, w| back(guard, &w));
    wire!(on_skip, |guard, w| skip(guard, &w));
    wire!(on_hear, |guard, w| hear(guard, &w));
    wire!(on_hear_story, |guard, _w| {
        let story = guard.child.card().and_then(|c| c.story.clone());
        guard.child.say(&story.unwrap_or_default());
    });
    wire!(on_told_grown_up, |guard, w| told(guard, &w));
    wire!(on_keep_heard, |guard, w| keep_heard(guard, &w));
    wire!(on_talk, |guard, w| talk(guard, &w));
    wire!(on_talk_released, |guard, w| {
        crate::voice::release(guard, &w);
    });
    wire!(on_count_together, |guard, w| count_together(guard, &w));
    wire!(on_tap_thing, |guard, w, i| tap_thing(guard, &w, i));
    wire!(on_done_counting, |guard, w| done_counting(guard, &w));
    wire!(on_save_note, |guard, w, i, text| save_note(
        guard, &w, i, &text
    ));
    wire!(on_print_page, |guard, w| print_page(guard, &w));
    {
        let (st, weak) = (Arc::clone(state), win.as_weak());
        win.global::<ChildPage>().on_open_folder(move || {
            let dir = {
                let guard = lock_state(&st);
                layout_of(&guard, &guard.child.job_id)
            };
            let opened = dir.and_then(|layout| {
                layout.create_output_dir().map_err(|e| e.to_string())?;
                crate::workspace::open_folder_in_os(layout.output_dir())
            });
            if let (Err(why), Some(w)) = (opened, weak.upgrade()) {
                w.global::<ChildPage>().set_status(why.into());
            }
        });
    }
}
