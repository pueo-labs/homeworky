//! Wave 59 unified `v0.6.0` quantitative ablation suite spanning Waves 52 through 58:
//! - Retrieval diversity: MMR vs similarity-blind duplicate crowding under tight budget.
//! - Symbolic SI entailment: `0/5` false positives on exact conversions, `5/5` true catches.
//! - Psychometrics & SRS: BTL ranking, Holm/BH dominance, bootstrap CI, calibration, `FSRS-4.5`.
//! - Synthesis, coherence, tabular OLS regression, and `BibTeX` / `CSL-JSON` export invariants.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::citations::{BibEntry, export_bibtex, export_csl_json};
use homeworky::coherence::{CoherenceKind, audit_document_coherence};
use homeworky::data_checks::{analyze_table, parse_delimited_table};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::passages::{
    mmr_rerank_indices, retrieve_relevant_passages, verify_draft_citation_support,
};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::stats::{
    benjamini_hochberg_fdr, brier_score, btl_win_prob, expected_calibration_error,
    fit_bradley_terry, holm_bonferroni_adjust, paired_bootstrap_mean_diff_ci_95,
};
use homeworky::synthesis::{ConflictKind, build_evidence_matrix};
use homeworky::tutor::{FsrsMemoryState, FsrsRating};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w59-{tag}-{}-{n}", std::process::id()));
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
        url_or_citation: rel.into(),
        retrieved_at_epoch_secs: 1,
        route: "local".into(),
        excerpt: text.chars().take(100).collect(),
        stored_path: rel.into(),
    };
    append_source_record(sources_path, &rec).expect("append");
    rec
}

