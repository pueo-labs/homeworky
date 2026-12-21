//! Wave 42 regression suite:
//! - Okapi BM25 passage retrieval with length normalization and heading weighting.
//! - `FActScore` atomic claim decomposition and `VeriScore` selective verifiability filter.
//! - Exhaustive numeric grounding (every number normalized and verified) + multi-source union.
//! - Bidirectional negation and directional polarity contradiction detection.
//! - Stage 8 directional polish guard + cache-coherent `sources_digest` hashing stored files.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::adaptive::StageDigestManifest;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::passages::{
    ClaimSupportStatus, decompose_atomic_claims, is_verifiable_claim, retrieve_relevant_passages,
    verify_draft_citation_support,
};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile, ProfileStore};
use homeworky::qa::{PolishEditKind, verify_polish_claim_preservation};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w42-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

fn add_reading(
    work_dir: &std::path::Path,
    sources_path: &std::path::Path,
    id: &str,
    rel_path: &str,
    title: &str,
    body: &str,
) -> SourceRecord {
    let full = work_dir.join(rel_path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir source parent");
    }
    fs::write(&full, body).expect("write source");
    let rec = SourceRecord {
        id: id.into(),
        kind: SourceKind::ProvidedReading,
        title: title.into(),
        url_or_citation: title.into(),
        retrieved_at_epoch_secs: 1,
        route: "local".into(),
        excerpt: body.chars().take(120).collect(),
        stored_path: rel_path.into(),
    };
    append_source_record(sources_path, &rec).expect("append source");
    rec
}

