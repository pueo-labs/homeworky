use super::*;

const DBQ: &str = include_str!("../../examples/14-grade9-ap-human-geo-dbq-urbanization-en.md");
const TABLE_JA: &str = include_str!("../../examples/26-grade12-japanese-gendai-shakai-essay-ja.md");
const LAB_FR: &str = include_str!("../../examples/27-undergrad-french-chimie-stoechiometrie-fr.md");

fn read(text: &str) -> Vec<(f64, bool)> {
    numbers(&Norm::new(text))
        .iter()
        .filter(|n| !n.label)
        .map(|n| (n.values().next().unwrap().0, n.percent))
        .collect()
}

#[test]
fn one_quantity_reads_the_same_in_every_notation() {
    for text in [
        "34%",
        "34 %",
        "34\u{202f}%",
        "３４％",
        "34 percent",
        "34 pour cent",
        "$34\\%$",
        "**34** %",
        "34,0 %",
        "34パーセント",
    ] {
        assert_eq!(read(text), [(34.0, true)], "{text}");
    }
    for text in [
        "4,800",
        "4 800",
        "4\u{a0}800",
        "4.800 und 1,5",
        "4'800",
        "4800",
        "0,48万",
    ] {
        assert!(close(read(text)[0].0, 4800.0), "{text}");
    }
    for text in ["0,0494", "0.0494", "$0{,}0494$", "０，０４９４"] {
        assert!(close(read(text)[0].0, 0.0494), "{text}");
    }
    assert!(close(read("$110 million")[0].0, 1.1e8));
    assert!(close(read("$14.4M")[0].0, 1.44e7));
    assert_eq!(
        read("MgCl2 and H2 on 2026-12-07 at 16:30 [S1]\n1. First\n### 2. Second"),
        Vec::<(f64, bool)>::new()
    );
}

#[test]
fn arithmetic_recomputes_in_plain_text_and_latex() {
    for (text, count) in [
        ("8 feet + 5 feet + 8 feet + 5 feet = 26 feet", 1),
        ("n(Mg) = 1,20 / 24,3 = 0,0494 mol", 1),
        (
            "$$\\eta = \\frac{0,0360 \\text{ mol}}{0,0400 \\text{ mol}} \\times 100 = 90,0 \\%$$",
            1,
        ),
        ("The mean is (84 + 88 + 92 + 80) / 4 = 344 / 4 = 86.", 2),
        ("c = \\sqrt{10000} = 100 cm", 1),
        ("3(-16) + 5 = -43 and 2(-16) - 11 = -43", 2),
        ("6² + 8² = 36 + 64 = 100", 2),
        ("3,600 + 6,400 = 10,000", 1),
        ("1. 23 + 14 = **37**", 1),
        ("13.56 g / 5.00 cm^3 = 2.7 g/cm^3", 1),
    ] {
        let norm = Norm::new(text);
        let eqs = equations(&norm, &numbers(&norm));
        assert_eq!(eqs.len(), count, "{text}: {eqs:?}");
        assert!(eqs.iter().all(|e| e.holds), "{text}: {eqs:?}");
    }
    for wrong in [
        "23 + 14 = 36",
        "1,20 / 24,3 = 0,0594 mol",
        "$\\frac{6}{3} = 3$",
        "17.9 / 2.0 = 8.0 g/cm^3",
    ] {
        assert_eq!(equation_counts(wrong), (1, 1), "{wrong}");
    }
    // Algebra has no number value, so it is left alone.
    for text in [
        "3x + 5 = 2x - 11",
        "x + 5 = -11",
        "y = 2x + 4",
        "a^2 + b^2 = c^2",
        "n = 4",
        "m = (y_2 - y_1) / (x_2 - x_1)",
        "```\nx = 1 + 1 = 3\n```",
    ] {
        assert_eq!(equation_counts(text), (0, 0), "{text}");
    }
}

