//! Integration tests for Wave 68: exact Student-t CDF/quantiles, Spearman rank
//! correlation with ties, OLS slope SE / t / p / 95% CI, and Welch's t-test + Hedges' g.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use homeworky::cli;
use homeworky::data_checks::{
    ParsedTable, analyze_table_full, compare_table_columns_welch, spearman_rank_correlation,
    student_t_crit_95, student_t_two_sided_p, welch_two_sample_t_test,
};
use homeworky::json::parse as parse_json;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "homeworky-wave68-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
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
fn student_t_closed_form_identities_and_critical_values_match() {
    assert_eq!(student_t_two_sided_p(-1.0, 5.0), None);
    assert_eq!(student_t_two_sided_p(1.0, 0.0), None);
    assert_eq!(student_t_crit_95(0.0), None);

    // df = 1 (Cauchy): p(|t|) = 1 - (2/pi) * atan(|t|).
    let p_df1 = student_t_two_sided_p(1.0, 1.0).expect("df=1");
    assert!((p_df1 - 0.5).abs() < 1e-10, "p_df1={p_df1}");

    let p_df1_hi = student_t_two_sided_p(12.706_204_736_432_095, 1.0).expect("df=1 crit");
    assert!((p_df1_hi - 0.05).abs() < 1e-9, "p={p_df1_hi}");

    // df = 2: exact closed form 1 - |t| / sqrt(2 + t^2).
    let t2: f64 = 1.885_618_083_164_126_7;
    let exact_p2 = 1.0 - t2 / (2.0 + t2 * t2).sqrt();
    let p_df2 = student_t_two_sided_p(t2, 2.0).expect("df=2");
    assert!((p_df2 - exact_p2).abs() < 1e-10);

    // df = 10: t_{0.975, 10} == 2.2281388519630385.
    let crit10 = student_t_crit_95(10.0).expect("crit10");
    assert!((crit10 - 2.228_138_852).abs() < 1e-7, "crit10={crit10}");
    let p10 = student_t_two_sided_p(crit10, 10.0).expect("p10");
    assert!((p10 - 0.05).abs() < 1e-9);
}

#[test]
fn spearman_ols_ci_and_welch_t_test_work_across_api_and_cli() {
    // Strictly monotone cubic relationship: Pearson < 1.0, Spearman rho == 1.0.
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let ys_cubic = [1.0, 8.0, 27.0, 64.0, 125.0];
    let rho = spearman_rank_correlation(&xs, &ys_cubic).expect("spearman");
    assert!((rho - 1.0).abs() < 1e-12, "rho={rho}");

    // Tie handling in Spearman: [1, 2, 2, 4] ranks as [1, 2.5, 2.5, 4].
    let tie_x = [10.0, 20.0, 20.0, 40.0];
    let tie_y = [1.0, 2.0, 3.0, 4.0];
    let tie_rho = spearman_rank_correlation(&tie_x, &tie_y).expect("tie rho");
    assert!(tie_rho > 0.9 && tie_rho < 1.0, "tie_rho={tie_rho}");

    // Welch two-sample t-test + Hedges' g on unequal-variance samples.
    let ctrl = [10.0, 12.0, 11.0, 13.0, 9.0, 11.0];
    let trt = [18.0, 24.0, 16.0, 22.0, 28.0, 20.0];
    let wt = welch_two_sample_t_test("control", &ctrl, "treated", &trt).expect("welch");
    assert!(wt.mean_diff < 0.0);
    assert!(wt.t_stat < -3.0);
    assert!(wt.p_value < 0.01);
    assert!(wt.hedges_g < -1.5);

    let table = ParsedTable {
        headers: vec!["x".into(), "y".into(), "control".into(), "treated".into()],
        rows: vec![
            vec!["1".into(), "2.1".into(), "10".into(), "18".into()],
            vec!["2".into(), "3.9".into(), "12".into(), "24".into()],
            vec!["3".into(), "6.2".into(), "11".into(), "16".into()],
            vec!["4".into(), "7.8".into(), "13".into(), "22".into()],
            vec!["5".into(), "10.3".into(), "9".into(), "28".into()],
        ],
    };
    let full = analyze_table_full(
        &table,
        Some("x"),
        Some("y"),
        Some("control"),
        Some("treated"),
    );
    let reg = full.regression.as_ref().expect("ols");
    assert!(reg.slope_se.is_some_and(|se| se > 0.0));
    assert!(reg.slope_t_stat.is_some_and(|t| t > 10.0));
    assert!(reg.slope_p_value.is_some_and(|p| p < 0.005));
    let (ci_lo, ci_hi) = reg.slope_ci95.expect("ci95");
    assert!(ci_lo < reg.slope && reg.slope < ci_hi);
    assert!(full.welch_test.is_some());
    assert!(compare_table_columns_welch(&table, "control", "missing").is_none());

    // CLI `--csv --welch-a --welch-b --json` check.
    let dir = temp_dir("cli-welch");
    let csv = dir.join("lab.csv");
    fs::write(
        &csv,
        "x,y,ctrl,trt\n1,2.1,10,18\n2,3.9,12,24\n3,6.2,11,16\n4,7.8,13,22\n5,10.3,9,28\n",
    )
    .expect("write csv");
    let csv_str = csv.to_string_lossy().into_owned();
    let (code, out, err) = run_cli(&[
        "check",
        "--csv",
        &csv_str,
        "--x",
        "x",
        "--y",
        "y",
        "--welch-a",
        "ctrl",
        "--welch-b",
        "trt",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    let val = parse_json(&out).expect("json");
    assert!(val.get("regression").is_some());
    assert!(val.get("welch_test").is_some());

    let _ = fs::remove_dir_all(&dir);
}
