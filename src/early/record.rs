//! What the child answered, kept in `output/<job-id>/child-answers.json`.
//!
//! This file belongs to the child. Drafting never writes it, and it never writes a draft. An
//! answer that changes keeps the earlier one, and what the grown-up writes is kept beside the
//! child's answer, not over it.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Answer, Card, Task, Worksheet};
use crate::json::{self, JsonValue};
use crate::paths::{JobLayout, read_bounded_text_file, write_private_atomic};

const FILE: &str = "child-answers";
const PAGE: &str = "child-worksheet";
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_ENTRIES: usize = 400;
const MAX_EARLIER: usize = 20;
const MAX_TEXT: usize = 1_000;
const MAX_COPIES: u32 = 1_000;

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
    entries: Vec<Entry>,
}

fn answer_json(answer: &Answer) -> JsonValue {
    let (kind, value) = match answer {
        Answer::Number(n) => ("number", JsonValue::u64(u64::from(*n))),
        Answer::Chosen(items) => (
            "chosen",
            JsonValue::Array(items.iter().map(JsonValue::string).collect()),
        ),
        Answer::Said(text) => ("said", JsonValue::string(text)),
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

fn read_entries(path: &Path) -> Option<Vec<Entry>> {
    let raw = read_bounded_text_file(path, MAX_BYTES).ok()?;
    let value = json::parse(&raw).ok()?;
    let list = value.get_array("answers")?;
    if value.get_u64("schema_version")? != 1 || list.len() > MAX_ENTRIES {
        return None;
    }
    list.iter().map(entry_from).collect()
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
            let entries = if is_free(&path) {
                Some(Vec::new())
            } else {
                read_entries(&path)
            };
            if let Some(entries) = entries {
                return Ok(Self { path, entries });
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
        ]);
        write_private_atomic(&self.path, value.to_pretty_string().as_bytes())
            .map_err(|e| cannot("The answer could not be saved", &e))
    }

    fn change(
        &mut self,
        card: &Card,
        edit: impl FnOnce(&mut Entry) -> bool,
    ) -> Result<(), RecordError> {
        let before = self.entries.clone();
        let changed = self
            .entry_mut(card)
            .map(edit)
            .ok_or_else(|| RecordError("There are too many answers in this file.".into()))?;
        if !changed {
            return Ok(());
        }
        // What is in memory must never say more than what is on disk.
        self.save().inspect_err(|_| self.entries = before)
    }

    /// Saves the child's answer and keeps the one before it. Skipping a question that already
    /// has an answer leaves the answer alone.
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
            if let Some(old) = entry.answer.replace(answer)
                && old != Answer::Skipped
            {
                if entry.earlier.len() == MAX_EARLIER {
                    entry.earlier.remove(0);
                }
                entry.earlier.push(old);
            }
            true
        })
    }

    /// Saves what the grown-up wrote beside the child's answer. Empty text takes it away.
    ///
    /// # Errors
    ///
    /// Returns [`RecordError`] when the file cannot be written. Nothing has changed then.
    pub fn set_grown_up(&mut self, card: &Card, text: &str) -> Result<(), RecordError> {
        let text: String = text.trim().chars().take(MAX_TEXT).collect();
        let text = (!text.is_empty()).then_some(text);
        self.change(card, |entry| {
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
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{t}</title>\n<style>\nbody {{ font: 18px/1.5 sans-serif; max-width: 42em; margin: 2em auto; padding: 0 1em; color: #18181b; background: #fff; }}\nli {{ margin-bottom: 1.2em; break-inside: avoid; }}\n.a {{ font-size: 1.35em; font-weight: bold; }}\n.q {{ white-space: pre-line; }}\n</style>\n</head>\n<body>\n<h1>{t}</h1>\n<p>Name: ____________________</p>\n<ul>\n",
            t = escape(title)
        );
        for card in &sheet.cards {
            let entry = self.entry(card);
            let _ = writeln!(
                out,
                "<li><div class=\"q\">{}</div>",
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
