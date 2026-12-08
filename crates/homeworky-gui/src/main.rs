//! Entrypoint for `homeworky-gui` native desktop application (Windows, macOS, Linux).

use std::path::PathBuf;
use std::process::ExitCode;

use homeworky::retention::resolve_data_dir;
use homeworky_gui::{render_screenshots_to_dir, run_native_gui};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir_override: Option<PathBuf> = None;
    let mut screenshot_dir: Option<PathBuf> = None;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--data-dir" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("error: missing value for --data-dir");
                    return ExitCode::from(2);
                };
                data_dir_override = Some(PathBuf::from(val));
                idx += 2;
            }
            "--render-screenshots" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("error: missing value for --render-screenshots <dir>");
                    return ExitCode::from(2);
                };
                screenshot_dir = Some(PathBuf::from(val));
                idx += 2;
            }
            "--help" | "-h" => {
                eprintln!(
                    "usage: homeworky-gui [--data-dir <dir>] [--render-screenshots <out-dir>]"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
    }

    let data_dir = match resolve_data_dir(data_dir_override) {
        Ok(d) => d,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(out_dir) = screenshot_dir {
        match render_screenshots_to_dir(&data_dir, &out_dir) {
            Ok(paths) => {
                for p in paths {
                    println!("Rendered screenshot: {}", p.display());
                }
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("error rendering screenshots: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    match run_native_gui(data_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error launching native GUI: {err}");
            ExitCode::FAILURE
        }
    }
}