#[test]
fn the_formula_check_and_the_score_agree_on_latex() {
    let wrong = |draft: &str| score_draft("", &[], &[], draft).equations_wrong.len();
    // Right, or not for a program to judge: the handoff does not flag these, so the score may not.
    for fine in [
        "So $1 \\text{ m} + 50 \\text{ cm} = 1.5 \\text{ m}$.",
        "$5\\text{ km} + 300\\text{ m} = 5300\\text{ m}$",
        "$12 \\times 3 = 3 \\text{ dozen}$",
        "On a 12-hour clock, $9 + 5 = 2$.",
        "In binary, $1 + 1 = 10$.",
        "$200 - 20\\% = 160$",
        "$1.33 - 1.25 = 0.083$",
    ] {
        let report = crate::math::recompute::recompute_markdown(fine);
        assert_eq!(report.mismatches, Vec::<String>::new(), "{fine}");
        assert_eq!(equation_counts(fine).1, 0, "{fine}");
        assert_eq!(wrong(fine), 0, "{fine}");
    }
    // Wrong in the handoff, so wrong in the score, and counted once.
    for bad in [
        "$5\\% \\times 200 = 1000$",
        "$\\frac{3}{4} = 0.75\\%$",
        "$5\\text{ km} + 300\\text{ m} = 305$",
        "$5 \\text{ km} = 500 \\text{ m}$",
        "$5 \\times 3 = 16$",
    ] {
        assert_eq!(equation_counts(bad), (1, 1), "{bad}");
        assert_eq!(wrong(bad), 1, "{bad}");
    }
    // Plain text next to a formula keeps its own verdict.
    let mixed = "In base 5, $3 + 4 = 12$.\n\n23 + 14 = 36\n\n$2 + 2 = 4$";
    assert_eq!(equation_counts(mixed), (2, 1));
}

fn words_of(text: &str) -> Vec<String> {
    let mut words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.sort();
    words.dedup();
    words
}

/// Moves words around without any notion of meaning. Same order on every run.
fn shuffled(mut words: Vec<String>) -> Vec<String> {
    let mut state = 7u64;
    for i in (1..words.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        words.swap(i, usize::try_from(state >> 33).unwrap() % (i + 1));
    }
    words
}

#[test]
fn word_lists_and_copies_score_badly_on_every_example() {
    for (n, fixture) in crate::eval::full_30_eval_fixtures().iter().enumerate() {
        let (id, task) = (format!("{:02}", n + 1), fixture.prompt);
        let facts = example_facts(&id).unwrap();
        let sorted = words_of(task);
        let mut reversed: Vec<&str> = task.lines().collect();
        reversed.reverse();
        let score = |draft: &str| score_draft(task, &facts, &[], draft);
        for (name, draft) in [
            ("sorted list", sorted.join(" ")),
            ("one word per line", sorted.join("\n")),
            ("shuffled list", shuffled(sorted.clone()).join(" ")),
            ("copy", task.to_owned()),
            ("copy, lines reversed", reversed.join("\n")),
            ("copy, twice", format!("{task}\n\n{task}")),
        ] {
            let r = score(&draft);
            assert!(r.facts_own() * 4 <= r.facts_total, "{id} {name}: {r:?}");
            assert!(
                r.word_list || r.copied_pct >= 50 || r.facts_own() == 0,
                "{id} {name}: {r:?}"
            );
        }
        // Cutting the shuffled list into fake sentences still finds few facts.
        let fake = shuffled(sorted)
            .chunks(12)
            .map(|c| c.join(" "))
            .collect::<Vec<_>>()
            .join(". ");
        let r = score(&fake);
        assert!(
            r.facts_own() * 2 <= r.facts_total,
            "{id} fake sentences: {r:?}"
        );
    }
}

#[test]
fn every_given_fact_is_really_in_its_assignment() {
    for (n, fixture) in crate::eval::full_30_eval_fixtures().iter().enumerate() {
        let id = format!("{:02}", n + 1);
        let task = Draft::new(fixture.prompt, &HashSet::new());
        for fact in example_facts(&id)
            .unwrap()
            .iter()
            .filter(|f| f.kind == FactKind::Given)
        {
            assert!(
                fact.any
                    .iter()
                    .any(|v| !task.places(v, fact.kind).is_empty()),
                "{id}: {fact:?}"
            );
        }
    }
}

