//! Integration tests for Wave 61 (Issue #30): opt-in loopback embeddings, RRF hybrid
//! retrieval over BM25+, disk embedding caching, and deterministic offline fallback.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use homeworky::embeddings::{
    EmbeddingAdapter, EmbeddingError, LocalOpenAiEmbeddingAdapter, RRF_DEFAULT_K,
    cosine_similarity, embed_query_and_chunks_cached, reciprocal_rank_fusion,
};
use homeworky::http::HttpError;
use homeworky::json::{JsonValue, parse as parse_json};
use homeworky::passages::{
    configured_local_embedder_for_work_dir, retrieve_relevant_passages,
    retrieve_relevant_passages_hybrid,
};
use homeworky::paths::DataDir;
use homeworky::retention::Config;
use homeworky::routes::BillingPool;
use homeworky::sources::{SourceKind, SourceRecord};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "homeworky-wave61-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp");
    dir
}

fn parse_content_length(headers: &str) -> usize {
    headers
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0)
}

fn read_http_request_body(stream: &mut std::net::TcpStream) -> String {
    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 2048];
    let mut header_end = None;
    let mut content_len = 0usize;
    while raw.len() < 128 * 1024 {
        let Ok(n) = stream.read(&mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        let end = match header_end {
            Some(e) => e,
            None => match raw.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(pos) => {
                    let e = pos + 4;
                    header_end = Some(e);
                    content_len = parse_content_length(&String::from_utf8_lossy(&raw[..pos]));
                    e
                }
                None => continue,
            },
        };
        if raw.len() >= end.saturating_add(content_len) {
            break;
        }
    }
    let body_start = header_end.unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[body_start..]).into_owned()
}

struct LoopbackEmbedStub {
    url: String,
    calls: Arc<Mutex<Vec<Vec<String>>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackEmbedStub {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&[String]) -> (&'static str, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let calls_bg = Arc::clone(&calls);
        let handler = Arc::new(handler);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let body_str = read_http_request_body(&mut stream);
                        let inputs: Vec<String> = parse_json(&body_str)
                            .ok()
                            .and_then(|v| {
                                v.get_array("input").map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| x.as_str().map(str::to_owned))
                                        .collect()
                                })
                            })
                            .unwrap_or_default();
                        if let Ok(mut g) = calls_bg.lock() {
                            g.push(inputs.clone());
                        }
                        let (status, resp_body) = handler(&inputs);
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                            resp_body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            url: format!("http://127.0.0.1:{port}"),
            calls,
            stop,
            handle: Some(handle),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.lock().map_or(0, |g| g.len())
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().map_or_else(|_| Vec::new(), |g| g.clone())
    }
}

impl Drop for LoopbackEmbedStub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn semantic_vector(text: &str) -> [f64; 3] {
    let lower = text.to_ascii_lowercase();
    let soil_carbon = if lower.contains("sequestration")
        || lower.contains("co2 capture")
        || lower.contains("loam topsoil")
        || lower.contains("humus")
    {
        1.0
    } else {
        0.0
    };
    let traffic_policy = if lower.contains("parking") || lower.contains("rate card") {
        1.0
    } else {
        0.0
    };
    [soil_carbon, traffic_policy, 0.1]
}

fn make_embed_response(inputs: &[String], reverse_indices: bool) -> String {
    let mut rows: Vec<JsonValue> = inputs
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let v = semantic_vector(text);
            JsonValue::Object(vec![
                ("object".into(), JsonValue::string("embedding")),
                ("index".into(), JsonValue::u64(i as u64)),
                (
                    "embedding".into(),
                    JsonValue::Array(v.into_iter().map(JsonValue::f64).collect()),
                ),
            ])
        })
        .collect();
    if reverse_indices {
        rows.reverse();
    }
    JsonValue::Object(vec![("data".into(), JsonValue::Array(rows))]).to_compact_string()
}

fn write_source(work_dir: &Path, id: &str, rel: &str, title: &str, text: &str) -> SourceRecord {
    let p = work_dir.join(rel);
    fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    fs::write(&p, text).expect("write src");
    SourceRecord {
        id: id.to_owned(),
        kind: SourceKind::ProvidedReading,
        title: title.to_owned(),
        url_or_citation: title.to_owned(),
        retrieved_at_epoch_secs: 1_700_000_000,
        route: "course-library".to_owned(),
        excerpt: String::new(),
        stored_path: rel.to_owned(),
    }
}

