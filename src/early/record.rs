//! What the child answered, kept in `output/<job-id>/child-answers.json`.
//!
//! This file belongs to the child. Drafting never writes it, and it never writes a draft. An
//! answer that changes keeps the earlier one, and what the grown-up writes is kept beside the
//! child's answer, not over it.
//!
//! Two windows may be open on the same worksheet. Each change takes a lock, reads the file again
//! and adds itself to what is there, so the file holds the answers of both in the order of time.

use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Answer, Card, Checked, Choice, LineIs, Task, Way, Worksheet};
use crate::json::{self, JsonValue};
use crate::paths::{JobLayout, read_bounded_text_file, write_private_atomic};

const FILE: &str = "child-answers";
const PAGE: &str = "child-worksheet";
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 5_000;
const LOCK_WAIT: Duration = Duration::from_secs(10);
const MAX_TEXT: usize = 1_000;
const MAX_COPIES: u32 = 1_000;
const MAX_CHECKED: usize = 2_000;

/// Why the answers could not be saved.
#[derive(Debug)]
pub struct RecordError(String);

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for RecordError {}

fn cannot(what: &str, err: &io::Error) -> RecordError {
    RecordError(format!("{what}: {err}"))
}

/// One question and what was answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Question name within the worksheet.
    pub id: String,
    /// The worksheet's own words, so an answer stays readable if the worksheet changes.
    pub question: String,
    /// The child's latest answer.
    pub answer: Option<Answer>,
    /// The child's answers before that, oldest first.
    pub earlier: Vec<Answer>,
    /// What the grown-up wrote.
    pub grown_up: Option<String>,
}

/// Everything a child answered on one worksheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildWork {
    path: PathBuf,
    lock: PathBuf,
    entries: Vec<Entry>,
    checked: Checked,
}

fn answer_json(answer: &Answer) -> JsonValue {
    let (kind, value) = match answer {
        Answer::Number(n) => ("number", JsonValue::u64(u64::from(*n))),
        Answer::Chosen(items) => (
            "chosen",
            JsonValue::Array(items.iter().map(JsonValue::string).collect()),
        ),
        Answer::Said(text) => ("said", JsonValue::string(text)),
        Answer::Heard(text) => ("heard", JsonValue::string(text)),
        Answer::Told => ("told", JsonValue::Null),
        Answer::Skipped => ("skipped", JsonValue::Null),
    };
    JsonValue::Object(vec![
        ("kind".into(), JsonValue::string(kind)),
        ("value".into(), value),
    ])
}

fn answer_from(value: &JsonValue) -> Option<Answer> {
    Some(match value.get_str("kind")? {
        "number" => Answer::Number(u32::try_from(value.get_u64("value")?).ok()?),
        "chosen" => Answer::Chosen(
            value
                .get_array("value")?
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
        ),
        "said" => Answer::Said(value.get_str("value")?.to_owned()),
        "heard" => Answer::Heard(value.get_str("value")?.to_owned()),
        "told" => Answer::Told,
        "skipped" => Answer::Skipped,
        _ => return None,
    })
}

fn entry_json(entry: &Entry) -> JsonValue {
    JsonValue::Object(vec![
        ("id".into(), JsonValue::string(&entry.id)),
        ("question".into(), JsonValue::string(&entry.question)),
        (
            "child".into(),
            entry.answer.as_ref().map_or(JsonValue::Null, answer_json),
        ),
        (
            "earlier".into(),
            JsonValue::Array(entry.earlier.iter().map(answer_json).collect()),
        ),
        (
            "grown_up".into(),
            entry
                .grown_up
                .as_ref()
                .map_or(JsonValue::Null, JsonValue::string),
        ),
    ])
}

fn entry_from(value: &JsonValue) -> Option<Entry> {
    let answer = match value.get("child")? {
        JsonValue::Null => None,
        other => Some(answer_from(other)?),
    };
    Some(Entry {
        id: value.get_str("id")?.to_owned(),
        question: value.get_str("question")?.to_owned(),
        answer,
        earlier: value
            .get_array("earlier")?
            .iter()
            .map(answer_from)
            .collect::<Option<_>>()?,
        grown_up: value.get_str("grown_up").map(str::to_owned),
    })
}

