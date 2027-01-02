//! Worksheet questions are found with the number printed on them, and an answer is never paired
//! with another question.

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress, run_voice_and_deliver,
};
use homeworky::helpers::extract_numbered_tasks;
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::json::{self, JsonValue};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::{OutputMode, Requirements};
use std::fmt::Write as _;
use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_data_dir() -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-labels-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn label_text(value: Option<&JsonValue>) -> String {
    let piece = |f| value.and_then(|l| l.get_str(f)).unwrap_or_default();
    let part = piece("part");
    let gap = if part.is_empty() { "" } else { "|" };
    format!("{part}{gap}{}{}", piece("number"), piece("sub"))
}

/// Label and first line of every question found in a sheet.
fn questions(sheet: &str) -> Vec<(String, String)> {
    extract_numbered_tasks(sheet)
        .iter()
        .map(|t| {
            (
                label_text(t.to_json().get("label")),
                t.description.lines().next().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn labels(sheet: &str) -> Vec<String> {
    questions(sheet).into_iter().map(|(l, _)| l).collect()
}

fn texts(sheet: &str) -> Vec<String> {
    questions(sheet).into_iter().map(|(_, t)| t).collect()
}

struct Delivered {
    /// Question and answer, in order.
    answers: Vec<(String, String)>,
    handoff: String,
}

impl Delivered {
    fn to(&self, question: &str) -> &str {
        let mut fits = self.answers.iter().filter(|(q, _)| q.starts_with(question));
        let found = fits
            .next()
            .unwrap_or_else(|| panic!("no question {question}"));
        assert!(fits.next().is_none(), "two questions {question}");
        &found.1
    }

    /// The list of things to check first, without the rest of the handoff.
    fn checks(&self) -> &str {
        self.handoff.split("## About this draft").next().unwrap()
    }
}

fn intake(data: &DataDir, id: &str, sheet: &str) -> IntakeResult {
    run_intake(
        data,
        &Profile::default(),
        &IntakeRequest {
            job_id: id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content: sheet.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate::today_utc(),
        },
    )
    .expect("intake")
}

fn deliver(sheet: &str, draft: &str) -> Delivered {
    let data = temp_data_dir();
    let job = intake(&data, "sheet", sheet);
    let mut reqs = job.requirements;
    reqs.output_mode = Some(OutputMode::Fill);
    fs::create_dir_all(job.layout.draft_dir()).unwrap();
    fs::write(job.layout.draft_dir().join("full-draft.md"), draft).unwrap();
    let done = run_voice_and_deliver(
        &job.layout,
        &reqs,
        &job.profile_bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver");
    let raw = fs::read_to_string(job.layout.output_dir().join("answers.json")).unwrap();
    let parsed = json::parse(&raw).unwrap();
    let answers = parsed
        .get_array("answers")
        .unwrap()
        .iter()
        .map(|a| {
            (
                a.get_str("prompt").unwrap().to_owned(),
                a.get_str("proposed_answer").unwrap().to_owned(),
            )
        })
        .collect();
    let handoff = fs::read_to_string(done.handoff_path).unwrap();
    let _ = fs::remove_dir_all(data.root());
    Delivered { answers, handoff }
}

#[test]
fn a_sheet_that_starts_at_three_keeps_its_numbers() {
    let sheet = "Homework worksheet, questions 3 to 6\n3. 45 + 38 = ____\n4. 90 - 27 = ____\n5. 126 + 75 = ____\n6. 200 - 64 = ____\n";
    assert_eq!(labels(sheet), ["3", "4", "5", "6"]);
    let done = deliver(sheet, "3. 83\n4. 63\n5. 201\n6. 136\n");
    assert_eq!(done.to("45 + 38"), "3. 83");
    assert_eq!(done.to("200 - 64"), "6. 136");

    // A draft that counts from 1 answers questions the sheet does not have.
    let done = deliver(sheet, "1. 83\n2. 63\n3. 201\n4. 136\n");
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );
    assert!(done.checks().contains("labeled 1, 2"), "{}", done.checks());
}

#[test]
fn odd_numbers_and_a_skipped_answer_leave_a_gap_that_is_reported() {
    let sheet = "Worksheet, odd problems only\n1. 45 + 38 = ____\n3. 90 - 27 = ____\n5. 126 + 75 = ____\n7. 200 - 64 = ____\n";
    assert_eq!(labels(sheet), ["1", "3", "5", "7"]);
    let done = deliver(sheet, "1. 83\n5. 201\n7. 136\n");
    assert_eq!(done.to("45 + 38"), "1. 83");
    assert_eq!(done.to("90 - 27"), "");
    assert_eq!(done.to("126 + 75"), "5. 201");
    assert!(done.checks().contains("3. 90 - 27"), "{}", done.checks());
    assert!(!done.checks().contains("5. 126 + 75"), "{}", done.checks());

    // The draft counts 1, 2, 3, 4, so its 3 is the answer to question 5.
    let done = deliver(sheet, "1. 83\n2. 63\n3. 201\n4. 136\n");
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );
}

#[test]
fn a_question_that_intake_missed_takes_no_other_answer() {
    // Question 3 is a picture, so the text goes from 2 to 4.
    let sheet =
        "Worksheet\n1. What is 2 + 5? ____\n2. What is 9 - 1? ____\n4. What is 3 x 3? ____\n";
    let done = deliver(sheet, "1. 7\n2. 8\n3. A triangle\n4. 9\n");
    // The draft may also count for itself, so none of its numbers is trusted.
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );
    assert!(done.checks().contains("labeled 3"), "{}", done.checks());
    assert!(done.checks().contains("2. What is 9 - 1?"));
}

#[test]
fn a_draft_that_counts_past_the_last_number_is_not_used() {
    let empty = |sheet: &str, draft: &str| {
        let done = deliver(sheet, draft);
        assert!(
            done.answers.iter().all(|(_, a)| a.is_empty()),
            "{draft}: {:?}",
            done.answers
        );
        assert!(
            done.checks().contains("other questions"),
            "{}",
            done.checks()
        );
    };
    let parts = "Worksheet\n1. Solve.\na) x + 1 = 2\nb) x + 2 = 5\nc) 3x = 9\n2. Simplify.\na) 2x + x\nb) 5y - y\n3. What is a variable? ____\n4. What is a term? ____\n";
    assert_eq!(labels(parts), ["1a", "1b", "1c", "2a", "2b", "3", "4"]);
    empty(
        parts,
        "1. 1\n2. 3\n3. 3\n4. 3x\n5. 4y\n6. A letter\n7. A piece\n",
    );
    let odd = "Worksheet, odd problems only\n1. 45 + 38 = ____\n3. 90 - 27 = ____\n5. 126 + 75 = ____\n7. 200 - 64 = ____\n";
    empty(
        odd,
        "1. 83\n2. 63\n3. 201\n4. 136\n5. Extra\n6. Extra\n7. Extra\n",
    );
}

#[test]
fn a_list_beside_the_answers_fills_no_question() {
    let sheet: String = std::iter::once("Worksheet\n".to_owned())
        .chain((1..=5).map(|n| format!("{n}. What is {n} times 7? ____\n")))
        .collect();
    let skips = "1. 7\n2. 14\n5. 35\n";
    for draft in [
        format!("Here is my plan:\n1. Read\n2. Think\n3. Multiply\n4. Check\n\n{skips}"),
        format!("## Plan\n1. Read\n2. Think\n3. Multiply\n4. Check\n\n## Answers\n{skips}"),
        format!("{skips}\n## Summary\n1. Read\n2. Think\n3. Multiply\n4. Check\n"),
        format!("{skips}\n**Key points**\n\n1. Read\n2. Think\n3. Multiply\n4. Check\n"),
        format!("{skips}\n## Something else\n1. Read\n2. Think\n3. Multiply\n4. Check\n"),
    ] {
        let done = deliver(&sheet, &draft);
        for n in [3, 4] {
            assert_eq!(done.to(&format!("What is {n} times")), "", "{draft}");
            let line = format!("{n}. What is {n} times 7?");
            assert!(done.checks().contains(&line), "{}", done.checks());
        }
        for (_, answer) in &done.answers {
            for word in ["Read", "Think", "Multiply", "Check"] {
                assert!(!answer.contains(word), "{draft}: {:?}", done.answers);
            }
        }
    }
    // A heading that names the list leaves no doubt about the real answers.
    let done = deliver(
        &sheet,
        &format!("## Plan\n1. Read\n2. Think\n\n## Answers\n{skips}\n## Summary\n3. Done\n"),
    );
    assert_eq!(done.to("What is 2 times"), "2. 14");
    assert_eq!(done.to("What is 5 times"), "5. 35");
    assert_eq!(done.to("What is 3 times"), "");
}

#[test]
fn a_draft_that_stops_early_is_reported() {
    let sheet: String = std::iter::once("Worksheet\n".to_owned())
        .chain((1..=5).map(|n| format!("{n}. What is {n} times 7? ____\n")))
        .collect();
    let done = deliver(&sheet, "1. 7\n2. 14\n3. 21\n");
    assert_eq!(done.to("What is 3 times"), "3. 21");
    assert!(
        done.checks().contains("stop at number 3")
            && done.checks().contains("belong to other questions"),
        "{}",
        done.checks()
    );
    // A gap shows that the draft uses the printed numbers.
    for draft in ["1. 7\n3. 21\n", "1. 7\n2. 14\n3. 21\n4. 28\n5. 35\n"] {
        let done = deliver(&sheet, draft);
        assert!(
            !done.checks().contains("stop at number"),
            "{}",
            done.checks()
        );
    }
}

#[test]
fn a_title_and_a_bold_number_are_no_second_label() {
    let sheet = "1. 42 + 7 = ____\n2. 1 + 1 = ____\n3. 2 + 2 = ____\n";
    let done = deliver(sheet, "# 1. 42 + 7 = ____\n\n1. 49\n2. 2\n3. 4\n");
    assert_eq!(done.to("42 + 7"), "1. 49");
    assert_eq!(done.to("2 + 2"), "3. 4");

    // The answer to question 1 is a bold 2, and nobody answered question 2.
    let sheet =
        "Worksheet\n1. What is 1 + 1? ____\n2. What is 1 + 2? ____\n3. What is 1 + 3? ____\n";
    let done = deliver(sheet, "**1.**\n\n**2**\n\n**3.**\n\n**4**\n");
    assert!(done.to("What is 1 + 1").contains('2'), "{:?}", done.answers);
    assert_eq!(done.to("What is 1 + 2"), "");
    assert!(done.to("What is 1 + 3").contains('4'));
    // Bold numbers can also be the labels.
    let done = deliver(sheet, "**1**\n2\n**2**\n3\n**3**\n4\n");
    assert!(
        done.to("What is 1 + 2").ends_with('3'),
        "{:?}",
        done.answers
    );
}

#[test]
fn a_number_printed_in_two_parts_needs_its_part() {
    // Number 2 stands in one part only, number 1 in both.
    let sheet = "Worksheet\nPart A: Add\n1. 7 + 6 = ____\n2. 9 + 8 = ____\nPart B: Subtract\n1. 15 - 6 = ____\n";
    let done = deliver(sheet, "1. 13\n2. 17\n");
    assert_eq!(done.to("7 + 6"), "");
    assert_eq!(done.to("15 - 6"), "");
    assert_eq!(done.to("9 + 8"), "2. 17");
}

#[test]
fn questions_in_table_cells_are_found() {
    let mut grid = "Multiplication worksheet\nName: ____\n".to_owned();
    for row in 0..4 {
        let n = row * 3 + 1;
        let _ = writeln!(
            grid,
            "| {n}) {n} x 4 = ____ | {}) {n} x 5 = ____ | {}) {n} x 6 = ____ |",
            n + 1,
            n + 2
        );
        if row == 0 {
            grid += "| --- | --- | --- |\n";
        }
    }
    let all: Vec<String> = (1..=12).map(|n| n.to_string()).collect();
    assert_eq!(labels(&grid), all);
    assert_eq!(texts(&grid)[4], "4 x 5 = ____");
    let draft: Vec<String> = (1..=12).map(|n| format!("{n}. {}", n * 100)).collect();
    let done = deliver(&grid, &draft.join("\n"));
    assert_eq!(done.to("10 x 6"), "12. 1200");

    for sheet in [
        // The number has a cell of its own.
        "Worksheet\n| 1. | 3 + 4 = ____ | 2. | 5 + 1 = ____ |\n| --- | --- | --- | --- |\n| 3. | 2 + 8 = ____ | 4. | 9 + 9 = ____ |\n",
        "Worksheet\n| 1 | 3 + 4 = ____ | 2 | 5 + 1 = ____ |\n| --- | --- | --- | --- |\n| 3 | 2 + 8 = ____ | 4 | 9 + 9 = ____ |\n",
        // Two columns that are numbered downwards.
        "Worksheet\n| 1. 3 + 4 = ____ | 3. 2 + 8 = ____ |\n| --- | --- |\n| 2. 5 + 1 = ____ | 4. 9 + 9 = ____ |\n",
        // A whole column in one cell.
        "Worksheet\n| 1. 3 + 4 = ____ 2. 5 + 1 = ____ | 3. 2 + 8 = ____ 4. 9 + 9 = ____ |\n| --- | --- |\n",
    ] {
        assert_eq!(labels(sheet), ["1", "2", "3", "4"], "{sheet}");
        assert_eq!(texts(sheet)[3], "9 + 9 = ____", "{sheet}");
    }
    let parts = "Worksheet\n1. Evaluate.\n| a) 3 + 4 | b) 20 / 5 |\n| --- | --- |\n| c) 2 x 9 | d) 8 - 1 |\n2. What is a sum? ____\n";
    assert_eq!(labels(parts), ["1a", "1b", "1c", "1d", "2"]);
    let boxes = "Worksheet\n| | 1. A square has four sides. |\n| --- | --- |\n| | 2. A circle has corners. |\n";
    assert_eq!(labels(boxes), ["1", "2"]);
}

#[test]
fn letters_side_by_side_stay_with_their_question() {
    let choice = "Worksheet\n1. Which layer is the thickest?\n   a) mantle   b) crust   c) inner core\n2. Which layer is liquid?\n   a) crust   b) outer core   c) mantle\n";
    let found = extract_numbered_tasks(choice);
    assert_eq!(labels(choice), ["1", "2"]);
    for option in ["a) mantle", "b) crust", "c) inner core"] {
        assert!(found[0].description.contains(option), "{found:?}");
    }
    let parts = "Worksheet\n1. Evaluate.\n   a) 3 + 4 x 2     b) (3 + 4) x 2     c) 20 / 5 + 3\n   d) 2^3 + 1       e) 18 - 6 / 3\n2. What is a product? ____\n";
    assert_eq!(labels(parts), ["1a", "1b", "1c", "1d", "1e", "2"]);
    assert_eq!(texts(parts)[1], "(3 + 4) x 2");
}

#[test]
fn parts_with_roman_numerals_are_questions() {
    let sheet = "Worksheet\n1. What is a garden? ____\n2. A garden is 8 m long and 5 m wide.\n   i) What is its area?\n   ii) What is its perimeter?\n   iii) How much fence is left from 30 m?\n3. What is a fence? ____\n";
    assert_eq!(labels(sheet), ["1", "2i", "2ii", "2iii", "3"]);
    for draft in [
        "1. A\n2i. 40\n2ii. 26\n2iii. 4\n3. B\n",
        "1. A\n2.\n   i) 40\n   ii) 26\n   iii) 4\n3. B\n",
        "**Question 1:** A\n**Question 2i:** 40\n**Question 2ii:** 26\n**Question 2iii:** 4\n**Question 3:** B\n",
        "**1.** A\n\n**2(i)** 40\n\n**2(ii)** 26\n\n**2(iii)** 4\n\n**3.** B\n",
    ] {
        let done = deliver(sheet, draft);
        assert!(
            done.to("What is its area").ends_with("40"),
            "{draft}: {:?}",
            done.answers
        );
        assert!(
            done.to("What is its perimeter").ends_with("26"),
            "{draft}: {:?}",
            done.answers
        );
        assert!(
            done.to("How much fence").ends_with('4'),
            "{draft}: {:?}",
            done.answers
        );
        assert!(done.to("What is a fence").ends_with('B'), "{draft}");
    }
    // Below a lettered part they stay with that part.
    let deep = "Worksheet\n1. Look at the map.\n   a) Name two rivers.\n      i) in the north\n      ii) in the south\n   b) Name a lake.\n";
    assert_eq!(labels(deep), ["1a", "1b"]);
    let found = extract_numbered_tasks(deep);
    assert!(
        found[0].description.contains("i) in the north"),
        "{found:?}"
    );
    assert!(
        found[0].description.contains("ii) in the south"),
        "{found:?}"
    );
}

#[test]
fn letters_above_their_text_are_parts() {
    let sheet = "Biology\n1.\nTall is dominant over short.\na.\nWrite the genotypes.\nb.\nWhat percent will be tall?\n2.\nExplain the word phenotype.\n";
    assert_eq!(labels(sheet), ["1a", "1b", "2"]);
    assert_eq!(texts(sheet)[1], "What percent will be tall?");
}

#[test]
fn a_worked_example_is_no_question() {
    let sheet = "Adding worksheet\n\nExample:\n1. 1 1/2 + 2 1/4 = 3 3/4\n\nNow you try.\n\n1. 2 1/3 + 1 1/3 = ______\n2. 4 1/2 + 1 1/4 = ______\n";
    assert_eq!(labels(sheet), ["1", "2"]);
    assert!(texts(sheet)[0].starts_with("2 1/3"));
}

#[test]
fn a_plan_above_the_parts_fills_no_question() {
    let sheet = "Worksheet\nPart A: Add\n1. 7 + 6 = ____\n2. 9 + 8 = ____\n3. 5 + 5 = ____\nPart B: Subtract\n4. 15 - 6 = ____\n5. 12 - 4 = ____\n";
    let done = deliver(
        sheet,
        "Here is my plan:\n1. Read\n2. Think\n3. Add\n4. Check\n\n## Part A: Add\n1. 13\n2. 17\n\n## Part B: Subtract\n5. 8\n",
    );
    assert_eq!(done.to("7 + 6"), "1. 13");
    assert_eq!(done.to("5 + 5"), "");
    assert_eq!(done.to("15 - 6"), "");
    assert_eq!(done.to("12 - 4"), "5. 8");
}

#[test]
fn a_number_without_a_point_is_read_before_a_tab() {
    let sheet = "Worksheet\n1\tWhat is a cell?\n2\tName a noble gas.\n";
    assert_eq!(labels(sheet), ["1", "2"]);
    assert_eq!(texts(sheet)[1], "Name a noble gas.");
    let section = "Homework\n1. Motion\n   1.1 Find the speed.\n   1.2 How far does it go?\n2. Forces\n   2.1 State the first law.\n   2.2 Why does it stop?\n";
    assert_eq!(labels(section), ["1.1", "1.2", "2.1", "2.2"]);
}

/// A sheet with more questions than the program reads one by one.
fn long_sheet() -> String {
    std::iter::once("Worksheet: fill in the blanks\n".to_owned())
        .chain((1..=1_010).map(|n| format!("({}) {n} + {n} = ____\n", (n - 1) % 999 + 1)))
        .collect()
}

#[test]
fn a_sheet_with_questions_that_were_not_found_says_so() {
    let more = |sheet: &str| {
        let data = temp_data_dir();
        let reqs = intake(&data, "sheet", sheet).requirements;
        let saved = Requirements::from_json_str(&reqs.to_json_string()).unwrap();
        let _ = fs::remove_dir_all(data.root());
        assert_eq!(saved, reqs);
        reqs.has_more_questions
    };
    assert!(more(&long_sheet()));
    // A table in a form that is not read as questions.
    assert!(more(
        "Worksheet\n1. What is a cell? ____\n2. What is ice? ____\n| Task | Room |\n| --- | --- |\n| Draw a leaf and name ____ | |\n| The stem carries ____ | |\n| The root takes in ____ | |\n"
    ));
    for sheet in [
        "Worksheet\nName: ____ Date: ____\n1. What is a cell? ____\n2. What is ice? ____\nTotal score: ____\n",
        "Worksheet\nDirections\n1. Read each problem.\n2. Write the answer.\n3. Check.\nProblems\n1. 45 + 38 = ____\n2. 90 - 27 = ____\n",
        "Worksheet\n1. What is a cell?\nAnswer: ____\n2. What is ice?\nAnswer: ____\n3. What is fog?\nAnswer: ____\n",
        "Write a 500 word essay on rivers.\n1. Read the chapter.\n2. State a thesis.\n",
        "Lab worksheet\nCollected by: ____\nSite of the sample: ____\n1. What is a cell? ____\n2. What is ice? ____\n",
        "Worksheet\n1. 3 x 4 = ____     2. 6 x 7 = ____     3. 8 x 2 = ____\n4. 5 x 9 = ____     5. 7 x 7 = ____     6. 4 x 8 = ____\n",
    ] {
        assert!(!more(sheet), "{sheet}");
    }
}

#[test]
fn a_question_that_was_not_found_is_still_asked_for() {
    let sheet = "Worksheet: fill in the blanks\n1. What is a cell? ____\n2. What is ice? ____\n| Draw a leaf and name ____ | |\n| The stem carries ____ | |\n| The root takes in ____ | |\n";
    for mode in [ExecutionMode::Fast, ExecutionMode::Classic] {
        let asked = prompts_for(mode, sheet);
        assert!(
            asked
                .iter()
                .any(|p| p.contains("every other question on the sheet")),
            "{asked:#?}"
        );
        assert!(asked.iter().all(|p| !p.contains("exactly as listed here")));
    }
    let done = deliver(sheet, "1. A unit\n2. Water\n");
    assert!(
        done.checks().contains("more questions than"),
        "{}",
        done.checks()
    );
}

#[test]
fn a_sheet_of_forty_short_questions_is_one_draft() {
    let enough = |count: usize| {
        let data = temp_data_dir();
        let sheet: String = std::iter::once("Worksheet: fill in the blanks\n".to_owned())
            .chain((1..=count).map(|n| format!("{n}. {n} + 7 = ____\n")))
            .collect();
        let reqs = intake(&data, "sheet", &sheet).requirements;
        let _ = fs::remove_dir_all(data.root());
        assert_eq!(reqs.tasks.len(), count);
        homeworky::scope::one_draft_is_enough(&reqs, &sheet)
    };
    assert!(enough(16) && enough(40));
    assert!(!enough(41));
}

#[test]
fn unanswered_questions_are_looked_up_by_their_label() {
    let data = temp_data_dir();
    let sheet = "Worksheet\n2. What is a cell? ____\n4. What is ice? ____\n6. What is fog? ____\n";
    let reqs = intake(&data, "sheet", sheet).requirements;
    let _ = fs::remove_dir_all(data.root());
    let missing = |draft: &str| homeworky::worksheet::unanswered_parts(&reqs, draft);
    assert_eq!(missing("2. A unit\n4. Water\n6. A cloud\n"), [0; 0]);
    assert_eq!(missing("2. A unit\n6. A cloud\n"), [2]);
    // Counted from 1, the draft has no answer to any of them.
    assert_eq!(missing("1. A unit\n2. Water\n3. A cloud\n"), [1, 2, 3]);
    // An answer to a question that was not found leaves the others as they are.
    assert_eq!(missing("2. A unit\n4. Water\n5. New\n6. A cloud\n"), [0; 0]);
}

#[test]
fn every_question_without_an_answer_is_listed() {
    let sheet: String = std::iter::once("Worksheet\n".to_owned())
        .chain((1..=12).map(|n| format!("{n}. What is {n} times 7? ____\n")))
        .collect();
    let done = deliver(&sheet, "1. 7\n12. 84\n");
    for n in 2..=11 {
        assert_eq!(done.to(&format!("What is {n} times 7?")), "");
        let line = format!("{n}. What is {n} times 7?");
        assert!(done.checks().contains(&line), "{n}: {}", done.checks());
    }
    // A label with nothing behind it is no answer.
    let done = deliver(&sheet, "1. 7\n2. ____\n3.\n4. no answer\n5. 35\n");
    for n in 2..=4 {
        assert_eq!(done.to(&format!("What is {n} times 7?")), "");
    }
    assert_eq!(done.to("What is 5 times 7?"), "5. 35");
}

#[test]
fn numbers_that_come_back_are_paired_by_part() {
    let sheet = "Worksheet\nPart A: Add\n1. 7 + 6 = ____\n2. 9 + 8 = ____\nPart B: Subtract\n1. 15 - 6 = ____\n2. 12 - 4 = ____\n";
    assert_eq!(
        labels(sheet),
        ["Part A|1", "Part A|2", "Part B|1", "Part B|2"]
    );
    let done = deliver(sheet, "## Part B\n1. 9\n2. 8\n\n## Part A\n1. 13\n");
    assert_eq!(done.to("7 + 6"), "1. 13");
    assert_eq!(done.to("9 + 8"), "");
    assert_eq!(done.to("15 - 6"), "1. 9");
    assert_eq!(done.to("12 - 4"), "2. 8");
    assert!(
        done.checks().contains("Part A, 2. 9 + 8"),
        "{}",
        done.checks()
    );

    for draft in [
        "Part A, 1. 13\nPart A, 2. 17\nPart B, 1. 9\nPart B, 2. 8\n",
        "A1. 13\nA2. 17\nB1. 9\nB2. 8\n",
        "**Part A: Add**\n\n**1.** 13\n**2.** 17\n\n**Part B: Subtract**\n\n**1.** 9\n**2.** 8\n",
        "1. 13\n2. 17\n1. 9\n2. 8\n",
    ] {
        let done = deliver(sheet, draft);
        for (question, answer) in [
            ("7 + 6", "13"),
            ("9 + 8", "17"),
            ("15 - 6", "9"),
            ("12 - 4", "8"),
        ] {
            assert!(
                done.to(question).ends_with(answer),
                "{draft}: {:?}",
                done.answers
            );
        }
    }
    // Without headings nobody can tell which part the single 2 belongs to.
    let done = deliver(sheet, "1. 13\n1. 9\n2. 8\n");
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );
}

#[test]
fn two_columns_with_their_headings_first_keep_their_parts() {
    let sheet = "Grammar worksheet\nA. Write the past tense.\nB. Write the future tense.\n1. run ____\n2. go ____\n1. run ____\n2. go ____\n";
    let found = labels(sheet);
    assert_eq!(found.len(), 4);
    assert!(
        found[1].starts_with("A.") && found[1].ends_with("|2"),
        "{found:?}"
    );
    assert!(
        found[2].starts_with("B.") && found[2].ends_with("|1"),
        "{found:?}"
    );
}

#[test]
fn sections_with_names_also_keep_their_numbers_apart() {
    let sheet = "Spanish worksheet\n\nI. Vocabulary\n1. What is \"kitchen\" in Spanish?\n\nII. Verbs\n1. Conjugate \"hablar\" for yo.\n\nDaily life\n1. Name a meal.\n";
    let done = deliver(
        sheet,
        "## II. Verbs\n1. hablo\n\n## Daily life\n1. el almuerzo\n\n## I. Vocabulary\n1. la cocina\n",
    );
    assert_eq!(done.to("What is"), "1. la cocina");
    assert_eq!(done.to("Conjugate"), "1. hablo");
    assert_eq!(done.to("Name a meal"), "1. el almuerzo");
}

#[test]
fn numbered_directions_take_no_answers() {
    let sheet = "Worksheet\nDirections\n1. Read each problem.\n2. Write the answer on the line.\nProblems\n1. 45 + 38 = ____\n2. 90 - 27 = ____\n3. 126 + 75 = ____\n";
    assert_eq!(labels(sheet), ["1", "2", "3"]);
    let done = deliver(sheet, "1. 83\n2. 63\n3. 201\n");
    assert_eq!(done.to("45 + 38"), "1. 83");
    assert_eq!(done.to("126 + 75"), "3. 201");

    // The same without a heading above the questions.
    let plain = "Directions:\n1. Read each question.\n2. Write neatly.\n3. Check your work.\n1. What is 2 + 5? ____\n2. What is 9 - 1? ____\n";
    assert_eq!(texts(plain), ["What is 2 + 5? ____", "What is 9 - 1? ____"]);
}

#[test]
fn lists_that_ask_nothing_are_not_questions() {
    let reading = "Worksheet\nBread is old. A baker follows these steps:\n1. Mix flour and water.\n2. Knead the dough.\n3. Bake it.\nThe smell is good.\nQuestions\n1. What is mixed?\n2. Why is it baked?\n";
    assert_eq!(texts(reading), ["What is mixed?", "Why is it baked?"]);

    let key = "Worksheet\n1. How many sides has a hexagon?\n2. Name a shape with four equal sides.\n\nAnswer Key\n1. 6\n2. Square\n";
    assert_eq!(labels(key), ["1", "2"]);

    let rubric = "Worksheet\n1. What are the primary colors?\n2. What is orange made of?\n\nRubric\n1. Accuracy: 5 points\n2. Neatness: 5 points\n";
    assert_eq!(labels(rubric), ["1", "2"]);

    let date = "Arbeitsblatt\nDie Mauer fiel 1989. Am\n3. Oktober 1990 wurde Deutschland vereint.\n\n1. Wann fiel die Mauer?\n2. Was geschah 1990?\n";
    assert_eq!(labels(date), ["1", "2"]);

    let decimals = "Worksheet\n1. 2.5 + 3.5 = ____\n2. Round 3.14159 to 2. 5 is not enough.\n3. Is 4. 5 a number?\n";
    assert_eq!(labels(decimals), ["1", "2", "3"]);

    let lab = "Lab worksheet\nMaterials\n1. Balance\n2. Cube\nProcedure\n1. Weigh the cube.\n2. Fill the cylinder.\nQuestions\n1. What is the density?\n";
    assert_eq!(texts(lab), ["What is the density?"]);

    // Nothing is dropped when the list is all there is.
    let alone = "Worksheet\nDirections\n1. Read the text.\n2. Underline each verb.\n";
    assert_eq!(labels(alone), ["1", "2"]);
}

#[test]
fn essays_keep_their_requirements() {
    let essay = "Write a 500 word essay on rivers.\n\nDirections\n1. Read the chapter.\n2. State a thesis.\n3. Cite two sources.\n\nWhy do rivers matter?\nWho uses them?\n";
    assert_eq!(
        texts(essay),
        ["Read the chapter.", "State a thesis.", "Cite two sources."]
    );
}

#[test]
fn questions_that_share_a_line_are_split() {
    let rows = "Name: ____\n1. 3 + 4 = ____ 2. 5 + 1 = ____ 3. 2 + 8 = ____\n4. 9 + 9 = ____ 5. 4 + 1 = ____ 6. 6 + 6 = ____\n";
    assert_eq!(labels(rows), ["1", "2", "3", "4", "5", "6"]);
    let done = deliver(rows, "1. 7\n2. 6\n3. 10\n4. 18\n5. 5\n6. 12\n");
    assert_eq!(done.to("5 + 1"), "2. 6");
    assert_eq!(done.to("6 + 6"), "6. 12");

    let down = "1. 2 x 3 = ___   3. 5 x 5 = ___\n2. 4 x 4 = ___   4. 6 x 3 = ___\n";
    assert_eq!(texts(down)[1], "4 x 4 = ___");
    assert_eq!(labels(down), ["1", "2", "3", "4"]);

    let odd = "1. x + 9 = 21 ____  3. 4x = 36 ____\n5. 2x - 5 = 11 ____  7. x / 3 = 8 ____\n9. Write 3. 5 as a fraction.\n";
    assert_eq!(labels(odd), ["1", "3", "5", "7", "9"]);

    // The text of a PDF often joins the title and the first question.
    let joined = "Name: ____ Percents and Fractions 1. What is 15% of 200?\nA) 15\nB) 30\n2. Which number is prime?\nA) 21\nB) 37\n";
    assert_eq!(labels(joined), ["1", "2"]);
    assert_eq!(texts(joined)[0], "What is 15% of 200?");
    let tight = "Name\nCount and write1. How many apples?\n2. How many ducks?\n3. How many cars?\n";
    assert_eq!(texts(tight)[0], "How many apples?");

    let brackets = "1. Factor x + 5x. ____ 2. Expand (x + 3)(x - 3). ____ 3. Solve 2x = 10. ____ 4. Add 1. ____\n";
    assert_eq!(labels(brackets), ["1", "2", "3", "4"]);
}

#[test]
fn numbers_on_their_own_line_take_the_text_below() {
    let cards = "Name: ____\n1.\nMia has 24 stickers. She gives 9 away.\nHow many are left?\nAnswer: ____\n2.\nA box holds 6 eggs. How many eggs\nare in 7 boxes?\nAnswer: ____\n";
    assert_eq!(
        texts(cards),
        [
            "Mia has 24 stickers. She gives 9 away. How many are left?",
            "A box holds 6 eggs. How many eggs are in 7 boxes?"
        ]
    );
    let named =
        "Task cards\nCard 1\nWhen does the movie end?\nCard 2\nHow many minutes are in 3 hours?\n";
    assert_eq!(labels(named), ["1", "2"]);
    let column = "No.\nQuestion\nAnswer\n1\nWhat is the symbol for sodium?\n2\nHow many protons has carbon?\n";
    assert_eq!(labels(column), ["1", "2"]);
    let data = "x\ny\n0\n1\n2\n3\n1. What is the slope?\n2. What is the height?\n";
    assert_eq!(labels(data), ["1", "2"]);
}

#[test]
fn tables_of_questions_are_read_and_data_tables_are_not() {
    let table = "# Worksheet\n\n| # | Question | Your answer |\n|---|---|---|\n| 1 | What does arid mean? | |\n| 2 | Use drought in a sentence. | |\n";
    assert_eq!(labels(table), ["1", "2"]);
    let data = "# Worksheet\n\n| Trial | Mass |\n|---|---|\n| 1 | 2.5 |\n| 2 | 2.7 |\n\n1. What is the mean mass?\n";
    assert_eq!(texts(data), ["What is the mean mass?"]);
}

#[test]
fn many_printed_forms_of_a_number_are_read() {
    for sheet in [
        "Worksheet\n1.Balance H2 + O2.\n2.What is CO2?\n",
        "Worksheet\n(1) What is a cell?\n(2) What is CO2?\n",
        "Worksheet\n_____ 1. Ice is cold.\n_____ 2. Fire is wet.\n",
        "Worksheet\n**1.** What is a cell?\n\n**2.** What is CO2?\n",
        "# Worksheet\n\n### Question 1\nWhat is a cell?\n\n### Question 2\nWhat is CO2?\n",
        "Arbeitsblatt\nAufgabe 1: Nenne einen Fluss.\nAufgabe 2: Nenne einen Berg.\n",
        "\u{30d7}\u{30ea}\u{30f3}\u{30c8}\n(\u{ff11}) 36 \u{d7} 4 \u{ff1d}\n(\u{ff12}) 84 \u{f7} 7 \u{ff1d}\n",
        "Worksheet\n1 - Name a planet\n2 - Name a moon\n",
    ] {
        assert_eq!(labels(sheet), ["1", "2"], "{sheet}");
    }
    let dotted = "Homework 5\n5.1 A block slides. Find its speed.\n5.2 Repeat 5.1 with friction.\n";
    assert_eq!(labels(dotted), ["5.1", "5.2"]);
    let done = deliver(dotted, "5.1 2 m/s\n5.2 1 m/s\n");
    assert_eq!(done.to("Repeat"), "5.2 1 m/s");
}

#[test]
fn lettered_parts_are_questions_and_options_are_not() {
    let sheet = "Worksheet\n1. What is the slope of y = 3x? ____\n2. A line passes through (0, 1) and (2, 5).\na) Find the slope. ____\nb) Write the equation. ____\n3. Which number is prime?\na) 21\nb) 37\nc) 39\n";
    assert_eq!(labels(sheet), ["1", "2a", "2b", "3"]);
    for draft in [
        "1. 3\n2a. 2\n2b. y = 2x + 1\n3. b) 37\n",
        "1. 3\n2.\n   a) 2\n   b) y = 2x + 1\n3. b) 37\n",
        "1. 3\n2. a) 2 b) y = 2x + 1\n3. b) 37\n",
        "**1.** 3\n\n**2(a)** 2\n\n**2(b)** y = 2x + 1\n\n**3.** b) 37\n",
    ] {
        let done = deliver(sheet, draft);
        assert!(
            done.to("Find the slope").ends_with('2'),
            "{draft}: {:?}",
            done.answers
        );
        assert!(!done.to("Find the slope").contains("2x"), "{draft}");
        assert!(
            done.to("Write the equation").ends_with("y = 2x + 1"),
            "{draft}: {:?}",
            done.answers
        );
        assert!(done.to("Which number").contains("37"), "{draft}");
    }
    // An answer to 2 as a whole fits neither part.
    let done = deliver(sheet, "1. 3\n2. The slope is 2.\n3. b) 37\n");
    assert_eq!(done.to("Find the slope"), "");
    assert_eq!(done.to("Write the equation"), "");
    assert_eq!(done.to("Which number"), "3. b) 37");

    let only_letters = "Fiche\nExercice 1\na) Nous ____ (manger).\nb) Elle ____ (partir).\nExercice 2\na) Ils ____ (venir).\nb) Tu ____ (avoir).\n";
    assert_eq!(labels(only_letters), ["1a", "1b", "2a", "2b"]);
}

#[test]
fn sheets_without_numbers_still_have_questions() {
    let blanks = "Music check\nName: ____ Date: ____\nHow many lines has a staff? ____\nName a string instrument. ____\n";
    assert_eq!(texts(blanks).len(), 2);
    assert_eq!(labels(blanks), ["", ""]);
    let done = deliver(blanks, "1. Five\n2. Violin\n");
    assert_eq!(done.to("How many lines"), "1. Five");
    assert_eq!(done.to("Name a string"), "2. Violin");
    // The draft counts more questions than were found.
    let done = deliver(blanks, "1. Treble\n2. Five\n3. Violin\n");
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );
    // A list inside the first answer is not the answer to the second question.
    let done = deliver(blanks, "1. Five:\n1. E\n2. G\n");
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );

    let ticket = "Exit ticket\n\nWhat gas do plants take in?\n\nWhy are leaves green?\n";
    assert_eq!(texts(ticket).len(), 2);
    let gaps = "Worksheet\nThe (1) ____ heats the sea. Water falls as (2)\n____ and flows back.\n";
    assert_eq!(labels(gaps), ["1", "2"]);
    assert_eq!(
        texts(gaps)[1],
        "heats the sea. Water falls as ____ and flows back."
    );
}

