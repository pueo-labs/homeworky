//! Psychometric reliability, significance testing, and LLM-as-a-Judge bias diagnostics
//! (`zero external dependencies`).
//!
//! Implements:
//! - Exact two-sided binomial sign-test `p`-value and Wilson 95% score confidence interval.
//! - Inter-rater reliability via Cohen's kappa (`pairs`) and Krippendorff's alpha
//!   (nominal and ordinal, supporting arbitrary missingness and variable rater counts).
//! - AB/BA position-consistency, primacy bias index, and verbosity/length bias diagnostics.

use crate::json::JsonValue;

/// Single AB/BA blind evaluation observation consumed by [`JudgeBiasDiagnostics::compute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JudgePairObservation {
    /// Baseline draft word count.
    pub baseline_words: usize,
    /// Pipeline draft word count.
    pub pipeline_words: usize,
    /// Raw AB verdict (`"A"` = baseline, `"B"` = pipeline, `"TIE"`).
    pub ab_choice: String,
    /// Raw BA verdict (`"A"` = pipeline, `"B"` = baseline, `"TIE"`).
    pub ba_choice: String,
    /// `true` when the combined verdict was `pipeline_win`.
    pub is_pipeline_win: bool,
    /// `true` when the combined verdict was `baseline_win`.
    pub is_baseline_win: bool,
}

/// Psychometric and position/verbosity bias summary across a blind pairwise eval suite.
#[derive(Clone, Debug, PartialEq)]
pub struct JudgeBiasDiagnostics {
    /// Total fixtures evaluated.
    pub total_fixtures: usize,
    /// Fixtures with a consistent directional winner (`pipeline_win + baseline_win`).
    pub decisive_verdicts: usize,
    /// Fraction of fixtures where AB and BA mapped to the exact same winner or both called a tie.
    pub position_consistency_rate: f64,
    /// Primacy vs recency skew across `2 * N` calls (`(choose_A - choose_B) / (2 * N)`).
    pub primacy_bias_index: f64,
    /// Fraction of individual decisive judge calls choosing the strictly longer draft.
    pub verbosity_bias_rate: f64,
    /// Mean word-length ratio (`chosen / rejected`) across decisive calls (`1.0` when none).
    pub mean_chosen_to_rejected_len_ratio: f64,
    /// Cohen's kappa between AB's mapped choice and BA's mapped choice (`Pipeline`, `Baseline`, `Tie`).
    pub order_agreement_kappa: f64,
    /// Exact two-sided binomial sign-test `p`-value across `decisive_verdicts` (`1.0` if `0`).
    pub sign_test_p_value: f64,
    /// Wilson 95% score confidence interval for `pipeline_wins / decisive_verdicts`.
    pub pipeline_win_rate_ci95: (f64, f64),
}

impl JudgeBiasDiagnostics {
    /// Computes all bias and significance metrics from per-fixture AB/BA observations.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn compute(observations: &[JudgePairObservation]) -> Self {
        let total_fixtures = observations.len();
        if total_fixtures == 0 {
            return Self {
                total_fixtures: 0,
                decisive_verdicts: 0,
                position_consistency_rate: 1.0,
                primacy_bias_index: 0.0,
                verbosity_bias_rate: 0.0,
                mean_chosen_to_rejected_len_ratio: 1.0,
                order_agreement_kappa: 1.0,
                sign_test_p_value: 1.0,
                pipeline_win_rate_ci95: (0.0, 1.0),
            };
        }

        let mut consistent = 0usize;
        let mut choose_a = 0isize;
        let mut choose_b = 0isize;
        let mut chose_longer = 0usize;
        let mut decisive_calls = 0usize;
        let mut len_ratio_sum = 0.0_f64;
        let mut pipeline_wins = 0usize;
        let mut baseline_wins = 0usize;
        let mut kappa_pairs = Vec::with_capacity(total_fixtures);

