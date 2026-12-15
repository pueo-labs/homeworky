//! Regression fixtures for Wave 17 live multi-model dogfooding findings:
//! - Reasoning tag (`<think>`, `<thought>`) stripping and array content parts
//! - QA fixer gate rejecting citation wiping and word-ceiling bloat
//! - Structural rubric assessment (`Organization & Clarity`) and per-criterion best paragraph evidence
//! - Abbreviation-safe claim sentence splitting (`U.S.`, `Dr.`, `et al.`)
//! - Truthful handoff reporting when stored workspace sources are uncited

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{RubricRating, extract_claims_to_verify, run_qa_stage, should_accept_qa_fix};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
    parse_openai_chat_completion, strip_reasoning_blocks,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w17-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

#[test]
fn strips_thinking_tags_and_handles_array_openai_content_parts() {
    let raw = "<think>\nFirst plan the essay carefully.\n</think>\n\n## Introduction\n\nGreen roofs retain rainfall [S1].";
    assert_eq!(
        strip_reasoning_blocks(raw),
        "## Introduction\n\nGreen roofs retain rainfall [S1]."
    );

    let nested = "<THOUGHT>Internal notes</THOUGHT>Answer: 42.<think>double check</think>";
    assert_eq!(strip_reasoning_blocks(nested), "Answer: 42.");

    let json_reply = r#"{"model":"qwen3.5:27b","choices":[{"message":{"content":"<think>check facts</think>\nFinal paragraph [S1]."},"finish_reason":"stop"}]}"#;
    let parsed = parse_openai_chat_completion(json_reply, "127.0.0.1:11434", "qwen3.5:27b")
        .expect("parse thinking reply");
    assert_eq!(parsed.text, "Final paragraph [S1].");

    let array_reply = r#"{"model":"gpt-4o","choices":[{"message":{"content":[{"type":"text","text":"<think>x</think>Part one."},{"type":"text","text":"Part two."}]},"finish_reason":"stop"}]}"#;
    let parsed_arr =
        parse_openai_chat_completion(array_reply, "127.0.0.1:11434", "gpt-4o").expect("array");
    assert_eq!(parsed_arr.text, "Part one.\nPart two.");
}

struct BadFixJudge(AtomicUsize);
impl RouteAdapter for BadFixJudge {
    fn id(&self) -> &'static str {
        "bad-fix-judge"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let n = self.0.fetch_add(1, Ordering::Relaxed);
        let text = if n == 0 {
            "Critique: Fix: Replace [S1] with made-up author citations."
        } else {
            "## Stormwater Benefits\n\nGreen roofs cut runoff by 75% (Fabricated Study, 2024).\n\n## Cost Trade-Offs\n\nCosts are high (Another Fake Study, 2023).\n"
        };
        Ok(ModelReply {
            text: text.into(),
            host: "127.0.0.1".into(),
            model: "test-judge".into(),
            prompt_tokens: Some(40),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn qa_fix_gate_rejects_citation_wiping_and_word_ceiling_bloat_and_evaluates_structure() {
    let root = temp_root("qa-gate");
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "qa-guard".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Green Roofs\nWrite a 40 to 120 word essay.\n1. Explain stormwater retention.\n2. Weigh retrofit cost.\nRubric:\n| Criterion | Weight |\n| --- | --- |\n| Stormwater Evidence | 40% |\n| Retrofit Cost Trade-Offs | 35% |\n| Organization & Clarity | 25% |\n".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Chapter 4 Stormwater".into(),
            url_or_citation: "chapter-4.txt".into(),
            retrieved_at_epoch_secs: 1_797_357_000,
            route: "user".into(),
            excerpt: "Green roofs retain 45 to 65 percent of annual rainfall.".into(),
            stored_path: "research/reading-01.md".into(),
        },
    )
    .expect("append S1");

    let pre_draft = "## Stormwater Benefits\n\nExtensive sedum green roofs retain 45 to 65 percent of annual rainfall and ease stormwater surge across city drains [S1].\n\n## Cost Trade-Offs\n\nUpfront retrofit reinforcement adds structural expense on older roofs, yet longer roof membrane life offsets drainage maintenance costs over time [S1].\n\n## Recommendation\n\nCities should prioritize flat-roofed schools already due for routine reroofing [S1].\n";
    fs::write(intake.layout.draft_dir().join("full-draft.md"), pre_draft).expect("draft");

    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let judge = BadFixJudge(AtomicUsize::new(0));
    let report = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &bind,
        &judge,
        "test-judge",
        true,
    )
    .expect("qa stage");

    // 1. Pre-fix grounded draft must be preserved verbatim (bad fixer rejected!).
    let saved = fs::read_to_string(intake.layout.draft_dir().join("full-draft.md")).expect("read");
    assert!(
        saved.contains("[S1]"),
        "QA fixer must not strip grounded [S1] citations: {saved}"
    );
    assert!(!saved.contains("Fabricated Study"));
    assert_eq!(report.unused_sources.len(), 0);

