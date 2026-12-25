//! Wave 92 deterministic tests for zero-dependency native patterns distilled from
//! `distillr`, `deepr`, and `nemalo`:
//! 1. Fail-closed cloud-proxied local model refusal & `/api/tags` `remote_host` filtering.
//! 2. Automatic local wall-clock ETA derived from observed `work/*/ledger.jsonl` throughput.
//! 3. Canonical-origin & shingle echo corroboration detection (`detect_echo_corroboration`).
//! 4. Deterministic source-change blast radius (`trace_source_impact_paragraphs`).

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use homeworky::passages::{detect_echo_corroboration, trace_source_impact_paragraphs};
use homeworky::paths::DataDir;
use homeworky::planner::{
    CallOutcome, LedgerEntry, append_ledger_entry_with_meta, observe_local_throughput,
};
use homeworky::routes::{
    ChatMessage, ChatRequest, ChatRole, LocalOpenAiAdapter, ModelRequest, RouteAdapter,
    is_cloud_proxied_local_model, probe_local_openai,
};
use homeworky::sources::{SourceKind, SourceRecord};

fn tmp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-w92-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn local_route_refuses_cloud_proxied_models_and_filters_ollama_remote_tags() {
    assert!(is_cloud_proxied_local_model("deepseek-v3:cloud"));
    assert!(is_cloud_proxied_local_model("qwen3-coder-cloud"));
    assert!(!is_cloud_proxied_local_model("everyday:latest"));
    assert!(!is_cloud_proxied_local_model("gemma4:e4b"));

    // LocalOpenAiAdapter refuses cloud-proxied tags BEFORE touching the network.
    let adapter =
        LocalOpenAiAdapter::from_url("http://127.0.0.1:11434", Duration::from_secs(2)).unwrap();
    let err = adapter
        .call(&ModelRequest {
            system: "sys".into(),
            user: "hi".into(),
            model: "qwen3:cloud".into(),
            temperature: 0.2,
            max_tokens: Some(64),
            json_schema: None,
        })
        .unwrap_err();
    assert!(
        err.to_string().contains("cloud-proxied"),
        "expected cloud-proxied refusal, got: {err}"
    );
    let chat_err = adapter
        .call_chat(&ChatRequest {
            model: "llama4-cloud".into(),
            messages: vec![ChatMessage::text(ChatRole::User, "hi")],
            tools: Vec::new(),
            temperature: 0.2,
            max_tokens: Some(64),
        })
        .unwrap_err();
    assert!(chat_err.to_string().contains("cloud-proxied"));

    // Mock loopback server returning /v1/models (3 models) + /api/tags marking one `remote_host`.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.contains("GET /api/tags") {
                r#"{"models":[{"name":"everyday:latest"},{"name":"proxied-model:latest","remote_host":"https://ollama.com"}]}"#
            } else {
                r#"{"data":[{"id":"everyday:latest"},{"id":"deepseek:cloud"},{"id":"proxied-model:latest"}]}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let route = probe_local_openai(&format!("http://{addr}"), Duration::from_secs(3));
    handle.join().unwrap();
    assert_eq!(route.models, vec!["everyday:latest".to_owned()]);
    assert!(
        route.telemetry_note.contains("excluded 2 cloud-proxied"),
        "expected skipped cloud count in telemetry_note, got: {}",
        route.telemetry_note
    );
}

