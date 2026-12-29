//! Disposable synthetic loopback TLS 1.3 hybrid post-quantum qualification suite.
//!
//! Uses only ephemeral in-process loopback listeners (`127.0.0.1:0`) and
//! ephemeral `rcgen` X.509 certificates generated at test runtime. Zero live
//! network calls, zero paid spend, and zero checked-in private keys.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use homeworky::retention::Config;
use homeworky::routes::{ModelRequest, RouteError};
use homeworky_routes::tls::{classical_crypto_provider, hybrid_crypto_provider};
use homeworky_routes::{
    AuthenticationPosture, ConfidentialityPosture, MeteredProvider, MeteredRouteAdapter,
    ModelPricing, TlsCryptoBackend, resolve_full_route_adapter,
};
#[cfg(feature = "hybrid-pq")]
use homeworky_routes::{
    RFC10024_X25519MLKEM768_CODEPOINT, TlsKeyExchangePolicy, tls_capability_inventory,
};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType, date_time_ymd,
};
use rustls::crypto::CryptoProvider;
use rustls::{NamedGroup, ProtocolVersion, ServerConfig, ServerConnection, StreamOwned};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

const CANARY_SECRET_OPENAI: &str = "sk-proj-canary-pq-secret-987654321";
const CANARY_SECRET_ANTHROPIC: &str = "sk-ant-canary-pq-secret-123456789";
const CANARY_ASSIGNMENT_TEXT: &str =
    "ASSIGNMENT_CANARY_UNIQUE_TEXT_NEVER_LEAK_INTO_TLS_OR_ROUTE_DIAGNOSTICS_42";
const CANARY_SYSTEM_TEXT: &str = "SYSTEM_CANARY_UNIQUE_INSTRUCTIONS_NEVER_LEAK_INTO_DIAGNOSTICS_99";

struct SyntheticPki {
    ca_cert: CertificateDer<'static>,
    leaf_cert: CertificateDer<'static>,
    leaf_key: PrivateKeyDer<'static>,
}

