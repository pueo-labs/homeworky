//! Wave 25 regression fixtures for real defects uncovered during live `$0` local Ollama
//! evaluations across Kindergarten-to-PhD multilingual assignments:
//! 1. Multi-line numbered task extraction preserves indented sub-questions, sort items,
//!    formulas, and `A)`..`D)` multiple-choice options.
//! 2. Multilingual and STEM `detect_output_mode` detects Fill/Compose/Both cleanly across
//!    all 10 K-to-PhD examples (English, French, Spanish, Japanese) without guessing on
//!    genuinely ambiguous prompts.
//! 3. `should_accept_qa_fix` deterministically rejects QA fixes that turn a completed
//!    student worksheet into a blank worksheet (`___`), fabricate a Teacher `Answer Key`,
//!    or drop `## ` section headings in Fill/Both mode.
//! 4. `write_fill_deliverable` extracts distinct per-task `answers.json` entries even after
//!    Stage 4 strips `[T1]` tags from `## ` headings, and removes duplicate leading `# ` titles.

use std::collections::HashSet;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::eval::k_to_phd_eval_fixtures;
use homeworky::helpers::{detect_output_mode, extract_numbered_tasks};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::{JsonValue, parse as parse_json};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::qa::should_accept_qa_fix;
use homeworky::schema::OutputMode;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave25-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

#[test]
fn numbered_task_extraction_preserves_sub_questions_sort_items_formulas_and_mcq_choices() {
    let k_tasks = extract_numbered_tasks(include_str!(
        "../examples/01-kindergarten-counting-and-sorting-en.md"
    ));
    assert_eq!(k_tasks.len(), 3);
    assert!(
        k_tasks[0].description.contains("add 3 more apples"),
        "T1 must preserve indented follow-up question: {}",
        k_tasks[0].description
    );
    assert!(k_tasks[2].description.contains("Dog:"));
    assert!(k_tasks[2].description.contains("Rock:"));
    assert!(k_tasks[2].description.contains("Tree:"));
    assert!(k_tasks[2].description.contains("Plastic truck:"));

    let lab_tasks = extract_numbered_tasks(include_str!(
        "../examples/05-grade10-density-lab-and-mcq-en.md"
    ));
    assert_eq!(lab_tasks.len(), 4);
    assert!(lab_tasks[3].description.contains("A) 2.712 g/cm^3"));
    assert!(lab_tasks[3].description.contains("B) 2.7 g/cm^3"));
    assert!(lab_tasks[3].description.contains("D) 0.37 g/cm^3"));

    let fr_tasks = extract_numbered_tasks(include_str!(
        "../examples/06-lycee-terminale-maths-nsi-fr.md"
    ));
    assert_eq!(fr_tasks.len(), 3);
    assert!(fr_tasks[0].description.contains("A)"));
    assert!(fr_tasks[0].description.contains("B)"));
    assert!(fr_tasks[1].description.contains("n(n + 1) / 2"));

    let ja_tasks =
        extract_numbered_tasks(include_str!("../examples/08-koukou2-suugaku-jouhou-ja.md"));
    assert_eq!(ja_tasks.len(), 3);
    assert!(ja_tasks[0].description.contains("C) y = e^x"));
    assert!(
        ja_tasks[1]
            .description
            .contains("1^2 + 2^2 + ... + n^2 = n(n + 1)(2n + 1) / 6")
    );
    assert!(ja_tasks[2].description.contains("C) O(n^2)"));
}

