//! Worksheet questions are found with the number printed on them, and an answer is never paired
//! with another question.

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress, run_voice_and_deliver,
};
use homeworky::helpers::extract_numbered_tasks;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::{self, JsonValue};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::{OutputMode, Requirements};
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

fn deliver(sheet: &str, draft: &str) -> Delivered {
    let data = temp_data_dir();
    let job = run_intake(
        &data,
        &Profile::default(),
        &IntakeRequest {
            job_id: "sheet".into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content: sheet.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate::today_utc(),
        },
    )
    .expect("intake");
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
    assert_eq!(done.to("What is 9 - 1?"), "2. 8");
    assert_eq!(done.to("What is 3 x 3?"), "4. 9");
    assert!(done.checks().contains("labeled 3"), "{}", done.checks());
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
    let data = temp_data_dir();
    let job = run_intake(
        &data,
        &Profile::default(),
        &IntakeRequest {
            job_id: "prompt".into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content: "Worksheet: fill in the blanks\nPart A\n3. 7 + 6 = ____\n5. 9 + 8 = ____\nPart B\n3. 15 - 6 = ____\n5. 12 - 4 = ____\n".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate::today_utc(),
        },
    )
    .expect("intake");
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