        for obs in observations {
            if obs.is_pipeline_win {
                pipeline_wins += 1;
            } else if obs.is_baseline_win {
                baseline_wins += 1;
            }

            let ab_cat = map_ab_category(&obs.ab_choice);
            let ba_cat = map_ba_category(&obs.ba_choice);
            if ab_cat == ba_cat {
                consistent += 1;
            }
            kappa_pairs.push((ab_cat, ba_cat));

            record_call_bias(
                &obs.ab_choice,
                obs.baseline_words,
                obs.pipeline_words,
                &mut choose_a,
                &mut choose_b,
                &mut chose_longer,
                &mut decisive_calls,
                &mut len_ratio_sum,
            );
            record_call_bias(
                &obs.ba_choice,
                obs.pipeline_words,
                obs.baseline_words,
                &mut choose_a,
                &mut choose_b,
                &mut chose_longer,
                &mut decisive_calls,
                &mut len_ratio_sum,
            );
        }

        let decisive_verdicts = pipeline_wins + baseline_wins;
        let position_consistency_rate = consistent as f64 / total_fixtures as f64;
        let primacy_bias_index =
            (choose_a - choose_b) as f64 / (total_fixtures.saturating_mul(2)) as f64;
        let (verbosity_bias_rate, mean_chosen_to_rejected_len_ratio) = if decisive_calls == 0 {
            (0.0, 1.0)
        } else {
            (
                chose_longer as f64 / decisive_calls as f64,
                len_ratio_sum / decisive_calls as f64,
            )
        };
        let order_agreement_kappa = cohens_kappa(&kappa_pairs, 3);
        let sign_test_p_value = exact_binomial_two_sided_p(pipeline_wins, decisive_verdicts);
        let pipeline_win_rate_ci95 = wilson_ci_95(pipeline_wins, decisive_verdicts);

        Self {
            total_fixtures,
            decisive_verdicts,
            position_consistency_rate,
            primacy_bias_index,
            verbosity_bias_rate,
            mean_chosen_to_rejected_len_ratio,
            order_agreement_kappa,
            sign_test_p_value,
            pipeline_win_rate_ci95,
        }
    }

    /// Serializes diagnostics to JSON using finite numeric fields.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "total_fixtures".into(),
                JsonValue::u64(self.total_fixtures as u64),
            ),
            (
                "decisive_verdicts".into(),
                JsonValue::u64(self.decisive_verdicts as u64),
            ),
            (
                "position_consistency_rate".into(),
                JsonValue::f64(self.position_consistency_rate),
            ),
            (
                "primacy_bias_index".into(),
                JsonValue::f64(self.primacy_bias_index),
            ),
            (
                "verbosity_bias_rate".into(),
                JsonValue::f64(self.verbosity_bias_rate),
            ),
            (
                "mean_chosen_to_rejected_len_ratio".into(),
                JsonValue::f64(self.mean_chosen_to_rejected_len_ratio),
            ),
            (
                "order_agreement_kappa".into(),
                JsonValue::f64(self.order_agreement_kappa),
            ),
            (
                "sign_test_p_value".into(),
                JsonValue::f64(self.sign_test_p_value),
            ),
            (
                "pipeline_win_rate_ci95".into(),
                JsonValue::Array(vec![
                    JsonValue::f64(self.pipeline_win_rate_ci95.0),
                    JsonValue::f64(self.pipeline_win_rate_ci95.1),
                ]),
            ),
        ])
    }
}

fn map_ab_category(choice: &str) -> usize {
    match choice {
        "B" => 0,
        "A" => 1,
        _ => 2,
    }
}

fn map_ba_category(choice: &str) -> usize {
    match choice {
        "A" => 0,
        "B" => 1,
        _ => 2,
    }
}

