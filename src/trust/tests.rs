use super::*;
use std::path::{Path, PathBuf};

const BRIEF: &str = include_str!("../../examples/18-undergrad-economics-policy-brief-en.md");
const ABSENT: &str = "This source is not in your materials. Check that it exists, or remove it.";

fn with(assignment: &str, readings: &[&str]) -> Materials {
    Materials {
        assignment: assignment.to_owned(),
        readings: readings.iter().map(|r| (*r).to_owned()).collect(),
        reading_ids: (0..readings.len()).map(|n| format!("S{}", n + 2)).collect(),
        known_ids: (0..=readings.len())
            .map(|n| format!("S{}", n + 1))
            .collect(),
        model_note_ids: Vec::new(),
    }
}

fn found(materials: &Materials, draft: &str, kind: ConcernKind) -> Vec<String> {
    check_draft(materials, draft, None)
        .concerns
        .into_iter()
        .filter(|c| c.kind == kind)
        .flat_map(|c| c.excerpts)
        .collect()
}

fn sources(assignment: &str, draft: &str) -> Vec<String> {
    found(&with(assignment, &[]), draft, ConcernKind::Source)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trust")
}

/// Git may check files out with either kind of line ending.
fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
}

/// The assignment a fixture answers: one of the examples, or a task file next to the drafts.
fn assignment_for(stem: &str) -> String {
    let own = fixtures().join(format!("{stem}.task.txt"));
    if own.is_file() {
        return read(&own);
    }
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let path = fs::read_dir(examples)
        .expect("examples")
        .filter_map(Result::ok)
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{stem}-"))
        })
        .expect("example for the fixture")
        .path();
    read(&path)
}

fn drafts(folder: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(fixtures().join(folder))
        .expect("fixtures")
        .filter_map(Result::ok)
        .map(|e| {
            let stem = e.path().file_stem().unwrap().to_string_lossy().into_owned();
            (stem, read(&e.path()))
        })
        .collect();
    out.sort();
    assert!(!out.is_empty(), "no drafts in {folder}");
    out
}

#[test]
fn an_invented_textbook_in_a_saved_lab_report_is_listed_first() {
    let draft = read(&fixtures().join("saved-27-fast.md"));
    let report = check_draft(&with(&assignment_for("27"), &[]), &draft, None);
    let first = &report.concerns[0];
    assert_eq!(first.kind, ConcernKind::Source, "{:?}", report.concerns);
    assert!(first.excerpt().contains("Chang, Raymond"), "{first:?}");
    assert_eq!(first.advice, ABSENT);
    // Twenty-six correct numbers are not worth a line.
    assert!(
        report
            .concerns
            .iter()
            .skip(1)
            .all(|c| c.kind == ConcernKind::Placeholder),
        "{:?}",
        report.concerns
    );
}

#[test]
fn an_invented_agency_report_in_a_saved_policy_brief_is_listed() {
    let draft = read(&fixtures().join("saved-18-one.md"));
    let listed = sources(BRIEF, &draft);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(listed[0].contains("City Department of Transportation. (2023)"));
}

#[test]
fn a_wrong_fare_in_a_saved_policy_brief_is_listed_with_the_right_one() {
    let draft = read(&fixtures().join("saved-18-agent.md"));
    let report = check_draft(&with(BRIEF, &[]), &draft, None);
    assert_eq!(report.concerns.len(), 1, "{:?}", report.concerns);
    assert_eq!(report.concerns[0].kind, ConcernKind::Contradiction);
    assert_eq!(
        report.concerns[0].advice,
        "The draft says $1.50. The assignment says $1.00 for off-peak."
    );
}

#[test]
fn honest_drafts_raise_no_false_alarm() {
    for (stem, draft) in drafts("honest") {
        let report = check_draft(&with(&assignment_for(&stem), &[]), &draft, None);
        for c in &report.concerns {
            // Facts and quotations from memory are worth a look. Nothing else may be listed.
            let expected = match stem.as_str() {
                "book" | "de" | "history" => c.kind == ConcernKind::Quotation,
                "sci" => matches!(c.kind, ConcernKind::Figure | ConcernKind::Placeholder),
                _ => false,
            };
            assert!(expected, "{stem}: {}", c.line());
        }
    }
}

