//! Deterministic CLI subcommand (`homeworky studio ...`) for optional Learning Studio (#51).
//!
//! Operates strictly on `<data-dir>/learning-studio/<profile-id>/` and never alters
//! conventional homework jobs (`work/`, `output/`), `profiles/`, or `courses/`.

use std::io::Write;
use std::path::PathBuf;

use crate::json::JsonValue;
use crate::paths::DataDir;
use crate::studio::harness::{StudioSessionEntry, read_studio_session, render_studio_session_tree};
use crate::studio::visual_lab::{
    VisualLabModel, VisualLabSpec, evaluate_visual_lab, verify_visual_lab_samples,
};
use crate::studio::{
    ArtifactAuthor, LearningMedium, SteeringAction, StudioError, StudioProfile, StudioSourceRef,
    StudioStore, TimeBudget, VerificationReceipt, apply_steering, build_adaptive_plan,
    record_artifact,
};

/// Usage string for `homeworky studio --help`.
pub const STUDIO_USAGE: &str = "usage: homeworky studio init <profile-id> [--aspiration <text>] [--interest <text>...] [--experience <text>] [--session-mins <n>] [--weekly-mins <n>] [--medium <hands-on|worked-example|reading|discussion|mixed>] [--consent-portfolio] [--json] | show <profile-id> [--json] | plan <profile-id> [--source <path>...] [--surprise] [--write] [--json] | steer <profile-id> (--pause | --resume | --skip <M<n>> | --surprise | --worked-example | --near-transfer | --critique | --aspiration <text> | --interest <text>...) [--json] | record <profile-id> --milestone <M<n>> --author <model-example|learner-attempt|learner-transfer> --summary <text> [--unaided] [--verified] [--verifier-note <text>] [--claim-mastery] [--save-portfolio] [--json] | lab (--linear --slope <m> --intercept <b> | --exponential --initial <a> --rate <r>) [--steps <n>] [--reduced-motion] [--json] | revoke <profile-id> --source <L<n>> [--reason <text>] [--json] | session <profile-id> [--json] | export <profile-id> [--json] | delete <profile-id> --confirm [--json]";

