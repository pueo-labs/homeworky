//! Wave 80 Security Hardening Regression Suite:
//! - Pi-style agent harness secret redaction in `harness-session.jsonl`, per-turn tool call
//!   cap (`MAX_TOOL_CALLS_PER_TURN`), branch sanitization, heading control-character rejection,
//!   and symlink rejection on workspace files.
//! - Local adapter `num_ctx` clamping, invalid model ID rejection, and loopback-only SSRF defense.
//! - Claim Check Sheet HTML/Markdown table cell escaping against hostile source text.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver_with_gaps};
use homeworky::harness::{
    HarnessConfig, MAX_TOOL_CALLS_PER_TURN, read_harness_session, run_student_agent_harness,
    scrub_session_secrets,
};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, LocalAdapterOptions, LocalOpenAiAdapter, ModelReply,
    ModelRequest, RouteAdapter, RouteError, RouteKind, ToolCall,
};
use homeworky::schema::Requirements;
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

fn tmp_dir(label: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w80-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn seed_profile(data: &DataDir) -> Profile {
    let p = Profile {
        id: "sec".into(),
        name: "Student".into(),
        level: EducationLevel::parse("10th grade").expect("level"),
        language: "English".into(),
        location: None,
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: None,
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    };
    ProfileStore::new(data).save(&p).unwrap();
    p
}

struct AdversarialFloodAdapter {
    turn: AtomicUsize,
}

impl RouteAdapter for AdversarialFloodAdapter {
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
        Ok(ModelReply {
            text: "## Clean Section\n\nSafe body.".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(20),
            completion_tokens: Some(10),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let t = self.turn.fetch_add(1, Ordering::SeqCst);
        if t == 0 {
            // Flood 12 tool calls in one turn + inject a fake secret & control-char heading.
            let mut calls = Vec::new();
            calls.push(ToolCall {
                id: "c0".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Bad\x07Heading")),
                    (
                        "body".into(),
                        JsonValue::string("Leaked sk-secret1234567890 and Bearer tok_xyz"),
                    ),
                ]),
            });
            for i in 1..12 {
                calls.push(ToolCall {
                    id: format!("c{i}"),
                    name: "write_section".into(),
                    arguments: JsonValue::Object(vec![
                        ("heading".into(), JsonValue::string(format!("Section {i}"))),
                        (
                            "body".into(),
                            JsonValue::string(format!("Content {i} with AIzaSyFakeKey999.")),
                        ),
                    ]),
                });
            }
            Ok(ChatReply {
                content: String::new(),
                tool_calls: calls,
                host: "127.0.0.1:11434".into(),
                model: req.model.clone(),
                prompt_tokens: Some(50),
                completion_tokens: Some(40),
                finish_reason: Some("stop".into()),
            })
        } else {
            Ok(ChatReply {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    id: "fin".into(),
                    name: "finish_draft".into(),
                    arguments: JsonValue::Object(vec![(
                        "summary".into(),
                        JsonValue::string("Done with ghp_leakedToken123"),
                    )]),
                }],
                host: "127.0.0.1:11434".into(),
                model: req.model.clone(),
                prompt_tokens: Some(50),
                completion_tokens: Some(10),
                finish_reason: Some("stop".into()),
            })
        }
    }
}

