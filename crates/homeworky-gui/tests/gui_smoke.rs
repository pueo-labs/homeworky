//! Headless Slint software-renderer smoke and integration tests verifying:
//! - Light and Dark palettes across the six studio screenshots
//! - Rendered Markdown blocks (headings, paper header, inline styling, disclosures)
//! - Drag-and-drop file staging (`Assignment` vs `Prior Example` vs unread PDF)
//! - Personal Profile & Style persistence (`about_me`, `style_guide`, `writing_preferences`)
//! - Open question answering on disk

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::schema::QuestionsFile;
use homeworky_gui::workspace::{
    StagedFileRole, build_intake_sources, export_job_docx, probe_routes_snapshot,
    save_question_answer, save_route_settings_to_config, set_route_opt_in,
};
use homeworky_gui::{GuiState, render_screenshots_to_dir};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> std::path::PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-gui-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

#[test]
fn native_slint_gui_renders_all_studio_views_and_themes_headlessly() {
    let root = temp_root("smoke");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        about_me: Some(
            "Interested in urban ecology, civic engineering, and clear practical examples.".into(),
        ),
        style_guide: Some("APA".into()),
        writing_preferences: Some(
            "Active voice, concise paragraphs, clear topic sentences.".into(),
        ),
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
                content: "Title: Urban Green Roofs Essay\nWrite a 400 word essay analyzing urban green roofs.\n1. Analyze stormwater runoff impacts.\n2. Address retrofit cost counterarguments.\nRubric:\n| Criterion | Weight |\n| --- | --- |\n| Evidence | 50% |\n| Counterargument | 50% |\n".into(),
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
        "## Stormwater Runoff Reduction\n\nUrban green roofs lower summer stormwater peak runoff by **45 percent** across monitored municipal districts [S1]. By holding initial rainfall in engineered soil layers, dense neighborhoods experience fewer combined-sewer overflows.\n\n- Captures early storm surge before street drains saturate\n- Reduces roof surface temperatures during summer peaks\n\n## Cost Counterargument\n\nCritics highlight higher upfront retrofit expenses on legacy buildings, yet multi-decade drainage and cooling savings offset installation costs [S1].\n",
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
    assert_eq!(rendered.len(), 6);
    for path in &rendered {
        let meta = fs::metadata(path).expect("png exists");
        assert!(meta.len() > 2_000, "png too small: {}", path.display());
    }

    // Verify Wave 19/21 citation-support and adaptive decision artifacts surface cleanly in GuiJob.
    fs::write(
        intake.layout.notes_dir().join("citation-support.json"),
        r#"{"schema_version":1,"total_claims":4,"syntactically_cited_claims":2,"supported_claims":2,"all_cited_claims_supported":true,"unsupported_claims":[],"unknown_citation_claims":[],"model_note_only_claims":[],"independent_evidence_cited":["S1"],"independent_web_evidence_cited":[]}"#,
    )
    .expect("write citation support");
    let _ = homeworky::adaptive::record_stage_digests(&intake.layout, &intake.requirements);
    let _ = homeworky::adaptive::append_adaptive_decision(
        &intake.layout,
        &homeworky::adaptive::AdaptiveDecision {
            step: 1,
            action: homeworky::adaptive::AdaptiveAction::RunTargetedCheck {
                check_kind: "citation_support",
            },
            rationale: "Verified all cited claims against stored source passages.".into(),
            input_digest: "abcdef0123456789".into(),
        },
    );
    let loaded = GuiState::load(data);
    let job = loaded
        .jobs
        .iter()
        .find(|j| j.job_id == "green-roofs")
        .expect("green-roofs loaded");
    assert!(job.citation_support_ok);
    assert!(
        job.citation_support_line
            .contains("2/2 cited claims grounded")
    );
    assert!(job.adaptive_status_line.contains("Input-digest verified"));
    assert_eq!(job.adaptive_decision_lines.len(), 1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_observes_refused_and_delivered_jobs_consistently_with_engine() {
    let root = temp_root("qual");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "pilot".into(),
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
            job_id: "refused-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write an essay on urban green roofs.".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )
    .expect("intake");

    fs::write(
        intake.layout.receipt_path(),
        r#"{"schema_version":1,"job_id":"refused-job","refusals":[{"stage":"research","route_id":"local-openai","host":"127.0.0.1","model":"pilot-local","auto_rerouted":false}]}"#,
    )
    .expect("write refusal receipt");

    let state = GuiState::load(data);
    let job = state
        .jobs
        .iter()
        .find(|j| j.job_id == "refused-job")
        .expect("gui loaded refused job");
    assert!(job.has_refusal, "desktop must surface recorded refusal");
    assert!(
        job.handoff.to_ascii_lowercase().contains("refusal")
            && job.handoff.contains("auto_rerouted: false"),
        "desktop handoff fallback must state terminal refusal honestly"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_state_handles_dropped_files_and_open_question_answers() {
    let root = temp_root("dnd");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: None,
        about_me: Some("Loves hands-on science labs.".into()),
        style_guide: Some("MLA".into()),
        writing_preferences: Some("Short sentences.".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");

    let drop_dir = root.join("dropped");
    fs::create_dir_all(&drop_dir).expect("mkdir");
    let prompt_file = drop_dir.join("water-cycle.md");
    let prior_file = drop_dir.join("prior-sample.txt");
    let pdf_file = drop_dir.join("worksheet.pdf");
    fs::write(&prompt_file, "Write a short summary of the water cycle.").expect("write");
    fs::write(&prior_file, "Prior Example\nOld draft.").expect("write");
    fs::write(&pdf_file, b"%PDF-1.4").expect("write");

    let mut state = GuiState::load(data.clone());
    assert_eq!(state.profiles.len(), 1);
    assert_eq!(state.profiles[0].style_guide.as_deref(), Some("MLA"));

    let msg = state.handle_dropped_paths(&[
        prompt_file.clone(),
        prior_file.clone(),
        pdf_file.clone(),
        prompt_file, // duplicate ignored
    ]);
    assert!(msg.contains("Attached 3 file(s)"), "unexpected msg: {msg}");
    assert_eq!(state.staged_files.len(), 3);
    assert_eq!(state.staged_files[0].role, StagedFileRole::Assignment);
    assert_eq!(state.staged_files[1].role, StagedFileRole::PriorExample);
    assert_eq!(state.staged_files[2].kind_label, "PDF");

    // Run intake with no course so an open question is generated, then answer it via GUI helper.
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "water-cycle".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Explain evaporation and condensation.".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )
    .expect("intake");
    assert_ne!(intake.requirements.open_gaps.len(), 0);
    let first_qid = intake.requirements.open_gaps[0].id.clone();

    save_question_answer(&data, "water-cycle", &first_qid, "Earth Science Unit 3")
        .expect("save answer");
    let qf = QuestionsFile::read_from_file(&intake.layout.questions_path()).expect("read qf");
    assert_eq!(
        qf.questions[0].answer.as_deref(),
        Some("Earth Science Unit 3")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_docx_drop_extract_and_export_roundtrip() {
    let root = temp_root("wave15d-docx");
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        about_me: Some("Focuses on civic water systems.".into()),
        style_guide: Some("APA".into()),
        writing_preferences: Some("Concise active voice.".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");

    let docx_prompt = root.join("stormwater-assignment.docx");
    homeworky_docs::docx::export_markdown_to_docx(
        "# Stormwater Gardens Essay\n\nWrite a 500 word essay analyzing neighborhood rain gardens.\n\n1. Explain infiltration mechanics.\n2. Address maintenance trade-offs.\n\n| Criterion | Weight |\n| --- | --- |\n| Evidence | 50% |\n| Trade-offs | 50% |\n",
        "Stormwater Gardens Essay",
        &docx_prompt,
    )
    .expect("compose docx prompt");

    let mut state = GuiState::load(data.clone());
    let drop_msg = state.handle_dropped_paths(&[docx_prompt]);
    assert!(
        drop_msg.contains("Attached 1 file(s)"),
        "unexpected: {drop_msg}"
    );
    assert_eq!(state.staged_files[0].kind_label, "DOCX");
    assert!(state.staged_files[0].is_text);

    let sources = build_intake_sources(&state.staged_files, "", false);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "stormwater-docx".into(),
            sources,
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )
    .expect("intake from docx");
    assert!(intake.requirements.tasks.len() >= 2);
    assert!(intake.requirements.rubric.len() >= 2);

    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Infiltration Mechanics\n\nRain gardens filter urban runoff through engineered soils [S1].\n",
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

    state.reload_workspace(Some("stormwater-docx"));
    let job = state
        .jobs
        .iter()
        .find(|j| j.job_id == "stormwater-docx")
        .expect("loaded job");
    let exported = export_job_docx(job).expect("export docx");
    assert!(exported.is_file());
    let readback = homeworky_docs::docx::extract_docx(&exported).expect("read exported docx");
    assert!(readback.text.contains("Infiltration Mechanics"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_route_settings_and_opt_in_roundtrip() {
    let root = temp_root("wave15d-routes");
    let data = DataDir::new(&root);

    let initial = homeworky::retention::Config {
        embedding_model: Some("nomic-embed-text".into()),
        ..homeworky::retention::Config::default()
    };
    initial.save(&data).expect("save initial config");

    save_route_settings_to_config(&data, "http://127.0.0.1:11434", "0.75", "6.00")
        .expect("save route settings");
    let reloaded_cfg = homeworky::retention::Config::load_or_default(&data).expect("reload config");
    assert_eq!(
        reloaded_cfg.embedding_model.as_deref(),
        Some("nomic-embed-text"),
        "save_route_settings_to_config must preserve embedding_model"
    );
    set_route_opt_in(&data, "openrouter", true).expect("opt in openrouter");
    let snap = probe_routes_snapshot(&data);
    assert_eq!(snap.paid_cap_per_run_cents, Some(75));
    assert_eq!(snap.paid_cap_per_week_cents, Some(600));
    assert!(
        snap.routes
            .iter()
            .any(|r| r.id == "openrouter" && r.enabled && r.can_toggle)
    );
    assert!(snap.runnable_routes.iter().any(|r| r == "openrouter"));

    set_route_opt_in(&data, "openrouter", false).expect("disable openrouter");
    let snap2 = probe_routes_snapshot(&data);
    assert!(
        snap2
            .routes
            .iter()
            .any(|r| r.id == "openrouter" && !r.enabled)
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gui_job_exposes_coherence_conflict_resolution_and_citation_export_lines() {
    let root = temp_root("wave70-qa-parity");
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "p1".into(),
        name: "Maya".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "qa-parity".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 300 word report.\n1. Summarize battery storage.\n".into(),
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
    fs::write(
        intake.layout.notes_dir().join("coherence-report.json"),
        r#"{"schema_version":1,"sections_checked":2,"paragraphs_checked":4,"coherence_score_pct":94,"finding_count":1,"findings":[]}"#,
    )
    .expect("coherence");
    fs::write(
        intake.layout.notes_dir().join("conflict-resolution.json"),
        r#"{"schema_version":1,"total_conflicts":1,"reconciled":1,"both_cited_unhedged":0,"cherry_picked":0,"neither_cited":0,"summary":"1/1 reconciled (0 unhedged, 0 cherry-picked, 0 uncited)","items":[]}"#,
    )
    .expect("conflict");
    fs::create_dir_all(intake.layout.output_dir()).expect("mkdir output");
    fs::write(
        intake.layout.output_dir().join("references.bib"),
        "@misc{s1, title={Source}}\n",
    )
    .expect("bib");
    fs::write(
        intake.layout.output_dir().join("references.csl.json"),
        "[]\n",
    )
    .expect("csl");

    let mut state = GuiState::load(data);
    state.reload_workspace(Some("qa-parity"));
    let job = state
        .jobs
        .iter()
        .find(|j| j.job_id == "qa-parity")
        .expect("gui job");
    assert_eq!(job.coherence_line, "94% across 2 section(s) (1 finding(s))");
    assert!(job.conflict_resolution_line.contains("1/1 reconciled"));
    assert_eq!(
        job.citation_exports_line,
        "references.bib + references.csl.json"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn desktop_packaging_manifest_and_cross_platform_assets_are_valid_and_in_sync() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let packager = fs::read_to_string(manifest_dir.join("Packager.toml")).expect("Packager.toml");
    let expected_ver = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(
        packager.contains(&expected_ver),
        "Packager.toml version must stay in sync with Cargo.toml ({expected_ver})"
    );
    assert!(packager.contains("assets/icon.ico"));
    assert!(packager.contains("assets/icon.png"));
    assert!(packager.contains("assets/homeworky.desktop"));
    // macOS refuses the microphone to an app that does not say why it wants it.
    assert!(packager.contains("info-plist-path = \"assets/Info.plist\""));
    let plist = fs::read_to_string(manifest_dir.join("assets/Info.plist")).expect("Info.plist");
    assert!(plist.contains("<key>NSMicrophoneUsageDescription</key>"));

    let ico = fs::read(manifest_dir.join("assets/icon.ico")).expect("icon.ico");
    assert!(ico.len() > 100 && &ico[..4] == b"\x00\x00\x01\x00");
    let frame_count = u16::from_le_bytes([ico[4], ico[5]]);
    assert!(
        frame_count >= 4,
        "icon.ico must contain multi-resolution frames, found {frame_count}"
    );

    let png = fs::read(manifest_dir.join("assets/icon.png")).expect("icon.png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let svg = fs::read_to_string(manifest_dir.join("assets/icon.svg")).expect("icon.svg");
    assert!(svg.contains("<svg"));

    let desktop =
        fs::read_to_string(manifest_dir.join("assets/homeworky.desktop")).expect("desktop");
    assert!(desktop.contains("[Desktop Entry]"));
    assert!(desktop.contains("Exec=homeworky-gui"));
}

#[test]
fn scaled_gallery_rejects_unbounded_sizes_and_draws_at_requested_resolution() {
    use homeworky_gui::render_scaled_gallery;
    let root = temp_root("scaled-gallery");
    let data = DataDir::new(&root);
    let out = root.join("shots");
    for percent in [0, 99, 201, u16::MAX] {
        assert!(render_scaled_gallery(&data, &out, percent).is_err());
        assert!(!out.exists());
    }
    let files = render_scaled_gallery(&data, &out, 125).expect("render at 125 percent");
    assert_eq!(files.len(), 10);
    let file = fs::File::open(out.join("gui-light-routes.png")).unwrap();
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (1600, 1000));
    assert!(pixels.as_chunks::<3>().0.contains(&[0x2f, 0x54, 0xeb]));
    fs::remove_dir_all(root).unwrap();
}
