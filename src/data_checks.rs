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

/// Ordinary Least Squares (`OLS`) linear regression and Pearson correlation summary.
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
}

impl LinearRegressionSummary {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("x_col".into(), JsonValue::string(&self.x_col)),
            ("y_col".into(), JsonValue::string(&self.y_col)),
            ("count".into(), JsonValue::u64(self.count as u64)),
            ("slope".into(), JsonValue::f64(self.slope)),
            ("intercept".into(), JsonValue::f64(self.intercept)),
            ("pearson_r".into(), JsonValue::f64(self.pearson_r)),
            ("r_squared".into(), JsonValue::f64(self.r_squared)),
        ])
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
        ])
    }

    /// Formats a compact human-readable report of verified numeric column stats and fit.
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
            let _ = writeln!(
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
#[allow(clippy::cast_precision_loss)]
pub fn analyze_table(
    table: &ParsedTable,
    x_col: Option<&str>,
    y_col: Option<&str>,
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

    TableAnalysisReport {
        row_count: table.rows.len(),
        columns,
        regression,
    }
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
    let n = pairs.len() as f64;
    let mx = pairs.iter().map(|(x, _)| x).sum::<f64>() / n;
    let my = pairs.iter().map(|(_, y)| y).sum::<f64>() / n;
    let sxx: f64 = pairs.iter().map(|(x, _)| (x - mx) * (x - mx)).sum();
    if sxx <= 1e-15 {
        return None;
    }
    let sxy: f64 = pairs.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
    let syy: f64 = pairs.iter().map(|(_, y)| (y - my) * (y - my)).sum();
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let pearson_r = if syy <= 1e-15 {
        0.0
    } else {
        (sxy / (sxx * syy).sqrt()).clamp(-1.0, 1.0)
    };
    Some(LinearRegressionSummary {
        x_col: x_name.to_owned(),
        y_col: y_name.to_owned(),
        count: pairs.len(),
        slope,
        intercept,
        pearson_r,
        r_squared: pearson_r * pearson_r,
    })
}
