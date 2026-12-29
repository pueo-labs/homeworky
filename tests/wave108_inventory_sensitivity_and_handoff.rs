//! Wave 108: Stale-table perturbation sensitivity, embedded Markdown table selection,
//! unseen held-out layouts, and three-way comparison against today's actual handoff
//! and draft-only row arithmetic (Issue #55).

use homeworky::cli;
use homeworky::data_checks::{analyze_table, parse_markdown_table};
use homeworky::harness::verify_inline_arithmetic_in_text;
use homeworky::inventory::{
    SensitivityFinding, TableSelection, check_draft_only_rows, compare_perturbation,
    compare_tables, count_markdown_tables,
};
use homeworky::json;
use homeworky::passages::{
    ClaimSupportStatus, build_claim_check_sheet, verify_draft_citation_support,
};
use homeworky::qa::extract_claims_to_verify;
use homeworky::sources::{SourceKind, SourceRecord};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LABELS: [[&str; 6]; 3] = [
    ["Item", "Opening", "Used", "Unit", "Remainder", "Note"],
    ["Article", "Initial", "Utilisé", "Unité", "Reste", "Note"],
    ["Artículo", "Inicial", "Usado", "Unidad", "Restante", "Nota"],
];

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "homeworky-w108-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn fmt_hundredths(lang: usize, value: u32, extra_zeros: bool) -> String {
    let sep = if lang == 0 { '.' } else { ',' };
    if extra_zeros {
        format!("{}{sep}{:02}00", value / 100, value % 100)
    } else {
        format!("{}{sep}{:02}", value / 100, value % 100)
    }
}

struct DocSpec<'a> {
    lang: usize,
    layout: usize,
    keys: &'a [&'a str],
    openings: &'a [u32],
    used: &'a [u32],
    shown: Option<&'a [u32]>,
    total_shown: Option<u32>,
    note: &'a str,
}

fn render_unseen_doc(spec: &DocSpec<'_>) -> String {
    let mut out = String::new();
    let extra_zeros = spec.layout == 1 && spec.shown.is_some();

    if spec.layout == 0 {
        let _ = writeln!(out, "# Lab Inventory Record\n");
        let _ = writeln!(
            out,
            "All stock measurements come from the bench sheet [S1]. Review the balances below.\n"
        );
        let _ = writeln!(out, "## Apparatus\n");
        let _ = writeln!(out, "| Instrument | Tolerance | Room |");
        let _ = writeln!(out, "| --- | --- | --- |");
        let _ = writeln!(out, "| Scale-01 | 0.01 g | B12 |\n");
        let _ = writeln!(out, "## Balances\n");
    } else {
        let _ = writeln!(out, "# Workshop Material Ledger\n");
        let _ = writeln!(out, "Example template (not active data):");
        let _ = writeln!(out, "```markdown");
        let _ = writeln!(out, "| Item | Opening | Used | Unit |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
        let _ = writeln!(out, "| Demo | 1.00 | 0.50 | kg |");
        let _ = writeln!(out, "```\n");
        let _ = writeln!(
            out,
            "Current measurements recorded from the active sheet [S1].\n"
        );
    }

    let cols: &[usize] = match (spec.layout, spec.shown.is_some()) {
        (0, false) => &[3, 0, 2, 1, 5],
        (0, true) => &[5, 0, 4, 2, 1, 3],
        (_, false) => &[1, 2, 0, 3],
        (_, true) => &[0, 4, 1, 2, 3],
    };

    let mut add_row = |cells: [&str; 6]| {
        for &c in cols {
            let _ = write!(out, "| {} ", cells[c]);
        }
        out.push_str("|\n");
    };

    add_row(LABELS[spec.lang]);
    add_row(["---"; 6]);

    let order: Vec<usize> = if spec.shown.is_some() {
        (0..spec.keys.len()).rev().collect()
    } else {
        (0..spec.keys.len()).collect()
    };

    for i in order {
        let rem_str = spec
            .shown
            .map_or_default(|vals| fmt_hundredths(spec.lang, vals[i], extra_zeros && i % 2 == 0));
        let open_str = fmt_hundredths(spec.lang, spec.openings[i], false);
        let used_str = fmt_hundredths(spec.lang, spec.used[i], false);
        add_row([
            spec.keys[i],
            &open_str,
            &used_str,
            "kg",
            &rem_str,
            spec.note,
        ]);
    }

    if let Some(tot) = spec.total_shown {
        let tot_str = fmt_hundredths(spec.lang, tot, extra_zeros);
        add_row(["Total", "", "", "kg", &tot_str, ""]);
    }

    let _ = writeln!(out, "\nEnd of table summary [S1].");
    out
}

fn handoff_flags_stale_table_row(
    work_dir: &Path,
    after_source: &str,
    draft: &str,
    stale_key: &str,
) -> bool {
    let (_verified_eqs, inline_errs) = verify_inline_arithmetic_in_text(draft);
    if !inline_errs.is_empty() {
        return true;
    }

    let _summary = parse_markdown_table(draft).map(|t| analyze_table(&t, None, None));
    let _claims = extract_claims_to_verify(draft);

    let source_path = work_dir.join("brief").join("source-01.txt");
    fs::create_dir_all(source_path.parent().expect("parent")).expect("mkdir brief");
    fs::write(&source_path, after_source).expect("write source-01");

    let sources = vec![SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Bench Inventory Sheet".into(),
        url_or_citation: "brief/source-01.txt".into(),
        retrieved_at_epoch_secs: 0,
        route: "user".into(),
        excerpt: after_source.chars().take(240).collect(),
        stored_path: "brief/source-01.txt".into(),
    }];

    let audit = verify_draft_citation_support(work_dir, draft, &sources);
    let sheet = build_claim_check_sheet(work_dir, &audit, &sources);

    sheet.iter().any(|row| {
        matches!(
            row.status,
            ClaimSupportStatus::UnsupportedClaim | ClaimSupportStatus::UnknownSourceId
        ) && row.sentence.contains(stale_key)
    })
}

