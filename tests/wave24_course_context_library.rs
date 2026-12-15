//! Wave 24 tests: local per-class context library (`<data-dir>/courses/`), strict cross-class
//! isolation, SHA-256 material deduplication, current-assignment rubric precedence over syllabus
//! and prior-work examples, cross-assignment continuity (`course remember`), retention protection
//! against `prune`, and CLI `--course` integration.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::courses::{
    CourseContext, CourseMaterialRole, CourseStore, attach_course_to_job, read_course_bind_summary,
};
use homeworky::paths::DataDir;
use homeworky::retention::{now_epoch_secs, prune_apply, validate_prunable_target};
use homeworky::sources::read_source_records;
use homeworky::student_workflow::build_concept_notes_from_sources;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave24-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn invoke_cli(data: &DataDir, args: &[&str], stdin_text: &str) -> (u8, String, String) {
    let mut full_args = vec![
        "--data-dir".to_owned(),
        data.root().to_string_lossy().into_owned(),
    ];
    full_args.extend(args.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(stdin_text.as_bytes().to_vec());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_cli(&full_args, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn seed_two_classes(tag: &str) -> DataDir {
    let data = temp_data_dir(tag);
    fs::create_dir_all(data.root()).expect("mkdir");
    let setup_cmds: &[&[&str]] = &[
        &[
            "profile",
            "set",
            "alex",
            "--name",
            "Alex",
            "--level",
            "10th grade honors",
        ],
        &[
            "course",
            "create",
            "chem-201",
            "--title",
            "Chemistry 201",
            "--instructor",
            "Dr. Patel",
            "--term",
            "Fall 2026",
            "--style-guide",
            "APA",
            "--notes",
            "Always show SI units on lab sheets.",
        ],
        &["course", "create", "hist-101", "--title", "History 101"],
    ];
    for cmd in setup_cmds {
        let (c, _, e) = invoke_cli(&data, cmd, "");
        assert_eq!(c, 0, "stderr: {e}");
    }

    let chem_book = data.root().join("chem-ch3.md");
    let chem_prior = data.root().join("old-lab1.md");
    let hist_doc = data.root().join("hist-treaty.md");
    fs::write(&chem_book, "# Chemistry Ch 3\nAluminum density is 2.7 g/cm^3 due to face-centered cubic atomic packing.\n").expect("write chem");
    fs::write(
        &chem_prior,
        "# Old Lab 1\nUsed 4 significant figures (2.712 g/cm^3).\n",
    )
    .expect("write prior");
    fs::write(
        &hist_doc,
        "# History Treaty Secret\nHIST_101_ONLY_SENTINEL: Treaty of 1814.\n",
    )
    .expect("write hist");

    let cb = chem_book.to_string_lossy().into_owned();
    let cp = chem_prior.to_string_lossy().into_owned();
    let hd = hist_doc.to_string_lossy().into_owned();
    let doc_cmds: &[&[&str]] = &[
        &[
            "course",
            "add-doc",
            "chem-201",
            "--file",
            &cb,
            "--role",
            "textbook",
            "--title",
            "Chemistry Ch 3",
        ],
        &[
            "course", "add-doc", "chem-201", "--file", &cb, "--role", "textbook",
        ],
        &[
            "course",
            "add-doc",
            "chem-201",
            "--file",
            &cp,
            "--role",
            "prior-work",
            "--title",
            "Lab 1 Prior Sample",
        ],
        &[
            "course", "add-doc", "hist-101", "--file", &hd, "--role", "textbook",
        ],
    ];
    for cmd in doc_cmds {
        let (code, _, err) = invoke_cli(&data, cmd, "");
        assert_eq!(code, 0, "stderr: {err}");
    }
    data
}

#[test]
fn course_library_deduplicates_docs_isolates_classes_and_enforces_precedence() {
    let data = seed_two_classes("iso");
    let store = CourseStore::new(&data);
    let chem = store.load("chem-201").expect("load chem");
    assert_eq!(
        chem.materials.len(),
        2,
        "duplicate textbook deduplicated by SHA-256"
    );

    let (code, out, err) = invoke_cli(
        &data,
        &[
            "intake",
            "--job",
            "chem-hw1",
            "--profile",
            "alex",
            "--course",
            "chem-201",
            "--stdin",
        ],
        "Title: Density Lab 2\nCalculate Aluminum density to 2 significant figures using g/cm^3.\n",
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("class_context: Chemistry 201"), "out: {out}");

    let hw1 = data.job("chem-hw1").expect("hw1");
    let sources = read_source_records(&hw1.sources_path()).expect("sources");
    assert_eq!(sources.len(), 1, "only citable textbook attached as [S1]");
    assert!(sources[0].title.contains("Chemistry Ch 3"));
    let ctx_md = fs::read_to_string(hw1.research_dir().join("course-context.md")).expect("ctx");
    assert!(!ctx_md.contains("HIST_101_ONLY_SENTINEL"));
    assert!(ctx_md.contains("Lab 1 Prior Sample"));
    assert!(ctx_md.contains("always take precedence"));
    assert_eq!(
        read_course_bind_summary(&hw1).expect("bind").course_id,
        "chem-201"
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn course_remember_carries_concepts_into_next_assignment_idempotently() {
    let data = seed_two_classes("continuity");
    let (c, _, e) = invoke_cli(
        &data,
        &[
            "intake",
            "--job",
            "chem-hw1",
            "--profile",
            "alex",
            "--course",
            "chem-201",
            "--stdin",
        ],
        "Title: Density Lab 2\nCalculate Aluminum density to 2 significant figures.\n",
    );
    assert_eq!(c, 0, "stderr: {e}");
    let hw1 = data.job("chem-hw1").expect("hw1");
    let hw1_reqs =
        homeworky::schema::Requirements::read_from_file(&hw1.requirements_path()).expect("reqs");
    let hw1_sources = read_source_records(&hw1.sources_path()).expect("sources");
    let _ = build_concept_notes_from_sources(&hw1, &hw1_reqs, &hw1_sources).expect("notes");

    let (c, _, e) = invoke_cli(
        &data,
        &["course", "remember", "chem-201", "--job", "chem-hw1"],
        "",
    );
    assert_eq!(c, 0, "stderr: {e}");

    let (c, _, e) = invoke_cli(
        &data,
        &[
            "intake",
            "--job",
            "chem-hw2",
            "--profile",
            "alex",
            "--course",
            "chem-201",
            "--stdin",
        ],
        "Title: Alloy Comparison Lab 3\nCompare aluminum and copper packing structures.\n",
    );
    assert_eq!(c, 0, "stderr: {e}");
    let hw2 = data.job("chem-hw2").expect("hw2");
    let ctx2 = fs::read_to_string(hw2.research_dir().join("course-context.md")).expect("ctx2");
    assert!(ctx2.contains("Earlier Assignments Covered in This Class"));
    assert!(ctx2.contains("Density Lab 2"));

    let reattach = attach_course_to_job(&data, "chem-201", &hw2).expect("reattach");
    assert_eq!(reattach.citable_sources_added, 0);

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn course_directory_is_permanently_protected_from_prune_and_supports_cli_list_show() {
    let data = seed_two_classes("prune-safe");
    assert!(validate_prunable_target(&data, &data.courses_dir().join("chem-201")).is_err());
    let applied = prune_apply(&data, now_epoch_secs() + 365 * 86_400, Some(1)).expect("prune");
    assert_eq!(applied.deleted.len(), 0);
    assert!(
        data.courses_dir()
            .join("chem-201")
            .join("course.json")
            .is_file()
    );

    let store = CourseStore::new(&data);
    let mut bio = CourseContext::new("bio-101", "Biology 101");
    bio.syllabus_notes = Some("Weekly quizzes.".into());
    store.save(&bio).expect("save bio");
    assert_eq!(
        CourseMaterialRole::parse("formula-sheet"),
        Some(CourseMaterialRole::FormulaSheet)
    );
    assert_eq!(store.list().expect("list").len(), 3);

    let (c, list_out, e) = invoke_cli(&data, &["course", "list"], "");
    assert_eq!(c, 0, "stderr: {e}");
    assert!(list_out.contains("chem-201"));
    let (c, show_out, e) = invoke_cli(&data, &["course", "show", "chem-201", "--json"], "");
    assert_eq!(c, 0, "stderr: {e}");
    assert!(show_out.contains("\"title\": \"Chemistry 201\""));

    let _ = fs::remove_dir_all(data.root());
}
