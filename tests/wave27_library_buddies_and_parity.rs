//! Wave 27 regression suite:
//! - Validates the full 20-assignment K-to-PhD & Professional multilingual library (`examples/01..20`).
//! - Confirms `homeworky eval --suite full-20 --list` and `--filter` work cleanly.
//! - Confirms German (`de-DE`) and Korean (`ko-KR`) output-mode detection & task extraction.
//! - Confirms optional `StudyBuddy` config persistence, quips, and ASCII badges.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::eval::{full_20_eval_fixtures, k_to_phd_eval_fixtures};
use homeworky::fun::{BuddyMood, FunTone, StudyBuddy};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile, ProfileStore};
use homeworky::retention::Config;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave27-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

#[test]
fn full_20_assignment_library_all_parse_cleanly_with_detected_mode_and_tasks() {
    let k10 = k_to_phd_eval_fixtures();
    assert_eq!(k10.len(), 10);

    let fixtures = full_20_eval_fixtures();
    assert_eq!(fixtures.len(), 20);

    // Ensure 6 distinct languages are covered across the 20 assignments.
    let mut locales: Vec<&str> = fixtures.iter().map(|f| f.locale).collect();
    locales.sort_unstable();
    locales.dedup();
    for expected in ["en-US", "fr-FR", "es-ES", "ja-JP", "de-DE", "ko-KR"] {
        assert!(
            locales.contains(&expected),
            "expected locale {expected} in full-20 library, got {locales:?}"
        );
    }

    let data = temp_data_dir("full20-intake");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 15,
    };

    for (idx, fx) in fixtures.iter().enumerate() {
        assert!(
            !fx.prompt.contains('\u{2014}') && !fx.prompt.contains('\u{2013}'),
            "fixture {} contains forbidden em/en dash",
            fx.id
        );
        let profile = Profile {
            id: format!("p{idx}"),
            name: "Eval Student".into(),
            level: fx.level.clone(),
            language: fx.language.into(),
            locale: fx.locale.into(),
            culture: fx.culture.into(),
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: format!("fx-{:02}", idx + 1),
                sources: vec![IntakeSource::PastedText {
                    label: format!("{}.md", fx.id),
                    content: fx.prompt.to_owned(),
                }],
                explicit_date: Some("2026-12-15".into()),
                level_override: None,
                today,
            },
        )
        .expect("intake");
        assert!(
            intake.requirements.output_mode.is_some(),
            "output_mode should be auto-detected for {}",
            fx.id
        );
        assert!(
            !intake.requirements.tasks.is_empty(),
            "expected extracted tasks for {}",
            fx.id
        );
    }

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn cli_eval_list_and_filter_work_for_full_20_suite() {
    let data = temp_data_dir("cli-eval-list");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(
        &[
            "--data-dir".into(),
            data.root().to_string_lossy().into_owned(),
            "eval".into(),
            "--suite".into(),
            "full-20".into(),
            "--list".into(),
            "--json".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let stdout = String::from_utf8_lossy(&out);
    assert!(stdout.contains("\"count\": 20"), "stdout: {stdout}");
    assert!(stdout.contains("de-DE"));
    assert!(stdout.contains("ko-KR"));
    assert!(stdout.contains("eval-pro-en-security-rfc"));

    let mut filtered_out = Vec::new();
    let mut filtered_err = Vec::new();
    let fcode = cli::run(
        &[
            "--data-dir".into(),
            data.root().to_string_lossy().into_owned(),
            "eval".into(),
            "--suite".into(),
            "full-20".into(),
            "--filter".into(),
            "ko-kr".into(),
            "--list".into(),
        ],
        &mut std::io::Cursor::new(Vec::new()),
        &mut filtered_out,
        &mut filtered_err,
    );
    assert_eq!(
        fcode,
        0,
        "stderr: {}",
        String::from_utf8_lossy(&filtered_err)
    );
    let ftext = String::from_utf8_lossy(&filtered_out);
    assert!(ftext.contains("eval-hs2-ko-math-cs"), "ftext: {ftext}");
    assert!(ftext.contains("(1 fixture(s))"), "ftext: {ftext}");

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn study_buddy_variants_quips_badges_and_config_round_trip() {
    let data = temp_data_dir("buddy-config");
    let default_cfg = Config::load_or_default(&data).expect("default");
    assert!(default_cfg.study_buddy.is_none());

    for idx in 0..=4 {
        let b = StudyBuddy::from_index(idx);
        assert_eq!(b.index(), idx);
        assert_eq!(StudyBuddy::parse(b.as_str()), b);
        if b == StudyBuddy::Off {
            assert_eq!(b.tui_badge(false), "");
            assert_eq!(b.quip(BuddyMood::Idle, FunTone::Chill, 0), "");
        } else {
            assert_ne!(b.tui_badge(false), "");
            assert_ne!(b.tui_badge(false), b.tui_badge(true));
            for mood in [
                BuddyMood::Idle,
                BuddyMood::Cooking,
                BuddyMood::WaitingOnQuestion,
                BuddyMood::Delivered,
                BuddyMood::NeedsAttention,
            ] {
                let q = b.quip(mood, FunTone::Chill, 0);
                assert_ne!(q, "");
                assert!(!q.contains('\u{2014}') && !q.contains('\u{2013}'));
                assert_ne!(b.quip(mood, FunTone::Plain, 0), "");
            }
        }
    }

    let cfg = Config {
        study_buddy: Some("kitsune".into()),
        ..Config::default()
    };
    cfg.save(&data).expect("save config");
    let loaded = Config::load_or_default(&data).expect("load config");
    assert_eq!(loaded.study_buddy.as_deref(), Some("kitsune"));

    let _ = fs::remove_dir_all(data.root());
}
