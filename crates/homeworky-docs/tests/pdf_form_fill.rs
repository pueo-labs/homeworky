//! Filling PDF worksheets and forms: values, appearance, placement, reports and refusals.
//!
//! Set `HOMEWORKY_KEEP_PDFS=<folder>` to keep the blank and filled files for a look.

mod pdf_fixtures;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky_docs::pdf::extract_pdf;
use homeworky_docs::pdf_form::{
    PdfAnswer, PdfAnswers, PdfFillReport, fill_job_worksheet, fill_pdf_form,
};
use lopdf::{
    Document, EncryptionState, EncryptionVersion, Object, Permissions, decode_text_string,
    dictionary,
};
use pdf_fixtures::{Sheet, choices_form, history_sheet, kindergarten, math_quiz, multi_page_form};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("homeworky-pdf-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).expect("mkdir");
        Self(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn answers(list: &[(&str, &str)]) -> PdfAnswers {
    PdfAnswers {
        name: Some("Zoë Muñoz".into()),
        date: Some("January 5, 2027".into()),
        answers: list
            .iter()
            .enumerate()
            .map(|(i, (prompt, answer))| PdfAnswer {
                id: format!("T{}", i + 1),
                prompt: (*prompt).into(),
                answer: (*answer).into(),
            })
            .collect(),
    }
}

/// Fills `sheet` and checks that the original file is untouched.
fn fill(tag: &str, mut sheet: Sheet, answers: &PdfAnswers) -> (Document, PdfFillReport, String) {
    let dir = Folder::new();
    let (src, dst) = (
        dir.0.join("blank.pdf"),
        dir.0.join("out").join("filled.pdf"),
    );
    sheet.save(&src);
    let before = fs::read(&src).expect("read");
    let report = fill_pdf_form(&src, &dst, answers).expect("fill");
    assert_eq!(fs::read(&src).expect("read"), before, "original changed");
    assert!(report.written);
    if let Some(keep) = std::env::var_os("HOMEWORKY_KEEP_PDFS").map(PathBuf::from) {
        fs::create_dir_all(&keep).expect("keep");
        fs::copy(&src, keep.join(format!("{tag}-blank.pdf"))).expect("copy");
        fs::copy(&dst, keep.join(format!("{tag}-filled.pdf"))).expect("copy");
    }
    let text = extract_pdf(&dst).expect("extract").text;
    (Document::load(&dst).expect("load"), report, text)
}

fn field<'a>(doc: &'a Document, name: &str) -> &'a lopdf::Dictionary {
    doc.objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .find(|d| {
            d.get(b"T")
                .and_then(decode_text_string)
                .is_ok_and(|t| t == name)
        })
        .unwrap_or_else(|| panic!("no field {name}"))
}

fn value(doc: &Document, name: &str) -> String {
    match field(doc, name).get(b"V").expect("value") {
        Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
        other => decode_text_string(other).expect("text"),
    }
}

/// The normal appearance of a text field, with its hex strings decoded.
fn look(doc: &Document, name: &str) -> String {
    let appearance = field(doc, name)
        .get(b"AP")
        .expect("AP")
        .as_dict()
        .expect("dict");
    let id = appearance
        .get(b"N")
        .and_then(Object::as_reference)
        .expect("N");
    let stream = doc
        .get_object(id)
        .and_then(Object::as_stream)
        .expect("stream");
    assert!(stream.dict.has(b"BBox") && stream.dict.has(b"Resources"));
    let raw = String::from_utf8(stream.get_plain_content().expect("content")).expect("utf8");
    let mut shown = String::new();
    for run in raw.split("Tj").filter_map(|part| part.rsplit_once('<')) {
        let hex = run.1.trim().trim_end_matches('>');
        for pair in hex.as_bytes().chunks(2) {
            let byte = u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16);
            shown.push(char::from(byte.expect("byte")));
        }
    }
    shown
}

fn labels(notes: &[homeworky_docs::pdf_form::PdfFillNote]) -> Vec<&str> {
    notes.iter().map(|n| n.label.as_str()).collect()
}

const QUIZ: [(&str, &str); 4] = [
    ("Solve 2x + 3 = 11.", "1. **x = 4**"),
    ("Simplify x^2 * x^2.", "2. x⁴"),
    ("Which x satisfy x + 2 > 5?", "3. x > 3"),
    ("What is the area of a circle with radius 1?", "4. π ≈ 3.14"),
];

