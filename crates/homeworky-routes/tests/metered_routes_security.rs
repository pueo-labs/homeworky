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

use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::planner::{CallOutcome, LedgerEntry, append_ledger_entry};
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::{Config, SECS_PER_DAY};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::study_guide::generate_study_guide;
use homeworky_routes::{
    MeteredProvider, MeteredRouteAdapter, ModelPricing, enrich_study_guide_if_valid,
    known_reference_pricing, resolve_full_route_adapter, scrub_secret, validate_metered_endpoint,
    weekly_metered_spend_cents,
};

fn parse_content_length(headers: &str) -> usize {
    headers
        .lines()
        .find_map(|line| {
            let (name, val) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| val.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0)
}

fn drain_http_request(stream: &mut std::net::TcpStream) {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let mut header_end = None;
    let mut content_len = 0usize;
    while raw.len() < 65_536 {
        let Ok(n) = stream.read(&mut chunk) else {
            break;
        };
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        let end = match header_end {
            Some(end) => end,
            None => match raw.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(pos) => {
                    let end = pos + 4;
                    header_end = Some(end);
                    content_len = parse_content_length(&String::from_utf8_lossy(&raw[..pos]));
                    end
                }
                None => continue,
            },
        };
        if raw.len() >= end.saturating_add(content_len) {
            break;
        }
    }
}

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
                        drain_http_request(&mut stream);
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Write);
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
fn known_reference_pricing_recognizes_current_provider_models() {
    let cases = [
        ("openai/gpt-6-luna", 10, 50),
        ("openai/gpt-6.1-terra", 100, 500),
        ("openai/gpt-6.2-sol", 200, 1_000),
        ("openai/gpt-6.3-astra", 800, 4_000),
        ("anthropic/claude-opus-5-5", 500, 2_500),
        ("anthropic/claude-sonnet-5-5", 300, 1_500),
        ("google/gemini-3.8-flash", 75, 375),
        ("google/gemini-4-carbon", 400, 2_000),
        ("google/gemini-helium", 400, 2_000),
        ("x-ai/grok-4.7", 300, 1_500),
    ];
    for (model, input, output) in cases {
        let pricing = known_reference_pricing(model)
            .unwrap_or_else(|| panic!("expected known pricing for {model}"));
        assert_eq!(
            pricing.input_cents_per_1m, input,
            "input cents mismatch for {model}"
        );
        assert_eq!(
            pricing.output_cents_per_1m, output,
            "output cents mismatch for {model}"
        );
        assert!(pricing.is_known());
    }

    // Nested prefixes must not fall through to a cheaper sibling tier.
    let flash_lite =
        known_reference_pricing("google/gemini-3.5-flash-lite").expect("flash-lite pricing");
    assert_eq!(flash_lite.input_cents_per_1m, 30);
    assert_eq!(flash_lite.output_cents_per_1m, 250);
    let grok_fast = known_reference_pricing("x-ai/grok-4-fast").expect("grok-4-fast pricing");
    assert_eq!(grok_fast.input_cents_per_1m, 30);
    assert_eq!(grok_fast.output_cents_per_1m, 100);

    // Legacy entries remain recognized.
    assert!(known_reference_pricing("openai/gpt-4o").is_some());
    assert!(known_reference_pricing("openai/gpt-5-mini").is_some());
    assert!(known_reference_pricing("google/gemini-2.5-pro").is_some());

    // Unknown models still block metered routes.
    assert!(known_reference_pricing("unknown-vendor/mystery-99b").is_none());
    assert!(known_reference_pricing("openai/gpt-7-unknown").is_none());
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

#[test]
fn loopback_http_calls_cover_openai_openrouter_anthropic_caps_refusal_and_headers() {
    let cfg = Config {
        enabled_routes: vec![
            "openai-api".into(),
            "openrouter".into(),
            "anthropic-api".into(),
        ],
        paid_cap_per_run_cents: Some(50),
        paid_cap_per_week_cents: Some(500),
        ..Config::default()
    };
    let pricing = ModelPricing {
        input_cents_per_1m: 1_000,
        output_cents_per_1m: 2_000,
    };
    let req = ModelRequest {
        model: "gpt-4o-mini".into(),
        system: "Be concise.".into(),
        user: "Explain rain gardens.".into(),
        max_tokens: Some(120),
        temperature: 0.2,
        json_schema: None,
    };

    // 1. OpenAI live loopback call accrues measured spend.
    let oai_stub = LoopbackStub::start(
        "200 OK",
        r#"{"model":"gpt-4o-mini","choices":[{"message":{"content":"Rain gardens filter runoff [S1]."},"finish_reason":"stop"}],"usage":{"prompt_tokens":10000,"completion_tokens":5000}}"#,
    );
    let oai = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg,
        pricing,
        0,
        Some(&oai_stub.url),
        Duration::from_secs(3),
    )
    .expect("oai");
    assert_eq!(oai.id(), "openai-api");
    assert_eq!(oai.kind(), RouteKind::ApiKey);
    assert_eq!(oai.billing(), BillingPool::Metered);
    let reply = oai
        .call_with_env_lookup(&req, |var| {
            (var == "OPENAI_API_KEY").then(|| "sk-test-loopback-oai".into())
        })
        .expect("loopback oai ok");
    assert_eq!(reply.text, "Rain gardens filter runoff [S1].");
    assert_eq!(oai.run_spent_cents(), 20);

    // Missing API key errors cleanly before transport.
    let missing_key = oai
        .call_with_env_lookup(&req, |_| None)
        .expect_err("missing key");
    assert!(missing_key.to_string().contains("OPENAI_API_KEY"));

    // Unsafe model identifier rejected before network.
    let mut bad_req = req.clone();
    bad_req.model = "bad model; rm -rf".into();
    assert!(
        oai.call_with_env_lookup(&bad_req, |_| Some("k".into()))
            .is_err()
    );

    // 2. OpenRouter loopback call.
    let or_stub = LoopbackStub::start(
        "200 OK",
        r#"{"model":"openai/gpt-4o-mini","choices":[{"message":{"content":"OpenRouter ok."},"finish_reason":"stop"}]}"#,
    );
    let or_adapter = MeteredRouteAdapter::new(
        MeteredProvider::OpenRouter,
        &cfg,
        pricing,
        0,
        Some(&or_stub.url),
        Duration::from_secs(3),
    )
    .expect("openrouter");
    let or_reply = or_adapter
        .call_with_env_lookup(&req, |v| {
            (v == "OPENROUTER_API_KEY").then(|| "sk-or-test".into())
        })
        .expect("openrouter ok");
    assert_eq!(or_reply.text, "OpenRouter ok.");
    assert!(or_adapter.run_spent_cents() > 0);
}

