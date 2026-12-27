use super::{LIMIT, compare, read};
use std::fs;

const SOURCE: &str = "\n|Article|Initial|Utilisé|Unité|\n|---|---|---|---|\n|A|0,0494|0,0400|kg|\n|B|0,0494|0,0100|kg|";
const DRAFT: &str = "|Article|Reste|Utilisé|Initial|Unité|\n|---|---|---|---|---|\n|B|0,0394|0,01|0,0494|kg|\n|A|0,0000|0,0400|0,0494|kg|\n|Total|0,0488|||kg|";

#[test]
fn ambiguous_or_unsupported_inputs_abstain() {
    for bad in [
        String::new(),
        SOURCE.replace("Initial", "Utilisé"),
        SOURCE.replace("Utilisé", "Prix"),
        SOURCE.replace("A|", "b|"),
        SOURCE.replace("A|", "|"),
        SOURCE.replace("A|", "Total|"),
        SOURCE.replace("|B|", "|A|"),
        SOURCE.replace("|B|", "|C|"),
        SOURCE.replace("---", "---x"),
        SOURCE.replace("0,0400", ""),
        SOURCE.replace("0,0400", "=1+2"),
        SOURCE.replace("0,0400", "0,0100|oops"),
        SOURCE.replace("0,0400", "1/2"),
        SOURCE.replace("0,0400", "0.01"),
        SOURCE.replace("0,0400", "0,001,000"),
        SOURCE.replace("0,0400", "0,"),
        SOURCE.replace("0,0400", "0,1234567"),
        SOURCE.replace("0,0400", "0,0500"),
        SOURCE.replace("0,0400", "9999999999999"),
        SOURCE.replace("kg", "mg"),
        SOURCE.replacen("kg", "mg", 1),
        SOURCE.replace("kg", ""),
        format!("{SOURCE}\n\n{SOURCE}"),
    ] {
        assert!(compare(&bad, DRAFT).is_err(), "{bad}");
    }
    for bad in [
        DRAFT.replace("Reste", "Total"),
        DRAFT.replace("0,0488|||", "0,0488|0|0|"),
        DRAFT.replace("0,0000", ""),
        DRAFT.replace("0,0000", "1e-3"),
        DRAFT.replace("Total", "B"),
        DRAFT.replace("|B|", "|A|"),
        DRAFT.replace("|B|", "|B||"),
    ] {
        assert!(compare(SOURCE, &bad).is_err(), "{bad}");
    }
}

#[test]
fn changed_inputs_get_a_warning_even_when_result_is_correct() {
    let changed = DRAFT.replace("0,0000|0,0400|0,0494", "0,0094|0,0300|0,0394");
    let results = compare(SOURCE, &changed).unwrap();
    assert!(!results[0].matches());
    assert_eq!(results[0].json().get_bool("remainder_matches"), Some(true));
    assert_eq!(results[0].json().get_bool("inputs_match"), Some(false));
    assert!(results[1..].iter().all(super::Relation::matches));
}

#[test]
fn optional_total_and_exact_amount_limits() {
    let src = "|Item|Opening|Used|Unit|\n|---|---|---|---|\n|a|999999999999.999999|0.000001|kg|";
    let draft = "|Item|Opening|Used|Unit|Remainder|\n|---|---|---|---|---|\n|a|999999999999.999999|0.000001|kg|999999999999.999998|";
    let rows = compare(src, draft).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].decimal(), "999999999999.999998");
    assert!(rows[0].matches());
    assert!(
        compare(
            &src.replace("999999999999.999999", "0.000001"),
            &draft
                .replace("999999999999.999999", "0.000001")
                .replace("999999999999.999998", "0")
        )
        .unwrap()[0]
            .matches()
    );
}

#[test]
fn cli_locates_cells_preserves_inputs_and_rejects_mixed_modes() {
    let temp = std::env::temp_dir().join(format!(
        "homeworky-inventory-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&temp).unwrap();
    let left = temp.join("source.md");
    let right = temp.join("draft.md");
    let src = left.to_str().unwrap();
    let draft = right.to_str().unwrap();
    let run = |args: &[&str]| {
        let mut argv: Vec<String> = vec![
            "--data-dir".into(),
            temp.join("unused").to_string_lossy().into_owned(),
            "check".into(),
            "--inventory".into(),
        ];
        argv.extend(args.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (vec![], vec![]);
        let code = crate::cli::run(&argv, &mut std::io::empty(), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };
    for args in [
        vec![src],
        vec![src, draft, "--math", "1+2"],
        vec![src, draft],
        vec![src, "--code"],
    ] {
        let (code, out, err) = run(&args);
        assert_eq!(code, 2);
        assert!(out.is_empty() && !err.is_empty());
    }
    fs::write(src, SOURCE).unwrap();
    fs::write(draft, DRAFT).unwrap();
    let (code, out, err) = run(&[src, draft]);
    assert_eq!(code, 1);
    assert_eq!(err, "");
    assert!(out.contains("expected 0,0094 kg | displayed 0,0000 kg"));
    assert!(out.contains("source.md#L4 C2 Initial 0,0494 - C3 Utilisé 0,0400"));
    let (code, out, _) = run(&[src, draft, "--json"]);
    assert_eq!(code, 1);
    let doc = crate::json::parse(&out).unwrap();
    let rows = doc.get_array("relations").unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].get_bool("matches"), Some(false));
    let displayed = rows[0].get("displayed").unwrap();
    assert_eq!(displayed.get_u64("decimal_places"), Some(4));
    assert_eq!(displayed.get_u64("column"), Some(2));
    assert_eq!(
        rows[1].get_array("source_inputs").unwrap()[0].get_u64("line"),
        Some(5)
    );
    assert_eq!(rows[2].get_str("expected"), Some("0,0488"));
    assert_eq!(fs::read_to_string(src).unwrap(), SOURCE);
    assert_eq!(fs::read_to_string(draft).unwrap(), DRAFT);
    fs::write(draft, DRAFT.replace("0,0000", "0,0094")).unwrap();
    assert_eq!(run(&[src, draft]).0, 0);
    fs::write(draft, DRAFT.replace("|B|", "|A|")).unwrap();
    let (code, out, _) = run(&[src, draft, "--json"]);
    assert!(code == 2 && out.is_empty());
    assert!(read(temp.to_str().unwrap()).is_err());
    fs::File::create(src).unwrap().set_len(LIMIT + 1).unwrap();
    assert!(read(src).is_err());
    assert!(!temp.join("unused").exists());
    fs::remove_dir_all(temp).unwrap();
}