#[test]
fn quiz_boxes_with_unhelpful_names_are_matched_by_position() {
    let (doc, report, _) = fill("math-quiz", math_quiz(), &answers(&QUIZ));
    assert!(report.fillable_form && report.is_complete(), "{report:?}");
    assert_eq!(report.fields_filled, 6);
    assert_eq!(value(&doc, "Text1"), "Zoë Muñoz");
    assert_eq!(value(&doc, "Text2"), "January 5, 2027");
    assert_eq!(value(&doc, "Text3"), "x = 4");
    assert_eq!(value(&doc, "Text4"), "x^4");
    assert_eq!(value(&doc, "Text6"), "π ≈ 3.14");
    assert_eq!(look(&doc, "Text3"), "x = 4");
    assert_eq!(look(&doc, "Text1"), "Zo\u{EB} Mu\u{F1}oz");
    // The teacher's score box stays empty and is reported.
    assert_eq!(labels(&report.unfilled_fields), ["Text7"]);
    assert!(!field(&doc, "Text7").has(b"V"));
}

#[test]
fn nested_fields_inherit_type_font_and_flags() {
    let long = "The story is set in a snowy forest. ".repeat(6);
    let list = [
        ("Who is the main character?", "Ásta the fox"),
        ("Describe the setting in your own words.", long.as_str()),
        ("What kind of book is it?", "Fiction"),
        ("Which animals are in it?", "Fox, Bear"),
        (
            "Would you read it again? Why?",
            "Yes, because the ending surprised me and I want to find the clues I missed.",
        ),
    ];
    let (doc, report, text) = fill("multi-page", multi_page_form(), &answers(&list));
    assert_eq!(value(&doc, "q1"), "Ásta the fox");
    assert_eq!(value(&doc, "student_name"), "Zoë Muñoz");
    assert_eq!(value(&doc, "q2"), long.trim());
    assert!(look(&doc, "q2").starts_with("The story is set"));
    assert_eq!(value(&doc, "q3"), "f", "drop-downs store the export value");
    assert_eq!(look(&doc, "q3"), "Fiction");
    let chosen = field(&doc, "q4")
        .get(b"V")
        .and_then(Object::as_array)
        .expect("list");
    assert_eq!(chosen.len(), 2);
    // Too long for its box: kept whole on an answer page instead of being cut off.
    assert_eq!(labels(&report.on_answer_pages), ["Question 5"]);
    assert_eq!(labels(&report.unfilled_fields), ["q5", "Date"]);
    assert_eq!(report.answer_pages_added, 1);
    assert_eq!(doc.get_pages().len(), 4);
    assert!(text.contains("the clues I missed"), "{text}");
    assert!(!report.is_complete());
}

#[test]
fn radios_and_checkboxes_follow_their_printed_labels() {
    let list = [
        ("Which planet is closest to the Sun?", "Mercury"),
        ("Check everything that is alive.", "Tree and Cat"),
        ("Water boils at 100 C at sea level. True or false?", "True"),
        ("Did you work alone?", "Yes"),
    ];
    let (doc, report, _) = fill("choices", choices_form(), &answers(&list));
    assert!(report.is_complete(), "{report:?}");
    assert_eq!(value(&doc, "Group1"), "1");
    let kids = field(&doc, "Group1")
        .get(b"Kids")
        .and_then(Object::as_array)
        .expect("kids");
    let states: Vec<String> = kids
        .iter()
        .map(|k| {
            let kid = doc
                .get_dictionary(k.as_reference().expect("ref"))
                .expect("kid");
            String::from_utf8_lossy(kid.get(b"AS").and_then(Object::as_name).expect("AS")).into()
        })
        .collect();
    assert_eq!(states, ["Off", "1", "Off"]);
    for (name, state) in [("1", "Yes"), ("2", "Off"), ("3", "Yes"), ("4", "Off")] {
        let name = format!("Check Box{name}");
        assert_eq!(value(&doc, &name), state);
        let shown = field(&doc, &name)
            .get(b"AS")
            .and_then(Object::as_name)
            .expect("AS");
        assert_eq!(shown, state.as_bytes());
    }
    assert_eq!(value(&doc, "q4"), "On");
    // Buttons without a look of their own get one for both states.
    let kid = field(&doc, "q3")
        .get(b"Kids")
        .and_then(Object::as_array)
        .expect("kids")[0]
        .as_reference()
        .expect("ref");
    let looks = doc
        .get_dictionary(kid)
        .and_then(|k| k.get(b"AP"))
        .and_then(Object::as_dict);
    let looks = looks
        .expect("AP")
        .get(b"N")
        .and_then(Object::as_dict)
        .expect("N");
    assert!(looks.has(value(&doc, "q3").as_bytes()) && looks.has(b"Off"));
}

