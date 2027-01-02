//! Writes drafted answers into a copy of a PDF worksheet or form.
//!
//! Fillable PDFs get real field values. Flat PDFs get answers written at their questions, but
//! only where the position is clear. Every other answer goes on labeled answer pages at the end
//! of the copy, and [`PdfFillReport`] names anything that could not be written at all.

mod export;
mod fields;
mod layout;
mod matching;
mod owner;
mod pages;
mod pen;
mod place;
mod tables;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use homeworky::json::{self, JsonValue};
use homeworky::paths::write_atomic;
use lopdf::xref::XrefRecovery;
use lopdf::{Document, LoadOptions, ObjectId};

use crate::security::{
    MAX_ARCHIVE_BYTES, MAX_TOTAL_UNCOMPRESSED_BYTES, ensure_parent_dir, read_bounded_bytes,
};
use crate::{DocError, FormField};
use fields::{Field, Form, Kind, Misfit, Writer};
use layout::{Budget, PageLayout};
use matching::Header;
use owner::{Anchor, Key, Map, Run, Slot, Spot};
use pages::Entry;
use pen::PenFonts;
use place::{Board, Outcome};

/// Most pages a PDF may have to be filled in.
pub const MAX_FILL_PAGES: usize = 200;
/// Most answers written into one PDF.
const MAX_ANSWERS: usize = 500;
/// Longest single answer, in characters.
const MAX_ANSWER_CHARS: usize = 20_000;
const TOO_COMPLICATED: &str = "This PDF is too complicated to fill in safely. Print or save just \
    the worksheet pages as a new PDF and attach that one.";
/// Most boxes and blanks on one page.
const MAX_PAGE_SLOTS: usize = 1_000;

/// One drafted answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfAnswer {
    /// Task id such as `T1`. A form field with exactly this name also receives the answer.
    pub id: String,
    /// The question as it is printed on the sheet.
    pub prompt: String,
    /// The drafted answer.
    pub answer: String,
}

/// Everything there is to write into a PDF.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfAnswers {
    /// Student name for the sheet's name line.
    pub name: Option<String>,
    /// Date for the sheet's date line.
    pub date: Option<String>,
    /// Answers in question order.
    pub answers: Vec<PdfAnswer>,
}

impl PdfAnswers {
    /// Reads the `answers.json` that a Fill job writes to its output folder.
    ///
    /// # Errors
    ///
    /// Returns [`DocError::Format`] if `raw` is not valid JSON.
    pub fn from_answers_json(raw: &str) -> Result<Self, DocError> {
        let value = json::parse(raw)
            .map_err(|err| DocError::Format(format!("answers.json could not be read: {err}")))?;
        let header = |key: &str| {
            value
                .get_str(key)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let text = |item: &JsonValue, key: &str| item.get_str(key).unwrap_or_default().to_owned();
        Ok(Self {
            name: header("name"),
            date: header("date"),
            answers: value
                .get_array("answers")
                .unwrap_or_default()
                .iter()
                .map(|item| PdfAnswer {
                    id: text(item, "task_id"),
                    prompt: text(item, "prompt"),
                    answer: text(item, "proposed_answer"),
                })
                .collect(),
        })
    }
}

/// An answer or field together with the reason it needs attention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfFillNote {
    /// What the note is about, such as `Question 3` or a field name.
    pub label: String,
    /// Plain explanation.
    pub reason: String,
}

/// What happened to every answer and every field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfFillReport {
    /// Whether the PDF had form fields to fill in.
    pub fillable_form: bool,
    /// Number of form fields that received a value.
    pub fields_filled: usize,
    /// Answers written at their place on the worksheet.
    pub placed: Vec<String>,
    /// Answers written on added answer pages instead, and why.
    pub on_answer_pages: Vec<PdfFillNote>,
    /// Answers that are nowhere in the new PDF, and why.
    pub not_placed: Vec<PdfFillNote>,
    /// Form fields, and name or date lines, left as they were, and why.
    pub unfilled_fields: Vec<PdfFillNote>,
    /// Number of answer pages added at the end.
    pub answer_pages_added: usize,
    /// Whether a new PDF was written. It is not when there was nothing to add.
    pub written: bool,
}

impl PdfFillReport {
    /// Whether every answer is at its own place on the worksheet.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.written && self.on_answer_pages.is_empty() && self.not_placed.is_empty()
    }

    /// Number of answers, not counting name and date, written on the worksheet itself.
    #[must_use]
    pub fn answers_in_place(&self) -> usize {
        self.placed
            .iter()
            .filter(|p| !matches!(p.as_str(), "Name" | "Date"))
            .count()
    }

    /// Plain text summary for the person who reviews the sheet.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "Written on the worksheet: {}",
            if self.placed.is_empty() {
                "nothing".to_owned()
            } else {
                self.placed.join(", ")
            }
        );
        for (title, notes) in [
            ("On the answer pages at the end", &self.on_answer_pages),
            ("NOT in the PDF. Copy these yourself", &self.not_placed),
            ("Left as it was", &self.unfilled_fields),
        ] {
            if !notes.is_empty() {
                let _ = writeln!(out, "\n{title}:");
                for note in notes {
                    let _ = writeln!(out, "- {}: {}", note.label, note.reason);
                }
            }
        }
        out
    }
}

