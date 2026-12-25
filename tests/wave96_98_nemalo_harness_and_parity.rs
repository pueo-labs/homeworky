//! Waves 96-98 deterministic tests:
//! 1. Wave 96: Multi-hit bounded `NemaloCli::lookup_bounded_multi`, portable evidence-token
//!    extraction, and `homeworky check <job-id>` echo warnings + Nemalo token counts.
//! 2. Wave 97: A+ Agent Harness inline SI unit conversion verification, unclosed Markdown
//!    code-fence detection, echo-corroboration advisories, and `SRaR` `NEXT:` guidance.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::cli::run as run_cli_with_io;
use homeworky::harness::{
    HarnessConfig, has_unclosed_code_fence, run_student_agent_harness,
    verify_inline_si_conversions_in_text,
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
use homeworky::sources::{
    SourceKind, SourceRecord, append_source_record, extract_nemalo_evidence_refs,
};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w96-98-{label}-{}-{}",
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

fn run_cli(args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli_with_io(&owned, &mut std::io::empty(), &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

#[test]
fn wave96_nemalo_multi_hit_dedup() {
    #[cfg(unix)]
    {
        use homeworky::sources::{NemaloBackend, NemaloCli};
        use std::os::unix::fs::PermissionsExt;

        let dir = tmp_dir("nemalo-multi");
        let mock_bin = dir.join("nemalo-multi.sh");
        let lib_dir = dir.join("books");
        fs::create_dir_all(&lib_dir).unwrap();
        let script = r#"#!/bin/sh
if [ "$1" = "content" ] && [ "$2" = "search" ]; then
  printf '{"schema_version":1,"status":"ok","data":{"hits":[{"asset_id":"sha256:aaa111","representation":"pdf-text/1","title":"Physics Vol 1","unit":1},{"asset_id":"sha256:aaa111","representation":"pdf-text/1","title":"Physics Vol 1","unit":1},{"asset_id":"sha256:aaa111","representation":"pdf-text/1","title":"Physics Vol 1","unit":4},{"asset_id":"sha256:bbb222","representation":"epub-text/2","title":"Thermo Notes","unit":2}]}}\n'
  exit 0
fi
if [ "$1" = "content" ] && [ "$2" = "read" ]; then
  case "$*" in
    *--representation=pdf-text/1*--unit=1*) printf '{"schema_version":1,"status":"ok","data":{"text":"Unit 1 covers energy conservation.","evidence":{"reference":"nemaloevidence2:aaa_u1"}}}\n' ;;
    *--representation=pdf-text/1*--unit=4*) printf '{"schema_version":1,"status":"ok","data":{"text":"Unit 4 covers entropy increase.","evidence":{"reference":"nemaloevidence2:aaa_u4"}}}\n' ;;
    *--representation=epub-text/2*) printf '{"schema_version":1,"status":"ok","data":{"text":"Thermo notes cover Carnot cycles.","evidence":{"reference":"nemaloevidence2:bbb_u2"}}}\n' ;;
    *) exit 1 ;;
  esac
  exit 0
fi
if [ "$1" = "library" ] && [ "$2" = "citation" ]; then
  printf '{"schema_version":1,"status":"ok","data":{"csl_json":[{"title":"Physics Vol 1","author":[{"literal":"Maxwell"}]}]}}\n'
  exit 0
fi
exit 1
"#;
        fs::write(&mock_bin, script).unwrap();
        let mut perms = fs::metadata(&mock_bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock_bin, perms).unwrap();

        let cli = NemaloCli::new(&mock_bin, &lib_dir);
        let hits = cli.lookup_bounded_multi("entropy", 3, 4096).unwrap();
        assert_eq!(hits.len(), 3, "must deduplicate duplicate (asset_id, unit)");
        assert_eq!(hits[0].unit, 1);
        assert_eq!(hits[1].unit, 4);
        assert_eq!(hits[2].asset_id, "sha256:bbb222");
        assert_eq!(
            hits[0].evidence_ref.as_deref(),
            Some("nemaloevidence2:aaa_u1")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn wave96_check_echo_and_nemalo_token_reporting() {
    let dir = tmp_dir("check-echo-nemalo");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "check-echo".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Summarize solar output with citations.".into(),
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
    fs::create_dir_all(intake.layout.research_dir()).unwrap();
    fs::create_dir_all(intake.layout.draft_dir()).unwrap();
    let shared_text = "Solar irradiance reaches roughly 1361 watts per square meter above Earth atmosphere every season and varies slightly over each eleven year solar magnetic cycle.";
    fs::write(intake.layout.research_dir().join("s1.md"), shared_text).unwrap();
    fs::write(intake.layout.research_dir().join("s2.md"), shared_text).unwrap();
    let s1 = SourceRecord {
        id: "S1".into(),
        kind: SourceKind::NemaloBook,
        title: "Solar Physics".into(),
        url_or_citation: "nemaloevidence2:solar_u1".into(),
        retrieved_at_epoch_secs: 1,
        route: "nemalo".into(),
        excerpt: shared_text.into(),
        stored_path: "research/s1.md".into(),
    };
    let s2 = SourceRecord {
        id: "S2".into(),
        kind: SourceKind::SavedWebEvidence,
        title: "Solar Mirror".into(),
        url_or_citation: "https://example.org/solar".into(),
        retrieved_at_epoch_secs: 2,
        route: "saved-web".into(),
        excerpt: shared_text.into(),
        stored_path: "research/s2.md".into(),
    };
    append_source_record(&intake.layout.sources_path(), &s1).unwrap();
    append_source_record(&intake.layout.sources_path(), &s2).unwrap();
    assert_eq!(
        extract_nemalo_evidence_refs(&[s1, s2]),
        vec!["nemaloevidence2:solar_u1".to_owned()]
    );
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "# Solar Summary\n\nSolar irradiance reaches roughly 1361 watts per square meter above Earth atmosphere [S1].\n",
    )
    .unwrap();

    let dd = data.root().to_string_lossy().into_owned();
    let (code, out, err) = run_cli(&["--data-dir", &dd, "check", "check-echo", "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("\"nemalo_evidence_refs\": 1"), "out: {out}");
    assert!(
        out.contains("\"echo_corroboration_warnings\": ["),
        "out: {out}"
    );
    assert!(out.contains("\"source_a\": \"S1\""), "out: {out}");
    let _ = fs::remove_dir_all(&dir);
}

struct ScriptedSiHarness {
    step: Mutex<usize>,
    observed_tool_results: Mutex<Vec<String>>,
}

impl RouteAdapter for ScriptedSiHarness {
    fn id(&self) -> &'static str {
        "mock-si"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        unreachable!()
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        for m in &req.messages {
            if m.role == homeworky::routes::ChatRole::Tool {
                self.observed_tool_results
                    .lock()
                    .unwrap()
                    .push(m.content.clone());
            }
        }
        let mut idx = self.step.lock().unwrap();
        let cur = *idx;
        *idx += 1;
        let tool_calls = match cur {
            0 => vec![ToolCall {
                id: "c1".into(),
                name: "write_section".into(),
                arguments: JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Measurements")),
                    (
                        "body".into(),
                        JsonValue::string("The sample mass is 500 g = 5.0 kg."),
                    ),
                ]),
            }],
            1 => vec![ToolCall {
                id: "c2".into(),
                name: "edit_paragraph".into(),
                arguments: JsonValue::Object(vec![
                    ("id".into(), JsonValue::string("P1")),
                    ("op".into(), JsonValue::string("replace")),
                    (
                        "text".into(),
                        JsonValue::string("The sample mass is 500 g = 0.5 kg."),
                    ),
                ]),
            }],
            2 => vec![ToolCall {
                id: "c3".into(),
                name: "run_checks".into(),
                arguments: JsonValue::Object(Vec::new()),
            }],
            _ => vec![ToolCall {
                id: "c4".into(),
                name: "finish_draft".into(),
                arguments: JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Verified SI conversion."),
                )]),
            }],
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(100),
            completion_tokens: Some(40),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

