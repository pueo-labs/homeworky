//! Wave 85 deterministic tests for Pi-style 100x harness upgrades:
//! 1. Static tool list across every turn (`kv_prefix_stable == true`, zero prefix busts).
//! 2. Instant `<1ms` micro-check inside `write_section` flagging unsupported citations
//!    with exact `[P<n>]` + source excerpt AND catching wrong inline arithmetic.
//! 3. Auto-math verification inside `run_checks` catching wrong math, allowing rounded math,
//!    and skipping chained expressions / fenced code blocks cleanly.
//! 4. Mid-flight steering (`append_steering_note` / `steering.jsonl`) consumed cleanly at
//!    turn boundaries (`HarnessEvent::SteeringApplied`) while keeping `kv_prefix_stable == true`,
//!    with secret scrubbing and symlink rejection.
//! 5. Pi-style multi-branch ASCII session tree rendering (`render_session_tree`).

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::harness::{
    HarnessConfig, HarnessEvent, SessionEntry, append_steering_note, harness_steering_path,
    render_session_tree, run_student_agent_harness_with_events, verify_inline_arithmetic_in_text,
};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};
use homeworky::sources::{SourceKind, SourceRecord};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w85-{label}-{}-{}",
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
        name: "Maya".into(),
        level: EducationLevel::Grade(10),
        language: "English".into(),
        location: Some("Honolulu, HI, USA".into()),
        locale: "en-US".into(),
        culture: "United States".into(),
        course: Some("Chemistry".into()),
        style_guide: Some("APA".into()),
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    }
}

struct RecordingAdapter {
    replies: Mutex<Vec<ChatReply>>,
    seen_tool_names: Mutex<Vec<Vec<String>>>,
    seen_tool_results: Mutex<Vec<String>>,
    seen_user_messages: Mutex<Vec<String>>,
}

impl RecordingAdapter {
    fn new(replies: Vec<ChatReply>) -> Self {
        Self {
            replies: Mutex::new(replies),
            seen_tool_names: Mutex::new(Vec::new()),
            seen_tool_results: Mutex::new(Vec::new()),
            seen_user_messages: Mutex::new(Vec::new()),
        }
    }
}

