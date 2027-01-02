//! Regression tests for the defects an independent review found in figures (Issue #76).

use homeworky::figures::{Figure, prose_only, render, render_blocks, writer_note};

const DOGS: &str = r#"{"kind":"bar_chart","title":"Pets","x_label":"Pet","y_label":"Count","categories":["Dog","Cat"],"values":[42,7]}"#;

fn draw(kind: &str, rest: &str) -> Result<Figure, String> {
    render(&format!("{{\"kind\":\"{kind}\",\"title\":\"t\",{rest}}}"))
}

/// The start and end of every curve, as page coordinates.
fn curves(svg: &str) -> Vec<Vec<(f64, f64)>> {
    svg.lines()
        .filter_map(|l| l.strip_prefix("<polyline points=\""))
        .filter_map(|l| l.split('"').next())
        .map(|l| {
            l.split(' ')
                .filter_map(|p| p.split_once(','))
                .map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))
                .collect()
        })
        .collect()
}

#[test]
fn text_after_an_unclosed_block_is_kept() {
    let valid =
        format!("Intro.\n\n```figure\n{DOGS}\nThe answer is 42 dogs.\nSo dogs win.\n\nEnd.\n");
    let out = render_blocks(&valid);
    assert_eq!(out.drawn.len(), 1, "{out:?}");
    for kept in ["Intro.", "The answer is 42 dogs.", "So dogs win.", "End."] {
        assert!(out.markdown.contains(kept), "{kept}: {}", out.markdown);
    }
    assert!(prose_only(&valid).contains("The answer is 42 dogs."));
}

#[test]
fn no_shape_of_block_loses_prose() {
    let broken = r#"{"kind":"bar_chart","title":"Pets","values":[1,2"#;
    let pretty = DOGS.replace(",\"", ",\n  \"");
    for (draft, drawn) in [
        (format!("```figure\n{DOGS} The answer is 42 dogs.\n"), 1),
        (
            format!("```figure\n{DOGS}\nThe answer is 42 dogs.\n```\n"),
            1,
        ),
        (format!("```figure\n{pretty}\nThe answer is 42 dogs.\n"), 1),
        (
            format!("```figure\nThe answer is 42 dogs.\n{DOGS}\n```\n"),
            1,
        ),
        (format!("```figure {DOGS}\nThe answer is 42 dogs.\n"), 1),
        (format!("```figure\n{broken}\nThe answer is 42 dogs.\n"), 0),
        (
            format!("```figure\n{broken}\nThe answer is 42 dogs.\n```\n"),
            0,
        ),
        (
            format!("```figure\n{broken}\n\nThe answer is 42 dogs.\n\n```\nx = {{1}}\n```\n"),
            0,
        ),
        (
            "```figure\n{\"kind\":\"bar_chart\",\nThe answer is 42 dogs.\n}\n```\n".to_owned(),
            0,
        ),
        ("```figure\nThe answer is 42 dogs.\n```\n".to_owned(), 0),
    ] {
        let out = render_blocks(&draft);
        assert_eq!(out.drawn.len(), drawn, "{draft}\n{out:?}");
        assert!(
            out.markdown.contains("The answer is 42 dogs."),
            "{draft}\n{}",
            out.markdown
        );
        assert_eq!(out.problems.len(), 1 - drawn, "{draft}");
    }
    // A later code sample stays a code sample.
    let code = "```python\nprint(1)\n```";
    let bare = "```\nprint(1)\n```";
    for sample in [code, bare] {
        let out = render_blocks(&format!("```figure\n{DOGS}\nAnswer.\n\n{sample}\nDone.\n"));
        assert!(
            out.markdown.contains(&format!("{sample}\nDone.")),
            "{}",
            out.markdown
        );
    }
    // Two objects in one block are two figures.
    assert_eq!(
        render_blocks(&format!("```figure\n{DOGS}\n{DOGS}\n```\n"))
            .drawn
            .len(),
        2
    );
}

