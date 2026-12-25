//! Wave 3 quota planner (dry run), first-class unknown `QuotaView`, whole-run
//! stage reservations, and observed usage ledger (`ledger.jsonl`).
//!
//! Principles enforced deterministically:
//! - Local first, then subscription windows, then capped metered routes.
//! - Unknown quota is a first-class value: never rendered as a number or unlimited.
//! - Unknown pricing blocks a metered route; no metered route runs without explicit
//!   per-run and per-week caps set by the user. No silent paid fallback.
//! - Reservations cover all pipeline stages upfront so late stages (QA, Polish, Voice)
//!   are never starved by early ones.
//! - Re-planning from `ledger.jsonl` replaces initial estimates with observed usage
//!   and never auto-reroutes after a recorded policy refusal.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::Stage;
use crate::json::{self, JsonError, JsonValue};
use crate::paths::{DataDir, validate_id, write_atomic};
use crate::retention::{Config, SECS_PER_DAY};
use crate::routes::{BillingPool, DetectedRoute, RouteInventory, RouteKind, RouteStatus};
use crate::schema::Requirements;

/// Schema version for `plan.json` and `ledger.jsonl`.
pub const PLAN_SCHEMA_VERSION: u64 = 1;

/// Default initial token estimate per call before observed ledger history exists.
pub const INITIAL_TOKENS_PER_CALL_ESTIMATE: u64 = 2_000;

/// Quantity of remaining or total quota in a window.
///
/// `Unknown` is a first-class value and is never converted to a number or to unlimited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaAmount {
    /// Local hardware route (no external quota cap).
    LocalUnlimited,
    /// Known remaining or total call/unit count.
    Units(u64),
    /// Unknown quota (must be displayed as `"unknown"`, never guessed).
    Unknown,
}

impl QuotaAmount {
    /// Serializes to JSON (`"local_unlimited"`, integer, or `"unknown"`).
    #[must_use]
    pub fn to_json(self) -> JsonValue {
        match self {
            Self::LocalUnlimited => JsonValue::string("local_unlimited"),
            Self::Units(n) => JsonValue::u64(n),
            Self::Unknown => JsonValue::string("unknown"),
        }
    }

    /// Parses a [`QuotaAmount`] from JSON.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::InvalidData`] if the value is not a recognized representation.
    pub fn from_json(val: &JsonValue) -> Result<Self, PlanError> {
        match val {
            JsonValue::String(s) if s == "local_unlimited" => Ok(Self::LocalUnlimited),
            JsonValue::String(s) if s == "unknown" => Ok(Self::Unknown),
            v => v
                .as_u64()
                .map(Self::Units)
                .ok_or(PlanError::InvalidData("invalid QuotaAmount")),
        }
    }
}

impl fmt::Display for QuotaAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LocalUnlimited => f.write_str("local (no external quota)"),
            Self::Units(n) => write!(f, "{n}"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Rolling or fixed-reset quota window on a route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaWindow {
    /// Window label (for example `"five_hour"`, `"weekly"`, `"daily"`).
    pub name: String,
    /// Remaining units, or [`QuotaAmount::Unknown`].
    pub remaining: QuotaAmount,
    /// Window limit, or [`QuotaAmount::Unknown`].
    pub limit: QuotaAmount,
    /// Optional Unix epoch seconds when this window resets.
    pub resets_at_epoch_secs: Option<u64>,
}

impl QuotaWindow {
    /// Serializes this window to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let resets = self
            .resets_at_epoch_secs
            .map_or(JsonValue::Null, JsonValue::u64);
        JsonValue::Object(vec![
            ("name".into(), JsonValue::string(&self.name)),
            ("remaining".into(), self.remaining.to_json()),
            ("limit".into(), self.limit.to_json()),
            ("resets_at_epoch_secs".into(), resets),
        ])
    }
}

/// Observed quota snapshot for one route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaView {
    /// Route identifier.
    pub route_id: String,
    /// Route category.
    pub kind: RouteKind,
    /// Billing pool.
    pub billing: BillingPool,
    /// Provenance of this quota observation (for example `"local-loopback"`, `"unobserved"`).
    pub source: String,
    /// Unix epoch seconds when observed.
    pub observed_at_epoch_secs: u64,
    /// Rolling and weekly windows.
    pub windows: Vec<QuotaWindow>,
    /// Known cost in US cents per 1,000 tokens for metered routes (`None` = unknown pricing -> blocks route).
    pub pricing_cents_per_1k_tokens: Option<u64>,
    /// Available models on this route (if known).
    pub models: Vec<String>,
    /// Whether this route is currently available and enabled.
    pub ready: bool,
}

impl QuotaView {
    /// Builds a conservative [`QuotaView`] directly from a [`DetectedRoute`].
    #[must_use]
    pub fn from_detected(route: &DetectedRoute, observed_at_epoch_secs: u64) -> Self {
        let (source, windows, pricing) = match route.billing {
            BillingPool::Local => (
                "local-loopback".to_owned(),
                vec![QuotaWindow {
                    name: "local".into(),
                    remaining: QuotaAmount::LocalUnlimited,
                    limit: QuotaAmount::LocalUnlimited,
                    resets_at_epoch_secs: None,
                }],
                Some(0),
            ),
            BillingPool::Subscription => (
                "cli-unobserved".to_owned(),
                vec![
                    QuotaWindow {
                        name: "rolling".into(),
                        remaining: QuotaAmount::Unknown,
                        limit: QuotaAmount::Unknown,
                        resets_at_epoch_secs: None,
                    },
                    QuotaWindow {
                        name: "weekly".into(),
                        remaining: QuotaAmount::Unknown,
                        limit: QuotaAmount::Unknown,
                        resets_at_epoch_secs: None,
                    },
                ],
                None,
            ),
            BillingPool::Metered | BillingPool::Unknown => (
                "unobserved".to_owned(),
                vec![QuotaWindow {
                    name: "metered".into(),
                    remaining: QuotaAmount::Unknown,
                    limit: QuotaAmount::Unknown,
                    resets_at_epoch_secs: None,
                }],
                None,
            ),
        };

        Self {
            route_id: route.id.clone(),
            kind: route.kind,
            billing: route.billing,
            source,
            observed_at_epoch_secs,
            windows,
            pricing_cents_per_1k_tokens: pricing,
            models: route.models.clone(),
            ready: route.status == RouteStatus::Ready && route.enabled,
        }
    }

