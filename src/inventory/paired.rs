//! Frozen #55 inventory families. The oracle uses integer hundredths, no table parser.
use super::compare;
use std::fmt::Write;

const LABELS: [[&str; 6]; 3] = [
    ["Item", "Opening", "Used", "Unit", "Remainder", "Note"],
    ["Article", "Initial", "Utilisé", "Unité", "Reste", "Note"],
    ["Artículo", "Inicial", "Usado", "Unidad", "Restante", "Nota"],
];

fn table(
    lang: usize,
    layout: usize,
    opening: u32,
    used: [u32; 2],
    shown: Option<[u32; 3]>,
) -> String {
    let cols = match (layout, shown.is_some()) {
        (0, false) => &[0, 1, 2, 3, 5][..],
        (0, true) => &[0, 1, 2, 3, 4, 5],
        (_, false) => &[2, 0, 5, 3, 1],
        (_, true) => &[5, 3, 4, 1, 0, 2],
    };
    let mut out = String::new();
    let mut add = |cells: [&str; 6]| {
        for &col in cols {
            write!(out, "| {} ", cells[col]).unwrap();
        }
        out.push_str("|\n");
    };
    add(LABELS[lang]);
    add(["---"; 6]);
    let render = |n: u32| {
        format!(
            "{}{}{:02}",
            n / 100,
            if lang == 0 { '.' } else { ',' },
            n % 100
        )
    };
    let note = if shown.is_some() {
        "edited"
    } else {
        "original"
    };
    let values = shown.unwrap_or_default();
    for i in if shown.is_some() { [1, 0] } else { [0, 1] } {
        add([
            ["A", "B"][i],
            &render(opening),
            &render(used[i]),
            "kg",
            &render(values[i]),
            note,
        ]);
    }
    if shown.is_some() {
        add(["Total", "", "", "kg", &render(values[2]), ""]);
    }
    out
}

#[test]
fn paired_inventory_controls() {
    for lang in 0..3 {
        // The second layout is scored separately, without changing any policy.
        for layout in 0..2 {
            let (mut errors, mut correct, mut simple_misses) = (0, 0, 0);
            for case in 0..20 {
                let n =
                    case + 20 * u32::try_from(layout).unwrap() + 40 * u32::try_from(lang).unwrap();
                let opening = 2400 + n * 37;
                let old = 120 + 3 * n;
                let b = 850 + n;
                for changed in [false, true] {
                    let a = old + if changed { n + 5 } else { 0 };
                    let expected = [opening - a, opening - b, 2 * opening - a - b];
                    let mut draft_a = a;
                    let mut shown = expected;
                    if changed {
                        match case % 5 {
                            1 => {
                                draft_a = old;
                                shown[0] = opening - old;
                                shown[2] = 2 * opening - old - b;
                            }
                            2 => shown[0] = opening - old,
                            3 => shown.swap(0, 1),
                            4 => shown[2] = 2 * opening - old - b,
                            _ => (),
                        }
                    }
                    let source = table(lang, layout, opening, [a, b], None);
                    let draft = table(lang, layout, opening, [draft_a, b], Some(shown));
                    let baseline = crate::harness::verify_inline_arithmetic_in_text(&draft);
                    assert_eq!(baseline, (0, vec![]));
                    let simple = [opening - draft_a, opening - b, 2 * opening - draft_a - b];
                    let report = compare(&source, &draft).unwrap();
                    assert_eq!(report.len(), 3);
                    for (i, key) in ["A", "B", "Total"].iter().enumerate() {
                        let row = report.iter().find(|row| row.key == *key).unwrap();
                        let stale = shown[i] != expected[i];
                        assert_eq!(row.matches(), !stale);
                        if stale {
                            errors += 1;
                            simple_misses += usize::from(shown[i] == simple[i]);
                        } else {
                            correct += 1;
                            assert_eq!(shown[i], simple[i]);
                        }
                    }
                }
            }
            assert_eq!((errors, correct, simple_misses), (24, 96, 8));
        }
    }
}
