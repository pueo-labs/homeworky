//! Command-line interface for the `homeworky` binary.
//!
//! Exposes a testable [`run`] entrypoint taking explicit argument slices and I/O streams
//! so CLI commands can be verified deterministically without spawning child processes.

use std::fs;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use std::time::Duration;

use crate::Stage;
use crate::adaptive::{StageDigestManifest, read_adaptive_decisions};
use crate::checks::{
    convert_si_quantity, count_significant_figures, eval_exact_arithmetic,
    verify_equation_solution, verify_quantity_dimensional, verify_quantity_with_units_and_sig_figs,
};
use crate::code_verify::{CodeLanguage, extract_fenced_code_blocks, scan_code_safety};
use crate::coherence::{audit_document_coherence, read_coherence_summary};
use crate::courses::{CourseContext, CourseMaterialRole, CourseStore, attach_course_to_job};
use crate::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use crate::eval::{
    default_eval_fixtures, full_20_eval_fixtures, full_30_eval_fixtures, k_to_phd_eval_fixtures,
};
use crate::fun::FunTone;
use crate::intake::{IntakeRequest, IntakeSource, UnreadSourceKind, answer_question, run_intake};
use crate::json::JsonValue;
use crate::passages::{
    CitationSupportSummary, read_citation_support_summary, verify_draft_citation_support,
};
use crate::paths::{DataDir, MAX_TEXT_FILE_BYTES, read_bounded_text_file, validate_id};
use crate::planner::{
    CallOutcome, PlanInput, PlanOverrides, compute_plan_with_overrides, read_ledger,
    read_workspace_ledger,
};
use crate::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use crate::quiz::{generate_quiz_bank, render_quiz_sheet, run_interactive_quiz, save_quiz_session};
use crate::read_aloud::{
    PiperVoiceConfig, ReadSlice, SpeechSegment, build_read_aloud_script, detect_local_piper,
    detect_local_tts, speak_local, synthesize_piper_wav,
};
use crate::retention::{
    Config, JobMeta, now_epoch_secs, prune_apply, prune_dry_run, resolve_data_dir,
    resolve_local_url, set_job_pinned,
};
use crate::routes::{
    LocalOpenAiAdapter, RouteAdapter, SystemProbeEnv, detect_routes, find_in_path,
    format_inventory_text, is_valid_opt_in_route, policy_notice_for, resolve_route_adapter,
};
use crate::schema::{QuestionsFile, Requirements};
use crate::sources::{
    AuthorizedTranscript, NemaloCli, ProvidedReading, ResearchRequest, SavedWebSource,
    SourceTemporalMeta, WebSourceRole, ingest_saved_web_source_with_meta, read_source_records,
    read_web_lookup_status, refuse_video_scrape, run_research_stage,
};
use crate::student_workflow::{build_concept_notes_from_sources, build_student_workflow_plan};