#[test]
fn wave97_inline_si_conversions_and_code_fences() {
    let good = "The sample mass is 500 g = 0.5 kg and distance is 2.5 km = 2500 m.";
    let (checked, mismatches) = verify_inline_si_conversions_in_text(good);
    assert_eq!(checked, 2);
    assert!(mismatches.is_empty(), "unexpected: {mismatches:?}");

    let bad = "Converting mass gives 500 g = 5.0 kg in our lab.\n```python\n500 g = 99 kg\n```\n";
    let (checked_bad, bad_list) = verify_inline_si_conversions_in_text(bad);
    assert_eq!(checked_bad, 1, "code fence must be ignored");
    assert_eq!(bad_list.len(), 1);
    assert!(bad_list[0].contains("500 g -> kg"));

    assert!(!has_unclosed_code_fence("```rust\nfn main() {}\n```\n"));
    assert!(has_unclosed_code_fence(
        "```python\ndef f():\n    return 1\n"
    ));
}

#[test]
fn wave97_harness_si_fix_and_srar_next_directive() {
    let dir = tmp_dir("harness-si");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "si-lab".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Convert 500 g to kg in Measurements.".into(),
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
    let adapter = ScriptedSiHarness {
        step: Mutex::new(0),
        observed_tool_results: Mutex::new(Vec::new()),
    };
    let run_out = run_student_agent_harness(
        &intake.layout,
        &reqs,
        &bind,
        &adapter,
        &HarnessConfig::for_model("test-model"),
        |_| {},
    )
    .unwrap();
    assert!(run_out.checks_passed);
    let results = adapter.observed_tool_results.lock().unwrap();
    assert!(
        results.iter().any(|r| r.contains("SI FIX:")),
        "turn 1 write_section must emit SI FIX, got: {results:?}"
    );
    assert!(
        results
            .iter()
            .any(|r| r.contains("Auto-SI check: 1/1") && r.contains("NEXT:")),
        "run_checks must emit Auto-SI check and NEXT: directive, got: {results:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}
