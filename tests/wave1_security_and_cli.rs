//! Wave 1 security boundary, parser edge-case, and CLI regression tests.

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::helpers::{
    CitationStyle, detect_citation_styles, detect_header_slots, detect_output_mode,
    extract_length_bounds, extract_numbered_tasks,
};
use homeworky::json::{self, JsonValue};
use homeworky::paths::{DataDir, default_data_dir, normalize_lexical};
use homeworky::profile::{EducationLevel, Profile, ProfileStore};
use homeworky::retention::{Config, JobMeta, SECS_PER_DAY, prune_dry_run};
use homeworky::schema::{OutputMode, Requirements, SlotStatus};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-sec-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

#[test]
fn json_edge_cases_escapes_numbers_and_accessors() {
    let raw = r#"{"a": -12.5e+2, "b": "\b\f\r\t\/", "c": [], "d": {}, "e": false, "a": 7}"#;
    let val = json::parse(raw).expect("parse edge cases");
    // Duplicate key uses last value.
    assert_eq!(val.get("a").and_then(JsonValue::as_i64), Some(7));
    assert_eq!(val.get("a").and_then(JsonValue::as_f64), Some(7.0));
    assert_eq!(val.get_bool("e"), Some(false));
    assert_eq!(val.get_array("c").map(<[JsonValue]>::len), Some(0));
    assert_eq!(val.get_str("b"), Some("\u{0008}\u{000C}\r\t/"));

    // Control characters serialize cleanly and round-trip.
    let ctrl = JsonValue::string("\x01\x08\x0c\n\r\t");
    let encoded = ctrl.to_compact_string();
    assert_eq!(json::parse(&encoded).expect("round-trip ctrl"), ctrl);

    // Non-finite floats serialize safely as null.
    assert_eq!(JsonValue::f64(f64::NAN), JsonValue::Null);
    assert_eq!(JsonValue::f64(f64::INFINITY), JsonValue::Null);

    // Rejects malformed inputs cleanly with readable errors.
    for bad in [
        "nul",
        "tru",
        "fals",
        "[1 2]",
        "{1: 2}",
        r#"{"a" 1}"#,
        r#""\x20""#,
        r#""\u123""#,
        r#""\uZZZZ""#,
        r#""\uD800\u0041""#,
        "1.",
        "1e",
        "-",
    ] {
        let err = json::parse(bad).expect_err(&format!("must fail: {bad}"));
        assert!(err.to_string().contains("JSON parse error"));
    }
}

#[test]
fn helpers_cover_both_mode_between_range_and_citation_variants() {
    let mixed = "Complete the worksheet blanks (____) and write an essay between 400 and 600 words.\nQ1: Define osmosis.\nProblem 2: Solve x = 5.\n- [ ] Optional: sketch diagram.\n";
    assert_eq!(detect_output_mode(mixed), Some(OutputMode::Both));
    let bounds = extract_length_bounds(mixed);
    assert_eq!(bounds.word_min, Some(400));
    assert_eq!(bounds.word_max, Some(600));
    let tasks = extract_numbered_tasks(mixed);
    assert_eq!(tasks.len(), 3);
    assert!(!tasks[2].required);

    let bounds2 = extract_length_bounds("Minimum 2 pages, maximum 4 pages. At least 600 words.");
    assert_eq!(bounds2.page_min, Some(2));
    assert_eq!(bounds2.page_max, Some(4));
    assert_eq!(bounds2.word_min, Some(600));

    assert_eq!(
        detect_citation_styles("Use Chicago and Harvard style."),
        vec![CitationStyle::Chicago, CitationStyle::Harvard]
    );
    assert_eq!(
        detect_citation_styles("Turabian notes."),
        vec![CitationStyle::Turabian]
    );
    assert_eq!(
        detect_citation_styles("As argued by the author (Lowry 42)."),
        vec![CitationStyle::Mla]
    );

    let slots = detect_header_slots("Course: Bio\nInstructor: Dr. Chen\nFormat: MM/DD/YYYY");
    assert!(slots.has_course_slot());
    assert!(slots.has_instructor_slot());
    assert_eq!(slots.detected_date_format.as_deref(), Some("MM/DD/YYYY"));
}

