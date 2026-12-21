//! Wave 32 regression suite (Issue #22):
//! - Binds `handoff.md`, `deliverable-meta.json`, and `receipt.json` to the exact revision
//!   that passed Stage 7 QA (`draft/qa-checked-draft.md`).
//! - Decisive offline controls:
//!   1. Negation removal in Stage 8 polish (same numeric tokens, quotes, `[S1]` count) -> REJECTED.
//!   2. Qualifying condition removal in Stage 8 polish -> REJECTED.
//!   3. Citation tag swap (`[S1]` <-> `[S2]`, same global counts) -> REJECTED + ALCE negation check.
//!   4. Punctuation-only edit -> ACCEPTED (`non_material_edit`) with provenance bound.
//!   5. Unchanged restart (`resume: true`) -> 0 extra QA/polish calls, digests preserved.
//!   6. Optional `retonr` rewrite -> `handoff.md` and `receipt.json` distinguish checked vs modified.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use homeworky::deliver::{PipelineRunOptions, VoiceOptions, run_full_pipeline, run_retune};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json;
use homeworky::passages::{sha256_hex, verify_draft_citation_support};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::qa::{PolishEditKind, verify_polish_claim_preservation};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w32-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

#[derive(Clone, Copy)]
enum PolishScenario {
    RemoveNegation,
    RemoveCondition,
    SwapCitations,
    PunctuationOnly,
}

struct ScriptedRoute {
    scenario: PolishScenario,
    calls: AtomicUsize,
}

impl ScriptedRoute {
    fn new(scenario: PolishScenario) -> Self {
        Self {
            scenario,
            calls: AtomicUsize::new(0),
        }
    }

    fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    fn reset(&self) {
        self.calls.store(0, Ordering::Relaxed);
    }
}

const CHECKED_DRAFT_BODY: &str = "## Experimental Findings\n\n\
The catalytic effect was not observed in dark chambers at 25 C [S1]. \
The reference log notes \"0.40 mM\" as the threshold when light is present [S1]. \
Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S2].\n";

impl RouteAdapter for ScriptedRoute {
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
        self.calls.fetch_add(1, Ordering::Relaxed);
        let sys = req.system.to_ascii_lowercase();
        let text = if sys.contains("outline") && sys.contains("## ") {
            "# Outline\n\n## Experimental Findings\n- Report observed and unobserved findings [T1]\n".into()
        } else if sys.contains("qa reviewer") {
            "Plausible and grounded. No changes needed.".into()
        } else if sys.contains("lightly polish") {
            match self.scenario {
                PolishScenario::RemoveNegation => "## Experimental Findings\n\n\
                    The catalytic effect was observed in dark chambers at 25 C [S1]. \
                    The reference log notes \"0.40 mM\" as the threshold when light is present [S1]. \
                    Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S2].\n"
                    .into(),
                PolishScenario::RemoveCondition => "## Experimental Findings\n\n\
                    The catalytic effect was not observed at 25 C [S1]. \
                    The reference log notes \"0.40 mM\" as the threshold [S1]. \
                    Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S2].\n"
                    .into(),
                PolishScenario::SwapCitations => "## Experimental Findings\n\n\
                    The catalytic effect was not observed in dark chambers at 25 C [S2]. \
                    The reference log notes \"0.40 mM\" as the threshold when light is present [S1]. \
                    Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S1].\n"
                    .into(),
                PolishScenario::PunctuationOnly => "## Experimental Findings\n\n\
                    The catalytic effect was not observed in dark chambers at 25 C [S1]; \
                    the reference log notes \"0.40 mM\" as the threshold when light is present [S1]. \
                    Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S2]!\n"
                    .into(),
            }
        } else {
            CHECKED_DRAFT_BODY.to_owned()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(35),
            finish_reason: Some("stop".into()),
        })
    }
}

