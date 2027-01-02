//! One test for each defect that an outside review of about 300 formulas found.
//!
//! Every test lists all of its failing cases at once, so a change in the rules shows its full
//! effect.

use super::recompute::recompute_markdown;
use super::*;

fn show(source: &str) -> String {
    parse_math(source).map_or_else(|e| format!("error: {e}"), |m| m.to_unicode())
}

fn say(source: &str) -> String {
    parse_math(source).map_or_else(|e| format!("error: {e}"), |m| m.to_speech())
}

#[track_caller]
fn same(render: impl Fn(&str) -> String, cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(source, want)| render(source) != *want)
        .map(|(source, want)| format!("{source}\n   got  {}\n   want {want}", render(source)))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// What the report says about one document: `wrong`, `partly`, `checked` or `not checked`.
fn verdict(md: &str) -> String {
    let report = recompute_markdown(md);
    let text = report.to_markdown().unwrap_or_default();
    if !report.mismatches.is_empty() {
        "wrong"
    } else if text.contains("Partly checked") {
        "partly"
    } else if report.checked > 0 {
        "checked"
    } else {
        "not checked"
    }
    .to_owned()
}

#[track_caller]
fn verdicts(want: &str, cases: &[&str]) {
    let cases: Vec<(&str, &str)> = cases.iter().map(|c| (*c, want)).collect();
    same(verdict, &cases);
}

#[test]
fn item_01_a_root_index_never_reads_as_a_power() {
    same(
        show,
        &[
            (r"2\sqrt[5]{x}", "2(⁵√(x))"),
            (r"x\sqrt[n]{y}", "x(ⁿ√(y))"),
            (r"(a+b)\sqrt[5]{x}", "(a + b)(⁵√(x))"),
            (r"x\frac{\sqrt[5]{y}}{2}", "x(⁵√(y)/2)"),
            (r"x\boxed{\sqrt[5]{y}}", "x(⁵√(y))"),
            (r"2{}^{14}\text{C}", "2 ¹⁴C"),
            (r"\sqrt[5]{x}", "⁵√(x)"),
            (r"2 \cdot \sqrt[5]{x}", "2 · ⁵√(x)"),
            (r"2\sqrt[3]{x}", "2∛(x)"),
        ],
    );
}

#[test]
fn item_02_limits_stay_on_their_operator() {
    for (with, without) in [
        (r"\sum\limits_{i=1}^{n} i", r"\sum_{i=1}^{n} i"),
        (r"\int\limits_0^1 x", r"\int_0^1 x"),
        (r"\lim\limits_{x \to 0} x", r"\lim_{x \to 0} x"),
        (r"\displaystyle\sum\nolimits_{k} k", r"\sum_{k} k"),
        (r"x\!^2", "x^2"),
    ] {
        assert_eq!(parse_math(with), parse_math(without), "{with}");
    }
}

#[test]
fn item_03_a_minus_inside_a_species_is_a_bond() {
    same(
        show,
        &[
            (r"\ce{CH3-CH3}", "CH₃-CH₃"),
            (r"\ce{H-Cl}", "H-Cl"),
            (r"\ce{CH3-(CH2)4-CH3}", "CH₃-(CH₂)₄-CH₃"),
            (r"\ce{Cl-}", "Cl⁻"),
            (r"\ce{Na+ + Cl- -> NaCl}", "Na⁺ + Cl⁻ → NaCl"),
            (r"\ce{Cl-(aq) + Ag+(aq)}", "Cl⁻(aq) + Ag⁺(aq)"),
            (r"\ce{[AgCl2]-}", "[AgCl₂]⁻"),
            (r"\ce{(NH4+)2}", "(NH₄⁺)₂"),
        ],
    );
    // A charge written the wrong way round, or a plus without spaces, can be read two ways.
    for source in [r"\ce{Fe+3}", r"\ce{SO4-2}", r"\ce{H2+O2}"] {
        assert!(parse_math(source).is_err(), "{source}");
    }
    assert_eq!(say(r"\ce{H-Cl}"), "H single bond Cl");
}

