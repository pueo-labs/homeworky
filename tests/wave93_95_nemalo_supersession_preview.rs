//! Waves 93-95 deterministic tests:
//! 1. Wave 93: Modern optional `nemalo` contract (`--units=selected --evidence`,
//!    `nemaloevidence2:` token validation, `library citation`, `library evidence-check`).
//! 2. Wave 94: Pure-Rust class material supersession (`--replaces M1`, `--valid-from`,
//!    `--valid-until`) skipping superseded docs on job attach + `retune --source-changed`.
//! 3. Wave 95: Pure-Rust `homeworky research --preview` shortlist without writing `sources.jsonl`.

use std::fs;
use std::path::PathBuf;

use homeworky::cli::run as run_with_io;
use homeworky::courses::{
    CourseContext, CourseMaterialRole, CourseStore, attach_course_to_job,
    course_readings_for_research,
};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::sources::{is_safe_nemalo_evidence_ref, read_source_records};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w93-95-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn run_cli(args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&owned, &mut std::io::empty(), &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

fn sample_course(id: &str) -> CourseContext {
    CourseContext {
        schema_version: 1,
        id: id.into(),
        title: "Chemistry 201".into(),
        instructor: Some("Dr. Patel".into()),
        academic_year: Some("2026-2027".into()),
        term: Some("Fall 2026".into()),
        default_level: Some(EducationLevel::Grade(10)),
        default_style_guide: Some("APA".into()),
        syllabus_notes: None,
        materials: Vec::new(),
        history: Vec::new(),
    }
}

fn sample_profile() -> Profile {
    Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
        language: "English".into(),
        location: None,
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: None,
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    }
}