    /// Returns the earliest `resets_at_epoch_secs` among windows that are currently exhausted (`Units(0)`).
    #[must_use]
    pub fn exhausted_until(&self, now_epoch_secs: u64) -> Option<u64> {
        let mut earliest: Option<u64> = None;
        for w in &self.windows {
            if w.remaining == QuotaAmount::Units(0) {
                let until = w
                    .resets_at_epoch_secs
                    .unwrap_or(now_epoch_secs.saturating_add(3600));
                if until > now_epoch_secs {
                    earliest = Some(match earliest {
                        Some(cur) => cur.min(until),
                        None => until,
                    });
                }
            }
        }
        earliest
    }

    /// Returns the tightest known remaining call count across windows, if any window has a finite unit count.
    #[must_use]
    pub fn min_known_remaining_units(&self) -> Option<u64> {
        let mut min_units: Option<u64> = None;
        for w in &self.windows {
            if let QuotaAmount::Units(n) = w.remaining {
                min_units = Some(match min_units {
                    Some(cur) => cur.min(n),
                    None => n,
                });
            }
        }
        min_units
    }

    /// Serializes this [`QuotaView`] to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let pricing = self
            .pricing_cents_per_1k_tokens
            .map_or_else(|| JsonValue::string("unknown"), JsonValue::u64);
        JsonValue::Object(vec![
            ("route_id".into(), JsonValue::string(&self.route_id)),
            ("kind".into(), JsonValue::string(self.kind.as_str())),
            ("billing".into(), JsonValue::string(self.billing.as_str())),
            ("source".into(), JsonValue::string(&self.source)),
            (
                "observed_at_epoch_secs".into(),
                JsonValue::u64(self.observed_at_epoch_secs),
            ),
            ("ready".into(), JsonValue::Bool(self.ready)),
            ("pricing_cents_per_1k_tokens".into(), pricing),
            (
                "windows".into(),
                JsonValue::Array(self.windows.iter().map(QuotaWindow::to_json).collect()),
            ),
        ])
    }
}

/// Outcome recorded for one call in `ledger.jsonl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    /// Call completed normally.
    Ok,
    /// Route returned quota/rate-limit exhaustion.
    QuotaExhausted,
    /// Provider or model refused the request (terminal; no automatic reroute).
    Refusal,
    /// Generic non-quota error.
    Error,
}

impl CallOutcome {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::QuotaExhausted => "quota_exhausted",
            Self::Refusal => "refusal",
            Self::Error => "error",
        }
    }

    /// Parses a [`CallOutcome`] string.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::InvalidData`] on unknown outcomes.
    pub fn parse(raw: &str) -> Result<Self, PlanError> {
        match raw {
            "ok" => Ok(Self::Ok),
            "quota_exhausted" => Ok(Self::QuotaExhausted),
            "refusal" => Ok(Self::Refusal),
            "error" => Ok(Self::Error),
            _ => Err(PlanError::InvalidData("unknown CallOutcome")),
        }
    }
}

/// One observed call entry stored as a line in `work/<job-id>/ledger.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    /// Unix epoch seconds when the call finished.
    pub timestamp_epoch_secs: u64,
    /// Job identifier.
    pub job_id: String,
    /// Stage name (for example `"research"`, `"build"`, `"qa"`).
    pub stage: String,
    /// Route identifier used.
    pub route_id: String,
    /// Host or binary label.
    pub host: String,
    /// Model invoked.
    pub model: String,
    /// Observed prompt tokens.
    pub prompt_tokens: u64,
    /// Observed completion tokens.
    pub completion_tokens: u64,
    /// Observed cost in US cents (`0` for local/subscription).
    pub observed_cost_cents: u64,
    /// Call outcome.
    pub outcome: CallOutcome,
}

impl LedgerEntry {
    /// Serializes as a compact single-line JSONL record with optional wall-clock timing and
    /// `finish_reason` metadata (Issues #37, #38).
    #[must_use]
    pub fn to_jsonl_line_with_meta(
        &self,
        elapsed_ms: Option<u64>,
        finish_reason: Option<&str>,
    ) -> String {
        let mut fields = vec![
            ("schema_version".into(), JsonValue::u64(PLAN_SCHEMA_VERSION)),
            (
                "timestamp_epoch_secs".into(),
                JsonValue::u64(self.timestamp_epoch_secs),
            ),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            ("stage".into(), JsonValue::string(&self.stage)),
            ("route_id".into(), JsonValue::string(&self.route_id)),
            ("host".into(), JsonValue::string(&self.host)),
            ("model".into(), JsonValue::string(&self.model)),
            ("prompt_tokens".into(), JsonValue::u64(self.prompt_tokens)),
            (
                "completion_tokens".into(),
                JsonValue::u64(self.completion_tokens),
            ),
            (
                "observed_cost_cents".into(),
                JsonValue::u64(self.observed_cost_cents),
            ),
            ("outcome".into(), JsonValue::string(self.outcome.as_str())),
        ];
        if let Some(ms) = elapsed_ms {
            fields.push(("elapsed_ms".into(), JsonValue::u64(ms)));
        }
        if let Some(fr) = finish_reason
            && !fr.trim().is_empty()
        {
            fields.push(("finish_reason".into(), JsonValue::string(fr)));
        }
        JsonValue::Object(fields).to_compact_string()
    }

    /// Serializes as a compact single-line JSONL record.
    #[must_use]
    pub fn to_jsonl_line(&self) -> String {
        self.to_jsonl_line_with_meta(None, None)
    }

    /// Parses one JSONL line into a [`LedgerEntry`].
    ///
    /// # Errors
    ///
    /// Returns [`PlanError`] if syntax or required fields are invalid.
    pub fn from_jsonl_line(line: &str) -> Result<Self, PlanError> {
        let val = json::parse(line)?;
        Ok(Self {
            timestamp_epoch_secs: val
                .get_u64("timestamp_epoch_secs")
                .ok_or(PlanError::InvalidData("missing timestamp_epoch_secs"))?,
            job_id: val
                .get_str("job_id")
                .ok_or(PlanError::InvalidData("missing job_id"))?
                .to_owned(),
            stage: val
                .get_str("stage")
                .ok_or(PlanError::InvalidData("missing stage"))?
                .to_owned(),
            route_id: val
                .get_str("route_id")
                .ok_or(PlanError::InvalidData("missing route_id"))?
                .to_owned(),
            host: val
                .get_str("host")
                .ok_or(PlanError::InvalidData("missing host"))?
                .to_owned(),
            model: val
                .get_str("model")
                .ok_or(PlanError::InvalidData("missing model"))?
                .to_owned(),
            prompt_tokens: val.get_u64("prompt_tokens").unwrap_or(0),
            completion_tokens: val.get_u64("completion_tokens").unwrap_or(0),
            observed_cost_cents: val.get_u64("observed_cost_cents").unwrap_or(0),
            outcome: CallOutcome::parse(
                val.get_str("outcome")
                    .ok_or(PlanError::InvalidData("missing outcome"))?,
            )?,
        })
    }
}

