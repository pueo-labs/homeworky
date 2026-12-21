//! Wave 47 regression suite:
//! - Exact scientific notation in `ExactRat::parse` (`1.5e-3`, `6.02E23`).
//! - Exact rational exponentiation (`^`, `**`) with mathematical unary and right-associative
//!   precedence (`-2^2 == -4`, `(-2)^2 == 4`, `2^3^2 == 512`, `2^-3 == 1/8`).
//! - Pure-Rust SI dimensional compatibility, exact unit conversions, `verify_quantity_dimensional`,
//!   and CLI `homeworky check --convert-from/--convert-to` & `--allow-si-convert`.

use std::io::Cursor;

use homeworky::checks::{
    ExactRat, are_dimensionally_compatible, convert_si_quantity, eval_exact_arithmetic,
    parse_si_unit, verify_equation_solution, verify_quantity_dimensional,
};
use homeworky::cli::run as run_cli;

#[test]
fn scientific_notation_and_exponent_precedence_evaluate_exactly() {
    assert_eq!(ExactRat::parse("1.5e-3"), ExactRat::new(3, 2000));
    assert_eq!(ExactRat::parse("-2.5E2"), ExactRat::new(-250, 1));
    assert_eq!(
        ExactRat::parse("6.02E23"),
        Some(ExactRat {
            num: 602_000_000_000_000_000_000_000,
            den: 1
        })
    );

    assert_eq!(eval_exact_arithmetic("-2^2"), ExactRat::new(-4, 1));
    assert_eq!(eval_exact_arithmetic("(-2)^2"), ExactRat::new(4, 1));
    assert_eq!(eval_exact_arithmetic("2^3^2"), ExactRat::new(512, 1));
    assert_eq!(eval_exact_arithmetic("2**-3"), ExactRat::new(1, 8));
    assert_eq!(
        eval_exact_arithmetic("1.5e-3 * 2^4"),
        ExactRat::new(24, 1000)
    );
    assert!(eval_exact_arithmetic("0^-1").is_none());

    let eq = verify_equation_solution("x^2 - 4 = 0", 'x', ExactRat::new(-2, 1).expect("rat"), &[]);
    assert!(eq.verified, "{}", eq.detail);
}

#[test]
fn si_dimensional_analysis_converts_and_rejects_incompatibles() {
    let joule = parse_si_unit("J").expect("J");
    let newton_m = parse_si_unit("N*m").expect("N*m");
    let base_j = parse_si_unit("kg*m^2/s^2").expect("kg*m^2/s^2");
    assert_eq!(joule.dimension, newton_m.dimension);
    assert_eq!(joule.dimension, base_j.dimension);
    assert_eq!(joule.canonical, "kg*m^2/s^2");

    assert_eq!(are_dimensionally_compatible("m/s^2", "m s^-2"), Some(true));
    assert_eq!(are_dimensionally_compatible("m/s", "m/s^2"), Some(false));
    assert_eq!(are_dimensionally_compatible("kg/(m*s^2)", "Pa"), Some(true));

    assert_eq!(
        convert_si_quantity(ExactRat::new(250, 1).expect("250"), "mL", "L"),
        ExactRat::new(1, 4)
    );
    assert_eq!(
        convert_si_quantity(ExactRat::new(245, 100).expect("2.45"), "g/cm^3", "kg/m^3"),
        ExactRat::new(2450, 1)
    );
    assert!(convert_si_quantity(ExactRat::new(5, 1).expect("5"), "m", "kg").is_none());

    let valid = verify_quantity_dimensional(
        "2.45",
        "g/cm^3",
        ExactRat::new(2450, 1).expect("2450"),
        "kg/m^3",
        Some(3),
    );
    assert!(valid.is_verified(), "{}", valid.detail);

    let wrong_dim = verify_quantity_dimensional(
        "2.45",
        "g/cm^2",
        ExactRat::new(2450, 1).expect("2450"),
        "kg/m^3",
        Some(3),
    );
    assert!(!wrong_dim.is_verified());
    assert!(!wrong_dim.dimension_ok);
}

#[test]
fn cli_check_supports_si_convert_and_allow_si_convert() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(
        &[
            "check".into(),
            "--value".into(),
            "2.45".into(),
            "--convert-from".into(),
            "g/cm^3".into(),
            "--convert-to".into(),
            "kg/m^3".into(),
            "--json".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let stdout = String::from_utf8_lossy(&out);
    assert!(stdout.contains("\"exact\": \"2450\""), "stdout: {stdout}");

    let mut q_out = Vec::new();
    let mut q_err = Vec::new();
    let q_code = run_cli(
        &[
            "check".into(),
            "--value".into(),
            "500".into(),
            "--unit".into(),
            "N*m".into(),
            "--expected".into(),
            "0.5".into(),
            "--expected-unit".into(),
            "kJ".into(),
            "--allow-si-convert".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut q_out,
        &mut q_err,
    );
    assert_eq!(q_code, 0, "stderr: {}", String::from_utf8_lossy(&q_err));
}