#[test]
fn a_choice_that_is_not_on_the_form_is_not_guessed() {
    let list = [
        ("Which planet is closest to the Sun?", "Pluto"),
        ("Check everything that is alive.", "Tree, Moss"),
    ];
    let (doc, report, text) = fill("choices-wrong", choices_form(), &answers(&list));
    assert!(!field(&doc, "Group1").has(b"V"));
    assert!(!field(&doc, "Check Box1").has(b"V"));
    assert_eq!(
        labels(&report.on_answer_pages),
        ["Question 1", "Question 2"]
    );
    assert!(text.contains("Pluto") && text.contains("Tree, Moss"));
}

const COUNTING: [(&str, &str); 5] = [
    ("How many suns do you see? ______", "4"),
    (
        "Which one is an animal?\nA) rock   B) duck   C) chair",
        "B) duck",
    ),
    ("Write the number after 9.", "10"),
    ("Fill in: 2, 4, ____, 8, ____", "6, 10"),
    ("Draw your family.", "Draw each person with a big smile"),
];

#[test]
fn flat_worksheet_gets_answers_at_its_blanks() {
    let (doc, report, text) = fill("kindergarten", kindergarten(), &answers(&COUNTING));
    assert!(!report.fillable_form);
    // Nothing says which of the two blanks takes 6 and which takes 10.
    // Words do not belong in the box for a drawing.
    assert_eq!(
        labels(&report.on_answer_pages),
        ["Question 4", "Question 5"]
    );
    assert_eq!(report.answers_in_place(), 3);
    assert!(!report.is_complete(), "{report:?}");
    assert!(report.placed.contains(&"Name".to_owned()));
    assert!(report.placed.contains(&"Date".to_owned()));
    assert_eq!(doc.get_pages().len(), 2);
    assert!(text.contains("Zoë Muñoz"), "{text}");
    // The blank for question 1 starts after the printed question on the same line.
    let page = *doc.get_pages().get(&1).expect("page");
    let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();
    let four = content
        .lines()
        .find(|l| l.contains("<34>"))
        .expect("answer 4");
    let at: Vec<f64> = four
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    assert!(
        (350.0..420.0).contains(&at[4]) && (620.0..623.0).contains(&at[5]),
        "{four}"
    );
}

#[test]
fn flat_worksheet_uses_lines_and_space_and_reports_what_has_no_room() {
    let list = [
        ("When did World War II end?", "1945"),
        (
            "Explain why cities grew.",
            "Factories needed workers, so families moved from farms to live near the new jobs.",
        ),
        ("Name one cause of the war.", "Rivalry between nations"),
        ("Who wrote the letter?", "A soldier"),
        ("Define treaty.", "A formal agreement between countries"),
        ("Define alliance.", "A promise to help each other"),
        ("A question that is not on the sheet", "Lost?"),
    ];
    let (doc, report, text) = fill("history", history_sheet(), &answers(&list));
    assert_eq!(
        report.placed,
        [
            "Name",
            "Question 1",
            "Question 2",
            "Question 3",
            "Question 4",
            "Question 6"
        ]
    );
    // Question 5 has the next question right below it. Nothing may be squeezed in.
    assert_eq!(labels(&report.on_answer_pages), ["Question 5", "Answer 7"]);
    assert_eq!(doc.get_pages().len(), 2);
    assert!(text.contains("Answer pages") && text.contains("Lost?"));
    assert!(
        report
            .summary()
            .contains("Question 5: The worksheet has no clear blank")
    );
}

#[test]
fn unclear_blanks_and_repeated_questions_go_to_answer_pages() {
    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Count by fives: ____ ____ ____")
        .text(72, 600, 12, "2. Explain.")
        .text(72, 500, 12, "2. Explain.");
    let list = [
        ("Count by fives: ____ ____ ____", "5 and 10"),
        ("Explain.", "Because"),
    ];
    let (_, report, _) = fill("unclear", s, &answers(&list));
    assert_eq!(report.answers_in_place(), 0);
    assert_eq!(labels(&report.on_answer_pages), ["Question 1", "Answer 2"]);
}