#[test]
fn prune_handles_corrupt_meta_invalid_dir_and_symlinks() {
    let (root, data) = temp_dir("prune-sec");
    data.ensure_base_dirs().expect("base dirs");

    // 1. Corrupt meta.json is recorded in refused and does not abort scan.
    let bad_job = data.job("corrupt-job").expect("job");
    bad_job.create_work_tree().expect("work tree");
    fs::write(bad_job.meta_path(), "{not json").expect("write corrupt meta");

    // 2. Invalid job directory name (starts with dot or hyphen) is refused.
    let bad_dir = data.work_root().join("-illegal");
    fs::create_dir_all(&bad_dir).expect("create bad dir");

    // 3. Valid old job still gets reported properly alongside refusals.
    let old_job = data.job("valid-old").expect("job");
    old_job.create_work_tree().expect("work tree");
    JobMeta::new("valid-old", 10 * SECS_PER_DAY)
        .write_to_job(&old_job)
        .expect("write meta");

    // 4. On Unix (and Windows if permitted), verify symlink escape out of work/ is refused.
    let escape_target = data.output_root().join("precious");
    fs::create_dir_all(&escape_target).expect("create output target");
    let link_path = data.work_root().join("escape-link");
    #[cfg(unix)]
    let symlink_created = std::os::unix::fs::symlink(&escape_target, &link_path).is_ok();
    #[cfg(windows)]
    let symlink_created = std::os::windows::fs::symlink_dir(&escape_target, &link_path).is_ok();

    let report = prune_dry_run(&data, 250 * SECS_PER_DAY, None).expect("dry run succeeds");
    assert_eq!(report.would_prune.len(), 1);
    assert_eq!(report.would_prune[0].job_id, "valid-old");
    assert!(report.refused.len() >= 2);
    if symlink_created {
        assert!(
            report.refused.iter().any(|r| r.path == link_path),
            "symlink escaping work/ must be refused"
        );
    }
    assert!(escape_target.is_dir());

    // Config save and reload.
    let cfg = Config {
        retention_days: 90,
        ..Config::default()
    };
    cfg.save(&data).expect("save config");
    let loaded = Config::load_or_default(&data).expect("load config");
    assert_eq!(loaded.retention_days, 90);

    let _ = fs::remove_dir_all(&root);
}