fn setup_catalysis_job(tag: &str, job_id: &str) -> (DataDir, homeworky::intake::IntakeResult) {
    let data = temp_data_dir(tag);
    let profile = Profile {
        id: "me".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(11),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");
    let src1 = data.root().join("catalysis-notes.md");
    fs::write(
        &src1,
        "Trial 1: The catalytic effect was not observed in dark chambers at 25 C; \"0.40 mM\" threshold requires light.\n",
    )
    .expect("write s1");
    let src2 = data.root().join("kelp-study.md");
    fs::write(
        &src2,
        "Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials.\n",
    )
    .expect("write s2");

    let prompt = format!(
        "# Lab Synthesis\nWrite a short summary referencing sources:\n{}\n{}\n1. Summarize findings.\n",
        fs::read_to_string(&src1).expect("read1"),
        fs::read_to_string(&src2).expect("read2")
    );
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.md".into(),
                content: prompt,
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

    // Seed S1 and S2 explicitly so citations bind cleanly.
    fs::write(
        intake.layout.research_dir().join("reading-01.md"),
        fs::read_to_string(&src1).expect("r1"),
    )
    .expect("write reading 1");
    fs::write(
        intake.layout.research_dir().join("reading-02.md"),
        fs::read_to_string(&src2).expect("r2"),
    )
    .expect("write reading 2");
    for rec in [
        SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Catalysis Notes".into(),
            url_or_citation: "catalysis-notes.md".into(),
            retrieved_at_epoch_secs: 1_765_000_000,
            route: "user-reading".into(),
            excerpt: "not observed in dark chambers".into(),
            stored_path: "research/reading-01.md".into(),
        },
        SourceRecord {
            id: "S2".into(),
            kind: SourceKind::ProvidedReading,
            title: "Kelp Study".into(),
            url_or_citation: "kelp-study.md".into(),
            retrieved_at_epoch_secs: 1_765_000_000,
            route: "user-reading".into(),
            excerpt: "35 percent of peak wave surge".into(),
            stored_path: "research/reading-02.md".into(),
        },
    ] {
        homeworky::sources::append_source_record(&intake.layout.sources_path(), &rec)
            .expect("append src");
    }
    (data, intake)
}

#[test]
fn polish_rejects_negation_drop_condition_drop_and_citation_swap_keeping_checked_draft() {
    for (tag, scenario) in [
        ("neg", PolishScenario::RemoveNegation),
        ("cond", PolishScenario::RemoveCondition),
        ("swap", PolishScenario::SwapCitations),
    ] {
        let (data, intake) = setup_catalysis_job(tag, "lab");
        let route = ScriptedRoute::new(scenario);
        let res = run_full_pipeline(
            &data,
            &intake.layout,
            &PipelineRunOptions {
                writer: (&route, "mock-model".into()),
                judge: (&route, "mock-model".into()),
                versions: 1,
                max_loops: 0,
                voice: VoiceOptions::default(),
                resume: false,
            },
        )
        .expect("pipeline");

        let delivered = fs::read_to_string(&res.delivery.deliverable_path).expect("deliverable");
        assert!(
            delivered.contains("was not observed in dark chambers"),
            "{tag}: delivered draft lost negation or condition: {delivered}"
        );
        assert!(
            delivered.contains("wave surge in 2024 trials [S2]"),
            "{tag}: delivered draft altered citation binding: {delivered}"
        );

        let checked = fs::read_to_string(intake.layout.draft_dir().join("qa-checked-draft.md"))
            .expect("checked snapshot");
        let checked_digest = format!("sha256:{}", sha256_hex(checked.as_bytes()));
        let handoff = fs::read_to_string(&res.delivery.handoff_path).expect("handoff");
        assert!(
            handoff.contains("preserves QA-checked revision"),
            "{tag}: expected preserved-revision provenance in handoff: {handoff}"
        );
        assert!(
            handoff.contains(&checked_digest[..19]),
            "{tag}: handoff missing checked digest: {handoff}"
        );

        let receipt =
            json::parse(&fs::read_to_string(&res.delivery.receipt_path).expect("receipt"))
                .expect("parse receipt");
        let prov = receipt.get("provenance").expect("provenance");
        assert_eq!(
            prov.get_str("checked_draft_digest"),
            Some(checked_digest.as_str())
        );
        assert_eq!(
            prov.get_str("delivered_body_digest"),
            Some(checked_digest.as_str())
        );
        assert_eq!(
            prov.get_str("polish_status"),
            Some("rejected_preserved_qa_draft")
        );
        assert_eq!(prov.get_bool("qa_bound_to_delivered"), Some(true));

        let _ = fs::remove_dir_all(data.root());
    }
}

