//! Wave 76 regression tests covering Issues #35 (section-scoped `EditSet`) and #36 (Claim Check Sheet).
#![allow(clippy::too_many_lines)]

use std::fs;

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver_with_gaps};
use homeworky::drafting::recommended_outline_section_cap;
use homeworky::edits::{EditOp, EditSet, IndexedDocument, ParagraphEdit};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json;
use homeworky::passages::{
    ClaimSupportStatus, bounded_unicode_excerpt, build_claim_check_sheet, read_claim_check_sheet,
    verify_draft_citation_support,
};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{run_polish_stage, run_qa_stage, try_structured_edit_pass};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::Requirements;
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

struct EditSetMockAdapter {
    response: String,
}

impl RouteAdapter for EditSetMockAdapter {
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
            text: self.response.clone(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(400),
            completion_tokens: Some(60),
            finish_reason: Some("stop".into()),
        })
    }
}

fn temp_data_dir(tag: &str) -> DataDir {
    let root = std::env::temp_dir().join(format!(
        "homeworky-wave76-{tag}-{}-{}",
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
        name: "Morgan Patel".into(),
        level: EducationLevel::parse(level).expect("level"),
        language: "English".into(),
        location: Some("Austin, TX, USA".into()),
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
fn issue35_edit_set_preserves_6000_word_draft_and_fenced_headings() {
    let data = temp_data_dir("issue35");
    let profile = seed_profile(&data, "phd", "PhD");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "long-paper".into(),
            sources: vec![IntakeSource::PastedText {
                label: "Review".into(),
                content: "Write a 6000 word literature review on distributed consensus.\n1. Protocols.\n2. Benchmarks."
                    .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");

    // Outline section cap scales cleanly beyond 5 for 6,000-word papers.
    assert!(recommended_outline_section_cap(&intake.requirements) >= 8);

    // Construct a ~6,000-word draft with a fenced code block containing `## not a heading`.
    let big_para = "Consensus protocols guarantee linearizable state replication across asynchronous networks when quorum intersections hold strictly. ".repeat(120);
    let draft = format!(
        "# Distributed Consensus\n\n## Protocols\n\nIn today's fast-paced world, Raft separates leader election from log replication.\n\n```python\n## not a real markdown heading\ndef quorum(n):\n    return n // 2 + 1\n```\n\n{big_para}\n\n## Benchmarks\n\n{big_para}\n\n{big_para}\n"
    );
    let indexed = IndexedDocument::parse(&draft);
    assert_eq!(indexed.section_headings(), vec!["Protocols", "Benchmarks"]);
    assert!(indexed.paragraph_count() >= 5);
    assert!(
        indexed
            .render_section_numbered("Protocols")
            .expect("section")
            .contains("[P1]")
    );

    // Exact-ID ladder rejects unknown IDs cleanly.
    let bad_set = EditSet {
        edits: vec![ParagraphEdit {
            id: "P999".into(),
            op: EditOp::Replace,
            text: "nope".into(),
        }],
    };
    assert!(bad_set.apply_exact(&indexed).is_err());

    // Long draft (> 1,200 words) runs polish via compact EditSet without truncating ~6,000 words!
    fs::write(intake.layout.draft_dir().join("full-draft.md"), &draft).expect("seed draft");
    fs::write(intake.layout.sources_path(), "").expect("empty sources");
    let adapter = EditSetMockAdapter {
        response: r#"{"edits":[{"id":"P1","op":"replace","text":"Raft separates leader election from log replication cleanly."}]}"#.into(),
    };
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let polish = run_polish_stage(&intake.layout, &bind, &adapter, "local-writer").expect("polish");
    assert!(polish.accepted);
    let final_draft =
        fs::read_to_string(intake.layout.draft_dir().join("full-draft.md")).expect("final draft");
    assert!(final_draft.contains("Raft separates leader election from log replication cleanly."));
    assert!(!final_draft.contains("In today's fast-paced world"));
    // Full ~5,000+ words survived intact!
    assert!(
        homeworky::helpers::count_words(&final_draft) > 4_000,
        "long draft must survive EditSet polish intact"
    );
    assert!(
        intake
            .layout
            .draft_dir()
            .join("edits-polish.json")
            .is_file()
    );

    // Direct structured edit pass returns None cleanly on malformed JSON (fallback trigger).
    let bad_adapter = EditSetMockAdapter {
        response: "not json at all".into(),
    };
    let fallback = try_structured_edit_pass(
        &intake.layout,
        "refine",
        &bad_adapter,
        "local-writer",
        "Refine wording.",
        "",
        &draft,
        0.1,
        500,
    )
    .expect("no hard error");
    assert!(fallback.is_none());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn issue36_claim_check_sheet_preserves_locators_deduplicates_and_renders_in_handoff() {
    let data = temp_data_dir("issue36");
    let profile = seed_profile(&data, "u1", "10th grade honors");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "claim-sheet".into(),
            sources: vec![IntakeSource::PastedText {
                label: "Lab".into(),
                content:
                    "Write a lab summary explaining aluminum density.\n1. Density calculation."
                        .into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .expect("intake");

    // Store a real primary source file in work/research/s1.md.
    fs::create_dir_all(intake.layout.research_dir()).expect("research dir");
    fs::write(
        intake.layout.work_dir().join("research/s1.md"),
        "# Lab Manual\n\nAluminum has a reference density of 2.70 g/cm^3 at 20 C and an atomic mass of 26.98 u.\n",
    )
    .expect("write s1");
    let rec = SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Chemistry Lab Manual".into(),
        url_or_citation: "lab-manual.md".into(),
        retrieved_at_epoch_secs: 1_700_000_000,
        route: "provided".into(),
        excerpt: "Aluminum has a reference density of 2.70 g/cm^3.".into(),
        stored_path: "research/s1.md".into(),
    };
    append_source_record(&intake.layout.sources_path(), &rec).expect("append source");

    // Draft has ONE supported claim and ONE unsupported claim (wrong number 9.99).
    let draft = "# Lab Summary\n\n## Density\n\nAluminum has a reference density of 2.70 g/cm^3 at 20 C [S1]. Aluminum melts at 9999 C under standard pressure [S1].\n";
    fs::write(intake.layout.draft_dir().join("full-draft.md"), draft).expect("seed draft");

    // 1. Direct ALCE audit preserves matched_locator on supported claims.
    let audit =
        verify_draft_citation_support(intake.layout.work_dir(), draft, std::slice::from_ref(&rec));
    assert_eq!(audit.supported_claims, 1);
    assert_eq!(audit.supported_claim_audits.len(), 1);
    assert!(
        audit.supported_claim_audits[0].matched_locator.is_some(),
        "supported claim must keep its matched_locator"
    );

    // 2. Claim Check Sheet deduplicates, resolves excerpts, and sorts unsupported FIRST.
    let sheet = build_claim_check_sheet(intake.layout.work_dir(), &audit, &[rec]);
    assert_eq!(sheet.len(), 2);
    assert_eq!(sheet[0].status, ClaimSupportStatus::UnsupportedClaim);
    assert_eq!(sheet[1].status, ClaimSupportStatus::Supported);
    assert_eq!(
        sheet[1].source_title.as_deref(),
        Some("Chemistry Lab Manual")
    );
    assert!(
        sheet[1]
            .matched_excerpt
            .as_deref()
            .is_some_and(|e| e.contains("2.70 g/cm^3"))
    );

    // 3. CJK-safe excerpt truncation never panics on multi-byte characters.
    let cjk = "日本語のテキスト検証テスト".repeat(40);
    let cut = bounded_unicode_excerpt(&cjk, 30);
    assert!(cut.ends_with("..."));
    assert!(cut.chars().count() <= 30);

    // 4. Full QA stage + delivery deduplicates claims_to_verify and renders table in handoff.md!
    let judge = EditSetMockAdapter {
        response: "Draft covers density calculation; verify melting point.".into(),
    };
    let reqs = Requirements::read_from_file(&intake.layout.requirements_path()).expect("reqs");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let qa = run_qa_stage(&intake.layout, &reqs, &bind, &judge, "judge-m", false).expect("qa");
    // Exactly 2 distinct claims (NOT doubled to 3 or 4!).
    assert_eq!(
        qa.claims_to_verify.len(),
        2,
        "claims must not be double-counted: {:?}",
        qa.claims_to_verify
    );

    let persisted_sheet = read_claim_check_sheet(&intake.layout);
    assert_eq!(persisted_sheet.len(), 2);
    let cs_raw = fs::read_to_string(intake.layout.notes_dir().join("citation-support.json"))
        .expect("citation-support.json");
    let cs_json = json::parse(&cs_raw).expect("parse citation-support");
    assert!(cs_json.get("claim_check_sheet").is_some());

    let delivery = run_voice_and_deliver_with_gaps(
        &intake.layout,
        &reqs,
        &bind,
        Some(&qa),
        0,
        &[],
        &VoiceOptions::default(),
    )
    .expect("deliver");
    let handoff = fs::read_to_string(&delivery.handoff_path).expect("handoff.md");
    assert!(handoff.contains("## Claims to check"));
    assert!(handoff.contains("Chemistry Lab Manual"));
    assert!(handoff.contains("2.70 g/cm^3"));
    assert!(handoff.contains("| unsupported |"));
    assert!(handoff.contains("| matched |"));
    assert!(handoff.contains("not formal verification"));

    let _ = fs::remove_dir_all(data.root());
}
