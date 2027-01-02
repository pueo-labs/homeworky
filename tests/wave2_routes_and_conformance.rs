//! Wave 2 route detection, loopback HTTP adapter, CLI harness conformance,
//! and retonr conformance tests.

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::cli;
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::retention::Config;
use homeworky::retonr::{PINNED_RETONR_SNAPSHOT, RetonrAdapter, RetonrRewriteOutcome};
use homeworky::routes::{
    BillingPool, CliHarnessAdapter, CliHarnessKind, LocalOpenAiAdapter, ModelRequest, ProbeEnv,
    RouteAdapter, RouteError, RouteKind, RouteStatus, detect_routes, find_in_path,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w2-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

struct MockEnv {
    bins: HashMap<String, PathBuf>,
    vars: HashSet<String>,
    cfg_vars: HashMap<String, String>,
    gemini_disabled: Option<bool>,
}

impl ProbeEnv for MockEnv {
    fn find_binary(&self, name: &str) -> Option<PathBuf> {
        self.bins.get(name).cloned()
    }

    fn has_env_var(&self, name: &str) -> bool {
        self.vars.contains(name)
    }

    fn get_config_var(&self, name: &str) -> Option<String> {
        self.cfg_vars.get(name).cloned()
    }

    fn gemini_telemetry_disabled(&self) -> Option<bool> {
        self.gemini_disabled
    }
}

fn start_mock_openai_server(
    responses: Vec<(u16, String)>,
) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        let mut received = Vec::new();
        for (status, body) in responses {
            // Like a server that is not Ollama, it has no page about the model.
            let (mut stream, request) = loop {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0_u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                if !request.starts_with("POST /api/show") {
                    break (stream, request);
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            };
            received.push(request);
            let reason = match status {
                200 => "OK",
                429 => "Too Many Requests",
                403 => "Forbidden",
                _ => "Error",
            };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
        received
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[test]
fn detect_routes_matches_present_and_absent_tools_and_opt_in_rules() {
    let (url, handle) = start_mock_openai_server(vec![(
        200,
        r#"{"object":"list","data":[{"id":"qwen3.6:27b"},{"id":"gemma4:e2b"}]}"#.into(),
    )]);

    let mut env = MockEnv {
        bins: HashMap::new(),
        vars: HashSet::new(),
        cfg_vars: HashMap::new(),
        gemini_disabled: Some(true),
    };
    env.bins
        .insert("codex".into(), PathBuf::from("/usr/bin/codex"));
    env.bins
        .insert("claude".into(), PathBuf::from("/usr/bin/claude"));
    env.bins
        .insert("retonr".into(), PathBuf::from("/usr/bin/retonr"));
    env.vars.insert("OPENROUTER_API_KEY".into());
    env.vars.insert("OPENAI_API_KEY".into());

    let mut config = Config::default();
    config.enabled_routes.push("openrouter".into());

    let inv = detect_routes(&env, &config, Some(&url), Duration::from_secs(2));
    handle.join().expect("server done");

    let by_id = |id: &str| {
        inv.routes
            .iter()
            .find(|r| r.id == id)
            .expect("route exists")
    };

    // Local loopback is Ready with discovered models.
    let local = by_id("local-openai");
    assert_eq!(local.status, RouteStatus::Ready);
    assert_eq!(local.billing, BillingPool::Local);
    assert!(local.enabled);
    assert_eq!(local.models, vec!["gemma4:e2b", "qwen3.6:27b"]);

    // OpenRouter is opted-in and key is set -> Ready (key value NEVER in detail).
    let openrouter = by_id("openrouter");
    assert_eq!(openrouter.status, RouteStatus::Ready);
    assert_eq!(openrouter.billing, BillingPool::Metered);
    assert!(openrouter.detail.contains("value not logged"));

    // OPENAI_API_KEY is set, but NOT opted in -> DisabledOptInRequired.
    let openai = by_id("openai-api");
    assert_eq!(openai.status, RouteStatus::DisabledOptInRequired);
    assert!(!openai.enabled);

    // Codex and Claude are installed, but off by default -> DisabledOptInRequired.
    assert_eq!(by_id("codex").status, RouteStatus::DisabledOptInRequired);
    assert_eq!(by_id("claude").status, RouteStatus::DisabledOptInRequired);
    assert!(
        by_id("claude")
            .telemetry_note
            .contains("DISABLE_TELEMETRY=1")
    );

    // Gemini and Grok are absent -> NotFound.
    assert_eq!(by_id("gemini").status, RouteStatus::NotFound);
    assert!(
        by_id("gemini")
            .telemetry_note
            .contains("telemetry disabled")
    );
    assert_eq!(by_id("grok").status, RouteStatus::NotFound);

    assert_eq!(inv.retonr_path, Some(PathBuf::from("/usr/bin/retonr")));
}

#[test]
fn loopback_openai_adapter_handles_completion_schema_refusal_and_quota() {
    let (url, handle) = start_mock_openai_server(vec![
        (
            200,
            r#"{"model":"gemma4:e2b","choices":[{"message":{"role":"assistant","content":"{\"ok\":true}"},"finish_reason":"stop"}],"usage":{"prompt_tokens":12,"completion_tokens":5}}"#.into(),
        ),
        (
            200,
            r#"{"model":"gemma4:e2b","choices":[{"message":{"role":"assistant","content":null,"refusal":"policy decline"},"finish_reason":"stop"}]}"#.into(),
        ),
        (
            429,
            r#"{"error":{"message":"rate limit exceeded"}}"#.into(),
        ),
    ]);

    let adapter = LocalOpenAiAdapter::from_url(&url, Duration::from_secs(2)).expect("loopback");
    assert_eq!(adapter.kind(), RouteKind::LocalOpenAi);
    assert_eq!(adapter.billing(), BillingPool::Local);

    let req = ModelRequest {
        system: "Return JSON".into(),
        user: "Ping".into(),
        model: "gemma4:e2b".into(),
        temperature: 0.0,
        max_tokens: Some(64),
        json_schema: Some(JsonValue::Object(vec![(
            "type".into(),
            JsonValue::string("object"),
        )])),
    };

    // 1. Successful completion with schema constraint.
    let reply = adapter.call(&req).expect("completion succeeds");
    assert_eq!(reply.text, "{\"ok\":true}");
    assert_eq!(reply.model, "gemma4:e2b");
    assert_eq!(reply.prompt_tokens, Some(12));
    assert_eq!(reply.completion_tokens, Some(5));
    assert!(reply.host.starts_with("127.0.0.1:"));

    // 2. Refusal is a terminal RouteError::Refusal with host and model.
    let err = adapter.call(&req).expect_err("refusal must error");
    assert!(matches!(err, RouteError::Refusal { ref model, .. } if model == "gemma4:e2b"));

    // 3. HTTP 429 maps to QuotaExhausted.
    let err = adapter.call(&req).expect_err("429 must be quota exhausted");
    assert!(matches!(err, RouteError::QuotaExhausted { .. }));

    let received = handle.join().expect("server thread");
    assert_eq!(received.len(), 3);
    assert!(received[0].contains("response_format"));
    assert!(received[0].contains("json_schema"));
}

#[test]
fn cli_harness_conformance_flags_env_and_output_parsing() {
    let req = ModelRequest {
        system: "Draft outline".into(),
        user: "Prompt text".into(),
        model: "test-model".into(),
        temperature: 0.2,
        max_tokens: None,
        json_schema: None,
    };

    // Codex: stdin prompt, read-only sandbox, ephemeral, json.
    let codex = CliHarnessAdapter::new(CliHarnessKind::Codex, "codex");
    let inv = codex.build_invocation(&req);
    assert!(inv.args.contains(&"exec".to_owned()));
    assert!(inv.args.contains(&"--json".to_owned()));
    assert!(inv.args.contains(&"--ephemeral".to_owned()));
    assert!(inv.args.contains(&"read-only".to_owned()));
    assert!(inv.stdin_prompt.is_some());
    let parsed = codex
        .parse_output(
            Some(0),
            "{\"type\":\"turn.started\"}\n{\"item\":{\"text\":\"Outline ready\"}}\n",
            "",
            "test-model",
        )
        .expect("codex parse");
    assert_eq!(parsed.text, "Outline ready");

    // Claude: -p, --output-format json, --tools "", DISABLE_TELEMETRY=1.
    let claude = CliHarnessAdapter::new(CliHarnessKind::Claude, "claude");
    let inv = claude.build_invocation(&req);
    assert!(inv.args.contains(&"-p".to_owned()));
    assert!(inv.args.contains(&"--tools".to_owned()));
    assert!(inv.args.contains(&"--no-session-persistence".to_owned()));
    assert!(
        inv.child_env
            .contains(&("DISABLE_TELEMETRY".into(), "1".into()))
    );
    let parsed = claude
        .parse_output(Some(0), r#"{"result":"Draft text"}"#, "", "claude-model")
        .expect("claude parse");
    assert_eq!(parsed.text, "Draft text");
    assert!(matches!(
        claude.parse_output(Some(1), "", "policy_refusal: blocked", "claude-model"),
        Err(RouteError::Refusal { .. })
    ));

    // Grok: -p, --output-format json, --tools "", --disable-web-search, NO --no-auto-update.
    let grok = CliHarnessAdapter::new(CliHarnessKind::Grok, "grok");
    let inv = grok.build_invocation(&req);
    assert!(inv.args.contains(&"--disable-web-search".to_owned()));
    assert!(!inv.args.contains(&"--no-auto-update".to_owned()));
    let parsed = grok
        .parse_output(Some(0), r#"{"response":"Grok draft"}"#, "", "grok-model")
        .expect("grok parse");
    assert_eq!(parsed.text, "Grok draft");

    // Gemini: -p, --output-format json.
    let gemini = CliHarnessAdapter::new(CliHarnessKind::Gemini, "gemini");
    let inv = gemini.build_invocation(&req);
    assert!(inv.args.contains(&"--output-format".to_owned()));
    let parsed = gemini
        .parse_output(
            Some(0),
            r#"{"response":"Gemini draft"}"#,
            "",
            "gemini-model",
        )
        .expect("gemini parse");
    assert_eq!(parsed.text, "Gemini draft");
}

#[test]
fn cli_routes_probe_and_policy_gated_opt_in() {
    let (root, _data) = temp_dir("cli-routes");
    let dd = root.to_string_lossy().into_owned();
    let (url, handle) = start_mock_openai_server(vec![
        (
            200,
            r#"{"object":"list","data":[{"id":"local-model-1"}]}"#.into(),
        ),
        (
            200,
            r#"{"object":"list","data":[{"id":"local-model-1"}]}"#.into(),
        ),
    ]);

    let run = |args: &[&str]| -> (u8, String, String) {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let mut stdin = Cursor::new(Vec::<u8>::new());
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = cli::run(&owned, &mut stdin, &mut stdout, &mut stderr);
        (
            code,
            String::from_utf8_lossy(&stdout).into_owned(),
            String::from_utf8_lossy(&stderr).into_owned(),
        )
    };

    // 1. JSON probe against loopback mock.
    let (code, out, err) = run(&["--data-dir", &dd, "routes", "--json", "--local-url", &url]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("\"local-model-1\""));

    // 2. Enabling codex without --accept-policy prints policy notice and refuses.
    let (code, out, err) = run(&["--data-dir", &dd, "routes", "enable", "codex"]);
    assert_eq!(code, 2);
    assert!(out.contains("Policy notice"));
    assert!(err.contains("--accept-policy"));

    // 3. Enabling with --accept-policy succeeds, and disable turns it back off.
    let (code, out, _) = run(&[
        "--data-dir",
        &dd,
        "routes",
        "enable",
        "codex",
        "--accept-policy",
    ]);
    assert_eq!(code, 0);
    assert!(out.contains("now enabled"));

    let (code, out, _) = run(&["--data-dir", &dd, "routes", "--local-url", &url]);
    assert_eq!(code, 0);
    assert!(out.contains("local-openai"));

    let (code, out, _) = run(&["--data-dir", &dd, "routes", "disable", "codex"]);
    assert_eq!(code, 0);
    assert!(out.contains("now disabled"));

    handle.join().expect("server thread");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn retonr_live_conformance_when_installed() {
    let Some(retonr_bin) = find_in_path("retonr") else {
        // CI runner may not have retonr installed; unit tests in src/retonr.rs always test
        // the pinned JSON contract.
        return;
    };
    let adapter = RetonrAdapter::new(retonr_bin);
    let ver = adapter.version().expect("retonr version");
    assert_ne!(ver.product_version, "");
    assert!(
        ver.snapshot.starts_with("snapshot-") || ver.snapshot == "none",
        "unexpected retonr snapshot '{}' (pinned reference: {PINNED_RETONR_SNAPSHOT})",
        ver.snapshot
    );
    assert!(ver.local_only);

    let (root, _) = temp_dir("retonr-live");
    fs::create_dir_all(&root).expect("dir");
    let sample = root.join("draft.txt");
    let out_file = root.join("rewritten.txt");
    fs::write(
        &sample,
        "In today's fast-paced world, it is important to note that testing works.\n",
    )
    .expect("write sample");

    let inspect = adapter.inspect(&sample).expect("inspect");
    assert_eq!(inspect.encoding, "utf8");
    assert_ne!(inspect.statistical_watermark_notice, "");

    let lint = adapter.lint(&sample).expect("lint");
    assert!(lint.findings_count >= 1);

    let rewrite = adapter
        .rewrite(&sample, &out_file)
        .expect("rewrite outcome");
    assert!(matches!(
        rewrite,
        RetonrRewriteOutcome::PolicyRefusal { exit_code: 3, .. }
    ));
    assert!(
        !Path::new(&out_file).exists(),
        "refused rewrite must not write output"
    );

    let _ = fs::remove_dir_all(&root);
}
