//! Command line for the measurements under `homeworky eval`: scoring a draft, comparing modes and
//! checking the reviewer.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::compare::{
    CompareMode, CompareOptions, Comparison, example_fixture, run_comparison, score_saved,
};
use super::review_set::run_review_set;
use crate::cli::sanitize_terminal_text;
use crate::json::JsonValue;
use crate::paths::DataDir;
use crate::quality::{example_facts, score_draft};
use crate::retention::Config;
use crate::routes::{LocalAdapterOptions, LocalOpenAiAdapter};

/// Help lines for the measuring forms of `homeworky eval`.
macro_rules! measure_usage {
    () => {
        concat!(
            "       homeworky eval --score <draft.md> (--example <01-30> | --assignment <file>) [--source <file>...] [--json]\n",
            "       homeworky eval --compare one,fast,auto,agent,agent-review,equal-tokens --examples <14,26> --writer-model <model> [--repeats <n>] [--retry-failed] [--dir <folder>] [--num-ctx <tokens>] [--think auto|on|off] [--local-url <url>] [--json] [--out <file>]\n",
            "       homeworky eval --rescore <folder> [--json] [--out <file>]\n",
            "       homeworky eval --review-set develop|held-out [--writer-model <model>] [--dir <folder>] [--num-ctx <tokens>] [--think auto|on|off] [--local-url <url>] [--json] [--out <file>]"
        )
    };
}
pub(crate) use measure_usage;

/// Longest file read for scoring.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// A single local call can take minutes on a busy laptop.
const CALL_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_REPEATS: usize = 50;

#[derive(Default)]
struct Args {
    score: Option<PathBuf>,
    compare: Option<String>,
    rescore: Option<PathBuf>,
    review_set: Option<String>,
    example: Option<String>,
    assignment: Option<PathBuf>,
    sources: Vec<PathBuf>,
    examples: Option<String>,
    repeats: usize,
    model: Option<String>,
    dir: Option<PathBuf>,
    out: Option<PathBuf>,
    local_url: Option<String>,
    num_ctx: Option<u64>,
    think: Option<bool>,
    retry_failed: bool,
    json: bool,
}

/// Runs the command when `args` ask for one of the measuring forms. Returns `None` for the
/// blind-judge suite, which the caller handles.
pub(crate) fn run_measure_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> Option<u8> {
    const FORMS: [&str; 4] = ["--score", "--compare", "--rescore", "--review-set"];
    if !args.iter().any(|a| FORMS.contains(&a.as_str())) {
        return None;
    }
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}\n{}", measure_usage!());
            return Some(2);
        }
    };
    let result = run(data_dir, &parsed, stderr).and_then(|text| {
        if let Some(path) = &parsed.out {
            std::fs::write(path, &text)
                .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        }
        Ok(text)
    });
    Some(match result {
        Ok(text) => {
            let _ = writeln!(stdout, "{}", sanitize_terminal_text(&text));
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {}", sanitize_terminal_text(&err));
            1
        }
    })
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        repeats: 1,
        ..Args::default()
    };
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--json" => {
                out.json = true;
                continue;
            }
            "--retry-failed" => {
                out.retry_failed = true;
                continue;
            }
            _ => {}
        }
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--score" => out.score = Some(value()?.into()),
            "--compare" => out.compare = Some(value()?),
            "--rescore" => out.rescore = Some(value()?.into()),
            "--review-set" => out.review_set = Some(value()?),
            "--example" => out.example = Some(value()?),
            "--assignment" => out.assignment = Some(value()?.into()),
            "--source" => out.sources.push(value()?.into()),
            "--examples" => out.examples = Some(value()?),
            "--repeats" => {
                let raw = value()?;
                out.repeats = raw
                    .parse()
                    .ok()
                    .filter(|n| (1..=MAX_REPEATS).contains(n))
                    .ok_or_else(|| format!("--repeats '{raw}' must be 1 to {MAX_REPEATS}"))?;
            }
            "--writer-model" => out.model = Some(value()?),
            "--dir" => out.dir = Some(value()?.into()),
            "--out" => out.out = Some(value()?.into()),
            "--local-url" => out.local_url = Some(value()?),
            "--num-ctx" => {
                let raw = value()?;
                let n: u64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --num-ctx '{raw}'"))?;
                out.num_ctx = Some(n.clamp(1_024, 1_048_576));
            }
            "--think" => {
                out.think = match value()?.as_str() {
                    "auto" => None,
                    "on" => Some(true),
                    "off" => Some(false),
                    other => {
                        return Err(format!(
                            "invalid --think '{other}' (expected auto, on, or off)"
                        ));
                    }
                }
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    let forms = [
        out.score.is_some(),
        out.compare.is_some(),
        out.rescore.is_some(),
        out.review_set.is_some(),
    ];
    if forms.iter().filter(|f| **f).count() > 1 {
        return Err("use one of --score, --compare, --rescore, --review-set at a time".into());
    }
    if out.score.is_some() && out.example.is_some() == out.assignment.is_some() {
        return Err("--score needs either --example or --assignment".into());
    }
    if out.compare.is_some() && (out.model.is_none() || out.examples.is_none()) {
        return Err("--compare needs --examples and --writer-model".into());
    }
    Ok(out)
}