#[test]
fn item_04_wrong_percents_and_mixed_units_are_not_confirmed() {
    verdicts(
        "wrong",
        &[
            r"$5\% \times 200 = 1000$",
            r"$100 \times 20\% = 2000$",
            r"$\frac{3}{4} = 0.75\%$",
            r"$\frac{3}{5} \times 100 = 61\%$",
            r"$5\text{ km} + 300\text{ m} = 305$",
            r"$5\text{ km} + 300\text{ m} = 305\text{ m}$",
        ],
    );
    verdicts(
        "not checked",
        &[
            r"$200 - 20\% = 180$",
            r"$200 - 20\% = 160$",
            r"$5\text{ ft} + 6\text{ in} = 11$",
            r"$5\text{ apples} + 3\text{ pears} = 8$",
            r"$5\text{ ft} \times 3 = 15\text{ in}$",
        ],
    );
    verdicts(
        "checked",
        &[
            r"$5\% \times 200 = 10$",
            r"$\frac{3}{5} \times 100 = 60\%$",
            r"$\frac{3}{5} \times 100\% = 60\%$",
            r"$100\% - 25\% = 75\%$",
            r"$200(1 - 20\%) = 160$",
            r"$\frac{2}{3} \approx 67\%$",
            r"$\frac{1}{3} = 33.3\%$",
            r"$\frac{3}{4} = 0.75 = 75\%$",
            r"$5\text{ km} + 300\text{ m} = 5300\text{ m}$",
            r"$3\text{ in} \times 4\text{ in} = 12\text{ in}^2$",
            r"$60\text{ mi/h} \times 2\text{ h} = 120\text{ mi}$",
        ],
    );
}

#[test]
fn item_04_a_percent_result_is_shown_as_a_percent() {
    let report = recompute_markdown(r"$\frac{3}{4} = 85\%$");
    assert!(
        report.mismatches[0].contains("works out to 75%"),
        "{report:?}"
    );
}

#[test]
fn item_05_right_answers_in_another_form_are_not_flagged() {
    verdicts(
        "checked",
        &[
            r"$3/4 = 75 \text{ percent}$",
            r"$5 \times 1{,}000{,}000 = 5 \text{ million}$",
            r"$12 \times 3 = 3 \text{ dozen}$",
            r"$2.5 \times 1000 = 2.5 \text{ thousand}$",
            r"$3 \text{ tens} + 4 \text{ ones} = 34$",
        ],
    );
    verdicts(
        "not checked",
        &[
            r"$1/4 = 25 \text{ cents}$",
            r"$2/3 = 67 \text{ cents}$",
            r"$1/4 = 15 \text{ minutes}$",
            r"$0{,}125 \cdot 8 = 1$",
            r"$1.000 + 500 = 1.500$",
            r"$1.234,56 + 1 = 1.235,56$",
            r"$1{,}250 \cdot 2 = 2{,}5$",
        ],
    );
    verdicts(
        "wrong",
        &[
            r"$5 \times 1{,}000{,}000 = 6 \text{ million}$",
            r"$1{,}000 + 500 = 1{,}600$",
            r"$5 \times 3 = 16 \text{ cm}$",
        ],
    );
}

#[test]
fn item_06_speech_says_where_a_group_ends() {
    same(
        say,
        &[
            ("a_{n+1}", "a sub n plus 1, end sub"),
            ("a_n+1", "a sub n plus 1"),
            ("x_{y^2}", "x sub y squared, end sub"),
            ("x_y^2", "x sub y squared"),
            ("x^{y^2}", "x to the power y squared, end power"),
            (r"\sqrt{2^2}", "the square root of 2 squared, end root"),
            (r"\sqrt{2}^2", "the square root of 2, end root squared"),
            (
                r"\frac{x}{y^2}",
                "the fraction x, over y squared, end fraction",
            ),
            (r"\bar{x+y}", "bar over x plus y, end bar"),
            ("x_1", "x sub 1"),
        ],
    );
    let power_of_fraction = say(r"{\frac{x}{y}}^2");
    assert!(
        power_of_fraction.ends_with("parenthesis squared"),
        "{power_of_fraction}"
    );
}