/// Appends one [`LedgerEntry`] to `ledger.jsonl`.
///
/// # Errors
///
/// Returns [`PlanError::Io`] on filesystem failure.
pub fn append_ledger_entry(path: &Path, entry: &LedgerEntry) -> Result<(), PlanError> {
    append_ledger_entry_with_meta(path, entry, None, None)
}

/// Appends one [`LedgerEntry`] with optional elapsed milliseconds and `finish_reason` to
/// `ledger.jsonl` (Issues #37, #38).
///
/// # Errors
///
/// Returns [`PlanError::Io`] on filesystem failure.
pub fn append_ledger_entry_with_meta(
    path: &Path,
    entry: &LedgerEntry,
    elapsed_ms: Option<u64>,
    finish_reason: Option<&str>,
) -> Result<(), PlanError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(
        file,
        "{}",
        entry.to_jsonl_line_with_meta(elapsed_ms, finish_reason)
    )?;
    Ok(())
}

/// Per-stage aggregated timing and truncation summary read from `work/<job-id>/ledger.jsonl`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageTimingSummary {
    /// Stage name (for example `"build"`, `"qa"`).
    pub stage: String,
    /// Number of calls recorded for this stage.
    pub calls: u64,
    /// Total observed wall-clock milliseconds across calls with `elapsed_ms`.
    pub total_elapsed_ms: u64,
    /// Total prompt tokens recorded.
    pub prompt_tokens: u64,
    /// Total completion tokens recorded.
    pub completion_tokens: u64,
    /// Number of calls ending with `finish_reason == "length"` or `"max_tokens"`.
    pub truncated_calls: u64,
}

impl StageTimingSummary {
    /// Serializes to JSON for `receipt.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("stage".into(), JsonValue::string(&self.stage)),
            ("calls".into(), JsonValue::u64(self.calls)),
            (
                "total_elapsed_ms".into(),
                JsonValue::u64(self.total_elapsed_ms),
            ),
            ("prompt_tokens".into(), JsonValue::u64(self.prompt_tokens)),
            (
                "completion_tokens".into(),
                JsonValue::u64(self.completion_tokens),
            ),
            (
                "truncated_calls".into(),
                JsonValue::u64(self.truncated_calls),
            ),
        ])
    }
}

/// Reads per-stage timing and truncation summaries from `work/<job-id>/ledger.jsonl`.
#[must_use]
pub fn read_stage_timing_summaries(path: &Path) -> Vec<StageTimingSummary> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, StageTimingSummary> = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = json::parse(trimmed) else {
            continue;
        };
        let Some(stage) = val.get_str("stage") else {
            continue;
        };
        let entry = map.entry(stage.to_owned()).or_insert_with(|| {
            order.push(stage.to_owned());
            StageTimingSummary {
                stage: stage.to_owned(),
                ..StageTimingSummary::default()
            }
        });
        entry.calls = entry.calls.saturating_add(1);
        entry.total_elapsed_ms = entry
            .total_elapsed_ms
            .saturating_add(val.get_u64("elapsed_ms").unwrap_or(0));
        entry.prompt_tokens = entry
            .prompt_tokens
            .saturating_add(val.get_u64("prompt_tokens").unwrap_or(0));
        entry.completion_tokens = entry
            .completion_tokens
            .saturating_add(val.get_u64("completion_tokens").unwrap_or(0));
        if val.get_str("finish_reason").is_some_and(|r| {
            r.eq_ignore_ascii_case("length") || r.eq_ignore_ascii_case("max_tokens")
        }) {
            entry.truncated_calls = entry.truncated_calls.saturating_add(1);
        }
    }
    order.into_iter().filter_map(|s| map.remove(&s)).collect()
}

/// Reads all [`LedgerEntry`] records from `ledger.jsonl` (returns empty vec if file absent).
///
/// # Errors
///
/// Returns [`PlanError`] if the file exists and contains invalid lines.
pub fn read_ledger(path: &Path) -> Result<Vec<LedgerEntry>, PlanError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path)?;
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            entries.push(LedgerEntry::from_jsonl_line(trimmed)?);
        }
    }
    Ok(entries)
}

/// Why a candidate route was excluded from the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedRoute {
    /// Route identifier.
    pub route_id: String,
    /// Billing pool.
    pub billing: BillingPool,
    /// Deterministic explanation for exclusion.
    pub reason: String,
}

impl BlockedRoute {
    /// Serializes to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("route_id".into(), JsonValue::string(&self.route_id)),
            ("billing".into(), JsonValue::string(self.billing.as_str())),
            ("reason".into(), JsonValue::string(&self.reason)),
        ])
    }
}

/// Whether token and cost projections are initial estimates or derived from measured ledger history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostBasis {
    /// First run with no prior observations for this route.
    Estimate,
    /// Calibrated from observed calls in `ledger.jsonl`.
    Measured,
}

impl CostBasis {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Estimate => "estimate",
            Self::Measured => "measured",
        }
    }
}

/// Budget reservation for a single pipeline stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageBudget {
    /// Pipeline stage.
    pub stage: Stage,
    /// Assigned route identifier.
    pub route_id: String,
    /// Assigned model name (if known).
    pub model: Option<String>,
    /// Separate judge route or model family for multi-version / QA judging.
    pub judge_model: Option<String>,
    /// Billing pool of the assigned route.
    pub billing: BillingPool,
    /// Independent versions allocated to this stage (`>= 1`).
    pub versions: u64,
    /// Maximum refinement/research loops allocated to this stage.
    pub max_loops: u64,
    /// Judge passes allocated to this stage.
    pub judge_passes: u64,
    /// Total reserved model calls for this stage.
    pub reserved_calls: u64,
    /// Projected tokens across reserved calls.
    pub projected_tokens: u64,
    /// Projected cost in US cents (`0` for local/subscription).
    pub projected_cost_cents: u64,
    /// Whether token/cost numbers are estimates or measured from `ledger.jsonl`.
    pub basis: CostBasis,
}