#[derive(Default, Debug)]
struct LanguageScores {
    supported_results: usize,
    planted_errors: usize,
    correct_rows: usize,
    handoff_misses: usize,
    draft_only_misses: usize,
    linked_misses: usize,
    linked_false_alerts: usize,
    perturbation_misses: usize,
    perturbation_false_alerts: usize,
    stale_before_detected: usize,
    collateral_detected: usize,
    arithmetic_detected: usize,
}

struct CaseValues {
    openings: Vec<u32>,
    before_used: Vec<u32>,
    after_used: Vec<u32>,
    draft_used: Vec<u32>,
    draft_shown: Vec<u32>,
    draft_total: u32,
}

fn build_case_values(lang: usize, layout: usize, case: u32) -> CaseValues {
    let n = case + 20 * u32::try_from(layout).unwrap() + 40 * u32::try_from(lang).unwrap();
    let shared_open = 3000 + n * 29;
    let openings: Vec<u32> = if layout == 0 {
        vec![shared_open, shared_open, 1900 + n * 17]
    } else {
        vec![shared_open, shared_open, 2200 + n * 11, 1500 + n * 7]
    };
    let old_used0 = 200 + 4 * n;
    let new_used0 = old_used0 + n + 9;
    let mut before_used = vec![old_used0, 700 + n, 410 + 2 * n];
    if layout == 1 {
        before_used.push(320 + n);
    }
    let mut after_used = before_used.clone();
    after_used[0] = new_used0;

    let exp_before: Vec<u32> = openings
        .iter()
        .zip(&before_used)
        .map(|(o, u)| o - u)
        .collect();
    let exp_after: Vec<u32> = openings
        .iter()
        .zip(&after_used)
        .map(|(o, u)| o - u)
        .collect();
    let tot_before: u32 = exp_before.iter().sum();
    let tot_after: u32 = exp_after.iter().sum();

    let mut draft_used = after_used.clone();
    let mut draft_shown = exp_after.clone();
    let mut draft_total = tot_after;

    match case % 6 {
        1 => {
            draft_used[0] = old_used0;
            draft_shown[0] = exp_before[0];
            draft_total = tot_before;
        }
        2 => draft_shown[0] = exp_before[0],
        3 => draft_shown.swap(0, 1),
        4 => draft_total = tot_before,
        5 => {
            draft_shown[2] = exp_after[2] - 15;
            draft_total = tot_after - 15;
        }
        _ => {}
    }

    CaseValues {
        openings,
        before_used,
        after_used,
        draft_used,
        draft_shown,
        draft_total,
    }
}

