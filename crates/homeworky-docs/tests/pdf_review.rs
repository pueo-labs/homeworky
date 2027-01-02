//! What a person sees before and after a worksheet is saved: the list of places, answers moved
//! off the sheet, and questions that nobody answered.

// Other test files use the rest of the samples.
#[allow(dead_code)]
mod pdf_fixtures;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky_docs::pdf::extract_pdf;
use homeworky_docs::pdf_form::{PdfAnswer, PdfAnswers, PdfItem, WorksheetDraft};
use lopdf::Document;
use pdf_fixtures::{Sheet, choices_form};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("homeworky-look-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).expect("mkdir");
        Self(root)
    }

    /// Fills `sheet` without saving it.
    fn prepare(&self, mut sheet: Sheet, list: &[(&str, &str)]) -> WorksheetDraft {
        let source = self.0.join("sheet.pdf");
        sheet.save(&source);
        let answers = PdfAnswers {
            name: Some("Ana".into()),
            date: None,
            answers: list
                .iter()
                .map(|(prompt, answer)| PdfAnswer {
                    id: String::new(),
                    prompt: (*prompt).into(),
                    answer: (*answer).into(),
                })
                .collect(),
        };
        WorksheetDraft::prepare(&[source], &self.0.join("out"), "job", &answers, false)
            .expect("fill")
            .expect("worksheet")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PERU: &str = "What is the capital of Peru?";
const CHILE: &str = "What is the capital of Chile?";
const CAPITALS: [(&str, &str); 2] = [(PERU, "Lima"), (CHILE, "Santiago")];

fn capitals() -> Sheet {
    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Name: ______________")
        .text(72, 700, 12, &format!("1. {PERU} ____________"))
        .text(72, 660, 12, &format!("2. {CHILE} ____________"));
    s
}

fn first_page(pdf: &Document) -> String {
    let id = pdf.page_iter().next().expect("page");
    String::from_utf8_lossy(&pdf.get_page_content(id)).into_owned()
}

/// How an answer looks in the drawing operators of a page.
fn ink(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02X}");
        out
    })
}

#[test]
fn every_placement_is_listed_with_its_page_and_text() {
    let dir = Folder::new();
    let saved = dir
        .prepare(capitals(), &CAPITALS)
        .save()
        .expect("saved worksheet");
    assert!(saved.path.ends_with("job-filled.pdf"));
    let notes = fs::read_to_string(&saved.notes_path).expect("notes");
    for line in [
        "- Name: page 1, 'Ana'",
        "- Question 1: page 1, 'Lima'",
        "- Question 2: page 1, 'Santiago'",
    ] {
        assert!(notes.contains(line), "{line} is not in\n{notes}");
    }
}

#[test]
fn an_answer_can_be_moved_off_the_sheet_before_it_is_saved() {
    let dir = Folder::new();
    let mut draft = dir.prepare(capitals(), &CAPITALS);
    assert!(!dir.0.join("out").exists(), "nothing is saved yet");
    let placed: Vec<PdfItem> = draft.report().placements.iter().map(|p| p.item).collect();
    assert_eq!(
        placed,
        [PdfItem::Name, PdfItem::Answer(0), PdfItem::Answer(1)]
    );

    draft
        .move_to_answer_page(PdfItem::Answer(0))
        .expect("moved");
    draft.move_to_answer_page(PdfItem::Name).expect("taken off");
    assert_eq!(draft.report().placed, ["Question 2"]);
    assert_eq!(draft.report().on_answer_pages[0].label, "Question 1");
    assert!(draft.report().summary().contains("You moved it"));

    let saved = draft.save().expect("saved");
    assert!(saved.path.ends_with("job-with-answer-pages.pdf"));
    let page = first_page(&Document::load(&saved.path).expect("load"));
    assert!(!page.contains(&ink("Lima")) && !page.contains(&ink("Ana")));
    assert!(page.contains(&ink("Santiago")), "{page}");
    let text = extract_pdf(&saved.path).expect("text").text;
    assert!(text.contains("Lima"), "{text}");
}