#[test]
fn rotated_and_pictured_pages_only_get_answer_pages() {
    let mut pictured = kindergarten();
    pictured.draw("q 612 0 0 792 0 0 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \u{7f} EI Q");
    let (_, report, _) = fill("pictured", pictured, &answers(&COUNTING));
    assert_eq!(labels(&report.on_answer_pages).len(), 5, "{report:?}");

    let mut rotated = kindergarten();
    rotated.finish();
    let page = rotated.pages[0];
    let node = rotated.doc.get_dictionary_mut(page).expect("page");
    node.set("Rotate", 90);
    let dir = Folder::new();
    let (src, dst) = (dir.0.join("a.pdf"), dir.0.join("b.pdf"));
    rotated.doc.save(&src).expect("save");
    let report = fill_pdf_form(&src, &dst, &answers(&COUNTING)).expect("fill");
    assert_eq!(report.answers_in_place(), 0);
    assert_eq!(report.on_answer_pages.len(), 5);
}

#[test]
fn accents_are_drawn_and_japanese_is_reported_by_name() {
    let list = [
        ("Solve 2x + 3 = 11.", "Łódź, Gdańsk und Köln"),
        ("Simplify x^2 * x^2.", "東京です"),
        ("Which x satisfy x + 2 > 5?", "x ≥ 3"),
        ("What is the area of a circle with radius 1?", ""),
    ];
    let (doc, report, text) = fill("accents", math_quiz(), &answers(&list));
    assert_eq!(value(&doc, "Text3"), "Łódź, Gdańsk und Köln");
    assert!(!field(&doc, "Text4").has(b"V"));
    assert_eq!(labels(&report.not_placed), ["Question 4", "Question 2"]);
    assert!(report.not_placed[1].reason.contains('東'));
    assert!(report.summary().contains("NOT in the PDF"));
    assert!(!text.contains("Question 2"));
    assert!(labels(&report.unfilled_fields).contains(&"Text4"));
}

#[test]
fn nothing_is_written_when_no_answer_can_be_drawn() {
    let dir = Folder::new();
    let src = dir.0.join("a.pdf");
    kindergarten().save(&src);
    let only_japanese = PdfAnswers {
        answers: answers(&[("How many suns do you see?", "四つ")]).answers,
        ..PdfAnswers::default()
    };
    let out = dir.0.join("out");
    let err = fill_job_worksheet(&[src], &out, "job", &only_japanese, false).expect_err("nothing");
    assert!(err.to_string().contains("cannot draw"), "{err}");
    assert!(!out.exists());
}

#[test]
fn filled_in_and_read_only_boxes_are_left_alone() {
    let mut s = math_quiz();
    for (id, key, value) in [
        (s.fields[2].clone(), "V", Object::string_literal("mine")),
        (s.fields[3].clone(), "Ff", 1.into()),
    ] {
        let id = id.as_reference().expect("ref");
        s.doc.get_dictionary_mut(id).expect("field").set(key, value);
    }
    let (doc, report, _) = fill("prefilled", s, &answers(&QUIZ));
    assert_eq!(value(&doc, "Text3"), "mine");
    assert!(!field(&doc, "Text4").has(b"V"));
    assert_eq!(
        labels(&report.on_answer_pages),
        ["Question 1", "Question 2"]
    );
}

#[test]
fn a_box_nobody_can_see_never_takes_an_answer() {
    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Name a mammal.");
    s.field(
        [90, 670, 200, 690],
        "q1",
        dictionary! { "FT" => "Tx", "F" => 2 },
    );
    let (doc, report, text) = fill("hidden", s, &answers(&[("Name a mammal.", "Whale")]));
    assert!(!report.fillable_form);
    assert!(!field(&doc, "q1").has(b"V"));
    assert!(text.contains("Whale"));
}

#[test]
fn split_answers_fill_one_box_each_or_none() {
    let build = || {
        let mut s = Sheet::new();
        s.page().text(72, 700, 12, "1. Find both roots.");
        s.text_field([90, 670, 150, 690], "q1.a");
        s.text_field([170, 670, 230, 690], "q1.b");
        s
    };
    let (doc, report, _) = fill(
        "parts",
        build(),
        &answers(&[("Find both roots.", "a) 2; b) -3")]),
    );
    assert!(report.is_complete());
    assert_eq!(
        (value(&doc, "q1.a"), value(&doc, "q1.b")),
        ("2".into(), "-3".into())
    );
    let (doc, report, _) = fill(
        "parts-no",
        build(),
        &answers(&[("Find both roots.", "only 2")]),
    );
    assert!(!field(&doc, "q1.a").has(b"V"));
    assert_eq!(labels(&report.on_answer_pages), ["Question 1"]);
}

