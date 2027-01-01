//! Wave 75 regression tests covering Issues #37, #38, and #40.
#![allow(clippy::too_many_lines)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::thread;
use std::time::Duration;

use homeworky::adaptive::{is_short_direct_task, read_adaptive_decisions};
use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, StagePolicy, VoiceOptions,
    run_full_pipeline, run_pipeline_with_policy_and_progress,
};
use homeworky::eval::{EvalFixture, run_eval_ablation};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::planner::read_stage_timing_summaries;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, LocalAdapterOptions, LocalOpenAiAdapter, ModelReply, ModelRequest, RouteAdapter,
    RouteError, RouteKind, check_context_window_fit, estimate_prompt_tokens,
    parse_llama_cpp_props_n_ctx, parse_ollama_ps_context_length,
};
use homeworky::stats::JudgeCalibration;

struct CountingMockAdapter {
    calls: AtomicUsize,
}

impl RouteAdapter for CountingMockAdapter {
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
        self.calls.fetch_add(1, Ordering::AcqRel);
        let text = if req.system.contains("blind evaluator") {
            "WINNER: A\nConcise and clear.".into()
        } else if req.system.contains("QA reviewer") {
            "The response accurately explains hydrogen bonding in ice within 100 words.".into()
        } else {
            "Ice floats on liquid water because hydrogen bonds lock water molecules into an open hexagonal lattice upon freezing, making solid ice less dense (0.917 g/cm^3) than liquid water (1.00 g/cm^3).".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(120),
            completion_tokens: Some(45),
            finish_reason: Some("stop".into()),
        })
    }
}