fn generate_synthetic_pki(leaf_sans: Vec<SanType>) -> SyntheticPki {
    let mut ca_params = CertificateParams::new(Vec::new()).expect("ca params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "homeworky synthetic test CA");
    ca_params.key_usages.push(KeyUsagePurpose::DigitalSignature);
    ca_params.key_usages.push(KeyUsagePurpose::KeyCertSign);
    ca_params.key_usages.push(KeyUsagePurpose::CrlSign);
    ca_params.not_before = date_time_ymd(2020, 1, 1);
    ca_params.not_after = date_time_ymd(2040, 1, 1);

    let ca_key = KeyPair::generate().expect("ca key");
    let ca_cert = ca_params.self_signed(&ca_key).expect("self-signed ca");
    let issuer = Issuer::new(ca_params, ca_key);

    let mut leaf_params = CertificateParams::new(Vec::new()).expect("leaf params");
    leaf_params.subject_alt_names = leaf_sans;
    leaf_params
        .distinguished_name
        .push(DnType::CommonName, "homeworky synthetic loopback server");
    leaf_params.use_authority_key_identifier_extension = true;
    leaf_params
        .key_usages
        .push(KeyUsagePurpose::DigitalSignature);
    leaf_params
        .extended_key_usages
        .push(ExtendedKeyUsagePurpose::ServerAuth);
    leaf_params.not_before = date_time_ymd(2020, 1, 1);
    leaf_params.not_after = date_time_ymd(2040, 1, 1);

    let leaf_key = KeyPair::generate().expect("leaf key");
    let leaf_cert = leaf_params
        .signed_by(&leaf_key, &issuer)
        .expect("signed leaf");

    SyntheticPki {
        ca_cert: ca_cert.der().clone(),
        leaf_cert: leaf_cert.der().clone(),
        leaf_key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    }
}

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

fn drain_tls_http_request<R: Read>(stream: &mut R) -> usize {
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
    raw.len()
}

#[derive(Clone, Debug)]
struct ServerObservation {
    protocol_version: Option<ProtocolVersion>,
    negotiated_group: Option<NamedGroup>,
    received_http_bytes: usize,
}

struct SyntheticTlsServer {
    url: String,
    port: u16,
    stop: Arc<AtomicBool>,
    accepted_connections: Arc<AtomicUsize>,
    received_http_requests: Arc<AtomicUsize>,
    observations: Arc<Mutex<Vec<ServerObservation>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl SyntheticTlsServer {
    fn start(
        provider: CryptoProvider,
        versions: &[&'static rustls::SupportedProtocolVersion],
        leaf_cert: CertificateDer<'static>,
        leaf_key: PrivateKeyDer<'static>,
        raw_http_response: String,
    ) -> Self {
        let server_cfg = Arc::new(
            ServerConfig::builder_with_provider(Arc::new(provider))
                .with_protocol_versions(versions)
                .expect("server protocol versions")
                .with_no_client_auth()
                .with_single_cert(vec![leaf_cert], leaf_key)
                .expect("server cert"),
        );

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback tls");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("local addr").port();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let accepted_connections = Arc::new(AtomicUsize::new(0));
        let accepted_bg = Arc::clone(&accepted_connections);
        let received_http_requests = Arc::new(AtomicUsize::new(0));
        let http_bg = Arc::clone(&received_http_requests);
        let observations = Arc::new(Mutex::new(Vec::new()));
        let obs_bg = Arc::clone(&observations);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut tcp, _)) => {
                        accepted_bg.fetch_add(1, Ordering::AcqRel);
                        let _ = tcp.set_nonblocking(false);
                        let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = tcp.set_write_timeout(Some(Duration::from_secs(2)));

                        let Ok(mut conn) = ServerConnection::new(Arc::clone(&server_cfg)) else {
                            continue;
                        };
                        let handshake_ok = conn.complete_io(&mut tcp).is_ok();
                        let proto = conn.protocol_version();
                        let group = conn
                            .negotiated_key_exchange_group()
                            .map(rustls::crypto::SupportedKxGroup::name);

                        let mut received_http_bytes = 0usize;
                        let mut recorded = false;
                        if handshake_ok {
                            let mut tls = StreamOwned::new(conn, tcp);
                            let n = drain_tls_http_request(&mut tls);
                            if n > 0 {
                                received_http_bytes = n;
                                http_bg.fetch_add(1, Ordering::AcqRel);
                                if let Ok(mut guard) = obs_bg.lock() {
                                    guard.push(ServerObservation {
                                        protocol_version: proto,
                                        negotiated_group: group,
                                        received_http_bytes,
                                    });
                                    recorded = true;
                                }
                                let _ = tls.write_all(raw_http_response.as_bytes());
                                let _ = tls.flush();
                                tls.conn.send_close_notify();
                                let _ = tls.conn.complete_io(&mut tls.sock);
                                let _ = tls.sock.shutdown(std::net::Shutdown::Write);
                            }
                        }

                        if !recorded && let Ok(mut guard) = obs_bg.lock() {
                            guard.push(ServerObservation {
                                protocol_version: proto,
                                negotiated_group: group,
                                received_http_bytes,
                            });
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            url: format!("https://127.0.0.1:{port}/v1/chat/completions"),
            port,
            stop,
            accepted_connections,
            received_http_requests,
            observations,
            handle: Some(handle),
        }
    }

    fn accepted_count(&self) -> usize {
        self.accepted_connections.load(Ordering::Acquire)
    }

    fn received_http_count(&self) -> usize {
        self.received_http_requests.load(Ordering::Acquire)
    }

    fn observations(&self) -> Vec<ServerObservation> {
        self.observations.lock().map_or_default(|g| g.clone())
    }
}

impl Drop for SyntheticTlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn ok_openai_http_response() -> String {
    let body = r#"{"model":"gpt-4o-mini","choices":[{"message":{"content":"Synthetic loopback ok."},"finish_reason":"stop"}],"usage":{"prompt_tokens":100,"completion_tokens":20}}"#;
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn opted_in_config(route_id: &str, strict: bool) -> Config {
    Config {
        enabled_routes: vec![route_id.into()],
        strict_hybrid_tls_routes: if strict {
            vec![route_id.into()]
        } else {
            Vec::new()
        },
        paid_cap_per_run_cents: Some(50),
        paid_cap_per_week_cents: Some(500),
        ..Config::default()
    }
}

fn sample_pricing() -> ModelPricing {
    ModelPricing {
        input_cents_per_1m: 100,
        output_cents_per_1m: 400,
    }
}

fn canary_request() -> ModelRequest {
    ModelRequest {
        model: "gpt-4o-mini".into(),
        system: CANARY_SYSTEM_TEXT.into(),
        user: CANARY_ASSIGNMENT_TEXT.into(),
        max_tokens: Some(120),
        temperature: 0.2,
        json_schema: None,
    }
}

fn assert_no_canary_leaks(text: &str) {
    assert!(
        !text.contains(CANARY_SECRET_OPENAI),
        "OpenAI API key canary leaked into diagnostic text: {text}"
    );
    assert!(
        !text.contains(CANARY_SECRET_ANTHROPIC),
        "Anthropic API key canary leaked into diagnostic text: {text}"
    );
    assert!(
        !text.contains(CANARY_ASSIGNMENT_TEXT),
        "Assignment text canary leaked into diagnostic text: {text}"
    );
    assert!(
        !text.contains(CANARY_SYSTEM_TEXT),
        "System prompt canary leaked into diagnostic text: {text}"
    );
}

#[cfg(feature = "hybrid-pq")]
#[test]
fn hybrid_server_negotiates_rfc10024_x25519mlkem768_under_preferred_and_strict_policies() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let hybrid_provider = hybrid_crypto_provider().expect("hybrid provider enabled by default");
    let server = SyntheticTlsServer::start(
        hybrid_provider,
        &[&rustls::version::TLS13],
        pki.leaf_cert.clone(),
        pki.leaf_key.clone_key(),
        ok_openai_http_response(),
    );

    // 1. PreferredHybrid negotiates TLS 1.3 + X25519MLKEM768 (0x11EC).
    let cfg_pref = opted_in_config("openai-api", false);
    let adapter_pref = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_pref,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("preferred adapter")
    .with_custom_root_certs(vec![pki.ca_cert.clone()]);
    assert_eq!(
        adapter_pref.tls_policy(),
        TlsKeyExchangePolicy::PreferredHybrid
    );

    let reply_pref = adapter_pref
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect("preferred hybrid call ok");
    assert_eq!(reply_pref.text, "Synthetic loopback ok.");

    let rec_pref = adapter_pref
        .last_tls_negotiation()
        .expect("recorded preferred negotiation");
    assert!(rec_pref.negotiated_hybrid_x25519mlkem768());
    assert_eq!(rec_pref.protocol_version.as_deref(), Some("TLSv1.3"));
    assert_eq!(rec_pref.negotiated_group.as_deref(), Some("X25519MLKEM768"));
    assert_eq!(
        rec_pref.negotiated_group_codepoint,
        Some(RFC10024_X25519MLKEM768_CODEPOINT)
    );
    assert_eq!(
        rec_pref.confidentiality,
        ConfidentialityPosture::HybridPostQuantum
    );
    assert_eq!(
        rec_pref.authentication,
        AuthenticationPosture::ClassicalWebPki
    );
    assert!(!rec_pref.pq_identity_claimed);
    assert!(!rec_pref.nist_fips_validated);
    assert_no_canary_leaks(&rec_pref.to_json().to_pretty_string());

    // 2. StrictHybrid selected via Config.strict_hybrid_tls_routes succeeds against hybrid server.
    let cfg_strict = opted_in_config("openai-api", true);
    let adapter_strict = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_strict,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("strict adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);
    assert_eq!(
        adapter_strict.tls_policy(),
        TlsKeyExchangePolicy::StrictHybrid
    );

    let reply_strict = adapter_strict
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect("strict hybrid call ok");
    assert_eq!(reply_strict.text, "Synthetic loopback ok.");

    let rec_strict = adapter_strict
        .last_tls_negotiation()
        .expect("recorded strict negotiation");
    assert!(rec_strict.negotiated_hybrid_x25519mlkem768());
    assert_eq!(rec_strict.policy, TlsKeyExchangePolicy::StrictHybrid);
    assert_no_canary_leaks(&rec_strict.to_json().to_pretty_string());

    // Verify server side also observed actual TLS 1.3 + X25519MLKEM768 on both handshakes.
    let obs = server.observations();
    assert_eq!(obs.len(), 2);
    for o in obs {
        assert_eq!(o.protocol_version, Some(ProtocolVersion::TLSv1_3));
        assert_eq!(o.negotiated_group, Some(NamedGroup::X25519MLKEM768));
        assert!(o.received_http_bytes > 0);
    }
}

#[test]
fn classical_only_tls13_server_negotiates_classical_under_preferred_and_fails_closed_under_strict()
{
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let server = SyntheticTlsServer::start(
        classical_crypto_provider(),
        &[&rustls::version::TLS13],
        pki.leaf_cert.clone(),
        pki.leaf_key.clone_key(),
        ok_openai_http_response(),
    );

    // 1. PreferredHybrid succeeds on classical-only server and records ClassicalOnly (never hybrid).
    let cfg_pref = opted_in_config("openai-api", false);
    let adapter_pref = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_pref,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("preferred adapter")
    .with_custom_root_certs(vec![pki.ca_cert.clone()]);

    let reply = adapter_pref
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect("preferred allows classical TLS 1.3 peer");
    assert_eq!(reply.text, "Synthetic loopback ok.");
    let rec = adapter_pref
        .last_tls_negotiation()
        .expect("classical negotiation recorded");
    assert!(!rec.negotiated_hybrid_x25519mlkem768());
    assert_eq!(rec.protocol_version.as_deref(), Some("TLSv1.3"));
    // Verify client recorded the exact classical group actually negotiated with the server
    // (rustls 0.23 server ranks secp384r1 ahead of X25519 when both are enabled).
    let server_obs = server.observations();
    assert_eq!(server_obs.len(), 1);
    assert_eq!(
        server_obs[0].protocol_version,
        Some(ProtocolVersion::TLSv1_3)
    );
    assert!(server_obs[0].received_http_bytes > 0);
    let server_group = server_obs[0]
        .negotiated_group
        .expect("server observed classical group");
    assert_ne!(server_group, NamedGroup::X25519MLKEM768);
    assert_eq!(
        rec.negotiated_group_codepoint,
        Some(u16::from(server_group))
    );
    assert_eq!(rec.confidentiality, ConfidentialityPosture::ClassicalOnly);
    assert_eq!(rec.authentication, AuthenticationPosture::ClassicalWebPki);
    assert_no_canary_leaks(&rec.to_json().to_pretty_string());
    assert_eq!(server.received_http_count(), 1);

    // 2. StrictHybrid FAILS CLOSED against the classical-only server before any HTTP data is sent.
    let cfg_strict = opted_in_config("openai-api", true);
    let adapter_strict = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_strict,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("strict adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);

    let err = adapter_strict
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect_err("strict hybrid must refuse classical-only server");
    assert!(matches!(err, RouteError::Protocol(_)));
    assert_no_canary_leaks(&err.to_string());
    assert!(
        adapter_strict.last_tls_negotiation().is_none(),
        "failed handshake must not leave a stale or hybrid negotiation record"
    );
    // Server must NOT have received any second HTTP request (no API key or assignment text sent).
    assert_eq!(server.received_http_count(), 1);
}

#[test]
fn x25519_only_tls13_server_negotiates_x25519_and_records_classical_only() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let mut x25519_only_provider = classical_crypto_provider();
    x25519_only_provider.kx_groups = vec![rustls::crypto::ring::kx_group::X25519];
    let x25519_server = SyntheticTlsServer::start(
        x25519_only_provider,
        &[&rustls::version::TLS13],
        pki.leaf_cert,
        pki.leaf_key,
        ok_openai_http_response(),
    );
    let cfg_pref = opted_in_config("openai-api", false);
    let adapter_x25519 = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_pref,
        sample_pricing(),
        0,
        Some(&x25519_server.url),
        Duration::from_secs(5),
    )
    .expect("x25519 preferred adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);
    adapter_x25519
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect("preferred allows x25519-only TLS 1.3 peer");
    let rec_x25519 = adapter_x25519
        .last_tls_negotiation()
        .expect("x25519 negotiation recorded");
    assert_eq!(rec_x25519.protocol_version.as_deref(), Some("TLSv1.3"));
    assert_eq!(rec_x25519.negotiated_group.as_deref(), Some("X25519"));
    assert_eq!(rec_x25519.negotiated_group_codepoint, Some(0x001D));
    assert_eq!(
        rec_x25519.confidentiality,
        ConfidentialityPosture::ClassicalOnly
    );
    assert!(!rec_x25519.negotiated_hybrid_x25519mlkem768());
}

#[test]
fn tls12_only_server_is_refused_under_strict_hybrid_and_labeled_classical_under_preferred() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let server = SyntheticTlsServer::start(
        classical_crypto_provider(),
        &[&rustls::version::TLS12],
        pki.leaf_cert.clone(),
        pki.leaf_key.clone_key(),
        ok_openai_http_response(),
    );

    // StrictHybrid refuses TLS 1.2-only server before sending HTTP data.
    let cfg_strict = opted_in_config("openai-api", true);
    let adapter_strict = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_strict,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("strict adapter")
    .with_custom_root_certs(vec![pki.ca_cert.clone()]);

    let err = adapter_strict
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect_err("strict hybrid must refuse TLS 1.2-only server");
    assert!(matches!(err, RouteError::Protocol(_)));
    assert_no_canary_leaks(&err.to_string());
    assert_eq!(server.received_http_count(), 0);

    // PreferredHybrid permits classical TLS 1.2 and records TLSv1.2 + ClassicalOnly (never hybrid).
    let cfg_pref = opted_in_config("openai-api", false);
    let adapter_pref = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_pref,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("preferred adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);

    adapter_pref
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect("preferred allows classical TLS 1.2 peer");
    let rec = adapter_pref.last_tls_negotiation().expect("tls 1.2 record");
    assert_eq!(rec.protocol_version.as_deref(), Some("TLSv1.2"));
    assert!(!rec.negotiated_hybrid_x25519mlkem768());
    assert_eq!(rec.confidentiality, ConfidentialityPosture::ClassicalOnly);
    assert_no_canary_leaks(&rec.to_json().to_pretty_string());
}

#[test]
fn strict_hybrid_refuses_unavailable_backend_and_plaintext_before_any_socket_connect() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let server = SyntheticTlsServer::start(
        hybrid_crypto_provider().unwrap_or_else(|_| classical_crypto_provider()),
        &[&rustls::version::TLS13],
        pki.leaf_cert,
        pki.leaf_key,
        ok_openai_http_response(),
    );

    // 1. Classical-only backend under StrictHybrid refuses BEFORE opening a TCP connection.
    let cfg_strict = opted_in_config("openai-api", true);
    let adapter_unqualified = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_strict,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("construct adapter")
    .with_tls_backend(TlsCryptoBackend::RingClassicalOnly)
    .with_custom_root_certs(vec![pki.ca_cert]);

    let err = adapter_unqualified
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect_err("strict hybrid must refuse unqualified backend");
    let err_text = err.to_string();
    assert!(err_text.contains("strict hybrid TLS 1.3 refused"));
    assert!(err_text.contains("X25519MLKEM768"));
    assert_no_canary_leaks(&err_text);
    assert_eq!(
        server.accepted_count(),
        0,
        "unqualified backend must fail closed before opening any socket"
    );

    // 2. Plaintext http://127.0.0.1 under StrictHybrid also fails closed before connecting.
    let plaintext_url = format!("http://127.0.0.1:{}/v1/chat/completions", server.port);
    let adapter_plain = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg_strict,
        sample_pricing(),
        0,
        Some(&plaintext_url),
        Duration::from_secs(5),
    )
    .expect("construct plaintext adapter");

    let plain_err = adapter_plain
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect_err("strict hybrid must refuse plaintext loopback endpoint");
    assert!(plain_err.to_string().contains("must use https://"));
    assert_no_canary_leaks(&plain_err.to_string());
    assert_eq!(server.accepted_count(), 0);
}

#[test]
fn wrong_hostname_and_untrusted_certificates_are_rejected_under_preferred_and_strict() {
    // 1. Wrong hostname: signed by trusted CA, but SAN is wrong.example.test instead of 127.0.0.1.
    let wrong_name_pki = generate_synthetic_pki(vec![SanType::DnsName(
        "wrong.example.test".try_into().expect("dns"),
    )]);
    let wrong_name_server = SyntheticTlsServer::start(
        hybrid_crypto_provider().unwrap_or_else(|_| classical_crypto_provider()),
        &[&rustls::version::TLS13],
        wrong_name_pki.leaf_cert,
        wrong_name_pki.leaf_key,
        ok_openai_http_response(),
    );

    for strict in [false, true] {
        let cfg = opted_in_config("openai-api", strict);
        let adapter = MeteredRouteAdapter::new(
            MeteredProvider::OpenAi,
            &cfg,
            sample_pricing(),
            0,
            Some(&wrong_name_server.url),
            Duration::from_secs(5),
        )
        .expect("adapter")
        .with_custom_root_certs(vec![wrong_name_pki.ca_cert.clone()]);

        let err = adapter
            .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
            .expect_err("wrong hostname cert must be rejected");
        assert!(matches!(err, RouteError::Protocol(_)));
        assert_no_canary_leaks(&err.to_string());
    }
    assert_eq!(
        wrong_name_server.received_http_count(),
        0,
        "wrong hostname server must never receive HTTP request, API key, or assignment text"
    );

    // 2. Untrusted CA: valid SAN 127.0.0.1, but signed by a different CA not in client trust store.
    let server_pki =
        generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let unrelated_ca_pki =
        generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let untrusted_server = SyntheticTlsServer::start(
        hybrid_crypto_provider().unwrap_or_else(|_| classical_crypto_provider()),
        &[&rustls::version::TLS13],
        server_pki.leaf_cert,
        server_pki.leaf_key,
        ok_openai_http_response(),
    );

    for strict in [false, true] {
        let cfg = opted_in_config("openai-api", strict);
        let adapter = MeteredRouteAdapter::new(
            MeteredProvider::OpenAi,
            &cfg,
            sample_pricing(),
            0,
            Some(&untrusted_server.url),
            Duration::from_secs(5),
        )
        .expect("adapter")
        .with_custom_root_certs(vec![unrelated_ca_pki.ca_cert.clone()]);

        let err = adapter
            .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
            .expect_err("untrusted CA cert must be rejected");
        assert!(matches!(err, RouteError::Protocol(_)));
        assert_no_canary_leaks(&err.to_string());
    }
    assert_eq!(
        untrusted_server.received_http_count(),
        0,
        "untrusted CA server must never receive HTTP request, API key, or assignment text"
    );
}

#[cfg(feature = "hybrid-pq")]
#[test]
fn https_redirects_are_refused_without_following_or_leaking_credentials_or_prompt() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);

    // Secondary target server that must NEVER be contacted on redirect.
    let target_server = SyntheticTlsServer::start(
        hybrid_crypto_provider().expect("hybrid provider"),
        &[&rustls::version::TLS13],
        pki.leaf_cert.clone(),
        pki.leaf_key.clone_key(),
        ok_openai_http_response(),
    );

    let redirect_body = format!("redirecting {CANARY_SECRET_OPENAI} and {CANARY_ASSIGNMENT_TEXT}");
    let redirect_response = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{redirect_body}",
        target_server.url,
        redirect_body.len()
    );
    let redirect_server = SyntheticTlsServer::start(
        hybrid_crypto_provider().expect("hybrid provider"),
        &[&rustls::version::TLS13],
        pki.leaf_cert,
        pki.leaf_key,
        redirect_response,
    );

    let cfg = opted_in_config("openai-api", true);
    let adapter = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &cfg,
        sample_pricing(),
        0,
        Some(&redirect_server.url),
        Duration::from_secs(5),
    )
    .expect("strict adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);

    let err = adapter
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_OPENAI.into()))
        .expect_err("HTTP 307 redirect must be refused");
    let err_text = err.to_string();
    assert!(err_text.contains("307"));
    assert!(err_text.contains("redirect refused"));
    assert_no_canary_leaks(&err_text);
    assert_eq!(
        target_server.accepted_count(),
        0,
        "redirect target server must never receive a connection"
    );
}

