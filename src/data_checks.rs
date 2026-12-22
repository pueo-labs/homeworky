//! Pure-Rust verifiable CSV/TSV and Markdown data-table statistical analyzer
//! (`Issue #28`, zero external dependencies).
//!
//! Computes exact sample count, mean, median, unbiased two-pass sample standard
//! deviation, min/max, and optional paired Ordinary Least Squares (`OLS`) linear
//! regression (`slope`, `intercept`, Pearson `r`, `R^2`) for STEM labs, empirical
//! papers, and `homeworky check --csv`.

use std::fmt::Write as _;

use crate::json::JsonValue;

/// Maximum rows parsed from a single CSV, TSV, or Markdown table.
pub const MAX_TABLE_ROWS: usize = 10_000;
/// Maximum columns allowed in a single table header.
pub const MAX_TABLE_COLS: usize = 128;

/// Parsed tabular dataset with column headers and row cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTable {
    /// Header names from the first row.
    pub headers: Vec<String>,
    /// Data rows aligned to `headers` width.
    pub rows: Vec<Vec<String>>,
}

/// Descriptive summary statistics for one numeric column.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnStats {
    /// Header name of the numeric column.
    pub name: String,
    /// Number of valid finite numeric cells observed.
    pub count: usize,
    /// Arithmetic mean.
    pub mean: f64,
    /// Sample median (average of middle two on even counts).
    pub median: f64,
    /// Unbiased sample standard deviation (`n - 1` denominator) when `count >= 2`.
    pub sample_sd: Option<f64>,
    /// Minimum observed value.
    pub min: f64,
    /// Maximum observed value.
    pub max: f64,
}

impl ColumnStats {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("name".into(), JsonValue::string(&self.name)),
            ("count".into(), JsonValue::u64(self.count as u64)),
            ("mean".into(), JsonValue::f64(self.mean)),
            ("median".into(), JsonValue::f64(self.median)),
            (
                "sample_sd".into(),
                self.sample_sd.map_or(JsonValue::Null, JsonValue::f64),
            ),
            ("min".into(), JsonValue::f64(self.min)),
            ("max".into(), JsonValue::f64(self.max)),
        ])
    }
}

/// Ordinary Least Squares (`OLS`) linear regression, rank correlation, and inferential summary.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearRegressionSummary {
    /// Predictor column name (`x`).
    pub x_col: String,
    /// Response column name (`y`).
    pub y_col: String,
    /// Paired finite numeric observations included.
    pub count: usize,
    /// Estimated slope `S_xy / S_xx`.
    pub slope: f64,
    /// Estimated y-intercept `mean_y - slope * mean_x`.
    pub intercept: f64,
    /// Pearson correlation coefficient `r in [-1.0, 1.0]`.
    pub pearson_r: f64,
    /// Coefficient of determination `r^2`.
    pub r_squared: f64,
    /// Standard error of the estimated slope (`count >= 3`).
    pub slope_se: Option<f64>,
    /// Student-t statistic testing `H0: slope == 0` (`count >= 3` and positive `slope_se`).
    pub slope_t_stat: Option<f64>,
    /// Exact two-sided Student-t p-value for `H0: slope == 0` (`count >= 3`).
    pub slope_p_value: Option<f64>,
    /// Exact two-sided 95% confidence interval `(lower, upper)` for `slope` (`count >= 3`).
    pub slope_ci95: Option<(f64, f64)>,
    /// Spearman rank correlation coefficient `rho in [-1.0, 1.0]`.
    pub spearman_rho: Option<f64>,
}

impl LinearRegressionSummary {
    fn to_json(&self) -> JsonValue {
        let ci_val = self.slope_ci95.map_or(JsonValue::Null, |(lo, hi)| {
            JsonValue::Array(vec![JsonValue::f64(lo), JsonValue::f64(hi)])
        });
        JsonValue::Object(vec![
            ("x_col".into(), JsonValue::string(&self.x_col)),
            ("y_col".into(), JsonValue::string(&self.y_col)),
            ("count".into(), JsonValue::u64(self.count as u64)),
            ("slope".into(), JsonValue::f64(self.slope)),
            ("intercept".into(), JsonValue::f64(self.intercept)),
            ("pearson_r".into(), JsonValue::f64(self.pearson_r)),
            ("r_squared".into(), JsonValue::f64(self.r_squared)),
            (
                "slope_se".into(),
                self.slope_se.map_or(JsonValue::Null, JsonValue::f64),
            ),
            (
                "slope_t_stat".into(),
                self.slope_t_stat.map_or(JsonValue::Null, JsonValue::f64),
            ),
            (
                "slope_p_value".into(),
                self.slope_p_value.map_or(JsonValue::Null, JsonValue::f64),
            ),
            ("slope_ci95".into(), ci_val),
            (
                "spearman_rho".into(),
                self.spearman_rho.map_or(JsonValue::Null, JsonValue::f64),
            ),
        ])
    }
}