fn refusal(bytes: &[u8]) -> String {
    let dir = Folder::new();
    let (src, dst) = (dir.0.join("a.pdf"), dir.0.join("b.pdf"));
    fs::write(&src, bytes).expect("write");
    let err = fill_pdf_form(&src, &dst, &answers(&QUIZ)).expect_err("must refuse");
    assert!(!dst.exists(), "a refused file must not leave output");
    err.to_string()
}

fn bytes_of(doc: &mut Document) -> Vec<u8> {
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("save");
    bytes
}

#[test]
fn signed_files_are_refused_but_empty_signature_lines_are_not() {
    let mut s = math_quiz();
    let sig = s.field([72, 40, 200, 70], "Parent", dictionary! { "FT" => "Sig" });
    let (_, report, _) = fill("unsigned", s, &answers(&QUIZ));
    assert!(labels(&report.unfilled_fields).contains(&"Parent"));
    let _ = sig;

    let mut s = math_quiz();
    s.field(
        [72, 40, 200, 70],
        "Parent",
        dictionary! { "FT" => "Sig", "V" => dictionary! { "Type" => "Sig" } },
    );
    assert!(refusal(&bytes_of(s.finish())).contains("break the signature"));

    let mut s = math_quiz();
    let doc = s.finish();
    let perms = dictionary! { "DocMDP" => dictionary! { "Type" => "Sig" } };
    doc.catalog_mut().expect("catalog").set("Perms", perms);
    assert!(refusal(&bytes_of(doc)).contains("break the signature"));
}

#[test]
fn locked_xfa_damaged_and_oversized_files_are_refused_in_plain_words() {
    let mut s = math_quiz();
    s.acro.set("XFA", Object::string_literal("<xdp/>"));
    assert!(refusal(&bytes_of(s.finish())).contains("XFA"));

    for user_password in ["", "secret"] {
        let mut s = math_quiz();
        let doc = s.finish();
        doc.trailer
            .set("ID", vec![Object::string_literal("0123456789abcdef"); 2]);
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: doc,
            owner_password: "owner",
            user_password,
            key_length: 128,
            permissions: Permissions::PRINTABLE,
        })
        .expect("state");
        doc.encrypt(&state).expect("encrypt");
        let message = refusal(&bytes_of(doc));
        assert!(message.contains("locked"), "{user_password:?}: {message}");
    }

    let whole = bytes_of(math_quiz().finish());
    assert!(refusal(&whole[..whole.len() / 2]).contains("damaged"));
    assert!(refusal(b"not a pdf at all").contains("damaged"));
    assert!(refusal(b"").contains("damaged"));

    let mut padded = whole;
    padded.resize(25 * 1024 * 1024, b' ');
    assert!(refusal(&padded).contains("too large"));

    let mut many = Sheet::new();
    for _ in 0..=homeworky_docs::pdf_form::MAX_FILL_PAGES {
        many.page();
    }
    assert!(refusal(&bytes_of(many.finish())).contains("more than 200 pages"));
}

#[test]
fn looping_fields_and_odd_page_content_do_not_hang_or_panic() {
    let mut s = math_quiz();
    let id = s.fields[0].as_reference().expect("ref");
    s.doc
        .get_dictionary_mut(id)
        .expect("field")
        .set("Kids", vec![id.into()]);
    s.draw("Q Q Q q q 1 0 0 1 0 0 cm BT /Nope 1 Tf (x) Tj ET /Nope Do 1 2 re [ (");
    let _ = fill("odd", s, &answers(&QUIZ));
}

#[test]
fn leftover_graphics_state_does_not_move_the_answers() {
    let mut s = Sheet::new();
    s.page()
        .draw("Q q 0.5 0 0 0.5 300 0 cm")
        .text(0, 1400, 24, "1. Name a mammal. ________");
    let (doc, report, _) = fill(
        "state",
        s,
        &answers(&[("Name a mammal. ________", "Whale")]),
    );
    assert!(report.is_complete(), "{report:?}");
    let page = *doc.get_pages().get(&1).expect("page");
    let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();
    assert_eq!(content.matches('q').count(), content.matches('Q').count());
    let ink = content
        .lines()
        .find(|l| l.contains("<5768616C65>"))
        .expect("ink");
    assert!(ink.contains(" 701.00 Tm"), "{ink}");
}