/// Lists the form fields of an already loaded PDF, including nested ones.
pub(crate) fn list_fields(doc: &Document) -> Vec<FormField> {
    let pages: Vec<ObjectId> = doc.page_iter().take(MAX_FILL_PAGES).collect();
    fields::describe(doc, &pages)
}

fn refuse(message: &str) -> DocError {
    DocError::Format(message.to_owned())
}

/// Opens a PDF for filling, or explains in plain words why it cannot be filled.
fn open_for_filling(src: &Path) -> Result<(Document, Vec<ObjectId>), DocError> {
    const LOCKED: &str = "This PDF is locked with a password or editing limits, so it was not \
        filled in. Ask the teacher for an unlocked copy.";
    const DAMAGED: &str = "This PDF is damaged or incomplete, so it was not filled in. Open it in \
        a PDF viewer, save or print it as a new PDF, and attach that one.";
    let size = std::fs::metadata(src)?.len();
    if size > MAX_ARCHIVE_BYTES {
        return Err(DocError::Format(format!(
            "This PDF is too large to fill in (over {} MB).",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        )));
    }
    let bytes = read_bounded_bytes(src, MAX_ARCHIVE_BYTES)?;
    let limit = usize::try_from(MAX_TOTAL_UNCOMPRESSED_BYTES).unwrap_or(usize::MAX);
    let doc = match Document::load_mem_with_options(
        &bytes,
        LoadOptions::with_max_decompressed_size(limit),
    ) {
        Ok(doc) => doc,
        Err(_) if bytes.windows(8).any(|w| w == b"/Encrypt") => return Err(refuse(LOCKED)),
        Err(_) => return Err(refuse(DAMAGED)),
    };
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err(refuse(LOCKED));
    }
    // A rebuilt file can be missing pages or hold an older version of them.
    if doc.xref_recovery == Some(XrefRecovery::Reconstructed) {
        return Err(refuse(DAMAGED));
    }
    let pages: Vec<ObjectId> = doc.page_iter().take(MAX_FILL_PAGES + 1).collect();
    if pages.is_empty() {
        return Err(refuse(DAMAGED));
    }
    if pages.len() > MAX_FILL_PAGES {
        return Err(DocError::Format(format!(
            "This PDF has more than {MAX_FILL_PAGES} pages, which is too long to fill in. Save \
             just the worksheet pages as a new PDF and attach that one."
        )));
    }
    Ok((doc, pages))
}

fn check_form(form: &Form) -> Result<(), DocError> {
    if form.signed {
        return Err(refuse(
            "This PDF has a digital signature. Writing in it would break the signature, so it was \
             not filled in. Ask the teacher for an unsigned copy.",
        ));
    }
    if form.xfa {
        return Err(refuse(
            "This PDF uses an Adobe-only form type (XFA) that cannot be filled in here. Open it \
             in Adobe Reader, print it to a new PDF, and attach that one.",
        ));
    }
    if form.too_many {
        return Err(refuse(
            "This PDF form has too many boxes to fill in safely.",
        ));
    }
    Ok(())
}

/// An answer prepared for writing.
struct Item {
    label: String,
    prompt: String,
    /// Text with markup removed, for matching choices.
    text: String,
    /// The same text in characters the pen can draw.
    drawn: String,
    /// Set when the pen cannot draw the answer.
    undrawable: Option<String>,
}

/// What to call an answer: the printed question number when it is known. An answer without a
/// printed question must not borrow the number of a different one.
fn label_for(index: usize, matched: Option<usize>, anchors: &[Anchor]) -> String {
    if let Some(anchor) = matched {
        let part = anchors[anchor].part.map_or_else(String::new, String::from);
        return format!("Question {}{part}", anchors[anchor].number);
    }
    let taken = anchors
        .iter()
        .any(|a| usize::try_from(a.number) == Ok(index + 1));
    format!(
        "{} {}",
        if taken { "Answer" } else { "Question" },
        index + 1
    )
}

fn prepare(label: String, answer: &PdfAnswer, text: String) -> Item {
    let drawn = pen::normalize(&text);
    let missing = pen::undrawable(&drawn);
    let undrawable = (!missing.is_empty()).then(|| {
        let some: String = missing.iter().take(5).collect();
        format!(
            "It uses characters this tool cannot draw in a PDF ({some}). Copy it from the draft."
        )
    });
    Item {
        label,
        prompt: answer.prompt.clone(),
        text,
        drawn,
        undrawable,
    }
}

/// Fills a copy of the PDF at `src` with `answers` and writes it to `dst`.
///
/// `src` is never changed. The report accounts for every answer and every form field. No file is
/// written when there is nothing to add; check [`PdfFillReport::written`].
///
/// # Errors
///
/// Returns [`DocError`] with a plain explanation when the PDF is locked, signed, damaged, too
/// large or uses XFA, when `dst` is the same file as `src`, or on I/O failure.
pub fn fill_pdf_form(
    src: &Path,
    dst: &Path,
    answers: &PdfAnswers,
) -> Result<PdfFillReport, DocError> {
    if let (Ok(a), Ok(b)) = (src.canonicalize(), dst.canonicalize())
        && a == b
    {
        return Err(refuse("The filled copy cannot replace the original PDF."));
    }
    let (bytes, report) = build(src, answers)?;
    if report.written {
        ensure_parent_dir(dst)?;
        write_atomic(dst, &bytes)?;
    }
    Ok(report)
}

