//! Deterministic UI & asset tests for native pixel-art Study Buddies (Issue #49).
//!
//! Verifies:
//! - All four embedded transparent `288 x 32` PNG atlases (`Pip`, `Byte`, `Nibble`, `Kitsune`)
//!   decode all 9 pose frames cleanly at integer nearest-neighbor scale with visible pixels.
//! - Safe fallback on corrupt/wrong-size PNG bytes without panicking.
//! - Deterministic state-to-pose mapping (`Idle`, `Cooking` alternating `WorkingA`/`WorkingB`,
//!   `WaitingOnQuestion` -> `Thoughtful`, `Delivered` -> `SavedNod` one-shot auto-returning to
//!   `Idle`, `NeedsAttention` -> `Attention`), natural timed blink, and user-click `Wave`.
//! - Timer strictly stops (`should_run_timer() == false`, `advance_tick()` no-op) when `Off`
//!   or `reduced_motion == true`.
//! - Persisted `study_buddy` and `buddy_reduced_motion` survive restarts in `config.json`.
//! - Animation ticks are strictly presentation-only (zero job/tutor/deliverable mutations) and
//!   deliverable output is byte-identical whether Study Buddy is `Off` or `Pip`.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::{BuddyMood, FunTone, StudyBuddy};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::Config;
use homeworky_gui::buddies::{
    BuddyController, BuddyPose, DEFAULT_PIXEL_SCALE, FRAME_COUNT, FRAME_SIZE,
    decode_atlas_frame_rgba, embedded_atlas_bytes,
};
use homeworky_gui::workspace::{
    load_buddy_reduced_motion_from_config, load_study_buddy_from_config,
    save_buddy_reduced_motion_to_config, save_study_buddy_to_config,
};
use homeworky_gui::{GuiState, MainWindow, wire_callbacks};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-buddy-w83-{label}-{}-{}",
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
fn embedded_pixel_art_atlases_decode_all_eight_poses_and_fallback_safely() {
    assert!(embedded_atlas_bytes(StudyBuddy::Off).is_none());

    for buddy in [
        StudyBuddy::Pip,
        StudyBuddy::Byte,
        StudyBuddy::Nibble,
        StudyBuddy::Kitsune,
    ] {
        let bytes = embedded_atlas_bytes(buddy).expect("embedded PNG atlas");
        let mut frame0_rgba = Vec::new();
        let mut frame2_rgba = Vec::new();
        for idx in 0..FRAME_COUNT {
            let decoded = decode_atlas_frame_rgba(bytes, idx, DEFAULT_PIXEL_SCALE)
                .expect("valid atlas frame");
            assert_eq!(decoded.width, FRAME_SIZE * DEFAULT_PIXEL_SCALE);
            assert_eq!(decoded.height, FRAME_SIZE * DEFAULT_PIXEL_SCALE);
            assert_eq!(
                decoded.rgba.len(),
                (decoded.width * decoded.height * 4) as usize
            );
            let opaque_pixels = decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 200)
                .count();
            assert!(
                opaque_pixels > 500,
                "{buddy:?} frame {idx} should render a full-body silhouette"
            );
            if idx == 0 {
                frame0_rgba = decoded.rgba;
            } else if idx == 2 {
                frame2_rgba = decoded.rgba;
            }
        }
        assert_ne!(
            frame0_rgba, frame2_rgba,
            "{buddy:?} Idle and WorkingA poses must visually differ"
        );
    }

    // Corrupt or malformed asset bytes must return None cleanly (safe fallback, zero panic).
    assert!(decode_atlas_frame_rgba(b"not a png", 0, 3).is_none());
    assert!(decode_atlas_frame_rgba(b"", 0, 3).is_none());
    let pip = embedded_atlas_bytes(StudyBuddy::Pip).unwrap();
    assert!(decode_atlas_frame_rgba(pip, FRAME_COUNT, 3).is_none());
    assert!(decode_atlas_frame_rgba(pip, 0, 0).is_none());
}