    // 2. Evidence rubric criterion (`Stormwater Evidence`) and structural criterion (`Organization & Clarity`) both evaluate to Met.
    let ev = report
        .rubric_assessments
        .iter()
        .find(|r| r.criterion_name.contains("Evidence"))
        .expect("evidence criterion");
    assert_eq!(ev.rating, RubricRating::Met);
    assert!(ev.evidence.contains("grounded source(s) cited"));

    let org = report
        .rubric_assessments
        .iter()
        .find(|r| r.criterion_name.contains("Organization"))
        .expect("org criterion");
    assert_eq!(org.rating, RubricRating::Met);
    assert!(org.evidence.contains("heading(s)"));

    // 3. Content rubric criterion `Retrofit Cost Trade-Offs` must cite the Cost paragraph, not Paragraph 1!
    let cost = report
        .rubric_assessments
        .iter()
        .find(|r| r.criterion_name.contains("Cost"))
        .expect("cost criterion");
    assert!(
        cost.evidence.contains("Upfront retrofit"),
        "expected cost paragraph evidence, got: {}",
        cost.evidence
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn qa_fix_word_budget_guards_and_header_slot_filter() {
    let root = temp_root("qa-bounds");
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "qa-bounds".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 40 to 120 word essay on green roofs.".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    let valid_ids: HashSet<String> = ["S1".to_owned()].into_iter().collect();
    let baseline = format!("{} [S1]", "green roof benefit ".repeat(20));
    let bloated = format!("{} [S1]", "word ".repeat(200));
    assert!(!should_accept_qa_fix(
        &baseline,
        &bloated,
        &intake.requirements,
        &valid_ids
    ));
    let collapsed = "Too short [S1].";
    assert!(!should_accept_qa_fix(
        &baseline,
        collapsed,
        &intake.requirements,
        &valid_ids
    ));

    assert!(homeworky::drafting::is_header_slot_section(
        "Name: [Your Name]"
    ));
    assert!(homeworky::drafting::is_header_slot_section("Date: [Date]"));
    assert!(homeworky::drafting::is_header_slot_section(
        "Student Header"
    ));
    assert!(!homeworky::drafting::is_header_slot_section(
        "Stormwater Benefits"
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claim_extractor_preserves_abbreviations_and_handoff_warns_when_zero_sources_cited() {
    let text = "A report by the U.S. Green Building Council (2021) and Dr. Smith et al. (2020) found costs of $20 per square foot [S1]. Next sentence cites 45 percent retention [S1].";
    let claims = extract_claims_to_verify(text);
    assert_eq!(
        claims.len(),
        2,
        "must not split inside U.S. or Dr. or et al.: {claims:?}"
    );
    assert!(claims[0].statement.contains("U.S. Green Building Council"));
    assert_eq!(claims[0].source_ids, vec!["S1".to_owned()]);

    // Deliver with stored sources in sources.jsonl but 0 cited in draft -> handoff must warn honestly.
    let root = temp_root("handoff-uncited");
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "uncited-check".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Write a 20 to 80 word summary on rain gardens.".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Rain Garden Guide".into(),
            url_or_citation: "guide.txt".into(),
            retrieved_at_epoch_secs: 1_797_357_000,
            route: "user".into(),
            excerpt: "Rain gardens absorb runoff.".into(),
            stored_path: "research/reading-01.md".into(),
        },
    )
    .expect("S1");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Summary\n\nRain gardens filter neighborhood stormwater cleanly into native soils without citing stored notes.\n",
    )
    .expect("draft");

    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let qa = homeworky::qa::QaReport {
        schema_version: 1,
        job_id: "uncited-check".into(),
        word_count: 16,
        estimated_pages: 1,
        length_ok: true,
        unresolved_citations: Vec::new(),
        unused_sources: vec!["S1".into()],
        missing_headings: Vec::new(),
        header_fields_ok: true,
        stock_phrasing_hits: Vec::new(),
        rubric_assessments: Vec::new(),
        claims_to_verify: Vec::new(),
        level_plausibility_note: "ok".into(),
        deterministic_ok: true,
    };
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        Some(&qa),
        0,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");

    let handoff = fs::read_to_string(intake.layout.handoff_path()).expect("handoff");
    assert!(
        handoff.contains("0 of 1 stored source record(s) cited"),
        "handoff must honestly report 0 cited sources: {handoff}"
    );
    assert!(
        handoff.contains("None of the 1 stored source record(s)"),
        "handoff review section must warn when 0 sources are cited: {handoff}"
    );

    let _ = fs::remove_dir_all(&root);
}
