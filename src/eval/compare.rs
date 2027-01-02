//! Compares ways of producing a draft on the bundled examples and measures each with
//! [`crate::quality`].
//!
//! Every trial is saved on its own (`<dir>/<example>/<mode>-<repeat>/`), so a stopped run carries
//! on where it was and saved drafts can be measured again without a model. Nothing here ranks
//! drafts by one number: the table shows each measurement with its spread.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{EvalError, EvalFixture, eval_intake, full_30_eval_fixtures};
use crate::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use crate::json::{self, JsonValue};
use crate::paths::{DataDir, write_atomic};
use crate::quality::{QualityReport, example_facts, score_draft};
use crate::routes::{ModelRequest, RouteAdapter};

/// Schema label of the combined result.
pub const COMPARE_SCHEMA: &str = "homeworky.mode-comparison.v1";
/// Most plain calls spent to match the agent's output tokens.
const MAX_CANDIDATES: usize = 8;

/// A way of producing a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareMode {
    /// One plain call with the assignment and nothing else.
    One,
    /// The direct path: one call plus checks.
    Fast,
    /// What `homeworky run` picks by itself.
    Auto,
    /// The tool-calling agent.
    Agent,
    /// The agent followed by an independent review and at most one repair.
    AgentReview,
    /// Plain calls until they have written as many tokens as the agent, then one is picked.
    EqualTokens,
}

impl CompareMode {
    /// Every mode, in the order trials run. Equal tokens comes last: it needs the agent's count.
    pub const ALL: [Self; 6] = [
        Self::One,
        Self::Fast,
        Self::Auto,
        Self::Agent,
        Self::AgentReview,
        Self::EqualTokens,
    ];

    /// Name used on the command line and in folder names.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::One => "one",
            Self::Fast => "fast",
            Self::Auto => "auto",
            Self::Agent => "agent",
            Self::AgentReview => "agent-review",
            Self::EqualTokens => "equal-tokens",
        }
    }

    /// Parses a comma-separated list, without duplicates and in running order.
    ///
    /// # Errors
    ///
    /// Returns a message naming the first unknown mode.
    pub fn parse_list(raw: &str) -> Result<Vec<Self>, String> {
        let wanted: Vec<&str> = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(bad) = wanted
            .iter()
            .find(|w| !Self::ALL.iter().any(|m| m.as_str() == **w))
        {
            return Err(format!(
                "unknown mode '{bad}' (expected one, fast, auto, agent, agent-review, or equal-tokens)"
            ));
        }
        let modes: Vec<Self> = Self::ALL
            .into_iter()
            .filter(|m| wanted.contains(&m.as_str()))
            .collect();
        if modes.is_empty() {
            return Err("name at least one mode".into());
        }
        if modes.contains(&Self::EqualTokens) && !modes.contains(&Self::Agent) {
            return Err("equal-tokens needs agent in the same comparison".into());
        }
        Ok(modes)
    }
}

/// What to compare and how often.
#[derive(Clone, Debug)]
pub struct CompareOptions {
    /// Two-digit numbers of bundled examples.
    pub examples: Vec<String>,
    /// Modes to run.
    pub modes: Vec<CompareMode>,
    /// Trials of each example and mode.
    pub repeats: usize,
    /// Model used throughout.
    pub model: String,
    /// Settings that must stay the same when a run is resumed, for example `num_ctx=8192`.
    pub settings: String,
    /// Run trials again that ended in an error.
    pub retry_failed: bool,
}

/// One saved trial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    /// Two-digit example number.
    pub example: String,
    /// Mode name.
    pub mode: String,
    /// Repeat, from 1.
    pub repeat: usize,
    /// Why there is no draft. A failed trial stays in the table.
    pub error: Option<String>,
    /// Model calls made.
    pub calls: u64,
    /// Tokens read by the model.
    pub prompt_tokens: u64,
    /// Tokens written by the model.
    pub output_tokens: u64,
    /// Wall time of the whole trial.
    pub elapsed_ms: u64,
    /// Why the writer stopped: `length` when the draft was left unfinished. Older trials have none.
    pub finish_reason: Option<String>,
}