#[allow(clippy::too_many_arguments, clippy::cast_precision_loss)]
fn record_call_bias(
    raw_choice: &str,
    a_words: usize,
    b_words: usize,
    choose_a: &mut isize,
    choose_b: &mut isize,
    chose_longer: &mut usize,
    decisive_calls: &mut usize,
    len_ratio_sum: &mut f64,
) {
    let (chosen, rejected) = match raw_choice {
        "A" => {
            *choose_a += 1;
            (a_words, b_words)
        }
        "B" => {
            *choose_b += 1;
            (b_words, a_words)
        }
        _ => return,
    };
    *decisive_calls += 1;
    if chosen > rejected {
        *chose_longer += 1;
    }
    *len_ratio_sum += (chosen.max(1) as f64) / (rejected.max(1) as f64);
}

/// Computes the exact two-sided binomial sign-test `p`-value under `p = 0.5`.
///
/// Returns `1.0` when `total == 0`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn exact_binomial_two_sided_p(wins: usize, total: usize) -> f64 {
    if total == 0 {
        return 1.0;
    }
    let clamped = wins.min(total);
    let tail_k = clamped.min(total - clamped);

    let mut ln_fact = vec![0.0_f64; total + 1];
    for i in 1..=total {
        ln_fact[i] = ln_fact[i - 1] + (i as f64).ln();
    }
    let log_half_pow_n = -(total as f64) * std::f64::consts::LN_2;

    let mut one_sided = 0.0_f64;
    for k in 0..=tail_k {
        let log_prob = ln_fact[total] - ln_fact[k] - ln_fact[total - k] + log_half_pow_n;
        one_sided += log_prob.exp();
    }
    (2.0 * one_sided).clamp(0.0, 1.0)
}

/// Computes the Wilson 95% score confidence interval `(low, high)` for a proportion.
///
/// Returns `(0.0, 1.0)` when `total == 0`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn wilson_ci_95(successes: usize, total: usize) -> (f64, f64) {
    const Z: f64 = 1.959_963_984_540_054;
    if total == 0 {
        return (0.0, 1.0);
    }
    let k = successes.min(total) as f64;
    let n = total as f64;
    let p_hat = k / n;
    let z2 = Z * Z;
    let denom = 1.0 + z2 / n;
    let center = (p_hat + z2 / (2.0 * n)) / denom;
    let half = (Z / denom) * ((p_hat * (1.0 - p_hat) / n) + z2 / (4.0 * n * n)).sqrt();
    (
        (center - half).clamp(0.0, 1.0),
        (center + half).clamp(0.0, 1.0),
    )
}

/// Computes unweighted Cohen's kappa over paired categorical ratings `0..num_categories`.
///
/// Returns `1.0` on empty inputs or perfect agreement, and `0.0` when chance agreement equals `1.0`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn cohens_kappa(pairs: &[(usize, usize)], num_categories: usize) -> f64 {
    if pairs.is_empty() || num_categories == 0 {
        return 1.0;
    }
    let valid: Vec<(usize, usize)> = pairs
        .iter()
        .copied()
        .filter(|&(a, b)| a < num_categories && b < num_categories)
        .collect();
    if valid.is_empty() {
        return 1.0;
    }
    let mut r1 = vec![0usize; num_categories];
    let mut r2 = vec![0usize; num_categories];
    let mut agree = 0usize;
    for &(a, b) in &valid {
        r1[a] += 1;
        r2[b] += 1;
        if a == b {
            agree += 1;
        }
    }
    let n = valid.len() as f64;
    let p_o = agree as f64 / n;
    let p_e: f64 = r1
        .iter()
        .zip(&r2)
        .map(|(&c1, &c2)| (c1 as f64) * (c2 as f64))
        .sum::<f64>()
        / (n * n);
    if (p_o - 1.0).abs() <= f64::EPSILON {
        return 1.0;
    }
    if 1.0 - p_e <= f64::EPSILON {
        return 0.0;
    }
    ((p_o - p_e) / (1.0 - p_e)).clamp(-1.0, 1.0)
}