impl StageBudget {
    /// Serializes to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let model = self
            .model
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        let judge = self
            .judge_model
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("stage".into(), JsonValue::string(self.stage.name())),
            ("route_id".into(), JsonValue::string(&self.route_id)),
            ("model".into(), model),
            ("judge_model".into(), judge),
            ("billing".into(), JsonValue::string(self.billing.as_str())),
            ("versions".into(), JsonValue::u64(self.versions)),
            ("max_loops".into(), JsonValue::u64(self.max_loops)),
            ("judge_passes".into(), JsonValue::u64(self.judge_passes)),
            ("reserved_calls".into(), JsonValue::u64(self.reserved_calls)),
            (
                "projected_tokens".into(),
                JsonValue::u64(self.projected_tokens),
            ),
            (
                "projected_cost_cents".into(),
                JsonValue::u64(self.projected_cost_cents),
            ),
            ("basis".into(), JsonValue::string(self.basis.as_str())),
        ])
    }
}

/// Deterministic stop condition for the planned run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopCondition {
    /// Budget covers all planned stages through Voice/Output.
    CompleteAllStages,
    /// Stop cleanly after `after_stage` and allow `homeworky resume`.
    StopForBudget {
        /// Last affordable stage.
        after_stage: Stage,
        /// Explanation.
        reason: String,
    },
    /// Exhausted route has a known reset time; do not retry before it.
    WaitForReset {
        /// Exhausted route identifier.
        route_id: String,
        /// Earliest Unix epoch seconds to retry.
        resets_at_epoch_secs: u64,
    },
    /// A terminal refusal was recorded in `ledger.jsonl`; user must intervene.
    HaltedByRefusal {
        /// Route that refused.
        route_id: String,
        /// Model that refused.
        model: String,
    },
    /// No eligible route exists under current privacy/cap rules.
    NoEligibleRoute {
        /// Explanation.
        reason: String,
    },
}

impl StopCondition {
    /// Serializes to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        match self {
            Self::CompleteAllStages => JsonValue::Object(vec![(
                "kind".into(),
                JsonValue::string("complete_all_stages"),
            )]),
            Self::StopForBudget {
                after_stage,
                reason,
            } => JsonValue::Object(vec![
                ("kind".into(), JsonValue::string("stop_for_budget")),
                ("after_stage".into(), JsonValue::string(after_stage.name())),
                ("reason".into(), JsonValue::string(reason)),
            ]),
            Self::WaitForReset {
                route_id,
                resets_at_epoch_secs,
            } => JsonValue::Object(vec![
                ("kind".into(), JsonValue::string("wait_for_reset")),
                ("route_id".into(), JsonValue::string(route_id)),
                (
                    "resets_at_epoch_secs".into(),
                    JsonValue::u64(*resets_at_epoch_secs),
                ),
            ]),
            Self::HaltedByRefusal { route_id, model } => JsonValue::Object(vec![
                ("kind".into(), JsonValue::string("halted_by_refusal")),
                ("route_id".into(), JsonValue::string(route_id)),
                ("model".into(), JsonValue::string(model)),
            ]),
            Self::NoEligibleRoute { reason } => JsonValue::Object(vec![
                ("kind".into(), JsonValue::string("no_eligible_route")),
                ("reason".into(), JsonValue::string(reason)),
            ]),
        }
    }
}

/// Complete deterministic dry-run quota plan written to `work/<job-id>/plan.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaPlan {
    /// Schema version.
    pub schema_version: u64,
    /// Target job identifier.
    pub job_id: String,
    /// Timestamp when the plan was computed.
    pub planned_at_epoch_secs: u64,
    /// Observed quota snapshots for all inspected routes.
    pub quota_views: Vec<QuotaView>,
    /// Routes excluded by policy, missing caps, unknown pricing, or exhaustion.
    pub blocked_routes: Vec<BlockedRoute>,
    /// Reserved stage budgets across stages 2 through 9.
    pub stage_budgets: Vec<StageBudget>,
    /// Exact sum of `reserved_calls` across all `stage_budgets`.
    pub total_reserved_calls: u64,
    /// Exact sum of `projected_cost_cents` across all `stage_budgets`.
    pub total_projected_cost_cents: u64,
    /// Effective metered cap applied for this run (if a metered route was considered).
    pub effective_metered_cap_cents: Option<u64>,
    /// Probed or configured served context window on the primary local route (tokens).
    pub served_context_window: Option<u64>,
    /// Optional wall-clock duration estimate in seconds derived from observed local `ledger.jsonl` runs.
    pub estimated_wall_secs: Option<u64>,
    /// Human-readable basis for `estimated_wall_secs` (for example observed `tok/s`).
    pub throughput_note: Option<String>,
    /// Stop or completion condition.
    pub stop_condition: StopCondition,
}

/// Observed local-model speed summary computed purely from prior `work/*/ledger.jsonl` entries.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalThroughputStats {
    /// Model identifier matched in prior ledger entries.
    pub model: String,
    /// Number of successful timed calls observed.
    pub calls_observed: usize,
    /// Mean wall-clock seconds per call (`>= 1`).
    pub avg_secs_per_call: u64,
    /// Mean output tokens per second across observed calls.
    pub tokens_per_sec: f64,
}

/// Scans `work/*/ledger.jsonl` for successful timed calls on `model` and computes observed
/// local throughput (`tok/s` and mean seconds per call) with zero extra model calls.
#[must_use]
pub fn observe_local_throughput(data_dir: &DataDir, model: &str) -> Option<LocalThroughputStats> {
    let target = model.trim();
    if target.is_empty() {
        return None;
    }
    let work_root = data_dir.work_root();
    let entries = fs::read_dir(work_root).ok()?;
    let mut total_ms = 0_u64;
    let mut total_completion_tok = 0_u64;
    let mut calls = 0usize;

    for dir_entry in entries.flatten() {
        if !dir_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        let ledger_path = dir_entry.path().join("ledger.jsonl");
        let Ok(raw) =
            crate::paths::read_bounded_text_file(&ledger_path, crate::paths::MAX_TEXT_FILE_BYTES)
        else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = json::parse(trimmed) else {
                continue;
            };
            if val.get_str("outcome") != Some("ok") {
                continue;
            }
            if val.get_str("model") != Some(target) {
                continue;
            }
            let Some(ms) = val.get_u64("elapsed_ms").filter(|&m| m > 0) else {
                continue;
            };
            let ct = val.get_u64("completion_tokens").unwrap_or(0);
            total_ms = total_ms.saturating_add(ms);
            total_completion_tok = total_completion_tok.saturating_add(ct);
            calls += 1;
        }
    }
    if calls == 0 || total_ms == 0 {
        return None;
    }
    let avg_ms = total_ms / (calls as u64);
    let avg_secs_per_call = avg_ms.div_ceil(1000).max(1);
    #[allow(clippy::cast_precision_loss)]
    let tokens_per_sec = (total_completion_tok as f64) / ((total_ms as f64) / 1000.0);
    Some(LocalThroughputStats {
        model: target.to_owned(),
        calls_observed: calls,
        avg_secs_per_call,
        tokens_per_sec,
    })
}