fn render_trio(lang: usize, layout: usize, keys: &[&str], vals: &CaseValues) -> [String; 3] {
    [
        render_unseen_doc(&DocSpec {
            lang,
            layout,
            keys,
            openings: &vals.openings,
            used: &vals.before_used,
            shown: None,
            total_shown: None,
            note: "prior",
        }),
        render_unseen_doc(&DocSpec {
            lang,
            layout,
            keys,
            openings: &vals.openings,
            used: &vals.after_used,
            shown: None,
            total_shown: None,
            note: "updated",
        }),
        render_unseen_doc(&DocSpec {
            lang,
            layout,
            keys,
            openings: &vals.openings,
            used: &vals.draft_used,
            shown: Some(&vals.draft_shown),
            total_shown: Some(vals.draft_total),
            note: "reviewed",
        }),
    ]
}

fn score_unseen_case(
    work_dir: &Path,
    lang: usize,
    layout: usize,
    case: u32,
    scores: &mut LanguageScores,
) {
    let table_idx = if layout == 0 { 2 } else { 1 };
    let selection = TableSelection {
        source_table: Some(table_idx),
        draft_table: Some(table_idx),
        before_table: Some(table_idx),
    };
    let keys: &[&str] = if layout == 0 {
        &["A", "B", "C"]
    } else {
        &["R1", "R2", "R3", "R4"]
    };

    let vals = build_case_values(lang, layout, case);
    let exp_after: Vec<u32> = vals
        .openings
        .iter()
        .zip(&vals.after_used)
        .map(|(o, u)| o - u)
        .collect();
    let tot_after: u32 = exp_after.iter().sum();
    let [before_doc, after_doc, draft_doc] = render_trio(lang, layout, keys, &vals);

    assert_eq!(count_markdown_tables(&after_doc), table_idx);
    assert_eq!(count_markdown_tables(&draft_doc), table_idx);

    let linked = compare_tables(&after_doc, &draft_doc, selection).expect("linked");
    let perturb =
        compare_perturbation(&before_doc, &after_doc, &draft_doc, selection).expect("perturbation");
    let draft_only = check_draft_only_rows(&draft_doc, selection.draft_table).expect("draft-only");

    assert_eq!(perturb.changed_inputs.len(), 1);
    assert_eq!(perturb.changed_inputs[0].key, keys[0]);
    assert_eq!(
        perturb.dependent_keys,
        vec![keys[0].to_owned(), "Total".into()]
    );

    for (i, &key) in keys.iter().enumerate() {
        let is_planted_error =
            vals.draft_used[i] != vals.after_used[i] || vals.draft_shown[i] != exp_after[i];
        let linked_row = linked.relations.iter().find(|r| r.key == key).unwrap();
        let pert_row = perturb.rows.iter().find(|r| r.key == key).unwrap();
        let simple_row = draft_only.iter().find(|r| r.key == key).unwrap();
        record_row_score(
            work_dir,
            &after_doc,
            &draft_doc,
            key,
            is_planted_error,
            simple_row.balances_in_draft,
            linked_row.matches,
            pert_row.matches(),
            pert_row.finding,
            scores,
        );
    }

    let linked_tot = linked.relations.iter().find(|r| r.key == "Total").unwrap();
    let pert_tot = perturb.rows.iter().find(|r| r.key == "Total").unwrap();
    let simple_tot = draft_only.iter().find(|r| r.key == "Total").unwrap();
    assert_eq!(linked_tot.precedents.len(), keys.len());
    assert_eq!(pert_tot.precedents.len(), keys.len());

    record_row_score(
        work_dir,
        &after_doc,
        &draft_doc,
        "Total",
        vals.draft_total != tot_after,
        simple_tot.balances_in_draft,
        linked_tot.matches,
        pert_tot.matches(),
        pert_tot.finding,
        scores,
    );
}

