//! Wave 109: Cell dependency tracing, non-table source passage anchoring, exact-rational
//! display-rounding vs real-discrepancy controls, and Wave 105 French lab draft regressions (#55).

use homeworky::cli;
use homeworky::inventory::{
    DiscrepancyKind, RoundingPolicy, SensitivityFinding, TableSelection,
    compare_perturbation_with_policy, compare_tables_with_policy, trace_cell_dependencies,
};
use homeworky::json;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const FRENCH_BEFORE_SOURCE: &str = "\
# Compte Rendu de TP de Chimie : Stoechiometrie (Donnees initiales)

Donnees experimentales mesurees :
- Reactif Mg : quantite initiale 0,0494 mol, consommation initiale de reference 0,0494 mol.
- Reactif Cu : quantite initiale 0,0494 mol, consommation 0,0100 mol.

| Article | Initial | Utilisé | Unité | Note |
| --- | --- | --- | --- | --- |
| Mg | 0,0494 | 0,0494 | mol | ruban |
| Cu | 0,0494 | 0,0100 | mol | temoin |
";

const FRENCH_AFTER_SOURCE: &str = "\
# Compte Rendu de TP de Chimie : Stoechiometrie (Donnees revisees)

Donnees experimentales mesurees :
- Masse de magnesium introduite : m(Mg) = 1,20 g, soit Mg = 0,0494 mol et consommation HCl/2 pour Mg = 0,0400 mol.
- Reactif temoin Cu : quantite initiale 0,0494 mol, consommation 0,0100 mol.
- Bilan attendu total apres reaction : 0,0488 mol.

| Article | Initial | Utilisé | Unité | Note |
| --- | --- | --- | --- | --- |
| Mg | 0,0494 | 0,0400 | mol | ruban revise |
| Cu | 0,0494 | 0,0100 | mol | temoin |
";

const FRENCH_STALE_DRAFT: &str = "\
# Compte Rendu de TP de Chimie

Tableau bilan de matiere :

| Article | Reste | Utilisé | Initial | Unité | Note |
| --- | --- | --- | --- | --- | --- |
| Cu | 0,0394 | 0,0100 | 0,0494 | mol | copie |
| Mg | 0,0000 | 0,0494 | 0,0494 | mol | ancien calcul |
| Total | 0,0394 | | | mol | |
";

const FRENCH_EXACT_SIX_DECIMAL_SOURCE: &str = "\
# TP de Chimie (Precision etendue)

Mesure de precision : pour Mg, la quantite initiale est 0,049383 mol (arrondie a 0,0494 mol en texte) et la consommation est 0,040000 mol.
Reactif Cu : 0,049400 mol initial, 0,010000 mol consomme.

| Article | Initial | Utilisé | Unité |
| --- | --- | --- | --- |
| Mg | 0,049383 | 0,040000 | mol |
| Cu | 0,049400 | 0,010000 | mol |
";

const FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT: &str = "\
# TP de Chimie (Bilan arrondi a 4 decimales)

| Article | Initial | Utilisé | Unité | Reste |
| --- | --- | --- | --- | --- |
| Mg | 0,049383 | 0,040000 | mol | 0,0094 |
| Cu | 0,049400 | 0,010000 | mol | 0,0394 |
| Total | | | mol | 0,0488 |
";

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "homeworky-w109-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn run_inventory_cli(extra: &[&str]) -> (u8, String, String) {
    let mut cmd_args: Vec<String> = vec!["check".into(), "--inventory".into()];
    cmd_args.extend(extra.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&cmd_args, &mut std::io::empty(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).expect("utf8 stdout"),
        String::from_utf8(err).expect("utf8 stderr"),
    )
}