#[test]
fn only_the_preview_has_frames() {
    const FRAME: &str = "0.9 0.35 0 RG";
    let dir = Folder::new();
    for (sheet, list) in [
        (capitals(), &CAPITALS[..]),
        (choices_form(), &[("Did you work alone?", "Yes")][..]),
    ] {
        let draft = dir.prepare(sheet, list);
        let preview = Document::load_mem(&draft.preview().expect("preview")).expect("load");
        let frames = first_page(&preview).matches(FRAME).count();
        assert_eq!(frames, draft.report().placements.len());
        let saved = draft.save().expect("saved");
        let page = first_page(&Document::load(&saved.path).expect("load"));
        assert!(!page.contains(FRAME));
    }
}

#[test]
fn printed_questions_without_an_answer_are_named() {
    let mut s = capitals();
    s.text(72, 620, 12, "3.What is the capital of Cuba? ____________")
        .text(
            72,
            580,
            12,
            "(4) What is the capital of Spain? ____________",
        );
    let dir = Folder::new();
    let saved = dir.prepare(s, &CAPITALS).save().expect("saved");
    assert!(saved.path.ends_with("job-partly-filled.pdf"));
    assert!(!saved.report.is_complete());
    let notes = fs::read_to_string(&saved.notes_path).expect("notes");
    for line in [
        "- Question 3: What is the capital of Cuba?",
        "- Question 4: What is the capital of Spain?",
    ] {
        assert!(notes.contains(line), "{line} is not in\n{notes}");
    }
}

#[test]
fn numbered_choices_are_not_questions_without_an_answer() {
    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Which one is a vector?")
        .text(90, 680, 12, "(1) mass")
        .text(90, 664, 12, "(2) velocity")
        .text(72, 620, 12, "2. What is 2 + 2? ________");
    let dir = Folder::new();
    let list = [
        ("Which one is a vector?", "(2) velocity"),
        ("What is 2 + 2?", "4"),
    ];
    let draft = dir.prepare(s, &list);
    assert!(
        draft.report().unanswered.is_empty(),
        "{:?}",
        draft.report().unanswered
    );
}

#[test]
fn steps_of_an_instruction_are_not_questions_without_an_answer() {
    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "1. Read each question.")
        .text(72, 724, 12, "2. Write on the line.")
        .text(72, 680, 12, &format!("1. {PERU} ____________"))
        .text(72, 640, 12, &format!("2. {CHILE} ____________"));
    let dir = Folder::new();
    let draft = dir.prepare(s, &CAPITALS);
    assert_eq!(draft.report().answers_in_place(), 2);
    assert_eq!(draft.report().unanswered.len(), 0);
}

#[test]
fn a_choice_with_a_reason_is_in_one_place_only() {
    let dir = Folder::new();
    let planet = "Which planet is closest to the Sun?";
    let whole = "Mercury. It takes only 88 days to go around the Sun.";
    let draft = dir.prepare(choices_form(), &[(planet, whole)]);
    let report = draft.report();
    assert!(!report.placed.contains(&"Question 1".to_owned()));
    assert_eq!(report.on_answer_pages.len(), 1);
    let saved = draft.save().expect("saved");
    let text = extract_pdf(&saved.path).expect("text").text;
    assert!(text.contains("88 days"), "{text}");

    // The choice alone has one place too.
    let short = dir.prepare(choices_form(), &[(planet, "Mercury")]);
    assert_eq!(short.report().placed, ["Question 1"]);
    assert_eq!(short.report().on_answer_pages.len(), 0);
}

#[test]
fn the_same_question_in_two_parts_gets_two_labels() {
    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Part A: Sums")
        .text(72, 700, 12, "1. Define the term. ____________")
        .text(72, 640, 12, "Part B: Products")
        .text(72, 600, 12, "1. Define the term. ____________");
    let dir = Folder::new();
    let list = [
        ("Define the term.", "adding"),
        ("Define the term.", "multiplying"),
    ];
    let draft = dir.prepare(s, &list);
    let placed = &draft.report().placed;
    assert_eq!(
        *placed,
        [
            "Question 1 (\"Define the term.\", Part A: Sums)",
            "Question 1 (\"Define the term.\", Part B: Products)",
        ]
    );
}