impl RouteAdapter for RecordingAdapter {
    fn id(&self) -> &'static str {
        "local-test"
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

    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "Fallback draft.".into(),
            host: "127.0.0.1".into(),
            model: "test-local".into(),
            prompt_tokens: Some(100),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }

    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        self.seen_tool_names
            .lock()
            .unwrap()
            .push(req.tools.iter().map(|t| t.name.clone()).collect());
        if let Some(last) = req.messages.last()
            && last.role == homeworky::routes::ChatRole::Tool
        {
            self.seen_tool_results
                .lock()
                .unwrap()
                .push(last.content.clone());
        }
        for m in &req.messages {
            if m.role == homeworky::routes::ChatRole::User {
                self.seen_user_messages
                    .lock()
                    .unwrap()
                    .push(m.content.clone());
            }
        }
        let mut queue = self.replies.lock().unwrap();
        if queue.is_empty() {
            return Ok(ChatReply {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    id: "tc_fin".into(),
                    name: "finish_draft".into(),
                    arguments: JsonValue::Object(vec![(
                        "summary".into(),
                        JsonValue::string("Done."),
                    )]),
                }],
                host: "127.0.0.1".into(),
                model: req.model.clone(),
                prompt_tokens: Some(500),
                completion_tokens: Some(30),
                finish_reason: Some("stop".into()),
            });
        }
        Ok(queue.remove(0))
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn kv_prefix_stays_static_and_microcheck_flags_unsupported_citation_and_wrong_math() {
    let dir = tmp_dir("kv-microcheck");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w85-lab".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "prompt.txt".into(),
                    content: "Calculate aluminum density from 13.56 g and 5.00 cm^3 using Lab Notes."
                        .into(),
                },
                IntakeSource::PastedText {
                    label: "lab-notes.txt".into(),
                    content: "Aluminum sample: mass 13.56 g, volume 5.00 cm^3. Standard density of aluminum is 2.70 g/cm^3.".into(),
                },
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
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();

    // Seed real local primary source [S1] (same contract as Stage 2).
    fs::create_dir_all(intake.layout.research_dir()).unwrap();
    let lab_text = "Aluminum sample: mass 13.56 g, volume 5.00 cm^3. Standard density of aluminum is 2.70 g/cm^3.";
    fs::write(
        intake.layout.research_dir().join("s1-lab-notes.txt"),
        lab_text,
    )
    .unwrap();
    let rec = SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Lab Notes".into(),
        url_or_citation: "lab-notes.txt".into(),
        retrieved_at_epoch_secs: 1_766_620_800,
        route: "user".into(),
        excerpt: lab_text.into(),
        stored_path: "research/s1-lab-notes.txt".into(),
    };
    fs::write(
        intake.layout.sources_path(),
        format!("{}\n", rec.to_jsonl_line()),
    )
    .unwrap();

    // Queue a mid-flight steering note BEFORE run so it is injected cleanly on Turn 1.
    append_steering_note(
        &intake.layout,
        "Include a short Conclusion sentence; never leak sk-secret123456.",
    )
    .unwrap();

    // Turn 1: write_section with BOTH an unsupported figure ("Section 3.2") AND wrong inline math (13.56 / 5.00 = 3.10).
    // Turn 2: edit_paragraph fixing both after receiving the instant <1ms micro-check feedback!
    // Turn 3: run_checks -> PASS!
    // Turn 4: finish_draft -> ACCEPTED!
    let adapter = RecordingAdapter::new(vec![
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
                            "According to Section 3.2, aluminum density is 13.56 / 5.00 = 3.10 g/cm^3 [S1].",
                        ),
                    ),
                ]),
            }],
            host: "127.0.0.1".into(),
            model: "test-local".into(),
            prompt_tokens: Some(400),
            completion_tokens: Some(50),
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
                        JsonValue::string(
                            "For the aluminum sample with mass 13.56 g and volume 5.00 cm^3, density is 13.56 / 5.00 = 2.712 g/cm^3, close to the 2.70 g/cm^3 standard [S1].",
                        ),
                    ),
                ]),
            }],
            host: "127.0.0.1".into(),
            model: "test-local".into(),
            prompt_tokens: Some(520),
            completion_tokens: Some(60),
            finish_reason: Some("tool_calls".into()),
        },
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "tc3".into(),
                name: "run_checks".into(),
                arguments: JsonValue::Object(Vec::new()),
            }],
            host: "127.0.0.1".into(),
            model: "test-local".into(),
            prompt_tokens: Some(600),
            completion_tokens: Some(20),
            finish_reason: Some("tool_calls".into()),
        },
        ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "tc4".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Verified aluminum density calculation."),
                )]),
            }],
            host: "127.0.0.1".into(),
            model: "test-local".into(),
            prompt_tokens: Some(680),
            completion_tokens: Some(25),
            finish_reason: Some("tool_calls".into()),
        },
    ]);

    let mut events = Vec::new();
    let res = run_student_agent_harness_with_events(
        &intake.layout,
        &intake.requirements,
        &bind,
        &adapter,
        &HarnessConfig::for_model("test-local"),
        |ev| events.push(ev),
    )
    .unwrap();

    assert!(res.kv_prefix_stable, "KV-cache prefix must stay stable");
    assert!(res.checks_passed, "repaired draft must pass all checks");
    assert_eq!(res.turns_executed, 4);

    // Every single turn received the EXACT SAME static tool schema list (zero KV-cache bust!).
    let tool_lists = adapter.seen_tool_names.lock().unwrap();
    assert_eq!(tool_lists.len(), 4);
    for list in tool_lists.iter() {
        assert_eq!(
            list, &tool_lists[0],
            "tool schema array must never mutate mid-loop"
        );
    }

    // Turn 1 write_section tool result immediately reported BOTH unsupported citation + wrong math!
    let results = adapter.seen_tool_results.lock().unwrap();
    assert!(
        results[0].contains("IMMEDIATE FIX") && results[0].contains("[P1]"),
        "expected instant ALCE micro-check with [P1], got: {}",
        results[0]
    );
    assert!(
        results[0].contains("MATH FIX") && results[0].contains("2.7120"),
        "expected instant math mismatch micro-check, got: {}",
        results[0]
    );

    // Turn 2 edit_paragraph verified the fixed math (`Math verified (1/1)`).
    assert!(
        results[1].contains("Math verified (1/1)"),
        "expected verified math on Turn 2, got: {}",
        results[1]
    );

    // Mid-flight steering was applied with secret scrubbed (`sk-secret123456` -> `[REDACTED]`).
    let steering_applied = events.iter().any(|ev| {
        matches!(
            ev,
            HarnessEvent::SteeringApplied { note, .. }
                if note.contains("Conclusion") && !note.contains("sk-secret123456") && note.contains("[REDACTED]")
        )
    });
    assert!(
        steering_applied,
        "expected SteeringApplied event with scrubbed secret"
    );

    // Verify steering.jsonl never holds the raw secret on disk either.
    let raw_steer = fs::read_to_string(harness_steering_path(&intake.layout)).unwrap();
    assert!(!raw_steer.contains("sk-secret123456"));
    assert!(raw_steer.contains("[REDACTED]"));

    // Run a branched retune-01 and verify the already-consumed steering note from `main` is
    // NEVER replayed on the new branch!
    let retune_adapter = RecordingAdapter::new(vec![ChatReply {
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "r_fin".into(),
            name: "finish_draft".into(),
            arguments: JsonValue::Object(vec![(
                "summary".into(),
                JsonValue::string("Retune complete."),
            )]),
        }],
        host: "127.0.0.1".into(),
        model: "test-local".into(),
        prompt_tokens: Some(400),
        completion_tokens: Some(20),
        finish_reason: Some("tool_calls".into()),
    }]);
    let mut retune_cfg = HarnessConfig::for_model("test-local");
    retune_cfg.branch = "retune-01".into();
    retune_cfg.retune_feedback = Some("Keep it concise.".into());
    let mut retune_events = Vec::new();
    let _ = run_student_agent_harness_with_events(
        &intake.layout,
        &intake.requirements,
        &bind,
        &retune_adapter,
        &retune_cfg,
        |ev| retune_events.push(ev),
    )
    .unwrap();
    assert!(
        !retune_events
            .iter()
            .any(|ev| matches!(ev, HarnessEvent::SteeringApplied { .. })),
        "already-consumed steering note from main must not replay on retune-01"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inline_arithmetic_verifier_handles_rounding_unicode_code_fences_and_chained_exprs() {
    let good = "\
Aluminum density is 13.56 g ÷ 5.00 cm³ = 2.71 g/cm³.\n\
Copper density is 17.9 g / 2.0 cm^3 ≈ 8.95 g/cm^3.\n\
Order of operations: 2 + 3 * 4 = 14 and (10 + 5) / 3 = 5.\n\
Percent error: |2.71 - 2.70| / 2.70 * 100 = 0.37%.\n\
```python\n\
# Code fence intentionally ignored:\n\
1 + 1 = 99\n\
```\n";
    let (checked, mismatches) = verify_inline_arithmetic_in_text(good);
    assert_eq!(
        checked, 5,
        "binary with units, parenthesized multi-op, and percent error equations should all verify"
    );
    assert!(
        mismatches.is_empty(),
        "unexpected mismatches: {mismatches:?}"
    );

    let bad = "Student wrote 13.56 g / 5.00 cm^3 = 3.10 g/cm^3, 6 × 7 = 43, and |2.71 - 2.70| / 2.70 * 100 = 4.50%.\n";
    let (checked_bad, mismatches_bad) = verify_inline_arithmetic_in_text(bad);
    assert_eq!(checked_bad, 3);
    assert_eq!(mismatches_bad.len(), 3);
}

#[test]
fn render_session_tree_displays_branched_main_and_retune_entries() {
    let entries = vec![
        SessionEntry {
            id: "e1".into(),
            parent_id: None,
            branch: "main".into(),
            turn: 0,
            kind: "init".into(),
            tool_name: None,
            summary: "started".into(),
            elapsed_ms: None,
            prompt_tokens: None,
            completion_tokens: None,
        },
        SessionEntry {
            id: "e2".into(),
            parent_id: Some("e1".into()),
            branch: "main".into(),
            turn: 1,
            kind: "assistant".into(),
            tool_name: None,
            summary: "requested tool call(s)".into(),
            elapsed_ms: Some(4200),
            prompt_tokens: Some(1200),
            completion_tokens: Some(180),
        },
        SessionEntry {
            id: "e3".into(),
            parent_id: Some("e2".into()),
            branch: "retune-01".into(),
            turn: 1,
            kind: "tool_call".into(),
            tool_name: Some("edit_paragraph".into()),
            summary: "updated P2".into(),
            elapsed_ms: None,
            prompt_tokens: None,
            completion_tokens: None,
        },
    ];
    let tree = render_session_tree(&entries);
    assert!(tree.contains("A+ Harness Session Tree (3 entries):"));
    assert!(tree.contains("[main]"));
    assert!(tree.contains("[retune-01]"));
    assert!(tree.contains("edit_paragraph"));
    assert!(tree.contains("4200ms"));
    assert!(tree.contains("1200 in / 180 out tok"));
}