/// Computes Krippendorff's alpha (`nominal` metric) over `units x raters` with optional `None` gaps.
#[must_use]
pub fn krippendorff_alpha_nominal(units: &[Vec<Option<usize>>]) -> f64 {
    krippendorff_alpha_with_metric(units, false)
}

/// Computes Krippendorff's alpha (`ordinal` rank-sum metric) over `units x raters` with optional `None` gaps.
#[must_use]
pub fn krippendorff_alpha_ordinal(units: &[Vec<Option<usize>>]) -> f64 {
    krippendorff_alpha_with_metric(units, true)
}

#[allow(clippy::cast_precision_loss)]
fn krippendorff_alpha_with_metric(units: &[Vec<Option<usize>>], is_ordinal: bool) -> f64 {
    let valid_units: Vec<Vec<usize>> = units
        .iter()
        .map(|u| u.iter().flatten().copied().collect::<Vec<_>>())
        .filter(|vals| vals.len() >= 2)
        .collect();
    if valid_units.is_empty() {
        return 1.0;
    }

    let max_cat = valid_units
        .iter()
        .flat_map(|u| u.iter().copied())
        .max()
        .unwrap_or(0);
    let mut freqs = vec![0usize; max_cat + 1];
    let mut total_values = 0usize;
    for u in &valid_units {
        total_values += u.len();
        for &c in u {
            freqs[c] += 1;
        }
    }
    if total_values < 2 {
        return 1.0;
    }

    let mut d_o_weighted = 0.0_f64;
    for u in &valid_units {
        let m_minus_1 = (u.len() - 1) as f64;
        let mut unit_sum = 0.0_f64;
        for (i, &c1) in u.iter().enumerate() {
            for (j, &c2) in u.iter().enumerate() {
                if i != j {
                    unit_sum += metric_delta(c1, c2, &freqs, is_ordinal);
                }
            }
        }
        d_o_weighted += unit_sum / m_minus_1;
    }
    let n = total_values as f64;
    let d_o = d_o_weighted / n;

    let mut d_e_sum = 0.0_f64;
    for (c1, &n1) in freqs.iter().enumerate() {
        if n1 == 0 {
            continue;
        }
        for (c2, &n2) in freqs.iter().enumerate() {
            if c1 != c2 && n2 > 0 {
                d_e_sum += (n1 as f64) * (n2 as f64) * metric_delta(c1, c2, &freqs, is_ordinal);
            }
        }
    }
    let d_e = d_e_sum / (n * (n - 1.0));

    if d_e <= f64::EPSILON {
        return if d_o <= f64::EPSILON { 1.0 } else { 0.0 };
    }
    1.0 - (d_o / d_e)
}

#[allow(clippy::cast_precision_loss)]
fn metric_delta(c1: usize, c2: usize, freqs: &[usize], is_ordinal: bool) -> f64 {
    if c1 == c2 {
        return 0.0;
    }
    if !is_ordinal {
        return 1.0;
    }
    let lo = c1.min(c2);
    let hi = c1.max(c2);
    let span: usize = freqs[lo..=hi].iter().sum();
    let ends = (freqs[c1] + freqs[c2]) as f64 / 2.0;
    let d = (span as f64) - ends;
    d * d
}

/// Two-parameter logistic (2PL) IRT item descriptor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrtItem {
    /// Difficulty parameter `b` on the standard normal ability scale (`[-4, 4]`).
    pub difficulty: f64,
    /// Discrimination parameter `a > 0` controlling item-characteristic curve slope.
    pub discrimination: f64,
}

/// Bayesian Expected A Posteriori (EAP) ability estimate and Fisher information summary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrtAbilityEstimate {
    /// Posterior mean latent mastery `theta` (diagnostic practice estimate, never a grade).
    pub theta: f64,
    /// Posterior standard deviation `SE(theta)`.
    pub standard_error: f64,
    /// Number of observed binary responses included.
    pub items_answered: usize,
    /// Total Fisher information evaluated at `theta`.
    pub fisher_info: f64,
}

