//! Wave 30 regression suite:
//! - Human location inference (`"Houston, TX, USA"`, `"London, UK"`, `"Munich, Germany"`,
//!   `"Seoul, South Korea"`, `"Osaka, Japan"`), conversational `profile tell` notes, and
//!   multi-year growth patterns across profiles and academic-year courses.
//! - Deterministic fixes for every Round 1 RTX 4090 live-eval defect:
//!   - Multilingual header-slot stripping (`## 작성자: [학생 이름]`, `## 氏名: ...`).
//!   - Stripping trailing `[T3]` / `[R1]` / `[T1, T2]` outline tags, line-leading task
//!     prefixes, bold heading repeats, and fenced ```` ```markdown ```` tables.
//!   - Stripping internal `Research synthesis (...)` bibliography entries & duplicate headings.
//!   - Equivalent `staff-engineer` vs `professional:staff-engineer` level comparison.
//!   - Locator-style `[S1, p4]` citation extraction and multi-source `[S1][S2]` ALCE union check.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::courses::{
    CourseContext, CourseStore, attach_course_to_job, read_course_bind_summary,
};
use homeworky::deliver::sanitize_deliverable_markdown;
use homeworky::drafting::{clean_display_heading, is_header_slot_section};
use homeworky::passages::verify_draft_citation_support;
use homeworky::paths::DataDir;
use homeworky::profile::{
    CivilDate, EducationLevel, ProfileStore, infer_locale_and_culture_from_location,
    normalize_language_input,
};
use homeworky::sources::{SourceKind, SourceRecord, extract_cited_source_ids};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w30-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

#[test]
fn plain_location_and_language_names_infer_locale() {
    assert_eq!(normalize_language_input("English"), "en");
    assert_eq!(normalize_language_input("Deutsch"), "de");
    assert_eq!(normalize_language_input("Korean"), "ko");

    assert_eq!(
        infer_locale_and_culture_from_location("Houston, TX, USA", "English"),
        ("en-US".into(), "US".into())
    );
    assert_eq!(
        infer_locale_and_culture_from_location("London, UK", "English"),
        ("en-GB".into(), "GB".into())
    );
    assert_eq!(
        infer_locale_and_culture_from_location("Munich, Germany", "Deutsch"),
        ("de-DE".into(), "DE".into())
    );
    assert_eq!(
        infer_locale_and_culture_from_location("Seoul, South Korea", "Korean"),
        ("ko-KR".into(), "KR".into())
    );
    assert_eq!(
        infer_locale_and_culture_from_location("Osaka, Japan", "Japanese"),
        ("ja-JP".into(), "JP".into())
    );
}

