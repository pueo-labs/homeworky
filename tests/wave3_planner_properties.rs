//! Wave 3 quota planner determinism, cap enforcement, ledger re-planning,
//! and property tests for reservation arithmetic.

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::planner::{
    CallOutcome, CostBasis, LedgerEntry, PlanInput, QuotaAmount, QuotaView, QuotaWindow,
    StopCondition, append_ledger_entry, compute_plan, model_family, read_ledger,
};
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::retention::Config;
use homeworky::routes::{BillingPool, RouteKind};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w3-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

/// Simple deterministic xorshift64 PRNG for zero-dependency property testing.
struct SeededRng(u64);

impl SeededRng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, max_exclusive: u64) -> u64 {
        if max_exclusive == 0 {
            0
        } else {
            self.next_u64() % max_exclusive
        }
    }
}

fn local_quota(models: Vec<&str>) -> QuotaView {
    QuotaView {
        route_id: "local-openai".into(),
        kind: RouteKind::LocalOpenAi,
        billing: BillingPool::Local,
        source: "local-loopback".into(),
        observed_at_epoch_secs: 1_700_000_000,
        windows: vec![QuotaWindow {
            name: "local".into(),
            remaining: QuotaAmount::LocalUnlimited,
            limit: QuotaAmount::LocalUnlimited,
            resets_at_epoch_secs: None,
        }],
        pricing_cents_per_1k_tokens: Some(0),
        models: models.into_iter().map(str::to_owned).collect(),
        ready: true,
    }
}

fn metered_quota(id: &str, price_cents_per_1k: Option<u64>, remaining: QuotaAmount) -> QuotaView {
    QuotaView {
        route_id: id.into(),
        kind: RouteKind::OpenRouter,
        billing: BillingPool::Metered,
        source: "openrouter-key-api".into(),
        observed_at_epoch_secs: 1_700_000_000,
        windows: vec![QuotaWindow {
            name: "metered".into(),
            remaining,
            limit: QuotaAmount::Unknown,
            resets_at_epoch_secs: None,
        }],
        pricing_cents_per_1k_tokens: price_cents_per_1k,
        models: vec!["openrouter/model-a".into()],
        ready: true,
    }
}

fn subscription_quota(id: &str, remaining: QuotaAmount, resets_at: Option<u64>) -> QuotaView {
    QuotaView {
        route_id: id.into(),
        kind: RouteKind::CliHarness,
        billing: BillingPool::Subscription,
        source: "cli-status".into(),
        observed_at_epoch_secs: 1_700_000_000,
        windows: vec![
            QuotaWindow {
                name: "five_hour".into(),
                remaining,
                limit: QuotaAmount::Unknown,
                resets_at_epoch_secs: resets_at,
            },
            QuotaWindow {
                name: "weekly".into(),
                remaining: QuotaAmount::Unknown,
                limit: QuotaAmount::Unknown,
                resets_at_epoch_secs: None,
            },
        ],
        pricing_cents_per_1k_tokens: None,
        models: vec!["sub-model".into()],
        ready: true,
    }
}

#[test]
fn plans_are_deterministic_and_keep_unknown_as_first_class_value() {
    let input = PlanInput {
        job_id: "det-job".into(),
        task_count: 3,
        target_words: Some(1000),
        now_epoch_secs: 1_700_000_100,
        config: Config::default(),
        quota_views: vec![subscription_quota("claude", QuotaAmount::Unknown, None)],
        ledger: Vec::new(),
    };

    let plan_a = compute_plan(&input);
    let plan_b = compute_plan(&input);
    assert_eq!(plan_a, plan_b);
    assert_eq!(
        plan_a.to_json().to_pretty_string(),
        plan_b.to_json().to_pretty_string()
    );

    let text = plan_a.format_text();
    assert!(text.contains("five_hour=unknown"));
    assert!(text.contains("weekly=unknown"));
    assert!(plan_a.to_json().to_pretty_string().contains("\"unknown\""));
    assert_eq!(plan_a.stop_condition, StopCondition::CompleteAllStages);
    assert_eq!(plan_a.stage_budgets.len(), 8);
}

