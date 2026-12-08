//! Entrypoint for `homeworky-tui`.

use std::path::PathBuf;
use std::process::ExitCode;

use homeworky::retention::resolve_data_dir;
use homeworky_tui::run_tui;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir_override: Option<PathBuf> = None;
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
            "--help" | "-h" => {
                eprintln!("usage: homeworky-tui [--data-dir <dir>]");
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
    match run_tui(&data_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
