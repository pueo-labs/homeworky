//! Appearance transition receipts, WCAG 2.1 AA (+ informational APCA) reading
//! contrast qualification, planted negative controls, optional Paper & Ink
//! palette preview/save/reset, and scaled DPI checks for `homeworky-gui` (Issue #57).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::Config;
use homeworky_gui::appearance::{
    AppearanceEvidenceKind, AppearanceTransitionReceipt, InvariantStatus, PaletteSnapshot,
    RoleContrastResult, SrgbColor, StateInvarianceFlags, TransitionStep, WCAG_AA_TEXT_MIN,
    audit_all_compiled_palettes, audit_palette_snapshot, wcag_contrast_ratio,
};
use homeworky_gui::{
    GuiState, MainWindow, StudioTheme, headless_software_window, render_palette_reading_sample,
    wire_callbacks,
};
use slint::{ComponentHandle, Model};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn init_headless_platform() {
    let _ = headless_software_window();
}

fn temp_root(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-appearance-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

fn seed_workspace(data: &DataDir) {
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        style_guide: Some("APA".into()),
        ..Profile::default()
    };
    ProfileStore::new(data)
        .save(&profile)
        .expect("save profile");

    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: "contrast-study".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Watershed Buffering Study\nWrite a 300 word APA summary.\n1. Explain riparian filtration.\n2. Note maintenance costs.\n".into(),
            }],
            explicit_date: Some("2026-12-28".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 28,
            },
        },
    )
    .expect("intake");

    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Riparian Filtration\n\nVegetated buffers trap **62 percent** of suspended sediment before runoff enters municipal streams [S1].\n\n## Maintenance Costs\n\nInitial planting requires municipal budgeting, while reduced dredging lowers multi-year expenses [S1].\n",
    )
    .expect("write draft");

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

    let cfg = Config {
        local_endpoint: Some("http://127.0.0.1:11434".into()),
        paid_cap_per_run_cents: Some(75),
        paid_cap_per_week_cents: Some(500),
        study_buddy: Some("pip".into()),
        ..Config::default()
    };
    cfg.save(data).expect("save config");
}

#[test]
fn all_four_compiled_palettes_pass_wcag_aa_across_workspace_roles_and_matrix() {
    init_headless_platform();
    let win = MainWindow::new().expect("window");
    let reports = audit_all_compiled_palettes(&win);
    assert_eq!(reports.len(), 4);

    for report in &reports {
        assert_eq!(report.role_checks.len(), 16);
        assert_eq!(report.matrix_checks.len(), 42);
        assert!(
            report.passed(),
            "Palette '{}' had failing contrast checks: {:?}",
            report.palette_name,
            report.failing_checks()
        );
        assert!(
            report.min_text_ratio() >= WCAG_AA_TEXT_MIN,
            "Palette '{}' min text ratio {:.2} < 4.5",
            report.palette_name,
            report.min_text_ratio()
        );
        // Verify JSON serialization produces clean structured output.
        let json = report.to_json().to_pretty_string();
        assert!(json.contains(&report.palette_name));
        assert!(json.contains("\"passed\": true"));
    }

    // Confirm Studio Light and Studio Dark retain exact baseline colors.
    let studio_light = PaletteSnapshot::capture_from_window(&win, 1, 0);
    assert_eq!(studio_light.bg_root, SrgbColor::rgb(0xF6, 0xF6, 0xF4));
    assert_eq!(studio_light.fg_primary, SrgbColor::rgb(0x18, 0x18, 0x1B));
    let studio_dark = PaletteSnapshot::capture_from_window(&win, 2, 0);
    assert_eq!(studio_dark.bg_root, SrgbColor::rgb(0x11, 0x11, 0x13));
    assert_eq!(studio_dark.fg_primary, SrgbColor::rgb(0xED, 0xED, 0xEF));

    // Confirm Paper & Ink selects distinct warm paper / late-night ink surfaces.
    let warm_paper = PaletteSnapshot::capture_from_window(&win, 1, 1);
    assert_eq!(warm_paper.bg_surface, SrgbColor::rgb(0xFC, 0xF9, 0xF2));
    let late_ink = PaletteSnapshot::capture_from_window(&win, 2, 1);
    assert_eq!(late_ink.bg_surface, SrgbColor::rgb(0x1B, 0x1F, 0x2A));
}