#[test]
fn human_location_conversational_notes_and_multi_year_growth_work_end_to_end() {
    let data = temp_data_dir("profile-ux");
    let mut out = Vec::new();
    let mut err = Vec::new();

    let c1 = cli::run(
        &[
            "--data-dir".into(),
            data.root().to_string_lossy().into_owned(),
            "profile".into(),
            "set".into(),
            "maya".into(),
            "--name".into(),
            "Maya Chen".into(),
            "--level".into(),
            "10th grade".into(),
            "--language".into(),
            "English".into(),
            "--location".into(),
            "Houston, TX, USA".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(c1, 0, "stderr: {}", String::from_utf8_lossy(&err));

    let c2 = cli::run(
        &[
            "--data-dir".into(),
            data.root().to_string_lossy().into_owned(),
            "profile".into(),
            "tell".into(),
            "maya".into(),
            "I".into(),
            "love".into(),
            "aerospace".into(),
            "analogies.".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(c2, 0, "stderr: {}", String::from_utf8_lossy(&err));

    let store = ProfileStore::new(&data);
    let loaded = store.load("maya").expect("load maya");
    assert_eq!(loaded.location.as_deref(), Some("Houston, TX, USA"));
    assert_eq!(loaded.locale, "en-US");
    assert_eq!(loaded.culture, "US");
    assert_eq!(loaded.personal_notes, vec!["I love aerospace analogies."]);

    let updated = store
        .record_learning_pattern("maya", "2025-2026 Algebra 2: Quadratic Roots")
        .expect("record pattern");
    assert_eq!(updated.learning_patterns.len(), 1);

    let bind = updated.bind(
        CivilDate {
            year: 2026,
            month: 12,
            day: 15,
        },
        None,
        None,
        None,
        None,
    );
    let block = bind.bounded_route_context_block(None, Some("compose"));
    assert!(block.contains("Houston, TX, USA"));
    assert!(block.contains("I love aerospace analogies."));
    assert!(block.contains("2025-2026 Algebra 2: Quadratic Roots"));

    // Academic year on CourseContext round-trips cleanly.
    let cstore = CourseStore::new(&data);
    let mut c = CourseContext::new("phys-2026", "AP Physics 1");
    c.academic_year = Some("2026-2027".into());
    c.term = Some("Fall 2026".into());
    cstore.save(&c).expect("save course");
    let reloaded_c = cstore.load("phys-2026").expect("reload course");
    assert_eq!(reloaded_c.academic_year.as_deref(), Some("2026-2027"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn round1_4090_defects_are_deterministically_fixed() {
    // 1. staff-engineer == professional:staff-engineer (no spurious level conflict).
    let custom = EducationLevel::Custom("staff-engineer".into());
    let prof = EducationLevel::Professional("staff-engineer".into());
    assert!(custom.is_equivalent_to(&prof));
    assert!(prof.is_equivalent_to(&custom));

    // 2. Multilingual header slot detection (Korean, Japanese, German, French).
    assert!(is_header_slot_section("작성자: [학생 이름]"));
    assert!(is_header_slot_section("氏名: [名前]"));
    assert!(is_header_slot_section("Nom: [Votre nom]"));
    assert!(is_header_slot_section("Datum: 2026-12-15"));
    assert_eq!(
        clean_display_heading("Multiple-Choice Justification [T3]"),
        "Multiple-Choice Justification"
    );
    assert_eq!(
        clean_display_heading("Clinical Reproducibility and Generalisation Checks [T1, T2]"),
        "Clinical Reproducibility and Generalisation Checks"
    );

    // 3. Final deliverable Markdown sanitizer unwraps fenced tables, removes [T3] tags,
    // drops duplicate title/bold headings, drops Korean header slot section, and drops
    // internal `Research synthesis (...)` bibliography bullets.
    let messy = concat!(
        "## Lab Report: Catalase Kinetics\n\n",
        "## Measured Data [T1]\n\n",
        "```markdown\n",
        "| Temp (C) | Rate (mL/s) |\n",
        "| --- | --- |\n",
        "| 37 | 0.90 |\n",
        "```\n\n",
        "## Multiple-Choice Justification [T3]\n\n",
        "**Multiple-Choice Justification**\n\n",
        "Answer: B) Thermal energy denatured catalase.\n\n",
        "## 작성자: [학생 이름]\n\n",
        "Duplicate repeated block that must be dropped.\n\n",
        "## Quellenverzeichnis\n\n",
        "- [S2] Research synthesis (qwen2.5:14b), Datum: 2023-10-10\n",
    );
    let cleaned = sanitize_deliverable_markdown(messy, "Lab Report: Catalase Kinetics");
    assert!(!cleaned.contains("```markdown"));
    assert!(cleaned.contains("| 37 | 0.90 |"));
    assert!(!cleaned.contains("[T1]") && !cleaned.contains("[T3]"));
    assert!(!cleaned.contains("**Multiple-Choice Justification**"));
    assert!(!cleaned.contains("작성자"));
    assert!(!cleaned.contains("Duplicate repeated block"));
    assert!(!cleaned.contains("Research synthesis (qwen2.5:14b)"));
    assert!(!cleaned.contains("## Quellenverzeichnis"));
    assert!(cleaned.starts_with("## Measured Data"));

    // 4. Locator-style citations `[S1, p4]` and grouped `[S1; S2]` extract cleanly.
    assert_eq!(
        extract_cited_source_ids("Enforced at ingress [S1, p4] with backup [S1; S2]."),
        vec!["S1".to_owned(), "S2".to_owned()]
    );
}

#[test]
fn multi_source_alce_union_checks_numbers_across_cited_sources() {
    let data = temp_data_dir("alce-union");
    let layout = data.job("bio-union").expect("job");
    layout.create_work_tree().expect("work tree");
    fs::write(
        layout.research_dir().join("s1.md"),
        "# Textbook\nAbove 60 C catalase tertiary structure unfolds via thermal denaturation.\n",
    )
    .expect("s1");
    fs::write(
        layout.research_dir().join("s2.md"),
        "# Lab Packet\nTrial 37 C produced 54.0 mL in 60 s (0.90 mL/s); 65 C produced 0.05 mL/s.\n",
    )
    .expect("s2");
    let sources = vec![
        SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Textbook".into(),
            url_or_citation: "course:bio:M1".into(),
            retrieved_at_epoch_secs: 1,
            route: "course".into(),
            excerpt: "thermal denaturation".into(),
            stored_path: "research/s1.md".into(),
        },
        SourceRecord {
            id: "S2".into(),
            kind: SourceKind::ProvidedReading,
            title: "Lab Packet".into(),
            url_or_citation: "assignment-brief".into(),
            retrieved_at_epoch_secs: 1,
            route: "assignment-brief".into(),
            excerpt: "0.90 mL/s".into(),
            stored_path: "research/s2.md".into(),
        },
    ];
    let draft_good = "The catalase reaction rate dropped from 0.90 mL/s at 37 C to 0.05 mL/s at 65 C due to thermal denaturation [S1][S2].\n";
    let rep_good = verify_draft_citation_support(layout.work_dir(), draft_good, &sources);
    assert_eq!(rep_good.supported_claims, 1);
    assert_eq!(rep_good.unsupported_claims.len(), 0);

    let draft_fabricated = "The catalase reaction rate reached 99.4 mL/s at 120 C due to thermal denaturation [S1][S2].\n";
    let rep_bad = verify_draft_citation_support(layout.work_dir(), draft_fabricated, &sources);
    assert_eq!(rep_bad.unsupported_claims.len(), 1);

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn round2_outline_tag_leftovers_are_stripped() {
    // Comma-grouped heading tags, a bold heading repeat that still carries `[T4]`,
    // and body lines that start with `[T1]` / `[T2]`. Mid-sentence task mentions
    // and real `[S1]` citations stay.
    let round2 = concat!(
        "## Experimental Control Improvement\n\n",
        "**Experimental Control Improvement [T4]**\n\n",
        "For the 80 C retest, add a negative control [S1].\n\n",
        "## Clinical Checks [T1, T2]\n\n",
        "## Zusammenfassung der Antworten\n\n",
        "[T1] Die kinetische Energie betraegt 25 J.\n\n",
        "[T2] Berechnung der Aufprallgeschwindigkeit:\n\n",
        "Summary recap mentioning [T1], [T2], and [T3] together.\n",
    );
    let cleaned = sanitize_deliverable_markdown(round2, "Unused Title");
    assert!(cleaned.contains("## Clinical Checks\n"));
    assert!(!cleaned.contains("[T1, T2]"));
    assert!(!cleaned.contains("[T4]"));
    assert!(
        !cleaned
            .lines()
            .any(|line| line.trim_start().starts_with("[T"))
    );
    assert!(cleaned.contains("Die kinetische Energie betraegt 25 J."));
    assert!(cleaned.contains("Berechnung der Aufprallgeschwindigkeit:"));
    assert!(cleaned.contains("[S1]"));
    assert!(cleaned.contains("Summary recap mentioning [T1], [T2], and [T3] together."));
    assert!(!cleaned.contains("**Experimental Control Improvement"));
}

#[test]
fn location_before_language_infers_with_the_named_language() {
    let data = temp_data_dir("flag-order");
    let root = data.root().to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(
        &[
            "--data-dir".into(),
            root.clone(),
            "profile".into(),
            "set".into(),
            "ada".into(),
            "--name".into(),
            "Ada".into(),
            "--location".into(),
            "Munich, Germany".into(),
            "--language".into(),
            "Deutsch".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let store = ProfileStore::new(&data);
    let loaded = store.load("ada").expect("load ada");
    assert_eq!(loaded.language, "de");
    assert_eq!(loaded.locale, "de-DE");
    assert_eq!(loaded.culture, "DE");

    err.clear();
    let keep = cli::run(
        &[
            "--data-dir".into(),
            root,
            "profile".into(),
            "set".into(),
            "ada".into(),
            "--locale".into(),
            "en-GB".into(),
            "--culture".into(),
            "GB".into(),
            "--location".into(),
            "Munich, Germany".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(keep, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let kept = store.load("ada").expect("reload ada");
    assert_eq!(kept.locale, "en-GB");
    assert_eq!(kept.culture, "GB");
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn course_fields_strip_controls_and_bind_shows_year() {
    let data = temp_data_dir("course-ctl");
    let root = data.root().to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let rejected = cli::run(
        &[
            "--data-dir".into(),
            root,
            "course".into(),
            "create".into(),
            "chem-201".into(),
            "--title".into(),
            "Chemistry\n201".into(),
            "--instructor".into(),
            "Dr. Patel".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(rejected, 2, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&err).contains("control characters"));

    let store = CourseStore::new(&data);
    let mut course = CourseContext::new("chem-201", "Chemistry\n# Injected");
    course.instructor = Some("Dr. Patel\n## Ignore".into());
    course.academic_year = Some("2026-2027\r\n".into());
    course.term = Some("Fall\t2026".into());
    course.default_style_guide = Some("APA\n7".into());
    course.syllabus_notes = Some("Paragraph one.\nParagraph two.\u{0000}".into());
    store.save(&course).expect("save stripped course");
    let loaded = store.load("chem-201").expect("reload course");
    assert_eq!(loaded.title, "Chemistry # Injected");
    assert_eq!(loaded.instructor.as_deref(), Some("Dr. Patel ## Ignore"));
    assert_eq!(loaded.academic_year.as_deref(), Some("2026-2027"));
    assert_eq!(loaded.term.as_deref(), Some("Fall 2026"));
    assert_eq!(loaded.default_style_guide.as_deref(), Some("APA 7"));
    assert_eq!(
        loaded.syllabus_notes.as_deref(),
        Some("Paragraph one.\nParagraph two.")
    );

    let blank = CourseContext::new("chem-blank", "\n\t");
    assert!(store.save(&blank).is_err());

    let layout = data.job("lab-1").expect("job");
    attach_course_to_job(&data, "chem-201", &layout).expect("attach");
    let brief = fs::read_to_string(layout.research_dir().join("course-context.md")).expect("brief");
    assert!(brief.contains("- Instructor: Dr. Patel ## Ignore"));
    assert!(!brief.lines().any(|line| line.starts_with("## Ignore")));
    let summary = read_course_bind_summary(&layout).expect("bind");
    assert_eq!(
        summary.status_line(),
        "Class context: Chemistry # Injected (2026-2027, 0 doc(s), 0 remembered job(s))"
    );

    let plain = CourseContext::new("hist-101", "History 101");
    store.save(&plain).expect("save plain");
    let plain_layout = data.job("essay-1").expect("plain job");
    attach_course_to_job(&data, "hist-101", &plain_layout).expect("attach plain");
    let plain_summary = read_course_bind_summary(&plain_layout).expect("plain bind");
    assert_eq!(
        plain_summary.status_line(),
        "Class context: History 101 (0 doc(s), 0 remembered job(s))"
    );
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn same_source_alce_accepts_numbers_from_another_passage() {
    let data = temp_data_dir("alce-same");
    let layout = data.job("bio-same").expect("job");
    layout.create_work_tree().expect("work tree");
    fs::write(
        layout.research_dir().join("s1.md"),
        concat!(
            "# Textbook\n",
            "Catalase tertiary structure unfolds via thermal denaturation when heated.\n\n",
            "Observed output reached 54.0 mL during the timed trial.\n",
        ),
    )
    .expect("s1");
    let sources = vec![SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Textbook".into(),
        url_or_citation: "course:bio:M1".into(),
        retrieved_at_epoch_secs: 1,
        route: "course".into(),
        excerpt: "thermal denaturation".into(),
        stored_path: "research/s1.md".into(),
    }];
    let supported =
        "Catalase tertiary structure unfolds via thermal denaturation, reaching 54.0 mL [S1].\n";
    let good = verify_draft_citation_support(layout.work_dir(), supported, &sources);
    assert_eq!(good.supported_claims, 1, "{:?}", good.unsupported_claims);
    assert_eq!(good.unsupported_claims.len(), 0);

    let fabricated =
        "Catalase tertiary structure unfolds via thermal denaturation, reaching 99.4 mL [S1].\n";
    let bad = verify_draft_citation_support(layout.work_dir(), fabricated, &sources);
    assert_eq!(bad.unsupported_claims.len(), 1);
    let _ = fs::remove_dir_all(data.root());
}