/// Welch's two-sample unequal-variance Student-t test and small-sample bias-corrected Hedges' `g`.
#[derive(Clone, Debug, PartialEq)]
pub struct WelchTTestSummary {
    /// First group column or label name (`A`).
    pub group_a: String,
    /// Second group column or label name (`B`).
    pub group_b: String,
    /// Observations in group `A`.
    pub n_a: usize,
    /// Observations in group `B`.
    pub n_b: usize,
    /// Arithmetic mean of group `A`.
    pub mean_a: f64,
    /// Arithmetic mean of group `B`.
    pub mean_b: f64,
    /// Difference in means (`mean_a - mean_b`).
    pub mean_diff: f64,
    /// Welch's two-sample t-statistic.
    pub t_stat: f64,
    /// Welch-Satterthwaite degrees of freedom.
    pub df: f64,
    /// Exact two-sided Student-t p-value.
    pub p_value: f64,
    /// Bias-corrected Hedges' `g` standardized effect size (`d * J`).
    pub hedges_g: f64,
}

impl WelchTTestSummary {
    /// Serializes to JSON for CLI `--json` and MCP verification details.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("group_a".into(), JsonValue::string(&self.group_a)),
            ("group_b".into(), JsonValue::string(&self.group_b)),
            ("n_a".into(), JsonValue::u64(self.n_a as u64)),
            ("n_b".into(), JsonValue::u64(self.n_b as u64)),
            ("mean_a".into(), JsonValue::f64(self.mean_a)),
            ("mean_b".into(), JsonValue::f64(self.mean_b)),
            ("mean_diff".into(), JsonValue::f64(self.mean_diff)),
            ("t_stat".into(), JsonValue::f64(self.t_stat)),
            ("df".into(), JsonValue::f64(self.df)),
            ("p_value".into(), JsonValue::f64(self.p_value)),
            ("hedges_g".into(), JsonValue::f64(self.hedges_g)),
        ])
    }

    /// Formats a compact one-line inferential test summary.
    #[must_use]
    pub fn format_summary(&self) -> String {
        format!(
            "Welch t ({} n={} vs {} n={}): diff={:.4}, t={:.4}, df={:.2}, p={:.6}, Hedges g={:.4}",
            self.group_a,
            self.n_a,
            self.group_b,
            self.n_b,
            self.mean_diff,
            self.t_stat,
            self.df,
            self.p_value,
            self.hedges_g
        )
    }
}

/// Complete statistical verification summary for one parsed table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableAnalysisReport {
    /// Total data rows in the table (excluding header).
    pub row_count: usize,
    /// Per-column descriptive statistics for columns with at least one numeric entry.
    pub columns: Vec<ColumnStats>,
    /// Optional bivariate `OLS` regression between selected `--x` and `--y` columns.
    pub regression: Option<LinearRegressionSummary>,
    /// Optional Welch two-sample t-test comparing two numeric columns.
    pub welch_test: Option<WelchTTestSummary>,
}