impl Trial {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("example".into(), JsonValue::string(&self.example)),
            ("mode".into(), JsonValue::string(&self.mode)),
            ("repeat".into(), JsonValue::u64(self.repeat as u64)),
            (
                "error".into(),
                self.error
                    .as_ref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("calls".into(), JsonValue::u64(self.calls)),
            ("prompt_tokens".into(), JsonValue::u64(self.prompt_tokens)),
            ("output_tokens".into(), JsonValue::u64(self.output_tokens)),
            ("elapsed_ms".into(), JsonValue::u64(self.elapsed_ms)),
            (
                "finish_reason".into(),
                self.finish_reason
                    .as_ref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
        ])
    }

    fn read(dir: &Path) -> Option<Self> {
        let val = json::parse(&fs::read_to_string(dir.join("trial.json")).ok()?).ok()?;
        Some(Self {
            example: val.get_str("example")?.to_owned(),
            mode: val.get_str("mode")?.to_owned(),
            repeat: usize::try_from(val.get_u64("repeat")?).ok()?,
            error: val.get_str("error").map(str::to_owned),
            calls: val.get_u64("calls")?,
            prompt_tokens: val.get_u64("prompt_tokens")?,
            output_tokens: val.get_u64("output_tokens")?,
            elapsed_ms: val.get_u64("elapsed_ms")?,
            finish_reason: val.get_str("finish_reason").map(str::to_owned),
        })
    }
}

/// A trial with its measurements. `quality` is `None` when the trial has no draft.
#[derive(Clone, Debug)]
pub struct ScoredTrial {
    /// The saved trial.
    pub trial: Trial,
    /// Measurements of its draft.
    pub quality: Option<QualityReport>,
}

/// Every trial found in a comparison folder.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Model and settings recorded when the run started.
    pub setup: String,
    /// Trials by example, mode and repeat.
    pub trials: Vec<ScoredTrial>,
}

/// Finds a bundled example by its two-digit number.
///
/// # Errors
///
/// Returns a message when there is no such example.
pub fn example_fixture(example: &str) -> Result<EvalFixture, String> {
    example
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|n| full_30_eval_fixtures().into_iter().nth(n))
        .ok_or_else(|| format!("no example '{example}' (expected 01 to 30)"))
}

fn trial_dir(root: &Path, example: &str, mode: CompareMode, repeat: usize) -> PathBuf {
    root.join(example)
        .join(format!("{}-{repeat}", mode.as_str()))
}