#[test]
fn item_07_every_symbol_has_words() {
    same(
        say,
        &[
            (
                r"\begin{vmatrix} a & b \\ c & d \end{vmatrix}",
                "determinant, row 1, a, b; row 2, c, d, end",
            ),
            (
                r"\lim_{x \to 0^+} x",
                "the limit as x approaches 0 from the right of x",
            ),
            (
                r"\lim_{x \to a^-} x",
                "the limit as x approaches a from the left of x",
            ),
            (r"x \to 0^+", "x goes to 0 from the right"),
            (r"\text{Na}^+", "Na plus charge"),
            (r"\ce{CO3^2-}", "CO sub 3 2 minus charge"),
            ("x^*", "x star"),
            (r"\neg p", "not p"),
            ("¬p", "not p"),
            (r"p \land q", "p and q"),
            (r"p \lor q", "p or q"),
            (r"A \setminus B", "A without B"),
            (r"A \supseteq B", "A is a superset of or equal to B"),
            (r"A \subseteq B", "A is a subset of or equal to B"),
            (r"a \mid b", "a vertical bar b"),
            (r"\|x\|", "the norm of x, end norm"),
        ],
    );
}

#[test]
fn item_07_no_command_is_silent() {
    let silent: Vec<&str> = [
        "times",
        "cdot",
        "div",
        "pm",
        "mp",
        "ast",
        "circ",
        "cup",
        "cap",
        "setminus",
        "land",
        "lor",
        "oplus",
        "otimes",
        "leq",
        "geq",
        "ll",
        "gg",
        "neq",
        "approx",
        "equiv",
        "cong",
        "sim",
        "simeq",
        "propto",
        "in",
        "notin",
        "ni",
        "subset",
        "subseteq",
        "supset",
        "supseteq",
        "parallel",
        "perp",
        "mid",
        "to",
        "gets",
        "leftrightarrow",
        "Rightarrow",
        "Leftarrow",
        "iff",
        "rightleftharpoons",
        "mapsto",
        "uparrow",
        "downarrow",
        "infty",
        "partial",
        "nabla",
        "forall",
        "exists",
        "neg",
        "emptyset",
        "angle",
        "triangle",
        "therefore",
        "because",
        "hbar",
        "ell",
        "checkmark",
        "square",
        "ldots",
        "cdots",
        "vdots",
        "ddots",
        "degree",
        "prime",
        "sum",
        "prod",
        "int",
        "iint",
        "oint",
        "bigcup",
        "bigcap",
        "langle",
        "rangle",
        "lfloor",
        "rfloor",
        "lceil",
        "rceil",
        "not=",
        "not\\in",
        "not\\equiv",
        "not\\subset",
        "not<",
        "not>",
    ]
    .into_iter()
    .filter(|name| {
        let words = say(&format!("x \\{name} x"));
        !words.is_ascii() || words == "x x"
    })
    .collect();
    assert!(silent.is_empty(), "no words for {silent:?}");
}

#[test]
fn item_08_an_escaped_pipe_in_a_table_is_one_bar() {
    let table = "| a | b |\n| --- | --- |\n| $\\|x\\|$ | $P(A\\|B)$ |\n";
    let shown = markdown_math_to_unicode(table);
    assert!(shown.contains("| |x| | P(A|B) |"), "{shown}");
    // A table without outer pipes.
    let bare = markdown_math_to_unicode("a | b\n--- | ---\n$\\|x\\|$ | 1\n\n$\\|x\\|$");
    assert!(
        bare.contains("\n|x| | 1") && bare.ends_with("\n‖x‖"),
        "{bare}"
    );
    // Other tools must see the same thing, without a pipe that would end the cell.
    let doc = MathDocument::parse(table);
    let tex = doc.render(&doc.text, MathSpan::to_dollar_tex);
    assert!(tex.contains(r"$\vert x\vert$"), "{tex}");
}