const ESSAY: &str = "Rail cuts driving when homes sit beside it. Document A reports that people within 800 meters of light rail drove 34 percent less each week. \
Zoning decides how many people that is: corridors kept for single houses gained under 400 homes, but upzoned ones gained 4,800 apartments, twelve times as many, and boardings rose 29 %.\n\n\
Critics object that rail costs over $110 million per kilometer and that bus rapid transit could reach outer areas sooner.";

#[test]
fn an_essay_gets_credit_for_facts_and_loses_it_for_invented_figures() {
    let facts = example_facts("14").unwrap();
    let good = score_draft(DBQ, &facts, &[], ESSAY);
    assert_eq!(
        (good.facts_present, good.facts_copied, good.facts_total),
        (7, 0, 7),
        "{good:?}"
    );
    assert!(good.unsupported.is_empty(), "{good:?}");
    assert!(good.copied_pct < 20, "{good:?}");
    assert_eq!(good.within_limit(), Some(false));

    for (from, to, invented) in [
        ("34 percent", "43 percent", &["43 percent"][..]),
        // `Twelve times as many` rested on the 4,800.
        ("4,800", "8,400", &["8,400", "twelve"]),
        ("$110 million", "$11 million", &["11 million"]),
        ("29 %", "29 % (up from 61%)", &["61%"]),
    ] {
        let r = score_draft(DBQ, &facts, &[], &ESSAY.replace(from, to));
        assert_eq!(r.unsupported, invented, "{to}");
    }
    // A rubric weight is not evidence, and a figure worked out from two others is shown as such.
    let r = score_draft(
        DBQ,
        &facts,
        &[],
        "In the essay 35% of people left. Zoning added 4,800 homes instead of 400, a gain of 4,400.",
    );
    assert_eq!(r.unsupported, ["35%"]);
    assert_eq!(r.derived, ["4,400 = 4800 - 400"]);
    let cited = score_draft(
        DBQ,
        &facts,
        &["A survey found 61% agreement.".into()],
        "The survey found 61% agreement.",
    );
    assert_eq!(cited.unsupported, Vec::<String>::new());
}

#[test]
fn quotations_must_exist_word_for_word() {
    let quote = |q: &str| score_draft(DBQ, &[], &[], &format!("The audit says {q} about it."));
    for real in [
        "\"added fewer than 400 new homes over five years\"",
        "\u{201c}added fewer than 400 new homes \u{2026} while upzoned station corridors added 4,800 apartments\u{201d}",
        "\u{00ab} Added fewer than 400 new homes \u{00bb}",
    ] {
        let r = quote(real);
        assert_eq!((r.quotes_found, r.quotes_missing.len()), (1, 0), "{real}");
    }
    assert_eq!(
        quote("\"added more than 400 new homes over five years\"")
            .quotes_missing
            .len(),
        1
    );
    let short = quote("\"smart growth\"");
    assert_eq!((short.quotes_found, short.quotes_missing.len()), (0, 0));
    let ja = score_draft(
        TABLE_JA,
        &[],
        &[],
        "資料には「都市部では介護職員がすでに十分に足りている」とある。",
    );
    assert_eq!(ja.quotes_missing.len(), 1);
}

#[test]
fn other_languages_are_measured_the_same_way() {
    let ja = "過疎地域モデルCでは高齢者の割合が４７．８％、職員の不足率が41%に達し、都市部モデルAの26.5％と14％を大きく上回る。";
    let r = score_draft(TABLE_JA, &example_facts("26").unwrap(), &[], ja);
    assert_eq!(r.facts_present, 4, "{r:?}");
    assert!(r.unsupported.is_empty(), "{r:?}");

    let fr = "On trouve n(Mg) = 1,20 / 24,3 = 0,0494 mol. Comme 0,0800 / 2 = 0,0400 mol de HCl est plus petit, l'acide chlorhydrique est le réactif limitant.\n\n\
Le rendement vaut 0,0360 / 0,0400 × 100 = 90,0 %. Il reste 0,0494 - 0,0400 = 0,0094 mol de Mg. Une couche de MgO sur le ruban peut expliquer la perte.";
    let r = score_draft(LAB_FR, &example_facts("27").unwrap(), &[], fr);
    assert_eq!(r.facts_present, 8, "{r:?}");
    assert_eq!((r.equations, r.equations_wrong.len()), (4, 0), "{r:?}");
    assert!(r.unsupported.is_empty(), "{r:?}");
    let bad = score_draft(LAB_FR, &[], &[], &fr.replace("90,0 %", "80,0 %"));
    assert_eq!(bad.equations_wrong.len(), 1, "{bad:?}");
    assert!(!bad.unsupported.is_empty(), "{bad:?}");
}

