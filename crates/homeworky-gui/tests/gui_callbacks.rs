//! Headless Slint interaction tests driving live `MainWindow` callbacks end-to-end:
//! - Sidebar selection, search filtering, pin protection, and theme/tone persistence
//! - Three-role drag-and-drop staging (`Assignment` / `Reading` / `Prior Example`) + Stage 2 reading indexing
//! - Fill-mode `.docx` worksheet template fill-in via `export_deliverable_docx`
//! - Study Guide slicing, inline `<details>` disclosure toggling, Quiz Me grading & tones
//! - Personal Profile CRUD and two-step Level Advancement confirmation
//! - Routes spend-cap persistence and policy-gated opt-in / opt-out flows

use std::cell::Cell;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::Config;
use homeworky_gui::{GuiState, MainWindow, wire_callbacks};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{Model, PhysicalSize, SharedString};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

static SEQ: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static PLATFORM_INIT: Cell<bool> = const { Cell::new(false) };
}

type Event = Box<dyn FnOnce() + Send>;

/// What worker threads want done on the window's thread.
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

struct Events;

impl slint::platform::EventLoopProxy for Events {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Event) -> Result<(), slint::EventLoopError> {
        EVENTS.lock().expect("events").push(event);
        Ok(())
    }
}

struct HeadlessPlatform {
    window: Rc<MinimalSoftwareWindow>,
    /// Only one thread of a process can have an event loop.
    has_events: bool,
}

impl slint::platform::Platform for HeadlessPlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        self.has_events
            .then(|| Box::new(Events) as Box<dyn slint::platform::EventLoopProxy>)
    }
}

/// Starts an export and returns what the window says once it is done.
fn export_and_wait(win: &MainWindow) -> SharedString {
    win.invoke_export_deliverable_docx();
    assert_eq!(win.get_status_message().as_str(), "Exporting...");
    for _ in 0..600 {
        let events = std::mem::take(&mut *EVENTS.lock().expect("events"));
        if !events.is_empty() {
            for event in events {
                event();
            }
            return win.get_status_message();
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the export never finished");
}

fn init_headless_platform() {
    init_platform(false);
}

fn init_platform(has_events: bool) {
    PLATFORM_INIT.with(|ready| {
        if ready.get() {
            return;
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(PhysicalSize::new(1280, 800));
        let _ = slint::platform::set_platform(Box::new(HeadlessPlatform { window, has_events }));
        ready.set(true);
    });
}

fn temp_root(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-gui-cb-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

fn seed_profile_and_delivered_job(data: &DataDir, job_id: &str, title: &str) {
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        about_me: Some("Urban ecology focus.".into()),
        style_guide: Some("APA".into()),
        writing_preferences: Some("Active voice.".into()),
        ..Profile::default()
    };
    ProfileStore::new(data).save(&profile).expect("save");

    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: format!(
                    "Title: {title}\nWrite a 350 word essay analyzing urban green roofs.\n1. Explain stormwater retention.\n2. Address retrofit cost.\n"
                ),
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

    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Stormwater Retention\n\nGreen roofs absorb rainfall before storm drains peak [S1].\n",
    )
    .expect("draft");

    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        None,
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Chill,
        },
    )
    .expect("deliver");
}