#[test]
fn french_wave105_stale_zero_remainder_traces_input_cells_passages_and_total_dependents() {
    let sel = TableSelection {
        source_table: Some(1),
        draft_table: Some(1),
        before_table: Some(1),
    };

    // 1. Selecting Mg traces exact source table cells, French prose passage, and Total dependent.
    let mg_trace = trace_cell_dependencies(
        FRENCH_AFTER_SOURCE,
        FRENCH_STALE_DRAFT,
        sel,
        "Mg",
        RoundingPolicy::Exact,
    )
    .expect("trace Mg");
    assert!(!mg_trace.matches);
    assert!(!mg_trace.inputs_match);
    assert_eq!(mg_trace.expected, "0,0094");
    assert_eq!(mg_trace.displayed.raw, "0,0000");
    assert_eq!(mg_trace.discrepancy.kind, DiscrepancyKind::RealDiscrepancy);
    assert_eq!(mg_trace.discrepancy.delta, "-0,0094");
    assert_eq!(mg_trace.dependents, vec!["Total".to_owned()]);
    assert!(
        mg_trace
            .source_passages
            .iter()
            .any(|p| p.line == 4 && p.matched_values.iter().any(|v| v == "0,0400")),
        "expected Mg prose passage on line 4 with 0,0400, got {:?}",
        mg_trace.source_passages
    );

    // 2. Selecting Total traces all contributing source precedents and French bilan passage.
    let total_trace = trace_cell_dependencies(
        FRENCH_AFTER_SOURCE,
        FRENCH_STALE_DRAFT,
        sel,
        "Total",
        RoundingPolicy::Exact,
    )
    .expect("trace Total");
    assert!(!total_trace.matches);
    assert_eq!(total_trace.expected, "0,0488");
    assert_eq!(total_trace.displayed.raw, "0,0394");
    assert_eq!(total_trace.precedents.len(), 2);
    assert!(
        total_trace
            .source_passages
            .iter()
            .any(|p| p.line == 6 && p.matched_values.iter().any(|v| v == "0,0488")),
        "expected Total prose passage on line 6 with 0,0488, got {:?}",
        total_trace.source_passages
    );

    // 3. Perturbation check catches Mg and Total as stale_copied_from_before while Cu stays invariant.
    let pert = compare_perturbation_with_policy(
        FRENCH_BEFORE_SOURCE,
        FRENCH_AFTER_SOURCE,
        FRENCH_STALE_DRAFT,
        sel,
        RoundingPolicy::Exact,
    )
    .expect("perturbation");
    assert!(!pert.all_match);
    assert_eq!(pert.dependent_keys, vec!["Mg", "Total"]);
    assert_eq!(pert.unaffected_keys, vec!["Cu"]);
    let by_key = |k: &str| pert.rows.iter().find(|r| r.key == k).expect("row");
    assert_eq!(
        by_key("Mg").finding,
        SensitivityFinding::StaleCopiedFromBefore
    );
    assert_eq!(
        by_key("Total").finding,
        SensitivityFinding::StaleCopiedFromBefore
    );
    assert_eq!(by_key("Cu").finding, SensitivityFinding::InvariantMatch);

    // 4. Even under opt-in display-rounding, Wave 105 stale zero remainder NEVER falsely passes.
    let rounded_attempt = compare_perturbation_with_policy(
        FRENCH_BEFORE_SOURCE,
        FRENCH_AFTER_SOURCE,
        FRENCH_STALE_DRAFT,
        sel,
        RoundingPolicy::DisplayedPrecision,
    )
    .expect("perturbation with rounding");
    assert!(!rounded_attempt.all_match);
    assert_eq!(
        rounded_attempt
            .rows
            .iter()
            .find(|r| r.key == "Mg")
            .expect("Mg")
            .finding,
        SensitivityFinding::StaleCopiedFromBefore
    );
}

#[test]
fn rounding_tolerance_separates_genuine_display_rounding_from_real_discrepancies() {
    let sel = TableSelection {
        source_table: Some(1),
        draft_table: Some(1),
        before_table: None,
    };

    // Exact mode (default) flags 0,0094 vs exact 0,009383 non-silently while exposing within_display_rounding.
    let exact_rep = compare_tables_with_policy(
        FRENCH_EXACT_SIX_DECIMAL_SOURCE,
        FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT,
        sel,
        RoundingPolicy::Exact,
    )
    .expect("exact compare");
    assert!(!exact_rep.all_match);
    let mg_exact = exact_rep
        .relations
        .iter()
        .find(|r| r.key == "Mg")
        .expect("Mg");
    assert!(!mg_exact.matches);
    assert_eq!(
        mg_exact.discrepancy.kind,
        DiscrepancyKind::WithinDisplayRounding
    );
    assert_eq!(mg_exact.discrepancy.delta, "+0,000017");
    assert_eq!(mg_exact.discrepancy.expected_decimal_places, 6);
    assert_eq!(mg_exact.discrepancy.displayed_decimal_places, 4);
    assert!(
        mg_exact
            .source_passages
            .iter()
            .any(|p| p.line == 3 && p.matched_values.iter().any(|v| v == "0,049383")),
        "expected source passage matching exact 0,049383, got {:?}",
        mg_exact.source_passages
    );

    // Opt-in display-rounding accepts 0,0094 (|0.0094 - 0.009383| = 0.000017 <= 0.00005)
    // and rounded Total 0,0488 (|0.0488 - 0.048783| = 0.000017 <= 0.00005), never claiming exact_match.
    let rounded_rep = compare_tables_with_policy(
        FRENCH_EXACT_SIX_DECIMAL_SOURCE,
        FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT,
        sel,
        RoundingPolicy::DisplayedPrecision,
    )
    .expect("rounded compare");
    assert!(rounded_rep.all_match);
    let mg_round = rounded_rep
        .relations
        .iter()
        .find(|r| r.key == "Mg")
        .expect("Mg");
    assert!(mg_round.matches);
    assert!(!mg_round.discrepancy.is_exact());
    assert!(mg_round.discrepancy.is_within_display_rounding());
}

