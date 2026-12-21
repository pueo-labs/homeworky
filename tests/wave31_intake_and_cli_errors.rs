//! Wave 31 regression suite (Issues #20 and #21):
//! - Failed intake (missing `--file`, `--example`, `--attach`, or `--course`) leaves `work/`
//!   clean with zero orphan directories and zero `prune` refusals, and repeating with a valid
//!   file succeeds cleanly.
//! - Unknown jobs and missing input files name the job ID or path clearly without a doubled
//!   `I/O error: I/O error:` prefix.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::paths::DataDir;
use homeworky::retention::{now_epoch_secs, prune_dry_run};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w31-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn run_cli(data_dir: &DataDir, args: &[&str]) -> (u8, String, String) {
    let mut full: Vec<String> = vec![
        "--data-dir".into(),
        data_dir.root().to_string_lossy().into_owned(),
    ];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(&full, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn setup_profile_and_prompt(data: &DataDir) -> String {
    let (code, _, err) = run_cli(
        data,
        &[
            "profile",
            "set",
            "me",
            "--name",
            "Alex Rivera",
            "--level",
            "10th grade honors",
            "--language",
            "English",
        ],
    );
    assert_eq!(code, 0, "profile set stderr: {err}");
    let good_file = data.root().join("valid-prompt.md");
    fs::write(&good_file, "# Essay Prompt\n1. Explain photosynthesis.\n").expect("write good");
    good_file.to_string_lossy().into_owned()
}

#[test]
fn failed_intake_missing_inputs_leaves_work_clean_and_prune_refuses_nothing() {
    let data = temp_data_dir("failed-intake");
    let good_str = setup_profile_and_prompt(&data);

    let (code, _, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "o1",
            "--profile",
            "me",
            "--file",
            "missing-o1.md",
        ],
    );
    assert_eq!(code, 1);
    assert!(err.contains("cannot read --file 'missing-o1.md'"), "{err}");
    assert!(!err.contains("I/O error:"), "{err}");
    assert!(!data.work_root().join("o1").exists());

    let (code, _, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "o2",
            "--profile",
            "me",
            "--file",
            &good_str,
            "--example",
            "missing-example.md",
        ],
    );
    assert_eq!(code, 1);
    assert!(
        err.contains("cannot read --example 'missing-example.md'"),
        "{err}"
    );
    assert!(!data.work_root().join("o2").exists());

    let (code, _, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "o3",
            "--profile",
            "me",
            "--file",
            &good_str,
            "--attach",
            "missing-scan.pdf",
        ],
    );
    assert_eq!(code, 1);
    assert!(
        err.contains("cannot read --attach 'missing-scan.pdf'"),
        "{err}"
    );
    assert!(!data.work_root().join("o3").exists());

    let (code, _, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "o4",
            "--profile",
            "me",
            "--course",
            "no-such-class",
            "--file",
            &good_str,
        ],
    );
    assert_eq!(code, 1);
    assert!(err.contains("no-such-class"), "{err}");
    assert!(!data.work_root().join("o4").exists());

    let report = prune_dry_run(&data, now_epoch_secs(), None).expect("prune dry run");
    assert!(report.refused.is_empty(), "{:?}", report.refused);
    let (code, out, err) = run_cli(&data, &["prune"]);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains("refused:"), "{out}");

    // Rerunning with the same job ID and the valid file succeeds cleanly.
    let (code, out, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "o1",
            "--profile",
            "me",
            "--file",
            &good_str,
        ],
    );
    assert_eq!(code, 0, "rerun stderr: {err}");
    assert!(out.contains("Intake complete for job 'o1'"), "{out}");
    assert!(data.work_root().join("o1/meta.json").is_file());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn unknown_job_and_missing_files_report_clear_single_prefix_errors() {
    let data = temp_data_dir("cli-errors");
    let prompt_str = setup_profile_and_prompt(&data);

    let commands: &[&[&str]] = &[
        &[
            "run",
            "nojob",
            "--model",
            "x",
            "--local-url",
            "http://127.0.0.1:11434",
        ],
        &[
            "resume",
            "nojob",
            "--model",
            "x",
            "--local-url",
            "http://127.0.0.1:11434",
        ],
        &["retune", "nojob", "--feedback", "tighten"],
        &["quiz", "nojob"],
        &["plan", "--job", "nojob"],
        &["research", "--job", "nojob"],
        &["workflow", "nojob"],
        &["answer", "nojob", "--id", "Q1", "--value", "compose"],
        &["read", "nojob", "--script"],
    ];

    for args in commands {
        let (code, _, err) = run_cli(&data, args);
        assert_eq!(code, 1, "expected exit 1 for {args:?}, stderr: {err}");
        assert!(
            err.contains("job 'nojob' not found (see homeworky status)"),
            "missing job message for {args:?}: {err}"
        );
        assert!(
            !err.contains("I/O error: I/O error:"),
            "doubled I/O prefix for {args:?}: {err}"
        );
    }

    let (code, _, err) = run_cli(
        &data,
        &[
            "intake",
            "--job",
            "j1",
            "--profile",
            "me",
            "--file",
            &prompt_str,
        ],
    );
    assert_eq!(code, 0, "{err}");

    let (code, _, err) = run_cli(
        &data,
        &["research", "--job", "j1", "--reading", "no-reading.md"],
    );
    assert_eq!(code, 1);
    assert!(
        err.contains("cannot read --reading 'no-reading.md'"),
        "{err}"
    );

    let (code, _, err) = run_cli(
        &data,
        &["research", "--job", "j1", "--saved-web", "no-web.md"],
    );
    assert_eq!(code, 1);
    assert!(err.contains("cannot read --saved-web 'no-web.md'"), "{err}");

    let (code, _, err) = run_cli(
        &data,
        &["research", "--job", "j1", "--transcript", "no-tr.txt"],
    );
    assert_eq!(code, 1);
    assert!(
        err.contains("cannot read --transcript 'no-tr.txt'"),
        "{err}"
    );

    let (code, _, err) = run_cli(&data, &["course", "create", "c1", "--title", "Chem"]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run_cli(&data, &["course", "add-doc", "c1", "--file", "no-doc.md"]);
    assert_eq!(code, 1);
    assert!(err.contains("cannot read --file 'no-doc.md'"), "{err}");

    let _ = fs::remove_dir_all(data.root());
}
