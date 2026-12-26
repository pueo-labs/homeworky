//! Entrypoint for the `homeworky-mcp` server binary.
//!
//! Defaults to MCP `stdio` transport; pass `--http 127.0.0.1:<port>` for loopback
//! Streamable HTTP. All logs go strictly to `stderr`.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use homeworky::retention::resolve_data_dir;
use homeworky_mcp::{serve_checks_only, serve_http_loopback, serve_stdio};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir_override: Option<PathBuf> = None;
    let mut http_addr: Option<SocketAddr> = None;
    let mut checks_only = false;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--checks-only" => {
                checks_only = true;
                idx += 1;
            }
            "--version" | "-V" => {
                println!("homeworky-mcp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--data-dir" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("error: missing value for --data-dir");
                    return ExitCode::from(2);
                };
                data_dir_override = Some(PathBuf::from(val));
                idx += 2;
            }
            "--http" => {
                let Some(val) = args.get(idx + 1) else {
                    eprintln!("error: missing value for --http <127.0.0.1:port>");
                    return ExitCode::from(2);
                };
                match val.parse::<SocketAddr>() {
                    Ok(addr) => http_addr = Some(addr),
                    Err(err) => {
                        eprintln!("error: invalid --http address '{val}': {err}");
                        return ExitCode::from(2);
                    }
                }
                idx += 2;
            }
            "--help" | "-h" => {
                eprintln!(
                    "usage: homeworky-mcp [--version] [--checks-only | --data-dir <dir>] [--http <127.0.0.1:port>]\n\
                     Defaults to MCP 2026-07-28 stdio transport. Logs go strictly to stderr."
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
    }

    if checks_only {
        if http_addr.is_some() || data_dir_override.is_some() {
            eprintln!("error: --checks-only requires stdio and no data directory");
            return ExitCode::from(2);
        }
        return match serve_checks_only().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    let data_dir = match resolve_data_dir(data_dir_override) {
        Ok(d) => d,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let res = if let Some(addr) = http_addr {
        serve_http_loopback(data_dir, addr).await
    } else {
        serve_stdio(data_dir).await
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
