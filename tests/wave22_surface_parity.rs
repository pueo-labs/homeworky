//! Wave 22 cross-surface CLI parity tests: `homeworky check` (exact arithmetic, equations with
//! domain checks, units + significant figures, and ALCE job citation support), `homeworky status`
//! effective-level / citation-support / digest-manifest reporting, and `homeworky research --saved-web`.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::adaptive::{
    AdaptiveAction, AdaptiveDecision, append_adaptive_decision, record_stage_digests,
};
use homeworky::cli::run as run_cli;
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::json::{JsonValue, parse as parse_json};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::sources::read_source_records;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave22-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn invoke_cli(data: &DataDir, args: &[&str]) -> (u8, String, String) {
    let mut full_args = vec![
        "--data-dir".to_owned(),
        data.root().to_string_lossy().into_owned(),
    ];
    full_args.extend(args.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_cli(&full_args, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn setup_alpine_job(tag: &str) -> (DataDir, IntakeResult) {
    let data = temp_data_dir(tag);
    fs::create_dir_all(data.root()).expect("mkdir");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Custom("first-year apprentice".into()),
        language: "en".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "alpine-policy".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Explain alpine grading permits citing the official rules.\n".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: Some(EducationLevel::Custom(
                "advanced municipal policy seminar".into(),
            )),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    let web_file = data.root().join("alpine-rules.html.txt");
    fs::write(
        &web_file,
        "Above 2000 meters elevation, standard grading permits are prohibited unless the Alpine Board grants a permafrost mitigation waiver.\n",
    )
    .expect("write web");
    let (code, out, err) = invoke_cli(
        &data,
        &[
            "research",
            "--job",
            "alpine-policy",
            "--saved-web",
            &web_file.to_string_lossy(),
            "https://example.gov/alpine-rules",
        ],
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("1 saved web"), "out: {out}");
    (data, intake)
}

#[test]
fn cli_check_verifies_exact_math_equations_domain_units_and_sig_figs() {
    let data = temp_data_dir("cli-check-math");

    let (code, out, err) = invoke_cli(&data, &["check", "--math", "(18 + 6) / 4 - 2", "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    let val = parse_json(&out).expect("json");
    assert_eq!(val.get("exact").and_then(JsonValue::as_str), Some("4"));

    let (code, out, err) = invoke_cli(
        &data,
        &[
            "check",
            "--equation",
            "2x + 3 = 11",
            "--var",
            "x",
            "--value",
            "4",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr: {err}");
    let eq_ok = parse_json(&out).expect("json");
    assert_eq!(
        eq_ok.get("verified").and_then(JsonValue::as_bool),
        Some(true)
    );

    let (code, out, _err) = invoke_cli(
        &data,
        &[
            "check",
            "--equation",
            "6 / (x - 2) = 3",
            "--var",
            "x",
            "--value",
            "2",
            "--forbid",
            "2",
            "--json",
        ],
    );
    assert_eq!(code, 1, "domain violation must exit 1");
    let eq_bad = parse_json(&out).expect("json");
    assert_eq!(
        eq_bad.get("domain_violation").and_then(JsonValue::as_bool),
        Some(true)
    );

    let (code, out, err) = invoke_cli(
        &data,
        &[
            "check",
            "--value",
            "2.7",
            "--unit",
            "g/cm^3",
            "--expected",
            "13.56 / 5.00",
            "--sig-figs",
            "2",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr: {err}");
    let qty_ok = parse_json(&out).expect("json");
    assert_eq!(
        qty_ok.get("verified").and_then(JsonValue::as_bool),
        Some(true)
    );

    let (code, out, _err) = invoke_cli(
        &data,
        &[
            "check",
            "--value",
            "2.712",
            "--unit",
            "g/cm^3",
            "--expected",
            "13.56 / 5.00",
            "--sig-figs",
            "2",
            "--json",
        ],
    );
    assert_eq!(code, 1, "4 sig figs must fail 2-sig-fig rubric check");
    let qty_bad = parse_json(&out).expect("json");
    assert_eq!(
        qty_bad.get("sig_figs_ok").and_then(JsonValue::as_bool),
        Some(false)
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn cli_saved_web_check_job_and_status_expose_wave_18_to_21_metadata() {
    let (data, intake) = setup_alpine_job("cli-parity-job");
    let sources = read_source_records(&intake.layout.sources_path()).expect("sources");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].kind.as_str(), "saved_web_evidence");

    fs::create_dir_all(intake.layout.output_dir()).expect("output dir");
    fs::write(
        intake.layout.output_dir().join("deliverable.md"),
        "Above 2000 meters elevation, standard grading permits are prohibited unless the Alpine Board grants a permafrost mitigation waiver [S1].\n",
    )
    .expect("write deliverable");
    let _ = record_stage_digests(&intake.layout, &intake.requirements);
    let _ = append_adaptive_decision(
        &intake.layout,
        &AdaptiveDecision {
            step: 1,
            action: AdaptiveAction::RunTargetedCheck {
                check_kind: "citation_support",
            },
            rationale: "Checked draft citations against saved web evidence.".into(),
            input_digest: "deadbeef12345678".into(),
        },
    );

    let (code, out, err) = invoke_cli(&data, &["check", "alpine-policy", "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    let check_json = parse_json(&out).expect("check json");
    assert_eq!(
        check_json
            .get("citation_support")
            .and_then(|c| c.get("all_cited_claims_supported"))
            .and_then(JsonValue::as_bool),
        Some(true)
    );
    assert_eq!(
        check_json
            .get("adaptive_decisions")
            .and_then(JsonValue::as_u64),
        Some(1)
    );

    fs::write(
        intake.layout.notes_dir().join("citation-support.json"),
        r#"{"schema_version":1,"total_claims":1,"syntactically_cited_claims":1,"supported_claims":1,"all_cited_claims_supported":true,"unsupported_claims":[],"unknown_citation_claims":[],"model_note_only_claims":[],"independent_evidence_cited":["S1"],"independent_web_evidence_cited":["S1"]}"#,
    )
    .expect("write cs");
    let (code, status_out, err) = invoke_cli(&data, &["status", "alpine-policy", "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    let status = parse_json(&status_out).expect("status json");
    assert_eq!(
        status.get("effective_level").and_then(JsonValue::as_str),
        Some("advanced municipal policy seminar")
    );
    assert_eq!(
        status
            .get("effective_level_source")
            .and_then(JsonValue::as_str),
        Some("per-job override")
    );
    assert_eq!(
        status
            .get("stage_digests_present")
            .and_then(JsonValue::as_bool),
        Some(true)
    );
    assert_eq!(
        status
            .get("adaptive_decisions_count")
            .and_then(JsonValue::as_u64),
        Some(1)
    );

    fs::write(
        intake.layout.output_dir().join("deliverable.md"),
        "Standard grading permits are always permitted everywhere without exception [S1].\n",
    )
    .expect("write bad deliverable");
    let (code, _out, _err) = invoke_cli(&data, &["check", "alpine-policy"]);
    assert_eq!(code, 1, "contradicted citation must exit 1");

    let _ = fs::remove_dir_all(data.root());
}
