//! Wave 77 regression tests for the native zero-dependency Rust Pi-style A+ student agent harness.
#![allow(clippy::too_many_lines)]

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::harness::{
    HarnessConfig, read_harness_session, run_student_agent_harness, student_tool_definitions,
};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};
use homeworky::schema::Requirements;
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

struct ScriptedStudentAgent {
    turn: AtomicUsize,
    window: u64,
}

impl RouteAdapter for ScriptedStudentAgent {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn probed_context_window(&self, _model: &str) -> Option<u64> {
        Some(self.window)
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "QA verified the density lab calculations and citations cleanly.".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(150),
            completion_tokens: Some(30),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let step = self.turn.fetch_add(1, Ordering::AcqRel);
        let tool_calls = match step {
            0 => vec![ToolCall {
                id: "c1".into(),
                name: "read_source".into(),
                arguments: JsonValue::Object(vec![(
                    "query".into(),
                    JsonValue::string("aluminum density 2.70"),
                )]),
            }],
            1 => vec![ToolCall {
                id: "c2".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Density Analysis")),
                    (
                        "body".into(),
                        JsonValue::string(
                            "In today's fast-paced world, aluminum has a measured density of 9.99 g/cm^3 [S1].",
                        ),
                    ),
                ]),
            }],
            // Attempt premature finish with unsupported number 9.99 -> deterministic gate MUST block!
            2 => vec![ToolCall {
                id: "c3".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Initial attempt"),
                )]),
            }],
            // Run math check + repair paragraph P1 using edit_paragraph!
            3 => vec![
                ToolCall {
                    id: "c4".into(),
                    name: "run_checks".into(),
                    arguments: JsonValue::Object(vec![(
                        "expression".into(),
                        JsonValue::string("27 / 10"),
                    )]),
                },
                ToolCall {
                    id: "c5".into(),
                    name: "edit_paragraph".into(),
                    arguments: JsonValue::Object(vec![
                        ("id".into(), JsonValue::string("P1")),
                        ("op".into(), JsonValue::string("replace")),
                        (
                            "text".into(),
                            JsonValue::string(
                                "Aluminum has a reference density of 2.70 g/cm^3 at 20 C and an atomic mass of 26.98 u [S1].",
                            ),
                        ),
                    ]),
                },
            ],
            _ => vec![ToolCall {
                id: "c6".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Verified aluminum density 2.70 g/cm^3 grounded in [S1]."),
                )]),
            }],
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(300),
            completion_tokens: Some(70),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

struct RefusingAgent;

impl RouteAdapter for RefusingAgent {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Err(RouteError::Refusal {
            host: "127.0.0.1:11434".into(),
            model: "refuser".into(),
            reason: "policy refusal".into(),
        })
    }
    fn call_chat(&self, _req: &ChatRequest) -> Result<ChatReply, RouteError> {
        Err(RouteError::Refusal {
            host: "127.0.0.1:11434".into(),
            model: "refuser".into(),
            reason: "policy refusal".into(),
        })
    }
}

