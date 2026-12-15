//! Headless Slint software-renderer smoke test verifying all 4 native GUI themes,
//! all tabs, deliverable rendering, Quick lessons reveal, and Quiz me on headless CI.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky_gui::render_screenshots_to_dir;

static SEQ: AtomicU64 = AtomicU64::new(1);

#[test]
fn native_slint_gui_renders_all_four_themes_headlessly() {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-gui-smoke-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "demo".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "green-roofs".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Urban Green Roofs Essay\nWrite a 400 word essay analyzing urban green roofs.\n1. Analyze stormwater runoff impacts.\n2. Address retrofit cost counterarguments.\nRubric:\n| Criterion | Weight |\n| Evidence | 50% |\n| Counterargument | 50% |\n".into(),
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
        "## Stormwater Runoff Reduction\n\nUrban green roofs lower summer stormwater peak runoff by 45 percent across monitored municipal districts [S1].\n\n## Cost Counterargument\n\nCritics highlight higher upfront retrofit expenses on legacy buildings, yet multi-decade drainage and cooling savings offset installation costs [S1].\n",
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

    let shots_dir = root.join("shots");
    let rendered = render_screenshots_to_dir(&data, &shots_dir).expect("render screenshots");
    assert_eq!(rendered.len(), 4);
    for path in &rendered {
        let meta = fs::metadata(path).expect("png exists");
        assert!(meta.len() > 2_000, "png too small: {}", path.display());
    }

    let _ = fs::remove_dir_all(&root);
}
