//! Regression tests for every Critical, High, Medium, and Low security and correctness
//! defect identified during the post-Wave-10 bug hunt and security audit.

use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::cli;
use homeworky::deliver::{
    PipelineRunOptions, VoiceOptions, run_full_pipeline, run_retune, run_voice_and_deliver,
};
use homeworky::drafting::contains_whole_task_id;
use homeworky::eval::parse_blind_choice;
use homeworky::fun::{FunTone, render_local_meme_card};
use homeworky::helpers::{detect_output_mode, extract_length_bounds};
use homeworky::http::{self, HttpError, LoopbackEndpoint};
use homeworky::intake::{IntakeRequest, IntakeSource, UnreadSourceKind, run_intake};
use homeworky::paths::{DataDir, is_same_or_nested, normalize_lexical, read_bounded_text_file};
use homeworky::planner::{
    CallOutcome, LedgerEntry, PlanInput, QuotaView, StopCondition, append_ledger_entry,
    compute_plan, read_workspace_ledger,
};
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{detect_draft_gaps, run_loop_stage, verify_polish_diff_guard};
use homeworky::quiz::{
    AnswerGrade, QuestionKind, QuizQuestion, generate_quiz_bank, grade_response, render_quiz_sheet,
};
use homeworky::retention::{Config, validate_prunable_target};
use homeworky::routes::{
    BillingPool, CliHarnessAdapter, CliHarnessKind, ModelReply, ModelRequest, RouteAdapter,
    RouteError, RouteKind, is_safe_model_id,
};
use homeworky::schema::{OutputMode, Requirements};
use homeworky::sources::{
    ProvidedReading, ResearchRequest, read_source_records, run_research_stage,
};
use homeworky::study_guide::{generate_study_guide, lint_quick_lessons};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-sec-reg-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

fn sample_profile(id: &str, level: EducationLevel, locale: &str) -> Profile {
    Profile {
        id: id.into(),
        name: "Jordan Kim".into(),
        level,
        language: locale.split('-').next().unwrap_or("en").into(),
        locale: locale.into(),
        culture: locale.split('-').nth(1).unwrap_or("US").into(),
        course: Some("Seminar 101".into()),
        ..Profile::default()
    }
}

