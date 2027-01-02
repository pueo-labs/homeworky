//! Measures the independent reviewer on drafts with known errors.
//!
//! `examples/review-set/` holds checked drafts for five assignments in four languages. Each is
//! reviewed once as it is and once per planted error. A finding about the planted error is a catch.
//! Any other finding is a false alarm. Half of the set is for development; the held-out half is
//! meant to be run once, after the checks are settled.

use std::fmt::Write as _;
use std::path::Path;

use super::compare::example_fixture;
use super::{EvalError, eval_intake};
use crate::json::{self, JsonValue};
use crate::paths::DataDir;
use crate::review::{ReviewReport, ReviewVerdict, read_saved_review, run_independent_review};
use crate::routes::RouteAdapter;

/// Schema label of the result.
pub const REVIEW_SET_SCHEMA: &str = "homeworky.review-set-result.v1";

struct Plant {
    kind: String,
    find: String,
    replace: String,
    marks: Vec<String>,
    requirements: Vec<String>,
}

struct Case {
    example: String,
    draft: String,
    plants: Vec<Plant>,
}

fn load(part: &str) -> Result<Vec<Case>, String> {
    let root = json::parse(include_str!("../../examples/review-set/set.json"))
        .map_err(|e| e.to_string())?;
    let mut cases = Vec::new();
    for c in root.get_array("cases").unwrap_or(&[]) {
        if c.get_str("part") != Some(part) {
            continue;
        }
        let example = c.get_str("example").unwrap_or_default();
        let draft = match example {
            "14" => include_str!("../../examples/review-set/14.md"),
            "18" => include_str!("../../examples/review-set/18.md"),
            "25" => include_str!("../../examples/review-set/25.md"),
            "26" => include_str!("../../examples/review-set/26.md"),
            "27" => include_str!("../../examples/review-set/27.md"),
            other => return Err(format!("no draft for example '{other}'")),
        };
        let text = |p: &JsonValue, key: &str| p.get_str(key).unwrap_or_default().to_owned();
        let list = |p: &JsonValue, key: &str| -> Vec<String> {
            let rows = p.get_array(key).unwrap_or(&[]);
            rows.iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_owned)
                .collect()
        };
        cases.push(Case {
            example: example.to_owned(),
            // A Windows checkout has CRLF, and the planted edits span lines.
            draft: draft.replace("\r\n", "\n"),
            plants: c
                .get_array("plants")
                .unwrap_or(&[])
                .iter()
                .map(|p| Plant {
                    kind: text(p, "kind"),
                    find: text(p, "find"),
                    replace: text(p, "replace"),
                    marks: list(p, "marks"),
                    requirements: list(p, "requirements"),
                })
                .collect(),
        });
    }
    for c in &cases {
        // An edit that changes nothing would pass for an error the reviewer missed.
        if let Some(p) = c
            .plants
            .iter()
            .find(|p| c.draft.matches(&p.find).count() != 1)
        {
            return Err(format!(
                "example {}: cannot plant the {} error",
                c.example, p.kind
            ));
        }
    }
    if cases.is_empty() {
        return Err(format!(
            "unknown part '{part}' (expected develop or held-out)"
        ));
    }
    Ok(cases)
}

/// Result for one draft.
#[derive(Clone, Debug)]
pub struct ReviewCase {
    /// Example number and position, `0` for the unchanged draft.
    pub id: String,
    /// Kind of planted error, or `clean`.
    pub kind: String,
    /// Why there is no usable review.
    pub unavailable: Option<String>,
    /// Whether any finding is about the planted error. `None` for a clean draft.
    pub caught: Option<bool>,
    /// Findings about the planted error.
    pub true_findings: usize,
    /// Every other finding.
    pub false_alarms: Vec<String>,
}

/// Results over one part of the set.
#[derive(Clone, Debug)]
pub struct ReviewSetResult {
    /// `develop` or `held-out`.
    pub part: String,
    /// One entry per reviewed draft.
    pub cases: Vec<ReviewCase>,
}

/// Reviews every draft of `part` that has no saved review in `root` yet, then counts catches and
/// false alarms over all of them. Without `reviewer`, only saved reviews are counted, after
/// checking their saved replies again.
///
/// # Errors
///
/// Returns [`EvalError`] for an unknown part or an unusable folder. A failed call is reported in its
/// case.
pub fn run_review_set(
    root: &Path,
    part: &str,
    reviewer: Option<(&dyn RouteAdapter, &str)>,
    mut progress: impl FnMut(&str),
) -> Result<ReviewSetResult, EvalError> {
    let data = DataDir::new(root);
    data.ensure_base_dirs()
        .map_err(|e| EvalError(e.to_string()))?;
    let mut cases = Vec::new();
    for case in load(part).map_err(EvalError)? {
        let fixture = example_fixture(&case.example).map_err(EvalError)?;
        for k in 0..=case.plants.len() {
            let plant = k.checked_sub(1).map(|p| &case.plants[p]);
            let draft = plant.map_or_else(
                || case.draft.clone(),
                |p| case.draft.replacen(&p.find, &p.replace, 1),
            );
            let job = format!("r{}-{k}", case.example);
            let intake = eval_intake(&data, &fixture, &job)?;
            let mut report = read_saved_review(&intake.layout, &intake.requirements, &draft);
            if report.is_none() {
                let Some((adapter, model)) = reviewer else {
                    continue;
                };
                match run_independent_review(
                    &intake.layout,
                    &intake.requirements,
                    &draft,
                    adapter,
                    model,
                ) {
                    Ok(r) => report = Some(r),
                    Err(err) => progress(&format!("{job}: {err}")),
                }
            }
            let scored = judge_case(&job, plant, report.as_ref());
            progress(&format!(
                "{job} {}: {}, {} false alarm(s)",
                scored.kind,
                match (&scored.unavailable, scored.caught) {
                    (Some(why), _) => why.clone(),
                    (None, Some(true)) => "caught".into(),
                    (None, Some(false)) => "missed".into(),
                    (None, None) => "clean".into(),
                },
                scored.false_alarms.len()
            ));
            cases.push(scored);
        }
    }
    Ok(ReviewSetResult {
        part: part.to_owned(),
        cases,
    })
}

