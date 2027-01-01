//! Waves 87-89 deterministic tests:
//! 1. Wave 87: Plain-text `--attach` & `--reading` files auto-ingest into `sources.jsonl`
//!    as numbered `[S2..Sn]` `ProvidedReading` records without unread-binary gaps or polluting
//!    the assignment prompt's title/tasks.
//! 2. Wave 88: Step-Wise Rubric-as-Reward (`SRaR`) scoreboard (`evaluate_rubric_scoreboard`),
//!    composable `HarnessHook` steering injection, and Best-of-Last-K automatic rollback
//!    restoring an earlier higher-scoring verified draft when a late turn regresses.
//! 3. Wave 89: Smart `--mode auto` routing sending zero-source Grade 2 narratives down the
//!    cohesive single-pass fast path.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::fun::FunTone;
use homeworky::harness::{
    HarnessConfig, HarnessEvent, HarnessHook, evaluate_rubric_scoreboard,
    run_student_agent_harness_with_hook,
};
use homeworky::intake::{IntakeRequest, IntakeSource, is_plain_text_reading_path, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};
use homeworky::sources::read_source_records;

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w87-89-{label}-{}-{}",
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

struct ScriptedAdapter {
    replies: Mutex<Vec<ChatReply>>,
    plain_calls: Mutex<usize>,
}

impl ScriptedAdapter {
    fn new(replies: Vec<ChatReply>) -> Self {
        Self {
            replies: Mutex::new(replies),
            plain_calls: Mutex::new(0),
        }
    }
}

impl RouteAdapter for ScriptedAdapter {
    fn id(&self) -> &'static str {
        "local-scripted"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn probed_context_window(&self, _model: &str) -> Option<u64> {
        Some(8_192)
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        *self.plain_calls.lock().unwrap() += 1;
        Ok(ModelReply {
            text: "# Butterfly Life Cycle\n\nA butterfly starts as a tiny egg on a leaf. Next, a hungry caterpillar hatches and eats leaves to grow big. Then it makes a chrysalis to rest and change. Finally, a bright butterfly comes out and flies away.\n".into(),
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(120),
            completion_tokens: Some(60),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let mut q = self.replies.lock().unwrap();
        if q.is_empty() {
            return Ok(ChatReply {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    id: "fin".into(),
                    name: "finish_draft".into(),
                    arguments: JsonValue::Object(vec![(
                        "summary".into(),
                        JsonValue::string("Done"),
                    )]),
                }],
                host: "127.0.0.1".into(),
                model: req.model.clone(),
                prompt_tokens: Some(300),
                completion_tokens: Some(25),
                finish_reason: Some("tool_calls".into()),
            });
        }
        Ok(q.remove(0))
    }
}

struct TrackingHook {
    events: Vec<HarnessEvent>,
    injected_once: bool,
}