fn strings(items: &[String]) -> JsonValue {
    JsonValue::Array(items.iter().map(JsonValue::string).collect())
}

fn checked_json(checked: &Checked) -> JsonValue {
    let lines = checked.lines.iter().map(|(line, is)| {
        let is = match is {
            LineIs::Nothing => "nothing",
            LineIs::Story => "story",
        };
        JsonValue::Object(vec![
            ("line".into(), JsonValue::string(line)),
            ("is".into(), JsonValue::string(is)),
        ])
    });
    let cards = checked.cards.iter().map(|(id, question, choice)| {
        let mut out = vec![
            ("id".into(), JsonValue::string(id)),
            ("question".into(), JsonValue::string(question)),
        ];
        let kind = match choice {
            Choice::AsShown => "as_shown",
            Choice::Mine => "mine",
            Choice::Changed { text, way, options } => {
                let way = match way {
                    Way::One => "one",
                    Way::Several => "several",
                    Way::Number => "number",
                    Way::Say => "say",
                };
                out.push(("text".into(), JsonValue::string(text)));
                out.push(("way".into(), JsonValue::string(way)));
                out.push(("options".into(), strings(options)));
                "changed"
            }
        };
        out.push(("kind".into(), JsonValue::string(kind)));
        JsonValue::Object(out)
    });
    JsonValue::Object(vec![
        ("lines".into(), JsonValue::Array(lines.collect())),
        ("questions".into(), JsonValue::Array(cards.collect())),
    ])
}

fn checked_from(value: &JsonValue) -> Option<Checked> {
    let (lines, cards) = (value.get_array("lines")?, value.get_array("questions")?);
    if lines.len() > MAX_CHECKED || cards.len() > MAX_CHECKED {
        return None;
    }
    let line = |v: &JsonValue| {
        let is = match v.get_str("is")? {
            "nothing" => LineIs::Nothing,
            "story" => LineIs::Story,
            _ => return None,
        };
        Some((v.get_str("line")?.to_owned(), is))
    };
    let card = |v: &JsonValue| {
        let choice = match v.get_str("kind")? {
            "as_shown" => Choice::AsShown,
            "mine" => Choice::Mine,
            "changed" => Choice::Changed {
                text: v.get_str("text")?.to_owned(),
                way: match v.get_str("way")? {
                    "one" => Way::One,
                    "several" => Way::Several,
                    "number" => Way::Number,
                    "say" => Way::Say,
                    _ => return None,
                },
                options: v
                    .get_array("options")?
                    .iter()
                    .map(|o| o.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
            },
            _ => return None,
        };
        let text = |key| v.get_str(key).map(str::to_owned);
        Some((text("id")?, text("question")?, choice))
    };
    Some(Checked {
        lines: lines.iter().map(line).collect::<Option<_>>()?,
        cards: cards.iter().map(card).collect::<Option<_>>()?,
    })
}

fn read_file(path: &Path) -> Option<(Vec<Entry>, Checked)> {
    let raw = read_bounded_text_file(path, MAX_ANSWER_BYTES).ok()?;
    let value = json::parse(&raw).ok()?;
    let list = value.get_array("answers")?;
    if value.get_u64("schema_version")? != 1 || list.len() > MAX_ENTRIES {
        return None;
    }
    let entries = list.iter().map(entry_from).collect::<Option<_>>()?;
    let checked = match value.get("checked") {
        Some(checked) => checked_from(checked)?,
        None => Checked::default(),
    };
    Some((entries, checked))
}

/// `name.ext`, `name-2.ext` and so on.
fn copies(dir: &Path, name: &str, ext: &str) -> impl Iterator<Item = PathBuf> {
    let (dir, name, ext) = (dir.to_owned(), name.to_owned(), ext.to_owned());
    (1..=MAX_COPIES).map(move |n| {
        dir.join(if n == 1 {
            format!("{name}.{ext}")
        } else {
            format!("{name}-{n}.{ext}")
        })
    })
}

fn is_free(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(err) if err.kind() == io::ErrorKind::NotFound)
}