impl TableAnalysisReport {
    /// Serializes to JSON for CLI `--json` and workspace verification logs.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("row_count".into(), JsonValue::u64(self.row_count as u64)),
            (
                "columns".into(),
                JsonValue::Array(self.columns.iter().map(ColumnStats::to_json).collect()),
            ),
            (
                "regression".into(),
                self.regression
                    .as_ref()
                    .map_or(JsonValue::Null, LinearRegressionSummary::to_json),
            ),
            (
                "welch_test".into(),
                self.welch_test
                    .as_ref()
                    .map_or(JsonValue::Null, WelchTTestSummary::to_json),
            ),
        ])
    }

    /// Formats a compact human-readable report of verified numeric column stats, fit, and tests.
    #[must_use]
    pub fn format_verified_summary(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Rows parsed: {}", self.row_count);
        for c in &self.columns {
            let sd_str = c
                .sample_sd
                .map_or_else(|| "n/a".into(), |s| format!("{s:.4}"));
            let _ = writeln!(
                out,
                "- {} (n={}): mean={:.4}, median={:.4}, sd={}, min={:.4}, max={:.4}",
                c.name, c.count, c.mean, c.median, sd_str, c.min, c.max
            );
        }
        if let Some(reg) = &self.regression {
            let _ = write!(
                out,
                "OLS ({} ~ {}, n={}): y = {:.4}*x + {:.4} | r = {:.4}, R^2 = {:.4}",
                reg.y_col,
                reg.x_col,
                reg.count,
                reg.slope,
                reg.intercept,
                reg.pearson_r,
                reg.r_squared
            );
            if let Some(rho) = reg.spearman_rho {
                let _ = write!(out, ", rho = {rho:.4}");
            }
            if let Some(p) = reg.slope_p_value {
                let _ = write!(out, ", p = {p:.6}");
            }
            if let Some((lo, hi)) = reg.slope_ci95 {
                let _ = write!(out, ", slope 95% CI [{lo:.4}, {hi:.4}]");
            }
            out.push('\n');
        }
        if let Some(welch) = &self.welch_test {
            let _ = writeln!(out, "{}", welch.format_summary());
        }
        out
    }
}

/// Parses RFC-4180 delimited CSV or TSV text supporting quoted fields and `""` escapes.
///
/// # Errors
///
/// Returns an error string on empty input, unclosed quotes, or exceeded bounds.
pub fn parse_delimited_table(text: &str, delimiter: char) -> Result<ParsedTable, String> {
    let raw_rows = parse_rfc4180_rows(text, delimiter)?;
    if raw_rows.is_empty() {
        return Err("empty table: missing header row".into());
    }
    let headers: Vec<String> = raw_rows[0].iter().map(|h| h.trim().to_owned()).collect();
    if headers.is_empty() || headers.iter().all(String::is_empty) {
        return Err("empty table header row".into());
    }
    if headers.len() > MAX_TABLE_COLS {
        return Err(format!("table exceeds {MAX_TABLE_COLS} columns"));
    }
    let mut rows = Vec::new();
    for raw in raw_rows.into_iter().skip(1) {
        if raw.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        if rows.len() >= MAX_TABLE_ROWS {
            return Err(format!("table exceeds {MAX_TABLE_ROWS} rows"));
        }
        let mut padded = vec![String::new(); headers.len()];
        for (i, cell) in raw.into_iter().take(headers.len()).enumerate() {
            cell.trim().clone_into(&mut padded[i]);
        }
        rows.push(padded);
    }
    Ok(ParsedTable { headers, rows })
}

