//! Wave 7 integration tests: Stage 9 delivery (compose + fill + optional retonr),
//! Quick lessons deterministic lint & planted-defect detection, opt-in Quiz me
//! (sheet + interactive + fun tone dial), local read-aloud script, retune, and resume.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::deliver::{
    PipelineRunOptions, RetuneScope, VoiceOptions, run_full_pipeline, run_retune,
};
use homeworky::fun::{FunTone, quiz_feedback_line, render_local_meme_card};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::quiz::{
    AnswerGrade, MIN_QUIZ_QUESTIONS, generate_quiz_bank, grade_response, render_quiz_sheet,
    run_interactive_quiz, save_quiz_session,
};
use homeworky::read_aloud::{ReadSlice, build_read_aloud_script};
use homeworky::retention::{now_epoch_secs, prune_dry_run};
use homeworky::retonr::{RETONR_LIMITS_QUOTE, RetonrRewriteOutcome};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind, find_in_path,
};
use homeworky::schema::Requirements;
use homeworky::study_guide::{generate_study_guide, lint_quick_lessons};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave7-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn cleanup(data: &DataDir) {
    let _ = fs::remove_dir_all(data.root());
}

struct MockDraftRoute {
    id: &'static str,
    host: &'static str,
}

impl RouteAdapter for MockDraftRoute {
    fn id(&self) -> &str {
        self.id
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let sys_lower = req.system.to_ascii_lowercase();
        let text = if sys_lower.contains("outline") {
            "# Outline\n\n## Core Analysis\n- Anchor claim to [S1]\n\n## Counterargument and Evidence\n- Weigh objections with [S1]\n".to_owned()
        } else if sys_lower.contains("polish") {
            // Preserve citations, quotes, and numbers identically so diff guard passes.
            req.user.clone()
        } else if sys_lower.contains("critique") || sys_lower.contains("rubric") {
            "Strong structure grounded in [S1]. Watch out for unsupported generalizations."
                .to_owned()
        } else if sys_lower.contains("pairwise") || sys_lower.contains("compare") {
            "{\"winner\":\"A\",\"reason\":\"Clearer structure and grounded citations\"}".to_owned()
        } else if sys_lower.contains("read-through") || sys_lower.contains("gaps") {
            "- Verify [S1] is connected explicitly to the thesis.\n".to_owned()
        } else if req.user.contains("3x + 7 = 22") {
            "## Problem Solutions\n\nT1: Subtract 7 from both sides of 3x + 7 = 22 to get 3x = 15, then divide by 3 to get x = 5 [S1].\n\nT2: Check by substitution: 3(5) + 7 = 22, which matches [S1].\n".to_owned()
        } else {
            "## Core Analysis\n\nUrban green roofs lower summer stormwater runoff by 45 percent in 2024 trials [S1]. \"Measured peak flow dropped sharply\" across monitored rooftops [S1].\n\n## Counterargument and Evidence\n\nCritics note upfront retrofit costs remain high for older buildings, yet multi-year drainage savings offset installation costs in dense districts [S1].\n".to_owned()
        };
        Ok(ModelReply {
            text,
            host: self.host.to_owned(),
            model: req.model.clone(),
            prompt_tokens: Some(120),
            completion_tokens: Some(90),
            finish_reason: Some("stop".into()),
        })
    }
}

fn setup_profile(
    data: &DataDir,
    id: &str,
    level: EducationLevel,
    language: &str,
    locale: &str,
) -> Profile {
    let profile = Profile {
        id: id.into(),
        name: "Alex Rivera".into(),
        level,
        language: language.into(),
        locale: locale.into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        ..Profile::default()
    };
    ProfileStore::new(data)
        .save(&profile)
        .expect("save profile");
    profile
}

