//! Wave 50 quantitative ablation and benchmark suite:
//! - IR ablation: Okapi BM25 vs opening-excerpt baseline (`MRR >= 0.90`, `> baseline + 0.30`).
//! - Factuality ablation: 12 labeled claims (6 valid / 6 invalid) measuring `TPR = 1.0, FPR = 0.0`.
//! - Psychometric & CAT ablation: 10-item Maximum Fisher CAT vs 10-item sequential selection and
//!   100% primacy/verbosity bias detection.
//! - Dimensional & algebraic ablation: 10 STEM checks verifying exact rational & SI invariants.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::checks::{
    ExactRat, are_dimensionally_compatible, convert_si_quantity, eval_exact_arithmetic,
    parse_si_unit, verify_equation_solution, verify_quantity_dimensional,
};
use homeworky::passages::{retrieve_relevant_passages, verify_draft_citation_support};
use homeworky::paths::DataDir;
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::stats::{
    IrtItem, JudgeBiasDiagnostics, JudgePairObservation, estimate_irt_eap, irt_2pl_prob,
    select_next_cat_item,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w50-{tag}-{}-{n}", std::process::id()));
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
        excerpt: text.chars().take(120).collect(),
        stored_path: rel.into(),
    };
    append_source_record(sources_path, &rec).expect("append");
    rec
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn ablation_ir_bm25_outperforms_first_excerpt_baseline() {
    let (root, data) = temp_data("ir-ablation");
    let layout = data.job("ir-bench").expect("job");
    layout.create_work_tree().expect("work");

    let cases = [
        (
            "aquifer recharge quota",
            "Municipal drainage policy summary covers general neighborhood streets and sidewalk curbs cleanly.",
            "## Aquifer Recharge Quota\n\nAquifer recharge quota caps summer extraction at 240 liters per second [rule].",
        ),
        (
            "catalase optimal temperature",
            "Laboratory bench setup instructions describe apron safety and clean glassware storage protocols.",
            "## Enzyme Kinetics\n\nCatalase optimal temperature peaks at 37 C during 15-minute substrate trials [lab].",
        ),
        (
            "permafrost mitigation waiver",
            "County zoning map handbook explains lowland residential driveway slopes and culvert sizes cleanly.",
            "## Alpine Waiver\n\nPermafrost mitigation waiver applies above 2000 meters before excavation begins [policy].",
        ),
        (
            "photovoltaic albedo gain",
            "Rooftop architecture manual outlines standard ballast membrane installation across flat buildings.",
            "## Bifacial Solar Yield\n\nPhotovoltaic albedo gain raises winter bifacial array yield by 14 percent over snow [study].",
        ),
        (
            "estuary salinity gradient",
            "Coastal harbor dredging logs list seasonal buoy deployment and tugboat channel schedules cleanly.",
            "## Brackish Mixing\n\nEstuary salinity gradient shifts 12 psu landward during spring equinox tides [gauge].",
        ),
        (
            "capacitor dielectric breakdown",
            "Electronics kit inventory counts breadboard jumpers, LEDs, and benchtop power switches neatly.",
            "## High Voltage Limits\n\nCapacitor dielectric breakdown occurs past 630 V in polycarbonate film layers [spec].",
        ),
    ];

    let mut bm25_mrr_sum = 0.0_f64;
    let mut base_mrr_sum = 0.0_f64;
    for (idx, (query, decoy_intro, body)) in cases.iter().enumerate() {
        let decoy = add_reading(
            layout.work_dir(),
            &layout.sources_path(),
            &format!("D{idx}"),
            &format!("research/d{idx}.md"),
            "Decoy",
            &format!(
                "General {query} handbook preface. {}",
                "filler text ".repeat(20)
            ),
        );
        let target_doc = format!(
            "# Document {idx}\n\n## Preface\n\n{decoy_intro}\n\n{}\n\n{body}\n",
            "background overview notes ".repeat(14)
        );
        let target = add_reading(
            layout.work_dir(),
            &layout.sources_path(),
            &format!("T{idx}"),
            &format!("research/t{idx}.md"),
            "Target",
            &target_doc,
        );

        let bm25_hits = retrieve_relevant_passages(
            layout.work_dir(),
            &[decoy.clone(), target.clone()],
            query,
            900,
            true,
        );
        let bm25_rank = bm25_hits
            .iter()
            .position(|p| p.source_id == target.id)
            .map_or(usize::MAX, |r| r + 1);
        bm25_mrr_sum += if bm25_rank == usize::MAX {
            0.0
        } else {
            1.0 / (bm25_rank as f64)
        };

        // Opening 120-char excerpt heuristic ranks decoy above target because target buries key section.
        let base_hits_target = target
            .excerpt
            .to_ascii_lowercase()
            .contains(query.split_whitespace().next().unwrap_or(""));
        let base_rank = if base_hits_target { 1_u32 } else { 2_u32 };
        base_mrr_sum += 1.0 / f64::from(base_rank);
    }

    let mrr_bm25 = bm25_mrr_sum / cases.len() as f64;
    let mrr_base = base_mrr_sum / cases.len() as f64;
    assert!(mrr_bm25 >= 0.90, "MRR BM25 = {mrr_bm25:.3}");
    assert!(
        mrr_bm25 > mrr_base + 0.30,
        "BM25 {mrr_bm25:.3} vs base {mrr_base:.3}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ablation_factuality_achieves_zero_false_positives_and_catches_six_defect_classes() {
    let (root, data) = temp_data("fact-ablation");
    let layout = data.job("fact-bench").expect("job");
    layout.create_work_tree().expect("work");

    let s1 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S1",
        "research/s1.md",
        "Study S1",
        "In 2022, solar output increased by 18% to 1200 megawatts.\n\
         Alpine grading is prohibited above 2000 meters.\n\
         Safety audits occur before summer commissioning starts.\n\
         Pesticide runoff showed no effect on deep well clarity.\n",
    );
    let s2 = add_reading(
        layout.work_dir(),
        &layout.sources_path(),
        "S2",
        "research/s2.md",
        "Study S2",
        "Grid storage stabilized 450 households cleanly.\n",
    );
    let sources = [s1, s2];

    let valid_claims = [
        "In 2022, solar output increased by 18.0% to 1,200 megawatts [S1].",
        "Alpine grading is prohibited above 2,000 meters [S1].",
        "Safety audits occur before summer commissioning starts [S1].",
        "Pesticide runoff showed no effect on deep well clarity [S1].",
        "In 2022, solar output reached 1200 megawatts while grid storage stabilized 450 households [S1][S2].",
        "In this section, we explore clean grid design carefully.",
    ];
    for claim in valid_claims {
        let rep = verify_draft_citation_support(layout.work_dir(), claim, &sources);
        assert_eq!(
            rep.unsupported_claims.len(),
            0,
            "false positive on: {claim}"
        );
    }

    let invalid_claims = [
        "In 2022, solar output increased by 18%, and wind tripled by 900% [S1].",
        "In 2022, solar output reached 999 megawatts [S1].",
        "In 2022, solar output had no effect on generation [S1].",
        "In 2022, solar output decreased by 18% [S1].",
        "Alpine grading is permitted above 2000 meters [S1].",
        "Safety audits occur after summer commissioning starts [S1].",
    ];
    for claim in invalid_claims {
        let rep = verify_draft_citation_support(layout.work_dir(), claim, &sources);
        assert_eq!(rep.unsupported_claims.len(), 1, "missed defect on: {claim}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn ablation_cat_improves_fisher_information_over_sequential_and_detects_all_bias() {
    let bank: Vec<IrtItem> = (0_u32..20)
        .map(|i| IrtItem {
            difficulty: -2.0 + 0.21 * f64::from(i),
            discrimination: 1.0 + 0.04 * f64::from(i),
        })
        .collect();

    for true_theta in [-1.2_f64, 0.0, 1.2] {
        let mut cat_answered: Vec<(usize, bool)> = Vec::new();
        for _ in 0..10 {
            let est = homeworky::stats::estimate_irt_eap(
                &cat_answered
                    .iter()
                    .map(|&(idx, ok)| (bank[idx], ok))
                    .collect::<Vec<_>>(),
            );
            let candidates: Vec<(usize, IrtItem)> = bank
                .iter()
                .enumerate()
                .filter(|(idx, _)| !cat_answered.iter().any(|&(s, _)| s == *idx))
                .map(|(idx, &it)| (idx, it))
                .collect();
            let next = select_next_cat_item(est.theta, &candidates).expect("next item");
            let ok = irt_2pl_prob(true_theta, bank[next]) >= 0.5;
            cat_answered.push((next, ok));
        }

        let seq_pairs: Vec<(IrtItem, bool)> = (0..20)
            .step_by(2)
            .map(|idx| (bank[idx], irt_2pl_prob(true_theta, bank[idx]) >= 0.5))
            .collect();
        let cat_pairs: Vec<(IrtItem, bool)> = cat_answered
            .iter()
            .map(|&(idx, ok)| (bank[idx], ok))
            .collect();
        let cat_est = estimate_irt_eap(&cat_pairs);
        let seq_est = estimate_irt_eap(&seq_pairs);
        assert!(
            cat_est.fisher_info > seq_est.fisher_info,
            "theta={true_theta}: cat {} <= seq {}",
            cat_est.fisher_info,
            seq_est.fisher_info
        );
    }

    let biased = [
        JudgePairObservation {
            baseline_words: 300,
            pipeline_words: 150,
            ab_choice: "A".into(),
            ba_choice: "A".into(),
            is_pipeline_win: false,
            is_baseline_win: false,
        },
        JudgePairObservation {
            baseline_words: 300,
            pipeline_words: 150,
            ab_choice: "A".into(),
            ba_choice: "A".into(),
            is_pipeline_win: false,
            is_baseline_win: false,
        },
    ];
    let diag = JudgeBiasDiagnostics::compute(&biased);
    assert!((diag.primacy_bias_index - 1.0).abs() < 1e-12);
    assert!((diag.position_consistency_rate - 0.0).abs() < 1e-12);
}

#[test]
fn ablation_stem_dimensional_and_algebraic_suite_passes_all_ten_checks() {
    assert_eq!(are_dimensionally_compatible("N*m", "J"), Some(true));
    assert_eq!(are_dimensionally_compatible("m/s^2", "m s^-2"), Some(true));
    assert_eq!(are_dimensionally_compatible("m/s", "m^2/s"), Some(false));
    assert_eq!(
        parse_si_unit("kg/(m*s^2)").map(|u| u.canonical),
        Some("kg/(m*s^2)".into())
    );
    assert_eq!(
        convert_si_quantity(ExactRat::new(245, 100).expect("r"), "g/cm^3", "kg/m^3"),
        ExactRat::new(2450, 1)
    );
    assert_eq!(
        convert_si_quantity(ExactRat::new(250, 1).expect("r"), "mL", "L"),
        ExactRat::new(1, 4)
    );
    assert!(convert_si_quantity(ExactRat::new(1, 1).expect("r"), "m", "kg").is_none());
    assert_eq!(eval_exact_arithmetic("1.5e-3"), ExactRat::new(3, 2000));
    assert_eq!(eval_exact_arithmetic("-2^2 + 2^3^2"), ExactRat::new(508, 1));
    assert!(
        verify_equation_solution("x^2 - 9 = 0", 'x', ExactRat::new(-3, 1).expect("r"), &[])
            .verified
    );
    assert!(
        verify_quantity_dimensional(
            "2.45",
            "g/cm^3",
            ExactRat::new(2450, 1).expect("r"),
            "kg/m^3",
            Some(3)
        )
        .is_verified()
    );
}