#[test]
fn buddy_controller_maps_states_one_shots_blink_and_stops_when_off_or_reduced_motion() {
    // Default Off: timer must not run and advance_tick must be a no-op.
    let mut ctrl = BuddyController::default();
    assert_eq!(ctrl.buddy(), StudyBuddy::Off);
    assert!(!ctrl.should_run_timer());
    ctrl.advance_tick();
    assert_eq!(ctrl.tick(), 0);

    // Switch to Pip: timer runs, subtle planted-feet breathing occurs on ticks 6..10,
    // natural blink occurs at tick 15 then returns to Idle.
    ctrl.set_buddy(StudyBuddy::Pip);
    assert!(ctrl.should_run_timer());
    assert_eq!(ctrl.active_pose(), BuddyPose::Idle);
    let mut saw_breathe = false;
    for _ in 0..15 {
        ctrl.advance_tick();
        if ctrl.active_pose() == BuddyPose::IdleBreathe {
            saw_breathe = true;
        }
    }
    assert!(
        saw_breathe,
        "calm idle should include planted-feet breathing dip"
    );
    assert_eq!(ctrl.active_pose(), BuddyPose::Blink);
    ctrl.advance_tick();
    assert_eq!(ctrl.active_pose(), BuddyPose::Idle);

    // Cooking alternates WorkingA / WorkingB deterministically.
    ctrl.set_mood(BuddyMood::Cooking);
    let mut saw_a = false;
    let mut saw_b = false;
    for _ in 0..8 {
        match ctrl.active_pose() {
            BuddyPose::WorkingA => saw_a = true,
            BuddyPose::WorkingB => saw_b = true,
            other => panic!("unexpected cooking pose: {other:?}"),
        }
        ctrl.advance_tick();
    }
    assert!(saw_a && saw_b);

    // Delivered triggers brief SavedNod one-shot then automatically returns to Idle.
    ctrl.set_mood(BuddyMood::Delivered);
    assert_eq!(ctrl.active_pose(), BuddyPose::SavedNod);
    for _ in 0..5 {
        ctrl.advance_tick();
    }
    assert!(matches!(
        ctrl.active_pose(),
        BuddyPose::Idle | BuddyPose::IdleBreathe | BuddyPose::Blink
    ));

    // User click Wave one-shot returns cleanly to base WaitingOnQuestion (Thoughtful) pose.
    ctrl.set_mood(BuddyMood::WaitingOnQuestion);
    assert_eq!(ctrl.active_pose(), BuddyPose::Thoughtful);
    ctrl.trigger_wave();
    assert_eq!(ctrl.active_pose(), BuddyPose::Wave);
    for _ in 0..4 {
        ctrl.advance_tick();
    }
    assert_eq!(ctrl.active_pose(), BuddyPose::Thoughtful);

    // NeedsAttention maps cleanly to matter-of-fact Attention pose.
    ctrl.set_mood(BuddyMood::NeedsAttention);
    assert_eq!(ctrl.active_pose(), BuddyPose::Attention);
    assert_eq!(ctrl.status_badge(), "Needs review");

    // Reduced motion halts timer and freezes on static equally informative poses.
    ctrl.set_reduced_motion(true);
    assert!(!ctrl.should_run_timer());
    let before_tick = ctrl.tick();
    ctrl.advance_tick();
    assert_eq!(ctrl.tick(), before_tick);
    assert_eq!(ctrl.active_pose(), BuddyPose::Attention);
    ctrl.set_mood(BuddyMood::Cooking);
    assert_eq!(ctrl.active_pose(), BuddyPose::WorkingA);
    assert!(ctrl.accessible_label().contains("static reduced motion"));
}