/// A filled worksheet in a job's output folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilledWorksheet {
    /// The new PDF. Its name says whether answer pages were added or something is missing.
    pub path: PathBuf,
    /// Plain text list of what was and was not written.
    pub notes_path: PathBuf,
    /// The same information as data.
    pub report: PdfFillReport,
}

/// Fills the PDF among `sources` that takes the most answers, and writes it with a notes file
/// to `output_dir`.
///
/// The file is named `<job-id>-filled.pdf` when every answer is in place,
/// `<job-id>-with-answer-pages.pdf` when some are on added pages, and
/// `<job-id>-partly-filled.pdf` when some are missing from it.
///
/// An earlier export that someone changed is never touched: the new one gets a number. An
/// earlier one that nobody changed is replaced, or renamed to `<job-id>-older-copy.pdf` when the
/// new file has a different name.
///
/// With `only_if_in_place`, nothing is written and `None` is returned unless at least one answer
/// has a place on a worksheet. Use it when the PDF may be a prompt and not a worksheet.
///
/// # Errors
///
/// Returns [`DocError`] with a plain explanation when no PDF could be filled.
pub fn fill_job_worksheet(
    sources: &[PathBuf],
    output_dir: &Path,
    job_id: &str,
    answers: &PdfAnswers,
    only_if_in_place: bool,
) -> Result<Option<FilledWorksheet>, DocError> {
    let mut best: Option<(Vec<u8>, PdfFillReport)> = None;
    let mut problem = refuse("There is no PDF to fill in.");
    for source in sources {
        match build(source, answers) {
            Ok((bytes, report)) if report.written => {
                let better = best.as_ref().is_none_or(|(_, b)| {
                    (report.answers_in_place(), report.placed.len())
                        > (b.answers_in_place(), b.placed.len())
                });
                if better {
                    best = Some((bytes, report));
                }
            }
            Ok((_, report)) => {
                let reason = report.not_placed.first().map_or("", |n| n.reason.as_str());
                problem =
                    DocError::Format(format!("No answer could be written into the PDF. {reason}"));
            }
            Err(err) => problem = err,
        }
    }
    let Some((bytes, report)) = best else {
        return Err(problem);
    };
    if only_if_in_place && report.answers_in_place() == 0 {
        return Ok(None);
    }
    let kind = if !report.not_placed.is_empty() {
        "partly-filled"
    } else if report.answer_pages_added > 0 {
        "with-answer-pages"
    } else {
        "filled"
    };
    let (path, notes_path) = export::save(output_dir, job_id, kind, &bytes, &report.summary())?;
    Ok(Some(FilledWorksheet {
        path,
        notes_path,
        report,
    }))
}

/// Builds the filled copy in memory.
fn build(src: &Path, answers: &PdfAnswers) -> Result<(Vec<u8>, PdfFillReport), DocError> {
    let (mut doc, page_ids) = open_for_filling(src)?;
    let form = fields::read_form(&doc, &page_ids);
    check_form(&form)?;
    let mut budget = Budget::new();
    let mut layouts: Vec<Option<PageLayout>> = Vec::with_capacity(page_ids.len());
    for id in &page_ids {
        layouts.push(layout::read_page(&doc, *id, &mut budget));
        if budget.is_spent() {
            return Err(refuse(TOO_COMPLICATED));
        }
    }
    let mut report = PdfFillReport {
        fillable_form: form.fields.iter().any(is_answerable),
        ..PdfFillReport::default()
    };
    let (slots, places) = if report.fillable_form {
        field_slots(&form, page_ids.len())
    } else {
        let find = |l: &Option<PageLayout>| l.as_ref().map_or_else(Vec::new, place::find_slots);
        (layouts.iter().map(find).collect(), BTreeMap::new())
    };
    for (layout, slots) in layouts.iter_mut().zip(&slots) {
        // So many boxes are a drawing or a trap, not a worksheet.
        if let Some(layout) = layout.as_mut()
            && slots.len() > MAX_PAGE_SLOTS
        {
            layout.reliable = false;
        }
    }
    let prompts: Vec<String> = answers.answers.iter().map(|a| a.prompt.clone()).collect();
    let map = Map::new(&layouts, slots, &prompts);
    if budget.is_spent() {
        return Err(refuse(TOO_COMPLICATED));
    }
    let (anchors, matched) = (&map.anchors, &map.matched);
    let raw: Vec<(&str, &str)> = answers
        .answers
        .iter()
        .map(|a| (a.answer.as_str(), a.prompt.as_str()))
        .collect();
    let numbers: Vec<Option<u32>> = matched
        .iter()
        .map(|m| m.map(|a| anchors[a].number))
        .collect();
    let texts = matching::clean_answers(&raw, &numbers);
    let mut items: Vec<Item> = Vec::new();
    let mut blocked = BTreeSet::new();
    for (index, (answer, text)) in answers.answers.iter().zip(texts).enumerate() {
        let item = prepare(label_for(index, matched[index], anchors), answer, text);
        let problem = if index >= MAX_ANSWERS {
            Some("There are too many answers for one PDF.")
        } else if item.text.is_empty() {
            Some("The draft has no answer for it.")
        } else if item.text.chars().count() > MAX_ANSWER_CHARS {
            Some("The answer is too long for a PDF.")
        } else {
            None
        };
        if let Some(reason) = problem {
            report.not_placed.push(note(&item.label, reason));
            blocked.insert(index);
        }
        items.push(item);
    }

    let fonts = PenFonts::add_to(&mut doc);
    let mut filler = Filler {
        answers,
        items: &items,
        blocked: &blocked,
        map: &map,
        places: &places,
        prompts: &prompts,
        leftovers: Vec::new(),
        report: &mut report,
    };
    let mut headers_done = Vec::new();
    if filler.report.fillable_form {
        filler.fill_fields(&mut doc, &fonts, &form, &mut headers_done);
    } else {
        let ink = filler.fill_flat(&mut layouts, &mut headers_done);
        for ((id, layout), ink) in page_ids.iter().zip(&layouts).zip(ink) {
            if let Some(layout) = layout.as_ref().filter(|_| !ink.is_empty())
                && !pages::add_ink(&mut doc, *id, layout, &fonts, &ink)
            {
                return Err(refuse(
                    "This PDF has an unusual page structure, so it was not filled in.",
                ));
            }
        }
    }
    let leftovers = std::mem::take(&mut filler.leftovers);
    for (header, label, value) in [
        (Header::Name, "Name", &answers.name),
        (Header::Date, "Date", &answers.date),
    ] {
        if value.is_some() && !headers_done.contains(&header) {
            report
                .unfilled_fields
                .push(note(label, "No clear place for it was found."));
        }
    }
    finish_pages(
        &mut doc,
        &page_ids,
        &fonts,
        answers,
        &items,
        leftovers,
        &mut report,
    )?;
    if report.placed.is_empty() && report.answer_pages_added == 0 {
        return Ok((Vec::new(), report));
    }
    let bytes = save(&mut doc, page_ids.len() + report.answer_pages_added)?;
    report.written = true;
    Ok((bytes, report))
}