#[test]
fn metered_routes_require_both_caps_and_known_pricing() {
    // 1. No caps set -> blocked.
    let no_caps = PlanInput {
        job_id: "cap-test".into(),
        task_count: 2,
        target_words: Some(600),
        now_epoch_secs: 1_700_000_100,
        config: Config::default(),
        quota_views: vec![metered_quota("openrouter", Some(2), QuotaAmount::Unknown)],
        ledger: Vec::new(),
    };
    let p1 = compute_plan(&no_caps);
    assert_eq!(p1.stage_budgets.len(), 0);
    assert!(matches!(
        p1.stop_condition,
        StopCondition::NoEligibleRoute { .. }
    ));
    assert!(p1.blocked_routes.iter().any(|b| b.reason.contains("caps")));

    // 2. Caps set, but pricing unknown -> blocked.
    let cfg = Config {
        paid_cap_per_run_cents: Some(500),
        paid_cap_per_week_cents: Some(1000),
        ..Config::default()
    };
    let unknown_price = PlanInput {
        config: cfg.clone(),
        quota_views: vec![metered_quota("openrouter", None, QuotaAmount::Unknown)],
        ..no_caps.clone()
    };
    let p2 = compute_plan(&unknown_price);
    assert_eq!(p2.stage_budgets.len(), 0);
    assert!(
        p2.blocked_routes
            .iter()
            .any(|b| b.reason.contains("pricing"))
    );

    // 3. Caps set AND pricing known -> allowed and strictly bounded by cap.
    let allowed = PlanInput {
        config: cfg,
        quota_views: vec![metered_quota("openrouter", Some(2), QuotaAmount::Unknown)],
        ..no_caps
    };
    let p3 = compute_plan(&allowed);
    assert_eq!(p3.stop_condition, StopCondition::CompleteAllStages);
    assert!(p3.total_projected_cost_cents <= 500);
}