#[test]
fn end_to_end_compose_essay_delivers_first_and_passes_quick_lessons_lint() {
    let data = temp_data_dir("essay");
    let profile = setup_profile(&data, "alex", EducationLevel::Grade(10), "en", "en-US");
    let brief = "Title: Urban Green Roofs Essay\nCourse: Environmental Science 201\nWrite a 1 to 2 page persuasive essay analyzing urban green roofs.\n1. Analyze stormwater runoff impacts.\n2. Address retrofit cost counterarguments.\nRubric:\n| Criterion | Points |\n| Evidence | 50 |\n| Counterargument | 50 |\n";

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "green-roofs".into(),
            sources: vec![IntakeSource::PastedText {
                label: "assignment.txt".into(),
                content: brief.into(),
            }],
            explicit_date: Some("2026-11-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");

    let writer = MockDraftRoute {
        id: "local-openai",
        host: "127.0.0.1:11434",
    };
    let judge = MockDraftRoute {
        id: "local-judge",
        host: "127.0.0.1:11434",
    };

    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "qwen3:30b".into()),
            judge: (&judge, "gemma4:26b".into()),
            versions: 2,
            max_loops: 1,
            voice: VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Chill,
            },
            resume: false,
        },
    )
    .expect("full pipeline");

    assert!(res.delivery.deliverable_path.is_file());
    assert!(res.delivery.study_guide_path.is_file());
    assert!(res.delivery.handoff_path.is_file());
    assert!(res.delivery.meta_path.is_file());
    assert!(res.delivery.receipt_path.is_file());
    assert_eq!(res.delivery.quick_lessons_lint.len(), 0);

    // Quiz me is NEVER created automatically inside output/ during default Stage 9 write.
    assert!(!intake.layout.output_dir().join("quiz.md").exists());
    assert!(!intake.layout.work_dir().join("quiz-session.json").exists());

    let deliverable = fs::read_to_string(&res.delivery.deliverable_path).expect("deliverable");
    assert!(deliverable.contains("Name: Alex Rivera"));
    assert!(deliverable.contains("Course: Environmental Science 201"));
    assert!(deliverable.contains("Date: 2026-11-15"));
    assert!(deliverable.contains("Draft to consider"));

    // deliverable-meta.json stays tiny and never copies full profile PII like culture/name.
    let meta = fs::read_to_string(&res.delivery.meta_path).expect("meta");
    assert!(meta.contains("deliverable.md"));
    assert!(!meta.contains("Alex Rivera"));

    // Study guide opens with Quick lessons (both sizes + click-to-show).
    let guide = fs::read_to_string(&res.delivery.study_guide_path).expect("guide");
    assert!(guide.contains("## Quick lessons"));
    assert!(guide.contains("### 2 minutes"));
    assert!(guide.contains("### 15 minutes"));
    assert!(guide.contains("<details><summary>Show answer</summary>"));
    assert!(guide.contains("[judgment]"));

    // Handoff contains retune hint and draft disclaimer.
    let handoff = fs::read_to_string(&res.delivery.handoff_path).expect("handoff");
    assert!(handoff.contains("homeworky retune green-roofs"));
    assert!(handoff.contains("draft to consider"));

    // Receipt records hosts, models, and retonr limits verbatim.
    let receipt = fs::read_to_string(&res.delivery.receipt_path).expect("receipt");
    assert!(receipt.contains("qwen3:30b"));
    assert!(receipt.contains("gemma4:26b"));
    assert!(receipt.contains(RETONR_LIMITS_QUOTE));

    // Resume skips completed earlier stages cleanly.
    let resumed = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "qwen3:30b".into()),
            judge: (&judge, "gemma4:26b".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: true,
        },
    )
    .expect("resume");
    assert!(resumed.resumed_skipped_stages.contains(&"research"));
    assert!(resumed.resumed_skipped_stages.contains(&"outline"));
    assert!(resumed.resumed_skipped_stages.contains(&"build"));

    // Prune dry-run never touches output/ even with 0-day retention.
    let prune = prune_dry_run(&data, now_epoch_secs() + 86_400 * 300, Some(1)).expect("prune");
    assert_eq!(prune.would_prune.len(), 1);
    assert!(res.delivery.deliverable_path.is_file());

    cleanup(&data);
}

