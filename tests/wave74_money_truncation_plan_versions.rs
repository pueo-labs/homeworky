//! Wave 74 regression tests covering Issues #39, #41, and #42.
#![allow(clippy::too_many_lines)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use homeworky::cli;
use homeworky::deliver::{PipelineRunOptions, VoiceOptions, run_full_pipeline};
use homeworky::drafting::{WriterRoute, run_build_stage, run_outline_stage};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::planner::{
    PlanInput, PlanOverrides, QuotaView, compute_plan_with_overrides, is_likely_embedding_model,
    pick_writer_and_judge_models,
};
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{is_truncated_reply, run_refine_stage, should_accept_whole_draft_revision};
use homeworky::retention::Config;
use homeworky::routes::{
    BillingPool, LocalOpenAiAdapter, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::Requirements;

struct TruncatingAdapter {
    seen_max_tokens: Mutex<Vec<Option<u64>>>,
}

impl RouteAdapter for TruncatingAdapter {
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
        self.seen_max_tokens.lock().unwrap().push(req.max_tokens);
        Ok(ModelReply {
            text: "# Literature Review\n\n## Synthesis\n\nTruncated mid-sentence...".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(4000),
            completion_tokens: Some(2400),
            finish_reason: Some("length".into()),
        })
    }
}

#[derive(Clone)]
struct RecordedCall {
    model: String,
    system: String,
    temperature: f64,
}

struct RecordingAdapter {
    calls: Mutex<Vec<RecordedCall>>,
}

impl RouteAdapter for RecordingAdapter {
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
        self.calls.lock().unwrap().push(RecordedCall {
            model: req.model.clone(),
            system: req.system.clone(),
            temperature: req.temperature,
        });
        let text = if req
            .system
            .contains("Compare two anonymous draft candidates")
        {
            "A".into()
        } else if req.system.contains("outline") || req.user.contains("Create a concise") {
            "## Background [T1]\n- Context.\n## Options [T2]\n- Tradeoffs.\n## Recommendation [T3]\n- Pick."
                .into()
        } else {
            format!(
                "Drafted body for {} at temp {:.2} with clear policy reasoning.",
                req.model, req.temperature
            )
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(80),
            completion_tokens: Some(30),
            finish_reason: Some("stop".into()),
        })
    }
}