fn run_cli(args: &[&str], input: &str) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut stdin = Cursor::new(input.as_bytes());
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
fn cli_handles_help_version_profiles_and_error_branches() {
    let (root, data) = temp_dir("cli-full");
    let dd = root.to_string_lossy().into_owned();

    let (code, out, _) = run_cli(&["--version"], "");
    assert_eq!(code, 0);
    assert!(out.starts_with("homeworky "));

    let (code, out, _) = run_cli(&["--help"], "");
    assert_eq!(code, 0);
    assert!(out.contains("Commands:"));

    let (code, _, err) = run_cli(&["unknown-cmd"], "");
    assert_eq!(code, 2);
    assert!(err.contains("usage:"));

    let (code, out, _) = run_cli(&[&format!("--data-dir={dd}"), "profile", "list"], "");
    assert_eq!(code, 0);
    assert!(out.contains("No profiles found"));

    let (code, _, _) = run_cli(
        &[
            "--data-dir",
            &dd,
            "profile",
            "set",
            "doc",
            "--name",
            "Dr. Kim",
            "--level",
            "phd",
            "--language",
            "en",
            "--locale",
            "en-US",
            "--culture",
            "US",
        ],
        "",
    );
    assert_eq!(code, 0);

    let (code, out, _) = run_cli(&["--data-dir", &dd, "profile", "advance", "doc"], "");
    assert_eq!(code, 0);
    assert!(out.contains("no automatic next level"));

    ProfileStore::new(&data)
        .save(&Profile {
            id: "senior".into(),
            name: "Taylor".into(),
            level: EducationLevel::Grade(12),
            language: "en".into(),
            locale: "en-GB".into(),
            culture: "UK".into(),
            course: None,
            ..Profile::default()
        })
        .expect("save senior");
    let (code, out, _) = run_cli(
        &["--data-dir", &dd, "profile", "advance", "senior", "--yes"],
        "",
    );
    assert_eq!(code, 0);
    assert!(out.contains("undergraduate"));

    assert_eq!(run_cli(&["--data-dir", &dd, "profile", "show"], "").0, 2);
    assert_eq!(
        run_cli(&["--data-dir", &dd, "profile", "show", "missing"], "").0,
        1
    );
    assert_eq!(
        run_cli(
            &["--data-dir", &dd, "profile", "set", "x", "--bad", "1"],
            ""
        )
        .0,
        2
    );
    assert_eq!(run_cli(&["--data-dir", &dd, "intake", "--bad"], "").0, 2);
    assert_eq!(
        run_cli(&["--data-dir", &dd, "prune", "--days", "abc"], "").0,
        2
    );
    assert_eq!(
        run_cli(&["--data-dir", &dd, "prune", "--days", "30"], "").0,
        0
    );
    assert_eq!(run_cli(&["--data-dir", &dd, "pin"], "").0, 2);
    assert_eq!(run_cli(&["--data-dir", &dd, "pin", "no-such-job"], "").0, 1);
    assert_eq!(run_cli(&["--data-dir", &dd, "answer"], "").0, 2);

    assert!(!default_data_dir().as_os_str().is_empty());
    assert_eq!(
        normalize_lexical(std::path::Path::new("a/b/../c")),
        PathBuf::from("a/c")
    );
    assert_eq!(
        SlotStatus::parse("inferred").expect("inferred"),
        SlotStatus::Inferred
    );
    assert!(SlotStatus::parse("bogus").is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_intake_with_attachments_links_and_answer() {
    let (root, data) = temp_dir("cli-intake-answer");
    let dd = root.to_string_lossy().into_owned();
    ProfileStore::new(&data)
        .save(&Profile {
            id: "doc".into(),
            name: "Dr. Kim".into(),
            level: EducationLevel::Phd,
            language: "en".into(),
            locale: "en-US".into(),
            culture: "US".into(),
            course: None,
            ..Profile::default()
        })
        .expect("save doc");

    let prompt_file = root.join("prompt.txt");
    let scan_file = root.join("scan.pdf");
    fs::write(&prompt_file, "Discuss local transit.").expect("write prompt");
    fs::write(&scan_file, b"%PDF-1.4").expect("write pdf");
    let prompt_str = prompt_file.to_string_lossy().into_owned();
    let scan_str = scan_file.to_string_lossy().into_owned();

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            &dd,
            "intake",
            "--job",
            "transit-1",
            "--profile",
            "doc",
            "--file",
            &prompt_str,
            "--attach",
            &scan_str,
            "--link",
            "https://example.org/transit",
            "--date",
            "2026-12-10",
            "--level",
            "masters",
        ],
        "",
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("open_questions:"));

    let reqs =
        Requirements::read_from_file(&data.job("transit-1").expect("job").requirements_path())
            .expect("read reqs");
    let mode_q = reqs
        .open_gaps
        .iter()
        .find(|g| g.field == "output_mode")
        .expect("mode gap");
    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            &dd,
            "answer",
            "transit-1",
            "--id",
            &mode_q.id,
            "--value",
            "compose",
        ],
        "",
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("Recorded answer"));

    let _ = fs::remove_dir_all(&root);
}