fn parse_rfc4180_rows(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
        } else if ch == '"' && cell.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            row.push(std::mem::take(&mut cell));
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut cell));
            if row.len() == 1 && row[0].is_empty() {
                row.clear();
            } else {
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_TABLE_ROWS + 1 {
                    return Err(format!("table exceeds {MAX_TABLE_ROWS} rows"));
                }
            }
        } else {
            cell.push(ch);
        }
    }
    if in_quotes {
        return Err("unterminated quoted field in table".into());
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// Extracts and parses the first valid pipe-delimited Markdown table from `text`.
#[must_use]
pub fn parse_markdown_table(text: &str) -> Option<ParsedTable> {
    let pipe_lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .skip_while(|l| !(l.starts_with('|') && l.ends_with('|')))
        .take_while(|l| l.starts_with('|') && l.ends_with('|'))
        .collect();
    if pipe_lines.len() < 2 {
        return None;
    }
    let split_pipe = |line: &str| -> Vec<String> {
        line.trim_matches('|')
            .split('|')
            .map(|c| c.trim().to_owned())
            .collect()
    };
    let headers = split_pipe(pipe_lines[0]);
    let sep = split_pipe(pipe_lines[1]);
    let sep_ok = sep.len() == headers.len()
        && sep
            .iter()
            .all(|s| !s.is_empty() && s.chars().all(|c| matches!(c, '-' | ':' | ' ')));
    if !sep_ok || headers.is_empty() || headers.len() > MAX_TABLE_COLS {
        return None;
    }
    let mut rows = Vec::new();
    for line in pipe_lines.iter().skip(2).take(MAX_TABLE_ROWS) {
        let mut cells = split_pipe(line);
        cells.resize(headers.len(), String::new());
        cells.truncate(headers.len());
        rows.push(cells);
    }
    Some(ParsedTable { headers, rows })
}

fn parse_cell_f64(raw: &str) -> Option<f64> {
    let clean = raw.trim().replace(',', "");
    if clean.is_empty() {
        return None;
    }
    clean.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Computes descriptive stats across numeric columns plus optional paired OLS regression.
#[must_use]
pub fn analyze_table(
    table: &ParsedTable,
    x_col: Option<&str>,
    y_col: Option<&str>,
) -> TableAnalysisReport {
    analyze_table_full(table, x_col, y_col, None, None)
}

/// Computes descriptive stats across numeric columns plus optional paired OLS regression and
/// optional Welch two-sample t-test comparing `welch_a` and `welch_b`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn analyze_table_full(
    table: &ParsedTable,
    x_col: Option<&str>,
    y_col: Option<&str>,
    welch_a: Option<&str>,
    welch_b: Option<&str>,
) -> TableAnalysisReport {
    let mut columns = Vec::new();
    for (col_idx, name) in table.headers.iter().enumerate() {
        let mut vals: Vec<f64> = table
            .rows
            .iter()
            .filter_map(|r| r.get(col_idx).and_then(|c| parse_cell_f64(c)))
            .collect();
        if vals.is_empty() {
            continue;
        }
        vals.sort_by(f64::total_cmp);
        let n = vals.len();
        let mean = vals.iter().sum::<f64>() / (n as f64);
        let median = if n % 2 == 1 {
            vals[n / 2]
        } else {
            f64::midpoint(vals[n / 2 - 1], vals[n / 2])
        };
        let sample_sd = if n >= 2 {
            let ss: f64 = vals.iter().map(|v| (v - mean) * (v - mean)).sum();
            Some((ss / ((n - 1) as f64)).sqrt())
        } else {
            None
        };
        columns.push(ColumnStats {
            name: name.clone(),
            count: n,
            mean,
            median,
            sample_sd,
            min: vals[0],
            max: vals[n - 1],
        });
    }

    let regression = match (x_col, y_col) {
        (Some(x_name), Some(y_name)) => compute_ols(table, x_name, y_name),
        _ => None,
    };
    let welch_test = match (welch_a, welch_b) {
        (Some(a_name), Some(b_name)) => compare_table_columns_welch(table, a_name, b_name),
        _ => None,
    };

    TableAnalysisReport {
        row_count: table.rows.len(),
        columns,
        regression,
        welch_test,
    }
}

#[allow(clippy::cast_precision_loss)]
fn ln_gamma(z: f64) -> f64 {
    const G: f64 = 7.0;
    const COEFF: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if z < 0.5 {
        let pi = std::f64::consts::PI;
        return pi.ln() - (pi * z).sin().ln() - ln_gamma(1.0 - z);
    }
    let z_m1 = z - 1.0;
    let mut x = COEFF[0];
    for (idx, &c) in COEFF.iter().enumerate().skip(1) {
        x += c / (z_m1 + idx as f64);
    }
    let t = z_m1 + G + 0.5;
    0.5 * (2.0 * std::f64::consts::PI).ln() + (z_m1 + 0.5) * t.ln() - t + x.ln()
}

#[allow(clippy::cast_precision_loss, clippy::many_single_char_names)]
fn beta_continued_fraction(a: f64, b: f64, x: f64) -> f64 {
    const MAX_IT: usize = 200;
    const EPS: f64 = 3e-13;
    const FPMIN: f64 = 1e-30;
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0_f64;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=MAX_IT {
        let mf = m as f64;
        let m2 = 2.0 * mf;
        let aa_even = mf * (b - mf) * x / ((qam + m2) * (a + m2));
        d = (1.0 + aa_even * d).max(FPMIN).copysign(1.0 + aa_even * d);
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa_even / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa_odd = -(a + mf) * (qab + mf) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa_odd * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa_odd / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let delta = d * c;
        h *= delta;
        if (delta - 1.0).abs() < EPS {
            break;
        }
    }
    h
}

fn regularized_incomplete_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let ln_bt = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln();
    let bt = ln_bt.exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        (bt * beta_continued_fraction(a, b, x) / a).clamp(0.0, 1.0)
    } else {
        (1.0 - bt * beta_continued_fraction(b, a, 1.0 - x) / b).clamp(0.0, 1.0)
    }
}

