//! Wave 79 Bug Hunt Regression Suite:
//! - Fenced code blocks (` ``` ` and `~~~`) excluded from ALCE prose claim extraction and
//!   ellipses (`1 + 2 + ... + n`) preserved intact without fragmenting sentences.
//! - `IndexedDocument` tilde fences (`~~~`), balanced JSON extraction in `EditSet::parse_from_json`
//!   when prose contains trailing `{...}` braces, `MAX_EDITS_PER_SET` bound, and exact `P1..Pn`
//!   enum in `EditSet::json_schema_for_doc`.
//! - Harness fixes: strips duplicate leading `##` headings, normalizes `[Reference: [S1]]`,
//!   refuses `finish_draft` while empty across repeated turns, and triggers guaranteed direct
//!   synthesis fallback if turns exhaust without any section.
//! - `parse_tool_calls_array` normalizes malformed/non-object tool call arguments cleanly.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use homeworky::edits::{EditSet, IndexedDocument};
use homeworky::harness::{HarnessConfig, read_harness_session, run_student_agent_harness};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::passages::verify_draft_citation_support;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall, parse_tool_calls_array,
};
use homeworky::schema::Requirements;
use homeworky::sources::{SourceKind, SourceRecord};

fn tmp_dir(label: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w79-{label}-{}-{}",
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

#[test]
fn alce_skips_fenced_code_blocks_and_preserves_math_ellipses() {
    let dir = tmp_dir("fences-ellipsis");
    let sources = vec![SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Math and NSI Guide".into(),
        url_or_citation: "guide".into(),
        retrieved_at_epoch_secs: 1,
        route: "reading".into(),
        excerpt: "Induction proof and recursion.".into(),
        stored_path: "guide.md".into(),
    }];
    fs::write(
        dir.join("guide.md"),
        "The sum 1 + 2 + ... + n equals n(n + 1) / 2 for every integer n >= 1.\n",
    )
    .unwrap();

    let draft = "\
# Proof and Python Recursion

## Proof

The sum 1 + 2 + ... + n equals n(n + 1) / 2 for every integer n >= 1 [S1].

## Code

```python
def compte_occurrences(elt, tableau):
    if len(tableau) == 0:
        return 0
    return compte_occurrences(elt, tableau[1:]) + (1 if elt == tableau[0] else 0)
```

~~~rust
// ## Not a heading
let x = 42;
~~~
";
    let report = verify_draft_citation_support(&dir, draft, &sources);
    assert_eq!(
        report.supported_claims, 1,
        "ellipsis sentence must stay intact and match [S1]"
    );
    assert!(
        report.uncited_claims.is_empty(),
        "fenced python/rust code lines must NOT appear as uncited factual claims: {:?}",
        report.uncited_claims
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn edits_handles_tilde_fences_trailing_braces_and_enum_schema() {
    let md = "# Title\n\n## Code\n\n~~~python\n## not a heading\nx = 1\n~~~\n\nParagraph two.\n";
    let indexed = IndexedDocument::parse(md);
    assert_eq!(indexed.section_headings(), vec!["Code"]);
    assert_eq!(indexed.paragraph_ids(), vec!["P1", "P2"]);

    let schema = EditSet::json_schema_for_doc(&indexed);
    let compact = schema.to_compact_string();
    assert!(compact.contains("\"enum\":[\"P1\",\"P2\"]"));

    let wrapped = "Sure! Here is the edit set:\n{\"edits\":[{\"id\":\"P2\",\"op\":\"replace\",\"text\":\"Updated {x} cleanly.\"}]}\nNote: keep {other} unchanged.";
    let parsed = EditSet::parse_from_json(wrapped).expect("balanced JSON slice should parse");
    assert_eq!(parsed.edits.len(), 1);
    let (revised, applied) = parsed.apply_exact(&indexed).expect("apply exact");
    assert_eq!(applied, 1);
    assert!(revised.contains("Updated {x} cleanly."));
    assert!(revised.contains("## not a heading"));

    // Oversized edit set rejected.
    let too_many: Vec<String> = (0..65)
        .map(|i| format!("{{\"id\":\"P1\",\"op\":\"insert_after\",\"text\":\"item {i}\"}}"))
        .collect();
    let big_json = format!("{{\"edits\":[{}]}}", too_many.join(","));
    assert!(EditSet::parse_from_json(&big_json).is_err());
}

struct EmptyFinishThenFallbackAdapter {
    chat_calls: AtomicUsize,
    fallback_calls: AtomicUsize,
}

impl RouteAdapter for EmptyFinishThenFallbackAdapter {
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
        self.fallback_calls.fetch_add(1, Ordering::SeqCst);
        Ok(ModelReply {
            text: "## Findings\n\nSynthesized fallback body [Reference: [S1]].".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(20),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let n = self.chat_calls.fetch_add(1, Ordering::SeqCst) + 1;
        // Repeatedly try to finish_draft while empty (turns 1 and 2) to verify both are blocked
        // and that the guaranteed synthesis fallback runs when max_turns exhausts.
        Ok(ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: format!("c{n}"),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("trying to finish early"),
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

#[test]
fn harness_blocks_empty_finish_and_runs_guaranteed_synthesis_fallback() {
    let dir = tmp_dir("empty-finish-fallback");
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "s1".into(),
        name: "Student".into(),
        level: EducationLevel::parse("10th grade").expect("level"),
        language: "English".into(),
        location: Some("Austin, TX".into()),
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: Some("APA".into()),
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
            job_id: "bug-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Explain evaporation in two sentences.".into(),
            }],
            explicit_date: Some("2026-10-01".into()),
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let bind = ProfileBind::read_from_job(&intake.layout).unwrap();
    let adapter = EmptyFinishThenFallbackAdapter {
        chat_calls: AtomicUsize::new(0),
        fallback_calls: AtomicUsize::new(0),
    };
    let mut cfg = HarnessConfig::for_model("mock-tiny");
    cfg.max_turns = Some(2);

    let outcome = run_student_agent_harness(&intake.layout, &reqs, &bind, &adapter, &cfg, |_| {})
        .expect("harness must not crash with empty draft");
    assert_eq!(adapter.fallback_calls.load(Ordering::SeqCst), 1);
    assert!(outcome.draft_path.is_file());
    let draft = fs::read_to_string(&outcome.draft_path).unwrap();
    assert!(draft.contains("Synthesized fallback body"));
    let session = read_harness_session(&intake.layout);
    assert!(
        session.iter().any(|e| e.kind == "synthesis_fallback"),
        "session tree must log synthesis_fallback"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_tool_calls_normalizes_malformed_and_non_object_arguments() {
    let arr = vec![
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string("t1")),
            (
                "function".into(),
                JsonValue::Object(vec![
                    ("name".into(), JsonValue::string("write_section")),
                    ("arguments".into(), JsonValue::string("[1, 2, 3]")),
                ]),
            ),
        ]),
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string("t2")),
            (
                "function".into(),
                JsonValue::Object(vec![
                    ("name".into(), JsonValue::string("run_checks")),
                    ("arguments".into(), JsonValue::string("not-json")),
                ]),
            ),
        ]),
    ];
    let parsed = parse_tool_calls_array(&arr);
    assert_eq!(parsed.len(), 2);
    assert!(matches!(parsed[0].arguments, JsonValue::Object(ref v) if v.is_empty()));
    assert!(matches!(parsed[1].arguments, JsonValue::Object(ref v) if v.is_empty()));
}