/// Runs every missing trial, then measures everything in `root`.
///
/// `progress` gets one line per trial.
///
/// # Errors
///
/// Returns [`EvalError`] when `root` belongs to a comparison with another model or other settings,
/// or cannot be written. A failing model call ends only its own trial.
pub fn run_comparison(
    root: &Path,
    adapter: &dyn RouteAdapter,
    options: &CompareOptions,
    mut progress: impl FnMut(&str),
) -> Result<Comparison, EvalError> {
    let setup = format!("model={} {}", options.model, options.settings);
    let setup_path = root.join("setup.txt");
    fs::create_dir_all(root)?;
    match fs::read_to_string(&setup_path) {
        Ok(saved) if saved.trim() != setup.trim() => {
            return Err(EvalError(format!(
                "{} holds trials with '{}'. Use the same settings or another folder.",
                root.display(),
                saved.trim()
            )));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            write_atomic(&setup_path, setup.as_bytes())?;
        }
        Err(err) => {
            return Err(EvalError(format!(
                "could not read {}: {err}. Repair it or use another folder.",
                setup_path.display()
            )));
        }
    }
    let fixtures = options
        .examples
        .iter()
        .map(|e| example_fixture(e).map(|f| (e.as_str(), f)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(EvalError)?;

    for repeat in 1..=options.repeats {
        for (example, fixture) in &fixtures {
            for mode in &options.modes {
                let dir = trial_dir(root, example, *mode, repeat);
                if let Some(done) = Trial::read(&dir)
                    && !(options.retry_failed && done.error.is_some())
                {
                    continue;
                }
                fs::create_dir_all(&dir)?;
                let started = Instant::now();
                let mut trial = Trial {
                    example: (*example).to_owned(),
                    mode: mode.as_str().to_owned(),
                    repeat,
                    error: None,
                    calls: 0,
                    prompt_tokens: 0,
                    output_tokens: 0,
                    elapsed_ms: 0,
                    finish_reason: None,
                };
                let bench = Bench {
                    root,
                    adapter,
                    model: &options.model,
                    fixture,
                    dir: &dir,
                };
                let draft = match mode {
                    CompareMode::One => bench.plain_call(&mut trial),
                    CompareMode::EqualTokens => bench.equal_tokens(&mut trial),
                    CompareMode::Fast => bench.pipeline(&mut trial, ExecutionMode::Fast, false),
                    CompareMode::Auto => bench.pipeline(&mut trial, ExecutionMode::Auto, false),
                    CompareMode::Agent => bench.pipeline(&mut trial, ExecutionMode::Agent, false),
                    CompareMode::AgentReview => {
                        bench.pipeline(&mut trial, ExecutionMode::Agent, true)
                    }
                };
                // Time of reused calls is already in the trial.
                trial.elapsed_ms = trial.elapsed_ms.saturating_add(
                    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                );
                match draft {
                    Ok(text) => write_atomic(&dir.join("draft.md"), text.as_bytes())?,
                    Err(err) => trial.error = Some(err),
                }
                // Written last: a trial without this file is run again.
                write_atomic(
                    &dir.join("trial.json"),
                    trial.to_json().to_pretty_string().as_bytes(),
                )?;
                progress(&format!(
                    "{example} {} #{repeat}: {} in {} s, {} calls, {} output tokens",
                    mode.as_str(),
                    trial.error.as_deref().unwrap_or("done"),
                    trial.elapsed_ms / 1000,
                    trial.calls,
                    trial.output_tokens
                ));
            }
        }
    }
    score_saved(root)
}

struct Bench<'a> {
    root: &'a Path,
    adapter: &'a dyn RouteAdapter,
    model: &'a str,
    fixture: &'a EvalFixture,
    dir: &'a Path,
}

impl Bench<'_> {
    fn plain_call(&self, trial: &mut Trial) -> Result<String, String> {
        let f = self.fixture;
        // As much as the fast path may write, follow-up calls included.
        let bounds = crate::helpers::extract_length_bounds(f.prompt);
        let room = crate::finish::draft_room(bounds.word_max.or(bounds.word_min))
            * (1 + crate::finish::MAX_CONTINUATIONS);
        trial.calls += 1;
        let reply = self
            .adapter
            .call(&ModelRequest {
                system: format!(
                    "Write a draft at level {} in language {} ({}).",
                    f.level.as_canonical(),
                    f.language,
                    f.locale
                ),
                user: f.prompt.to_owned(),
                model: self.model.to_owned(),
                temperature: 0.3,
                max_tokens: Some(room),
                json_schema: None,
            })
            .map_err(|e| e.to_string())?;
        trial.prompt_tokens += reply.prompt_tokens.unwrap_or(0);
        trial.output_tokens += reply.completion_tokens.unwrap_or(0);
        trial.finish_reason = reply.finish_reason;
        if reply.text.trim().is_empty() {
            return Err("empty reply".into());
        }
        Ok(reply.text)
    }

    /// Spends the agent's output tokens on plain calls and keeps the most typical draft.
    fn equal_tokens(&self, trial: &mut Trial) -> Result<String, String> {
        let sibling = |mode| trial_dir(self.root, &trial.example, mode, trial.repeat);
        let budget = Trial::read(&sibling(CompareMode::Agent))
            .map(|t| t.output_tokens)
            .filter(|t| *t > 0)
            .ok_or("the agent trial has no token count to match")?;
        let mut drafts = Vec::new();
        let one = sibling(CompareMode::One);
        if let Some(first) = Trial::read(&one).filter(|t| t.error.is_none())
            && let Ok(text) = fs::read_to_string(one.join("draft.md"))
        {
            drafts.push((text, first.finish_reason));
            trial.calls = first.calls;
            trial.prompt_tokens = first.prompt_tokens;
            trial.output_tokens = first.output_tokens;
            trial.elapsed_ms = first.elapsed_ms;
        }
        while drafts.is_empty() || trial.output_tokens < budget && drafts.len() < MAX_CANDIDATES {
            let text = self.plain_call(trial)?;
            drafts.push((text, trial.finish_reason.take()));
        }
        let (mut drafts, mut reasons): (Vec<String>, Vec<Option<String>>) =
            drafts.into_iter().unzip();
        for (n, draft) in drafts.iter().enumerate() {
            write_atomic(
                &self.dir.join(format!("candidate-{}.md", n + 1)),
                draft.as_bytes(),
            )
            .map_err(|e| e.to_string())?;
        }
        let picked = pick_typical(self.fixture.prompt, &drafts);
        trial.finish_reason = reasons.swap_remove(picked);
        Ok(drafts.swap_remove(picked))
    }

    fn pipeline(
        &self,
        trial: &mut Trial,
        mode: ExecutionMode,
        review: bool,
    ) -> Result<String, String> {
        let data = DataDir::new(self.root.join("jobs"));
        data.ensure_base_dirs().map_err(|e| e.to_string())?;
        // A job left behind by an interrupted attempt is kept, and the trial gets a fresh one.
        let job_id = (1..1000)
            .map(|n| format!("e{}-{}-{}-a{n}", trial.example, trial.mode, trial.repeat))
            .find(|id| !data.root().join("work").join(id).exists())
            .ok_or("too many interrupted attempts")?;
        let intake = eval_intake(&data, self.fixture, &job_id).map_err(|e| e.to_string())?;
        let result = run_pipeline_with_policy_and_progress(
            &data,
            &intake.layout,
            &PipelineRunOptions {
                writer: (self.adapter, self.model.to_owned()),
                judge: (self.adapter, self.model.to_owned()),
                versions: 1,
                max_loops: 1,
                voice: VoiceOptions::default(),
                resume: false,
            },
            &PipelinePolicyConfig {
                mode,
                review,
                ..PipelinePolicyConfig::default()
            },
            |_| {},
        );
        // Calls made before a failure were still paid for.
        for entry in crate::planner::read_ledger(&intake.layout.ledger_path()).unwrap_or_default() {
            trial.calls += 1;
            trial.prompt_tokens += entry.prompt_tokens;
            trial.output_tokens += entry.completion_tokens;
        }
        let run = result.map_err(|e| e.to_string())?;
        let open = crate::finish::unfinished_parts(&intake.layout);
        trial.finish_reason = Some(if open.is_empty() { "stop" } else { "length" }.to_owned());
        fs::read_to_string(&run.delivery.deliverable_path).map_err(|e| e.to_string())
    }
}