fn note(label: &str, reason: &str) -> PdfFillNote {
    PdfFillNote {
        label: label.to_owned(),
        reason: reason.to_owned(),
    }
}

fn is_answerable(field: &Field) -> bool {
    matches!(
        field.kind,
        Kind::Text | Kind::Checkbox | Kind::Radio | Kind::Choice
    ) && field.widgets.iter().any(|w| w.page.is_some())
}

/// Writes the answers that found no place onto answer pages.
fn finish_pages(
    doc: &mut Document,
    page_ids: &[ObjectId],
    fonts: &PenFonts,
    answers: &PdfAnswers,
    items: &[Item],
    leftovers: Vec<(usize, String)>,
    report: &mut PdfFillReport,
) -> Result<(), DocError> {
    let mut entries = Vec::new();
    let mut notes = Vec::new();
    for (index, reason) in leftovers {
        let item = &items[index];
        if let Some(problem) = &item.undrawable {
            report.not_placed.push(note(&item.label, problem));
            continue;
        }
        let question = pen::normalize(&item.prompt);
        entries.push(Entry {
            heading: item.label.clone(),
            question: if pen::undrawable(&question).is_empty() {
                question
            } else {
                String::new()
            },
            answer: item.drawn.clone(),
        });
        notes.push(note(&item.label, &reason));
    }
    if entries.is_empty() {
        return Ok(());
    }
    let drawable = |value: &Option<String>| {
        value
            .as_deref()
            .map(pen::normalize)
            .filter(|v| pen::undrawable(v).is_empty())
    };
    let (name, date) = (drawable(&answers.name), drawable(&answers.date));
    let headers: Vec<(&str, &str)> = [("Name", &name), ("Date", &date)]
        .into_iter()
        .filter_map(|(label, value)| value.as_deref().map(|v| (label, v)))
        .collect();
    let (added, left_out) = pages::append_answer_pages(doc, page_ids, fonts, &headers, &entries)
        .ok_or_else(|| {
            refuse("This PDF has an unusual page structure, so it was not filled in.")
        })?;
    report.answer_pages_added = added;
    for cut in notes.split_off(notes.len() - left_out) {
        report
            .not_placed
            .push(note(&cut.label, "There were too many answer pages."));
    }
    report.on_answer_pages = notes;
    Ok(())
}

/// Saves `doc` and reads it back, so a broken file never reaches the output folder.
fn save(doc: &mut Document, pages: usize) -> Result<Vec<u8>, DocError> {
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)?;
    let reread = Document::load_mem(&bytes)
        .map_err(|err| DocError::Format(format!("the filled PDF did not read back: {err}")))?;
    if reread.xref_recovery.is_some() || reread.page_iter().count() != pages {
        return Err(refuse("The filled PDF did not read back correctly."));
    }
    Ok(bytes)
}

/// For each visible box of a field, by field and box number, its page and slot.
type Places = BTreeMap<(ObjectId, usize), (usize, usize)>;

