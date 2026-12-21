//! Wave 58 tests (Issue #29): APA 7, MLA 9, Chicago, IEEE bibliography & in-text formatting,
//! `BibTeX` brace escaping, `CSL-JSON` export, and Stage 9 delivery export wiring.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::citations::{
    BibEntry, CitationStyleKind, export_bibtex, export_csl_json, format_bibliography_entry,
    format_in_text_citation,
};
use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w58-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

#[test]
fn citation_styles_and_bibtex_csl_export_handle_authors_braces_and_urls() {
    let rec = SourceRecord {
        id: "S1".into(),
        kind: SourceKind::AuthorizedWebFetch,
        title: "Solar Microgrid Efficiency {Phase II} 2024".into(),
        url_or_citation: "https://example.org/microgrid-2024".into(),
        retrieved_at_epoch_secs: 1_700_000_000,
        route: "web".into(),
        excerpt: "Peak yield reached 18%.".into(),
        stored_path: "research/s1.md".into(),
    };
    let rec2 = SourceRecord {
        id: "S2".into(),
        kind: SourceKind::ProvidedReading,
        title: "Grid Stability Analysis".into(),
        url_or_citation: "Patel, A. (2023)".into(),
        retrieved_at_epoch_secs: 1_700_000_001,
        route: "local".into(),
        excerpt: "Voltage stayed within nominal band.".into(),
        stored_path: "research/s2.md".into(),
    };
    let entries = [
        BibEntry::from_source_record(&rec),
        BibEntry::from_source_record(&rec2),
    ];

    assert_eq!(entries[0].year.as_deref(), Some("2024"));
    assert_eq!(entries[1].authors, vec!["Patel, A."]);
    assert_eq!(entries[1].year.as_deref(), Some("2023"));

    assert_eq!(
        format_in_text_citation(&entries[1], CitationStyleKind::parse("APA 7"), 2),
        "(Patel, A., 2023)"
    );
    assert_eq!(
        format_in_text_citation(&entries[1], CitationStyleKind::parse("MLA"), 2),
        "(Patel, A.)"
    );
    assert_eq!(
        format_in_text_citation(&entries[1], CitationStyleKind::parse("Chicago"), 2),
        "(Patel, A. 2023)"
    );
    assert_eq!(
        format_in_text_citation(&entries[1], CitationStyleKind::parse("IEEE"), 2),
        "[2]"
    );

    let ieee = format_bibliography_entry(&entries[0], CitationStyleKind::Ieee, 1);
    assert!(ieee.contains("[Online]. Available: https://example.org/microgrid-2024"));
    assert!(
        format_bibliography_entry(&entries[1], CitationStyleKind::Apa7, 2)
            .contains("Patel, A. (2023). Grid Stability Analysis")
    );

    let bib = export_bibtex(&entries);
    assert!(bib.contains("\\{Phase II\\}"), "{bib}");
    assert!(bib.contains("@article{s2_2023_grid,"), "{bib}");
    assert!(bib.contains("url = {https://example.org/microgrid-2024}"));

    let csl = export_csl_json(&entries);
    let arr = csl.as_array().expect("csl array");
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0].get_str("type"), Some("webpage"));
    assert_eq!(arr[1].get_str("type"), Some("article-journal"));
}

#[test]
fn stage9_delivery_writes_bibtex_and_csl_json_beside_deliverable() {
    let (root, data) = temp_data("deliver");
    let profile = Profile {
        id: "p1".into(),
        name: "Sam".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "cite-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "brief.txt".into(),
                content: "Write a sourced brief.\n1. Summarize findings.\n".into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");
    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Hydrology Review 2025".into(),
            url_or_citation: "Rivera, M. (2025)".into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "local".into(),
            excerpt: "Runoff fell 12%.".into(),
            stored_path: "research/s1.md".into(),
        },
    )
    .expect("append");
    fs::create_dir_all(intake.layout.draft_dir()).expect("draft dir");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Findings\nRunoff fell 12% across monitored gauges [S1].\n",
    )
    .expect("draft");

    let delivery = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        None,
        0,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");

    let bib_path = intake.layout.output_dir().join("references.bib");
    let csl_path = intake.layout.output_dir().join("references.csl.json");
    assert!(bib_path.is_file());
    assert!(csl_path.is_file());
    assert!(
        fs::read_to_string(&bib_path)
            .expect("bib")
            .contains("Hydrology Review 2025")
    );
    assert!(
        fs::read_to_string(&delivery.handoff_path)
            .expect("handoff")
            .contains("references.bib")
    );
    let _ = fs::remove_dir_all(&root);
}
