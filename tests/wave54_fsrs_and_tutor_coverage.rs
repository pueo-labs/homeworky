//! Wave 54 tests: FSRS-4.5 DSR power-law forgetting dynamics, desirable-difficulty spacing,
//! BKT-FSRS coupling, and full `run_tutor_cli` / `tutor notes` lifecycle and error handling.

use std::fs;
use std::io::{BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::stats::{brier_score, expected_calibration_error};
use homeworky::tutor::{BktSkillState, FsrsMemoryState, FsrsRating, run_tutor_cli};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w54-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

#[test]
fn fsrs_power_law_identity_desirable_difficulty_and_lapse_dynamics() {
    let base = FsrsMemoryState::default();
    assert!((base.retrievability(0.0) - 1.0).abs() < 1e-12);
    assert!((base.retrievability(base.stability_days) - 0.90).abs() < 1e-12);

    for target in [0.75, 0.85, 0.90, 0.95] {
        let dt = base.interval_for_retention(target);
        assert!((base.retrievability(dt) - target).abs() < 1e-10);
    }

    // Desirable difficulty: longer spaced interval before Good review gives larger stability gain.
    let mut crammed = FsrsMemoryState {
        difficulty: 5.0,
        stability_days: 4.0,
        reps: 2,
        lapses: 0,
    };
    let mut spaced = crammed;
    crammed.review(FsrsRating::Good, 0.1);
    spaced.review(FsrsRating::Good, 5.0);
    assert!(spaced.stability_days > crammed.stability_days);

    // Ordering across Easy > Good > Hard > Again plus difficulty adjustments.
    let mut easy = base;
    let mut good = base;
    let mut hard = base;
    let mut again = base;
    easy.review(FsrsRating::Easy, 1.0);
    good.review(FsrsRating::Good, 1.0);
    hard.review(FsrsRating::Hard, 1.0);
    again.review(FsrsRating::Again, 1.0);
    assert!(easy.stability_days > good.stability_days);
    assert!(good.stability_days > hard.stability_days);
    assert!(hard.stability_days > again.stability_days);
    assert!(again.difficulty > base.difficulty && easy.difficulty < base.difficulty);
    assert_eq!(again.lapses, 1);

    // Coupled BKT + FSRS state matches calibrated retention checks.
    let mut bkt = BktSkillState::default();
    bkt.observe(true, false);
    bkt.observe(true, true);
    assert!(bkt.fsrs_interval_for_retention(0.90) > 1.0);
    let r = bkt.fsrs_retrievability_after_days(1.0);
    assert!(brier_score(&[r, 1.0 - r], &[true, false]) < 0.1);
    assert!(expected_calibration_error(&[0.9, 0.1], &[true, false], 2) < 0.15);
}

fn spawn_local_tutor_server(reply_text: &str) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let owned = reply_text.to_owned();
    let handle = thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            // Like a server that is not Ollama, it has no page about the model.
            if buf[..n].starts_with(b"POST /api/show") {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            let body = format!("{{\"choices\":[{{\"message\":{{\"content\":\"{owned}\"}}}}]}}");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            break;
        }
    });
    (format!("http://{addr}"), handle)
}

fn call_tutor(data: &DataDir, args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut stdin = BufReader::new(&b""[..]);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_tutor_cli(data, &owned, &mut stdin, &mut out, &mut err, FunTone::Plain);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

#[test]
fn tutor_cli_and_notes_cli_cover_full_lifecycle_and_error_paths() {
    let (root, data) = temp_data("cli");
    let profile = Profile {
        id: "learner1".into(),
        name: "Maya".into(),
        level: EducationLevel::Grade(6),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "frac-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "sheet.txt".into(),
                content: "1. Add fractions cleanly: What is 1/2 + 1/3?\n".into(),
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

    for flag in [
        "--hint",
        "--example",
        "--practice",
        "--switch",
        "--without-note",
    ] {
        let (code, out, _) = call_tutor(&data, &["frac-job", "--plain", flag]);
        assert_eq!(code, 0, "flag={flag} out={out}");
    }
    let (code, out_ans, _) = call_tutor(&data, &["frac-job", "--buddy", "pip", "--answer", "5/6"]);
    assert_eq!(code, 0);
    assert!(out_ans.contains("5/6"), "{out_ans}");
    let (code, _, _) = call_tutor(
        &data,
        &[
            "frac-job",
            "--explain",
            "Because common sixths keep piece size equal.",
        ],
    );
    assert_eq!(code, 0);

    let (url, h) =
        spawn_local_tutor_server("Keep the denominator in sixths when adding [judgment].");
    let (code, out_local, _) = call_tutor(
        &data,
        &["frac-job", "--local-url", &url, "--model", "qwen3"],
    );
    assert_eq!(code, 0);
    assert!(out_local.contains("sixths"), "{out_local}");
    let _ = h.join();

    // Error paths.
    assert_eq!(call_tutor(&data, &["missing-job"]).0, 1);
    assert_eq!(call_tutor(&data, &["frac-job", "--bad-flag"]).0, 2);
    assert_eq!(call_tutor(&data, &["frac-job", "--answer"]).0, 2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn tutor_notes_cli_cover_export_restore_delete_and_errors() {
    let (root, data) = temp_data("notes-cli");
    let profile = Profile {
        id: "learner1".into(),
        name: "Maya".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    // Notes CLI lifecycle.
    assert_eq!(
        call_tutor(&data, &["notes", "list", "--profile", "learner1"]).0,
        0
    );
    assert_eq!(
        call_tutor(&data, &["notes", "show", "--profile", "learner1"]).0,
        0
    );
    let (code, edited, _) = call_tutor(
        &data,
        &[
            "notes",
            "edit",
            "--profile",
            "learner1",
            "--course",
            "math-6",
            "--preferences",
            "number line",
            "--approach",
            "visual-bar",
        ],
    );
    assert_eq!(code, 0);
    assert!(
        edited.contains("math-6") && edited.contains("number line"),
        "{edited}"
    );
    let saved_json = fs::read_to_string(data.root().join("tutor-notes/learner1/math-6.json"))
        .expect("saved note json");
    assert!(saved_json.contains("visual-bar"), "{saved_json}");
    assert_eq!(
        call_tutor(
            &data,
            &[
                "notes",
                "edit",
                "--profile",
                "learner1",
                "--approach",
                "invalid-mode"
            ]
        )
        .0,
        2
    );

    let bundle = root.join("tutor-export.json");
    let bstr = bundle.to_string_lossy().into_owned();
    assert_eq!(
        call_tutor(
            &data,
            &["notes", "export", "--profile", "learner1", "--out", &bstr]
        )
        .0,
        0
    );
    assert_eq!(
        call_tutor(
            &data,
            &[
                "notes",
                "delete",
                "--profile",
                "learner1",
                "--course",
                "math-6"
            ]
        )
        .0,
        0
    );
    assert_eq!(
        call_tutor(
            &data,
            &["notes", "restore", "--profile", "learner1", "--file", &bstr]
        )
        .0,
        0
    );
    assert_eq!(call_tutor(&data, &["notes", "list"]).0, 2);
    let _ = fs::remove_dir_all(&root);
}