/// Lists the visible boxes of a form as slots, page by page.
fn field_slots(form: &Form, pages: usize) -> (Vec<Vec<Slot>>, Places) {
    let mut slots: Vec<Vec<Slot>> = vec![Vec::new(); pages];
    let mut places = Places::new();
    for field in &form.fields {
        for (index, widget) in field.widgets.iter().enumerate() {
            let Some(page) = widget.page.filter(|p| *p < pages) else {
                continue;
            };
            places.insert((field.id, index), (page, slots[page].len()));
            slots[page].push(Slot {
                rect: widget.rect,
                button: matches!(field.kind, Kind::Checkbox | Kind::Radio),
                rows: Vec::new(),
            });
        }
    }
    (slots, places)
}

/// A text box or drop-down that the print around it gives to one question.
struct Candidate<'a> {
    field: &'a Field,
    key: Option<Key>,
}

/// The places of one question on a form.
#[derive(Default)]
struct QuestionBoxes<'a> {
    boxes: Vec<Candidate<'a>>,
    buttons: Vec<Button<'a>>,
    /// Why nothing may be written here although boxes were found.
    conflict: Option<String>,
}

/// One checkbox or radio button with its printed label.
struct Button<'a> {
    field: &'a Field,
    widget: usize,
    /// `None` when its label cannot be told.
    label: Option<String>,
    before: bool,
}

/// Result of trying to put one answer into form fields.
enum Filled {
    Yes,
    /// Filled a choice, but the answer has more to say than the choice.
    Partly,
    No(String),
}

struct Filler<'a> {
    answers: &'a PdfAnswers,
    items: &'a [Item],
    blocked: &'a BTreeSet<usize>,
    map: &'a Map,
    places: &'a Places,
    prompts: &'a [String],
    /// Answers for the answer pages, with the reason.
    leftovers: Vec<(usize, String)>,
    report: &'a mut PdfFillReport,
}

const CHOICE_REASON: &str =
    "The choice is marked on the worksheet. The full answer also gives a reason.";