#[test]
fn a_draft_that_speaks_against_its_label_is_not_used() {
    let sheet = "Worksheet\n1. Name the capital of France. ____\n2. Name the capital of Peru. ____\n3. Name the capital of Japan. ____\n";
    // The second answer repeats the third question.
    let done = deliver(
        sheet,
        "1. Paris\n2. Name the capital of Japan. Tokyo\n3. Name the capital of Japan. Tokyo\n",
    );
    assert_eq!(done.to("Name the capital of Peru"), "");
    assert_eq!(done.to("Name the capital of France"), "1. Paris");

    // A list inside an answer uses the numbers of other questions.
    let done = deliver(
        sheet,
        "1. Paris\n3. Steps:\n1. Look at a map\n2. Find Japan\n",
    );
    assert_eq!(done.to("Name the capital of Peru"), "");
    assert!(
        done.answers
            .iter()
            .all(|(_, a)| !a.contains("Look") && !a.contains("Find")),
        "{:?}",
        done.answers
    );

    // The list starts at 1 inside the first answer and counts on past the other questions.
    let done = deliver(
        sheet,
        "1. In steps:\n1. Look at a map\n2. Find France\n3. Read the name\n",
    );
    assert!(
        done.answers.iter().all(|(_, a)| a.is_empty()),
        "{:?}",
        done.answers
    );

    // `T1` in an answer is a temperature and not the first question.
    let done = deliver(sheet, "2. Lima, where T1 = 300 K\n");
    assert_eq!(done.to("Name the capital of France"), "");
    assert_eq!(
        done.to("Name the capital of Peru"),
        "2. Lima, where T1 = 300 K"
    );

    // The answer to one question may be the whole draft, unless it carries another number.
    let single = "Worksheet\n4. Name the capital of Peru. ____\n";
    assert_eq!(deliver(single, "Lima\n").to("Name the capital"), "Lima");
    assert_eq!(deliver(single, "1. Lima\n").to("Name the capital"), "");
}

