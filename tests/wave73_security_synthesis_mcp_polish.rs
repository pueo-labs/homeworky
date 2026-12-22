//! Wave 73 regression tests covering whitespace-obfuscated static code-scan hardening
//! and adjacent/same-paragraph epistemic conflict-resolution scoping.

use homeworky::code_verify::{CodeLanguage, scan_code_safety};
use homeworky::synthesis::{
    ConflictKind, ConflictResolutionStatus, EvidenceConflict, EvidenceMatrix, EvidenceMatrixRow,
    audit_conflict_resolution,
};

#[test]
fn static_scan_blocks_whitespace_obfuscation_and_standalone_unsafe_without_false_positives() {
    let obfuscated = [
        (
            CodeLanguage::Rust,
            "let _ = std :: fs :: read_to_string(\"secret.txt\");",
        ),
        (
            CodeLanguage::Rust,
            "const S: &str = include_str ! (\"/etc/passwd\");",
        ),
        (
            CodeLanguage::Rust,
            "const E: Option<&str> = option_env ! (\"SECRET\");",
        ),
        (CodeLanguage::Rust, "fn main() {\n    unsafe\n    { }\n}"),
        (
            CodeLanguage::Rust,
            "fn f() { let _ = std :: net :: TcpStream::connect(\"127.0.0.1:80\"); }",
        ),
        (CodeLanguage::Python, "data = open ( '/etc/passwd' ).read()"),
        (CodeLanguage::Python, "eval ( '1 + 1' )\nexec ( 'pass' )"),
        (CodeLanguage::Python, "import socket\ns = socket . socket()"),
        (CodeLanguage::Node, "const fs = require ( 'fs' );"),
        (CodeLanguage::Node, "const f = new Function ( 'return 1' );"),
    ];
    for (lang, src) in obfuscated {
        assert_ne!(
            scan_code_safety(lang, src),
            Vec::<String>::new(),
            "expected static scan block for {lang:?}: {src}"
        );
    }

    let safe = [
        (
            CodeLanguage::Rust,
            "fn main() { let is_unsafe_flag = false; let sum: u32 = (1..=4).sum(); println!(\"{is_unsafe_flag}:{sum}\"); }\n",
        ),
        (
            CodeLanguage::Python,
            "def reopened_score(vals):\n    return sum(vals) / len(vals)\nprint(reopened_score([2.0, 4.0]))\n",
        ),
        (
            CodeLanguage::Node,
            "const openRate = (a, b) => (a + b) / 2;\nconsole.log(openRate(4, 6));\n",
        ),
    ];
    for (lang, src) in safe {
        assert_eq!(
            scan_code_safety(lang, src),
            Vec::<String>::new(),
            "unexpected false positive for {lang:?}: {src}"
        );
    }
}

#[test]
fn conflict_resolution_scopes_reconciliation_to_same_or_adjacent_paragraphs() {
    let conflict = EvidenceConflict {
        theme: "Runoff".into(),
        source_a: "S1".into(),
        source_b: "S2".into(),
        kind: ConflictKind::NumericDivergence,
        detail: "[S1] vs [S2] diverge.".into(),
    };
    let matrix = EvidenceMatrix {
        total_conflicts: 1,
        rows: vec![EvidenceMatrixRow {
            theme: "Runoff".into(),
            cells: Vec::new(),
            conflicts: vec![conflict],
        }],
    };

    // Unrelated 'although' in paragraph 1 with [S2] three paragraphs later is NOT reconciled.
    let distant_draft = "## Section 1\n\n\
        Although sensors required calibration, flow rose 18% [S1].\n\n\
        Baselines remained steady across rural catchments.\n\n\
        Runoff fell 12% downstream [S2].\n";
    let distant_report = audit_conflict_resolution(&matrix, distant_draft);
    assert_eq!(
        distant_report.items[0].status,
        ConflictResolutionStatus::BothCitedUnhedged
    );

    // Adjacent paragraphs with explicit contrast framing DO qualify as Reconciled.
    let adjacent_draft = "## Synthesis\n\n\
        Sensor A measured an 18% flow increase [S1].\n\n\
        However, Sensor B measured a 12% reduction downstream [S2].\n";
    let adjacent_report = audit_conflict_resolution(&matrix, adjacent_draft);
    assert_eq!(
        adjacent_report.items[0].status,
        ConflictResolutionStatus::Reconciled
    );
}