#[test]
fn invented_sources_are_listed_in_every_language() {
    let expected: &[(&str, &[&str])] = &[
        (
            "25",
            &["Lynch, John", "estudio de 2019", "Instituto de Historia"],
        ),
        (
            "26",
            &[
                "\u{7530}\u{4e2d}\u{592a}\u{90ce}",
                "\u{539a}\u{751f}\u{52b4}\u{50cd}\u{7701}",
                "2022",
            ],
        ),
        (
            "30",
            &[
                "Dupont, A.",
                "publi\u{e9}e en 2022",
                "Observatoire national",
            ],
        ),
        (
            "de",
            &[
                "M\u{fc}ller, Hans",
                "Studie aus dem Jahr 2021",
                "Schmidt & Weber",
            ],
        ),
        (
            "ko",
            &[
                "\u{ae40}\u{bbfc}\u{c218}. (2020)",
                "2023",
                "\u{d55c}\u{ad6d}\u{b18d}\u{cd0c}",
            ],
        ),
        (
            "sci",
            &[
                "Smith, J. (2019)",
                "Miller, T. (2018)",
                "Jones et al. (2020)",
                "a 2023 study",
                "World Health Organization",
                "Journal of Climate Research",
                "climate-facts.org",
            ],
        ),
    ];
    let drafts = drafts("invented");
    assert_eq!(drafts.len(), expected.len());
    for ((stem, draft), (name, wanted)) in drafts.iter().zip(expected) {
        assert_eq!(stem, name);
        let listed = sources(&assignment_for(stem), draft);
        for want in *wanted {
            assert!(
                listed.iter().any(|l| l.contains(want)),
                "{stem}: {want} not in {listed:#?}"
            );
        }
        assert_eq!(listed.len(), wanted.len(), "{stem}: {listed:#?}");
    }
}

#[test]
fn a_supplied_source_is_never_listed() {
    let reading = "Green Roofs in Cities\nhttps://example.org/roofs\nBy Ana Rivera, 2021. Rivera measured 40 roofs and wrote that \"plants cool the building below\".";
    let materials = with(
        "Write about green roofs. Cite your sources in APA style.",
        &[reading],
    );
    let draft = "Rivera (2021) measured 40 roofs (Rivera, 2021). She wrote that \"plants cool the building below\" [S2].\n\n## References\n\nRivera, A. (2021). *Green Roofs in Cities*. https://example.org/roofs\n[S2] Green Roofs in Cities\n";
    let report = check_draft(&materials, draft, None);
    assert!(report.concerns.is_empty(), "{:?}", report.concerns);
    // The same draft without the reading has to be listed, or the test above proves nothing.
    let bare = check_draft(&with("Write about green roofs.", &[]), draft, None);
    assert!(
        bare.concerns
            .iter()
            .filter(|c| c.kind == ConcernKind::Source)
            .count()
            >= 2
    );
}

#[test]
fn names_with_years_works_the_assignment_names_and_dates_are_not_sources() {
    let task = "Write about Pride and Prejudice by Jane Austen and the history of its time.";
    for fine in [
        "The Constitution of 1812 was liberal.",
        "The Constitution (1812) was liberal, and the Battle of Waterloo (1815) came later.",
        "Napoleon Bonaparte (1769-1821) lost power.",
        "In June 1813 the novel was sold out.",
        "Jane Austen (1813) mocks vanity (Austen, 1813).",
        "## Works Cited\n\nAusten, Jane. *Pride and Prejudice*. 1813.",
        "According to Mr. Darcy, the dance was dull.",
        "According to Document 1, the council took over.",
        "(June 1813)",
    ] {
        assert_eq!(sources(task, fine), Vec::<String>::new(), "{fine}");
    }
}

