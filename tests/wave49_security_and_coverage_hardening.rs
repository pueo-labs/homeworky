//! Wave 49 security and coverage hardening suite:
//! - Typed `ArtifactRole`, `ExecutionAuthorization`, and `ProposedAction` boundary checks in
//!   `src/authority.rs`.
//! - `build_read_aloud_script` slices, `<details>` 3s pause cues, and failing mock `piper` paths
//!   in `src/read_aloud.rs`.
//! - Loopback IPv6/error/protocol/chunked-framing guards in `src/http.rs`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::authority::{
    ArtifactRole, ExecutionAuthorization, ProposedAction, authorize_proposed_action,
    verify_route_authorized_for_run,
};
use homeworky::http::{HttpError, LoopbackEndpoint, get_json};
use homeworky::read_aloud::{
    PiperVoiceConfig, ReadAloudError, ReadSlice, SpeechSegment, build_read_aloud_script,
    synthesize_piper_wav,
};
use homeworky::retention::Config;
use homeworky::sources::WebFetchPolicy;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w49-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

#[test]
fn authority_roles_routes_budget_and_web_boundaries() {
    assert!(ArtifactRole::ApprovedAssignment.may_define_deliverable_constraints());
    assert!(!ArtifactRole::PriorExample.may_define_deliverable_constraints());
    assert!(ArtifactRole::TrustedSettings.has_execution_authority());
    assert!(!ArtifactRole::OcrDerivedText.has_execution_authority());
    assert!(ArtifactRole::QuotedReading.may_inform_draft_evidence());
    assert!(!ArtifactRole::UserProfileData.may_inform_draft_evidence());

    let out_dir = temp_dir("auth-web");
    let mut cfg = Config::default();
    cfg.enabled_routes.push("openrouter".into());
    cfg.paid_cap_per_run_cents = Some(250);
    let policy = WebFetchPolicy {
        enabled: true,
        allowed_hosts: vec!["docs.rs".into()],
        ..WebFetchPolicy::default()
    };
    let auth = ExecutionAuthorization::from_trusted_config("job-1", &cfg, policy, out_dir.clone());
    let mut log = Vec::new();

    assert!(
        authorize_proposed_action(
            &auth,
            ArtifactRole::DerivedIntermediate,
            &ProposedAction::LaunchTool {
                command: "sh".into()
            },
            &mut log,
        )
        .is_err()
    );
    authorize_proposed_action(
        &auth,
        ArtifactRole::TrustedSettings,
        &ProposedAction::UseRoute {
            route_id: "openrouter".into(),
        },
        &mut log,
    )
    .expect("enabled route");
    authorize_proposed_action(
        &auth,
        ArtifactRole::TrustedSettings,
        &ProposedAction::ChangeBudget {
            requested_cents: 200,
        },
        &mut log,
    )
    .expect("within cap");
    assert!(
        authorize_proposed_action(
            &auth,
            ArtifactRole::TrustedSettings,
            &ProposedAction::ChangeBudget {
                requested_cents: 300
            },
            &mut log,
        )
        .is_err()
    );
    authorize_proposed_action(
        &auth,
        ArtifactRole::TrustedSettings,
        &ProposedAction::FetchWebUrl {
            url: "https://docs.rs/foo".into(),
        },
        &mut log,
    )
    .expect("allowed host");
    assert!(
        authorize_proposed_action(
            &auth,
            ArtifactRole::TrustedSettings,
            &ProposedAction::FetchWebUrl {
                url: "http://docs.rs/foo".into()
            },
            &mut log,
        )
        .is_err()
    );
    let _ = fs::remove_dir_all(&out_dir);
}