struct FakeHostedEmbedder;

impl EmbeddingAdapter for FakeHostedEmbedder {
    fn id(&self) -> &'static str {
        "fake-hosted"
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Metered
    }
    fn embed_texts(
        &self,
        _model: &str,
        _inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, EmbeddingError> {
        Ok(Vec::new())
    }
}

#[test]
fn cosine_and_rrf_rank_agreement_highest() {
    assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), None);
    let ortho = cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).expect("ortho");
    assert!(ortho.abs() < 1e-12);
    let fused = reciprocal_rank_fusion(&[vec![0, 1, 2], vec![1, 0, 2]], RRF_DEFAULT_K);
    assert_eq!(fused[0].0, 0);
    assert_eq!(fused[1].0, 1);
    assert_eq!(fused[2].0, 2);
}

#[test]
fn hybrid_rrf_lifts_paraphrase_retrieval_and_hits_disk_cache() {
    let root = temp_dir("hybrid-lift");
    let data = DataDir::new(&root);
    let job = data.job("soil-paraphrase").expect("job");
    job.create_work_tree().expect("tree");

    // Source S1 shares only generic word "rate"; Source S2 is a pure conceptual paraphrase of
    // "soil carbon sequestration rate" using "terrestrial CO2 capture in loam topsoil".
    let s1 = write_source(
        job.work_dir(),
        "S1",
        "sources/s1.md",
        "Parking Ordinance",
        "# Municipal Meters\nThe daytime hourly rate for downtown parking meters increased last spring.",
    );
    let s2 = write_source(
        job.work_dir(),
        "S2",
        "sources/s2.md",
        "Agronomy Field Study",
        "# Topsoil Organic Matter\nTerrestrial CO2 capture in loam topsoil adds steady humus biomass each autumn.",
    );
    let sources = vec![s1, s2];
    let query = "soil carbon sequestration rate";

    // Strict character budget picks only the top-ranked passage in Pass 1.
    let small_budget = 140;
    let lex_only = retrieve_relevant_passages(job.work_dir(), &sources, query, small_budget, false);
    assert_eq!(lex_only[0].source_id, "S1");

    let stub = LoopbackEmbedStub::start(|inputs| ("200 OK", make_embed_response(inputs, true)));
    let adapter = LocalOpenAiEmbeddingAdapter::from_url(&stub.url, Duration::from_secs(3))
        .expect("loopback adapter");

    // With hybrid RRF over BM25+ and dense cosine (including reversed server index sorting),
    // S2 (pure semantic paraphrase) rises to the top! Give enough budget for both or inspect top-1:
    let first = retrieve_relevant_passages_hybrid(
        job.work_dir(),
        &sources,
        query,
        360,
        false,
        Some((&adapter, "nomic-embed-text")),
    );
    assert!(first.used_embeddings);
    assert_eq!(first.fallback_reason, None);
    assert_eq!(first.cache_hits, 0);
    assert_eq!(first.cache_misses, 2);
    assert_eq!(first.passages[0].source_id, "S2");
    assert_eq!(stub.call_count(), 1);
    assert_eq!(stub.calls()[0].len(), 3); // query + 2 chunks
    assert!(
        job.work_dir()
            .join("research")
            .join("embeddings-cache.json")
            .is_file()
    );

    // Second retrieval reuses both cached passage vectors and sends ONLY the query text!
    let second = retrieve_relevant_passages_hybrid(
        job.work_dir(),
        &sources,
        query,
        360,
        false,
        Some((&adapter, "nomic-embed-text")),
    );
    assert!(second.used_embeddings);
    assert_eq!(second.cache_hits, 2);
    assert_eq!(second.cache_misses, 0);
    assert_eq!(second.passages[0].source_id, "S2");
    assert_eq!(stub.call_count(), 2);
    assert_eq!(stub.calls()[1], vec![query.to_owned()]);

    // Config wiring test: saving config.json activates configured_local_embedder_for_work_dir.
    let cfg = Config {
        local_endpoint: Some(stub.url.clone()),
        embedding_model: Some("nomic-embed-text".into()),
        ..Config::default()
    };
    cfg.save(&data).expect("save config");
    let resolved = configured_local_embedder_for_work_dir(job.work_dir()).expect("resolved");
    assert_eq!(resolved.1, "nomic-embed-text");
    assert_eq!(
        resolved.0.endpoint().host_label(),
        adapter.endpoint().host_label()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hybrid_retrieval_enforces_security_boundaries_and_falls_back_gracefully() {
    let root = temp_dir("hybrid-guards");
    let work_dir = root.join("work").join("fallback-job");
    fs::create_dir_all(&work_dir).expect("mkdir");

    // 1. Non-http schemes and non-loopback endpoints are strictly rejected before socket calls.
    assert!(matches!(
        LocalOpenAiEmbeddingAdapter::from_url("https://api.openai.com", Duration::from_secs(2)),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        LocalOpenAiEmbeddingAdapter::from_url("http://example.com", Duration::from_secs(2)),
        Err(HttpError::NonLoopback(_))
    ));

    // 2. Non-Local billing pool and unsafe model IDs are rejected.
    let hosted_err = embed_query_and_chunks_cached(
        &work_dir,
        &FakeHostedEmbedder,
        "nomic-embed-text",
        "q",
        &[("d1".into(), "chunk".into())],
    )
    .expect_err("must reject metered route");
    assert!(matches!(
        hosted_err,
        EmbeddingError::HostedRouteDisallowed(_)
    ));

    let local = LocalOpenAiEmbeddingAdapter::from_url("http://127.0.0.1:9", Duration::from_secs(1))
        .expect("adapter");
    let bad_model = embed_query_and_chunks_cached(
        &work_dir,
        &local,
        "--bad-flag",
        "q",
        &[("d1".into(), "chunk".into())],
    )
    .expect_err("must reject leading hyphen");
    assert!(matches!(bad_model, EmbeddingError::InvalidModel(_)));

    // 3. HTTP 500 or malformed JSON degrades cleanly to lexical BM25+ + MMR.
    let s1 = write_source(
        &work_dir,
        "S1",
        "sources/s1.md",
        "Soil Ecology",
        "# Retention\nSoil carbon sequestration increases organic biomass in pasture systems.",
    );
    let fail_stub =
        LoopbackEmbedStub::start(|_| ("500 Internal Server Error", "service down".into()));
    let fail_adapter =
        LocalOpenAiEmbeddingAdapter::from_url(&fail_stub.url, Duration::from_secs(2))
            .expect("adapter");
    let degraded = retrieve_relevant_passages_hybrid(
        &work_dir,
        &[s1],
        "soil carbon sequestration",
        500,
        false,
        Some((&fail_adapter, "nomic-embed-text")),
    );
    assert!(!degraded.used_embeddings);
    assert!(
        degraded
            .fallback_reason
            .as_deref()
            .is_some_and(|r| r.contains("500"))
    );
    assert_eq!(degraded.passages.len(), 1);
    assert_eq!(degraded.passages[0].source_id, "S1");

    // 4. Dimension mismatch payload also triggers deterministic BM25+ fallback.
    let dim_stub = LoopbackEmbedStub::start(|_| {
        (
            "200 OK",
            r#"{"data":[{"index":0,"embedding":[1.0,0.0]},{"index":1,"embedding":[1.0]}]}"#.into(),
        )
    });
    let dim_adapter = LocalOpenAiEmbeddingAdapter::from_url(&dim_stub.url, Duration::from_secs(2))
        .expect("adapter");
    let mismatch = retrieve_relevant_passages_hybrid(
        &work_dir,
        &[write_source(
            &work_dir,
            "S2",
            "sources/s2.md",
            "Biomass",
            "Carbon sequestration reduces net CO2 release.",
        )],
        "carbon sequestration",
        500,
        false,
        Some((&dim_adapter, "nomic-embed-text")),
    );
    assert!(!mismatch.used_embeddings);
    assert!(
        mismatch
            .fallback_reason
            .as_deref()
            .is_some_and(|r| r.contains("dimension"))
    );
    assert_eq!(mismatch.passages.len(), 1);

    // 5. Invalid non-string embedding_model in config.json returns clean metadata error.
    let bad_cfg =
        Config::from_json_str(r#"{"schema_version":1,"retention_days":180,"embedding_model":123}"#);
    assert!(bad_cfg.is_err());

    let _ = fs::remove_dir_all(&root);
}
