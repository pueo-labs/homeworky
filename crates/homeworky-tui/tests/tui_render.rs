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
    assert_eq!(app.jobs.len(), 1);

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
    app.save_prefs(&data);

    let reloaded = TuiApp::load(&data);
    assert_eq!(reloaded.theme, app.theme);
    assert_eq!(reloaded.tone, app.tone);

    for nav in ['1', '2', '3', '4', '5', '\t', 'j', 'k'] {
        assert!(!app.handle_key(nav));
    }
    let _ = fs::remove_dir_all(data.root());
}
