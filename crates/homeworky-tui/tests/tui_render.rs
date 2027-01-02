//! Headless TUI rendering tests covering all 5 views, all 4 themes, empty states,
//! Quick lessons reveal, and Quiz me navigation via `ratatui::backend::TestBackend`.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky_tui::{ActiveTab, TuiApp, TuiTheme};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-tui-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn screen_text(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    buffer
        .content()
        .chunks(usize::from(buffer.area.width))
        .map(|row| {
            row.iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                + "\n"
        })
        .collect()
}

/// The job page opens with the same "Check these first" list as the handoff, shown once.
fn assert_list_opens_the_job_page(
    app: &TuiApp,
    layout: &homeworky::paths::JobLayout,
    terminal: &mut Terminal<TestBackend>,
) {
    assert_eq!(app.jobs.len(), 1);
    let report = homeworky::trust::TrustReport::read(layout).expect("trust report");
    assert_eq!(app.jobs[0].check_first, report.lines());
    terminal.draw(|f| app.render(f)).expect("draw job");
    let screen = screen_text(terminal);
    assert_eq!(screen.matches("Check these first").count(), 1, "{screen}");
    let list = screen.find("Check these first").expect("list");
    assert!(list < screen.find("Profile").expect("profile"), "{screen}");
}

#[test]
fn tui_renders_empty_state_and_populated_job_across_all_tabs_and_themes() {
    let data = temp_data_dir("render");
    let empty_app = TuiApp::load(&data);
    assert_eq!(empty_app.jobs.len(), 0);

    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("test backend");
    terminal.draw(|f| empty_app.render(f)).expect("draw empty");
    let buf_text = format!("{:?}", terminal.backend().buffer());
    assert!(buf_text.contains("Empty workspace"));

    // Create a delivered job and reload TUI.
    let profile = Profile {
        id: "p1".into(),
        name: "Taylor Brooks".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("History 10".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "tui-essay".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Industrial Canals Essay\nWrite a 300 word essay on canal transport.\n1. Explain shipping costs.\n".into(),
            }],
            explicit_date: Some("2026-12-07".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Core Analysis\n\nCanals cut freight costs dramatically in 1825 [S1].\n",
    )
    .expect("draft");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        None,
        0,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Chill,
        },
    )
    .expect("deliver");

    let mut app = TuiApp::load(&data);
    assert_list_opens_the_job_page(&app, &intake.layout, &mut terminal);

    // Cycle every tab and every theme cleanly.
    for tab in ActiveTab::ALL {
        app.tab = tab;
        for theme in [
            TuiTheme::Dark,
            TuiTheme::Light,
            TuiTheme::PhosphorGreen,
            TuiTheme::AmberCrt,
        ] {
            app.theme = theme;
            terminal.draw(|f| app.render(f)).expect("draw frame");
        }
    }

    assert!(!app.handle_key('t'));
    assert!(!app.handle_key('3'));
    assert!(!app.handle_key(' '));
    assert!(app.reveal_answer);
    assert!(!app.handle_key('s'));
    assert!(
        !app.reveal_answer,
        "switching guide slice must hide previously revealed check answer"
    );
    assert!(!app.handle_key('4'));
    assert!(!app.handle_key('n'));
    assert_eq!(app.quiz_index, 1);
    assert!(!app.handle_key('p'));
    assert_eq!(app.quiz_index, 0);
    assert!(!app.handle_key('m'));
    app.reload(&data);
    assert_eq!(app.jobs.len(), 1);
    assert!(app.status_message.contains("Reloaded"));
    assert!(app.handle_key('q'));

    // Regression: malformed out-of-order `</details>` before `<details>` must never panic.
    app.jobs[0].study_guide =
        "### 15 minutes\n</details> prefix <details><summary>Show answer</summary>Safe</details>\n"
            .into();
    app.tab = ActiveTab::StudyGuide;
    app.guide_slice = 1;
    app.reveal_answer = true;
    terminal
        .draw(|f| app.render(f))
        .expect("malformed details must not panic");

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn tui_persists_theme_and_tone_and_handles_navigation_keys() {
    let data = temp_data_dir("prefs");
    let mut app = TuiApp::load(&data);
    assert!(!app.handle_key('t'));
    assert!(!app.handle_key('m'));
    assert!(!app.handle_key('b'));
    assert_eq!(app.study_buddy, homeworky::fun::StudyBuddy::Pip);
    app.save_prefs(&data);

    let reloaded = TuiApp::load(&data);
    assert_eq!(reloaded.theme, app.theme);
    assert_eq!(reloaded.tone, app.tone);
    assert_eq!(reloaded.study_buddy, homeworky::fun::StudyBuddy::Pip);

    let backend = TestBackend::new(140, 30);
    let mut terminal = Terminal::new(backend).expect("test backend");
    terminal.draw(|f| reloaded.render(f)).expect("draw buddy");
    let rendered = format!("{:?}", terminal.backend().buffer());
    assert!(
        rendered.contains("{o,o} Pip"),
        "expected Study Buddy badge in TUI footer"
    );

    for nav in ['1', '2', '3', '4', '5', '\t', 'j', 'k'] {
        assert!(!app.handle_key(nav));
    }
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn tui_loads_and_displays_custom_multilingual_and_unspecified_levels_without_grade10_fallback() {
    let data = temp_data_dir("free-text-level");
    let custom = Profile {
        id: "jp".into(),
        name: "Yuki".into(),
        level: EducationLevel::Custom(
            "lyc\u{00e9}e terminale / \u{9ad8}\u{6821}2\u{5e74}\u{751f}".into(),
        ),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&custom).expect("save custom");
    let intake = run_intake(
        &data,
        &custom,
        &IntakeRequest {
            job_id: "multilingual-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 200 word analysis.\n1. Explain cellular respiration.\n".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    assert!(intake.layout.profile_bind_path().is_file());
    fs::write(
        intake.layout.notes_dir().join("citation-support.json"),
        r#"{"schema_version":1,"total_claims":3,"syntactically_cited_claims":2,"supported_claims":2,"all_cited_claims_supported":true,"unsupported_claims":[],"unknown_citation_claims":[],"model_note_only_claims":[],"independent_evidence_cited":["S1"],"independent_web_evidence_cited":[]}"#,
    )
    .expect("write citation support");
    fs::write(
        intake.layout.notes_dir().join("coherence-report.json"),
        r#"{"schema_version":1,"sections_checked":3,"paragraphs_checked":5,"coherence_score_pct":96,"finding_count":0,"findings":[]}"#,
    )
    .expect("write coherence");
    fs::write(
        intake.layout.notes_dir().join("conflict-resolution.json"),
        r#"{"schema_version":1,"total_conflicts":1,"reconciled":1,"both_cited_unhedged":0,"cherry_picked":0,"neither_cited":0,"summary":"1/1 reconciled (0 unhedged, 0 cherry-picked, 0 uncited)","items":[]}"#,
    )
    .expect("write conflict resolution");
    fs::create_dir_all(intake.layout.output_dir()).expect("mkdir output");
    fs::write(
        intake.layout.output_dir().join("references.bib"),
        "@misc{s1, title={Source}}\n",
    )
    .expect("write bib");
    let _ = homeworky::adaptive::record_stage_digests(&intake.layout, &intake.requirements);

    let app = TuiApp::load(&data);
    let job = app
        .jobs
        .iter()
        .find(|j| j.job_id == "multilingual-job")
        .expect("tui job");
    assert_eq!(
        job.level.as_canonical(),
        "lyc\u{00e9}e terminale / \u{9ad8}\u{6821}2\u{5e74}\u{751f}"
    );
    assert!(job.effective_level_detail.contains("profile default"));
    assert!(
        job.route_context_summary
            .contains("display_name (local header only)")
    );
    assert!(
        job.citation_support_line
            .contains("2/2 cited claims grounded")
    );
    assert!(job.coherence_line.contains("96% across 3 section(s)"));
    assert!(job.conflict_resolution_line.contains("1/1 reconciled"));
    assert!(job.has_citation_exports);
    assert!(job.adaptive_status_line.contains("Digest-verified"));

    let backend = TestBackend::new(110, 34);
    let mut terminal = Terminal::new(backend).expect("test backend");
    terminal.draw(|f| app.render(f)).expect("draw");
    let text = format!("{:?}", terminal.backend().buffer());
    assert!(text.contains("Effective level:"));
    assert!(text.contains("Shared with route"));
    assert!(text.contains("Citation support:"));
    assert!(text.contains("Coherence:"));
    assert!(text.contains("Conflict resolution:"));
    assert!(text.contains("Citation exports:"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn tui_interactive_study_buddy_tutor_renders_and_handles_keys() {
    let data = temp_data_dir("tutor");
    let profile = Profile {
        id: "sam".into(),
        name: "Sam".into(),
        level: EducationLevel::Grade(6),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");
    run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "fractions-tui".into(),
            sources: vec![IntakeSource::PastedText {
                label: "fractions.txt".into(),
                content: "Math worksheet: Add unlike fractions 1/2 + 1/3.\n1. Solve 1/2 + 1/3.\n"
                    .into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");

    let mut app = TuiApp::load(&data);
    assert!(!app.handle_key('3'));
    assert!(!app.handle_key('u'));
    assert!(app.tutor_active);
    assert!(!app.handle_key('w'));
    assert!(!app.handle_key('i'));
    assert!(app.tutor_input_mode);
    for ch in "2/5".chars() {
        assert!(!app.handle_key(ch));
    }
    app.submit_tutor_input();
    assert!(!app.tutor_input_mode);
    assert!(app.tutor_log.iter().any(|l| l.contains("smaller than 1/2")));

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).expect("backend");
    terminal.draw(|f| app.render(f)).expect("draw tutor");
    let buf = format!("{:?}", terminal.backend().buffer());
    assert!(buf.contains("Study Tutor"));
    assert!(buf.contains("Visual Bar Model"));

    assert!(!app.handle_key('x'));
    assert!(!data.tutor_notes_dir().exists());

    let _ = fs::remove_dir_all(data.root());
}