#[test]
fn punctuation_only_edit_and_unchanged_resume_bind_provenance_with_zero_extra_calls() {
    let (data, intake) = setup_catalysis_job("punct-resume", "lab");
    let route = ScriptedRoute::new(PolishScenario::PunctuationOnly);
    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&route, "mock-model".into()),
            judge: (&route, "mock-model".into()),
            versions: 1,
            max_loops: 0,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect("initial");

    let delivered = fs::read_to_string(&res.delivery.deliverable_path).expect("deliverable");
    assert!(delivered.contains("dark chambers at 25 C [S1];"));
    let meta = json::parse(&fs::read_to_string(&res.delivery.meta_path).expect("meta"))
        .expect("meta json");
    assert_eq!(meta.get_str("polish_status"), Some("non_material_edit"));
    assert_eq!(meta.get_bool("qa_bound_to_delivered"), Some(true));

    // Unchanged restart control makes ZERO extra QA, polish, or drafting calls.
    route.reset();
    let resumed = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&route, "mock-model".into()),
            judge: (&route, "mock-model".into()),
            versions: 1,
            max_loops: 0,
            voice: VoiceOptions::default(),
            resume: true,
        },
    )
    .expect("resume");
    assert_eq!(
        route.count(),
        0,
        "unchanged restart must make 0 model calls"
    );
    assert!(resumed.resumed_skipped_stages.contains(&"qa"));
    assert!(resumed.resumed_skipped_stages.contains(&"polish"));

    // Study-guide-only retune preserves QA status & provenance in handoff instead of erasing QA.
    let retuned = run_retune(
        &intake.layout,
        "make quick lessons plain tone",
        None,
        None,
        &VoiceOptions {
            fun_tone: FunTone::Plain,
            ..VoiceOptions::default()
        },
    )
    .expect("retune guide");
    let retuned_handoff = fs::read_to_string(&retuned.handoff_path).expect("retuned handoff");
    assert!(!retuned_handoff.contains("QA was not run"));
    assert!(retuned_handoff.contains("QA provenance:"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn alce_rejects_positive_claim_contradicted_by_negation_and_retonr_marks_modified_provenance() {
    let (data, intake) = setup_catalysis_job("alce-retonr", "lab");
    let sources =
        homeworky::sources::read_source_records(&intake.layout.sources_path()).expect("srcs");
    let positive_claim = "The catalytic effect was observed in dark chambers at 25 C [S1].";
    let report = verify_draft_citation_support(intake.layout.work_dir(), positive_claim, &sources);
    assert_eq!(report.unsupported_claims.len(), 1);
    assert!(
        report.unsupported_claims[0]
            .detail
            .contains("contradicted by negation"),
        "{:?}",
        report.unsupported_claims
    );

    let (kind, violations) = verify_polish_claim_preservation(
        CHECKED_DRAFT_BODY,
        "## Experimental Findings\n\nThe catalytic effect was observed in dark chambers at 25 C [S1]. The reference log notes \"0.40 mM\" as the threshold when light is present [S1]. Coastal kelp buffers absorbed 35 percent of peak wave surge in 2024 trials [S2].\n",
        intake.layout.work_dir(),
        &sources,
    );
    assert_eq!(kind, PolishEditKind::RejectedPreservedQaDraft);
    assert_ne!(violations, Vec::<String>::new());

    // Script a minimal local retonr mock that rewrites prose so Stage 9 records voice_pass_modified.
    let retonr_bin = write_mock_retonr_rewriter(data.root());
    let route = ScriptedRoute::new(PolishScenario::PunctuationOnly);
    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&route, "mock-model".into()),
            judge: (&route, "mock-model".into()),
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
    .expect("pipeline with retonr");

    let receipt = json::parse(&fs::read_to_string(&res.delivery.receipt_path).expect("receipt"))
        .expect("parse receipt");
    let prov = receipt.get("provenance").expect("provenance");
    assert_eq!(prov.get_bool("voice_pass_modified"), Some(true));
    assert_eq!(prov.get_bool("qa_bound_to_delivered"), Some(false));
    assert_ne!(
        prov.get_str("checked_draft_digest"),
        prov.get_str("delivered_body_digest")
    );
    let handoff = fs::read_to_string(&res.delivery.handoff_path).expect("handoff");
    assert!(handoff.contains("optional `retonr` voice rewrite modified prose"));

    let _ = fs::remove_dir_all(data.root());
}

fn write_mock_retonr_rewriter(dir: &std::path::Path) -> PathBuf {
    #[cfg(windows)]
    {
        let p = dir.join("mock-retonr.cmd");
        let body = "@echo off\r\nset \"OUT=\"\r\n:loop\r\nif \"%~1\"==\"\" goto done\r\nif \"%~1\"==\"-o\" (\r\n  set \"OUT=%~2\"\r\n  shift\r\n  shift\r\n  goto loop\r\n)\r\nshift\r\ngoto loop\r\n:done\r\nif not \"%OUT%\"==\"\" (\r\n  > \"%OUT%\" echo ## Experimental Findings\r\n  >> \"%OUT%\" echo.\r\n  >> \"%OUT%\" echo Voice-edited wording after QA [S1] [S2].\r\n)\r\necho {\"schema_version\":1,\"command\":\"rewrite\",\"status\":\"ok\",\"result\":{\"rewritten\":true}}\r\n";
        fs::write(&p, body).expect("write mock retonr cmd");
        p
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("mock-retonr.sh");
        let body = "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-o\" ]; then out=\"$2\"; shift 2; continue; fi\n  shift\ndone\nif [ -n \"$out\" ]; then\n  printf '## Experimental Findings\\n\\nVoice-edited wording after QA [S1] [S2].\\n' > \"$out\"\nfi\nprintf '{\"schema_version\":1,\"command\":\"rewrite\",\"status\":\"ok\",\"result\":{\"rewritten\":true}}\\n'\n";
        fs::write(&p, body).expect("write mock retonr sh");
        let mut perms = fs::metadata(&p).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&p, perms).expect("chmod");
        p
    }
}
