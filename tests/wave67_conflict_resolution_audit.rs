//! Integration tests for Wave 67: epistemic Evidence Matrix conflict-resolution
//! auditing across Stage 7 QA and Stage 9 handoff.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::qa::run_qa_stage;
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::synthesis::{
    ConflictKind, ConflictResolutionStatus, EvidenceConflict, EvidenceMatrix, EvidenceMatrixRow,
    audit_conflict_resolution, load_evidence_matrix, read_conflict_resolution_summary,
    write_evidence_matrix,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w67-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

struct StubQaRoute;

impl RouteAdapter for StubQaRoute {
    fn id(&self) -> &'static str {
        "stub-local"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let text = if req.system.contains("QA reviewer") {
            "NO_FIXES_NEEDED".to_owned()
        } else {
            req.user.clone()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:0".into(),
            model: "mock-model".into(),
            finish_reason: Some("stop".into()),
            prompt_tokens: Some(10),
            completion_tokens: Some(5),
        })
    }
}

#[test]
fn conflict_resolution_audits_all_four_outcomes() {
    let conflict = |a: &str, b: &str, theme: &str| EvidenceConflict {
        theme: theme.into(),
        source_a: a.into(),
        source_b: b.into(),
        kind: ConflictKind::NumericDivergence,
        detail: format!("[{a}] vs [{b}] diverge."),
    };
    let matrix = EvidenceMatrix {
        total_conflicts: 4,
        rows: vec![
            EvidenceMatrixRow {
                theme: "T1 Reconciled".into(),
                cells: Vec::new(),
                conflicts: vec![conflict("S1", "S2", "T1 Reconciled")],
            },
            EvidenceMatrixRow {
                theme: "T2 Unhedged".into(),
                cells: Vec::new(),
                conflicts: vec![conflict("S3", "S4", "T2 Unhedged")],
            },
            EvidenceMatrixRow {
                theme: "T3 CherryPicked".into(),
                cells: Vec::new(),
                conflicts: vec![conflict("S5", "S6", "T3 CherryPicked")],
            },
            EvidenceMatrixRow {
                theme: "T4 Omitted".into(),
                cells: Vec::new(),
                conflicts: vec![conflict("S7", "S8", "T4 Omitted")],
            },
        ],
    };

    let draft = "## Synthesis\n\n\
        Peak runoff fell by 20% [S1]; however, downstream gauges rose 12% [S2].\n\n\
        Dry density tested 1200 kg/m^3 [S3] and 950 kg/m^3 [S4].\n\n\
        Salinity matched target baselines [S5].\n";

    let report = audit_conflict_resolution(&matrix, draft);
    assert_eq!(report.total_conflicts, 4);
    assert_eq!(report.reconciled, 1);
    assert_eq!(report.both_cited_unhedged, 1);
    assert_eq!(report.cherry_picked, 1);
    assert_eq!(report.neither_cited, 1);
    assert_eq!(report.items[0].status, ConflictResolutionStatus::Reconciled);
    assert_eq!(
        report.items[1].status,
        ConflictResolutionStatus::BothCitedUnhedged
    );
    assert_eq!(
        report.items[2].status,
        ConflictResolutionStatus::CherryPickedSingleSide
    );
    assert!(report.items[2].detail.contains("[S6]"));
    assert_eq!(
        report.items[3].status,
        ConflictResolutionStatus::NeitherCited
    );
}

fn append_conflict_source(work_dir: &Path, sources_path: &Path, id: &str, rel: &str, body: &str) {
    let p = work_dir.join(rel);
    if let Some(par) = p.parent() {
        fs::create_dir_all(par).expect("mkdir");
    }
    fs::write(&p, body).expect("write");
    append_source_record(
        sources_path,
        &SourceRecord {
            id: id.into(),
            kind: SourceKind::ProvidedReading,
            title: id.into(),
            url_or_citation: rel.into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "local".into(),
            excerpt: body.into(),
            stored_path: rel.into(),
        },
    )
    .expect("append");
}

#[test]
fn qa_and_delivery_persist_conflict_resolution_and_flag_cherry_picking() {
    let (root, data) = temp_data("qa-deliver");
    let profile = Profile {
        id: "p1".into(),
        name: "Kai".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "conflict-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Report.\n1. Reconcile hydrology measurements.\n".into(),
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

    append_conflict_source(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S1",
        "sources/s1.md",
        "Flow increased 30% in 2024.",
    );
    append_conflict_source(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S2",
        "sources/s2.md",
        "Flow decreased 15% in 2024.",
    );

    let matrix = EvidenceMatrix {
        total_conflicts: 1,
        rows: vec![EvidenceMatrixRow {
            theme: "Hydrology Measurements".into(),
            cells: Vec::new(),
            conflicts: vec![EvidenceConflict {
                theme: "Hydrology Measurements".into(),
                source_a: "S1".into(),
                source_b: "S2".into(),
                kind: ConflictKind::DirectionalConflict,
                detail: "[S1] vs [S2] directional reversal.".into(),
            }],
        }],
    };
    write_evidence_matrix(&intake.layout, &matrix).expect("write matrix");
    let loaded = load_evidence_matrix(&intake.layout).expect("load matrix");
    assert_eq!(loaded.total_conflicts, 1);

    // Draft cites ONLY S1, cherry-picking one side of the S1/S2 conflict.
    fs::create_dir_all(intake.layout.draft_dir()).expect("draft dir");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Hydrology Measurements\n\nStreamflow increased 30% during spring gauges [S1].\n",
    )
    .expect("write draft");

    let qa_report = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &StubQaRoute,
        "mock-model",
        false,
    )
    .expect("qa");

    assert!(
        qa_report
            .claims_to_verify
            .iter()
            .any(|c| c.statement.contains("[conflict-cherry-picked]")
                && c.statement.contains("[S2]"))
    );
    let summary = read_conflict_resolution_summary(&intake.layout).expect("summary");
    assert!(summary.contains("1 cherry-picked"));

    let delivered = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        Some(&qa_report),
        0,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");
    let handoff = fs::read_to_string(&delivered.handoff_path).expect("handoff");
    assert!(handoff.contains("- Conflict resolution:"));
    assert!(handoff.contains("cherry-picked"));
    assert!(Path::new(&delivered.deliverable_path).is_file());

    let _ = fs::remove_dir_all(&root);
}