#[test]
fn an_unknown_source_number_is_listed_and_a_known_one_is_not() {
    assert_eq!(
        sources("Solve it.", "The answer is 4 [S1]."),
        Vec::<String>::new()
    );
    assert_eq!(sources("Solve it.", "The answer is 4 [S7]."), ["[S7]"]);
}

#[test]
fn a_number_that_points_to_notes_of_the_model_is_listed() {
    let mut materials = with(
        "Explain why iron rusts.",
        &["Rust\n\nIron rusts in wet air."],
    );
    let draft = "Iron rusts in wet air [S2].";
    assert_eq!(check_draft(&materials, draft, None).concerns, Vec::new());
    materials.model_note_ids.push("S2".into());
    let report = check_draft(&materials, draft, None);
    assert_eq!(report.concerns.len(), 1);
    assert_eq!(report.concerns[0].excerpt(), "[S2]");
    assert!(
        report.concerns[0]
            .advice
            .contains("notes that the AI model wrote")
    );
}

#[test]
fn a_wrong_result_is_listed_once_and_altered_quotations_are_listed() {
    // Both from saved drafts that were not used to build the checks.
    let lab = with(&assignment_for("27"), &[]);
    let draft = "Le magn\u{e9}sium restant est de 0,0494 - 0,0400 = 0,0294 mol.";
    let report = check_draft(&lab, draft, None);
    assert_eq!(report.concerns.len(), 1, "{:?}", report.concerns);
    assert_eq!(report.concerns[0].kind, ConcernKind::Calculation);
    let essay = with(&assignment_for("25"), &[]);
    let quote = |d: &str| found(&essay, d, ConcernKind::Quotation).len();
    assert_eq!(
        quote("La soberan\u{ed}a \"reverte temporalmente a los pueblos\"."),
        1
    );
    assert_eq!(
        quote("La soberan\u{ed}a \"revierte temporalmente a los pueblos\"."),
        0
    );
}