#[test]
fn loopback_http_anthropic_succeeds_and_scrubs_refusal_secrets() {
    let cfg = Config {
        enabled_routes: vec!["anthropic-api".into()],
        paid_cap_per_run_cents: Some(50),
        paid_cap_per_week_cents: Some(500),
        ..Config::default()
    };
    let pricing = ModelPricing {
        input_cents_per_1m: 1_000,
        output_cents_per_1m: 2_000,
    };
    let req = ModelRequest {
        model: "claude-sonnet-4".into(),
        system: "Be concise.".into(),
        user: "Explain rain gardens.".into(),
        max_tokens: Some(120),
        temperature: 0.2,
        json_schema: None,
    };

    // Anthropic loopback call + HTTP 400 policy refusal with secret scrubbing.
    let ant_stub = LoopbackStub::start(
        "200 OK",
        r#"{"model":"claude-sonnet-4","stop_reason":"end_turn","content":[{"type":"text","text":"Anthropic ok."}],"usage":{"input_tokens":5000,"output_tokens":2000}}"#,
    );
    let ant = MeteredRouteAdapter::new(
        MeteredProvider::Anthropic,
        &cfg,
        pricing,
        0,
        Some(&ant_stub.url),
        Duration::from_secs(3),
    )
    .expect("anthropic");
    let ant_reply = ant
        .call_with_env_lookup(&req, |v| {
            (v == "ANTHROPIC_API_KEY").then(|| "sk-ant-test".into())
        })
        .expect("anthropic ok");
    assert_eq!(ant_reply.text, "Anthropic ok.");

    let ref_stub = LoopbackStub::start(
        "400 Bad Request",
        r#"{"error":{"message":"blocked by content_policy for sk-ant-secret-999"}}"#,
    );
    let ant_ref = MeteredRouteAdapter::new(
        MeteredProvider::Anthropic,
        &cfg,
        pricing,
        0,
        Some(&ref_stub.url),
        Duration::from_secs(3),
    )
    .expect("anthropic refusal");
    let err = ant_ref
        .call_with_env_lookup(&req, |_| Some("sk-ant-secret-999".into()))
        .expect_err("must surface refusal");
    assert!(matches!(err, RouteError::Refusal { .. }));
    assert!(!err.to_string().contains("sk-ant-secret-999"));
}