impl IrtAbilityEstimate {
    /// Diagnostic practice-readiness tier (never shown or used as a predicted school grade).
    #[must_use]
    pub fn readiness_band(&self) -> &'static str {
        if self.theta < -0.5 {
            "foundational"
        } else if self.theta < 0.75 {
            "proficient"
        } else {
            "advanced"
        }
    }
}

/// Computes the 2PL Item Response Theory probability `P(X = 1 | theta, a, b)`.
#[must_use]
pub fn irt_2pl_prob(theta: f64, item: IrtItem) -> f64 {
    let a = item.discrimination.max(0.05);
    let logit = (a * (theta - item.difficulty)).clamp(-30.0, 30.0);
    1.0 / (1.0 + (-logit).exp())
}

/// Computes the 2PL Fisher information `I(theta) = a^2 * P(theta) * (1 - P(theta))`.
#[must_use]
pub fn irt_2pl_fisher_info(theta: f64, item: IrtItem) -> f64 {
    let a = item.discrimination.max(0.05);
    let p = irt_2pl_prob(theta, item);
    a * a * p * (1.0 - p)
}

/// Estimates latent practice readiness `theta` and posterior `SE(theta)` via Bayesian EAP
/// over a 41-point uniform quadrature on `[-4.0, 4.0]` with an `N(0, 1)` prior.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn estimate_irt_eap(responses: &[(IrtItem, bool)]) -> IrtAbilityEstimate {
    const GRID_N: usize = 41;
    const STEP: f64 = 0.2;

    if responses.is_empty() {
        return IrtAbilityEstimate {
            theta: 0.0,
            standard_error: 1.0,
            items_answered: 0,
            fisher_info: 0.0,
        };
    }

    let mut thetas = [0.0_f64; GRID_N];
    let mut log_w = [0.0_f64; GRID_N];
    let mut max_log = f64::NEG_INFINITY;

    for k in 0..GRID_N {
        let th = -4.0 + (k as f64) * STEP;
        thetas[k] = th;
        let mut lw = -0.5 * th * th;
        for &(item, correct) in responses {
            let p = irt_2pl_prob(th, item).clamp(1e-12, 1.0 - 1e-12);
            lw += if correct { p.ln() } else { (1.0 - p).ln() };
        }
        log_w[k] = lw;
        if lw > max_log {
            max_log = lw;
        }
    }

    let mut weights = [0.0_f64; GRID_N];
    let mut w_sum = 0.0_f64;
    for k in 0..GRID_N {
        let w = (log_w[k] - max_log).exp();
        weights[k] = w;
        w_sum += w;
    }
    let inv = 1.0 / w_sum.max(f64::EPSILON);

    let mut mean = 0.0_f64;
    for k in 0..GRID_N {
        weights[k] *= inv;
        mean += weights[k] * thetas[k];
    }
    let mut var = 0.0_f64;
    for k in 0..GRID_N {
        let diff = thetas[k] - mean;
        var += weights[k] * diff * diff;
    }
    let fisher_info = responses
        .iter()
        .map(|&(item, _)| irt_2pl_fisher_info(mean, item))
        .sum();

    IrtAbilityEstimate {
        theta: mean,
        standard_error: var.max(0.0).sqrt(),
        items_answered: responses.len(),
        fisher_info,
    }
}

/// Selects the candidate index maximizing 2PL Fisher information at current `theta`
/// (Maximum Fisher Information Computerized Adaptive Testing).
#[must_use]
pub fn select_next_cat_item(theta: f64, candidates: &[(usize, IrtItem)]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for &(idx, item) in candidates {
        let info = irt_2pl_fisher_info(theta, item);
        let replace = best.is_none_or(|(best_idx, best_info)| {
            info > best_info + 1e-12 || ((info - best_info).abs() <= 1e-12 && idx < best_idx)
        });
        if replace {
            best = Some((idx, info));
        }
    }
    best.map(|(idx, _)| idx)
}

