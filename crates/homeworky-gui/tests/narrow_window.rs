//! Regression tests for issue 77: a tiling desktop can make the window any width, and every
//! toolbar action and the whole draft must stay inside it.
//!
//! Set `HOMEWORKY_GUI_SHOTS=<dir>` to keep the captures and look at them.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky_gui::{GuiState, MainWindow, headless_software_window, wire_callbacks};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel};

const HEIGHT: u32 = 800;
/// Issue 77 names 640 and 800. 940 is the width it was seen at, 980 is where the sidebar returns.
const WIDTHS: [u32; 5] = [480, 640, 800, 940, 980];

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-gui-narrow-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

fn seed(data: &DataDir) {
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        ..Profile::default()
    };
    ProfileStore::new(data).save(&profile).expect("save");
    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: "green-roofs".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Urban Green Roofs Essay\nWrite a 400 word essay analyzing urban green roofs.\n1. Analyze stormwater runoff impacts.\n2. Address retrofit cost counterarguments.\n".into(),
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
        "## Stormwater Runoff Reduction\n\nUrban green roofs lower summer stormwater peak runoff across monitored municipal districts [S1]. By holding initial rainfall in engineered soil layers, dense neighborhoods experience fewer combined-sewer overflows.\n\n- Captures early storm surge before street drains saturate, which matters most in older neighborhoods\n\n| Roof | Cost | Runoff held |\n| --- | --- | --- |\n| Plain | Low | None |\n| Green | Higher at first | About half in the monitored summer |\n\n## Cost Counterargument\n\nCritics highlight higher upfront retrofit expenses on legacy buildings, yet multi-decade drainage and cooling savings offset installation costs [S1].\n",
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

fn open(data: &DataDir, width: u32) -> MainWindow {
    let window = headless_software_window();
    let win = MainWindow::new().expect("window");
    window.set_size(PhysicalSize::new(width, HEIGHT));
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.set_theme_mode(1);
    win.set_palette_mode(0);
    win.set_workspace_mode(0);
    win.set_job_tab(0);
    win.show().expect("show");
    win
}

fn render(width: u32, name: &str) -> Vec<Rgb8Pixel> {
    let window = headless_software_window();
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * HEIGHT) as usize];
    window.draw_if_needed(|r| {
        r.render(&mut pixels, width as usize);
    });
    if let Some(dir) = std::env::var_os("HOMEWORKY_GUI_SHOTS") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("shots dir");
        let file = fs::File::create(dir.join(format!("{name}-{width}.png"))).expect("png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, HEIGHT);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let raw: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        enc.write_header()
            .expect("header")
            .write_image_data(&raw)
            .expect("pixels");
    }
    pixels
}

#[allow(clippy::cast_precision_loss)]
fn click(win: &MainWindow, x: u32, y: u32) {
    let position = LogicalPosition::new(x as f32, y as f32);
    let button = PointerEventButton::Left;
    win.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    win.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
}

type Hits = Rc<RefCell<BTreeSet<String>>>;

/// Presses along every line of the header and toolbar, closer together than any button is wide,
/// and returns what fired. A control outside the window cannot be pressed, so it will be missing.
fn press_all(win: &MainWindow, width: u32, hits: &Hits, tab: i32) -> BTreeSet<String> {
    hits.borrow_mut().clear();
    // The middle of the title bar, the tabs, and the two toolbar lines below them.
    for y in [27, 76, 111, 147] {
        for x in (3..width).step_by(19) {
            win.set_job_tab(tab);
            win.set_workspace_mode(0);
            win.set_sidebar_open(false);
            click(win, x, y);
            if win.get_sidebar_open() {
                hits.borrow_mut().insert("menu".into());
            }
        }
    }
    win.set_sidebar_open(false);
    win.set_workspace_mode(0);
    win.set_job_tab(tab);
    hits.borrow().clone()
}

fn record(win: &MainWindow) -> Hits {
    let hits = Hits::default();
    macro_rules! note {
        ($($setter:ident => $name:expr),* $(,)?) => {$(
            let h = Rc::clone(&hits);
            win.$setter(move || { h.borrow_mut().insert($name.into()); });
        )*};
    }
    macro_rules! note_index {
        ($($setter:ident => $name:expr),* $(,)?) => {$(
            let h = Rc::clone(&hits);
            win.$setter(move |i| { h.borrow_mut().insert(format!("{}{i}", $name)); });
        )*};
    }
    note!(
        on_copy_deliverable => "copy",
        on_export_deliverable_docx => "export",
        on_open_output_folder => "folder",
        on_toggle_pin_selected_job => "pin",
        on_resume_selected_job => "resume",
        on_trigger_read_aloud => "read",
    );
    note_index!(
        on_set_job_tab => "tab",
        on_set_guide_slice => "slice",
        on_set_tone => "tone",
        on_set_theme => "theme",
        on_preview_palette => "palette",
    );
    hits
}

