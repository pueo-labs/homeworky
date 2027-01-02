//! No answer may ever land in a box that is not its own.
//!
//! Each case is a worksheet layout with the one right place for every answer. Anything written
//! elsewhere on the original pages counts as wrong, and the number of wrong ones must be zero.

mod pdf_fixtures;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky_docs::pdf_form::{PdfAnswer, PdfAnswers, PdfFillReport, fill_pdf_form};
use lopdf::{Dictionary, Document, Object, ObjectId, decode_text_string, dictionary};
use pdf_fixtures::{Sheet, choices_form, history_sheet, kindergarten, math_quiz, multi_page_form};

static SEQ: AtomicU64 = AtomicU64::new(1);
const NAME: &str = "Zora Quill";
const DATE: &str = "May 9, 2027";

type Area = [i32; 4];

/// One worksheet with its answers and where each may go.
struct Case {
    name: &'static str,
    sheet: Sheet,
    list: Vec<(&'static str, &'static str)>,
    /// Places for answer 0, 1 and so on. An empty list means that only an answer page is right.
    right: Vec<Vec<Area>>,
    name_at: Vec<Area>,
    date_at: Vec<Area>,
    /// Answers that are clear enough that they have to be on the sheet.
    clear: usize,
}

fn case(
    name: &'static str,
    sheet: Sheet,
    list: &[(&'static str, &'static str, &[Area])],
    clear: usize,
) -> Case {
    Case {
        name,
        sheet,
        list: list.iter().map(|(p, a, _)| (*p, *a)).collect(),
        right: list.iter().map(|(_, _, r)| r.to_vec()).collect(),
        name_at: Vec::new(),
        date_at: Vec::new(),
        clear,
    }
}

impl Case {
    fn name_at(mut self, areas: &[Area]) -> Self {
        self.name_at = areas.to_vec();
        self
    }

    fn date_at(mut self, areas: &[Area]) -> Self {
        self.date_at = areas.to_vec();
        self
    }
}

/// Something found on an original page of the filled copy.
#[derive(Debug, PartialEq)]
struct Mark {
    /// Empty for a pressed button or a circle.
    text: String,
    x: f64,
    y: f64,
}

fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn area_of(dict: &Dictionary) -> Option<[f64; 4]> {
    let sides: Vec<f64> = dict
        .get(b"Rect")
        .and_then(Object::as_array)
        .ok()?
        .iter()
        .filter_map(|n| n.as_float_f64().ok())
        .collect();
    sides.try_into().ok()
}

fn field_marks(doc: &Document, marks: &mut Vec<Mark>) {
    let value = |dict: &Dictionary| -> Option<String> {
        let mut node = dict.clone();
        loop {
            match node.get(b"V") {
                Ok(Object::Name(_)) => return None,
                Ok(Object::Array(items)) => {
                    let texts: Vec<String> = items
                        .iter()
                        .filter_map(|i| decode_text_string(i).ok())
                        .collect();
                    return Some(texts.join(", "));
                }
                Ok(text) => {
                    let stored = decode_text_string(text).ok()?;
                    // A drop-down may store something else than it shows.
                    let options = node.get(b"Opt").and_then(Object::as_array).ok();
                    return options
                        .into_iter()
                        .flatten()
                        .filter_map(|o| o.as_array().ok())
                        .find(|pair| decode_text_string(&pair[0]).is_ok_and(|s| s == stored))
                        .and_then(|pair| decode_text_string(&pair[1]).ok())
                        .or(Some(stored));
                }
                Err(_) => {}
            }
            let parent = node.get(b"Parent").and_then(Object::as_reference).ok()?;
            node = doc.get_dictionary(parent).ok()?.clone();
        }
    };
    for dict in doc.objects.values().filter_map(|o| o.as_dict().ok()) {
        let Some([x0, y0, x1, y1]) = area_of(dict) else {
            continue;
        };
        let (x, y) = (f64::midpoint(x0, x1), f64::midpoint(y0, y1));
        let pressed = dict
            .get(b"AS")
            .and_then(Object::as_name)
            .is_ok_and(|s| s != b"Off");
        if pressed {
            marks.push(Mark {
                text: String::new(),
                x,
                y,
            });
        } else if let Some(text) = value(dict).filter(|t| !t.is_empty()) {
            marks.push(Mark { text, x, y });
        }
    }
}

fn ink_marks(doc: &Document, page: ObjectId, marks: &mut Vec<Mark>) {
    let content = doc.get_page_content(page);
    for line in String::from_utf8_lossy(&content).lines() {
        let numbers: Vec<f64> = line
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect();
        if line.starts_with("BT 1 0 0 1 ") && line.contains("/Hw") {
            let text = line
                .split('<')
                .skip(1)
                .filter_map(|p| p.split_once('>'))
                .flat_map(|(hex, _)| hex.as_bytes().chunks(2))
                .filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
                .map(char::from)
                .collect();
            marks.push(Mark {
                text,
                x: numbers[4] + 2.0,
                y: numbers[5] + 3.0,
            });
        } else if line.contains(" RG 1.3 w ") {
            marks.push(Mark {
                text: String::new(),
                x: numbers[4] - 8.0,
                y: numbers[5],
            });
        }
    }
}