fn temp_data_dir(tag: &str) -> DataDir {
    let root = std::env::temp_dir().join(format!(
        "homeworky-wave75-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn seed_profile(data: &DataDir, id: &str, level: &str) -> Profile {
    let p = Profile {
        id: id.into(),
        name: "Jordan Lee".into(),
        level: EducationLevel::parse(level).expect("level"),
        language: "English".into(),
        location: Some("Seattle, WA, USA".into()),
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: None,
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    };
    ProfileStore::new(data).save(&p).expect("save profile");
    p
}

#[test]
fn issue37_probed_context_window_native_ollama_chat_and_overflow_warning() {
    assert_eq!(
        parse_ollama_ps_context_length(
            r#"{"models":[{"name":"qwen3.5:4b","context_length":4096}]}"#,
            "qwen3.5:4b"
        ),
        Some(4096)
    );
    assert_eq!(
        parse_llama_cpp_props_n_ctx(r#"{"default_generation_settings":{"n_ctx":8192}}"#),
        Some(8192)
    );

    // CJK text estimates more tokens per character than ASCII.
    let ascii_est = estimate_prompt_tokens(&"a".repeat(120));
    let cjk_est = estimate_prompt_tokens(&"日本語".repeat(40));
    assert!(
        cjk_est > ascii_est,
        "CJK should estimate more tokens ({cjk_est}) than equal-char ASCII ({ascii_est})"
    );
    let warn = check_context_window_fit(&"word ".repeat(2000), 2400, 4096)
        .expect("should warn when prompt + max_tokens exceeds 4096");
    assert!(warn.contains("OLLAMA_CONTEXT_LENGTH"));
    assert!(check_context_window_fit("Short prompt.", 500, 8192).is_none());

    // Live loopback stub serving `/api/ps` (4096) and native `/api/chat` with `num_ctx` & `think`.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}");
    let captured_chat_body = Arc::new(Mutex::new(String::new()));
    let cap_clone = Arc::clone(&captured_chat_body);

    let server = thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            let Ok(mut s) = stream else { break };
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = vec![0u8; 65536];
            let Ok(n) = s.read(&mut buf) else { continue };
            let raw = String::from_utf8_lossy(&buf[..n]);
            let body = if raw.starts_with("GET /api/ps") {
                r#"{"models":[{"name":"qwen3.5:4b","context_length":4096}]}"#.to_owned()
            } else if raw.starts_with("POST /api/chat") {
                if let Some((_, payload)) = raw.split_once("\r\n\r\n") {
                    *cap_clone.lock().unwrap() = payload.to_owned();
                }
                r#"{"model":"qwen3.5:4b","message":{"role":"assistant","content":"Native Ollama reply."},"done_reason":"stop","prompt_eval_count":55,"eval_count":12}"#.to_owned()
            } else {
                r#"{"error":"not found"}"#.to_owned()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let probe_adapter = LocalOpenAiAdapter::from_url(&url, Duration::from_secs(3)).expect("url");
    let info = probe_adapter
        .probe_served_context_window("qwen3.5:4b")
        .expect("probe /api/ps");
    assert_eq!(info.context_length, 4096);
    assert_eq!(info.backend, "ollama");

    let native_adapter = LocalOpenAiAdapter::from_url(&url, Duration::from_secs(3))
        .expect("url")
        .with_options(LocalAdapterOptions {
            num_ctx: Some(16_384),
            think: Some(false),
        });
    assert_eq!(
        native_adapter.probed_context_window("qwen3.5:4b"),
        Some(16_384)
    );
    let reply = native_adapter
        .call(&ModelRequest {
            system: "sys".into(),
            user: "hi".into(),
            model: "qwen3.5:4b".into(),
            temperature: 0.1,
            max_tokens: Some(128),
            json_schema: None,
        })
        .expect("native /api/chat");
    assert_eq!(reply.text, "Native Ollama reply.");
    assert_eq!(reply.prompt_tokens, Some(55));
    assert_eq!(reply.completion_tokens, Some(12));
    let sent = captured_chat_body.lock().unwrap().clone();
    assert!(sent.contains("\"num_ctx\":16384"), "payload: {sent}");
    assert!(sent.contains("\"think\":false"), "payload: {sent}");

    drop(server);
}

#[test]
fn issue40_short_direct_question_uses_adaptive_fast_path_instead_of_13_calls() {
    let data = temp_data_dir("issue40");
    let profile = seed_profile(&data, "u1", "8th grade");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "q-ice".into(),
            sources: vec![IntakeSource::PastedText {
                label: "question.txt".into(),
                content: "In no more than 100 words, explain why ice floats on liquid water."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");
    assert!(is_short_direct_task(&intake.requirements));

    let adapter = CountingMockAdapter {
        calls: AtomicUsize::new(0),
    };
    let res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "writer-m".into()),
            judge: (&adapter, "judge-m".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect("adaptive direct fast path");

    // 1 writer call + 1 QA judge call = 2 calls (instead of 13 rote calls!).
    let total_calls = adapter.calls.load(Ordering::Acquire);
    assert!(
        total_calls <= 3,
        "expected <= 3 calls on short direct task fast path, got {total_calls}"
    );
    assert!(res.delivery.deliverable_path.is_file());

    // adaptive-decisions.jsonl recorded DirectAnswer and Stop.
    let decisions = read_adaptive_decisions(&intake.layout);
    assert!(
        decisions.len() >= 2,
        "expected adaptive-decisions.jsonl entries, got {decisions:?}"
    );
    assert_eq!(decisions[0].action, "direct_answer");

    // Timing ledger + receipt stage_timings populated (Issue #38).
    let timings = read_stage_timing_summaries(&intake.layout.ledger_path());
    assert_ne!(timings.len(), 0);
    let receipt_raw = fs::read_to_string(intake.layout.receipt_path()).expect("receipt");
    let receipt = json::parse(&receipt_raw).expect("parse receipt");
    assert!(
        receipt
            .get("stage_timings")
            .and_then(json::JsonValue::as_array)
            .is_some_and(|a| !a.is_empty()),
        "receipt.json must include stage_timings"
    );

    // Classic override (`force_full_pipeline: true`) still runs full stages when requested.
    let data2 = temp_data_dir("issue40-full");
    let profile2 = seed_profile(&data2, "u1", "8th grade");
    let intake2 = run_intake(
        &data2,
        &profile2,
        &IntakeRequest {
            job_id: "q-ice-full".into(),
            sources: vec![IntakeSource::PastedText {
                label: "question.txt".into(),
                content: "In no more than 100 words, explain why ice floats on liquid water."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake2");
    let adapter2 = CountingMockAdapter {
        calls: AtomicUsize::new(0),
    };
    let _ = run_pipeline_with_policy_and_progress(
        &data2,
        &intake2.layout,
        &PipelineRunOptions {
            writer: (&adapter2, "writer-m".into()),
            judge: (&adapter2, "judge-m".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Classic,
            force_full_pipeline: true,
            stage_policy: None,
            version_models: Vec::new(),
            max_turns: None,
            review: false,
        },
        |_| {},
    )
    .expect("forced full pipeline");
    assert!(
        adapter2.calls.load(Ordering::Acquire) > total_calls,
        "forced full pipeline should run full stages"
    );

    let _ = fs::remove_dir_all(data.root());
    let _ = fs::remove_dir_all(data2.root());
}

#[test]
fn issue38_stage_policy_persistence_ablation_and_judge_calibration() {
    let data = temp_data_dir("issue38");
    data.ensure_base_dirs().expect("dirs");

    let mut policy = StagePolicy::all_enabled("qwen3.5:4b", "gemma4:e4b");
    policy.run_polish = false;
    policy.calibrated = true;
    policy.save_to_data_dir(&data).expect("save policy");
    let loaded = StagePolicy::load_for_models(&data, "qwen3.5:4b", "gemma4:e4b")
        .expect("load matching policy");
    assert!(!loaded.run_polish);
    assert!(loaded.calibrated);

    // Judge calibration (Rogan-Gladen bias correction).
    let cal_pairs = vec![
        (true, true),
        (true, true),
        (true, true),
        (true, false),
        (false, false),
        (false, false),
        (false, false),
        (false, true),
    ];
    let cal = JudgeCalibration::calibrate(&cal_pairs, 14, 20);
    assert!((cal.sensitivity - 0.75).abs() < 1e-6);
    assert!((cal.specificity - 0.75).abs() < 1e-6);
    assert!(cal.corrected_win_rate > cal.raw_win_rate);
    assert!(cal.corrected_ci95.0 <= cal.corrected_win_rate);
    assert!(cal.corrected_win_rate <= cal.corrected_ci95.1);

    // Stage ablation harness runs offline with mock adapter.
    let adapter = CountingMockAdapter {
        calls: AtomicUsize::new(0),
    };
    let fixture = EvalFixture {
        id: "abl-f1",
        label: "Short essay",
        level: EducationLevel::Grade(10),
        language: "en",
        locale: "en-US",
        culture: "US",
        prompt: "Title: Energy\nWrite a 300 word essay on solar energy.\n1. Benefits.\n2. Limits.",
    };
    let abl_dir = data.root().join("ablation");
    let report = run_eval_ablation(
        &abl_dir,
        &[fixture],
        (&adapter, "writer-m"),
        (&adapter, "judge-m"),
        "polish",
    )
    .expect("ablation ok");
    assert_eq!(report.ablated_stage, "polish");
    assert_eq!(report.full_wins + report.ablated_wins + report.ties, 1);

    let _ = fs::remove_dir_all(data.root());
}
