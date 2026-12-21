//! Wave 56 tests (Issue #27): Global cross-section coherence, paragraph repetition,
//! directional self-contradiction, undefined/conflicting acronym auditing, and Stage 7 QA wiring.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::coherence::{CoherenceKind, audit_document_coherence, read_coherence_summary};
use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::qa::run_qa_stage;
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w56-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

#[test]
fn coherence_auditor_scores_clean_document_100_and_catches_all_defect_classes() {
    let clean = "\
# Clean Report

## Background
The Photovoltaic Array Controller (PAC) monitors rooftop voltage telemetry carefully.
Solar yield increased across coastal testbeds during summer months cleanly.

## Discussion
However, solar yield decreased across northern alpine sites where winter frost persisted.
Telemetry from PAC remained consistent across both monitoring networks.";
    let rep_clean = audit_document_coherence(clean);
    assert_eq!(rep_clean.coherence_score_pct, 100);
    assert_eq!(rep_clean.findings.len(), 0, "{:?}", rep_clean.findings);

    let repeated_para = "Battery storage inverters must trip offline whenever substation feeder bus frequency drops rapidly during transient fault clearing windows.";
    let flawed = format!(
        "\
## Section One

{repeated_para}

Thermal runaway latency in ZXQ units increased under rapid charging load tests.
Solar Grid Monitor (SGM) logs telemetry daily.

## Section Two

{repeated_para}

Thermal runaway latency in ZXQ units decreased under rapid charging load tests.
State Grid Model (SGM) logs telemetry daily."
    );
    let rep_flawed = audit_document_coherence(&flawed);
    let kinds: Vec<CoherenceKind> = rep_flawed.findings.iter().map(|f| f.kind).collect();
    assert!(
        kinds.contains(&CoherenceKind::DuplicateParagraph),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&CoherenceKind::CrossSectionDirectionalConflict),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&CoherenceKind::UndefinedAcronym),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&CoherenceKind::ConflictingAcronymExpansion),
        "{kinds:?}"
    );
    assert!(rep_flawed.coherence_score_pct < 60);
}

struct MockQaRoute;

impl RouteAdapter for MockQaRoute {
    fn id(&self) -> &'static str {
        "qa-mock"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "CRITIQUE: Clear draft.".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(30),
            completion_tokens: Some(20),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn qa_and_delivery_emit_coherence_report_and_handoff_summary() {
    let (root, data) = temp_data("qa");
    let profile = Profile {
        id: "p1".into(),
        name: "Jordan".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "coh-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Write a concise technical brief.\n1. Summarize telemetry.\n".into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");
    fs::create_dir_all(intake.layout.draft_dir()).expect("draft dir");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Telemetry\nVoltage remained steady across daytime monitoring intervals cleanly.\n\n## Summary\nOverall drift remained low across daily checks.\n",
    )
    .expect("draft");

    let route = MockQaRoute;
    let qa = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &route,
        "mock-q",
        false,
    )
    .expect("qa");
    assert!(
        intake
            .layout
            .notes_dir()
            .join("coherence-report.json")
            .is_file()
    );
    let summary = read_coherence_summary(&intake.layout).expect("summary");
    assert!(summary.contains("100%"), "{summary}");

    let delivery = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        Some(&qa),
        0,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");
    let handoff = fs::read_to_string(&delivery.handoff_path).expect("handoff");
    assert!(handoff.contains("Global coherence: 100%"), "{handoff}");
    let _ = fs::remove_dir_all(&root);
}