impl Filler<'_> {
    fn header_text(&self, header: Header) -> Option<&str> {
        match header {
            Header::Name => self.answers.name.as_deref(),
            Header::Date => self.answers.date.as_deref(),
        }
    }

    fn waiting(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|i| !self.blocked.contains(i))
            .collect()
    }

    /// Writes answers straight onto pages without fields. Returns the ink for each page.
    fn fill_flat(
        &mut self,
        layouts: &mut [Option<PageLayout>],
        headers_done: &mut Vec<Header>,
    ) -> Vec<String> {
        let mut board = Board::new(layouts, self.map);
        for (header, label) in [(Header::Name, "Name"), (Header::Date, "Date")] {
            let Some(text) = self.header_text(header).map(pen::normalize) else {
                continue;
            };
            if pen::undrawable(&text).is_empty() && board.header(header, &text) {
                headers_done.push(header);
                self.report.placed.push(label.to_owned());
            }
        }
        for index in self.waiting() {
            let item = &self.items[index];
            let outcome = match self.map.matched[index] {
                _ if item.undrawable.is_some() => Outcome::Unclear,
                Some(anchor) => board.answer(anchor, &item.drawn),
                None => Outcome::Unclear,
            };
            let reason = match outcome {
                Outcome::Placed => {
                    self.report.placed.push(item.label.clone());
                    continue;
                }
                Outcome::NoRoom => "The answer does not fit in the space on the worksheet.",
                Outcome::NoBlank => "The worksheet has no clear blank for it.",
                Outcome::Unclear => "It was not clear where on the worksheet it belongs.",
            };
            self.leftovers.push((index, reason.to_owned()));
        }
        board.ink
    }

    /// Every visible box of a field, as page and slot.
    fn slots_of(&self, field: &Field) -> Vec<(usize, usize)> {
        (0..field.widgets.len())
            .filter_map(|i| self.places.get(&(field.id, i)).copied())
            .collect()
    }

    /// The header line a text field is printed at, if its name does not say otherwise.
    fn header_of(&self, field: &Field) -> Option<Header> {
        let slots = self.slots_of(field);
        let (page, slot) = *slots.first()?;
        let header = self.map.header(page, slot)?;
        let same = slots
            .iter()
            .all(|(p, s)| self.map.header(*p, *s) == Some(header));
        (field.kind == Kind::Text
            && same
            && matching::name_allows_header(&field.name, &field.tooltip, header))
        .then_some(header)
    }

    /// What a text box or drop-down is for. All its boxes have to agree.
    fn spot_of(&self, field: &Field) -> Spot {
        let slots = self.slots_of(field);
        let mut spots = slots.iter().map(|(p, s)| self.map.locate(*p, *s));
        let Some(first) = spots.next() else {
            return Spot::Unclear;
        };
        if spots.any(|s| s != first) {
            return Spot::Unclear;
        }
        if matching::is_foreign_name(&field.name) || matching::is_foreign(&field.tooltip) {
            return Spot::Other;
        }
        first
    }

    /// The answer whose whole question is the field's own description. This only counts on a
    /// page without numbered questions, and when the print nearby does not say otherwise.
    fn described(&self, field: &Field) -> Option<usize> {
        let tip = matching::compact(&field.tooltip);
        let [(page, slot)] = self.slots_of(field)[..] else {
            return None;
        };
        if tip.chars().count() < 6
            || self.map.has_questions(page)
            || matching::is_foreign_name(&field.name)
            || matching::looks_like_header(&field.name)
        {
            return None;
        }
        let mut hits =
            (0..self.prompts.len()).filter(|i| matching::compact(&self.prompts[*i]) == tip);
        let (Some(index), None) = (hits.next(), hits.next()) else {
            return None;
        };
        let near = self.map.nearby_text(page, slot).unwrap_or_default();
        let near = matching::compact(&near);
        let named = matching::number_in_name(&field.name)
            .is_none_or(|(n, _)| usize::try_from(n) == Ok(index + 1));
        (named && (near == tip || matching::is_answer_word(&near))).then_some(index)
    }

    /// Collects the boxes that belong to each question.
    fn question_boxes<'f>(&self, form: &'f Form) -> BTreeMap<usize, QuestionBoxes<'f>> {
        let mut found: BTreeMap<usize, QuestionBoxes<'f>> = BTreeMap::new();
        let answer_for = |anchor: usize| self.map.matched.iter().position(|m| *m == Some(anchor));
        let agrees = |field: &Field, anchor: usize| {
            owner::names_agree(
                &field.name,
                &field.tooltip,
                &self.map.anchors[anchor],
                self.prompts,
                answer_for(anchor),
            )
        };
        let blocked = |field: &Field| {
            if field.read_only() {
                Some("The form does not allow changes to its box.".to_owned())
            } else if field.already_answered() {
                Some("Its box was already filled in.".to_owned())
            } else {
                None
            }
        };
        let conflict = |field: &Field| {
            format!(
                "The form calls its box \"{}\", which does not fit the question printed there.",
                field.name.chars().take(60).collect::<String>()
            )
        };
        for field in &form.fields {
            if !matches!(field.kind, Kind::Text | Kind::Choice) || !is_answerable(field) {
                continue;
            }
            let (index, key) = match self.spot_of(field) {
                Spot::Question { anchor, key } => {
                    let Some(index) = answer_for(anchor) else {
                        continue;
                    };
                    let entry = found.entry(index).or_default();
                    if !agrees(field, anchor) {
                        entry.conflict = Some(conflict(field));
                    }
                    (index, key)
                }
                Spot::Unclear => match self.described(field) {
                    Some(index) => (index, None),
                    None => continue,
                },
                Spot::Other => continue,
            };
            let entry = found.entry(index).or_default();
            let twins = form.fields.iter().filter(|f| f.name == field.name).count();
            if twins > 1 {
                // Viewers show the same value in every field of one name.
                entry.conflict = Some("The form uses the same box name more than once.".into());
            }
            if let Some(reason) = blocked(field) {
                entry.conflict = Some(reason);
            }
            entry.boxes.push(Candidate { field, key });
        }
        let pages = form
            .fields
            .iter()
            .flat_map(|f| &f.widgets)
            .filter_map(|w| w.page)
            .collect::<BTreeSet<_>>();
        let runs: BTreeMap<usize, Vec<Run>> =
            pages.into_iter().map(|p| (p, self.map.runs(p))).collect();
        for field in &form.fields {
            if !matches!(field.kind, Kind::Checkbox | Kind::Radio) || !is_answerable(field) {
                continue;
            }
            let mut owners = BTreeSet::new();
            let mut buttons = Vec::new();
            for widget in 0..field.widgets.len() {
                let run = self
                    .places
                    .get(&(field.id, widget))
                    .and_then(|(page, slot)| {
                        let run = runs.get(page)?.iter().find(|r| r.slots.contains(slot))?;
                        let at = run.slots.iter().position(|s| s == slot)?;
                        Some((run, at))
                    });
                owners.insert(run.and_then(|(run, _)| run.owner));
                buttons.push(Button {
                    field,
                    widget,
                    label: run.and_then(|(run, at)| run.labels.as_ref().map(|l| l[at].clone())),
                    before: run.is_some_and(|(run, _)| run.before),
                });
            }
            let mut known = owners.iter().copied().flatten();
            let Some(index) = known.next().and_then(answer_for) else {
                continue;
            };
            let entry = found.entry(index).or_default();
            if owners.len() > 1 {
                entry.conflict =
                    Some("It was not clear which question its buttons belong to.".into());
            } else if let Some(anchor) = owners.first().copied().flatten()
                && !agrees(field, anchor)
            {
                entry.conflict = Some(conflict(field));
            } else if let Some(reason) = blocked(field) {
                entry.conflict = Some(reason);
            }
            entry.buttons.extend(buttons);
        }
        found
    }

    fn fill_fields(
        &mut self,
        doc: &mut Document,
        fonts: &PenFonts,
        form: &Form,
        headers_done: &mut Vec<Header>,
    ) {
        let mut writer = Writer { doc, fonts };
        let mut touched: BTreeSet<ObjectId> = BTreeSet::new();
        let mut failed: BTreeMap<ObjectId, String> = BTreeMap::new();
        for field in &form.fields {
            if field.kind == Kind::Signature {
                failed.insert(field.id, "It needs a signature from a person.".into());
            } else if field.widgets.iter().all(|w| w.page.is_none()) && field.kind != Kind::Other {
                failed.insert(field.id, "No page shows it.".into());
            } else if !is_answerable(field) {
                // Buttons take no answer.
                touched.insert(field.id);
            } else if field.read_only() {
                failed.insert(field.id, "The form does not allow changes to it.".into());
            } else if field.already_answered() {
                failed.insert(field.id, "It was already filled in.".into());
            }
        }
        for (header, label) in [(Header::Name, "Name"), (Header::Date, "Date")] {
            self.fill_header(
                &mut writer,
                form,
                (header, label),
                headers_done,
                &mut touched,
                &mut failed,
            );
        }
        let boxes = self.question_boxes(form);
        let none = QuestionBoxes::default();
        for index in self.waiting() {
            let places = boxes.get(&index).unwrap_or(&none);
            let item = &self.items[index];
            match fill_answer(&mut writer, item, places, &mut touched) {
                Filled::Yes => self.report.placed.push(item.label.clone()),
                Filled::Partly => {
                    self.report.placed.push(item.label.clone());
                    self.leftovers.push((index, CHOICE_REASON.to_owned()));
                }
                Filled::No(reason) => {
                    let fields = places.boxes.iter().map(|b| b.field);
                    for field in fields.chain(places.buttons.iter().map(|b| b.field)) {
                        failed.entry(field.id).or_insert_with(|| reason.clone());
                    }
                    self.leftovers.push((index, reason));
                }
            }
        }
        for field in &form.fields {
            if touched.contains(&field.id) {
                self.report.fields_filled += usize::from(is_answerable(field));
                continue;
            }
            let reason = failed
                .remove(&field.id)
                .unwrap_or_else(|| "No answer clearly belongs in it.".into());
            self.report.unfilled_fields.push(PdfFillNote {
                label: field.name.clone(),
                reason,
            });
        }
        if self.report.fields_filled > 0 {
            writer.finish_form(form);
        }
    }

    /// Fills the name or date box of each page that has exactly one.
    fn fill_header(
        &mut self,
        writer: &mut Writer<'_>,
        form: &Form,
        (header, label): (Header, &str),
        headers_done: &mut Vec<Header>,
        touched: &mut BTreeSet<ObjectId>,
        failed: &mut BTreeMap<ObjectId, String>,
    ) {
        let Some(text) = self.header_text(header).map(pen::normalize) else {
            return;
        };
        let fields: Vec<&Field> = form
            .fields
            .iter()
            .filter(|f| self.header_of(f) == Some(header))
            .collect();
        let page_of = |f: &Field| f.widgets.first().and_then(|w| w.page);
        for field in &fields {
            let alone = fields
                .iter()
                .filter(|f| page_of(f) == page_of(field))
                .count()
                == 1
                && form.fields.iter().filter(|f| f.name == field.name).count() == 1;
            let reason = if failed.contains_key(&field.id) {
                continue;
            } else if !alone {
                "The page has more than one box for it."
            } else if !pen::undrawable(&text).is_empty() {
                "It needs characters this tool cannot draw."
            } else if writer.fits(field, &text).is_err() {
                "The text does not fit in it."
            } else {
                writer.write_text(field, &text, &text);
                touched.insert(field.id);
                if !headers_done.contains(&header) {
                    headers_done.push(header);
                    self.report.placed.push(label.to_owned());
                }
                continue;
            };
            failed.insert(field.id, reason.into());
        }
    }
}