fn read_text(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 2 MB", path.display()));
    }
    std::fs::read_to_string(path)
        .map(|t| t.replace("\r\n", "\n"))
        .map_err(|e| format!("could not read {}: {e}", path.display()))
}

fn adapter(data_dir: &DataDir, args: &Args) -> Result<LocalOpenAiAdapter, String> {
    let config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    let url = crate::retention::resolve_local_url(args.local_url.as_deref(), &config);
    Ok(LocalOpenAiAdapter::from_url(&url, CALL_TIMEOUT)
        .map_err(|e| e.to_string())?
        .with_options(LocalAdapterOptions {
            num_ctx: args.num_ctx,
            think: args.think,
        }))
}

fn settings(args: &Args) -> String {
    let think = match args.think {
        None => "auto",
        Some(true) => "on",
        Some(false) => "off",
    };
    let ctx = args
        .num_ctx
        .map_or_else(|| "default".to_owned(), |n| n.to_string());
    format!("num_ctx={ctx} think={think}")
}

fn show(json: bool, value: impl FnOnce() -> JsonValue, text: impl FnOnce() -> String) -> String {
    if json {
        value().to_pretty_string()
    } else {
        text()
    }
}

fn run<E: Write>(data_dir: &DataDir, args: &Args, stderr: &mut E) -> Result<String, String> {
    if let Some(draft) = &args.score {
        let (assignment, facts) = match (&args.example, &args.assignment) {
            (Some(example), _) => (
                example_fixture(example)?.prompt.replace("\r\n", "\n"),
                example_facts(&format!("{:02}", example.parse::<usize>().unwrap_or(0)))?,
            ),
            (None, Some(path)) => (read_text(path)?, Vec::new()),
            (None, None) => return Err("--score needs --example or --assignment".into()),
        };
        let sources = args
            .sources
            .iter()
            .map(|p| read_text(p))
            .collect::<Result<Vec<_>, _>>()?;
        let report = score_draft(&assignment, &facts, &sources, &read_text(draft)?);
        return Ok(show(
            args.json,
            || report.to_json(),
            || report.render_text(),
        ));
    }
    let table = |c: &Comparison| show(args.json, || c.to_json(), || c.render_markdown());
    if let Some(dir) = &args.rescore {
        return score_saved(dir).map(|c| table(&c)).map_err(|e| e.0);
    }
    let mut progress = |line: &str| {
        let _ = writeln!(stderr, "{}", sanitize_terminal_text(line));
    };
    if let Some(part) = &args.review_set {
        let root = args
            .dir
            .clone()
            .unwrap_or_else(|| data_dir.root().join("eval-review-set"));
        let reviewer = match &args.model {
            Some(model) => Some((adapter(data_dir, args)?, model.as_str())),
            None => None,
        };
        let result = run_review_set(
            &root,
            part,
            reviewer
                .as_ref()
                .map(|(a, m)| (a as &dyn crate::routes::RouteAdapter, *m)),
            &mut progress,
        )
        .map_err(|e| e.0)?;
        return Ok(show(
            args.json,
            || result.to_json(),
            || result.render_markdown(),
        ));
    }
    let mut examples: Vec<String> = Vec::new();
    for raw in args.examples.iter().flat_map(|list| list.split(',')) {
        // Folders and results are named by the two-digit number, however it was typed.
        let number = raw.trim().parse::<usize>().unwrap_or(0);
        let name = format!("{number:02}");
        example_fixture(&name)
            .map_err(|_| format!("no example '{}' (expected 01 to 30)", raw.trim()))?;
        if !examples.contains(&name) {
            examples.push(name);
        }
    }
    let options = CompareOptions {
        examples,
        modes: CompareMode::parse_list(args.compare.as_deref().unwrap_or_default())?,
        repeats: args.repeats,
        model: args.model.clone().unwrap_or_default(),
        settings: settings(args),
        retry_failed: args.retry_failed,
    };
    let root = args
        .dir
        .clone()
        .unwrap_or_else(|| data_dir.root().join("eval-compare"));
    run_comparison(&root, &adapter(data_dir, args)?, &options, &mut progress)
        .map(|c| table(&c))
        .map_err(|e| e.0)
}