#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
fn record_row_score(
    work_dir: &Path,
    after_doc: &str,
    draft_doc: &str,
    key: &str,
    is_planted_error: bool,
    simple_balanced: bool,
    linked_matched: bool,
    pert_matched: bool,
    finding: SensitivityFinding,
    scores: &mut LanguageScores,
) {
    scores.supported_results += 1;
    if is_planted_error {
        scores.planted_errors += 1;
        if !handoff_flags_stale_table_row(work_dir, after_doc, draft_doc, key) {
            scores.handoff_misses += 1;
        }
        if simple_balanced {
            scores.draft_only_misses += 1;
        }
        if linked_matched {
            scores.linked_misses += 1;
        }
        if pert_matched {
            scores.perturbation_misses += 1;
        }
        match finding {
            SensitivityFinding::StaleCopiedFromBefore => scores.stale_before_detected += 1,
            SensitivityFinding::UnexpectedCollateralChange => scores.collateral_detected += 1,
            SensitivityFinding::ArithmeticMismatch => scores.arithmetic_detected += 1,
            other => panic!("unexpected finding {other:?} on error key {key}"),
        }
    } else {
        scores.correct_rows += 1;
        if !linked_matched {
            scores.linked_false_alerts += 1;
        }
        if !pert_matched {
            scores.perturbation_false_alerts += 1;
        }
    }
}

#[test]
fn unseen_held_out_layouts_three_way_comparison_against_handoff_and_draft_only() {
    let temp = unique_temp_dir("three-way");
    let work_dir = temp.join("work-eval-handoff");
    fs::create_dir_all(&work_dir).expect("mkdir work");

    let mut per_lang = [
        LanguageScores::default(),
        LanguageScores::default(),
        LanguageScores::default(),
    ];

    for (lang, scores) in per_lang.iter_mut().enumerate() {
        for layout in 0..2 {
            for case in 0..20u32 {
                score_unseen_case(&work_dir, lang, layout, case, scores);
            }
        }
    }

    for (lang_idx, s) in per_lang.iter().enumerate() {
        assert_eq!(s.supported_results, 180, "lang {lang_idx}");
        assert_eq!(s.planted_errors, 52, "lang {lang_idx}");
        assert_eq!(s.correct_rows, 128, "lang {lang_idx}");
        assert_eq!(s.handoff_misses, 52, "lang {lang_idx} handoff misses");
        assert_eq!(s.draft_only_misses, 22, "lang {lang_idx} draft-only misses");
        assert_eq!(s.linked_misses, 0, "lang {lang_idx} linked misses");
        assert_eq!(
            s.linked_false_alerts, 0,
            "lang {lang_idx} linked false alerts"
        );
        assert_eq!(
            s.perturbation_misses, 0,
            "lang {lang_idx} perturbation misses"
        );
        assert_eq!(
            s.perturbation_false_alerts, 0,
            "lang {lang_idx} perturbation false alerts"
        );
        assert_eq!(s.stale_before_detected, 28, "lang {lang_idx}");
        assert_eq!(s.collateral_detected, 12, "lang {lang_idx}");
        assert_eq!(s.arithmetic_detected, 12, "lang {lang_idx}");
    }

    fs::remove_dir_all(temp).expect("cleanup");
}

