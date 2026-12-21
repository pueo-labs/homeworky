//! Wave 43 regression suite:
//! - Exact two-sided binomial sign test, Wilson 95% CI, Cohen's kappa, and Krippendorff's
//!   alpha (nominal & ordinal with `None` missingness).
//! - `EvalReport::diagnostics()` primacy bias & verbosity bias detection.
//! - Verbosity-neutral, stock-phrasing-aware deterministic scoring and position-consistent
//!   pairwise judge selection in Stage 4 (`run_build_stage`).

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::drafting::{WriterRoute, run_build_stage, score_candidate_deterministic};
use homeworky::eval::{BlindVerdict, EvalReport, FixtureEvalResult};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::stats::{
    cohens_kappa, exact_binomial_two_sided_p, krippendorff_alpha_nominal,
    krippendorff_alpha_ordinal, wilson_ci_95,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w43-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

struct MockWriter {
    id: &'static str,
    body: &'static str,
}

impl RouteAdapter for MockWriter {
    fn id(&self) -> &'static str {
        self.id
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: self.body.to_owned(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

struct AlwaysFirstJudge;

impl RouteAdapter for AlwaysFirstJudge {
    fn id(&self) -> &'static str {
        "biased-judge"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "WINNER: A".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(30),
            completion_tokens: Some(4),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn binomial_sign_test_wilson_ci_and_inter_rater_reliability_match_textbook_values() {
    assert!((exact_binomial_two_sided_p(10, 10) - (2.0 / 1024.0)).abs() < 1e-12);
    assert!((exact_binomial_two_sided_p(5, 10) - 1.0).abs() < 1e-12);
    assert!((exact_binomial_two_sided_p(0, 0) - 1.0).abs() < 1e-12);

    assert_eq!(wilson_ci_95(0, 0), (0.0, 1.0));
    let (lo, hi) = wilson_ci_95(8, 10);
    assert!(lo > 0.45 && lo < 0.8 && hi > 0.8 && hi < 0.99);

    let perfect = vec![(0, 0), (1, 1), (2, 2), (0, 0)];
    assert!((cohens_kappa(&perfect, 3) - 1.0).abs() < 1e-12);
    let chance = vec![(0, 0), (0, 1), (1, 0), (1, 1)];
    assert!(cohens_kappa(&chance, 2).abs() < 1e-12);
    let opposite = vec![(0, 1), (1, 0), (0, 1), (1, 0)];
    assert!(cohens_kappa(&opposite, 2) < 0.0);

    let nom_perfect = vec![
        vec![Some(0), Some(0), Some(0)],
        vec![Some(1), Some(1), None],
        vec![Some(2)],
    ];
    assert!((krippendorff_alpha_nominal(&nom_perfect) - 1.0).abs() < 1e-12);

    let nom_disagree = vec![vec![Some(0), Some(1)], vec![Some(1), Some(0)]];
    assert!(krippendorff_alpha_nominal(&nom_disagree) < 0.0);

    let ord_near = vec![
        vec![Some(0), Some(1)],
        vec![Some(1), Some(2)],
        vec![Some(0), Some(0)],
    ];
    let ord_far = vec![
        vec![Some(0), Some(2)],
        vec![Some(1), Some(2)],
        vec![Some(0), Some(0)],
    ];
    assert!(krippendorff_alpha_ordinal(&ord_near) > krippendorff_alpha_ordinal(&ord_far));
}

#[test]
fn eval_report_diagnostics_surfaces_primacy_and_verbosity_bias() {
    let report = EvalReport {
        writer_model: "w1".into(),
        judge_model: "j1".into(),
        results: vec![
            FixtureEvalResult {
                fixture_id: "f1".into(),
                label: "Test 1".into(),
                level: "grade-8".into(),
                locale: "en-US".into(),
                baseline_words: 320,
                pipeline_words: 180,
                baseline_stock_hits: 2,
                pipeline_stock_hits: 0,
                pipeline_has_header: true,
                quick_lessons_lint_ok: true,
                ab_choice: "A".into(),
                ba_choice: "A".into(),
                verdict: BlindVerdict::TieOrPositionDisagreement,
                ab_rationale: "pos A".into(),
                ba_rationale: "pos A".into(),
            },
            FixtureEvalResult {
                fixture_id: "f2".into(),
                label: "Test 2".into(),
                level: "grade-8".into(),
                locale: "en-US".into(),
                baseline_words: 280,
                pipeline_words: 150,
                baseline_stock_hits: 1,
                pipeline_stock_hits: 0,
                pipeline_has_header: true,
                quick_lessons_lint_ok: true,
                ab_choice: "A".into(),
                ba_choice: "A".into(),
                verdict: BlindVerdict::TieOrPositionDisagreement,
                ab_rationale: "pos A".into(),
                ba_rationale: "pos A".into(),
            },
        ],
    };

    let diag = report.diagnostics();
    assert_eq!(diag.decisive_verdicts, 0);
    assert!((diag.position_consistency_rate - 0.0).abs() < 1e-12);
    assert!((diag.primacy_bias_index - 1.0).abs() < 1e-12);
    assert!((diag.verbosity_bias_rate - 0.5).abs() < 1e-12);

    let json = report.to_json();
    assert!(json.get("diagnostics").is_some());
    let md = report.render_markdown();
    assert!(md.contains("Statistical and Judge-Bias Diagnostics"));
    assert!(md.contains("primacy bias index"));
}

#[test]
fn debiased_build_neutralizes_position_biased_judge_and_rejects_verbose_slop() {
    let valid: HashSet<String> = ["S1".into()].into_iter().collect();
    let bloated_slop = "In today's fast-paced world, it is important to note that we delve into a rich tapestry of ideas without citing anything concrete across many extra padding words beyond budget.".repeat(3);
    let concise_cited =
        "Salt marsh cordgrass traps coastal sediment during tidal surges [S1].".repeat(4);
    assert!(
        score_candidate_deterministic(&concise_cited, Some(20), Some(60), &valid)
            > score_candidate_deterministic(&bloated_slop, Some(20), Some(60), &valid)
    );

    let (root, data) = temp_data("build-bias");
    let profile = Profile {
        id: "mia".into(),
        name: "Mia".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w43-build".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Marsh Study\nWrite 30 to 60 words summarizing cordgrass sediment trapping.\n".into(),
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
            title: "Marsh Ecology".into(),
            url_or_citation: "Marsh Ecology".into(),
            retrieved_at_epoch_secs: 1,
            route: "local".into(),
            excerpt: "Cordgrass slows tidal water and traps coastal sediment.".into(),
            stored_path: "research/marsh.md".into(),
        },
    )
    .expect("source");
    fs::write(
        intake.layout.work_dir().join("research/marsh.md"),
        "Cordgrass slows tidal water and traps coastal sediment.\n",
    )
    .expect("write");
    fs::write(
        intake.layout.outline_path(),
        "## Marsh Overview\n- Explain cordgrass sediment trapping [S1].\n",
    )
    .expect("outline");

    let w_bloated = MockWriter {
        id: "writer-slop",
        body: "In today's fast-paced world, it is important to note that marshes are a testament to nature.",
    };
    let w_concise = MockWriter {
        id: "writer-good",
        body: "Cordgrass roots slow tidal currents and trap suspended coastal sediment efficiently [S1].",
    };
    let judge = AlwaysFirstJudge;

    let built = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &[
            WriterRoute {
                version_label: "v1".into(),
                adapter: &w_bloated,
                model: "slop-model".into(),
            },
            WriterRoute {
                version_label: "v2".into(),
                adapter: &w_concise,
                model: "grounded-model".into(),
            },
        ],
        Some((&judge, "judge-a")),
    )
    .expect("build");

    assert_eq!(built.provenance[0].chosen_version, "v2");
    let _ = fs::remove_dir_all(&root);
}