/// Executes the `homeworky` CLI with the given arguments and I/O streams.
///
/// Returns an exit status code (`0` on success, `2` on usage error, `1` on runtime error).
pub fn run<R: BufRead, W: Write, E: Write>(
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let (data_dir_override, rest) = match extract_global_data_dir(args) {
        Ok(parsed) => parsed,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };

    // Dispatch stateless info commands before loading config.json so --help, --version,
    // and stages always succeed even if config.json is malformed.
    match rest.first().map(String::as_str) {
        Some("check") if rest[1..].iter().any(|arg| arg == "--inventory") => {
            return crate::inventory::run(&rest[1..], stdout, stderr);
        }
        Some("stages") => {
            for (index, stage) in Stage::ALL.iter().enumerate() {
                let _ = writeln!(stdout, "{}. {stage}", index + 1);
            }
            return 0;
        }
        Some("--version" | "version") => {
            let _ = writeln!(stdout, "homeworky {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Some("--help" | "-h" | "help") => {
            print_help(stdout);
            return 0;
        }
        // Drawing a spec needs no profile, job or data directory.
        Some("figure") if !rest[1..].iter().any(|a| a == "--help" || a == "-h") => {
            return crate::figures::cli::run_figure_cmd(&rest[1..], stdin, stdout, stderr);
        }
        None => {
            print_usage(stderr);
            return 2;
        }
        Some(_) => {}
    }

    if let Some(cmd) = rest.first().map(String::as_str)
        && rest.get(1).is_some_and(|a| a == "--help" || a == "-h")
        && let Some(usage) = subcommand_help(cmd)
    {
        let _ = writeln!(stdout, "{usage}");
        return 0;
    }

    let data_dir = match resolve_data_dir(data_dir_override) {
        Ok(d) => d,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    match rest.first().map(String::as_str) {
        Some("profile") => run_profile(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("course") => run_course_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("routes") => run_routes_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("plan") => run_plan_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("status") => run_status_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("check") => run_check_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("workflow") => run_workflow_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("review") => run_review_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("steer") => run_steer_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("research") => run_research_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("intake") => run_intake_cmd(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("run") => run_pipeline_cmd(&data_dir, &rest[1..], false, stdout, stderr),
        Some("resume") => run_pipeline_cmd(&data_dir, &rest[1..], true, stdout, stderr),
        Some("retune") => run_retune_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("quiz") => run_quiz_cmd(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("tutor") => run_tutor_cmd(&data_dir, &rest[1..], stdin, stdout, stderr),
        Some("studio") => crate::studio::cli::run_studio_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("read") => run_read_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("listen") => crate::listen::run_listen_cmd(&data_dir, &rest[1..], stdout, stderr),
        Some("eval") => run_eval_cmd(&data_dir, &rest[1..], stdout, stderr),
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

pub(crate) fn sanitize_terminal_text(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\n' || c == '\t' || (c >= ' ' && c != '\x7f'))
        .collect()
}

fn require_existing_job(
    data_dir: &DataDir,
    job_id: &str,
) -> Result<crate::paths::JobLayout, String> {
    let layout = data_dir.job(job_id).map_err(|e| e.to_string())?;
    if !layout.work_dir().exists() || !layout.requirements_path().is_file() {
        return Err(format!("job '{job_id}' not found (see homeworky status)"));
    }
    Ok(layout)
}

fn format_file_read_error(flag: &str, path: &Path, err: &std::io::Error) -> String {
    let reason = match err.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        _ => err.to_string(),
    };
    format!("cannot read {flag} '{}': {reason}", path.display())
}

fn extract_global_data_dir(args: &[String]) -> Result<(Option<PathBuf>, Vec<String>), String> {
    let mut data_dir = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut idx = 0;
    while idx < args.len() {
        if args[idx] == "--data-dir" {
            let Some(val) = args.get(idx + 1) else {
                return Err("missing value for --data-dir".into());
            };
            data_dir = Some(PathBuf::from(val));
            idx += 2;
            continue;
        } else if let Some(val) = args[idx].strip_prefix("--data-dir=") {
            if val.trim().is_empty() {
                return Err("empty value for --data-dir".into());
            }
            data_dir = Some(PathBuf::from(val));
            idx += 1;
            continue;
        }
        rest.push(args[idx].clone());
        idx += 1;
    }
    Ok((data_dir, rest))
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
                    if !p.language.trim().is_empty() {
                        let _ = writeln!(stdout, "language: {}", p.language);
                    }
                    if let Some(loc) = &p.location {
                        let _ = writeln!(stdout, "location: {loc}");
                    }
                    if !p.locale.trim().is_empty() {
                        let _ = writeln!(stdout, "locale: {}", p.locale);
                    }
                    if !p.culture.trim().is_empty() {
                        let _ = writeln!(stdout, "culture: {}", p.culture);
                    }
                    if let Some(course) = &p.course {
                        let _ = writeln!(stdout, "course: {course}");
                    }
                    if let Some(style_guide) = &p.style_guide {
                        let _ = writeln!(stdout, "style_guide: {style_guide}");
                    }
                    if let Some(prefs) = &p.writing_preferences {
                        let _ = writeln!(stdout, "writing_preferences: {prefs}");
                    }
                    if let Some(about) = &p.about_me {
                        let _ = writeln!(stdout, "about_me: {about}");
                    }
                    if !p.personal_notes.is_empty() {
                        let _ = writeln!(stdout, "personal_notes: {}", p.personal_notes.len());
                        for note in &p.personal_notes {
                            let _ = writeln!(stdout, "  - {note}");
                        }
                    }
                    if !p.learning_patterns.is_empty() {
                        let _ =
                            writeln!(stdout, "learning_patterns: {}", p.learning_patterns.len());
                        for pat in &p.learning_patterns {
                            let _ = writeln!(stdout, "  - {pat}");
                        }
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
        Some("tell" | "note") => run_profile_tell(&store, &args[1..], stdout, stderr),
        Some("advance") => run_profile_advance(&store, &args[1..], stdin, stdout, stderr),
        _ => {
            let _ = writeln!(
                stderr,
                "usage: homeworky profile list | show <id> | set <id> ... | tell <id> <about-you-message> | advance <id> [--yes]"
            );
            2
        }
    }
}

fn check_no_control_chars(flag: &str, val: &str) -> Result<(), String> {
    if val.chars().any(char::is_control) {
        return Err(format!("{flag} must not contain control characters"));
    }
    Ok(())
}

fn apply_profile_set_flag(
    flag: &str,
    val: &str,
    profile: &mut Profile,
    name_set: &mut bool,
) -> Result<(), String> {
    match flag {
        "--name" | "--language" | "--location" | "--locale" | "--culture" | "--course"
        | "--style-guide" => {
            check_no_control_chars(flag, val)?;
            match flag {
                "--name" => {
                    val.clone_into(&mut profile.name);
                    *name_set = true;
                }
                "--language" => {
                    profile.language = crate::profile::normalize_language_input(val);
                }
                "--location" => {
                    let clean = val.trim();
                    profile.location = (!clean.is_empty()).then(|| clean.to_owned());
                }
                "--locale" => val.clone_into(&mut profile.locale),
                "--culture" => val.clone_into(&mut profile.culture),
                "--style-guide" => {
                    profile.style_guide = (!val.trim().is_empty()).then(|| val.to_owned());
                }
                _ => {
                    profile.course = (!val.trim().is_empty()).then(|| val.to_owned());
                }
            }
        }
        "--about" | "--writing-prefs" | "--note" => {
            let clean = crate::profile::sanitize_profile_note(val);
            let opt = (!clean.is_empty()).then_some(clean);
            if flag == "--about" {
                profile.about_me = opt;
            } else if flag == "--writing-prefs" {
                profile.writing_preferences = opt;
            } else if let Some(note) = opt
                && !profile
                    .personal_notes
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&note))
            {
                profile.personal_notes.push(note);
            }
        }
        "--level" => {
            profile.level = EducationLevel::parse(val).map_err(|e| e.to_string())?;
        }
        other => return Err(format!("unknown flag '{other}'")),
    }
    Ok(())
}

fn run_profile_tell<W: Write, E: Write>(
    store: &ProfileStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(stderr, "usage: homeworky profile tell <id> <message>");
        return 2;
    };
    let message = args[1..].join(" ");
    if message.trim().is_empty() {
        let _ = writeln!(stderr, "usage: homeworky profile tell <id> <message>");
        return 2;
    }
    match store.add_personal_note(id, &message) {
        Ok(p) => {
            let _ = writeln!(
                stdout,
                "Saved personal note on profile '{}' ({} note(s) total).",
                p.id,
                p.personal_notes.len()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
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
            "usage: homeworky profile set <id> --name <name> [--level <free-text>] [--language <lang>] [--location <place>] [--locale <loc>] [--culture <culture>] [--course <course>] [--style-guide <guide>] [--writing-prefs <prefs>] [--about <bio>] [--note <note>]"
        );
        return 2;
    };

    let existing = store.load(id).ok();
    let mut name_set = existing.is_some();
    let mut profile = existing.unwrap_or_else(|| Profile {
        id: id.clone(),
        ..Profile::default()
    });
    profile.id.clone_from(id);

    let mut idx = 1;
    while idx < args.len() {
        let flag = args[idx].as_str();
        let Some(val) = args.get(idx + 1) else {
            let _ = writeln!(stderr, "error: missing value for {flag}");
            return 2;
        };
        if let Err(msg) = apply_profile_set_flag(flag, val, &mut profile, &mut name_set) {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
        idx += 2;
    }

    // Infer only after every flag is applied, so `--location` before `--language`
    // still uses the named language. An explicit locale or culture, or a locale
    // already stored on the profile, is left unchanged.
    if profile.locale.trim().is_empty()
        && profile.culture.trim().is_empty()
        && let Some(loc) = profile.location.as_deref()
    {
        let (inferred_locale, inferred_culture) =
            crate::profile::infer_locale_and_culture_from_location(loc, &profile.language);
        if !inferred_locale.is_empty() {
            profile.locale = inferred_locale;
        }
        if !inferred_culture.is_empty() {
            profile.culture = inferred_culture;
        }
    }

    if !name_set {
        let _ = writeln!(stderr, "error: --name is required when creating a profile");
        return 2;
    }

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
    course_id: Option<String>,
    explicit_date: Option<String>,
    level_override: Option<EducationLevel>,
    vision_model: Option<String>,
    local_url: Option<String>,
    read_stdin: bool,
    sources: Vec<IntakeSource>,
}

fn parse_intake_args(args: &[String]) -> Result<ParsedIntakeArgs, String> {
    let mut job_id: Option<String> = None;
    let mut profile_id: Option<String> = None;
    let mut course_id: Option<String> = None;
    let mut explicit_date: Option<String> = None;
    let mut level_override: Option<EducationLevel> = None;
    let mut vision_model: Option<String> = None;
    let mut local_url: Option<String> = None;
    let mut read_stdin = false;
    let mut sources = Vec::new();

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--stdin" => {
                read_stdin = true;
                idx += 1;
            }
            flag @ ("--job" | "--profile" | "--course" | "--file" | "--example" | "--reading"
            | "--attach" | "--link" | "--date" | "--level" | "--vision-model"
            | "--local-url") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--job" => job_id = Some(val.clone()),
                    "--profile" => profile_id = Some(val.clone()),
                    "--course" => course_id = Some(val.clone()),
                    "--file" => sources.push(IntakeSource::TextFile(PathBuf::from(val))),
                    "--example" => sources.push(IntakeSource::PriorExampleFile(PathBuf::from(val))),
                    "--reading" => sources.push(IntakeSource::ReadingFile(PathBuf::from(val))),
                    "--attach" => {
                        let p = PathBuf::from(val);
                        // Security: check symlink_metadata and size ceiling BEFORE reading so
                        // symlinks or oversized files can never bypass intake bounds.
                        let is_safe_text_reading = crate::intake::is_plain_text_reading_path(&p)
                            && std::fs::symlink_metadata(&p).is_ok_and(|m| {
                                !m.file_type().is_symlink()
                                    && m.is_file()
                                    && m.len() <= crate::paths::MAX_TEXT_FILE_BYTES
                            })
                            && std::fs::read_to_string(&p).is_ok();
                        if is_safe_text_reading {
                            sources.push(IntakeSource::ReadingFile(p));
                        } else {
                            let kind = UnreadSourceKind::from_path(&p);
                            sources.push(IntakeSource::UnreadFile { path: p, kind });
                        }
                    }
                    "--link" => sources.push(IntakeSource::UnfetchedLink(val.clone())),
                    "--date" => explicit_date = Some(val.clone()),
                    "--level" => {
                        let lvl = EducationLevel::parse(val).map_err(|e| e.to_string())?;
                        level_override = Some(lvl);
                    }
                    "--vision-model" => vision_model = Some(val.clone()),
                    "--local-url" => local_url = Some(val.clone()),
                    _ => {}
                }
                idx += 2;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky intake --job <id> --profile <id> [--course <course-id>] (--file <path> | --stdin) [--reading <path>...] [--example <path>] [--attach <path>] [--link <url>] [--date <date>] [--vision-model <model>] [--local-url <url>]".to_owned()
    })?;
    let profile_id = profile_id.ok_or_else(|| "--profile <id> is required".to_owned())?;

    Ok(ParsedIntakeArgs {
        job_id,
        profile_id,
        course_id,
        explicit_date,
        level_override,
        vision_model,
        local_url,
        read_stdin,
        sources,
    })
}

fn attach_optional_intake_course<W: Write, E: Write>(
    data_dir: &DataDir,
    course_id: Option<&str>,
    layout: &crate::paths::JobLayout,
    stdout: &mut W,
    stderr: &mut E,
) -> bool {
    let Some(cid) = course_id else {
        return true;
    };
    match attach_course_to_job(data_dir, cid, layout) {
        Ok(att) => {
            let _ = writeln!(
                stdout,
                "class_context: {} ({}, {} citable docs, {} prior assignments)",
                att.course_title,
                att.course_id,
                att.citable_sources_added,
                att.history_entries_referenced
            );
            true
        }
        Err(err) => {
            let _ = writeln!(stderr, "error attaching class '{cid}': {err}");
            false
        }
    }
}

fn read_bounded_stdin<R: BufRead>(stdin: &mut R) -> Result<String, String> {
    let mut raw_bytes = Vec::new();
    let cap = MAX_TEXT_FILE_BYTES.saturating_add(1);
    stdin
        .take(cap)
        .read_to_end(&mut raw_bytes)
        .map_err(|err| format!("error reading stdin: {err}"))?;
    if raw_bytes.len() as u64 > MAX_TEXT_FILE_BYTES {
        return Err(format!(
            "stdin input exceeds maximum size of {MAX_TEXT_FILE_BYTES} bytes"
        ));
    }
    String::from_utf8(raw_bytes).map_err(|err| format!("error reading stdin as UTF-8: {err}"))
}

fn append_local_vision_transcriptions(
    data_dir: &DataDir,
    vision_model: &str,
    local_url: Option<&str>,
    sources: &mut Vec<IntakeSource>,
) -> Result<(), String> {
    let config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    let resolved_url = resolve_local_url(local_url, &config);
    let adapter =
        crate::vision::LocalOpenAiVisionAdapter::from_url(&resolved_url, Duration::from_secs(60))
            .map_err(|e| e.to_string())?;
    if !crate::routes::is_safe_model_id(vision_model) {
        return Err(format!("invalid vision model identifier '{vision_model}'"));
    }

    let mut transcriptions = Vec::new();
    for source in sources.iter() {
        let IntakeSource::UnreadFile { path, kind } = source else {
            continue;
        };
        if !matches!(kind, UnreadSourceKind::Photo | UnreadSourceKind::Screenshot) {
            continue;
        }
        let ext = crate::vision::transcribe_image_file(&adapter, vision_model, path)
            .map_err(|e| e.to_string())?;
        if !ext.extracted_text.trim().is_empty() {
            transcriptions.push(IntakeSource::PastedText {
                label: format!("{} (local vision via {})", ext.label, ext.model),
                content: ext.extracted_text,
            });
        }
    }
    sources.extend(transcriptions);
    Ok(())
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
        match read_bounded_stdin(stdin) {
            Ok(buf) => parsed.sources.push(IntakeSource::PastedText {
                label: "stdin".into(),
                content: buf,
            }),
            Err(msg) => {
                let _ = writeln!(stderr, "error: {msg}");
                return 1;
            }
        }
    }

    let store = ProfileStore::new(data_dir);
    let profile = match store.load(&parsed.profile_id) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    if let Some(cid) = parsed.course_id.as_deref()
        && let Err(err) = CourseStore::new(data_dir).load(cid)
    {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }

    if let Some(vmodel) = parsed.vision_model.as_deref()
        && let Err(err) = append_local_vision_transcriptions(
            data_dir,
            vmodel,
            parsed.local_url.as_deref(),
            &mut parsed.sources,
        )
    {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }

    let req = IntakeRequest {
        job_id: parsed.job_id,
        sources: parsed.sources,
        explicit_date: parsed.explicit_date,
        level_override: parsed.level_override,
        today: CivilDate::today_utc(),
    };

    match run_intake(data_dir, &profile, &req) {
        Ok(res) => {
            print_intake_summary(data_dir, parsed.course_id.as_deref(), &res, stdout, stderr)
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn print_intake_summary<W: Write, E: Write>(
    data_dir: &DataDir,
    course_id: Option<&str>,
    res: &crate::intake::IntakeResult,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mode_str = res
        .requirements
        .output_mode
        .map_or("missing", crate::schema::OutputMode::as_str);
    let level_res = res.profile_bind.level_resolution();
    let disclosure = res
        .profile_bind
        .route_context_disclosure(res.requirements.format_rules.citation_style.as_deref());
    let _ = writeln!(stdout, "Intake complete for job '{}'", res.layout.job_id());
    if !attach_optional_intake_course(data_dir, course_id, &res.layout, stdout, stderr) {
        return 1;
    }
    let _ = writeln!(stdout, "work_dir: {}", res.layout.work_dir().display());
    let _ = writeln!(stdout, "output_dir: {}", res.layout.output_dir().display());
    let _ = writeln!(stdout, "output_mode: {mode_str}");
    let _ = writeln!(
        stdout,
        "effective_level: {} [{}]",
        level_res.effective.as_canonical(),
        level_res.source.as_str()
    );
    if let Some(conflict) = &level_res.conflict {
        let _ = writeln!(stdout, "level_conflict: {conflict}");
    }
    let _ = writeln!(stdout, "route_context: {}", disclosure.summary_text());
    let _ = writeln!(stdout, "tasks: {}", res.requirements.tasks.len());
    let _ = writeln!(stdout, "rubric_criteria: {}", res.requirements.rubric.len());
    let _ = writeln!(
        stdout,
        "open_questions: {}",
        res.requirements.open_gaps.len()
    );
    for gap in &res.requirements.open_gaps {
        let _ = writeln!(
            stdout,
            "  {}: {}",
            gap.id,
            sanitize_terminal_text(&gap.question)
        );
    }
    0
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
    let mut apply = false;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--apply" => {
                apply = true;
                idx += 1;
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

    if apply {
        return match prune_apply(data_dir, now_epoch_secs(), override_days) {
            Ok(applied) => {
                let _ = writeln!(
                    stdout,
                    "Prune apply (retention_days={}, output/ and profiles/ are never auto-deleted):",
                    applied.scan.retention_days
                );
                let _ = writeln!(stdout, "  deleted: {}", applied.deleted.len());
                for entry in &applied.deleted {
                    let _ = writeln!(
                        stdout,
                        "    - {} ({} days old >= {} days)",
                        entry.job_id, entry.age_days, entry.retention_days
                    );
                }
                let _ = writeln!(
                    stdout,
                    "  skipped_pinned: {}",
                    applied.scan.skipped_pinned.len()
                );
                let _ = writeln!(stdout, "  kept_recent: {}", applied.scan.kept_recent.len());
                if !applied.failed.is_empty() {
                    let _ = writeln!(stdout, "  failed: {}", applied.failed.len());
                }
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                1
            }
        };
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

struct ParsedPlanArgs {
    job_id: String,
    local_url: Option<String>,
    writer_model: Option<String>,
    judge_model: Option<String>,
    versions: Option<u64>,
    max_loops: Option<u64>,
    as_json: bool,
    write_file: bool,
}

fn parse_plan_args(args: &[String]) -> Result<ParsedPlanArgs, String> {
    let mut job_id: Option<String> = None;
    let mut local_url: Option<String> = None;
    let mut writer_model: Option<String> = None;
    let mut judge_model: Option<String> = None;
    let mut versions: Option<u64> = None;
    let mut max_loops: Option<u64> = None;
    let mut as_json = false;
    let mut write_file = false;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            flag @ ("--job" | "--local-url" | "--model" | "--judge-model" | "--versions"
            | "--max-loops") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--job" => job_id = Some(val.clone()),
                    "--local-url" => local_url = Some(val.clone()),
                    "--model" => writer_model = Some(val.clone()),
                    "--judge-model" => judge_model = Some(val.clone()),
                    "--versions" => match val.parse::<u64>() {
                        Ok(v) if v >= 1 => versions = Some(v),
                        _ => return Err(format!("invalid --versions '{val}'")),
                    },
                    "--max-loops" => {
                        if let Ok(l) = val.parse::<u64>() {
                            max_loops = Some(l);
                        } else {
                            return Err(format!("invalid --max-loops '{val}'"));
                        }
                    }
                    _ => {}
                }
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
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky plan --job <id> [--local-url <url>] [--model <model>] [--judge-model <model>] [--versions <n>] [--max-loops <n>] [--json] [--write]".to_owned()
    })?;
    Ok(ParsedPlanArgs {
        job_id,
        local_url,
        writer_model,
        judge_model,
        versions,
        max_loops,
        as_json,
        write_file,
    })
}

fn run_plan_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_plan_args(args) {
        Ok(p) => p,
        Err(msg) => {
            if msg.starts_with("usage:") {
                let _ = writeln!(stderr, "{msg}");
            } else {
                let _ = writeln!(stderr, "error: {msg}");
            }
            return 2;
        }
    };
    let layout = match require_existing_job(data_dir, &parsed.job_id) {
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
    let ledger = read_workspace_ledger(data_dir);

    let env = SystemProbeEnv;
    let inv = detect_routes(
        &env,
        &config,
        parsed.local_url.as_deref(),
        Duration::from_secs(2),
    );
    let input = PlanInput::from_job(&reqs, &inv, config, ledger, now_epoch_secs());
    let overrides = PlanOverrides {
        writer_model: parsed.writer_model,
        judge_model: parsed.judge_model,
        versions: parsed.versions,
        max_loops: parsed.max_loops,
        served_context_window: None,
    };
    let plan = compute_plan_with_overrides(&input, &overrides);
    let write_file = parsed.write_file;
    let as_json = parsed.as_json;

    let mut plan = plan;
    if let Some(primary_model) = plan.stage_budgets.iter().find_map(|sb| sb.model.as_deref())
        && let Some(tp) = crate::planner::observe_local_throughput(data_dir, primary_model)
    {
        plan.estimated_wall_secs = Some(
            plan.total_reserved_calls
                .saturating_mul(tp.avg_secs_per_call),
        );
        plan.throughput_note = Some(format!(
            "observed {:.1} tok/s across {} call(s) on {}",
            tp.tokens_per_sec, tp.calls_observed, tp.model
        ));
    }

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
    saved_web: Vec<SavedWebSource>,
    web_meta: SourceTemporalMeta,
    local_url: Option<String>,
    route_id: String,
    model: Option<String>,
    nemalo_root: Option<PathBuf>,
    nemalo_queries: Vec<String>,
    preview_only: bool,
}

fn parse_saved_web_arg(
    args: &[String],
    idx: usize,
) -> Result<(SavedWebSource, usize), (u8, String)> {
    let Some(p) = args.get(idx + 1) else {
        return Err((2, "missing path for --saved-web".into()));
    };
    let path = PathBuf::from(p);
    let url = args
        .get(idx + 2)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .cloned()
        .unwrap_or_else(|| "saved-web-local".to_owned());
    let step = if url == "saved-web-local" { 2 } else { 3 };
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Saved Web Page")
        .to_owned();
    Ok((
        SavedWebSource {
            title,
            original_url: url,
            path,
        },
        step,
    ))
}

fn parse_research_args(args: &[String]) -> Result<ParsedResearchArgs, (u8, String)> {
    let mut job_id: Option<String> = None;
    let mut readings = Vec::new();
    let mut transcripts = Vec::new();
    let mut saved_web = Vec::new();
    let mut web_meta = SourceTemporalMeta::default();
    let mut local_url: Option<String> = None;
    let mut route_id = "local-openai".to_owned();
    let mut model: Option<String> = None;
    let mut nemalo_root: Option<PathBuf> = None;
    let mut nemalo_queries = Vec::new();
    let mut preview_only = false;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--preview" => {
                preview_only = true;
                idx += 1;
            }
            "--transcript" => {
                let (tr, step) = parse_transcript_arg(args, idx)?;
                transcripts.push(tr);
                idx += step;
            }
            "--saved-web" => {
                let (sw, step) = parse_saved_web_arg(args, idx)?;
                saved_web.push(sw);
                idx += step;
            }
            "--scrape-url" => {
                let url = args.get(idx + 1).map_or("", String::as_str);
                let msg = refuse_video_scrape(url)
                    .err()
                    .map_or_else(|| "scraping refused".into(), |e| e.to_string());
                return Err((2, msg));
            }
            flag @ ("--job" | "--reading" | "--local-url" | "--route" | "--model"
            | "--nemalo-root" | "--nemalo-query" | "--event-date" | "--published-date"
            | "--updated-date" | "--source-role") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err((2, format!("missing value for {flag}")));
                };
                match flag {
                    "--job" => job_id = Some(val.clone()),
                    "--reading" => {
                        let path = PathBuf::from(val);
                        let title = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Reading")
                            .to_owned();
                        readings.push(ProvidedReading { title, path });
                    }
                    "--local-url" => local_url = Some(val.clone()),
                    "--route" => route_id.clone_from(val),
                    "--model" => model = Some(val.clone()),
                    "--nemalo-root" => nemalo_root = Some(PathBuf::from(val)),
                    "--event-date" => web_meta.event_date = Some(val.clone()),
                    "--published-date" => web_meta.published_date = Some(val.clone()),
                    "--updated-date" => web_meta.updated_date = Some(val.clone()),
                    "--source-role" => {
                        let Some(parsed_role) = WebSourceRole::parse(val) else {
                            return Err((2, format!("unknown --source-role '{val}'")));
                        };
                        web_meta.source_role = Some(parsed_role);
                    }
                    _ => nemalo_queries.push(val.clone()),
                }
                idx += 2;
            }
            other => return Err((2, format!("unknown flag '{other}'"))),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        (
            2,
            "usage: homeworky research --job <id> [--reading <path>...] [--saved-web <path> [url]] [--event-date YYYY-MM-DD] [--published-date YYYY-MM-DD] [--updated-date YYYY-MM-DD] [--source-role <role>] [--transcript <path> [lesson-url]] [--nemalo-root <dir> --nemalo-query <q>] [--route <id>] [--local-url <url>] [--model <model>]"
                .into(),
        )
    })?;

    Ok(ParsedResearchArgs {
        job_id,
        readings,
        transcripts,
        saved_web,
        web_meta,
        local_url,
        route_id,
        model,
        nemalo_root,
        nemalo_queries,
        preview_only,
    })
}

fn parse_transcript_arg(
    args: &[String],
    idx: usize,
) -> Result<(AuthorizedTranscript, usize), (u8, String)> {
    let Some(p) = args.get(idx + 1) else {
        return Err((2, "missing path for --transcript".into()));
    };
    let url = args
        .get(idx + 2)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .cloned()
        .unwrap_or_else(|| "user-supplied".to_owned());
    let step = if url == "user-supplied" { 2 } else { 3 };
    let text = read_bounded_text_file(Path::new(p), MAX_TEXT_FILE_BYTES).map_err(|err| {
        (
            1,
            format_file_read_error("--transcript", Path::new(p), &err),
        )
    })?;
    Ok((
        AuthorizedTranscript {
            title: p.clone(),
            lesson_url: url,
            text,
        },
        step,
    ))
}

fn ingest_cli_saved_web(
    layout: &crate::paths::JobLayout,
    saved_web: &[SavedWebSource],
    web_meta: &SourceTemporalMeta,
) -> Result<usize, String> {
    if saved_web.is_empty() {
        return Ok(0);
    }
    let mut existing = read_source_records(&layout.sources_path()).unwrap_or_default();
    for sw in saved_web {
        if let Err(err) = read_bounded_text_file(&sw.path, MAX_TEXT_FILE_BYTES) {
            return Err(format_file_read_error("--saved-web", &sw.path, &err));
        }
        ingest_saved_web_source_with_meta(layout, sw, web_meta, &mut existing)
            .map_err(|e| e.to_string())?;
    }
    Ok(saved_web.len())
}

type ResolvedRouteAdapter = (Box<dyn RouteAdapter>, String);

fn resolve_research_route(
    parsed: &ParsedResearchArgs,
    config: &Config,
) -> Result<Option<ResolvedRouteAdapter>, String> {
    let Some(ref m) = parsed.model else {
        return Ok(None);
    };
    let adapter = resolve_route_adapter(
        &parsed.route_id,
        config,
        parsed.local_url.as_deref(),
        Duration::from_secs(60),
    )?;
    Ok(Some((adapter, m.clone())))
}

