//! Integration tests for Wave 62 (Issue #31 Part A): static local code
//! verification harness (`src/code_verify.rs` and `homeworky check --code`).

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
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
fn code_verifier_never_executes_blocks_unsafe_tokens_and_extracts_fences() {
    let md = "Intro text\n\n```python\nx = 6 * 7\nprint(x)\n```\n\n~~~rust\nfn main() { println!(\"42\"); }\n~~~\n";
    let blocks = extract_fenced_code_blocks(md);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].language, "python");
    assert_eq!(blocks[0].start_line, 4);
    assert!(blocks[0].code.contains("print(x)"));
    assert_eq!(blocks[1].language, "rust");
    assert!(blocks[1].code.contains("println!(\"42\")"));

    // A clean scan cannot establish that a program works.
    let no_opt = verify_code_source(&CodeVerifyRequest {
        language: CodeLanguage::Rust,
        source: "fn main() { println!(\"ok\"); }\n".into(),
        allow_execution: false,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    });
    assert_eq!(no_opt.status, CodeVerifyStatus::StaticOnly);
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
fn cli_and_library_never_execute_submitted_code() {
    let dir = temp_dir("static-only");
    let before = count_scratch_dirs();
    let src = dir.join("math.rs");
    let code = r#"fn main() { println!("synthetic-output-marker"); }"#;
    fs::write(&src, code).unwrap();
    let path = src.to_str().unwrap();
    for request in [false, true] {
        let mut args = vec!["check", "--code", path, "--json"];
        if request {
            args.extend(["--allow-exec", "--timeout-secs", "1"]);
        }
        let (exit, text, err) = run_cli(&args);
        assert_eq!(exit, 1, "{err}");
        assert!(!text.contains("synthetic-output-marker"));
        assert!(!text.contains(path));
        let receipt = parse_json(&text).unwrap();
        let expected = if request {
            "execution_unavailable"
        } else {
            "static_only"
        };
        assert_eq!(receipt.get_str("status"), Some(expected));
        assert_eq!(receipt.get_str("mode"), Some("static_only"));
        assert_eq!(receipt.get_str("scope"), Some("single_source"));
        assert_eq!(receipt.get_bool("execution_requested"), Some(request));
        for key in ["passed", "process_started", "execution_allowed"] {
            assert_eq!(receipt.get_bool(key), Some(false));
        }
        for key in ["runtime_budget_ms", "program_output_limit_bytes"] {
            assert_eq!(receipt.get_u64(key), Some(0));
        }
        let report = verify_code_file(&src, None, request, 1).unwrap();
        assert_eq!(report.source_bytes, code.len());
        assert_eq!(report.status.as_str(), expected);
        assert_eq!(report.exit_code, None);
        assert_eq!(report.stdout_excerpt, "");
    }
    let (exit, human, _) = run_cli(&["check", "--code", path, "--allow-exec"]);
    assert_eq!(exit, 1);
    assert!(human.contains("Execution refused"));
    assert_eq!(count_scratch_dirs(), before);
    assert_eq!(fs::read_to_string(src).unwrap(), code);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn unsupported_execution_refuses_all_languages_and_resource_requests() {
    for (language, source, flagged) in [
        (CodeLanguage::Python, "open('../synthetic.txt')", true),
        (CodeLanguage::Node, "require('node:net')", true),
        (CodeLanguage::Python, "import subprocess", true),
        (CodeLanguage::Rust, "fn main() { loop {} }", false),
        (CodeLanguage::Python, "print('x' * 100000)", false),
        (CodeLanguage::Node, "console.log(2 + 2)", false),
    ] {
        let report = verify_code_source(&CodeVerifyRequest {
            language,
            source: source.into(),
            allow_execution: true,
            timeout_secs: u64::MAX,
        });
        let expected = if flagged {
            CodeVerifyStatus::BlockedByStaticScan
        } else {
            CodeVerifyStatus::ExecutionUnavailable
        };
        assert_eq!(report.status, expected);
        assert!(!report.status.passed());
        assert!(report.exit_code.is_none());
        assert_eq!(report.stdout_excerpt, "");
        assert_eq!(report.elapsed_ms, 0);
    }
}
