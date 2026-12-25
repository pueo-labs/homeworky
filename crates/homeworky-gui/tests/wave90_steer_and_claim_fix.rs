//! Wave 90 deterministic GUI callback tests for mid-flight steering (`steer-active-job`)
//! and one-click Claim Check Sheet repair prefill (`fix-claim-row`).

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use homeworky::harness::harness_steering_path;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky_gui::{GuiState, MainWindow, wire_callbacks};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-gui-w90-{label}-{}-{}",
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

#[test]
fn gui_mid_flight_steer_and_claim_fix_callbacks_work_deterministically() {
    let backend = slint::platform::software_renderer::MinimalSoftwareWindow::new(
        slint::platform::software_renderer::RepaintBufferType::ReusedBuffer,
    );
    backend.set_size(slint::PhysicalSize::new(1180, 760));
    let _ = slint::platform::set_platform(Box::new(TestPlatform { window: backend }));

    let dir = tmp_dir("steer-claim");
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "p1".into(),
        name: "Maya".into(),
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
    };
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w90-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Explain thermal expansion briefly.".into(),
            }],
            explicit_date: Some("December 25, 2026".into()),
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            level_override: None,
        },
    )
    .unwrap();

    let state = Arc::new(Mutex::new(GuiState::load(data)));
    let win = MainWindow::new().expect("create MainWindow");
    state.lock().unwrap().sync_to_window(&win);
    wire_callbacks(&win, &state);

    // Mid-flight steering queues into work/w90-job/steering.jsonl with secret scrubbing.
    win.set_steer_input("Keep the intro under 2 sentences; never leak sk-test999".into());
    win.invoke_steer_active_job(win.get_steer_input());
    assert!(win.get_steer_input().is_empty());
    let steer_raw = fs::read_to_string(harness_steering_path(&intake.layout)).unwrap();
    assert!(steer_raw.contains("Keep the intro under 2 sentences"));
    assert!(!steer_raw.contains("sk-test999"));
    assert!(steer_raw.contains("[REDACTED]"));

    // One-click Claim Check Sheet Fix pre-fills targeted retune input.
    win.invoke_fix_claim_row(
        "[unsupported] Aluminum density is 3.10 g/cm^3 [S2] -> figure 3.10 not found".into(),
    );
    let retune_val = win.get_retune_input().to_string();
    assert!(retune_val.contains("Verify and revise this claim"));
    assert!(retune_val.contains("3.10"));

    let _ = fs::remove_dir_all(&dir);
}

struct TestPlatform {
    window: std::rc::Rc<slint::platform::software_renderer::MinimalSoftwareWindow>,
}

impl slint::platform::Platform for TestPlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<std::rc::Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
}