fn validate_cli_readings(readings: &[ProvidedReading]) -> Result<(), String> {
    for reading in readings {
        if let Err(err) = read_bounded_text_file(&reading.path, MAX_TEXT_FILE_BYTES) {
            return Err(format_file_read_error("--reading", &reading.path, &err));
        }
    }
    Ok(())
}

fn print_research_preview<W: Write>(
    data_dir: &DataDir,
    job_id: &str,
    parsed: &ParsedResearchArgs,
    stdout: &mut W,
) {
    let _ = writeln!(
        stdout,
        "Research shortlist preview for job '{job_id}' (zero files written, zero model calls):"
    );
    let mut est_tokens = 0_u64;
    for r in &parsed.readings {
        let bytes = std::fs::metadata(&r.path).map_or(0, |m| m.len());
        let toks = bytes / 4;
        est_tokens = est_tokens.saturating_add(toks);
        let _ = writeln!(
            stdout,
            "  - [reading] {} ({bytes} bytes, ~{toks} tok)",
            r.title
        );
    }
    for sw in &parsed.saved_web {
        let bytes = std::fs::metadata(&sw.path).map_or(0, |m| m.len());
        let toks = bytes / 4;
        est_tokens = est_tokens.saturating_add(toks);
        let _ = writeln!(
            stdout,
            "  - [saved-web] {} ({}, {bytes} bytes, ~{toks} tok)",
            sw.title, sw.original_url
        );
    }
    for tr in &parsed.transcripts {
        let toks = (tr.text.len() as u64) / 4;
        est_tokens = est_tokens.saturating_add(toks);
        let _ = writeln!(
            stdout,
            "  - [transcript] {} ({}, ~{toks} tok)",
            tr.title, tr.lesson_url
        );
    }
    for q in &parsed.nemalo_queries {
        let _ = writeln!(stdout, "  - [nemalo-query] \"{q}\" (bounded <= 4096 bytes)");
    }
    let _ = writeln!(
        stdout,
        "Preview totals: {} reading(s), {} saved-web, {} transcript(s), {} nemalo query(s); ~{est_tokens} estimated input tokens.",
        parsed.readings.len(),
        parsed.saved_web.len(),
        parsed.transcripts.len(),
        parsed.nemalo_queries.len()
    );
    if let Some(ref m) = parsed.model
        && let Some(tp) = crate::planner::observe_local_throughput(data_dir, m)
    {
        let _ = writeln!(
            stdout,
            "Observed local model speed: {:.1} tok/s (~{}s/call on {})",
            tp.tokens_per_sec, tp.avg_secs_per_call, tp.model
        );
    }
}

fn resolve_nemalo_cli(root: Option<PathBuf>) -> Result<Option<NemaloCli>, &'static str> {
    match root {
        Some(dir) => find_in_path("nemalo")
            .map(|bin| Some(NemaloCli::new(bin, dir)))
            .ok_or("'nemalo' binary not found on PATH"),
        None => Ok(None),
    }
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
    let layout = match require_existing_job(data_dir, &parsed.job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    if let Err(err) = validate_cli_readings(&parsed.readings) {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }
    if parsed.preview_only {
        print_research_preview(data_dir, layout.job_id(), &parsed, stdout);
        return 0;
    }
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

    let config = match Config::load_or_default(data_dir) {
        Ok(c) => c,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let adapter_opt = match resolve_research_route(&parsed, &config) {
        Ok(a) => a,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let nemalo_cli = match resolve_nemalo_cli(parsed.nemalo_root) {
        Ok(n) => n,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let routes: Vec<(&dyn RouteAdapter, String)> = adapter_opt
        .as_ref()
        .map(|(a, m)| (a.as_ref(), m.clone()))
        .into_iter()
        .collect();
    let nemalo_ref = nemalo_cli
        .as_ref()
        .map(|n| n as &dyn crate::sources::NemaloBackend);

    let saved_web_count = match ingest_cli_saved_web(&layout, &parsed.saved_web, &parsed.web_meta) {
        Ok(n) => n,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let req = ResearchRequest {
        readings: parsed.readings,
        transcripts: parsed.transcripts,
        nemalo_queries: parsed.nemalo_queries,
        nemalo_enabled: nemalo_ref.is_some(),
        nemalo: nemalo_ref,
        routes,
    };
    match run_research_stage(&layout, &reqs, &bind, &req) {
        Ok(summary) => {
            let _ = writeln!(
                stdout,
                "Stage 2 research complete for '{}': {} sources ({} saved web), {} research files, {} transcripts",
                layout.job_id(),
                summary.sources.len(),
                saved_web_count,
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

struct ParsedPipelineArgs {
    job_id: String,
    local_url: Option<String>,
    route_id: String,
    judge_route_id: Option<String>,
    model: String,
    judge_model: Option<String>,
    versions: usize,
    version_models: Vec<String>,
    max_loops: u64,
    retonr_bin: Option<PathBuf>,
    export_docx: bool,
    tone: FunTone,
    mode: ExecutionMode,
    force_full_pipeline: bool,
    num_ctx: Option<u64>,
    think: Option<bool>,
    max_turns: Option<usize>,
    review: bool,
}

#[allow(clippy::too_many_lines)]
fn parse_pipeline_args(args: &[String]) -> Result<ParsedPipelineArgs, String> {
    let mut job_id: Option<String> = None;
    let mut local_url: Option<String> = None;
    let mut route_id = "local-openai".to_owned();
    let mut judge_route_id: Option<String> = None;
    let mut model: Option<String> = None;
    let mut judge_model: Option<String> = None;
    let mut versions = 1usize;
    let mut version_models: Vec<String> = Vec::new();
    let mut max_loops = 1u64;
    let mut retonr_bin: Option<PathBuf> = None;
    let mut export_docx = false;
    let mut tone = FunTone::Chill;
    let mut mode = ExecutionMode::Auto;
    let mut force_full_pipeline = false;
    let mut review = false;
    let mut num_ctx: Option<u64> = None;
    let mut think: Option<bool> = None;
    let mut max_turns: Option<usize> = None;

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--docx" => {
                export_docx = true;
                idx += 1;
            }
            "--full-pipeline" => {
                force_full_pipeline = true;
                idx += 1;
            }
            "--review" => {
                review = true;
                idx += 1;
            }
            flag @ ("--job" | "--local-url" | "--route" | "--judge-route" | "--model"
            | "--judge-model" | "--versions" | "--version-models" | "--max-loops"
            | "--retonr" | "--tone" | "--mode" | "--num-ctx" | "--think"
            | "--max-turns") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--job" => job_id = Some(val.clone()),
                    "--local-url" => local_url = Some(val.clone()),
                    "--route" => route_id.clone_from(val),
                    "--judge-route" => judge_route_id = Some(val.clone()),
                    "--model" => model = Some(val.clone()),
                    "--judge-model" => judge_model = Some(val.clone()),
                    "--versions" => {
                        versions = val
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --versions '{val}'"))?;
                        if versions == 0 {
                            return Err("--versions must be at least 1".into());
                        }
                    }
                    "--version-models" => {
                        version_models = val
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        if version_models.is_empty() {
                            return Err("--version-models requires at least one model name".into());
                        }
                    }
                    "--max-loops" => {
                        max_loops = val
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --max-loops '{val}'"))?;
                    }
                    "--retonr" => retonr_bin = Some(PathBuf::from(val)),
                    "--tone" => tone = FunTone::parse(val)?,
                    "--mode" => mode = ExecutionMode::parse(val)?,
                    "--num-ctx" => {
                        let parsed = val
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --num-ctx '{val}'"))?;
                        if parsed < 512 {
                            return Err("--num-ctx must be at least 512".into());
                        }
                        num_ctx = Some(parsed);
                    }
                    "--think" => {
                        think = match val.trim().to_ascii_lowercase().as_str() {
                            "auto" => None,
                            "on" | "true" | "1" => Some(true),
                            "off" | "false" | "0" | "none" => Some(false),
                            other => {
                                return Err(format!(
                                    "invalid --think '{other}' (expected auto, on, or off)"
                                ));
                            }
                        };
                    }
                    "--max-turns" => {
                        let parsed = val
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --max-turns '{val}'"))?;
                        if parsed == 0 {
                            return Err("--max-turns must be at least 1".into());
                        }
                        max_turns = Some(parsed);
                    }
                    _ => {}
                }
                idx += 2;
            }
            other if !other.starts_with('-') && job_id.is_none() => {
                job_id = Some(other.to_owned());
                idx += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky run <job-id> --model <model> [--route <id>] [--judge-route <id>] [--local-url <url>] [--judge-model <model>] [--mode auto|fast|agent|classic] [--review] [--full-pipeline] [--versions <n>] [--version-models <m1,m2>] [--max-loops <n>] [--max-turns <n>] [--num-ctx <n>] [--think auto|on|off] [--retonr <path>] [--docx] [--tone <plain|chill|hype|unhinged>]".to_owned()
    })?;
    let model = model.ok_or_else(|| "--model <model> is required".to_owned())?;
    let effective_versions = versions.max(version_models.len().max(1));

    Ok(ParsedPipelineArgs {
        job_id,
        local_url,
        route_id,
        judge_route_id,
        model,
        judge_model,
        versions: effective_versions,
        version_models,
        max_loops,
        retonr_bin,
        export_docx,
        tone,
        mode,
        force_full_pipeline,
        num_ctx,
        think,
        max_turns,
        review,
    })
}

fn resolve_cli_route_adapter(
    route_id: &str,
    config: &Config,
    local_url: Option<&str>,
    num_ctx: Option<u64>,
    think: Option<bool>,
) -> Result<Box<dyn RouteAdapter>, String> {
    if route_id == "local-openai" && (num_ctx.is_some() || think.is_some()) {
        let resolved = resolve_local_url(local_url, config);
        let adapter = LocalOpenAiAdapter::from_url(&resolved, Duration::from_secs(300))
            .map_err(|e| e.to_string())?
            .with_options(crate::routes::LocalAdapterOptions { num_ctx, think });
        return Ok(Box::new(adapter));
    }
    resolve_route_adapter(route_id, config, local_url, Duration::from_secs(300))
}

#[allow(clippy::too_many_lines)]
fn run_pipeline_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    resume: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_pipeline_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };
    let layout = match require_existing_job(data_dir, &parsed.job_id) {
        Ok(l) => l,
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
    let writer_adapter = match resolve_cli_route_adapter(
        &parsed.route_id,
        &config,
        parsed.local_url.as_deref(),
        parsed.num_ctx,
        parsed.think,
    ) {
        Ok(a) => a,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let judge_adapter = match parsed.judge_route_id.as_deref() {
        Some(jroute) => match resolve_cli_route_adapter(
            jroute,
            &config,
            parsed.local_url.as_deref(),
            parsed.num_ctx,
            parsed.think,
        ) {
            Ok(a) => Some(a),
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                return 1;
            }
        },
        None => None,
    };
    let judge_ref: &dyn RouteAdapter = judge_adapter
        .as_deref()
        .unwrap_or_else(|| writer_adapter.as_ref());
    let judge_model = parsed.judge_model.unwrap_or_else(|| parsed.model.clone());
    let opts = PipelineRunOptions {
        writer: (writer_adapter.as_ref(), parsed.model),
        judge: (judge_ref, judge_model),
        versions: parsed.versions,
        max_loops: parsed.max_loops,
        voice: VoiceOptions {
            retonr_binary: parsed.retonr_bin,
            export_docx: parsed.export_docx,
            fun_tone: parsed.tone,
        },
        resume,
    };
    let policy_cfg = PipelinePolicyConfig {
        mode: parsed.mode,
        force_full_pipeline: parsed.force_full_pipeline,
        stage_policy: None,
        version_models: parsed.version_models,
        max_turns: parsed.max_turns,
        review: parsed.review,
    };

    match run_pipeline_with_policy_and_progress(data_dir, &layout, &opts, &policy_cfg, |progress| {
        let _ = writeln!(
            stderr,
            "[{}/9 {}] {}",
            progress.stage_number,
            progress.stage_name,
            sanitize_terminal_text(&progress.detail)
        );
        let _ = stderr.flush();
    }) {
        Ok(res) => {
            let _ = writeln!(stdout, "Job '{}' delivered.", layout.job_id());
            let _ = writeln!(
                stdout,
                "  deliverable: {}",
                res.delivery.deliverable_path.display()
            );
            let _ = writeln!(
                stdout,
                "  study_guide: {}",
                res.delivery.study_guide_path.display()
            );
            let _ = writeln!(stdout, "  handoff: {}", res.delivery.handoff_path.display());
            let _ = writeln!(stdout, "  receipt: {}", res.delivery.receipt_path.display());
            if let Some(docx) = &res.delivery.docx_path {
                let _ = writeln!(stdout, "  docx: {}", docx.display());
            } else if parsed.export_docx {
                let _ = writeln!(
                    stderr,
                    "note: no Word file was written, because --docx needs pandoc to be installed and to succeed. Export .docx in the desktop app works without it."
                );
            }
            if !res.resumed_skipped_stages.is_empty() {
                let _ = writeln!(
                    stdout,
                    "  resumed_skipped: {}",
                    res.resumed_skipped_stages.join(", ")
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

struct ParsedRetuneArgs {
    job_id: String,
    feedback: String,
    source_changed: Vec<String>,
    local_url: Option<String>,
    route_id: String,
    model: Option<String>,
    tone: FunTone,
    mode: crate::deliver::ExecutionMode,
    max_turns: Option<usize>,
    num_ctx: Option<u64>,
    think: Option<bool>,
}

fn parse_retune_args(args: &[String]) -> Result<ParsedRetuneArgs, String> {
    let mut job_id: Option<String> = None;
    let mut feedback: Option<String> = None;
    let mut source_changed: Vec<String> = Vec::new();
    let mut local_url: Option<String> = None;
    let mut route_id = "local-openai".to_owned();
    let mut model: Option<String> = None;
    let mut tone = FunTone::Chill;
    let mut mode = crate::deliver::ExecutionMode::Auto;
    let mut max_turns: Option<usize> = None;
    let mut num_ctx: Option<u64> = None;
    let mut think: Option<bool> = None;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            flag @ ("--feedback" | "--source-changed" | "--local-url" | "--route" | "--model"
            | "--tone" | "--mode" | "--max-turns" | "--num-ctx" | "--think") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--feedback" => feedback = Some(val.clone()),
                    "--source-changed" => {
                        for part in val.split(',') {
                            let clean = part.trim().trim_matches(['[', ']']);
                            if !clean.is_empty() {
                                source_changed.push(clean.to_owned());
                            }
                        }
                    }
                    "--local-url" => local_url = Some(val.clone()),
                    "--route" => route_id.clone_from(val),
                    "--model" => model = Some(val.clone()),
                    "--tone" => tone = FunTone::parse(val)?,
                    "--mode" => mode = crate::deliver::ExecutionMode::parse(val)?,
                    "--max-turns" => {
                        let parsed = val
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --max-turns '{val}'"))?;
                        max_turns =
                            Some(parsed.clamp(1, crate::harness::MAX_HARNESS_TURNS_CEILING));
                    }
                    "--num-ctx" => {
                        let parsed = val
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --num-ctx '{val}'"))?;
                        num_ctx = Some(parsed.clamp(1_024, 1_048_576));
                    }
                    "--think" => {
                        think = match val.trim().to_ascii_lowercase().as_str() {
                            "auto" => None,
                            "on" | "true" | "1" => Some(true),
                            "off" | "false" | "0" => Some(false),
                            other => {
                                return Err(format!(
                                    "invalid --think '{other}' (expected auto, on, or off)"
                                ));
                            }
                        };
                    }
                    _ => {}
                }
                idx += 2;
            }
            other if !other.starts_with('-') && job_id.is_none() => {
                job_id = Some(other.to_owned());
                idx += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    let (Some(job_id), Some(feedback)) = (job_id, feedback) else {
        return Err(
            "usage: homeworky retune <job-id> --feedback <text> [--route <id>] [--model <model>] [--mode auto|fast|agent|classic] [--max-turns <n>] [--num-ctx <tokens>] [--think auto|on|off] [--local-url <url>] [--tone <tone>]"
                .into(),
        );
    };
    Ok(ParsedRetuneArgs {
        job_id,
        feedback,
        source_changed,
        local_url,
        route_id,
        model,
        tone,
        mode,
        max_turns,
        num_ctx,
        think,
    })
}

fn augment_retune_feedback_for_changed_sources<E: Write>(
    layout: &crate::paths::JobLayout,
    base_feedback: &str,
    source_changed: &[String],
    stderr: &mut E,
) -> String {
    if source_changed.is_empty() {
        return base_feedback.to_owned();
    }
    let draft_md =
        std::fs::read_to_string(layout.draft_dir().join("full-draft.md")).unwrap_or_default();
    let changed_refs: Vec<&str> = source_changed.iter().map(String::as_str).collect();
    let impacted = crate::passages::trace_source_impact_paragraphs(&draft_md, &changed_refs);
    if impacted.is_empty() {
        return base_feedback.to_owned();
    }
    let pid_list: Vec<&str> = impacted.iter().map(|(id, _)| id.as_str()).collect();
    let _ = writeln!(
        stderr,
        "Retraction-impact: changed source(s) [{}] affect paragraph(s): {}",
        changed_refs.join(", "),
        pid_list.join(", ")
    );
    format!(
        "Source(s) [{}] changed; focus surgical edits strictly on impacted paragraph(s) [{}]. {base_feedback}",
        changed_refs.join(", "),
        pid_list.join(", ")
    )
}

fn run_retune_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_retune_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };
    let layout = match require_existing_job(data_dir, &parsed.job_id) {
        Ok(l) => l,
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
    let local_opts = crate::routes::LocalAdapterOptions {
        num_ctx: parsed.num_ctx,
        think: parsed.think,
    };
    let adapter_opt: Option<(Box<dyn crate::routes::RouteAdapter>, &str)> =
        if let Some(ref m) = parsed.model {
            if parsed.route_id == "local-openai"
                && (local_opts.num_ctx.is_some() || local_opts.think.is_some())
            {
                let url = resolve_local_url(parsed.local_url.as_deref(), &config);
                match LocalOpenAiAdapter::from_url(&url, Duration::from_secs(300)) {
                    Ok(a) => Some((Box::new(a.with_options(local_opts)), m.as_str())),
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return 1;
                    }
                }
            } else {
                match resolve_route_adapter(
                    &parsed.route_id,
                    &config,
                    parsed.local_url.as_deref(),
                    Duration::from_secs(300),
                ) {
                    Ok(a) => Some((a, m.as_str())),
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return 1;
                    }
                }
            }
        } else {
            None
        };
    let writer = adapter_opt.as_ref().map(|(a, m)| (a.as_ref(), *m));
    let voice = VoiceOptions {
        retonr_binary: None,
        export_docx: false,
        fun_tone: parsed.tone,
    };

    let effective_feedback = augment_retune_feedback_for_changed_sources(
        &layout,
        &parsed.feedback,
        &parsed.source_changed,
        stderr,
    );

    match crate::deliver::run_retune_with_mode(
        &layout,
        &effective_feedback,
        writer,
        writer,
        &voice,
        parsed.mode,
        parsed.max_turns,
    ) {
        Ok(res) => {
            // Multi-year growth: remember concise preference signals locally on the bound profile.
            if let Ok(bind) = crate::profile::ProfileBind::read_from_job(&layout) {
                let pstore = ProfileStore::new(data_dir);
                let _ = pstore.record_learning_pattern(
                    &bind.profile_id,
                    &format!("Preference from retune: {}", parsed.feedback.trim()),
                );
            }
            let _ = writeln!(
                stdout,
                "Retuned '{}' (scope: {}, rerun: {}, archived: {}).",
                layout.job_id(),
                res.scope.as_str(),
                res.rerun_stages.join(", "),
                res.archive_dir.display()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

struct ParsedQuizArgs {
    job_id: String,
    interactive: bool,
    save_session: bool,
    limit: Option<usize>,
    tone: FunTone,
}

fn parse_quiz_args(args: &[String]) -> Result<ParsedQuizArgs, String> {
    let mut job_id: Option<String> = None;
    let mut interactive = false;
    let mut save_session = false;
    let mut limit: Option<usize> = None;
    let mut tone = FunTone::Chill;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--interactive" | "-i" => {
                interactive = true;
                idx += 1;
            }
            "--sheet" => {
                interactive = false;
                idx += 1;
            }
            "--save" => {
                save_session = true;
                idx += 1;
            }
            "--tone" => {
                let val = args.get(idx + 1).ok_or("missing value for --tone")?;
                tone = FunTone::parse(val)?;
                idx += 2;
            }
            "--limit" => {
                let val = args.get(idx + 1).ok_or("missing value for --limit")?;
                limit = Some(
                    val.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{val}'"))?,
                );
                idx += 2;
            }
            other if !other.starts_with('-') && job_id.is_none() => {
                job_id = Some(other.to_owned());
                idx += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }

    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky quiz <job-id> [--sheet | --interactive] [--tone <plain|chill|hype|unhinged>] [--limit <n>] [--save]".to_owned()
    })?;
    Ok(ParsedQuizArgs {
        job_id,
        interactive,
        save_session,
        limit,
        tone,
    })
}

fn run_quiz_cmd<R: BufRead, W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_quiz_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };
    let layout = match require_existing_job(data_dir, &parsed.job_id) {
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
    let bind = match ProfileBind::read_from_job(&layout) {
        Ok(b) => b,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let draft = std::fs::read_to_string(layout.output_dir().join("deliverable.md"))
        .or_else(|_| std::fs::read_to_string(layout.output_dir().join("filled-draft.md")))
        .or_else(|_| std::fs::read_to_string(layout.draft_dir().join("full-draft.md")))
        .unwrap_or_default();

    let bank = generate_quiz_bank(&parsed.job_id, &reqs, &bind, &sources, &draft, parsed.tone);
    if parsed.interactive {
        match run_interactive_quiz(&bank, bind.effective_level(), parsed.limit, stdin, stdout) {
            Ok(summary) => {
                if parsed.save_session {
                    match save_quiz_session(&layout, &summary) {
                        Ok(saved) => {
                            let _ = writeln!(stdout, "Saved quiz session to {}", saved.display());
                        }
                        Err(err) => {
                            let _ = writeln!(stderr, "error: failed to save quiz session: {err}");
                            return 1;
                        }
                    }
                }
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                1
            }
        }
    } else {
        let sheet = render_quiz_sheet(&bank, bind.effective_level());
        let _ = write!(stdout, "{}", sanitize_terminal_text(&sheet));
        0
    }
}

fn run_tutor_cmd<R: BufRead, W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    crate::tutor::run_tutor_cli(data_dir, args, stdin, stdout, stderr, FunTone::Plain)
}

fn run_read_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_read_cli_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "{msg}");
            return 2;
        }
    };
    let layout = match data_dir.job(&parsed.job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let guide = match std::fs::read_to_string(layout.study_guide_path()) {
        Ok(g) => g,
        Err(err) => {
            if !layout.work_dir().exists() && !layout.output_dir().exists() {
                let _ = writeln!(
                    stderr,
                    "error: job '{}' not found (see homeworky status)",
                    parsed.job_id
                );
            } else {
                let _ = writeln!(
                    stderr,
                    "error: {}",
                    format_file_read_error("study-guide.md", &layout.study_guide_path(), &err)
                );
            }
            return 1;
        }
    };

    let segments = build_read_aloud_script(&guide, parsed.slice);
    if parsed.script_only {
        for seg in &segments {
            let _ = writeln!(
                stdout,
                "[pause={}ms] {}",
                seg.pause_after_ms,
                sanitize_terminal_text(&seg.text)
            );
        }
        return 0;
    }
    if let Some(model_path) = parsed.piper_model {
        return run_piper_read_aloud(
            &layout,
            &segments,
            model_path,
            parsed.piper_bin,
            parsed.out_wav,
            stdout,
            stderr,
        );
    }

    let backend = detect_local_tts();
    let _ = writeln!(
        stdout,
        "Speaking {} segments via local TTS backend '{}'...",
        segments.len(),
        backend.as_str()
    );
    match speak_local(&segments, backend) {
        Ok(()) => 0,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

struct ReadCliArgs {
    job_id: String,
    slice: ReadSlice,
    script_only: bool,
    piper_model: Option<PathBuf>,
    piper_bin: Option<PathBuf>,
    out_wav: Option<PathBuf>,
}

fn parse_read_cli_args(args: &[String]) -> Result<ReadCliArgs, String> {
    let mut job_id: Option<String> = None;
    let mut slice = ReadSlice::TwoMinutes;
    let mut script_only = false;
    let mut piper_model: Option<PathBuf> = None;
    let mut piper_bin: Option<PathBuf> = None;
    let mut out_wav: Option<PathBuf> = None;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--2m" | "--2min" => {
                slice = ReadSlice::TwoMinutes;
                idx += 1;
            }
            "--15m" | "--15min" => {
                slice = ReadSlice::FifteenMinutes;
                idx += 1;
            }
            "--full" => {
                slice = ReadSlice::FullGuide;
                idx += 1;
            }
            "--script" => {
                script_only = true;
                idx += 1;
            }
            flag @ ("--piper-model" | "--piper-bin" | "--out") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("error: missing value for {flag}"));
                };
                match flag {
                    "--piper-model" => piper_model = Some(PathBuf::from(val)),
                    "--piper-bin" => piper_bin = Some(PathBuf::from(val)),
                    "--out" => out_wav = Some(PathBuf::from(val)),
                    _ => {}
                }
                idx += 2;
            }
            other if !other.starts_with('-') && job_id.is_none() => {
                job_id = Some(other.to_owned());
                idx += 1;
            }
            other => return Err(format!("error: unknown flag '{other}'")),
        }
    }
    let job_id = job_id.ok_or_else(|| {
        "usage: homeworky read <job-id> [--2m | --15m | --full] [--script | --piper-model <voice.onnx> [--out <speech.wav>] [--piper-bin <path>]]".to_owned()
    })?;
    Ok(ReadCliArgs {
        job_id,
        slice,
        script_only,
        piper_model,
        piper_bin,
        out_wav,
    })
}