#[test]
fn jobs_saved_without_labels_still_load() {
    let raw = r#"{"id":"T1","number":1,"description":"Explain tides.","required":true,"status":"quoted"}"#;
    let task = homeworky::schema::RequirementTask::from_json(&json::parse(raw).unwrap()).unwrap();
    assert_eq!(task.to_json().get("label"), None);

    let data = temp_data_dir();
    let job = run_intake(
        &data,
        &Profile::default(),
        &IntakeRequest {
            job_id: "saved".into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content:
                    "Worksheet\nPart B\n4. What is a cell?\n5a. What is ice?\n5b. What is fog?\n"
                        .into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate::today_utc(),
        },
    )
    .expect("intake");
    let loaded = Requirements::read_from_file(&job.layout.requirements_path()).unwrap();
    assert_eq!(loaded, job.requirements);
    let printed: Vec<String> = loaded
        .tasks
        .iter()
        .map(|t| label_text(t.to_json().get("label")))
        .collect();
    assert_eq!(printed, ["Part B|4", "Part B|5a", "Part B|5b"]);
    let _ = fs::remove_dir_all(data.root());
}

/// Keeps the prompts and answers each one with the same draft.
struct Writer(Mutex<Vec<String>>);

impl RouteAdapter for Writer {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        self.0
            .lock()
            .unwrap()
            .push(format!("{}\n{}", req.system, req.user));
        Ok(ModelReply {
            text: "## Part A\n3. 13\n5. 17\n\n## Part B\n3. 9\n5. 8\n".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(30),
            completion_tokens: Some(25),
            finish_reason: Some("stop".into()),
        })
    }
}