impl QuotaPlan {
    /// Serializes the plan to a [`JsonValue`].
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let cap_val = self
            .effective_metered_cap_cents
            .map_or(JsonValue::Null, JsonValue::u64);
        let ctx_val = self
            .served_context_window
            .map_or(JsonValue::Null, JsonValue::u64);
        let wall_val = self
            .estimated_wall_secs
            .map_or(JsonValue::Null, JsonValue::u64);
        let tp_val = self
            .throughput_note
            .as_deref()
            .map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(self.schema_version)),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            (
                "planned_at_epoch_secs".into(),
                JsonValue::u64(self.planned_at_epoch_secs),
            ),
            (
                "quota_views".into(),
                JsonValue::Array(self.quota_views.iter().map(QuotaView::to_json).collect()),
            ),
            (
                "blocked_routes".into(),
                JsonValue::Array(
                    self.blocked_routes
                        .iter()
                        .map(BlockedRoute::to_json)
                        .collect(),
                ),
            ),
            (
                "stage_budgets".into(),
                JsonValue::Array(
                    self.stage_budgets
                        .iter()
                        .map(StageBudget::to_json)
                        .collect(),
                ),
            ),
            (
                "total_reserved_calls".into(),
                JsonValue::u64(self.total_reserved_calls),
            ),
            (
                "total_projected_cost_cents".into(),
                JsonValue::u64(self.total_projected_cost_cents),
            ),
            ("effective_metered_cap_cents".into(), cap_val),
            ("served_context_window".into(), ctx_val),
            ("estimated_wall_secs".into(), wall_val),
            ("throughput_note".into(), tp_val),
            ("stop_condition".into(), self.stop_condition.to_json()),
        ])
    }

    /// Writes `plan.json` to disk.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::Io`] on write failure.
    pub fn write_to_file(&self, path: &Path) -> Result<(), PlanError> {
        write_atomic(path, self.to_json().to_pretty_string().as_bytes())?;
        Ok(())
    }

    /// Formats a human-readable dry-run summary for `homeworky plan`.
    #[must_use]
    pub fn format_text(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::new();
        let _ = writeln!(
            out,
            "Quota plan (dry run, zero calls made) for job '{}':",
            self.job_id
        );
        let _ = writeln!(out, "Routes and quota views:");
        for q in &self.quota_views {
            let win_desc: Vec<String> = q
                .windows
                .iter()
                .map(|w| format!("{}={}", w.name, w.remaining))
                .collect();
            let _ = writeln!(
                out,
                "  - {} [pool={}, ready={}, source={}]: {}",
                q.route_id,
                q.billing.as_str(),
                q.ready,
                q.source,
                win_desc.join(", ")
            );
        }
        if !self.blocked_routes.is_empty() {
            let _ = writeln!(out, "Excluded routes:");
            for b in &self.blocked_routes {
                let _ = writeln!(
                    out,
                    "  - {} [{}]: {}",
                    b.route_id,
                    b.billing.as_str(),
                    b.reason
                );
            }
        }
        let _ = writeln!(out, "Stage reservations:");
        for sb in &self.stage_budgets {
            let _ = writeln!(
                out,
                "  - {:<8} route={:<12} pool={:<12} versions={} loops={} judge={} calls={} tokens={} ({}) cost_cents={}",
                sb.stage.name(),
                sb.route_id,
                sb.billing.as_str(),
                sb.versions,
                sb.max_loops,
                sb.judge_passes,
                sb.reserved_calls,
                sb.projected_tokens,
                sb.basis.as_str(),
                sb.projected_cost_cents
            );
        }
        let _ = writeln!(
            out,
            "Totals: reserved_calls={}, projected_cost_cents={}",
            self.total_reserved_calls, self.total_projected_cost_cents
        );
        if let Some(secs) = self.estimated_wall_secs {
            let mins = secs / 60;
            let rem = secs % 60;
            let basis = self.throughput_note.as_deref().unwrap_or("observed ledger");
            if mins > 0 {
                let _ = writeln!(
                    out,
                    "Estimated wall-clock time: ~{mins}m {rem:02}s ({basis})"
                );
            } else {
                let _ = writeln!(out, "Estimated wall-clock time: ~{secs}s ({basis})");
            }
        }
        let _ = writeln!(
            out,
            "Stop condition: {}",
            self.stop_condition.to_json().to_compact_string()
        );
        out
    }
}

/// Inputs to the deterministic quota planner.
#[derive(Clone, Debug)]
pub struct PlanInput {
    /// Target job identifier.
    pub job_id: String,
    /// Number of tasks/sections in the assignment (used to size Build reservations).
    pub task_count: u64,
    /// Target word count upper bound if specified.
    pub target_words: Option<u64>,
    /// Current Unix timestamp in seconds.
    pub now_epoch_secs: u64,
    /// User configuration (caps and enabled routes).
    pub config: Config,
    /// Observed quota views for routes.
    pub quota_views: Vec<QuotaView>,
    /// Prior ledger observations (from `ledger.jsonl`, empty on first run).
    pub ledger: Vec<LedgerEntry>,
}

impl PlanInput {
    /// Builds a [`PlanInput`] from a [`Requirements`] document, [`RouteInventory`], [`Config`], and ledger.
    #[must_use]
    pub fn from_job(
        reqs: &Requirements,
        inventory: &RouteInventory,
        config: Config,
        ledger: Vec<LedgerEntry>,
        now_epoch_secs: u64,
    ) -> Self {
        let quota_views = inventory
            .routes
            .iter()
            .map(|r| QuotaView::from_detected(r, now_epoch_secs))
            .collect();
        let target_words = reqs
            .format_rules
            .word_count_max
            .or(reqs.format_rules.word_count_min)
            .or_else(|| {
                reqs.format_rules
                    .page_count_max
                    .map(|p| p.saturating_mul(250))
            });
        Self {
            job_id: reqs.job_id.clone(),
            task_count: (reqs.tasks.len() as u64).max(1),
            target_words,
            now_epoch_secs,
            config,
            quota_views,
            ledger,
        }
    }
}