fn run_piper_read_aloud<W: Write, E: Write>(
    layout: &crate::paths::JobLayout,
    segments: &[SpeechSegment],
    model_path: PathBuf,
    piper_bin: Option<PathBuf>,
    out_wav: Option<PathBuf>,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(binary) = piper_bin.or_else(detect_local_piper) else {
        let _ = writeln!(
            stderr,
            "error: no local piper binary found on PATH (pass --piper-bin <path> or install piper)"
        );
        return 1;
    };
    let dest = out_wav.unwrap_or_else(|| layout.output_dir().join("study-guide.wav"));
    let cfg = PiperVoiceConfig { binary, model_path };
    match synthesize_piper_wav(segments, &cfg, &dest) {
        Ok(written) => {
            let _ = writeln!(
                stdout,
                "Synthesized {} segments to '{}' via local Piper neural TTS.",
                segments.len(),
                written.display()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn parse_eval_suite(suite: &str) -> Result<Vec<crate::eval::EvalFixture>, String> {
    match suite {
        "quick" | "default" => Ok(default_eval_fixtures()),
        "k-to-phd" => Ok(k_to_phd_eval_fixtures()),
        "full-20" => Ok(full_20_eval_fixtures()),
        "full-30" | "full" => Ok(full_30_eval_fixtures()),
        other => Err(format!(
            "unknown --suite '{other}' (expected 'quick', 'k-to-phd', 'full-20', or 'full-30')"
        )),
    }
}

fn print_eval_fixture_list<W: Write>(
    suite: &str,
    fixtures: &[crate::eval::EvalFixture],
    as_json: bool,
    stdout: &mut W,
) {
    if as_json {
        let items = fixtures
            .iter()
            .map(|f| {
                JsonValue::Object(vec![
                    ("id".into(), JsonValue::string(f.id)),
                    ("label".into(), JsonValue::string(f.label)),
                    ("level".into(), JsonValue::string(f.level.as_canonical())),
                    ("language".into(), JsonValue::string(f.language)),
                    ("locale".into(), JsonValue::string(f.locale)),
                ])
            })
            .collect();
        let doc = JsonValue::Object(vec![
            ("suite".into(), JsonValue::string(suite)),
            ("count".into(), JsonValue::u64(fixtures.len() as u64)),
            ("fixtures".into(), JsonValue::Array(items)),
        ]);
        let _ = writeln!(stdout, "{}", doc.to_pretty_string());
    } else {
        let _ = writeln!(
            stdout,
            "Eval suite '{suite}' ({} fixture(s)):",
            fixtures.len()
        );
        for f in fixtures {
            let _ = writeln!(
                stdout,
                "- {} [{} | {}]: {}",
                f.id,
                f.level.as_canonical(),
                f.locale,
                f.label
            );
        }
    }
}

struct EvalCliArgs {
    local_url: Option<String>,
    writer_model: Option<String>,
    judge_model: Option<String>,
    suite: String,
    filter: Option<String>,
    ablate: Option<String>,
    mode: crate::deliver::ExecutionMode,
    max_turns: Option<usize>,
    num_ctx: Option<u64>,
    think: Option<bool>,
    write_policy: bool,
    list_only: bool,
    as_json: bool,
    report_out: Option<PathBuf>,
}

fn parse_eval_cli_args(args: &[String]) -> Result<EvalCliArgs, String> {
    let mut parsed = EvalCliArgs {
        local_url: None,
        writer_model: None,
        judge_model: None,
        suite: "quick".to_owned(),
        filter: None,
        ablate: None,
        mode: crate::deliver::ExecutionMode::Auto,
        max_turns: None,
        num_ctx: None,
        think: None,
        write_policy: false,
        list_only: false,
        as_json: false,
        report_out: None,
    };
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--json" => {
                parsed.as_json = true;
                idx += 1;
            }
            "--list" => {
                parsed.list_only = true;
                idx += 1;
            }
            "--write-policy" => {
                parsed.write_policy = true;
                idx += 1;
            }
            flag @ ("--local-url" | "--writer-model" | "--judge-model" | "--out" | "--suite"
            | "--filter" | "--ablate" | "--mode" | "--max-turns" | "--num-ctx"
            | "--think") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--local-url" => parsed.local_url = Some(val.clone()),
                    "--writer-model" => parsed.writer_model = Some(val.clone()),
                    "--judge-model" => parsed.judge_model = Some(val.clone()),
                    "--out" => parsed.report_out = Some(PathBuf::from(val)),
                    "--filter" => parsed.filter = Some(val.clone()),
                    "--ablate" => parsed.ablate = Some(val.clone()),
                    "--mode" => parsed.mode = crate::deliver::ExecutionMode::parse(val)?,
                    "--max-turns" => {
                        let t = val
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --max-turns '{val}'"))?;
                        parsed.max_turns =
                            Some(t.clamp(1, crate::harness::MAX_HARNESS_TURNS_CEILING));
                    }
                    "--num-ctx" => {
                        let n = val
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --num-ctx '{val}'"))?;
                        parsed.num_ctx = Some(n.clamp(1_024, 1_048_576));
                    }
                    "--think" => {
                        parsed.think = match val.trim().to_ascii_lowercase().as_str() {
                            "auto" => None,
                            "on" | "true" | "1" => Some(true),
                            "off" | "false" | "0" => Some(false),
                            other => {
                                return Err(format!(
                                    "invalid --think '{other}' (expected auto, on, or off)"
                                ));
                            }
                        };
                    }
                    _ => parsed.suite.clone_from(val),
                }
                idx += 2;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    Ok(parsed)
}

#[allow(clippy::too_many_lines)]
fn run_eval_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    if let Some(code) = crate::eval::cli::run_measure_cmd(data_dir, args, stdout, stderr) {
        return code;
    }
    let opts = match parse_eval_cli_args(args) {
        Ok(o) => o,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 2;
        }
    };

    let mut fixtures = match parse_eval_suite(&opts.suite) {
        Ok(f) => f,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 2;
        }
    };
    if let Some(ref needle) = opts.filter {
        let q = needle.to_ascii_lowercase();
        fixtures.retain(|f| {
            f.id.to_ascii_lowercase().contains(&q)
                || f.label.to_ascii_lowercase().contains(&q)
                || f.language.to_ascii_lowercase().contains(&q)
                || f.locale.to_ascii_lowercase().contains(&q)
        });
    }
    if opts.list_only {
        print_eval_fixture_list(&opts.suite, &fixtures, opts.as_json, stdout);
        return 0;
    }

    let Some(writer_model) = opts.writer_model else {
        let _ = writeln!(
            stderr,
            "usage: homeworky eval --writer-model <model> --judge-model <other-family-model> [--mode auto|fast|agent|classic] [--max-turns <n>] [--num-ctx <tokens>] [--think auto|on|off] [--suite quick|k-to-phd|full-20|full-30] [--filter <text>] [--list] [--local-url <url>] [--json] [--out <report.md>]"
        );
        return 2;
    };
    if fixtures.is_empty() {
        let _ = writeln!(stderr, "error: no fixtures matched filter");
        return 2;
    }
    let judge_model = opts.judge_model.unwrap_or_else(|| writer_model.clone());
    let config = match Config::load_or_default(data_dir) {
        Ok(c) => c,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let resolved_url = resolve_local_url(opts.local_url.as_deref(), &config);
    let adapter = match LocalOpenAiAdapter::from_url(&resolved_url, Duration::from_secs(180)) {
        Ok(a) => a.with_options(crate::routes::LocalAdapterOptions {
            num_ctx: opts.num_ctx,
            think: opts.think,
        }),
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };

    let eval_dir = data_dir.root().join("eval-run");
    if let Some(ref ablate_stage) = opts.ablate {
        return match crate::eval::run_eval_ablation(
            &eval_dir,
            &fixtures,
            (&adapter, &writer_model),
            (&adapter, &judge_model),
            ablate_stage,
        ) {
            Ok(report) => {
                if opts.write_policy
                    && let Err(err) = report.recommended_policy.save_to_data_dir(data_dir)
                {
                    let _ = writeln!(stderr, "error: failed to save stage-policy.json: {err}");
                    return 1;
                }
                let rendered = if opts.as_json {
                    report.to_json().to_pretty_string()
                } else {
                    format!(
                        "Stage ablation ('{}'): full_wins={}, ablated_wins={}, ties={}, p={:.3}, CI95=[{:.2}, {:.2}]\n",
                        report.ablated_stage,
                        report.full_wins,
                        report.ablated_wins,
                        report.ties,
                        report.sign_test_p_value,
                        report.full_win_rate_ci95.0,
                        report.full_win_rate_ci95.1
                    )
                };
                if let Some(path) = opts.report_out
                    && let Err(err) = std::fs::write(&path, &rendered)
                {
                    let _ = writeln!(stderr, "error: failed to write report: {err}");
                    return 1;
                }
                let _ = write!(stdout, "{rendered}");
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                1
            }
        };
    }

    match crate::eval::run_eval_suite_with_mode(
        &eval_dir,
        &fixtures,
        (&adapter, &writer_model),
        (&adapter, &judge_model),
        opts.mode,
        opts.max_turns,
    ) {
        Ok(report) => {
            let rendered = if opts.as_json {
                report.to_json().to_pretty_string()
            } else {
                report.render_markdown()
            };
            if let Some(path) = opts.report_out
                && let Err(err) = std::fs::write(&path, &rendered)
            {
                let _ = writeln!(stderr, "error: failed to write report: {err}");
                return 1;
            }
            let _ = write!(stdout, "{rendered}");
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn subcommand_help(cmd: &str) -> Option<&'static str> {
    match cmd {
        "profile" => Some(
            "usage: homeworky profile list | show <id> | set <id> --name <name> --level <level> [--language <lang>] [--locale <loc>] [--culture <culture>] [--course <course>] | advance <id> [--yes]",
        ),
        "course" => Some(
            "usage: homeworky course list | create <id> --title <title> [--instructor <name>] [--term <term>] [--level <level>] [--style-guide <sg>] [--notes <text>] | show <id> [--json] | add-doc <id> --file <path> [--role syllabus|textbook|notes|formula-sheet|prior-work] [--title <title>] [--replaces <M<n>>] [--valid-from <date>] [--valid-until <date>] | attach <id> --job <job-id> | remember <id> --job <job-id>",
        ),
        "routes" => Some(
            "usage: homeworky routes [--local-url <url>] [--json] | enable <id> [--accept-policy] | disable <id>",
        ),
        "plan" => Some(
            "usage: homeworky plan --job <id> [--local-url <url>] [--model <model>] [--judge-model <model>] [--versions <n>] [--max-loops <n>] [--json] [--write]",
        ),
        "status" => Some("usage: homeworky status [<job-id>] [--json]"),
        "check" => Some(
            "usage: homeworky check (<job-id> [--nemalo-root <dir>] | --math <expr> | --equation <eq> --var <x> --value <expr> [--forbid <expr>] | --value <num> --unit <u1> --expected <expr> [--expected-unit <u2>] [--allow-si-convert] [--sig-figs <n>] | --value <expr> --convert-from <u1> --convert-to <u2> | --inventory <source.md> <draft.md> [--before <old.md>] [--source-table <n>] [--draft-table <n>] [--before-table <n>] [--cell <key>] [--tolerance exact|display-rounding] | --formulas <draft.md> | --csv <path> [--x <col> --y <col>] [--welch-a <col> --welch-b <col>] | --code <path> [--lang python|node|rust] (static only)) [--json]",
        ),
        "workflow" => {
            Some("usage: homeworky workflow <job-id> [--write-notes] [--session] [--json]")
        }
        "steer" => Some("usage: homeworky steer <job-id> <instruction>"),
        "review" => Some(
            "usage: homeworky review <job-id> --model <model> [--route <id>] [--local-url <url>] [--num-ctx <n>] [--think auto|on|off] [--json]",
        ),
        "intake" => Some(
            "usage: homeworky intake --job <id> --profile <id> [--course <id>] (--file <path>... | --stdin | --reading <path>... | --attach <path>... | --link <url>...) [--date <str>] [--level <override>] [--vision-model <model> --local-url <url>]",
        ),
        "research" => Some(
            "usage: homeworky research --job <id> [--preview] [--reading <path>...] [--saved-web <path> [url]] [--event-date YYYY-MM-DD] [--published-date YYYY-MM-DD] [--updated-date YYYY-MM-DD] [--source-role <role>] [--transcript <path> [lesson-url]] [--nemalo-root <dir> --nemalo-query <q>] [--route <id>] [--local-url <url>] [--model <model>]",
        ),
        "run" | "resume" => Some(
            "usage: homeworky run|resume <job-id> --model <model> [--local-url <url>] [--judge-model <model>] [--mode auto|fast|agent|classic] [--review] [--full-pipeline] [--versions <n>] [--version-models <m1,m2>] [--max-loops <n>] [--max-turns <n>] [--num-ctx <n>] [--think auto|on|off] [--retonr <path>] [--docx] [--tone <plain|chill|hype|unhinged>]",
        ),
        "retune" => Some(
            "usage: homeworky retune <job-id> --feedback <text> [--source-changed <S<n>>...] [--model <model>] [--mode auto|fast|agent|classic] [--max-turns <n>] [--num-ctx <tokens>] [--think auto|on|off] [--local-url <url>] [--tone <plain|chill|hype|unhinged>]",
        ),
        "quiz" => Some(
            "usage: homeworky quiz <job-id> [--sheet | --interactive] [--tone <plain|chill|hype|unhinged>] [--limit <n>] [--save]",
        ),
        "tutor" => Some(
            "usage: homeworky tutor <job-id> [--plain | --buddy <pip|byte|nibble|kitsune>] [--course <id>] [--without-note] [--interactive | --hint | --example | --practice | --switch | --answer <text> | --explain <text> | --local-url <url> --model <model>] | homeworky tutor notes <list|show|edit|delete|export|restore> --profile <id>",
        ),
        "studio" => Some(crate::studio::cli::STUDIO_USAGE),
        "figure" => Some(crate::figures::cli::FIGURE_USAGE),
        "read" => Some(
            "usage: homeworky read <job-id> [--2m | --15m | --full] [--script | --piper-model <voice.onnx> [--out <speech.wav>] [--piper-bin <path>]]",
        ),
        "listen" => Some(crate::listen::LISTEN_USAGE),
        "eval" => Some(concat!(
            "usage: homeworky eval --writer-model <model> --judge-model <other-family-model> [--mode auto|fast|agent|classic] [--max-turns <n>] [--num-ctx <tokens>] [--think auto|on|off] [--suite quick|k-to-phd|full-20|full-30] [--filter <text>] [--list] [--local-url <url>] [--json] [--out <report.md>]",
            "\n",
            crate::eval::cli::measure_usage!()
        )),
        "answer" => Some("usage: homeworky answer <job-id> --id <Q1> --value <answer>"),
        "prune" => Some("usage: homeworky prune [--days <n>] [--apply]"),
        "pin" | "unpin" => Some("usage: homeworky pin|unpin <job-id>"),
        _ => None,
    }
}

struct JobStatusView {
    job_id: String,
    title: String,
    effective_level: Option<String>,
    effective_level_source: Option<String>,
    completed_stages: Vec<&'static str>,
    open_questions: usize,
    pinned: bool,
    has_refusal: bool,
    stage_digests_present: bool,
    adaptive_decisions_count: usize,
    citation_support: Option<CitationSupportSummary>,
    claim_check_sheet_count: usize,
    unsupported_claims_count: usize,
    check_first: Option<Vec<String>>,
    /// What the list does not cover.
    check_first_note: Option<String>,
    harness_turns: usize,
    total_elapsed_ms: u64,
    coherence_summary: Option<String>,
    conflict_resolution_summary: Option<String>,
    citation_exports: Option<&'static str>,
    web_lookup_status: Option<String>,
    deliverable_path: Option<String>,
    study_guide_path: Option<String>,
    handoff_path: Option<String>,
    receipt_path: Option<String>,
}

impl JobStatusView {
    fn to_json(&self) -> JsonValue {
        let opt_str = |v: &Option<String>| v.as_deref().map_or(JsonValue::Null, JsonValue::string);
        JsonValue::Object(vec![
            ("job_id".into(), JsonValue::string(&self.job_id)),
            ("title".into(), JsonValue::string(&self.title)),
            ("effective_level".into(), opt_str(&self.effective_level)),
            (
                "effective_level_source".into(),
                opt_str(&self.effective_level_source),
            ),
            (
                "completed_stages".into(),
                JsonValue::Array(
                    self.completed_stages
                        .iter()
                        .map(|s| JsonValue::string(*s))
                        .collect(),
                ),
            ),
            (
                "open_questions".into(),
                JsonValue::u64(self.open_questions as u64),
            ),
            ("pinned".into(), JsonValue::Bool(self.pinned)),
            ("has_refusal".into(), JsonValue::Bool(self.has_refusal)),
            (
                "stage_digests_present".into(),
                JsonValue::Bool(self.stage_digests_present),
            ),
            (
                "adaptive_decisions_count".into(),
                JsonValue::u64(self.adaptive_decisions_count as u64),
            ),
            (
                "citation_support".into(),
                self.citation_support
                    .as_ref()
                    .map_or(JsonValue::Null, CitationSupportSummary::to_json),
            ),
            (
                "check_first".into(),
                self.check_first.as_ref().map_or(JsonValue::Null, |lines| {
                    JsonValue::Array(lines.iter().map(JsonValue::string).collect())
                }),
            ),
            (
                "check_first_note".into(),
                self.check_first_note
                    .as_ref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "claim_check_sheet_count".into(),
                JsonValue::u64(self.claim_check_sheet_count as u64),
            ),
            (
                "unsupported_claims_count".into(),
                JsonValue::u64(self.unsupported_claims_count as u64),
            ),
            (
                "harness_turns".into(),
                JsonValue::u64(self.harness_turns as u64),
            ),
            (
                "total_elapsed_ms".into(),
                JsonValue::u64(self.total_elapsed_ms),
            ),
            ("coherence_summary".into(), opt_str(&self.coherence_summary)),
            (
                "conflict_resolution_summary".into(),
                opt_str(&self.conflict_resolution_summary),
            ),
            (
                "has_citation_exports".into(),
                JsonValue::Bool(self.citation_exports.is_some()),
            ),
            ("web_lookup_status".into(), opt_str(&self.web_lookup_status)),
            ("deliverable_path".into(), opt_str(&self.deliverable_path)),
            ("study_guide_path".into(), opt_str(&self.study_guide_path)),
            ("handoff_path".into(), opt_str(&self.handoff_path)),
            ("receipt_path".into(), opt_str(&self.receipt_path)),
        ])
    }
}

#[allow(clippy::too_many_lines)]
fn inspect_job_status(data_dir: &DataDir, job_id: &str) -> Result<JobStatusView, String> {
    let layout = data_dir.job(job_id).map_err(|e| e.to_string())?;
    if !layout.work_dir().exists() && !layout.output_dir().exists() {
        return Err(format!("job '{job_id}' not found"));
    }
    let reqs = Requirements::read_from_file(&layout.requirements_path()).ok();
    let bind = ProfileBind::read_from_job(&layout).ok();
    let title = reqs
        .as_ref()
        .map_or_else(|| job_id.to_owned(), |r| r.title.clone());
    let (effective_level, effective_level_source) = bind.as_ref().map_or((None, None), |b| {
        let level_res = b.level_resolution();
        (
            Some(level_res.effective.as_canonical()),
            Some(level_res.source.as_str().to_owned()),
        )
    });
    let open_questions = QuestionsFile::read_from_file(&layout.questions_path()).map_or_else(
        |_| {
            reqs.as_ref().map_or(0, |r| {
                r.open_gaps.iter().filter(|q| q.answer.is_none()).count()
            })
        },
        |qf| qf.questions.iter().filter(|q| q.answer.is_none()).count(),
    );
    let pinned = JobMeta::read_from_job(&layout).is_ok_and(|m| m.pinned);
    let has_refusal = read_ledger(&layout.ledger_path())
        .is_ok_and(|entries| entries.iter().any(|e| e.outcome == CallOutcome::Refusal));
    let stage_digests_present = StageDigestManifest::read_from_job(&layout).is_some();
    let adaptive_decisions_count = read_adaptive_decisions(&layout).len();
    let citation_support = read_citation_support_summary(&layout);
    let claim_sheet = crate::passages::read_claim_check_sheet(&layout);
    let trust = crate::trust::TrustReport::read(&layout);
    let claim_check_sheet_count = claim_sheet.len();
    let unsupported_claims_count = claim_sheet
        .iter()
        .filter(|r| {
            matches!(
                r.status,
                crate::passages::ClaimSupportStatus::UnsupportedClaim
                    | crate::passages::ClaimSupportStatus::UnknownSourceId
            )
        })
        .count();
    let harness_turns = crate::harness::read_harness_session(&layout)
        .iter()
        .map(|e| e.turn)
        .max()
        .unwrap_or(0);
    let total_elapsed_ms = crate::planner::read_stage_timing_summaries(&layout.ledger_path())
        .into_iter()
        .map(|s| s.total_elapsed_ms)
        .fold(0u64, u64::saturating_add);
    let coherence_summary = read_coherence_summary(&layout);
    let conflict_resolution_summary = crate::synthesis::read_conflict_resolution_summary(&layout);
    let citation_exports = citation_export_label(&layout);
    let web_lookup_status = read_web_lookup_status(&layout).map(|w| w.summary_line());
    let deliverable_path = [
        layout.output_dir().join("deliverable.md"),
        layout.output_dir().join("filled-draft.md"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .map(|p| p.to_string_lossy().into_owned());
    let study_guide_path = layout
        .study_guide_path()
        .is_file()
        .then(|| layout.study_guide_path().to_string_lossy().into_owned());
    let handoff_path = layout
        .handoff_path()
        .is_file()
        .then(|| layout.handoff_path().to_string_lossy().into_owned());
    let receipt_path = layout
        .receipt_path()
        .is_file()
        .then(|| layout.receipt_path().to_string_lossy().into_owned());

    let mut completed_stages = Vec::new();
    if layout.requirements_path().is_file() {
        completed_stages.push("intake");
    }
    if layout.sources_path().is_file() {
        completed_stages.push("research");
    }
    if layout.outline_path().is_file() {
        completed_stages.push("outline");
    }
    if layout.draft_dir().join("full-draft.md").is_file() {
        completed_stages.push("build");
    }
    if layout.notes_dir().join("readthrough.md").is_file() {
        completed_stages.push("refine");
    }
    if layout.qa_report_path().is_file() {
        completed_stages.push("qa");
    }
    if deliverable_path.is_some() {
        completed_stages.push("voice");
    }

    Ok(JobStatusView {
        job_id: job_id.to_owned(),
        title,
        effective_level,
        effective_level_source,
        completed_stages,
        open_questions,
        pinned,
        has_refusal,
        stage_digests_present,
        adaptive_decisions_count,
        citation_support,
        claim_check_sheet_count,
        check_first: trust.as_ref().map(crate::trust::TrustReport::items),
        check_first_note: trust.map(|t| t.note()),
        unsupported_claims_count,
        harness_turns,
        total_elapsed_ms,
        coherence_summary,
        conflict_resolution_summary,
        citation_exports,
        web_lookup_status,
        deliverable_path,
        study_guide_path,
        handoff_path,
        receipt_path,
    })
}

fn print_job_status_text<W: Write>(stdout: &mut W, view: &JobStatusView) {
    let _ = writeln!(stdout, "job: {}", view.job_id);
    let _ = writeln!(stdout, "title: {}", sanitize_terminal_text(&view.title));
    if let (Some(lvl), Some(src)) = (&view.effective_level, &view.effective_level_source) {
        let _ = writeln!(
            stdout,
            "effective_level: {} ({src})",
            sanitize_terminal_text(lvl)
        );
    }
    let _ = writeln!(
        stdout,
        "stages: {}",
        if view.completed_stages.is_empty() {
            "none".to_owned()
        } else {
            view.completed_stages.join(", ")
        }
    );
    let _ = writeln!(stdout, "open_questions: {}", view.open_questions);
    let _ = writeln!(stdout, "pinned: {}", view.pinned);
    let _ = writeln!(stdout, "has_refusal: {}", view.has_refusal);
    let _ = writeln!(
        stdout,
        "stage_digests: {}",
        if view.stage_digests_present {
            "recorded"
        } else {
            "absent"
        }
    );
    if view.adaptive_decisions_count > 0 {
        let _ = writeln!(
            stdout,
            "adaptive_decisions: {}",
            view.adaptive_decisions_count
        );
    }
    if let Some(ref lines) = view.check_first {
        let _ = writeln!(stdout, "check these first:");
        for line in lines {
            let _ = writeln!(stdout, "  - {}", sanitize_terminal_text(line));
        }
        if let Some(note) = view.check_first_note.as_deref().filter(|n| !n.is_empty()) {
            let _ = writeln!(stdout, "  {}", sanitize_terminal_text(note));
        }
    }
    if let Some(ref cs) = view.citation_support {
        let _ = writeln!(stdout, "citation_support: {}", cs.one_line_summary());
    }
    if view.claim_check_sheet_count > 0 {
        let _ = writeln!(
            stdout,
            "claim_check_sheet: {} claim(s) ({} unsupported/unknown)",
            view.claim_check_sheet_count, view.unsupported_claims_count
        );
    }
    if view.harness_turns > 0 {
        let _ = writeln!(
            stdout,
            "harness_session: {} turn(s) (inspect with: homeworky workflow {} --session)",
            view.harness_turns, view.job_id
        );
    }
    if view.total_elapsed_ms > 0 {
        let _ = writeln!(stdout, "total_elapsed_ms: {}", view.total_elapsed_ms);
    }
    if let Some(ref coh) = view.coherence_summary {
        let _ = writeln!(stdout, "coherence: {}", sanitize_terminal_text(coh));
    }
    if let Some(ref cr) = view.conflict_resolution_summary {
        let _ = writeln!(
            stdout,
            "conflict_resolution: {}",
            sanitize_terminal_text(cr)
        );
    }
    if view.citation_exports.is_some() {
        let _ = writeln!(stdout, "citation_exports: present");
    }
    if let Some(ref ws) = view.web_lookup_status {
        let _ = writeln!(stdout, "web_lookup: {}", sanitize_terminal_text(ws));
    }
    if let Some(ref p) = view.deliverable_path {
        let _ = writeln!(stdout, "deliverable: {p}");
    }
    if let Some(ref p) = view.study_guide_path {
        let _ = writeln!(stdout, "study_guide: {p}");
    }
    if let Some(ref p) = view.handoff_path {
        let _ = writeln!(stdout, "handoff: {p}");
    }
    if let Some(ref p) = view.receipt_path {
        let _ = writeln!(stdout, "receipt: {p}");
    }
}

fn run_status_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut job_id: Option<String> = None;
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            other if !other.starts_with('-') && job_id.is_none() => job_id = Some(other.to_owned()),
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }

    if let Some(id) = job_id {
        return match inspect_job_status(data_dir, &id) {
            Ok(view) => {
                if as_json {
                    let _ = write!(stdout, "{}", view.to_json().to_pretty_string());
                } else {
                    print_job_status_text(stdout, &view);
                }
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                1
            }
        };
    }

    let mut ids: Vec<String> = std::fs::read_dir(data_dir.work_root())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| validate_id(id).is_ok())
        .collect();
    ids.sort();

    let views: Vec<JobStatusView> = ids
        .iter()
        .filter_map(|id| inspect_job_status(data_dir, id).ok())
        .collect();
    if as_json {
        let doc = JsonValue::Object(vec![(
            "jobs".into(),
            JsonValue::Array(views.iter().map(JobStatusView::to_json).collect()),
        )]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else if views.is_empty() {
        let _ = writeln!(stdout, "No local jobs found.");
    } else {
        for v in &views {
            let delivered = if v.deliverable_path.is_some() {
                "delivered"
            } else {
                "in-progress"
            };
            let pin_tag = if v.pinned { " [pinned]" } else { "" };
            let _ = writeln!(
                stdout,
                "{}\t{}/7 milestones\t{}\topen_q={}{pin_tag}\t{}",
                v.job_id,
                v.completed_stages.len(),
                delivered,
                v.open_questions,
                sanitize_terminal_text(&v.title)
            );
        }
    }
    0
}

#[derive(Default)]
struct ParsedCheckArgs {
    job_id: Option<String>,
    math_expr: Option<String>,
    equation: Option<String>,
    var_name: Option<char>,
    value: Option<String>,
    forbid: Vec<String>,
    unit: Option<String>,
    expected: Option<String>,
    expected_unit: Option<String>,
    convert_from: Option<String>,
    convert_to: Option<String>,
    formulas_path: Option<String>,
    csv_path: Option<String>,
    x_col: Option<String>,
    y_col: Option<String>,
    welch_a: Option<String>,
    welch_b: Option<String>,
    code_path: Option<String>,
    code_lang: Option<String>,
    timeout_secs: Option<u64>,
    allow_exec: bool,
    allow_si_convert: bool,
    sig_figs: Option<usize>,
    nemalo_root: Option<PathBuf>,
    as_json: bool,
}

fn parse_check_args(args: &[String]) -> Result<ParsedCheckArgs, String> {
    let mut parsed = ParsedCheckArgs::default();
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--json" => {
                parsed.as_json = true;
                idx += 1;
            }
            "--allow-si-convert" => {
                parsed.allow_si_convert = true;
                idx += 1;
            }
            "--allow-exec" => {
                parsed.allow_exec = true;
                idx += 1;
            }
            flag @ ("--math" | "--equation" | "--var" | "--value" | "--forbid" | "--unit"
            | "--expected" | "--expected-unit" | "--convert-from" | "--convert-to"
            | "--sig-figs" | "--formulas" | "--csv" | "--x" | "--y" | "--welch-a"
            | "--welch-b" | "--code" | "--lang" | "--timeout-secs" | "--nemalo-root") => {
                let Some(val) = args.get(idx + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--nemalo-root" => parsed.nemalo_root = Some(PathBuf::from(val)),
                    "--math" => parsed.math_expr = Some(val.clone()),
                    "--equation" => parsed.equation = Some(val.clone()),
                    "--var" => {
                        let mut chars = val.chars();
                        let Some(ch) = chars.next() else {
                            return Err("empty value for --var".into());
                        };
                        if chars.next().is_some() || !ch.is_ascii_alphabetic() {
                            return Err(format!(
                                "invalid --var '{val}': expected one ASCII letter"
                            ));
                        }
                        parsed.var_name = Some(ch);
                    }
                    "--value" => parsed.value = Some(val.clone()),
                    "--forbid" => parsed.forbid.push(val.clone()),
                    "--unit" => parsed.unit = Some(val.clone()),
                    "--expected" => parsed.expected = Some(val.clone()),
                    "--expected-unit" => parsed.expected_unit = Some(val.clone()),
                    "--convert-from" => parsed.convert_from = Some(val.clone()),
                    "--convert-to" => parsed.convert_to = Some(val.clone()),
                    "--formulas" => parsed.formulas_path = Some(val.clone()),
                    "--csv" => parsed.csv_path = Some(val.clone()),
                    "--x" => parsed.x_col = Some(val.clone()),
                    "--y" => parsed.y_col = Some(val.clone()),
                    "--welch-a" => parsed.welch_a = Some(val.clone()),
                    "--welch-b" => parsed.welch_b = Some(val.clone()),
                    "--code" => parsed.code_path = Some(val.clone()),
                    "--lang" => parsed.code_lang = Some(val.clone()),
                    "--timeout-secs" => {
                        let secs = val
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --timeout-secs '{val}'"))?;
                        parsed.timeout_secs = Some(secs);
                    }
                    _ => {
                        let n = val
                            .parse::<usize>()
                            .map_err(|_| format!("invalid --sig-figs '{val}'"))?;
                        parsed.sig_figs = Some(n);
                    }
                }
                idx += 2;
            }
            other if !other.starts_with('-') && parsed.job_id.is_none() => {
                parsed.job_id = Some(other.to_owned());
                idx += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    Ok(parsed)
}

fn run_check_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let parsed = match parse_check_args(args) {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };
    if let Some(code_path) = &parsed.code_path {
        return run_check_code(
            code_path,
            parsed.code_lang.as_deref(),
            parsed.allow_exec,
            parsed.timeout_secs,
            parsed.as_json,
            stdout,
            stderr,
        );
    }
    if let Some(path) = &parsed.formulas_path {
        return run_check_formulas(path, parsed.as_json, stdout, stderr);
    }
    if let Some(csv_path) = &parsed.csv_path {
        return run_check_csv(csv_path, &parsed, stdout, stderr);
    }
    if let Some(expr) = &parsed.math_expr {
        return run_check_math(expr, parsed.as_json, stdout, stderr);
    }
    if let Some(eq) = &parsed.equation {
        return run_check_equation(eq, &parsed, stdout, stderr);
    }
    if let (Some(val), Some(from_u), Some(to_u)) =
        (&parsed.value, &parsed.convert_from, &parsed.convert_to)
    {
        return run_check_si_convert(val, from_u, to_u, parsed.as_json, stdout, stderr);
    }
    if let (Some(val), Some(expected)) = (&parsed.value, &parsed.expected) {
        return run_check_quantity(val, expected, &parsed, stdout, stderr);
    }
    if let Some(job_id) = &parsed.job_id {
        return run_check_job(
            data_dir,
            job_id,
            parsed.nemalo_root.as_deref(),
            parsed.as_json,
            stdout,
            stderr,
        );
    }
    let _ = writeln!(
        stderr,
        "{}",
        subcommand_help("check").unwrap_or("usage: homeworky check <job-id>")
    );
    2
}

/// Recomputes the equations in a Markdown draft. Exits with 1 when one looks wrong.
fn run_check_formulas<W: Write, E: Write>(
    path: &str,
    as_json: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let markdown = match read_bounded_text_file(Path::new(path), 4 * 1024 * 1024) {
        Ok(text) => text,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let report = crate::math::recompute::recompute_markdown(&markdown);
    let listed = |equations: &[(String, crate::math::recompute::NotChecked)]| {
        JsonValue::Array(
            equations
                .iter()
                .map(|(text, why)| {
                    JsonValue::Object(vec![
                        ("equation".into(), JsonValue::string(text)),
                        ("reason".into(), JsonValue::string(why.reason())),
                    ])
                })
                .collect(),
        )
    };
    if as_json {
        let doc = JsonValue::Object(vec![
            (
                "equations".into(),
                JsonValue::string(report.total().to_string()),
            ),
            (
                "checked".into(),
                JsonValue::string(report.checked.to_string()),
            ),
            (
                "to_check".into(),
                JsonValue::Array(report.mismatches.iter().map(JsonValue::string).collect()),
            ),
            (
                "rounding".into(),
                JsonValue::Array(report.rounding.iter().map(JsonValue::string).collect()),
            ),
            ("partly_checked".into(), listed(&report.partly_checked)),
            ("not_checked".into(), listed(&report.not_checked)),
        ]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else if let Some(text) = report.to_markdown() {
        let _ = write!(stdout, "{}", sanitize_terminal_text(&text));
        for (label, list) in [
            ("partly checked", &report.partly_checked),
            ("not checked", &report.not_checked),
        ] {
            for (equation, why) in list.iter().take(50) {
                let equation = sanitize_terminal_text(equation);
                let _ = writeln!(stdout, "  {label} ({}): {equation}", why.reason());
            }
        }
    } else {
        let _ = writeln!(stdout, "No equations in math notation were found.");
    }
    u8::from(!report.mismatches.is_empty())
}

fn run_check_csv<W: Write, E: Write>(
    path_str: &str,
    parsed: &ParsedCheckArgs,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    const MAX_CSV_BYTES: u64 = 4 * 1024 * 1024;
    let x_col = parsed.x_col.as_deref();
    let y_col = parsed.y_col.as_deref();
    let welch_a = parsed.welch_a.as_deref();
    let welch_b = parsed.welch_b.as_deref();

    if x_col.is_some() ^ y_col.is_some() {
        let _ = writeln!(stderr, "error: --x and --y must be supplied together");
        return 2;
    }
    if welch_a.is_some() ^ welch_b.is_some() {
        let _ = writeln!(
            stderr,
            "error: --welch-a and --welch-b must be supplied together"
        );
        return 2;
    }
    let path = Path::new(path_str);
    let Ok(meta) = fs::symlink_metadata(path) else {
        let _ = writeln!(stderr, "error: could not inspect '{path_str}'");
        return 1;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        let _ = writeln!(
            stderr,
            "error: refusing symlink or non-regular table '{path_str}'"
        );
        return 1;
    }
    if meta.len() > MAX_CSV_BYTES {
        let _ = writeln!(
            stderr,
            "error: table '{path_str}' exceeds 4 MiB limit ({} bytes)",
            meta.len()
        );
        return 1;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        let _ = writeln!(stderr, "error: failed to read UTF-8 table '{path_str}'");
        return 1;
    };
    let delim = if path_str.to_ascii_lowercase().ends_with(".tsv") {
        '\t'
    } else {
        ','
    };
    let table = match crate::data_checks::parse_delimited_table(&raw, delim) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(stderr, "error: {e}");
            return 1;
        }
    };
    let report = crate::data_checks::analyze_table_full(&table, x_col, y_col, welch_a, welch_b);
    if x_col.is_some() && report.regression.is_none() {
        let _ = writeln!(
            stderr,
            "error: could not fit regression on requested columns (check names and >=2 numeric pairs)"
        );
        return 1;
    }
    if welch_a.is_some() && report.welch_test.is_none() {
        let _ = writeln!(
            stderr,
            "error: could not run Welch t-test on requested columns (check names, >=2 rows each, non-zero variance)"
        );
        return 1;
    }
    if parsed.as_json {
        let _ = write!(stdout, "{}", report.to_json().to_pretty_string());
    } else {
        let _ = write!(stdout, "{}", report.format_verified_summary());
    }
    0
}

fn run_check_code<W: Write, E: Write>(
    path_str: &str,
    lang_str: Option<&str>,
    allow_exec: bool,
    timeout_secs: Option<u64>,
    as_json: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let lang = if let Some(raw) = lang_str {
        let Some(parsed_lang) = crate::code_verify::CodeLanguage::from_str_name(raw) else {
            let _ = writeln!(
                stderr,
                "error: unknown --lang '{raw}' (expected python, node, or rust)"
            );
            return 2;
        };
        Some(parsed_lang)
    } else {
        None
    };
    let report = match crate::code_verify::verify_code_file(
        Path::new(path_str),
        lang,
        allow_exec,
        timeout_secs.unwrap_or(crate::code_verify::DEFAULT_TIMEOUT_SECS),
    ) {
        Ok(r) => r,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            return 1;
        }
    };
    if as_json {
        let _ = write!(stdout, "{}", report.to_json().to_pretty_string());
    } else {
        let _ = writeln!(stdout, "{}", report.one_line_summary());
        if !report.stdout_excerpt.is_empty() {
            let _ = writeln!(stdout, "stdout:\n{}", report.stdout_excerpt);
        }
        if !report.stderr_excerpt.is_empty() {
            let _ = writeln!(stdout, "stderr:\n{}", report.stderr_excerpt);
        }
    }
    u8::from(!report.status.passed())
}

fn run_check_math<W: Write, E: Write>(
    expr: &str,
    as_json: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(rat) = eval_exact_arithmetic(expr) else {
        let _ = writeln!(
            stderr,
            "error: could not evaluate exact expression '{expr}'"
        );
        return 1;
    };
    let exact = if rat.den == 1 {
        rat.num.to_string()
    } else {
        format!("{}/{}", rat.num, rat.den)
    };
    if as_json {
        let doc = JsonValue::Object(vec![
            ("expression".into(), JsonValue::string(expr)),
            ("exact".into(), JsonValue::string(&exact)),
            (
                "approx".into(),
                JsonValue::string(format!("{:.6}", rat.to_f64())),
            ),
        ]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else {
        let _ = writeln!(stdout, "{expr} = {exact} ({:.6})", rat.to_f64());
    }
    0
}

fn run_check_equation<W: Write, E: Write>(
    eq: &str,
    parsed: &ParsedCheckArgs,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let var = parsed.var_name.unwrap_or('x');
    let Some(val_str) = parsed.value.as_deref() else {
        let _ = writeln!(stderr, "error: --equation requires --value <expr>");
        return 2;
    };
    let Some(candidate) = eval_exact_arithmetic(val_str) else {
        let _ = writeln!(stderr, "error: invalid numeric --value '{val_str}'");
        return 2;
    };
    let mut forbidden = Vec::new();
    for f in &parsed.forbid {
        let Some(r) = eval_exact_arithmetic(f) else {
            let _ = writeln!(stderr, "error: invalid numeric --forbid '{f}'");
            return 2;
        };
        forbidden.push(r);
    }
    let res = verify_equation_solution(eq, var, candidate, &forbidden);
    if parsed.as_json {
        let doc = JsonValue::Object(vec![
            ("equation".into(), JsonValue::string(eq)),
            ("variable".into(), JsonValue::string(var.to_string())),
            ("verified".into(), JsonValue::Bool(res.verified)),
            (
                "domain_violation".into(),
                JsonValue::Bool(res.domain_violation),
            ),
            ("detail".into(), JsonValue::string(&res.detail)),
        ]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else {
        let _ = writeln!(stdout, "{}", res.detail);
    }
    u8::from(!res.verified)
}

fn run_check_si_convert<W: Write, E: Write>(
    val_expr: &str,
    from_unit: &str,
    to_unit: &str,
    as_json: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(val) = eval_exact_arithmetic(val_expr) else {
        let _ = writeln!(stderr, "error: invalid numeric --value '{val_expr}'");
        return 2;
    };
    let Some(converted) = convert_si_quantity(val, from_unit, to_unit) else {
        let _ = writeln!(
            stderr,
            "error: incompatible or unsupported SI conversion '{from_unit}' -> '{to_unit}'"
        );
        return 1;
    };
    let exact = if converted.den == 1 {
        converted.num.to_string()
    } else {
        format!("{}/{}", converted.num, converted.den)
    };
    if as_json {
        let doc = JsonValue::Object(vec![
            ("from_unit".into(), JsonValue::string(from_unit)),
            ("to_unit".into(), JsonValue::string(to_unit)),
            ("exact".into(), JsonValue::string(&exact)),
            (
                "approx".into(),
                JsonValue::string(format!("{:.6}", converted.to_f64())),
            ),
        ]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else {
        let _ = writeln!(
            stdout,
            "{val_expr} {from_unit} = {exact} {to_unit} ({:.6} {to_unit})",
            converted.to_f64()
        );
    }
    0
}

fn run_check_quantity<W: Write, E: Write>(
    value: &str,
    expected_expr: &str,
    parsed: &ParsedCheckArgs,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(expected) = eval_exact_arithmetic(expected_expr) else {
        let _ = writeln!(
            stderr,
            "error: invalid --expected expression '{expected_expr}'"
        );
        return 2;
    };
    let unit = parsed.unit.as_deref().unwrap_or("");
    let expected_unit = parsed.expected_unit.as_deref().unwrap_or(unit);
    let (ok, value_ok, unit_ok, sig_figs_ok, detail) = if parsed.allow_si_convert {
        let r = verify_quantity_dimensional(value, unit, expected, expected_unit, parsed.sig_figs);
        (
            r.is_verified(),
            r.value_ok,
            r.dimension_ok,
            r.sig_figs_ok,
            r.detail,
        )
    } else {
        let r = verify_quantity_with_units_and_sig_figs(
            value,
            unit,
            expected,
            expected_unit,
            parsed.sig_figs,
        );
        (
            r.is_verified(),
            r.value_ok,
            r.unit_ok,
            r.sig_figs_ok,
            r.detail,
        )
    };
    if parsed.as_json {
        let doc = JsonValue::Object(vec![
            ("verified".into(), JsonValue::Bool(ok)),
            ("value_ok".into(), JsonValue::Bool(value_ok)),
            ("unit_ok".into(), JsonValue::Bool(unit_ok)),
            ("sig_figs_ok".into(), JsonValue::Bool(sig_figs_ok)),
            (
                "observed_sig_figs".into(),
                count_significant_figures(value)
                    .map_or(JsonValue::Null, |n| JsonValue::u64(n as u64)),
            ),
            ("detail".into(), JsonValue::string(&detail)),
        ]);
        let _ = write!(stdout, "{}", doc.to_pretty_string());
    } else {
        let _ = writeln!(stdout, "{detail}");
    }
    u8::from(!ok)
}

type NemaloVerifyRow = (String, bool, String);

fn verify_nemalo_job_tokens(
    nemalo_root: Option<&Path>,
    tokens: &[String],
) -> Result<Option<Vec<NemaloVerifyRow>>, String> {
    let Some(root) = nemalo_root else {
        return Ok(None);
    };
    if tokens.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let Some(bin) = find_in_path("nemalo") else {
        return Err("'nemalo' binary not found on PATH".into());
    };
    let cli = NemaloCli::new(bin, root);
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    cli.verify_evidence_refs(&refs)
        .map(Some)
        .map_err(|e| format!("nemalo evidence-check failed: {e}"))
}

fn build_check_job_json(ctx: &CheckJobTextView<'_>, draft_path: &Path) -> JsonValue {
    let echo_json: Vec<JsonValue> = ctx
        .echo_warnings
        .iter()
        .map(|w| {
            JsonValue::Object(vec![
                ("source_a".into(), JsonValue::string(&w.source_a)),
                ("source_b".into(), JsonValue::string(&w.source_b)),
                ("reason".into(), JsonValue::string(&w.reason)),
            ])
        })
        .collect();
    let nemalo_check_json = ctx.nemalo_verified.map_or(JsonValue::Null, |rows| {
        JsonValue::Array(
            rows.iter()
                .map(|(r, ok, detail)| {
                    JsonValue::Object(vec![
                        ("reference".into(), JsonValue::string(r)),
                        ("current".into(), JsonValue::Bool(*ok)),
                        ("detail".into(), JsonValue::string(detail)),
                    ])
                })
                .collect(),
        )
    });
    JsonValue::Object(vec![
        ("job_id".into(), JsonValue::string(ctx.job_id)),
        (
            "draft_path".into(),
            JsonValue::string(draft_path.to_string_lossy()),
        ),
        ("citation_support".into(), ctx.summary.to_json()),
        ("coherence".into(), ctx.coherence.to_json()),
        (
            "conflict_resolution".into(),
            ctx.conflict_report.map_or(
                JsonValue::Null,
                crate::synthesis::ConflictResolutionReport::to_json,
            ),
        ),
        (
            "has_citation_exports".into(),
            JsonValue::Bool(ctx.has_citation_exports),
        ),
        (
            "code_safety_findings".into(),
            JsonValue::u64(ctx.code_safety_findings as u64),
        ),
        (
            "echo_corroboration_warnings".into(),
            JsonValue::Array(echo_json),
        ),
        (
            "nemalo_evidence_refs".into(),
            JsonValue::u64(ctx.nemalo_evidence_refs as u64),
        ),
        ("nemalo_evidence_verified".into(), nemalo_check_json),
        (
            "stage_digest".into(),
            ctx.digest.map_or(JsonValue::Null, JsonValue::string),
        ),
        (
            "adaptive_decisions".into(),
            JsonValue::u64(ctx.decisions_count as u64),
        ),
    ])
}

fn run_check_job<W: Write, E: Write>(
    data_dir: &DataDir,
    job_id: &str,
    nemalo_root: Option<&Path>,
    as_json: bool,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let layout = match data_dir.job(job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let draft_path = [
        layout.output_dir().join("deliverable.md"),
        layout.output_dir().join("filled-draft.md"),
        layout.draft_dir().join("full-draft.md"),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let Some(draft_path) = draft_path else {
        let _ = writeln!(
            stderr,
            "error: no draft or deliverable found for '{job_id}'"
        );
        return 1;
    };
    let draft = match read_bounded_text_file(&draft_path, MAX_TEXT_FILE_BYTES) {
        Ok(text) => text,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let report = verify_draft_citation_support(layout.work_dir(), &draft, &sources);
    let summary = report.to_summary();
    let digest = StageDigestManifest::read_from_job(&layout).map(|m| m.combined_digest());
    let decisions = read_adaptive_decisions(&layout);
    let coherence = audit_document_coherence(&draft);
    let conflict_report = crate::synthesis::load_evidence_matrix(&layout)
        .map(|m| crate::synthesis::audit_conflict_resolution(&m, &draft));
    let has_citation_exports = citation_export_label(&layout).is_some();
    let code_safety_findings = count_draft_code_safety_findings(&draft);
    let echo_warnings = crate::passages::detect_echo_corroboration(layout.work_dir(), &sources);
    let nemalo_tokens = crate::sources::extract_nemalo_evidence_refs(&sources);
    let nemalo_verified = match verify_nemalo_job_tokens(nemalo_root, &nemalo_tokens) {
        Ok(v) => v,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let any_nemalo_stale = nemalo_verified
        .as_ref()
        .is_some_and(|rows| rows.iter().any(|(_, ok, _)| !*ok));
    let ctx = CheckJobTextView {
        job_id,
        summary: &summary,
        coherence: &coherence,
        conflict_report: conflict_report.as_ref(),
        has_citation_exports,
        code_safety_findings,
        echo_warnings: &echo_warnings,
        nemalo_evidence_refs: nemalo_tokens.len(),
        nemalo_verified: nemalo_verified.as_deref(),
        digest: digest.as_deref(),
        decisions_count: decisions.len(),
    };
    if as_json {
        let _ = write!(
            stdout,
            "{}",
            build_check_job_json(&ctx, &draft_path).to_pretty_string()
        );
    } else {
        print_check_job_text(stdout, &ctx);
    }
    u8::from(!summary.all_cited_claims_supported || any_nemalo_stale)
}

struct CheckJobTextView<'a> {
    job_id: &'a str,
    summary: &'a CitationSupportSummary,
    coherence: &'a crate::coherence::CoherenceReport,
    conflict_report: Option<&'a crate::synthesis::ConflictResolutionReport>,
    has_citation_exports: bool,
    code_safety_findings: usize,
    echo_warnings: &'a [crate::passages::EchoCorroborationWarning],
    nemalo_evidence_refs: usize,
    nemalo_verified: Option<&'a [(String, bool, String)]>,
    digest: Option<&'a str>,
    decisions_count: usize,
}

fn print_check_job_text<W: Write>(stdout: &mut W, ctx: &CheckJobTextView<'_>) {
    let _ = writeln!(stdout, "job: {}", ctx.job_id);
    let _ = writeln!(
        stdout,
        "citation_support: {}",
        ctx.summary.one_line_summary()
    );
    for issue in &ctx.summary.issue_lines {
        let _ = writeln!(stdout, "  - {}", sanitize_terminal_text(issue));
    }
    let _ = writeln!(
        stdout,
        "coherence: {}% across {} section(s) ({} finding(s))",
        ctx.coherence.coherence_score_pct,
        ctx.coherence.sections_checked,
        ctx.coherence.findings.len()
    );
    if let Some(cr) = ctx.conflict_report {
        let _ = writeln!(
            stdout,
            "conflict_resolution: {}",
            sanitize_terminal_text(&cr.one_line_summary())
        );
    }
    if ctx.has_citation_exports {
        let _ = writeln!(stdout, "citation_exports: present");
    }
    if !ctx.echo_warnings.is_empty() {
        let _ = writeln!(
            stdout,
            "echo_corroboration_warnings: {} potential duplicate/syndicated source pair(s)",
            ctx.echo_warnings.len()
        );
        for w in ctx.echo_warnings {
            let _ = writeln!(
                stdout,
                "  - [{}] and [{}]: {}",
                w.source_a,
                w.source_b,
                sanitize_terminal_text(&w.reason)
            );
        }
    }
    if ctx.nemalo_evidence_refs > 0 {
        let _ = writeln!(
            stdout,
            "nemalo_evidence_refs: {} portable token(s)",
            ctx.nemalo_evidence_refs
        );
    }
    if let Some(rows) = ctx.nemalo_verified {
        let ok_count = rows.iter().filter(|(_, ok, _)| *ok).count();
        let stale_count = rows.len().saturating_sub(ok_count);
        let _ = writeln!(
            stdout,
            "nemalo_evidence_verified: {ok_count}/{} current ({stale_count} stale)",
            rows.len()
        );
        for (tok, _ok, detail) in rows.iter().filter(|(_, ok, _)| !*ok) {
            let _ = writeln!(
                stdout,
                "  - stale {}: {}",
                sanitize_terminal_text(tok),
                sanitize_terminal_text(detail)
            );
        }
    }
    if ctx.code_safety_findings > 0 {
        let _ = writeln!(stdout, "code_safety_findings: {}", ctx.code_safety_findings);
    }
    if let Some(d) = ctx.digest {
        let short = &d[..d.len().min(16)];
        let _ = writeln!(stdout, "stage_digest: {short}...");
    }
    if ctx.decisions_count > 0 {
        let _ = writeln!(stdout, "adaptive_decisions: {}", ctx.decisions_count);
    }
}

fn citation_export_label(layout: &crate::paths::JobLayout) -> Option<&'static str> {
    let has_bib = layout.output_dir().join("references.bib").is_file();
    let has_csl = layout.output_dir().join("references.csl.json").is_file();
    match (has_bib, has_csl) {
        (true, true) => Some("references.bib + references.csl.json"),
        (true, false) => Some("references.bib"),
        (false, true) => Some("references.csl.json"),
        (false, false) => None,
    }
}

fn count_draft_code_safety_findings(draft: &str) -> usize {
    extract_fenced_code_blocks(draft)
        .iter()
        .filter_map(|blk| {
            CodeLanguage::from_str_name(&blk.language)
                .map(|lang| scan_code_safety(lang, &blk.code).len())
        })
        .sum()
}

#[allow(clippy::too_many_lines)]
fn run_workflow_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut job_id: Option<String> = None;
    let mut write_notes = false;
    let mut show_session = false;
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--write-notes" => write_notes = true,
            "--session" => show_session = true,
            "--json" => as_json = true,
            other if !other.starts_with('-') && job_id.is_none() => job_id = Some(other.to_owned()),
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }
    let Some(job_id) = job_id else {
        let _ = writeln!(
            stderr,
            "usage: homeworky workflow <job-id> [--write-notes] [--session] [--json]"
        );
        return 2;
    };
    let layout = match require_existing_job(data_dir, &job_id) {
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
    let bind = match ProfileBind::read_from_job(&layout) {
        Ok(b) => b,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let raw_prompt = std::fs::read_to_string(layout.framing_brief_path()).unwrap_or_default();
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let plan = build_student_workflow_plan(&reqs, &bind, &raw_prompt, &sources);
    let session_entries = if show_session {
        crate::harness::read_harness_session(&layout)
    } else {
        Vec::new()
    };
    let notes_path = if write_notes {
        match build_concept_notes_from_sources(&layout, &reqs, &sources) {
            Ok(_) => Some(
                layout
                    .research_dir()
                    .join("concept-notes.md")
                    .to_string_lossy()
                    .into_owned(),
            ),
            Err(err) => {
                let _ = writeln!(stderr, "error: {err}");
                return 1;
            }
        }
    } else {
        None
    };

    if as_json {
        let mut fields = vec![
            ("job_id".into(), JsonValue::string(&job_id)),
            ("workflow".into(), plan.to_json()),
        ];
        if let Some(p) = notes_path {
            fields.push(("concept_notes_path".into(), JsonValue::string(p)));
        }
        if show_session {
            let arr = session_entries
                .iter()
                .filter_map(|e| crate::json::parse(&e.to_jsonl_line()).ok())
                .collect();
            fields.push(("harness_session".into(), JsonValue::Array(arr)));
        }
        let _ = write!(stdout, "{}", JsonValue::Object(fields).to_pretty_string());
    } else {
        let _ = write!(stdout, "{}", plan.format_text());
        if let Some(p) = notes_path {
            let _ = writeln!(stdout, "Wrote concept notes: {p}");
        }
        if show_session {
            let _ = write!(
                stdout,
                "\n{}",
                sanitize_terminal_text(&crate::harness::render_session_tree(&session_entries))
            );
        }
    }
    0
}

fn run_review_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let as_json = args.iter().any(|a| a == "--json");
    let rest: Vec<String> = args.iter().filter(|a| *a != "--json").cloned().collect();
    let parsed = match parse_pipeline_args(&rest) {
        Ok(p) => p,
        Err(msg) => {
            let msg = if msg.starts_with("usage:") {
                subcommand_help("review").unwrap_or_default().to_owned()
            } else {
                msg
            };
            let _ = writeln!(stderr, "error: {msg}");
            return 2;
        }
    };
    let outcome = (|| -> Result<crate::review::ReviewReport, String> {
        let layout = require_existing_job(data_dir, &parsed.job_id)?;
        let reqs =
            Requirements::read_from_file(&layout.requirements_path()).map_err(|e| e.to_string())?;
        let config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
        let adapter = resolve_cli_route_adapter(
            &parsed.route_id,
            &config,
            parsed.local_url.as_deref(),
            parsed.num_ctx,
            parsed.think,
        )?;
        let draft = std::fs::read_to_string(layout.output_dir().join("deliverable.md"))
            .or_else(|_| std::fs::read_to_string(layout.output_dir().join("filled-draft.md")))
            .or_else(|_| std::fs::read_to_string(layout.draft_dir().join("full-draft.md")))
            .map_err(|_| format!("job '{}' has no draft to review yet", parsed.job_id))?;
        crate::review::run_independent_review(
            &layout,
            &reqs,
            &draft,
            adapter.as_ref(),
            &parsed.model,
        )
        .map_err(|e| e.to_string())
    })();
    match outcome {
        Ok(report) => {
            if as_json {
                let _ = writeln!(stdout, "{}", report.to_json().to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "{}",
                    sanitize_terminal_text(&crate::review::render_review_markdown(&report))
                );
            }
            u8::from(report.unavailable.is_some())
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_steer_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let mut positional: Vec<String> = Vec::new();
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                let _ = writeln!(
                    stdout,
                    "{}",
                    subcommand_help("steer").unwrap_or("usage: homeworky steer <job-id> <note>")
                );
                return 0;
            }
            other => positional.push(other.to_owned()),
        }
    }
    if positional.len() < 2 {
        let _ = writeln!(
            stderr,
            "error: usage: homeworky steer <job-id> \"<steering instruction>\""
        );
        return 2;
    }
    let job_id = &positional[0];
    let note = positional[1..].join(" ");
    let layout = match require_existing_job(data_dir, job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    if let Err(err) = crate::harness::append_steering_note(&layout, &note) {
        let _ = writeln!(stderr, "error: could not save steering note: {err}");
        return 1;
    }
    let path = crate::harness::harness_steering_path(&layout);
    if as_json {
        let out = JsonValue::Object(vec![
            ("job_id".into(), JsonValue::string(job_id)),
            (
                "steering_path".into(),
                JsonValue::string(path.to_string_lossy()),
            ),
            ("queued".into(), JsonValue::Bool(true)),
        ]);
        let _ = writeln!(stdout, "{}", out.to_pretty_string());
    } else {
        let _ = writeln!(
            stdout,
            "Queued mid-flight steering note for '{job_id}' ({}).",
            path.display()
        );
    }
    0
}

fn run_course_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let store = CourseStore::new(data_dir);
    match args.first().map(String::as_str) {
        Some("list") => run_course_list(&store, stdout, stderr),
        Some("create") => run_course_create(&store, &args[1..], stdout, stderr),
        Some("show") => run_course_show(&store, &args[1..], stdout, stderr),
        Some("add-doc") => run_course_add_doc(&store, &args[1..], stdout, stderr),
        Some("attach") => run_course_attach(data_dir, &args[1..], stdout, stderr),
        Some("remember") => run_course_remember(data_dir, &store, &args[1..], stdout, stderr),
        _ => {
            let _ = writeln!(
                stderr,
                "{}",
                subcommand_help("course").unwrap_or("usage: homeworky course list")
            );
            2
        }
    }
}

fn run_course_list<W: Write, E: Write>(
    store: &CourseStore<'_>,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    match store.list() {
        Ok(list) if list.is_empty() => {
            let _ = writeln!(stdout, "No classes saved yet.");
            0
        }
        Ok(list) => {
            for c in list {
                let _ = writeln!(
                    stdout,
                    "{}\t{}\t{} doc(s)\t{} remembered job(s)",
                    c.id,
                    sanitize_terminal_text(&c.title),
                    c.materials.len(),
                    c.history.len()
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

fn run_course_create<W: Write, E: Write>(
    store: &CourseStore<'_>,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(
            stderr,
            "usage: homeworky course create <id> --title <title> [--instructor <name>] [--year <year>] [--term <term>] [--level <level>] [--style-guide <sg>] [--notes <text>]"
        );
        return 2;
    };
    let mut course = store
        .load(id)
        .unwrap_or_else(|_| CourseContext::new(id.clone(), id.clone()));
    let mut title_set = false;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            flag @ ("--title" | "--instructor" | "--year" | "--term" | "--level"
            | "--style-guide" | "--notes") => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for {flag}");
                    return 2;
                };
                if flag != "--level"
                    && let Err(msg) = check_no_control_chars(flag, val)
                {
                    let _ = writeln!(stderr, "error: {msg}");
                    return 2;
                }
                match flag {
                    "--title" => {
                        course.title.clone_from(val);
                        title_set = true;
                    }
                    "--instructor" => course.instructor = Some(val.clone()),
                    "--year" => course.academic_year = Some(val.clone()),
                    "--term" => course.term = Some(val.clone()),
                    "--level" => match EducationLevel::parse(val) {
                        Ok(l) => course.default_level = Some(l),
                        Err(e) => {
                            let _ = writeln!(stderr, "error: {e}");
                            return 2;
                        }
                    },
                    "--style-guide" => course.default_style_guide = Some(val.clone()),
                    _ => course.syllabus_notes = Some(val.clone()),
                }
                idx += 2;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }
    if !title_set && course.title == course.id {
        let _ = writeln!(stderr, "error: --title <title> is required");
        return 2;
    }
    match store.save(&course) {
        Ok(path) => {
            let _ = writeln!(stdout, "Saved class '{}' to {}", course.id, path.display());
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_course_show<W: Write, E: Write>(
    store: &CourseStore<'_>,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(stderr, "usage: homeworky course show <id> [--json]");
        return 2;
    };
    let as_json = args[1..].iter().any(|a| a == "--json");
    match store.load(id) {
        Ok(c) => {
            if as_json {
                let _ = write!(stdout, "{}", c.to_json().to_pretty_string());
            } else {
                let _ = writeln!(stdout, "id: {}", c.id);
                let _ = writeln!(stdout, "title: {}", sanitize_terminal_text(&c.title));
                if let Some(ref inst) = c.instructor {
                    let _ = writeln!(stdout, "instructor: {}", sanitize_terminal_text(inst));
                }
                if let Some(ref year) = c.academic_year {
                    let _ = writeln!(stdout, "academic_year: {}", sanitize_terminal_text(year));
                }
                if let Some(ref term) = c.term {
                    let _ = writeln!(stdout, "term: {}", sanitize_terminal_text(term));
                }
                let _ = writeln!(stdout, "materials: {}", c.materials.len());
                for m in &c.materials {
                    let _ = writeln!(stdout, "  - [{}] {} ({})", m.id, m.title, m.role.as_str());
                }
                let _ = writeln!(stdout, "remembered_jobs: {}", c.history.len());
                for h in &c.history {
                    let _ = writeln!(stdout, "  - {} ({})", h.title, h.job_id);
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

fn run_course_add_doc<W: Write, E: Write>(
    store: &CourseStore<'_>,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(id) = args.first() else {
        let _ = writeln!(
            stderr,
            "usage: homeworky course add-doc <id> --file <path> [--role syllabus|textbook|notes|formula-sheet|prior-work] [--title <title>]"
        );
        return 2;
    };
    let mut file_path: Option<PathBuf> = None;
    let mut role = CourseMaterialRole::Textbook;
    let mut title: Option<String> = None;
    let mut replaces: Option<String> = None;
    let mut valid_from: Option<String> = None;
    let mut valid_until: Option<String> = None;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            flag @ ("--file" | "--role" | "--title" | "--replaces" | "--valid-from"
            | "--valid-until") => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for {flag}");
                    return 2;
                };
                match flag {
                    "--file" => file_path = Some(PathBuf::from(val)),
                    "--role" => {
                        let Some(parsed) = CourseMaterialRole::parse(val) else {
                            let _ = writeln!(stderr, "error: unknown --role '{val}'");
                            return 2;
                        };
                        role = parsed;
                    }
                    "--replaces" => replaces = Some(val.clone()),
                    "--valid-from" => valid_from = Some(val.clone()),
                    "--valid-until" => valid_until = Some(val.clone()),
                    _ => title = Some(val.clone()),
                }
                idx += 2;
            }
            other => {
                let _ = writeln!(stderr, "error: unknown flag '{other}'");
                return 2;
            }
        }
    }
    let Some(path) = file_path else {
        let _ = writeln!(stderr, "error: --file <path> is required");
        return 2;
    };
    if let Err(err) = store.load(id) {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }
    if let Err(err) = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES) {
        let _ = writeln!(
            stderr,
            "error: {}",
            format_file_read_error("--file", &path, &err)
        );
        return 1;
    }
    match store.add_material_file_with_meta(
        id,
        &path,
        title.as_deref(),
        role,
        replaces.as_deref(),
        valid_from.as_deref(),
        valid_until.as_deref(),
    ) {
        Ok(mat) => {
            let _ = writeln!(
                stdout,
                "Added [{}] '{}' ({}) to class '{id}'.",
                mat.id,
                mat.title,
                mat.role.as_str()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_course_attach<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(course_id) = args.first() else {
        let _ = writeln!(stderr, "usage: homeworky course attach <id> --job <job-id>");
        return 2;
    };
    let Some(job_id) = args
        .get(1)
        .filter(|f| f.as_str() == "--job")
        .and_then(|_| args.get(2))
    else {
        let _ = writeln!(stderr, "usage: homeworky course attach <id> --job <job-id>");
        return 2;
    };
    let layout = match require_existing_job(data_dir, job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    match attach_course_to_job(data_dir, course_id, &layout) {
        Ok(att) => {
            let _ = writeln!(
                stdout,
                "Attached class '{}' to job '{}': {} citable docs, {} prior work refs, {} history entries.",
                att.course_title,
                job_id,
                att.citable_sources_added,
                att.prior_work_referenced,
                att.history_entries_referenced
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_course_remember<W: Write, E: Write>(
    data_dir: &DataDir,
    store: &CourseStore<'_>,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(course_id) = args.first() else {
        let _ = writeln!(
            stderr,
            "usage: homeworky course remember <id> --job <job-id>"
        );
        return 2;
    };
    let Some(job_id) = args
        .get(1)
        .filter(|f| f.as_str() == "--job")
        .and_then(|_| args.get(2))
    else {
        let _ = writeln!(
            stderr,
            "usage: homeworky course remember <id> --job <job-id>"
        );
        return 2;
    };
    let layout = match require_existing_job(data_dir, job_id) {
        Ok(l) => l,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    match store.record_job_history(course_id, &layout) {
        Ok(entry) => {
            // Multi-year growth: also record completed course/year milestone on bound profile.
            if let (Ok(bind), Ok(course)) = (
                crate::profile::ProfileBind::read_from_job(&layout),
                store.load(course_id),
            ) {
                let year_tag = course
                    .academic_year
                    .as_deref()
                    .or(course.term.as_deref())
                    .unwrap_or("active");
                let summary = if entry.key_concepts.is_empty() {
                    format!("{year_tag} {}: {}", course.title, entry.title)
                } else {
                    format!(
                        "{year_tag} {}: {} ({})",
                        course.title,
                        entry.title,
                        entry
                            .key_concepts
                            .iter()
                            .take(2)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("; ")
                    )
                };
                let _ =
                    ProfileStore::new(data_dir).record_learning_pattern(&bind.profile_id, &summary);
            }
            let _ = writeln!(
                stdout,
                "Remembered '{}' ({}) in class '{course_id}' ({} concepts, {} sources).",
                entry.title,
                entry.job_id,
                entry.key_concepts.len(),
                entry.source_titles.len()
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
        "usage: homeworky [--data-dir <dir>] <stages | profile | course | routes | plan | status | check | workflow | intake | research | run | resume | retune | quiz | tutor | studio | figure | read | eval | answer | prune | pin | unpin | --version | --help>"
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
        "  course                 Manage per-class context libraries (list, create, show, add-doc, attach, remember)"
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
        "  status                 List local jobs or inspect one job's stages, level, and citation support"
    );
    let _ = writeln!(
        out,
        "  check                  Verify job citations, math, equations, SI units, CSV tables, or opt-in code"
    );
    let _ = writeln!(
        out,
        "  workflow               Inspect a job's A+ student workflow plan and distill concept-notes.md"
    );
    let _ = writeln!(
        out,
        "  intake                 Create a job folder, bind a profile, and write framing-brief.md and requirements.json"
    );
    let _ = writeln!(
        out,
        "  research               Run Stage 2 source gathering and fan-out research"
    );
    let _ = writeln!(
        out,
        "  run / resume           Execute Stages 2..=9 and write output/<job-id>/ (deliverable first)"
    );
    let _ = writeln!(
        out,
        "  retune                 Rerun only affected stages from one-line feedback, archiving earlier drafts"
    );
    let _ = writeln!(
        out,
        "  quiz                   Opt-in Quiz me study sheet or interactive session (20+ questions, fewer up to grade 5)"
    );
    let _ = writeln!(
        out,
        "  tutor                  Opt-in Study Buddy tutor on Quick lessons (plain or buddy; learner-controlled memory)"
    );
    let _ = writeln!(
        out,
        "  studio                 Opt-in personal Learning Studio (adaptive plans, time budgets, honest mastery)"
    );
    let _ = writeln!(
        out,
        "  figure                 Draw a checked graph, diagram or geometry figure from a JSON spec as SVG"
    );
    let _ = writeln!(
        out,
        "  read                   Local OS read-aloud of study-guide.md / Quick lessons"
    );
    let _ = writeln!(
        out,
        "  listen                 Turn speech into text on this computer with whisper-cli"
    );
    let _ = writeln!(
        out,
        "  eval                   Run held-out multi-level / multi-language blind A/B eval suite"
    );
    let _ = writeln!(
        out,
        "  answer                 Answer an open question in questions.json"
    );
    let _ = writeln!(
        out,
        "  prune                  Dry-run (or --apply) retention check on work/ (never touches output/ or profiles/)"
    );
    let _ = writeln!(
        out,
        "  pin / unpin            Pin or unpin a job work folder"
    );
    let _ = writeln!(out, "  --version              Print binary version");
}