fn judge_case(id: &str, plant: Option<&Plant>, report: Option<&ReviewReport>) -> ReviewCase {
    let mut out = ReviewCase {
        id: id.trim_start_matches('r').to_owned(),
        kind: plant.map_or_else(|| "clean".to_owned(), |p| p.kind.clone()),
        unavailable: match report {
            None => Some("the call failed".into()),
            Some(r) => r.unavailable.clone(),
        },
        caught: plant.map(|_| false),
        true_findings: 0,
        false_alarms: Vec::new(),
    };
    let Some(report) = report else {
        return out;
    };
    let omitted = plant.is_some_and(|p| p.kind == "omitted");
    let about = |text: &str| {
        let text = text.to_lowercase();
        plant.is_some_and(|p| p.marks.iter().any(|m| text.contains(&m.to_lowercase())))
    };
    for i in &report.issues {
        if about(&format!("{} {}", i.quote, i.problem)) {
            out.true_findings += 1;
            out.caught = Some(true);
        } else {
            out.false_alarms
                .push(format!("\"{}\": {}", i.quote, i.problem));
        }
    }
    for i in &report.items {
        if !matches!(i.verdict, ReviewVerdict::NotMet | ReviewVerdict::Partial) {
            continue;
        }
        // A planted error really does damage the requirements it touches.
        if plant.is_some_and(|p| p.requirements.contains(&i.id)) {
            out.true_findings += 1;
            if omitted || about(&format!("{} {}", i.evidence, i.note)) {
                out.caught = Some(true);
            }
        } else {
            out.false_alarms
                .push(format!("{} {}: {}", i.id, i.verdict.as_str(), i.note));
        }
    }
    out
}

impl ReviewSetResult {
    fn planted(&self) -> (usize, usize) {
        let caught = self.cases.iter().filter_map(|c| c.caught);
        (caught.clone().filter(|c| *c).count(), caught.count())
    }

    fn findings(&self) -> (usize, usize) {
        (
            self.cases.iter().map(|c| c.true_findings).sum(),
            self.cases.iter().map(|c| c.false_alarms.len()).sum(),
        )
    }

    /// Serializes the counts and every case.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let count = |n: usize| JsonValue::u64(n as u64);
        let ((caught, planted), (right, wrong)) = (self.planted(), self.findings());
        JsonValue::Object(vec![
            ("schema".into(), JsonValue::string(REVIEW_SET_SCHEMA)),
            ("part".into(), JsonValue::string(&self.part)),
            ("planted".into(), count(planted)),
            ("caught".into(), count(caught)),
            ("true_findings".into(), count(right)),
            ("false_alarms".into(), count(wrong)),
            (
                "cases".into(),
                JsonValue::Array(
                    self.cases
                        .iter()
                        .map(|c| {
                            JsonValue::Object(vec![
                                ("id".into(), JsonValue::string(&c.id)),
                                ("kind".into(), JsonValue::string(&c.kind)),
                                (
                                    "unavailable".into(),
                                    c.unavailable
                                        .as_ref()
                                        .map_or(JsonValue::Null, JsonValue::string),
                                ),
                                (
                                    "caught".into(),
                                    c.caught.map_or(JsonValue::Null, JsonValue::Bool),
                                ),
                                ("true_findings".into(), count(c.true_findings)),
                                (
                                    "false_alarms".into(),
                                    JsonValue::Array(
                                        c.false_alarms.iter().map(JsonValue::string).collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// Renders the counts, one row per draft, and every false alarm in full.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let ((caught, planted), (right, wrong)) = (self.planted(), self.findings());
        let clean: Vec<&ReviewCase> = self.cases.iter().filter(|c| c.caught.is_none()).collect();
        let silent = clean
            .iter()
            .filter(|c| c.false_alarms.is_empty() && c.unavailable.is_none())
            .count();
        let mut out = format!(
            "# Reviewer check ({})\n\nCaught {caught} of {planted} planted errors. {right} findings were about a planted error and {wrong} were false alarms. {silent} of {} clean drafts got no finding.\n\n| Draft | Planted | Caught | Right findings | False alarms |\n| --- | --- | --- | ---: | ---: |\n",
            self.part,
            clean.len()
        );
        for c in &self.cases {
            let result = match (&c.unavailable, c.caught) {
                (Some(_), _) => "no review",
                (None, Some(true)) => "yes",
                (None, Some(false)) => "no",
                (None, None) => "-",
            };
            let _ = writeln!(
                out,
                "| {} | {} | {result} | {} | {} |",
                c.id,
                c.kind,
                c.true_findings,
                c.false_alarms.len()
            );
        }
        for c in &self.cases {
            for alarm in &c.false_alarms {
                let _ = write!(out, "\n- {} {}", c.id, alarm.replace('\n', " "));
            }
        }
        out.push('\n');
        out
    }
}