fn assert_fr_chem_perturbation_json(out: &str) {
    let doc = json::parse(out).expect("valid json");
    assert_eq!(doc.get_str("language"), Some("fr"));
    assert_eq!(doc.get_str("unit"), Some("mol"));
    let changes = doc.get_array("changed_inputs").expect("changed_inputs");
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].get_str("key"), Some("Mg"));
    assert_eq!(changes[0].get_str("expected_remainder_before"), Some("0"));
    assert_eq!(
        changes[0].get_str("expected_remainder_after"),
        Some("0,0094")
    );
    assert_eq!(
        changes[0].get("after").and_then(|c| c.get_u64("line")),
        Some(11)
    );

    let relations = doc.get_array("relations").expect("relations");
    assert_eq!(relations.len(), 3);
    assert_eq!(relations[0].get_str("key"), Some("HCl"));
    assert_eq!(relations[0].get_str("finding"), Some("invariant_match"));
    assert_eq!(relations[0].get_bool("matches"), Some(true));
    assert_eq!(relations[1].get_str("key"), Some("Mg"));
    assert_eq!(
        relations[1].get_str("finding"),
        Some("stale_copied_from_before")
    );
    assert_eq!(
        relations[1]
            .get("displayed")
            .and_then(|c| c.get_u64("line")),
        Some(12)
    );
    assert_eq!(relations[2].get_str("key"), Some("Total"));
    assert_eq!(
        relations[2].get_str("finding"),
        Some("stale_copied_from_before")
    );
    assert_eq!(
        relations[2].get_array("precedents").map(<[_]>::len),
        Some(2)
    );
}

const FR_CHEM_BEFORE: &str = "\
# Donnees de laboratoire (version 1)

| Parametre | Valeur |
| --- | --- |
| Temperature | 298 K |

## Reactifs

| Article | Initial | Utilisé | Unité |
| --- | --- | --- | --- |
| Mg | 0,0494 | 0,0494 | mol |
| HCl | 0,0494 | 0,0100 | mol |
";

const FR_CHEM_DRAFT: &str = "\
# Rapport de stoechiometrie

| Section | Statut |
| --- | --- |
| Protocole | Complet |

## Bilan de matiere

| Article | Reste | Utilisé | Initial | Unité |
| --- | --- | --- | --- | --- |
| HCl | 0,0394 | 0,0100 | 0,0494 | mol |
| Mg | 0,0000 | 0,0494 | 0,0494 | mol |
| Total | 0,0394 | | | mol |
";

fn run_inventory_cli(
    data_dir: &Path,
    after_path: &Path,
    draft_path: &Path,
    extra: &[&str],
) -> (u8, String, String) {
    let mut argv: Vec<String> = vec![
        "--data-dir".into(),
        data_dir.to_string_lossy().into_owned(),
        "check".into(),
        "--inventory".into(),
        after_path.to_string_lossy().into_owned(),
        draft_path.to_string_lossy().into_owned(),
    ];
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&argv, &mut std::io::empty(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).expect("utf8 out"),
        String::from_utf8(err).expect("utf8 err"),
    )
}

