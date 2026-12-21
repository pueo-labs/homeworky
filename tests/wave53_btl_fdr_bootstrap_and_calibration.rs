//! Wave 53 tests: Bradley-Terry-Luce tournament ranking, Holm-Bonferroni / BH-FDR multiple
//! testing control, paired bootstrap CIs, Brier/ECE calibration, `EvalReport` & Stage 4 BTL.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::drafting::{WriterRoute, run_build_stage};
use homeworky::eval::{BlindVerdict, EvalReport, FixtureEvalResult};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::stats::{
    benjamini_hochberg_fdr, brier_score, btl_win_prob, expected_calibration_error,
    fit_bradley_terry, holm_bonferroni_adjust, paired_bootstrap_mean_diff_ci_95,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w53-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

#[test]
fn bradley_terry_recovers_latent_ranking_on_complete_incomplete_and_tied_tournaments() {
    assert_eq!(fit_bradley_terry(0, &[]).len(), 0);
    assert_eq!(fit_bradley_terry(1, &[]), vec![0.0]);

    // Symmetric tie converges strictly to zero log-strengths.
    let tied = fit_bradley_terry(2, &[(0, 1, 2.0), (1, 0, 2.0)]);
    assert!(tied[0].abs() < 1e-9 && tied[1].abs() < 1e-9, "{tied:?}");

    // Incomplete chain 0 > 1 > 2 > 3 still recovers monotonic latent strengths.
    let chain = fit_bradley_terry(4, &[(0, 1, 3.0), (1, 2, 3.0), (2, 3, 3.0)]);
    assert!(chain[0] > chain[1] && chain[1] > chain[2] && chain[2] > chain[3]);
    assert!(btl_win_prob(chain[0], chain[3]) > 0.85);
    assert!((btl_win_prob(0.0, 0.0) - 0.5).abs() < 1e-12);
}

#[test]
fn holm_bonferroni_and_bh_fdr_preserve_order_bounds_and_dominance() {
    assert_eq!(holm_bonferroni_adjust(&[]).len(), 0);
    assert_eq!(benjamini_hochberg_fdr(&[]).len(), 0);

    let raw = [0.005, 0.02, 0.04, 0.25];
    let holm = holm_bonferroni_adjust(&raw);
    let bh = benjamini_hochberg_fdr(&raw);
    // Textbook checks: [0.005*4=0.02, 0.02*3=0.06, 0.04*2=0.08, 0.25*1=0.25].
    assert!((holm[0] - 0.02).abs() < 1e-12);
    assert!((holm[1] - 0.06).abs() < 1e-12);
    assert!((holm[2] - 0.08).abs() < 1e-12);
    assert!((holm[3] - 0.25).abs() < 1e-12);
    // BH: [0.005*4/1=0.02, 0.02*4/2=0.04, 0.04*4/3=0.05333..., 0.25].
    assert!((bh[0] - 0.02).abs() < 1e-12);
    assert!((bh[1] - 0.04).abs() < 1e-12);
    assert!((bh[2] - (0.16 / 3.0)).abs() < 1e-12);
    for i in 0..raw.len() {
        assert!(holm[i] >= bh[i] - 1e-12);
        assert!(bh[i] >= raw[i] - 1e-12);
    }
}

#[test]
fn paired_bootstrap_ci_is_deterministic_and_captures_true_shift() {
    assert_eq!(paired_bootstrap_mean_diff_ci_95(&[], &[]), (0.0, 0.0, 0.0));
    let a = [4.0, 5.0, 4.5, 5.5, 6.0, 4.8];
    let b = [1.0, 1.5, 1.0, 2.0, 1.5, 1.2];
    let ci1 = paired_bootstrap_mean_diff_ci_95(&a, &b);
    let ci2 = paired_bootstrap_mean_diff_ci_95(&a, &b);
    assert_eq!(ci1, ci2);
    assert!(ci1.1 > 2.5 && ci1.0 > ci1.1 && ci1.2 > ci1.0);
}

#[test]
fn brier_and_ece_distinguish_calibrated_from_overconfident_predictions() {
    let outcomes = [true, true, false, false, true, false, true, false];
    let calibrated = [0.75, 0.75, 0.25, 0.25, 0.75, 0.25, 0.75, 0.25];
    let overconfident = [0.99, 0.01, 0.99, 0.99, 0.01, 0.99, 0.01, 0.99];
    assert!(brier_score(&calibrated, &outcomes) < brier_score(&overconfident, &outcomes));
    assert!(
        expected_calibration_error(&calibrated, &outcomes, 5)
            < expected_calibration_error(&overconfident, &outcomes, 5)
    );
}

struct FixedMockRoute {
    id: &'static str,
    body: String,
}

impl RouteAdapter for FixedMockRoute {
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
        let sys = req.system.to_ascii_lowercase();
        let text = if sys.contains("compare two anonymous draft candidates") {
            let after_b = req.user.split("Candidate B:").collect::<Vec<_>>();
            let a_wins = after_b
                .first()
                .is_some_and(|a| a.contains("version two unique anchor"));
            if a_wins { "A" } else { "B" }.into()
        } else {
            self.body.clone()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(50),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn eval_report_emits_stock_reduction_bootstrap_ci_in_json_and_markdown() {
    let rep = EvalReport {
        writer_model: "w".into(),
        judge_model: "j".into(),
        results: vec![
            FixtureEvalResult {
                fixture_id: "f1".into(),
                label: "L1".into(),
                level: "Grade 10".into(),
                locale: "en-US".into(),
                baseline_words: 200,
                pipeline_words: 210,
                baseline_stock_hits: 3,
                pipeline_stock_hits: 0,
                pipeline_has_header: true,
                quick_lessons_lint_ok: true,
                ab_choice: "B".into(),
                ba_choice: "A".into(),
                verdict: BlindVerdict::PipelineWin,
                ab_rationale: "ok".into(),
                ba_rationale: "ok".into(),
            },
            FixtureEvalResult {
                fixture_id: "f2".into(),
                label: "L2".into(),
                level: "Grade 10".into(),
                locale: "en-US".into(),
                baseline_words: 190,
                pipeline_words: 205,
                baseline_stock_hits: 2,
                pipeline_stock_hits: 0,
                pipeline_has_header: true,
                quick_lessons_lint_ok: true,
                ab_choice: "B".into(),
                ba_choice: "A".into(),
                verdict: BlindVerdict::PipelineWin,
                ab_rationale: "ok".into(),
                ba_rationale: "ok".into(),
            },
        ],
    };
    let json = rep.to_json().to_compact_string();
    let md = rep.render_markdown();
    assert!(json.contains("stock_reduction_ci95"), "{json}");
    assert!(md.contains("paired bootstrap 95% CI"), "{md}");
}

#[test]
fn stage4_multi_version_uses_btl_on_three_candidates() {
    let (root, data) = temp_data("btl3");
    let profile = Profile {
        id: "p1".into(),
        name: "Student".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "btl3-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 120 to 200 word report.\n1. Analyze the topic.\n".into(),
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
    fs::write(
        intake.layout.outline_path(),
        "# Outline\n\n## Core Analysis\n- Analyze metric cleanly [T1]\n",
    )
    .expect("outline");
    let body_other = "This candidate summarizes the core analysis cleanly at budget.".repeat(10);
    let body_v2 =
        "This candidate provides version two unique anchor analysis cleanly at budget.".repeat(10);
    let r1 = FixedMockRoute {
        id: "r1",
        body: body_other.clone(),
    };
    let r2 = FixedMockRoute {
        id: "r2",
        body: body_v2,
    };
    let r3 = FixedMockRoute {
        id: "r3",
        body: body_other,
    };
    let judge = FixedMockRoute {
        id: "j",
        body: "B".into(),
    };
    let writers = [
        WriterRoute {
            version_label: "v1".into(),
            adapter: &r1,
            model: "m1".into(),
        },
        WriterRoute {
            version_label: "v2".into(),
            adapter: &r2,
            model: "m2".into(),
        },
        WriterRoute {
            version_label: "v3".into(),
            adapter: &r3,
            model: "m3".into(),
        },
    ];
    let build = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &writers,
        Some((&judge, "judge-m")),
    )
    .expect("build");
    let draft = fs::read_to_string(&build.full_draft_path).expect("read");
    assert!(draft.contains("version two unique anchor"), "{draft}");
    assert_eq!(build.provenance[0].chosen_version, "v2");
    let _ = fs::remove_dir_all(&root);
}