/// Puts one answer into the boxes that belong to its question.
fn fill_answer(
    writer: &mut Writer<'_>,
    item: &Item,
    places: &QuestionBoxes<'_>,
    touched: &mut BTreeSet<ObjectId>,
) -> Filled {
    if let Some(reason) = &places.conflict {
        return Filled::No(reason.clone());
    }
    let mut chosen = None;
    if !places.buttons.is_empty() {
        chosen = press(writer, item, &places.buttons);
        if chosen.is_none() {
            return Filled::No(
                "The answer does not clearly match one of the printed choices.".into(),
            );
        }
        touched.extend(places.buttons.iter().map(|b| b.field.id));
    }
    if chosen == Some(false) {
        return Filled::Yes;
    }
    if places.boxes.is_empty() {
        return match chosen {
            Some(_) => Filled::Partly,
            None => Filled::No("The form has no box that clearly belongs to it.".into()),
        };
    }
    match fill_boxes(writer, item, &places.boxes) {
        Ok(more) => {
            touched.extend(places.boxes.iter().map(|b| b.field.id));
            if more { Filled::Partly } else { Filled::Yes }
        }
        Err(_) if chosen.is_some() => Filled::Partly,
        Err(reason) => Filled::No(reason),
    }
}

/// Writes an answer into text boxes or a drop-down. Returns whether the answer says more.
fn fill_boxes(
    writer: &mut Writer<'_>,
    item: &Item,
    boxes: &[Candidate<'_>],
) -> Result<bool, String> {
    if let [only] = boxes
        && only.field.kind == Kind::Choice
    {
        return choose(writer, only.field, item)
            .ok_or_else(|| "The answer does not match one of the choices.".into());
    }
    if let Some(problem) = &item.undrawable {
        return Err(problem.clone());
    }
    if boxes.iter().any(|b| b.field.kind != Kind::Text) {
        return Err("It was not clear which of its boxes takes the answer.".into());
    }
    let mut keys: Vec<Option<Key>> = boxes.iter().map(|b| b.key.clone()).collect();
    if keys.iter().all(Option::is_none) && keys.len() > 1 {
        // Boxes named `q1.a` and `q1.b`, with no label printed at either.
        keys = boxes
            .iter()
            .map(|b| {
                let (_, part) = matching::number_in_name(&b.field.name)?;
                part.map(|p| Key {
                    text: p.to_string(),
                    strict: true,
                })
            })
            .collect();
    }
    let parts = place::parts_for(&item.drawn, &keys).ok_or_else(|| {
        if boxes.len() == 1 {
            "Its box has a label that the answer does not use.".to_owned()
        } else {
            format!(
                "The form has {} boxes for it and it was not clear how to split the answer.",
                boxes.len()
            )
        }
    })?;
    for (b, part) in boxes.iter().zip(&parts) {
        if part.contains('\n') && !b.field.multiline() {
            return Err("The answer has several lines and its box has one.".into());
        }
        writer.fits(b.field, part).map_err(|misfit| match misfit {
            Misfit::TooLong => "The answer is too long for its box.".to_owned(),
            Misfit::NoVisibleBox => "Its box is not visible.".to_owned(),
        })?;
    }
    for (b, part) in boxes.iter().zip(&parts) {
        writer.write_text(b.field, part, part);
    }
    Ok(false)
}

/// Picks rows of a drop-down or list. Returns whether the answer says more.
fn choose(writer: &mut Writer<'_>, field: &Field, item: &Item) -> Option<bool> {
    let options: Vec<Vec<String>> = field
        .options
        .iter()
        .map(|(_, shown)| vec![shown.clone()])
        .collect();
    if field.multi_select()
        && let Some(rows) = matching::match_several(&item.text, &options)
    {
        return writer.write_choices(field, &rows).ok().map(|()| false);
    }
    if let Some(found) = matching::match_option(&item.text, &options) {
        writer.write_choices(field, &[found.index]).ok()?;
        return Some(found.has_more);
    }
    if field.accepts_any_text() && item.undrawable.is_none() && !item.drawn.contains('\n') {
        writer.fits(field, &item.drawn).ok()?;
        writer.write_text(field, &item.drawn, &item.drawn);
        return Some(false);
    }
    None
}

/// Presses the buttons an answer names, going by the labels printed at them. Returns whether
/// the answer says more.
fn press(writer: &mut Writer<'_>, item: &Item, buttons: &[Button<'_>]) -> Option<bool> {
    let first = &buttons[0];
    if buttons.iter().any(|b| b.before != first.before) {
        return None;
    }
    let labels: Vec<String> = buttons
        .iter()
        .map(|b| {
            b.label
                .as_ref()
                .map(|l| l.trim_end_matches(':').trim().to_owned())
        })
        .collect::<Option<_>>()?;
    if let ([only], [label]) = (buttons, labels.as_slice())
        && only.field.kind == Kind::Checkbox
        && label.is_empty()
    {
        // An empty box cannot show "no", so only a yes is an answer here.
        return matching::yes_or_no(&item.text).filter(|yes| *yes).map(|_| {
            writer.write_button(only.field, Some(0));
            false
        });
    }
    if labels.iter().any(String::is_empty) || misnamed(buttons, &labels) {
        return None;
    }
    let options: Vec<Vec<String>> = labels.into_iter().map(|l| vec![l]).collect();
    let radio = first.field.kind == Kind::Radio;
    if buttons
        .iter()
        .any(|b| (b.field.kind == Kind::Radio) != radio)
        || (radio && buttons.iter().any(|b| b.field.id != first.field.id))
    {
        return None;
    }
    if radio {
        let found = matching::match_option(&item.text, &options)?;
        writer.write_button(first.field, Some(buttons[found.index].widget));
        return Some(found.has_more);
    }
    let (chosen, more) = match matching::match_several(&item.text, &options) {
        Some(rows) => (rows, false),
        // One part of a list matched and another did not.
        None if item.text.contains([';', '\n']) => return None,
        None => {
            let found = matching::match_option(&item.text, &options)?;
            (vec![found.index], found.has_more)
        }
    };
    for (index, button) in buttons.iter().enumerate() {
        let on = chosen.contains(&index).then_some(button.widget);
        writer.write_button(button.field, on);
    }
    Some(more)
}

/// Whether a button's own name is the printed label of a different button.
fn misnamed(buttons: &[Button<'_>], labels: &[String]) -> bool {
    let same = |a: &str, b: &str| matching::compact(a) == matching::compact(b);
    buttons.iter().enumerate().any(|(index, button)| {
        let widget = &button.field.widgets[button.widget];
        let mut names: Vec<String> = Vec::new();
        names.extend(
            button
                .field
                .options
                .get(button.widget)
                .map(|(_, s)| s.clone()),
        );
        if button.field.kind == Kind::Checkbox {
            names.push(button.field.tooltip.clone());
            names.extend(button.field.name.rsplit('.').next().map(str::to_owned));
        } else {
            names.extend(widget.state_text());
        }
        names.iter().any(|name| {
            !same(name, &labels[index])
                && labels
                    .iter()
                    .enumerate()
                    .any(|(other, label)| other != index && same(name, label))
        })
    })
}