/// Executes `homeworky studio ...` subcommands.
pub fn run_studio_cmd<W: Write, E: Write>(
    data_dir: &DataDir,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let store = StudioStore::new(data_dir);
    match args.first().map(String::as_str) {
        Some("init") => run_init(&store, &args[1..], stdout, stderr),
        Some("show") => run_show(&store, &args[1..], stdout, stderr),
        Some("plan") => run_plan(&store, &args[1..], stdout, stderr),
        Some("steer") => run_steer(&store, &args[1..], stdout, stderr),
        Some("record") => run_record(&store, &args[1..], stdout, stderr),
        Some("lab") => run_lab(&args[1..], stdout, stderr),
        Some("revoke") => run_revoke(&store, &args[1..], stdout, stderr),
        Some("session") => run_session(&store, &args[1..], stdout, stderr),
        Some("export") => run_export(&store, &args[1..], stdout, stderr),
        Some("delete") => run_delete(&store, &args[1..], stdout, stderr),
        _ => {
            let _ = writeln!(stderr, "{STUDIO_USAGE}");
            2
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run_init<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let mut aspiration: Option<String> = None;
    let mut interests: Vec<String> = Vec::new();
    let mut experience = String::new();
    let mut session_mins: u32 = 30;
    let mut weekly_mins: u32 = 120;
    let mut medium = LearningMedium::Mixed;
    let mut consent_portfolio = false;
    let mut as_json = false;

    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--aspiration" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --aspiration");
                    return 2;
                };
                aspiration = Some(val.clone());
                idx += 2;
            }
            "--interest" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --interest");
                    return 2;
                };
                interests.push(val.clone());
                idx += 2;
            }
            "--experience" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --experience");
                    return 2;
                };
                experience.clone_from(val);
                idx += 2;
            }
            "--session-mins" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --session-mins");
                    return 2;
                };
                if let Ok(n) = val.parse::<u32>() {
                    session_mins = n;
                } else {
                    let _ = writeln!(stderr, "error: invalid --session-mins '{val}'");
                    return 2;
                }
                idx += 2;
            }
            "--weekly-mins" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --weekly-mins");
                    return 2;
                };
                if let Ok(n) = val.parse::<u32>() {
                    weekly_mins = n;
                } else {
                    let _ = writeln!(stderr, "error: invalid --weekly-mins '{val}'");
                    return 2;
                }
                idx += 2;
            }
            "--medium" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --medium");
                    return 2;
                };
                match LearningMedium::parse(val) {
                    Ok(m) => medium = m,
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return 2;
                    }
                }
                idx += 2;
            }
            "--consent-portfolio" => {
                consent_portfolio = true;
                idx += 1;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }

    let result = (|| -> Result<StudioProfile, StudioError> {
        let budget = TimeBudget::new(session_mins, weekly_mins)?;
        let profile = StudioProfile::new(
            profile_id,
            aspiration,
            interests,
            &experience,
            budget,
            medium,
            consent_portfolio,
        )?;
        let _ = store.save_profile(&profile)?;
        Ok(profile)
    })();

    match result {
        Ok(profile) => {
            if as_json {
                let _ = write!(stdout, "{}", profile.to_json().to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "Initialized Learning Studio '{}' ({} min/session, {} min/week, 0 USD local-only).",
                    profile.profile_id,
                    profile.time_budget.session_minutes,
                    profile.time_budget.weekly_minutes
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

fn run_show<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let as_json = args[1..].iter().any(|a| a == "--json");
    let profile = match store.load_profile(profile_id) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    let plan = match store.load_plan(profile_id) {
        Ok(p) => Some(p),
        Err(StudioError::NotFound(_)) => None,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            return 1;
        }
    };
    if as_json {
        let payload = JsonValue::Object(vec![
            ("profile".into(), profile.to_json()),
            (
                "plan".into(),
                plan.as_ref()
                    .map_or(JsonValue::Null, super::StudioPlan::to_json),
            ),
        ]);
        let _ = write!(stdout, "{}", payload.to_pretty_string());
    } else {
        let _ = writeln!(stdout, "profile_id: {}", profile.profile_id);
        let _ = writeln!(stdout, "status: {}", profile.status.as_str());
        if let Some(asp) = &profile.aspiration {
            let _ = writeln!(stdout, "aspiration: {asp}");
        }
        if !profile.interests.is_empty() {
            let _ = writeln!(stdout, "interests: {}", profile.interests.join(", "));
        }
        let _ = writeln!(
            stdout,
            "time_budget: {} min/session, {} min/week",
            profile.time_budget.session_minutes, profile.time_budget.weekly_minutes
        );
        if let Some(p) = &plan {
            let _ = writeln!(
                stdout,
                "plan: rev {} ({} min scheduled, next={})",
                p.revision,
                p.scheduled_minutes,
                p.next_recommended_operation.as_str()
            );
        }
    }
    0
}

fn run_plan<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let mut source_paths: Vec<PathBuf> = Vec::new();
    let mut surprise = false;
    let mut write_plan = false;
    let mut as_json = false;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--source" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --source");
                    return 2;
                };
                source_paths.push(PathBuf::from(val));
                idx += 2;
            }
            "--surprise" => {
                surprise = true;
                idx += 1;
            }
            "--write" => {
                write_plan = true;
                idx += 1;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }

    let result = (|| -> Result<crate::studio::StudioPlan, StudioError> {
        let profile = store.load_profile(profile_id)?;
        let mut sources = Vec::with_capacity(source_paths.len());
        for (i, path) in source_paths.iter().enumerate() {
            sources.push(StudioSourceRef::from_local_file(
                &format!("L{}", i + 1),
                path,
            )?);
        }
        let plan = build_adaptive_plan(&profile, sources, surprise)?;
        if write_plan {
            let _ = store.save_plan(&plan)?;
        }
        Ok(plan)
    })();

    match result {
        Ok(plan) => {
            if as_json {
                let _ = write!(stdout, "{}", plan.to_json().to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "Learning Studio plan '{}' (rev {}, {} min / {} min weekly):",
                    plan.focus_label,
                    plan.revision,
                    plan.scheduled_minutes,
                    plan.time_budget.weekly_minutes
                );
                for ms in &plan.milestones {
                    let _ = writeln!(
                        stdout,
                        "  {} [{}] ({} min, {}): {}",
                        ms.id,
                        ms.operation.as_str(),
                        ms.duration_minutes,
                        ms.mastery_state.as_str(),
                        ms.title
                    );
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

#[allow(clippy::too_many_lines)]
fn run_steer<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let mut action: Option<SteeringAction> = None;
    let mut new_aspiration: Option<String> = None;
    let mut new_interests: Vec<String> = Vec::new();
    let mut as_json = false;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--pause" => {
                action = Some(SteeringAction::Pause);
                idx += 1;
            }
            "--resume" => {
                action = Some(SteeringAction::Resume);
                idx += 1;
            }
            "--surprise" => {
                action = Some(SteeringAction::SurpriseMe);
                idx += 1;
            }
            "--worked-example" => {
                action = Some(SteeringAction::RequestWorkedExample);
                idx += 1;
            }
            "--near-transfer" => {
                action = Some(SteeringAction::TryNearTransfer);
                idx += 1;
            }
            "--critique" => {
                action = Some(SteeringAction::AskCritique);
                idx += 1;
            }
            "--skip" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing milestone ID for --skip");
                    return 2;
                };
                action = Some(SteeringAction::SkipMilestone(val.clone()));
                idx += 2;
            }
            "--aspiration" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --aspiration");
                    return 2;
                };
                new_aspiration = Some(val.clone());
                idx += 2;
            }
            "--interest" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --interest");
                    return 2;
                };
                new_interests.push(val.clone());
                idx += 2;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }

    let final_action = if new_aspiration.is_some() || !new_interests.is_empty() {
        SteeringAction::ChangeDirection {
            new_aspiration,
            new_interests: (!new_interests.is_empty()).then_some(new_interests),
        }
    } else if let Some(act) = action {
        act
    } else {
        let _ = writeln!(stderr, "error: missing steering action flag");
        return 2;
    };

    let result = (|| -> Result<crate::studio::StudioPlan, StudioError> {
        let mut profile = store.load_profile(profile_id)?;
        let mut plan = store.load_plan(profile_id)?;
        apply_steering(&mut profile, &mut plan, final_action)?;
        let _ = store.save_profile(&profile)?;
        let _ = store.save_plan(&plan)?;
        Ok(plan)
    })();

    match result {
        Ok(plan) => {
            if as_json {
                let _ = write!(stdout, "{}", plan.to_json().to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "Steered Learning Studio '{}' to rev {} (next={}): {}",
                    plan.profile_id,
                    plan.revision,
                    plan.next_recommended_operation.as_str(),
                    plan.recommendation_reason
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

#[allow(clippy::too_many_lines)]
fn run_record<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let mut milestone: Option<String> = None;
    let mut author: Option<ArtifactAuthor> = None;
    let mut summary: Option<String> = None;
    let mut unaided = false;
    let mut verified = false;
    let mut verifier_note = String::new();
    let mut claim_mastery = false;
    let mut save_portfolio = false;
    let mut as_json = false;

    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--milestone" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --milestone");
                    return 2;
                };
                milestone = Some(val.clone());
                idx += 2;
            }
            "--author" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --author");
                    return 2;
                };
                match ArtifactAuthor::parse(val) {
                    Ok(a) => author = Some(a),
                    Err(err) => {
                        let _ = writeln!(stderr, "error: {err}");
                        return 2;
                    }
                }
                idx += 2;
            }
            "--summary" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --summary");
                    return 2;
                };
                summary = Some(val.clone());
                idx += 2;
            }
            "--verifier-note" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --verifier-note");
                    return 2;
                };
                verifier_note.clone_from(val);
                idx += 2;
            }
            "--unaided" => {
                unaided = true;
                idx += 1;
            }
            "--verified" => {
                verified = true;
                idx += 1;
            }
            "--claim-mastery" => {
                claim_mastery = true;
                idx += 1;
            }
            "--save-portfolio" => {
                save_portfolio = true;
                idx += 1;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }

    let (Some(ms_id), Some(auth), Some(sum)) = (milestone, author, summary) else {
        let _ = writeln!(
            stderr,
            "error: --milestone, --author, and --summary are required"
        );
        return 2;
    };

    let receipt =
        (unaided || verified || !verifier_note.is_empty()).then_some(VerificationReceipt {
            unaided,
            independently_verified: verified,
            verifier_note,
        });

    let result = (|| -> Result<crate::studio::StudioArtifact, StudioError> {
        let profile = store.load_profile(profile_id)?;
        let mut plan = store.load_plan(profile_id)?;
        let artifact = record_artifact(
            &profile,
            &mut plan,
            &ms_id,
            auth,
            &sum,
            claim_mastery,
            receipt,
            save_portfolio,
        )?;
        let _ = store.save_plan(&plan)?;
        Ok(artifact)
    })();

    match result {
        Ok(art) => {
            if as_json {
                let _ = write!(stdout, "{}", art.to_json().to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "Recorded {} on {} (author={}, mastery={}).",
                    art.id,
                    art.milestone_id,
                    art.author.as_str(),
                    art.resulting_mastery.as_str()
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

#[allow(clippy::too_many_lines)]
fn run_lab<W: Write, E: Write>(args: &[String], stdout: &mut W, stderr: &mut E) -> u8 {
    let mut is_exp = false;
    let mut is_lin = false;
    let mut slope: f64 = 1.0;
    let mut intercept: f64 = 0.0;
    let mut initial: f64 = 1.0;
    let mut rate: f64 = 0.2;
    let mut steps: usize = 6;
    let mut reduced_motion = false;
    let mut as_json = false;

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--linear" => {
                is_lin = true;
                idx += 1;
            }
            "--exponential" => {
                is_exp = true;
                idx += 1;
            }
            "--slope" => {
                let Some(val) = args.get(idx + 1).and_then(|v| v.parse::<f64>().ok()) else {
                    let _ = writeln!(stderr, "error: invalid --slope");
                    return 2;
                };
                slope = val;
                idx += 2;
            }
            "--intercept" => {
                let Some(val) = args.get(idx + 1).and_then(|v| v.parse::<f64>().ok()) else {
                    let _ = writeln!(stderr, "error: invalid --intercept");
                    return 2;
                };
                intercept = val;
                idx += 2;
            }
            "--initial" => {
                let Some(val) = args.get(idx + 1).and_then(|v| v.parse::<f64>().ok()) else {
                    let _ = writeln!(stderr, "error: invalid --initial");
                    return 2;
                };
                initial = val;
                idx += 2;
            }
            "--rate" => {
                let Some(val) = args.get(idx + 1).and_then(|v| v.parse::<f64>().ok()) else {
                    let _ = writeln!(stderr, "error: invalid --rate");
                    return 2;
                };
                rate = val;
                idx += 2;
            }
            "--steps" => {
                let Some(val) = args.get(idx + 1).and_then(|v| v.parse::<usize>().ok()) else {
                    let _ = writeln!(stderr, "error: invalid --steps");
                    return 2;
                };
                steps = val;
                idx += 2;
            }
            "--reduced-motion" => {
                reduced_motion = true;
                idx += 1;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }

    if is_lin == is_exp {
        let _ = writeln!(
            stderr,
            "error: choose exactly one of --linear or --exponential"
        );
        return 2;
    }

    let spec = if is_lin {
        VisualLabSpec {
            title: "Linear scaling check".to_owned(),
            model: VisualLabModel::Linear { slope, intercept },
            x_label: "Input".to_owned(),
            x_unit: "units".to_owned(),
            y_label: "Output".to_owned(),
            y_unit: "units".to_owned(),
            x_start: 0.0,
            x_step: 1.0,
            sample_count: steps,
            reduced_motion,
        }
    } else {
        VisualLabSpec {
            title: "Exponential growth check".to_owned(),
            model: VisualLabModel::Exponential { initial, rate },
            x_label: "Time".to_owned(),
            x_unit: "steps".to_owned(),
            y_label: "Quantity".to_owned(),
            y_unit: "units".to_owned(),
            x_start: 0.0,
            x_step: 1.0,
            sample_count: steps,
            reduced_motion,
        }
    };

    match evaluate_visual_lab(&spec).and_then(|report| {
        verify_visual_lab_samples(&spec, &report, 1e-9)?;
        Ok(report)
    }) {
        Ok(report) => {
            if as_json {
                let _ = write!(stdout, "{}", report.to_json().to_pretty_string());
            } else {
                let _ = writeln!(stdout, "{}", report.text_equivalent);
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_export<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    match store.export_bundle(profile_id) {
        Ok(bundle) => {
            let _ = write!(stdout, "{}", bundle.to_pretty_string());
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_delete<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let confirmed = args[1..].iter().any(|a| a == "--confirm");
    let as_json = args[1..].iter().any(|a| a == "--json");
    match store.delete_studio(profile_id, confirmed) {
        Ok(()) => {
            if as_json {
                let payload = JsonValue::Object(vec![
                    ("profile_id".into(), JsonValue::string(profile_id)),
                    ("deleted".into(), JsonValue::Bool(true)),
                ]);
                let _ = write!(stdout, "{}", payload.to_pretty_string());
            } else {
                let _ = writeln!(stdout, "Deleted Learning Studio state for '{profile_id}'.");
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn run_revoke<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let mut source_id: Option<String> = None;
    let mut reason = String::from("revoked via CLI");
    let mut as_json = false;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--source" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --source");
                    return 2;
                };
                source_id = Some(val.clone());
                idx += 2;
            }
            "--reason" => {
                let Some(val) = args.get(idx + 1) else {
                    let _ = writeln!(stderr, "error: missing value for --reason");
                    return 2;
                };
                reason.clone_from(val);
                idx += 2;
            }
            "--json" => {
                as_json = true;
                idx += 1;
            }
            other => {
                let _ = writeln!(stderr, "error: unrecognized flag '{other}'");
                return 2;
            }
        }
    }
    let Some(sid) = source_id else {
        let _ = writeln!(stderr, "error: --source <L<n>> is required");
        return 2;
    };
    match store.revoke_source(profile_id, &sid, &reason) {
        Ok(revoked) => {
            if as_json {
                let payload = JsonValue::Object(vec![
                    ("profile_id".into(), JsonValue::string(profile_id)),
                    ("revoked_source_id".into(), JsonValue::string(&sid)),
                    (
                        "revoked_sources".into(),
                        JsonValue::Array(revoked.iter().map(JsonValue::string).collect()),
                    ),
                ]);
                let _ = write!(stdout, "{}", payload.to_pretty_string());
            } else {
                let _ = writeln!(
                    stdout,
                    "Revoked source '{}' for Learning Studio '{}' (total revoked: {}).",
                    sid,
                    profile_id,
                    revoked.len()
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

fn run_session<W: Write, E: Write>(
    store: &StudioStore,
    args: &[String],
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    let Some(profile_id) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = writeln!(stderr, "error: missing <profile-id>");
        return 2;
    };
    let as_json = args[1..].iter().any(|a| a == "--json");
    if let Err(err) = store.load_profile(profile_id) {
        let _ = writeln!(stderr, "error: {err}");
        return 1;
    }
    match read_studio_session(store, profile_id) {
        Ok(entries) => {
            if as_json {
                let payload = JsonValue::Object(vec![
                    ("profile_id".into(), JsonValue::string(profile_id)),
                    (
                        "entries".into(),
                        JsonValue::Array(entries.iter().map(StudioSessionEntry::to_json).collect()),
                    ),
                ]);
                let _ = write!(stdout, "{}", payload.to_pretty_string());
            } else {
                let _ = write!(stdout, "{}", render_studio_session_tree(&entries));
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}
