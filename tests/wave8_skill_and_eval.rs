//! Wave 8 tests: blind evaluation harness (multi-level, multi-language, position-debiased
//! AB/BA judging, honest negative/disagreement reporting) and portable Agent Skill checks.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::eval::{
    BlindVerdict, combine_ab_ba, default_eval_fixtures, parse_blind_choice, run_eval_suite,
};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct MockEvalRoute {
    prefer_longer_with_header: bool,
    always_pick_a: bool,
}

impl RouteAdapter for MockEvalRoute {
    fn id(&self) -> &'static str {
        "mock-eval"
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let sys_lower = req.system.to_ascii_lowercase();
        let text = if sys_lower.contains("blind evaluator") {
            if self.always_pick_a {
                "WINNER: A\nPosition biased response picking whichever draft appears first.".into()
            } else if self.prefer_longer_with_header {
                let after_a = req.user.split("--- DRAFT A ---").nth(1).unwrap_or("");
                let parts: Vec<&str> = after_a.split("--- DRAFT B ---").collect();
                let a_has = parts.first().is_some_and(|p| p.contains("Name:"));
                let b_has = parts.get(1).is_some_and(|p| p.contains("Name:"));
                match (a_has, b_has) {
                    (true, false) => {
                        "WINNER: A\nDraft A includes required header and structure.".into()
                    }
                    (false, true) => {
                        "WINNER: B\nDraft B includes required header and structure.".into()
                    }
                    _ => "WINNER: TIE\nBoth drafts are comparable.".into(),
                }
            } else {
                "WINNER: TIE\nComparable drafts.".into()
            }
        } else if sys_lower.contains("outline") {
            "# Outline\n\n## Key Points\n- Cover all tasks [S1]\n\n## Trade-offs\n- Evaluate limits [S1]\n".into()
        } else if sys_lower.contains("polish") {
            req.user.clone()
        } else {
            "## Key Points\n\nClear level-matched explanation grounded in the prompt [S1].\n\n## Trade-offs\n\nBalanced evaluation of limits and counterarguments [S1].\n".into()
        };

        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(80),
            completion_tokens: Some(60),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn eval_harness_covers_multi_level_multi_language_and_detects_position_bias() {
    let fixtures = default_eval_fixtures();
    assert!(fixtures.len() >= 3);
    assert!(fixtures.iter().any(|f| f.locale == "en-US"));
    assert!(fixtures.iter().any(|f| f.locale == "fr-FR"));
    assert!(fixtures.iter().any(|f| f.locale == "es-MX"));

    assert_eq!(combine_ab_ba("B", "A"), BlindVerdict::PipelineWin);
    assert_eq!(combine_ab_ba("A", "B"), BlindVerdict::BaselineWin);
    assert_eq!(
        combine_ab_ba("A", "A"),
        BlindVerdict::TieOrPositionDisagreement
    );
    assert_eq!(parse_blind_choice("WINNER: B\nBetter citations.").0, "B");
    assert_eq!(parse_blind_choice("{\"winner\":\"A\"}").0, "A");

    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("homeworky-eval-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    let writer = MockEvalRoute {
        prefer_longer_with_header: true,
        always_pick_a: false,
    };
    let judge = MockEvalRoute {
        prefer_longer_with_header: true,
        always_pick_a: false,
    };
    let report = run_eval_suite(
        &tmp,
        &fixtures,
        (&writer, "qwen2.5:14b"),
        (&judge, "ministral-3:8b"),
    )
    .expect("eval suite");

    assert_eq!(report.results.len(), 3);
    assert_eq!(report.pipeline_wins(), 3);
    assert_eq!(report.baseline_wins(), 0);
    assert!(report.results.iter().all(|r| r.pipeline_has_header));
    assert!(report.results.iter().all(|r| r.quick_lessons_lint_ok));

    let md = report.render_markdown();
    assert!(md.contains("qwen2.5:14b"));
    assert!(md.contains("ministral-3:8b"));
    assert!(md.contains("eval-g2-en"));
    assert!(md.contains("eval-g10-fr"));
    assert!(md.contains("eval-ug-es"));
    let json_text = report.to_json().to_pretty_string();
    assert!(json_text.contains("\"pipeline_wins\": 3"));

    // Position-biased judge always picking A must collapse to TieOrPositionDisagreement,
    // never falsely crediting a win.
    let biased_judge = MockEvalRoute {
        prefer_longer_with_header: false,
        always_pick_a: true,
    };
    let tmp2 = std::env::temp_dir().join(format!("homeworky-eval-bias-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp2);
    let biased = run_eval_suite(
        &tmp2,
        &fixtures[..1],
        (&writer, "qwen2.5:14b"),
        (&biased_judge, "biased-judge"),
    )
    .expect("biased eval");
    assert_eq!(biased.ties_or_disagreements(), 1);
    assert_eq!(biased.pipeline_wins(), 0);

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&tmp2);
}

#[test]
fn skill_file_stays_thin_portable_and_free_of_disallowed_punctuation() {
    let skill_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("skills")
        .join("homeworky")
        .join("SKILL.md");
    let content = fs::read_to_string(skill_path).expect("read SKILL.md");
    assert!(
        content.starts_with("---\n") || content.starts_with("---\r\n"),
        "SKILL.md must open with YAML frontmatter delimiter"
    );
    assert!(content.contains("name: homeworky"));
    assert!(content.contains("compatibility: requires homeworky binary on PATH"));
    assert!(content.contains("homeworky run"));
    assert!(content.contains("homeworky quiz"));
    assert!(content.contains("homeworky eval"));
    assert!(!content.contains('\u{2014}'));
    assert!(!content.contains('\u{2013}'));
}

#[test]
fn regression_header_blanks_on_multilingual_essays_detect_compose_not_fill() {
    use homeworky::helpers::detect_output_mode;
    use homeworky::schema::OutputMode;

    for fix in default_eval_fixtures() {
        assert_eq!(
            detect_output_mode(fix.prompt),
            Some(OutputMode::Compose),
            "fixture {} should be Compose even with Name/Date blanks",
            fix.id
        );
    }
}
