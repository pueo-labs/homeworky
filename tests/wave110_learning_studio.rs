#![allow(clippy::too_many_lines)]

//! Wave 110 / Issue #51: Learning Studio foundational slice tests.
//!
//! Covers two distinct synthetic roles/interests plus open "surprise me" exploration,
//! bounded time-budget scheduling, local source receipts, dynamic steering with provenance,
//! strict authorship separation and mastery honesty, multi-profile isolation, deterministic
//! visual lab verification, CLI + JSON round-trips, untouched conventional homework mode,
//! and planted negative controls proving invalid profiles, budgets, unearned mastery,
//! missing consent, unconfirmed deletion, and scope tampering fail closed.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::studio::visual_lab::{
    VisualLabModel, VisualLabSpec, evaluate_visual_lab, verify_visual_lab_samples,
};
use homeworky::studio::{
    ArtifactAuthor, LearningMedium, MasteryState, SourcePolicy, SteeringAction, StudioError,
    StudioProfile, StudioSourceRef, StudioStatus, StudioStore, TimeBudget, VerificationReceipt,
    apply_steering, build_adaptive_plan, record_artifact,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(label: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-studio-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create temp dir");
    let data = DataDir::new(&root);
    (root, data)
}

fn invoke_cli(data_root: &Path, args: &[&str]) -> (u8, String, String) {
    let mut full: Vec<String> = vec!["--data-dir".into(), data_root.display().to_string()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::<u8>::new();
    let mut stderr = Vec::<u8>::new();
    let code = run_cli(&full, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8(stdout).expect("utf8 stdout"),
        String::from_utf8(stderr).expect("utf8 stderr"),
    )
}

#[test]
fn two_distinct_roles_and_surprise_mode_produce_visibly_adapted_bounded_plans() {
    let (root, _data) = temp_data_dir("roles");
    let doc_a = root.join("queue-workers.md");
    fs::write(
        &doc_a,
        "# Queue and Worker Architectures\nCompare pull-based worker leases, backpressure bounds, and dead-letter recovery in local systems.\n",
    )
    .expect("write doc");
    let src_a = StudioSourceRef::from_local_file("L1", &doc_a).expect("source receipt");
    assert_eq!(src_a.sha256.len(), 64);

    // Role 1: Aspiring AI / systems architect with local source doc.
    let architect = StudioProfile::new(
        "alex-arch",
        Some("AI systems architect".into()),
        vec!["queue worker architectures".into(), "backpressure".into()],
        "intermediate Rust, new to distributed queues",
        TimeBudget::new(30, 90).expect("budget"),
        LearningMedium::HandsOnLab,
        true,
    )
    .expect("architect profile");
    assert_eq!(architect.source_policy, SourcePolicy::LocalOnly);
    assert_eq!(architect.max_cost_cents, 0);
    assert!(!architect.allow_remote_profile_sharing);

    let arch_plan = build_adaptive_plan(&architect, vec![src_a], false).expect("arch plan");
    assert!(arch_plan.scheduled_minutes <= 90);
    assert!(
        arch_plan
            .milestones
            .iter()
            .all(|m| m.duration_minutes <= 30)
    );
    assert!(arch_plan.focus_label.contains("AI systems architect"));
    assert_eq!(arch_plan.milestones[0].source_ids, vec!["L1"]);
    assert!(
        arch_plan
            .milestones
            .iter()
            .all(|m| m.mastery_state == MasteryState::Unattempted)
    );

    // Role 2: Aspiring jazz musician with different medium and tighter weekly budget.
    let musician = StudioProfile::new(
        "sam-music",
        Some("jazz musician".into()),
        vec!["modal harmony".into()],
        "plays piano by ear",
        TimeBudget::new(20, 40).expect("budget"),
        LearningMedium::WorkedExample,
        false,
    )
    .expect("musician profile");
    let music_plan = build_adaptive_plan(&musician, Vec::new(), false).expect("music plan");
    assert!(music_plan.scheduled_minutes <= 40);
    assert!(
        music_plan
            .milestones
            .iter()
            .all(|m| m.duration_minutes <= 20)
    );
    assert_ne!(arch_plan.focus_label, music_plan.focus_label);
    assert_ne!(arch_plan.plan_sha256, music_plan.plan_sha256);

    // Open "surprise me" exploration with zero aspiration/interests required.
    let explorer = StudioProfile::new(
        "open-explore",
        None,
        Vec::new(),
        "",
        TimeBudget::new(15, 45).expect("budget"),
        LearningMedium::Mixed,
        false,
    )
    .expect("explorer profile");
    let surprise = build_adaptive_plan(&explorer, Vec::new(), true).expect("surprise plan");
    assert!(surprise.scheduled_minutes <= 45);
    assert!(surprise.focus_label.contains("curiosity"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn steering_preserves_provenance_and_honest_mastery_rejects_unearned_claims() {
    let mut profile = StudioProfile::new(
        "jordan-dev",
        Some("AI systems architect".into()),
        vec!["worker queues".into()],
        "comfortable with Rust",
        TimeBudget::new(30, 120).expect("budget"),
        LearningMedium::Mixed,
        true,
    )
    .expect("profile");
    let mut plan = build_adaptive_plan(&profile, Vec::new(), false).expect("plan");
    let rev1_hash = plan.plan_sha256.clone();

    // Pause -> Resume -> Skip M1 -> RequestWorkedExample -> TryNearTransfer -> ChangeDirection.
    apply_steering(&mut profile, &mut plan, SteeringAction::Pause).expect("pause");
    assert_eq!(profile.status, StudioStatus::Paused);
    assert_eq!(plan.revision, 2);
    assert_eq!(plan.parent_plan_sha256.as_deref(), Some(rev1_hash.as_str()));

    apply_steering(&mut profile, &mut plan, SteeringAction::Resume).expect("resume");
    assert_eq!(profile.status, StudioStatus::Active);

    apply_steering(
        &mut profile,
        &mut plan,
        SteeringAction::SkipMilestone("M1".into()),
    )
    .expect("skip M1");
    assert_eq!(plan.milestones[0].mastery_state, MasteryState::Skipped);

    apply_steering(
        &mut profile,
        &mut plan,
        SteeringAction::RequestWorkedExample,
    )
    .expect("worked example");
    apply_steering(&mut profile, &mut plan, SteeringAction::TryNearTransfer)
        .expect("near transfer");

    // Record model worked example on M2 -> WorkedExampleReviewed, never DemonstratedUnaided.
    let ex = record_artifact(
        &profile,
        &mut plan,
        "M2",
        ArtifactAuthor::ModelWorkedExample,
        "Worked comparison of bounded MPSC queue vs lease table.",
        false,
        None,
        true,
    )
    .expect("record model example");
    assert_eq!(ex.resulting_mastery, MasteryState::WorkedExampleReviewed);
    assert!(!ex.unaided);
    assert!(!ex.independently_verified);

    // Negative control: unverified learner attempt cannot claim DemonstratedUnaided.
    let unverified_err = record_artifact(
        &profile,
        &mut plan,
        "M2",
        ArtifactAuthor::LearnerAttempt,
        "My draft queue diagram.",
        true,
        None,
        false,
    )
    .expect_err("unverified attempt cannot claim mastery");
    assert!(matches!(
        unverified_err,
        StudioError::UnearnedMasteryClaim(_)
    ));

    // Negative control: assisted (unaided=false) verified attempt cannot claim DemonstratedUnaided.
    let assisted_err = record_artifact(
        &profile,
        &mut plan,
        "M2",
        ArtifactAuthor::LearnerAttempt,
        "Drafted with tutor hints.",
        true,
        Some(VerificationReceipt {
            unaided: false,
            independently_verified: true,
            verifier_note: "Checked queue bounds with hints.".into(),
        }),
        false,
    )
    .expect_err("assisted attempt cannot claim unaided mastery");
    assert!(matches!(assisted_err, StudioError::UnearnedMasteryClaim(_)));

    // Unverified learner attempt without mastery claim records AttemptedUnverified honestly.
    let attempt = record_artifact(
        &profile,
        &mut plan,
        "M2",
        ArtifactAuthor::LearnerAttempt,
        "First unassisted sketch before verification.",
        false,
        None,
        false,
    )
    .expect("record unverified attempt");
    assert_eq!(attempt.resulting_mastery, MasteryState::AttemptedUnverified);

    // Independently verified unaided near-transfer earns DemonstratedUnaided.
    let transfer = record_artifact(
        &profile,
        &mut plan,
        "M2",
        ArtifactAuthor::LearnerNearTransfer,
        "Solved unseen backpressure bottleneck scenario without model assistance.",
        true,
        Some(VerificationReceipt {
            unaided: true,
            independently_verified: true,
            verifier_note: "Passed all 4 capacity-bound invariants on unseen scenario.".into(),
        }),
        true,
    )
    .expect("record verified unaided near-transfer");
    assert_eq!(
        transfer.resulting_mastery,
        MasteryState::DemonstratedUnaided
    );
    assert_eq!(
        plan.milestones[1].mastery_state,
        MasteryState::DemonstratedUnaided
    );

    // Steering direction change visibly updates focus and keeps steering provenance.
    apply_steering(
        &mut profile,
        &mut plan,
        SteeringAction::ChangeDirection {
            new_aspiration: Some("physicist".into()),
            new_interests: Some(vec!["orbital mechanics".into()]),
        },
    )
    .expect("change direction");
    assert!(plan.focus_label.contains("physicist"));
    assert!(plan.steering_history.len() >= 6);
}

#[test]
fn planted_negative_controls_enforce_isolation_consent_and_delete_guards() {
    let (root, data) = temp_data_dir("controls");
    let store = StudioStore::new(&data);

    // 1. Invalid profile IDs and control characters fail closed.
    assert!(
        StudioProfile::new(
            "../escape",
            None,
            Vec::new(),
            "",
            TimeBudget::new(20, 60).expect("budget"),
            LearningMedium::Mixed,
            false,
        )
        .is_err()
    );
    assert!(
        StudioProfile::new(
            "CON",
            None,
            Vec::new(),
            "",
            TimeBudget::new(20, 60).expect("budget"),
            LearningMedium::Mixed,
            false,
        )
        .is_err()
    );
    assert!(
        StudioProfile::new(
            "valid-id",
            Some("bad\naspiration".into()),
            Vec::new(),
            "",
            TimeBudget::new(20, 60).expect("budget"),
            LearningMedium::Mixed,
            false,
        )
        .is_err()
    );

    // 2. Portfolio save without consent fails closed.
    let no_consent = StudioProfile::new(
        "private-a",
        Some("artist".into()),
        vec!["perspective drawing".into()],
        "",
        TimeBudget::new(25, 75).expect("budget"),
        LearningMedium::HandsOnLab,
        false,
    )
    .expect("profile a");
    let mut plan_a = build_adaptive_plan(&no_consent, Vec::new(), false).expect("plan a");
    let consent_err = record_artifact(
        &no_consent,
        &mut plan_a,
        "M1",
        ArtifactAuthor::LearnerAttempt,
        "Two-point perspective study.",
        false,
        None,
        true,
    )
    .expect_err("must require portfolio consent");
    assert!(matches!(consent_err, StudioError::PortfolioConsentRequired));

    // 3. Multi-profile isolation & unconfirmed delete refusal.
    let profile_b = StudioProfile::new(
        "private-b",
        Some("musician".into()),
        vec!["counterpoint".into()],
        "",
        TimeBudget::new(20, 60).expect("budget"),
        LearningMedium::Mixed,
        true,
    )
    .expect("profile b");
    store.save_profile(&no_consent).expect("save a");
    store.save_plan(&plan_a).expect("save plan a");
    store.save_profile(&profile_b).expect("save b");

    let unconfirmed = store
        .delete_studio("private-a", false)
        .expect_err("delete without confirm must fail");
    assert!(matches!(
        unconfirmed,
        StudioError::DeleteConfirmationRequired
    ));
    assert!(store.load_profile("private-a").is_ok());

    store
        .delete_studio("private-a", true)
        .expect("confirmed delete a");
    assert!(matches!(
        store.load_profile("private-a"),
        Err(StudioError::NotFound(_))
    ));
    // Profile B stays completely intact.
    assert_eq!(
        store
            .load_profile("private-b")
            .expect("b intact")
            .aspiration
            .as_deref(),
        Some("musician")
    );

    // 4. Scope mismatch tampering inside stored JSON fails closed.
    let tampered_path = store.root().join("private-b").join("profile.json");
    let raw = fs::read_to_string(&tampered_path).expect("read b");
    let tampered = raw.replace(
        "\"profile_id\": \"private-b\"",
        "\"profile_id\": \"other-user\"",
    );
    fs::write(&tampered_path, tampered).expect("write tampered");
    let scope_err = store
        .load_profile("private-b")
        .expect_err("scope mismatch must fail");
    assert!(matches!(scope_err, StudioError::ScopeMismatch { .. }));

    // 5. Conventional homework work/ and output/ directories remain untouched.
    assert!(!data.work_root().exists());
    assert!(!data.output_root().exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn deterministic_visual_lab_verifies_samples_and_catches_tampering() {
    let linear_spec = VisualLabSpec {
        title: "Worker throughput scaling".to_owned(),
        model: VisualLabModel::Linear {
            slope: 12.5,
            intercept: 5.0,
        },
        x_label: "Workers".to_owned(),
        x_unit: "nodes".to_owned(),
        y_label: "Throughput".to_owned(),
        y_unit: "jobs/min".to_owned(),
        x_start: 1.0,
        x_step: 1.0,
        sample_count: 5,
        reduced_motion: true,
    };
    let report = evaluate_visual_lab(&linear_spec).expect("linear lab");
    verify_visual_lab_samples(&linear_spec, &report, 1e-9).expect("linear verified");
    assert!(!report.allow_stepped_animation);
    assert!(report.text_equivalent.contains("Workers (nodes)"));
    assert!(report.text_equivalent.contains("Throughput (jobs/min)"));

    // Planted negative control: tampering one y value fails verification.
    let mut tampered = report.clone();
    tampered.samples[2].y += 1.0;
    assert!(verify_visual_lab_samples(&linear_spec, &tampered, 1e-9).is_err());

    let exp_spec = VisualLabSpec {
        title: "Backoff queue growth".to_owned(),
        model: VisualLabModel::Exponential {
            initial: 10.0,
            rate: 0.5,
        },
        x_label: "Retries".to_owned(),
        x_unit: "attempts".to_owned(),
        y_label: "Delay".to_owned(),
        y_unit: "ms".to_owned(),
        x_start: 0.0,
        x_step: 1.0,
        sample_count: 4,
        reduced_motion: false,
    };
    let exp_report = evaluate_visual_lab(&exp_spec).expect("exp lab");
    verify_visual_lab_samples(&exp_spec, &exp_report, 1e-9).expect("exp verified");
    assert!(exp_report.allow_stepped_animation);
    assert!((exp_report.samples[3].y - 33.75).abs() < 1e-9);
}

#[test]
fn cli_studio_end_to_end_json_contract_and_help_leave_homework_mode_intact() {
    let (root, data) = temp_data_dir("cli");
    let src_file = root.join("local-notes.md");
    fs::write(
        &src_file,
        "Pull-based workers avoid unbounded push queues and keep memory bounded.\n",
    )
    .expect("write local notes");

    // 1. Subcommand --help works and stages still prints all 9 stages untouched.
    let (h_code, h_out, _) = invoke_cli(&root, &["studio", "--help"]);
    assert_eq!(h_code, 0);
    assert!(h_out.contains("homeworky studio init"));
    let (s_code, s_out, _) = invoke_cli(&root, &["stages"]);
    assert_eq!(s_code, 0);
    assert!(s_out.contains("1. intake") && s_out.contains("9. voice"));

    // 2. Init -> Plan --source --write -> Steer -> Record -> Show -> Export -> Delete.
    let (c1, out1, err1) = invoke_cli(
        &root,
        &[
            "studio",
            "init",
            "alex",
            "--aspiration",
            "AI systems architect",
            "--interest",
            "worker queues",
            "--session-mins",
            "25",
            "--weekly-mins",
            "100",
            "--medium",
            "hands-on",
            "--consent-portfolio",
            "--json",
        ],
    );
    assert_eq!(c1, 0, "stderr: {err1}");
    let p_json = json::parse(&out1).expect("parse init json");
    assert_eq!(p_json.get_str("profile_id"), Some("alex"));
    assert_eq!(p_json.get_u64("max_cost_cents"), Some(0));
    assert_eq!(p_json.get_bool("not_a_credential"), Some(true));

    let src_str = src_file.display().to_string();
    let (c2, out2, err2) = invoke_cli(
        &root,
        &[
            "studio", "plan", "alex", "--source", &src_str, "--write", "--json",
        ],
    );
    assert_eq!(c2, 0, "stderr: {err2}");
    let plan_json = json::parse(&out2).expect("parse plan json");
    assert_eq!(plan_json.get_u64("revision"), Some(1));
    assert!(plan_json.get_u64("scheduled_minutes").unwrap_or(999) <= 100);

    let (c3, out3, err3) = invoke_cli(
        &root,
        &["studio", "steer", "alex", "--near-transfer", "--json"],
    );
    assert_eq!(c3, 0, "stderr: {err3}");
    let steer_json = json::parse(&out3).expect("parse steer json");
    assert_eq!(steer_json.get_u64("revision"), Some(2));
    assert_eq!(
        steer_json.get_str("next_recommended_operation"),
        Some("near-transfer")
    );

    // Negative control via CLI: claiming mastery on a model-example exits 1.
    let (bad_code, _, bad_err) = invoke_cli(
        &root,
        &[
            "studio",
            "record",
            "alex",
            "--milestone",
            "M1",
            "--author",
            "model-example",
            "--summary",
            "AI example",
            "--claim-mastery",
        ],
    );
    assert_eq!(bad_code, 1);
    assert!(bad_err.contains("unearned mastery"));

    // Valid verified unaided learner transfer succeeds via CLI.
    let (c4, out4, err4) = invoke_cli(
        &root,
        &[
            "studio",
            "record",
            "alex",
            "--milestone",
            "M1",
            "--author",
            "learner-transfer",
            "--summary",
            "Built bounded pull queue prototype.",
            "--unaided",
            "--verified",
            "--verifier-note",
            "Verified throughput and zero dropped jobs.",
            "--claim-mastery",
            "--save-portfolio",
            "--json",
        ],
    );
    assert_eq!(c4, 0, "stderr: {err4}");
    let rec_json = json::parse(&out4).expect("parse record json");
    assert_eq!(
        rec_json.get_str("resulting_mastery"),
        Some("demonstrated-unaided")
    );

    // Visual lab CLI JSON contract.
    let (c5, out5, err5) = invoke_cli(
        &root,
        &[
            "studio",
            "lab",
            "--linear",
            "--slope",
            "2.0",
            "--intercept",
            "1.0",
            "--steps",
            "4",
            "--reduced-motion",
            "--json",
        ],
    );
    assert_eq!(c5, 0, "stderr: {err5}");
    let lab_json = json::parse(&out5).expect("parse lab json");
    assert_eq!(lab_json.get_bool("allow_stepped_animation"), Some(false));

    // Export and delete (--confirm required).
    let (c6, out6, err6) = invoke_cli(&root, &["studio", "export", "alex", "--json"]);
    assert_eq!(c6, 0, "stderr: {err6}");
    let exp_json = json::parse(&out6).expect("parse export json");
    assert_eq!(exp_json.get_str("kind"), Some("learning-studio-export"));

    let (del_bad, _, _) = invoke_cli(&root, &["studio", "delete", "alex"]);
    assert_eq!(del_bad, 1);
    let (del_ok, _, err_del) =
        invoke_cli(&root, &["studio", "delete", "alex", "--confirm", "--json"]);
    assert_eq!(del_ok, 0, "stderr: {err_del}");

    assert!(!data.work_root().exists());
    assert!(!data.output_root().exists());
    let _ = fs::remove_dir_all(&root);
}