#[test]
fn ablation_mmr_diversity_beats_greedy_on_unique_sections() {
    let mk = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<HashSet<_>>();
    let rel = [10.0, 9.9, 9.8, 9.0, 8.9];
    let sets = [
        mk(&["grid", "storage", "lithium", "cycle", "fade"]),
        mk(&["grid", "storage", "lithium", "cycle", "loss"]),
        mk(&["grid", "storage", "lithium", "cycle", "drop"]),
        mk(&["grid", "thermal", "runaway", "venting", "valve"]),
        mk(&["grid", "substation", "protection", "relay", "trip"]),
    ];
    let mmr = mmr_rerank_indices(&rel, &sets, 0.70);
    // Top 3 under MMR must cover at least 2 distinct topics (index 0 plus 3 or 4).
    let top3_mmr: HashSet<usize> = mmr.iter().take(3).copied().collect();
    assert!(
        top3_mmr.contains(&3) || top3_mmr.contains(&4),
        "MMR top-3 failed diversity check: {mmr:?}"
    );

    let (root, data) = temp_data("mmr");
    let layout = data.job("ablate-mmr").expect("job");
    layout.create_work_tree().expect("work");
    let doc = "## A1\n\nGrid storage lithium cycle fade limits substation summer peaks cleanly.\n\n\
               ## A2\n\nGrid storage lithium cycle fade limits substation summer peaks locally.\n\n\
               ## A3 Unique\n\nGrid thermal venting relay prevents runaway substation failure early.\n";
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/s1.md",
        "Grid",
        doc,
    );
    let picked = retrieve_relevant_passages(
        layout.work_dir(),
        &[s1],
        "grid storage lithium substation thermal venting relay",
        330,
        true,
    );
    let joined: String = picked
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(joined.contains("venting relay"), "{joined}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ablation_si_entailment_zero_fp_and_full_tp_across_ten_unit_claims() {
    let (root, data) = temp_data("si10");
    let layout = data.job("ablate-si").expect("job");
    layout.create_work_tree().expect("work");
    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/s1.md",
        "Lab",
        "Brine density measured 2.45 g/cm^3 during bench sampling.\n\
         Reagent volume measured 250 mL before mixing.\n\
         Cable span measured 1.5 km along ridge.\n\
         Turbine load averaged 2.5 kW overnight.\n\
         Reaction time lasted 120 min total.\n",
    );
    let valid_five = [
        "Brine density measured 2,450 kg/m^3 during bench sampling [S1].",
        "Reagent volume measured 0.25 L before mixing [S1].",
        "Cable span measured 1,500 m along ridge [S1].",
        "Turbine load averaged 2,500 W overnight [S1].",
        "Reaction time lasted 2 h total [S1].",
    ];
    for c in valid_five {
        let rep = verify_draft_citation_support(layout.work_dir(), c, std::slice::from_ref(&s1));
        assert_eq!(rep.unsupported_claims.len(), 0, "FP on {c}");
    }
    let invalid_five = [
        "Brine density measured 245 kg/m^3 during bench sampling [S1].",
        "Brine density measured 2,450 m/s during bench sampling [S1].",
        "Reagent volume measured 25 L before mixing [S1].",
        "Cable span measured 150 m along ridge [S1].",
        "Reaction time lasted 4 h total [S1].",
    ];
    for c in invalid_five {
        let rep = verify_draft_citation_support(layout.work_dir(), c, std::slice::from_ref(&s1));
        assert_eq!(rep.unsupported_claims.len(), 1, "FN on {c}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ablation_btl_holm_bh_bootstrap_calibration_and_fsrs_invariants() {
    let wins = [(0, 1, 2.0), (1, 2, 2.0), (2, 3, 2.0), (0, 2, 1.0)];
    let btl = fit_bradley_terry(4, &wins);
    assert!(btl[0] > btl[1] && btl[1] > btl[2] && btl[2] > btl[3]);
    assert!(btl_win_prob(btl[0], btl[3]) > 0.80);

    let pvals = [0.005, 0.02, 0.04, 0.25];
    let holm = holm_bonferroni_adjust(&pvals);
    let bh = benjamini_hochberg_fdr(&pvals);
    for i in 0..pvals.len() {
        assert!(holm[i] >= bh[i] - 1e-12 && bh[i] >= pvals[i] - 1e-12);
    }

    let ci = paired_bootstrap_mean_diff_ci_95(&[5.0, 6.0, 4.0, 5.5], &[1.0, 2.0, 1.0, 1.5]);
    assert!(ci.1 > 2.5 && ci.0 > ci.1);

    let outcomes = [true, false, true, false];
    assert!(brier_score(&[0.9, 0.1, 0.9, 0.1], &outcomes) < 0.02);
    assert!(expected_calibration_error(&[0.9, 0.1, 0.9, 0.1], &outcomes, 5) < 0.15);

    let mut cram = FsrsMemoryState::default();
    assert!((cram.retrievability(cram.stability_days) - 0.90).abs() < 1e-12);
    cram.stability_days = 4.0;
    let mut spaced = cram;
    cram.review(FsrsRating::Good, 0.1);
    spaced.review(FsrsRating::Good, 5.0);
    assert!(spaced.stability_days > cram.stability_days);
}

#[test]
fn ablation_evidence_matrix_coherence_csv_ols_and_bibtex_roundtrip() {
    let (root, data) = temp_data("full");
    let profile = Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "ablate-e2e".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content:
                    "Report.\n1. Compare sediment density measurements.\n2. Track tidal flow.\n"
                        .into(),
            }],
            explicit_date: None,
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
        "research/s1.md",
        "Study S1 2024",
        "Sediment density was 2.45 g/cm^3.\n\nTidal flow increased 20% cleanly.",
    );
    let s2 = add_reading(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S2",
        "research/s2.md",
        "Study S2 2025",
        "Sediment density was 2450 kg/m^3.\n\nTidal flow decreased 10% cleanly.",
    );

    let matrix = build_evidence_matrix(
        intake.layout.work_dir(),
        &intake.requirements,
        &[s1.clone(), s2.clone()],
    );
    assert_eq!(matrix.rows[0].conflicts.len(), 0);
    let r1_kinds: Vec<ConflictKind> = matrix.rows[1].conflicts.iter().map(|c| c.kind).collect();
    assert!(r1_kinds.contains(&ConflictKind::DirectionalConflict));

    let clean_doc = "## Intro\nGrid Inverter Array (GIA) runs stably.\n## Limits\nGIA efficiency holds steady.\n";
    let coh_clean = audit_document_coherence(clean_doc);
    assert_eq!(coh_clean.findings.len(), 0);

    let dup = "Turbine blade inspection logs require optical laser alignment before monsoon feeder switching starts.";
    let flawed_doc = format!(
        "## S1\n\n{dup}\n\nThermal surge in ZQV units rose fast.\n\n## S2\n\n{dup}\n\nThermal surge in ZQV units fell slowly.\n"
    );
    let coh_bad = audit_document_coherence(&flawed_doc);
    let bad_kinds: Vec<CoherenceKind> = coh_bad.findings.iter().map(|f| f.kind).collect();
    assert!(bad_kinds.contains(&CoherenceKind::DuplicateParagraph));

    let tbl = parse_delimited_table("x,y\n1,3\n2,5\n3,7\n", ',').expect("csv");
    let stats_rep = analyze_table(&tbl, Some("x"), Some("y"));
    let fit = stats_rep.regression.as_ref().expect("ols");
    assert!((fit.slope - 2.0).abs() < 1e-12 && (fit.r_squared - 1.0).abs() < 1e-12);

    let entries = [
        BibEntry::from_source_record(&s1),
        BibEntry::from_source_record(&s2),
    ];
    assert!(export_bibtex(&entries).contains("@misc{s1_2024_study,"));
    assert_eq!(
        export_csl_json(&entries)
            .as_array()
            .map_or(0, <[homeworky::json::JsonValue]>::len),
        2
    );
    let _ = fs::remove_dir_all(&root);
}