#[test]
fn harness_caps_tool_flood_sanitizes_branch_and_scrubs_secrets() {
    let scrubbed = scrub_session_secrets(
        "key=sk-abc123 Bearer mytok99 AIzaSy12345 ghp_secret999 or-v1-xyz safe_text",
    );
    assert!(!scrubbed.contains("sk-abc123"));
    assert!(!scrubbed.contains("mytok99"));
    assert!(!scrubbed.contains("AIzaSy12345"));
    assert!(!scrubbed.contains("ghp_secret999"));
    assert!(!scrubbed.contains("or-v1-xyz"));
    assert!(scrubbed.contains("safe_text"));

    let dir = tmp_dir("flood-secrets");
    let data = DataDir::new(dir.join("data"));
    let profile = seed_profile(&data);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "sec-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Summarize safety rules.".into(),
            }],
            explicit_date: Some("2026-10-01".into()),
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();
    let adapter = AdversarialFloodAdapter {
        turn: AtomicUsize::new(0),
    };
    let mut cfg = HarnessConfig::for_model("mock-model");
    cfg.branch = "../../evil\nbranch".into();
    cfg.max_turns = Some(3);

    let outcome = run_student_agent_harness(&intake.layout, &reqs, &bind, &adapter, &cfg, |_| {})
        .expect("harness handles adversarial tool flood safely");
    assert!(outcome.tool_calls_executed <= MAX_TOOL_CALLS_PER_TURN + 1);

    let session_raw = fs::read_to_string(&outcome.session_path).unwrap();
    assert!(!session_raw.contains("sk-secret1234567890"));
    assert!(!session_raw.contains("tok_xyz"));
    assert!(!session_raw.contains("AIzaSyFakeKey999"));
    assert!(!session_raw.contains("ghp_leakedToken123"));
    assert!(session_raw.contains("[REDACTED]"));

    let entries = read_harness_session(&intake.layout);
    assert!(entries.iter().all(|e| !e.branch.contains("..")));
    assert!(entries.iter().any(|e| e.kind == "tool_limit"));

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn harness_rejects_symlink_session_or_draft_dir() {
    use std::os::unix::fs::symlink;

    let dir = tmp_dir("symlink");
    let data = DataDir::new(dir.join("data"));
    let profile = seed_profile(&data);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "sym-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Write a short summary.".into(),
            }],
            explicit_date: Some("2026-10-01".into()),
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();
    let outside = dir.join("outside.txt");
    fs::write(&outside, "secret").unwrap();
    symlink(
        &outside,
        intake.layout.work_dir().join("harness-session.jsonl"),
    )
    .unwrap();

    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();
    let adapter = AdversarialFloodAdapter {
        turn: AtomicUsize::new(0),
    };
    let cfg = HarnessConfig::for_model("mock-model");
    let err = run_student_agent_harness(&intake.layout, &reqs, &bind, &adapter, &cfg, |_| {});
    assert!(
        err.is_err(),
        "symlink harness-session.jsonl must be rejected"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn local_adapter_clamps_num_ctx_rejects_control_model_and_blocks_ssrf() {
    assert!(
        LocalOpenAiAdapter::from_url(
            "http://169.254.169.254/latest/meta-data",
            Duration::from_secs(1)
        )
        .is_err(),
        "cloud metadata IP must be blocked"
    );
    let adapter = LocalOpenAiAdapter::from_url("http://127.0.0.1:11434", Duration::from_secs(1))
        .unwrap()
        .with_options(LocalAdapterOptions {
            num_ctx: Some(u64::MAX),
            think: Some(false),
        });
    assert_eq!(adapter.options().num_ctx, Some(1_048_576));

    let bad_call = adapter.call(&ModelRequest {
        system: "sys".into(),
        user: "hi".into(),
        model: "qwen\r\nX-Injected: 1".into(),
        temperature: 0.1,
        max_tokens: Some(32),
        json_schema: None,
    });
    assert!(matches!(bad_call, Err(RouteError::Protocol(_))));
}

#[test]
fn claim_check_sheet_escapes_html_pipes_and_backticks_in_handoff() {
    let dir = tmp_dir("xss-sheet");
    let data = DataDir::new(dir.join("data"));
    let profile = seed_profile(&data);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "xss-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Report the 2026 temperature reading.".into(),
            }],
            explicit_date: Some("2026-10-01".into()),
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();
    let layout = intake.layout;
    fs::create_dir_all(layout.research_dir()).unwrap();
    fs::write(
        layout.research_dir().join("evil.md"),
        "Reading in 2026 was 15 C | <script>alert(1)</script> `code`.\n",
    )
    .unwrap();
    append_source_record(
        &layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Evil | <img src=x>".into(),
            url_or_citation: "evil".into(),
            retrieved_at_epoch_secs: 1,
            route: "reading".into(),
            excerpt: "Reading in 2026".into(),
            stored_path: "research/evil.md".into(),
        },
    )
    .unwrap();
    fs::create_dir_all(layout.draft_dir()).unwrap();
    fs::write(
        layout.draft_dir().join("full-draft.md"),
        "# Report\n\n## Findings\n\nThe reading in 2026 was 15 C | <script>alert(1)</script> [S1].\n",
    )
    .unwrap();
    let reqs = Requirements::read_from_file(&layout.requirements_path()).unwrap();
    let bind = ProfileBind::read_from_job(&layout).unwrap();
    let delivery = run_voice_and_deliver_with_gaps(
        &layout,
        &reqs,
        &bind,
        None,
        0,
        &[],
        &VoiceOptions::default(),
    )
    .unwrap();
    let handoff = fs::read_to_string(&delivery.handoff_path).unwrap();
    assert!(handoff.contains("## Claims to check"));
    assert!(!handoff.contains("<script>"));
    assert!(!handoff.contains("<img src=x>"));
    assert!(handoff.contains("&lt;script&gt;"));
    let _ = fs::remove_dir_all(&dir);
}