#[cfg(feature = "hybrid-pq")]
#[test]
fn error_bodies_and_inventory_never_leak_credentials_or_assignment_text() {
    let pki = generate_synthetic_pki(vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))]);
    let echoed_error_body = format!(
        r#"{{"error":{{"message":"upstream failure echoing {CANARY_SECRET_ANTHROPIC} and {CANARY_ASSIGNMENT_TEXT} and {CANARY_SYSTEM_TEXT}"}}}}"#
    );
    let error_response = format!(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{echoed_error_body}",
        echoed_error_body.len()
    );
    let server = SyntheticTlsServer::start(
        hybrid_crypto_provider().expect("hybrid provider"),
        &[&rustls::version::TLS13],
        pki.leaf_cert,
        pki.leaf_key,
        error_response,
    );

    let cfg = opted_in_config("anthropic-api", true);
    let adapter = MeteredRouteAdapter::new(
        MeteredProvider::Anthropic,
        &cfg,
        sample_pricing(),
        0,
        Some(&server.url),
        Duration::from_secs(5),
    )
    .expect("anthropic strict adapter")
    .with_custom_root_certs(vec![pki.ca_cert]);

    let err = adapter
        .call_with_env_lookup(&canary_request(), |_| Some(CANARY_SECRET_ANTHROPIC.into()))
        .expect_err("HTTP 500 must fail");
    assert_no_canary_leaks(&err.to_string());

    let rec = adapter
        .last_tls_negotiation()
        .expect("TLS negotiation recorded even on HTTP 500");
    assert!(rec.negotiated_hybrid_x25519mlkem768());
    assert_no_canary_leaks(&rec.to_json().to_pretty_string());

    let inv = tls_capability_inventory();
    assert_no_canary_leaks(&inv.to_json().to_pretty_string());
    assert!(!inv.pq_certificate_identity_supported);
    assert!(!inv.nist_fips_validated);
    assert!(inv.core_http_loopback_only);
}

