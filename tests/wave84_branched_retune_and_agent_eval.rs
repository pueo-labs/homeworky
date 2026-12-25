//! Wave 84 Regression Suite:
//! - Pi-style branched session-tree `retune --mode agent` (`branch = "retune-01"` linked via
//!   `parent_id` to main run) with pre-loaded `[P1]..[Pn]` paragraphs and surgical `edit_paragraph`.
//! - `run_eval_suite_with_mode` executing `ExecutionMode::Agent` head-to-head against the
//!   single-call baseline under position-debiased AB/BA judging.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress, run_retune_with_mode,
};
use homeworky::eval::{EvalFixture, run_eval_suite_with_mode};
use homeworky::harness::read_harness_session;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};

fn tmp_dir(label: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w84-{label}-{}-{}",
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

struct BranchedRetuneAdapter {
    chat_step: AtomicUsize,
}

impl RouteAdapter for BranchedRetuneAdapter {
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
        let text = if req.system.contains("blind") || req.user.contains("Draft A") {
            "CHOICE: B\nRATIONALE: Draft B is structured and verified.".into()
        } else if req.system.contains("QA reviewer") {
            "QA verified cleanly.".into()
        } else {
            "Baseline single-call answer.".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(20),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let step = self.chat_step.fetch_add(1, Ordering::SeqCst);
        let is_retune = req
            .messages
            .iter()
            .any(|m| m.content.contains("Apply this student retune feedback"));
        let tool_calls = if is_retune {
            // Confirm existing numbered paragraphs were pre-loaded into the retune prompt!
            assert!(
                req.messages.iter().any(|m| m.content.contains("[P1]")),
                "retune prompt must pre-load numbered [P1]..[Pn] paragraphs"
            );
            if step.is_multiple_of(2) {
                vec![ToolCall {
                    id: format!("r{step}"),
                    name: "edit_paragraph".into(),
                    arguments: JsonValue::Object(vec![
                        ("id".into(), JsonValue::string("P1")),
                        ("op".into(), JsonValue::string("replace")),
                        (
                            "text".into(),
                            JsonValue::string(
                                "Retuned paragraph with crisp concrete example: water boils at 100 C.",
                            ),
                        ),
                    ]),
                }]
            } else {
                vec![ToolCall {
                    id: format!("r{step}"),
                    name: "finish_draft".into(),
                    arguments: JsonValue::Object(vec![(
                        "summary".into(),
                        JsonValue::string("Applied surgical retune edit to P1."),
                    )]),
                }]
            }
        } else if step.is_multiple_of(2) {
            vec![ToolCall {
                id: format!("m{step}"),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Explanation")),
                    (
                        "body".into(),
                        JsonValue::string("Initial draft explaining thermal energy transfer."),
                    ),
                ]),
            }]
        } else {
            vec![ToolCall {
                id: format!("m{step}"),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Initial draft completed."),
                )]),
            }]
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(60),
            completion_tokens: Some(25),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn branched_agent_retune_creates_retune_01_branch_and_applies_surgical_edit() {
    let dir = tmp_dir("branched-retune");
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "u1".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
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
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "thermal-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Explain thermal energy transfer.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();

    let adapter = BranchedRetuneAdapter {
        chat_step: AtomicUsize::new(0),
    };
    let opts = PipelineRunOptions {
        writer: (&adapter, "mock-agent".into()),
        judge: (&adapter, "mock-agent".into()),
        versions: 1,
        max_loops: 1,
        voice: VoiceOptions::default(),
        resume: false,
    };
    let policy = PipelinePolicyConfig {
        mode: ExecutionMode::Agent,
        max_turns: Some(4),
        ..PipelinePolicyConfig::default()
    };
    let first =
        run_pipeline_with_policy_and_progress(&data, &intake.layout, &opts, &policy, |_| {})
            .expect("initial agent run");
    assert!(
        fs::read_to_string(&first.delivery.deliverable_path)
            .unwrap()
            .contains("Initial draft explaining thermal energy transfer.")
    );

    // Retune in Agent mode -> must branch harness-session.jsonl onto "retune-01"!
    let retuned = run_retune_with_mode(
        &intake.layout,
        "add a concrete water boiling example to the intro",
        Some((&adapter, "mock-agent")),
        Some((&adapter, "mock-agent")),
        &VoiceOptions::default(),
        ExecutionMode::Agent,
        Some(4),
    )
    .expect("branched agent retune");
    assert!(retuned.rerun_stages.contains(&"harness"));
    let updated = fs::read_to_string(&first.delivery.deliverable_path).unwrap();
    assert!(updated.contains("water boils at 100 C"));

    let session = read_harness_session(&intake.layout);
    let main_entries: Vec<_> = session.iter().filter(|e| e.branch == "main").collect();
    let retune_entries: Vec<_> = session.iter().filter(|e| e.branch == "retune-01").collect();
    assert!(main_entries.len() >= 2);
    assert!(retune_entries.len() >= 2);
    // Root of retune-01 branch links back via parent_id to the last entry of main!
    assert_eq!(
        retune_entries[0].parent_id.as_deref(),
        main_entries.last().map(|e| e.id.as_str())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn eval_suite_supports_agent_mode_against_single_call_baseline() {
    let dir = tmp_dir("agent-eval");
    let adapter = BranchedRetuneAdapter {
        chat_step: AtomicUsize::new(0),
    };
    let fixtures = vec![EvalFixture {
        id: "eval-agent-mini",
        label: "Mini Agent Eval Fixture",
        level: EducationLevel::Grade(10),
        language: "en",
        locale: "en-US",
        culture: "US",
        prompt: "Explain thermal energy transfer in one concise paragraph.",
    }];
    let report = run_eval_suite_with_mode(
        &dir,
        &fixtures,
        (&adapter, "mock-agent"),
        (&adapter, "mock-judge"),
        ExecutionMode::Agent,
        Some(4),
    )
    .expect("agent eval run");
    assert_eq!(report.results.len(), 1);
    assert!(report.results[0].pipeline_words > 0);
    let _ = fs::remove_dir_all(&dir);
}