/// The text of the assignment itself, without readings or examples that came with it.
#[must_use]
pub fn assignment_text(layout: &JobLayout) -> String {
    const MAX_FILES: usize = 50;
    let mut files: Vec<PathBuf> = fs::read_dir(layout.brief_dir())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "txt")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("source-"))
                && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        })
        .collect();
    files.sort();
    let texts: Vec<String> = files
        .iter()
        .take(MAX_FILES)
        .filter_map(|path| read_bounded_text_file(path, MAX_BYTES).ok())
        .collect();
    texts.join("\n")
}

impl ChildWork {
    /// Loads the answers of a job. A file that cannot be read is left alone and the next free
    /// name is used, so nothing a child did is ever written over.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when no name is free.
    pub fn open(layout: &JobLayout) -> Result<Self, RecordError> {
        for path in copies(layout.output_dir(), FILE, "json") {
            let found = if is_free(&path) {
                Some((Vec::new(), Checked::default()))
            } else {
                read_file(&path)
            };
            if let Some((entries, checked)) = found {
                let lock = layout.work_dir().join("child-answers.lock");
                return Ok(Self {
                    path,
                    lock,
                    entries,
                    checked,
                });
            }
        }
        Err(RecordError(
            "There are too many answer files that cannot be read in the output folder.".into(),
        ))
    }

    /// Where the answers are kept.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every entry, in the order first answered.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// What the grown-up decided about the questions.
    #[must_use]
    pub const fn checked(&self) -> &Checked {
        &self.checked
    }

    /// Saves a decision of the grown-up about the questions.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when the file cannot be written. Nothing has changed then.
    pub fn check(&mut self, edit: impl FnOnce(&mut Checked)) -> Result<(), RecordError> {
        self.update(|work| {
            let before = work.checked.clone();
            edit(&mut work.checked);
            let most = work.checked.lines.len().max(work.checked.cards.len());
            if most > MAX_CHECKED {
                return Err(RecordError("There are too many changes here.".into()));
            }
            Ok(work.checked != before)
        })
    }