/// Picks the draft that shares most words with the others, among those within the word limit when
/// any is. It looks at neither the fact list nor any other measurement in the table.
#[must_use]
pub fn pick_typical(assignment: &str, drafts: &[String]) -> usize {
    let words = |text: &str| -> BTreeSet<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .flat_map(|w| {
                // Scripts without spaces are compared by character.
                if w.is_ascii() || w.chars().count() < 12 {
                    vec![w.to_lowercase()]
                } else {
                    w.chars().map(String::from).collect()
                }
            })
            .collect()
    };
    let sets: Vec<BTreeSet<String>> = drafts.iter().map(|d| words(d)).collect();
    let fits: Vec<bool> = drafts
        .iter()
        .map(|d| score_draft(assignment, &[], &[], d).within_limit() != Some(false))
        .collect();
    let any_fits = fits.iter().any(|f| *f);
    let mut best = (0, 0u64);
    for (k, set) in sets.iter().enumerate() {
        if any_fits && !fits[k] {
            continue;
        }
        let shared: u64 = sets
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != k)
            .map(|(_, other)| {
                let both = set.intersection(other).count() as u64;
                let all = set.union(other).count().max(1) as u64;
                both * 10_000 / all
            })
            .sum();
        // One is added so that the first candidate that fits always beats the starting value.
        if shared + 1 > best.1 {
            best = (k, shared + 1);
        }
    }
    best.0
}