#[test]
fn wave93_nemalo_evidence_token_validation_and_modern_contract() {
    assert!(is_safe_nemalo_evidence_ref(
        "nemaloevidence2:abc123_def-456"
    ));
    let real_len_token = format!("nemaloevidence2:{}", "a".repeat(740));
    assert!(
        is_safe_nemalo_evidence_ref(&real_len_token),
        "must accept real ~740-byte base64url nemaloevidence2 tokens"
    );
    let oversized_token = format!("nemaloevidence2:{}", "a".repeat(2050));
    assert!(!is_safe_nemalo_evidence_ref(&oversized_token));
    assert!(is_safe_nemalo_evidence_ref("nemaloevidence1:legacy_tok"));
    assert!(!is_safe_nemalo_evidence_ref("--ref=bad"));
    assert!(!is_safe_nemalo_evidence_ref("nemaloevidence2:bad;rm -rf /"));
    assert!(!is_safe_nemalo_evidence_ref("http://example.com"));
    assert!(!is_safe_nemalo_evidence_ref("nemaloevidence2:"));
    assert!(!is_safe_nemalo_evidence_ref(" nemaloevidence2:abc "));

    #[cfg(unix)]
    {
        use homeworky::sources::{NemaloBackend, NemaloCli};
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp_dir("nemalo-mock");
        let mock_bin = dir.join("nemalo-mock.sh");
        let lib_dir = dir.join("books");
        fs::create_dir_all(&lib_dir).unwrap();
        let script = r#"#!/bin/sh
if [ "$1" = "content" ] && [ "$2" = "search" ]; then
  for arg in "$@"; do
    case "$arg" in
      --root=*) exit 2 ;;
    esac
  done
  printf '{"schema_version":1,"command":"content","action":"search","status":"ok","data":{"hits":[{"asset_id":"sha256:deadbeef","title":"Principles of Thermodynamics","unit":3}]}}\n'
  exit 0
fi
if [ "$1" = "content" ] && [ "$2" = "read" ]; then
  printf '{"schema_version":1,"command":"content","action":"read","status":"ok","data":{"text":"The second law states that total entropy never decreases in an isolated system.","gaps":[{"kind":"figure"}],"evidence":{"reference":"nemaloevidence2:sha256_deadbeef_u3","coverage":{"gaps":[{"kind":"figure"}]}}}}\n'
  exit 0
fi
if [ "$1" = "library" ] && [ "$2" = "citation" ]; then
  printf '{"schema_version":1,"command":"library","action":"citation","status":"ok","data":{"csl_json":[{"title":"Principles of Thermodynamics","publisher":"Academic Press","author":[{"literal":"Carnot"}]}]}}\n'
  exit 0
fi
if [ "$1" = "library" ] && [ "$2" = "evidence-check" ]; then
  printf '{"schema_version":1,"command":"library","action":"evidence-check","status":"ok","data":{"items":[{"reference":"nemaloevidence2:sha256_deadbeef_u3","status":"current"},{"reference":"nemaloevidence2:stale_tok","status":"stale","stale_binding":"holding"}]}}\n'
  exit 0
fi
exit 1
"#;
        fs::write(&mock_bin, script).unwrap();
        let mut perms = fs::metadata(&mock_bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock_bin, perms).unwrap();

        let cli = NemaloCli::new(&mock_bin, &lib_dir);
        let hit = cli
            .lookup_bounded("entropy", 4096)
            .unwrap()
            .expect("nemalo hit");
        assert_eq!(hit.asset_id, "sha256:deadbeef");
        assert_eq!(hit.unit, 3);
        assert_eq!(
            hit.evidence_ref.as_deref(),
            Some("nemaloevidence2:sha256_deadbeef_u3")
        );
        assert_eq!(hit.gap_count, 1);
        assert_eq!(
            hit.citation_meta.as_deref(),
            Some("Carnot - Principles of Thermodynamics - Academic Press")
        );

        let verified = cli
            .verify_evidence_refs(&[
                "nemaloevidence2:sha256_deadbeef_u3",
                "nemaloevidence2:stale_tok",
                "bad-token-ignored",
            ])
            .unwrap();
        assert_eq!(verified.len(), 2);
        assert!(verified[0].1);
        assert!(!verified[1].1);
        assert_eq!(verified[1].2, "stale_binding:holding");

        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn wave94_class_replaces_supersedes_old_material_on_attach() {
    let dir = tmp_dir("course-replaces");
    let data = DataDir::new(dir.join("data"));
    let old_doc = dir.join("syllabus-2025.md");
    let new_doc = dir.join("syllabus-2026.md");
    fs::write(&old_doc, "Old 2025 grading rubric: 3 essays.").unwrap();
    fs::write(
        &new_doc,
        "Updated 2026 grading rubric: 4 labs and final report.",
    )
    .unwrap();

    let store = CourseStore::new(&data);
    store.save(&sample_course("chem-201")).unwrap();

    let m1 = store
        .add_material_file(
            "chem-201",
            &old_doc,
            Some("Syllabus 2025"),
            CourseMaterialRole::Syllabus,
        )
        .unwrap();
    assert_eq!(m1.id, "M1");

    // Add updated syllabus superseding M1 via CLI `--replaces M1 --valid-from 2026-08-20`.
    let dd = data.root().to_string_lossy().into_owned();
    let new_str = new_doc.to_string_lossy().into_owned();
    let (code, out, err) = run_cli(&[
        "--data-dir",
        &dd,
        "course",
        "add-doc",
        "chem-201",
        "--file",
        &new_str,
        "--role",
        "syllabus",
        "--title",
        "Syllabus 2026",
        "--replaces",
        "M1",
        "--valid-from",
        "2026-08-20",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("[M2]"));

    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "lab-supersede".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Write the lab report.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();

    let rep = attach_course_to_job(&data, "chem-201", &intake.layout).unwrap();
    assert_eq!(rep.citable_sources_added, 1, "superseded M1 skipped");
    let sources = read_source_records(&intake.layout.sources_path()).unwrap();
    assert_eq!(sources.len(), 1);
    assert!(sources[0].title.contains("Syllabus 2026"));

    let readings = course_readings_for_research(&data, "chem-201");
    assert_eq!(readings.len(), 1, "course_readings_for_research skips M1");
    assert!(readings[0].title.contains("Syllabus 2026"));

    let errata = dir.join("errata.md");
    fs::write(&errata, "Errata note for lab 3.").unwrap();
    let m3 = store
        .add_material_file_with_meta(
            "chem-201",
            &errata,
            Some("Lab 3 Errata"),
            CourseMaterialRole::LectureNotes,
            Some("M3"),
            None,
            None,
        )
        .unwrap();
    assert_eq!(m3.id, "M3");
    assert!(m3.replaces.is_none(), "self-replacement must be ignored");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave94_retune_source_changed_reports_retraction_impact() {
    let dir = tmp_dir("retune-impact");
    let data = DataDir::new(dir.join("data"));
    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "impact-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Explain thermal expansion.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();
    fs::create_dir_all(intake.layout.draft_dir()).unwrap();
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "Metals expand when heated [S1].\n\nWater reaches maximum density at 4 C [S2].\n",
    )
    .unwrap();
    let dd = data.root().to_string_lossy().into_owned();
    let (code, _out, err) = run_cli(&[
        "--data-dir",
        &dd,
        "retune",
        "impact-job",
        "--source-changed",
        "S2",
        "--feedback",
        "Update paragraph citing S2.",
    ]);
    assert_eq!(code, 1, "content retune without --model must fail closed");
    assert!(
        err.contains("Retraction-impact: changed source(s) [S2] affect paragraph(s): P2"),
        "expected retraction impact on stderr, got: {err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave95_research_preview_prints_shortlist_without_writing_sources() {
    let dir = tmp_dir("research-preview");
    let data = DataDir::new(dir.join("data"));
    let reading = dir.join("notes.md");
    fs::write(
        &reading,
        "Photosynthesis converts light energy into chemical energy.",
    )
    .unwrap();

    let profile = sample_profile();
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "bio-preview".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Explain photosynthesis briefly.".into(),
            }],
            explicit_date: Some("2026-12-25".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();

    let dd = data.root().to_string_lossy().into_owned();
    let rpath = reading.to_string_lossy().into_owned();
    let (code, out, err) = run_cli(&[
        "--data-dir",
        &dd,
        "research",
        "--job",
        "bio-preview",
        "--reading",
        &rpath,
        "--nemalo-query",
        "chloroplast",
        "--preview",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("Research shortlist preview"));
    assert!(out.contains("[reading] notes"));
    assert!(out.contains("[nemalo-query] \"chloroplast\""));
    assert!(
        !intake.layout.sources_path().exists(),
        "--preview must not write sources.jsonl"
    );

    let _ = fs::remove_dir_all(&dir);
}