/// Exact two-sided Student-t p-value `P(|T| >= t_abs)` for degrees of freedom `df > 0`.
#[must_use]
pub fn student_t_two_sided_p(t_abs: f64, df: f64) -> Option<f64> {
    if !t_abs.is_finite() || !df.is_finite() || t_abs < 0.0 || df <= 0.0 {
        return None;
    }
    let x = df / (df + t_abs * t_abs);
    Some(regularized_incomplete_beta(0.5 * df, 0.5, x).clamp(0.0, 1.0))
}

/// Exact two-sided 95% Student-t critical value `t_{0.975, df}` where `p == 0.05`.
#[must_use]
pub fn student_t_crit_95(df: f64) -> Option<f64> {
    if !df.is_finite() || df <= 0.0 {
        return None;
    }
    let mut lo = 0.0_f64;
    let mut hi = 16.0_f64;
    while hi < 1.0e9 && student_t_two_sided_p(hi, df).is_some_and(|p| p > 0.05) {
        hi *= 2.0;
    }
    for _ in 0..64 {
        let mid = f64::midpoint(lo, hi);
        let p = student_t_two_sided_p(mid, df)?;
        if p > 0.05 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(f64::midpoint(lo, hi))
}

#[allow(clippy::cast_precision_loss)]
fn average_ranks(vals: &[f64]) -> Vec<f64> {
    let mut indexed: Vec<(usize, f64)> = vals.iter().copied().enumerate().collect();
    indexed.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut ranks = vec![0.0_f64; vals.len()];
    let mut i = 0usize;
    while i < indexed.len() {
        let mut j = i + 1;
        while j < indexed.len() && (indexed[j].1 - indexed[i].1).abs() == 0.0 {
            j += 1;
        }
        let avg_rank = (i + j - 1) as f64 / 2.0 + 1.0;
        for &(orig_idx, _) in &indexed[i..j] {
            ranks[orig_idx] = avg_rank;
        }
        i = j;
    }
    ranks
}

/// Computes Spearman rank correlation `rho in [-1.0, 1.0]` with exact midrank tie handling.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn spearman_rank_correlation(x: &[f64], y: &[f64]) -> Option<f64> {
    if x.len() != y.len()
        || x.len() < 2
        || !x.iter().all(|v| v.is_finite())
        || !y.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let rx = average_ranks(x);
    let ry = average_ranks(y);
    let n = rx.len() as f64;
    let mx = rx.iter().sum::<f64>() / n;
    let my = ry.iter().sum::<f64>() / n;
    let sxx: f64 = rx.iter().map(|&v| (v - mx) * (v - mx)).sum();
    let syy: f64 = ry.iter().map(|&v| (v - my) * (v - my)).sum();
    if sxx <= 1e-15 || syy <= 1e-15 {
        return None;
    }
    let sxy: f64 = rx.iter().zip(&ry).map(|(&a, &b)| (a - mx) * (b - my)).sum();
    Some((sxy / (sxx * syy).sqrt()).clamp(-1.0, 1.0))
}

/// Welch's unequal-variance two-sample Student-t test and small-sample bias-corrected Hedges' `g`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn welch_two_sample_t_test(
    name_a: &str,
    a: &[f64],
    name_b: &str,
    b: &[f64],
) -> Option<WelchTTestSummary> {
    if a.len() < 2
        || b.len() < 2
        || !a.iter().all(|v| v.is_finite())
        || !b.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let na = a.len() as f64;
    let nb = b.len() as f64;
    let mean_a = a.iter().sum::<f64>() / na;
    let mean_b = b.iter().sum::<f64>() / nb;
    let ss_a: f64 = a.iter().map(|&v| (v - mean_a) * (v - mean_a)).sum();
    let ss_b: f64 = b.iter().map(|&v| (v - mean_b) * (v - mean_b)).sum();
    let var_a = ss_a / (na - 1.0);
    let var_b = ss_b / (nb - 1.0);
    let term_a = var_a / na;
    let term_b = var_b / nb;
    let se_sq = term_a + term_b;
    if se_sq <= 1e-30 {
        return None;
    }
    let mean_diff = mean_a - mean_b;
    let t_stat = mean_diff / se_sq.sqrt();
    let df_denom = (term_a * term_a) / (na - 1.0) + (term_b * term_b) / (nb - 1.0);
    let df = (se_sq * se_sq) / df_denom;
    let p_value = student_t_two_sided_p(t_stat.abs(), df)?;

    let pooled_df = na + nb - 2.0;
    let pooled_var = (ss_a + ss_b) / pooled_df;
    let hedges_g = if pooled_var > 1e-30 {
        let cohen_d = mean_diff / pooled_var.sqrt();
        let j = 1.0 - 3.0 / (4.0 * pooled_df - 1.0);
        cohen_d * j
    } else {
        0.0
    };

    Some(WelchTTestSummary {
        group_a: name_a.to_owned(),
        group_b: name_b.to_owned(),
        n_a: a.len(),
        n_b: b.len(),
        mean_a,
        mean_b,
        mean_diff,
        t_stat,
        df,
        p_value,
        hedges_g,
    })
}

