//! Entrypoint for `homeworky-gui` native desktop application (Windows, macOS, Linux).

use std::process::ExitCode;

use homeworky::retention::resolve_data_dir;
use homeworky_gui::{parse_launch_args, render_screenshots_to_dir, run_native_gui};

fn main() -> ExitCode {
    let args = match parse_launch_args(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        eprintln!(
            "usage: homeworky-gui [--data-dir <dir>] [--render-screenshots <out-dir>] [file...]"
        );
        return ExitCode::SUCCESS;
    }

    let data_dir = match resolve_data_dir(args.data_dir) {
        Ok(d) => d,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(out_dir) = args.screenshot_dir {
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

    match run_native_gui(data_dir, &args.files) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error launching native GUI: {err}");
            ExitCode::FAILURE
        }
    }
}