#[test]
fn item_09_prose_with_dollar_signs_never_changes() {
    for md in [
        "5 $ + 10 $ = 15 $",
        "kill $$; echo $$",
        "echo $$ and x=1 $$",
        "pid=$$; b=2; echo $$",
        "echo $$ x=1 echo $$",
        "Pay 5 $ = 4 euro, or 6 $ = 5 euro",
        "$ 20+ fee, about b $ less",
        "$ 5 + $ 6",
        "echo $A$B",
        r"See \(a + b, page 4, chapter seven\) here.",
    ] {
        assert_eq!(markdown_math_to_unicode(md), md);
        assert_eq!(markdown_math_to_speech(md), md);
    }
    same(
        markdown_math_to_unicode,
        &[
            ("So $ x = 5 $ here", "So x = 5 here"),
            ("Then $$x^2$$ and $$HCl$$ here", "Then x² and HCl here"),
            ("$$Area = lw$$", "Area = lw"),
            ("$$|x| = 5$$", "|x| = 5"),
            ("The $n$th and $k$th", "The nth and kth"),
        ],
    );
}

#[test]
fn item_10_rows_split_at_an_operator_are_one_step() {
    let rows = |body: &str| format!("$$\n\\begin{{aligned}}\n{body}\n\\end{{aligned}}\n$$");
    for (body, want) in [
        (r"S &= 1+2+3 \\ &+ 4+5 = 15", "checked"),
        (r"S &= 1+2+3 + \\ & 4+5 = 15", "checked"),
        (r"S &= 1+2+3 \\ &+ 4+5 = 16", "wrong"),
        (r"x &= 10 \\ &- 3 = 7", "checked"),
        (r"2 + 3 = 5 \\ -2 + 3 = 1", "not checked"),
        (r"2 + 3 &= 5 \\ 4 + 5 &= 9", "checked"),
    ] {
        let md = rows(body);
        assert_eq!(verdict(&md), want, "{body}: {:?}", recompute_markdown(&md));
    }
    // A fragment that starts with an operator is not a calculation of its own.
    verdicts("not checked", &["So $+ 4 + 5 = 15$."]);
}

#[test]
fn item_11_clock_arithmetic_is_not_flagged() {
    verdicts(
        "not checked",
        &[
            "On a 12-hour clock, $9 + 5 = 2$.",
            "On a 12-hour clock,\n$9 + 5 = 2$.",
            "On a 12-hour clock:\n\n- $9 + 5 = 2$\n- $10 + 4 = 2$",
            "In base 5, $3 + 4 = 12$.",
        ],
    );
    verdicts("wrong", &["The clock is slow.\n\nSo $9 + 5 = 2$."]);
}

#[test]
fn item_12_carried_precision_covers_subtraction() {
    verdicts(
        "not checked",
        &[
            "$1.33 - 1.25 = 0.083$",
            "$8.67 - 8.5 = 0.167$",
            "$10 - 9.67 = 0.333$",
            r"$(1.33 - 1.25) \times 2 = 0.167$",
        ],
    );
    verdicts(
        "wrong",
        &[
            "$1.5 + 1.2 = 2.8$",
            "$1.33 - 1.25 = 0.183$",
            "$8.67 - 8.5 = 0.27$",
        ],
    );
}

#[test]
fn item_13_a_chain_with_an_unchecked_link_is_partly_checked() {
    verdicts(
        "partly",
        &[
            "$E = mc^2 = 2(3)^2 = 18$",
            r"$2 + 3 = 5 = x$",
            r"$\sin(30) = \frac{1}{2} = 1 \div 2$",
            "$2 + 3 = 5 < 6$",
        ],
    );
    verdicts(
        "checked",
        &[
            r"$m = \frac{7 - 3}{4 - 2} = 2$",
            r"$A_1 = 2(3) = 6$",
            r"$f(2) = 3(2) + 1 = 7$",
            r"$\text{Area} = 2(3) = 6$",
        ],
    );
    let text = recompute_markdown("$E = mc^2 = 2(3)^2 = 18$ and $2(3) = 6$ and $y = 2x$")
        .to_markdown()
        .expect("equations");
    assert!(
        text.contains("Recomputed 1 of 3 equation(s)") && text.contains("1 more in part"),
        "{text}"
    );
}

