//! The `homeworky` command line entrypoint.

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdin = io::stdin();
    let mut stdin_lock = stdin.lock();
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    let code = homeworky::cli::run(&args, &mut stdin_lock, &mut stdout, &mut stderr);
    ExitCode::from(code)
}
