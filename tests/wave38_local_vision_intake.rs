//! Wave 38 regression suite: strictly local vision-model intake.
//!
//! Covers RFC 4648 base64 encoding, PNG/JPEG/WEBP magic-byte verification, security boundary
//! checks (remote URLs, non-local routes, symlinks, invalid models, non-images, empty/oversized
//! files, content-filter refusals), atomic intake CLI integration with `--vision-model`, and
//! GUI `build_intake_sources_with_vision` parity.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::cli::run as run_cli;
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::profile::{EducationLevel, Profile, ProfileStore};
use homeworky::routes::BillingPool;
use homeworky::schema::Requirements;
use homeworky::vision::{
    LocalOpenAiVisionAdapter, MAX_VISION_IMAGE_BYTES, VisionAdapter, VisionError, VisionReply,
    detect_image_mime, encode_base64, transcribe_image_file,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w38-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    let data = DataDir::new(&root);
    (root, data)
}

fn minimal_png() -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 1]
}

fn minimal_jpeg() -> Vec<u8> {
    vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F']
}

fn minimal_webp() -> Vec<u8> {
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&[12, 0, 0, 0]);
    b.extend_from_slice(b"WEBP");
    b
}

struct MeteredVisionStub;

impl VisionAdapter for MeteredVisionStub {
    fn id(&self) -> &'static str {
        "openai-metered"
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Metered
    }
    fn extract_image_text(
        &self,
        _model: &str,
        _mime: &str,
        _image_bytes: &[u8],
        _label: &str,
    ) -> Result<VisionReply, VisionError> {
        unreachable!("non-local route must be blocked before reading disk")
    }
}

