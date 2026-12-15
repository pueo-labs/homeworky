//! Wave 1 golden tests and end-to-end CLI verification (zero model calls, zero network).

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::intake::{
    IntakeRequest, IntakeSource, UnreadSourceKind, answer_question, run_intake,
};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::retention::{JobMeta, SECS_PER_DAY, prune_dry_run, validate_prunable_target};
use homeworky::schema::{OutputMode, QuestionsFile, Requirements, SCHEMA_VERSION, SlotStatus};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_data_dir(label: &str) -> (PathBuf, DataDir) {
    let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w1-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn fixed_date() -> CivilDate {
    CivilDate {
        year: 2026,
        month: 12,
        day: 7,
    }
}

fn sample_profile(id: &str, level: EducationLevel) -> Profile {
    Profile {
        id: id.into(),
        name: "Jordan Lee".into(),
        level,
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: None,
        ..Profile::default()
    }
}

#[test]
fn golden_rubric_table_essay() {
    let (root, data) = temp_data_dir("rubric-table");
    let profile = sample_profile("student10", EducationLevel::Grade(10));
    let req = IntakeRequest {
        job_id: "industrial-rev".into(),
        sources: vec![IntakeSource::TextFile(fixture_path(
            "rubric_table_essay.txt",
        ))],
        explicit_date: None,
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(res.requirements.schema_version, SCHEMA_VERSION);
    assert_eq!(res.requirements.output_mode, Some(OutputMode::Compose));
    assert_eq!(res.requirements.rubric.len(), 4);
    assert_eq!(res.requirements.rubric[0].name, "Thesis and Claim");
    assert_eq!(res.requirements.rubric[0].weight.as_deref(), Some("25%"));
    assert_eq!(res.requirements.tasks.len(), 3);
    assert_eq!(
        res.requirements.format_rules.citation_style.as_deref(),
        Some("MLA")
    );
    assert_eq!(res.requirements.format_rules.word_count_min, Some(800));
    assert_eq!(res.requirements.format_rules.word_count_max, Some(1000));
    assert!(res.requirements.format_rules.header_required);
    assert!(res.requirements.format_rules.name_slot);
    assert!(res.requirements.format_rules.date_slot);
    assert_eq!(res.requirements.format_rules.required_headings.len(), 5);
    assert!(
        res.requirements.open_gaps.is_empty(),
        "fully specified brief leaves zero gaps"
    );

    assert_eq!(res.brief.course_and_unit.status, SlotStatus::Quoted);
    assert_eq!(res.brief.rubric.status, SlotStatus::Quoted);
    assert_eq!(res.brief.due_date.status, SlotStatus::Quoted);
    assert_eq!(res.brief.length.status, SlotStatus::Quoted);
    assert_eq!(res.brief.prior_materials.status, SlotStatus::Quoted);
    assert_eq!(res.profile_bind.resolved_date, "7 December 2026");

    // Round-trip requirements.json from disk.
    let reloaded =
        Requirements::read_from_file(&res.layout.requirements_path()).expect("reload reqs");
    assert_eq!(reloaded, res.requirements);
    assert!(res.layout.framing_brief_path().is_file());
    assert!(res.layout.brief_dir().join("source-01.txt").is_file());
    assert!(
        !res.layout.output_dir().exists(),
        "intake does not write finished files to output/"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_missing_rubric_never_invents_criteria() {
    let (root, data) = temp_data_dir("missing-rubric");
    let profile = sample_profile("student10", EducationLevel::Grade(10));
    let req = IntakeRequest {
        job_id: "urban-heat".into(),
        sources: vec![IntakeSource::TextFile(fixture_path(
            "missing_rubric_report.txt",
        ))],
        explicit_date: None,
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(res.requirements.output_mode, Some(OutputMode::Compose));
    assert!(
        res.requirements.rubric.is_empty(),
        "must never invent rubric criteria"
    );
    assert_eq!(res.brief.rubric.status, SlotStatus::Missing);
    assert_eq!(
        res.requirements.format_rules.citation_style.as_deref(),
        Some("APA")
    );
    assert_eq!(res.requirements.format_rules.word_count_min, Some(500));
    assert_eq!(res.requirements.format_rules.word_count_max, Some(700));
    assert!(
        res.requirements
            .open_gaps
            .iter()
            .any(|g| g.field == "rubric"),
        "missing rubric must appear as an open gap"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_worksheet_style_fill() {
    let (root, data) = temp_data_dir("worksheet-fill");
    let profile = sample_profile("student8", EducationLevel::Grade(8));
    let req = IntakeRequest {
        job_id: "algebra-sheet".into(),
        sources: vec![IntakeSource::TextFile(fixture_path("worksheet_fill.txt"))],
        explicit_date: None,
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(res.requirements.output_mode, Some(OutputMode::Fill));
    assert_eq!(res.requirements.tasks.len(), 4);
    assert_eq!(res.requirements.rubric.len(), 2);
    assert!(res.requirements.format_rules.name_slot);
    assert!(res.requirements.format_rules.date_slot);
    assert_eq!(res.brief.length.status, SlotStatus::Inferred);
    assert_eq!(res.requirements.open_gaps.len(), 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_compose_essay_with_header_and_explicit_date_format() {
    let (root, data) = temp_data_dir("compose-header");
    let profile = sample_profile("student7", EducationLevel::Grade(7));
    let req = IntakeRequest {
        job_id: "giver-report".into(),
        sources: vec![IntakeSource::TextFile(fixture_path(
            "compose_essay_header.txt",
        ))],
        explicit_date: None,
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(res.requirements.output_mode, Some(OutputMode::Compose));
    assert!(res.requirements.format_rules.header_required);
    assert!(res.requirements.format_rules.name_slot);
    assert!(res.requirements.format_rules.date_slot);
    assert_eq!(
        res.requirements.format_rules.date_format.as_deref(),
        Some("DD/MM/YYYY")
    );
    assert_eq!(res.profile_bind.resolved_date, "07/12/2026");
    assert_eq!(res.requirements.format_rules.page_count_min, Some(3));
    assert_eq!(res.requirements.format_rules.page_count_max, Some(5));
    assert_eq!(res.requirements.rubric.len(), 3);
    assert_eq!(res.requirements.open_gaps.len(), 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_brief_leaves_only_real_gaps_as_questions() {
    let (root, data) = temp_data_dir("real-gaps-only");
    let profile = sample_profile("undergrad", EducationLevel::Undergraduate);
    let req = IntakeRequest {
        job_id: "compost-brief".into(),
        sources: vec![IntakeSource::TextFile(fixture_path(
            "only_real_gaps_brief.txt",
        ))],
        explicit_date: None,
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(res.requirements.output_mode, Some(OutputMode::Compose));
    assert_eq!(res.profile_bind.resolved_date, "2026-12-07");
    assert_eq!(
        res.requirements.format_rules.citation_style.as_deref(),
        Some("Chicago")
    );
    // Only due_date is missing in only_real_gaps_brief.txt!
    assert_eq!(res.requirements.open_gaps.len(), 1);
    assert_eq!(res.requirements.open_gaps[0].field, "due_date");

    let md = fs::read_to_string(res.layout.framing_brief_path()).expect("read brief");
    assert!(md.contains("### Due date [missing]"));
    assert!(md.contains("### Rubric [quoted]"));
    assert!(md.contains("Q1"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn records_unread_attachments_links_level_mismatch_and_undetermined_mode() {
    let (root, data) = temp_data_dir("gaps-and-unread");
    fs::create_dir_all(&root).expect("create root");
    let fake_photo = root.join("board_photo.jpg");
    let fake_pdf = root.join("handout.pdf");
    fs::write(&fake_photo, b"\xFF\xD8\xFF\xE0").expect("write photo");
    fs::write(&fake_pdf, b"%PDF-1.7\n").expect("write pdf");

    let profile = sample_profile("grade10", EducationLevel::Grade(10));
    let req = IntakeRequest {
        job_id: "ambiguous-job".into(),
        sources: vec![
            IntakeSource::PastedText {
                label: "note".into(),
                content: "Level: Undergraduate\nDiscuss civic participation in local elections."
                    .into(),
            },
            IntakeSource::UnreadFile {
                path: fake_photo,
                kind: UnreadSourceKind::Photo,
            },
            IntakeSource::UnreadFile {
                path: fake_pdf,
                kind: UnreadSourceKind::Pdf,
            },
            IntakeSource::UnfetchedLink("https://example.edu/syllabus".into()),
        ],
        explicit_date: Some("2026-12-22".into()),
        level_override: None,
        today: fixed_date(),
    };

    let res = run_intake(&data, &profile, &req).expect("intake succeeds");
    assert_eq!(
        res.requirements.output_mode, None,
        "must not guess output mode"
    );
    assert_eq!(res.requirements.output_mode_status, SlotStatus::Missing);
    assert_eq!(res.profile_bind.resolved_date, "2026-12-22");

    let gap_fields: Vec<&str> = res
        .requirements
        .open_gaps
        .iter()
        .map(|g| g.field.as_str())
        .collect();
    assert!(gap_fields.contains(&"output_mode"));
    assert!(gap_fields.contains(&"unread_source"));
    assert!(gap_fields.contains(&"unfetched_link"));
    assert!(gap_fields.contains(&"expected_level"));

    // Answer the output_mode gap and verify requirements.json updates cleanly.
    let mode_q = res
        .requirements
        .open_gaps
        .iter()
        .find(|g| g.field == "output_mode")
        .expect("output_mode question");
    answer_question(&data, "ambiguous-job", &mode_q.id, "compose").expect("answer mode");
    let updated = Requirements::read_from_file(&res.layout.requirements_path()).expect("reload");
    assert_eq!(updated.output_mode, Some(OutputMode::Compose));
    let qfile = QuestionsFile::read_from_file(&res.layout.questions_path()).expect("reload qfile");
    assert!(
        qfile
            .questions
            .iter()
            .any(|q| q.id == mode_q.id && q.answer.as_deref() == Some("compose"))
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_end_to_end_profile_intake_pin_and_prune() {
    let (root, data) = temp_data_dir("cli-e2e");
    let dd = root.to_string_lossy().into_owned();

    let run_cmd = |extra: &[&str], input: &str| -> (u8, String, String) {
        let mut args = vec!["--data-dir".to_owned(), dd.clone()];
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        let mut stdin = Cursor::new(input.as_bytes());
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = cli::run(&args, &mut stdin, &mut stdout, &mut stderr);
        (
            code,
            String::from_utf8_lossy(&stdout).into_owned(),
            String::from_utf8_lossy(&stderr).into_owned(),
        )
    };

    // 1. stages prints intake first and voice last
    let (code, out, _) = run_cmd(&["stages"], "");
    assert_eq!(code, 0);
    assert!(out.starts_with("1. intake\n"));
    assert!(out.contains("9. voice\n"));

    // 2. profile set, list, show, advance (decline then accept)
    let (code, _, err) = run_cmd(
        &[
            "profile",
            "set",
            "sam",
            "--name",
            "Sam Patel",
            "--level",
            "grade-10",
            "--language",
            "en",
            "--locale",
            "en-US",
            "--culture",
            "US",
            "--course",
            "World History",
        ],
        "",
    );
    assert_eq!(code, 0, "stderr: {err}");

    let (code, out, _) = run_cmd(&["profile", "list"], "");
    assert_eq!(code, 0);
    assert!(out.contains("sam\tSam Patel\tgrade-10\ten-US"));

    let (code, out, _) = run_cmd(&["profile", "show", "sam"], "");
    assert_eq!(code, 0);
    assert!(out.contains("dynamic_date:"));

    // Decline advance -> remains grade-10
    let (code, out, _) = run_cmd(&["profile", "advance", "sam"], "n\n");
    assert_eq!(code, 0);
    assert!(out.contains("Not applied"));
    assert_eq!(
        ProfileStore::new(&data).load("sam").expect("load").level,
        EducationLevel::Grade(10)
    );

    // Accept advance -> becomes grade-11
    let (code, out, _) = run_cmd(&["profile", "advance", "sam"], "yes\n");
    assert_eq!(code, 0);
    assert!(out.contains("Advanced profile 'sam' from grade-10 to grade-11"));
    assert_eq!(
        ProfileStore::new(&data).load("sam").expect("load").level,
        EducationLevel::Grade(11)
    );

    // 3. intake via stdin
    let fixture =
        fs::read_to_string(fixture_path("only_real_gaps_brief.txt")).expect("read fixture");
    let (code, out, err) = run_cmd(
        &[
            "intake",
            "--job",
            "cli-job-1",
            "--profile",
            "sam",
            "--stdin",
        ],
        &fixture,
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("output_mode: compose"));

    // 4. pin, unpin, and prune dry-run (plus --apply rejection in Wave 1)
    let (code, out, _) = run_cmd(&["pin", "cli-job-1"], "");
    assert_eq!(code, 0);
    assert!(out.contains("now pinned"));

    // Make job artificially old and verify prune skips it while pinned, then selects after unpin.
    let job = data.job("cli-job-1").expect("job");
    let mut meta = JobMeta::read_from_job(&job).expect("read meta");
    meta.last_write_epoch_secs = 10 * SECS_PER_DAY;
    meta.write_to_job(&job).expect("write old meta");

    let report = prune_dry_run(&data, 250 * SECS_PER_DAY, None).expect("dry run");
    assert_eq!(report.skipped_pinned.len(), 1);
    assert_eq!(report.would_prune.len(), 0);

    let (code, out, _) = run_cmd(&["unpin", "cli-job-1"], "");
    assert_eq!(code, 0);
    assert!(out.contains("now unpinned"));

    let (code, out, _) = run_cmd(&["prune"], "");
    assert_eq!(code, 0);
    assert!(out.contains("Prune dry-run"));

    let (code, out, err) = run_cmd(&["prune", "--apply"], "");
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("Prune apply"));

    // Verify validate_prunable_target refuses output/ and profiles/
    assert!(validate_prunable_target(&data, data.output_root()).is_err());
    assert!(validate_prunable_target(&data, &data.profiles_dir()).is_err());

    let _ = fs::remove_dir_all(&root);
}
