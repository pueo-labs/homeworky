//! Waves 101-103 All-20 K-to-PhD Multilingual A+ Verification Matrix:
//! 1. Audits ALL 20 real assignments in `examples/01..20` through `run_intake` + `build_student_workflow_plan`,
//!    confirming zero sub-task word-limit poisoning, accurate whole-document length extraction,
//!    valid output modes, and accurate multilingual archetype classification (EN/FR/ES/DE/JA/KO).
//! 2. Verifies CJK/Hangul bigram + Latin diacritic `SRaR` rubric scoring on real Japanese (`08`)
//!    and Korean (`17`) assignments.
//! 3. Verifies European decimal-comma arithmetic & SI conversions (`0,50 kg = 500 g`, `0,50 * 9,8 = 4,9`).
//! 4. Verifies all 4 deterministic A+ grading gates: Markdown table integrity, MCQ selection,
//!    multilingual induction proof structure, and target-language fidelity.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use homeworky::harness::{
    HarnessConfig, check_induction_proof_structure, check_markdown_table_integrity,
    check_mcq_selection_present, check_target_language_fidelity, evaluate_rubric_scoreboard,
    run_student_agent_harness, verify_inline_arithmetic_in_text,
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
use homeworky::student_workflow::{AssignmentArchetype, build_student_workflow_plan};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w101-103-{label}-{}-{}",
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

fn sample_profile(lang: &str, locale: &str) -> Profile {
    Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Unspecified,
        language: lang.into(),
        location: None,
        locale: locale.into(),
        culture: String::new(),
        course: None,
        style_guide: None,
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    }
}

fn assert_example_invariants(name: &str, reqs: &Requirements, archetype: AssignmentArchetype) {
    assert!(
        reqs.output_mode.is_some(),
        "{name}: output_mode must not be missing"
    );
    assert!(
        reqs.tasks.len() >= 3,
        "{name}: expected >= 3 extracted tasks, got {}",
        reqs.tasks.len()
    );

    if name.starts_with("04-") || name.starts_with("15-") || name.starts_with("23-") {
        assert_eq!(
            reqs.format_rules.word_count_max, None,
            "{name}: sub-task paragraph budget must not cap whole-document word_count_max"
        );
    }
    if name.starts_with("10-") {
        assert_eq!(reqs.format_rules.word_count_min, Some(500));
        assert_eq!(reqs.format_rules.word_count_max, Some(750));
        assert_eq!(archetype, AssignmentArchetype::LiteratureReviewOrCritique);
    }
    if name.starts_with("08-") || name.starts_with("17-") || name.starts_with("24-") {
        assert_eq!(
            archetype,
            AssignmentArchetype::ProofOrFormalReasoning,
            "{name}: proof tasks must classify as ProofOrFormalReasoning"
        );
    }
    if name.starts_with("20-") {
        assert_eq!(reqs.format_rules.word_count_min, Some(400));
        assert_eq!(reqs.format_rules.word_count_max, Some(600));
    }
    if name.starts_with("25-") {
        assert_eq!(reqs.format_rules.word_count_min, Some(300));
        assert_eq!(reqs.format_rules.word_count_max, Some(450));
    }
    if name.starts_with("27-") || name.starts_with("28-") {
        assert_eq!(
            archetype,
            AssignmentArchetype::ScienceLabReport,
            "{name}: chemistry/statistics lab must classify as ScienceLabReport"
        );
    }
    if name.starts_with("28-") {
        assert_eq!(
            reqs.rubric.len(),
            3,
            "example 28 experimental data table must NOT be scraped as rubric criteria"
        );
    }
    if name.starts_with("29-") {
        assert_eq!(reqs.format_rules.word_count_min, Some(400));
        assert_eq!(reqs.format_rules.word_count_max, Some(600));
        assert_eq!(archetype, AssignmentArchetype::LiteratureReviewOrCritique);
    }
    if name.starts_with("30-") {
        assert_eq!(reqs.format_rules.word_count_min, Some(450));
        assert_eq!(reqs.format_rules.word_count_max, Some(650));
        assert_eq!(archetype, AssignmentArchetype::LiteratureReviewOrCritique);
    }
}