/// Stages planned by the quota planner (stages 2 through 9).
const PLANNED_STAGES: [Stage; 8] = [
    Stage::Research,
    Stage::Outline,
    Stage::Build,
    Stage::Refine,
    Stage::Loop,
    Stage::Qa,
    Stage::Polish,
    Stage::Voice,
];

/// Loads all valid ledger entries across every job under `<data-dir>/work/*/ledger.jsonl`.
///
/// Ensures weekly spend caps (`paid_cap_per_week_cents`) aggregate observed metered spend
/// across all jobs in the workspace rather than resetting to zero on each new job.
#[must_use]
pub fn read_workspace_ledger(data_dir: &DataDir) -> Vec<LedgerEntry> {
    let work_root = data_dir.work_root();
    let Ok(entries) = fs::read_dir(&work_root) else {
        return Vec::new();
    };
    let mut dirs: Vec<std::path::PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| validate_id(name).is_ok())
        })
        .collect();
    dirs.sort();

    let mut all = Vec::new();
    for dir in dirs {
        let ledger_path = dir.join("ledger.jsonl");
        if let Ok(items) = read_ledger(&ledger_path) {
            all.extend(items);
        }
    }
    all
}

/// Explicit run-time overrides applied when computing a [`QuotaPlan`] (Issue #41).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanOverrides {
    /// Explicit writer model selected via `--model`.
    pub writer_model: Option<String>,
    /// Explicit judge model selected via `--judge-model`.
    pub judge_model: Option<String>,
    /// Explicit Stage 4 candidate version count (`--versions`).
    pub versions: Option<u64>,
    /// Explicit Stage 6 maximum loop count (`--max-loops`).
    pub max_loops: Option<u64>,
    /// Served context window probed from the local server (Ollama `/api/ps` or llama.cpp `/props`).
    pub served_context_window: Option<u64>,
}

/// Computes a deterministic [`QuotaPlan`] without making any model or network calls.
#[must_use]
pub fn compute_plan(input: &PlanInput) -> QuotaPlan {
    compute_plan_with_overrides(input, &PlanOverrides::default())
}

/// Computes a deterministic [`QuotaPlan`] while honoring explicit model, version, and loop
/// overrides from `homeworky plan` or `homeworky run`.
#[must_use]
pub fn compute_plan_with_overrides(input: &PlanInput, overrides: &PlanOverrides) -> QuotaPlan {
    if let Some(refusal) = input
        .ledger
        .iter()
        .find(|e| e.job_id == input.job_id && e.outcome == CallOutcome::Refusal)
    {
        return empty_plan(
            input,
            Vec::new(),
            None,
            StopCondition::HaltedByRefusal {
                route_id: refusal.route_id.clone(),
                model: refusal.model.clone(),
            },
        );
    }

    let (avg_tokens_by_route, run_spent_cents, week_spent_cents) =
        summarize_ledger(&input.ledger, &input.job_id, input.now_epoch_secs);
    let effective_metered_cap =
        compute_remaining_metered_cap(&input.config, run_spent_cents, week_spent_cents);

    let (eligible, blocked, earliest_reset) = filter_eligible_routes(input, effective_metered_cap);
    let Some(primary) = eligible.first().copied() else {
        let stop = match earliest_reset {
            Some((route_id, resets_at_epoch_secs)) => StopCondition::WaitForReset {
                route_id,
                resets_at_epoch_secs,
            },
            None => StopCondition::NoEligibleRoute {
                reason: "no ready local, subscription, or capped metered route available".into(),
            },
        };
        return empty_plan(input, blocked, effective_metered_cap, stop);
    };

    // 4. Pick writer and distinct-family judge models (honoring explicit CLI overrides first).
    let (writer_model, judge_model) = resolve_plan_models(primary, overrides);

    // 5. Determine per-call token basis and cost per call.
    let (tokens_per_call, basis) = match avg_tokens_by_route.get(&primary.route_id) {
        Some(&measured) => (measured.max(100), CostBasis::Measured),
        None => (INITIAL_TOKENS_PER_CALL_ESTIMATE, CostBasis::Estimate),
    };
    let cost_per_call_cents = match primary.billing {
        BillingPool::Metered => {
            let rate = primary.pricing_cents_per_1k_tokens.unwrap_or(0);
            tokens_per_call.saturating_mul(rate).div_ceil(1000)
        }
        BillingPool::Local | BillingPool::Subscription | BillingPool::Unknown => 0,
    };

    // 6. Compute maximum affordable calls for this run.
    let max_calls_by_quota = primary.min_known_remaining_units();
    let max_calls_by_cap = if primary.billing == BillingPool::Metered {
        let cap = effective_metered_cap.unwrap_or(0);
        Some(cap.checked_div(cost_per_call_cents).unwrap_or(cap))
    } else {
        None
    };
    let call_ceiling = match (max_calls_by_quota, max_calls_by_cap) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let generous_budget =
        primary.billing == BillingPool::Local && call_ceiling.is_none_or(|c| c >= 20);

    // 7. Reserve all stages upfront; shrink versions/loops to tight mode if ceiling is small.
    let (stage_budgets, stop_condition) = allocate_stages(
        primary,
        writer_model.as_deref(),
        judge_model.as_deref(),
        input.task_count,
        tokens_per_call,
        cost_per_call_cents,
        basis,
        generous_budget,
        call_ceiling,
        overrides.versions,
        overrides.max_loops,
    );

    let total_reserved_calls: u64 = stage_budgets
        .iter()
        .map(|s| s.reserved_calls)
        .fold(0_u64, u64::saturating_add);
    let total_projected_cost_cents: u64 = stage_budgets
        .iter()
        .map(|s| s.projected_cost_cents)
        .fold(0_u64, u64::saturating_add);

    QuotaPlan {
        schema_version: PLAN_SCHEMA_VERSION,
        job_id: input.job_id.clone(),
        planned_at_epoch_secs: input.now_epoch_secs,
        quota_views: input.quota_views.clone(),
        blocked_routes: blocked,
        stage_budgets,
        total_reserved_calls,
        total_projected_cost_cents,
        effective_metered_cap_cents: if primary.billing == BillingPool::Metered {
            effective_metered_cap
        } else {
            None
        },
        served_context_window: overrides.served_context_window,
        estimated_wall_secs: None,
        throughput_note: None,
        stop_condition,
    }
}

