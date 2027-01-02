use super::*;

const STEP_ONE: &str = "Dissolving the sample in warm water for ten minutes releases the salt from the crushed rock before anything is filtered.";
const STEP_TWO: &str = "Filtering the cloudy liquid through fine paper removes the sand, and a second pass catches the smallest grains that slipped by.";
const STEP_THREE: &str = "Heating the clear liquid in a shallow dish drives off the water and leaves white crystals that can be weighed once cool.";

fn supplied(assignment: &str) -> Supplied {
    Supplied {
        assignment: assignment.to_owned(),
        assignment_shingles: shingles(assignment),
        all_shingles: shingles(assignment),
    }
}

fn doc() -> IndexedDocument {
    IndexedDocument::parse(&format!(
        "# Lab\n\n## Method\n\n{STEP_ONE}\n\n{STEP_TWO}\n\n## Result\n\n{STEP_THREE}\n"
    ))
}

fn plan(id: &str, op: EditOp, text: &str) -> Result<PlannedEdit, String> {
    plan_edit(&doc(), id, op, text, &supplied(""))
}

#[test]
fn an_ordinary_edit_touches_only_its_paragraph() {
    let out = plan("P2", EditOp::Replace, "Use a paper filter, twice.").unwrap();
    assert_eq!(out.new, 1..2);
    assert_eq!(out.unclear, None);
    assert!(out.markdown.contains(STEP_ONE) && out.markdown.contains(STEP_THREE));
    assert!(!out.markdown.contains(STEP_TWO));

    let out = plan("P1", EditOp::InsertAfter, "Wear goggles for every step.").unwrap();
    assert_eq!(out.new, 1..2);
    assert!(out.markdown.contains(&format!(
        "{STEP_ONE}\n\nWear goggles for every step.\n\n{STEP_TWO}"
    )));
}

#[test]
fn an_edit_never_touches_a_paragraph_it_does_not_name() {
    // The whole section for its first paragraph: the second one stays and is pointed out.
    let both = format!("{STEP_ONE} Stir it.\n\n{STEP_TWO}");
    let out = plan("P1", EditOp::Replace, &both).unwrap();
    assert_eq!(out.markdown.matches("smallest grains").count(), 2);
    let note = alike_note(&out.markdown, &out.text, &out.new, &supplied("")).unwrap();
    assert!(
        note.contains("[P3] in 'Method'") && !note.contains("[P1]"),
        "{note}"
    );

    // Text of another paragraph is questioned before it replaces the named one.
    for (id, text) in [("P1", STEP_TWO), ("P2", STEP_THREE)] {
        let out = plan(id, EditOp::Replace, text).unwrap();
        assert!(out.unclear.unwrap().contains("something else"));
    }

    // A longer version of the anchor is still an insertion.
    let longer = format!("{STEP_THREE} Weigh twice.");
    let out = plan("P3", EditOp::InsertAfter, &longer).unwrap();
    assert!(out.markdown.contains(&format!("{STEP_THREE}\n\n{longer}")));
    let note = alike_note(&out.markdown, &out.text, &out.new, &supplied("")).unwrap();
    assert!(note.contains("[P3] in 'Result'"), "{note}");
}

#[test]
fn unknown_ids_and_several_headings_are_refused() {
    let err = plan("P9", EditOp::Replace, "x").unwrap_err();
    assert!(err.contains("no paragraph 'P9'"), "{err}");
    let err = plan("P1", EditOp::Replace, "## Method\n\na\n\n## Result\n\nb").unwrap_err();
    assert!(err.contains("write_section"), "{err}");
}

#[test]
fn copied_ids_and_headings_are_removed_from_edit_text() {
    let out = plan(
        "P2",
        EditOp::Replace,
        "## Method\n\n[P2] Use a paper filter.",
    )
    .unwrap();
    assert!(!out.markdown.contains("[P2]"));
    assert_eq!(out.markdown.matches("## Method").count(), 1);
}