/// Every order of fences, whole and broken specs, text and blank lines keeps all the text.
#[test]
fn text_survives_every_mix_of_fences_and_specs() {
    let parts = [
        "```figure",
        "```",
        "```markdown",
        "> ```figure",
        DOGS,
        r#"{"kind":"bar_chart","values":[1,"#,
        "]}",
        "\"title\": \"x\",",
        "",
        "TEXT",
        "- TEXT: 5",
    ];
    let mut seed = 7u64;
    for _ in 0..20_000 {
        let mut draft = String::new();
        for i in 0..9 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let part = parts[usize::try_from((seed >> 33) % parts.len() as u64).unwrap()];
            draft.push_str(&part.replace("TEXT", &format!("Sentence {i} stays here")));
            draft.push('\n');
        }
        let out = render_blocks(&draft).markdown;
        let prose = prose_only(&draft);
        for i in 0..9 {
            let line = format!("Sentence {i} stays here");
            let want = usize::from(draft.contains(&line));
            assert_eq!(out.matches(&line).count(), want, "{draft}\n---\n{out}");
            assert_eq!(prose.matches(&line).count(), want, "{draft}\n---\n{prose}");
        }
    }
}

#[test]
fn many_broken_blocks_do_not_take_long() {
    let start = std::time::Instant::now();
    for part in [
        "```figure\nx\n```\n",
        "```figure\n{\n",
        "```figure\n{\"a\":\nText.\n```\n",
        "```markdown\n",
        "{{{\n",
    ] {
        let draft = format!("```figure\n{}", part.repeat(20_000));
        assert_ne!(render_blocks(&draft).markdown, "");
    }
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn a_draft_without_blocks_is_returned_byte_for_byte() {
    for draft in [
        "A figure of speech.\r\n\r\nSecond line.\r\n",
        "No newline at the end, see figure 2",
        "Mixed\r\nline\nends\n\n\n",
        "```\r\nfigure\r\n```\r\n",
    ] {
        assert_eq!(render_blocks(draft).markdown, draft);
    }
    let out = render_blocks(&format!("One.\r\n```figure\r\n{DOGS}\r\n```\r\nTwo.\r\n"));
    assert!(
        !out.markdown.replace("\r\n", "").contains('\n'),
        "{:?}",
        out.markdown
    );
}

#[test]
fn blocks_in_quotes_and_markdown_wrappers_are_drawn() {
    let quoted = format!("> Note\n>\n> ```figure\n> {DOGS}\n> ```\n> After.\n\nEnd.\n");
    let out = render_blocks(&quoted);
    assert_eq!(out.drawn.len(), 1, "{out:?}");
    assert!(out.markdown.contains("> !["), "{}", out.markdown);
    assert!(
        out.markdown.contains("> After.\n\nEnd."),
        "{}",
        out.markdown
    );

    let wrapped = format!("```markdown\n# Title\n\n```figure\n{DOGS}\n```\n\nText.\n```\n");
    let out = render_blocks(&wrapped);
    assert_eq!(out.drawn.len(), 1, "{out:?}");
    assert!(!out.markdown.contains("```"), "{}", out.markdown);
    assert!(out.markdown.contains("# Title") && out.markdown.contains("Text."));
}

#[test]
fn stacked_powers_are_not_run_together() {
    let fig = draw(
        "plane",
        r#""x":[-2,2],"functions":[{"expr":"2^3^2 + x^2^3"}]"#,
    )
    .unwrap();
    assert!(fig.alt.contains("2^3^2 + x^2^3"), "{}", fig.alt);
    assert!(fig.svg.contains("2^3^2 + x^2^3"));
    let fig = draw("plane", r#""functions":[{"expr":"x^2 - 4x^10"}]"#).unwrap();
    assert!(
        fig.alt.contains("x\u{b2} \u{2212} 4x\u{b9}\u{2070}"),
        "{}",
        fig.alt
    );
    let fig = draw(
        "plane",
        "\"x\":[-1,1],\"functions\":[{\"expr\":\"x\u{b2}^3\"}]",
    )
    .unwrap();
    assert!(!fig.alt.contains("x\u{b2}\u{b3}"), "{}", fig.alt);
}

#[test]
fn labels_that_contradict_the_figure_are_refused() {
    for (kind, rest) in [
        ("number_line", r#""points":[{"value":"1/4","label":"1/2"}]"#),
        ("number_line", r#""points":[{"value":3,"label":"x = 5"}]"#),
        (
            "number_line",
            r#""points":[{"value":"1 1/2","label":"2 1/2"}]"#,
        ),
        (
            "number_line",
            r#""points":[{"value":1000,"label":"1,001"}]"#,
        ),
        ("number_line", r#""jumps":[{"from":7,"to":4,"label":"+3"}]"#),
        ("number_line", r#""jumps":[{"from":4,"to":7,"label":"-3"}]"#),
        (
            "number_line",
            r#""jumps":[{"from":0,"to":"1/4","label":"+1/2"}]"#,
        ),
        ("triangle", r#""a":3,"b":4,"c":5,"labels":{"c":"c = 9 cm"}"#),
        ("triangle", r#""a":3,"b":4,"c":5,"labels":{"c":"2√3 cm"}"#),
        (
            "rectangle",
            r#""width":8,"height":5,"labels":{"width":"w = 9 m"}"#,
        ),
        ("circle", r#""radius":4,"label":"r = 5""#),
        ("angles", r#""angles":[{"degrees":130,"label":"x = 50°"}]"#),
        ("angles", r#""angles":[{"degrees":90,"label":"π/3"}]"#),
        (
            "fractions",
            r#""items":[{"shaded":3,"parts":4,"label":"70%"}]"#,
        ),
        (
            "plane",
            r#""lines":[{"through":[[0,1],[1,3]],"label":"y = 5x + 1"}]"#,
        ),
        ("plane", r#""lines":[{"x":3,"label":"x = 4"}]"#),
        (
            "plane",
            r#""functions":[{"expr":"x^2","label":"f(x) = x^3"}]"#,
        ),
        (
            "plane",
            r#""points":[{"at":[3,5],"label":"(2, 5)","show_coordinates":false}]"#,
        ),
    ] {
        let err = draw(kind, rest).map(|f| f.alt).unwrap_err();
        assert!(err.contains("labeled"), "{rest}: {err}");
    }
}

#[test]
fn labels_that_agree_or_name_something_are_drawn() {
    for (kind, rest) in [
        (
            "number_line",
            r#""points":[{"value":"1/4","label":"0.25"},{"value":"1/3","label":"0.33"},{"value":1,"label":"x = 1"}]"#,
        ),
        (
            "number_line",
            r#""points":[{"value":0.75,"label":"75%"},{"value":3,"label":"Day 7"}]"#,
        ),
        (
            "number_line",
            r#""points":[{"value":1500,"label":"1,500"},{"value":2.5,"label":"2,5"}]"#,
        ),
        (
            "number_line",
            r#""jumps":[{"from":7,"to":4,"label":"3"},{"from":4,"to":1,"label":"−3"}]"#,
        ),
        (
            "triangle",
            r#""a":3,"b":4,"c":5,"labels":{"c":"c = 5 cm","a":"3x","b":"y"}"#,
        ),
        ("right_triangle", r#""a":5,"b":5,"labels":{"c":"5√2 cm"}"#),
        ("angles", r#""angles":[{"degrees":90,"label":"π/2"}]"#),
        ("angles", r#""angles":[{"degrees":130,"label":"2x + 10"}]"#),
        (
            "fractions",
            r#""items":[{"shaded":3,"parts":4,"label":"75%"},{"shaded":1,"parts":3,"label":"1/3 cup"}]"#,
        ),
        (
            "plane",
            r#""lines":[{"through":[[0,1],[1,3]],"label":"y = 2x + 1"}]"#,
        ),
        (
            "plane",
            r#""lines":[{"slope":2,"intercept":1,"label":"m"}]"#,
        ),
        (
            "plane",
            r#""functions":[{"expr":"x^2","label":"f(x) = x²"}]"#,
        ),
    ] {
        draw(kind, rest).unwrap_or_else(|e| panic!("{rest}: {e}"));
    }
}

#[test]
fn small_steps_stay_open() {
    let fig = draw("plane", r#""x":[-20,20],"functions":[{"expr":"floor(x)"}]"#).unwrap();
    let runs = curves(&fig.svg);
    assert!(runs.len() >= 39, "{}", runs.len());
    for run in runs {
        assert!(run.iter().all(|p| (p.1 - run[0].1).abs() < 0.1), "{run:?}");
    }
    let fig = draw("plane", r#""x":[-5,5],"functions":[{"expr":"x^2/5"}]"#).unwrap();
    assert_eq!(curves(&fig.svg).len(), 1);
}

#[test]
fn right_angles_are_marked_or_refused() {
    let fig = draw("right_triangle", r#""a":5,"b":7,"c":8.6"#).unwrap();
    assert!(fig.alt.contains("a right angle at C"), "{}", fig.alt);
    let fig = draw("triangle", r#""a":5,"b":7,"c":8.6,"C":90"#).unwrap();
    assert!(fig.alt.contains("a right angle at C"), "{}", fig.alt);
    for bad in [
        r#""a":3,"b":4,"c":5,"C":90.5"#,
        r#""a":50,"b":70,"c":86.3,"C":90"#,
        r#""a":3,"b":4,"c":5,"A":40"#,
    ] {
        let err = draw("triangle", bad).map(|f| f.alt).unwrap_err();
        assert!(err.contains("other measures make it"), "{bad}: {err}");
    }
    // Rounded measures of a real triangle are fine.
    for good in [
        r#""a":3,"b":4,"c":5,"A":37,"B":53"#,
        r#""a":300,"c":500,"A":37,"B":53"#,
        r#""a":5,"b":7,"c":8.6,"A":35.5"#,
    ] {
        draw("triangle", good).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
}

#[test]
fn the_writer_note_follows_real_requests() {
    for not in [
        "Illustrate the theme of the novel with two quotes.",
        "Read both articles and draw your own conclusions.",
        "What is the probability you draw a king from a full deck?",
        "You draw two marbles from a bag. Find the chance that both are red.",
        "Use the graph below to answer the questions.",
        "Use the bar graph to answer questions 1 to 4.",
        "Design an SQL schema for a library.",
        "The match ended in a draw.",
        "Explain how the food chain works.",
        "Describe the plot of the story.",
        "Explain what the graph shows.",
        "Make sense of the chart in chapter 2.",
        "Do not draw a diagram.",
        "Draw on two sources for your essay.",
        "Draw a card. What is on it?",
        "The plot summary is due on Friday.",
        "Prove that a connected graph with n vertices has at least n - 1 edges.",
    ] {
        assert!(writer_note(not).is_none(), "{not}");
    }
    for (ask, kind) in [
        ("Plot y = 2x + 1", "plane"),
        ("Plot the following points: (1, 2), (3, 4).", "plane"),
        ("1. Solve for x.\n2. Plot A(1, 2) and B(3, 4).", "plane"),
        ("a) Draw a food chain with four animals.", "chain"),
        ("Illustrate the water cycle.", "cycle"),
        ("Show 3/4 on a number line.", "number_line"),
        ("On a number line, mark 2.5.", "number_line"),
        (
            "Collect data for a week and make a\nbar graph of it.",
            "bar_chart",
        ),
        ("Explain photosynthesis with a labeled diagram.", "kind"),
        ("Solve the system and graph both lines.", "kind"),
        ("Draw your family.", "kind"),
        ("Draw the human heart.", "kind"),
        ("Draw a plant cell with the names of its parts.", "kind"),
        ("Draw a house on a hill.", "kind"),
        ("Draw and label the water cycle.", "cycle"),
        (
            "Draw a tree diagram for the probability of two heads.",
            "kind",
        ),
        ("Include a graph of your results.", "kind"),
        ("Graph y = 3x.", "plane"),
    ] {
        let note = writer_note(ask).unwrap_or_else(|| panic!("{ask}"));
        assert!(note.contains(&format!("\"{kind}\"")), "{ask}: {note}");
    }
}

#[test]
fn constants_can_follow_a_number() {
    for (expr, at, want) in [
        ("2e^x", 0, 2.0),
        ("2pi", 0, std::f64::consts::TAU),
        ("3pi x", 0, 0.0),
    ] {
        // The point lies on the curve, so a wrong value shows as a different height.
        let fig = draw(
            "plane",
            &format!(r#""x":[-1,1],"y":[-1,8],"functions":[{{"expr":"{expr}"}}],"points":[{{"at":[{at},{want}],"show_coordinates":false}}]"#),
        )
        .unwrap_or_else(|e| panic!("{expr}: {e}"));
        let dot = fig.svg.lines().find(|l| l.starts_with("<circle")).unwrap();
        let attr = |name: &str| -> f64 {
            let rest = dot.split(&format!(" {name}=\"")).nth(1).unwrap();
            rest.split('"').next().unwrap().parse().unwrap()
        };
        let (x, y) = (attr("cx"), attr("cy"));
        let near = curves(&fig.svg).concat().windows(2).any(|w| {
            w[0].0 <= x + 0.01
                && x <= w[1].0 + 0.01
                && (w[0].1.min(w[1].1) - 0.6..=w[0].1.max(w[1].1) + 0.6).contains(&y)
        });
        assert!(near, "{expr}");
    }
    for unclear in ["x2", "2 3", "pi2", "2e5"] {
        assert!(
            draw("plane", &format!(r#""functions":[{{"expr":"{unclear}"}}]"#)).is_err(),
            "{unclear}"
        );
    }
}

#[test]
fn labels_on_the_plane_never_vanish() {
    let name = "a label that is much too long to fit anywhere inside a small plane, truly it is so";
    for rest in [
        format!(r#""segments":[{{"from":[0,0],"to":[1,1],"label":"{name}"}}]"#),
        format!(r#""segments":[{{"from":[0,0],"to":[1,1],"label":"{name}","arrow":true}}]"#),
        format!(r#""polygons":[{{"points":[[0,0],[1,1],[0,1]],"label":"{name}"}}]"#),
    ] {
        let rest = format!("\"x\":[-3,3],\"y\":[-9,9],{rest}");
        match draw("plane", &rest) {
            Ok(fig) => assert!(
                fig.svg
                    .lines()
                    .any(|l| l.starts_with("<text") && l.contains(name)),
                "{rest}"
            ),
            Err(e) => assert!(e.contains("no room"), "{e}"),
        }
    }
}

/// Text of the tick labels on the vertical axis.
fn y_ticks(svg: &str) -> Vec<String> {
    svg.lines()
        .filter(|l| l.starts_with("<text") && l.contains("text-anchor=\"end\""))
        .filter_map(|l| l.split('>').nth(1)?.split('<').next().map(str::to_owned))
        .collect()
}

#[test]
fn counts_have_whole_number_ticks() {
    let hist = draw("histogram", r#""x_label":"x","data":[1,2,2],"bin_width":1"#).unwrap();
    let bars = draw(
        "bar_chart",
        r#""x_label":"x","y_label":"y","categories":["a","b"],"values":[1,2]"#,
    )
    .unwrap();
    for fig in [&hist, &bars] {
        assert_eq!(y_ticks(&fig.svg), ["0", "1", "2"]);
    }
    let parts = draw(
        "bar_chart",
        r#""x_label":"x","y_label":"y","categories":["a","b"],"values":[0.5,2]"#,
    )
    .unwrap();
    assert!(y_ticks(&parts.svg).contains(&"0.5".to_owned()));
}

#[test]
fn a_flat_fit_has_no_r_squared() {
    let fit = |points: &str| {
        draw(
            "scatter",
            &format!(r#""x_label":"x","y_label":"y","points":{points},"fit":"linear""#),
        )
        .unwrap()
    };
    let flat = fit("[[1,0.1],[2,0.1],[3,0.1]]");
    assert!(
        !flat.alt.contains("R\u{b2}") && !flat.svg.contains("R\u{b2}"),
        "{}",
        flat.alt
    );
    assert!(fit("[[1,1],[2,2],[3,2]]").alt.contains("R\u{b2}"));
}

#[test]
fn an_axis_without_zero_says_so() {
    let line = |ys: &str| {
        draw(
            "line_chart",
            &format!(r#""x_label":"x","y_label":"y","points":{ys}"#),
        )
        .unwrap()
    };
    assert!(line("[[1,-95],[2,-99]]").svg.contains("does not include 0"));
    assert!(!line("[[1,-5],[2,-90]]").svg.contains("does not include 0"));
}
