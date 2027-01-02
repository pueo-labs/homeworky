//! Writes drafted answers into a copy of a PDF worksheet or form.
//!
//! Fillable PDFs get real field values. Flat PDFs get answers written at their questions, but
//! only where the position is clear. Every other answer goes on labeled answer pages at the end
//! of the copy, and [`PdfFillReport`] names anything that could not be written at all.

mod fields;
mod layout;
mod matching;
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
use layout::PageLayout;
use matching::Header;
use pages::Entry;
use pen::PenFonts;
use place::{Anchor, Board, Outcome};

/// Most pages a PDF may have to be filled in.
pub const MAX_FILL_PAGES: usize = 200;
/// Most answers written into one PDF.
const MAX_ANSWERS: usize = 500;
/// Longest single answer, in characters.
const MAX_ANSWER_CHARS: usize = 20_000;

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
        return format!("Question {}", anchors[anchor].number);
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

fn prepare(index: usize, label: String, answer: &PdfAnswer) -> Item {
    let text = matching::clean_answer(&answer.answer, &answer.prompt, index + 1);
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
    let path = output_dir.join(format!("{job_id}-{kind}.pdf"));
    let notes_path = output_dir.join(format!("{job_id}-filled-notes.txt"));
    std::fs::create_dir_all(output_dir)?;
    write_atomic(&path, &bytes)?;
    write_atomic(&notes_path, report.summary().as_bytes())?;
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
    let mut layouts: Vec<Option<PageLayout>> = page_ids
        .iter()
        .map(|id| layout::read_page(&doc, *id))
        .collect();
    let anchors = place::find_anchors(&layouts);

    let mut report = PdfFillReport {
        fillable_form: form.fields.iter().any(is_answerable),
        ..PdfFillReport::default()
    };
    let prompts: Vec<String> = answers.answers.iter().map(|a| a.prompt.clone()).collect();
    let matched = place::match_anchors(&anchors, &prompts);
    let mut items: Vec<Item> = Vec::new();
    let mut blocked = BTreeSet::new();
    for (index, answer) in answers.answers.iter().enumerate() {
        let item = prepare(index, label_for(index, matched[index], &anchors), answer);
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
        anchors: &anchors,
        matched: &matched,
        leftovers: Vec::new(),
        report: &mut report,
    };
    let mut headers_done = Vec::new();
    if filler.report.fillable_form {
        filler.fill_fields(&mut doc, &fonts, &form, &layouts, &mut headers_done);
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

/// What a form field is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Header(Header),
    Answer(usize),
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
    anchors: &'a [Anchor],
    /// For each answer, its printed question.
    matched: &'a [Option<usize>],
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
        let mut board = Board::new(layouts, self.anchors);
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
            let outcome = match self.matched[index] {
                _ if item.undrawable.is_some() => Outcome::Unclear,
                Some(anchor) => board.answer(anchor, &item.drawn),
                None => Outcome::Unclear,
            };
            let reason = match outcome {
                Outcome::Placed => {
                    self.report.placed.push(item.label.clone());
                    continue;
                }
                Outcome::Circled => {
                    self.report.placed.push(item.label.clone());
                    CHOICE_REASON
                }
                Outcome::NoRoom => "The answer does not fit in the space on the worksheet.",
                Outcome::NoBlank => "The worksheet has no clear blank for it.",
                Outcome::Unclear => "It was not clear where on the worksheet it belongs.",
            };
            self.leftovers.push((index, reason.to_owned()));
        }
        board.ink
    }

    /// The answer a printed question number refers to.
    fn answer_for_number(&self, number: u32) -> Option<usize> {
        let mut hits = self
            .matched
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_some_and(|a| self.anchors[a].number == number))
            .map(|(i, _)| i);
        if let Some(first) = hits.next() {
            return hits.next().is_none().then_some(first);
        }
        if self.anchors.iter().any(|a| a.number == number) {
            // That question is printed, but it belongs to no answer.
            return None;
        }
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        (index < self.items.len() && self.matched[index].is_none()).then_some(index)
    }

    fn role(&self, field: &Field, layouts: &[Option<PageLayout>]) -> Option<Role> {
        let by_id = self
            .answers
            .answers
            .iter()
            .position(|a| !a.id.is_empty() && a.id.eq_ignore_ascii_case(field.name.trim()));
        if let Some(index) = by_id.filter(|i| *i < self.items.len()) {
            return Some(Role::Answer(index));
        }
        for text in [&field.name, &field.tooltip] {
            if let Some(header) = matching::header_label(text) {
                return Some(Role::Header(header));
            }
        }
        if let Some(number) = matching::number_in_name(&field.name) {
            return self.answer_for_number(number).map(Role::Answer);
        }
        let tip_at = matching::question_label(&field.tooltip);
        let tip = matching::compact(&field.tooltip[tip_at.map_or(0, |(_, at)| at)..]);
        let mut by_tip = (0..self.items.len()).filter(|i| {
            let prompt = self.items[*i].prompt.lines().next().unwrap_or_default();
            matching::same_question(&matching::compact(prompt), &tip)
        });
        if let (Some(index), None) = (by_tip.next(), by_tip.next()) {
            return Some(Role::Answer(index));
        }
        if let Some((number, _)) = tip_at {
            return self.answer_for_number(number).map(Role::Answer);
        }
        let widget = field.widgets.first()?;
        let page = widget.page?;
        let layout = layouts.get(page)?.as_ref().filter(|l| l.reliable)?;
        let label = place::label_before(layout, &widget.rect).unwrap_or_default();
        if let Some(header) = matching::header_label(&label) {
            return Some(Role::Header(header));
        }
        let anchor = place::anchor_above(self.anchors, page, &widget.rect)?;
        let index = self.matched.iter().position(|m| *m == Some(anchor))?;
        // "Score:" or "Initials:" beside a box means it is not for the question above it.
        let foreign = label.trim().ends_with(':')
            && matching::question_label(&label).is_none()
            && !self.items[index].prompt.contains(label.trim())
            && !matches!(
                matching::compact(&label).as_str(),
                "answer:" | "youranswer:" | "ans:" | "a:" | "response:" | "explain:" | "why:"
            );
        (!foreign).then_some(Role::Answer(index))
    }

    fn fill_fields(
        &mut self,
        doc: &mut Document,
        fonts: &PenFonts,
        form: &Form,
        layouts: &[Option<PageLayout>],
        headers_done: &mut Vec<Header>,
    ) {
        let mut by_answer: BTreeMap<usize, Vec<&Field>> = BTreeMap::new();
        let mut writer = Writer { doc, fonts };
        let mut touched: BTreeSet<ObjectId> = BTreeSet::new();
        let mut failed: BTreeMap<ObjectId, String> = BTreeMap::new();
        for field in &form.fields {
            if field.kind == Kind::Signature {
                failed.insert(field.id, "It needs a signature from a person.".into());
            } else if !is_answerable(field) {
                // Buttons and hidden fields take no answer.
                touched.insert(field.id);
            } else if field.read_only() {
                failed.insert(field.id, "The form does not allow changes to it.".into());
            } else if field.already_answered() {
                failed.insert(field.id, "It was already filled in.".into());
            } else {
                match self.role(field, layouts) {
                    Some(Role::Answer(index)) => by_answer.entry(index).or_default().push(field),
                    Some(Role::Header(header)) if field.kind == Kind::Text => {
                        let Some(text) = self.header_text(header).map(pen::normalize) else {
                            continue;
                        };
                        if !pen::undrawable(&text).is_empty() {
                            failed.insert(
                                field.id,
                                "It needs characters this tool cannot draw.".into(),
                            );
                        } else if writer.fits(field, &text).is_err() {
                            failed.insert(field.id, "The text does not fit in it.".into());
                        } else {
                            writer.write_text(field, &text, &text);
                            touched.insert(field.id);
                            if !headers_done.contains(&header) {
                                headers_done.push(header);
                                let label = if header == Header::Name {
                                    "Name"
                                } else {
                                    "Date"
                                };
                                self.report.placed.push(label.to_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for index in self.waiting() {
            let candidates = by_answer.get(&index).map_or(&[][..], Vec::as_slice);
            let item = &self.items[index];
            let result = fill_answer(&mut writer, item, candidates, layouts, &mut touched);
            match result {
                Filled::Yes => self.report.placed.push(item.label.clone()),
                Filled::Partly => {
                    self.report.placed.push(item.label.clone());
                    self.leftovers.push((index, CHOICE_REASON.to_owned()));
                }
                Filled::No(reason) => {
                    for field in candidates {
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
                .unwrap_or_else(|| "No answer in the draft matches it.".into());
            self.report.unfilled_fields.push(PdfFillNote {
                label: field.name.clone(),
                reason,
            });
        }
        if self.report.fields_filled > 0 {
            writer.finish_form(form);
        }
    }
}

/// Every text known for each button of a radio group or set of checkboxes.
fn button_texts(buttons: &[(&Field, usize)], layouts: &[Option<PageLayout>]) -> Vec<Vec<String>> {
    buttons
        .iter()
        .map(|(field, index)| {
            let widget = &field.widgets[*index];
            let mut texts = Vec::new();
            if let Some((_, shown)) = field.options.get(*index) {
                texts.push(shown.clone());
            }
            if field.kind == Kind::Checkbox {
                texts.push(field.tooltip.clone());
            }
            let next = buttons
                .iter()
                .map(|(f, i)| &f.widgets[*i])
                .filter(|w| w.page == widget.page)
                .filter(|w| (w.rect.y0 - widget.rect.y0).abs() < 6.0)
                .map(|w| w.rect.x0)
                .filter(|x| *x > widget.rect.x1)
                .reduce(f64::min);
            if let Some(layout) = widget.page.and_then(|p| layouts.get(p)?.as_ref())
                && layout.reliable
            {
                texts.extend(place::label_after(layout, &widget.rect, next));
            }
            texts.retain(|t| !t.trim().is_empty());
            // Internal names such as "0" or "Choice1" would match the wrong answers.
            if texts.is_empty() {
                texts.extend(widget.state_text().filter(|s| {
                    s.chars().any(char::is_alphabetic)
                        && !(field.kind == Kind::Checkbox && matches!(s.as_str(), "On" | "Yes"))
                        && !s.starts_with("Choice")
                }));
            }
            if field.kind == Kind::Checkbox && texts.is_empty() {
                texts.push(field.name.rsplit('.').next().unwrap_or_default().to_owned());
            }
            texts
        })
        .collect()
}

/// Puts one answer into the fields that belong to its question.
fn fill_answer(
    writer: &mut Writer<'_>,
    item: &Item,
    fields: &[&Field],
    layouts: &[Option<PageLayout>],
    touched: &mut BTreeSet<ObjectId>,
) -> Filled {
    if fields.is_empty() {
        return Filled::No("The form has no box that clearly belongs to it.".into());
    }
    let of_kind =
        |kind: Kind| -> Vec<&Field> { fields.iter().copied().filter(|f| f.kind == kind).collect() };
    let mut chosen = None;
    let groups: Vec<&Field> = [of_kind(Kind::Radio), of_kind(Kind::Choice)].concat();
    let boxes = of_kind(Kind::Checkbox);
    if let [field] = groups.as_slice() {
        chosen = choose(writer, field, item, layouts);
        if chosen.is_some() {
            touched.insert(field.id);
        }
    } else if groups.is_empty() && !boxes.is_empty() {
        chosen = check_boxes(writer, &boxes, item, layouts);
        if chosen.is_some() {
            touched.extend(boxes.iter().map(|b| b.id));
        }
    }
    if chosen == Some(false) {
        return Filled::Yes;
    }
    let texts = of_kind(Kind::Text);
    if texts.is_empty() {
        return match chosen {
            Some(_) => Filled::Partly,
            None => Filled::No("The answer does not match one of the choices.".into()),
        };
    }
    match fill_texts(writer, item, &texts) {
        Ok(()) => {
            touched.extend(texts.iter().map(|t| t.id));
            Filled::Yes
        }
        Err(_) if chosen.is_some() => Filled::Partly,
        Err(reason) => Filled::No(reason),
    }
}

fn fill_texts(writer: &mut Writer<'_>, item: &Item, fields: &[&Field]) -> Result<(), String> {
    if let Some(problem) = &item.undrawable {
        return Err(problem.clone());
    }
    let parts = matching::split_parts(&item.drawn, fields.len()).ok_or_else(|| {
        format!(
            "The form has {} boxes for it and it was not clear how to split the answer.",
            fields.len()
        )
    })?;
    let parts: Vec<String> = fields
        .iter()
        .zip(parts)
        .map(|(field, part)| {
            if field.multiline() {
                part
            } else {
                part.replace('\n', "; ")
            }
        })
        .collect();
    for (field, part) in fields.iter().zip(&parts) {
        writer.fits(field, part).map_err(|misfit| match misfit {
            Misfit::TooLong => "The answer is too long for its box.".to_owned(),
            Misfit::NoVisibleBox => "Its box is not visible.".to_owned(),
        })?;
    }
    for (field, part) in fields.iter().zip(&parts) {
        writer.write_text(field, part, part);
    }
    Ok(())
}

/// Picks an option of a radio group or drop-down. Returns whether the answer says more.
fn choose(
    writer: &mut Writer<'_>,
    field: &Field,
    item: &Item,
    layouts: &[Option<PageLayout>],
) -> Option<bool> {
    if field.kind == Kind::Radio {
        let buttons: Vec<(&Field, usize)> = (0..field.widgets.len()).map(|i| (field, i)).collect();
        let found = matching::match_option(&item.text, &button_texts(&buttons, layouts))?;
        writer.write_button(field, Some(found.index));
        return Some(found.has_more);
    }
    let options: Vec<Vec<String>> = field
        .options
        .iter()
        .map(|(stored, shown)| vec![shown.clone(), stored.clone()])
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
    if field.accepts_any_text() && item.undrawable.is_none() {
        let text = item.drawn.replace('\n', "; ");
        writer.fits(field, &text).ok()?;
        writer.write_text(field, &text, &text);
        return Some(false);
    }
    None
}

/// Checks the boxes an answer names. Returns whether the answer says more.
fn check_boxes(
    writer: &mut Writer<'_>,
    boxes: &[&Field],
    item: &Item,
    layouts: &[Option<PageLayout>],
) -> Option<bool> {
    if let [only] = boxes
        && let Some(on) = matching::yes_or_no(&item.text)
    {
        writer.write_button(only, on.then_some(0));
        return Some(false);
    }
    let buttons: Vec<(&Field, usize)> = boxes.iter().map(|b| (*b, 0)).collect();
    let texts = button_texts(&buttons, layouts);
    let (chosen, more) = if let Some(rows) = matching::match_several(&item.text, &texts) {
        (rows, false)
    } else if item.text.contains([',', ';', '\n']) {
        // One part of a list matched and another did not.
        return None;
    } else {
        let found = matching::match_option(&item.text, &texts)?;
        (vec![found.index], found.has_more)
    };
    for (index, field) in boxes.iter().enumerate() {
        writer.write_button(field, chosen.contains(&index).then_some(0));
    }
    Some(more)
}
