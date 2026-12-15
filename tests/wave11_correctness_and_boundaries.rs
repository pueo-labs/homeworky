//! Wave 11 correctness and trust-boundary regression tests:
//! - Issue #10: verified retention metadata identity and atomic lock recheck on `prune --apply`
//! - Issue #11: prior examples never override the current assignment rubric; order-independent
//!   conflict surfacing across authoritative current sources
//! - Issue #12: evidence-grounded `handoff.md` reporting actual QA coverage without overclaiming
//! - Issue #14: exact rational numeric quiz oracle, metamorphic equivalence, contradiction
//!   rejection, unit policy, and explicit `NeedsReview` abstention

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{ClaimCheck, QaReport, RubricAssessment, RubricRating};
use homeworky::quiz::{
    AnswerGrade, ExactRational, NumericAnswerContract, QuestionKind, QuizBank, QuizQuestion,
    grade_response, run_interactive_quiz,
};
use homeworky::retention::{
    JobMeta, SECS_PER_DAY, prune_apply, prune_apply_with_hook, prune_dry_run, refresh_job_meta,
    set_job_pinned_at,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave11-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn fnv1a_file(path: &Path) -> u64 {
    let bytes = fs::read(path).expect("read sentinel");
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn sample_profile(id: &str) -> Profile {
    Profile {
        id: id.into(),
        name: "Jordan Patel".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Civics 10".into()),
        ..Profile::default()
    }
}

fn seed_job_meta(data: &DataDir, dir_name: &str, meta_job_id: &str, ts: u64, pinned: bool) {
    let job = data.job(dir_name).expect("job");
    job.create_work_tree().expect("work");
    let mut meta = JobMeta::new(meta_job_id, ts);
    meta.pinned = pinned;
    meta.write_to_job(&job).expect("write meta");
}

#[test]
fn issue10_prune_refuses_missing_mismatched_and_corrupt_metadata() {
    let data = temp_data_dir("issue10-meta");
    data.ensure_base_dirs().expect("base dirs");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let profile_path = data.profiles_dir().join("p1.json");
    let output_sentinel = data.output_root().join("expired-ok").join("deliverable.md");
    fs::create_dir_all(output_sentinel.parent().expect("parent")).expect("mkdir output");
    fs::write(&output_sentinel, "permanent finished output").expect("write output");
    let unrelated = data.root().join("unrelated-sentinel.txt");
    fs::write(&unrelated, "untouched sibling file").expect("write unrelated");

    let (h_prof, h_out, h_unrel) = (
        fnv1a_file(&profile_path),
        fnv1a_file(&output_sentinel),
        fnv1a_file(&unrelated),
    );
    let now = 300 * SECS_PER_DAY;
    let old_ts = 10 * SECS_PER_DAY;

    let legacy_dir = data.work_root().join("legacy-no-meta");
    fs::create_dir_all(&legacy_dir).expect("legacy");
    fs::write(legacy_dir.join("notes.txt"), "legacy work").expect("legacy file");
    seed_job_meta(&data, "dir-actual", "different-id", old_ts, false);
    let corrupt = data.job("corrupt-meta").expect("corrupt");
    corrupt.create_work_tree().expect("work");
    fs::write(corrupt.meta_path(), "{broken json").expect("corrupt");
    seed_job_meta(&data, "expired-ok", "expired-ok", old_ts, false);
    seed_job_meta(&data, "pinned-ctrl", "pinned-ctrl", old_ts, true);
    seed_job_meta(&data, "fresh-ctrl", "fresh-ctrl", 290 * SECS_PER_DAY, false);

    let preview = prune_dry_run(&data, now, None).expect("dry run");
    assert_eq!(preview.would_prune.len(), 1);
    assert!(preview.refused.iter().any(|r| r.path == legacy_dir));
    assert!(
        preview
            .refused
            .iter()
            .any(|r| r.reason.contains("mismatch"))
    );

    let applied = prune_apply(&data, now, None).expect("apply");
    assert_eq!(applied.deleted.len(), 1);
    assert_eq!(applied.deleted[0].job_id, "expired-ok");
    assert!(!data.work_root().join("expired-ok").exists());
    assert!(legacy_dir.is_dir());
    assert!(data.work_root().join("dir-actual").is_dir());
    assert!(corrupt.work_dir().is_dir());
    assert!(data.work_root().join("pinned-ctrl").is_dir());
    assert!(data.work_root().join("fresh-ctrl").is_dir());
    assert_eq!(fnv1a_file(&profile_path), h_prof);
    assert_eq!(fnv1a_file(&output_sentinel), h_out);
    assert_eq!(fnv1a_file(&unrelated), h_unrel);

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue10_prune_apply_rechecks_eligibility_after_interleaved_pin_or_refresh() {
    let data = temp_data_dir("issue10-race");
    data.ensure_base_dirs().expect("base dirs");
    let now = 300 * SECS_PER_DAY;
    let old_ts = 10 * SECS_PER_DAY;

    seed_job_meta(&data, "race-pin", "race-pin", old_ts, false);
    seed_job_meta(&data, "race-refresh", "race-refresh", old_ts, false);
    seed_job_meta(&data, "still-expired", "still-expired", old_ts, false);

    let applied = prune_apply_with_hook(&data, now, None, |job_id| match job_id {
        "race-pin" => {
            set_job_pinned_at(&data, "race-pin", true, now).expect("pin during race");
        }
        "race-refresh" => {
            refresh_job_meta(&data, "race-refresh", now - 60).expect("refresh during race");
        }
        _ => {}
    })
    .expect("prune apply with hook");

    assert_eq!(applied.deleted.len(), 1);
    assert_eq!(applied.deleted[0].job_id, "still-expired");
    assert!(data.work_root().join("race-pin").is_dir());
    assert!(data.work_root().join("race-refresh").is_dir());
    assert!(
        applied
            .failed
            .iter()
            .any(|f| f.reason.contains("eligibility changed") && f.reason.contains("pinned"))
    );
    assert!(
        applied
            .failed
            .iter()
            .any(|f| f.reason.contains("eligibility changed") && f.reason.contains("refreshed"))
    );

    let second = prune_apply(&data, now, None).expect("second apply");
    assert_eq!(second.deleted.len(), 0);
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue11_prior_example_never_overrides_current_rubric_in_either_order() {
    let data = temp_data_dir("issue11-prior");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };

    let older_sample = "\
Prior Example Essay (for reference only)
Write a 1000 word essay formatted in MLA style.
Rubric:
| Criterion | Weight | Description |
| --- | --- | --- |
| Legacy Narrative | 100% | Older sample criterion that must not govern |
";
    let current_rubric = "\
# Civic Transit Policy Brief
Write a 600 word essay using APA citations.
1. Evaluate municipal bus rapid transit ridership gains.
2. Address capital cost counterarguments.
Rubric:
| Criterion | Weight | Description |
| --- | --- | --- |
| Policy Evidence | 60% | Grounded in APA citations |
| Fiscal Tradeoffs | 40% | Evaluates retrofit costs |
";

    let res_a = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "order-a".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "prior-sample.txt".into(),
                    content: older_sample.into(),
                },
                IntakeSource::PastedText {
                    label: "current-rubric.txt".into(),
                    content: current_rubric.into(),
                },
            ],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("order A");
    let res_b = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "order-b".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "current-rubric.txt".into(),
                    content: current_rubric.into(),
                },
                IntakeSource::PriorExampleText {
                    label: "prior-sample.txt".into(),
                    content: older_sample.into(),
                },
            ],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("order B");

    for res in [&res_a, &res_b] {
        assert_eq!(
            res.requirements.format_rules.citation_style.as_deref(),
            Some("APA")
        );
        assert_eq!(res.requirements.format_rules.word_count_max, Some(600));
        assert_eq!(
            res.requirements.rubric_source.as_deref(),
            Some("current-rubric.txt")
        );
        let names: Vec<&str> = res
            .requirements
            .rubric
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names, vec!["Policy Evidence", "Fiscal Tradeoffs"]);
        assert!(
            !res.requirements
                .open_gaps
                .iter()
                .any(|g| g.field.ends_with("_conflict"))
        );
    }
    assert_eq!(
        res_a.requirements.format_rules,
        res_b.requirements.format_rules
    );
    assert_eq!(res_a.requirements.rubric, res_b.requirements.rubric);
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue11_conflicting_current_sources_surface_identical_gaps_and_control_passes() {
    let data = temp_data_dir("issue11-conflict");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };

    let current_v1 = "\
# Climate Policy Essay
Write a 600 word essay in APA style.
1. Evaluate solar storage adoption.
Rubric:
| Criterion | Weight | Description |
| --- | --- | --- |
| Policy Evidence | 100% | APA citations required |
";
    let current_v2 = "\
# Climate Policy Essay
Write a 1000 word essay in MLA style.
1. Evaluate solar storage adoption.
Rubric:
| Criterion | Weight | Description |
| --- | --- | --- |
| Historical Framing | 100% | MLA archival citations |
";

    let conf_ab = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "conflict-ab".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "handout-v1.txt".into(),
                    content: current_v1.into(),
                },
                IntakeSource::PastedText {
                    label: "handout-v2.txt".into(),
                    content: current_v2.into(),
                },
            ],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("conflict AB");
    let conf_ba = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "conflict-ba".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "handout-v2.txt".into(),
                    content: current_v2.into(),
                },
                IntakeSource::PastedText {
                    label: "handout-v1.txt".into(),
                    content: current_v1.into(),
                },
            ],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("conflict BA");

    for conf in [&conf_ab, &conf_ba] {
        assert_eq!(conf.requirements.rubric.len(), 0);
        assert_eq!(conf.requirements.format_rules.citation_style, None);
        assert_eq!(conf.requirements.format_rules.word_count_max, None);
        assert!(
            conf.requirements
                .open_gaps
                .iter()
                .any(|g| g.field == "rubric_conflict")
        );
        assert!(
            conf.requirements
                .open_gaps
                .iter()
                .any(|g| g.field == "citation_style_conflict")
        );
        assert!(
            conf.requirements
                .open_gaps
                .iter()
                .any(|g| g.field == "length_conflict")
        );
    }
    assert_eq!(
        conf_ab.requirements.open_gaps,
        conf_ba.requirements.open_gaps
    );
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue11_complementary_current_sources_have_no_conflicts() {
    let data = temp_data_dir("issue11-control");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };

    let control = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "no-conflict".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "prompt.txt".into(),
                    content: "# Energy Brief\nWrite a 600 word essay in APA style.\n1. Analyze grid storage.\n".into(),
                },
                IntakeSource::PastedText {
                    label: "rubric.txt".into(),
                    content: "Use APA format (600 words).\n| Criterion | Weight | Description |\n| --- | --- | --- |\n| Analysis | 100% | Rigorous evidence |\n".into(),
                },
            ],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("control");
    assert_eq!(
        control.requirements.format_rules.citation_style.as_deref(),
        Some("APA")
    );
    assert_eq!(control.requirements.format_rules.word_count_max, Some(600));
    assert_eq!(control.requirements.rubric.len(), 1);
    assert!(
        !control
            .requirements
            .open_gaps
            .iter()
            .any(|g| g.field.ends_with("_conflict"))
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue12_worksheet_without_qa_delivers_honest_handoff() {
    let data = temp_data_dir("issue12-ws");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };

    let ws = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "worksheet-no-qa".into(),
            sources: vec![IntakeSource::PastedText {
                label: "worksheet.txt".into(),
                content: "Algebra Worksheet\nFill in the blanks below.\nName: ____ Date: ____\n1. Solve 2x + 4 = 14\n2. Solve 3y - 6 = 9\n".into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("worksheet intake");
    fs::write(
        ws.layout.draft_dir().join("full-draft.md"),
        "T1: x = 5\nT2: y = 5\n",
    )
    .expect("write draft");
    let bind = ProfileBind::read_from_job(&ws.layout).expect("bind");
    let deliv = run_voice_and_deliver(
        &ws.layout,
        &ws.requirements,
        &bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver worksheet");
    assert!(deliv.deliverable_path.is_file());
    let handoff = fs::read_to_string(&deliv.handoff_path).expect("handoff");
    assert!(handoff.contains("QA was not run"));
    assert!(!handoff.to_ascii_lowercase().contains("counterargument"));
    assert!(!handoff.contains("Lesson 1"));
    assert!(!handoff.contains("anchoring each requirement to your stored sources"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue12_essay_unresolved_citations_and_checked_positive_control() {
    let data = temp_data_dir("issue12-essay");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };
    let prompt = "# Coastal Wetlands Essay\nWrite a 400 word essay.\n1. Explain storm surge reduction.\nRubric:\n| Criterion | Weight | Description |\n| --- | --- | --- |\n| Evidence | 100% | Verified citations |\n";

    let essay = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "essay-unresolved".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: prompt.into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("essay intake");
    fs::write(
        essay.layout.draft_dir().join("full-draft.md"),
        "## Storm Surge\n\nWetlands buffer waves by 40 percent [S9].\n",
    )
    .expect("draft");
    let qa_bad = QaReport {
        schema_version: 1,
        job_id: "essay-unresolved".into(),
        word_count: 10,
        estimated_pages: 1,
        length_ok: false,
        unresolved_citations: vec!["[S9]".into()],
        unused_sources: Vec::new(),
        missing_headings: Vec::new(),
        header_fields_ok: true,
        stock_phrasing_hits: Vec::new(),
        rubric_assessments: vec![RubricAssessment {
            criterion_id: "R1".into(),
            criterion_name: "Evidence".into(),
            rating: RubricRating::Partly,
            evidence: "Cites unresolved [S9]".into(),
            critique: Some("Replace unresolved [S9].".into()),
        }],
        claims_to_verify: vec![ClaimCheck {
            statement: "Wetlands buffer waves by 40 percent [S9].".into(),
            source_ids: vec!["S9".into()],
        }],
        level_plausibility_note: "Matches grade-10".into(),
        deterministic_ok: false,
    };
    let bind_bad = ProfileBind::read_from_job(&essay.layout).expect("bind");
    let bad_deliv = run_voice_and_deliver(
        &essay.layout,
        &essay.requirements,
        &bind_bad,
        Some(&qa_bad),
        1,
        &VoiceOptions::default(),
    )
    .expect("deliver bad");
    let bad_handoff = fs::read_to_string(&bad_deliv.handoff_path).expect("handoff");
    assert!(bad_handoff.contains("[S9]"));
    assert!(bad_handoff.contains("incomplete"));
    assert!(bad_handoff.contains("Length check flagged"));
    assert!(!bad_handoff.contains("anchoring each requirement to your stored sources"));
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue12_checked_positive_control_names_criteria_without_claiming_grade() {
    let data = temp_data_dir("issue12-pos");
    let profile = sample_profile("p1");
    ProfileStore::new(&data).save(&profile).expect("save");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };
    let prompt = "# Coastal Wetlands Essay\nWrite a 400 word essay.\n1. Explain storm surge reduction.\nRubric:\n| Criterion | Weight | Description |\n| --- | --- | --- |\n| Evidence | 100% | Verified citations |\n";

    let pos = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "essay-checked".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: prompt.into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("positive intake");
    append_source_record(
        &pos.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "NOAA Wetlands Brief".into(),
            url_or_citation: "noaa-brief.txt".into(),
            retrieved_at_epoch_secs: 1_765_000_000,
            route: "user".into(),
            excerpt: "Coastal marshes attenuate storm surge heights.".into(),
            stored_path: "research/reading-01.md".into(),
        },
    )
    .expect("append source");
    fs::write(
        pos.layout.draft_dir().join("full-draft.md"),
        "## Storm Surge\n\nCoastal marshes attenuate storm surge heights [S1].\n",
    )
    .expect("draft");
    let qa_pos = QaReport {
        schema_version: 1,
        job_id: "essay-checked".into(),
        word_count: 400,
        estimated_pages: 2,
        length_ok: true,
        unresolved_citations: Vec::new(),
        unused_sources: Vec::new(),
        missing_headings: Vec::new(),
        header_fields_ok: true,
        stock_phrasing_hits: Vec::new(),
        rubric_assessments: vec![RubricAssessment {
            criterion_id: "R1".into(),
            criterion_name: "Evidence".into(),
            rating: RubricRating::Met,
            evidence: "Cited [S1].".into(),
            critique: None,
        }],
        claims_to_verify: Vec::new(),
        level_plausibility_note: "Matches grade-10".into(),
        deterministic_ok: true,
    };
    let bind_pos = ProfileBind::read_from_job(&pos.layout).expect("bind");
    let pos_deliv = run_voice_and_deliver(
        &pos.layout,
        &pos.requirements,
        &bind_pos,
        Some(&qa_pos),
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver pos");
    let pos_handoff = fs::read_to_string(&pos_deliv.handoff_path).expect("handoff");
    assert!(pos_handoff.contains("R1 Evidence [met]"));
    assert!(pos_handoff.contains("not a grade or proof of truth"));
    assert!(pos_handoff.contains("0 unresolved citation tags"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue14_numeric_oracle_metamorphic_equivalences_and_contradictions() {
    let typed_12 = QuizQuestion {
        number: 1,
        kind: QuestionKind::NearTransfer,
        prompt: "What is 6 + 6?".into(),
        expected_answer: "12".into(),
        key_terms: vec!["12".into()],
        numeric_contract: Some(NumericAnswerContract::exact_integer(12)),
        explanation: "6 + 6 = 12.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    assert_eq!(
        grade_response(&typed_12, "not 12; my answer is 13"),
        AnswerGrade::Incorrect
    );
    assert_eq!(grade_response(&typed_12, "12"), AnswerGrade::Correct);
    assert_eq!(grade_response(&typed_12, "x = 12"), AnswerGrade::Correct);

    let untyped_12 = QuizQuestion {
        number: 2,
        kind: QuestionKind::NearTransfer,
        prompt: "What is 6 + 6?".into(),
        expected_answer: "12".into(),
        key_terms: vec!["12".into(), "sum".into(), "addition".into()],
        numeric_contract: None,
        explanation: "6 + 6 = 12.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    assert_ne!(
        grade_response(&untyped_12, "not 12; my answer is 13"),
        AnswerGrade::Correct
    );

    let half = ExactRational::new(1, 2).expect("1/2");
    let rational_q = QuizQuestion {
        number: 3,
        kind: QuestionKind::NearTransfer,
        prompt: "Express one half as an exact decimal or fraction.".into(),
        expected_answer: "0.5 (or 1/2)".into(),
        key_terms: vec!["0.5".into(), "1/2".into()],
        numeric_contract: Some(NumericAnswerContract::exact_rational(half)),
        explanation: "1/2 = 0.5.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    assert_eq!(grade_response(&rational_q, "0.5"), AnswerGrade::Correct);
    assert_eq!(grade_response(&rational_q, "0.500"), AnswerGrade::Correct);
    for k in [1_i128, 2, 3, 7, 19, -4] {
        let repr = format!("{}/{}", k, 2 * k);
        assert_eq!(grade_response(&rational_q, &repr), AnswerGrade::Correct);
    }
    assert_eq!(grade_response(&rational_q, "1/3"), AnswerGrade::Incorrect);

    let decimal_only = QuizQuestion {
        numeric_contract: Some(NumericAnswerContract {
            expected: half,
            allow_fraction: false,
            allow_decimal: true,
            required_unit: None,
        }),
        ..rational_q
    };
    assert_eq!(grade_response(&decimal_only, "0.5"), AnswerGrade::Correct);
    assert_eq!(grade_response(&decimal_only, "1/2"), AnswerGrade::Incorrect);
}

#[test]
fn issue14_numeric_oracle_units_abstention_and_interactive_agreement() {
    let half = ExactRational::new(1, 2).expect("1/2");
    let rational_q = QuizQuestion {
        number: 1,
        kind: QuestionKind::NearTransfer,
        prompt: "Express one half.".into(),
        expected_answer: "0.5".into(),
        key_terms: vec!["0.5".into()],
        numeric_contract: Some(NumericAnswerContract::exact_rational(half)),
        explanation: "1/2 = 0.5.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    let unit_q = QuizQuestion {
        number: 2,
        kind: QuestionKind::Apply,
        prompt: "How many meters is 50 cm?".into(),
        expected_answer: "0.5 m".into(),
        key_terms: vec!["0.5".into(), "m".into()],
        numeric_contract: Some(NumericAnswerContract {
            expected: half,
            allow_fraction: true,
            allow_decimal: true,
            required_unit: Some("m".into()),
        }),
        explanation: "50 cm = 0.5 m.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };

    assert_eq!(grade_response(&unit_q, "0.5 m"), AnswerGrade::Correct);
    assert_eq!(grade_response(&unit_q, "1/2 m"), AnswerGrade::Correct);
    assert_eq!(grade_response(&unit_q, "0.5m"), AnswerGrade::Correct);
    assert_eq!(grade_response(&unit_q, "0.5"), AnswerGrade::Incorrect);
    assert_eq!(grade_response(&unit_q, "0.5 cm"), AnswerGrade::Incorrect);

    assert_eq!(grade_response(&rational_q, "1/0"), AnswerGrade::Incorrect);
    assert_eq!(
        grade_response(&rational_q, "999999999999999999999999999999999999999999"),
        AnswerGrade::NeedsReview
    );
    assert_eq!(grade_response(&rational_q, "0,5"), AnswerGrade::NeedsReview);
    assert_eq!(
        grade_response(&rational_q, "1,234.5"),
        AnswerGrade::NeedsReview
    );
    assert_eq!(
        grade_response(&rational_q, "1.234,5"),
        AnswerGrade::NeedsReview
    );
    assert_eq!(
        grade_response(&rational_q, "maybe around 0.5 or possibly 0.6"),
        AnswerGrade::NeedsReview
    );
    assert_eq!(
        grade_response(&rational_q, "0.5 meters"),
        AnswerGrade::NeedsReview
    );

    let bank = QuizBank {
        job_id: "synth-math".into(),
        title: "Synthetic Quantities".into(),
        level: "grade-8".into(),
        tone: FunTone::Plain,
        questions: vec![rational_q, unit_q],
    };
    let mut input = Cursor::new(b"maybe 0.5\n0.5 m\n".as_slice());
    let mut output = Vec::new();
    let summary = run_interactive_quiz(
        &bank,
        &EducationLevel::Grade(8),
        None,
        &mut input,
        &mut output,
    )
    .expect("interactive quiz");
    let rendered = String::from_utf8(output).expect("utf8");
    assert_eq!(summary.attempted, 2);
    assert_eq!(summary.correct, 1);
    assert_eq!(summary.needs_review, 1);
    assert_eq!(summary.attempts[0].grade, AnswerGrade::NeedsReview);
    assert_eq!(summary.attempts[1].grade, AnswerGrade::Correct);
    assert!(rendered.contains("[needs_review]"));
    assert!(rendered.contains("[correct]"));
    assert!(rendered.contains("1 needs review"));
}
