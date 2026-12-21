//! Wave 55 tests (Issue #26): Structured Evidence Matrix, directional/polarity/numeric
//! conflict detection, SI-unit equivalence non-conflict guard, and Stage 3/4 prompt injection.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::drafting::{WriterRoute, run_build_stage, run_outline_stage};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::synthesis::{
    ConflictKind, build_evidence_matrix, format_evidence_matrix_prompt_block, write_evidence_matrix,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w55-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

fn seed_reading(
    work_dir: &std::path::Path,
    sources_path: &std::path::Path,
    id: &str,
    rel: &str,
    title: &str,
    text: &str,
) -> SourceRecord {
    let full = work_dir.join(rel);
    if let Some(p) = full.parent() {
        fs::create_dir_all(p).expect("mkdir");
    }
    fs::write(&full, text).expect("write");
    let rec = SourceRecord {
        id: id.into(),
        kind: SourceKind::ProvidedReading,
        title: title.into(),
        url_or_citation: rel.into(),
        retrieved_at_epoch_secs: 1,
        route: "local".into(),
        excerpt: text.chars().take(100).collect(),
        stored_path: rel.into(),
    };
    append_source_record(sources_path, &rec).expect("append");
    rec
}

#[test]
fn evidence_matrix_detects_conflicts_and_respects_si_equivalences() {
    let (root, data) = temp_data("matrix");
    let profile = Profile {
        id: "p".into(),
        name: "Sam".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "synth-1".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Research report.\n\
                          1. Analyze coastal wetland methane flux trend.\n\
                          2. Report measured core sample density.\n\
                          3. Summarize pesticide runoff nitrate findings.\n"
                    .into(),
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

    let s1 = seed_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S1",
        "research/s1.md",
        "Study S1",
        "Coastal wetland methane flux increased by 18% over five summers.\n\n\
         Measured core sample density equaled 2.45 g/cm^3 in sediment cores.\n\n\
         Pesticide runoff showed no effect on deep nitrate well concentration.\n",
    );
    let s2 = seed_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S2",
        "research/s2.md",
        "Study S2",
        "Coastal wetland methane flux decreased by 9% during cool summers.\n\n\
         Measured core sample density equaled 2450 kg/m^3 after drying.\n\n\
         Pesticide runoff showed elevated deep nitrate concentration in 2024 trials.\n",
    );

    let matrix = build_evidence_matrix(intake.layout.work_dir(), &intake.requirements, &[s1, s2]);
    assert_eq!(matrix.rows.len(), 3);

    // Row 0: directional + numeric conflict (18% increased vs 9% decreased).
    let r0_kinds: Vec<ConflictKind> = matrix.rows[0].conflicts.iter().map(|c| c.kind).collect();
    assert!(
        r0_kinds.contains(&ConflictKind::DirectionalConflict),
        "{r0_kinds:?}"
    );
    assert!(
        r0_kinds.contains(&ConflictKind::NumericDivergence),
        "{r0_kinds:?}"
    );

    // Row 1: 2.45 g/cm^3 == 2450 kg/m^3 -> zero numeric divergence false positives!
    assert_eq!(
        matrix.rows[1].conflicts.len(),
        0,
        "SI-equivalent values flagged falsely: {:?}",
        matrix.rows[1].conflicts
    );

    // Row 2: explicit negation vs affirmative finding polarity conflict.
    let r2_kinds: Vec<ConflictKind> = matrix.rows[2].conflicts.iter().map(|c| c.kind).collect();
    assert!(
        r2_kinds.contains(&ConflictKind::PolarityConflict),
        "{r2_kinds:?}"
    );

    let (json_p, md_p) = write_evidence_matrix(&intake.layout, &matrix).expect("write");
    assert!(json_p.is_file() && md_p.is_file());
    let prompt_block = format_evidence_matrix_prompt_block(&matrix, 1_600);
    assert!(prompt_block.contains("<evidence_matrix_data>"));
    let _ = fs::remove_dir_all(&root);
}

struct CaptureRoute {
    prompts: Mutex<Vec<String>>,
    reply: &'static str,
}

impl RouteAdapter for CaptureRoute {
    fn id(&self) -> &'static str {
        "capture"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        self.prompts.lock().expect("lock").push(req.user.clone());
        Ok(ModelReply {
            text: self.reply.to_owned(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn outline_and_build_stages_emit_and_inject_evidence_matrix() {
    let (root, data) = temp_data("wire");
    let profile = Profile {
        id: "p2".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(11),
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "synth-wire".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Report.\n1. Synthesize wetland methane trend across studies.\n".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");
    seed_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S1",
        "research/a.md",
        "Study A",
        "Wetland methane trend increased 15% over spring.",
    );
    seed_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S2",
        "research/b.md",
        "Study B",
        "Wetland methane trend decreased 6% over spring.",
    );

    let outline_route = CaptureRoute {
        prompts: Mutex::new(Vec::new()),
        reply: "# Outline\n\n## Wetland Trend\n- Reconcile studies [T1]\n",
    };
    let _ = run_outline_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &outline_route,
        "m",
        &[],
    )
    .expect("outline");
    assert!(
        intake
            .layout
            .research_dir()
            .join("evidence-matrix.json")
            .is_file()
    );
    let outline_prompts = outline_route.prompts.lock().expect("lock");
    assert!(
        outline_prompts
            .iter()
            .any(|p| p.contains("<evidence_matrix_data>"))
    );

    let build_route = CaptureRoute {
        prompts: Mutex::new(Vec::new()),
        reply: "Studies S1 and S2 diverge on spring wetland methane trends [S1][S2].",
    };
    let _ = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &[WriterRoute {
            version_label: "v1".into(),
            adapter: &build_route,
            model: "m".into(),
        }],
        None,
    )
    .expect("build");
    let build_prompts = build_route.prompts.lock().expect("lock");
    assert!(
        build_prompts[0].contains("<evidence_matrix_data>"),
        "{}",
        build_prompts[0]
    );
    let _ = fs::remove_dir_all(&root);
}
