//! Wave 5 exit tests (Stages 3 and 4: Outline and Build):
//! - Perspective notes exist before the outline is locked
//! - Deterministic checker catches a planted missing task requirement and heading
//! - Tenth-grade fixture and second-grade fixture are pitched differently
//! - Multi-version consolidation judges with position-debiased order, strips fabricated citations,
//!   and records per-section provenance in `versions/provenance.json`

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::drafting::{WriterRoute, check_outline, run_build_stage, run_outline_stage};
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w5-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

struct RecordingRoute {
    id: &'static str,
    reply_fn: Box<dyn Fn(&ModelRequest) -> String + Send + Sync>,
    seen_systems: Mutex<Vec<String>>,
}

impl RouteAdapter for RecordingRoute {
    fn id(&self) -> &'static str {
        self.id
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        self.seen_systems
            .lock()
            .expect("lock")
            .push(req.system.clone());
        Ok(ModelReply {
            text: (self.reply_fn)(req),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(150),
            completion_tokens: Some(120),
            finish_reason: Some("stop".into()),
        })
    }
}

fn make_profile(id: &str, level: EducationLevel) -> Profile {
    Profile {
        id: id.into(),
        name: "Casey".into(),
        level,
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Course".into()),
        ..Profile::default()
    }
}

fn quick_intake(data: &DataDir, profile: &Profile, job_id: &str, content: &str) -> IntakeResult {
    run_intake(
        data,
        profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "p".into(),
                content: content.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake")
}

#[test]
fn checker_catches_planted_missing_requirement_and_heading() {
    let (root, data) = temp_dir("checker");
    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let intake = quick_intake(
        &data,
        &p10,
        "check-job",
        "# Coal and Steam\nWrite an analytical essay of 700 words.\nInclude an MLA header with your name and date.\nRequired sections: Introduction, Evidence, Counterarguments, Conclusion\n1. State a clear thesis.\n2. Cite primary evidence from coal mines.\n3. Address a counterargument about colonial trade.\n",
    );

    let incomplete_outline = "# Outline (with MLA header: name and date)\n\n## Introduction\n- Thesis statement [T1]\n\n## Evidence\n- Coal mine primary sources [T2]\n\n## Conclusion\n- Restate claim\n";
    let bad_check = check_outline(&intake.requirements, incomplete_outline);
    assert!(
        !bad_check.passed,
        "checker must fail on planted missing task/heading"
    );
    assert_eq!(bad_check.missing_task_ids, vec!["T3"]);
    assert_eq!(bad_check.missing_headings, vec!["Counterarguments"]);

    let complete_outline = "# Outline (MLA header: name and date)\n\n## Introduction\n- Thesis statement [T1]\n\n## Evidence\n- Coal mine primary sources [T2]\n\n## Counterarguments\n- Colonial trade rebuttal [T3]\n\n## Conclusion\n- Closing synthesis\n";
    let ok_check = check_outline(&intake.requirements, complete_outline);
    assert!(ok_check.passed);
    assert_eq!(ok_check.missing_task_ids.len(), 0);
    assert_eq!(ok_check.missing_headings.len(), 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn perspectives_precede_outline_and_levels_are_pitched_differently() {
    let (root, data) = temp_dir("pitch");
    let outline_route = RecordingRoute {
        id: "local-openai",
        reply_fn: Box::new(|req| {
            if req.system.contains("perspective") {
                "- Focus on clear reasoning.\n- Keep scope tight.\n- Match the reader level.".into()
            } else {
                "## Introduction\n- Main claim [T1]\n\n## Core Work\n- Complete task [T1]\n".into()
            }
        }),
        seen_systems: Mutex::new(Vec::new()),
    };

    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let in10 = quick_intake(
        &data,
        &p10,
        "grade10-essay",
        "Write an essay of 600 words about early railways.\n1. Explain freight costs.",
    );
    let out10 = run_outline_stage(
        &in10.layout,
        &in10.requirements,
        &in10.profile_bind,
        &outline_route,
        "qwen3.6:27b",
        &[],
    )
    .expect("outline 10");
    assert_eq!(out10.perspective_files.len(), 3);
    assert!(
        in10.layout
            .perspectives_dir()
            .join("instructor.md")
            .is_file()
    );
    assert!(in10.layout.perspectives_dir().join("critic.md").is_file());
    assert!(in10.layout.perspectives_dir().join("student.md").is_file());
    assert!(out10.check.passed);
    assert!(in10.layout.outline_check_path().is_file());

    let p2 = make_profile("g2", EducationLevel::Grade(2));
    let in2 = quick_intake(
        &data,
        &p2,
        "grade2-math",
        "Complete the worksheet.\n1. Add 12 + 5 = ____",
    );
    let _ = run_outline_stage(
        &in2.layout,
        &in2.requirements,
        &in2.profile_bind,
        &outline_route,
        "gemma4:e2b",
        &[],
    )
    .expect("outline 2");

    let build_route_10 = RecordingRoute {
        id: "local-openai",
        reply_fn: Box::new(|_| "Railways cut inland freight costs significantly.".into()),
        seen_systems: Mutex::new(Vec::new()),
    };
    let build_route_2 = RecordingRoute {
        id: "local-openai",
        reply_fn: Box::new(|_| "Count 12 apples and add 5 more to get 17 apples.".into()),
        seen_systems: Mutex::new(Vec::new()),
    };
    let _ = run_build_stage(
        &in10.layout,
        &in10.requirements,
        &in10.profile_bind,
        &[WriterRoute {
            version_label: "v1".into(),
            adapter: &build_route_10,
            model: "qwen3.6:27b".into(),
        }],
        None,
    )
    .expect("build 10");
    let _ = run_build_stage(
        &in2.layout,
        &in2.requirements,
        &in2.profile_bind,
        &[WriterRoute {
            version_label: "v1".into(),
            adapter: &build_route_2,
            model: "gemma4:e2b".into(),
        }],
        None,
    )
    .expect("build 2");

    let sys10 = build_route_10.seen_systems.lock().expect("lock")[0].clone();
    let sys2 = build_route_2.seen_systems.lock().expect("lock")[0].clone();
    assert!(sys10.contains("high school (grades 9-12)"));
    assert!(sys2.contains("early elementary (grades 1-3)"));
    assert_ne!(sys10, sys2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn multi_version_build_judges_strips_unknown_cites_and_records_provenance() {
    let (root, data) = temp_dir("multi-ver");
    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let intake = quick_intake(
        &data,
        &p10,
        "mv-job",
        "Write an essay of 500 words about urban canals.\n1. Compare transport speed.",
    );

    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Canal Ledger 1790".into(),
            url_or_citation: "ledger.txt".into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "user-reading".into(),
            excerpt: "Barges carried 30 tons per horse.".into(),
            stored_path: "research/reading-01.md".into(),
        },
    )
    .expect("seed source");

    fs::write(
        intake.layout.outline_path(),
        "# Outline\n\n## Transport Speed\n- Compare barges and wagons [T1]\n",
    )
    .expect("write outline");

    let writer_v1 = RecordingRoute {
        id: "route-a",
        reply_fn: Box::new(|_| "Canals were nice.".into()),
        seen_systems: Mutex::new(Vec::new()),
    };
    let writer_v2 = RecordingRoute {
        id: "route-b",
        reply_fn: Box::new(|_| {
            "Barges moved 30 tons per horse according to the 1790 ledger [S1], far outpacing wagons [S99]."
                .into()
        }),
        seen_systems: Mutex::new(Vec::new()),
    };
    let judge = RecordingRoute {
        id: "judge-family",
        reply_fn: Box::new(|req| {
            let a_part = req.user.split("Candidate B:").next().unwrap_or("");
            if a_part.contains("30 tons") {
                "A".into()
            } else {
                "B".into()
            }
        }),
        seen_systems: Mutex::new(Vec::new()),
    };

    let built = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &[
            WriterRoute {
                version_label: "v1".into(),
                adapter: &writer_v1,
                model: "qwen3.6:27b".into(),
            },
            WriterRoute {
                version_label: "v2".into(),
                adapter: &writer_v2,
                model: "ministral-3:8b".into(),
            },
        ],
        Some((&judge, "gemma4:26b")),
    )
    .expect("build multi-version");

    assert_eq!(built.provenance.len(), 1);
    assert_eq!(built.provenance[0].chosen_version, "v2");
    assert_eq!(
        built.provenance[0].judge_model.as_deref(),
        Some("gemma4:26b")
    );
    assert_eq!(built.provenance[0].verified_source_ids, vec!["S1"]);
    assert_eq!(built.provenance[0].stripped_unknown_citations, vec!["S99"]);

    let draft = fs::read_to_string(&built.full_draft_path).expect("read draft");
    assert!(draft.contains("[S1]"));
    assert!(!draft.contains("[S99]"));
    assert!(draft.contains("[citation-unverified]"));

    let prov = fs::read_to_string(intake.layout.versions_dir().join("provenance.json"))
        .expect("read provenance");
    assert!(prov.contains("\"chosen_version\": \"v2\""));
    assert!(prov.contains("\"gemma4:26b\""));

    let _ = fs::remove_dir_all(&root);
}