impl HarnessHook for TrackingHook {
    fn on_event(&mut self, event: &HarnessEvent) {
        self.events.push(event.clone());
    }
    fn inject_steering(&mut self, turn: usize, _rubric_score_pct: u8) -> Option<String> {
        if turn == 2 && !self.injected_once {
            self.injected_once = true;
            Some("Keep aluminum and copper numbers exact.".into())
        } else {
            None
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wave87_reading_and_plain_attach_auto_index_as_s2_without_unread_binary_gap() {
    assert!(is_plain_text_reading_path(std::path::Path::new(
        "lab-notes.txt"
    )));
    assert!(is_plain_text_reading_path(std::path::Path::new("data.csv")));
    assert!(!is_plain_text_reading_path(std::path::Path::new(
        "scan.pdf"
    )));
    assert!(!is_plain_text_reading_path(std::path::Path::new(
        "photo.png"
    )));

    let dir = tmp_dir("attach-s2");
    let data = DataDir::new(dir.join("data"));
    let prompt_file = dir.join("prompt.txt");
    let reading_file = dir.join("lab-notes.txt");
    fs::write(
        &prompt_file,
        "Chemistry Density Lab\nCalculate aluminum density from 13.56 g / 5.00 cm^3 and compare with Lab Notes [S2].\n",
    )
    .unwrap();
    fs::write(
        &reading_file,
        "Standard density of pure aluminum at 20 C is 2.70 g/cm^3.\n",
    )
    .unwrap();

    let profile = Profile {
        id: "maya".into(),
        name: "Maya".into(),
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
            job_id: "lab-s2".into(),
            sources: vec![
                IntakeSource::TextFile(prompt_file),
                IntakeSource::ReadingFile(reading_file),
            ],
            explicit_date: Some("December 25, 2026".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();

    // Must NOT emit an unread other_binary gap question for lab-notes.txt!
    assert!(
        !intake
            .requirements
            .open_gaps
            .iter()
            .any(|g| g.question.contains("other_binary") || g.question.contains("lab-notes")),
        "readable ReadingFile should not trigger unread_binary question"
    );

    // Running pipeline indexes [S1] (assignment brief) AND [S2] (lab notes) automatically!
    let adapter = ScriptedAdapter::new(vec![
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "t1".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Density")),
                    (
                        "body".into(),
                        JsonValue::string(
                            "Aluminum density is 13.56 g / 5.00 cm^3 = 2.71 g/cm^3, matching the 2.70 g/cm^3 standard [S2].",
                        ),
                    ),
                ]),
            }],
            host: "127.0.0.1".into(),
            model: "local".into(),
            prompt_tokens: Some(250),
            completion_tokens: Some(45),
            finish_reason: Some("tool_calls".into()),
        },
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "t2".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Verified"),
                )]),
            }],
            host: "127.0.0.1".into(),
            model: "local".into(),
            prompt_tokens: Some(300),
            completion_tokens: Some(20),
            finish_reason: Some("tool_calls".into()),
        },
    ]);

    let _res = run_pipeline_with_policy_and_progress(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "local".into()),
            judge: (&adapter, "local".into()),
            versions: 1,
            max_loops: 0,
            resume: false,
            voice: VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Plain,
            },
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Agent,
            max_turns: Some(4),
            force_full_pipeline: false,
            stage_policy: None,
            version_models: Vec::new(),
            review: false,
        },
        |_| {},
    )
    .unwrap();

    let records = read_source_records(&intake.layout.sources_path()).unwrap();
    assert!(
        records
            .iter()
            .any(|r| r.route == "user-reading" && r.excerpt.contains("2.70")),
        "expected auto-indexed user-reading in sources.jsonl, got: {records:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)]
fn wave88_srar_scoreboard_hook_and_best_of_k_rollback_protect_verified_draft() {
    let dir = tmp_dir("srar-rollback");
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "p1".into(),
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
            job_id: "rollback-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content:
                    "Calculate aluminum density from 13.56 g and 5.00 cm^3 using exact division.\n"
                        .into(),
            }],
            explicit_date: Some("December 25, 2026".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();

    // Turn 1: Writes a clean, verified draft (`13.56 / 5.00 = 2.712`, score = 100%).
    // Turn 2: Accidentally corrupts the calculation (`13.56 / 5.00 = 9.99`, hard math failure!).
    // Turn 3: Turn budget ends (`max_turns = 2`) -> Best-of-Last-K MUST restore Turn 1!
    let adapter = ScriptedAdapter::new(vec![
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "tc1".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Calculations")),
                    (
                        "body".into(),
                        JsonValue::string(
                            "To calculate aluminum density using exact division: 13.56 / 5.00 = 2.712 g/cm^3.",
                        ),
                    ),
                ]),
            }],
            host: "127.0.0.1".into(),
            model: "local".into(),
            prompt_tokens: Some(250),
            completion_tokens: Some(40),
            finish_reason: Some("tool_calls".into()),
        },
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "tc2".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("id".into(), JsonValue::string("P1")),
                    ("op".into(), JsonValue::string("replace")),
                    (
                        "text".into(),
                        JsonValue::string("Aluminum density is 13.56 / 5.00 = 9.99 g/cm^3."),
                    ),
                ]),
            }],
            host: "127.0.0.1".into(),
            model: "local".into(),
            prompt_tokens: Some(320),
            completion_tokens: Some(35),
            finish_reason: Some("tool_calls".into()),
        },
    ]);

    let mut cfg = HarnessConfig::for_model("local");
    cfg.max_turns = Some(2);
    let mut hook = TrackingHook {
        events: Vec::new(),
        injected_once: false,
    };
    let res = run_student_agent_harness_with_hook(
        &intake.layout,
        &intake.requirements,
        &bind,
        &adapter,
        &cfg,
        &mut hook,
    )
    .unwrap();

    assert!(
        res.rolled_back_to_best,
        "Best-of-K must roll back regressed Turn 2 edit"
    );
    assert!(
        res.checks_passed,
        "restored Turn 1 snapshot must pass hard checks"
    );
    assert_eq!(res.rubric_score_pct, 100);
    assert!(
        hook.events
            .iter()
            .any(|e| matches!(e, HarnessEvent::RolledBackToBest { .. })),
        "expected RolledBackToBest event"
    );
    assert!(
        hook.events
            .iter()
            .any(|e| matches!(e, HarnessEvent::SteeringApplied { .. })),
        "expected HarnessHook::inject_steering to emit SteeringApplied"
    );

    let final_draft = fs::read_to_string(&res.draft_path).unwrap();
    assert!(
        final_draft.contains("2.712") && !final_draft.contains("9.99"),
        "final draft must contain restored 2.712 snapshot, got: {final_draft}"
    );

    let sb = evaluate_rubric_scoreboard(&final_draft, &intake.requirements, &[], 0);
    assert_eq!(sb.score_pct, 100);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave89_auto_mode_routes_zero_source_grade2_narrative_to_fast_path() {
    let dir = tmp_dir("auto-grade2");
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "sam".into(),
        name: "Sam".into(),
        level: EducationLevel::Grade(2),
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
            job_id: "g2-butterfly".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a short report about the four stages of a butterfly's life cycle (egg, caterpillar, chrysalis, butterfly). Keep it under 250 words.\n".into(),
            }],
            explicit_date: Some("December 25, 2026".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();

    let adapter = ScriptedAdapter::new(Vec::new());
    let res = run_pipeline_with_policy_and_progress(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&adapter, "local".into()),
            judge: (&adapter, "local".into()),
            versions: 1,
            max_loops: 0,
            resume: false,
            voice: VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Plain,
            },
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Auto,
            max_turns: None,
            force_full_pipeline: false,
            stage_policy: None,
            version_models: Vec::new(),
            review: false,
        },
        |_| {},
    )
    .unwrap();

    // Fast path skips research/outline/refine/loop/polish cleanly!
    assert!(res.resumed_skipped_stages.contains(&"outline"));
    assert!(*adapter.plain_calls.lock().unwrap() <= 3);

    let _ = fs::remove_dir_all(&dir);
}
