//! Wave 69 integration tests: hardened static code safety scan, BibTeX comment/record
//! injection escaping, and deep `src/embeddings.rs` batch, cache, and strided pool coverage.

use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use homeworky::citations::{BibEntry, CitationStyleKind, export_bibtex, format_bibliography_entry};
use homeworky::code_verify::{CodeLanguage, scan_code_safety};
use homeworky::embeddings::{
    EmbeddingAdapter, EmbeddingCache, EmbeddingError, LocalOpenAiEmbeddingAdapter,
    embed_query_and_chunks_cached,
};
use homeworky::http::LoopbackEndpoint;
use homeworky::json::{JsonValue, parse as parse_json};
use homeworky::passages::retrieve_relevant_passages_hybrid;
use homeworky::routes::BillingPool;
use homeworky::sources::{SourceKind, SourceRecord};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("homeworky-w69-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

struct MockEmbedServer {
    url: String,
    requests: Arc<AtomicUsize>,
    batch_sizes: Arc<Mutex<Vec<usize>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockEmbedServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let requests = Arc::new(AtomicUsize::new(0));
        let req_bg = Arc::clone(&requests);
        let batch_sizes = Arc::new(Mutex::new(Vec::new()));
        let sizes_bg = Arc::clone(&batch_sizes);

        let handle = thread::spawn(move || {
            serve_loop(&listener, &stop_bg, &req_bg, &sizes_bg);
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            requests,
            batch_sizes,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockEmbedServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn serve_loop(
    listener: &TcpListener,
    stop: &AtomicBool,
    requests: &AtomicUsize,
    batch_sizes: &Mutex<Vec<usize>>,
) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                handle_request(&mut stream, requests, batch_sizes);
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
}

fn read_request_body(stream: &mut std::net::TcpStream) -> String {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    while raw.len() < 512 * 1024 {
        let n = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none()
            && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let head = String::from_utf8_lossy(&raw[..pos]);
            content_len = head
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            header_end = Some(pos + 4);
        }
        if let Some(end) = header_end
            && raw.len() >= end.saturating_add(content_len)
        {
            break;
        }
    }
    let start = header_end.unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[start..]).into_owned()
}

fn handle_request(
    stream: &mut std::net::TcpStream,
    requests: &AtomicUsize,
    batch_sizes: &Mutex<Vec<usize>>,
) {
    let body = read_request_body(stream);
    let parsed = parse_json(&body).expect("valid embed request json");
    let count = parsed.get_array("input").map_or(0, <[JsonValue]>::len);
    requests.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut guard) = batch_sizes.lock() {
        guard.push(count);
    }

    let rows: Vec<JsonValue> = (0..count)
        .map(|idx| {
            let v0 = (f64::from(u8::try_from(idx % 7).unwrap_or(0)) + 1.0) / 8.0;
            let vec_vals = vec![
                JsonValue::f64(v0),
                JsonValue::f64(0.5),
                JsonValue::f64(1.0 - v0),
            ];
            JsonValue::Object(vec![
                ("index".into(), JsonValue::u64(idx as u64)),
                ("embedding".into(), JsonValue::Array(vec_vals)),
            ])
        })
        .collect();
    let payload = JsonValue::Object(vec![("data".into(), JsonValue::Array(rows))]);
    let json_str = payload.to_compact_string();
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        json_str.len(),
        json_str
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

#[test]
fn code_safety_hardening_catches_bypasses_without_false_positives() {
    let clean_snippets = [
        (
            CodeLanguage::Rust,
            "/* http://example.com\n   std::net::TcpStream */\n// rm -rf /\nfn main() { let s: u32 = (1..=6).sum(); println!(\"{s}\"); }\n",
        ),
        (
            CodeLanguage::Python,
            "# https://example.com open('/etc/passwd')\nimport math\nprint(math.sqrt(25))\n",
        ),
        (
            CodeLanguage::Node,
            "/* require('node:fs') */\nconst n = [1, 2, 3].reduce((a, b) => a + b, 0);\nconsole.log(n);\n",
        ),
    ];
    for (lang, src) in clean_snippets {
        assert_eq!(
            scan_code_safety(lang, src),
            Vec::<String>::new(),
            "unexpected warning for {lang:?}: {src}"
        );
    }

    let unsafe_rust = [
        "/* safe */ std::net::TcpStream::connect(\"1.2.3.4:80\");",
        "let s = \"/*\";\nuse std::net::TcpStream;",
        "const S: &str = include_str!(\"/etc/passwd\");",
        "const B: &[u8] = include_bytes!(\"secret.bin\");",
        "const E: Option<&str> = option_env!(\"OPENAI_API_KEY\");",
        "const K: &str = env!(\"SECRET_TOKEN\");",
        "fn main() { let _ = std::fs::read_to_string(\"/etc/passwd\"); }",
        "fn main() { unsafe { std::hint::unreachable_unchecked(); } }",
    ];
    for src in unsafe_rust {
        assert_ne!(
            scan_code_safety(CodeLanguage::Rust, src),
            Vec::<String>::new(),
            "missed unsafe rust payload: {src}"
        );
    }

    let unsafe_py = [
        "import importlib\nimportlib.import_module('os')",
        "import ctypes\nctypes.CDLL(None)",
        "data = open('/etc/shadow').read()",
        "exec('print(1)')",
        "x = '# ok'; import socket",
    ];
    for src in unsafe_py {
        assert_ne!(
            scan_code_safety(CodeLanguage::Python, src),
            Vec::<String>::new(),
            "missed unsafe python payload: {src}"
        );
    }

    let unsafe_node = [
        "import fs from 'node:fs';",
        "const f = new Function('return process.env');",
        "console.log(process.env.SECRET);",
    ];
    for src in unsafe_node {
        assert_ne!(
            scan_code_safety(CodeLanguage::Node, src),
            Vec::<String>::new(),
            "missed unsafe node payload: {src}"
        );
    }
}

#[test]
fn bibtex_escape_blocks_comment_and_entry_injection() {
    let malicious = BibEntry {
        source_id: "S1%\n}".into(),
        cite_key: "good\n},\n@misc{evil,".into(),
        authors: vec!["Ada\tLovelace % injected\n}".into()],
        year: Some("2025%hide\n}".into()),
        title: "Yield 50% vs 100%\r\n}\n@misc{injected, title={pwn".into(),
        url_or_citation: "https://example.org/a%20b\n}\n@misc{url_pwn,".into(),
        container: Some("Journal".into()),
        accessed_epoch: 1_700_000_000,
    };

    let bib = export_bibtex(std::slice::from_ref(&malicious));
    let article_headers = bib.matches("@article{").count();
    let misc_headers = bib.matches("@misc{").count();
    assert_eq!(article_headers, 1, "unexpected headers in:\n{bib}");
    assert_eq!(misc_headers, 0, "record injection escaped into:\n{bib}");
    assert!(bib.contains("50\\% vs 100\\%"), "{bib}");
    assert!(bib.contains("https://example.org/a\\%20b"), "{bib}");
    assert!(!bib.contains('\r'), "{bib}");

    let formatted = format_bibliography_entry(&malicious, CitationStyleKind::Apa7, 1);
    assert!(formatted.contains("2025"));
}

#[test]
fn embeddings_cache_eviction_corrupt_recovery_and_error_display() {
    let dir = temp_dir("cache");
    let research_dir = dir.join("research");
    fs::create_dir_all(&research_dir).expect("mkdir research");
    fs::write(research_dir.join("embeddings-cache.json"), "{corrupt").expect("write corrupt");

    let empty = EmbeddingCache::load(&dir);
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);

    let mut cache = EmbeddingCache::default();
    cache.insert("m", "bad-nan", vec![f64::NAN, 1.0]);
    cache.insert("m", "bad-empty", Vec::new());
    assert!(cache.is_empty());

    for i in 0..1_030 {
        cache.insert("m", &format!("d-{i}"), vec![f64::from(i), 1.0]);
    }
    assert_eq!(cache.len(), 1_024);
    assert!(cache.get("m", "d-0").is_none());
    assert!(cache.get("m", "d-5").is_none());
    assert!(cache.get("m", "d-6").is_some());

    // Updating an existing entry replaces vector in place without changing len.
    cache.insert("m", "d-6", vec![42.0, 99.0]);
    assert_eq!(cache.len(), 1_024);
    assert_eq!(cache.get("m", "d-6"), Some(&[42.0, 99.0][..]));
    cache.save(&dir).expect("save cache");

    let reloaded = EmbeddingCache::load(&dir);
    assert_eq!(reloaded.len(), 1_024);
    assert_eq!(reloaded.get("m", "d-6"), Some(&[42.0, 99.0][..]));

    let http_err = LoopbackEndpoint::parse("https://evil.example").expect_err("non-loopback");
    let errs = [
        EmbeddingError::HostedRouteDisallowed("openai".into()),
        EmbeddingError::InvalidModel("bad model!".into()),
        EmbeddingError::from(http_err),
        EmbeddingError::Protocol("bad payload".into()),
        EmbeddingError::from(std::io::Error::other("disk")),
    ];
    for e in errs {
        assert_ne!(e.to_string(), "");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn embeddings_multi_batch_stale_dim_and_strided_pool_coverage() {
    let dir = temp_dir("batches");
    let server = MockEmbedServer::start();
    let adapter =
        LocalOpenAiEmbeddingAdapter::from_url(&server.url, Duration::from_secs(3)).expect("adapt");
    assert_eq!(
        format!("http://{}", adapter.endpoint().host_label()),
        server.url
    );
    assert_eq!(adapter.id(), "local-openai-embeddings");
    assert_eq!(adapter.billing(), BillingPool::Local);

    // 70 chunks + 1 query = 71 inputs -> splits across 2 HTTP batches (64, 7).
    let chunks: Vec<(String, String)> = (0..70)
        .map(|i| (format!("dig-{i}"), format!("passage body {i}")))
        .collect();
    let batch1 = embed_query_and_chunks_cached(&dir, &adapter, "nomic-embed", "query", &chunks)
        .expect("70-chunk embed");
    assert_eq!(batch1.chunk_vectors.len(), 70);
    assert_eq!(batch1.cache_hits, 0);
    assert_eq!(batch1.cache_misses, 70);
    assert_eq!(server.requests.load(Ordering::Acquire), 2);
    assert_eq!(*server.batch_sizes.lock().expect("lock sizes"), vec![64, 7]);

    // Inject a stale 2-dim vector for dig-0 on disk and verify automatic re-embedding to dim=3.
    let mut cache = EmbeddingCache::load(&dir);
    cache.insert("nomic-embed", "dig-0", vec![1.0, 2.0]);
    cache.save(&dir).expect("save stale");

    let batch2 = embed_query_and_chunks_cached(&dir, &adapter, "nomic-embed", "query", &chunks)
        .expect("reembed stale");
    assert_eq!(batch2.chunk_vectors[0].len(), 3);
    assert_eq!(batch2.cache_hits, 69);
    assert_eq!(batch2.cache_misses, 1);

    // Build a >260-passage corpus to exercise strided pool sampling in hybrid retrieval.
    let doc_dir = dir.join("sources");
    fs::create_dir_all(&doc_dir).expect("mkdir sources");
    let mut big_md = String::new();
    for i in 0..275 {
        let _ = writeln!(
            big_md,
            "# Section {i}\nSolar microgrid storage study section {i} measures grid stability.\n"
        );
    }
    fs::write(doc_dir.join("big.md"), &big_md).expect("write big.md");
    let sources = vec![SourceRecord {
        id: "S1".into(),
        kind: SourceKind::ProvidedReading,
        title: "Large Corpus".into(),
        url_or_citation: "sources/big.md".into(),
        retrieved_at_epoch_secs: 1_700_000_000,
        route: "local".into(),
        excerpt: String::new(),
        stored_path: "sources/big.md".into(),
    }];

    let before_reqs = server.requests.load(Ordering::Acquire);
    let outcome = retrieve_relevant_passages_hybrid(
        &dir,
        &sources,
        "solar microgrid storage",
        1_200,
        false,
        Some((&adapter, "nomic-embed")),
    );
    assert!(outcome.used_embeddings);
    assert_ne!(outcome.passages.len(), 0);
    assert!(server.requests.load(Ordering::Acquire) > before_reqs);

    let _ = fs::remove_dir_all(&dir);
}
