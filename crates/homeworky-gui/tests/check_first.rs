//! The Checks panel shows the same "Check these first" list as `handoff.md`.

use std::fs;
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::trust::TrustReport;
use homeworky_gui::{GuiState, MainWindow, headless_software_window};
use slint::ComponentHandle;

const WIDTH: u32 = 1180;
const HEIGHT: u32 = 800;

/// Keeps a picture of the window when `HOMEWORKY_GUI_SHOTS=<dir>` is set.
fn capture() {
    let Some(dir) = std::env::var_os("HOMEWORKY_GUI_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    let window = headless_software_window();
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = vec![slint::Rgb8Pixel::new(0, 0, 0); (WIDTH * HEIGHT) as usize];
    window.draw_if_needed(|r| {
        r.render(&mut pixels, WIDTH as usize);
    });
    fs::create_dir_all(&dir).expect("shots dir");
    let file = fs::File::create(dir.join("check-first.png")).expect("png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), WIDTH, HEIGHT);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let raw: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut png = enc.write_header().expect("header");
    png.write_image_data(&raw).expect("pixels");
}

#[test]
fn the_checks_panel_lists_an_invented_source() {
    let window = headless_software_window();
    let root = std::env::temp_dir().join(format!("homeworky-gui-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "p1".into(),
        name: "Maya".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("profile");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "essay".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write 100 words on why cities plant trees.".into(),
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
        "Trees cool streets.\n\n## References\n\nOakes, B. (2019). *City Trees*. Green Press.\n",
    )
    .expect("draft");

    // A job that was not delivered yet has no list.
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    let win = MainWindow::new().expect("window");
    window.set_size(slint::PhysicalSize::new(WIDTH, HEIGHT));
    state.lock().unwrap().sync_to_window(&win);
    assert!(win.get_qa_check_first_line().is_empty());
    win.show().expect("show");

    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver");
    GuiState::load(data).sync_to_window(&win);
    let shown = win.get_qa_check_first_line().to_string();
    assert!(shown.contains("Oakes, B. (2019)"), "{shown}");
    win.set_theme_mode(1);
    win.set_workspace_mode(0);
    win.set_job_tab(1);
    capture();
    let report = TrustReport::read(&intake.layout).expect("report");
    assert_eq!(shown, report.lines().join("\n\n"));
    let handoff = fs::read_to_string(intake.layout.handoff_path()).expect("handoff");
    assert!(handoff.contains("Oakes, B. (2019)"));
    let _ = fs::remove_dir_all(&root);
}
