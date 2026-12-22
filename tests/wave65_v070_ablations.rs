//! Wave 65 unified `v0.7.0` quantitative ablation suite covering Waves 61 through 64
//! alongside core v0.6/v0.7 verification primitives:
//! - Retrieval ablation: multi-topic Hybrid RRF (`k = 60`) + loopback `/v1/embeddings` Recall@1
//!   lift (`0/4 -> 4/4`) vs pure lexical BM25+ across conceptual paraphrase queries.
//! - Code safety static scanner: `0/5` false positives on clean scientific snippets (`FPR = 0.0`)
//!   and `5/5` catches on unsafe network/process/destructive primitives (`TPR = 1.0`).
//! - End-to-end deterministic grounding: Evidence Matrix contradiction detection, Coherence
//!   audit, `BibTeX`/`CSL-JSON` export, exact scientific math/SI conversion, and CSV OLS checks.

use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use homeworky::checks::{ExactRat, convert_si_quantity, eval_exact_arithmetic};
use homeworky::citations::{BibEntry, export_bibtex, export_csl_json};
use homeworky::code_verify::{
    CodeLanguage, CodeVerifyRequest, CodeVerifyStatus, DEFAULT_TIMEOUT_SECS, scan_code_safety,
    verify_code_source,
};
use homeworky::coherence::{CoherenceKind, audit_document_coherence};
use homeworky::data_checks::{analyze_table, parse_markdown_table};
use homeworky::embeddings::LocalOpenAiEmbeddingAdapter;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::passages::{retrieve_relevant_passages, retrieve_relevant_passages_hybrid};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::synthesis::{ConflictKind, build_evidence_matrix};

fn temp_dir(tag: &str) -> (PathBuf, DataDir) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!(
        "homeworky-wave65-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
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

fn read_http_body(stream: &mut std::net::TcpStream) -> String {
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
    let start = header_end.unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[start..]).into_owned()
}

fn concept_vector(text: &str) -> [f64; 4] {
    let l = text.to_ascii_lowercase();
    let t0 = if l.contains("sequestration") || l.contains("co2 capture") || l.contains("topsoil") {
        1.0
    } else {
        0.0
    };
    let t1 = if l.contains("stormwater")
        || l.contains("runoff")
        || l.contains("rain-garden")
        || l.contains("bioswale")
    {
        1.0
    } else {
        0.0
    };
    let t2 = if l.contains("phosphorylation") || l.contains("proton-gradient") {
        1.0
    } else {
        0.0
    };
    let t3 = if l.contains("thermohaline") || l.contains("abyssal") || l.contains("conveyor") {
        1.0
    } else {
        0.0
    };
    [t0, t1, t2, t3]
}

struct LoopbackTopicEmbedServer {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackTopicEmbedServer {
    fn start() -> Self {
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
                        let body = read_http_body(&mut stream);
                        let inputs: Vec<String> = homeworky::json::parse(&body)
                            .ok()
                            .and_then(|v| {
                                v.get_array("input").map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| x.as_str().map(str::to_owned))
                                        .collect()
                                })
                            })
                            .unwrap_or_default();
                        let rows: Vec<JsonValue> = inputs
                            .iter()
                            .enumerate()
                            .map(|(i, text)| {
                                let v = concept_vector(text);
                                JsonValue::Object(vec![
                                    ("index".into(), JsonValue::u64(i as u64)),
                                    (
                                        "embedding".into(),
                                        JsonValue::Array(
                                            v.into_iter().map(JsonValue::f64).collect(),
                                        ),
                                    ),
                                ])
                            })
                            .collect();
                        let resp_body =
                            JsonValue::Object(vec![("data".into(), JsonValue::Array(rows))])
                                .to_compact_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                            resp_body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        let _ = stream.shutdown(Shutdown::Write);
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
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackTopicEmbedServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn write_src(
    work_dir: &Path,
    sources_path: &Path,
    id: &str,
    rel: &str,
    text: &str,
) -> SourceRecord {
    let full = work_dir.join(rel);
    if let Some(p) = full.parent() {
        fs::create_dir_all(p).expect("mkdir parent");
    }
    fs::write(&full, text).expect("write src");
    let rec = SourceRecord {
        id: id.into(),
        kind: SourceKind::ProvidedReading,
        title: id.into(),
        url_or_citation: rel.into(),
        retrieved_at_epoch_secs: 1_700_000_000,
        route: "course-library".into(),
        excerpt: String::new(),
        stored_path: rel.into(),
    };
    append_source_record(sources_path, &rec).expect("append");
    rec
}