#[allow(clippy::too_many_arguments)]
fn allocate_stages(
    primary: &QuotaView,
    writer_model: Option<&str>,
    judge_model: Option<&str>,
    task_count: u64,
    tokens_per_call: u64,
    cost_per_call_cents: u64,
    basis: CostBasis,
    generous_budget: bool,
    call_ceiling: Option<u64>,
    versions_override: Option<u64>,
    max_loops_override: Option<u64>,
) -> (Vec<StageBudget>, StopCondition) {
    // Baseline full allocation (generous vs tight).
    let section_factor = task_count.clamp(1, 6);
    let mut budgets = build_stage_templates(
        primary,
        writer_model,
        judge_model,
        section_factor,
        tokens_per_call,
        cost_per_call_cents,
        basis,
        generous_budget,
        versions_override,
        max_loops_override,
    );

    let total_calls = |items: &[StageBudget]| -> u64 {
        items
            .iter()
            .map(|s| s.reserved_calls)
            .fold(0_u64, u64::saturating_add)
    };

    // If generous exceeds ceiling, downgrade cleanly to tight single-version mode first.
    if let Some(ceiling) = call_ceiling
        && total_calls(&budgets) > ceiling
        && generous_budget
    {
        budgets = build_stage_templates(
            primary,
            writer_model,
            judge_model,
            1,
            tokens_per_call,
            cost_per_call_cents,
            basis,
            false,
            versions_override.map(|v| v.min(1)),
            max_loops_override.map(|l| l.min(1)),
        );
    }

    // If tight mode still exceeds ceiling, allocate prefix of stages that fit and stop cleanly for resume.
    if let Some(ceiling) = call_ceiling
        && total_calls(&budgets) > ceiling
    {
        let mut fitting = Vec::new();
        let mut used = 0_u64;
        for sb in budgets {
            if used.saturating_add(sb.reserved_calls) <= ceiling {
                used = used.saturating_add(sb.reserved_calls);
                fitting.push(sb);
            } else {
                break;
            }
        }
        let stop = match fitting.last() {
            Some(last) => StopCondition::StopForBudget {
                after_stage: last.stage,
                reason: format!(
                    "call ceiling ({ceiling}) reached after '{}'; run `homeworky resume` later",
                    last.stage.name()
                ),
            },
            None => StopCondition::NoEligibleRoute {
                reason: format!("call ceiling ({ceiling}) is too small to run stage 2 (research)"),
            },
        };
        return (fitting, stop);
    }

    (budgets, StopCondition::CompleteAllStages)
}

#[allow(clippy::too_many_arguments)]
fn build_stage_templates(
    primary: &QuotaView,
    writer_model: Option<&str>,
    judge_model: Option<&str>,
    section_factor: u64,
    tokens_per_call: u64,
    cost_per_call_cents: u64,
    basis: CostBasis,
    generous: bool,
    versions_override: Option<u64>,
    max_loops_override: Option<u64>,
) -> Vec<StageBudget> {
    let mut out = Vec::with_capacity(PLANNED_STAGES.len());
    for stage in PLANNED_STAGES {
        let (versions, max_loops, judge_passes, calls) = match stage {
            Stage::Research => {
                if generous {
                    (2, 1, 0, 2)
                } else {
                    (1, 0, 0, 1)
                }
            }
            Stage::Outline => {
                // 3 short perspectives + 1 outline synthesis when generous; 1 combined call when tight.
                if generous { (1, 1, 0, 4) } else { (1, 0, 0, 1) }
            }
            Stage::Build => {
                if let Some(v_req) = versions_override {
                    let v = v_req.max(1);
                    let pairs = v.saturating_mul(v.saturating_sub(1)) / 2;
                    let judge_calls_per_sec = pairs.saturating_mul(2);
                    let j = u64::from(v > 1);
                    let calls =
                        section_factor.saturating_mul(v.saturating_add(judge_calls_per_sec));
                    (v, 0, j, calls.max(1))
                } else if generous {
                    let v = 2;
                    let j = 1;
                    // v versions + pairwise AB/BA judging per section
                    (v, 0, j, section_factor.saturating_mul(v).saturating_add(2))
                } else {
                    (1, 0, 0, 1)
                }
            }
            Stage::Refine | Stage::Polish | Stage::Voice | Stage::Intake => (1, 0, 0, 1),
            Stage::Loop => {
                if let Some(loops_req) = max_loops_override {
                    (1, loops_req, 0, loops_req)
                } else if generous {
                    (1, 2, 0, 2)
                } else {
                    (1, 1, 0, 1)
                }
            }
            Stage::Qa => {
                if generous {
                    (1, 1, 1, 2)
                } else {
                    (1, 0, 1, 1)
                }
            }
        };

        out.push(StageBudget {
            stage,
            route_id: primary.route_id.clone(),
            model: writer_model.map(str::to_owned),
            judge_model: if judge_passes > 0 {
                judge_model.map(str::to_owned)
            } else {
                None
            },
            billing: primary.billing,
            versions,
            max_loops,
            judge_passes,
            reserved_calls: calls,
            projected_tokens: calls.saturating_mul(tokens_per_call),
            projected_cost_cents: calls.saturating_mul(cost_per_call_cents),
            basis,
        });
    }
    out
}

fn empty_plan(
    input: &PlanInput,
    blocked_routes: Vec<BlockedRoute>,
    effective_metered_cap_cents: Option<u64>,
    stop_condition: StopCondition,
) -> QuotaPlan {
    QuotaPlan {
        schema_version: PLAN_SCHEMA_VERSION,
        job_id: input.job_id.clone(),
        planned_at_epoch_secs: input.now_epoch_secs,
        quota_views: input.quota_views.clone(),
        blocked_routes,
        stage_budgets: Vec::new(),
        total_reserved_calls: 0,
        total_projected_cost_cents: 0,
        effective_metered_cap_cents,
        served_context_window: None,
        estimated_wall_secs: None,
        throughput_note: None,
        stop_condition,
    }
}