#[test]
fn end_to_end_math_fill_worksheet_and_french_locale() {
    let data = temp_data_dir("math-fill");
    let profile = setup_profile(&data, "claire", EducationLevel::Grade(8), "fr", "fr-FR");
    let brief = "Algebra Worksheet\nFill in the blanks below and show your work.\nName: ___________  Date: ___________\n1. Solve for x: 3x + 7 = 22\n2. Check your solution by substitution.\n";

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "algebra-fill".into(),
            sources: vec![IntakeSource::PastedText {
                label: "worksheet.txt".into(),
                content: brief.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");

    let writer = MockDraftRoute {
        id: "local-openai",
        host: "127.0.0.1:11434",
    };
    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "gemma4:e2b".into()),
            judge: (&writer, "gemma4:e2b".into()),
            versions: 1,
            max_loops: 0,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect("math fill run");

    assert!(intake.layout.output_dir().join("original.txt").is_file());
    assert!(intake.layout.output_dir().join("answers.json").is_file());
    assert!(intake.layout.output_dir().join("filled-draft.md").is_file());
    assert_eq!(res.delivery.quick_lessons_lint.len(), 0);

    let guide = fs::read_to_string(&res.delivery.study_guide_path).expect("guide");
    let quick_lessons_only = guide.split("## Full study guide").next().unwrap_or(&guide);
    // Parallel math example uses French decimal comma and ClearSpeak `read as:`, never replays `3x + 7 = 22`.
    assert!(quick_lessons_only.contains("read as:"));
    assert!(quick_lessons_only.contains("4,5"));
    assert!(!quick_lessons_only.contains("3x + 7 = 22"));

    // Read-aloud script replaces raw formulas with spoken gloss and inserts pause before check answers.
    let segs_2m = build_read_aloud_script(&guide, ReadSlice::TwoMinutes);
    assert!(
        segs_2m
            .iter()
            .any(|s| s.text.contains("four n plus six equals twenty six"))
    );
    assert!(!segs_2m.iter().any(|s| s.text.contains("4n + 6 = 26")));

    let segs_15m = build_read_aloud_script(&guide, ReadSlice::FifteenMinutes);
    assert!(
        segs_15m
            .iter()
            .any(|s| s.text.contains("Pause here") && s.pause_after_ms >= 3_000)
    );

    cleanup(&data);
}

#[test]
fn quick_lessons_lint_catches_every_planted_defect() {
    let data = temp_data_dir("lint-defects");
    let profile = setup_profile(&data, "kid", EducationLevel::Grade(2), "fr", "fr-FR");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "math-defects".into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content: "Math Worksheet\nFill in the blanks:\n1. Solve for x: 3x + 7 = 22\n"
                    .into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");

    // Clean generated guide passes with 0 lint issues even at grade-2 + fr-FR.
    let clean = generate_study_guide(&reqs, &bind, &[], "## Work\nDone.", None, FunTone::Chill);
    assert_eq!(lint_quick_lessons(&clean, &bind, &reqs).len(), 0);

    // Planted defects: over budget, missing click-to-show, table, emoji, streak phrase,
    // raw formula without gloss, replays job equation, and US decimal in fr-FR.
    let filler = "word ".repeat(230);
    let broken = format!(
        "# Study Guide\n\n## Quick lessons\n\n### 2 minutes\n1. Only one lesson {filler}\nKeep your streak alive! Two-sigma gains! \u{1F680}\n| Col A | Col B |\nSolve 3x + 7 = 22 and value 4.5 now.\n\n### 15 minutes\n1. Missing hidden answer check.\n"
    );
    let issues = lint_quick_lessons(&broken, &bind, &reqs);
    let rules: Vec<&str> = issues.iter().map(|i| i.rule).collect();
    assert!(rules.contains(&"lesson_count"), "got {rules:?}");
    assert!(rules.contains(&"two_min_over_budget"), "got {rules:?}");
    assert!(rules.contains(&"missing_click_to_show"), "got {rules:?}");
    assert!(rules.contains(&"visual_only_content"), "got {rules:?}");
    assert!(rules.contains(&"emoji_forbidden"), "got {rules:?}");
    assert!(rules.contains(&"forbidden_phrase"), "got {rules:?}");
    assert!(rules.contains(&"formula_missing_gloss"), "got {rules:?}");
    assert!(rules.contains(&"math_replays_job_problem"), "got {rules:?}");
    assert!(rules.contains(&"locale_decimal_mismatch"), "got {rules:?}");

    cleanup(&data);
}

#[test]
fn opt_in_quiz_me_generates_twenty_plus_questions_and_saves_only_inside_work_job() {
    let data = temp_data_dir("quiz");
    let profile = setup_profile(&data, "sam", EducationLevel::Undergraduate, "en", "en-US");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "book-report".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Book Report on The Giver\nWrite a 500 word book report analyzing theme and character change.\n1. Analyze one turning point chapter.\n2. Connect passage to the novel's theme.\n".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");

    let bank = generate_quiz_bank(
        "book-report",
        &reqs,
        &bind,
        &[],
        "## Theme Analysis\nJonas changes when he receives memories.\n\n## Alternate Reading\nSome readers view the community as stable.\n",
        FunTone::Hype,
    );
    assert!(bank.questions.len() >= MIN_QUIZ_QUESTIONS);
    assert!(bank.questions.last().is_some_and(|q| q.is_boss));

    // Plain tone sheet hides answers in click-to-show without ASCII hype cards.
    let plain_bank = generate_quiz_bank("book-report", &reqs, &bind, &[], "", FunTone::Plain);
    let plain_sheet = render_quiz_sheet(&plain_bank, bind.effective_level());
    assert!(plain_sheet.contains("<details><summary>Show answer</summary>"));
    assert!(!plain_sheet.contains("[ COMBO HYPE ]"));

    // Interactive session supports answers, skip, and early stop; saves ONLY in work/<job-id>/.
    let mut input = Cursor::new(b"theme character passage\nskip\nstop\n".as_slice());
    let mut out = Vec::new();
    let summary =
        run_interactive_quiz(&bank, bind.effective_level(), Some(5), &mut input, &mut out)
            .expect("interactive");
    assert_eq!(summary.attempted, 2);
    assert_eq!(summary.skipped, 1);

    let saved = save_quiz_session(&intake.layout, &summary).expect("save quiz session");
    assert!(saved.starts_with(intake.layout.work_dir()));
    assert!(
        !intake
            .layout
            .output_dir()
            .join("quiz-session.json")
            .exists()
    );

    // Sanity check fun module grading & cards across tones/levels.
    assert_eq!(
        grade_response(&bank.questions[0], "skip"),
        AnswerGrade::Skipped
    );
    assert_ne!(
        render_local_meme_card(FunTone::Unhinged, &EducationLevel::Grade(9), "Test"),
        ""
    );
    assert_eq!(
        render_local_meme_card(FunTone::Plain, &EducationLevel::Grade(9), "Test"),
        ""
    );
    assert!(
        quiz_feedback_line(FunTone::Chill, &EducationLevel::Phd, true, 1, true)
            .contains("Reviewer")
    );

    cleanup(&data);
}

#[test]
fn retune_reruns_only_affected_stages_and_archives_prior_versions() {
    let data = temp_data_dir("retune");
    let profile = setup_profile(&data, "maya", EducationLevel::Grade(11), "en", "en-US");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "retune-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Title: Solar Storage Policy Brief\nWrite a 500 word policy brief.\n1. Explain battery storage costs.\n2. Address grid reliability.\n".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");

    let writer = MockDraftRoute {
        id: "local-openai",
        host: "127.0.0.1:11434",
    };
    let initial = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "qwen3:30b".into()),
            judge: (&writer, "gemma4:26b".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect("initial run");
    let original_deliverable =
        fs::read_to_string(&initial.delivery.deliverable_path).expect("orig");

    // 1. Study-guide-only retune does NOT touch deliverable.md and archives into retune-01.
    assert_eq!(
        RetuneScope::classify("make the quick lessons plain tone"),
        RetuneScope::StudyGuideOnly
    );
    let r1 = run_retune(
        &intake.layout,
        "make the quick lessons plain tone",
        None,
        None,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("study-guide retune");
    assert_eq!(r1.scope, RetuneScope::StudyGuideOnly);
    assert_eq!(r1.rerun_stages, vec!["study-guide", "handoff"]);
    assert!(r1.archive_dir.join("study-guide.md").is_file());
    assert_eq!(
        fs::read_to_string(&initial.delivery.deliverable_path).expect("unchanged"),
        original_deliverable
    );

    // 2. Content retune reruns Stages 5..=9 and archives into retune-02.
    let r2 = run_retune(
        &intake.layout,
        "add stronger counterargument on winter storage",
        Some((&writer, "qwen3:30b")),
        Some((&writer, "gemma4:26b")),
        &VoiceOptions::default(),
    )
    .expect("content retune");
    assert_eq!(r2.scope, RetuneScope::DraftAndQa);
    assert_eq!(
        r2.rerun_stages,
        vec!["refine", "loop", "qa", "polish", "voice"]
    );
    assert!(r2.archive_dir.join("deliverable.md").is_file());

    let log = fs::read_to_string(intake.layout.retune_path()).expect("retune.jsonl");
    assert_eq!(log.lines().count(), 2);

    verify_cli_quiz_and_read(&data, "retune-job");

    cleanup(&data);
}

fn verify_cli_quiz_and_read(data: &DataDir, job_id: &str) {
    let data_arg = data.root().to_string_lossy().into_owned();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(
        &[
            "--data-dir".into(),
            data_arg.clone(),
            "quiz".into(),
            job_id.into(),
            "--sheet".into(),
            "--tone".into(),
            "plain".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    let sheet_text = String::from_utf8(stdout).expect("utf8");
    assert!(sheet_text.contains("20. "));

    let mut read_out = Vec::new();
    let mut read_err = Vec::new();
    let rcode = cli::run(
        &[
            "--data-dir".into(),
            data_arg,
            "read".into(),
            job_id.into(),
            "--2m".into(),
            "--script".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut read_out,
        &mut read_err,
    );
    assert_eq!(rcode, 0, "stderr: {}", String::from_utf8_lossy(&read_err));
    assert!(String::from_utf8_lossy(&read_out).contains("[pause="));
}

#[test]
fn live_retonr_refusal_falls_back_to_slow_path_verbatim_when_installed() {
    let Some(retonr_bin) = find_in_path("retonr") else {
        // Not installed on every CI image; contract is unit-tested in src/retonr.rs.
        return;
    };
    let data = temp_data_dir("live-retonr");
    let profile = setup_profile(&data, "lee", EducationLevel::Undergraduate, "en", "en-US");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "retonr-live".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Short Essay\nWrite 300 words on urban heat islands.\n1. Explain causes.\n".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 11,
                day: 15,
            },
        },
    )
    .expect("intake");

    let writer = MockDraftRoute {
        id: "local-openai",
        host: "127.0.0.1:11434",
    };
    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "gemma4:e2b".into()),
            judge: (&writer, "gemma4:e2b".into()),
            versions: 1,
            max_loops: 0,
            voice: VoiceOptions {
                retonr_binary: Some(retonr_bin),
                export_docx: false,
                fun_tone: FunTone::Chill,
            },
            resume: false,
        },
    )
    .expect("run with live retonr");

    assert!(res.delivery.deliverable_path.is_file());
    assert!(matches!(
        res.delivery.retonr_outcome,
        Some(RetonrRewriteOutcome::PolicyRefusal { .. } | RetonrRewriteOutcome::Accepted { .. })
    ));
    let receipt = fs::read_to_string(&res.delivery.receipt_path).expect("receipt");
    assert!(receipt.contains(RETONR_LIMITS_QUOTE));

    cleanup(&data);
}