#[test]
fn output_mode_detects_cleanly_across_all_10_k_to_phd_examples_without_guessing_ambiguous() {
    for fix in k_to_phd_eval_fixtures() {
        let mode = detect_output_mode(fix.prompt);
        assert!(
            mode.is_some(),
            "expected deterministic output_mode for {} (lang={}), got None",
            fix.id,
            fix.language
        );
    }

    assert_eq!(
        detect_output_mode(include_str!(
            "../examples/01-kindergarten-counting-and-sorting-en.md"
        )),
        Some(OutputMode::Fill)
    );
    assert_eq!(
        detect_output_mode(include_str!(
            "../examples/02-grade3-garden-perimeter-and-honeybees-en.md"
        )),
        Some(OutputMode::Fill)
    );
    assert_eq!(
        detect_output_mode(include_str!(
            "../examples/05-grade10-density-lab-and-mcq-en.md"
        )),
        Some(OutputMode::Both)
    );
    assert_eq!(
        detect_output_mode(include_str!(
            "../examples/06-lycee-terminale-maths-nsi-fr.md"
        )),
        Some(OutputMode::Both)
    );
    assert_eq!(
        detect_output_mode(include_str!("../examples/08-koukou2-suugaku-jouhou-ja.md")),
        Some(OutputMode::Both)
    );
    assert_eq!(
        detect_output_mode(include_str!(
            "../examples/10-phd-nanomaterials-lit-review-critique-en.md"
        )),
        Some(OutputMode::Compose)
    );

    // Genuinely ambiguous prompt without fill/compose cues still returns None so intake asks.
    assert_eq!(
        detect_output_mode("Discuss civic participation in local elections."),
        None
    );
}