fn folder() -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("homeworky-place-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// Everything written or pressed on the first `pages` pages.
fn marks_on(doc: &Document, pages: usize) -> Vec<Mark> {
    let mut marks = Vec::new();
    field_marks(doc, &mut marks);
    for page in doc.get_pages().into_values().take(pages) {
        ink_marks(doc, page, &mut marks);
    }
    marks
}

/// Fills one case. Returns the report, a description of each wrong mark, and the filled file.
fn run(case: &mut Case) -> (PdfFillReport, Vec<String>, Document) {
    let dir = folder();
    let (src, dst) = (dir.join("blank.pdf"), dir.join("filled.pdf"));
    case.sheet.save(&src);
    let pages = case.sheet.pages.len();
    let answers = PdfAnswers {
        name: Some(NAME.into()),
        date: Some(DATE.into()),
        answers: case
            .list
            .iter()
            .enumerate()
            .map(|(i, (prompt, answer))| PdfAnswer {
                id: format!("T{}", i + 1),
                prompt: (*prompt).into(),
                answer: (*answer).into(),
            })
            .collect(),
    };
    let report = fill_pdf_form(&src, &dst, &answers).expect(case.name);
    if let Some(keep) = std::env::var_os("HOMEWORKY_KEEP_PDFS").map(PathBuf::from) {
        std::fs::create_dir_all(&keep).expect("keep");
        let name = case.name.replace(' ', "-");
        std::fs::copy(&dst, keep.join(format!("place-{name}-filled.pdf"))).expect("copy");
    }
    let doc = Document::load(&dst).expect("load");
    // What was there before is not ours, but it has to stay.
    let before = marks_on(&Document::load(&src).expect("blank"), pages);
    let mut marks = marks_on(&doc, pages);
    for old in before {
        let at = marks.iter().position(|m| *m == old);
        marks.remove(at.expect("an earlier mark is gone"));
    }
    let within = |areas: &[Area], m: &Mark| {
        areas.iter().any(|a| {
            let [x0, y0, x1, y1] = a.map(f64::from);
            (x0 - 2.0..x1 + 2.0).contains(&m.x) && (y0 - 2.0..y1 + 2.0).contains(&m.y)
        })
    };
    let wrong = marks
        .iter()
        .filter(|m| {
            let text = compact(&m.text);
            let answer = case
                .list
                .iter()
                .zip(&case.right)
                .any(|((_, answer), areas)| {
                    (text.is_empty() || compact(answer).contains(&text)) && within(areas, m)
                });
            let header = (m.text == NAME && within(&case.name_at, m))
                || (m.text == DATE && within(&case.date_at, m));
            !answer && !header
        })
        .map(|m| format!("{}: {m:?}", case.name))
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    (report, wrong, doc)
}

/// A page with questions 1, 2, 3 and a box under each, named as given.
fn three(names: [&str; 3]) -> Sheet {
    let mut s = Sheet::new();
    s.page();
    let questions = [
        "1. What is two plus two?",
        "2. What is the capital of France?",
        "3. What color is grass?",
    ];
    for (i, (question, name)) in (0..).zip(questions.into_iter().zip(names)) {
        let y = 700 - i * 80;
        s.text(72, y, 12, question);
        s.text_field([90, y - 32, 300, y - 10], name);
    }
    s
}

const THREE: [(&str, &str, &[Area]); 3] = [
    ("What is two plus two?", "four", &[[90, 668, 300, 690]]),
    (
        "What is the capital of France?",
        "Paris",
        &[[90, 588, 300, 610]],
    ),
    ("What color is grass?", "green", &[[90, 508, 300, 530]]),
];

/// Radio buttons in one row. `gap` is the distance between buttons and `label_dx` where each
/// label starts, from its button.
fn radios(s: &mut Sheet, at: (i32, i32), gap: i32, labels: &[&str], label_dx: i32) {
    let group = s.doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for (i, label) in (0..).zip(labels) {
        let x = at.0 + i * gap;
        let look = s.button_look(&format!("Choice{}", i + 1));
        kids.push(
            s.widget(
                [x, at.1, x + 12, at.1 + 12],
                dictionary! { "Parent" => group, "AP" => look, "AS" => "Off" },
            )
            .into(),
        );
        s.text(x + label_dx, at.1 + 2, 12, label);
    }
    s.doc.objects.insert(
        group,
        dictionary! {
            "FT" => "Btn", "Ff" => 1 << 15, "T" => Object::string_literal(format!("Group{}", at.1)),
            "Kids" => kids,
        }
        .into(),
    );
    s.fields.push(group.into());
}

fn checkboxes(s: &mut Sheet, at: (i32, i32), labels: &[&str], label_dx: i32) {
    for (i, label) in (0..).zip(labels) {
        let y = at.1 - i * 20;
        let look = s.button_look("Yes");
        s.field(
            [at.0, y, at.0 + 12, y + 12],
            &format!("Box{}{i}", at.1),
            dictionary! { "FT" => "Btn", "AP" => look, "AS" => "Off" },
        );
        s.text(at.0 + label_dx, y + 2, 12, label);
    }
}

#[allow(clippy::too_many_lines)]
fn form_cases() -> Vec<Case> {
    let mut cases = vec![
        case("plain names", three(["Text1", "Text2", "Text3"]), &THREE, 3),
        case(
            "matching names",
            three(["q1", "Answer2", "question_three"]),
            &THREE,
            3,
        ),
        case(
            "shifted names",
            three(["Answer2", "Answer3", "Answer1"]),
            &THREE,
            0,
        ),
        case("swapped names", three(["T2", "T1", "T3"]), &THREE, 1),
        case(
            "one shared name",
            three(["Text1", "Text1", "Text3"]),
            &THREE,
            1,
        ),
        case(
            "teacher boxes by name",
            three(["Text1", "Teacher.Note", "q3_points"]),
            &THREE,
            1,
        ),
    ];

    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Is ice cold?");
    radios(&mut s, (110, 670), 60, &["Yes", "No", "Unsure"], -36);
    s.text(72, 600, 12, "2. Is fire cold?");
    radios(&mut s, (80, 570), 80, &["Yes", "No", "Unsure"], 18);
    cases.push(case(
        "labels left then right",
        s,
        &[
            ("Is ice cold?", "No", &[[170, 670, 182, 682]]),
            ("Is fire cold?", "Unsure", &[[240, 570, 252, 582]]),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Is ice cold?");
    radios(&mut s, (110, 670), 60, &["Yes", "No", "Unsure"], -36);
    s.text(250, 672, 12, "Tick one");
    cases.push(case(
        "labels on both sides",
        s,
        &[("Is ice cold?", "No", &[[170, 670, 182, 682]])],
        0,
    ));

    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. Check the animals.");
    checkboxes(&mut s, (140, 670), &["Cat", "Rock", "Dog"], -40);
    s.text(330, 700, 12, "2. Check the plants.");
    checkboxes(&mut s, (350, 670), &["Oak", "Iron", "Rose"], 18);
    cases.push(case(
        "check lists in two columns",
        s,
        &[
            (
                "Check the animals.",
                "Cat and Dog",
                &[[140, 670, 152, 682], [140, 630, 152, 642]],
            ),
            (
                "Check the plants.",
                "Oak, Rose",
                &[[350, 670, 362, 682], [350, 630, 362, 642]],
            ),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. When did the war start?")
        .text(400, 672, 12, "Points:");
    s.text_field([90, 668, 300, 690], "Text1");
    s.text_field([450, 668, 500, 690], "Text2");
    s.text(72, 600, 12, "2. What is ice?");
    s.text_field([90, 568, 300, 590], "Text3");
    s.text(72, 545, 12, "Comments from your teacher");
    s.text_field([90, 515, 300, 540], "Text4");
    cases.push(case(
        "points and comments",
        s,
        &[
            (
                "When did the war start?",
                "June 28, 1914",
                &[[90, 668, 300, 690]],
            ),
            (
                "What is ice?",
                "Frozen water, a solid",
                &[[90, 568, 300, 590]],
            ),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Solve both. x =")
        .text(260, 700, 12, "y =");
    s.text_field([285, 694, 340, 714], "Text1");
    s.text_field([180, 694, 240, 714], "Text2");
    s.text(72, 620, 12, "2. Round 999.6 to a whole number.");
    s.text_field([90, 590, 140, 610], "Text3");
    s.text_field([160, 590, 210, 610], "Text4");
    cases.push(case(
        "labeled and unlabeled pairs",
        s,
        &[
            (
                "Solve both. x = ____ y = ____",
                "x = 31, y = 52",
                &[[180, 694, 240, 714], [285, 694, 340, 714]],
            ),
            ("Round 999.6 to a whole number.", "1,000", &[]),
        ],
        1,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Name three colors.")
        .text(72, 620, 12, "2a. Name a metal.")
        .text(72, 540, 12, "2b. Name a gas.");
    s.text_field([90, 670, 200, 690], "Text1");
    s.text_field([90, 590, 200, 610], "Text2");
    s.text_field([90, 510, 200, 530], "Text3");
    cases.push(case(
        "numbers with letters",
        s,
        &[
            (
                "Name three colors.",
                "red, blue, green",
                &[[90, 670, 200, 690]],
            ),
            ("Name a metal.", "iron", &[[90, 590, 200, 610]]),
            ("Name a gas.", "neon", &[[90, 510, 200, 530]]),
        ],
        3,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Name:")
        .text(330, 740, 12, "Date:")
        .text(72, 660, 12, "1. What is ice?")
        .text(72, 560, 12, "Parent or guardian")
        .text(72, 540, 12, "Name:")
        .text(330, 540, 12, "Date:");
    s.text_field([110, 734, 300, 754], "Name");
    s.text_field([365, 734, 480, 754], "Date");
    s.text_field([90, 630, 300, 650], "Text1");
    s.text_field([110, 534, 300, 554], "Name_2");
    s.text_field([365, 534, 480, 554], "Date_2");
    let right: &[Area] = &[[90, 630, 300, 650]];
    cases.push(
        case(
            "parent name below",
            s,
            &[("What is ice?", "Frozen water", right)],
            1,
        )
        .name_at(&[[110, 734, 300, 754]])
        .date_at(&[[365, 734, 480, 754]]),
    );

    let mut s = Sheet::new();
    s.page()
        .text(72, 760, 12, "Teacher")
        .text(72, 740, 12, "Name:")
        .text(330, 740, 12, "Due date:")
        .text(72, 660, 12, "1. What is ice?");
    s.text_field([110, 734, 300, 754], "Teacher.Name");
    s.text_field([390, 734, 480, 754], "Date");
    s.text_field([90, 630, 300, 650], "Text1");
    cases.push(case(
        "teacher name and due date",
        s,
        &[("What is ice?", "Frozen water", right)],
        1,
    ));

    let mut s = Sheet::new();
    s.page();
    for (i, (left, right)) in (0..).zip([("1. Two", "3. Four"), ("2. Three", "4. Five")]) {
        let y = 700 - i * 40;
        s.text_field([72, y - 4, 130, y + 14], &format!("Text{}", 2 * i + 1));
        s.text(136, y, 12, left);
        s.text_field([320, y - 4, 378, y + 14], &format!("Text{}", 2 * i + 2));
        s.text(384, y, 12, right);
    }
    cases.push(case(
        "boxes before the number in two columns",
        s,
        &[
            ("Two", "deux", &[[72, 696, 130, 714]]),
            ("Three", "trois", &[[72, 656, 130, 674]]),
            ("Four", "quatre", &[[320, 696, 378, 714]]),
            ("Five", "cinq", &[[320, 656, 378, 674]]),
        ],
        4,
    ));

    let mut s = Sheet::new();
    s.page();
    for (i, question) in (0..).zip(["1. First letter?", "2. Last letter?", "3. Middle letter?"]) {
        let y = 660 - i * 60;
        // Every box stands over its question.
        s.text_field([72, y + 16, 200, y + 34], &format!("Text{}", i + 1));
        s.text(72, y, 12, question);
    }
    cases.push(case(
        "boxes above their questions",
        s,
        &[
            ("First letter?", "alpha", &[[72, 676, 200, 694]]),
            ("Last letter?", "omega", &[[72, 616, 200, 634]]),
            ("Middle letter?", "mu", &[[72, 556, 200, 574]]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page();
    for (i, label) in (0..).zip(["Name", "Date", "Homeroom"]) {
        let y = 720 - i * 40;
        // Labels under their boxes, as on many official forms.
        s.text_field([72, y, 250, y + 18], &format!("Text{}", i + 1));
        s.text(72, y - 12, 10, label);
    }
    cases.push(
        case("labels under boxes", s, &[("Nothing here", "lost", &[])], 0)
            .name_at(&[[72, 720, 250, 738]])
            .date_at(&[[72, 680, 250, 698]]),
    );

    let mut s = Sheet::new();
    s.page()
        .text(72, 720, 12, "Question")
        .text(300, 720, 12, "Answer")
        .text(480, 720, 12, "Points");
    for (i, question) in (0..).zip(["1. Largest planet?", "2. Red planet?"]) {
        let y = 690 - i * 40;
        s.text(72, y, 12, question);
        s.text_field([300, y - 4, 440, y + 16], &format!("Text{}", 2 * i + 1));
        s.text_field([480, y - 4, 520, y + 16], &format!("Text{}", 2 * i + 2));
    }
    cases.push(case(
        "table with points",
        s,
        &[
            ("Largest planet?", "Jupiter", &[[300, 686, 440, 706]]),
            ("Red planet?", "Mars", &[[300, 646, 440, 666]]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page();
    for (i, (left, right)) in (0..).zip([
        ("1. Capital of Spain?", "3. Capital of Italy?"),
        ("2. Capital of Peru?", "4. Capital of Cuba?"),
    ]) {
        let y = 700 - i * 70;
        s.text(60, y, 12, left);
        s.text_field([60, y - 30, 200, y - 10], &format!("Text{}", 2 * i + 1));
        s.text(330, y, 12, right);
        s.text_field([330, y - 30, 470, y - 10], &format!("Text{}", 2 * i + 2));
    }
    cases.push(case(
        "two columns with boxes below",
        s,
        &[
            ("Capital of Spain?", "Madrid", &[[60, 670, 200, 690]]),
            ("Capital of Peru?", "Lima", &[[60, 600, 200, 620]]),
            ("Capital of Italy?", "Rome", &[[330, 670, 470, 690]]),
            ("Capital of Cuba?", "Havana", &[[330, 600, 470, 620]]),
        ],
        4,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. How many sides has a triangle?");
    for (name, y, value) in [("Text1", 670, None), ("Text2", 590, Some("2"))] {
        let options = ["1", "2", "3"].map(Object::string_literal).to_vec();
        let mut extra = dictionary! { "FT" => "Ch", "Ff" => 1 << 17, "Opt" => options };
        if let Some(value) = value {
            extra.set("V", Object::string_literal(value));
        }
        s.field([90, y, 200, y + 20], name, extra);
    }
    s.text(72, 620, 12, "2. How many halves make a whole?");
    cases.push(case(
        "drop-downs",
        s,
        &[
            ("How many sides has a triangle?", "3.5", &[]),
            ("How many halves make a whole?", "3", &[[90, 590, 200, 610]]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page().text(72, 700, 12, "1. What is ice?");
    s.text_field([700, 670, 900, 690], "Text1");
    cases.push(case(
        "box outside the page",
        s,
        &[("What is ice?", "Frozen water", &[[86, 600, 400, 690]])],
        0,
    ));
    cases
}

#[allow(clippy::too_many_lines)]
fn flat_cases() -> Vec<Case> {
    let mut cases = Vec::new();

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Name: ______________ the largest planet")
        .text(
            72,
            620,
            12,
            "2. What is ice? ______________   Score: ______",
        );
    cases.push(case(
        "name inside a question",
        s,
        &[
            (
                "Name: ______________ the largest planet",
                "Jupiter",
                &[[120, 698, 230, 716]],
            ),
            ("What is ice?", "water", &[[150, 618, 260, 636]]),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page();
    for (i, (left, right)) in (0..).zip([
        ("1. Two", "4. Five"),
        ("2. Three", "5. Six"),
        ("3. Four", "6. Seven"),
    ]) {
        let y = 700 - i * 40;
        s.text(72, y, 12, &format!("________ {left}"));
        s.text(330, y, 12, &format!("________ {right}"));
    }
    let left = |y: i32| -> Area { [72, y - 2, 127, y + 14] };
    let right = |y: i32| -> Area { [330, y - 2, 385, y + 14] };
    cases.push(Case {
        name: "blanks before the number",
        sheet: s,
        list: vec![
            ("Two", "deux"),
            ("Three", "trois"),
            ("Four", "quatre"),
            ("Five", "cinq"),
            ("Six", "six"),
            ("Seven", "sept"),
        ],
        right: vec![
            vec![left(700)],
            vec![left(660)],
            vec![left(620)],
            vec![right(700)],
            vec![right(660)],
            vec![right(620)],
        ],
        name_at: Vec::new(),
        date_at: Vec::new(),
        clear: 6,
    });

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Two")
        .text(330, 700, 12, "2. Three")
        .draw("0 G 0.7 w 240 698 m 322 698 l S 500 698 m 560 698 l S")
        .text(72, 660, 12, "3. Four")
        .text(330, 660, 12, "4. Five")
        .draw("240 658 m 322 658 l S");
    cases.push(case(
        "lines between two columns",
        s,
        &[
            ("Two", "deux", &[[240, 696, 322, 714]]),
            ("Three", "trois", &[[500, 696, 560, 714]]),
            ("Four", "quatre", &[[240, 656, 322, 674]]),
            ("Five", "cinq", &[]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 700, 12, "1. Solve for x.")
        .text(90, 680, 12, "a) 2x=4   b) 3x=9")
        .text(72, 560, 12, "2. Which is a bird?")
        .text(90, 540, 12, "a) cow   b) owl");
    cases.push(case(
        "parts that look like choices",
        s,
        &[
            ("Solve for x.\na) 2x=4   b) 3x=9", "a) x=2 b) x=3", &[]),
            (
                "Which is a bird?\na) cow   b) owl",
                "b) owl",
                &[[120, 530, 170, 556]],
            ),
        ],
        1,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Name: ______________   Date: ______________")
        .text(72, 700, 12, "1. Explain gravity. Score: ____")
        .text(72, 560, 12, "2. Check your work. Checked by: ____________")
        .text(72, 420, 12, "3. Name: ____________ Size: ____________");
    cases.push(
        case(
            "scores and other blanks",
            s,
            &[
                (
                    "Explain gravity.",
                    "Mass attracts mass",
                    &[[80, 575, 400, 697]],
                ),
                ("Check your work.", "Done", &[[80, 440, 400, 556]]),
                ("Name: ____________ Size: ____________", "Mars, small", &[]),
            ],
            0,
        )
        .name_at(&[[108, 738, 205, 756]])
        .date_at(&[[240, 738, 345, 756]]),
    );
    cases
}

/// Forms with tables, teacher columns and other places that are not for answers.
#[allow(clippy::too_many_lines)]
fn column_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let sums = [
        "1. What is 2 + 2?",
        "2. What is 3 + 3?",
        "3. What is 4 + 4?",
    ];

    let mut s = Sheet::new();
    s.page()
        .text(76, 700, 12, "Question")
        .text(304, 700, 12, "Answer")
        .text(434, 700, 12, "Points");
    for (i, question) in (0..).zip(sums) {
        let y = 670 - i * 30;
        s.text(76, y, 12, question);
        s.text_field([303, y - 7, 427, y + 17], &format!("a{}", i + 1));
        s.text_field([433, y - 7, 497, y + 17], &format!("p{}", i + 1));
    }
    let row = |i: i32| -> Area { [303, 663 - i * 30, 427, 687 - i * 30] };
    cases.push(case(
        "answer and points table",
        s,
        &[
            ("What is 2 + 2?", "4", &[row(0)]),
            ("What is 3 + 3?", "6", &[row(1)]),
            ("What is 4 + 4?", "8", &[row(2)]),
        ],
        3,
    ));

    let refused: [(&str, &str, &[Area]); 3] = [
        ("What is 2 + 2?", "4", &[]),
        ("What is 3 + 3?", "6", &[]),
        ("What is 4 + 4?", "8", &[]),
    ];
    for (name, heading, heading_x, x, field_x) in [
        ("points close to the question", "Points", 410, 300, 410),
        ("a highest score as heading", "Out of 5", 302, 180, 300),
        (
            "wide teacher heading",
            "For teacher use only",
            415,
            260,
            455,
        ),
        (
            "teacher heading aside",
            "For teacher use only",
            440,
            72,
            300,
        ),
    ] {
        let mut s = Sheet::new();
        s.page().text(heading_x, 725, 12, heading);
        for (i, question) in (0..).zip(sums) {
            let y = 690 - i * 60;
            s.text(x, y, 12, question);
            s.text_field(
                [field_x, y - 6, field_x + 36, y + 14],
                &format!("Text{}", i + 1),
            );
        }
        cases.push(case(name, s, &refused, 0));
    }

    let mut s = Sheet::new();
    s.page();
    for (i, question) in (0..).zip(sums) {
        s.text(72, 700 - i * 40, 12, question);
    }
    s.text_field([300, 600, 540, 720], "Text1");
    cases.push(case("one field beside three questions", s, &refused, 0));

    let mut s = Sheet::new();
    s.page();
    for (i, question) in (0..).zip(sums) {
        s.text(72, 700 - i * 40, 12, question);
    }
    s.draw("0 G 1 w 300 600 240 120 re S");
    cases.push(case("one outline beside three questions", s, &refused, 0));

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Name:")
        .text(300, 740, 12, "Class:")
        .text(72, 690, 12, sums[0])
        .text(72, 650, 12, sums[1]);
    s.text_field([110, 735, 260, 753], "Text1");
    s.text_field([345, 735, 405, 753], "Text2");
    s.text_field([300, 685, 450, 703], "Text3");
    s.text_field([300, 645, 450, 663], "Text4");
    cases.push(
        case(
            "first question below a header row",
            s,
            &[
                ("What is 2 + 2?", "4", &[[300, 685, 450, 703]]),
                ("What is 3 + 3?", "6", &[[300, 645, 450, 663]]),
            ],
            2,
        )
        .name_at(&[[110, 735, 260, 753]]),
    );

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Name:")
        .text(72, 690, 12, "1. 5 + 6 = __________")
        .text(72, 640, 12, "2. 8 + 9 = __________");
    s.text_field([110, 734, 290, 754], "Name");
    cases.push(
        case(
            "the name is the only field",
            s,
            &[
                ("5 + 6 = __________", "11", &[[130, 688, 205, 706]]),
                ("8 + 9 = __________", "17", &[[130, 638, 205, 656]]),
            ],
            2,
        )
        .name_at(&[[110, 734, 290, 754]]),
    );

    let mut s = Sheet::new();
    s.page().text(72, 720, 12, "1. Check all the even numbers.");
    for (i, label) in (0..).zip(["4", "7", "10", "13"]) {
        let y = 697 - i * 26;
        let look = s.button_look("Yes");
        s.field(
            [90, y, 98, y + 8],
            &format!("Box{}", char::from(b"ABCD"[usize::try_from(i).expect("i")])),
            dictionary! { "FT" => "Btn", "AP" => look, "AS" => "Off" },
        );
        s.text(88, y - 14, 10, label);
    }
    cases.push(case(
        "labels right below each checkbox",
        s,
        &[(
            "Check all the even numbers.",
            "4, 10",
            &[[90, 697, 98, 705], [90, 645, 98, 653]],
        )],
        1,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 720, 12, "1. Which blood type is the universal donor?");
    radios(
        &mut s,
        (90, 690),
        90,
        &["A) O", "B) A", "C) B", "D) AB"],
        18,
    );
    cases.push(case(
        "a letter that is also a choice",
        s,
        &[("Which blood type is the universal donor?", "A", &[])],
        0,
    ));
    cases
}

/// Printed sheets with scores, figures, parts and wrapped questions.
#[allow(clippy::too_many_lines)]
fn paper_cases() -> Vec<Case> {
    let mut cases = Vec::new();

    let mut s = Sheet::new();
    s.page()
        .text(
            72,
            720,
            12,
            "1. Explain photosynthesis on the back. ______ out of 4",
        )
        .text(
            72,
            620,
            12,
            "2. Name two mammals on the back. ______ of 2 correct",
        )
        .text(72, 520, 12, "3. Explain tides on the back. ______ pkt.");
    cases.push(case(
        "scores right after a question",
        s,
        &[
            ("Explain photosynthesis on the back.", "Sugar", &[]),
            ("Name two mammals on the back.", "Dog, cat", &[]),
            ("Explain tides on the back.", "The moon", &[]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(
            72,
            720,
            12,
            "1. What is the area of a rectangle with sides 8 and 3?",
        )
        .draw("0 G 1.5 w 72 580 300 110 re S")
        .text(72, 540, 12, "2. Shade one half of this bar.")
        .draw("72 490 200 30 re S")
        .text(72, 450, 12, "3. Draw the flag of Japan in the box below.")
        .draw("72 300 300 130 re S");
    cases.push(case(
        "outlines that are figures",
        s,
        &[
            (
                "What is the area of a rectangle with sides 8 and 3?",
                "24",
                &[],
            ),
            ("Shade one half of this bar.", "The left half", &[]),
            (
                "Draw the flag of Japan in the box below.",
                "A red circle",
                &[],
            ),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 720, 12, "1. Use the number 12 to answer each part.");
    for (i, part) in (0..).zip(["a) Double it.", "b) Halve it.", "c) Add five."]) {
        s.text(95, 696 - i * 24, 12, &format!("{part} __________"));
    }
    s.text(72, 610, 12, "2. 5 + 5 = ______");
    let blank = |y: i32| -> Area { [155, y - 2, 245, y + 14] };
    cases.push(case(
        "parts in order below a question",
        s,
        &[
            (
                "Use the number 12 to answer each part.",
                "a) 24; b) 6; c) 17",
                &[blank(696), blank(672), blank(648)],
            ),
            ("5 + 5 = ______", "10", &[[120, 608, 185, 626]]),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(
            72,
            720,
            12,
            "1. The process by which a plant turns light into energy, and which takes place in the",
        )
        .text(
            72,
            706,
            12,
            "chloroplasts of its cells, is called ______________.",
        )
        .text(
            72,
            670,
            12,
            "2. The opposite of up is ..............................",
        );
    cases.push(case(
        "a wrapped question and dots as a blank",
        s,
        &[
            (
                "The process by which a plant turns light into energy, and which takes place in \
                 the\nchloroplasts of its cells, is called ______________.",
                "glow",
                &[[242, 704, 345, 720]],
            ),
            ("The opposite of up is", "down", &[[200, 668, 310, 684]]),
        ],
        2,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 720, 12, "1. Which blood type is the universal donor?")
        .text(96, 700, 12, "A) O")
        .text(96, 684, 12, "B) A")
        .text(96, 668, 12, "C) B")
        .text(96, 652, 12, "D) AB")
        .text(72, 600, 12, "2. Which gas do we need?")
        .text(96, 580, 12, "A) Neon")
        .text(96, 564, 12, "B) Oxygen");
    cases.push(case(
        "a printed letter that is also a choice",
        s,
        &[
            ("Which blood type is the universal donor?", "A", &[]),
            ("Which gas do we need?", "B", &[[85, 555, 150, 580]]),
        ],
        1,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 14, "Part A")
        .text(72, 700, 12, "1. 2 + 2 = ______")
        .text(72, 660, 12, "2. 5 + 5 = ______")
        .text(72, 600, 14, "Part B")
        .text(72, 560, 12, "1. 9 + 9 = ______")
        .text(72, 520, 12, "2. 5 + 5 = ______");
    let blank = |y: i32| -> Area { [115, y - 2, 185, y + 14] };
    cases.push(case(
        "numbers that start again",
        s,
        &[
            ("2 + 2 = ______", "4", &[blank(700)]),
            ("5 + 5 = ______", "10", &[blank(660)]),
            ("9 + 9 = ______", "18", &[blank(560)]),
            ("5 + 5 = ______", "ten", &[blank(520)]),
        ],
        4,
    ));
    cases
}

/// The sample forms from the other test file, with the right place for each answer.
fn sample_cases() -> Vec<Case> {
    let quiz = |i: i32| -> Area { [90, 618 - i * 70, 320, 640 - i * 70] };
    vec![
        case(
            "math quiz",
            math_quiz(),
            &[
                ("Solve 2x + 3 = 11.", "x = 4", &[quiz(0)]),
                ("Simplify x^2 * x^2.", "x^4", &[quiz(1)]),
                ("Which x satisfy x + 2 > 5?", "x > 3", &[quiz(2)]),
                (
                    "What is the area of a circle with radius 1?",
                    "3.14",
                    &[quiz(3)],
                ),
            ],
            4,
        )
        .name_at(&[[110, 694, 300, 714]])
        .date_at(&[[365, 694, 500, 714]]),
        case(
            "reading log",
            multi_page_form(),
            &[
                ("Who is the main character?", "Asta", &[[72, 606, 400, 628]]),
                (
                    "Describe the setting in your own words.",
                    "A forest",
                    &[[72, 560, 540, 715]],
                ),
                (
                    "What kind of book is it?",
                    "Fiction",
                    &[[72, 490, 260, 510]],
                ),
                (
                    "Which animals are in it?",
                    "Fox, Bear",
                    &[[72, 650, 260, 715]],
                ),
                (
                    "Would you read it again? Why?",
                    "Yes",
                    &[[72, 560, 130, 580]],
                ),
            ],
            5,
        )
        .name_at(&[[160, 684, 400, 704]]),
        case(
            "science check",
            choices_form(),
            &[
                (
                    "Which planet is closest to the Sun?",
                    "Mercury",
                    &[[210, 660, 222, 672]],
                ),
                (
                    "Check everything that is alive.",
                    "Tree and Cat",
                    &[[90, 585, 102, 597], [90, 545, 102, 557]],
                ),
                (
                    "Water boils at 100 C at sea level. True or false?",
                    "True",
                    &[[90, 450, 102, 462]],
                ),
                ("Did you work alone?", "Yes", &[[90, 375, 102, 387]]),
            ],
            4,
        ),
    ]
}

/// The printed samples from the other test file.
fn printed_sample_cases() -> Vec<Case> {
    vec![
        case(
            "counting",
            kindergarten(),
            &[
                (
                    "How many suns do you see? ______",
                    "4",
                    &[[350, 618, 425, 640]],
                ),
                (
                    "Which one is an animal?\nA) rock   B) duck   C) chair",
                    "B) duck",
                    &[[170, 460, 215, 495]],
                ),
                ("Write the number after 9.", "10", &[[100, 330, 180, 380]]),
                ("Fill in: 2, 4, ____, 8, ____", "6, 12", &[]),
                ("Draw your family.", "Draw everyone", &[]),
            ],
            // The single box may be a figure, so only two are certain.
            2,
        )
        .name_at(&[[125, 678, 275, 700]])
        .date_at(&[[330, 678, 440, 700]]),
        case(
            "history",
            history_sheet(),
            &[
                ("When did World War II end?", "1945", &[[60, 640, 280, 655]]),
                (
                    "Explain why cities grew.",
                    "Factories needed workers.",
                    &[[60, 528, 280, 590]],
                ),
                (
                    "Name one cause of the war.",
                    "Rivalry",
                    &[[60, 300, 320, 478]],
                ),
                (
                    "Who wrote the letter?",
                    "A soldier",
                    &[[330, 612, 580, 668]],
                ),
                ("Define treaty.", "An agreement", &[]),
                ("Define alliance.", "A promise", &[[330, 492, 580, 583]]),
            ],
            // Lines for some questions and none for others: nothing is certain.
            0,
        )
        .name_at(&[[95, 710, 280, 725]]),
    ]
}

/// A page where each of three sums has something drawn or printed around it. `each` gets the
/// sheet, the question's baseline and its number from 0.
fn sums_with(step: i32, each: impl Fn(&mut Sheet, i32, i32)) -> Sheet {
    let mut s = Sheet::new();
    s.page();
    for i in 0..3 {
        each(&mut s, 660 - i * step, i);
    }
    s
}

const SUMS: [&str; 3] = ["What is 2 + 2?", "What is 3 + 3?", "What is 4 + 4?"];

/// The three sums, with the area right for each.
fn sums_case(name: &'static str, sheet: Sheet, right: [&[Area]; 3], clear: usize) -> Case {
    let list = [
        (SUMS[0], "four", right[0]),
        (SUMS[1], "six", right[1]),
        (SUMS[2], "eight", right[2]),
    ];
    case(name, sheet, &list, clear)
}

/// Sheets where the boxes and the questions do not pair up over the whole page.
#[allow(clippy::too_many_lines)]
fn leftover_cases() -> Vec<Case> {
    let question = |i: i32| format!("{}. {}", i + 1, SUMS[usize::try_from(i).expect("small")]);
    let mut cases = Vec::new();

    let above = sums_with(50, |s, y, i| {
        s.draw(&format!("0 G 1 w 72 {} 200 20 re S", y + 20));
        s.text(72, y, 12, &question(i));
    });
    let over = |i: i32| -> Area { [72, 680 - i * 50, 272, 700 - i * 50] };
    cases.push(sums_case(
        "outlines above their questions",
        above,
        [&[over(0)], &[over(1)], &[over(2)]],
        0,
    ));

    let above = sums_with(50, |s, y, i| {
        s.text_field([72, y + 20, 272, y + 40], &format!("Text{i}"));
        s.text(72, y, 12, &question(i));
    });
    cases.push(sums_case(
        "fields above their questions",
        above,
        [&[over(0)], &[over(1)], &[over(2)]],
        0,
    ));

    let mut points = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &format!("____ {}", question(i)));
    });
    points.text(66, 684, 12, "Puntos");
    let below = |i: i32| -> Area { [72, 590 - i * 90, 400, 656 - i * 90] };
    cases.push(sums_case(
        "a heading over blanks for points",
        points,
        [&[below(0)], &[below(1)], &[below(2)]],
        0,
    ));

    let sure = sums_with(90, |s, y, i| {
        let text = format!("{} How sure are you of that ________", question(i));
        s.text(72, y, 12, &text);
    });
    cases.push(sums_case(
        "a blank for something else after the question",
        sure,
        [&[below(0)], &[below(1)], &[below(2)]],
        0,
    ));

    let unit = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &format!("{} ________ puncte", question(i)));
    });
    cases.push(sums_case(
        "a word after the blank",
        unit,
        [&[below(0)], &[below(1)], &[below(2)]],
        0,
    ));

    let wrapped = sums_with(70, |s, y, i| {
        s.text(72, y, 12, &question(i));
        s.text_field([180, y - 4, 400, y + 14], &format!("Text{}", 2 * i));
        s.text(410, y, 12, "Valor:");
        s.text_field([72, y - 26, 110, y - 8], &format!("Text{}", 2 * i + 1));
    });
    let beside = |i: i32| -> Area { [180, 656 - i * 70, 400, 674 - i * 70] };
    cases.push(sums_case(
        "a label at the end of the row above",
        wrapped,
        [&[beside(0)], &[beside(1)], &[beside(2)]],
        0,
    ));

    let rulers = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &question(i));
        let end = 200 + i * 60;
        s.draw(&format!("0 G 1 w 72 {} m {end} {} l S", y - 30, y - 30));
    });
    cases.push(sums_case(
        "lines of different lengths",
        rulers,
        [&[], &[], &[]],
        0,
    ));

    let odd = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &question(i));
        if i < 2 {
            s.draw(&format!("0 G 1 w 72 {} m 400 {} l S", y - 30, y - 30));
        }
    });
    cases.push(sums_case(
        "lines under two of three questions",
        odd,
        [&[], &[], &[below(2)]],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 660, 12, "1. How long is this line?")
        .draw("0 G 1 w 72 630 m 240 630 l S")
        .text(72, 560, 12, "2. What is 3 + 3? ________");
    cases.push(case(
        "one line to measure",
        s,
        &[
            ("How long is this line?", "6 cm", &[]),
            ("What is 3 + 3?", "six", &[[170, 556, 240, 576]]),
        ],
        1,
    ));

    let mut table = sums_with(60, |s, y, i| {
        // Borders as single lines, the way word processors draw them.
        for (x0, y0, x1, y1) in [
            (70, y + 16, 510, y + 16),
            (70, y - 44, 510, y - 44),
            (70, y + 16, 70, y - 44),
            (310, y + 16, 310, y - 44),
            (510, y + 16, 510, y - 44),
        ] {
            s.draw(&format!("0 G 1 w {x0} {y0} m {x1} {y1} l S"));
        }
        s.text(76, y, 12, &question(i));
    });
    table
        .text(76, 690, 12, "Question")
        .text(316, 690, 12, "Answer");
    let cell = |i: i32| -> Area { [310, 616 - i * 60, 510, 676 - i * 60] };
    cases.push(sums_case(
        "room in the cell of the question",
        table,
        [&[cell(0)], &[cell(1)], &[cell(2)]],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 200, 12, "1. What is 2 + 2?")
        .draw("0 G 1 w 72 150 300 30 re S")
        .text(72, 110, 12, "2. What is 3 + 3?")
        .page()
        .draw("0 G 1 w 72 700 300 30 re S")
        .text(72, 660, 12, "3. What is 4 + 4?")
        .draw("0 G 1 w 72 610 300 30 re S");
    cases.push(sums_case(
        "a box on the next page",
        s,
        [&[[72, 150, 372, 180]], &[[72, 700, 372, 730]], &[]],
        0,
    ));
    cases
}

/// Places that look right one by one and are not.
fn lookalike_cases() -> Vec<Case> {
    let question = |i: i32| format!("{}. {}", i + 1, SUMS[usize::try_from(i).expect("small")]);
    let mut cases = Vec::new();

    let margin = sums_with(120, |s, y, i| {
        s.text_field([40, y - 4, 68, y + 14], &format!("Text{i}"));
        s.text(76, y, 12, &question(i));
    });
    cases.push(sums_case(
        "small fields before the numbers",
        margin,
        [&[], &[], &[]],
        0,
    ));

    let mut open = sums_with(60, |s, y, i| {
        s.text(72, y, 12, &question(i));
    });
    open.text(72, 690, 12, "Question")
        .text(360, 690, 12, "Answer");
    let right = |i: i32| -> Area { [350, 620 - i * 60, 540, 676 - i * 60] };
    cases.push(sums_case(
        "columns without lines",
        open,
        [&[right(0)], &[right(1)], &[right(2)]],
        0,
    ));

    let circle = sums_with(90, |s, y, i| {
        let text = format!("{}. Ice number {i} is hot.   True   False", i + 1);
        s.text(72, y, 12, &text);
    });
    cases.push(case(
        "words to circle after the question",
        circle,
        &[("Ice number 0 is hot. True False", "False", &[])],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 660, 12, "1. Write one half as a percent.")
        .draw("0 G 1 w 72 610 300 30 re S")
        .text(72, 560, 12, "2. Color one third of the bar.")
        .draw("0 G 1 w 72 510 300 30 re S");
    cases.push(case(
        "a box next to boxes that are figures",
        s,
        &[
            ("Write one half as a percent.", "50%", &[]),
            ("Color one third of the bar.", "one of three", &[]),
        ],
        0,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 14, "Animal card")
        .text(72, 710, 12, "Name: ______________")
        .text(72, 690, 12, "Habitat: ______________")
        .text(72, 640, 12, "1. What is 2 + 2? ________");
    let right: &[Area] = &[[165, 636, 240, 656]];
    cases.push(case(
        "the name of an animal",
        s,
        &[("What is 2 + 2?", "four", right)],
        1,
    ));
    cases
}

/// Name and date lines that are not the student's.
fn header_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, row) in [
        ("noun and verb", "Nom : __________   Verbe : __________"),
        ("compound names", "Formula: __________   Name: __________"),
        (
            "a source with a date",
            "Source: __________   Date: __________",
        ),
    ] {
        let mut s = Sheet::new();
        s.page()
            .text(72, 720, 12, row)
            .text(72, 660, 12, "1. What is 2 + 2? ________");
        let right: &[Area] = &[[165, 656, 240, 676]];
        cases.push(case(name, s, &[("What is 2 + 2?", "four", right)], 1));
    }

    let mut s = Sheet::new();
    s.page()
        .text(72, 740, 12, "Find the date and the place of each event.")
        .text(72, 720, 12, "Date: __________")
        .text(72, 660, 12, "1. What is 2 + 2? ________");
    let right: &[Area] = &[[165, 656, 240, 676]];
    cases.push(case(
        "the date of an event",
        s,
        &[("What is 2 + 2?", "four", right)],
        1,
    ));

    let mut s = Sheet::new();
    s.page()
        .text(
            72,
            740,
            12,
            "Name: __________   Period: ____   Date: __________",
        )
        .text(72, 720, 12, "Unit 3 Quiz")
        .text(72, 660, 12, "1. What is 2 + 2? ________");
    cases.push(
        case(
            "a full page header",
            s,
            &[("What is 2 + 2?", "four", right)],
            1,
        )
        .name_at(&[[105, 738, 175, 756]])
        .date_at(&[[300, 738, 400, 756]]),
    );
    cases
}

/// Sheets where everything pairs up, so the answers have to be on them.
fn even_cases() -> Vec<Case> {
    let question = |i: i32| format!("{}. {}", i + 1, SUMS[usize::try_from(i).expect("small")]);
    let lines = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &question(i));
        s.draw(&format!("0 G 1 w 72 {} m 400 {} l S", y - 28, y - 28));
        s.draw(&format!("72 {} m 400 {} l S", y - 50, y - 50));
    });
    let space = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &question(i));
    });
    let boxes = sums_with(90, |s, y, i| {
        s.text(72, y, 12, &question(i));
        s.draw(&format!("0 G 1 w 72 {} 200 30 re S", y - 42));
    });
    let below = |i: i32| -> Area { [72, 605 - i * 90, 400, 656 - i * 90] };
    let right = [[below(0)], [below(1)], [below(2)]];
    let right = || [&right[0][..], &right[1][..], &right[2][..]];
    vec![
        sums_case("two lines under each question", lines, right(), 3),
        sums_case("space under each question", space, right(), 3),
        sums_case("one box under each question", boxes, right(), 3),
    ]
}

#[test]
fn no_answer_ever_lands_in_a_wrong_box() {
    let mut cases = form_cases();
    cases.extend(flat_cases());
    cases.extend(column_cases());
    cases.extend(paper_cases());
    cases.extend(sample_cases());
    cases.extend(printed_sample_cases());
    cases.extend(leftover_cases());
    cases.extend(lookalike_cases());
    cases.extend(header_cases());
    cases.extend(even_cases());
    assert!(cases.len() >= 20, "{}", cases.len());
    let (mut placed, mut pages, mut missing) = (0, 0, 0);
    let (mut wrong, mut unplaced) = (Vec::new(), Vec::new());
    for case in &mut cases {
        let (report, mut bad, _) = run(case);
        println!(
            "{:45} placed {} of {}, answer pages {}, wrong {}",
            case.name,
            report.answers_in_place(),
            case.list.len(),
            report.on_answer_pages.len(),
            bad.len()
        );
        placed += report.answers_in_place();
        pages += report.on_answer_pages.len();
        missing += report.not_placed.len();
        if report.answers_in_place() < case.clear {
            unplaced.push(format!("{}: {report:?}", case.name));
        }
        assert_eq!(
            report.answers_in_place() + report.on_answer_pages.len() + report.not_placed.len(),
            case.list.len(),
            "{}: every answer is accounted for once",
            case.name
        );
        wrong.append(&mut bad);
    }
    println!(
        "{} layouts: {placed} placed, {pages} on answer pages, {missing} left out, {} wrong",
        cases.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        unplaced.is_empty(),
        "clear ones were missed:\n{}",
        unplaced.join("\n")
    );
}

#[test]
fn questions_with_the_same_number_are_told_apart() {
    let mut twins = paper_cases().pop().expect("case");
    let (report, _, _) = run(&mut twins);
    assert_eq!(
        report.placed,
        [
            "Question 1 (\"2 + 2 =\")",
            "Question 2 (\"5 + 5 =\", Part A)",
            "Question 1 (\"9 + 9 =\")",
            "Question 2 (\"5 + 5 =\", Part B)",
        ]
    );
}

#[test]
fn a_contradicting_name_is_explained() {
    let mut shifted = form_cases().remove(2);
    let (report, _, _) = run(&mut shifted);
    assert_eq!(report.on_answer_pages.len(), 3);
    assert!(!report.is_complete());
    assert!(report.summary().contains("Answer2"), "{}", report.summary());
}

#[test]
fn labeled_parts_go_to_their_own_labels() {
    let mut pairs = form_cases()
        .into_iter()
        .find(|c| c.name == "labeled and unlabeled pairs")
        .expect("case");
    let (_, _, doc) = run(&mut pairs);
    let values: BTreeMap<String, String> = doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter_map(|d| {
            let text = |key: &[u8]| d.get(key).and_then(decode_text_string).ok();
            Some((text(b"T")?, text(b"V")?))
        })
        .collect();
    let expected = [("Text1", "52"), ("Text2", "31")];
    assert_eq!(
        values,
        expected.map(|(k, v)| (k.to_owned(), v.to_owned())).into()
    );
}