/// Measures every saved trial in `root` again. No model is called.
///
/// # Errors
///
/// Returns [`EvalError`] when `root` holds no trials or names an unknown example.
pub fn score_saved(root: &Path) -> Result<Comparison, EvalError> {
    let setup = fs::read_to_string(root.join("setup.txt")).map_err(|e| {
        EvalError(format!(
            "{} is not a comparison folder: {e}",
            root.display()
        ))
    })?;
    let mut trials = Vec::new();
    for n in 1..=full_30_eval_fixtures().len() {
        let example = format!("{n:02}");
        let Ok(entries) = fs::read_dir(root.join(&example)) else {
            continue;
        };
        let fixture = example_fixture(&example).map_err(EvalError)?;
        let facts = example_facts(&example).map_err(EvalError)?;
        for dir in entries.flatten().map(|e| e.path()) {
            let Some(trial) = Trial::read(&dir) else {
                continue;
            };
            let quality = (trial.error.is_none())
                .then(|| fs::read_to_string(dir.join("draft.md")).ok())
                .flatten()
                .map(|draft| score_draft(fixture.prompt, &facts, &[], &draft));
            trials.push(ScoredTrial { trial, quality });
        }
    }
    if trials.is_empty() {
        return Err(EvalError(format!(
            "{} holds no finished trials",
            root.display()
        )));
    }
    let order = |t: &Trial| {
        (
            t.example.clone(),
            CompareMode::ALL.iter().position(|m| m.as_str() == t.mode),
            t.repeat,
        )
    };
    trials.sort_by_key(|t| order(&t.trial));
    Ok(Comparison {
        setup: setup.trim().to_owned(),
        trials,
    })
}

/// Median with the smallest and largest value, or just the value when all agree.
fn spread(mut values: Vec<u64>) -> String {
    values.sort_unstable();
    let (Some(low), Some(high)) = (values.first(), values.last()) else {
        return "-".into();
    };
    let middle = values[(values.len() - 1) / 2];
    if low == high {
        low.to_string()
    } else {
        format!("{middle} ({low} to {high})")
    }
}

impl Comparison {
    fn groups(&self) -> Vec<(&str, &str, Vec<&ScoredTrial>)> {
        let mut out: Vec<(&str, &str, Vec<&ScoredTrial>)> = Vec::new();
        for t in &self.trials {
            match out.last_mut() {
                Some((e, m, list)) if *e == t.trial.example && *m == t.trial.mode => list.push(t),
                _ => out.push((&t.trial.example, &t.trial.mode, vec![t])),
            }
        }
        out
    }