/// Fits Bradley-Terry-Luce latent log-strengths across `num_items` using Hunter's iterative MM
/// algorithm with a symmetric pairwise Laplace prior (`sum_i log_strength[i] == 0.0`).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn fit_bradley_terry(num_items: usize, wins: &[(usize, usize, f64)]) -> Vec<f64> {
    const MAX_ITERS: usize = 200;
    const TOL: f64 = 1e-10;
    const PRIOR_TOTAL: f64 = 0.5;

    if num_items == 0 {
        return Vec::new();
    }
    if num_items == 1 {
        return vec![0.0];
    }

    let prior = PRIOR_TOTAL / (num_items as f64);
    let mut w = vec![0.0_f64; num_items * num_items];
    for i in 0..num_items {
        for j in 0..num_items {
            if i != j {
                w[i * num_items + j] = prior;
            }
        }
    }
    for &(win, lose, weight) in wins {
        if win < num_items && lose < num_items && win != lose && weight.is_finite() && weight > 0.0
        {
            w[win * num_items + lose] += weight;
        }
    }

    let row_wins: Vec<f64> = (0..num_items)
        .map(|i| w[i * num_items..(i + 1) * num_items].iter().sum())
        .collect();
    let mut p = vec![1.0_f64; num_items];

    for _ in 0..MAX_ITERS {
        let mut p_raw = vec![1.0_f64; num_items];
        for i in 0..num_items {
            let mut denom = 0.0_f64;
            for j in 0..num_items {
                if i != j {
                    let n_ij = w[i * num_items + j] + w[j * num_items + i];
                    denom += n_ij / (p[i] + p[j]).max(f64::EPSILON);
                }
            }
            p_raw[i] = (row_wins[i] / denom.max(f64::EPSILON)).max(1e-15);
        }
        let mean_ln = p_raw.iter().map(|v| v.ln()).sum::<f64>() / (num_items as f64);
        let mut max_diff = 0.0_f64;
        for i in 0..num_items {
            let next = (p_raw[i].ln() - mean_ln).exp();
            max_diff = max_diff.max((next - p[i]).abs());
            p[i] = next;
        }
        if max_diff < TOL {
            break;
        }
    }
    p.into_iter().map(f64::ln).collect()
}

/// Returns Bradley-Terry-Luce win probability `P(A beats B) = sigma(log_strength_a - log_strength_b)`.
#[must_use]
pub fn btl_win_prob(log_strength_a: f64, log_strength_b: f64) -> f64 {
    let diff = (log_strength_b - log_strength_a).clamp(-30.0, 30.0);
    1.0 / (1.0 + diff.exp())
}