#[test]
fn bm25_ranks_concise_dense_passage_above_bloated_single_mention() {
    let (root, data) = temp_data("bm25");
    let layout = data.job("bm25-job").expect("job");
    layout.create_work_tree().expect("work tree");

    let bloated = format!(
        "# Report\n\n## General Notes\n\n{} aquifer recharge policy\n",
        "municipal zoning overview ".repeat(28)
    );
    let dense = "# Brief\n\n## Aquifer Recharge Policy\n\nAquifer recharge policy sets strict aquifer recharge limits at 240 liters per second [rule].\n";

    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/bloated.md",
        "Bloated Notes",
        &bloated,
    );
    let s2 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S2",
        "research/dense.md",
        "Aquifer Policy",
        dense,
    );

    let hits = retrieve_relevant_passages(
        layout.work_dir(),
        &[s1, s2],
        "aquifer recharge policy limits",
        600,
        true,
    );
    assert_eq!(hits.first().map(|h| h.source_id.as_str()), Some("S2"));
    assert!(hits[0].relevance_score > 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn atomic_decomposition_splits_compound_claims_and_catches_partial_hallucination() {
    let parts = decompose_atomic_claims(
        "Revenue increased by 12% in 2020, and exports dropped 40% in 2021 [S1].",
    );
    assert_eq!(parts.len(), 2);
    assert!(parts[0].contains("[S1]") && parts[1].contains("[S1]"));

    let list_stay = decompose_atomic_claims("Students brought pencils, rulers, and erasers.");
    assert_eq!(list_stay.len(), 1);

    let (root, data) = temp_data("atomic");
    let layout = data.job("atomic-job").expect("job");
    layout.create_work_tree().expect("work");
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/econ.md",
        "Econ",
        "In 2020, regional revenue increased by 12% across manufacturing plants.\n",
    );

    let draft = "In this section, we examine regional trade.\n\
                 Regional revenue increased by 12% in 2020, and exports doubled to 999% in 2021 [S1].\n";
    let report = verify_draft_citation_support(layout.work_dir(), draft, &[s1]);
    assert_eq!(report.total_atomic_claims, 3);
    assert_eq!(report.cited_atomic_claims, 2);
    assert_eq!(report.supported_atomic_claims, 1);
    assert!((report.atomic_precision() - 0.5).abs() < 1e-9);
    assert_eq!(report.unsupported_claims.len(), 1);
    assert_eq!(report.uncited_claims.len(), 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn veriscore_filter_ignores_meta_prose_and_multi_number_checks_all_figures() {
    assert!(!is_verifiable_claim(
        "In this essay, we consider important ideas carefully."
    ));
    assert!(is_verifiable_claim(
        "Catalase activity peaked at 37 C during the 15-minute assay."
    ));

    let (root, data) = temp_data("nums");
    let layout = data.job("num-job").expect("job");
    layout.create_work_tree().expect("work");
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/chem.md",
        "Chem",
        "Observed yield stayed 1200 grams in 2020 with 12 percent moisture.\n",
    );
    let s2 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S2",
        "research/water.md",
        "Water",
        "Flow stabilized at 450 liters per hour after filtration.\n",
    );

    let bad_multi = "In 2020, yield stayed 999 grams [S1].\n";
    let bad_rep =
        verify_draft_citation_support(layout.work_dir(), bad_multi, &[s1.clone(), s2.clone()]);
    assert_eq!(bad_rep.unsupported_claims.len(), 1);
    assert!(bad_rep.unsupported_claims[0].detail.contains("999"));

    let norm_and_union = "Observed yield reached 1,200 grams with 12.0 percent moisture in 2020 while flow reached 450 liters [S1][S2].\n";
    let ok_rep = verify_draft_citation_support(layout.work_dir(), norm_and_union, &[s1, s2]);
    assert!(ok_rep.unsupported_claims.is_empty(), "{ok_rep:?}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn reverse_negation_and_directional_inversion_are_flagged() {
    let (root, data) = temp_data("polarity");
    let layout = data.job("pol-job").expect("job");
    layout.create_work_tree().expect("work");
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/trial.md",
        "Trial",
        "Daily filtration increased turbine efficiency by 18% during spring.\n\
         Surface inspections occur before autumn maintenance shuts down lines.\n",
    );

    let rev_neg = "Daily filtration had no effect on turbine efficiency during spring [S1].\n";
    let rep1 = verify_draft_citation_support(layout.work_dir(), rev_neg, std::slice::from_ref(&s1));
    assert_eq!(
        rep1.unsupported_claims.first().map(|c| c.status),
        Some(ClaimSupportStatus::UnsupportedClaim)
    );

    let dir_flip = "Daily filtration decreased turbine efficiency by 18% during spring [S1].\n\
                    Surface inspections occur after autumn maintenance shuts down lines [S1].\n";
    let rep2 = verify_draft_citation_support(layout.work_dir(), dir_flip, &[s1]);
    assert_eq!(rep2.unsupported_claims.len(), 2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn polish_guard_rejects_directional_flip_and_digest_hashes_stored_files() {
    let (root, data) = temp_data("digest-polish");
    let profile = Profile {
        id: "ana".into(),
        name: "Ana".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w42-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Hydrology Brief\nSummarize watershed data.\n".into(),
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

    let s1 = add_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S1",
        "research/hydro.md",
        "Hydro",
        "Spring runoff increased streamflow by 15% [baseline].\n",
    );
    let d1 = StageDigestManifest::compute(&intake.layout, &intake.requirements);

    fs::write(
        intake.layout.work_dir().join("research/hydro.md"),
        "Spring runoff increased streamflow by 22% after snowmelt [updated].\n",
    )
    .expect("overwrite reading");
    let d2 = StageDigestManifest::compute(&intake.layout, &intake.requirements);
    assert_ne!(d1.sources_digest, d2.sources_digest);

    let before = "Spring runoff increased streamflow by 15% [S1].\n";
    let flipped = "Spring runoff decreased streamflow by 15% [S1].\n";
    let (kind, violations) =
        verify_polish_claim_preservation(before, flipped, intake.layout.work_dir(), &[s1]);
    assert_eq!(kind, PolishEditKind::RejectedPreservedQaDraft);
    assert!(violations.iter().any(|v| v.contains("increase/decrease")));
    let _ = fs::remove_dir_all(&root);
}