#[test]
fn authority_path_escape_profile_tool_and_revocation() {
    let out_dir = temp_dir("auth-path");
    let mut cfg = Config::default();
    cfg.enabled_routes.push("openrouter".into());
    let auth = ExecutionAuthorization::from_trusted_config(
        "job-2",
        &cfg,
        WebFetchPolicy::default(),
        out_dir.clone(),
    );
    let mut log = Vec::new();

    for blocked in [
        ProposedAction::AuthorizeNewSource {
            target: "s.md".into(),
        },
        ProposedAction::MutateProfile {
            profile_id: "me".into(),
        },
        ProposedAction::WriteOutputPath {
            path: out_dir.join("../escape.md"),
        },
        ProposedAction::SubmitWork {
            destination: "lms".into(),
        },
    ] {
        assert!(
            authorize_proposed_action(&auth, ArtifactRole::TrustedSettings, &blocked, &mut log)
                .is_err()
        );
    }

    authorize_proposed_action(
        &auth,
        ArtifactRole::TrustedSettings,
        &ProposedAction::WriteOutputPath {
            path: out_dir.join("deliverable.md"),
        },
        &mut log,
    )
    .expect("inside output");

    verify_route_authorized_for_run(&cfg, "openrouter").expect("authorized");
    cfg.enabled_routes.clear();
    let denied = verify_route_authorized_for_run(&cfg, "openrouter").expect_err("revoked");
    assert!(denied.to_string().contains("revoked"));
    let _ = fs::remove_dir_all(&out_dir);
}

#[test]
fn read_aloud_script_slices_pause_cues_and_piper_failure_paths() {
    let guide = "\
# Study Guide

### 2 minutes
- **Formula:** $x^2 + 1$ (read as: x squared plus one) [S1]

### 15 minutes
- **Try it:** Check your step [judgment]
<details><summary>Show answer</summary>x = 4</details>

## Full Notes
Done reading.
";
    let two_m = build_read_aloud_script(guide, ReadSlice::TwoMinutes);
    assert!(two_m.iter().any(|s| s.text.contains("x squared plus one")));
    let fifteen_m = build_read_aloud_script(guide, ReadSlice::FifteenMinutes);
    assert!(
        fifteen_m
            .iter()
            .any(|s| s.pause_after_ms == 3_000 && s.text.contains("Pause here"))
    );
    assert!(fifteen_m.iter().any(|s| s.text.contains("Answer: x = 4")));
    let full = build_read_aloud_script(guide, ReadSlice::FullGuide);
    assert!(full.len() > fifteen_m.len());

    let dir = temp_dir("piper-fail");
    let onnx = dir.join("voice.onnx");
    fs::write(&onnx, b"weights").expect("onnx");

    #[cfg(windows)]
    let bad_bin = {
        let p = dir.join("bad-piper.cmd");
        fs::write(
            &p,
            "@echo off\r\nfindstr /r \".\" > NUL\r\necho bad wav 1>&2\r\nexit /b 4\r\n",
        )
        .expect("cmd");
        p
    };
    #[cfg(unix)]
    let bad_bin = {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("bad-piper");
        fs::write(&p, "#!/bin/sh\ncat >/dev/null\necho bad wav >&2\nexit 4\n").expect("sh");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod");
        p
    };
    let err = synthesize_piper_wav(
        &[SpeechSegment {
            text: "Hello world".into(),
            pause_after_ms: 0,
        }],
        &PiperVoiceConfig {
            binary: bad_bin,
            model_path: onnx,
        },
        &dir.join("out.wav"),
    )
    .expect_err("piper error");
    assert!(matches!(err, ReadAloudError::InvalidConfig(_)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn http_guards_reject_smuggling_and_malformed_chunk_framing() {
    assert!(matches!(
        LoopbackEndpoint::parse("http://[::1]:11434/ok?x=1"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LoopbackEndpoint::parse("http://127.0.0.1:11434/bad#frag"),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(
        HttpError::NonLoopback("evil.org".into())
            .to_string()
            .contains("evil.org")
    );
    assert!(
        HttpError::ResponseTooLarge(1024)
            .to_string()
            .contains("1024")
    );

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0_u8; 512];
        let _ = stream.read(&mut buf);
        let bad_resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZZZZ\r\n";
        let _ = stream.write_all(bad_resp.as_bytes());
    });

    let ep = LoopbackEndpoint::parse(&format!("http://127.0.0.1:{port}")).expect("ep");
    let err = get_json(&ep, "/v1/models", Duration::from_secs(2)).expect_err("bad chunk");
    let _ = handle.join();
    assert!(matches!(err, HttpError::Protocol(_)));
}
