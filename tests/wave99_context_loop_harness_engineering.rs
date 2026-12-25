//! Wave 99 deterministic tests for Prompt, Context, Loop, and Harness Engineering 2.0:
//! 1. Programmatic tool-argument self-healing (`heal_tool_arguments`, `self_healed_calls`).
//! 2. Sliding-window doom-loop detection (`tool_cycle` A-B-A-B and `state_oscillation` A->B->A).
//! 3. Context engineering ladder (Tier-1 disk offloading to `notes/tool-outputs/` and Tier-2
//!    rolling-window observation masking at 65% served window).
//! 4. Anti-reward-hacking `SRaR` detail-density check (`word_count_min` floor).

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::harness::{
    HarnessConfig, HarnessEvent, evaluate_rubric_scoreboard, heal_tool_arguments,
    run_student_agent_harness_with_events,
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

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w99-{label}-{}-{}",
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

fn sample_profile() -> Profile {
    Profile {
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
    }
}

#[test]
fn wave99_heal_tool_arguments_and_anti_evasion_srar() {
    let raw_write = JsonValue::Object(vec![
        ("title".into(), JsonValue::string("Analysis")),
        ("content".into(), JsonValue::string("Solid body text.")),
    ]);
    let (healed_write, changed) = heal_tool_arguments("write_section", &raw_write);
    assert!(changed);
    assert_eq!(healed_write.get_str("heading"), Some("Analysis"));
    assert_eq!(healed_write.get_str("body"), Some("Solid body text."));

    let raw_edit = JsonValue::Object(vec![
        ("paragraph_id".into(), JsonValue::string("P2")),
        ("action".into(), JsonValue::string("replace")),
        ("new_text".into(), JsonValue::string("Fixed paragraph.")),
    ]);
    let (healed_edit, changed_edit) = heal_tool_arguments("edit_paragraph", &raw_edit);
    assert!(changed_edit);
    assert_eq!(healed_edit.get_str("id"), Some("P2"));
    assert_eq!(healed_edit.get_str("op"), Some("replace"));
    assert_eq!(healed_edit.get_str("text"), Some("Fixed paragraph."));

    // Anti-evasion SRaR check: a 10-word evasive draft cannot score 100/100 when word_count_min=200.
    let dir = tmp_dir("anti-evasion");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "essay-min".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Write a 200 to 300 word essay explaining ocean acidification.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let sb = evaluate_rubric_scoreboard("Ocean acidification lowers seawater pH.", &reqs, &[], 0);
    assert!(
        sb.score_pct < 100,
        "evasive 5-word draft must be penalized below 100%, got {}",
        sb.score_pct
    );
    assert!(
        sb.missing_items
            .iter()
            .any(|m| m.contains("Develop detail to >=")),
        "expected detail-density item, got: {:?}",
        sb.missing_items
    );
    let _ = fs::remove_dir_all(&dir);
}

struct LoopAndHealAdapter {
    step: Mutex<usize>,
    served_window: u64,
}

impl RouteAdapter for LoopAndHealAdapter {
    fn id(&self) -> &'static str {
        "mock-w99"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn probed_context_window(&self, _model: &str) -> Option<u64> {
        Some(self.served_window)
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        unreachable!()
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let mut idx = self.step.lock().unwrap();
        let cur = *idx;
        *idx += 1;
        let tool_calls = match cur {
            // Turn 1: alias keys (`title` + `content`) with an intentional math error (State A).
            0 => vec![ToolCall {
                id: "c1".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("title".into(), JsonValue::string("Calculations")),
                    (
                        "content".into(),
                        JsonValue::string(
                            "The mass is 500 g = 5.0 kg and energy is 10 * 2 = 20 J.",
                        ),
                    ),
                ]),
            }],
            // Turn 2: edit to State B (still wrong SI value).
            1 => vec![ToolCall {
                id: "c2".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("paragraph_id".into(), JsonValue::string("P1")),
                    ("operation".into(), JsonValue::string("replace")),
                    (
                        "new_text".into(),
                        JsonValue::string(
                            "The mass is 500 g = 50.0 kg and energy is 10 * 2 = 20 J.",
                        ),
                    ),
                ]),
            }],
            // Turn 3: oscillate back to State A (triggers state_oscillation doom loop!).
            2 => vec![ToolCall {
                id: "c3".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("id".into(), JsonValue::string("P1")),
                    ("op".into(), JsonValue::string("replace")),
                    (
                        "text".into(),
                        JsonValue::string(
                            "The mass is 500 g = 5.0 kg and energy is 10 * 2 = 20 J.",
                        ),
                    ),
                ]),
            }],
            // Turn 4: repeat exact Turn 2 call (triggers A-B-A-B tool_cycle!).
            3 => vec![ToolCall {
                id: "c4".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("paragraph_id".into(), JsonValue::string("P1")),
                    ("operation".into(), JsonValue::string("replace")),
                    (
                        "new_text".into(),
                        JsonValue::string(
                            "The mass is 500 g = 50.0 kg and energy is 10 * 2 = 20 J.",
                        ),
                    ),
                ]),
            }],
            // Turn 5: break out with the genuine fix!
            4 => vec![ToolCall {
                id: "c5".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("id".into(), JsonValue::string("P1")),
                    ("op".into(), JsonValue::string("replace")),
                    (
                        "text".into(),
                        JsonValue::string(
                            "The mass is 500 g = 0.5 kg and energy is 10 * 2 = 20 J.",
                        ),
                    ),
                ]),
            }],
            _ => vec![ToolCall {
                id: "c6".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "note".into(),
                    JsonValue::string("Resolved oscillation and verified SI math."),
                )]),
            }],
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(150),
            completion_tokens: Some(50),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

#[test]
fn wave99_doom_loop_circuit_breaker_self_healing_and_observation_masking() {
    let dir = tmp_dir("loop-mask");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "osc-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Convert 500 g to kg and compute 10 * 2 J in Calculations.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();
    // Small served_window (1,200 tokens) triggers Tier-2 observation masking naturally on later turns.
    let adapter = LoopAndHealAdapter {
        step: Mutex::new(0),
        served_window: 1_200,
    };
    let mut events = Vec::new();
    let run_out = run_student_agent_harness_with_events(
        &intake.layout,
        &reqs,
        &bind,
        &adapter,
        &HarnessConfig::for_model("small-local"),
        |ev| events.push(ev),
    )
    .unwrap();

    assert!(run_out.checks_passed);
    assert!(
        run_out.self_healed_calls >= 3,
        "expected >= 3 self-healed alias tool calls, got {}",
        run_out.self_healed_calls
    );
    assert!(
        run_out.doom_loops_broken >= 2,
        "expected state_oscillation + tool_cycle doom loops broken, got {}",
        run_out.doom_loops_broken
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            HarnessEvent::DoomLoopDetected { kind, .. } if kind == "state_oscillation"
        )),
        "expected state_oscillation event: {events:?}"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            HarnessEvent::DoomLoopDetected { kind, .. } if kind == "tool_cycle"
        )),
        "expected tool_cycle event: {events:?}"
    );
    assert!(
        run_out.observations_masked >= 1,
        "expected Tier-2 observation masking on tight window, got {}",
        run_out.observations_masked
    );
    let _ = fs::remove_dir_all(&dir);
}