/// Applies Holm-Bonferroni step-down family-wise error rate adjustment to `p_values`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn holm_bonferroni_adjust(p_values: &[f64]) -> Vec<f64> {
    let m = p_values.len();
    if m == 0 {
        return Vec::new();
    }
    let clamped: Vec<f64> = p_values
        .iter()
        .map(|&p| {
            if p.is_finite() {
                p.clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| clamped[a].total_cmp(&clamped[b]).then_with(|| a.cmp(&b)));

    let mut adjusted = vec![1.0_f64; m];
    let mut running_max = 0.0_f64;
    for (rank, &orig_idx) in order.iter().enumerate() {
        let scaled = (((m - rank) as f64) * clamped[orig_idx]).clamp(0.0, 1.0);
        running_max = running_max.max(scaled);
        adjusted[orig_idx] = running_max;
    }
    adjusted
}

/// Applies Benjamini-Hochberg false discovery rate (`FDR`) step-up adjustment to `p_values`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn benjamini_hochberg_fdr(p_values: &[f64]) -> Vec<f64> {
    let m = p_values.len();
    if m == 0 {
        return Vec::new();
    }
    let clamped: Vec<f64> = p_values
        .iter()
        .map(|&p| {
            if p.is_finite() {
                p.clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| clamped[a].total_cmp(&clamped[b]).then_with(|| a.cmp(&b)));

    let mut q_vals = vec![1.0_f64; m];
    let mut running_min = 1.0_f64;
    for rank in (0..m).rev() {
        let orig_idx = order[rank];
        let scaled = (clamped[orig_idx] * (m as f64) / ((rank + 1) as f64)).clamp(0.0, 1.0);
        running_min = running_min.min(scaled);
        q_vals[orig_idx] = running_min;
    }
    q_vals
}

fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Computes deterministic paired bootstrap `(observed_mean_diff, ci_95_low, ci_95_high)` for `a - b`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn paired_bootstrap_mean_diff_ci_95(a: &[f64], b: &[f64]) -> (f64, f64, f64) {
    const RESAMPLES: usize = 2000;
    const SEED: u64 = 0x5EED_CAFE_BEEF_1234;

    let diffs: Vec<f64> = a
        .iter()
        .zip(b)
        .filter_map(|(&x, &y)| (x.is_finite() && y.is_finite()).then_some(x - y))
        .collect();
    let n = diffs.len();
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    let obs_mean = diffs.iter().sum::<f64>() / (n as f64);
    let mut rng = SEED;
    let mut boot_means = Vec::with_capacity(RESAMPLES);
    for _ in 0..RESAMPLES {
        let mut sum = 0.0_f64;
        for _ in 0..n {
            let pick = usize::try_from(splitmix64_next(&mut rng) % (n as u64)).unwrap_or(0);
            sum += diffs[pick];
        }
        boot_means.push(sum / (n as f64));
    }
    boot_means.sort_by(f64::total_cmp);
    (obs_mean, boot_means[50], boot_means[1949])
}

/// Computes proper Brier score `mean((p - y)^2)` across predicted probabilities and binary outcomes.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn brier_score(probs: &[f64], outcomes: &[bool]) -> f64 {
    let n = probs.len().min(outcomes.len());
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = probs
        .iter()
        .zip(outcomes)
        .take(n)
        .map(|(&p, &y)| {
            let p_c = if p.is_finite() {
                p.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let target = if y { 1.0 } else { 0.0 };
            let err = p_c - target;
            err * err
        })
        .sum();
    sum / (n as f64)
}

/// Computes equal-width Expected Calibration Error (`ECE`) across `num_bins` over `[0.0, 1.0]`.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn expected_calibration_error(probs: &[f64], outcomes: &[bool], num_bins: usize) -> f64 {
    let n = probs.len().min(outcomes.len());
    if n == 0 {
        return 0.0;
    }
    let bins = num_bins.max(1);
    let mut counts = vec![0usize; bins];
    let mut conf_sums = vec![0.0_f64; bins];
    let mut pos_sums = vec![0.0_f64; bins];
    for (&p, &y) in probs.iter().zip(outcomes).take(n) {
        let p_c = if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let b = ((p_c * (bins as f64)).floor() as usize).min(bins - 1);
        counts[b] += 1;
        conf_sums[b] += p_c;
        if y {
            pos_sums[b] += 1.0;
        }
    }
    let total = n as f64;
    let mut ece = 0.0_f64;
    for b in 0..bins {
        if counts[b] > 0 {
            let cnt = counts[b] as f64;
            let avg_conf = conf_sums[b] / cnt;
            let acc = pos_sums[b] / cnt;
            ece += (cnt / total) * (acc - avg_conf).abs();
        }
    }
    ece
}

/// Bias-corrected LLM-as-a-Judge win-rate calibration from human-labeled pairs
/// (Rogan-Gladen / Lee et al. ICML 2026 estimator, Issue #38).
#[derive(Clone, Debug, PartialEq)]
pub struct JudgeCalibration {
    /// Number of human-labeled calibration pairs `(human_prefers_pipeline, judge_prefers_pipeline)`.
    pub labeled_pairs: usize,
    /// Judge true-positive rate `P(judge = win | human = win)`.
    pub sensitivity: f64,
    /// Judge true-negative rate `P(judge = loss | human = loss)`.
    pub specificity: f64,
    /// Raw (uncalibrated) judge win rate on the evaluation set.
    pub raw_win_rate: f64,
    /// Rogan-Gladen bias-corrected win rate clamped to `[0.0, 1.0]`.
    pub corrected_win_rate: f64,
    /// Approximate 95% confidence interval for the bias-corrected win rate.
    pub corrected_ci95: (f64, f64),
}

impl JudgeCalibration {
    /// Calibrates a raw judge win rate (`eval_wins / eval_total`) using human-labeled
    /// `(human_win, judge_win)` calibration pairs.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn calibrate(
        calibration_pairs: &[(bool, bool)],
        eval_wins: usize,
        eval_total: usize,
    ) -> Self {
        let mut tp = 0usize;
        let mut fn_ = 0usize;
        let mut tn = 0usize;
        let mut fp = 0usize;
        for &(human_win, judge_win) in calibration_pairs {
            match (human_win, judge_win) {
                (true, true) => tp += 1,
                (true, false) => fn_ += 1,
                (false, false) => tn += 1,
                (false, true) => fp += 1,
            }
        }
        let pos = tp + fn_;
        let neg = tn + fp;
        let sensitivity = if pos == 0 {
            1.0
        } else {
            tp as f64 / pos as f64
        };
        let specificity = if neg == 0 {
            1.0
        } else {
            tn as f64 / neg as f64
        };
        let raw_win_rate = if eval_total == 0 {
            0.0
        } else {
            eval_wins.min(eval_total) as f64 / eval_total as f64
        };
        let denom = sensitivity + specificity - 1.0;
        let (corrected_win_rate, corrected_ci95) = if denom.abs() < 0.05 || eval_total == 0 {
            (raw_win_rate, wilson_ci_95(eval_wins, eval_total))
        } else {
            let theta = ((raw_win_rate + specificity - 1.0) / denom).clamp(0.0, 1.0);
            let var_p = (raw_win_rate * (1.0 - raw_win_rate)) / (eval_total as f64);
            let var_sens = if pos > 0 {
                (sensitivity * (1.0 - sensitivity)) / (pos as f64)
            } else {
                0.0
            };
            let var_spec = if neg > 0 {
                (specificity * (1.0 - specificity)) / (neg as f64)
            } else {
                0.0
            };
            let total_var =
                (var_p + theta * theta * var_sens + (1.0 - theta) * (1.0 - theta) * var_spec)
                    / (denom * denom);
            let half = 1.959_963_984_540_054 * total_var.max(0.0).sqrt();
            (
                theta,
                (
                    (theta - half).clamp(0.0, 1.0),
                    (theta + half).clamp(0.0, 1.0),
                ),
            )
        };
        Self {
            labeled_pairs: calibration_pairs.len(),
            sensitivity,
            specificity,
            raw_win_rate,
            corrected_win_rate,
            corrected_ci95,
        }
    }

    /// Serializes calibration results to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "labeled_pairs".into(),
                JsonValue::u64(self.labeled_pairs as u64),
            ),
            ("sensitivity".into(), JsonValue::f64(self.sensitivity)),
            ("specificity".into(), JsonValue::f64(self.specificity)),
            ("raw_win_rate".into(), JsonValue::f64(self.raw_win_rate)),
            (
                "corrected_win_rate".into(),
                JsonValue::f64(self.corrected_win_rate),
            ),
            (
                "corrected_ci95".into(),
                JsonValue::Array(vec![
                    JsonValue::f64(self.corrected_ci95.0),
                    JsonValue::f64(self.corrected_ci95.1),
                ]),
            ),
        ])
    }
}
