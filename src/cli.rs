//! Command-line interface for the `homeworky` binary.
//!
//! Exposes a testable [`run`] entrypoint taking explicit argument slices and I/O streams
//! so CLI commands can be verified deterministically without spawning child processes.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use std::time::Duration;

use crate::Stage;
use crate::intake::{IntakeRequest, IntakeSource, UnreadSourceKind, answer_question, run_intake};
use crate::paths::{DataDir, default_data_dir};
use crate::planner::{PlanInput, compute_plan, read_ledger};
use crate::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use crate::retention::{Config, now_epoch_secs, prune_dry_run, set_job_pinned};
use crate::routes::{
    DEFAULT_LOCAL_ENDPOINT, LocalOpenAiAdapter, RouteAdapter, SystemProbeEnv, detect_routes,
    format_inventory_text, is_valid_opt_in_route, policy_notice_for,
};
use crate::schema::Requirements;
use crate::sources::{
    AuthorizedTranscript, ProvidedReading, ResearchRequest, refuse_video_scrape, run_research_stage,
};

/// Executes the `homeworky` CLI with the given arguments and I/O streams.
///
/// Returns an exit status code (`0` on success, `2` on usage error, `1` on runtime error).
pub fn run<R: BufRead, W: Write, E: Write>(
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let (data_dir_override, rest) = extract_global_data_dir(args);
    let data_dir = match resolve_data_dir(data_dir_override) {
        Ok(d) => d,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 1;
        }
    };

    match rest.first().map(String::as_str) {
        Some("stages") => {
            for (index, stage) in Stage::ALL.iter().enumerate() {
                let _ = writeln!(stdout, "{}. {stage}", index + 1);
            }
            0
        }
        Some("--version" | "version") => {
            let _ = writeln!(stdout, "homeworky {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("--help" | "-h" | "help") => {
            print_help(stdout);
            0
        }
        Some("profile") => run_profile(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("routes") => run_routes_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("plan") => run_plan_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("research") => run_research_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("intake") => run_intake_cmd(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("answer") => run_answer_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("prune") => run_prune_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("pin") => run_pin_cmd(&data_dir, &rest[1..], true, stdout, stderr),
        Some("unpin") => run_pin_cmd(&data_dir, &rest[1..], false, stdout, stderr),
        _ => {
            print_usage(stderr);
            2
        }
    }
}

fn extract_global_data_dir(args: &[String]) -> (Option<PathBuf>, Vec<String>) {
    let mut data_dir = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut idx = 0;
    while idx < args.len() {
        if args[idx] == "--data-dir" {
            if let Some(val) = args.get(idx + 1) {
                data_dir = Some(PathBuf::from(val));
                idx += 2;
                continue;
            }
        } else if let Some(val) = args[idx].strip_prefix("--data-dir=") {
            data_dir = Some(PathBuf::from(val));
            idx += 1;
            continue;
        }
        rest.push(args[idx].clone());
        idx += 1;
    }
    (data_dir, rest)
}

fn resolve_data_dir(explicit: Option<PathBuf>) -> Result<DataDir, String> {
    let root = explicit.unwrap_or_else(default_data_dir);
    let base = DataDir::new(&root);
    let config = Config::load_or_default(&base).map_err(|e| e.to_string())?;
    if let Some(out) = config.output_dir {
        DataDir::with_output_root(root, out).map_err(|e| e.to_string())
    } else {
        Ok(base)
    }
}

fn run_profile<R: BufRead, W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let store = ProfileStore::new(data_dir);
    match args.first().map(String::as_str) {
        Some("list") => match store.list() {
            Ok(profiles) => {
                if profiles.is_empty() {
                    let _ = writeln!(stdout, "No profiles found.");
                } else {
                    for p in profiles {
                        let _ = writeln!(
                            stdout,
                            "{}\t{}\t{}\t{}",
                            p.id,
                            p.name,
                            p.level.as_canonical(),
                            p.locale
                        );
                    }
                }
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                1
            }
        },
        Some("show") => {
            let Some(id) = args.get(1) else {
                let _ = writeln!(stderr, "usage: homeworky profile show <id>");
                return 2;
            };
            match store.load(id) {
                Ok(p) => {
                    let today = CivilDate::today_utc();
                    let _ = writeln!(stdout, "id: {}", p.id);
                    let _ = writeln!(stdout, "name: {}", p.name);
                    let _ = writeln!(stdout, "level: {}", p.level.as_canonical());
                    let _ = writeln!(stdout, "language: {}", p.language);
                    let _ = writeln!(stdout, "locale: {}", p.locale);
                    let _ = writeln!(stdout, "culture: {}", p.culture);
                    if let Some(course) = &p.course {
                        let _ = writeln!(stdout, "course: {course}");
                    }
                    let _ = writeln!(stdout, "dynamic_date: {}", p.format_date(today, None));
                    0
                }
                Err(err) => {
                    let _ = writeln!(stderr, "error: {err}");
                    1
                }
            }
        }
        Some("set") => run_profile_set(&store, &args[1..], stdout, stderr),
        Some("advance") => run_profile_advance(&store, &args[1..], stdin, stdout, stderr),
        _ => {
            let _ = writeln!(
                stderr,
                "usage: homeworky profile list | show <id> | set <id> ... | advance <id> [--yes]"
            );
            2
        }
    }
}

fn run_profile_set<W: Write, E: Write>(
    store: &ProfileStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(
            stderr,
            "usage: homeworky profile set <id> --name <name> --level <level> [--language <lang>] [--locale <loc>] [--culture <culture>] [--course <course>]"
        );
        return 2;
    };

    let existing = store.load(id).ok();
    let mut name = existing.as_ref().map(|p| p.name.clone());
    let mut level = existing.as_ref().map(|p| p.level.clone());
    let mut language = existing
        .as_ref()
        .map_or_else(|| "en".to_owned(), |p| p.language.clone());
    let mut locale = existing
        .as_ref()
        .map_or_else(|| "en-US".to_owned(), |p| p.locale.clone());
    let mut culture = existing
        .as_ref()
        .map_or_else(|| "US".to_owned(), |p| p.culture.clone());
    let mut course = existing.and_then(|p| p.course);

    let mut idx = 1;
    while idx < args.len() {
        let flag = args[idx].as_str();
        let Some(val) = args.get(idx + 1) else {
            let _ = writeln!(stderr, "error: missing value for {flag}");
            return 2;
        };
        match flag {
            "--name" => name = Some(val.clone()),
            "--level" => match EducationLevel::parse(val) {
                Ok(lvl) => level = Some(lvl),
                Err(err) => {
                    let _ = writeln!(stderr, "error: {err}");
                    return 2;
                }
            },
            "--language" => language.clone_from(val),
            "--locale" => locale.clone_from(val),
            "--culture" => culture.clone_from(val),
            "--course" => {
                course = if val.trim().is_empty() {
                    None
                } else {
                    Some(val.clone())
                };
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
        idx += 2;
    }

    let Some(name) = name else {
        let _ = writeln!(stderr, "error: --name is required when creating a profile");
        return 2;
    };
    let Some(level) = level else {
        let _ = writeln!(stderr, "error: --level is required when creating a profile");
        return 2;
    };

    let profile = Profile {
        id: id.clone(),
        name,
        level,
        language,
        locale,
        culture,
        course,
    };

    match store.save(&profile) {
        Ok(path) => {
            let _ = writeln!(
                stdout,
                "Saved profile '{}' to {}",
                profile.id,
                path.display()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_profile_advance<R: BufRead, W: Write, E: Write>(
    store: &ProfileStore,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(stderr, "usage: homeworky profile advance <id> [--yes]");
        return 2;
    };
    let explicit_yes = args[1..].iter().any(|a| a == "--yes" || a == "-y");

    let preview = match store.advance(id, false) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let Some(proposed) = preview.proposed else {
        let _ = writeln!(
            stdout,
            "Profile '{}' is at '{}'; no automatic next level to propose.",
            preview.profile_id,
            preview.current.as_canonical()
        );
        return 0;
    };

    let confirmed = if explicit_yes {
        true
    } else {
        let _ = write!(
            stdout,
            "Propose advancing '{}' from {} to {}? [y/N]: ",
            preview.profile_id,
            preview.current.as_canonical(),
            proposed.as_canonical()
        );
        let _ = stdout.flush();
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(_) => matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
            Err(_) => false,
        }
    };

    if !confirmed {
        let _ = writeln!(
            stdout,
            "Not applied. Profile '{}' remains at {}.",
            preview.profile_id,
            preview.current.as_canonical()
        );
        return 0;
    }

    match store.advance(id, true) {
        Ok(done) => {
            if let Some(next) = done.proposed {
                let _ = writeln!(
                    stdout,
                    "Advanced profile '{}' from {} to {}.",
                    done.profile_id,
                    done.current.as_canonical(),
                    next.as_canonical()
                );
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

struct ParsedIntakeArgs {
    job_id: String,
    profile_id: String,
    explicit_date: Option<String>,
    level_override: Option<EducationLevel>,
    read_stdin: bool,
    sources: Vec<IntakeSource>,
}

fn parse_intake_args(args: &[String]) -> Result<ParsedIntakeArgs, String> {
    let mut job_id: Option<String> = None;
    let mut profile_id: Option<String> = None;
    let mut explicit_date: Option<String> = None;
    let mut level_override: Option<EducationLevel> = None;
    let mut read_stdin = false;
    let mut sources = Vec::new();

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--stdin" => {
                read_stdin = true;
                idx += 1;
            }
            flag @ ("--job" | "--profile" | "--file" | "--attach" | "--link" | "--date"
            | "--level") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--job" => job_id = Some(val.clone()),
                    "--profile" => profile_id = Some(val.clone()),
                    "--file" => sources.push(IntakeSource::TextFile(PathBuf::from(val))),
                    "--attach" => {
                        let p = PathBuf::from(val);
                        let kind = UnreadSourceKind::from_path(&p);
                        sources.push(IntakeSource::UnreadFile { path: p, kind });
                    }
                    "--link" => sources.push(IntakeSource::UnfetchedLink(val.clone())),
                    "--date" => explicit_date = Some(val.clone()),
                    "--level" => {
                        let lvl = EducationLevel::parse(val).map_err(|e| e.to_string())?;
                        level_override = Some(lvl);
                    }
                    _ => {}
                }
                idx += 2;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky intake --job <id> --profile <id> (--file <path> | --stdin) [--attach <path>] [--link <url>] [--date <date>]".to_owned()
    })?;
    let profile_id = profile_id.ok_or_else(|| "--profile <id> is required".to_owned())?;

    Ok(ParsedIntakeArgs {
        job_id,
        profile_id,
        explicit_date,
        level_override,
        read_stdin,
        sources,
    })
}

fn run_intake_cmd<R: BufRead, W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut parsed = match parse_intake_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };

    if parsed.read_stdin {
        let mut buf = String::new();
        if let Err(err) = stdin.read_to_string(&mut buf) {
            let _ = writeln!(stderr, "error reading stdin: {err}");
            return 1;
        }
        parsed.sources.push(IntakeSource::PastedText {
            label: "stdin".into(),
            content: buf,
        });
    }

    let store = ProfileStore::new(data_dir);
    let profile = match store.load(&parsed.profile_id) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let req = IntakeRequest {
        job_id: parsed.job_id,
        sources: parsed.sources,
        explicit_date: parsed.explicit_date,
        level_override: parsed.level_override,
        today: CivilDate::today_utc(),
    };

    match run_intake(data_dir, &profile, &req) {
        Ok(res) => {
            let mode_str = res
                .requirements
                .output_mode
                .map_or("missing", crate::schema::OutputMode::as_str);
            let _ = writeln!(stdout, "Intake complete for job '{}'", res.layout.job_id());
            let _ = writeln!(stdout, "work_dir: {}", res.layout.work_dir().display());
            let _ = writeln!(stdout, "output_dir: {}", res.layout.output_dir().display());
            let _ = writeln!(stdout, "output_mode: {mode_str}");
            let _ = writeln!(stdout, "tasks: {}", res.requirements.tasks.len());
            let _ = writeln!(stdout, "rubric_criteria: {}", res.requirements.rubric.len());
            let _ = writeln!(
                stdout,
                "open_questions: {}",
                res.requirements.open_gaps.len()
            );
            for gap in &res.requirements.open_gaps {
                let _ = writeln!(stdout, "  {}: {}", gap.id, gap.question);
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_answer_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(job_id) = args.first() else {
        let _ = writeln!(
            stderr,
            "usage: homeworky answer <job-id> --id <Q1> --value <answer>"
        );
        return 2;
    };
    let mut qid = None;
    let mut value = None;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--id" => {
                qid = args.get(idx + 1).cloned();
                idx += 2;
            }
            "--value" => {
                value = args.get(idx + 1).cloned();
                idx += 2;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }
    let (Some(qid), Some(value)) = (qid, value) else {
        let _ = writeln!(
            stderr,
            "usage: homeworky answer <job-id> --id <Q1> --value <answer>"
        );
        return 2;
    };
    match answer_question(data_dir, job_id, &qid, &value) {
        Ok(gap) => {
            let _ = writeln!(stdout, "Recorded answer for {} ({}).", gap.id, gap.field);
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_prune_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut override_days = None;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--apply" => {
                let _ = writeln!(
                    stderr,
                    "error: prune --apply is not enabled in Wave 1 (dry-run only; nothing was deleted)"
                );
                return 2;
            }
            "--days" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --days");
                    return 2;
                };
                if let Ok(days) = val.parse::<u64>() {
                    override_days = Some(days);
                } else {
                    let _ = writeln!(stderr, "error: invalid --days value '{val}'");
                    return 2;
                }
                idx += 2;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }

    match prune_dry_run(data_dir, now_epoch_secs(), override_days) {
        Ok(report) => {
            let _ = writeln!(
                stdout,
                "Prune dry-run (retention_days={}, output/ and profiles/ are never auto-deleted):",
                report.retention_days
            );
            let _ = writeln!(stdout, "  would_prune: {}", report.would_prune.len());
            for entry in &report.would_prune {
                let _ = writeln!(
                    stdout,
                    "    - {} ({} days old >= {} days)",
                    entry.job_id, entry.age_days, entry.retention_days
                );
            }
            let _ = writeln!(stdout, "  skipped_pinned: {}", report.skipped_pinned.len());
            let _ = writeln!(stdout, "  kept_recent: {}", report.kept_recent.len());
            if !report.refused.is_empty() {
                let _ = writeln!(stdout, "  refused: {}", report.refused.len());
                for r in &report.refused {
                    let _ = writeln!(stdout, "    - {}: {}", r.path.display(), r.reason);
                }
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_pin_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    pinned: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(job_id) = args.first() else {
        let verb = if pinned { "pin" } else { "unpin" };
        let _ = writeln!(stderr, "usage: homeworky {verb} <job-id>");
        return 2;
    };
    match set_job_pinned(data_dir, job_id, pinned) {
        Ok(meta) => {
            let state = if meta.pinned { "pinned" } else { "unpinned" };
            let _ = writeln!(stdout, "Job '{}' is now {state}.", meta.job_id);
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_routes_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    match args.first().map(String::as_str) {
        Some("enable") => run_routes_toggle(data_dir, &args[1..], true, stdout, stderr),
        Some("disable") => run_routes_toggle(data_dir, &args[1..], false, stdout, stderr),
        _ => run_routes_probe(data_dir, args, stdout, stderr),
    }
}

fn run_routes_probe<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut as_json = false;
    let mut local_url: Option<String> = None;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--json" => {
                as_json = true;
                idx += 1;
            }
            "--local-url" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --local-url");
                    return 2;
                };
                local_url = Some(val.clone());
                idx += 2;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }

    let config = match Config::load_or_default(data_dir) {
        Ok(c) => c,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let env = SystemProbeEnv;
    let inv = detect_routes(&env, &config, local_url.as_deref(), Duration::from_secs(2));
    if as_json {
        let _ = write!(stdout, "{}", inv.to_json().to_pretty_string());
    } else {
        let _ = write!(stdout, "{}", format_inventory_text(&inv));
    }
    0
}

fn run_routes_toggle<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    enable: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(route_id) = args.first() else {
        let verb = if enable { "enable" } else { "disable" };
        let _ = writeln!(
            stderr,
            "usage: homeworky routes {verb} <route-id> [--accept-policy]"
        );
        return 2;
    };
    if !is_valid_opt_in_route(route_id) {
        let _ = writeln!(stderr, "error: unknown opt-in route '{route_id}'");
        return 2;
    }

    let mut config = match Config::load_or_default(data_dir) {
        Ok(c) => c,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    if enable {
        let accepted = args[1..].iter().any(|a| a == "--accept-policy");
        if let Some(notice) = policy_notice_for(route_id) {
            let _ = writeln!(stdout, "Policy notice for '{route_id}': {notice}");
            if !accepted {
                let _ = writeln!(
                    stderr,
                    "error: pass --accept-policy after reviewing the policy notice to enable '{route_id}'"
                );
                return 2;
            }
        }
        if !config.enabled_routes.iter().any(|r| r == route_id) {
            config.enabled_routes.push(route_id.clone());
            config.enabled_routes.sort();
        }
    } else {
        config.enabled_routes.retain(|r| r != route_id);
    }

    if let Err(err) = config.save(data_dir) {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }
    let state = if enable { "enabled" } else { "disabled" };
    let _ = writeln!(stdout, "Route '{route_id}' is now {state}.");
    0
}

fn run_plan_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut job_id: Option<String> = None;
    let mut local_url: Option<String> = None;
    let mut as_json = false;
    let mut write_file = false;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--job" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --job");
                    return 2;
                };
                job_id = Some(val.clone());
                idx += 2;
            }
            "--local-url" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --local-url");
                    return 2;
                };
                local_url = Some(val.clone());
                idx += 2;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            "--write" => {
                write_file = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }

    let Some(job_id) = job_id else {
        let _ = writeln!(
            stderr,
            "usage: homeworky plan --job <id> [--local-url <url>] [--json] [--write]"
        );
        return 2;
    };
    let layout = match data_dir.job(&job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let reqs = match Requirements::read_from_file(&layout.requirements_path()) {
        Ok(r) => r,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let config = match Config::load_or_default(data_dir) {
        Ok(c) => c,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let ledger = match read_ledger(&layout.ledger_path()) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let env = SystemProbeEnv;
    let inv = detect_routes(&env, &config, local_url.as_deref(), Duration::from_secs(2));
    let input = PlanInput::from_job(&reqs, &inv, config, ledger, now_epoch_secs());
    let plan = compute_plan(&input);

    if write_file && let Err(err) = plan.write_to_file(&layout.plan_path()) {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }

    if as_json {
        let _ = write!(stdout, "{}", plan.to_json().to_pretty_string());
    } else {
        let _ = write!(stdout, "{}", plan.format_text());
    }
    0
}

struct ParsedResearchArgs {
    job_id: String,
    readings: Vec<ProvidedReading>,
    transcripts: Vec<AuthorizedTranscript>,
    local_url: Option<String>,
    model: Option<String>,
}

fn parse_research_args(args: &[String]) -> Result<ParsedResearchArgs, (u8, String)> {
    let mut job_id: Option<String> = None;
    let mut readings = Vec::new();
    let mut transcripts = Vec::new();
    let mut local_url: Option<String> = None;
    let mut model: Option<String> = None;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--job" => {
                job_id = args.get(idx + 1).cloned();
                idx += 2;
            }
            "--reading" => {
                if let Some(p) = args.get(idx + 1) {
                    let path = PathBuf::from(p);
                    let title = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Reading")
                        .to_owned();
                    readings.push(ProvidedReading { title, path });
                }
                idx += 2;
            }
            "--transcript" => {
                let Some(p) = args.get(idx + 1) else {
                    return Err((2, "missing path for --transcript".into()));
                };
                let url = args
                    .get(idx + 2)
                    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                    .cloned()
                    .unwrap_or_else(|| "user-supplied".to_owned());
                let step = if url == "user-supplied" { 2 } else { 3 };
                let text = std::fs::read_to_string(p)
                    .map_err(|err| (1, format!("failed to read transcript '{p}': {err}")))?;
                transcripts.push(AuthorizedTranscript {
                    title: p.clone(),
                    lesson_url: url,
                    text,
                });
                idx += step;
            }
            "--scrape-url" => {
                let url = args.get(idx + 1).map_or("", String::as_str);
                let msg = refuse_video_scrape(url)
                    .err()
                    .map_or_else(|| "scraping refused".into(), |e| e.to_string());
                return Err((2, msg));
            }
            "--local-url" => {
                local_url = args.get(idx + 1).cloned();
                idx += 2;
            }
            "--model" => {
                model = args.get(idx + 1).cloned();
                idx += 2;
            }
            other => return Err((2, format!("unknown flag '{other}'"))),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        (
            2,
            "usage: homeworky research --job <id> [--reading <path>...] [--transcript <path> [lesson-url]] [--local-url <url>] [--model <model>]"
                .into(),
        )
    })?;

    Ok(ParsedResearchArgs {
        job_id,
        readings,
        transcripts,
        local_url,
        model,
    })
}

