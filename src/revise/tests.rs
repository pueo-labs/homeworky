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
    assert_eq!(out.replaced, ["P2"]);
    assert!(!out.redirected);
    assert!(out.markdown.contains(STEP_ONE) && out.markdown.contains(STEP_THREE));
    assert!(!out.markdown.contains(STEP_TWO));

    let out = plan("P1", EditOp::InsertAfter, "Wear goggles for every step.").unwrap();
    assert_eq!(out.replaced, Vec::<String>::new());
    assert!(out.markdown.contains(&format!(
        "{STEP_ONE}\n\nWear goggles for every step.\n\n{STEP_TWO}"
    )));
}

#[test]
fn text_decides_which_paragraphs_it_rewrites() {
    // The whole section for its first paragraph.
    let both = format!("{STEP_ONE} Stir it.\n\n{STEP_TWO}");
    let out = plan("P1", EditOp::Replace, &both).unwrap();
    assert_eq!(out.replaced, ["P1", "P2"]);
    assert!(out.redirected);
    assert_eq!(out.markdown.matches("crushed rock").count(), 1);
    assert_eq!(out.markdown.matches("smallest grains").count(), 1);

    // The neighbour's text under the wrong ID leaves the named paragraph alone.
    let out = plan("P1", EditOp::Replace, &STEP_TWO.replace("cloudy ", "")).unwrap();
    assert_eq!(out.replaced, ["P2"]);
    assert!(out.markdown.contains(STEP_ONE));

    // Another section's text.
    let out = plan("P2", EditOp::Replace, &STEP_THREE.replace("white ", "")).unwrap();
    assert_eq!(out.replaced, ["P3"]);
    assert!(out.markdown.contains(STEP_TWO));

    // A longer version of the anchor is not an insertion.
    let out = plan(
        "P3",
        EditOp::InsertAfter,
        &format!("{STEP_THREE} Weigh twice."),
    )
    .unwrap();
    assert_eq!(out.replaced, ["P3"]);
}

#[test]
fn text_spanning_sections_and_unknown_ids_are_refused() {
    let err = plan(
        "P1",
        EditOp::Replace,
        &format!("{STEP_TWO}\n\n{STEP_THREE}"),
    )
    .unwrap_err();
    assert!(err.contains("more than one section"), "{err}");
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
    assert_eq!(repeats(&twice(&prose), &supplied(&prose)).len(), 0);
    let table = "| Species | Start in mol | End in mol |\n| --- | --- | --- |\n| Magnesium metal in the flask at first | 0.0494 | 0.0094 |\n| Acid that was added to the flask later | 0.0800 | 0.0000 |";
    assert_eq!(repeats(&twice(table), &supplied("")).len(), 0);
    let chorus = "Row the little boat along\nsinging as the water bends\nround the willow and the reed\nhome before the daylight ends\nhome before the daylight ends";
    assert_eq!(repeats(&twice(chorus), &supplied("")).len(), 0);
}

#[test]
fn figures_are_compared_by_value() {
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
    );
    assert_eq!(text, "It is so. Rail costs more. Buses do not.");
    assert_eq!(claims, ["It is so. Rail costs more"]);
    let plain = "Switch (S1) is open.\n  indented [S1]";
    assert_eq!(strip_working_markers(plain).0, plain);
    // The assignment's own S1 is a name, not a citation.
    let ids = || ["S1"].into_iter();
    assert_eq!(
        normalize_citation_form("Switch (S1) is open.", ids(), "Close S1."),
        "Switch (S1) is open."
    );
    assert_eq!(normalize_citation_form("So (S1).", ids(), ""), "So [S1].");
}

#[test]
fn citation_tags_are_not_prose() {
    assert_eq!(
        without_citation_tags("a [S12] b [Sx] c [S"),
        "a  b [Sx] c [S"
    );
}