#[test]
fn qa_fix_guard_rejects_blank_worksheet_answer_key_and_dropped_h2_headings() {
    let data = temp_data_dir("qa-guard");
    let profile = Profile {
        id: "k-kid".into(),
        name: "Maya".into(),
        level: EducationLevel::Custom("Kindergarten".into()),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "k-guard".into(),
            sources: vec![IntakeSource::PastedText {
                label: "worksheet.md".into(),
                content: include_str!("../examples/01-kindergarten-counting-and-sorting-en.md")
                    .into(),
            }],
            explicit_date: Some("December 15, 2026".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    let good_before = "\
# Kindergarten Counting, Letter Mm, and Living Things Worksheet

## Counting Apples

There are 7 apples in the basket. Adding 3 more gives 10 apples.

## Letter Mm Phonics

Words starting with /m/: mouse, moon, monkey, mitten.

## Living vs. Non-Living Sort

- Dog: Living
- Rock: Non-Living
- Tree: Living
- Plastic truck: Non-Living
";

    let bad_blank_worksheet = "\
---
**Counting Day**
How many? ______
**Answer Key**
Counting Day: 7
";

    let bad_dropped_headings = "\
**Counting Apples**
7 apples and 10 total.
**Letter Mm**
mouse, moon, monkey, mitten.
";

    let good_refined = "\
# Kindergarten Counting, Letter Mm, and Living Things Worksheet

## Counting Apples

Count in the basket: 7 apples. With 3 more apples: 10 apples in total.

## Letter Mm Phonics

Words starting with the /m/ sound: mouse, moon, monkey, mitten.

## Living vs. Non-Living Sort

- Dog: Living
- Rock: Non-Living
- Tree: Living
- Plastic truck: Non-Living
";

    let valid_ids: HashSet<String> = HashSet::new();
    assert!(!should_accept_qa_fix(
        good_before,
        bad_blank_worksheet,
        &intake.requirements,
        &valid_ids
    ));
    assert!(!should_accept_qa_fix(
        good_before,
        bad_dropped_headings,
        &intake.requirements,
        &valid_ids
    ));
    assert!(should_accept_qa_fix(
        good_before,
        good_refined,
        &intake.requirements,
        &valid_ids
    ));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn fill_deliverable_extracts_distinct_per_task_answers_and_strips_duplicate_h1() {
    let data = temp_data_dir("fill-answers");
    let profile = Profile {
        id: "k-kid".into(),
        name: "Maya".into(),
        level: EducationLevel::Custom("Kindergarten".into()),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "k-answers".into(),
            sources: vec![IntakeSource::PastedText {
                label: "worksheet.md".into(),
                content: include_str!("../examples/01-kindergarten-counting-and-sorting-en.md")
                    .into(),
            }],
            explicit_date: Some("December 15, 2026".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    // Stage 4 strips `[T1]` tags from headings; Stage 9 must still map T1/T2/T3 cleanly,
    // even if a trailing `## Conclusion` section recaps `[T1]`, `[T2]`, and `[T3]` together.
    let draft = "\
# Kindergarten Counting, Letter Mm, and Living Things Worksheet

## Counting Apples

Basket count: 7 apples.
Total after adding 3 more apples: 10 apples.

## Letter Mm Phonics

Words starting with /m/: mouse, moon, monkey, mitten.

## Living vs. Non-Living Sort

- Dog: Living
- Rock: Non-Living
- Tree: Living
- Plastic truck: Non-Living

## Conclusion

Summary recap mentioning [T1], [T2], and [T3] together.
";
    fs::write(intake.layout.draft_dir().join("full-draft.md"), draft).expect("write draft");

    let delivery = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver");

    let filled_md = fs::read_to_string(&delivery.deliverable_path).expect("read filled-draft");
    let h1_count = filled_md
        .lines()
        .filter(|l| l.trim_start().starts_with("# "))
        .count();
    assert_eq!(
        h1_count, 1,
        "filled-draft.md must not duplicate the H1 title"
    );

    let answers_raw =
        fs::read_to_string(intake.layout.output_dir().join("answers.json")).expect("answers.json");
    let parsed = parse_json(&answers_raw).expect("parse answers.json");
    let answers = parsed
        .get("answers")
        .and_then(JsonValue::as_array)
        .expect("answers array");
    assert_eq!(answers.len(), 3);

    let a1 = answers[0]
        .get("proposed_answer")
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let a2 = answers[1]
        .get("proposed_answer")
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let a3 = answers[2]
        .get("proposed_answer")
        .and_then(JsonValue::as_str)
        .unwrap_or("");

    assert!(a1.contains('7') && a1.contains("10"), "T1 answer: {a1}");
    assert!(
        a2.contains("mouse") && a2.contains("mitten"),
        "T2 answer: {a2}"
    );
    assert!(
        a3.contains("Dog: Living") && a3.contains("Plastic truck: Non-Living"),
        "T3 answer: {a3}"
    );
    assert_ne!(a1, a2);
    assert_ne!(a2, a3);
    assert!(!a1.contains("---"));

    let _ = fs::remove_dir_all(data.root());
}

fn run_cli_in(root_arg: &str, extra: &[&str]) -> (u8, String, String) {
    use homeworky::cli::run as run_cli;
    use std::io::Cursor;

    let mut argv = vec!["--data-dir".to_owned(), root_arg.to_owned()];
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_cli(&argv, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn setup_course_fixture(data: &DataDir, root_arg: &str) {
    let run = |args: &[&str]| run_cli_in(root_arg, args);
    assert_eq!(
        run(&[
            "profile",
            "set",
            "alex",
            "--name",
            "Alex",
            "--level",
            "10th grade honors",
            "--locale",
            "en-US",
        ])
        .0,
        0
    );
    assert_eq!(
        run(&[
            "course",
            "create",
            "chem-201",
            "--title",
            "Chemistry 201",
            "--instructor",
            "Dr. Patel",
            "--term",
            "Fall 2026",
            "--style-guide",
            "APA",
            "--notes",
            "Use 2 sig figs.",
        ])
        .0,
        0
    );
    let doc_path = data.root().join("guide.md");
    fs::write(&doc_path, "# Lab Guide\nAluminum density is 2.7 g/cm^3.\n").expect("write doc");
    let doc_str = doc_path.to_string_lossy().into_owned();
    assert_ne!(
        run(&[
            "course",
            "add-doc",
            "chem-201",
            "--file",
            &doc_str,
            "--role",
            "unknown-role",
        ])
        .0,
        0
    );
    assert_eq!(
        run(&[
            "course",
            "add-doc",
            "chem-201",
            "--file",
            &doc_str,
            "--role",
            "textbook",
            "--title",
            "Lab Guide",
        ])
        .0,
        0
    );
}

#[test]
fn cli_course_workflow_and_status_subcommands() {
    let data = temp_data_dir("cli-course-wf");
    let root_arg = data.root().to_string_lossy().into_owned();
    let run = |args: &[&str]| run_cli_in(&root_arg, args);

    assert_eq!(run(&["course", "list"]).0, 0);
    assert_ne!(run(&["course", "create"]).0, 0);
    assert_ne!(run(&["course", "bogus"]).0, 0);
    setup_course_fixture(&data, &root_arg);

    assert!(run(&["course", "list"]).1.contains("chem-201"));
    assert!(
        run(&["course", "show", "chem-201"])
            .1
            .contains("Chemistry 201")
    );
    assert_ne!(run(&["course", "show", "missing-class"]).0, 0);

    let prompt_path = data.root().join("lab.md");
    fs::write(
        &prompt_path,
        include_str!("../examples/05-grade10-density-lab-and-mcq-en.md"),
    )
    .expect("write prompt");
    let prompt_str = prompt_path.to_string_lossy().into_owned();
    assert_eq!(
        run(&[
            "intake",
            "--job",
            "lab-cli",
            "--profile",
            "alex",
            "--file",
            &prompt_str,
            "--date",
            "2026-12-15",
        ])
        .0,
        0
    );
    assert_eq!(
        run(&["course", "attach", "chem-201", "--job", "lab-cli"]).0,
        0
    );
    assert_ne!(run(&["course", "attach", "chem-201"]).0, 0);

    let (code, wf_txt, _) = run(&["workflow", "lab-cli", "--write-notes"]);
    assert_eq!(code, 0);
    assert!(wf_txt.contains("Wrote concept notes:"));
    assert_ne!(run(&["workflow", "no-such-job"]).0, 0);

    assert_eq!(
        run(&["course", "remember", "chem-201", "--job", "lab-cli"]).0,
        0
    );
    assert_ne!(run(&["course", "remember", "chem-201"]).0, 0);

    assert!(run(&["status"]).1.contains("lab-cli"));
    assert!(run(&["status", "--json"]).1.contains("lab-cli"));
    assert!(run(&["status", "lab-cli"]).1.contains("lab-cli"));
    assert!(
        run(&["status", "lab-cli", "--json"])
            .1
            .contains("effective_level")
    );
    let layout = data.job("lab-cli").expect("job layout");
    fs::write(
        layout.draft_dir().join("full-draft.md"),
        "## Density\n\nAluminum has a density of 2.7 g/cm^3 [S1].\n",
    )
    .expect("write draft");
    let (code, check_json, _) = run(&["check", "lab-cli", "--json"]);
    assert_eq!(code, 0);
    assert!(check_json.contains("citation_support"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn cli_check_and_subcommand_help_paths() {
    let data = temp_data_dir("cli-check-help");
    let root_arg = data.root().to_string_lossy().into_owned();
    let run = |args: &[&str]| run_cli_in(&root_arg, args);

    for sub in ["course", "workflow", "check", "eval", "status", "research"] {
        let (code, out, _) = run(&[sub, "--help"]);
        assert_eq!(code, 0, "help for {sub}");
        assert_ne!(out.trim(), "");
    }

    let (code, m_out, _) = run(&["check", "--math", "1356 / 500"]);
    assert_eq!(code, 0);
    assert!(m_out.contains("339/125"));
    assert!(
        run(&["check", "--math", "1356 / 500", "--json"])
            .1
            .contains("339/125")
    );
    assert_ne!(run(&["check", "--math", "1 / 0"]).0, 0);
    assert_eq!(
        run(&[
            "check",
            "--equation",
            "3x + 5 = 2x - 11",
            "--var",
            "x",
            "--value",
            "-16",
            "--json",
        ])
        .0,
        0
    );
    assert_ne!(
        run(&[
            "check",
            "--equation",
            "1 / (x - 2) = 1",
            "--var",
            "x",
            "--value",
            "2",
            "--forbid",
            "2",
        ])
        .0,
        0
    );
    assert_eq!(
        run(&[
            "check",
            "--value",
            "2.7",
            "--unit",
            "g/cm^3",
            "--expected",
            "2.712",
            "--sig-figs",
            "2",
            "--json",
        ])
        .0,
        0
    );
    assert_ne!(
        run(&[
            "check",
            "--value",
            "2.712",
            "--unit",
            "g/cm^3",
            "--expected",
            "2.712",
            "--sig-figs",
            "2",
        ])
        .0,
        0
    );
    assert_ne!(run(&["check"]).0, 0);

    let _ = fs::remove_dir_all(data.root());
}