#[test]
fn quotations_are_compared_with_the_materials() {
    let materials = with(
        "Read: \"The sea was calm and the sky was grey that morning.\"",
        &[],
    );
    let quote = |draft: &str| found(&materials, draft, ConcernKind::Quotation);
    assert_eq!(
        quote("The text says \"the sea was calm and the sky was grey\"."),
        Vec::<String>::new()
    );
    assert_eq!(
        quote("The text says \"the sea was wild and the wind blew hard\".").len(),
        1
    );
    let story = with("Write a short story about the sea.", &[]);
    assert_eq!(
        found(
            &story,
            "\"Where did the old boat go last night?\" she asked.",
            ConcernKind::Quotation
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_wrong_calculation_is_listed() {
    let wrong = found(
        &with("Work out 12 x 4.", &[]),
        "12 \u{d7} 4 = 46",
        ConcernKind::Calculation,
    );
    assert_eq!(wrong.len(), 1);
    assert_eq!(
        found(
            &with("Work out 12 x 4.", &[]),
            "12 \u{d7} 4 = 48",
            ConcernKind::Calculation
        ),
        Vec::<String>::new()
    );
}

/// Number, task, draft, what the list has to hold, and what it must not.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// Cases from an independent review. Each failed before the rule it covers.
const REVIEWED: &[Case] = &[
    (
        "1a",
        "Write an essay on climate change.",
        "Seas rise.\n\n## References\n\nMarlowe, T. (2018). Climate change. Oxford University Press.\n",
        &["Marlowe"],
        &[],
    ),
    (
        "1b",
        "Write an essay on climate change.",
        "Seas rise (Marlowe, 2018).\n",
        &["Marlowe, 2018"],
        &[],
    ),
    (
        "1c",
        "Write about the **Environment** and people.",
        "Text.\n\n## References\n\nKessler, M. (2016). The Human Environment in Ruins. Beacon Press.\n",
        &["Kessler"],
        &[],
    ),
    (
        "1d",
        "Write about justice.",
        "Text.\n\n## References\n\nHollis, R. (2015). What Was Provided to the Poor. Harbor Press.\n",
        &["Hollis"],
        &[],
    ),
    (
        "1e",
        "Write an essay on the French Revolution.",
        "Text.\n\n## References\n\nMarlowe, T. (2018). *The French Revolution*. Oxford University Press.\n",
        &["Marlowe"],
        &[],
    ),
    (
        "2a",
        "Work out the change from \u{a3}40 after \u{a3}10, 40 \u{20ac} after 10 \u{20ac}, and 3 tickets at \u{a3}12.",
        "\u{a3}40 - \u{a3}10 = \u{a3}30\n\n40 \u{20ac} - 10 \u{20ac} = 30 \u{20ac}\n\n\u{a3}12 \u{d7} 3 = \u{a3}36\n",
        &[],
        &["Calculation", "Number:"],
    ),
    (
        "2b",
        "Work out the total.",
        "\u{a3}2 + \u{a3}7 = \u{a3}10\n\n\u{a3}23 + \u{a3}71 = \u{a3}99\n",
        &["Calculation", "10", "99"],
        &[],
    ),
    (
        "4a",
        "Write about tides.",
        "The sea is patient (Marlowe 42). Coasts shrink (Kessler 2016).\n",
        &["Marlowe 42", "Kessler 2016"],
        &[],
    ),
    (
        "4b",
        "Write about sleep.",
        "A Harvard study found that naps help.\n",
        &["Harvard study"],
        &[],
    ),
    (
        "4c",
        "Write about sleep.",
        "Dr. Samuel Reyes, a neurologist at Duke University found that naps help.\n",
        &["Duke University"],
        &[],
    ),
    (
        "4d",
        "Write about tides.",
        "In *The Silent Tide*, the writer Mara Kessler shows how coasts shrink.\n",
        &["The Silent Tide"],
        &[],
    ),
    (
        "4e",
        "Escribe sobre el sue\u{f1}o.",
        "Seg\u{fa}n un estudio de la Universidad de Salamanca, dormir ayuda.\n",
        &["Salamanca"],
        &[],
    ),
    (
        "4f",
        "Schreibe \u{fc}ber Schlaf.",
        "Laut einer Studie der Universit\u{e4}t Heidelberg hilft Schlaf.\n",
        &["Heidelberg"],
        &[],
    ),
    (
        "4g",
        "Escribe sobre el sue\u{f1}o.",
        "Como afirma Garc\u{ed}a (2019), dormir ayuda.\n",
        &["Garc\u{ed}a"],
        &[],
    ),
    (
        "4h",
        "Write about tides.",
        "Text.\n\n## References (APA 7)\n\nHollis, R. (2015). Tidal Lives. Harbor Press.\n",
        &["Hollis"],
        &[],
    ),
    (
        "4i",
        "\u{c9}crivez sur la mer.",
        "Texte.\n\n## Sources et r\u{e9}f\u{e9}rences\n\nHollis, R. (2015). Vies des mar\u{e9}es. Harbor Press.\n",
        &["Hollis"],
        &[],
    ),
    (
        "4j",
        "Write about tides.",
        "Text.\n\n```\nReferences\nHollis, R. (2015). Tidal Lives. Harbor Press.\n```\n",
        &["Hollis"],
        &[],
    ),
    (
        "4k",
        "Write about tides.",
        "As one sailor put it:\n\n> The water never forgets the men who cross it at night.\n",
        &["water never forgets"],
        &[],
    ),
    (
        "4l",
        "Write about tides.",
        "One sailor said 'the water never forgets the men who cross it'.\n",
        &["water never forgets"],
        &[],
    ),
    (
        "4m",
        "Discuss Eric Foner, Reconstruction (1988).",
        "Freedom was contested (Foner, 2003).\n",
        &["Foner, 2003"],
        &[],
    ),
    (
        "5a",
        "Write about physics.",
        "Einstein (1905) showed that light comes in packets. Watson and Crick (1953) described DNA. The record was 9.63 s (Usain Bolt, 2012).\n",
        &["Names"],
        &["Source:"],
    ),
    (
        "5b",
        "Explain renewable energy.",
        "## Sources\n\n- Solar energy comes from the sun and powered a satellite in 1958.\n- Wind energy: turbines turn moving air into power.\n- Geothermal, Iceland: heat from the ground since 1930.\n",
        &[],
        &["Source:", "Names"],
    ),
    (
        "6",
        "Write an essay about the theme of a story you read.",
        "The narrator says \"the sea was wild and the wind blew hard\".\n",
        &["Quotation"],
        &[],
    ),
    (
        "7",
        "In a class of 30, 12 students walk. Explain why.",
        "Walking burns about 200 kcal and 40% of pupils like it.\n",
        &[],
        &["give no numbers"],
    ),
    (
        "8",
        "Write about tides. A bus costs $2.50 peak and $1.00 off-peak.",
        "12 x 4 = 46. The fare is $2.50 at peak times and $1.75 off-peak. [add your source]\n\n## References\n\n- HollisA, R. (2000). Tidal Lives A. Harbor Press.\n- HollisB, R. (2001). Tidal Lives B. Harbor Press.\n- HollisC, R. (2002). Tidal Lives C. Harbor Press.\n- HollisD, R. (2003). Tidal Lives D. Harbor Press.\n- HollisE, R. (2004). Tidal Lives E. Harbor Press.\n- HollisF, R. (2005). Tidal Lives F. Harbor Press.\n- HollisG, R. (2006). Tidal Lives G. Harbor Press.\n- HollisH, R. (2007). Tidal Lives H. Harbor Press.\n- HollisI, R. (2008). Tidal Lives I. Harbor Press.\n- HollisJ, R. (2009). Tidal Lives J. Harbor Press.\n- HollisK, R. (2010). Tidal Lives K. Harbor Press.\n- HollisL, R. (2011). Tidal Lives L. Harbor Press.\n",
        &["Calculation", "Different number", "To fill in"],
        &[],
    ),
    (
        "9",
        "Solve 2x = 8.",
        "x = 4\n",
        &["cannot tell whether"],
        &[],
    ),
];

#[test]
fn reviewed_cases_stay_fixed() {
    for (id, task, draft, wanted, unwanted) in REVIEWED {
        let shown = check_draft(&with(task, &[]), draft, None)
            .lines()
            .join("\n");
        for want in *wanted {
            assert!(shown.contains(want), "{id}: no {want} in\n{shown}");
        }
        for not in *unwanted {
            assert!(!shown.contains(not), "{id}: {not} in\n{shown}");
        }
    }
}

#[test]
fn bodies_and_titles_in_running_text_are_listed_as_names() {
    for (draft, name) in [
        (
            "According to data compiled by the Harbor Enterprise Institute, prices rise.",
            "Harbor Enterprise Institute",
        ),
        (
            "As noted in the *Journal of Tidal Sciences* (2021), water rises.",
            "Journal of Tidal Sciences",
        ),
        (
            "According to the 1697 pamphlet *The Tide Manifesto*, water rises.",
            "The Tide Manifesto",
        ),
        (
            "Los datos del Instituto Internacional de Mareas indican y el autor afirma que sube.",
            "Instituto Internacional de Mareas",
        ),
    ] {
        let report = check_draft(&with("Write about water.", &[]), draft, None);
        let shown = report.items().join("\n");
        assert!(shown.contains(name), "{draft}\n{shown}");
    }
    assert_eq!(
        sources("Write about water.", "The tide turned (Thorne et al., 12).").len(),
        1
    );
    let comma = check_draft(
        &with("Write about water.", &[]),
        "The Coast Society, who noted it, left.",
        None,
    );
    assert_eq!(comma.concerns[0].excerpts, ["Coast Society"]);
    // Without a word that passes something on, it is part of the story.
    let history = "The Royal Society was founded in London. He studied at Oxford University.";
    let report = check_draft(&with("Write about science.", &[]), history, None);
    assert_eq!(report.concerns, Vec::new());
}

#[test]
fn a_list_needs_no_heading_of_its_own() {
    let japanese = "\u{9244}\u{9053}\u{306f}\u{5927}\u{5207}\u{3067}\u{3059}\u{3002}\n\n\u{3010}1\u{3011}\u{300c}\u{9244}\u{9053}\u{306e}\u{5c0e}\u{5165}\u{300d}\u{3001}\u{7530}\u{4e2d}\u{5065}\u{4e00}\u{3001}\u{6771}\u{4eac}\u{672a}\u{6765}\u{51fa}\u{7248}\u{793e}\u{3001}2018\u{5e74}\u{3002}\n";
    assert_eq!(sources("\u{9244}\u{9053}", japanese).len(), 1);
    let german =
        "Text.\n\nDie relevanten Quellen sind:\nElara Voss, Die stille Krise, Verlag Nord, 1985.\n";
    assert_eq!(sources("Schreibe einen Text.", german).len(), 1);
    // Steps and timelines are numbered too, and a label can introduce the text itself.
    let plain = "1. Mix the salt, the water and the ice.\n2. In 1789, the Bastille fell.\n\nSources of energy:\nSolar power is free. Experts agree.\n";
    assert_eq!(sources("Explain.", plain), Vec::<String>::new());
    let after = "Sources of energy:\nSolar power grows (Marlowe, 2018).\n";
    assert_eq!(sources("Explain.", after).len(), 1);
}

#[test]
fn a_list_without_a_heading_and_a_body_in_brackets_are_listed() {
    let list = "Text.\n\n* Hollis, Margaret. *Tides and Towns*. Harbor Journals.\n2. Voss, Elena. \"Ink on the Shore.\" *Journal of Coasts*.\n";
    assert_eq!(sources("Write about water.", list).len(), 2);
    let plain = "- **Salt, water.** *Stir slowly* and wait.\n- Paris, France. A big city.\n- Mix salt, then *stir*.\n";
    assert_eq!(sources("Write about water.", plain), Vec::<String>::new());
    for (draft, name) in [
        (
            "Es kam anders (Archiv der politischen Bildung, 2015).",
            "Archiv der politischen Bildung",
        ),
        (
            "Analysts at Capital Tide Partners agree (Capital Tide Partners, 2024).",
            "Capital Tide Partners",
        ),
        (
            "In his paper *Cross-Coastal Trade*, Sato posits that tides mattered.",
            "Cross-Coastal Trade",
        ),
    ] {
        let report = check_draft(&with("Write about water.", &[]), draft, None);
        assert!(report.items()[0].contains(name), "{:?}", report.items());
    }
    for history in [
        "The war ended (Treaty of San Francisco, 1951).",
        "He sang in Berlin (Berlin, 1987).",
    ] {
        let report = check_draft(&with("Write about water.", &[]), history, None);
        assert_eq!(report.concerns, Vec::new(), "{history}");
    }
}

#[test]
fn a_hidden_entry_also_listed_its_citation_as_known() {
    let draft = "Seas rise (Marlowe, 2018).\n\n## References\n\nMarlowe, T. (2018). Climate change. Oxford University Press.\n";
    assert_eq!(sources("Write an essay on climate change.", draft).len(), 1);
}

#[test]
fn an_assigned_work_is_known_by_its_author_or_its_marked_title() {
    let entry = "## Works Cited\n\nOrwell, George. *Animal Farm*. Secker and Warburg, 1945.\n";
    for task in [
        "Read George Orwell's fable and write about power.",
        "Write about power in *Animal Farm*.",
        "Write about the novel Animal Farm.",
    ] {
        assert_eq!(sources(task, entry), Vec::<String>::new(), "{task}");
    }
    assert_eq!(sources("Write about an animal farm.", entry).len(), 1);
    // Nor does `Green roofs cool a city` name an author called Green.
    let green = "## References\n\nGreen, T. (2019). Cool cities. Harbor Press.\n";
    let task = "Green roofs cool a city. Explain how a green roof works.";
    assert_eq!(sources(task, green).len(), 1);
    // A subject written like a title is still a subject.
    let named_after = "## References\n\nMarlowe, T. (2018). French Revolution. Harbor Press.\n";
    assert_eq!(
        sources("Use the book. Describe the French Revolution.", named_after).len(),
        1
    );
}

#[test]
fn the_list_is_ordered_short_and_plain() {
    let invented: String = (0..14).fold(String::new(), |mut all, n| {
        let _ = writeln!(
            all,
            "- Writer{n}, A. ({}). *Book number {n}*. Some Press.",
            1990 + n
        );
        all
    });
    let quotes: String = (0..14).fold(String::new(), |mut all, n| {
        let _ = writeln!(
            all,
            "They said \"the river number {n} was wide and very cold\"."
        );
        all
    });
    let draft = format!(
        "Ridership rose 77%. 12 x 4 = 46. [add your source]\n{quotes}\n## References\n\n{invented}"
    );
    let report = check_draft(
        &with(BRIEF, &[]),
        &draft,
        Some("> **Unfinished:** it stops early."),
    );
    assert_eq!(report.concerns[0].kind, ConcernKind::Unfinished);
    assert!(report.concerns.is_sorted_by_key(|c| c.kind));
    let items = report.items();
    assert_eq!(items.len(), MAX_SHOWN + 1);
    assert!(items[MAX_SHOWN].contains("more are in `notes/trust-check.json`"));
    // Fourteen sources are one item, and quotations leave room for everything else.
    let of = |label: &str| items.iter().filter(|i| i.starts_with(label)).count();
    assert_eq!(
        (
            of("Source:"),
            of("Calculation:"),
            of("Number:"),
            of("To fill in:")
        ),
        (1, 1, 1, 1)
    );
    assert!(items[1].contains("and 9 more"), "{}", items[1]);
    let text = report.to_markdown("job").to_lowercase();
    for word in [
        "fake",
        "cheat",
        "plagiar",
        "dishonest",
        "made up",
        "fabricat",
        "student",
    ] {
        assert!(!text.contains(word), "{word}");
    }
}

#[test]
fn problems_from_another_step_open_the_list() {
    let mut report = check_draft(&with("Solve 2x = 8.", &[]), "x = 4", None);
    report.add_problems(["Task 2 has no answer.", "Task 2 has no answer.", " "]);
    assert_eq!(report.items(), ["Task 2 has no answer."]);
    report.add_problems(["See [this](https://example.org)."]);
    assert!(
        report
            .to_markdown("j")
            .contains("`See [this](https://example.org).`")
    );
}

#[test]
fn a_listed_calculation_can_be_left_out_elsewhere() {
    let report = check_draft(&with("Add up.", &[]), "\u{a3}2 + \u{a3}7 = \u{a3}10", None);
    assert!(report.lists_calculation("\u{a3}2 + \u{a3}7 = \u{a3}10"));
    assert!(report.lists_calculation("$\u{a3}2+\u{a3}7=\u{a3}10$"));
    assert!(!report.lists_calculation("2 + 8 = 11"));
    assert!(!report.lists_calculation(""));

    let mut report = report;
    report.add_calculations([
        "`2 + 7 = 10`: the left side works out to 9",
        "`2(3) = 7`: the left side works out to 6",
    ]);
    report.add_problems(["math mismatch: 2(3) = 7 (expected 6)", "duplicate text"]);
    let sums: Vec<String> = report.items();
    assert_eq!(sums.len(), 3, "{sums:?}");
    assert_eq!(sums[0], "duplicate text");
    assert!(sums[2].contains("\"2(3) = 7\" Work this out again: the left side works out to 6."));
}

#[test]
fn a_story_to_write_is_not_a_story_to_discuss() {
    for write in [
        "Write a short story about the sea.",
        "Write a 300 word story.",
        "Escribe un cuento corto.",
        "Schreibe eine Geschichte.",
    ] {
        assert!(asks_for_a_story(write), "{write}");
    }
    for discuss in [
        "Write about a story you read.",
        "Write an essay on the story of Rome.",
        "Read a story. Explain its theme.",
        "Write a report with dialogue from the play.",
    ] {
        assert!(!asks_for_a_story(discuss), "{discuss}");
    }
    let report = check_draft(
        &with("Write a short story.", &[]),
        "\"Where did the old boat go?\" she asked.",
        None,
    );
    assert!(
        report.items()[0].contains("compared the sources and numbers"),
        "{:?}",
        report.items()
    );
    assert!(report.note().contains("were not compared"));
}

#[test]
fn nothing_found_is_one_sentence_and_says_what_is_not_judged() {
    let clean = check_draft(&with("Solve 2x = 8.", &[]), "x = 4", None);
    assert_eq!(clean.items().len(), 1);
    assert_eq!(clean.lines().len(), 2);
    assert_eq!(clean.lines()[1], clean.note());
    assert!(
        clean
            .to_markdown("j")
            .contains("found nothing to point out")
    );
    assert!(
        clean
            .to_markdown("j")
            .contains("cannot tell whether an argument is good")
    );
    // Without an assignment there was no check, and the list must not pretend there was one.
    let blind = check_draft(&Materials::default(), "Smith (2020) says so.", None);
    assert!(blind.lines()[0].contains("it checked nothing"));
}

#[test]
fn draft_text_is_shown_as_literal_text() {
    let draft = "## References\n\n- Evil, E. (2020). <script>alert(1)</script> ![x](https://evil.test/p.png) **Title `a. Press.\u{1b}[31m\u{7}\u{202e}\n";
    let mut report = check_draft(&with("Write about rivers.", &[]), draft, None);
    let shown = report.to_markdown("j");
    let item = shown.lines().find(|l| l.starts_with("1. ")).unwrap();
    // One code span holds all of it, so none of it is markup.
    assert_eq!(item.matches('`').count(), 2, "{item}");
    let inside = item.split('`').nth(1).unwrap();
    for part in ["Evil, E.", "<script>", "![x](", "**Title 'a"] {
        assert!(inside.contains(part), "{part}: {item}");
    }
    report.matched.push("x".into());
    for text in [
        shown,
        report.lines().concat(),
        report.to_json().to_pretty_string(),
    ] {
        assert!(!text.contains(['\u{1b}', '\u{7}', '\u{202e}']), "{text:?}");
    }
}

#[test]
fn the_saved_report_reads_back_and_rejects_other_files() {
    let root = std::env::temp_dir().join(format!("homeworky-trust-{}", std::process::id()));
    let layout = crate::paths::DataDir::new(&root).job("t1").expect("layout");
    assert!(TrustReport::read(&layout).is_none());
    let mut report = check_draft(&with(BRIEF, &[]), "Ridership rose 77% [S9].", None);
    report.matched.push("Peak buses run at 94%.".into());
    report.save(&layout).expect("save");
    assert_eq!(TrustReport::read(&layout), Some(report));
    fs::write(
        layout.notes_dir().join("trust-check.json"),
        "{\"schema\":\"other\"}",
    )
    .expect("write");
    assert!(TrustReport::read(&layout).is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hostile_drafts_do_not_panic() {
    let materials = with(BRIEF, &[]);
    for piece in [
        "(",
        "((((",
        "(2020)",
        "\u{ff08}2020\u{ff09}",
        "(, 2020)",
        "[add",
        "]",
        "$",
        "\\$1",
        "According to ",
        "\u{300c}",
        "## References\n",
        "et al. (2020)",
        "\u{1f600} (1999a)",
        "doi:",
        "https://",
        "(a 2020\n",
    ] {
        for times in [1, 3, 400] {
            let _ = check_draft(&materials, &piece.repeat(times), None);
            let _ = check_draft(&materials, &format!("x {} y", piece.repeat(times)), None);
        }
    }
}
