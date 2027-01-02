//! Formulas in a draft are recomputed by the harness check, the command line and read-aloud.

use homeworky::cli::run;
use homeworky::harness::{verify_inline_arithmetic_in_text, verify_inline_si_conversions_in_text};
use homeworky::read_aloud::{ReadSlice, build_read_aloud_script};

#[test]
fn harness_check_covers_formulas_and_plain_products() {
    let (checked, wrong) = verify_inline_arithmetic_in_text("So $3(-16) + 5 = -43$.");
    assert_eq!((checked, wrong), (1, vec![]));
    let (checked, wrong) = verify_inline_arithmetic_in_text("So $3(-16) + 5 = -42$.");
    assert_eq!((checked, wrong.len()), (1, 1));

    // The same work without dollar signs.
    let (checked, wrong) = verify_inline_arithmetic_in_text("So 3(-16) + 5 = -43 here.");
    assert_eq!((checked, wrong), (1, vec![]));
    let (checked, wrong) = verify_inline_arithmetic_in_text("So 3(-16) + 5 = -42 here.");
    assert_eq!((checked, wrong.len()), (1, 1));
}

#[test]
fn part_of_an_expression_is_never_checked_as_the_whole() {
    for text in [
        "$2 + 3 * 4 = 14 = 14$",
        "y = x + 3 * 2 = 7 when x is 1",
        "$x + 3 \\times 2 = 7$",
    ] {
        let (_, wrong) = verify_inline_arithmetic_in_text(text);
        assert_eq!(wrong, Vec::<String>::new(), "{text}");
    }
    let (_, wrong) = verify_inline_si_conversions_in_text(r"$500 \text{ g} = 0.5 \text{ kg}$");
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn check_formulas_command_reports_both_lists() {
    let dir = std::env::temp_dir().join(format!("homeworky-formulas-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let check = |text: &str, json: bool| {
        let path = dir.join("draft.md");
        std::fs::write(&path, text).expect("write");
        let mut args = vec![
            "check".to_owned(),
            "--formulas".to_owned(),
            path.to_string_lossy().into_owned(),
        ];
        if json {
            args.push("--json".to_owned());
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, &mut std::io::empty(), &mut out, &mut err);
        (code, String::from_utf8(out).expect("utf-8"))
    };
    let (code, out) = check("$2(3) = 7$ and $y = 2x$", false);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("the left side works out to 6"), "{out}");
    assert!(
        out.contains("not checked (has a variable): y = 2x"),
        "{out}"
    );
    let (code, out) = check("$2(3) = 6$", true);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"checked\""), "{out}");
    let chain = "$E = mc^2 = 2(3)^2 = 18$";
    let (code, out) = check(chain, false);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("partly checked (has a variable): E = mc² = 2(3)² = 18"),
        "{out}"
    );
    let (_, out) = check(chain, true);
    assert!(out.contains("\"partly_checked\": ["), "{out}");
    // A cut-off decimal is a note, so the command still succeeds.
    let cut = r"$\frac{2}{3} = 0.66$";
    let (code, out) = check(cut, false);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("- Rounding: `2/3 = 0.66`: rounds to 0.67"),
        "{out}"
    );
    let (_, out) = check(cut, true);
    assert!(out.contains("\"rounding\": ["), "{out}");
    let (code, out) = check("It costs $5 and $10.", false);
    assert_eq!(code, 0);
    assert!(out.contains("No equations"), "{out}");
    std::fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn read_aloud_says_formulas_in_words() {
    let script = build_read_aloud_script(
        "Solve $x^2 + 2 = 6$ for $5.\n<details><summary>Show answer</summary>$\\frac{a+b}{c}$</details>",
        ReadSlice::FullGuide,
    );
    assert_eq!(script[0].text, "Solve x squared plus 2 equals 6 for $5.");
    assert!(
        script
            .last()
            .expect("answer")
            .text
            .contains("the fraction a plus b, over c, end fraction"),
        "{script:?}"
    );
}