#[test]
fn item_14_an_unbraced_exponent_takes_the_whole_number() {
    same(
        show,
        &[
            ("x^1.5", "x^1.5"),
            ("x^1.5y", "x^(1.5)y"),
            ("x^-1.5", "x^(−1.5)"),
            ("e^-x", "e⁻ˣ"),
            ("e^-t", "e^(−t)"),
            ("e^-x + 1", "e⁻ˣ + 1"),
            (r"\text{OH}^-", "OH⁻"),
            (r"\text{Cl}^-(aq)", "Cl⁻(aq)"),
            (r"2e^- \to", "2e⁻ →"),
        ],
    );
    assert_eq!(say("e^-x"), "e to the power negative x, end power");
    // `e^-kt` may mean e^{-kt}, so the source is shown.
    for source in ["e^-kt", r"e^-\lambda"] {
        assert!(parse_math(source).is_err(), "{source}");
    }
    let tex = |md: &str| {
        let doc = MathDocument::parse(md);
        doc.render(&doc.text, MathSpan::to_dollar_tex)
    };
    same(
        tex,
        &[
            ("$x^10$", "$x^{10}$"),
            ("$x^10 + y^-12 = z_10$", "$x^{10} + y^{-12} = z_{10}$"),
            ("$x^1.5$", "$x^{1.5}$"),
            ("$e^-x$", "$e^{-x}$"),
            ("$x^{10} + y^2$", "$x^{10} + y^2$"),
            (r"$\ce{H2O}$", r"$\text{H}_{2}\text{O}$"),
            (r"$\ce{H-Cl}$", r"$\text{H}\text{-}\text{Cl}$"),
            (r"$\sum\limits_{i} i$", r"$\sum_{i} i$"),
            ("H$_2$O and SO$_4^{2-}$", "H~2~O and SO~4~^2−^"),
            (r"25$^\circ$C", "25°C"),
            (r"5$\times$10", "5×10"),
            ("$50% + 1$", r"$50\% + 1$"),
            ("> $$\n> x^10\n> $$", "> $$x^{10}$$"),
        ],
    );
}

#[test]
fn item_15_a_script_attached_to_a_word_is_read() {
    same(
        markdown_math_to_unicode,
        &[
            ("H$_2$O is water", "H₂O is water"),
            (r"at 25$^\circ$C today", "at 25°C today"),
            ("about 10$^{-3}$ m", "about 10⁻³ m"),
            ("CO$_2$ and SO$_4^{2-}$.", "CO₂ and SO₄²⁻."),
            (r"5$\times$10$^3$ kg", "5×10³ kg"),
            // These are not scripts.
            ("US$5 and US$10", "US$5 and US$10"),
            ("a$_b and c$_d", "a$_b and c$_d"),
            ("echo x$_y z$", "echo x$_y z$"),
        ],
    );
    same(
        markdown_math_to_speech,
        &[
            ("H$_2$O is water", "H sub 2 O is water"),
            (r"25$^\circ$C", "25 degrees C"),
            ("10$^3$ m", "10 cubed m"),
            (r"5$\times$10", "5 times 10"),
        ],
    );
}