#[test]
fn rounding_negative_controls_reject_off_by_one_and_stale_zero() {
    let sel = TableSelection {
        source_table: Some(1),
        draft_table: Some(1),
        before_table: None,
    };

    // Planted negative control A: 0,0095 vs exact 0,009383 (+0,000117 > 0,00005 half-ULP) MUST FAIL.
    let bad_round = compare_tables_with_policy(
        FRENCH_EXACT_SIX_DECIMAL_SOURCE,
        &FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT.replace("0,0094", "0,0095"),
        sel,
        RoundingPolicy::DisplayedPrecision,
    )
    .expect("bad rounding");
    assert!(!bad_round.all_match);
    let mg_bad = bad_round
        .relations
        .iter()
        .find(|r| r.key == "Mg")
        .expect("Mg");
    assert!(!mg_bad.matches);
    assert_eq!(mg_bad.discrepancy.kind, DiscrepancyKind::RealDiscrepancy);
    assert_eq!(mg_bad.discrepancy.delta, "+0,000117");

    // Planted negative control B: same-precision off-by-one (0,0494 - 0,0400 = 0,0094 vs 0,0095) MUST FAIL.
    let same_prec = compare_tables_with_policy(
        "|Article|Initial|Utilisé|Unité|\n|---|---|---|---|\n|Mg|0,0494|0,0400|mol|\n",
        "|Article|Initial|Utilisé|Unité|Reste|\n|---|---|---|---|---|\n|Mg|0,0494|0,0400|mol|0,0095|\n",
        TableSelection::default(),
        RoundingPolicy::DisplayedPrecision,
    )
    .expect("same precision");
    assert!(!same_prec.all_match);
    assert_eq!(
        same_prec.relations[0].discrepancy.kind,
        DiscrepancyKind::RealDiscrepancy
    );

    // Planted negative control C: Wave 105 zero remainder (0,0000 vs 0,009383) MUST FAIL.
    let zero_res = compare_tables_with_policy(
        FRENCH_EXACT_SIX_DECIMAL_SOURCE,
        &FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT.replace("0,0094", "0,0000"),
        sel,
        RoundingPolicy::DisplayedPrecision,
    )
    .expect("zero slip");
    assert!(!zero_res.all_match);
    assert_eq!(
        zero_res
            .relations
            .iter()
            .find(|r| r.key == "Mg")
            .expect("Mg")
            .discrepancy
            .kind,
        DiscrepancyKind::RealDiscrepancy
    );
}

#[test]
fn unchanged_inputs_and_unrelated_edits_produce_zero_false_alerts() {
    let sel = TableSelection {
        source_table: Some(1),
        draft_table: Some(1),
        before_table: Some(1),
    };
    let clean_draft = "\
# Compte Rendu

| Article | Reste | Utilisé | Initial | Unité | Note |
| --- | --- | --- | --- | --- | --- |
| Cu | 0,0394 | 0,0100 | 0,0494 | mol | note modifiee |
| Mg | 0,0094 | 0,0400 | 0,0494 | mol | verifie |
| Total | 0,0488 | | | mol | |
";

    // Unchanged source + unrelated note edit -> all rows invariant_match, zero changed_inputs.
    let unchanged = compare_perturbation_with_policy(
        FRENCH_AFTER_SOURCE,
        FRENCH_AFTER_SOURCE,
        clean_draft,
        sel,
        RoundingPolicy::Exact,
    )
    .expect("unchanged perturbation");
    assert!(unchanged.all_match);
    assert_eq!(unchanged.changed_inputs.len(), 0);
    assert_eq!(unchanged.dependent_keys.len(), 0);
    assert_eq!(unchanged.unaffected_keys, vec!["Cu", "Mg", "Total"]);
    assert!(
        unchanged
            .rows
            .iter()
            .all(|r| r.finding == SensitivityFinding::InvariantMatch)
    );

    // Changing only Cu leaves Mg unaffected (invariant_match) while flagging Cu if Cu goes stale.
    let cu_changed_source = FRENCH_AFTER_SOURCE.replace(
        "| Cu | 0,0494 | 0,0100 | mol | temoin |",
        "| Cu | 0,0494 | 0,0200 | mol | temoin |",
    );
    let pert_cu = compare_perturbation_with_policy(
        FRENCH_AFTER_SOURCE,
        &cu_changed_source,
        clean_draft,
        sel,
        RoundingPolicy::Exact,
    )
    .expect("cu perturbation");
    assert!(!pert_cu.all_match);
    assert_eq!(pert_cu.dependent_keys, vec!["Cu", "Total"]);
    assert_eq!(pert_cu.unaffected_keys, vec!["Mg"]);
    assert_eq!(
        pert_cu
            .rows
            .iter()
            .find(|r| r.key == "Mg")
            .expect("Mg")
            .finding,
        SensitivityFinding::InvariantMatch
    );
    assert_eq!(
        pert_cu
            .rows
            .iter()
            .find(|r| r.key == "Cu")
            .expect("Cu")
            .finding,
        SensitivityFinding::StaleCopiedFromBefore
    );
}

