//! Security, spend-cap, refusal, and protocol tests for `homeworky-routes`.
//!
//! Uses only ephemeral local loopback mock servers (`127.0.0.1:0`), zero outbound calls,
//! and zero paid API spend.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::retention::Config;
use homeworky::routes::{ModelRequest, RouteAdapter, RouteError};
use homeworky_routes::{
    MeteredProvider, MeteredRouteAdapter, ModelPricing, known_reference_pricing, scrub_secret,
    validate_metered_endpoint,
};

struct LoopbackStub {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackStub {
    fn start(status: &'static str, body: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = vec![0u8; 8192];
                        let _ = stream.read(&mut buf);
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            url: format!("http://127.0.0.1:{port}/v1/chat/completions"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackStub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn enforces_opt_in_spend_caps_known_pricing_and_https_only_for_remote_hosts() {
    let pricing = ModelPricing {
        input_cents_per_1m: 100,
        output_cents_per_1m: 400,
    };

    // Disabled by default -> refused.
    let default_cfg = Config::default();
    let err = MeteredRouteAdapter::new(
        MeteredProvider::OpenRouter,
        &default_cfg,
        pricing,
        0,
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("disabled route must fail");
    assert!(err.contains("disabled"));

    // Opted in, missing spend caps -> refused.
    let mut cfg = Config {
        enabled_routes: vec!["openrouter".into()],
        ..Config::default()
    };
    let err = MeteredRouteAdapter::new(
        MeteredProvider::OpenRouter,
        &cfg,
        pricing,
        0,
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("missing caps must fail");
    assert!(err.contains("spend cap"));

    // Zero pricing -> blocked.
    cfg.paid_cap_per_run_cents = Some(50);
    cfg.paid_cap_per_week_cents = Some(200);
    let err = MeteredRouteAdapter::new(
        MeteredProvider::OpenRouter,
        &cfg,
        ModelPricing {
            input_cents_per_1m: 0,
            output_cents_per_1m: 100,
        },
        0,
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("unknown/zero pricing must fail");
    assert!(err.contains("pricing"));

    // Remote plaintext http:// -> forbidden.
    assert!(validate_metered_endpoint("http://api.openai.com/v1/chat/completions").is_err());
    assert!(validate_metered_endpoint("https://api.openai.com/v1/chat/completions").is_ok());
    assert!(validate_metered_endpoint("http://127.0.0.1:8080/v1/chat/completions").is_ok());

    // Unknown model pricing returns None.
    assert!(known_reference_pricing("unknown-vendor/mystery-99b").is_none());
    assert!(known_reference_pricing("openai/gpt-4o-mini").is_some());
}

#[test]
fn scrub_secret_redacts_keys_and_prefixes() {
    let raw = "upstream rejected sk-or-v1-abc123456 and secret-token-xyz in payload";
    let clean = scrub_secret(raw, "secret-token-xyz");
    assert!(!clean.contains("sk-or-v1-abc123456"));
    assert!(!clean.contains("secret-token-xyz"));
    assert!(clean.contains("[REDACTED]"));
}

#[test]
fn blocks_call_before_network_when_weekly_or_run_cap_would_be_exceeded() {
    let cfg = Config {
        enabled_routes: vec!["openai-api".into()],
        paid_cap_per_run_cents: Some(5),
        paid_cap_per_week_cents: Some(10),
        ..Config::default()
    };
    let pricing = ModelPricing {
        input_cents_per_1m: 500,
        output_cents_per_1m: 2_000,
    };
    let stub = LoopbackStub::start("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
    // Already spent 10c this week -> next call projecting >= 1c must fail BEFORE reading key/network.
    let adapter = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg,
        pricing,
        10,
        Some(&stub.url),
        Duration::from_secs(3),
    )
    .expect("construct adapter");

    let err = adapter
        .call(&ModelRequest {
            model: "gpt-4o".into(),
            system: "Write clearly.".into(),
            user: "Draft a paragraph.".into(),
            max_tokens: Some(1000),
            temperature: 0.2,
            json_schema: None,
        })
        .expect_err("must block on weekly cap");
    assert!(matches!(err, RouteError::QuotaExhausted { .. }));
    assert!(err.to_string().contains("spend cap"));
}

#[test]
fn parses_openai_and_anthropic_replies_and_surfaces_terminal_refusals() {
    let cfg = Config {
        enabled_routes: vec!["openai-api".into(), "anthropic-api".into()],
        paid_cap_per_run_cents: Some(50),
        paid_cap_per_week_cents: Some(200),
        ..Config::default()
    };
    let pricing = ModelPricing {
        input_cents_per_1m: 100,
        output_cents_per_1m: 400,
    };
    let req = ModelRequest {
        model: "gpt-4o-mini".into(),
        system: "sys".into(),
        user: "usr".into(),
        max_tokens: Some(100),
        temperature: 0.2,
        json_schema: None,
    };

    let oai = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg,
        pricing,
        0,
        None,
        Duration::from_secs(5),
    )
    .expect("oai");
    let ok = oai
        .parse_reply(
            200,
            r#"{"model":"gpt-4o-mini","choices":[{"message":{"content":"Draft text [S1]."},"finish_reason":"stop"}],"usage":{"prompt_tokens":50,"completion_tokens":20}}"#,
            &req,
            "sk-secret-test",
        )
        .expect("parse oai ok");
    assert_eq!(ok.text, "Draft text [S1].");
    assert_eq!(ok.prompt_tokens, Some(50));

    let ref_err = oai
        .parse_reply(
            200,
            r#"{"model":"gpt-4o-mini","choices":[{"message":{"content":"","refusal":"Cannot complete."},"finish_reason":"content_filter"}]}"#,
            &req,
            "sk-secret-test",
        )
        .expect_err("must refuse");
    assert!(matches!(ref_err, RouteError::Refusal { .. }));

    let ant = MeteredRouteAdapter::new(
        MeteredProvider::Anthropic,
        &cfg,
        pricing,
        0,
        None,
        Duration::from_secs(5),
    )
    .expect("ant");
    let ant_ok = ant
        .parse_reply(
            200,
            r#"{"model":"claude-sonnet-4","stop_reason":"end_turn","content":[{"type":"text","text":"Structured draft [S1]."}],"usage":{"input_tokens":60,"output_tokens":25}}"#,
            &req,
            "sk-ant-secret",
        )
        .expect("parse ant ok");
    assert_eq!(ant_ok.text, "Structured draft [S1].");
    assert_eq!(ant_ok.completion_tokens, Some(25));

    let ant_ref = ant
        .parse_reply(
            200,
            r#"{"model":"claude-sonnet-4","stop_reason":"refusal","content":[]}"#,
            &req,
            "sk-ant-secret",
        )
        .expect_err("must refuse");
    assert!(matches!(ant_ref, RouteError::Refusal { .. }));

    let rate = ant
        .parse_reply(429, "rate limit hit sk-ant-secret", &req, "sk-ant-secret")
        .expect_err("429");
    assert!(matches!(rate, RouteError::QuotaExhausted { .. }));
    assert!(!rate.to_string().contains("sk-ant-secret"));
}