/// Runs [`welch_two_sample_t_test`] across two named numeric columns inside a [`ParsedTable`].
#[must_use]
pub fn compare_table_columns_welch(
    table: &ParsedTable,
    col_a: &str,
    col_b: &str,
) -> Option<WelchTTestSummary> {
    let ia = table.headers.iter().position(|h| h == col_a)?;
    let ib = table.headers.iter().position(|h| h == col_b)?;
    let vals_a: Vec<f64> = table
        .rows
        .iter()
        .filter_map(|r| r.get(ia).and_then(|c| parse_cell_f64(c)))
        .collect();
    let vals_b: Vec<f64> = table
        .rows
        .iter()
        .filter_map(|r| r.get(ib).and_then(|c| parse_cell_f64(c)))
        .collect();
    welch_two_sample_t_test(col_a, &vals_a, col_b, &vals_b)
}

#[allow(clippy::cast_precision_loss)]
fn compute_ols(table: &ParsedTable, x_name: &str, y_name: &str) -> Option<LinearRegressionSummary> {
    let xi = table.headers.iter().position(|h| h == x_name)?;
    let yi = table.headers.iter().position(|h| h == y_name)?;
    let pairs: Vec<(f64, f64)> = table
        .rows
        .iter()
        .filter_map(|r| {
            let xv = r.get(xi).and_then(|c| parse_cell_f64(c))?;
            let yv = r.get(yi).and_then(|c| parse_cell_f64(c))?;
            Some((xv, yv))
        })
        .collect();
    if pairs.len() < 2 {
        return None;
    }
    let xs: Vec<f64> = pairs.iter().map(|&(x, _)| x).collect();
    let ys: Vec<f64> = pairs.iter().map(|&(_, y)| y).collect();
    let n = pairs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let sxx: f64 = xs.iter().map(|x| (x - mx) * (x - mx)).sum();
    if sxx <= 1e-15 {
        return None;
    }
    let sxy: f64 = pairs.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
    let syy: f64 = ys.iter().map(|y| (y - my) * (y - my)).sum();
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let pearson_r = if syy <= 1e-15 {
        0.0
    } else {
        (sxy / (sxx * syy).sqrt()).clamp(-1.0, 1.0)
    };

    let (slope_se, slope_t_stat, slope_p_value, slope_ci95) = if pairs.len() >= 3 {
        let df = (pairs.len() - 2) as f64;
        let ss_res: f64 = pairs
            .iter()
            .map(|(x, y)| {
                let err = y - (slope * x + intercept);
                err * err
            })
            .sum();
        let se = (ss_res / df / sxx).max(0.0).sqrt();
        if se > 1e-15 {
            let t = slope / se;
            let p = student_t_two_sided_p(t.abs(), df);
            let ci = student_t_crit_95(df).map(|tc| (slope - tc * se, slope + tc * se));
            (Some(se), Some(t), p, ci)
        } else {
            let p = (slope.abs() > 1e-15).then_some(0.0);
            (Some(0.0), None, p, Some((slope, slope)))
        }
    } else {
        (None, None, None, None)
    };
    let spearman_rho = spearman_rank_correlation(&xs, &ys);

    Some(LinearRegressionSummary {
        x_col: x_name.to_owned(),
        y_col: y_name.to_owned(),
        count: pairs.len(),
        slope,
        intercept,
        pearson_r,
        r_squared: pearson_r * pearson_r,
        slope_se,
        slope_t_stat,
        slope_p_value,
        slope_ci95,
        spearman_rho,
    })
}