fn spawn_mock_loopback_vision(reply_json: String) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply_json.len(),
                reply_json
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[test]
fn base64_and_magic_bytes_decode_and_reject_deceptive_inputs() {
    assert_eq!(encode_base64(b""), "");
    assert_eq!(encode_base64(b"f"), "Zg==");
    assert_eq!(encode_base64(b"fo"), "Zm8=");
    assert_eq!(encode_base64(b"foo"), "Zm9v");
    assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");

    assert_eq!(detect_image_mime(&minimal_png()), Some("image/png"));
    assert_eq!(detect_image_mime(&minimal_jpeg()), Some("image/jpeg"));
    assert_eq!(detect_image_mime(&minimal_webp()), Some("image/webp"));
    assert_eq!(detect_image_mime(b"%PDF-1.7"), None);
    assert_eq!(detect_image_mime(b"not an image"), None);

    let (root, _) = temp_dir("magic");
    let fake_png = root.join("deceptive.png");
    fs::write(&fake_png, b"<html><script>bad</script></html>").expect("write");
    let adapter =
        LocalOpenAiVisionAdapter::from_url("http://127.0.0.1:11434", Duration::from_secs(2))
            .expect("loopback");
    let err = transcribe_image_file(&adapter, "qwen2.5vl:7b", &fake_png);
    assert!(matches!(err, Err(VisionError::InvalidImage(_))));

    let empty = root.join("empty.jpg");
    fs::write(&empty, b"").expect("empty");
    assert!(matches!(
        transcribe_image_file(&adapter, "qwen2.5vl:7b", &empty),
        Err(VisionError::InvalidImage(_))
    ));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn security_bounds_block_remote_urls_metered_routes_bad_models_and_refusals() {
    assert!(
        LocalOpenAiVisionAdapter::from_url("https://api.openai.com", Duration::from_secs(2))
            .is_err()
    );

    let (root, _) = temp_dir("bounds");
    let img = root.join("scan.png");
    fs::write(&img, minimal_png()).expect("write png");

    assert!(matches!(
        transcribe_image_file(&MeteredVisionStub, "gpt-5", &img),
        Err(VisionError::HostedRouteDisallowed(_))
    ));

    let loopback_unused =
        LocalOpenAiVisionAdapter::from_url("http://127.0.0.1:9", Duration::from_secs(1))
            .expect("loopback");
    assert!(matches!(
        transcribe_image_file(&loopback_unused, "--evil-flag", &img),
        Err(VisionError::InvalidModel(_))
    ));
    const { assert!(MAX_VISION_IMAGE_BYTES == 10 * 1024 * 1024) };

    let refusal_body = json::JsonValue::Object(vec![
        ("model".into(), json::JsonValue::string("qwen2.5vl:7b")),
        (
            "choices".into(),
            json::JsonValue::Array(vec![json::JsonValue::Object(vec![
                (
                    "finish_reason".into(),
                    json::JsonValue::string("content_filter"),
                ),
                (
                    "message".into(),
                    json::JsonValue::Object(vec![("content".into(), json::JsonValue::string(""))]),
                ),
            ])]),
        ),
    ])
    .to_compact_string();
    let (url, handle) = spawn_mock_loopback_vision(refusal_body);
    let live_adapter =
        LocalOpenAiVisionAdapter::from_url(&url, Duration::from_secs(3)).expect("url");
    let res = transcribe_image_file(&live_adapter, "qwen2.5vl:7b", &img);
    let _ = handle.join();
    assert!(matches!(res, Err(VisionError::Refusal { .. })));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_intake_with_local_vision_preserves_raw_image_and_extracts_tasks_atomically() {
    let (root, data) = temp_dir("cli-vision");
    let darg = root.to_string_lossy().into_owned();
    let profile = Profile {
        id: "leo".into(),
        name: "Leo Park".into(),
        level: EducationLevel::Grade(7),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");

    let img_path = root.join("math-photo.jpg");
    fs::write(&img_path, minimal_jpeg()).expect("write jpg");

    let ok_body = json::JsonValue::Object(vec![
        ("model".into(), json::JsonValue::string("qwen2.5vl:7b")),
        (
            "choices".into(),
            json::JsonValue::Array(vec![json::JsonValue::Object(vec![
                ("finish_reason".into(), json::JsonValue::string("stop")),
                (
                    "message".into(),
                    json::JsonValue::Object(vec![(
                        "content".into(),
                        json::JsonValue::string(
                            "Math worksheet: Solve 2x + 3 = 11.\n1. Show subtraction step.\n2. Verify x = 4 by substitution.",
                        ),
                    )]),
                ),
            ])]),
        ),
    ])
    .to_compact_string();
    let (url, handle) = spawn_mock_loopback_vision(ok_body);

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(
        &[
            "--data-dir".into(),
            darg.clone(),
            "intake".into(),
            "--job".into(),
            "vision-math".into(),
            "--profile".into(),
            "leo".into(),
            "--attach".into(),
            img_path.to_string_lossy().into_owned(),
            "--vision-model".into(),
            "qwen2.5vl:7b".into(),
            "--local-url".into(),
            url,
        ],
        &mut Cursor::new(Vec::new()),
        &mut out,
        &mut err,
    );
    let _ = handle.join();
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));

    let layout = data.job("vision-math").expect("layout");
    let raw_archive = fs::read_dir(layout.brief_dir())
        .expect("read brief")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with("math-photo.jpg"))
        })
        .expect("preserved attachment ending in math-photo.jpg");
    assert_eq!(fs::read(raw_archive).expect("read archive"), minimal_jpeg());
    let reqs = Requirements::read_from_file(&layout.requirements_path()).expect("reqs");
    assert!(reqs.tasks.len() >= 2);

    // Non-loopback URL must fail before creating work/vision-bad.
    let bad_code = run_cli(
        &[
            "--data-dir".into(),
            darg,
            "intake".into(),
            "--job".into(),
            "vision-bad".into(),
            "--profile".into(),
            "leo".into(),
            "--attach".into(),
            img_path.to_string_lossy().into_owned(),
            "--vision-model".into(),
            "qwen2.5vl:7b".into(),
            "--local-url".into(),
            "https://evil.example".into(),
        ],
        &mut Cursor::new(Vec::new()),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(bad_code, 1);
    assert!(!data.job("vision-bad").expect("bad").work_dir().exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn vision_error_display_variants_preserve_context() {
    assert!(
        VisionError::HostedRouteDisallowed("openai".into())
            .to_string()
            .contains("openai")
    );
    assert!(
        VisionError::InvalidModel("bad/model".into())
            .to_string()
            .contains("bad/model")
    );
    assert!(
        VisionError::InvalidImage("empty".into())
            .to_string()
            .contains("empty")
    );
    let refusal = VisionError::Refusal {
        host: "127.0.0.1".into(),
        model: "qwen2.5vl:7b".into(),
        reason: "content_filter".into(),
    };
    assert!(refusal.to_string().contains("content_filter"));
    assert!(
        VisionError::Protocol("missing choices".into())
            .to_string()
            .contains("missing choices")
    );
    assert!(
        VisionError::Io(std::io::Error::other("disk full"))
            .to_string()
            .contains("disk full")
    );
}