#[test]
fn planted_negative_controls_catch_historical_issue57_and_mutated_low_contrast_tokens() {
    // 1. Historical failing muted pairs documented in Issue #57 must fail WCAG 2.1 AA (4.5:1).
    let old_light_muted = RoleContrastResult::evaluate(
        "issue57_historical_light_muted",
        SrgbColor::rgb(0x87, 0x87, 0x90),
        SrgbColor::rgb(0xF6, 0xF6, 0xF4),
        WCAG_AA_TEXT_MIN,
    );
    assert!(!old_light_muted.passed());
    assert!(
        (old_light_muted.wcag_ratio - 3.29).abs() < 0.05,
        "expected ~3.29, got {:.2}",
        old_light_muted.wcag_ratio
    );

    let old_dark_muted = RoleContrastResult::evaluate(
        "issue57_historical_dark_muted",
        SrgbColor::rgb(0x6C, 0x6C, 0x76),
        SrgbColor::rgb(0x1A, 0x1A, 0x1E),
        WCAG_AA_TEXT_MIN,
    );
    assert!(!old_dark_muted.passed());
    assert!(
        (old_dark_muted.wcag_ratio - 3.34).abs() < 0.05,
        "expected ~3.34, got {:.2}",
        old_dark_muted.wcag_ratio
    );

    // 2. Mutating a single compiled token in Studio Light fails closed and names exact roles.
    init_headless_platform();
    let win = MainWindow::new().expect("window");
    let mut bad_light = PaletteSnapshot::capture_from_window(&win, 1, 0);
    bad_light.fg_muted = SrgbColor::rgb(0x87, 0x87, 0x90);
    let bad_report = audit_palette_snapshot("Planted Bad Light", bad_light);
    assert!(!bad_report.passed());
    assert!(
        bad_report
            .failing_checks()
            .iter()
            .any(|r| r.role_id == "small_metadata_on_selected_row")
    );
    assert!(
        bad_report
            .failing_checks()
            .iter()
            .any(|r| r.role_id == "disabled_button_label_on_subtle_button")
    );

    // 3. Mutating primary button accent_fill to a pale blue fails primary_button_label_on_accent_fill.
    let mut bad_btn = PaletteSnapshot::capture_from_window(&win, 2, 1);
    bad_btn.accent_fill = SrgbColor::rgb(0x98, 0xB2, 0xFF);
    assert!(wcag_contrast_ratio(bad_btn.accent_fg, bad_btn.accent_fill) < WCAG_AA_TEXT_MIN);
    let btn_report = audit_palette_snapshot("Planted Pale Primary Button", bad_btn);
    assert!(!btn_report.passed());
    assert!(
        btn_report
            .failing_checks()
            .iter()
            .any(|r| r.role_id == "primary_button_label_on_accent_fill")
    );
}