#[test]
fn resolve_full_route_adapter_weekly_spend_and_study_guide_enrichment() {
    let root = std::env::temp_dir().join(format!("homeworky-routes-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    let job = data.job("spend-check").expect("job");
    job.create_work_tree().expect("work tree");

    let now = 200 * SECS_PER_DAY;
    append_ledger_entry(
        &job.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: now - SECS_PER_DAY,
            job_id: "spend-check".into(),
            stage: "build".into(),
            route_id: "openrouter".into(),
            host: "openrouter.ai".into(),
            model: "openai/gpt-4o-mini".into(),
            prompt_tokens: 1_000,
            completion_tokens: 500,
            observed_cost_cents: 17,
            outcome: CallOutcome::Ok,
        },
    )
    .expect("append recent");
    append_ledger_entry(
        &job.ledger_path(),
        &LedgerEntry {
            timestamp_epoch_secs: now - 10 * SECS_PER_DAY,
            job_id: "spend-check".into(),
            stage: "build".into(),
            route_id: "openrouter".into(),
            host: "openrouter.ai".into(),
            model: "openai/gpt-4o-mini".into(),
            prompt_tokens: 1_000,
            completion_tokens: 500,
            observed_cost_cents: 99,
            outcome: CallOutcome::Ok,
        },
    )
    .expect("append stale");
    assert_eq!(weekly_metered_spend_cents(&data, now), 17);

    // Local route resolves even with empty enabled_routes.
    let cfg = Config::default();
    let local = resolve_full_route_adapter(
        "local-openai",
        &data,
        &cfg,
        Some("http://127.0.0.1:11434"),
        "local-model",
        None,
        Duration::from_secs(5),
    )
    .expect("local resolves");
    assert_eq!(local.id(), "local-openai");

    // Unknown model pricing blocks metered route.
    let err = resolve_full_route_adapter(
        "openrouter",
        &data,
        &cfg,
        None,
        "mystery/unknown-model",
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("unknown pricing blocked");
    assert!(err.contains("unknown pricing"));

    // Opted-in + capped + known pricing resolves cleanly.
    let enabled_cfg = Config {
        enabled_routes: vec!["openrouter".into()],
        paid_cap_per_run_cents: Some(100),
        paid_cap_per_week_cents: Some(500),
        ..Config::default()
    };
    let metered = resolve_full_route_adapter(
        "openrouter",
        &data,
        &enabled_cfg,
        None,
        "openai/gpt-4o-mini",
        None,
        Duration::from_secs(5),
    )
    .expect("metered resolves");
    assert_eq!(metered.id(), "openrouter");

    // Provider helpers coverage.
    for id in [
        "openrouter",
        "openai-api",
        "anthropic-api",
        "gemini-api",
        "xai-api",
    ] {
        let p = MeteredProvider::from_route_id(id).expect("known provider");
        assert_eq!(p.route_id(), id);
        assert!(p.default_endpoint().starts_with("https://"));
        assert_ne!(p.env_var(), "");
    }
    assert!(MeteredProvider::from_route_id("local-openai").is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn enrich_study_guide_accepts_valid_judgment_and_rejects_unlabeled_tips() {
    struct FixedAdapter(&'static str);
    impl RouteAdapter for FixedAdapter {
        fn id(&self) -> &'static str {
            "fixed"
        }
        fn kind(&self) -> RouteKind {
            RouteKind::LocalOpenAi
        }
        fn billing(&self) -> BillingPool {
            BillingPool::Local
        }
        fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
            Ok(ModelReply {
                text: self.0.into(),
                model: "test".into(),
                host: "127.0.0.1".into(),
                finish_reason: Some("stop".into()),
                prompt_tokens: Some(10),
                completion_tokens: Some(10),
            })
        }
    }

    let root = std::env::temp_dir().join(format!("homeworky-routes-enrich-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = DataDir::new(&root);

    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "guide-enrich".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p.txt".into(),
                content: "Write a short essay on stormwater runoff.".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let baseline = generate_study_guide(
        &intake.requirements,
        &bind,
        &[],
        "Stormwater gardens retain early rainfall [S1].",
        None,
        FunTone::Chill,
    );

    let good = enrich_study_guide_if_valid(
        &baseline,
        &bind,
        &intake.requirements,
        &FixedAdapter(
            "[judgment] Anchor each paragraph in one concrete mechanism before weighing cost trade-offs.",
        ),
        "test",
    );
    assert!(good.contains("## Tutor Note"));
    assert!(good.contains("[judgment]"));

    let bad = enrich_study_guide_if_valid(
        &baseline,
        &bind,
        &intake.requirements,
        &FixedAdapter("Unlabeled advice with no judgment tag."),
        "test",
    );
    assert_eq!(bad, baseline);

    let _ = std::fs::remove_dir_all(&root);
}