#[test]
fn wave105_french_stoichiometry_embedded_report_cli_perturbation_and_cell_trace() {
    let temp = unique_temp_dir("fr-chem-cli");
    let before_path = temp.join("before-lab.md");
    let after_path = temp.join("after-lab.md");
    let draft_path = temp.join("deliverable.md");
    let unused_data = temp.join("never-created");

    let after_md = FR_CHEM_BEFORE.replace(
        "| Mg | 0,0494 | 0,0494 | mol |",
        "| Mg | 0,0494 | 0,0400 | mol |",
    );
    fs::write(&before_path, FR_CHEM_BEFORE).expect("write before");
    fs::write(&after_path, &after_md).expect("write after");
    fs::write(&draft_path, FR_CHEM_DRAFT).expect("write draft");

    let (code, out, err) = run_inventory_cli(&unused_data, &after_path, &draft_path, &[]);
    assert_eq!(code, 2);
    assert_eq!(out, "");
    assert!(err.contains("Inventory not checked"));

    let before_s = before_path.to_str().unwrap();
    let (code, out, err) = run_inventory_cli(
        &unused_data,
        &after_path,
        &draft_path,
        &[
            "--before",
            before_s,
            "--before-table",
            "2",
            "--source-table",
            "2",
            "--draft-table",
            "2",
            "--json",
        ],
    );
    assert_eq!(code, 1, "stderr={err}");
    assert_eq!(err, "");
    assert_fr_chem_perturbation_json(&out);

    let (code, out, err) = run_inventory_cli(
        &unused_data,
        &after_path,
        &draft_path,
        &[
            "--before",
            before_s,
            "--before-table",
            "2",
            "--source-table",
            "2",
            "--draft-table",
            "2",
            "--cell",
            "HCl",
        ],
    );
    assert_eq!(code, 0, "stderr={err}");
    assert!(out.contains("match HCl [invariant_match]"));
    assert!(!out.contains("review Mg"));

    let (code, out, err) = run_inventory_cli(
        &unused_data,
        &after_path,
        &draft_path,
        &[
            "--source-table",
            "2",
            "--draft-table",
            "2",
            "--cell",
            "Total",
        ],
    );
    assert_eq!(code, 1, "stderr={err}");
    assert!(out.contains("review Total | expected 0,0488 mol | displayed 0,0394 mol"));
    assert!(out.contains("precedent Mg:"));

    assert_eq!(fs::read_to_string(&before_path).unwrap(), FR_CHEM_BEFORE);
    assert_eq!(fs::read_to_string(&after_path).unwrap(), after_md);
    assert_eq!(fs::read_to_string(&draft_path).unwrap(), FR_CHEM_DRAFT);
    assert!(!unused_data.exists());
    fs::remove_dir_all(temp).expect("cleanup");
}

#[test]
fn cli_table_selector_and_perturbation_negative_controls() {
    let temp = unique_temp_dir("fr-chem-neg");
    let after_path = temp.join("after-lab.md");
    let draft_path = temp.join("deliverable.md");
    let unused_data = temp.join("never-created");

    let after_md = FR_CHEM_BEFORE.replace(
        "| Mg | 0,0494 | 0,0494 | mol |",
        "| Mg | 0,0494 | 0,0400 | mol |",
    );
    fs::write(&after_path, &after_md).expect("write after");
    fs::write(&draft_path, FR_CHEM_DRAFT).expect("write draft");

    for bad_args in [
        &[
            "--source-table",
            "2",
            "--draft-table",
            "2",
            "--cell",
            "NoSuchRow",
        ][..],
        &["--source-table", "0", "--draft-table", "2"][..],
        &["--source-table", "9", "--draft-table", "2"][..],
        &[
            "--before-table",
            "2",
            "--source-table",
            "2",
            "--draft-table",
            "2",
        ][..],
        &[
            "--source-table",
            "2",
            "--source-table",
            "2",
            "--draft-table",
            "2",
        ][..],
    ] {
        let (code, out, err) = run_inventory_cli(&unused_data, &after_path, &draft_path, bad_args);
        assert_eq!(code, 2, "args={bad_args:?}");
        assert_eq!(out, "", "args={bad_args:?}");
        assert!(!err.is_empty(), "args={bad_args:?}");
    }

    assert!(!unused_data.exists());
    fs::remove_dir_all(temp).expect("cleanup");
}

#[test]
fn perturbation_refuses_formulas_and_cross_source_mismatches() {
    let base = "\
| Item | Opening | Used | Unit |
| --- | --- | --- | --- |
| A | 10.00 | 4.00 | kg |
| B | 10.00 | 2.00 | kg |
";
    let draft = "\
| Item | Opening | Used | Unit | Remainder |
| --- | --- | --- | --- | --- |
| A | 10.00 | 4.00 | kg | 6.00 |
| B | 10.00 | 2.00 | kg | 8.00 |
";
    let sel = TableSelection::default();
    assert!(compare_perturbation(base, base, draft, sel).is_ok());
    assert!(compare_perturbation(&base.replace("4.00", "=2+2"), base, draft, sel).is_err());
    assert!(compare_perturbation(&base.replace("kg", "lb"), base, draft, sel).is_err());
    assert!(compare_perturbation(&base.replace("| B |", "| C |"), base, draft, sel).is_err());
    assert!(compare_perturbation(&base.replace("4.00", "12.00"), base, draft, sel).is_err());
}