#[test]
fn the_original_can_never_be_the_target() {
    let dir = Folder::new();
    let src = dir.0.join("a.pdf");
    math_quiz().save(&src);
    let before = fs::read(&src).expect("read");
    assert!(fill_pdf_form(&src, &src, &answers(&QUIZ)).is_err());
    assert_eq!(fs::read(&src).expect("read"), before);
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_job_fills_the_worksheet_and_not_the_instructions() {
    let dir = Folder::new();
    let (notes, quiz) = (dir.0.join("a-notes.pdf"), dir.0.join("b-quiz.pdf"));
    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "Read chapter 4 first.");
    s.save(&notes);
    math_quiz().save(&quiz);
    let raw = r#"{"name": "Ana", "answers": [
        {"task_id": "T1", "prompt": "Solve 2x + 3 = 11.", "proposed_answer": "x = 4"},
        {"task_id": "T2", "prompt": "Simplify x^2 * x^2.", "proposed_answer": "x^4"}]}"#;
    let parsed = PdfAnswers::from_answers_json(raw).expect("json");
    let out = dir.0.join("out");
    let prompt_only = fill_job_worksheet(std::slice::from_ref(&notes), &out, "job", &parsed, true);
    assert!(prompt_only.expect("no error").is_none() && !out.exists());
    let filled = fill_job_worksheet(&[notes, quiz], &out, "job", &parsed, true)
        .expect("fill")
        .expect("worksheet");
    assert_eq!(names_in(&out), ["job-filled-notes.txt", "job-filled.pdf"]);
    assert_eq!(
        value(&Document::load(&filled.path).expect("load"), "Text1"),
        "Ana"
    );
    assert!(PdfAnswers::from_answers_json("{").is_err());
}

const ONE: &[(&str, &str)] = &[("Name a mammal.", "Whale")];

/// A sheet with one box, and the answers that fill it or go to an answer page.
fn one_box() -> Sheet {
    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Name a mammal.");
    s.text_field([90, 670, 300, 690], "Text1");
    s
}

fn export(dir: &Folder, list: &[(&str, &str)]) -> homeworky_docs::pdf_form::FilledWorksheet {
    let src = dir.0.join("quiz.pdf");
    one_box().save(&src);
    fill_job_worksheet(&[src], &dir.0.join("out"), "job", &answers(list), false)
        .expect("fill")
        .expect("worksheet")
}

#[test]
fn an_export_that_someone_changed_is_never_overwritten() {
    let dir = Folder::new();
    let out = dir.0.join("out");
    let first = export(&dir, ONE);
    assert_eq!(first.path, out.join("job-filled.pdf"));
    // Nobody changed it, so the next export takes its place.
    assert_eq!(export(&dir, ONE).path, first.path);
    assert_eq!(names_in(&out), ["job-filled-notes.txt", "job-filled.pdf"]);

    let mut mine = fs::read(&first.path).expect("read");
    mine.extend(b"\n% my own edit\n");
    fs::write(&first.path, &mine).expect("write");
    let second = export(&dir, ONE);
    assert_eq!(second.path, out.join("job-filled-2.pdf"));
    assert_eq!(fs::read(&first.path).expect("read"), mine);
    let notes = fs::read_to_string(&second.notes_path).expect("notes");
    assert!(notes.contains("left alone: job-filled.pdf"), "{notes}");

    // Changed notes count too.
    fs::write(&second.notes_path, "my notes").expect("write");
    assert_eq!(export(&dir, ONE).path, out.join("job-filled-3.pdf"));
    assert_eq!(
        fs::read_to_string(&second.notes_path).expect("read"),
        "my notes"
    );
}

#[test]
fn two_kinds_of_export_do_not_sit_side_by_side() {
    let dir = Folder::new();
    let out = dir.0.join("out");
    let first = fs::read(export(&dir, ONE).path).expect("read");
    let second = export(
        &dir,
        &[("Name a mammal.", "Whale"), ("Not on the sheet", "Lost")],
    );
    assert_eq!(second.path, out.join("job-with-answer-pages.pdf"));
    assert_eq!(
        names_in(&out),
        [
            "job-filled-notes.txt",
            "job-older-copy.pdf",
            "job-with-answer-pages.pdf"
        ]
    );
    assert_eq!(
        fs::read(out.join("job-older-copy.pdf")).expect("read"),
        first
    );
}