#[test]
fn observe_local_throughput_computes_wall_clock_stats_from_ledger() {
    let dir = tmp_dir("throughput");
    let data = DataDir::new(dir.join("data"));
    let job = data.job("prev-job").unwrap();
    fs::create_dir_all(job.work_dir()).unwrap();

    for (ms, ct) in [(10_000_u64, 100_u64), (20_000_u64, 200_u64)] {
        append_ledger_entry_with_meta(
            &job.ledger_path(),
            &LedgerEntry {
                timestamp_epoch_secs: 1_766_620_800,
                job_id: "prev-job".into(),
                stage: "harness".into(),
                route_id: "local-openai".into(),
                host: "127.0.0.1:11434".into(),
                model: "everyday:latest".into(),
                prompt_tokens: 1_500,
                completion_tokens: ct,
                observed_cost_cents: 0,
                outcome: CallOutcome::Ok,
            },
            Some(ms),
            Some("stop"),
        )
        .unwrap();
    }

    let stats = observe_local_throughput(&data, "everyday:latest").expect("observed stats");
    assert_eq!(stats.calls_observed, 2);
    assert_eq!(stats.avg_secs_per_call, 15);
    assert!((stats.tokens_per_sec - 10.0).abs() < 0.01);
    assert!(observe_local_throughput(&data, "unseen-model").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn echo_corroboration_and_source_impact_tracing_work_deterministically() {
    let dir = tmp_dir("echo-impact");
    let work = dir.join("work");
    fs::create_dir_all(work.join("research")).unwrap();

    let shared_prose = "Municipal green roofs lowered summer stormwater peak runoff by forty five to sixty five percent across monitored urban districts during heavy cloudburst storms in July.";
    fs::write(work.join("research/s1.txt"), shared_prose).unwrap();
    fs::write(work.join("research/s2.txt"), shared_prose).unwrap();
    fs::write(
        work.join("research/s3.txt"),
        "Unrelated study on deep-sea hydrothermal vents, chemosynthetic bacteria, and mineral chimneys along mid-ocean ridges (doi: 10.1038/s41586-026-0001).",
    )
    .unwrap();
    fs::write(
        work.join("research/s4.txt"),
        "Short commentary summarizing 10.1038/s41586-026-0001 on ocean chemistry.",
    )
    .unwrap();

    let sources = vec![
        SourceRecord {
            id: "S1".into(),
            kind: SourceKind::SavedWebEvidence,
            title: "City Stormwater Report".into(),
            url_or_citation: "https://www.example.org/stormwater?utm=abc".into(),
            retrieved_at_epoch_secs: 1_766_620_800,
            route: "saved-web".into(),
            excerpt: shared_prose.into(),
            stored_path: "research/s1.txt".into(),
        },
        SourceRecord {
            id: "S2".into(),
            kind: SourceKind::SavedWebEvidence,
            title: "Syndicated Copy".into(),
            url_or_citation: "http://example.org/stormwater/#section2".into(),
            retrieved_at_epoch_secs: 1_766_620_801,
            route: "saved-web".into(),
            excerpt: shared_prose.into(),
            stored_path: "research/s2.txt".into(),
        },
        SourceRecord {
            id: "S3".into(),
            kind: SourceKind::ProvidedReading,
            title: "Hydrothermal Study".into(),
            url_or_citation: "local-reading:s3.txt".into(),
            retrieved_at_epoch_secs: 1_766_620_802,
            route: "user-reading".into(),
            excerpt: "Hydrothermal vents.".into(),
            stored_path: "research/s3.txt".into(),
        },
        SourceRecord {
            id: "S4".into(),
            kind: SourceKind::ProvidedReading,
            title: "Commentary".into(),
            url_or_citation: "local-reading:s4.txt".into(),
            retrieved_at_epoch_secs: 1_766_620_803,
            route: "user-reading".into(),
            excerpt: "Commentary.".into(),
            stored_path: "research/s4.txt".into(),
        },
    ];

    let warnings = detect_echo_corroboration(&work, &sources);
    assert_eq!(
        warnings.len(),
        2,
        "expected URL echo + DOI echo, got: {warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.source_a == "S1"
            && w.source_b == "S2"
            && w.reason.contains("canonical URL"))
    );
    assert!(warnings.iter().any(|w| w.source_a == "S3"
        && w.source_b == "S4"
        && w.reason.contains("paper identifier")));

    // Deterministic retraction-impact blast radius.
    let draft = "\
# Report\n\n\
## Intro\n\n\
Green roofs reduce runoff [S1].\n\n\
Updated figures came from the secondary note [S2].\n\n\
## Ocean\n\n\
Vents support chemosynthesis [S3].\n\n\
Cross-check references both notes [S2] and [S3].\n";
    let impacted = trace_source_impact_paragraphs(draft, &["S2"]);
    let ids: Vec<&str> = impacted.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, vec!["P2", "P4"]);

    let _ = fs::remove_dir_all(&dir);
}
