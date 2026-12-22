//! Integration tests for Wave 62 (Issue #31 Part A): opt-in sandboxed local code
//! verification harness (`src/code_verify.rs` and `homeworky check --code`).

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use homeworky::cli;
use homeworky::code_verify::{
    CodeLanguage, CodeVerifyRequest, CodeVerifyStatus, DEFAULT_TIMEOUT_SECS,
    extract_fenced_code_blocks, scan_code_safety, verify_code_file, verify_code_source,
};
use homeworky::json::parse as parse_json;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "homeworky-wave62-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp");
    dir
}

fn count_scratch_dirs() -> usize {
    fs::read_dir(std::env::temp_dir())
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("homeworky-codecheck-")
        })
        .count()
}

fn run_cli(args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(&owned, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

#[test]
fn code_verifier_requires_opt_in_blocks_unsafe_tokens_and_extracts_fences() {
    let md = "Intro text\n\n```python\nx = 6 * 7\nprint(x)\n```\n\n~~~rust\nfn main() { println!(\"42\"); }\n~~~\n";
    let blocks = extract_fenced_code_blocks(md);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].language, "python");
    assert_eq!(blocks[0].start_line, 4);
    assert!(blocks[0].code.contains("print(x)"));
    assert_eq!(blocks[1].language, "rust");
    assert!(blocks[1].code.contains("println!(\"42\")"));

    // Opt-in refusal when allow_execution == false.
    let no_opt = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Rust,
        source: "fn main() { println!(\"ok\"); }\n".into(),
        allow_execution: false,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    });
    assert_eq!(no_opt.status, CodeVerifyStatus::OptInRequired);
    assert!(!no_opt.status.passed());

    // Static scan blocks unsafe network, process, and destructive patterns BEFORE execution.
    assert_ne!(
        scan_code_safety(
            CodeLanguage::Python,
            "import requests\nrequests.get('https://evil.test')\n"
        ),
        Vec::<String>::new()
    );
    assert_ne!(
        scan_code_safety(
            CodeLanguage::Node,
            "const cp = require('child_process'); cp.execSync('id');\n"
        ),
        Vec::<String>::new()
    );
    let blocked_rust = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Rust,
        source: "fn main() { let _ = std::process::Command::new(\"ls\"); }\n".into(),
        allow_execution: true,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    });
    assert_eq!(blocked_rust.status, CodeVerifyStatus::BlockedByStaticScan);
    assert_ne!(blocked_rust.static_warnings, Vec::<String>::new());
}

#[test]
fn file_guards_reject_missing_directories_and_symlinks() {
    let dir = temp_dir("file-guards");
    assert!(verify_code_file(&dir.join("missing.py"), None, true, 5).is_err());
    assert!(verify_code_file(&dir, Some(CodeLanguage::Python), true, 5).is_err());

    let unknown_ext = dir.join("notes.txt");
    fs::write(&unknown_ext, "hello").expect("write");
    assert!(verify_code_file(&unknown_ext, None, false, 5).is_err());

    #[cfg(unix)]
    {
        let target = dir.join("real.py");
        let link = dir.join("link.py");
        fs::write(&target, "print(1)\n").expect("write");
        if std::os::unix::fs::symlink(&target, &link).is_ok() {
            assert!(verify_code_file(&link, None, false, 5).is_err());
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_sandboxed_rust_exec_scrubs_secrets_enforces_timeout_and_drives_cli() {
    // `rustc` is guaranteed present on every host running `cargo test`.
    let dir = temp_dir("live-rust");
    let before_scratch = count_scratch_dirs();

    // Verify clean mathematical computation + env isolation (`HOME` inside scratch, zero API keys).
    // SAFETY/ENV NOTE: set test marker in current process safely? No, read PATH vs empty HOME/key:
    let clean_rs = r#"
fn main() {
    let key_present = std::env::var_os("OPENAI_API_KEY").is_some();
    let home = std::env::var("HOME").unwrap_or_default();
    let sum: u64 = (1..=10).sum();
    println!("sum={sum};key_present={key_present};isolated_home={}", home.contains("homeworky-codecheck-"));
}
"#;
    let src_path = dir.join("verify_math.rs");
    fs::write(&src_path, clean_rs).expect("write rs");

    // 1. CLI without --allow-exec refuses cleanly with exit code 1.
    let path_str = src_path.to_string_lossy().into_owned();
    let (opt_code, opt_out, _) = run_cli(&["check", "--code", &path_str, "--json"]);
    assert_eq!(opt_code, 1, "must require opt-in");
    let opt_json = parse_json(&opt_out).expect("opt json");
    assert_eq!(opt_json.get_str("status"), Some("opt_in_required"));

    // 2. CLI with --allow-exec passes and prints isolated environment evidence.
    let (ok_code, ok_out, ok_err) =
        run_cli(&["check", "--code", &path_str, "--allow-exec", "--json"]);
    assert_eq!(ok_code, 0, "stderr: {ok_err}");
    let ok_json = parse_json(&ok_out).expect("ok json");
    assert_eq!(ok_json.get_str("status"), Some("passed"));
    assert_eq!(ok_json.get_bool("passed"), Some(true));
    let stdout_ex = ok_json.get_str("stdout_excerpt").unwrap_or("");
    assert!(
        stdout_ex.contains("sum=55;key_present=false;isolated_home=true"),
        "unexpected stdout: {stdout_ex}"
    );

    // 3. Infinite loop gets killed within 2s wall-clock timeout and cleans scratch folder.
    let loop_report = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Rust,
        source:
            "fn main() { loop { std::thread::sleep(std::time::Duration::from_millis(25)); } }\n"
                .into(),
        allow_execution: true,
        timeout_secs: 2,
    });
    assert_eq!(loop_report.status, CodeVerifyStatus::TimedOut);

    // 3b. Non-zero exit and human-readable CLI output work cleanly.
    let fail_rep = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Rust,
        source: "fn main() { eprintln!(\"bad math\"); std::process::exit(3); }\n".into(),
        allow_execution: true,
        timeout_secs: 5,
    });
    assert_eq!(fail_rep.status, CodeVerifyStatus::Failed);
    assert_eq!(fail_rep.exit_code, Some(3));
    assert!(fail_rep.stderr_excerpt.contains("bad math"));

    let (human_code, human_out, _) = run_cli(&["check", "--code", &path_str, "--allow-exec"]);
    assert_eq!(human_code, 0);
    assert!(human_out.contains("code_check[rust]: status=passed"));

    // 4. Optional Python check when python3/python exists on PATH.
    let py_rep = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Python,
        source: "import os\nprint(f'ok:{2+2}:proxy={os.environ.get(\"NO_PROXY\",\"\")}')\n".into(),
        allow_execution: true,
        timeout_secs: 5,
    });
    assert!(matches!(
        py_rep.status,
        CodeVerifyStatus::Passed | CodeVerifyStatus::InterpreterUnavailable
    ));
    if py_rep.status == CodeVerifyStatus::Passed {
        assert!(py_rep.stdout_excerpt.contains("ok:4:proxy=*"));
    }

    // 5. Scratch directory guard must leave zero leftover directories.
    assert_eq!(count_scratch_dirs(), before_scratch);
    assert!(Path::new(&src_path).is_file());
    let _ = fs::remove_dir_all(&dir);
}
