use super::recompute::{NotChecked, recompute_markdown};
use super::*;

fn show(source: &str) -> String {
    parse_math(source)
        .unwrap_or_else(|e| panic!("{source}: {e}"))
        .to_unicode()
}

fn say(source: &str) -> String {
    parse_math(source)
        .unwrap_or_else(|e| panic!("{source}: {e}"))
        .to_speech()
}

#[test]
fn live_run_examples_read_as_math() {
    for (source, want) in [
        ("m = (y_2 - y_1) / (x_2 - x_1)", "m = (y₂ − y₁)/(x₂ − x₁)"),
        (
            r"c = 100 \text{ cm} \times \frac{1 \text{ m}}{100 \text{ cm}} = 1 \text{ m}",
            "c = 100 cm × (1 m)/(100 cm) = 1 m",
        ),
        (
            r"c = \sqrt{10000} = 100 \text{ cm}",
            "c = √(10000) = 100 cm",
        ),
        (
            r"\text{Area}_{\text{large}} = a^2 + 2ab + b^2",
            "Area_large = a² + 2ab + b²",
        ),
        (
            r"\text{MgO}(s) + 2\text{HCl}(aq) \rightarrow \text{MgCl}_2(aq) + \text{H}_2\text{O}(l)",
            "MgO(s) + 2HCl(aq) → MgCl₂(aq) + H₂O(l)",
        ),
        ("HCl", "HCl"),
        ("3(-16) + 5 = -43", "3(−16) + 5 = −43"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn grouping_keeps_the_meaning() {
    for (source, want) in [
        (r"\frac{a+b}{c}", "(a + b)/c"),
        (r"\frac{a}{b+c}", "a/(b + c)"),
        (r"\frac{1}{2x}", "1/(2x)"),
        (r"\frac{1}{2}mv^2", "(1/2)mv²"),
        (r"2\frac{1}{2}", "2 1/2"),
        (r"x\frac{a}{b}", "x(a/b)"),
        (r"a \div \frac{b}{c}", "a ÷ (b/c)"),
        (r"\frac{\frac{a}{b}}{c}", "(a/b)/c"),
        (r"\left(\frac{a}{b}\right)^2", "(a/b)²"),
        (r"{\frac{a}{b}}^2", "(a/b)²"),
        (r"\frac{dy}{dx} = 2x", "dy/dx = 2x"),
        ("x^{10}", "x¹⁰"),
        ("x^10", "x¹⁰"),
        ("x^{-1}", "x⁻¹"),
        ("x^-1", "x⁻¹"),
        ("x^{1/2}", "x^(1/2)"),
        ("x^{a+b}y", "x^(a+b)y"),
        ("x^k", "x^k"),
        ("x^k y", "x^(k)y"),
        ("x_k^2", "xₖ²"),
        ("x_b^2", "x_(b)²"),
        ("a_{n+1}", "aₙ₊₁"),
        (r"\sqrt{x+1}y", "√(x + 1)y"),
        (r"\sqrt{2}^2", "(√(2))²"),
        (r"\sqrt[3]{8} = 2", "∛(8) = 2"),
        (r"\sqrt[n]{x}", "ⁿ√(x)"),
        (r"\frac12", "1/2"),
        ("2 3", "2 3"),
        (r"10{,}000", "10,000"),
        ("f(x, y)", "f(x, y)"),
        ("[0, 1)", "[0, 1)"),
        ("|x - 3| = 2", "|x − 3| = 2"),
        ("P(A|B)", "P(A|B)"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn wider_notation_is_readable() {
    for (source, want) in [
        (r"\sin^2 \theta + \cos^2 \theta = 1", "sin² θ + cos² θ = 1"),
        (r"\sin\frac{x}{2}", "sin(x/2)"),
        (
            r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
            "lim_(x→0) ((sin x)/x) = 1",
        ),
        (r"\sum_{i=1}^{n} i^2", "∑ᵢ₌₁ⁿ i²"),
        (r"\int_0^1 x^2 \, dx = \frac{1}{3}", "∫₀¹ x² dx = 1/3"),
        (
            r"x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}",
            "x = (−b ± √(b² − 4ac))/(2a)",
        ),
        (
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}",
            "(1, 2; 3, 4)",
        ),
        (
            r"\begin{vmatrix} a & b \\ c & d \end{vmatrix}",
            "det[a, b; c, d]",
        ),
        (
            r"|x| = \begin{cases} x, & x \ge 0 \\ -x, & x < 0 \end{cases}",
            "|x| = {x, x ≥ 0; −x, x < 0}",
        ),
        (
            r"\begin{aligned} 2x &= 6 \\ x &= 3 \end{aligned}",
            "2x = 6; x = 3",
        ),
        (r"25^\circ\text{C}", "25°C"),
        (r"\text{Ca}^{2+} + 2\text{OH}^-", "Ca²⁺ + 2OH⁻"),
        (r"{}^{14}_{6}\text{C}", "₆¹⁴C"),
        (r"\ce{2H2 + O2 -> 2H2O}", "2H₂ + O₂ → 2H₂O"),
        (
            r"\ce{Ca^{2+} + CO3^{2-} -> CaCO3(s)}",
            "Ca²⁺ + CO₃²⁻ → CaCO₃(s)",
        ),
        (r"\mathrm{H_2O}", "H₂O"),
        (r"A \xrightarrow{\Delta} B", "A →[Δ] B"),
        (r"0.\overline{3}", ".3\u{305}"),
        (r"x \in \mathbb{R}", "x ∈ ℝ"),
        (r"\vec{F} = m\vec{a}", "F\u{20d7} = ma\u{20d7}"),
        (r"17 \equiv 5 \pmod{12}", "17 ≡ 5 (mod 12)"),
        (r"\binom{5}{2} = 10", "(5 choose 2) = 10"),
        (r"\boxed{x = 4}", "x = 4"),
        (r"f'(x) = 2x", "f′(x) = 2x"),
        (r"50\% \text{ of } 80", "50% of 80"),
    ] {
        let want = if source.starts_with("0.") {
            "0.3\u{305}"
        } else {
            want
        };
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn speech_says_the_grouping() {
    for (source, want) in [
        ("x^2 + 2", "x squared plus 2"),
        (
            r"\frac{a+b}{c}",
            "the fraction a plus b, over c, end fraction",
        ),
        (r"\frac{1}{2}", "1 over 2"),
        (r"2\frac{1}{2}", "2 and 1 over 2"),
        (r"\sqrt{10000} = 100", "the square root of 10000 equals 100"),
        (
            r"\sqrt{x+1} - 3",
            "the square root of x plus 1, end root minus 3",
        ),
        ("3(-16)", "3 open parenthesis negative 16 close parenthesis"),
        (r"\lim_{x \to 0} x", "the limit as x approaches 0 of x"),
        (r"\sum_{i=1}^{n} i", "the sum from i equals 1 to n of i"),
        (r"\int x", "the integral of x"),
        (r"\pi r^{10}", "pi r to the power 10"),
        ("Area = lw", "Area equals l w"),
        ("|x|", "the absolute value of x, end absolute value"),
        (
            r"\begin{pmatrix} 1 & 2 \end{pmatrix}",
            "matrix, row 1, 1, 2, end",
        ),
    ] {
        assert_eq!(say(source), want, "{source}");
    }
}

#[test]
fn unsupported_and_broken_input_is_an_error() {
    for source in [
        "",
        r"\foo{x}",
        r"\frac{1}",
        r"\frac{1}{2",
        "x^2^3",
        "}",
        "a & b",
        r"\left( x",
        r"\begin{pmatrix} 1 \end{bmatrix}",
        r"\begin{tikzpicture}\end{tikzpicture}",
        r"\text{open",
        r"x\",
        r"\underbrace{x}_{y}",
    ] {
        assert!(parse_math(source).is_err(), "{source}");
    }
}

#[test]
fn depth_and_length_are_bounded() {
    let braces = format!("{}x{}", "{".repeat(3_000), "}".repeat(3_000));
    let brackets = format!("{}x{}", "(".repeat(3_000), ")".repeat(3_000));
    let bars = "|".repeat(5_000);
    let roots = format!("{}x", r"\sqrt".repeat(1_000));
    let fractions = format!("{}1{}", r"\frac{1}{".repeat(500), "}".repeat(500));
    for source in [braces, brackets, bars, roots, fractions] {
        assert_eq!(parse_math(&source), Err(MathError::TooDeep));
        let md = format!("$${source}$$");
        assert_eq!(markdown_math_to_unicode(&md), md);
    }
    let long = "x+".repeat(MAX_FORMULA_BYTES);
    assert_eq!(parse_math(&long), Err(MathError::TooLong));
    let wide = format!(r"\begin{{matrix}}{}\end{{matrix}}", "&".repeat(100));
    assert_eq!(parse_math(&wide), Err(MathError::GridTooLarge));
}

#[test]
fn money_code_and_prose_are_left_alone() {
    for md in [
        "It costs $5 and $10 today.",
        "From $5-$10, or $5/$10.",
        "Tickets are $5 (was $10) or $3.",
        "Pay $5, then $6 and 7$ more.",
        "$20 + tax and $3 off.",
        "$5 = five dollars and 3$ is odd.",
        "US$5 and US$10",
        r"It costs \$5 and \$10.",
        "Set $HOME and $PATH first.",
        "Use `$x^2$` in code and ``a ` $y$``.",
        "```\n$x^2$\n```\ntext",
        "~~~tex\n$$x^2$$\n~~~",
        "> ```\n> $x^2$\n> ```\n",
        "snake_case_name and a_b_c",
        r"See \[S1\] and \(note\) here.",
        "Price level $$ to $$$ here.",
        "Cost is $ 5 and $ 6.",
    ] {
        assert_eq!(markdown_math_to_unicode(md), md);
        assert!(MathDocument::parse(md).spans.is_empty(), "{md}");
    }
}

#[test]
fn unclosed_or_unsupported_math_is_unchanged() {
    for md in [
        "Solve $x^2 + 1 for x.",
        "Broken $$x = 5\n\nNext paragraph.",
        r"Start \(x = 5 and go on.",
        "\\begin{align} x &= 1\n\nNext",
        r"Uses $\weird{x} * 2$ here.",
        "$$\n\\weird{x}\n= 2\n$$",
    ] {
        assert_eq!(markdown_math_to_unicode(md), md);
    }
    // The unclosed sign does not stop a later formula.
    assert_eq!(
        markdown_math_to_unicode("Broken $$x = 5\n\nThen $y^2$."),
        "Broken $$x = 5\n\nThen y²."
    );
}

#[test]
fn formulas_are_found_in_every_delimiter() {
    for (md, want) in [
        ("Use ($HCl$) now.", "Use (HCl) now."),
        ("Both $ x = 5 $ and $y$.", "Both x = 5 and y."),
        ("The $n$th term, $x$-axis.", "The nth term, x-axis."),
        (r"Then \(x^2\) and \[y = x^3\]", "Then x² and y = x³"),
        ("$$\nx^2\n= 4\n$$\nDone.", "x² = 4\nDone."),
        ("> $$\n> x^2\n> $$", "> x²"),
        (
            "\\begin{align*}\na &= 1 \\\\\nb &= 2\n\\end{align*}",
            "a = 1\nb = 2",
        ),
        ("It costs $5 and $x = 3$.", "It costs $5 and x = 3."),
        ("| $x$ | $|y|$ |", "| x | |y| |"),
        (
            "Line one $x^2$\r\nLine two $y_1$\r\n",
            "Line one x²\r\nLine two y₁\r\n",
        ),
    ] {
        assert_eq!(markdown_math_to_unicode(md), want);
    }
}

#[test]
fn hostile_documents_finish_quickly_and_keep_every_character() {
    for unit in [
        "$",
        "$$",
        "$x",
        r"\(",
        r"\[x",
        "`$",
        "\\begin{align}\n",
        "$$x\n",
        "\\",
        "$a$",
    ] {
        let md = unit.repeat(300_000 / unit.len());
        let doc = MathDocument::parse(&md);
        assert_eq!(doc.render(&doc.text, |s| s.raw.clone()), md, "{unit}");
    }
    let marked = "a \u{fdd0}0\u{fdd1} $x^2$";
    assert_eq!(markdown_math_to_unicode(marked), marked);
}

#[test]
fn right_answers_are_confirmed() {
    for md in [
        "$y = 3(-16) + 5 = -43$",
        r"$\sqrt{10000} = 100$",
        r"$$c = 100 \text{ cm} \times \frac{1 \text{ m}}{100 \text{ cm}} = 1 \text{ m}$$",
        r"$m = \frac{7 - 3}{4 - 2} = \frac{4}{2} = 2$",
        r"$5 \times 3 = 15 \text{ cm}^2$",
        r"$\frac{2}{3} \approx 0.67$",
        r"$\frac{1}{3} + \frac{1}{6} = \frac{1}{2}$",
        r"$1\frac{1}{2} + 2\frac{1}{2} = 4$",
        r"$\frac{3}{4} = 0.75 = 75\%$",
        r"$2.5 \text{ km} = 2500 \text{ m}$",
        r"$1 \text{ m} + 50 \text{ cm} = 1.5 \text{ m}$",
        r"$\pi (5)^2 \approx 78.5$",
        r"$\sqrt{50} = 5\sqrt{2}$",
        r"$-3^2 = -9$",
        r"$5! = 120$",
        r"$|3 - 8| = 5$",
        r"$10{,}000 \div 4 = 2,500$",
        r"$3.0 \times 10^8 \times 2 = 6.0 \times 10^8$",
        r"$\boxed{7 \cdot 6} = 42$",
        "$$\n\\begin{aligned}\ny &= 2(3) + 1 \\\\\n&= 6 + 1 \\\\\n&= 7\n\\end{aligned}\n$$",
    ] {
        let report = recompute_markdown(md);
        assert_eq!(report.mismatches, Vec::<String>::new(), "{md}");
        assert_eq!(report.checked, 1, "{md}: {report:?}");
    }
}

#[test]
fn wrong_answers_are_flagged() {
    for (md, value) in [
        ("$3(-16) + 5 = -42$", "−43"),
        (r"$\sqrt{10000} = 1000$", "100"),
        (r"$m = \frac{7 - 3}{4 - 2} = 3$", "2"),
        (r"$5 \times 3 = 16 \text{ cm}^2$", "15"),
        (r"$\frac{1}{3} + \frac{1}{6} = \frac{2}{9}$", "0.5"),
        (r"$5 \text{ km} = 500 \text{ m}$", "5000"),
        (r"$1.5 + 1.2 = 2.8$", "2.7"),
        (r"$2 \times 3.5 = 8$", "7"),
        (r"$(-3)^2 = -9$", "9"),
        (r"$\sqrt{50} = 10\sqrt{5}$", "7.07"),
        (r"$\pi (5)^2 \approx 31.4$", "78.5"),
        (
            "$$\n\\begin{aligned}\ny &= 2(3) + 1 \\\\\n&= 8\n\\end{aligned}\n$$",
            "7",
        ),
    ] {
        let report = recompute_markdown(md);
        assert_eq!(report.mismatches.len(), 1, "{md}: {report:?}");
        assert!(
            report.mismatches[0].contains(value),
            "{:?}",
            report.mismatches
        );
    }
}

#[test]
fn unclear_equations_are_not_flagged() {
    for (md, why) in [
        ("$y = 3x + 5$", NotChecked::Variable),
        ("$f(2) = 7$", NotChecked::Variable),
        ("$E = mc^2$", NotChecked::Variable),
        (r"$\frac{10}{3} = 3$", NotChecked::Rounding),
        (r"$\frac{2}{3} = 0.66$", NotChecked::Rounding),
        (r"$\frac{13.6}{5.0} = 2.71$", NotChecked::Rounding),
        (r"$\sin(30) = 0.5$", NotChecked::Notation),
        (r"$17 \div 5 = 3 \text{ R } 2$", NotChecked::Notation),
        ("$101_2 = 5$", NotChecked::Notation),
        ("$3,5 + 1 = 4,5$", NotChecked::NumberFormat),
        ("$6 / 2(3) = 1$", NotChecked::Notation),
        (r"$10 + 5 = 3 \pmod{12}$", NotChecked::Notation),
        (r"$0.\overline{3} = \frac{1}{3}$", NotChecked::Notation),
        (r"$3 \text{ ft} + 6 \text{ in} = 42$", NotChecked::Units),
        (
            r"$0.5 \text{ h} \times 60 = 30 \text{ min}$",
            NotChecked::Units,
        ),
        (
            r"$5 \text{ m} \times 3 \text{ m} = 15 \text{ m}$",
            NotChecked::Units,
        ),
        ("$0 = 5$", NotChecked::NoCalculation),
        ("A common mistake is $2 + 3 = 6$.", NotChecked::Context),
        ("In binary, $1 + 1 = 10$.", NotChecked::Context),
        (r"$\weird{2} + 2 = 5$", NotChecked::Notation),
        (r"$50 + 10\% = 55$", NotChecked::Percent),
    ] {
        let report = recompute_markdown(md);
        assert_eq!(report.mismatches, Vec::<String>::new(), "{md}");
        assert_eq!(report.checked, 0, "{md}");
        assert_eq!(
            report.not_checked.iter().map(|n| n.1).collect::<Vec<_>>(),
            [why],
            "{md}"
        );
    }
    // Relations other than equality, and plain formulas, are not equations.
    assert_eq!(recompute_markdown(r"$5 > 3$ and $x^2$").total(), 0);
}

#[test]
fn the_report_says_what_was_not_checked() {
    let report = recompute_markdown("$2(3) = 6$, $2(3) = 7$, $y = mx + b$ and $z = 2x$");
    let text = report.to_markdown().expect("equations");
    assert!(text.contains("Recomputed 2 of 4 equation(s)"), "{text}");
    assert!(text.contains("1 to check"), "{text}");
    assert!(text.contains("the left side works out to 6"), "{text}");
    assert!(text.contains("has a variable: 2"), "{text}");
    assert_eq!(recompute_markdown("no math").to_markdown(), None);
}

#[test]
fn other_tools_get_plain_dollar_delimiters() {
    let md = "A \\(x^2\\), $ y = 1 $, \\[z = 3\\] and $\\weird{x}$.";
    let doc = MathDocument::parse(md);
    assert_eq!(
        doc.render(&doc.text, MathSpan::to_dollar_tex),
        "A $x^2$, $y = 1$, $$z = 3$$ and $\\weird{x}$."
    );
}

#[test]
fn common_commands_show_their_symbol() {
    for (source, want) in [
        (r"a \neq b", "a ≠ b"),
        (r"a \not= b", "a ≠ b"),
        (r"a \leq b \geq c", "a ≤ b ≥ c"),
        (r"a \approx b", "a ≈ b"),
        (r"a \equiv b", "a ≡ b"),
        (r"a \propto b", "a ∝ b"),
        (r"a \in B", "a ∈ B"),
        (r"a \not\in B", "a ∉ B"),
        (r"A \subseteq B", "A ⊆ B"),
        (r"A \cup B \cap C", "A ∪ B ∩ C"),
        (r"a \pm b \mp c", "a ± b ∓ c"),
        (r"a \div b \cdot c", "a ÷ b · c"),
        (r"a \Rightarrow b", "a ⇒ b"),
        (r"a \iff b", "a ⇔ b"),
        (r"\infty", "∞"),
        (r"\alpha + \beta = \Omega", "α + β = Ω"),
        (r"\lfloor x \rfloor", "⌊x⌋"),
        (r"\lceil x \rceil", "⌈x⌉"),
        (r"\left\{ x \right\}", "{x}"),
        (r"\sqrt[3]{8} = 2", "∛(8) = 2"),
        (r"\ce{H2O}", "H₂O"),
        (r"\ce{2H2 + O2 -> 2H2O}", "2H₂ + O₂ → 2H₂O"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn symbols_are_spoken_as_words() {
    for (source, want) in [
        (r"a \neq b", "a does not equal b"),
        ("a < b", "a is less than b"),
        ("a > b", "a is greater than b"),
        (r"a \leq b", "a is less than or equal to b"),
        (r"a \geq b", "a is greater than or equal to b"),
        (r"a \approx b", "a is approximately equal to b"),
        (r"a \equiv b", "a is congruent to b"),
        (r"a \sim b", "a is similar to b"),
        (r"a \propto b", "a is proportional to b"),
        (r"a \to b", "a goes to b"),
        (r"a \Rightarrow b", "a implies b"),
        (r"a \iff b", "a if and only if b"),
        (r"a \in B", "a is in B"),
        (r"a \notin B", "a is not in B"),
        (r"A \subset B", "A is a subset of B"),
        (r"A \cup B", "A union B"),
        (r"A \cap B", "A intersect B"),
        (r"a \pm b", "a plus or minus b"),
        (r"a \div b", "a divided by b"),
        (r"a \cdot b", "a times b"),
        (r"\infty", "infinity"),
        (r"\sin x", "sine x"),
        (r"\ln x", "natural log x"),
        (r"x^3", "x cubed"),
        (r"x^{n+1}", "x to the power n plus 1, end power"),
        (r"90^\circ", "90 degrees"),
        (r"\sqrt[3]{8}", "the cube root of 8"),
        (r"\sqrt[4]{8}", "the root with index 4 of 8"),
        (r"\binom{5}{2}", "5 choose 2"),
        (r"\vec{v}", "v vector"),
        (r"\hat{y}", "y hat"),
        (r"\bar{x}", "x bar"),
        (r"\lfloor x \rfloor", "the floor of x end floor"),
        (r"\lceil x \rceil", "the ceiling of x end ceiling"),
        (
            r"\begin{cases} 1 & x \\ 2 & y \end{cases}",
            "by cases, case 1, 1, x; case 2, 2, y, end",
        ),
        (
            r"\begin{aligned} x &= 1 \\ y &= 2 \end{aligned}",
            "x equals 1; then y equals 2",
        ),
    ] {
        assert_eq!(say(source), want, "{source}");
    }
}
