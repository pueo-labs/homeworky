//! Wave 23 tests: A+ Student agentic workflow (7 habits, 8 assignment archetypes, study-first
//! `concept-notes.md`, multiple-choice verification with distractor elimination) and the 2026
//! Kindergarten-through-PhD multilingual multi-type examples & eval suite.

use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::eval::k_to_phd_eval_fixtures;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::{JsonValue, parse as parse_json};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::sources::{
    ProvidedReading, ResearchRequest, read_source_records, run_research_stage,
};
use homeworky::student_workflow::{
    AssignmentArchetype, StudentStepKind, build_concept_notes_from_sources,
    build_student_workflow_plan, classify_assignment_archetype, verify_multiple_choice_answer,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave23-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

#[test]
fn k_to_phd_2026_examples_span_levels_languages_archetypes_and_intake_cleanly() {
    let data = temp_data_dir("k-to-phd");
    let fixtures = k_to_phd_eval_fixtures();
    assert_eq!(fixtures.len(), 10);

    let mut languages = HashSet::new();
    let mut archetypes = HashSet::new();
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 15,
    };

    for fix in &fixtures {
        languages.insert(fix.language);
        let profile = Profile {
            id: fix.id.to_owned(),
            name: "Eval Learner".into(),
            level: fix.level.clone(),
            language: fix.language.to_owned(),
            locale: fix.locale.to_owned(),
            culture: fix.culture.to_owned(),
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: fix.id.to_owned(),
                sources: vec![IntakeSource::PastedText {
                    label: format!("{}.md", fix.id),
                    content: fix.prompt.to_owned(),
                }],
                explicit_date: Some("2026-12-15".into()),
                level_override: None,
                today,
            },
        )
        .expect("intake every K-to-PhD fixture");

        let arch = classify_assignment_archetype(&intake.requirements, fix.prompt);
        archetypes.insert(arch.as_str());
        let plan = build_student_workflow_plan(
            &intake.requirements,
            &intake.profile_bind,
            fix.prompt,
            &[],
        );
        assert_eq!(plan.steps.len(), 7);
        assert_eq!(plan.steps[0].kind, StudentStepKind::DecodeTask);
        assert_eq!(plan.steps[6].kind, StudentStepKind::FinalPolishAndDeliver);
        assert_ne!(plan.study_questions.len(), 0);

        match fix.id {
            "eval-k-en-worksheet" => {
                assert_eq!(arch, AssignmentArchetype::WorksheetFill);
                assert!(
                    plan.fast_path,
                    "Kindergarten worksheet uses direct fast path"
                );
            }
            "eval-g3-en-mcq-math" => {
                assert_eq!(arch, AssignmentArchetype::MultipleChoice);
                assert!(plan.fast_path);
            }
            "eval-g10-en-density-lab" => {
                assert_eq!(arch, AssignmentArchetype::ScienceLabReport);
                assert!(!plan.fast_path);
            }
            "eval-term-fr-maths-nsi"
            | "eval-bach-es-bolzano-code"
            | "eval-koukou2-ja-math-joho" => {
                assert_eq!(arch, AssignmentArchetype::ProofOrFormalReasoning);
            }
            "eval-phd-en-lit-review" => {
                assert_eq!(arch, AssignmentArchetype::LiteratureReviewOrCritique);
                assert!(!plan.fast_path);
            }
            _ => {}
        }
    }

    assert!(languages.contains("en"));
    assert!(languages.contains("fr"));
    assert!(languages.contains("es"));
    assert!(languages.contains("ja"));
    assert!(
        archetypes.len() >= 5,
        "expected >= 5 distinct archetypes across K-to-PhD suite, got {archetypes:?}"
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn student_workflow_builds_concept_notes_before_drafting_and_verifies_mcq_answers() {
    let data = temp_data_dir("student-notes-mcq");
    fs::create_dir_all(data.root()).expect("mkdir");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Custom("10th grade honors".into()),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "density-workflow".into(),
            sources: vec![IntakeSource::PastedText {
                label: "lab.md".into(),
                content: include_str!("../examples/05-grade10-density-lab-and-mcq-en.md").into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    let guide = data.root().join("lab-guide.md");
    fs::write(
        &guide,
        "# Lab Guide\n\n## Section 3.2: Metallic Density\nAluminum has a reference density of 2.7 g/cm^3 because of face-centered cubic packing. Density is defined as mass divided by volume (d = m / V). Warning: never report 4 significant figures unless the current rubric permits it.\n",
    )
    .expect("write guide");
    run_research_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                path: guide,
                title: "Chemistry Lab Guide".into(),
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![],
        },
    )
    .expect("research");

    let sources = read_source_records(&intake.layout.sources_path()).expect("sources");
    let notes = build_concept_notes_from_sources(&intake.layout, &intake.requirements, &sources)
        .expect("concept notes");
    assert_ne!(notes.source_locators.len(), 0);
    assert_ne!(notes.formulas_and_rules.len(), 0);
    assert_ne!(notes.exceptions_and_edge_cases.len(), 0);
    let notes_path = intake.layout.research_dir().join("concept-notes.md");
    assert!(notes_path.is_file());
    let notes_md = fs::read_to_string(&notes_path).expect("read notes");
    assert!(notes_md.contains("Exceptions, Edge Cases & Pitfalls to Watch"));

    // Verify `homeworky workflow density-workflow --write-notes --json` CLI integration.
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_cli(
        &[
            "--data-dir".into(),
            data.root().to_string_lossy().into_owned(),
            "workflow".into(),
            "density-workflow".into(),
            "--write-notes".into(),
            "--json".into(),
        ],
        &mut stdin,
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    let parsed = parse_json(&String::from_utf8_lossy(&stdout)).expect("workflow json");
    assert_eq!(
        parsed
            .get("workflow")
            .and_then(|w| w.get("archetype"))
            .and_then(JsonValue::as_str),
        Some("science_lab_report")
    );
    assert!(
        parsed
            .get("concept_notes_path")
            .and_then(JsonValue::as_str)
            .is_some()
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn multilingual_mcq_verifier_checks_option_justification_and_distractor_elimination() {
    let ok_en = verify_multiple_choice_answer(
        "Answer: B because 13.56 / 5.00 = 2.712 rounds to 2.7 g/cm^3 to 2 significant figures; option A is incorrect because it keeps 4 significant figures.",
        &['A', 'B', 'C', 'D'],
        Some('B'),
    );
    assert!(ok_en.is_verified());
    assert!(ok_en.eliminates_distractor);

    let ok_ja = verify_multiple_choice_answer(
        "正解: C。y'' = e^x > 0 がすべての実数で成り立つため下に凸です。",
        &['A', 'B', 'C', 'D'],
        Some('C'),
    );
    assert!(ok_ja.option_valid);
    assert_eq!(ok_ja.selected_option, Some('C'));

    let wrong = verify_multiple_choice_answer("Answer: A", &['A', 'B', 'C', 'D'], Some('B'));
    assert!(!wrong.is_verified());
    assert!(!wrong.option_valid);
}
