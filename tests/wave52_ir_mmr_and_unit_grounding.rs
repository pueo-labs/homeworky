//! Wave 52 tests: BM25+ length-floor normalization, Maximal Marginal Relevance (MMR)
//! deduplication in retrieval, and cross-module SI-unit-aware factuality grounding.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::passages::{
    extract_si_quantities, mmr_rerank_indices, retrieve_relevant_passages,
    verify_draft_citation_support,
};
use homeworky::paths::DataDir;
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w52-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

fn add_reading(
    work_dir: &std::path::Path,
    sources_path: &std::path::Path,
    id: &str,
    rel: &str,
    title: &str,
    text: &str,
) -> SourceRecord {
    let full = work_dir.join(rel);
    if let Some(p) = full.parent() {
        fs::create_dir_all(p).expect("mkdir parent");
    }
    fs::write(&full, text).expect("write");
    let rec = SourceRecord {
        id: id.into(),
        kind: SourceKind::ProvidedReading,
        title: title.into(),
        url_or_citation: title.into(),
        retrieved_at_epoch_secs: 1,
        route: "local".into(),
        excerpt: text.chars().take(100).collect(),
        stored_path: rel.into(),
    };
    append_source_record(sources_path, &rec).expect("append");
    rec
}

#[test]
fn bm25_plus_preserves_long_document_recall_over_short_decoy() {
    let (root, data) = temp_data("bm25plus");
    let layout = data.job("w52-bm25plus").expect("job");
    layout.create_work_tree().expect("work");

    // Long technical manual mentions the exact query term once amidst extensive methodology.
    let long_doc = format!(
        "## Field Protocol\n\n{}\n\nCatalase kinetics stabilize near 37 C during phosphate buffer titration [trial].\n",
        "procedural calibration checklist note ".repeat(45)
    );
    let decoy_doc = "General laboratory notebook mentions general buffer storage cleanly.\n";
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/long.md",
        "Protocol",
        &long_doc,
    );
    let s2 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S2",
        "research/decoy.md",
        "Notebook",
        decoy_doc,
    );

    let hits = retrieve_relevant_passages(
        layout.work_dir(),
        &[s2, s1],
        "catalase titration buffer kinetics",
        700,
        true,
    );
    assert_eq!(hits[0].source_id, "S1");
    assert!(hits[0].relevance_score > 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mmr_rerank_suppresses_near_duplicates_and_boosts_section_diversity() {
    let rel = [10.0, 9.8, 9.7, 9.1];
    let mk = |words: &[&str]| {
        words
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<HashSet<_>>()
    };
    let sets = [
        mk(&["turbine", "blade", "fatigue", "cycle", "limit"]),
        mk(&["turbine", "blade", "fatigue", "cycle", "warning"]),
        mk(&["turbine", "blade", "fatigue", "cycle", "check"]),
        mk(&["turbine", "offshore", "corrosion", "cathodic", "anode"]),
    ];
    let order = mmr_rerank_indices(&rel, &sets, 0.70);
    assert_eq!(order.len(), 4);
    assert_eq!(order[0], 0);
    // Diverse offshore cathodic-anode item outranks the third near-identical fatigue variant.
    let pos_diverse = order.iter().position(|&i| i == 3).expect("diverse idx");
    let pos_dup = order.iter().position(|&i| i == 2).expect("dup idx");
    assert!(pos_diverse < pos_dup, "MMR order was {order:?}");

    let (root, data) = temp_data("mmr-budget");
    let layout = data.job("w52-mmr").expect("job");
    layout.create_work_tree().expect("work");
    let body = "## P1\n\nSolar thermal array efficiency peaks in summer months cleanly.\n\n\
                ## P2\n\nSolar thermal array efficiency peaks in summer months locally.\n\n\
                ## P3\n\nSolar thermal array efficiency peaks in summer months daily.\n\n\
                ## P4 Exception\n\nSolar thermal array storage requires winter frost bypass valves [rule].\n";
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/s1.md",
        "Manual",
        body,
    );
    let hits = retrieve_relevant_passages(
        layout.work_dir(),
        &[s1],
        "solar thermal array summer winter frost bypass",
        380,
        true,
    );
    assert!(hits.len() >= 2, "expected multiple passages under budget");
    let combined: String = hits
        .iter()
        .map(|h| h.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(combined.contains("frost bypass"), "missed diverse chunk");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn si_unit_aware_factuality_accepts_exact_conversions_and_rejects_wrong_ones() {
    let pairs = extract_si_quantities("Density is 2.45 g/cm^3 (250 mL sample over 1.5 km).");
    assert_eq!(pairs.len(), 3, "extracted pairs: {pairs:?}");

    let (root, data) = temp_data("si-fact");
    let layout = data.job("w52-si").expect("job");
    layout.create_work_tree().expect("work");
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/lab.md",
        "Lab Measurements",
        "Rock density measured 2.45 g/cm^3 in the field.\n\
         Titration volume measured 250 mL at benchtop.\n\
         Transect length spanned 1.5 km north to south.\n\
         Pump electrical power reached 2.5 kW over 120 min.\n",
    );
    let s2 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S2",
        "research/sensor.md",
        "Sensor Log",
        "Shutter response time measured 500 ms cleanly.\n",
    );
    let sources = [s1, s2];

    for ok_claim in [
        "Rock density measured 2,450 kg/m^3 in the field [S1].",
        "Titration volume measured 0.25 L at benchtop [S1].",
        "Transect length spanned 1,500 m north to south [S1].",
        "Pump electrical power reached 2,500 W over 2 h [S1].",
        "Rock density measured 2,450 kg/m^3 while shutter response time measured 0.5 s [S1][S2].",
    ] {
        let rep = verify_draft_citation_support(layout.work_dir(), ok_claim, &sources);
        assert_eq!(
            rep.unsupported_claims.len(),
            0,
            "false positive on {ok_claim}: {:?}",
            rep.unsupported_claims
        );
    }

    for bad_claim in [
        "Rock density measured 245 kg/m^3 in the field [S1].",
        "Rock density measured 2,450 m/s in the field [S1].",
        "Titration volume measured 0.025 L at benchtop [S1].",
        "Titration volume measured 25 L at benchtop [S1].",
    ] {
        let rep = verify_draft_citation_support(layout.work_dir(), bad_claim, &sources);
        assert_eq!(
            rep.unsupported_claims.len(),
            1,
            "expected defect catch on {bad_claim}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}
