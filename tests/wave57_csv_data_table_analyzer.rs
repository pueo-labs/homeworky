//! Wave 57 tests (Issue #28): Pure-Rust RFC-4180 CSV/TSV & Markdown table parser,
//! descriptive statistics, exact OLS linear regression, and `homeworky check --csv` CLI guards.

use std::fs;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::data_checks::{analyze_table, parse_delimited_table, parse_markdown_table};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w57-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

#[test]
fn csv_tsv_and_markdown_table_stats_and_ols_match_exact_textbook_values() {
    let csv = "\"trial,id\",temp_c,yield_g\n\
               \"t,1\",10,21\n\
               \"t\"\"2\"\"\",20,41\n\
               t3,30,61\n\
               t4,40,81\n";
    let table = parse_delimited_table(csv, ',').expect("parse csv");
    assert_eq!(table.rows.len(), 4);
    assert_eq!(table.rows[0][0], "t,1");
    assert_eq!(table.rows[1][0], "t\"2\"");

    let rep = analyze_table(&table, Some("temp_c"), Some("yield_g"));
    assert_eq!(rep.row_count, 4);
    assert_eq!(rep.columns.len(), 2);
    let temp = &rep.columns[0];
    assert!((temp.mean - 25.0).abs() < 1e-12);
    assert!((temp.median - 25.0).abs() < 1e-12);
    assert!((temp.min - 10.0).abs() < 1e-12);
    assert!((temp.max - 40.0).abs() < 1e-12);
    let sd = temp.sample_sd.expect("sd");
    // Sample variance of [10,20,30,40] is 500/3 => sd = sqrt(500/3).
    assert!((sd - (500.0_f64 / 3.0).sqrt()).abs() < 1e-10);

    let reg = rep.regression.as_ref().expect("ols");
    assert_eq!(reg.count, 4);
    assert!((reg.slope - 2.0).abs() < 1e-12);
    assert!((reg.intercept - 1.0).abs() < 1e-12);
    assert!((reg.pearson_r - 1.0).abs() < 1e-12);
    assert!((reg.r_squared - 1.0).abs() < 1e-12);

    // Markdown table + noisy data check.
    let md = "Intro line.\n\n| x | y |\n| ---: | ---: |\n| 1 | 2 |\n| 2 | 4 |\n| 3 | 5 |\n";
    let md_tbl = parse_markdown_table(md).expect("md table");
    let md_rep = analyze_table(&md_tbl, Some("x"), Some("y"));
    let md_fit = md_rep.regression.as_ref().expect("md ols");
    assert!((md_fit.slope - 1.5).abs() < 1e-12);
    assert!((md_fit.pearson_r - (3.0_f64 / (28.0_f64 / 3.0).sqrt())).abs() < 1e-10);

    assert!(parse_delimited_table("\"unclosed", ',').is_err());
}

fn call_cli(root: &std::path::Path, args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = std::iter::once("--data-dir".to_owned())
        .chain(std::iter::once(root.to_string_lossy().into_owned()))
        .chain(args.iter().map(|s| (*s).to_owned()))
        .collect();
    let mut stdin = BufReader::new(&b""[..]);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(&owned, &mut stdin, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

#[test]
fn cli_check_csv_and_tsv_work_end_to_end_and_guard_bad_inputs() {
    let root = temp_dir("cli");
    let csv_p = root.join("lab.csv");
    fs::write(&csv_p, "mass,vol\n2,4\n4,8\n6,12\n").expect("write");
    let tsv_p = root.join("lab.tsv");
    fs::write(&tsv_p, "x\ty\n1\t5\n3\t9\n").expect("write tsv");

    let csv_s = csv_p.to_string_lossy().into_owned();
    let tsv_s = tsv_p.to_string_lossy().into_owned();
    let (c1, out1, _) = call_cli(
        &root,
        &[
            "check", "--csv", &csv_s, "--x", "mass", "--y", "vol", "--json",
        ],
    );
    assert_eq!(c1, 0);
    let parsed1 = homeworky::json::parse(&out1).expect("parse json");
    let slope = parsed1
        .get("regression")
        .and_then(|r| r.get("slope"))
        .and_then(homeworky::json::JsonValue::as_f64)
        .unwrap_or(0.0);
    assert!((slope - 2.0).abs() < 1e-12, "{out1}");

    let (c2, out2, _) = call_cli(&root, &["check", "--csv", &tsv_s, "--x", "x", "--y", "y"]);
    assert_eq!(c2, 0);
    assert!(out2.contains("y = 2.0000*x + 3.0000"), "{out2}");

    // Bad flags & missing column error cleanly.
    assert_eq!(
        call_cli(&root, &["check", "--csv", &csv_s, "--x", "mass"]).0,
        2
    );
    assert_eq!(
        call_cli(
            &root,
            &["check", "--csv", &csv_s, "--x", "mass", "--y", "missing"]
        )
        .0,
        1
    );
    assert_eq!(
        call_cli(&root, &["check", "--csv", "no-such-file.csv"]).0,
        1
    );

    let _ = fs::remove_dir_all(&root);
}
