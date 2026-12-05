//! The `homeworky` command line. Only `stages` and `--version` exist so far.

use std::process::ExitCode;

use homeworky::Stage;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("stages") => {
            for (index, stage) in Stage::ALL.iter().enumerate() {
                println!("{}. {stage}", index + 1);
            }
            ExitCode::SUCCESS
        }
        Some("--version" | "version") => {
            println!("homeworky {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "homeworky {}: docs-first skeleton",
                env!("CARGO_PKG_VERSION")
            );
            eprintln!("usage: homeworky stages | --version");
            ExitCode::from(2)
        }
    }
}
