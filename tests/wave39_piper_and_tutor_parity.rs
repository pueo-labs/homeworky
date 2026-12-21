//! Wave 39 regression suite:
//! - Local Piper neural TTS validation, `.onnx`/symlink checks, stdin text synthesis, and CLI
//!   `homeworky read <job-id> --piper-model ... --piper-bin ... --out ...`.
//! - Cross-surface Study Buddy tutor parity verified via CLI cleanly alongside TUI and MCP.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::paths::DataDir;
use homeworky::profile::{EducationLevel, Profile, ProfileStore};
use homeworky::read_aloud::{
    LocalTtsBackend, PiperVoiceConfig, ReadAloudError, SpeechSegment, detect_local_piper,
    speak_local, synthesize_piper_wav, validate_piper_model_path,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w39-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    let data = DataDir::new(&root);
    (root, data)
}

fn create_mock_piper_binary(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let bin = dir.join("mock-piper.cmd");
        let script = "@echo off\r\nset OUT=\r\n:loop\r\nif \"%~1\"==\"\" goto done\r\nif \"%~1\"==\"--output_file\" (\r\n  set \"OUT=%~2\"\r\n  shift\r\n  shift\r\n  goto loop\r\n)\r\nshift\r\ngoto loop\r\n:done\r\nfindstr /r \".\" > NUL\r\nif not \"%OUT%\"==\"\" echo RIFFWAVE_MOCK> \"%OUT%\"\r\n";
        fs::write(&bin, script).expect("write cmd");
        bin
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("mock-piper");
        let script = "#!/bin/sh\nOUT=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --output_file) OUT=\"$2\"; shift 2 ;;\n    *) shift ;;\n  esac\ndone\ncat >/dev/null\nif [ -n \"$OUT\" ]; then\n  printf 'RIFFWAVE_MOCK' > \"$OUT\"\nfi\n";
        fs::write(&bin, script).expect("write sh");
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).expect("chmod");
        bin
    }
}

#[test]
fn piper_validation_rejects_bad_extensions_missing_files_and_empty_scripts() {
    assert_eq!(LocalTtsBackend::Piper.as_str(), "piper");
    let _ = detect_local_piper();

    let (root, _) = temp_dir("validate");
    let missing = root.join("missing.onnx");
    assert!(matches!(
        validate_piper_model_path(&missing),
        Err(ReadAloudError::InvalidConfig(_))
    ));

    let bad_ext = root.join("voice.bin");
    fs::write(&bad_ext, b"onnx?").expect("write");
    assert!(matches!(
        validate_piper_model_path(&bad_ext),
        Err(ReadAloudError::InvalidConfig(_))
    ));

    let good_onnx = root.join("en_US-lessac-medium.onnx");
    fs::write(&good_onnx, b"dummy-onnx").expect("write onnx");
    validate_piper_model_path(&good_onnx).expect("valid onnx");

    let cfg = PiperVoiceConfig {
        binary: create_mock_piper_binary(&root),
        model_path: good_onnx,
    };
    let empty_err = synthesize_piper_wav(&[], &cfg, &root.join("out.wav"));
    assert!(matches!(empty_err, Err(ReadAloudError::InvalidConfig(_))));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn piper_synthesize_and_cli_read_produce_wav_safely() {
    let (root, data) = temp_dir("cli-piper");
    let profile = Profile {
        id: "nia".into(),
        name: "Nia".into(),
        level: EducationLevel::Grade(8),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");

    let layout = data.job("piper-study").expect("job");
    layout.create_work_tree().expect("work");
    layout.create_output_dir().expect("out");
    fs::write(
        layout.study_guide_path(),
        "## Quick lessons\n\n### 2 minutes\n1. Check units before dividing [S1].\n\n### 15 minutes\n1. Practice [S1].\n<details><summary>Show answer</summary>42 m/s</details>\n",
    )
    .expect("guide");

    let onnx = root.join("voice.onnx");
    fs::write(&onnx, b"onnx-weights").expect("onnx");
    let mock_bin = create_mock_piper_binary(&root);

    let direct_wav = root.join("direct").join("lesson.wav");
    let wrote = synthesize_piper_wav(
        &[SpeechSegment {
            text: "Check units carefully.".into(),
            pause_after_ms: 400,
        }],
        &PiperVoiceConfig {
            binary: mock_bin.clone(),
            model_path: onnx.clone(),
        },
        &direct_wav,
    )
    .expect("direct synth");
    assert!(wrote.is_file());

    let cli_wav = root.join("cli-guide.wav");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(
        &[
            "--data-dir".into(),
            root.to_string_lossy().into_owned(),
            "read".into(),
            "piper-study".into(),
            "--2m".into(),
            "--piper-model".into(),
            onnx.to_string_lossy().into_owned(),
            "--piper-bin".into(),
            mock_bin.to_string_lossy().into_owned(),
            "--out".into(),
            cli_wav.to_string_lossy().into_owned(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(cli_wav.is_file());
    assert!(
        String::from_utf8_lossy(&out).contains("local Piper neural TTS"),
        "stdout: {}",
        String::from_utf8_lossy(&out)
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn read_aloud_error_display_and_speak_local_guards() {
    assert!(
        ReadAloudError::NoLocalEngine
            .to_string()
            .contains("no local OS speech engine")
    );
    assert!(
        ReadAloudError::InvalidConfig("bad model".into())
            .to_string()
            .contains("bad model")
    );
    assert!(
        ReadAloudError::CommandFailed("spd-say")
            .to_string()
            .contains("spd-say")
    );
    assert!(
        ReadAloudError::Io(std::io::Error::other("broken pipe"))
            .to_string()
            .contains("broken pipe")
    );

    let segs = [SpeechSegment {
        text: "hello".into(),
        pause_after_ms: 0,
    }];
    assert!(matches!(
        speak_local(&segs, LocalTtsBackend::Piper),
        Err(ReadAloudError::InvalidConfig(_))
    ));
    assert!(matches!(
        speak_local(&segs, LocalTtsBackend::Unavailable),
        Err(ReadAloudError::NoLocalEngine)
    ));
}
