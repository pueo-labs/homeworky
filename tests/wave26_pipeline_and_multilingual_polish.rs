//! Wave 26 tests: automatic Study-First `concept-notes.md` generation & injection,
//! primary vs. model-note source tiering in retrieved passages, multilingual intake
//! headers (French, Spanish, Japanese) with zero spurious length gaps on `Both`-mode
//! problem sets, and tailored STEM/Lab/Research `WorkGenre` + Quick Lessons linting.

use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::fun::FunTone;
use homeworky::helpers::{extract_course_and_unit, extract_due_date, extract_expected_level};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::passages::{PassageRef, format_passage_context};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::SourceKind;
use homeworky::study_guide::{WorkGenre, generate_study_guide, lint_quick_lessons};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave26-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

struct RecordingMockAdapter {
    prompts: Mutex<Vec<String>>,
}

impl RecordingMockAdapter {
    fn new() -> Self {
        Self {
            prompts: Mutex::new(Vec::new()),
        }
    }
}

impl RouteAdapter for RecordingMockAdapter {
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
        if let Ok(mut guard) = self.prompts.lock() {
            guard.push(format!("SYS:\n{}\nUSER:\n{}", req.system, req.user));
        }
        let text = if req.system.contains("structured Markdown outline") {
            "# Outline\n\n## Density Calculations [T1]\n- Compute aluminum and copper densities.\n\n## Summary Table [T2]\n- Tabulate results.\n".to_owned()
        } else if req.system.contains("QA reviewer") {
            "All rubric criteria addressed cleanly.".to_owned()
        } else {
            "Aluminum density is 2.7 g/cm^3 due to face-centered cubic atomic packing [S1]."
                .to_owned()
        };
        Ok(ModelReply {
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            text,
            prompt_tokens: Some(120),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn multilingual_headers_and_both_mode_suppress_spurious_length_gap() {
    let fr = "\
Cours: Mathematiques et NSI
Chapitre: Recurrence et Recursivite
Niveau: lycee terminale
Date limite: 20 decembre 2026
";
    assert_eq!(
        extract_course_and_unit(fr),
        (
            Some("Mathematiques et NSI".into()),
            Some("Recurrence et Recursivite".into())
        )
    );
    assert_eq!(extract_due_date(fr), Some("20 decembre 2026".into()));
    assert_eq!(
        extract_expected_level(fr),
        Some(EducationLevel::Custom("lycee terminale".into()))
    );

    let es = "\
Asignatura: Matematicas II
Tema: Teorema de Bolzano
Nivel: 2o de Bachillerato
Fecha limite: 22 de diciembre de 2026
";
    assert_eq!(
        extract_course_and_unit(es),
        (
            Some("Matematicas II".into()),
            Some("Teorema de Bolzano".into())
        )
    );
    assert_eq!(extract_due_date(es), Some("22 de diciembre de 2026".into()));
    assert_eq!(
        extract_expected_level(es),
        Some(EducationLevel::Custom("2o de Bachillerato".into()))
    );

    let ja = "\
科目：数学B・情報I
単元：数学的帰納法
学年：高校2年生
提出期限：2026年12月24日
";
    assert_eq!(
        extract_course_and_unit(ja),
        (Some("数学B・情報I".into()), Some("数学的帰納法".into()))
    );
    assert_eq!(extract_due_date(ja), Some("2026年12月24日".into()));
    assert_eq!(
        extract_expected_level(ja),
        Some(EducationLevel::Custom("高校2年生".into()))
    );

    // OutputMode::Both numbered problem sets should NOT ask for an essay word count.
    let data = temp_data_dir("both-no-length-gap");
    let profile = Profile {
        id: "yuki".into(),
        name: "Yuki Sato".into(),
        level: EducationLevel::Custom("高校2年生".into()),
        language: "ja".into(),
        locale: "ja-JP".into(),
        culture: "JP".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "ja-both".into(),
            sources: vec![IntakeSource::PastedText {
                label: "ja.md".into(),
                content: include_str!("../examples/08-koukou2-suugaku-jouhou-ja.md").into(),
            }],
            explicit_date: Some("2026年12月15日".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    assert!(
        !intake
            .requirements
            .open_gaps
            .iter()
            .any(|g| g.field == "length"),
        "numbered Both-mode problem set should not emit a spurious length gap: {:?}",
        intake.requirements.open_gaps
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn multilingual_work_genre_and_tailored_study_guides_pass_lint() {
    let data = temp_data_dir("genres");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 15,
    };

    let cases: &[(&str, &str, &str, &str, WorkGenre)] = &[
        (
            "g10-lab",
            include_str!("../examples/05-grade10-density-lab-and-mcq-en.md"),
            "en",
            "en-US",
            WorkGenre::LabReport,
        ),
        (
            "fr-term",
            include_str!("../examples/06-lycee-terminale-maths-nsi-fr.md"),
            "fr",
            "fr-FR",
            WorkGenre::MathSet,
        ),
        (
            "es-bach",
            include_str!("../examples/07-bachillerato-analisis-y-codigo-es.md"),
            "es",
            "es-ES",
            WorkGenre::MathSet,
        ),
        (
            "ja-k2",
            include_str!("../examples/08-koukou2-suugaku-jouhou-ja.md"),
            "ja",
            "ja-JP",
            WorkGenre::MathSet,
        ),
        (
            "phd-lit",
            include_str!("../examples/10-phd-nanomaterials-lit-review-critique-en.md"),
            "en",
            "en-US",
            WorkGenre::ResearchPaper,
        ),
    ];

    for &(id, prompt, lang, locale, expected_genre) in cases {
        let profile = Profile {
            id: id.into(),
            name: "Learner".into(),
            level: if id == "phd-lit" {
                EducationLevel::Phd
            } else {
                EducationLevel::Grade(11)
            },
            language: lang.into(),
            locale: locale.into(),
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: id.into(),
                sources: vec![IntakeSource::PastedText {
                    label: format!("{id}.md"),
                    content: prompt.into(),
                }],
                explicit_date: Some("2026-12-15".into()),
                level_override: None,
                today,
            },
        )
        .expect("intake");
        assert_eq!(
            WorkGenre::detect(&intake.requirements),
            expected_genre,
            "genre mismatch for {id}"
        );
        let guide = generate_study_guide(
            &intake.requirements,
            &intake.profile_bind,
            &[],
            "## Section 1\n\nWorked answer.\n\n## Section 2\n\nSecond answer.\n",
            None,
            FunTone::Chill,
        );
        let issues = lint_quick_lessons(&guide, &intake.profile_bind, &intake.requirements);
        assert!(
            issues.is_empty(),
            "quick lessons lint failed for {id}: {issues:?}\n{guide}"
        );
    }

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn pipeline_auto_distills_concept_notes_and_tiers_primary_vs_model_sources() {
    let passages = vec![
        PassageRef {
            source_id: "S1".into(),
            title: "Chemistry Lab Guide".into(),
            kind: SourceKind::ProvidedReading,
            url_or_citation: "course:chem-201:M1".into(),
            stored_path: "research/course-chem-201-m1.md".into(),
            artifact_version: "v1-1234567890ab".into(),
            artifact_digest: "sha256:111".into(),
            locator: "section:3.2#p1".into(),
            passage_digest: "sha256:aaa".into(),
            text: "Aluminum density is 2.7 g/cm^3.".into(),
            relevance_score: 50,
        },
        PassageRef {
            source_id: "S2".into(),
            title: "Research synthesis".into(),
            kind: SourceKind::ModelResearch,
            url_or_citation: "route://127.0.0.1:11434/qwen".into(),
            stored_path: "research/route-01-local-openai.md".into(),
            artifact_version: "v1-abcdef123456".into(),
            artifact_digest: "sha256:222".into(),
            locator: "section:Notes#p1".into(),
            passage_digest: "sha256:bbb".into(),
            text: "Summary of density formula.".into(),
            relevance_score: 30,
        },
    ];
    let formatted = format_passage_context(&passages);
    assert!(formatted.contains("provided_reading, primary,"));
    assert!(formatted.contains("model_research, model-note; cite primary sources first,"));

    let data = temp_data_dir("auto-concept-notes");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "auto-notes".into(),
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

    let adapter = RecordingMockAdapter::new();
    let opts = PipelineRunOptions {
        writer: (&adapter, "mock-writer".into()),
        judge: (&adapter, "mock-judge".into()),
        versions: 1,
        max_loops: 0,
        voice: VoiceOptions::default(),
        resume: false,
    };
    let staged = PipelinePolicyConfig {
        mode: ExecutionMode::Classic,
        ..PipelinePolicyConfig::default()
    };
    let res = run_pipeline_with_policy_and_progress(&data, &intake.layout, &opts, &staged, |_| {})
        .expect("pipeline succeeds");
    assert!(res.delivery.deliverable_path.is_file());
    assert!(
        intake
            .layout
            .research_dir()
            .join("concept-notes.md")
            .is_file(),
        "Stage 2 must automatically distill research/concept-notes.md"
    );

    let prompts = adapter.prompts.lock().expect("lock");
    assert!(
        prompts.iter().any(|p| p.contains("<concept_notes_data>")),
        "Stage 3/4 prompts must receive bounded <concept_notes_data>"
    );
    assert!(
        prompts
            .iter()
            .any(|p| p.contains("ALWAYS preferring [primary]")),
        "Stage 4 prompt must prefer primary sources over model notes"
    );

    let _ = fs::remove_dir_all(data.root());
}