fn temp_data_dir(tag: &str) -> DataDir {
    let root = std::env::temp_dir().join(format!(
        "homeworky-wave74-{tag}-{}-{}",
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
        name: "Taylor Chen".into(),
        level: EducationLevel::parse(level).expect("level"),
        language: "English".into(),
        location: Some("Boston, MA, USA".into()),
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: Some("APA".into()),
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    };
    ProfileStore::new(data).save(&p).expect("save profile");
    p
}

#[test]
fn issue39_truncated_refine_keeps_intact_long_draft_and_logs_warning() {
    let data = temp_data_dir("issue39");
    let profile = seed_profile(&data, "phd", "PhD");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "long-review".into(),
            sources: vec![IntakeSource::PastedText {
                label: "Literature Review".into(),
                content: "Write a 3000 to 4000 word literature review on nanomaterials.\n1. Synthesis.\n2. Critique."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");

    let long_sec = "Empirical nanomaterial synthesis studies report reproducible dispersion across aqueous media. ".repeat(150);
    let long_draft =
        format!("# Literature Review\n\n## Synthesis\n\n{long_sec}\n\n## Critique\n\n{long_sec}\n");
    fs::write(intake.layout.draft_dir().join("full-draft.md"), &long_draft).expect("seed draft");
    fs::write(intake.layout.sources_path(), "").expect("empty sources");

    let adapter = TruncatingAdapter {
        seen_max_tokens: Mutex::new(Vec::new()),
    };
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    run_refine_stage(&intake.layout, &reqs, &bind, &adapter, "writer").expect("refine");

    let seen = adapter.seen_max_tokens.lock().unwrap().clone();
    assert!(
        seen.iter().flatten().any(|&m| m > 2400),
        "expected whole-draft fallback max_tokens > 2400 for long draft, got {seen:?}"
    );

    let kept = fs::read_to_string(intake.layout.draft_dir().join("full-draft.md")).expect("draft");
    assert_eq!(kept, long_draft);

    let warnings = homeworky::qa::read_stage_warnings(&intake.layout);
    assert!(
        warnings
            .iter()
            .any(|(s, msg)| s == "refine" && msg.contains("finish_reason=length")),
        "expected refine truncation warning, got {warnings:?}"
    );

    assert!(is_truncated_reply(&ModelReply {
        text: "cut".into(),
        host: "h".into(),
        model: "m".into(),
        prompt_tokens: None,
        completion_tokens: None,
        finish_reason: Some("length".into()),
    }));
    let drop_err = should_accept_whole_draft_revision(
        &long_draft,
        "# Literature Review\n\n## Synthesis\n\nOnly one heading left.\n",
        &reqs,
    )
    .expect_err("dropped heading must be rejected");
    assert!(drop_err.contains("heading"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue41_plan_uses_local_url_overrides_models_and_skips_embedding_models() {
    assert!(is_likely_embedding_model("nomic-embed-text:latest"));
    assert!(is_likely_embedding_model("bge-large-en-v1.5"));
    assert!(!is_likely_embedding_model("qwen3.5:9b"));
    let qv = QuotaView::from_detected(
        &homeworky::routes::DetectedRoute {
            id: "local-openai".into(),
            kind: RouteKind::LocalOpenAi,
            billing: BillingPool::Local,
            status: homeworky::routes::RouteStatus::Ready,
            enabled: true,
            detail: "http://127.0.0.1:11434".into(),
            models: vec![
                "a-embed-model".into(),
                "gemma4:e4b".into(),
                "qwen3.5:9b".into(),
            ],
            telemetry_note: "local".into(),
            policy_notice: None,
        },
        1_000,
    );
    let (w, j) = pick_writer_and_judge_models(&qv);
    assert_eq!(w.as_deref(), Some("gemma4:e4b"));
    assert_eq!(j.as_deref(), Some("qwen3.5:9b"));

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mock_url = format!("http://{addr}");
    let probed_models = Arc::new(Mutex::new(false));
    let probed_flag = Arc::clone(&probed_models);
    let server = thread::spawn(move || {
        for stream in listener.incoming().take(32) {
            let Ok(mut s) = stream else { break };
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = vec![0u8; 65536];
            let Ok(n) = s.read(&mut buf) else { continue };
            let req_str = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req_str.starts_with("GET /v1/models") {
                *probed_flag.lock().unwrap() = true;
                (
                    "200 OK",
                    r#"{"data":[{"id":"a-embed"},{"id":"judge-b"},{"id":"writer-a"}]}"#.to_owned(),
                )
            } else {
                (
                    "200 OK",
                    r###"{"model":"writer-a","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"## Analysis\n\nClear grounded response addressing the prompt thoroughly."}}],"usage":{"prompt_tokens":100,"completion_tokens":40}}"###.to_owned(),
                )
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    let data = temp_data_dir("issue41");
    let profile = seed_profile(&data, "u1", "10th grade");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "plan-check".into(),
            sources: vec![IntakeSource::PastedText {
                label: "Essay".into(),
                content: "Write a 300-word essay.\n1. Introduction.\n2. Analysis.\n3. Conclusion."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");

    let adapter = LocalOpenAiAdapter::from_url(&mock_url, Duration::from_secs(5)).expect("adapter");
    let _res = run_full_pipeline(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "writer-a".into()),
            judge: (&adapter, "judge-b".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
    )
    .expect("pipeline");

    assert!(
        *probed_models.lock().unwrap(),
        "expected plan generation to probe the --local-url mock server"
    );
    let plan_raw = fs::read_to_string(intake.layout.plan_path()).expect("plan.json");
    let plan_json = json::parse(&plan_raw).expect("parse plan");
    let budgets = plan_json
        .get("stage_budgets")
        .and_then(json::JsonValue::as_array)
        .expect("stage_budgets");
    let build = budgets
        .iter()
        .find(|b| b.get_str("stage") == Some("build"))
        .expect("build stage");
    let qa = budgets
        .iter()
        .find(|b| b.get_str("stage") == Some("qa"))
        .expect("qa stage");
    assert_eq!(build.get_str("model"), Some("writer-a"));
    assert_eq!(qa.get_str("judge_model"), Some("judge-b"));

    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut stdin = std::io::Cursor::new(Vec::<u8>::new());
    let code = cli::run(
        &[
            "--data-dir".into(),
            data.root().display().to_string(),
            "plan".into(),
            "--job".into(),
            "plan-check".into(),
            "--local-url".into(),
            mock_url.clone(),
            "--model".into(),
            "custom-writer".into(),
            "--judge-model".into(),
            "custom-judge".into(),
            "--versions".into(),
            "2".into(),
            "--max-loops".into(),
            "2".into(),
            "--json".into(),
        ],
        &mut stdin,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let cli_plan = json::parse(&String::from_utf8_lossy(&out)).expect("cli plan json");
    let cli_budgets = cli_plan
        .get("stage_budgets")
        .and_then(json::JsonValue::as_array)
        .expect("cli budgets");
    let cli_build = cli_budgets
        .iter()
        .find(|b| b.get_str("stage") == Some("build"))
        .expect("cli build");
    assert_eq!(cli_build.get_str("model"), Some("custom-writer"));
    assert_eq!(cli_build.get_str("judge_model"), Some("custom-judge"));
    assert_eq!(cli_build.get_u64("versions"), Some(2));
    let cli_loop = cli_budgets
        .iter()
        .find(|b| b.get_str("stage") == Some("loop"))
        .expect("cli loop");
    assert_eq!(cli_loop.get_u64("max_loops"), Some(2));

    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let inv = homeworky::routes::RouteInventory {
        routes: vec![homeworky::routes::DetectedRoute {
            id: "local-openai".into(),
            kind: RouteKind::LocalOpenAi,
            billing: BillingPool::Local,
            status: homeworky::routes::RouteStatus::Ready,
            enabled: true,
            detail: mock_url,
            models: vec!["embed-a".into(), "chat-z".into()],
            telemetry_note: "local".into(),
            policy_notice: None,
        }],
        retonr_path: None,
    };
    let plan = compute_plan_with_overrides(
        &PlanInput::from_job(&reqs, &inv, Config::default(), Vec::new(), 1_000),
        &PlanOverrides {
            writer_model: Some("explicit-w".into()),
            judge_model: Some("explicit-j".into()),
            versions: Some(2),
            max_loops: Some(3),
            served_context_window: Some(16_384),
        },
    );
    assert_eq!(
        plan.stage_budgets
            .iter()
            .find(|s| s.stage == homeworky::Stage::Build)
            .and_then(|s| s.model.as_deref()),
        Some("explicit-w")
    );

    drop(server);
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue42_versions_differ_in_prompt_and_batch_writers_before_judges() {
    let data = temp_data_dir("issue42");
    let profile = seed_profile(&data, "u1", "Undergraduate");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "versions-batch".into(),
            sources: vec![IntakeSource::PastedText {
                label: "Policy Brief".into(),
                content: "Write a 400-word policy brief.\n1. Background.\n2. Options.\n3. Recommendation."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");
    fs::write(intake.layout.sources_path(), "").expect("sources");

    let adapter = RecordingAdapter {
        calls: Mutex::new(Vec::new()),
    };
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    run_outline_stage(&intake.layout, &reqs, &bind, &adapter, "writer-m", &[]).expect("outline");
    adapter.calls.lock().unwrap().clear();

    let writers = vec![
        WriterRoute {
            version_label: "v1".into(),
            adapter: &adapter,
            model: "writer-m".into(),
        },
        WriterRoute {
            version_label: "v2".into(),
            adapter: &adapter,
            model: "writer-m".into(),
        },
    ];
    run_build_stage(
        &intake.layout,
        &reqs,
        &bind,
        &writers,
        Some((&adapter, "judge-m")),
    )
    .expect("build");

    let calls = adapter.calls.lock().unwrap().clone();
    let first_judge = calls
        .iter()
        .position(|c| c.model == "judge-m")
        .expect("judge calls present");
    let last_writer = calls
        .iter()
        .rposition(|c| c.model == "writer-m")
        .expect("writer calls present");
    assert!(
        last_writer < first_judge,
        "expected all writer calls before first judge call, got last_writer={last_writer}, first_judge={first_judge}"
    );

    assert_ne!(
        calls[0].system, calls[1].system,
        "v1 and v2 system prompts must not be byte-identical"
    );
    assert!(
        (calls[0].temperature - calls[1].temperature).abs() > 0.05,
        "v1 and v2 temperatures should differ"
    );

    let prov = fs::read_to_string(intake.layout.versions_dir().join("provenance.json"))
        .expect("provenance");
    assert!(prov.contains("\"versions_shared_route\": true"));

    let _ = fs::remove_dir_all(data.root());
}