#[test]
fn every_toolbar_action_can_be_pressed_at_narrow_widths() {
    let root = temp_root("actions");
    let data = DataDir::new(&root);
    seed(&data);
    for width in WIDTHS {
        let win = open(&data, width);
        // An unfinished job shows the most buttons.
        win.set_active_job_complete(false);
        let hits = record(&win);
        let common = [
            "tab0", "tab1", "tab2", "tab3", "theme0", "theme1", "theme2", "palette1",
        ];
        let per_tab: [(i32, &[&str]); 4] = [
            (0, &["copy", "export", "folder", "pin", "resume"]),
            (1, &[]),
            (2, &["slice0", "slice1", "slice2", "read"]),
            (3, &["tone0", "tone1", "tone2", "tone3"]),
        ];
        for (tab, wanted) in per_tab {
            let found = press_all(&win, width, &hits, tab);
            for name in common.iter().chain(wanted) {
                assert!(
                    found.contains(*name),
                    "{name} cannot be pressed at {width} px on tab {tab}; found {found:?}"
                );
            }
            assert_eq!(found.contains("menu"), width < 980, "menu at {width} px");
        }
        win.hide().expect("hide");
    }
    fs::remove_dir_all(root).expect("clean up");
}

/// Finds the first and last columns of the white draft sheet on one row.
fn sheet_edges(pixels: &[Rgb8Pixel], width: u32, y: u32) -> Option<(u32, u32)> {
    let white = |x: &u32| pixels[(y * width + x) as usize] == Rgb8Pixel::new(255, 255, 255);
    Some(((0..width).find(white)?, (0..width).rev().find(white)?))
}

#[test]
fn the_whole_draft_width_is_visible_at_narrow_widths() {
    let root = temp_root("draft");
    let data = DataDir::new(&root);
    seed(&data);
    for width in WIDTHS {
        let win = open(&data, width);
        let pixels = render(width, "draft");
        let from = if width < 980 { 0 } else { 236 };
        let (left, right) = sheet_edges(&pixels, width, 400).expect("sheet");
        let before = left - from;
        let after = width - 1 - right;
        assert!(
            before >= 8 && after >= 8 && before.abs_diff(after) <= 2,
            "sheet spans {left}..{right} in a {width} px window"
        );
        // Text that runs past the sheet would leave ink in its right padding.
        let paper = pixels[(400 * width + right - 4) as usize];
        for y in 200..740 {
            for x in right - 10..right {
                assert_eq!(
                    pixels[(y * width + x) as usize],
                    paper,
                    "text runs off the sheet at {x},{y} in a {width} px window"
                );
            }
        }
        win.hide().expect("hide");
    }
    fs::remove_dir_all(root).expect("clean up");
}

#[test]
fn the_menu_opens_over_the_page_and_closes_after_a_choice() {
    let root = temp_root("menu");
    let data = DataDir::new(&root);
    seed(&data);
    let win = open(&data, 640);
    let closed = render(640, "menu-closed");
    win.set_sidebar_open(true);
    let opened = render(640, "menu-open");
    let changed = closed != opened;
    assert!(changed, "the menu is drawn");
    // "+ New Assignment" in the menu goes there and puts the menu away.
    click(&win, 100, 76);
    assert_eq!(win.get_workspace_mode(), 1);
    assert!(!win.get_sidebar_open());
    // A press beside the menu only closes it.
    win.set_workspace_mode(0);
    win.set_sidebar_open(true);
    let _ = render(640, "menu-again");
    click(&win, 600, 400);
    assert!(!win.get_sidebar_open());
    assert_eq!(win.get_workspace_mode(), 0);
    win.hide().expect("hide");
    fs::remove_dir_all(root).expect("clean up");
}

#[test]
fn other_pages_stay_inside_narrow_windows() {
    let root = temp_root("pages");
    let data = DataDir::new(&root);
    seed(&data);
    let mut cut_off = Vec::new();
    for width in WIDTHS {
        let win = open(&data, width);
        for (mode, tab, name) in [
            (0, 1, "handoff"),
            (0, 2, "guide"),
            (0, 3, "quiz"),
            (1, 0, "new"),
            (2, 0, "profile"),
            (3, 0, "routes"),
            (4, 0, "classes"),
        ] {
            win.set_workspace_mode(mode);
            win.set_job_tab(tab);
            let pixels = render(width, name);
            // Cards end before the window does, so the last columns stay one flat color.
            let column = |y: u32| pixels[(y * width + width - 2) as usize];
            if let Some(y) = (200..700).find(|y| column(*y) != column(199)) {
                cut_off.push(format!("{name} at {width} px, y {y}"));
            }
        }
        win.hide().expect("hide");
    }
    assert!(cut_off.is_empty(), "past the window edge: {cut_off:?}");
    fs::remove_dir_all(root).expect("clean up");
}