fn prompts(mode: ExecutionMode) -> Vec<String> {
    prompts_for(
        mode,
        "Worksheet: fill in the blanks\nPart A\n3. 7 + 6 = ____\n5. 9 + 8 = ____\nPart B\n3. 15 - 6 = ____\n5. 12 - 4 = ____\n",
    )
}

fn prompts_for(mode: ExecutionMode, sheet: &str) -> Vec<String> {
    let data = temp_data_dir();
    let job = intake(&data, "prompt", sheet);
    let writer = Writer(Mutex::new(Vec::new()));
    run_pipeline_with_policy_and_progress(
        &data,
        &job.layout,
        &PipelineRunOptions {
            writer: (&writer, "local-mock".into()),
            judge: (&writer, "local-mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode,
            ..PipelinePolicyConfig::default()
        },
        |_| {},
    )
    .expect("run");
    let _ = fs::remove_dir_all(data.root());
    writer.0.into_inner().unwrap()
}

#[test]
fn the_prompt_lists_the_labels_it_expects() {
    let direct = prompts(ExecutionMode::Fast);
    assert!(
        direct
            .iter()
            .any(|p| p.contains("## Part A\n3.\n5.\n## Part B\n3.\n5.\n")
                && p.contains("Do not renumber")),
        "{direct:#?}"
    );
    assert!(direct.iter().all(|p| !p.contains("[T1]")), "{direct:#?}");

    let sections = prompts(ExecutionMode::Classic);
    assert!(
        sections
            .iter()
            .any(|p| p.contains("- Part A, 5. 9 + 8") && p.contains("with the label of the item")),
        "{sections:#?}"
    );
}
