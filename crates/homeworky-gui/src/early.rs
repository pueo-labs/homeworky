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
    Answer, Card, Checked, ChildWork, Choice, Entry, Help, Picture, Stand, Task, Way, Worksheet,
    aloud, assignment_text, by_hand, decided, help_request, is_early, is_useful, number_word,
    proposed, read_worksheet, understand,
};
use homeworky::paths::JobLayout;
use homeworky::read_aloud::{LocalTtsBackend, SpeechSegment, detect_local_tts, speak_local_until};
use homeworky::retention::Config;
use homeworky::routes::{LocalOpenAiAdapter, ModelRequest, RouteAdapter as _};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::voice::{phase, target};
use crate::{ChildChoice, ChildGroup, ChildPage, ChildRow, GuiState, MainWindow, lock_state};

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

/// How long the local model may take for one worksheet.
const HELP_LIMIT: Duration = Duration::from_secs(600);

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

/// A model on this computer. Tests use a stand-in.
pub trait Helper: Debug + Send + Sync {
    /// Gives back the reply, or why there is none.
    ///
    /// # Errors
    ///
    /// Returns a message for the grown-up when the model does not answer.
    fn ask(&self, endpoint: &str, request: &ModelRequest) -> Result<String, String>;
}

/// The model server that is set up on this computer.
#[derive(Debug)]
pub struct LocalHelper;

impl Helper for LocalHelper {
    fn ask(&self, endpoint: &str, request: &ModelRequest) -> Result<String, String> {
        // Takes addresses of this computer only.
        let server =
            LocalOpenAiAdapter::from_url(endpoint, HELP_LIMIT).map_err(|e| e.to_string())?;
        server
            .call(request)
            .map(|reply| reply.text)
            .map_err(|e| e.to_string())
    }
}

/// What a local model wrote, or why it did not.
type Reply = Result<String, String>;

/// State of the child view kept in [`GuiState`].
#[derive(Clone, Debug)]
pub struct ChildDesk {
    /// Reads the questions out.
    pub speaker: Arc<dyn Speaker>,
    /// Writes better questions when the grown-up asks for it.
    pub helper: Arc<dyn Helper>,
    /// Where the reply of the local model arrives, while it is awaited.
    reply: Option<Arc<Mutex<Option<Reply>>>>,
    /// Set to silence what is being read now.
    stop: Arc<AtomicBool>,
    /// Held while something is read, so two voices never talk at once.
    mouth: Arc<Mutex<()>>,
    /// Assignments for which the offer was turned down.
    declined: HashSet<String>,
    job_id: String,
    title: String,
    /// The worksheet's text.
    text: String,
    /// The questions before the grown-up decided.
    first: Worksheet,
    /// The worksheet with what the grown-up decided.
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
            helper: Arc::new(LocalHelper),
            reply: None,
            stop: Arc::default(),
            mouth: Arc::default(),
            declined: HashSet::new(),
            job_id: String::new(),
            title: String::new(),
            text: String::new(),
            first: Worksheet::default(),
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