#[test]
fn a_drop_down_that_was_already_chosen_is_left_alone() {
    let build = |chosen: &str| {
        let mut s = Sheet::new();
        s.page().text(72, 700, 12, "1. Pick a number.");
        let options = ["Choose one", "1", "2"]
            .map(Object::string_literal)
            .to_vec();
        s.field(
            [90, 670, 200, 690],
            "Text1",
            dictionary! {
                "FT" => "Ch", "Ff" => 1 << 17, "Opt" => options,
                "V" => Object::string_literal(chosen),
            },
        );
        s
    };
    let two = answers(&[("Pick a number.", "2")]);
    let (doc, report, _) = fill("chosen", build("1"), &two);
    assert_eq!(value(&doc, "Text1"), "1");
    assert_eq!(labels(&report.on_answer_pages), ["Question 1"]);
    let (doc, report, _) = fill("not-chosen", build("Choose one"), &two);
    assert_eq!(value(&doc, "Text1"), "2");
    assert!(report.is_complete());
}

#[test]
fn many_heavy_pages_end_in_a_clear_refusal() {
    let mut s = Sheet::new();
    let heavy = "0 0 m 9 9 l S ".repeat(20_000);
    for _ in 0..40 {
        s.page().draw(&heavy);
    }
    let doc = s.finish();
    doc.compress();
    let bytes = bytes_of(doc);
    assert!(refusal(&bytes).contains("too complicated"));
}

#[test]
fn a_long_name_shared_by_many_boxes_stays_small() {
    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Name a mammal.");
    let parent = s.doc.new_object_id();
    let long = || Object::string_literal("A".repeat(300_000));
    let kids: Vec<Object> = (0..300)
        .map(|i| {
            let name = Object::string_literal(format!("a{i}"));
            s.widget(
                [90, 670, 200, 690],
                dictionary! { "T" => name, "Parent" => parent },
            )
            .into()
        })
        .collect();
    s.doc.objects.insert(
        parent,
        dictionary! { "T" => long(), "TU" => long(), "V" => long(), "FT" => "Tx", "Kids" => kids }
            .into(),
    );
    s.fields.push(parent.into());
    let dir = Folder::new();
    let src = dir.0.join("a.pdf");
    s.save(&src);
    let found = extract_pdf(&src).expect("extract").form_fields;
    assert_eq!(found.len(), 300);
    let size: usize = found
        .iter()
        .map(|f| f.name.len() + f.current_value.len() + f.label.as_ref().map_or(0, String::len))
        .sum();
    assert!(size < 8_000_000, "{size}");
}

#[test]
fn nested_field_names_are_listed_on_intake() {
    let dir = Folder::new();
    let src = dir.0.join("a.pdf");
    multi_page_form().save(&src);
    let found = extract_pdf(&src).expect("extract").form_fields;
    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "q3",
            "q4",
            "q5",
            "log.page1.student_name",
            "log.page1.q1",
            "log.q2"
        ]
    );
    assert_eq!(found[0].label.as_deref(), Some("Kind of book"));
}

#[test]
fn a_sheet_without_answers_is_never_called_filled() {
    for list in [&[][..], &[("Name a mammal.", "")][..]] {
        let dir = Folder::new();
        let mut s = one_box();
        s.text(72, 740, 12, "Name:");
        s.text_field([110, 734, 290, 754], "Name");
        let src = dir.0.join("blank.pdf");
        s.save(&src);
        let out = dir.0.join("out");
        let saved = fill_job_worksheet(&[src], &out, "job", &answers(list), false)
            .expect("name is written")
            .expect("saved");
        assert_eq!(
            names_in(&out),
            ["job-filled-notes.txt", "job-partly-filled.pdf"]
        );
        assert!(!saved.report.is_complete());
        let notes = std::fs::read_to_string(&saved.notes_path).expect("notes");
        assert!(
            notes.contains("No answers were written on the worksheet"),
            "{notes}"
        );
        let reason = if list.is_empty() {
            "No questions were found for this worksheet"
        } else {
            "Question 1: The draft has no answer for it."
        };
        assert!(notes.contains(reason), "{notes}");
    }
}