#[test]
fn ledger_replanning_uses_measured_usage_and_halts_on_refusal() {
    let (root, data) = temp_dir("ledger");
    let job = data.job("replan-job").expect("job");
    job.create_work_tree().expect("work tree");

    append_ledger_entry(
        &job.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: 1_700_000_050,
            job_id: "replan-job".into(),
            stage: "research".into(),
            route_id: "local-openai".into(),
            host: "127.0.0.1:11434".into(),
            model: "qwen3.6:27b".into(),
            prompt_tokens: 1800,
            completion_tokens: 1200,
            observed_cost_cents: 0,
            outcome: CallOutcome::Ok,
        },
    )
    .expect("append ok");

    let ledger = read_ledger(&job.ledger_path()).expect("read ledger");
    let input = PlanInput {
        job_id: "replan-job".into(),
        task_count: 2,
        target_words: Some(800),
        now_epoch_secs: 1_700_000_100,
        config: Config::default(),
        quota_views: vec![local_quota(vec!["qwen3.6:27b", "gemma4:26b"])],
        ledger,
    };
    let plan = compute_plan(&input);
    assert_eq!(plan.stage_budgets[0].basis, CostBasis::Measured);
    assert_eq!(
        plan.stage_budgets[0].projected_tokens,
        plan.stage_budgets[0].reserved_calls * 3000
    );
    // Distinct judge model family chosen for QA!
    let qa = plan
        .stage_budgets
        .iter()
        .find(|s| s.stage == homeworky::Stage::Qa)
        .expect("qa stage");
    assert_eq!(qa.model.as_deref(), Some("qwen3.6:27b"));
    assert_eq!(qa.judge_model.as_deref(), Some("gemma4:26b"));
    assert_ne!(model_family("qwen3.6:27b"), model_family("gemma4:26b"));

    // Record a terminal refusal -> replanning halts cleanly without auto-rerouting!
    append_ledger_entry(
        &job.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: 1_700_000_080,
            job_id: "replan-job".into(),
            stage: "build".into(),
            route_id: "claude".into(),
            host: "cli:claude".into(),
            model: "claude-sonnet".into(),
            prompt_tokens: 500,
            completion_tokens: 0,
            observed_cost_cents: 0,
            outcome: CallOutcome::Refusal,
        },
    )
    .expect("append refusal");

    let ledger2 = read_ledger(&job.ledger_path()).expect("read ledger2");
    let halted = compute_plan(&PlanInput {
        ledger: ledger2,
        ..input
    });
    assert!(matches!(
        halted.stop_condition,
        StopCondition::HaltedByRefusal { ref route_id, .. } if route_id == "claude"
    ));
    assert_eq!(halted.stage_budgets.len(), 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn exhausted_subscription_waits_for_reset() {
    let input = PlanInput {
        job_id: "wait-job".into(),
        task_count: 1,
        target_words: None,
        now_epoch_secs: 1_700_000_000,
        config: Config::default(),
        quota_views: vec![subscription_quota(
            "codex",
            QuotaAmount::Units(0),
            Some(1_700_010_000),
        )],
        ledger: Vec::new(),
    };
    let plan = compute_plan(&input);
    assert_eq!(
        plan.stop_condition,
        StopCondition::WaitForReset {
            route_id: "codex".into(),
            resets_at_epoch_secs: 1_700_010_000,
        }
    );
}

#[test]
fn property_reservation_arithmetic_and_cap_invariants() {
    let mut rng = SeededRng(0x5EED_CAFE_BABE_1234);

    for case in 0..250 {
        let task_count = rng.range(12) + 1;
        let run_cap = if rng.range(3) == 0 {
            None
        } else {
            Some(rng.range(400))
        };
        let week_cap = if rng.range(4) == 0 {
            None
        } else {
            Some(rng.range(800))
        };
        let config = Config {
            paid_cap_per_run_cents: run_cap,
            paid_cap_per_week_cents: week_cap,
            ..Config::default()
        };

        let mut views = Vec::new();
        if rng.range(3) == 0 {
            views.push(local_quota(vec!["qwen3:30b", "gemma4:26b"]));
        }
        if rng.range(2) == 0 {
            let rem = match rng.range(4) {
                0 => QuotaAmount::Unknown,
                1 => QuotaAmount::Units(0),
                _ => QuotaAmount::Units(rng.range(25)),
            };
            views.push(subscription_quota("claude", rem, Some(1_700_020_000)));
        }
        if rng.range(2) == 0 {
            let price = if rng.range(4) == 0 {
                None
            } else {
                Some(rng.range(20) + 1)
            };
            let rem = if rng.range(2) == 0 {
                QuotaAmount::Unknown
            } else {
                QuotaAmount::Units(rng.range(30))
            };
            views.push(metered_quota("openrouter", price, rem));
        }

        let input = PlanInput {
            job_id: format!("prop-{case}"),
            task_count,
            target_words: Some((rng.range(20) + 1) * 100),
            now_epoch_secs: 1_700_000_000,
            config: config.clone(),
            quota_views: views,
            ledger: Vec::new(),
        };

        let plan = compute_plan(&input);
        let plan_repeat = compute_plan(&input);
        assert_eq!(plan, plan_repeat, "determinism failed on case {case}");

        // Sum invariants.
        let sum_calls: u64 = plan.stage_budgets.iter().map(|s| s.reserved_calls).sum();
        let sum_cost: u64 = plan
            .stage_budgets
            .iter()
            .map(|s| s.projected_cost_cents)
            .sum();
        assert_eq!(sum_calls, plan.total_reserved_calls);
        assert_eq!(sum_cost, plan.total_projected_cost_cents);

        // No metered route ever scheduled without both caps!
        for sb in &plan.stage_budgets {
            if sb.billing == BillingPool::Metered {
                assert!(
                    run_cap.is_some() && week_cap.is_some(),
                    "metered route scheduled without caps on case {case}"
                );
                let bound = run_cap.unwrap().min(week_cap.unwrap());
                assert!(
                    plan.total_projected_cost_cents <= bound,
                    "metered cost {} exceeded cap {} on case {case}",
                    plan.total_projected_cost_cents,
                    bound
                );
            }
            if sb.billing == BillingPool::Local {
                assert_eq!(sb.projected_cost_cents, 0);
            }
        }
    }
}

#[test]
fn cli_plan_dry_run_writes_plan_json() {
    let (root, data) = temp_dir("cli-plan");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("History".into()),
        ..Profile::default()
    };
    let req = IntakeRequest {
        job_id: "plan-cli-1".into(),
        sources: vec![IntakeSource::PastedText {
            label: "prompt".into(),
            content: "Write an essay of 600 words about early steam engines.\n1. Explain James Watt's condenser.".into(),
        }],
        explicit_date: None,
        level_override: None,
        today: CivilDate {
            year: 2026,
            month: 12,
            day: 7,
        },
    };
    let intake = run_intake(&data, &profile, &req).expect("intake");

    let dd = root.to_string_lossy().into_owned();
    let args: Vec<String> = [
        "--data-dir",
        &dd,
        "plan",
        "--job",
        "plan-cli-1",
        "--local-url",
        "http://127.0.0.1:9",
        "--write",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(&args, &mut stdin, &mut stdout, &mut stderr);
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));
    assert!(intake.layout.plan_path().is_file());

    let out = String::from_utf8_lossy(&stdout);
    assert!(out.contains("Quota plan (dry run"));

    let _ = fs::remove_dir_all(&root);
}
