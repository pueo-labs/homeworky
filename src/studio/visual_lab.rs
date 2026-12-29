//! Deterministic, accessible visual laboratory data model for optional Learning Studio (#51).
//!
//! Computes checked linear (`y = m * x + b`) and exponential (`y = a * (1 + r)^t`) sample
//! tables with explicit axis labels/units, cause-and-effect callouts, full W3C text
//! equivalents, reduced-motion static-first defaults, and independent value verification.
//! Never introduces a rendering dependency or alters Quick Lessons or conventional drafts.

use crate::json::JsonValue;
use crate::studio::StudioError;

/// Maximum sample points evaluated for one visual lab curve.
pub const MAX_LAB_SAMPLES: usize = 64;

/// Supported mathematical relationship for the deterministic visual lab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisualLabModel {
    /// Linear relationship `y = slope * x + intercept`.
    Linear {
        /// Rate of change per unit on the x-axis.
        slope: f64,
        /// Baseline value at `x = 0`.
        intercept: f64,
    },
    /// Exponential growth or decay `y = initial * (1 + rate)^t`.
    Exponential {
        /// Initial positive or non-zero quantity at `t = 0`.
        initial: f64,
        /// Fractional growth/decay rate per step (`> -1.0`, `<= 5.0`).
        rate: f64,
    },
}

/// Specification for one checked Learning Studio visual laboratory widget.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualLabSpec {
    /// Short title describing the relationship being explored.
    pub title: String,
    /// Mathematical model and parameter values.
    pub model: VisualLabModel,
    /// X-axis label (for example `"Time"` or `"Workers"`).
    pub x_label: String,
    /// X-axis unit (for example `"hours"` or `"nodes"`).
    pub x_unit: String,
    /// Y-axis label (for example `"Queue depth"` or `"Latency"`).
    pub y_label: String,
    /// Y-axis unit (for example `"jobs"` or `"ms"`).
    pub y_unit: String,
    /// Starting x value.
    pub x_start: f64,
    /// Positive step size between consecutive samples.
    pub x_step: f64,
    /// Number of samples (`2..=MAX_LAB_SAMPLES`).
    pub sample_count: usize,
    /// Whether reduced-motion mode is active (static labeled diagram by default).
    pub reduced_motion: bool,
}