#[test]
fn an_answer_gets_its_line_breaks_back_from_the_draft() {
    let dir = Folder::new();
    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Why do leaves change color?")
        .text(72, 500, 12, "2. What does this mean?");
    let many = || dictionary! { "FT" => "Tx", "Ff" => 1 << 12 };
    s.field([72, 560, 500, 690], "Text1", many());
    s.field([72, 360, 500, 490], "Text2", many());
    let src = dir.0.join("blank.pdf");
    s.save(&src);
    let out = dir.0.join("out");
    std::fs::create_dir_all(&out).expect("mkdir");
    let list = [
        (
            "Why do leaves change color?",
            "1. Green fades. | Yellow shows.",
        ),
        ("What does this mean?", "2. P(A | B) is a chance."),
    ];
    let draft = "# Work\n\n1. Green fades.\n   Yellow shows.\n2. P(A | B) is a chance.\n";
    std::fs::write(out.join("filled-draft.md"), draft).expect("draft");
    let saved = fill_job_worksheet(&[src], &out, "job", &answers(&list), false)
        .expect("fill")
        .expect("saved");
    assert!(saved.report.is_complete(), "{:?}", saved.report);
    let doc = Document::load(&saved.path).expect("load");
    assert_eq!(
        value(&doc, "Text1").replace('\r', "\n"),
        "Green fades.\nYellow shows."
    );
    assert_eq!(value(&doc, "Text2"), "P(A | B) is a chance.");
}

#[test]
fn an_answer_that_was_cut_short_is_not_written() {
    let long = format!("{}...", "word ".repeat(119).trim_end());
    let dir = Folder::new();
    let src = dir.0.join("blank.pdf");
    one_box().save(&src);
    let list = answers(&[("Name a mammal.", &long)]);
    let err = fill_job_worksheet(&[src], &dir.0.join("out"), "job", &list, false)
        .expect_err("nothing to write");
    assert!(err.to_string().contains("cut short"), "{err}");
}

/// Fills `sheet`, which must neither hang nor use up memory, and returns the report if any.
fn hostile(mut sheet: Sheet) -> Option<PdfFillReport> {
    let dir = Folder::new();
    let src = dir.0.join("a.pdf");
    sheet.save(&src);
    let start = std::time::Instant::now();
    let list = answers(&[("Name a mammal.", "4")]);
    let report = fill_pdf_form(&src, &dir.0.join("b.pdf"), &list).ok();
    let took = start.elapsed();
    assert!(took.as_secs() < 25, "{took:?}");
    report
}

#[test]
fn huge_character_ranges_in_a_font_do_not_hang() {
    let mut s = one_box();
    let mut widths: Vec<Object> = Vec::new();
    for _ in 0..20_000 {
        widths.extend([0.into(), 65_535.into(), 500.into()]);
    }
    let cid = s.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "X", "W" => widths,
    });
    let font = s.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "X",
        "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()],
    });
    let form = s.doc.add_object(lopdf::Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "W1" => font } },
        },
        b"BT /W1 12 Tf 72 300 Td <00410042> Tj ET".to_vec(),
    ));
    s.drawings.set("Wide", form);
    s.draw("/Wide Do");
    if let Some(report) = hostile(s) {
        assert_eq!(report.answers_in_place(), 0, "{report:?}");
    }
}

#[test]
fn a_drawing_that_contains_itself_many_times_does_not_hang() {
    let mut s = one_box();
    let id = s.doc.new_object_id();
    let mut form = lopdf::Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Loop" => id } },
        },
        "/Loop Do ".repeat(40_000).into_bytes(),
    );
    form.compress().expect("compress");
    s.doc.objects.insert(id, form.into());
    s.drawings.set("Loop", id);
    s.draw("/Loop Do");
    if let Some(report) = hostile(s) {
        assert_eq!(report.answers_in_place(), 0, "{report:?}");
    }
}

#[test]
fn formulas_are_written_as_a_person_would_or_not_at_all() {
    for (answer, written) in [
        ("$x = \\frac{1}{2}$", Some("x = 1/2")),
        ("$\\log_2 8$", Some("log_2 8")),
        ("It is $5.", Some("It is $5.")),
        ("$\\underbrace{a+b}_{c}$", None),
    ] {
        let list = [("Name a mammal.", answer), ("Name a bird.", "Owl")];
        let mut s = one_box();
        s.text(72, 600, 12, "2. Name a bird.");
        s.text_field([90, 570, 300, 590], "Text2");
        let (doc, report, _) = fill("math", s, &answers(&list));
        assert_eq!(value(&doc, "Text2"), "Owl");
        if let Some(text) = written {
            assert_eq!(value(&doc, "Text1"), text);
        } else {
            assert!(
                report.not_placed[0].reason.contains("formula"),
                "{report:?}"
            );
        }
    }
}