#[test]
fn repeats_ignore_tables_verse_and_supplied_wording() {
    let twice = |p: &str| IndexedDocument::parse(&format!("## A\n\n{p}\n\n## B\n\n{p}\n"));
    let prose = format!("{STEP_ONE} {STEP_TWO}");
    assert_eq!(repeats(&twice(&prose), &supplied("")).len(), 1);
    let near = format!("## A\n\n{prose}\n\n## B\n\n{prose} Then stop.\n");
    assert_eq!(
        repeats(&IndexedDocument::parse(&near), &supplied("")).len(),
        0
    );
    assert_eq!(alike_in_draft(&near, &supplied("")).len(), 1);
    assert_eq!(repeats(&twice(&prose), &supplied(&prose)).len(), 0);
    let table = "| Species | Start in mol | End in mol |\n| --- | --- | --- |\n| Magnesium metal in the flask at first | 0.0494 | 0.0094 |\n| Acid that was added to the flask later | 0.0800 | 0.0000 |";
    assert_eq!(repeats(&twice(table), &supplied("")).len(), 0);
    let chorus = "Row the little boat along\nsinging as the water bends\nround the willow and the reed\nhome before the daylight ends\nhome before the daylight ends";
    assert_eq!(repeats(&twice(chorus), &supplied("")).len(), 0);
}

#[test]
fn figures_are_compared_by_value() {
    let figures_in = |text: &str, min: usize| -> BTreeSet<String> {
        digits_in(text, min)
            .into_iter()
            .map(|f| f.written)
            .collect()
    };
    let found = figures_in("$14.4M, $60.0 million, 1,20 g, 1,200 riders, H2, 7", 1);
    let want: BTreeSet<String> = ["14.4", "60", "1.2", "1200", "7"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(found, want);
    assert!(!figures_in("task 7", 2).contains("7"));
}

#[test]
fn named_documents_are_found_in_lists_and_other_languages() {
    let labels = labels_in("Use Documents A and B. Document B: a map. Documento 2. 資料1を見る");
    let has = |stem: &str, id: &str| labels.contains(&(stem.to_owned(), id.to_owned()));
    assert!(has("document", "A") && has("document", "B"));
    assert!(has("documento", "2") && has("資料", "1"));
    let b = ("document".to_owned(), "B".to_owned());
    assert!(has_label("Documents A and B agree.", &b));
    assert!(!has_label("Document A agrees.", &b));
}

#[test]
fn markers_are_removed_and_their_claims_reported() {
    let (text, claims) = strip_working_markers(
        "[P2] It is so. Rail costs more [citation-unverified]. Buses do not.",
        "",
    );
    assert_eq!(text, "It is so. Rail costs more. Buses do not.");
    assert_eq!(claims, ["It is so. Rail costs more"]);
    let plain = "Switch (S1) is open.\n  indented [S1]";
    assert_eq!(strip_working_markers(plain, "").0, plain);
}

#[test]
fn citation_tags_are_not_prose() {
    assert_eq!(
        without_citation_tags("a [S12] b [Sx] c [S"),
        "a  b [Sx] c [S"
    );
}

#[test]
fn figures_match_by_value() {
    let same = |a: &str, b: &str| digits_in(a, 1)[0].is_in(&all_figures(b));
    assert!(same("$60.0 million", "$60,000,000") && same("$60,000,000", "60 million"));
    assert!(same("$14.4M", "14.4 (in millions)") && same("24%", "0.24 of it"));
    assert!(same("12 plants", "twelve plants") && same("0,50 g", "0.5 g"));
    assert!(!same("36", "12") && !same("$6 million", "$60,000,000"));
    assert!(!same("5%", "0.5"));
}

#[test]
fn bracketed_concentrations_stay() {
    for kept in ["[P4] = 0.20 mol/L", "[P4] is 0.20 mol/L", "[P4]/[O2] falls"] {
        assert_eq!(strip_paragraph_marker(kept, ""), kept);
    }
    assert_eq!(strip_paragraph_marker("[P4] The gas", ""), "The gas");
    assert_eq!(
        strip_paragraph_marker("[P4] The gas", "Find [P4]."),
        "[P4] The gas"
    );
}

#[test]
fn dropped_figures_are_compared_with_their_units() {
    let gone = |before: &str, after: &str| dropped_figures(before, after);
    assert_eq!(gone("a 60% cut", "$60.0 million"), ["60%"]);
    assert_eq!(gone("costs $60.0 million", "a 60% cut"), ["$60.0 million"]);
    assert_eq!(gone("$60.0 million", "$60,000,000"), Vec::<String>::new());
    assert_eq!(
        gone("60 %, 12 plants", "sixty percent of twelve"),
        Vec::<String>::new()
    );
    assert_eq!(gone("25 mL of water", "25 g of salt"), ["25 mL"]);
    assert_eq!(gone("25 mL of water", "25 of them"), Vec::<String>::new());
    // Small counts, list numbers and source tags are no figures to report.
    assert_eq!(
        gone("1. Two of 3 agree [S12].", "None."),
        Vec::<String>::new()
    );
}