fn filter_eligible_routes(
    input: &PlanInput,
    effective_metered_cap: Option<u64>,
) -> (Vec<&QuotaView>, Vec<BlockedRoute>, Option<(String, u64)>) {
    let mut eligible: Vec<&QuotaView> = Vec::new();
    let mut blocked: Vec<BlockedRoute> = Vec::new();
    let mut earliest_reset: Option<(String, u64)> = None;

    for qv in &input.quota_views {
        if !qv.ready {
            blocked.push(BlockedRoute {
                route_id: qv.route_id.clone(),
                billing: qv.billing,
                reason: "route not ready or not opted in".into(),
            });
            continue;
        }
        if let Some(reset_ts) = qv.exhausted_until(input.now_epoch_secs) {
            blocked.push(BlockedRoute {
                route_id: qv.route_id.clone(),
                billing: qv.billing,
                reason: format!("window exhausted until epoch {reset_ts}"),
            });
            if earliest_reset
                .as_ref()
                .is_none_or(|(_, cur)| reset_ts < *cur)
            {
                earliest_reset = Some((qv.route_id.clone(), reset_ts));
            }
            continue;
        }
        match qv.billing {
            BillingPool::Local | BillingPool::Subscription => eligible.push(qv),
            BillingPool::Metered => {
                if matches!(qv.pricing_cents_per_1k_tokens, None | Some(0)) {
                    blocked.push(BlockedRoute {
                        route_id: qv.route_id.clone(),
                        billing: qv.billing,
                        reason: "unknown or zero pricing blocks metered route".into(),
                    });
                } else if input.config.paid_cap_per_run_cents.is_none()
                    || input.config.paid_cap_per_week_cents.is_none()
                {
                    blocked.push(BlockedRoute {
                        route_id: qv.route_id.clone(),
                        billing: qv.billing,
                        reason: "metered route requires explicit per-run and per-week caps".into(),
                    });
                } else if effective_metered_cap == Some(0) {
                    blocked.push(BlockedRoute {
                        route_id: qv.route_id.clone(),
                        billing: qv.billing,
                        reason: "remaining per-run or per-week metered spend cap is 0 cents".into(),
                    });
                } else {
                    eligible.push(qv);
                }
            }
            BillingPool::Unknown => {
                blocked.push(BlockedRoute {
                    route_id: qv.route_id.clone(),
                    billing: qv.billing,
                    reason: "unknown billing pool cannot be scheduled automatically".into(),
                });
            }
        }
    }

    eligible.sort_by_key(|qv| (pool_priority(qv.billing), qv.route_id.as_str()));
    (eligible, blocked, earliest_reset)
}

fn pool_priority(pool: BillingPool) -> u8 {
    match pool {
        BillingPool::Local => 0,
        BillingPool::Subscription => 1,
        BillingPool::Metered => 2,
        BillingPool::Unknown => 3,
    }
}

fn summarize_ledger(
    entries: &[LedgerEntry],
    job_id: &str,
    now_epoch_secs: u64,
) -> (HashMap<String, u64>, u64, u64) {
    let mut totals: HashMap<String, (u64, u64)> = HashMap::new();
    let mut run_spent = 0_u64;
    let mut week_spent = 0_u64;
    let week_cutoff = now_epoch_secs.saturating_sub(7 * SECS_PER_DAY);

    for e in entries {
        if e.outcome == CallOutcome::Ok {
            let tok = e.prompt_tokens.saturating_add(e.completion_tokens);
            let entry = totals.entry(e.route_id.clone()).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(tok);
            entry.1 = entry.1.saturating_add(1);
        }
        if e.job_id == job_id {
            run_spent = run_spent.saturating_add(e.observed_cost_cents);
        }
        if e.timestamp_epoch_secs >= week_cutoff {
            week_spent = week_spent.saturating_add(e.observed_cost_cents);
        }
    }

    let averages = totals
        .into_iter()
        .filter(|(_, (_, count))| *count > 0)
        .map(|(route, (sum, count))| (route, sum / count))
        .collect();
    (averages, run_spent, week_spent)
}

fn compute_remaining_metered_cap(
    config: &Config,
    run_spent_cents: u64,
    week_spent_cents: u64,
) -> Option<u64> {
    let run_cap = config.paid_cap_per_run_cents?;
    let week_cap = config.paid_cap_per_week_cents?;
    let rem_run = run_cap.saturating_sub(run_spent_cents);
    let rem_week = week_cap.saturating_sub(week_spent_cents);
    Some(rem_run.min(rem_week))
}

fn resolve_plan_models(
    primary: &QuotaView,
    overrides: &PlanOverrides,
) -> (Option<String>, Option<String>) {
    let (auto_writer, auto_judge) = pick_writer_and_judge_models(primary);
    let writer = overrides
        .writer_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(auto_writer);
    let judge = overrides
        .judge_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(auto_judge);
    (writer, judge)
}

/// Returns `true` when `model` looks like a text-embedding or reranker model rather than a
/// chat/completion writer model.
#[must_use]
pub fn is_likely_embedding_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let stem = lower.rsplit('/').next().unwrap_or(&lower);
    stem.contains("embed")
        || stem.contains("rerank")
        || stem.starts_with("bge-")
        || stem.starts_with("e5-")
        || stem.starts_with("gte-")
        || stem.starts_with("all-minilm")
        || stem.starts_with("snowflake-arctic-embed")
}

/// Picks a writer model and, when available, a judge model from a distinct model family,
/// skipping obvious embedding/reranker models when chat models are present.
#[must_use]
pub fn pick_writer_and_judge_models(qv: &QuotaView) -> (Option<String>, Option<String>) {
    let chat_models: Vec<&String> = qv
        .models
        .iter()
        .filter(|m| !is_likely_embedding_model(m))
        .collect();
    let pool: Vec<&String> = if chat_models.is_empty() {
        qv.models.iter().collect()
    } else {
        chat_models
    };
    let Some(writer) = pool.first().map(|s| (*s).clone()) else {
        return (None, None);
    };
    let writer_family = model_family(&writer);
    let judge = pool
        .iter()
        .find(|m| model_family(m) != writer_family)
        .map(|s| (*s).clone())
        .or_else(|| Some(writer.clone()));
    (Some(writer), judge)
}

/// Extracts a coarse model family prefix (for example `"qwen"` from `"qwen3.6:27b"`).
#[must_use]
pub fn model_family(model: &str) -> String {
    let lower = model.to_ascii_lowercase();
    let stem = lower.rsplit('/').next().unwrap_or(&lower);
    let prefix: String = stem.chars().take_while(char::is_ascii_alphabetic).collect();
    if prefix.is_empty() {
        stem.to_owned()
    } else {
        prefix
    }
}

/// Errors produced by quota planning and ledger persistence.
#[derive(Debug)]
pub enum PlanError {
    /// Invalid or missing field in JSON / JSONL.
    InvalidData(&'static str),
    /// JSON syntax error.
    Json(JsonError),
    /// Filesystem I/O error.
    Io(io::Error),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidData(msg) => write!(f, "invalid plan/ledger data: {msg}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<JsonError> for PlanError {
    fn from(value: JsonError) -> Self {
        Self::Json(value)
    }
}

impl From<io::Error> for PlanError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