fn run_research_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_research_args(args) {
        Ok(p) => p,
        Err((code, msg)) => {
            let _ = writeln!(stderr, "error: {msg}");
            return code;
        }
    };
    let layout = match data_dir.job(&parsed.job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let reqs = match Requirements::read_from_file(&layout.requirements_path()) {
        Ok(r) => r,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let bind = match crate::profile::ProfileBind::read_from_job(&layout) {
        Ok(b) => b,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let adapter_opt = if let Some(m) = parsed.model {
        let ep = parsed
            .local_url
            .unwrap_or_else(|| DEFAULT_LOCAL_ENDPOINT.to_owned());
        match LocalOpenAiAdapter::from_url(&ep, Duration::from_secs(60)) {
            Ok(a) => Some((a, m)),
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                return 1;
            }
        }
    } else {
        None
    };

    let mut routes: Vec<(&dyn RouteAdapter, String)> = Vec::new();
    if let Some((ref a, ref m)) = adapter_opt {
        routes.push((a, m.clone()));
    }

    match run_research_stage(
        &layout,
        &reqs,
        &bind,
        &ResearchRequest {
            readings: parsed.readings,
            transcripts: parsed.transcripts,
            nemalo_queries: Vec::new(),
            nemalo_enabled: false,
            nemalo: None,
            routes,
        },
    ) {
        Ok(summary) => {
            let _ = writeln!(
                stdout,
                "Stage 2 research complete for '{}': {} sources, {} research files, {} transcripts",
                layout.job_id(),
                summary.sources.len(),
                summary.research_files.len(),
                summary.transcript_files.len()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn print_usage<W: Write>(out: &mut W) {
    let _ = writeln!(
        out,
        "usage: homeworky [--data-dir <dir>] <stages | profile | routes | plan | intake | research | answer | prune | pin | unpin | --version | --help>"
    );
}

fn print_help<W: Write>(out: &mut W) {
    let _ = writeln!(out, "homeworky {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out);
    let _ = writeln!(out, "Commands:");
    let _ = writeln!(
        out,
        "  stages                 List the nine pipeline stages"
    );
    let _ = writeln!(
        out,
        "  profile                Manage local profiles (list, show, set, advance)"
    );
    let _ = writeln!(
        out,
        "  routes                 Read-only probe of local loopback, env keys, and official CLIs"
    );
    let _ = writeln!(
        out,
        "  plan                   Dry-run quota planner (calls nothing; writes plan.json with --write)"
    );
    let _ = writeln!(
        out,
        "  intake                 Create a job folder, bind a profile, and write framing-brief.md and requirements.json"
    );
    let _ = writeln!(
        out,
        "  answer                 Answer an open question in questions.json"
    );
    let _ = writeln!(
        out,
        "  prune                  Dry-run retention check on work/ (never touches output/ or profiles/)"
    );
    let _ = writeln!(
        out,
        "  pin / unpin            Pin or unpin a job work folder"
    );
    let _ = writeln!(out, "  --version              Print binary version");
}