#[test]
fn two_different_numbers_in_a_worked_chain_are_wrong() {
    verdicts(
        "wrong",
        &[
            "$2 + 2 = 4 = 5$",
            "$5 = 4 = 2 + 2$",
            "$15 + 15 = 30 = 20$",
            "$3 + 5 = 8 = 10$",
            "$0.5 + 0.25 = 0.75 = 0.57$",
            r"$2 + 2 = 4 \text{ cm} = 5 \text{ cm}$",
            "$x = 2 + 2 = 4 = 5$",
        ],
    );
    let report = recompute_markdown("$2 + 2 = 4 = 5$");
    assert_eq!(
        report.mismatches,
        ["`4 = 5`: these are two different numbers"]
    );
    verdicts(
        "checked",
        &[
            r"$\frac{1}{3} = 0.333 = 33.3\%$",
            r"$\frac{1}{3} = 0.333 = 0.33$",
            r"$\frac{10}{4} = 2.5 = 2.50$",
            "$2 + 2 = 4 = 4$",
            r"$2 + 2 = 4 = 4 \text{ cm}$",
            r"$\frac{3}{4} = 0.75 = 75\%$",
            r"$2000 + 500 = 2500 \text{ m} = 2.5 \text{ km}$",
        ],
    );
    // No step was calculated, or units or the decimal mark may explain the difference.
    verdicts("not checked", &["$4 = 5$", "$x = 4 = 5$"]);
    for quiet in [
        r"$\frac{1}{4} = 0.25 = 25 \text{ cents}$",
        "$1.000 + 500 = 1500 = 1.500$",
        "On a 12-hour clock, $9 + 5 = 14 = 2$.",
    ] {
        let report = recompute_markdown(quiet);
        assert_eq!(report.mismatches, Vec::<String>::new(), "{quiet}");
    }
}

#[test]
fn a_rounded_answer_must_round_the_right_way() {
    // Exactly halfway goes up or to the even digit, never down to an odd one.
    verdicts(
        "wrong",
        &[
            r"$\frac{3}{4} = 0.7$",
            r"$\frac{7}{8} = 0.87$",
            r"$\frac{3}{8} = 37\%$",
            r"$-\frac{3}{4} = -0.7$",
            "$0.5 + 0.25 = 0.7$",
        ],
    );
    let report = recompute_markdown(r"$\frac{3}{4} = 0.7$");
    assert!(
        report.mismatches[0].ends_with("the left side works out to 0.75"),
        "{report:?}"
    );
    for right in [
        r"$\frac{3}{4} = 0.8$",
        r"$\frac{1}{8} = 0.12$",
        r"$\frac{1}{8} = 0.13$",
        r"$\frac{5}{8} = 62\%$",
        r"$\frac{2}{3} = 0.67$",
        r"$-\frac{2}{3} = -0.67$",
        r"$\sqrt{2} = 1.414$",
    ] {
        let report = recompute_markdown(right);
        assert_eq!(report.checked, 1, "{right}");
        assert_eq!(report.mismatches, Vec::<String>::new(), "{right}");
        assert!(
            !format!("{:?}", report.to_markdown()).contains("Rounding"),
            "{right}"
        );
    }
}

#[test]
fn a_cut_off_answer_gets_a_rounding_note_and_not_an_error() {
    for (md, note) in [
        (r"$\frac{2}{3} = 0.66$", "`2/3 = 0.66`: rounds to 0.67"),
        (
            r"$\frac{2}{3} \approx 0.666$",
            "`2/3 ≈ 0.666`: rounds to 0.667",
        ),
        (r"$\frac{2}{3} = 66\%$", "`2/3 = 66%`: rounds to 67%"),
        (r"$\frac{2}{3} = 66.6\%$", "`2/3 = 66.6%`: rounds to 66.7%"),
        (r"$-\frac{2}{3} = -0.66$", "`−2/3 = −0.66`: rounds to −0.67"),
        (r"$\sqrt{7} = 2.64$", "`√(7) = 2.64`: rounds to 2.65"),
        // Each of three people pays 3.34, so a number rounded up is not called wrong either.
        (r"$\frac{10}{3} = 3.34$", "`10/3 = 3.34`: rounds to 3.33"),
    ] {
        let report = recompute_markdown(md);
        let text = report.to_markdown().expect("equations");
        assert_eq!(report.mismatches, Vec::<String>::new(), "{md}");
        assert!(
            text.contains(&format!("- Rounding: {note}")),
            "{md}: {text}"
        );
        assert!(text.contains("Recomputed 1 of 1"), "{md}: {text}");
    }
    // Values carried without rounding, or a hand value of pi, explain these.
    verdicts(
        "not checked",
        &[
            r"$\frac{13.6}{5.0} = 2.71$",
            r"$\pi \times 1.5^2 = 7.06$",
            r"$\frac{20}{3} = 6$",
        ],
    );
}