    /// Reads the worksheet again with what the grown-up decided.
    fn read(&mut self) {
        let checked = self.work.as_ref().map(|w| w.checked().clone());
        let checked = checked.unwrap_or_default();
        self.first = proposed(&self.text, &checked);
        self.sheet = decided(&self.first, &checked);
        self.cards = self.sheet.for_child().cloned().collect();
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
/// on the page that a child can tap or say.
pub(crate) fn sync_offer(guard: &GuiState, win: &MainWindow) {
    let offer = guard.jobs.get(guard.selected_job).is_some_and(|job| {
        is_early(&job.level)
            && !guard.child.declined.contains(&job.job_id)
            && layout_of(guard, &job.job_id).is_ok_and(|layout| {
                read_worksheet(&assignment_text(&layout))
                    .cards
                    .iter()
                    .any(|c| c.task != Task::Paper)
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
        Ok((assignment_text(&layout), work))
    });
    let (text, work) = match opened {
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
    (desk.job_id, desk.title, desk.text, desk.work) = (job_id, title, text, Some(work));
    desk.read();
    desk.reply = None;
    (desk.page, desk.pending, desk.heard) = (0, None, None);
    desk.offered.clear();
    let ui = win.global::<ChildPage>();
    ui.set_finished(finished);
    ui.set_status(SharedString::default());
    ui.set_changing(SharedString::default());
    ui.set_noting(SharedString::default());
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
        source: format!("{}. {}", entry.id, entry.question).into(),
        child: format!("{}{}", in_words(Some(entry)), before_that(Some(entry))).into(),
        note: entry.grown_up.as_deref().unwrap_or_default().into(),
        old: true,
        ..ChildRow::default()
    }
}

/// How a question is answered, for the grown-up.
fn answered_with(card: &Card) -> String {
    let how = match &card.task {
        Task::Number { highest } => format!("Taps a number up to {highest}"),
        Task::Choose { options, many } => format!(
            "{}: {}",
            if *many {
                "Taps one or more"
            } else {
                "Taps one"
            },
            options.join(", ")
        ),
        Task::Say => "Says the answer".into(),
        Task::Paper => return String::new(),
    };
    // A picture on the paper does not come through, so this is said at every question.
    let picture = if card.picture.is_some() {
        "With a picture"
    } else {
        "No picture"
    };
    format!("{how}. {picture}")
}

/// The same words, whatever the spaces, blanks and signs.
fn same_words(a: &str, b: &str) -> bool {
    let words = |t: &str| {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    words(a) == words(b)
}

/// What the grown-up reads about one question.
fn row_for(desk: &ChildDesk, card: &Card) -> ChildRow {
    let entry = desk.work.as_ref().and_then(|w| w.entry(card));
    let answer = entry.and_then(|e| e.answer.as_ref());
    let mut child = String::new();
    if answer.is_some() {
        child = in_words(entry);
    }
    if let (Some(Answer::Number(n)), Some(known)) = (answer, card.answer)
        && *n != known
    {
        child = format!("{child}. The app counted {known}");
    }
    child.push_str(&before_that(entry));
    let asked = card.task != Task::Paper;
    let listed = match &card.task {
        Task::Choose { options, .. } => format!("{} {}", card.show, options.join(" ")),
        _ => card.show.clone(),
    };
    let same = asked && (same_words(&card.show, &card.source) || same_words(&listed, &card.source));
    let first = desk.first.cards.iter().find(|c| c.id == card.id);
    let checked = desk.work.as_ref().map(ChildWork::checked);
    let changed = first.zip(checked).and_then(|(c, all)| all.choice(c));
    ChildRow {
        id: card.id.as_str().into(),
        asks: if asked { card.show.as_str() } else { "" }.into(),
        answers: answered_with(card).into(),
        source: if same { "" } else { &card.source }.into(),
        child: child.into(),
        note: entry
            .and_then(|e| e.grown_up.as_deref())
            .unwrap_or_default()
            .into(),
        kept: matches!(card.stand, Stand::Kept(_)),
        changed: matches!(changed, Some(Choice::Changed { .. })),
        ..ChildRow::default()
    }
}

/// The rows of `cards`. A direction or a story stands at the first question it belongs to.
fn rows<'a>(desk: &ChildDesk, cards: impl Iterator<Item = &'a Card>) -> Vec<ChildRow> {
    let (mut above, mut story) = ("", "");
    cards
        .map(|card| {
            let mut row = row_for(desk, card);
            let told = card.story.as_deref().unwrap_or_default();
            if card.above != above || told != story {
                row.above = card.above.as_str().into();
            }
            if told != story {
                row.story = told.into();
            }
            (above, story) = (&card.above, told);
            row
        })
        .collect()
}

/// The questions for the child, then those for the grown-up with each reason said once.
fn groups(desk: &ChildDesk) -> Vec<ChildGroup> {
    let all = &desk.sheet.cards;
    let list = |rows: Vec<ChildRow>| ModelRc::new(VecModel::from(rows));
    let mut out = Vec::new();
    let given = rows(desk, all.iter().filter(|c| !is_kept(c)));
    if !given.is_empty() {
        out.push(ChildGroup {
            title: format!("Your child gets these: {}", given.len()).into(),
            rows: list(given),
            ..ChildGroup::default()
        });
    }
    let mut reasons: Vec<&str> = Vec::new();
    for card in all {
        if let Stand::Kept(why) = &card.stand
            && !reasons.contains(&why.as_str())
        {
            reasons.push(why);
        }
    }
    let count = all.iter().filter(|c| is_kept(c)).count();
    let largest = largest_group(all);
    for (i, why) in reasons.into_iter().enumerate() {
        let cards = || {
            all.iter()
                .filter(move |c| matches!(&c.stand, Stand::Kept(w) if w == why))
        };
        let can_ask = cards().filter(|c| c.task != Task::Paper).count();
        out.push(ChildGroup {
            title: if i == 0 {
                format!("You keep these: {count}").into()
            } else {
                SharedString::default()
            },
            why: why.into(),
            ask_all: if can_ask > 1 {
                format!("Ask These {can_ask} Too").into()
            } else {
                SharedString::default()
            },
            ask_first: largest.is_some_and(|(most, n)| most == why && n == can_ask),
            rows: list(rows(desk, cards())),
        });
    }
    let old = desk.work.as_ref().map_or_default(|w| {
        w.left_over(&desk.sheet)
            .into_iter()
            .map(old_row)
            .collect::<Vec<_>>()
    });
    if !old.is_empty() {
        out.push(ChildGroup {
            title: "Answers from before the questions changed".into(),
            rows: list(old),
            ..ChildGroup::default()
        });
    }
    out
}

/// When one press gives the child nothing: the reason with the most questions that can be asked
/// all the same, and how many there are.
fn largest_group(all: &[Card]) -> Option<(&str, usize)> {
    if all.iter().any(|c| !is_kept(c)) {
        return None;
    }
    let mut best: Option<(&str, usize)> = None;
    for card in all {
        let Stand::Kept(why) = &card.stand else {
            continue;
        };
        let n = all
            .iter()
            .filter(|c| c.stand == card.stand && c.task != Task::Paper)
            .count();
        if n > best.map_or(1, |b| b.1) {
            best = Some((why, n));
        }
    }
    best
}

const fn is_kept(card: &Card) -> bool {
    matches!(card.stand, Stand::Kept(_))
}

fn show_grown_up(guard: &GuiState, win: &MainWindow) {
    let desk = &guard.child;
    let ui = win.global::<ChildPage>();
    let all = &desk.sheet.cards;
    let given: Vec<&Card> = all.iter().filter(|c| !is_kept(c)).collect();
    let to_check = given.iter().filter(|c| c.stand == Stand::Check).count();
    let answers: Vec<&Answer> = given
        .iter()
        .filter_map(|c| desk.work.as_ref().and_then(|w| w.answer(c)))
        .collect();
    let skipped = answers.iter().filter(|a| ***a == Answer::Skipped).count();
    let unsure = answers
        .iter()
        .filter(|a| matches!(a, Answer::Heard(_)))
        .count();
    let answered = answers.len() - skipped - unsure;
    let all_of_them = largest_group(all).map(|(_, n)| {
        format!("I am not sure about these, so nothing is ready yet. Compare with the paper. If the questions are fine without it, press Ask These {n} Too.")
    });
    let advice = if let Some(text) = &all_of_them {
        text
    } else if given.is_empty() {
        "Nothing here is ready for your child yet. Below, press Ask It for a question that is fine, or Change to write one."
    } else if to_check > 0 {
        "Compare with the paper. Pictures do not come through. Change or keep what is not right, then press the button."
    } else if answers.is_empty() && desk.first.cards.iter().all(|c| c.stand == Stand::Ready) {
        "These are plain sums and rows to count. You can start."
    } else if answers.is_empty() {
        "You checked these. You can start."
    } else {
        ""
    };
    let mut summary = String::new();
    if !answers.is_empty() {
        let _ = write!(
            summary,
            "Answered: {answered} of {}. Skipped: {skipped}.",
            given.len()
        );
        if unsure > 0 {
            let _ = write!(summary, " Not confirmed: {unsure}.");
        }
    }
    let go = if given.is_empty() {
        ""
    } else if to_check > 0 {
        "I Checked These. Start"
    } else if answers.is_empty() {
        "Start"
    } else if answered + skipped == given.len() {
        "See The Questions Again"
    } else {
        "Go On With The Questions"
    };
    let tried = desk
        .work
        .as_ref()
        .is_some_and(|w| w.checked().help.is_some());
    let model = guard.route_snapshot.suggested_model.as_deref();
    let helping = desk.reply.is_some();
    ui.set_can_help(model.is_some() && !tried && !helping && is_useful(&desk.sheet));
    ui.set_helping(helping);
    // A rubric or an answer key is long and changes no question, so it comes last.
    let (rest, notes): (Vec<&str>, Vec<&str>) = desk
        .sheet
        .notes
        .iter()
        .map(String::as_str)
        .partition(|n| n.starts_with("I left out"));
    ui.set_notes(notes.join("\n").into());
    ui.set_left_out(rest.join("\n").into());
    ui.set_title(SharedString::from(&desk.title));
    ui.set_advice(advice.into());
    ui.set_summary(summary.into());
    ui.set_go(go.into());
    ui.set_groups(ModelRc::new(VecModel::from(groups(desk))));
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
        Task::Say | Task::Paper => ui.set_kind(kind::SAY),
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
        Task::Say | Task::Paper => {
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
        Task::Say | Task::Paper => return,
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
    guard.child.reply = None;
    sync_offer(guard, win);
}

/// The one press for the whole list: everything that is not kept goes to the child.
fn start(guard: &mut GuiState, win: &MainWindow) {
    let desk = &mut guard.child;
    let fine: Vec<Card> = desk
        .sheet
        .cards
        .iter()
        .filter(|c| c.stand == Stand::Check)
        .cloned()
        .collect();
    // A reply that comes later would change questions that were just checked.
    desk.reply = None;
    let seen: Vec<Card> = desk
        .sheet
        .cards
        .iter()
        .filter(|c| !is_kept(c))
        .cloned()
        .collect();
    if !ask_these(guard, win, &fine) {
        return;
    }
    let desk = &mut guard.child;
    let same = |a: &Card, b: &Card| (&a.mark, &a.say, &a.task) == (&b.mark, &b.say, &b.task);
    if seen.len() != desk.cards.len() || !seen.iter().zip(&desk.cards).all(|(a, b)| same(a, b)) {
        win.global::<ChildPage>().set_status(
            "Another window has changed this list. Please look at it again, then start.".into(),
        );
        return;
    }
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

/// Saves that the child gets `cards`. What another window decided in the meantime stays.
fn ask_these(guard: &mut GuiState, win: &MainWindow, cards: &[Card]) -> bool {
    let Some(work) = guard.child.work.as_ref() else {
        return false;
    };
    let before = work.checked().clone();
    check(guard, win, |checked| {
        for card in cards {
            if checked.choice(card) == before.choice(card) {
                checked.set(card, Some(Choice::Ask));
            }
        }
    })
}

/// Saves what the grown-up decided and shows the questions as they are now. Gives back whether
/// it was saved.
fn check(guard: &mut GuiState, win: &MainWindow, edit: impl FnOnce(&mut Checked)) -> bool {
    let desk = &mut guard.child;
    let Some(work) = desk.work.as_mut() else {
        return false;
    };
    let status = match work.check(edit) {
        Ok(()) => String::new(),
        Err(err) => err.to_string(),
    };
    let saved = status.is_empty();
    desk.read();
    win.global::<ChildPage>().set_status(status.into());
    show_grown_up(guard, win);
    saved
}

/// Keeps a choice for the question `id`, or takes it back with `None`.
fn choose(guard: &mut GuiState, win: &MainWindow, id: &str, choice: Option<Choice>) {
    let first = guard.child.first.cards.iter().find(|c| c.id == id).cloned();
    if let Some(card) = first {
        check(guard, win, |c| c.set(&card, choice));
    }
}

/// Asks all questions that were kept for the reason of the question `id`.
fn ask_all(guard: &mut GuiState, win: &MainWindow, id: &str) {
    let desk = &guard.child;
    let Some(like) = desk.sheet.cards.iter().find(|c| c.id == id) else {
        return;
    };
    let ids: Vec<&str> = desk
        .sheet
        .cards
        .iter()
        .filter(|c| c.stand == like.stand && c.task != Task::Paper)
        .map(|c| c.id.as_str())
        .collect();
    let cards: Vec<Card> = desk
        .first
        .cards
        .iter()
        .filter(|c| ids.contains(&c.id.as_str()))
        .cloned()
        .collect();
    ask_these(guard, win, &cards);
}

/// Opens the change of the question `id`, with what it says now.
fn change(guard: &GuiState, win: &MainWindow, id: &str) {
    let Some(card) = guard.child.sheet.cards.iter().find(|c| c.id == id) else {
        return;
    };
    let (options, way) = match &card.task {
        Task::Choose { options, many } => (options.join("\n"), i32::from(*many)),
        Task::Number { .. } => (String::new(), 2),
        Task::Say => (String::new(), 3),
        Task::Paper => (String::new(), 0),
    };
    let text = if card.task == Task::Paper {
        format!("{} {}", card.above, card.source)
            .replace("___", " ")
            .trim()
            .to_owned()
    } else {
        card.show.clone()
    };
    let ui = win.global::<ChildPage>();
    ui.set_edit_text(text.into());
    ui.set_edit_options(options.into());
    ui.set_edit_way(way);
    ui.set_edit_problem(SharedString::default());
    ui.set_noting(SharedString::default());
    ui.set_changing(id.into());
}

/// Takes the grown-up's own question, or says what is wrong with it.
fn save_change(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    let id = ui.get_changing();
    let Some(card) = guard.child.first.cards.iter().find(|c| c.id == id.as_str()) else {
        return;
    };
    let way = match ui.get_edit_way() {
        0 => Way::One,
        1 => Way::Several,
        2 => Way::Number,
        _ => Way::Say,
    };
    let text = ui.get_edit_text().to_string();
    let options: Vec<String> = ui.get_edit_options().lines().map(str::to_owned).collect();
    if let Err(why) = by_hand(card, &text, way, &options) {
        ui.set_edit_problem(why.into());
        return;
    }
    ui.set_changing(SharedString::default());
    choose(
        guard,
        win,
        &id,
        Some(Choice::Changed { text, way, options }),
    );
}

/// Lets the local model write questions for what the rules could not read. It runs in the
/// background, and the page can be used meanwhile.
fn ask_model(guard: &mut GuiState, win: &MainWindow) {
    let Some(model) = guard.route_snapshot.suggested_model.clone() else {
        return;
    };
    let endpoint = guard.route_snapshot.local_endpoint.clone();
    let desk = &mut guard.child;
    let request = help_request(&read_worksheet(&desk.text), &desk.text, &model);
    let (helper, reply) = (Arc::clone(&desk.helper), Arc::default());
    desk.reply = Some(Arc::clone(&reply));
    std::thread::spawn(move || {
        let answer = helper.ask(&endpoint, &request);
        *reply.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
    });
    win.global::<ChildPage>()
        .set_status(SharedString::default());
    show_grown_up(guard, win);
}

/// Uses the reply of the local model once it is there and no change is open.
fn help_arrived(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    if !ui.get_changing().is_empty() || !ui.get_noting().is_empty() {
        return;
    }
    let reply = guard
        .child
        .reply
        .as_ref()
        .and_then(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner).take());
    let Some(reply) = reply else {
        return;
    };
    guard.child.reply = None;
    match reply {
        Ok(reply) => {
            let desk = &guard.child;
            let help = Help::new(&desk.text, &reply);
            let trial = Checked {
                help: Some(help.clone()),
                ..desk.work.as_ref().map_or_default(|w| w.checked().clone())
            };
            // Without a change it is not kept, so the button stays for another try.
            if proposed(&desk.text, &trial) == desk.first {
                let text = "Your local model wrote nothing that I can use. The list is as before.";
                ui.set_status(text.into());
                show_grown_up(guard, win);
            } else {
                check(guard, win, |c| c.help = Some(help));
            }
        }
        Err(why) => {
            ui.set_status(format!("The local model did not answer: {why}").into());
            show_grown_up(guard, win);
        }
    }
}

fn save_note(guard: &mut GuiState, win: &MainWindow) {
    let ui = win.global::<ChildPage>();
    let (id, text) = (ui.get_noting(), ui.get_note_text());
    ui.set_noting(SharedString::default());
    let desk = &mut guard.child;
    let card = desk.sheet.cards.iter().find(|c| c.id == id.as_str());
    let (Some(card), Some(work)) = (card, desk.work.as_mut()) else {
        return;
    };
    let status = match work.set_grown_up(card, &text) {
        Ok(()) => "Saved beside your child's answer.".to_owned(),
        Err(err) => err.to_string(),
    };
    ui.set_status(status.into());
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
    wire!(on_save_note, |guard, w| save_note(guard, &w));
    wire!(on_ask, |guard, w, id| choose(
        guard,
        &w,
        &id,
        Some(Choice::Ask)
    ));
    wire!(on_ask_all, |guard, w, id| ask_all(guard, &w, &id));
    wire!(on_keep_for_me, |guard, w, id| choose(
        guard,
        &w,
        &id,
        Some(Choice::Mine)
    ));
    wire!(on_undo, |guard, w, id| choose(guard, &w, &id, None));
    wire!(on_change, |guard, w, id| change(guard, &w, &id));
    wire!(on_save_change, |guard, w| save_change(guard, &w));
    wire!(on_ask_model, |guard, w| ask_model(guard, &w));
    wire!(on_help_tick, |guard, w| help_arrived(guard, &w));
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