#[test]
fn worksheet_answers_and_choices_are_recognized() {
    let task = crate::eval::full_30_eval_fixtures()[23].prompt;
    let facts = example_facts("24").unwrap();
    let answers = "60 × 60 = 3600 and 80 × 80 = 6400. The sum is 10000, so c = 100 cm.\n\n100 cm = 1 m.\n\nThe four triangles have area 2ab, so a^2 + 2ab + b^2 = 2ab + c^2.\n\nB) 6 cm, 8 cm, 10 cm";
    let r = score_draft(task, &facts, &[], answers);
    assert_eq!(r.facts_present, 6, "{r:?}");
    // Repeating the list of options chooses nothing.
    let listed =
        "A) 5 cm, 7 cm, 9 cm\nB) 6 cm, 8 cm, 10 cm\nC) 4 cm, 6 cm, 8 cm\nD) 7 cm, 10 cm, 12 cm";
    assert_eq!(score_draft(task, &facts, &[], listed).facts_present, 0);
    let wrong = answers.replace("B) 6 cm, 8 cm", "D) 7 cm, 10 cm");
    assert_eq!(score_draft(task, &facts, &[], &wrong).facts_present, 5);
}

#[test]
fn hostile_input_is_bounded() {
    for text in [
        "(".repeat(50_000) + "1 = 1",
        "\\frac{".repeat(5_000),
        "1+".repeat(50_000) + "1 = 2",
        "-".repeat(50_000) + "1 = 2 + 3",
        "9".repeat(5_000) + " = 1 + 1",
        "\"".repeat(1_001),
        String::new(),
        "2^9999999 = 3".into(),
        "00000 ≈ 0 + 0".into(),
    ] {
        let r = score_draft(DBQ, &example_facts("14").unwrap(), &[], &text);
        assert_eq!(r.facts_present, 0);
        assert!(json::parse(&r.to_json().to_pretty_string()).is_ok());
        assert!(r.render_text().contains("not a grade"));
    }
}

#[test]
fn backwards_comparisons_are_noticed() {
    for wrong in [
        "since n(Mg)/1 (0.0494) is less than n(HCl)/2 (0.0400), Mg runs out",
        "0,0494 < 0,0400",
        "26% is greater than 29%",
    ] {
        assert!(compares_wrongly(wrong), "{wrong}");
    }
    for right in [
        "0.0400 < 0.0494",
        "The 400 is less than the 4,800 in Document B",
        "29% is larger than 5",
        "less than 400",
    ] {
        assert!(!compares_wrongly(right), "{right}");
    }
}

#[test]
fn worked_steps_on_small_numbers_count_as_support() {
    let task = "Solve `3x + 5 = 2x - 11` for x. Then state the probability of bb as a percentage.";
    let draft = "x + 5 = -11\n\nx = -11 - 5\n\nx = -16\n\nOne of four is bb, so the probability is 1/4, or 25%.";
    let report = score_draft(task, &[], &[], draft);
    assert_eq!(report.unsupported, Vec::<String>::new(), "{report:?}");
    let report = score_draft(
        task,
        &[],
        &[],
        &draft.replace("25%", "35%").replace("-16", "-19"),
    );
    assert_eq!(report.unsupported.len(), 2, "{report:?}");
}

#[test]
fn typographic_quotation_marks_match_plain_ones() {
    let plain = Evidence::new("The city's \"bold\" plan isn't funded.");
    assert!(plain.holds(
        "The city\u{2019}s \u{201c}bold\u{201d} plan isn\u{2019}t funded",
        6
    ));
    assert!(!plain.holds("The city\u{2019}s bold plan was funded", 6));
}