    /// The entry for `card`. An answer to a question that has since changed does not count.
    #[must_use]
    pub fn entry(&self, card: &Card) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.id == card.id && e.question == card.source)
    }

    /// The child's answer to `card`.
    #[must_use]
    pub fn answer(&self, card: &Card) -> Option<&Answer> {
        self.entry(card)?.answer.as_ref()
    }

    /// Entries with something in them that belong to no question of `sheet`, because the
    /// worksheet has changed since.
    #[must_use]
    pub fn left_over(&self, sheet: &Worksheet) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                (e.answer.is_some() || e.grown_up.is_some())
                    && !sheet
                        .cards
                        .iter()
                        .any(|c| c.id == e.id && c.source == e.question)
            })
            .collect()
    }

    /// Waits for another window that is saving. The lock ends when the file is dropped.
    fn lock(&self) -> Result<Option<File>, RecordError> {
        let dir = self.lock.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(|e| cannot("The work folder cannot be made", &e))?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.lock)
            .map_err(|e| cannot("The answers could not be locked", &e))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                // A folder that has no locks still gets the file read again before each save.
                Err(TryLockError::Error(_)) => return Ok(None),
                Err(TryLockError::WouldBlock) if started.elapsed() < LOCK_WAIT => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(RecordError(
                        "Another window is still saving answers. Please try again.".into(),
                    ));
                }
            }
        }
    }

    /// Takes in what another window has saved since.
    fn catch_up(&mut self) -> Result<(), RecordError> {
        if fs::symlink_metadata(&self.path).is_err() {
            return Ok(());
        }
        let Some((mut entries, checked)) = read_file(&self.path) else {
            // Somebody changed the file by hand. It stays, and the answers go to the next name.
            let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
            let next = copies(dir, FILE, "json").find(|path| is_free(path));
            self.path =
                next.ok_or_else(|| RecordError("There are too many answer files.".into()))?;
            return Ok(());
        };
        for entry in std::mem::take(&mut self.entries) {
            if !entries
                .iter()
                .any(|e| e.id == entry.id && e.question == entry.question)
            {
                entries.push(entry);
            }
        }
        (self.entries, self.checked) = (entries, checked);
        Ok(())
    }

    fn entry_mut(&mut self, card: &Card) -> Option<&mut Entry> {
        let at = self
            .entries
            .iter()
            .position(|e| e.id == card.id && e.question == card.source);
        let at = match at {
            Some(at) => at,
            None if self.entries.len() < MAX_ENTRIES => {
                self.entries.push(Entry {
                    id: card.id.clone(),
                    question: card.source.clone(),
                    ..Entry::default()
                });
                self.entries.len() - 1
            }
            None => return None,
        };
        self.entries.get_mut(at)
    }

    fn save(&self) -> Result<(), RecordError> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(|e| cannot("The output folder cannot be made", &e))?;
        let value = JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "answers".into(),
                JsonValue::Array(self.entries.iter().map(entry_json).collect()),
            ),
            ("checked".into(), checked_json(&self.checked)),
        ]);
        let text = value.to_pretty_string();
        if u64::try_from(text.len()).is_ok_and(|len| len > MAX_ANSWER_BYTES) {
            return Err(RecordError("The file with the answers is full.".into()));
        }
        write_private_atomic(&self.path, text.as_bytes())
            .map_err(|e| cannot("The answer could not be saved", &e))
    }

    /// Takes the lock, catches up, and saves when `edit` changed something.
    fn update(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<bool, RecordError>,
    ) -> Result<(), RecordError> {
        let _lock = self.lock()?;
        let before = self.clone();
        self.catch_up()?;
        // What is in memory must never say more than what is on disk.
        match edit(self) {
            Ok(false) => Ok(()),
            Ok(true) => self.save().inspect_err(|_| *self = before),
            Err(err) => {
                *self = before;
                Err(err)
            }
        }
    }

    fn change(
        &mut self,
        card: &Card,
        edit: impl FnOnce(&mut Entry) -> bool,
    ) -> Result<(), RecordError> {
        self.update(|work| {
            work.entry_mut(card)
                .map(edit)
                .ok_or_else(|| RecordError("There are too many answers in this file.".into()))
        })
    }

    /// Saves the child's answer and keeps the ones before it. Skipping a question that already
    /// has an answer leaves the answer alone, and words that were not confirmed never take its
    /// place.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when the file cannot be written. Nothing has changed then.
    pub fn set_answer(&mut self, card: &Card, answer: Answer) -> Result<(), RecordError> {
        self.change(card, |entry| {
            if entry.answer.as_ref() == Some(&answer)
                || answer == Answer::Skipped && entry.answer.is_some()
            {
                return false;
            }
            let firm = !matches!(
                entry.answer,
                None | Some(Answer::Skipped | Answer::Heard(_))
            );
            if firm && matches!(answer, Answer::Heard(_)) {
                let new = entry.earlier.last() != Some(&answer);
                if new {
                    entry.earlier.push(answer);
                }
                return new;
            }
            let confirmed = match (&entry.answer, &answer) {
                (Some(Answer::Heard(heard)), Answer::Said(said)) => heard == said,
                _ => false,
            };
            if let Some(old) = entry.answer.replace(answer)
                && old != Answer::Skipped
                && !confirmed
            {
                entry.earlier.push(old);
            }
            true
        })
    }

    /// Saves what the grown-up wrote beside the child's answer. Empty text takes it away. A note
    /// that another window saved in the meantime is kept too.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when the file cannot be written. Nothing has changed then.
    pub fn set_grown_up(&mut self, card: &Card, text: &str) -> Result<(), RecordError> {
        let text: String = text.trim().chars().take(MAX_TEXT).collect();
        let text = (!text.is_empty()).then_some(text);
        let known = self.entry(card).and_then(|e| e.grown_up.clone());
        self.change(card, |entry| {
            let text = match (&entry.grown_up, text) {
                (Some(other), Some(text)) if entry.grown_up != known && *other != text => {
                    Some(format!("{other}\n{text}"))
                }
                (Some(other), None) if entry.grown_up != known => Some(other.clone()),
                (_, text) => text,
            };
            let changed = entry.grown_up != text;
            entry.grown_up = text;
            changed
        })
    }

    /// Writes a page to open in a browser and print. A page that is already there and is
    /// different is kept, and the new one gets the next name.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when the page cannot be written.
    pub fn write_page(&self, sheet: &Worksheet, title: &str) -> Result<PathBuf, RecordError> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let html = self.page(sheet, title);
        fs::create_dir_all(dir).map_err(|e| cannot("The output folder cannot be made", &e))?;
        for path in copies(dir, PAGE, "html") {
            if is_free(&path) {
                write_private_atomic(&path, html.as_bytes())
                    .map_err(|e| cannot("The page could not be written", &e))?;
                return Ok(path);
            }
            if read_bounded_text_file(&path, MAX_BYTES).is_ok_and(|old| old == html) {
                return Ok(path);
            }
        }
        Err(RecordError(
            "There are too many printed pages in the output folder.".into(),
        ))
    }

    fn page(&self, sheet: &Worksheet, title: &str) -> String {
        use std::fmt::Write as _;
        let mut out = format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{t}</title>\n<style>\nbody {{ font: 18px/1.5 sans-serif; max-width: 42em; margin: 2em auto; padding: 0 1em; color: #18181b; background: #fff; }}\nli {{ margin-bottom: 1.2em; break-inside: avoid; }}\n.a {{ font-size: 1.35em; font-weight: bold; }}\n.q, .d, .s {{ white-space: pre-line; }}\n.d {{ font-weight: bold; }}\n</style>\n</head>\n<body>\n<h1>{t}</h1>\n<p>Name: ____________________</p>\n<ul>\n",
            t = escape(title)
        );
        let (mut above, mut story) = ("", None);
        for card in &sheet.cards {
            let entry = self.entry(card);
            out.push_str("<li>");
            // Each direction and each story once, above the first question it belongs to.
            if card.above != above && !card.above.is_empty() {
                let _ = writeln!(out, "<div class=\"d\">{}</div>", escape(&card.above));
            }
            if card.story != story
                && let Some(text) = &card.story
            {
                let _ = writeln!(out, "<div class=\"s\">{}</div>", escape(text));
            }
            (above, story) = (&card.above, card.story.clone().or(story));
            let _ = writeln!(
                out,
                "<div class=\"q\">{}</div>",
                escape(&format!("{}. {}", card.id, card.source))
            );
            let answer = entry.and_then(|e| e.answer.as_ref());
            let grown_up = entry.and_then(|e| e.grown_up.as_deref());
            match answer {
                Some(Answer::Skipped) | None if grown_up.is_some() => {}
                Some(Answer::Skipped) => out.push_str("<div>Skipped</div>\n"),
                Some(answer) => {
                    let _ = writeln!(out, "<div class=\"a\">{}</div>", escape(&answer.words()));
                }
                None if matches!(card.task, Task::GrownUp { .. }) => {
                    out.push_str("<div>To do on paper: ____________________</div>\n");
                }
                None => out.push_str("<div>Not answered yet</div>\n"),
            }
            if let Some(text) = grown_up {
                let _ = writeln!(out, "<div>Grown-up: {}</div>", escape(text));
            }
            out.push_str("</li>\n");
        }
        for line in &sheet.unclear {
            let _ = writeln!(
                out,
                "<li><div class=\"s\">The page also says: {}</div></li>",
                escape(line)
            );
        }
        let old = self.left_over(sheet);
        if !old.is_empty() {
            out.push_str("</ul>\n<h2>From before the worksheet changed</h2>\n<ul>\n");
        }
        for entry in old {
            let _ = writeln!(
                out,
                "<li><div class=\"q\">{}</div>",
                escape(&format!("{}. {}", entry.id, entry.question))
            );
            if let Some(answer) = &entry.answer {
                let _ = writeln!(out, "<div class=\"a\">{}</div>", escape(&answer.words()));
            }
            if let Some(text) = &entry.grown_up {
                let _ = writeln!(out, "<div>Grown-up: {}</div>", escape(text));
            }
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n</body>\n</html>\n");
        out
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
