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
        .map(|c| c.excerpt)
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
    assert!(first.excerpt.contains("Chang, Raymond"), "{first:?}");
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
            &[
                "Lynch, John",
                "estudio de 2019",
                "Halper\u{ed}n Donghi, 1969",
                "Instituto de Historia",
            ],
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
    assert_eq!(report.concerns[0].excerpt, "[S2]");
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
    let draft = format!("Ridership rose 77%. [add your source]\n\n## References\n\n{invented}");
    let report = check_draft(
        &with(BRIEF, &[]),
        &draft,
        Some("> **Unfinished:** it stops early."),
    );
    assert_eq!(report.concerns[0].kind, ConcernKind::Unfinished);
    assert_eq!(
        report.concerns[0].line(),
        "Not finished: Unfinished: it stops early."
    );
    assert!(report.concerns.is_sorted_by_key(|c| c.kind));
    let lines = report.lines();
    assert_eq!(lines.len(), MAX_SHOWN + 1);
    assert!(lines[MAX_SHOWN].contains("more are in `notes/trust-check.json`"));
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
fn nothing_found_is_one_sentence_and_says_what_is_not_judged() {
    let clean = check_draft(&with("Solve 2x = 8.", &[]), "x = 4", None);
    assert_eq!(clean.lines().len(), 1);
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
fn draft_text_cannot_add_markup_to_the_handoff() {
    let draft = "## References\n\n- Evil, E. (2020). <script>alert(1)</script> *Title*. Press.\n";
    let report = check_draft(&with("Write about rivers.", &[]), draft, None);
    let shown = report.to_markdown("j");
    assert!(shown.contains("Evil, E."), "{shown}");
    assert!(!shown.contains("<script>"), "{shown}");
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