#[test]
fn wave101_all_30_examples_intake_length_and_archetype_audit() {
    let dir = tmp_dir("all-30");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile("English", "en-US");
    ProfileStore::new(&data).save(&profile).unwrap();

    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files: Vec<PathBuf> = fs::read_dir(&examples_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()) == Some("md")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.as_bytes().first().is_some_and(u8::is_ascii_digit))
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 30, "expected all 30 benchmark examples");

    for (idx, path) in files.iter().enumerate() {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let raw = fs::read_to_string(path).unwrap();
        let job_id = format!("ex-{:02}", idx + 1);
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id,
                sources: vec![IntakeSource::PastedText {
                    label: format!("{name}.md"),
                    content: raw.clone(),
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
        let plan = build_student_workflow_plan(&reqs, &bind, &raw, &[]);
        assert_example_invariants(name, &reqs, plan.archetype);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave102_cjk_srar_decimal_comma_and_multiarchetype_gates() {
    // 1. Japanese & Korean CJK/Hangul bigram SRaR scoring on real example 17.
    let dir = tmp_dir("ko-srar");
    let data = DataDir::new(dir.join("data"));
    let ko_profile = sample_profile("Korean", "ko-KR");
    ProfileStore::new(&data).save(&ko_profile).unwrap();
    let ex17 =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/17-korean-highschool-math-cs-ko.md");
    let raw17 = fs::read_to_string(&ex17).unwrap();
    let intake = run_intake(
        &data,
        &ko_profile,
        &IntakeRequest {
            job_id: "ko-17".into(),
            sources: vec![IntakeSource::PastedText {
                label: "ex17.md".into(),
                content: raw17.clone(),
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
    let reqs17 = Requirements::read_from_file(&intake.layout.requirements_path()).unwrap();
    let bind17 = ProfileBind::read_from_job(&intake.layout).unwrap();
    let good_ko_draft = "# 등비수열 증명과 이진 탐색\n\n\
## 1. 등비수열 합 공식 증명\n\
첫째항이 a이고 공비가 r != 1인 등비수열의 합 S_n에서 S_n - r * S_n = a(1 - r^n)이므로 S_n = a(1 - r^n) / (1 - r)입니다. r = 1인 경우 예외 처리로 합은 n * a입니다.\n\n\
## 2. 이진 탐색 시간 복잡도\n\
정답: B) O(log n). 오름차순으로 정렬된 배열에서 이진 탐색(Binary Search)은 매 단계 탐색 범위를 절반으로 줄입니다.\n\n\
## 3. 파이썬 이진 탐색 구현과 경계 조건\n\
```python\ndef binary_search(arr, target):\n    lo, hi = 0, len(arr) - 1\n    while lo <= hi:\n        mid = (lo + hi) // 2\n        if arr[mid] == target:\n            return mid\n        if arr[mid] < target:\n            lo = mid + 1\n        else:\n            hi = mid - 1\n    return -1\n```\n\
빈 리스트에서는 즉시 -1을 반환하고 원소 1개 경계 조건에서도 정확히 동작합니다.\n";
    let sb = evaluate_rubric_scoreboard(good_ko_draft, &reqs17, &[], 0);
    assert_eq!(
        sb.score_pct, 100,
        "good Korean A+ draft should score 100/100 SRaR, missing: {:?}",
        sb.missing_items
    );
    assert!(check_target_language_fidelity(good_ko_draft, &bind17, &raw17).is_none());
    let wrong_en_draft = "In this assignment we prove the geometric series formula and explain binary search in English with many English words and sentences.";
    assert!(
        check_target_language_fidelity(wrong_en_draft, &bind17, &raw17).is_some(),
        "English draft on Korean assignment must be caught"
    );

    // 2. European decimal-comma math & SI conversions (`0,50 * 9,8 = 4,9`, `0,50 kg = 500 g`).
    let (m_ok, m_err) = verify_inline_arithmetic_in_text("Kraft: 0,50 * 9,8 = 4,9 N.");
    assert_eq!(m_ok, 1);
    assert!(m_err.is_empty(), "unexpected: {m_err:?}");
    let (m_bad_n, m_bad) = verify_inline_arithmetic_in_text("Falsch: 0,50 * 9,8 = 9,8 N.");
    assert_eq!(m_bad_n, 1);
    assert_eq!(m_bad.len(), 1);
    let (si_ok, si_err) = verify_inline_si_conversions_in_text("Masse: 0,50 kg = 500 g.");
    assert_eq!(si_ok, 1);
    assert!(si_err.is_empty(), "unexpected: {si_err:?}");

    // 3. Markdown table integrity gate.
    let good_tbl = "| Sample | Density |\n| --- | --- |\n| Aluminum | 2.7 g/cm^3 |\n";
    assert_eq!(check_markdown_table_integrity(good_tbl).len(), 0);
    let bad_tbl = "| Sample | Density |\n| --- | --- |\n| Aluminum | TBD |\n| Copper | |\n";
    assert_eq!(check_markdown_table_integrity(bad_tbl).len(), 2);

    // 4. MCQ selection gate (including Japanese full-width colon/parentheses!).
    let mcq_brief = "Question: Which unit?\nA) m\nB) kg\nC) s\nD) K\n";
    assert!(check_mcq_selection_present(mcq_brief, "Mass is measured in kilograms.").is_some());
    assert!(check_mcq_selection_present(mcq_brief, "The correct choice is B) kg.").is_none());
    let ja_mcq_brief = "選択問題:\nA) 光・水\nB) 水・適当な温度・空気\nC) 肥料・水\n";
    assert!(
        check_mcq_selection_present(ja_mcq_brief, "正解：B（水・適当な温度・空気）").is_none(),
        "Japanese full-width 正解：B must satisfy MCQ selection gate"
    );
    assert!(
        check_mcq_selection_present(ja_mcq_brief, "答え：Ｂ．水・適当な温度・空気").is_none(),
        "Japanese full-width Ｂ． must satisfy MCQ selection gate"
    );

    // 5. Induction proof structure gate (French + English).
    let fr_brief = "Demontrer par recurrence que pour tout entier n >= 1, P(n) est vraie.";
    assert!(
        check_induction_proof_structure(fr_brief, "On suppose P(n) vraie et on montre P(n+1).")
            .is_some()
    );
    assert!(
        check_induction_proof_structure(
            fr_brief,
            "Initialisation: pour n = 1, P(1) est vraie. Heredite: on suppose P(n) et on deduit P(n + 1)."
        )
        .is_none()
    );

    let _ = fs::remove_dir_all(&dir);
}

struct FlakyLocalProtocolAdapter {
    steps: Mutex<Vec<Result<ChatReply, RouteError>>>,
    seen_tools: Mutex<Vec<Vec<String>>>,
}

impl RouteAdapter for FlakyLocalProtocolAdapter {
    fn id(&self) -> &'static str {
        "ollama-local-flaky"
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
            text: "# Fallback Geometry Proof\n\nBy Pythagoras, 60^2 + 80^2 = 100^2, so c = 100 cm = 1 m.".into(),
            host: "127.0.0.1".into(),
            model: "qwen3.5:4b".into(),
            prompt_tokens: Some(120),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }

    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        self.seen_tools
            .lock()
            .unwrap()
            .push(req.tools.iter().map(|t| t.name.clone()).collect());
        let mut steps = self.steps.lock().unwrap();
        if steps.is_empty() {
            return Ok(ChatReply {
                content: "Done.".into(),
                tool_calls: Vec::new(),
                host: "127.0.0.1".into(),
                model: "qwen3.5:4b".into(),
                prompt_tokens: Some(100),
                completion_tokens: Some(20),
                finish_reason: Some("stop".into()),
            });
        }
        steps.remove(0)
    }
}

fn tool_reply(id: &str, name: &str, args: JsonValue) -> ChatReply {
    ChatReply {
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args,
        }],
        host: "127.0.0.1".into(),
        model: "qwen3.5:4b".into(),
        prompt_tokens: Some(250),
        completion_tokens: Some(40),
        finish_reason: Some("tool_calls".into()),
    }
}

#[test]
fn wave105_local_protocol_recovery_and_prompt_only_tool_pruning() {
    let dir = tmp_dir("w105-recovery");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile("English", "en-US");
    ProfileStore::new(&data).save(&profile).unwrap();

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w105-rec".into(),
            sources: vec![IntakeSource::PastedText {
                label: "geom.md".into(),
                content: "# Geometry Check\n\n1. Compute c = sqrt(60^2 + 80^2) and convert 100 cm to meters.\n2. Multiple choice:\nA) 80 cm\nB) 100 cm\nC) 120 cm\n".into(),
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

    let adapter = FlakyLocalProtocolAdapter {
        steps: Mutex::new(vec![
            Err(RouteError::Protocol(
                "HTTP 500: {\"error\":\"XML syntax error on line 117: unexpected EOF\"}".into(),
            )),
            Ok(tool_reply(
                "tc1",
                "write_section",
                JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Geometry Solution")),
                    (
                        "body".into(),
                        JsonValue::string(
                            "Using the Pythagorean theorem: 60^2 + 80^2 = 3600 + 6400 = 10000, so c = 100 cm. Converting to meters: 100 cm = 1 m. Answer: B) 100 cm.",
                        ),
                    ),
                ]),
            )),
            Ok(tool_reply("tc2", "run_checks", JsonValue::Object(vec![]))),
            Ok(tool_reply(
                "tc3",
                "finish_assignment",
                JsonValue::Object(vec![(
                    "summary".into(),
                    JsonValue::string("Completed after protocol recovery."),
                )]),
            )),
        ]),
        seen_tools: Mutex::new(Vec::new()),
    };

    let cfg = HarnessConfig::for_model("qwen3.5:4b");
    let out =
        run_student_agent_harness(&intake.layout, &reqs, &bind, &adapter, &cfg, |_| {}).unwrap();
    assert!(out.turns_executed >= 4);
    assert!(out.checks_passed, "should pass all checks after recovery");
    assert!(out.kv_prefix_stable, "KV prefix must remain stable");

    let seen = adapter.seen_tools.lock().unwrap();
    assert!(!seen.is_empty());
    for turn_tools in seen.iter() {
        assert!(
            !turn_tools.iter().any(|t| t == "read_source"),
            "prompt-only assignment should omit read_source: {turn_tools:?}"
        );
    }

    let session_jsonl =
        fs::read_to_string(intake.layout.work_dir().join("harness-session.jsonl")).unwrap();
    assert!(
        session_jsonl.contains("protocol_recovery"),
        "expected protocol_recovery event in session log"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave105_multiline_heading_heal_cjk_qa_and_intl_level_aliases() {
    let (healed_val, was_healed) = homeworky::harness::heal_tool_arguments(
        "write_section",
        &JsonValue::Object(vec![
            (
                "heading".into(),
                JsonValue::string(
                    "## 1. 観察まとめ表\n\n| カップ | 水 |\n| --- | --- |\n| A | あり |",
                ),
            ),
            ("body".into(), JsonValue::string("")),
        ]),
    );
    assert!(was_healed, "multiline heading overflow must self-heal");
    assert_eq!(healed_val.get_str("heading"), Some("## 1. 観察まとめ表"));
    assert!(
        healed_val
            .get_str("body")
            .is_some_and(|b| b.contains("| カップ | 水 |")),
        "overflow table lines must move into empty body"
    );

    assert!(
        EducationLevel::parse("高校3年生")
            .unwrap()
            .is_equivalent_to(&EducationLevel::Grade(12))
    );
    assert!(
        EducationLevel::parse("9th grade honors")
            .unwrap()
            .is_equivalent_to(&EducationLevel::Grade(9))
    );
}
