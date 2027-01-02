//! A filled PDF worksheet is shown before it is saved, and one click takes an answer off it.
//!
//! Set `HOMEWORKY_GUI_SHOTS=<dir>` to keep the capture and look at it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky_docs::pdf::extract_pdf;
use homeworky_gui::workspace::{
    Export, build_intake_sources, start_export, write_worksheet_preview,
};
use homeworky_gui::{GuiState, MainWindow, wire_callbacks};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{ComponentHandle, Model, PhysicalSize, Rgb8Pixel};

type Event = Box<dyn FnOnce() + Send>;

const WIDTH: u32 = 900;
const HEIGHT: u32 = 700;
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

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl slint::platform::Platform for HeadlessPlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        Some(Box::new(Events))
    }
}

/// Lets the worker thread finish and the window take its result.
fn settle() {
    for _ in 0..600 {
        let events = std::mem::take(&mut *EVENTS.lock().expect("events"));
        if !events.is_empty() {
            for event in events {
                event();
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the work never finished");
}

/// A one-page PDF with two questions and a printed blank after each.
fn worksheet() -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 680 Td (1. Solve 2x + 3 = 11. __________) Tj ET\n\
        BT /F1 12 Tf 72 600 Td (2. Solve y - 4 = 5. __________) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut out = "%PDF-1.7\n".to_owned();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let start = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for offset in &offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        offsets.len() + 1
    );
    out.into_bytes()
}

/// A data folder with one finished worksheet job.
fn finished_job(root: &Path) -> DataDir {
    let data = DataDir::new(root.join("data"));
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(8),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let attached = root.join("math worksheet.pdf");
    fs::write(&attached, worksheet()).expect("write");
    let mut state = GuiState::load(data.clone());
    state.handle_dropped_paths(&[attached]);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "math".into(),
            sources: build_intake_sources(&state.staged_files, "", false),
            explicit_date: Some("2027-01-05".into()),
            level_override: None,
            today: CivilDate {
                year: 2027,
                month: 1,
                day: 5,
            },
        },
    )
    .expect("intake");
    let draft = intake.layout.draft_dir().join("full-draft.md");
    fs::write(draft, "1. x = 4\n2. y = 9\n").expect("draft");
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &ProfileBind::read_from_job(&intake.layout).expect("bind"),
        None,
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");
    data
}

fn pdfs_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
        .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

/// The pixels of the window, kept as a picture when asked for.
fn capture(window: &MinimalSoftwareWindow, name: &str) -> Vec<Rgb8Pixel> {
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (WIDTH * HEIGHT) as usize];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, WIDTH as usize);
    });
    if let Some(dir) = std::env::var_os("HOMEWORKY_GUI_SHOTS").map(PathBuf::from) {
        fs::create_dir_all(&dir).expect("shots");
        let file = fs::File::create(dir.join(format!("{name}.png"))).expect("png");
        let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgb);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
    pixels
}

#[test]
fn a_filled_worksheet_is_checked_before_it_is_saved() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).expect("platform");
    let root = std::env::temp_dir().join(format!("homeworky-review-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    let data = finished_job(&root);

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data)));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.show().expect("show");
    let job = state.lock().expect("lock").jobs[0].clone();
    let listed = || -> Vec<String> {
        let rows = win.get_sheet_placements();
        rows.iter()
            .map(|r| format!("{} [{}]: {}", r.label, r.question, r.detail))
            .collect()
    };

    // The list comes first, and cancel saves nothing.
    let before = capture(&window, "before");
    win.invoke_export_deliverable_docx();
    settle();
    assert!(win.get_show_sheet_review());
    assert_eq!(
        listed(),
        [
            "Question 1 [Solve 2x + 3 = 11.]: page 1, 'x = 4'",
            "Question 2 [Solve y - 4 = 5.]: page 1, 'y = 9'"
        ]
    );
    // This sheet has no lines for them.
    assert_eq!(
        win.get_sheet_review_note().as_str(),
        "Not on the sheet: Name, Date. Write them yourself."
    );
    assert!(capture(&window, "review") != before, "the check is visible");
    assert!(pdfs_in(&job.output_dir).is_empty(), "nothing is saved yet");
    win.invoke_sheet_cancel();
    assert!(!win.get_show_sheet_review());
    assert!(pdfs_in(&job.output_dir).is_empty(), "cancel saves nothing");

    // One click takes an answer off the sheet.
    win.invoke_export_deliverable_docx();
    settle();
    win.invoke_sheet_move_off(0);
    settle();
    assert_eq!(listed(), ["Question 2 [Solve y - 4 = 5.]: page 1, 'y = 9'"]);
    assert_eq!(
        win.get_sheet_review_note().as_str(),
        "Not on the sheet: Name, Date. Write them yourself.\nOn the answer page: Question 1."
    );
    win.invoke_sheet_move_off(7);
    settle();
    assert_eq!(listed().len(), 1, "a row that is gone changes nothing");
    win.invoke_sheet_save();
    settle();
    assert!(!win.get_show_sheet_review());
    let status = win.get_status_message();
    assert!(status.contains("math-with-answer-pages.pdf"), "{status}");
    assert_eq!(pdfs_in(&job.output_dir), ["math-with-answer-pages.pdf"]);

    // The framed pages are kept apart from the worksheet to hand in.
    let Ok(Export::Review(draft)) = start_export(&job) else {
        panic!("a worksheet to check");
    };
    let preview = write_worksheet_preview(&job, &draft).expect("preview");
    assert!(preview.starts_with(&job.work_dir));
    assert!(extract_pdf(&preview).expect("read").text.contains("x = 4"));
    assert_eq!(pdfs_in(&job.output_dir).len(), 1);
    let _ = fs::remove_dir_all(&root);
}