#[test]
fn strict_tls_config_never_enables_disabled_routes_or_bypasses_spend_caps() {
    // Setting strict_hybrid_tls_routes alone must NOT enable a disabled metered route.
    let disabled_cfg = Config {
        strict_hybrid_tls_routes: vec!["openai-api".into()],
        paid_cap_per_run_cents: Some(50),
        paid_cap_per_week_cents: Some(500),
        ..Config::default()
    };
    let err = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &disabled_cfg,
        sample_pricing(),
        0,
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("strict_hybrid_tls_routes must not enable disabled route");
    assert!(err.contains("disabled"));

    // Enabling the route with strict TLS still requires positive spend caps.
    let no_caps_cfg = Config {
        enabled_routes: vec!["openai-api".into()],
        strict_hybrid_tls_routes: vec!["openai-api".into()],
        ..Config::default()
    };
    let cap_err = MeteredRouteAdapter::new(
        MeteredProvider::OpenAi,
        &no_caps_cfg,
        sample_pricing(),
        0,
        None,
        Duration::from_secs(5),
    )
    .err()
    .expect("strict_hybrid_tls_routes must not bypass spend caps");
    assert!(cap_err.contains("spend cap"));

    // resolve_full_route_adapter still defaults to local-openai without enabling metered routes.
    let root = std::env::temp_dir().join(format!("homeworky-pq-resolve-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = homeworky::paths::DataDir::new(&root);
    assert!(
        resolve_full_route_adapter(
            "local-openai",
            &data,
            &Config::default(),
            Some("http://127.0.0.1:11434"),
            "llama3",
            None,
            Duration::from_secs(3),
        )
        .is_ok()
    );
    assert!(
        resolve_full_route_adapter(
            "openai-api",
            &data,
            &disabled_cfg,
            None,
            "gpt-4o-mini",
            None,
            Duration::from_secs(3),
        )
        .is_err()
    );
    let _ = std::fs::remove_dir_all(&root);
}
