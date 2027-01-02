//! Worksheets filled with answers the way a draft words them: with numbers, reasons and worked
//! steps, and with questions that the draft ran together or left out.

// Other test files use the rest of the samples.
#[allow(dead_code)]
mod pdf_fixtures;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky_docs::pdf::extract_pdf;
use homeworky_docs::pdf_form::{PdfAnswer, PdfAnswers, PdfFillReport, WorksheetDraft};
use pdf_fixtures::Sheet;

static SEQ: AtomicU64 = AtomicU64::new(1);
const LINE: &str = "______________";

/// A saved worksheet.
struct Filled {
    report: PdfFillReport,
    file: String,
    text: String,
}

impl Filled {
    /// What was written at `label`, if anything.
    fn at(&self, label: &str) -> Option<&str> {
        let mut all = self.report.placements.iter();
        all.find(|p| p.label == label).map(|p| p.text.as_str())
    }

    fn answers(&self) -> Vec<&str> {
        let all = self.report.placements.iter();
        all.filter(|p| !matches!(p.label.as_str(), "Name" | "Date"))
            .map(|p| p.text.as_str())
            .collect()
    }

    fn unanswered(&self) -> Vec<&str> {
        let all = self.report.unanswered.iter();
        all.map(|n| n.label.as_str()).collect()
    }
}