fn temp_data_dir(tag: &str) -> DataDir {
    let root = std::env::temp_dir().join(format!(
        "homeworky-wave77-{tag}-{}-{}",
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
        name: "Alex Rivera".into(),
        level: EducationLevel::parse(level).expect("level"),
        language: "English".into(),
        location: Some("Houston, TX, USA".into()),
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
fn pi_agent_harness_self_corrects_via_external_checks_and_delivers_with_session_tree() {
    assert_eq!(student_tool_definitions().len(), 6);

    let data = temp_data_dir("agent-loop");
    let profile = seed_profile(&data, "u1", "10th grade honors");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "density-agent".into(),
            sources: vec![IntakeSource::PastedText {
                label: "lab.md".into(),
                content: "Write a Density Analysis lab report using your lab manual.\n1. Report aluminum density with units and cite [S1]."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");

    fs::create_dir_all(intake.layout.research_dir()).expect("research dir");
    fs::write(
        intake.layout.work_dir().join("research/s1.md"),
        "# Lab Manual\n\nAluminum has a reference density of 2.70 g/cm^3 at 20 C and an atomic mass of 26.98 u.\n",
    )
    .expect("write s1");
    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Chemistry Lab Manual".into(),
            url_or_citation: "lab-manual.md".into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "provided".into(),
            excerpt: "Aluminum reference density 2.70 g/cm^3.".into(),
            stored_path: "research/s1.md".into(),
        },
    )
    .expect("append source");

    let agent = ScriptedStudentAgent {
        turn: AtomicUsize::new(0),
        window: 4096,
    };
    let mut progress_steps = Vec::new();
    let res = run_pipeline_with_policy_and_progress(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&agent, "everyday:latest".into()),
            judge: (&agent, "gemma4:e4b".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Agent,
            force_full_pipeline: false,
            stage_policy: None,
            version_models: Vec::new(),
            max_turns: Some(8),
            review: false,
        },
        |p| progress_steps.push(p.detail),
    )
    .expect("agent pipeline ok");

    // 1. Delivered draft contains the repaired grounded figure 2.70 g/cm^3, NOT the hallucinated 9.99!
    let deliverable = fs::read_to_string(&res.delivery.deliverable_path).expect("deliverable");
    assert!(deliverable.contains("2.70 g/cm^3"));
    assert!(!deliverable.contains("9.99"));
    assert!(!deliverable.contains("In today's fast-paced world"));

    // 2. Claim Check Sheet in handoff.md shows the matched passage from [S1]!
    let handoff = fs::read_to_string(&res.delivery.handoff_path).expect("handoff");
    assert!(handoff.contains("## Claims to check"));
    assert!(handoff.contains("Chemistry Lab Manual"));

    // 3. Parent-linked JSONL session tree recorded init -> tool calls -> blocked finish -> repair -> finish!
    let entries = read_harness_session(&intake.layout);
    assert!(
        entries.len() >= 10,
        "expected rich session trace, got {}",
        entries.len()
    );
    assert_eq!(entries[0].kind, "init");
    assert!(entries[0].parent_id.is_none());
    for win in entries.windows(2) {
        assert_eq!(
            win[1].parent_id.as_deref(),
            Some(win[0].id.as_str()),
            "session tree must be parent-linked"
        );
    }
    assert!(
        entries
            .iter()
            .any(|e| e.kind == "tool_result" && e.summary.contains("FINISH BLOCKED")),
        "deterministic gate must have blocked the initial unsupported 9.99 draft"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.kind == "tool_result" && e.summary.contains("2.7")),
        "math check 27/10 = 2.7 must appear in tool results"
    );
    assert!(
        intake
            .layout
            .draft_dir()
            .join("edits-harness.json")
            .is_file()
    );
    assert!(progress_steps.iter().any(|s| s.contains("A+ harness")));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn pi_agent_harness_halts_cleanly_on_terminal_refusal_and_compacts_small_context() {
    let data = temp_data_dir("agent-refusal");
    let profile = seed_profile(&data, "u1", "10th grade");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "refusal-agent".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Summarize chapter 1.".into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");
    fs::write(intake.layout.sources_path(), "").expect("sources");

    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let cfg = HarnessConfig::for_model("refuser");
    let err = run_student_agent_harness(&intake.layout, &reqs, &bind, &RefusingAgent, &cfg, |_| {})
        .expect_err("refusal must halt");
    assert!(matches!(
        err,
        homeworky::drafting::DraftError::Refusal { .. }
    ));

    // Also test context compaction on a tiny 500-token window!
    let data2 = temp_data_dir("agent-compact");
    let profile2 = seed_profile(&data2, "u1", "10th grade");
    let intake2 = run_intake(
        &data2,
        &profile2,
        &IntakeRequest {
            job_id: "compact-agent".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Write a short summary.".into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake2");
    fs::create_dir_all(intake2.layout.research_dir()).expect("dir");
    let big_src = "Aluminum density is 2.70 g/cm^3 at 20 C with atomic mass 26.98 u. ".repeat(40);
    fs::write(intake2.layout.work_dir().join("research/s1.md"), &big_src).expect("write s1");
    append_source_record(
        &intake2.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Long Manual".into(),
            url_or_citation: "manual.md".into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "provided".into(),
            excerpt: "Aluminum density 2.70 g/cm^3.".into(),
            stored_path: "research/s1.md".into(),
        },
    )
    .expect("src");

    let tiny_win_agent = ScriptedStudentAgent {
        turn: AtomicUsize::new(0),
        window: 500,
    };
    let reqs2 = Requirements::read_from_file(&intake2.layout.requirements_path()).expect("reqs2");
    let bind2 = ProfileBind::read_from_job(&intake2.layout).expect("bind2");
    let hres = run_student_agent_harness(
        &intake2.layout,
        &reqs2,
        &bind2,
        &tiny_win_agent,
        &HarnessConfig::for_model("tiny"),
        |_| {},
    )
    .expect("compact run ok");
    assert!(
        hres.compactions >= 1,
        "expected context compaction to trigger on tiny 500-token window"
    );
    assert!(hres.checks_passed);

    let _ = fs::remove_dir_all(data.root());
    let _ = fs::remove_dir_all(data2.root());
}