    /// Serializes every trial with its measurements.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema".into(), JsonValue::string(COMPARE_SCHEMA)),
            ("setup".into(), JsonValue::string(&self.setup)),
            (
                "trials".into(),
                JsonValue::Array(
                    self.trials
                        .iter()
                        .map(|t| {
                            JsonValue::Object(vec![
                                ("trial".into(), t.trial.to_json()),
                                (
                                    "quality".into(),
                                    t.quality
                                        .as_ref()
                                        .map_or(JsonValue::Null, QualityReport::to_json),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// Renders one table per example and the totals of each mode.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        const HEAD: &str = "| Example | Mode | Drafts | Cut off | Facts present | Only in copied text | Unsupported quantities | Wrong equations | Quotations not found | Within word limit | Output tokens | Seconds |\n| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n";
        let mut out = format!(
            "# Mode comparison\n\nSetup: `{}`. A cell shows the median, then the lowest and highest value when they differ.\n\n{HEAD}",
            self.setup
        );
        for (example, mode, trials) in self.groups() {
            row(&mut out, example, mode, &trials);
        }
        let _ = write!(
            out,
            "\n## All examples together\n\n{}",
            HEAD.replacen("Example", "Examples", 1)
        );
        for mode in CompareMode::ALL.iter().map(|m| m.as_str()) {
            let trials: Vec<&ScoredTrial> = self
                .trials
                .iter()
                .filter(|t| t.trial.mode == mode)
                .collect();
            if !trials.is_empty() {
                let examples: BTreeSet<&str> =
                    trials.iter().map(|t| t.trial.example.as_str()).collect();
                total_row(&mut out, examples.len(), mode, &trials);
            }
        }
        for t in &self.trials {
            if let Some(err) = &t.trial.error {
                let _ = writeln!(
                    out,
                    "\nNo draft: {} {} #{}: {}",
                    t.trial.example,
                    t.trial.mode,
                    t.trial.repeat,
                    err.lines().next().unwrap_or_default()
                );
            }
        }
        out.push_str("\nThese are separate measurements, not grades. They do not judge the writing, and a few trials cannot settle a small difference.\n");
        out
    }
}

fn row(out: &mut String, example: &str, mode: &str, trials: &[&ScoredTrial]) {
    let scored: Vec<&QualityReport> = trials.iter().filter_map(|t| t.quality.as_ref()).collect();
    let over =
        |f: fn(&QualityReport) -> usize| spread(scored.iter().map(|q| f(q) as u64).collect());
    let facts = scored.first().map_or(0, |q| q.facts_total);
    let _ = writeln!(
        out,
        "| {example} | {mode} | {} of {} | {} | {} of {facts} | {} | {} | {} | {} | {} | {} | {} |",
        scored.len(),
        trials.len(),
        cut_off(trials),
        over(|q| q.facts_present),
        over(|q| q.facts_copied),
        over(|q| q.unsupported.len()),
        over(|q| q.equations_wrong.len()),
        over(|q| q.quotes_missing.len()),
        limits(&scored),
        spread(trials.iter().map(|t| t.trial.output_tokens).collect()),
        spread(trials.iter().map(|t| t.trial.elapsed_ms / 1000).collect()),
    );
}

fn total_row(out: &mut String, examples: usize, mode: &str, trials: &[&ScoredTrial]) {
    let scored: Vec<&QualityReport> = trials.iter().filter_map(|t| t.quality.as_ref()).collect();
    let sum = |f: fn(&QualityReport) -> usize| scored.iter().map(|q| f(q)).sum::<usize>();
    let _ = writeln!(
        out,
        "| {examples} | {mode} | {} of {} | {} | {} of {} | {} | {} | {} | {} | {} | {} | {} |",
        scored.len(),
        trials.len(),
        cut_off(trials),
        sum(|q| q.facts_present),
        sum(|q| q.facts_total),
        sum(|q| q.facts_copied),
        sum(|q| q.unsupported.len()),
        sum(|q| q.equations_wrong.len()),
        sum(|q| q.quotes_missing.len()),
        limits(&scored),
        trials.iter().map(|t| t.trial.output_tokens).sum::<u64>(),
        trials
            .iter()
            .map(|t| t.trial.elapsed_ms / 1000)
            .sum::<u64>(),
    );
}

/// How many drafts end at the output limit.
fn cut_off(trials: &[&ScoredTrial]) -> String {
    let reasons: Vec<&str> = trials
        .iter()
        .filter(|t| t.quality.is_some())
        .filter_map(|t| t.trial.finish_reason.as_deref())
        .collect();
    if reasons.is_empty() {
        return "not recorded".into();
    }
    let cut = reasons
        .iter()
        .filter(|r| crate::finish::hit_limit(Some(r)))
        .count();
    format!("{cut} of {}", reasons.len())
}

fn limits(scored: &[&QualityReport]) -> String {
    let limited: Vec<bool> = scored.iter().filter_map(|q| q.within_limit()).collect();
    if limited.is_empty() {
        "no limit".into()
    } else {
        format!(
            "{} of {}",
            limited.iter().filter(|m| **m).count(),
            limited.len()
        )
    }
}