#[test]
fn http_rejects_crlf_base_path_query_userinfo_leak_and_overflow_framing() {
    // C-1: CRLF / query / fragment / traversal in LoopbackEndpoint::base_path must be rejected.
    assert!(matches!(
        LoopbackEndpoint::parse("http://127.0.0.1:11434/api\r\nHost: evil\r\n"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LoopbackEndpoint::parse("http://127.0.0.1:11434/api?foo=bar"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LoopbackEndpoint::parse("http://127.0.0.1:11434/api#frag"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LoopbackEndpoint::parse("http://127.0.0.1:11434/api/../admin"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LoopbackEndpoint::parse("http://[::2]:11434"),
        Err(HttpError::NonLoopback(_))
    ));

    // M-6: Credentials in invalid URL must be redacted from error strings.
    let err = LoopbackEndpoint::parse("https://alice:supersecret@127.0.0.1:11434")
        .expect_err("must reject https");
    let msg = err.to_string();
    assert!(!msg.contains("supersecret"), "leaked password: {msg}");
    assert!(msg.contains("<redacted>"));

    // Bug #3 / M-1: Huge Content-Length (`usize::MAX`) must return ResponseTooLarge, never panic/wrap.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let t1 = thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n{}";
        let _ = s.write_all(resp.as_bytes());
    });
    let ep = LoopbackEndpoint::parse(&format!("http://127.0.0.1:{port}")).expect("ep");
    assert!(matches!(
        http::get_json(&ep, "/v1/models", Duration::from_secs(2)),
        Err(HttpError::ResponseTooLarge(_))
    ));
    t1.join().expect("join");

    // Bug #3 / M-1: Huge chunk size (`ffffffffffffffff`) must return ResponseTooLarge, never overflow.
    let listener2 = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port2 = listener2.local_addr().expect("addr").port();
    let t2 = thread::spawn(move || {
        let (mut s, _) = listener2.accept().expect("accept");
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nhi\r\n0\r\n\r\n";
        let _ = s.write_all(resp.as_bytes());
    });
    let ep2 = LoopbackEndpoint::parse(&format!("http://127.0.0.1:{port2}")).expect("ep2");
    assert!(matches!(
        http::get_json(&ep2, "/v1/models", Duration::from_secs(2)),
        Err(HttpError::ResponseTooLarge(_))
    ));
    t2.join().expect("join2");

    // M-1: Conflicting Content-Length + Transfer-Encoding must be rejected.
    let listener3 = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port3 = listener3.local_addr().expect("addr").port();
    let t3 = thread::spawn(move || {
        let (mut s, _) = listener3.accept().expect("accept");
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n";
        let _ = s.write_all(resp.as_bytes());
    });
    let ep3 = LoopbackEndpoint::parse(&format!("http://127.0.0.1:{port3}")).expect("ep3");
    assert!(matches!(
        http::get_json(&ep3, "/v1/models", Duration::from_secs(2)),
        Err(HttpError::Protocol(_))
    ));
    t3.join().expect("join3");
}

#[test]
fn paths_config_and_prune_protect_relative_parents_and_invalid_config_types() {
    // Bug #22 / H-1: `normalize_lexical` must preserve leading `..` on relative paths.
    assert_eq!(
        normalize_lexical(Path::new("../work/out")),
        PathBuf::from("../work/out")
    );
    assert!(!is_same_or_nested(
        Path::new("../work/out"),
        Path::new("work")
    ));

    // Bug #30: Wrong-typed config numeric fields must fail validation instead of silently falling back.
    assert!(
        Config::from_json_str(r#"{"schema_version":1,"retention_days":"bad"}"#).is_err(),
        "non-integer retention_days must be rejected"
    );
    assert!(
        Config::from_json_str(r#"{"schema_version":1,"paid_cap_per_run_cents":-5}"#).is_err(),
        "negative paid_cap_per_run_cents must be rejected"
    );

    // H-1: `validate_prunable_target` rejects output_root and profiles_dir and work_root itself.
    let (root, data) = temp_dir("prune-bounds");
    data.ensure_base_dirs().expect("dirs");
    assert!(validate_prunable_target(&data, &data.work_root()).is_err());
    assert!(validate_prunable_target(&data, data.output_root()).is_err());
    assert!(validate_prunable_target(&data, &data.profiles_dir()).is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn intake_normalizes_conflicting_length_bounds_diacritics_and_rejects_missing_attachment() {
    // Bug #4: Essay minimum 1000 words + sub-section maximum 200 words must NOT produce min > max.
    let bounds = extract_length_bounds(
        "Write an essay of at least 1000 words. Include an abstract of maximum 200 words.",
    );
    assert!(
        bounds
            .word_min
            .zip(bounds.word_max)
            .is_none_or(|(min, max)| min <= max),
        "bounds violated invariant: {bounds:?}"
    );
    let rev = extract_length_bounds("Write 800-500 words.");
    let place = extract_length_bounds("Read Chapter 12, pages 40 to 55, and explain tides.");
    assert_eq!((place.page_min, place.page_max), (None, None));
    let both = extract_length_bounds("Write 3 pages, 600 words.");
    assert!(both.page_min.or(both.page_max).is_some());
    assert!(both.word_min.or(both.word_max).is_some());
    assert_eq!(rev.word_min, Some(500));
    assert_eq!(rev.word_max, Some(800));

    // Bug #27: Accented French & Spanish prompts detect Compose mode.
    assert_eq!(
        detect_output_mode("R\u{00E9}digez un essai argument\u{00E9} sur les transports publics."),
        Some(OutputMode::Compose)
    );
    assert_eq!(
        detect_output_mode("Presente un informe anal\u{00ED}tico de 500 palabras."),
        Some(OutputMode::Compose)
    );

    // Bug #4 end-to-end: Intake writes valid parseable requirements.json even on conflicting bounds.
    let (root, data) = temp_dir("intake-bounds");
    let profile = sample_profile("p1", EducationLevel::Undergraduate, "en-US");
    ProfileStore::new(&data).save(&profile).expect("save");
    let res = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "conflicting-bounds".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: Energy Grid\nWrite an essay of at least 1000 words. Include an abstract of maximum 200 words.\n1. Analyze grid storage.\n".into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake must succeed with normalized bounds");
    let reloaded =
        Requirements::read_from_file(&res.layout.requirements_path()).expect("readable reqs");
    assert_eq!(reloaded.job_id, "conflicting-bounds");

    // Bug #28: Missing attachment must error rather than claiming it was copied.
    let missing_err = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "missing-attach".into(),
            sources: vec![IntakeSource::UnreadFile {
                path: root.join("does-not-exist.pdf"),
                kind: UnreadSourceKind::Pdf,
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    );
    assert!(missing_err.is_err(), "missing attachment must fail");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn polish_diff_guard_catches_multi_digit_citations_swaps_duplicates_and_empty_draft() {
    // Bug #5: Multi-digit citation `[S12]` must NOT leak `'2'` as a factual number.
    let before = "The study reported 2 methods in 2024 [S12].";
    let dropped_fact = "The study reported methods in 2024 [S12].";
    assert!(
        !verify_polish_diff_guard(before, dropped_fact).is_empty(),
        "dropping factual '2' must be caught even when [S12] is present"
    );

    // Order swap must be caught.
    assert!(
        !verify_polish_diff_guard(
            "In 2020, runoff fell 50% [S1].",
            "In 50, runoff fell 2020% [S1]."
        )
        .is_empty(),
        "swapped numeric facts must be caught"
    );

    // Negative sign flip must be caught.
    assert!(
        !verify_polish_diff_guard("Temperature was -5 C [S1].", "Temperature was 5 C [S1].")
            .is_empty(),
        "negative sign flip must be caught"
    );

    // Dropping one of two repeated citations must be caught.
    assert!(
        !verify_polish_diff_guard("Fact one [S1]. Fact two [S1].", "Fact one [S1]. Fact two.")
            .is_empty(),
        "dropped duplicate citation must be caught"
    );

    // Empty reply on a draft without digits/quotes/citations must be rejected.
    assert!(
        !verify_polish_diff_guard("Cats sleep often during the afternoon.", "   ").is_empty(),
        "empty polish output must be rejected"
    );

    // Bug #21: Whole task ID matching prevents `T1` matching `T10`.
    assert!(!contains_whole_task_id("Section covers T10 and T11.", "T1"));
    assert!(contains_whole_task_id("Section covers [T1] and T10.", "T1"));
}

#[test]
fn weekly_spend_cap_aggregates_across_jobs_and_blocks_zero_metered_pricing() {
    let (root, data) = temp_dir("weekly-cap");
    let now = 1_765_000_000_u64;

    // Job 1 spent 400 cents this week.
    let j1 = data.job("job-one").expect("j1");
    j1.create_work_tree().expect("work");
    append_ledger_entry(
        &j1.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: now - 3600,
            job_id: "job-one".into(),
            stage: "build".into(),
            route_id: "openrouter".into(),
            host: "openrouter.ai".into(),
            model: "test".into(),
            prompt_tokens: 1000,
            completion_tokens: 1000,
            observed_cost_cents: 400,
            outcome: CallOutcome::Ok,
        },
    )
    .expect("append");

    // Job 2 loads workspace ledger and sees 400 cents already spent against 400-cent weekly cap.
    let all = read_workspace_ledger(&data);
    assert_eq!(all.len(), 1);
    let cfg = Config {
        paid_cap_per_run_cents: Some(500),
        paid_cap_per_week_cents: Some(400),
        ..Config::default()
    };

    let plan = compute_plan(&PlanInput {
        job_id: "job-two".into(),
        task_count: 1,
        target_words: Some(300),
        now_epoch_secs: now,
        config: cfg.clone(),
        quota_views: vec![QuotaView {
            route_id: "openrouter".into(),
            kind: RouteKind::OpenRouter,
            billing: BillingPool::Metered,
            ready: true,
            models: vec!["test".into()],
            windows: Vec::new(),
            pricing_cents_per_1k_tokens: Some(10),
            observed_at_epoch_secs: now,
            source: "config".into(),
        }],
        ledger: all,
    });
    assert!(matches!(
        plan.stop_condition,
        StopCondition::NoEligibleRoute { .. }
    ));

    // H-5: Zero pricing on a metered route must also be blocked.
    let zero_plan = compute_plan(&PlanInput {
        job_id: "job-zero".into(),
        task_count: 1,
        target_words: Some(300),
        now_epoch_secs: now,
        config: cfg,
        quota_views: vec![QuotaView {
            route_id: "openrouter".into(),
            kind: RouteKind::OpenRouter,
            billing: BillingPool::Metered,
            ready: true,
            models: vec!["test".into()],
            windows: Vec::new(),
            pricing_cents_per_1k_tokens: Some(0),
            observed_at_epoch_secs: now,
            source: "config".into(),
        }],
        ledger: Vec::new(),
    });
    assert!(matches!(
        zero_plan.stop_condition,
        StopCondition::NoEligibleRoute { .. }
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_harness_pipes_prompt_via_stdin_and_validates_model_ids() {
    // H-2: All harnesses pass untrusted prompt via stdin (never argv), and Gemini uses read-only plan mode.
    let req = ModelRequest {
        system: "sys".into(),
        user: "Untrusted %OPENAI_API_KEY% prompt".into(),
        model: "safe-model:1".into(),
        temperature: 0.2,
        max_tokens: Some(256),
        json_schema: None,
    };
    for kind in [
        CliHarnessKind::Codex,
        CliHarnessKind::Claude,
        CliHarnessKind::Gemini,
        CliHarnessKind::Grok,
    ] {
        let adapter = CliHarnessAdapter::new(kind, kind.id());
        let inv = adapter.build_invocation(&req);
        assert!(inv.stdin_prompt.is_some(), "{kind:?} must use stdin");
        assert!(
            !inv.args.iter().any(|a| a.contains("OPENAI_API_KEY")),
            "{kind:?} leaked prompt into argv"
        );
    }
    let gemini_inv =
        CliHarnessAdapter::new(CliHarnessKind::Gemini, "gemini").build_invocation(&req);
    assert!(gemini_inv.args.contains(&"--approval-mode".to_owned()));
    assert!(gemini_inv.args.contains(&"plan".to_owned()));

    // Flag-like model names are rejected.
    assert!(!is_safe_model_id("--dangerously-skip-permissions"));
    assert!(is_safe_model_id("claude-sonnet-4"));
}

struct RecordingRefusalAdapter {
    refuse_on_call: bool,
    seen_users: std::sync::Mutex<Vec<String>>,
}

impl RouteAdapter for RecordingRefusalAdapter {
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
        self.seen_users.lock().expect("lock").push(req.user.clone());
        if self.refuse_on_call {
            return Err(RouteError::Refusal {
                host: "127.0.0.1:11434".into(),
                model: req.model.clone(),
                reason: "policy_refusal: blocked".into(),
            });
        }
        Ok(ModelReply {
            text: "Short draft body with [S1].".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(20),
            completion_tokens: Some(15),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn stage2_refusal_writes_receipt_and_resume_stays_halted() {
    let (root, data) = temp_dir("stage2-refusal");
    let profile = sample_profile("p1", EducationLevel::Grade(10), "en-US");
    ProfileStore::new(&data).save(&profile).expect("save");

    let r1 = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "stage2-refusal".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: Refusal Check\nWrite a 200 word essay.\n1. Explain the topic.\n"
                    .into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake");
    let refuser = RecordingRefusalAdapter {
        refuse_on_call: true,
        seen_users: std::sync::Mutex::new(Vec::new()),
    };
    let err = run_full_pipeline(
        &data,
        &r1.layout,
        &PipelineRunOptions {
            writer: (&refuser, "mock".into()),
            judge: (&refuser, "mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect_err("must halt on Stage 2 refusal");
    assert!(matches!(
        err,
        homeworky::drafting::DraftError::Refusal { .. }
    ));
    assert!(
        r1.layout.receipt_path().is_file(),
        "receipt.json must be written on Stage 2 refusal"
    );

    let calls_before = refuser.seen_users.lock().expect("lock").len();
    let second_err = run_full_pipeline(
        &data,
        &r1.layout,
        &PipelineRunOptions {
            writer: (&refuser, "mock".into()),
            judge: (&refuser, "mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: true,
        },
    )
    .expect_err("must remain halted on prior refusal");
    assert!(matches!(
        second_err,
        homeworky::drafting::DraftError::Refusal { .. }
    ));
    assert_eq!(refuser.seen_users.lock().expect("lock").len(), calls_before);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sources_never_overwrite_fill_excludes_manifest_retune_forwards_feedback_and_loop_tracks_gaps() {
    let (root, data) = temp_dir("pipeline-regs");
    let profile = sample_profile("p1", EducationLevel::Grade(10), "en-US");
    ProfileStore::new(&data).save(&profile).expect("save");

    let f_a = root.join("reading_a.txt");
    let f_b = root.join("reading_b.txt");
    fs::create_dir_all(&root).expect("root");
    fs::write(&f_a, "Alpha reading content.").expect("a");
    fs::write(&f_b, "Beta reading content.").expect("b");
    let r2 = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "source-append".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: Worksheet\nComplete the worksheet.\n1. Answer item one: _____\n"
                    .into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake2");
    let bind2 = ProfileBind::read_from_job(&r2.layout).expect("bind2");
    for (title, path) in [("A", f_a), ("B", f_b)] {
        run_research_stage(
            &r2.layout,
            &r2.requirements,
            &bind2,
            &ResearchRequest {
                readings: vec![ProvidedReading {
                    title: title.into(),
                    path,
                }],
                transcripts: Vec::new(),
                nemalo_queries: Vec::new(),
                nemalo_enabled: false,
                nemalo: None,
                routes: Vec::new(),
            },
        )
        .expect("research");
    }
    let recs = read_source_records(&r2.layout.sources_path()).expect("recs");
    assert_eq!(recs.len(), 2);
    assert_ne!(recs[0].stored_path, recs[1].stored_path);
    assert!(
        fs::read_to_string(r2.layout.work_dir().join(&recs[0].stored_path))
            .expect("read s1")
            .contains("Alpha reading")
    );
    assert!(
        !recs[0]
            .url_or_citation
            .contains(root.to_string_lossy().as_ref())
    );

    fs::write(
        r2.layout.draft_dir().join("full-draft.md"),
        "T1 answer with [S1].\n",
    )
    .expect("draft");
    run_voice_and_deliver(
        &r2.layout,
        &r2.requirements,
        &bind2,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver fill");
    let orig_txt =
        fs::read_to_string(r2.layout.output_dir().join("original.txt")).expect("original.txt");
    assert!(
        !orig_txt.contains("schema_version"),
        "original.txt must not include sources-manifest.json"
    );

    verify_retune_feedback_and_stable_loop_gaps(&r2.layout, &r2.requirements, &bind2);
    let _ = fs::remove_dir_all(&root);
}

fn verify_retune_feedback_and_stable_loop_gaps(
    layout: &homeworky::paths::JobLayout,
    reqs: &Requirements,
    bind: &ProfileBind,
) {
    let recorder = RecordingRefusalAdapter {
        refuse_on_call: false,
        seen_users: std::sync::Mutex::new(Vec::new()),
    };
    run_retune(
        layout,
        "Make the wording tighter and clearer",
        Some((&recorder, "mock")),
        Some((&recorder, "mock")),
        &VoiceOptions::default(),
    )
    .expect("retune");
    assert!(
        recorder
            .seen_users
            .lock()
            .expect("lock")
            .iter()
            .any(|u| u.contains("Make the wording tighter")),
        "retune feedback must reach rerun model prompts"
    );

    let mut reqs_min = reqs.clone();
    reqs_min.format_rules.word_count_min = Some(500);
    let known_ids: HashSet<String> = ["S1".to_owned()].into_iter().collect();
    let initial = detect_draft_gaps("Short draft [S1].", &reqs_min, &known_ids);
    let loop_res =
        run_loop_stage(layout, &reqs_min, bind, &recorder, "mock", &initial, 1).expect("loop");
    assert!(
        !loop_res.resolved_gaps.iter().any(|g| g.kind == "length"),
        "still-failing length gap must not be marked resolved"
    );
}

#[test]
fn study_guide_html_escaping_and_ja_jp_quick_lessons_lint() {
    let (root, data) = temp_dir("sg-xss-ja");
    let profile = sample_profile("jp", EducationLevel::Grade(10), "ja-JP");
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "xss-ja".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: </details><img src=x onerror=alert(1)> Essay\nWrite a 300 word essay.\n1. Explain the topic.\n".into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let guide = generate_study_guide(
        &intake.requirements,
        &bind,
        &[],
        "Body paragraph about the topic.",
        None,
        FunTone::Chill,
    );
    for line in guide.lines() {
        if line.contains("<details>") {
            assert!(!line.contains("<img"), "unescaped HTML in details: {line}");
        }
    }
    let lint = lint_quick_lessons(&guide, &bind, &intake.requirements);
    assert!(lint.is_empty(), "ja-JP Quick lessons lint failed: {lint:?}");

    let bank = generate_quiz_bank(
        "xss-ja",
        &intake.requirements,
        &bind,
        &[],
        "Draft",
        FunTone::Chill,
    );
    let sheet = render_quiz_sheet(&bank, bind.effective_level());
    for line in sheet.lines() {
        if line.contains("<details>") {
            assert!(
                !line.contains("<img"),
                "unescaped HTML in quiz sheet: {line}"
            );
        }
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn quiz_whole_token_grading_meme_card_eval_and_cli_regressions() {
    let (root, data) = temp_dir("quiz-cli-regs");
    let math_q = QuizQuestion {
        number: 1,
        kind: QuestionKind::NearTransfer,
        prompt: "Solve 5t + 4 = 29".into(),
        expected_answer: "t = 5".into(),
        key_terms: vec!["5".into(), "25".into(), "subtract".into()],
        numeric_contract: Some(homeworky::quiz::NumericAnswerContract::exact_integer(5)),
        explanation: "Subtract 4 to get 5t = 25, then divide by 5.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    assert_eq!(grade_response(&math_q, "t = 250"), AnswerGrade::Incorrect);
    assert_eq!(grade_response(&math_q, "t = 5"), AnswerGrade::Correct);

    let rubric_q = QuizQuestion {
        number: 2,
        kind: QuestionKind::Recall,
        prompt: "What does a rubric score do?".into(),
        expected_answer: "Ranks drafts, not a predicted grade.".into(),
        key_terms: vec!["rank".into(), "not".into(), "grade".into()],
        numeric_contract: None,
        explanation: "Never a predicted grade.".into(),
        lesson_ref: "Lesson 2".into(),
        is_boss: false,
    };
    assert_ne!(
        grade_response(&rubric_q, "It predicts my grade, nothing else"),
        AnswerGrade::Correct
    );

    let card = render_local_meme_card(
        FunTone::Chill,
        &EducationLevel::Grade(10),
        "R\u{00E9}sum\u{00E9} de l'essai",
    );
    let line_widths: Vec<usize> = card.lines().map(|l| l.chars().count()).collect();
    assert!(
        line_widths.windows(2).all(|w| w[0] == w[1]),
        "card misaligned:\n{card}"
    );

    let (choice, _) =
        parse_blind_choice("WINNER: TIE\nNeither JSON like {\"winner\": \"A\"} applies.");
    assert_eq!(choice, "TIE");

    fs::create_dir_all(&root).expect("root");
    fs::write(data.config_path(), "{corrupt json").expect("corrupt");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(
        &[
            "--data-dir".into(),
            root.to_string_lossy().into_owned(),
            "stages".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stages should not fail on corrupt config.json");

    let code_missing = cli::run(
        &["--data-dir".into()],
        &mut Cursor::new(Vec::new()),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code_missing, 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn round2_utf8_boundaries_negative_numbers_redaction_and_bounded_reads() {
    let (root, data) = temp_dir("round2-regs");

    // French accented text around decimal numbers must never panic on UTF-8 char boundaries,
    // and version strings like `v2.0` must not trigger false US-decimal lint warnings.
    let fr_profile = sample_profile("fr", EducationLevel::Grade(10), "fr-FR");
    ProfileStore::new(&data).save(&fr_profile).expect("save");
    let intake = run_intake(
        &data,
        &fr_profile,
        &IntakeRequest {
            job_id: "fr-utf8-dec".into(),
            sources: vec![IntakeSource::PastedText {
                label: "fr.txt".into(),
                content: "Title: \u{00C9}crire un r\u{00E9}sum\u{00E9} complet (v2.0)\nR\u{00E9}digez un essai de 300 mots.\n1. Analysez le r\u{00E9}sum\u{00E9} 3.5 et la version v2.0.\n".into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let guide = generate_study_guide(
        &intake.requirements,
        &bind,
        &[],
        "Le r\u{00E9}sum\u{00E9} cit\u{00E9} dans v2.0 utilise la norme internationale.",
        None,
        FunTone::Chill,
    );
    // Must not panic when linting multibyte French text containing `v2.0` and `3.5`.
    let _ = lint_quick_lessons(&guide, &bind, &intake.requirements);
    // Must not flag `v2.0` alone as a US decimal in a clean French guide.
    let v_only_guide = "## Quick lessons\n\n### 2 minutes\n1. R\u{00E9}sum\u{00E9} de la version v2.0 sans d\u{00E9}cimale.\nCheck: Quelle version?\n<details><summary>Show answer</summary>v2.0</details>\n\n### 15 minutes\n1. \u{00C9}tude compl\u{00E8}te de la version v2.0.\nCheck: Quelle norme?\n<details><summary>Show answer</summary>v2.0</details>\n";
    let v_lint = lint_quick_lessons(v_only_guide, &bind, &intake.requirements);
    assert!(
        !v_lint
            .iter()
            .any(|issue| issue.rule.contains("decimal") || issue.detail.contains("decimal")),
        "v2.0 should not trigger US-decimal lint: {v_lint:?}"
    );

    // Non-ASCII task ID check must never slice mid-UTF-8 character.
    assert!(!contains_whole_task_id("a\u{00E9}1", "\u{00E9}"));
    assert!(contains_whole_task_id("[\u{00E9}]", "\u{00E9}"));

    // Negative numbers in quiz grading must not match their positive opposite.
    let neg_q = QuizQuestion {
        number: 1,
        kind: QuestionKind::NearTransfer,
        prompt: "Solve x + 5 = 0".into(),
        expected_answer: "x = -5".into(),
        key_terms: vec!["-5".into()],
        numeric_contract: Some(homeworky::quiz::NumericAnswerContract::exact_integer(-5)),
        explanation: "Subtract 5 from both sides to get -5.".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    assert_eq!(grade_response(&neg_q, "x = 5"), AnswerGrade::Incorrect);
    assert_eq!(grade_response(&neg_q, "x = -5"), AnswerGrade::Correct);

    // URL error redaction must strip credentials, sanitize control chars, and cap length.
    let long_host = "a".repeat(400);
    let evil_url = format!("https://user:topsecret@127.0.0.1/\x1b[31m{long_host}");
    let err = LoopbackEndpoint::parse(&evil_url).expect_err("must reject https");
    let msg = err.to_string();
    assert!(!msg.contains("topsecret"), "credential leaked: {msg}");
    assert!(!msg.contains('\x1b'), "control char leaked: {msg}");
    assert!(msg.len() < 260, "error message not bounded: {}", msg.len());

    // Bounded text file reader rejects directories and files exceeding max_bytes.
    fs::create_dir_all(&root).expect("root");
    assert!(read_bounded_text_file(&root, 1024).is_err());
    let big = root.join("big.txt");
    fs::write(&big, "0123456789abcdef").expect("write");
    assert!(read_bounded_text_file(&big, 8).is_err());
    assert_eq!(
        read_bounded_text_file(&big, 16).expect("ok"),
        "0123456789abcdef"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn round4_header_sanitization_and_retune_preconditions() {
    let (root, data) = temp_dir("round4-sec");
    let root_s = root.to_string_lossy().into_owned();

    // Header injection neutralization on Profile::bind.
    let mut dirty = sample_profile("p-dirty", EducationLevel::Grade(11), "en-US");
    dirty.name = "Alex\nDate: fake\x1b[31m".into();
    dirty.course = Some("Chem\r\n## Injected".into());
    let bound = dirty.bind(
        CivilDate {
            year: 2026,
            month: 12,
            day: 8,
        },
        Some("2026-12-08\nName: spoof"),
        None,
        None,
        None,
    );
    assert!(!bound.display_name.contains('\n'));
    assert!(!bound.display_name.contains('\x1b'));
    assert!(!bound.resolved_date.contains('\n'));
    assert!(!bound.course.as_deref().unwrap_or("").contains('\n'));

    // CLI `profile set` rejects control characters with exit 2.
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(
        &[
            "--data-dir".into(),
            root_s,
            "profile".into(),
            "set".into(),
            "badp".into(),
            "--name".into(),
            "Bad\nName".into(),
            "--level".into(),
            "grade-10".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 2, "newlines in --name must fail validation");

    let clean_profile = sample_profile("clean-p", EducationLevel::Grade(11), "en-US");
    ProfileStore::new(&data).save(&clean_profile).expect("save");
    let intake = run_intake(
        &data,
        &clean_profile,
        &IntakeRequest {
            job_id: "retune-guard".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: Retune Guard\nWrite a 200 word essay.\n1. Cover basics.\n".into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake");

    // Retune rejects blank feedback AND missing writer BEFORE creating an orphan archive dir.
    assert!(
        run_retune(
            &intake.layout,
            "   \n  ",
            None,
            None,
            &VoiceOptions::default()
        )
        .is_err()
    );
    assert!(
        run_retune(
            &intake.layout,
            "Add a deeper counterargument about grid stability.",
            None,
            None,
            &VoiceOptions::default(),
        )
        .is_err()
    );
    assert!(
        !intake.layout.versions_dir().join("retune-01").exists(),
        "failed retune precondition must not create orphan archive directory"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn round4_cli_status_and_subcommand_help() {
    let (root, data) = temp_dir("round4-cli");
    let root_s = root.to_string_lossy().into_owned();

    // CLI subcommand --help returns 0 with usage.
    let mut help_out = Vec::new();
    let help_code = cli::run(
        &["intake".into(), "--help".into()],
        &mut Cursor::new(Vec::new()),
        &mut help_out,
        &mut Vec::new(),
    );
    assert_eq!(help_code, 0);
    assert!(String::from_utf8_lossy(&help_out).contains("homeworky intake"));

    // Empty status lists gracefully, and status on a created job works in text & --json.
    let mut st_empty = Vec::new();
    let code_empty = cli::run(
        &["--data-dir".into(), root_s.clone(), "status".into()],
        &mut Cursor::new(Vec::new()),
        &mut st_empty,
        &mut Vec::new(),
    );
    assert_eq!(code_empty, 0);
    assert!(String::from_utf8_lossy(&st_empty).contains("No local jobs"));

    let clean_profile = sample_profile("clean-p", EducationLevel::Grade(11), "en-US");
    ProfileStore::new(&data).save(&clean_profile).expect("save");
    run_intake(
        &data,
        &clean_profile,
        &IntakeRequest {
            job_id: "status-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Title: Status Check\nWrite a 200 word essay.\n1. Cover basics.\n".into(),
            }],
            explicit_date: Some("2026-12-08".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 8,
            },
        },
    )
    .expect("intake");

    let mut st_all = Vec::new();
    assert_eq!(
        cli::run(
            &["--data-dir".into(), root_s.clone(), "status".into()],
            &mut Cursor::new(Vec::new()),
            &mut st_all,
            &mut Vec::new(),
        ),
        0
    );
    assert!(String::from_utf8_lossy(&st_all).contains("status-job"));

    let mut st_one = Vec::new();
    assert_eq!(
        cli::run(
            &[
                "--data-dir".into(),
                root_s.clone(),
                "status".into(),
                "status-job".into(),
                "--json".into(),
            ],
            &mut Cursor::new(Vec::new()),
            &mut st_one,
            &mut Vec::new(),
        ),
        0
    );
    let st_json = String::from_utf8_lossy(&st_one);
    assert!(st_json.contains("\"job_id\": \"status-job\""));
    assert!(st_json.contains("\"intake\""));

    let missing_code = cli::run(
        &[
            "--data-dir".into(),
            root_s,
            "status".into(),
            "does-not-exist".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(missing_code, 1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn wave35_tutor_bundle_limit_help_flags_and_clean_unknown_job_error() {
    let (root, data) = temp_dir("w35-polish");
    fs::create_dir_all(&root).expect("mkdir");
    let store = homeworky::tutor::TutorNoteStore::new(&data);

    // Reject oversized tutor-note bundles (> MAX_NOTES_PER_BUNDLE).
    let oversized_notes: Vec<String> = (0..=homeworky::tutor::MAX_NOTES_PER_BUNDLE)
        .map(|i| {
            format!(
                "{{\"schema_version\":1,\"profile_id\":\"alice\",\"course_id\":\"c{i}\",\"updated_at_epoch_secs\":1,\"preferred_approach\":null,\"preferences\":[],\"observed_attempts\":[],\"tentative_guesses\":[]}}"
            )
        })
        .collect();
    let bundle_path = root.join("oversized-bundle.json");
    fs::write(
        &bundle_path,
        format!(
            "{{\"schema_version\":1,\"profile_id\":\"alice\",\"notes\":[{}]}}",
            oversized_notes.join(",")
        ),
    )
    .expect("write bundle");
    let err = store.restore_notes("alice", &bundle_path);
    assert!(matches!(
        err,
        Err(homeworky::tutor::TutorError::InvalidNote(_))
    ));

    // Subcommand --help covers new research temporal/role flags and tutor subcommands.
    let mut r_help = Vec::new();
    assert_eq!(
        cli::run(
            &["research".into(), "--help".into()],
            &mut Cursor::new(Vec::new()),
            &mut r_help,
            &mut Vec::new(),
        ),
        0
    );
    let r_text = String::from_utf8_lossy(&r_help);
    for flag in [
        "--event-date",
        "--published-date",
        "--updated-date",
        "--source-role",
    ] {
        assert!(r_text.contains(flag), "missing {flag} in: {r_text}");
    }

    let mut t_help = Vec::new();
    assert_eq!(
        cli::run(
            &["tutor".into(), "--help".into()],
            &mut Cursor::new(Vec::new()),
            &mut t_help,
            &mut Vec::new(),
        ),
        0
    );
    assert!(String::from_utf8_lossy(&t_help).contains("homeworky tutor notes"));

    // Missing job in `tutor` returns clean single-prefix not-found error.
    let mut t_err = Vec::new();
    assert_eq!(
        cli::run(
            &[
                "--data-dir".into(),
                root.to_string_lossy().into_owned(),
                "tutor".into(),
                "unknown-tutor-job".into(),
            ],
            &mut Cursor::new(Vec::new()),
            &mut Vec::new(),
            &mut t_err,
        ),
        1
    );
    let err_str = String::from_utf8_lossy(&t_err);
    assert!(err_str.contains("job 'unknown-tutor-job' not found"));
    assert!(!err_str.contains("I/O error: I/O error:"));

    let _ = fs::remove_dir_all(&root);
}