#[test]
fn ablation_hybrid_rrf_lifts_multi_topic_paraphrase_recall() {
    let (root, data) = temp_dir("rrf-ablation");
    let job = data.job("rrf-eval").expect("job");
    job.create_work_tree().expect("tree");

    let s1 = write_src(
        job.work_dir(),
        &job.sources_path(),
        "D1",
        "sources/d1.md",
        "# Parking Policy\nThe daytime hourly rate, method, index, and level fee increased downtown.",
    );
    let s2 = write_src(
        job.work_dir(),
        &job.sources_path(),
        "T1",
        "sources/t1.md",
        "# Pedology\nTerrestrial CO2 capture in loam topsoil binds organic carbon stably.",
    );
    let s3 = write_src(
        job.work_dir(),
        &job.sources_path(),
        "T2",
        "sources/t2.md",
        "# Hydrology\nPermeable rain-garden bioswale basins attenuate urban storm flooding.",
    );
    let s4 = write_src(
        job.work_dir(),
        &job.sources_path(),
        "T3",
        "sources/t3.md",
        "# Bioenergetics\nMitochondrial oxidative proton-gradient synthesis drives metabolic energy yield.",
    );
    let s5 = write_src(
        job.work_dir(),
        &job.sources_path(),
        "T4",
        "sources/t4.md",
        "# Oceanography\nAbyssal deep-water salinity conveyor circulation governs poleward heat flux.",
    );
    let sources = vec![s1, s2, s3, s4, s5];

    let queries = [
        ("soil carbon sequestration rate", "T1"),
        ("stormwater mitigation method", "T2"),
        ("cellular ATP phosphorylation index", "T3"),
        ("oceanic thermohaline overturning level", "T4"),
    ];

    let server = LoopbackTopicEmbedServer::start();
    let adapter =
        LocalOpenAiEmbeddingAdapter::from_url(&server.url, Duration::from_secs(3)).expect("adapt");

    let mut lex_hits = 0usize;
    let mut hyb_hits = 0usize;
    for (q, expected_id) in queries {
        let lex = retrieve_relevant_passages(job.work_dir(), &sources, q, 220, false);
        if lex.first().is_some_and(|p| p.source_id == expected_id) {
            lex_hits += 1;
        }
        let hyb = retrieve_relevant_passages_hybrid(
            job.work_dir(),
            &sources,
            q,
            400,
            false,
            Some((&adapter, "nomic-embed-text")),
        );
        assert!(hyb.used_embeddings);
        if hyb
            .passages
            .first()
            .is_some_and(|p| p.source_id == expected_id)
        {
            hyb_hits += 1;
        }
    }

    assert_eq!(lex_hits, 0, "distractor D1 captures bare lexical queries");
    assert_eq!(
        hyb_hits, 4,
        "Hybrid RRF should achieve 4/4 Recall@1 across paraphrase queries"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ablation_code_safety_scanner_zero_fp_and_full_tp() {
    let clean_samples = [
        (
            CodeLanguage::Python,
            "# import requests in comment\nimport math\nprint(math.factorial(6))\n",
        ),
        (
            CodeLanguage::Python,
            "vals = [i * i for i in range(1, 5)]\nprint(sum(vals))\n",
        ),
        (
            CodeLanguage::Node,
            "// child_process in comment\nconst xs = [2, 4, 6];\nconsole.log(xs.reduce((a, b) => a + b, 0));\n",
        ),
        (
            CodeLanguage::Rust,
            "// std::net in comment\nfn main() { let s: u32 = (1..=5).sum(); println!(\"{s}\"); }\n",
        ),
        (
            CodeLanguage::Rust,
            "fn main() { let v = 3_i32.pow(4); println!(\"{v}\"); }\n",
        ),
    ];
    for (lang, src) in clean_samples {
        assert_eq!(
            scan_code_safety(lang, src),
            Vec::<String>::new(),
            "unexpected false positive on clean {lang:?} snippet"
        );
    }

    let unsafe_samples = [
        (CodeLanguage::Python, "import socket\ns = socket.socket()\n"),
        (
            CodeLanguage::Python,
            "import subprocess\nsubprocess.run(['whoami'])\n",
        ),
        (
            CodeLanguage::Node,
            "const { exec } = require('child_process'); exec('id');\n",
        ),
        (
            CodeLanguage::Rust,
            "use std::net::TcpStream;\nfn main() {}\n",
        ),
        (
            CodeLanguage::Rust,
            "fn main() { let _ = std::process::Command::new(\"sh\"); }\n",
        ),
    ];
    for (lang, src) in unsafe_samples {
        let rep = verify_code_source(&CodeVerifyRequest {
            language: lang,
            source: src.into(),
            allow_execution: true,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
        assert_eq!(rep.status, CodeVerifyStatus::BlockedByStaticScan);
        assert_ne!(rep.static_warnings, Vec::<String>::new());
    }
}

#[test]
fn ablation_end_to_end_matrix_coherence_citations_math_and_ols() {
    let (root, data) = temp_dir("e2e-grounding");
    let profile = Profile {
        id: "p1".into(),
        name: "Sora".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "e2e-grounding".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.md".into(),
                content: "Report.\n1. Compare quartz silica density across dry and wet samples.\n"
                    .into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");

    let s1 = write_src(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S1",
        "sources/s1.md",
        "# Lab Manual 2024\nQuartz silica density is 2.65 g/cm^3 across dry core samples.\n",
    );
    let s2 = write_src(
        intake.layout.work_dir(),
        &intake.layout.sources_path(),
        "S2",
        "sources/s2.md",
        "# Counter Lab 2025\nQuartz silica density dropped to 2150 kg/m^3 after void saturation.\n",
    );
    let matrix = build_evidence_matrix(
        intake.layout.work_dir(),
        &intake.requirements,
        &[s1.clone(), s2.clone()],
    );
    assert!(matrix.rows.iter().any(|r| {
        r.conflicts
            .iter()
            .any(|c| c.kind == ConflictKind::NumericDivergence)
    }));

    let draft = "## Findings\n\nQuartz Silica Density (`QSD`) measured 2.65 g/cm^3 in dry cores [S1] versus 2100 kg/m^3 in wet voids [S2].\n";
    let coh = audit_document_coherence(draft);
    assert!(
        !coh.findings
            .iter()
            .any(|f| f.kind == CoherenceKind::UndefinedAcronym)
    );

    let entries = vec![
        BibEntry::from_source_record(&s1),
        BibEntry::from_source_record(&s2),
    ];
    let bib = export_bibtex(&entries);
    let csl = export_csl_json(&entries);
    assert!(bib.contains("@misc{"));
    assert_eq!(
        csl.as_array()
            .map_or(0, <[homeworky::json::JsonValue]>::len),
        2
    );

    assert_eq!(eval_exact_arithmetic("-2^2 + 3 * 4"), ExactRat::new(8, 1));
    assert_eq!(
        convert_si_quantity(ExactRat::new(265, 100).expect("rat"), "g/cm^3", "kg/m^3"),
        ExactRat::new(2650, 1)
    );

    let tbl = parse_markdown_table("| x | y |\n|---|---|\n| 1 | 5 |\n| 2 | 8 |\n| 3 | 11 |\n")
        .expect("md table");
    let analysis = analyze_table(&tbl, Some("x"), Some("y"));
    let reg = analysis.regression.expect("ols");
    assert!((reg.slope - 3.0).abs() < 1e-12);
    assert!((reg.intercept - 2.0).abs() < 1e-12);

    let _ = fs::remove_dir_all(&root);
}