#[test]
fn callbacks_drive_navigation_pin_filter_theme_guide_and_quiz() {
    init_platform(true);
    let root = temp_root("nav");
    let data = DataDir::new(&root);
    seed_profile_and_delivered_job(&data, "alpha-roofs", "Urban Green Roofs");
    seed_profile_and_delivered_job(&data, "beta-solar", "Community Solar Microgrids");

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    // Filter sidebar down to 1 job, select it, then clear filter.
    win.invoke_set_job_filter(SharedString::from("solar"));
    assert_eq!(win.get_jobs().row_count(), 1);
    win.invoke_select_job(0);
    assert_eq!(
        win.get_active_job_title().as_str(),
        "Community Solar Microgrids"
    );
    win.invoke_set_job_filter(SharedString::default());
    assert_eq!(win.get_jobs().row_count(), 2);

    // Pin and unpin active job.
    assert!(!win.get_active_job_pinned());
    win.invoke_toggle_pin_selected_job();
    assert!(win.get_active_job_pinned());
    win.invoke_toggle_pin_selected_job();
    assert!(!win.get_active_job_pinned());

    // Theme (0=System, 1=Light, 2=Dark) + tone persist to config.json and reload cleanly.
    win.invoke_set_theme(1);
    win.invoke_set_tone(2);
    let cfg = Config::load_or_default(&data).expect("load cfg");
    assert_eq!(cfg.ui_theme.as_deref(), Some("light"));
    assert_eq!(cfg.fun_tone.as_deref(), Some("hype"));
    let reloaded = GuiState::load(data.clone());
    assert_eq!(reloaded.theme_mode, 1);
    assert_eq!(reloaded.tone, FunTone::Hype);
    win.invoke_set_theme(0);
    let cfg_sys = Config::load_or_default(&data).expect("load system cfg");
    assert_eq!(cfg_sys.ui_theme.as_deref(), Some("system"));

    // Export deliverable .docx + Guide slice + Disclosure toggle.
    let exported = export_and_wait(&win);
    assert!(exported.contains("Exported"), "{exported}");
    // A failed export names no file type, because the button covers several.
    let output = {
        let guard = state.lock().expect("lock");
        guard.jobs[guard.selected_job].output_dir.clone()
    };
    let aside = root.join("output-aside");
    fs::rename(&output, &aside).expect("move output away");
    fs::write(&output, "not a folder").expect("block output");
    let failed = export_and_wait(&win);
    assert!(failed.starts_with("Export failed: "), "{failed}");
    fs::remove_file(&output).expect("unblock output");
    fs::rename(&aside, &output).expect("put output back");
    win.invoke_set_guide_slice(0);
    win.invoke_toggle_guide_disclosure(0);
    win.invoke_toggle_guide_disclosure(0);

    // Quiz Me check / reveal / next.
    win.invoke_check_quiz_answer(SharedString::from("stormwater retention"));
    assert!(win.get_quiz_revealed());
    win.invoke_reveal_quiz_answer();
    win.invoke_next_quiz_question();
    assert!(!win.get_quiz_revealed());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn callbacks_drive_three_role_staging_profile_studio_and_route_opt_in() {
    init_headless_platform();
    let root = temp_root("studio");
    let data = DataDir::new(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    // Create + save a profile, then test two-step Advance Level (cancel -> confirm).
    win.invoke_new_profile();
    win.set_prof_id(SharedString::from("sam"));
    win.set_prof_name(SharedString::from("Sam Chen"));
    win.set_prof_level(SharedString::from("grade-10"));
    win.set_prof_style_guide(SharedString::from("MLA"));
    win.set_prof_writing_prefs(SharedString::from("Short clear sentences."));
    win.set_prof_about_me(SharedString::from("Robotics club captain."));
    win.invoke_save_profile();
    assert_eq!(win.get_profiles().row_count(), 1);

    win.invoke_select_profile(0);
    win.invoke_request_advance_level();
    assert!(win.get_prof_advance_pending());
    win.invoke_cancel_advance_level();
    assert!(!win.get_prof_advance_pending());

    win.invoke_request_advance_level();
    win.invoke_confirm_advance_level();
    assert_eq!(win.get_prof_level().as_str(), "grade-11");

    // Stage Assignment + auto-detected Reading + Prior Example, cycle role, remove, and run intake!
    let prompt_file = root.join("robotics-prompt.md");
    let reading_file = root.join("chapter-2-sensors.md");
    let extra_file = root.join("scratch-note.txt");
    fs::write(
        &prompt_file,
        "Write a 300 word lab report on ultrasonic sensors.",
    )
    .expect("w");
    fs::write(
        &reading_file,
        "Ultrasonic rangefinders measure time-of-flight pulses at 40 kHz.",
    )
    .expect("w");
    fs::write(&extra_file, "Temporary note.").expect("w");

    win.invoke_add_file_path(SharedString::from(prompt_file.to_string_lossy().as_ref()));
    win.invoke_add_file_path(SharedString::from(reading_file.to_string_lossy().as_ref()));
    win.invoke_add_file_path(SharedString::from(extra_file.to_string_lossy().as_ref()));
    assert_eq!(win.get_staged_files().row_count(), 3);
    assert_eq!(
        win.get_staged_files()
            .row_data(1)
            .expect("row1")
            .role_label
            .as_str(),
        "Reading"
    );

    // Cycle role on extra_file (Assignment -> Reading -> Prior Example) and remove it.
    win.invoke_toggle_staged_file_role(2);
    assert_eq!(
        win.get_staged_files()
            .row_data(2)
            .expect("row2")
            .role_label
            .as_str(),
        "Reading"
    );
    win.invoke_remove_staged_file(2);
    assert_eq!(win.get_staged_files().row_count(), 2);

    // Run intake-only: indexes chapter-2-sensors.md into Stage 2 sources.jsonl!
    win.set_draft_profile_id(SharedString::from("sam"));
    win.invoke_start_drafting(false);
    assert!(win.get_status_message().contains("1 reading(s) indexed"));
    assert_eq!(win.get_qa_source_items().row_count(), 1);

    // Routes settings + policy-gated opt-in + cancel + confirm + disable.
    win.set_config_local_url(SharedString::from("http://127.0.0.1:11434"));
    win.set_config_run_cap_usd(SharedString::from("0.50"));
    win.set_config_week_cap_usd(SharedString::from("4.00"));
    win.invoke_save_route_settings();
    win.invoke_refresh_routes();

    win.invoke_toggle_route(SharedString::from("openrouter"));
    assert_eq!(win.get_pending_policy_route().as_str(), "openrouter");
    win.invoke_cancel_enable_route();
    assert_eq!(win.get_pending_policy_route().as_str(), "");

    win.invoke_toggle_route(SharedString::from("openrouter"));
    win.invoke_confirm_enable_route();
    assert!(
        win.get_status_message()
            .contains("Enabled route 'openrouter'")
    );
    win.invoke_toggle_route(SharedString::from("openrouter"));
    assert!(
        win.get_status_message()
            .contains("Disabled route 'openrouter'")
    );

    // Clear staged files callback + OCR toggle callback.
    win.invoke_clear_staged_files();
    win.invoke_toggle_local_ocr();

    let _ = fs::remove_dir_all(&root);
}

#[test]
#[allow(clippy::too_many_lines)]
fn fill_mode_docx_export_fills_original_worksheet_template() {
    init_headless_platform();
    let root = temp_root("fill-docx");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    // Build a real fillable .docx worksheet template with w:sdt controls.
    let template = root.join("math-worksheet.docx");
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Fill in each blank below.</w:t></w:r></w:p>
    <w:p><w:r><w:t>1. Solve 2x + 3 = 11: _______</w:t></w:r></w:p>
    <w:sdt>
      <w:sdtPr><w:tag w:val="student_name"/></w:sdtPr>
      <w:sdtContent><w:p><w:r><w:t>[name]</w:t></w:r></w:p></w:sdtContent>
    </w:sdt>
    <w:sdt>
      <w:sdtPr><w:tag w:val="q1"/></w:sdtPr>
      <w:sdtContent><w:p><w:r><w:t>[blank]</w:t></w:r></w:p></w:sdtContent>
    </w:sdt>
  </w:body>
</w:document>"#;
    {
        let f = File::create(&template).expect("create");
        let mut z = ZipWriter::new(f);
        z.start_file(
            "word/document.xml",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .expect("start");
        z.write_all(doc_xml.as_bytes()).expect("write");
        z.finish().expect("finish");
    }

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "math-ws".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "ws.txt".into(),
                    content: "Complete the worksheet and fill in each blank.\n1. Solve 2x + 3 = 11: _______\n".into(),
                },
                IntakeSource::UnreadFile {
                    kind: homeworky::intake::UnreadSourceKind::from_path(&template),
                    path: template,
                },
            ],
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

    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "1. x = 4\n",
    )
    .expect("draft");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        None,
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");

    let state = GuiState::load(data);
    let job = state
        .jobs
        .iter()
        .find(|j| j.job_id == "math-ws")
        .expect("job");
    let exported = homeworky_gui::workspace::export_job_docx(job).expect("fill export");
    assert!(
        exported
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("-filled.docx")),
        "expected filled worksheet output, got {}",
        exported.display()
    );
    let readback = homeworky_docs::docx::extract_docx(&exported).expect("read filled");
    assert!(readback.text.contains("Alex Rivera"));
    assert!(readback.text.contains("x = 4"));

    // A question without an answer: the export is the whole draft, not a form with a silent gap.
    let answers = job.output_dir.join("answers.json");
    let complete = fs::read_to_string(&answers).expect("answers");
    assert!(complete.contains("x = 4"));
    fs::write(&answers, complete.replace("1. x = 4", "")).expect("write answers");
    let exported = homeworky_gui::workspace::export_job_docx(job).expect("draft export");
    assert_eq!(
        exported.file_name().and_then(|n| n.to_str()),
        Some("math-ws.docx")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn free_text_unicode_level_preserves_unsaved_draft_on_error_and_supports_job_override() {
    init_headless_platform();
    let root = temp_root("free-text-level-gui");
    let data = DataDir::new(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    // New profile starts with blank/unspecified Level and optional language/locale/culture.
    win.invoke_new_profile();
    assert_eq!(win.get_prof_level().as_str(), "");
    assert_eq!(win.get_prof_language().as_str(), "");
    assert_eq!(win.get_prof_locale().as_str(), "");

    // Type Unicode/IME text + valid fields, then trigger a control-character error:
    // the error MUST be explained without discarding the user's unsaved form edits!
    win.set_prof_id(SharedString::from("kenji"));
    win.set_prof_name(SharedString::from("Kenji Sato"));
    win.set_prof_about_me(SharedString::from("Interested in marine biology."));
    win.set_prof_level(SharedString::from("5th grader\ninject"));
    win.invoke_save_profile();
    assert!(
        win.get_prof_validation_error()
            .contains("control characters"),
        "expected inline control-char error, got '{}'",
        win.get_prof_validation_error()
    );
    assert_eq!(win.get_prof_name().as_str(), "Kenji Sato");
    assert_eq!(
        win.get_prof_about_me().as_str(),
        "Interested in marine biology."
    );

    // Over-length level also rejects without discarding the draft.
    let too_long = "x".repeat(homeworky::profile::MAX_LEVEL_CHARS + 5);
    win.set_prof_level(SharedString::from(&too_long));
    win.invoke_save_profile();
    assert!(win.get_prof_validation_error().contains("too long"));
    assert_eq!(win.get_prof_name().as_str(), "Kenji Sato");

    // Save real Unicode/IME free-text level while keeping language/locale/culture optional.
    let custom_level = "advanced in biology, new to statistics (\u{9ad8}\u{6821}2\u{5e74}\u{751f})";
    win.set_prof_level(SharedString::from(custom_level));
    win.invoke_save_profile();
    assert_eq!(win.get_prof_validation_error().as_str(), "");
    let saved = ProfileStore::new(&data).load("kenji").expect("load saved");
    assert_eq!(saved.level.as_canonical(), custom_level);
    assert_eq!(saved.language, "");

    // Per-job level override in New Assignment updates disclosure preview and never mutates saved profile.
    win.set_draft_profile_id(SharedString::from("kenji"));
    win.set_draft_level_override(SharedString::from("first-year apprentice"));
    win.invoke_update_draft_level_override(SharedString::from("first-year apprentice"));
    assert!(
        win.get_draft_route_context_preview()
            .contains("first-year apprentice (per-job override)")
    );
    assert!(
        win.get_draft_route_context_preview()
            .contains("display_name (local header only)")
    );
    win.set_draft_job_id(SharedString::from("bio-override"));
    win.set_draft_prompt(SharedString::from(
        "Write a 200 word report.\n1. Summarize tidal ecosystems.\n",
    ));
    win.invoke_start_drafting(false);

    assert!(
        win.get_active_job_level_line()
            .contains("first-year apprentice")
    );
    assert!(win.get_active_job_level_line().contains("per-job override"));
    assert_eq!(
        ProfileStore::new(&data)
            .load("kenji")
            .expect("reload")
            .level
            .as_canonical(),
        custom_level
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_class_context_chip_attaches_course_library_on_intake() {
    init_headless_platform();
    let root = temp_root("course-chip");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Custom("10th grade honors".into()),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    let store = homeworky::courses::CourseStore::new(&data);
    let mut course = homeworky::courses::CourseContext::new("chem-201", "Chemistry 201");
    course.instructor = Some("Dr. Patel".into());
    course.term = Some("Fall 2026".into());
    course.default_style_guide = Some("APA".into());
    course.syllabus_notes = Some("Follow current rubric sig figs.".into());
    store.save(&course).expect("save course");
    let guide = root.join("guide.md");
    fs::write(
        &guide,
        "# Lab Guide\nAluminum reference density is 2.7 g/cm^3.\n",
    )
    .expect("write guide");
    store
        .add_material_file(
            "chem-201",
            &guide,
            Some("Chemistry Lab Guide"),
            homeworky::courses::CourseMaterialRole::Textbook,
        )
        .expect("add material");

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);
    assert_eq!(win.get_available_courses().row_count(), 1);
    win.set_draft_course_id(SharedString::from("chem-201"));
    assert_eq!(win.get_draft_course_id().as_str(), "chem-201");
    win.set_draft_profile_id(SharedString::from("alex"));
    win.set_draft_job_id(SharedString::from("density-gui-course"));
    win.set_draft_prompt(SharedString::from(
        "Title: Density Lab\nWrite a 200 word lab report.\n1. Compute aluminum density.\n",
    ));
    win.invoke_start_drafting(false);

    assert!(
        win.get_active_job_course_line().contains("Chemistry 201"),
        "expected Chemistry 201 badge, got '{}'",
        win.get_active_job_course_line()
    );
    let layout = data.job("density-gui-course").expect("job layout");
    let sources = homeworky::sources::read_source_records(&layout.sources_path()).expect("sources");
    assert_eq!(sources.len(), 1);
    assert!(sources[0].title.contains("Chemistry Lab Guide"));

    // Wave 27: Remember active job in its attached class + Class Studio create & add document.
    win.invoke_remember_active_job_in_course();
    assert!(
        win.get_status_message().contains("Remembered"),
        "expected remember status, got '{}'",
        win.get_status_message()
    );
    assert_eq!(win.get_course_history().row_count(), 1);

    win.invoke_new_course();
    win.set_course_edit_id(SharedString::from("bio-101"));
    win.set_course_edit_title(SharedString::from("Biology 101"));
    win.set_course_edit_instructor(SharedString::from("Prof. Lin"));
    win.set_course_edit_term(SharedString::from("Spring 2027"));
    win.set_course_edit_style(SharedString::from("CSE"));
    win.set_course_edit_notes(SharedString::from("Cite lab manual figures."));
    win.invoke_save_course();
    assert!(win.get_status_message().contains("Saved class 'bio-101'"));
    assert_eq!(win.get_available_courses().row_count(), 2);

    let notes_path = root.join("cell-notes.md");
    fs::write(
        &notes_path,
        "# Cell Organelles\nMitochondria generate ATP.\n",
    )
    .expect("notes");
    win.set_course_doc_role_idx(2); // LectureNotes
    win.invoke_add_course_doc_path(SharedString::from(notes_path.to_string_lossy().as_ref()));
    assert!(win.get_status_message().contains("Added"));
    assert_eq!(win.get_course_materials().row_count(), 1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_study_buddy_persists_pokes_and_dismisses() {
    init_headless_platform();
    let root = temp_root("study-buddy");
    let data = DataDir::new(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    assert_eq!(win.get_study_buddy_id(), 0);
    win.invoke_set_study_buddy(1); // Pip
    assert_eq!(win.get_study_buddy_id(), 1);
    assert_eq!(win.get_study_buddy_name().as_str(), "Pip");
    assert_ne!(win.get_study_buddy_quip().as_str(), "");
    win.invoke_poke_study_buddy();
    assert_eq!(
        homeworky_gui::workspace::load_study_buddy_from_config(&data),
        homeworky::fun::StudyBuddy::Pip
    );
    win.invoke_set_study_buddy(4); // Kitsune
    assert_eq!(win.get_study_buddy_name().as_str(), "Kitsune");
    win.invoke_dismiss_study_buddy();
    assert_eq!(win.get_study_buddy_id(), 0);
    assert_eq!(
        homeworky_gui::workspace::load_study_buddy_from_config(&data),
        homeworky::fun::StudyBuddy::Off
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_human_location_conversational_profile_and_academic_year_growth() {
    init_headless_platform();
    let root = temp_root("w30-profile-growth");
    let data = DataDir::new(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    // Save a profile using plain human location ("Houston, TX, USA") and plain language ("English").
    win.invoke_new_profile();
    win.set_prof_id(SharedString::from("elena"));
    win.set_prof_name(SharedString::from("Elena Torres"));
    win.set_prof_level(SharedString::from("11th grade AP"));
    win.set_prof_language(SharedString::from("English"));
    win.set_prof_location(SharedString::from("Houston, TX, USA"));
    win.invoke_save_profile();

    let saved = ProfileStore::new(&data).load("elena").expect("load elena");
    assert_eq!(saved.location.as_deref(), Some("Houston, TX, USA"));
    assert_eq!(saved.language, "en");
    assert_eq!(saved.locale, "en-US");
    assert_eq!(saved.culture, "US");

    // Add conversational self-profile notes directly from the Profile chat input.
    win.invoke_select_profile(0);
    win.invoke_add_profile_note(SharedString::from(
        "I play violin and love space-flight analogies.",
    ));
    assert_eq!(win.get_prof_personal_notes().row_count(), 1);
    let after_note = ProfileStore::new(&data).load("elena").expect("reload note");
    assert_eq!(
        after_note.personal_notes,
        vec!["I play violin and love space-flight analogies."]
    );

    // Save an academic-year course in Class Context Studio and verify persistence.
    win.invoke_new_course();
    win.set_course_edit_id(SharedString::from("ap-bio-2026"));
    win.set_course_edit_title(SharedString::from("AP Biology"));
    win.set_course_edit_year(SharedString::from("2026-2027"));
    win.set_course_edit_term(SharedString::from("Fall 2026"));
    win.invoke_save_course();
    let course = homeworky::courses::CourseStore::new(&data)
        .load("ap-bio-2026")
        .expect("load course");
    assert_eq!(course.academic_year.as_deref(), Some("2026-2027"));

    // Record a remembered multi-year pattern and verify Clear Growth History resets it cleanly.
    ProfileStore::new(&data)
        .record_learning_pattern("elena", "2026-2027 AP Biology: Enzyme Kinetics")
        .expect("record pattern");
    {
        let mut guard = state.lock().expect("lock");
        guard.reload_workspace(None);
        guard.sync_to_window(&win);
    }
    win.invoke_select_profile(0);
    assert_eq!(win.get_prof_learning_patterns().row_count(), 1);
    win.invoke_clear_profile_patterns();
    assert_eq!(win.get_prof_learning_patterns().row_count(), 0);
    assert_eq!(
        ProfileStore::new(&data)
            .load("elena")
            .expect("reload cleared")
            .learning_patterns
            .len(),
        0
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn callbacks_drive_study_buddy_tutor_drawer_and_learner_controlled_notes() {
    init_headless_platform();
    let root = temp_root("w34-tutor");
    let data = DataDir::new(&root);
    seed_profile_and_delivered_job(
        &data,
        "fraction-roofs",
        "Fractions for Rain Barrel Math (1/2 + 1/3)",
    );

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    let out_before = fs::read_to_string(
        data.job("fraction-roofs")
            .expect("j")
            .output_dir()
            .join("deliverable.md"),
    )
    .unwrap_or_default();

    // Open tutor in Plain mode by default inside Study Guide tab.
    win.invoke_open_tutor();
    assert!(win.get_tutor_open());
    assert_eq!(win.get_tutor_presentation().as_str(), "Plain tutor");
    assert!(win.get_tutor_transcript().row_count() >= 1);

    // Hint, fraction slip diagnosis (2/5), approach switch, and preview without writing disk.
    win.invoke_tutor_action(SharedString::from("hint"));
    win.invoke_tutor_submit_input(SharedString::from("2/5"));
    win.invoke_tutor_action(SharedString::from("switch"));
    assert_eq!(win.get_tutor_approach().as_str(), "Visual Bar Model");

    let note_path = homeworky::tutor::TutorNoteStore::new(&data)
        .note_path("alex", homeworky::tutor::DEFAULT_TUTOR_COURSE_ID)
        .expect("path");
    assert!(!note_path.exists());

    // Preview + Decline leaves zero file on disk; Preview + Approve writes private note cleanly.
    win.invoke_tutor_preview_save();
    assert!(!win.get_tutor_save_preview().is_empty());
    win.invoke_tutor_decline_save();
    assert!(!note_path.exists());

    win.invoke_tutor_preview_save();
    win.invoke_tutor_approve_save();
    assert!(note_path.is_file());

    // Deliverable in output/ is untouched; delete & stop work cleanly without guilt.
    let out_after = fs::read_to_string(
        data.job("fraction-roofs")
            .expect("j2")
            .output_dir()
            .join("deliverable.md"),
    )
    .unwrap_or_default();
    assert_eq!(out_before, out_after);

    win.invoke_tutor_delete_note();
    assert!(!note_path.exists());
    win.invoke_tutor_action(SharedString::from("stop"));
    assert!(win.get_tutor_stopped());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn callbacks_drive_local_vision_model_input_and_graceful_fallback() {
    init_headless_platform();
    let root = temp_root("w38-vision");
    let data = DataDir::new(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    win.invoke_update_draft_vision_model(SharedString::from("  qwen2.5vl:7b  "));
    assert_eq!(win.get_draft_vision_model().as_str(), "qwen2.5vl:7b");

    let fake_img = root.join("board-scan.png");
    fs::write(&fake_img, b"not-a-valid-png").expect("write");
    win.invoke_add_file_path(SharedString::from(fake_img.to_string_lossy().as_ref()));
    let guard = state.lock().expect("lock");
    let (sources, warning) = homeworky_gui::workspace::build_intake_sources_with_vision(
        &data,
        &guard.staged_files,
        "",
        false,
        Some("qwen2.5vl:7b"),
    );
    assert_eq!(sources.len(), 1);
    assert!(warning.is_some_and(|w| w.contains("raw image kept in brief/")));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn system_follows_live_appearance_without_rewriting_explicit_choices() {
    use homeworky_gui::StudioTheme;
    use slint::ComponentHandle;
    init_headless_platform();
    let root = temp_root("system-theme");
    let data = DataDir::new(&root);
    let win = MainWindow::new().unwrap();
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().unwrap().sync_to_window(&win);
    wire_callbacks(&win, &state);
    let theme = win.global::<StudioTheme>();
    assert_eq!(win.get_theme_mode(), 0);
    assert_eq!(theme.get_system_mode(), -1);
    assert_eq!(win.get_resolved_theme(), 1);
    for (system, expected) in [(-1, 1), (0, 0), (1, 1), (0, 0)] {
        theme.set_system_mode(system);
        assert_eq!(theme.get_fallback(), system < 0);
        assert_eq!(win.get_resolved_theme(), expected);
    }
    assert!(Config::load_or_default(&data).unwrap().ui_theme.is_none());
    for choice in [1, 2] {
        win.invoke_set_theme(choice);
        for system in [0, 1, -1] {
            theme.set_system_mode(system);
            assert!(!theme.get_fallback());
            assert_eq!(win.get_theme_mode(), choice);
            assert_eq!(win.get_resolved_theme(), choice - 1);
        }
        let restored = MainWindow::new().unwrap();
        GuiState::load(data.clone()).sync_to_window(&restored);
        restored.global::<StudioTheme>().set_system_mode(2 - choice);
        assert_eq!(restored.get_resolved_theme(), choice - 1);
    }
    theme.set_system_mode(0);
    win.invoke_set_theme(0);
    assert_eq!(win.get_resolved_theme(), 0);
    theme.set_system_mode(1);
    state.lock().unwrap().sync_to_window(&win);
    assert_eq!(win.get_resolved_theme(), 1);
    assert_eq!(GuiState::load(data).theme_mode, 0);
    fs::remove_dir_all(root).unwrap();
}

fn luminance(color: slint::Color) -> f64 {
    let linear = |channel: u8| {
        let x = f64::from(channel) / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    assert_eq!(color.alpha(), 255);
    0.2126 * linear(color.red()) + 0.7152 * linear(color.green()) + 0.0722 * linear(color.blue())
}

fn check_contrast(fg: slint::Color, bg: slint::Color, minimum: f64) {
    let (a, b) = (luminance(fg), luminance(bg));
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
    assert!(ratio >= minimum, "{fg:?} on {bg:?} only gives {ratio}");
}

#[test]
fn reading_metadata_notices_and_controls_use_legible_compiled_colors() {
    use homeworky_gui::StudioTheme;
    use slint::ComponentHandle;
    init_headless_platform();
    let win = MainWindow::new().unwrap();
    let t = win.global::<StudioTheme>();
    for choice in [1, 2] {
        win.set_theme_mode(choice);
        // Includes selected rows, hovered controls, reading and citation surfaces.
        for bg in [
            t.get_bg_root(),
            t.get_bg_sidebar(),
            t.get_bg_surface(),
            t.get_bg_subtle(),
            t.get_bg_hover(),
            t.get_bg_selected(),
            t.get_accent_soft(),
        ] {
            for ink in [
                t.get_fg_primary(),
                t.get_fg_secondary(),
                t.get_fg_muted(),
                t.get_accent(),
                t.get_status_ok(),
                t.get_status_warn(),
            ] {
                check_contrast(ink, bg, 4.5);
            }
        }
        check_contrast(t.get_accent_fg(), t.get_accent_fill(), 4.5);
        check_contrast(t.get_fg_muted(), t.get_bg_subtle(), 4.5);
        check_contrast(t.get_accent(), t.get_bg_root(), 3.0);
    }
}