fn fill(mut sheet: Sheet, list: &[(&str, &str)]) -> Filled {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir: PathBuf =
        std::env::temp_dir().join(format!("homeworky-drafts-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir");
    let source = dir.join("sheet.pdf");
    sheet.save(&source);
    let source = [source];
    let answer = |(prompt, answer): &(&str, &str)| PdfAnswer {
        id: String::new(),
        prompt: (*prompt).into(),
        answer: (*answer).into(),
    };
    let answers = PdfAnswers {
        name: Some("Ana".into()),
        date: Some("May 9".into()),
        answers: list.iter().map(answer).collect(),
    };
    save(&source, &dir, &answers)
}

/// Fills a sheet from an `answers.json` whose items are number, letter, prompt and answer.
fn fill_labeled(mut sheet: Sheet, list: &[(&str, &str, &str, &str)]) -> Filled {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir: PathBuf =
        std::env::temp_dir().join(format!("homeworky-labels-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir");
    let source = dir.join("sheet.pdf");
    sheet.save(&source);
    let items: Vec<String> = list
        .iter()
        .map(|(number, sub, prompt, answer)| {
            let sub = if sub.is_empty() {
                "null".to_owned()
            } else {
                format!("{sub:?}")
            };
            format!(
                "{{\"label\": {{\"part\": null, \"number\": {number:?}, \"sub\": {sub}}}, \
                 \"prompt\": {prompt:?}, \"proposed_answer\": {answer:?}}}"
            )
        })
        .collect();
    let raw = format!("{{\"answers\": [{}]}}", items.join(","));
    save(
        &[source],
        &dir,
        &PdfAnswers::from_answers_json(&raw).expect("json"),
    )
}

fn save(source: &[PathBuf], dir: &Path, answers: &PdfAnswers) -> Filled {
    let saved = WorksheetDraft::prepare(source, &dir.join("out"), "job", answers, false)
        .expect("fill")
        .expect("worksheet")
        .save()
        .expect("save");
    let name = saved.path.file_name().and_then(|f| f.to_str());
    let filled = Filled {
        file: name.expect("name").to_owned(),
        text: extract_pdf(&saved.path).expect("text").text,
        report: saved.report,
    };
    let _ = fs::remove_dir_all(dir);
    filled
}

/// Lines of text from the top of a page down.
fn lines(rows: &[(i32, &str)]) -> Sheet {
    let mut s = Sheet::new();
    s.page();
    for (y, text) in rows {
        s.text(72, *y, 12, &text.replace("____", LINE));
    }
    s
}

#[test]
fn an_answer_with_another_number_is_not_written_at_a_question() {
    let sheet = || {
        lines(&[
            (700, "3. The capital of Peru is ____"),
            (660, "4. The capital of Chile is ____"),
            (620, "5. The capital of Cuba is ____"),
        ])
    };
    let asked = [
        "The capital of Peru is",
        "The capital of Chile is",
        "The capital of Cuba is",
    ];
    let with = |answers: [&'static str; 3]| {
        let list: Vec<(&str, &str)> = asked.into_iter().zip(answers).collect();
        fill(sheet(), &list)
    };
    let counted = with(["1. Lima", "2. Santiago", "3. Havana"]);
    assert_eq!(counted.answers(), [""; 0]);
    assert_eq!(counted.report.on_answer_pages.len(), 3);
    let note = &counted.report.on_answer_pages[0].reason;
    assert!(note.contains("number 1") && note.contains('3'), "{note}");
    assert!(counted.text.contains("1. Lima"), "{}", counted.text);

    let printed = with(["3. Lima", "4. Santiago", "5. Havana"]);
    assert_eq!(printed.answers(), ["Lima", "Santiago", "Havana"]);

    // One that is off says nothing about the others.
    let one_off = with(["Lima", "5. Havana", "Havana"]);
    assert_eq!(one_off.answers(), ["Lima", "Havana"]);
    assert_eq!(one_off.at("Question 4"), None);
}

#[test]
fn a_lone_answer_keeps_a_number_that_is_not_printed_there() {
    let sheet = lines(&[
        (700, "3. The capital of Peru is ____"),
        (660, "4. The capital of Chile is ____"),
    ]);
    let list = [
        ("The capital of Peru is", "1. Lima"),
        ("The capital of Chile is", ""),
    ];
    assert_eq!(fill(sheet, &list).answers(), [""; 0]);
}

#[test]
fn a_numbered_choice_is_not_a_question_number() {
    let sheet = lines(&[
        (700, "1. Which one is a vector? ____"),
        (680, "      (1) mass"),
        (664, "      (2) velocity"),
    ]);
    let asked = "Which one is a vector? ______\n(1) mass\n(2) velocity";
    assert_eq!(
        fill(sheet, &[(asked, "(2) velocity")]).answers(),
        ["(2) velocity"]
    );
}

#[test]
fn two_questions_that_the_draft_ran_together_are_both_reported() {
    let sheet = lines(&[
        (
            700,
            "1. Name a red fruit. ____ 2. Name a yellow fruit. ____",
        ),
        (
            660,
            "3. Name a green fruit. ____ 4. Name a blue fruit. ____",
        ),
    ]);
    let list = [
        (
            "Name a red fruit. ______ 2. Name a yellow fruit. ______",
            "apple",
        ),
        (
            "Name a green fruit. ______ 4. Name a blue fruit. ______",
            "banana",
        ),
    ];
    let filled = fill(sheet, &list);
    assert_eq!(filled.answers(), [""; 0], "banana is not a green fruit");
    assert_eq!(filled.unanswered(), ["Question 2", "Question 4"]);
    assert_eq!(filled.file, "job-partly-filled.pdf");
}

#[test]
fn a_question_missing_from_the_draft_is_reported() {
    let sheet = lines(&[
        (700, "1. 3 + 4 = ____ 2. 5 + 1 = ____"),
        (660, "3. 2 + 8 = ____ 4. 9 + 9 = ____"),
    ]);
    let list = [("3 + 4 =", "7"), ("2 + 8 =", "10"), ("9 + 9 =", "18")];
    let filled = fill(sheet, &list);
    assert_eq!(filled.unanswered(), ["Question 2"]);
    assert_eq!(filled.file, "job-partly-filled.pdf");
}

fn planets(question: &str) -> Sheet {
    lines(&[
        (720, &format!("1. {question}")),
        (704, "    A. Venus"),
        (688, "    B. Mercury"),
        (672, "    C. Mars"),
        (620, "2. What is the largest planet?"),
        (604, "    A. Jupiter"),
        (588, "    B. Saturn"),
    ])
}

#[test]
fn a_choice_with_a_short_reason_is_circled() {
    const CLOSEST: &str = "Which planet is closest to the Sun?";
    const LARGEST: &str = "What is the largest planet?";
    let list = [
        (CLOSEST, "B. Mercury. It has the smallest orbit."),
        (LARGEST, "A) Jupiter, because it is the most massive."),
    ];
    let filled = fill(planets(CLOSEST), &list);
    assert_eq!(filled.report.placed.len(), 2, "{}", filled.report.summary());
    assert_eq!(filled.file, "job-filled.pdf");
    let notes = filled.report.summary();
    assert!(
        notes.contains("Question 1: The reason") && notes.contains("Question 2: The reason"),
        "{notes}"
    );

    // A question that asks for the reason gets it on the answer page.
    let why = "Which planet is closest to the Sun? Explain.";
    let asked = fill(planets(why), &[(why, list[0].1), list[1]]);
    assert_eq!(asked.report.placed.len(), 2);
    assert_eq!(asked.report.on_answer_pages.len(), 1);
    assert!(asked.text.contains("smallest orbit"), "{}", asked.text);

    for doubtful in [
        "C. Mercury. It has the smallest orbit.",
        "B. Mercury. Actually it could be C.",
        "B. Mercury or Venus",
        "Mercury. It has the smallest orbit.",
    ] {
        let filled = fill(planets(CLOSEST), &[(CLOSEST, doubtful), list[1]]);
        assert_eq!(filled.at("Question 1"), None, "{doubtful}");
        assert_eq!(filled.report.on_answer_pages.len(), 1, "{doubtful}");
    }
}

#[test]
fn a_blank_for_a_letter_takes_only_the_letter() {
    let sheet = |task: &str| {
        let mut s = lines(&[(740, task)]);
        s.text(72, 700, 12, "1. ______ Sound is a wave.").text(
            72,
            676,
            12,
            "2. ______ Light is slower than sound.",
        );
        s
    };
    let list = [
        (
            "Sound is a wave.",
            "T. Sound moves in waves through the air.",
        ),
        (
            "Light is slower than sound.",
            "F. Light is the fastest thing there is.",
        ),
    ];
    let filled = fill(sheet("Write T or F."), &list);
    assert_eq!(filled.answers(), ["T", "F"]);
    assert_eq!(filled.report.left_out.len(), 2);
    // Nothing here says that one letter is enough.
    let filled = fill(sheet("Waves"), &list);
    assert_eq!(filled.answers(), [""; 0]);
}

#[test]
fn only_the_last_step_goes_into_a_short_blank() {
    let sheet = lines(&[
        (700, "1. 3x + 5 = 20     x = ____"),
        (660, "2. 2y - 7 = 9     y = ____"),
        (620, "3. 4a + 6 = 30     a = ____"),
        (580, "4. 10 - b = 3     b = ____"),
        (540, "5. m + 1 = 3     m = ____"),
    ]);
    let list = [
        ("3x + 5 = 20 x =", "3x + 5 = 20\n3x = 15\nx = 5"),
        ("2y - 7 = 9 y =", "2y = 16, so y = 8"),
        ("4a + 6 = 30 a =", "a = 6"),
        ("10 - b = 3 b =", "10 - 3 = 7"),
        ("m + 1 = 3 m =", "m = 2\nm = -2"),
    ];
    let filled = fill(sheet, &list);
    assert_eq!(filled.answers(), ["5", "8", "6"]);
    let pages = &filled.report.on_answer_pages;
    let named: Vec<&str> = pages.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(
        named,
        ["Question 1", "Question 2", "Question 4", "Question 5"]
    );
    assert!(pages[0].reason.contains("final answer"), "{pages:?}");
    assert!(filled.text.contains("3x = 15"), "{}", filled.text);
    assert_eq!(filled.file, "job-with-answer-pages.pdf");
}

#[test]
fn a_variable_is_not_written_twice() {
    let sheet = lines(&[(700, "1. Solve: 2x = 8. x = ____")]);
    let filled = fill(sheet, &[("Solve: 2x = 8. x =", "x = 4")]);
    assert_eq!(filled.answers(), ["4"]);
}

/// Questions with room to work and an answer line, as on many science sheets.
fn with_answer_lines(first: &str) -> Sheet {
    lines(&[
        (700, first),
        (610, "Answer: ____"),
        (580, "2. A shirt costs $40 and is 25% off. Find the price."),
        (490, "Answer: ____"),
    ])
}

#[test]
fn an_answer_line_below_work_space_belongs_to_the_question_above_it() {
    const TRAIN: &str = "A train goes 180 miles in 3 hours. Find its speed.";
    const SHIRT: &str = "A shirt costs $40 and is 25% off. Find the price.";
    let list = [(TRAIN, "60 mph"), (SHIRT, "40 x 0.25 = 10\n40 - 10 = $30")];
    let filled = fill(with_answer_lines(&format!("1. {TRAIN}")), &list);
    assert_eq!(filled.answers(), ["60 mph", "$30"]);

    // A line above the first question could be for the question below it.
    let above = lines(&[
        (700, "Answer: ____"),
        (610, &format!("1. {TRAIN}")),
        (580, "Answer: ____"),
        (490, &format!("2. {SHIRT}")),
    ]);
    assert_eq!(fill(above, &list).answers(), [""; 0]);
    // With a line missing, nobody can tell which question has none.
    let missing = lines(&[
        (700, &format!("1. {TRAIN}")),
        (580, &format!("2. {SHIRT}")),
        (490, "Answer: ____"),
    ]);
    assert_eq!(fill(missing, &list).at("Question 1"), None);
}

#[test]
fn a_sentence_may_start_with_its_blank() {
    let sheet = lines(&[
        (700, "1. The force that pulls things down is ____."),
        (660, "2. ____ happens when one thing rubs on another."),
        (620, "3. Speed in one direction is ____."),
    ]);
    let list = [
        ("The force that pulls things down is ______.", "gravity"),
        ("______ happens when one thing rubs on another.", "Friction"),
        ("Speed in one direction is ______.", "velocity"),
    ];
    assert_eq!(
        fill(sheet, &list).answers(),
        ["gravity", "Friction", "velocity"]
    );
}

#[test]
fn a_blank_before_a_whole_question_may_be_for_points() {
    let list = [("What is 3 + 4?", "7"), ("What is 5 + 1?", "6")];
    for rows in [
        // Room to answer below each question.
        [
            (700, "1. ____ What is 3 + 4?"),
            (600, "2. ____ What is 5 + 1?"),
        ],
        // A heading over the blanks.
        [
            (700, "1. ____ What is 3 + 4?"),
            (676, "2. ____ What is 5 + 1?"),
        ],
    ] {
        let mut sheet = lines(&rows);
        if rows[1].0 == 676 {
            sheet.text(90, 720, 12, "Points");
        }
        assert_eq!(fill(sheet, &list).answers(), [""; 0], "{rows:?}");
    }
    let tight = lines(&[
        (700, "1. ____ What is 3 + 4?"),
        (676, "2. ____ What is 5 + 1?"),
    ]);
    assert_eq!(fill(tight, &list).answers(), ["7", "6"]);
}

/// A table with questions in the left column and `cells` on the right.
fn table(headings: [&str; 2], bottom: i32) -> Sheet {
    let mut s = Sheet::new();
    s.page().draw("0 G 1 w");
    for row in 0..4 {
        let y = 700 - row * 40;
        s.draw(&format!("72 {y} m 540 {y} l S"));
    }
    s.draw(&format!("72 {bottom} m 540 {bottom} l S"));
    for x in [72, 300, 540] {
        s.draw(&format!("{x} 700 m {x} {bottom} l S"));
    }
    s.text(78, 685, 12, headings[0])
        .text(306, 685, 12, headings[1])
        .text(78, 645, 12, "1. What year did the war begin?")
        .text(78, 605, 12, "2. Name two border states.")
        .text(78, 565, 12, "3. Where did Lee surrender?");
    s
}

#[test]
fn a_table_of_questions_and_answers_is_filled_row_by_row() {
    let list = [
        ("What year did the war begin?", "1861"),
        ("Name two border states.", "Kentucky and Missouri"),
        ("Where did Lee surrender?", "Appomattox"),
    ];
    let filled = fill(table(["Question", "Your answer"], 540), &list);
    assert_eq!(
        filled.answers(),
        ["1861", "Kentucky and Missouri", "Appomattox"],
        "{}",
        filled.report.summary()
    );
    // A column for something else takes no answer.
    let other = fill(table(["Question", "Hours"], 540), &list);
    assert_eq!(other.answers(), [""; 0]);
}

#[test]
fn a_list_with_only_numbers_takes_one_answer_for_each_line() {
    let rows = [(700, "1. ____"), (660, "2. ____"), (620, "3. ____")];
    let words = [(LINE, "because"), (LINE, "friend"), (LINE, "school")];
    let filled = fill(lines(&rows), &words);
    assert_eq!(filled.answers(), ["because", "friend", "school"]);
    // With a word missing, the count no longer fits.
    assert_eq!(fill(lines(&rows), &words[..2]).answers(), [""; 0]);

    // In two columns the order of the draft could be either way, so the numbers have to say.
    let columns = || {
        let mut sheet = lines(&rows[..2]);
        sheet
            .text(320, 700, 12, &format!("3. {LINE}"))
            .text(320, 660, 12, &format!("4. {LINE}"));
        sheet
    };
    let bare = [words[0], words[1], words[2], (LINE, "people")];
    assert_eq!(fill(columns(), &bare).answers(), [""; 0]);
    let numbered = [
        ("1. ______", "because"),
        ("3. ______", "school"),
        ("2. ______", "friend"),
        ("4. ______", "people"),
    ];
    let filled = fill(columns(), &numbered);
    assert_eq!(filled.at("Question 2"), Some("friend"));
    assert_eq!(filled.at("Question 3"), Some("school"));
    assert_eq!(filled.answers().len(), 4);
}

#[test]
fn a_name_next_to_a_date_of_birth_is_about_someone_else() {
    let sheet = lines(&[
        (740, "Name: ____ Date of Birth: ____"),
        (700, "1. Name a red fruit. ____"),
    ]);
    let filled = fill(sheet, &[("Name a red fruit.", "apple")]);
    assert_eq!(filled.at("Name"), None);
    assert_eq!(filled.at("Question 1"), Some("apple"));
}

#[test]
fn words_to_mark_or_connect_are_not_written_below() {
    for task in [
        "Underline the verb in each sentence.",
        "Draw a line from each animal to its home.",
        "In each sentence, circle the verb.",
    ] {
        let sheet = lines(&[
            (740, task),
            (700, "1. The dog ran home."),
            (630, "2. Birds sing loudly."),
            (560, "3. We ate lunch."),
        ]);
        let list = [
            ("The dog ran home.", "ran"),
            ("Birds sing loudly.", "sing"),
            ("We ate lunch.", "ate"),
        ];
        assert_eq!(fill(sheet, &list).answers(), [""; 0], "{task}");
    }
    let sheet = lines(&[
        (740, "Show your work and circle your answer."),
        (700, "1. What is 3 + 4?"),
        (630, "2. What is 5 + 1?"),
    ]);
    let list = [("What is 3 + 4?", "7"), ("What is 5 + 1?", "6")];
    assert_eq!(fill(sheet, &list).answers(), ["7", "6"]);
}

#[test]
fn a_verb_in_brackets_after_a_blank_is_part_of_the_sentence() {
    let sheet = lines(&[
        (700, "1. The cat ____ (sit) on the mat."),
        (660, "2. We ____ (be) late."),
    ]);
    let list = [
        ("The cat ______ (sit) on the mat.", "sits"),
        ("We ______ (be) late.", "are"),
    ];
    assert_eq!(fill(sheet, &list).answers(), ["sits", "are"]);
    // Points in brackets are not.
    let sheet = lines(&[
        (700, "1. Name a cat. ____ (points) late"),
        (660, "2. Name a dog. ____ (points) late"),
    ]);
    let list = [("Name a cat.", "lion"), ("Name a dog.", "wolf")];
    assert_eq!(fill(sheet, &list).answers(), [""; 0]);
}

/// Three questions with boxes to the right of them, below `heading`.
fn boxes_below(heading: &str) -> (Sheet, [(&'static str, &'static str); 3]) {
    let list = [
        ("Name a red fruit.", "apple"),
        ("Name a yellow fruit.", "banana"),
        ("Name a green fruit.", "kiwi"),
    ];
    let mut s = Sheet::new();
    s.page().text(290, 735, 12, heading);
    for (i, (question, _)) in (0..).zip(list) {
        let y = 660 - i * 40;
        s.text(60, y, 12, &format!("{}. {question}", i + 1));
        s.text_field([230, y - 5, 390, y + 13], &format!("q{}", i + 1));
    }
    (s, list)
}

#[test]
fn a_heading_over_the_boxes_says_what_they_are_for() {
    let (sheet, list) = boxes_below("Hours");
    assert_eq!(fill(sheet, &list).answers(), [""; 0]);
    // The date line of the page is not such a heading.
    let (sheet, list) = boxes_below("Date:");
    assert_eq!(fill(sheet, &list).answers(), ["apple", "banana", "kiwi"]);
}

#[test]
fn lettered_parts_kept_as_separate_questions_find_their_blanks() {
    let sheet = || {
        lines(&[
            (700, "1. Use the fraction 6/8."),
            (676, "a) Simplify it. __________"),
            (652, "b) Write it as a decimal. __________"),
            (628, "2. What is 1/2 + 1/4? __________"),
        ])
    };
    let stem = "(This is part a of: Use the fraction 6/8.)";
    let a = format!("Simplify it. __________\n{stem}");
    let b = format!(
        "Write it as a decimal. __________\n{}",
        stem.replace("part a", "part b")
    );
    let list = |first, second| {
        [
            ("1", "a", a.as_str(), first),
            ("1", "b", b.as_str(), second),
            ("2", "", "What is 1/2 + 1/4? __________", "2. 3/4"),
        ]
    };
    let filled = fill_labeled(sheet(), &list("1. a) 3/4", "b) 0.75"));
    assert_eq!(filled.answers(), ["a) 3/4 b) 0.75", "3/4"]);
    assert_eq!(filled.file, "job-filled.pdf");
    // One part is missing, or carries the letter of the other one.
    for (first, second) in [("1. a) 3/4", ""), ("b) 0.75", "a) 3/4")] {
        let filled = fill_labeled(sheet(), &list(first, second));
        assert_eq!(filled.answers(), [""; 0], "{first} {second}");
        assert_ne!(filled.file, "job-filled.pdf");
    }
}

#[test]
fn a_printed_number_from_the_draft_finds_a_line_without_words() {
    let sheet = || {
        let mut s = lines(&[(700, "1. ____"), (660, "2. ____"), (620, "3. ____")]);
        for (at, y) in [(4, 700), (5, 660), (6, 620)] {
            s.text(330, y, 12, &format!("{at}. ______________"));
        }
        s
    };
    let words = ["because", "friend", "school", "people", "thought", "enough"];
    let numbers = ["1", "2", "3", "4", "5", "6"];
    let mut list: Vec<(&str, &str, &str, &str)> = (0..6)
        .map(|i| (numbers[i], "", "______________", words[i]))
        .collect();
    let filled = fill_labeled(sheet(), &list);
    for (number, word) in numbers.iter().zip(words) {
        assert_eq!(filled.at(&format!("Question {number}")), Some(word));
    }
    // An answer that has no place keeps the number of its question.
    let other = ("12", "", "What is a noun?", "a naming word");
    let report = fill_labeled(sheet(), &[list[0], list[1], other]).report;
    let named = report.on_answer_pages.iter().map(|n| n.label.as_str());
    assert!(named.clone().any(|l| l == "Question 12"), "{report:?}");
    // Two answers for one number: neither is certain.
    list[1].0 = "1";
    let filled = fill_labeled(sheet(), &list);
    assert_eq!(filled.at("Question 1"), None);
    assert_eq!(filled.at("Question 2"), None);
}

#[test]
fn a_number_with_its_letter_is_not_written_into_the_blank() {
    let sheet = lines(&[
        (700, "1a. Name a planet. ____"),
        (660, "1b. Name a moon. ____"),
        (620, "2. Name a star. ____"),
    ]);
    let list = [
        ("1", "a", "Name a planet. ____", "1a. Mars"),
        ("1", "b", "Name a moon. ____", "1b) Titan"),
        ("2", "", "Name a star. ____", "2. Vega"),
    ];
    assert_eq!(
        fill_labeled(sheet, &list).answers(),
        ["Mars", "Titan", "Vega"]
    );
}

#[test]
fn a_number_that_comes_back_in_another_part_is_not_guessed() {
    let sheet = || {
        lines(&[
            (740, "Part A. Write the past tense."),
            (700, "1. run ____"),
            (676, "2. go ____"),
            (600, "Part B. Write the future tense."),
            (560, "1. run ____"),
            (536, "2. go ____"),
        ])
    };
    let past = [
        ("1", "", "run ____", "1. ran"),
        ("2", "", "go ____", "2. went"),
    ];
    // The list has only one of the parts, and nothing says which one.
    assert_eq!(fill_labeled(sheet(), &past).answers(), [""; 0]);
    let all = [
        past[0],
        past[1],
        ("1", "", "run ____", "1. will run"),
        ("2", "", "go ____", "2. will go"),
    ];
    let filled = fill_labeled(sheet(), &all);
    assert_eq!(filled.answers(), ["ran", "went", "will run", "will go"]);
    // One of the four is missing from the list.
    assert_eq!(fill_labeled(sheet(), &all[1..]).at("Question 1"), None);
}