#[test]
fn cli_renders_total_precedents_in_perturbation_mode_and_enforces_tolerance_flag() {
    let dir = unique_temp_dir("cli");
    let before_p = dir.join("before.md");
    let source_p = dir.join("source.md");
    let draft_p = dir.join("draft.md");
    let exact_src_p = dir.join("exact_source.md");
    let rounded_draft_p = dir.join("rounded_draft.md");
    fs::write(&before_p, FRENCH_BEFORE_SOURCE).expect("write before");
    fs::write(&source_p, FRENCH_AFTER_SOURCE).expect("write source");
    fs::write(&draft_p, FRENCH_STALE_DRAFT).expect("write draft");
    fs::write(&exact_src_p, FRENCH_EXACT_SIX_DECIMAL_SOURCE).expect("write exact src");
    fs::write(&rounded_draft_p, FRENCH_ROUNDED_FOUR_DECIMAL_DRAFT).expect("write rounded draft");

    // 1. --cell Total in --before perturbation mode prints contributing precedents and [changed] marker.
    let (code, out, err) = run_inventory_cli(&[
        source_p.to_str().expect("utf8"),
        draft_p.to_str().expect("utf8"),
        "--before",
        before_p.to_str().expect("utf8"),
        "--source-table",
        "1",
        "--draft-table",
        "1",
        "--before-table",
        "1",
        "--cell",
        "Total",
    ]);
    assert_eq!(code, 1, "err={err}");
    assert!(out.contains("review Total [stale_copied_from_before]"));
    assert!(out.contains("precedent Mg [changed]:"));
    assert!(out.contains("precedent Cu:"));
    assert!(out.contains("passage "));
    assert!(out.contains("discrepancy: real_discrepancy (delta -0,0094 mol)"));

    // 2. --tolerance exact (default) returns exit 1 on 6-decimal vs 4-decimal rounded draft;
    //    --tolerance display-rounding returns exit 0 with explicit rounding_match label + JSON details.
    let (exact_code, exact_out, _) = run_inventory_cli(&[
        exact_src_p.to_str().expect("utf8"),
        rounded_draft_p.to_str().expect("utf8"),
        "--source-table",
        "1",
        "--draft-table",
        "1",
        "--tolerance",
        "exact",
    ]);
    assert_eq!(exact_code, 1);
    assert!(exact_out.contains("discrepancy: within_display_rounding (delta +0,000017 mol)"));

    let (round_code, round_out, _) = run_inventory_cli(&[
        exact_src_p.to_str().expect("utf8"),
        rounded_draft_p.to_str().expect("utf8"),
        "--source-table",
        "1",
        "--draft-table",
        "1",
        "--tolerance",
        "display-rounding",
    ]);
    assert_eq!(round_code, 0);
    assert!(round_out.contains("rounding_match Mg"));
    assert!(round_out.contains("rounding_match Total"));
    assert!(round_out.contains("dependents: Total"));

    let (round_json_code, round_json, _) = run_inventory_cli(&[
        exact_src_p.to_str().expect("utf8"),
        rounded_draft_p.to_str().expect("utf8"),
        "--source-table",
        "1",
        "--draft-table",
        "1",
        "--tolerance",
        "display-rounding",
        "--json",
    ]);
    assert_eq!(round_json_code, 0);
    let parsed = json::parse(&round_json).expect("valid json");
    assert_eq!(parsed.get_str("tolerance"), Some("display-rounding"));
    let mg = parsed
        .get_array("relations")
        .expect("relations")
        .iter()
        .find(|r| r.get_str("key") == Some("Mg"))
        .expect("Mg");
    let disc = mg.get("discrepancy").expect("discrepancy");
    assert_eq!(disc.get_bool("within_display_rounding"), Some(true));
    assert_eq!(disc.get_bool("exact_match"), Some(false));
    assert_eq!(
        mg.get_array("dependents")
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str()),
        Some("Total")
    );

    // 3. Invalid --tolerance fails closed with exit 2.
    let (bad_code, bad_out, bad_err) = run_inventory_cli(&[
        exact_src_p.to_str().expect("utf8"),
        rounded_draft_p.to_str().expect("utf8"),
        "--tolerance",
        "fuzzy",
    ]);
    assert_eq!(bad_code, 2);
    assert_eq!(bad_out, "");
    assert!(bad_err.contains("--tolerance exact|display-rounding"));

    let _ = fs::remove_dir_all(&dir);
}
