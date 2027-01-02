//! Wave 10 hardening tests: parser fuzz/stress suite (JSON, intake, framing brief,
//! helpers, source records, Quick lessons linter), `prune --apply` retention & boundary
//! enforcement, and crash-resume continuity after interrupted stages.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions, run_full_pipeline,
    run_pipeline_with_policy_and_progress,
};
use homeworky::helpers;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::{JobMeta, SECS_PER_DAY, prune_apply, set_job_pinned};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::Requirements;
use homeworky::sources::read_source_records;
use homeworky::study_guide::lint_quick_lessons;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave10-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

/// Deterministic xorshift64 PRNG for reproducible fuzz/stress testing.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gen_string(&mut self, max_len: usize) -> String {
        const ALPHABET: &[u8] =
            b"abcdefghijklmnopqrstuvwxyz0123456789 \n\t|:#[]{}()\"',.-_=+*/\\<>!@$%^&;";
        let len = usize::try_from(self.next_u64() % (max_len as u64 + 1)).unwrap_or(0);
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let idx = usize::try_from(self.next_u64() % (ALPHABET.len() as u64)).unwrap_or(0);
            s.push(ALPHABET[idx] as char);
        }
        s
    }
}

#[test]
fn parser_fuzz_stress_never_panics_on_adversarial_inputs() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_BABE);
    let data = temp_data_dir("fuzz");
    let profile = Profile {
        id: "fuzz-p".into(),
        name: "Fuzz Student".into(),
        level: EducationLevel::Grade(9),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: None,
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    // 1. Fuzz JSON parser (1000 adversarial inputs including deep nesting & truncated escapes).
    for _ in 0..800 {
        let s = rng.gen_string(180);
        let _ = json::parse(&s);
    }
    let deep_nested = "[".repeat(120) + &"]".repeat(120);
    assert!(json::parse(&deep_nested).is_err());
    assert!(json::parse("\"\\uD800\"").is_err());

    // 2. Fuzz helper extractors (headings, rubrics, tasks, citations, lengths, output mode).
    for _ in 0..300 {
        let doc = rng.gen_string(300);
        let _ = helpers::count_words(&doc);
        let _ = helpers::extract_headings(&doc);
        let _ = helpers::parse_rubric_table(&doc);
        let _ = helpers::extract_numbered_tasks(&doc);
        let _ = helpers::extract_length_bounds(&doc);
        let _ = helpers::detect_output_mode(&doc);
        let _ = helpers::detect_header_slots(&doc);
        let _ = helpers::extract_due_date(&doc);
        let _ = helpers::extract_expected_level(&doc);
    }

    // 3. Fuzz intake + framing brief + source records + Quick lessons linter.
    let mut valid_reqs: Option<(Requirements, ProfileBind)> = None;
    for i in 0..30 {
        let text = format!("Title: Stress {i}\n{}\n", rng.gen_string(250));
        if let Ok(res) = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: format!("fuzz-job-{i}"),
                sources: vec![IntakeSource::PastedText {
                    label: "fuzz.txt".into(),
                    content: text.clone(),
                }],
                explicit_date: None,
                level_override: None,
                today: CivilDate {
                    year: 2026,
                    month: 12,
                    day: 7,
                },
            },
        ) {
            let bind = ProfileBind::read_from_job(&res.layout).expect("bind");
            let _ = lint_quick_lessons(&text, &bind, &res.requirements);
            // Write corrupted sources.jsonl and verify read_source_records returns clean Err (no panic).
            let _ = fs::write(res.layout.sources_path(), format!("{text}\n{{broken\n"));
            let _ = read_source_records(&res.layout.sources_path());
            valid_reqs = Some((res.requirements, bind));
        }
    }
    assert!(valid_reqs.is_some());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn prune_apply_deletes_only_old_unpinned_work_and_protects_output_and_profiles() {
    let data = temp_data_dir("prune-apply");
    let profile = Profile {
        id: "alice".into(),
        name: "Alice Park".into(),
        level: EducationLevel::Undergraduate,
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: None,
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");

    let now = 400 * SECS_PER_DAY;
    for (id, age_days, pinned) in [
        ("old-unpinned", 220_u64, false),
        ("old-pinned", 250_u64, true),
        ("recent-job", 10_u64, false),
    ] {
        let layout = data.job(id).expect("job");
        layout.create_work_tree().expect("work tree");
        layout.create_output_dir().expect("output dir");
        fs::write(
            layout.output_dir().join("deliverable.md"),
            format!("Permanent deliverable for {id}\n"),
        )
        .expect("deliverable");
        let mut meta = JobMeta::new(id, now - age_days * SECS_PER_DAY);
        meta.pinned = pinned;
        meta.write_to_job(&layout).expect("meta");
        if pinned {
            set_job_pinned(&data, id, true).expect("pin");
            // Restore old timestamp after pin so age stays 250 days.
            let mut m2 = JobMeta::read_from_job(&layout).expect("reread");
            m2.last_write_epoch_secs = now - age_days * SECS_PER_DAY;
            m2.write_to_job(&layout).expect("rewrite old pinned");
        }
    }

    let applied = prune_apply(&data, now, None).expect("prune_apply");
    assert_eq!(applied.deleted.len(), 1);
    assert_eq!(applied.deleted[0].job_id, "old-unpinned");
    assert_eq!(applied.scan.skipped_pinned.len(), 1);
    assert_eq!(applied.scan.kept_recent.len(), 1);
    assert_eq!(applied.failed.len(), 0);

    // Deleted work folder is gone, while pinned & recent work folders stay.
    assert!(!data.job("old-unpinned").expect("j").work_dir().exists());
    assert!(data.job("old-pinned").expect("j").work_dir().is_dir());
    assert!(data.job("recent-job").expect("j").work_dir().is_dir());

    // ALL sibling output/<job-id>/ deliverables and profiles/ are 100% untouched!
    for id in ["old-unpinned", "old-pinned", "recent-job"] {
        assert!(
            data.job(id)
                .expect("j")
                .output_dir()
                .join("deliverable.md")
                .is_file(),
            "output/{id}/deliverable.md must never be deleted by prune"
        );
    }
    assert!(ProfileStore::new(&data).load("alice").is_ok());

    let _ = fs::remove_dir_all(data.root());
}

struct CrashOnceAdapter {
    fail_on_call: u64,
    calls: AtomicU64,
}

impl RouteAdapter for CrashOnceAdapter {
    fn id(&self) -> &'static str {
        "crash-sim"
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let sys_lower = req.system.to_ascii_lowercase();
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fail_on_call {
            return Err(RouteError::Protocol("simulated crash mid-run".into()));
        }
        let text = if sys_lower.contains("outline") {
            "# Outline\n\n## Core Claim\n- Anchor to [S1]\n\n## Counterargument\n- Address limits [S1]\n".into()
        } else if sys_lower.contains("polish") {
            req.user.clone()
        } else {
            "## Core Claim\n\nResumable jobs keep every stage artifact on disk [S1].\n\n## Counterargument\n\nRestarting from scratch wastes quota and local compute [S1].\n".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(30),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn crash_resume_continues_cleanly_after_interrupted_stage() {
    let data = temp_data_dir("crash-resume");
    let profile = Profile {
        id: "bob".into(),
        name: "Bob Chen".into(),
        level: EducationLevel::Grade(11),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: None,
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "resumable-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Title: Crash Resume Essay\nWrite a 300 word essay on checkpointing.\n1. Explain checkpoints.\n".into(),
            }],
            explicit_date: Some("2026-12-07".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake");

    // Simulate crash during Stage 4 (`build`, call #6) after Stages 2 and 3 have already written durable files!
    let adapter = CrashOnceAdapter {
        fail_on_call: 6,
        calls: AtomicU64::new(0),
    };
    let failed = run_pipeline_with_policy_and_progress(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "local-model".into()),
            judge: (&adapter, "local-model".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Classic,
            ..PipelinePolicyConfig::default()
        },
        |_| {},
    );
    assert!(failed.is_err(), "first attempt should fail mid-build");
    assert!(intake.layout.sources_path().is_file());
    assert!(intake.layout.outline_path().is_file());
    assert!(!intake.layout.output_dir().join("deliverable.md").exists());

    // Now resume: skips already-finished research & outline stages and finishes delivery cleanly!
    let resumed = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "local-model".into()),
            judge: (&adapter, "local-model".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: true,
        },
    )
    .expect("resume succeeds");
    assert!(resumed.resumed_skipped_stages.contains(&"research"));
    assert!(resumed.resumed_skipped_stages.contains(&"outline"));
    assert!(resumed.delivery.deliverable_path.is_file());
    assert!(resumed.delivery.study_guide_path.is_file());
    assert!(resumed.delivery.handoff_path.is_file());

    let _ = fs::remove_dir_all(data.root());
}