#[test]
fn buddy_preferences_and_reduced_motion_persist_and_never_alter_deliverables() {
    let dir = tmp_dir("persist-invariance");
    let data = DataDir::new(dir.join("data"));

    // Fresh config defaults to Off and reduced_motion=false.
    assert_eq!(load_study_buddy_from_config(&data), StudyBuddy::Off);
    assert!(!load_buddy_reduced_motion_from_config(&data));

    save_study_buddy_to_config(&data, StudyBuddy::Kitsune).unwrap();
    save_buddy_reduced_motion_to_config(&data, true).unwrap();
    assert_eq!(load_study_buddy_from_config(&data), StudyBuddy::Kitsune);
    assert!(load_buddy_reduced_motion_from_config(&data));
    let cfg = Config::load_or_default(&data).unwrap();
    assert_eq!(cfg.study_buddy.as_deref(), Some("kitsune"));
    assert!(cfg.buddy_reduced_motion);

    // Verify full delivery is byte-identical with Study Buddy Off vs Pip (presentation-only).
    let profile = Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
        language: "English".into(),
        location: Some("Austin, TX, USA".into()),
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: Some("APA".into()),
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    };
    ProfileStore::new(&data).save(&profile).unwrap();

    let run_one = |job_id: &str, buddy: StudyBuddy| -> String {
        save_study_buddy_to_config(&data, buddy).unwrap();
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: job_id.into(),
                sources: vec![IntakeSource::PastedText {
                    label: "prompt.txt".into(),
                    content: "Explain why water expands when freezing.".into(),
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
        fs::create_dir_all(intake.layout.draft_dir()).unwrap();
        fs::write(
            intake.layout.draft_dir().join("full-draft.md"),
            "# Freezing Water\n\n## Explanation\n\nHydrogen bonds form an open crystal lattice.\n",
        )
        .unwrap();
        let bind = ProfileBind::read_from_job(&intake.layout).unwrap();
        let del = run_voice_and_deliver(
            &intake.layout,
            &intake.requirements,
            &bind,
            None,
            0,
            &VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Plain,
            },
        )
        .unwrap();
        fs::read_to_string(del.deliverable_path).unwrap()
    };

    let out_off = run_one("job-off", StudyBuddy::Off);
    let out_pip = run_one("job-pip", StudyBuddy::Pip);
    assert_eq!(out_off, out_pip);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn headless_slint_buddy_callbacks_isolate_ticks_and_render_narrow_window() {
    let backend = slint::platform::software_renderer::MinimalSoftwareWindow::new(
        slint::platform::software_renderer::RepaintBufferType::ReusedBuffer,
    );
    backend.set_size(slint::PhysicalSize::new(980, 660));
    let _ = slint::platform::set_platform(Box::new(TestPlatform {
        window: backend.clone(),
    }));

    let dir = tmp_dir("headless-callbacks");
    let data = DataDir::new(dir.join("data"));
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    let win = MainWindow::new().expect("create MainWindow");
    state.lock().unwrap().sync_to_window(&win);
    wire_callbacks(&win, &state);

    // Starts Off with timer stopped and previews loaded.
    assert_eq!(win.get_study_buddy_id(), 0);
    assert!(win.get_buddy_has_previews());

    // Select Pip via callback -> sprite loads, wave triggers, config persists.
    win.invoke_set_study_buddy(StudyBuddy::Pip.index());
    assert_eq!(win.get_study_buddy_id(), 1);
    assert!(win.get_study_buddy_has_sprite());
    assert!(win.get_study_buddy_a11y_label().contains("Pip"));

    // Tick animation -> advances presentation clock only, never creates jobs or tutor sessions.
    win.invoke_tick_study_buddy();
    win.invoke_tick_study_buddy();
    {
        let guard = state.lock().unwrap();
        assert!(guard.jobs.is_empty());
        assert!(guard.tutor_session.is_none());
        assert!(guard.buddy_controller.tick() >= 2);
    }

    // Enable Reduced Motion -> persisted and reflected in UI accessible label.
    win.invoke_set_buddy_reduced_motion(true);
    assert!(win.get_study_buddy_reduced_motion());
    assert!(
        win.get_study_buddy_a11y_label()
            .contains("static reduced motion")
    );
    assert!(load_buddy_reduced_motion_from_config(&data));

    // Render picker modal cleanly at narrow 980x660 window without panicking, and test
    // interactive pose preview strip callback (`Working` and `Wave`).
    win.set_show_buddy_picker_modal(true);
    win.invoke_preview_buddy_pose(1);
    assert_eq!(win.get_buddy_preview_pose_idx(), 1);
    win.invoke_preview_buddy_pose(5);
    assert_eq!(win.get_buddy_preview_pose_idx(), 5);
    let mut pixels = vec![slint::platform::software_renderer::Rgb565Pixel(0); 980 * 660];
    backend.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, 980);
    });

    // Dismiss hides immediately and persists Off.
    win.invoke_dismiss_study_buddy();
    assert_eq!(win.get_study_buddy_id(), 0);
    assert_eq!(load_study_buddy_from_config(&data), StudyBuddy::Off);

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