#[test]
fn live_system_transitions_preserve_draft_spend_caps_config_and_buddy_pixels() {
    init_headless_platform();
    let root = temp_root("live-invariance");
    let data = DataDir::new(&root);
    seed_workspace(&data);

    let deliverable_path = data
        .job("contrast-study")
        .expect("job")
        .output_dir()
        .join("deliverable.md");
    let baseline_deliverable = fs::read_to_string(&deliverable_path).expect("read deliverable");
    let baseline_config = fs::read_to_string(data.config_path()).expect("read config");

    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);

    let baseline_buddy_rgba = win
        .get_study_buddy_sprite()
        .to_rgba8()
        .expect("buddy sprite rgba8")
        .as_bytes()
        .to_vec();
    assert!(baseline_buddy_rgba.len() >= 4);

    let baseline_block_count = win.get_deliverable_blocks().row_count();
    assert!(baseline_block_count > 0);
    let baseline_run_cap = win.get_config_run_cap_usd().to_string();
    let baseline_week_cap = win.get_config_week_cap_usd().to_string();
    let baseline_local_url = win.get_config_local_url().to_string();
    assert_eq!(baseline_run_cap, "0.75");
    assert_eq!(baseline_week_cap, "5.00");

    let theme = win.global::<StudioTheme>();
    let mut steps = Vec::new();

    for (label, system_mode, expected_resolved, expected_fallback) in [
        ("system-unknown-fallback", -1, 1, true),
        ("system-live-light", 0, 0, false),
        ("system-live-dark", 1, 1, false),
        ("system-live-light-again", 0, 0, false),
        ("system-portal-lost-fallback", -1, 1, true),
    ] {
        theme.set_system_mode(system_mode);
        assert_eq!(win.get_resolved_theme(), expected_resolved);
        assert_eq!(theme.get_fallback(), expected_fallback);

        let draft_now = fs::read_to_string(&deliverable_path).expect("draft");
        let cfg_now = fs::read_to_string(data.config_path()).expect("cfg");
        let buddy_now = win
            .get_study_buddy_sprite()
            .to_rgba8()
            .expect("buddy sprite rgba8")
            .as_bytes()
            .to_vec();

        let invariants = StateInvarianceFlags {
            draft: InvariantStatus::from_preserved(
                draft_now == baseline_deliverable
                    && win.get_deliverable_blocks().row_count() == baseline_block_count,
            ),
            spend_caps: InvariantStatus::from_preserved(
                win.get_config_run_cap_usd().as_str() == baseline_run_cap
                    && win.get_config_week_cap_usd().as_str() == baseline_week_cap
                    && win.get_config_local_url().as_str() == baseline_local_url,
            ),
            buddy_pixels: InvariantStatus::from_preserved(buddy_now == baseline_buddy_rgba),
            config: InvariantStatus::from_preserved(cfg_now == baseline_config),
        };
        assert!(
            invariants.all_ok(),
            "Step '{label}' violated state invariance"
        );
        steps.push(TransitionStep {
            step_label: label.into(),
            preference: win.get_theme_mode(),
            system_mode,
            fallback_active: theme.get_fallback(),
            resolved_mode: win.get_resolved_theme(),
            palette_mode: win.get_palette_mode(),
            invariants,
        });
    }

    let receipt = AppearanceTransitionReceipt {
        evidence_kind: AppearanceEvidenceKind::SyntheticHeadlessSlint,
        os: std::env::consts::OS.into(),
        session_type: "headless-software".into(),
        scale_percent: 100,
        steps,
        contrast_audits: audit_all_compiled_palettes(&win),
    };
    assert!(receipt.passed());
    let json = receipt.to_json().to_pretty_string();
    assert!(json.contains("\"schema\": \"homeworky.appearance-receipt.v1\""));
    assert!(json.contains("\"evidence_kind\": \"synthetic_headless_slint\""));
    assert!(json.contains("\"passed\": true"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn optional_paper_and_ink_palette_supports_preview_cancel_save_restart_and_reset() {
    init_headless_platform();
    let root = temp_root("paper-ink");
    let data = DataDir::new(&root);
    seed_workspace(&data);

    let baseline_config = fs::read_to_string(data.config_path()).expect("read config");
    let win = MainWindow::new().expect("window");
    let state = Arc::new(Mutex::new(GuiState::load(data.clone())));
    state.lock().expect("lock").sync_to_window(&win);
    wire_callbacks(&win, &state);
    let theme = win.global::<StudioTheme>();

    // Default is Studio (0) and clean.
    assert_eq!(win.get_palette_mode(), 0);
    assert_eq!(win.get_saved_palette_mode(), 0);
    assert!(!win.get_palette_preview_dirty());

    // Preview Paper & Ink: changes compiled colors live WITHOUT writing config.json.
    win.invoke_set_theme(1); // Light -> Warm Paper when palette == 1
    let config_after_light = fs::read_to_string(data.config_path()).expect("cfg after light");
    win.invoke_preview_palette(1);
    assert_eq!(win.get_palette_mode(), 1);
    assert!(win.get_palette_preview_dirty());
    assert_eq!(
        SrgbColor::from(theme.get_bg_surface()),
        SrgbColor::rgb(0xFC, 0xF9, 0xF2)
    );
    assert_eq!(
        fs::read_to_string(data.config_path()).expect("cfg during preview"),
        config_after_light
    );

    // Cancel preview restores Studio cleanly without touching config.json.
    win.invoke_cancel_palette_preview();
    assert_eq!(win.get_palette_mode(), 0);
    assert!(!win.get_palette_preview_dirty());
    assert_eq!(
        SrgbColor::from(theme.get_bg_surface()),
        SrgbColor::rgb(0xFF, 0xFF, 0xFF)
    );
    assert_eq!(
        fs::read_to_string(data.config_path()).expect("cfg after cancel"),
        config_after_light
    );

    // Preview + Save persists `ui_palette = "paper-ink"` and survives full restart.
    win.invoke_preview_palette(1);
    win.invoke_save_palette();
    assert!(!win.get_palette_preview_dirty());
    assert_eq!(win.get_saved_palette_mode(), 1);
    let saved_cfg = Config::load_or_default(&data).expect("load saved cfg");
    assert_eq!(saved_cfg.ui_palette.as_deref(), Some("paper-ink"));

    // Restart into a fresh window and verify System live transitions swap Warm Paper <-> Late-Night Ink.
    win.invoke_set_theme(0); // Back to System
    let restarted = MainWindow::new().expect("restarted window");
    let mut reloaded_state = GuiState::load(data.clone());
    assert_eq!(reloaded_state.palette_mode, 1);
    reloaded_state.sync_to_window(&restarted);
    let restarted_theme = restarted.global::<StudioTheme>();
    restarted_theme.set_system_mode(0);
    assert_eq!(
        SrgbColor::from(restarted_theme.get_bg_surface()),
        SrgbColor::rgb(0xFC, 0xF9, 0xF2)
    );
    restarted_theme.set_system_mode(1);
    assert_eq!(
        SrgbColor::from(restarted_theme.get_bg_surface()),
        SrgbColor::rgb(0x1B, 0x1F, 0x2A)
    );

    // Reset returns Studio (0) and persists `"studio"`.
    win.invoke_reset_palette();
    assert_eq!(win.get_palette_mode(), 0);
    assert_eq!(win.get_saved_palette_mode(), 0);
    assert!(!win.get_palette_preview_dirty());
    let reset_cfg = Config::load_or_default(&data).expect("load reset cfg");
    assert_eq!(reset_cfg.ui_palette.as_deref(), Some("studio"));
    assert_ne!(
        baseline_config,
        fs::read_to_string(data.config_path()).expect("final cfg")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn warm_paper_and_late_night_ink_render_at_125_and_200_percent_scale() {
    let root = temp_root("scaled-paper-ink");
    let data = DataDir::new(&root);
    seed_workspace(&data);

    let decode_rgb = |path: &PathBuf| {
        let file = fs::File::open(path).expect("open png");
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().expect("png header");
        let mut pixels = vec![0u8; reader.output_buffer_size().expect("buf size")];
        let info = reader.next_frame(&mut pixels).expect("png frame");
        (info.width, info.height, pixels)
    };

    let warm_125 = root.join("warm-paper-125.png");
    let (w1, h1) =
        render_palette_reading_sample(&data, &warm_125, 125, 1, 1).expect("render warm 125");
    assert_eq!((w1, h1), (1600, 1000));
    let (pw1, ph1, warm_rgb) = decode_rgb(&warm_125);
    assert_eq!((pw1, ph1), (1600, 1000));
    assert!(
        warm_rgb.as_chunks::<3>().0.contains(&[0xFC, 0xF9, 0xF2]),
        "Warm Paper 125% render must draw #FCF9F2 reading surface pixels"
    );

    let ink_200 = root.join("late-night-ink-200.png");
    let (w2, h2) =
        render_palette_reading_sample(&data, &ink_200, 200, 2, 1).expect("render ink 200");
    assert_eq!((w2, h2), (2560, 1600));
    let (pw2, ph2, ink_rgb) = decode_rgb(&ink_200);
    assert_eq!((pw2, ph2), (2560, 1600));
    assert!(
        ink_rgb.as_chunks::<3>().0.contains(&[0x1B, 0x1F, 0x2A]),
        "Late-Night Ink 200% render must draw #1B1F2A reading surface pixels"
    );

    let _ = fs::remove_dir_all(&root);
}