impl VisualLabSpec {
    /// Validates finite numeric parameters, non-empty axis units, and bounded sample count.
    ///
    /// # Errors
    ///
    /// Returns [`StudioError::InvalidInput`] if any parameter is non-finite or out of bounds.
    pub fn validate(&self) -> Result<(), StudioError> {
        if self.title.trim().is_empty()
            || self.x_label.trim().is_empty()
            || self.x_unit.trim().is_empty()
            || self.y_label.trim().is_empty()
            || self.y_unit.trim().is_empty()
        {
            return Err(StudioError::InvalidInput(
                "visual lab title and axis labels/units are required".into(),
            ));
        }
        if !(2..=MAX_LAB_SAMPLES).contains(&self.sample_count)
            || !self.x_start.is_finite()
            || !self.x_step.is_finite()
            || self.x_step <= 0.0
        {
            return Err(StudioError::InvalidInput(
                "visual lab sample bounds or step invalid".into(),
            ));
        }
        match self.model {
            VisualLabModel::Linear { slope, intercept } => {
                if !slope.is_finite() || !intercept.is_finite() {
                    return Err(StudioError::InvalidInput(
                        "linear slope and intercept must be finite".into(),
                    ));
                }
            }
            VisualLabModel::Exponential { initial, rate } => {
                if !initial.is_finite()
                    || !rate.is_finite()
                    || rate <= -1.0
                    || rate > 5.0
                    || self.x_start < 0.0
                {
                    return Err(StudioError::InvalidInput(
                        "exponential parameters out of valid range".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

/// One checked `(x, y)` coordinate on the visual lab curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualLabSample {
    /// Independent variable value in `x_unit`.
    pub x: f64,
    /// Dependent variable value in `y_unit`.
    pub y: f64,
}

/// Complete checked output for the deterministic visual lab (text table, still callout,
/// and W3C full text equivalent derived from the exact same data).
#[derive(Clone, Debug, PartialEq)]
pub struct VisualLabReport {
    /// Title of the lab.
    pub title: String,
    /// X-axis display label with unit.
    pub x_axis: String,
    /// Y-axis display label with unit.
    pub y_axis: String,
    /// Checked sample points.
    pub samples: Vec<VisualLabSample>,
    /// Highlighted cause-and-effect readout derived directly from the first and last samples.
    pub cause_effect_callout: String,
    /// Accessible full text equivalent summarizing axes, trend, and exact endpoints.
    pub text_equivalent: String,
    /// Whether stepped animation is permitted (`false` whenever `reduced_motion` is true).
    pub allow_stepped_animation: bool,
    /// Explicit note separating illustrative lab visuals from factual/grading authority.
    pub illustrative_only_notice: String,
}

impl VisualLabReport {
    /// Serializes this visual lab report into deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let rows = self
            .samples
            .iter()
            .map(|s| {
                JsonValue::Object(vec![
                    ("x".into(), JsonValue::f64(s.x)),
                    ("y".into(), JsonValue::f64(s.y)),
                ])
            })
            .collect();
        JsonValue::Object(vec![
            ("title".into(), JsonValue::string(&self.title)),
            ("x_axis".into(), JsonValue::string(&self.x_axis)),
            ("y_axis".into(), JsonValue::string(&self.y_axis)),
            ("samples".into(), JsonValue::Array(rows)),
            (
                "cause_effect_callout".into(),
                JsonValue::string(&self.cause_effect_callout),
            ),
            (
                "text_equivalent".into(),
                JsonValue::string(&self.text_equivalent),
            ),
            (
                "allow_stepped_animation".into(),
                JsonValue::Bool(self.allow_stepped_animation),
            ),
            (
                "illustrative_only_notice".into(),
                JsonValue::string(&self.illustrative_only_notice),
            ),
        ])
    }
}

/// Evaluates `spec` into checked samples, a cause-and-effect callout, and a full text equivalent.
///
/// # Errors
///
/// Returns [`StudioError::InvalidInput`] if `spec` is invalid or overflows finite `f64`.
#[allow(clippy::cast_precision_loss)]
pub fn evaluate_visual_lab(spec: &VisualLabSpec) -> Result<VisualLabReport, StudioError> {
    spec.validate()?;
    let mut samples = Vec::with_capacity(spec.sample_count);
    for idx in 0..spec.sample_count {
        let x = spec.x_start + (idx as f64) * spec.x_step;
        let y = compute_y(spec.model, x)?;
        samples.push(VisualLabSample { x, y });
    }
    let first = samples
        .first()
        .ok_or_else(|| StudioError::InvalidInput("empty visual lab samples".into()))?;
    let last = samples
        .last()
        .ok_or_else(|| StudioError::InvalidInput("empty visual lab samples".into()))?;
    let delta_x = last.x - first.x;
    let delta_y = last.y - first.y;
    let x_axis = format!("{} ({})", spec.x_label, spec.x_unit);
    let y_axis = format!("{} ({})", spec.y_label, spec.y_unit);

    let cause_effect_callout = format!(
        "Increasing {} by {:.2} {} (from {:.2} to {:.2}) changes {} by {:+.2} {} (from {:.2} to {:.2}).",
        spec.x_label,
        delta_x,
        spec.x_unit,
        first.x,
        last.x,
        spec.y_label,
        delta_y,
        spec.y_unit,
        first.y,
        last.y
    );
    let text_equivalent = format!(
        "{}: {} on x-axis vs {} on y-axis across {} checked points; starts at ({:.2}, {:.2}) and ends at ({:.2}, {:.2}). {}",
        spec.title,
        x_axis,
        y_axis,
        samples.len(),
        first.x,
        first.y,
        last.x,
        last.y,
        cause_effect_callout
    );

    Ok(VisualLabReport {
        title: spec.title.clone(),
        x_axis,
        y_axis,
        samples,
        cause_effect_callout,
        text_equivalent,
        allow_stepped_animation: !spec.reduced_motion,
        illustrative_only_notice:
            "Checked synthetic visual lab data for Learning Studio; illustrative only.".to_owned(),
    })
}

/// Independently verifies that every reported sample matches `spec.model` within `tolerance`.
///
/// # Errors
///
/// Returns [`StudioError::InvalidInput`] if any sample count, x-coordinate, or y-value drifts
/// beyond `tolerance`.
#[allow(clippy::cast_precision_loss)]
pub fn verify_visual_lab_samples(
    spec: &VisualLabSpec,
    report: &VisualLabReport,
    tolerance: f64,
) -> Result<(), StudioError> {
    spec.validate()?;
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(StudioError::InvalidInput(
            "verification tolerance must be finite and non-negative".into(),
        ));
    }
    if report.samples.len() != spec.sample_count {
        return Err(StudioError::InvalidInput(format!(
            "sample count mismatch: expected {}, got {}",
            spec.sample_count,
            report.samples.len()
        )));
    }
    for (idx, sample) in report.samples.iter().enumerate() {
        let expected_x = spec.x_start + (idx as f64) * spec.x_step;
        let expected_y = compute_y(spec.model, expected_x)?;
        if (sample.x - expected_x).abs() > tolerance || (sample.y - expected_y).abs() > tolerance {
            return Err(StudioError::InvalidInput(format!(
                "sample {idx} mismatch: expected ({expected_x:.6}, {expected_y:.6}), got ({:.6}, {:.6})",
                sample.x, sample.y
            )));
        }
    }
    Ok(())
}

fn compute_y(model: VisualLabModel, x: f64) -> Result<f64, StudioError> {
    let y = match model {
        VisualLabModel::Linear { slope, intercept } => slope.mul_add(x, intercept),
        VisualLabModel::Exponential { initial, rate } => initial * (1.0 + rate).powf(x),
    };
    if !y.is_finite() {
        return Err(StudioError::InvalidInput(
            "visual lab evaluation produced non-finite value".into(),
        ));
    }
    Ok(y)
}
