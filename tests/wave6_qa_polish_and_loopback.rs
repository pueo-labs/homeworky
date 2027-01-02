//! Wave 6 exit tests (Stages 5 to 8: Refine, Loop, QA, Polish) and
//! loopback-only CI acceptance test:
//! - Planted gaps are found and closed within loop budget
//! - Polish diff guard rejects planted fact/number, quote, and citation changes
//! - Planted stock opener is flagged as editorial lint
//! - Planted critique is applied or listed in `qa-report.json` (never a predicted grade)
//! - Full fixture job completes against ONLY a loopback OpenAI-compatible server with
//!   zero external network; `receipt.json` records host and model for every call
//! - Planted refusal is a logged terminal end state with no automatic reroute

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::drafting::{DraftError, WriterRoute, run_build_stage, run_outline_stage};
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::json;
use homeworky::paths::DataDir;
use homeworky::planner::read_ledger;
use homeworky::profile::{CivilDate, EducationLevel, Profile};
use homeworky::qa::{
    detect_stock_phrasing, run_loop_stage, run_polish_stage, run_qa_stage, run_refine_stage,
    verify_polish_diff_guard, write_receipt,
};
use homeworky::routes::{
    BillingPool, LocalOpenAiAdapter, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{
    ProvidedReading, ResearchRequest, SourceKind, SourceRecord, append_source_record,
    run_research_stage,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

type RouteHandler = Box<dyn Fn(&ModelRequest) -> Result<String, RouteError> + Send + Sync>;

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w6-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

fn quick_intake(data: &DataDir, job_id: &str, content: &str) -> IntakeResult {
    let profile = Profile {
        id: "student10".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("World History".into()),
        ..Profile::default()
    };
    run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt".into(),
                content: content.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake")
}

struct FnRoute {
    id: &'static str,
    f: RouteHandler,
}

impl RouteAdapter for FnRoute {
    fn id(&self) -> &'static str {
        self.id
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let text = (self.f)(req)?;
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(100),
            completion_tokens: Some(90),
            finish_reason: Some("stop".into()),
        })
    }
}

fn start_loopback_server() -> (u16, Arc<AtomicUsize>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let call_count = Arc::new(AtomicUsize::new(0));
    let count_clone = Arc::clone(&call_count);
    let handle = thread::spawn(move || {
        // 16 requests, and one question about the model.
        for _ in 0..17 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 16384];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]);
            if req_text.contains("STOP_SERVER") {
                break;
            }
            // Like a server that is not Ollama, it has no page about the model.
            if req_text.starts_with("POST /api/show") {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            count_clone.fetch_add(1, Ordering::Relaxed);

            let body = if req_text.contains("PLANTED_REFUSAL_TRIGGER") {
                r#"{"model":"local-test-model","choices":[{"message":{"role":"assistant","content":null,"refusal":"policy block"},"finish_reason":"stop"}]}"#.to_owned()
            } else if req_text.contains("Plan a structured Markdown outline") {
                r##"{"model":"local-test-model","choices":[{"message":{"role":"assistant","content":"# Outline\n\n## Introduction\n- Coal thesis [T1]\n"},"finish_reason":"stop"}],"usage":{"prompt_tokens":80,"completion_tokens":40}}"##.to_owned()
            } else {
                r##"{"model":"local-test-model","choices":[{"message":{"role":"assistant","content":"# Coal Essay\n\n## Introduction\n\nIn 1780, coal near canals lowered transport costs [S1].\n"},"finish_reason":"stop"}],"usage":{"prompt_tokens":90,"completion_tokens":50}}"##.to_owned()
            };

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
        }
    });
    (port, call_count, handle)
}

#[test]
fn polish_diff_guard_rejects_fact_quote_and_citation_changes() {
    let before =
        "In 1780, barges moved 30 tons per horse [S1], as noted in \"cheap coal moved fast\".";
    let good_after = "By 1780, canal barges carried 30 tons per horse [S1], supporting \"cheap coal moved fast\".";
    assert_eq!(verify_polish_diff_guard(before, good_after).len(), 0);

    let bad_num =
        "In 1795, barges moved 30 tons per horse [S1], as noted in \"cheap coal moved fast\".";
    assert!(
        verify_polish_diff_guard(before, bad_num)
            .iter()
            .any(|v| v.contains("numeric/date facts"))
    );

    let bad_quote = "In 1780, barges moved 30 tons per horse [S1], as noted in \"expensive coal moved slowly\".";
    assert!(
        verify_polish_diff_guard(before, bad_quote)
            .iter()
            .any(|v| v.contains("quoted text"))
    );

    let bad_cite =
        "In 1780, barges moved 30 tons per horse, as noted in \"cheap coal moved fast\".";
    assert!(
        verify_polish_diff_guard(before, bad_cite)
            .iter()
            .any(|v| v.contains("citation tags"))
    );

    let hits = detect_stock_phrasing("In today's fast-paced world, delve into history.");
    assert!(hits.contains(&"in today's fast-paced world".to_owned()));
    assert!(hits.contains(&"delve into".to_owned()));
}

#[test]
fn refine_loop_qa_and_polish_close_gaps_and_reject_fact_mutation() {
    let (root, data) = temp_dir("stages-5-8");
    let intake = quick_intake(
        &data,
        "qa-job",
        "# Steam Essay\nWrite an essay.\nRequired sections: Introduction, Analysis\n1. Explain coal.\n| Criterion | Weight | Description |\n| --- | --- | --- |\n| Analysis | 50% | Explains coal impact |\n",
    );

    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Coal Ledger".into(),
            url_or_citation: "coal.txt".into(),
            retrieved_at_epoch_secs: 1_700_000_000,
            route: "user-reading".into(),
            excerpt: "In 1780 coal output doubled.".into(),
            stored_path: "research/reading-01.md".into(),
        },
    )
    .expect("source");

    let draft_path = intake.layout.draft_dir().join("full-draft.md");
    fs::write(
        &draft_path,
        "# Steam Essay\n\n## Introduction\n\nIn today's fast-paced world, coal output doubled in 1780 [S1].\n",
    )
    .expect("seed draft");

    let refine_route = FnRoute {
        id: "local-openai",
        f: Box::new(|req| Ok(req.user.clone())),
    };
    let refine = run_refine_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &refine_route,
        "qwen3.6:27b",
    )
    .expect("refine");
    assert!(refine.notes_path.is_file());
    assert!(refine.gaps.iter().any(|g| g.kind == "heading"));
    assert!(refine.gaps.iter().any(|g| g.kind == "style"));

    let loop_route = FnRoute {
        id: "local-openai",
        f: Box::new(|_| {
            Ok("# Steam Essay\n\n## Introduction\n\nCoal reshaped British industry in 1780 [S1].\n\n## Analysis\n\nLower fuel transport costs expanded mill output in 1780 [S1].\n".into())
        }),
    };
    let looped = run_loop_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &loop_route,
        "qwen3.6:27b",
        &refine.gaps,
        2,
    )
    .expect("loop");
    assert_eq!(looped.loops_executed, 1);
    assert_eq!(looped.remaining_gaps.len(), 0);

    let qa_route = FnRoute {
        id: "judge-family",
        f: Box::new(|req| {
            if req.system.contains("Apply the listed QA critique fixes") {
                Ok("# Steam Essay\n\n## Introduction\n\nCoal reshaped British industry in 1780 [S1].\n\n## Analysis\n\nAnalysis of coal transport shows lower costs in 1780 [S1].\n".into())
            } else {
                Ok("Plausible for grade-10. Fix: sharpen the analysis phrasing.".into())
            }
        }),
    };
    let qa = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &qa_route,
        "gemma4:26b",
        true,
    )
    .expect("qa");
    assert!(qa.deterministic_ok);
    assert_eq!(qa.claims_to_verify.len(), 2);
    assert!(intake.layout.qa_report_path().is_file());

    let bad_polish = FnRoute {
        id: "local-openai",
        f: Box::new(|_| {
            Ok("# Steam Essay\n\n## Introduction\n\nCoal reshaped British industry in 1825 [S1].\n\n## Analysis\n\nAnalysis of coal transport shows lower costs in 1825 [S1].\n".into())
        }),
    };
    let pol = run_polish_stage(
        &intake.layout,
        &intake.profile_bind,
        &bad_polish,
        "qwen3.6:27b",
    )
    .expect("polish");
    assert!(!pol.accepted);
    let kept = fs::read_to_string(&draft_path).expect("draft");
    assert!(kept.contains("1780"));
    let _ = fs::remove_dir_all(&root);
}

fn run_stages_2_to_8(intake: &IntakeResult, reading: PathBuf, adapter: &LocalOpenAiAdapter) {
    let _ = run_research_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                title: "Coal Reading".into(),
                path: reading,
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![(adapter, "local-test-model".into())],
        },
    )
    .expect("stage 2");
    let _ = run_outline_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        adapter,
        "local-test-model",
        &["instructor".into()],
    )
    .expect("stage 3");
    let _ = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &[WriterRoute {
            version_label: "v1".into(),
            adapter,
            model: "local-test-model".into(),
        }],
        None,
    )
    .expect("stage 4");
    let ref_res = run_refine_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        adapter,
        "local-test-model",
    )
    .expect("stage 5");
    let loop_res = run_loop_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        adapter,
        "local-test-model",
        &ref_res.gaps,
        1,
    )
    .expect("stage 6");
    let qa = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        adapter,
        "local-test-model",
        false,
    )
    .expect("stage 7");
    let pol = run_polish_stage(
        &intake.layout,
        &intake.profile_bind,
        adapter,
        "local-test-model",
    )
    .expect("stage 8");
    assert!(pol.accepted);
    let ledger = read_ledger(&intake.layout.ledger_path()).expect("ledger");
    let _ = write_receipt(
        &intake.layout,
        &ledger,
        loop_res.loops_executed,
        &loop_res.remaining_gaps,
        Some(&qa),
        None,
    )
    .expect("receipt");
}

#[test]
fn ci_acceptance_loopback_only_job_and_planted_refusal_end_state() {
    let (root, data) = temp_dir("loopback-ci");
    fs::create_dir_all(&root).expect("root");
    let reading = root.join("reading.txt");
    fs::write(
        &reading,
        "In 1780 coal near canals lowered transport costs.",
    )
    .expect("reading");

    let (port, call_count, handle) = start_loopback_server();
    let adapter =
        LocalOpenAiAdapter::from_url(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5))
            .expect("loopback");
    let intake = quick_intake(
        &data,
        "loopback-job",
        "# Coal Essay\nWrite an essay about coal in 1780.\n1. Explain canal transport.\n",
    );
    run_stages_2_to_8(&intake, reading, &adapter);

    let receipt_json =
        json::parse(&fs::read_to_string(intake.layout.receipt_path()).expect("read receipt"))
            .expect("json");
    let calls = receipt_json.get_array("calls").expect("calls array");
    assert!(calls.len() >= 6);
    for c in calls {
        assert_eq!(
            c.get_str("host"),
            Some(format!("127.0.0.1:{port}").as_str())
        );
        assert_eq!(c.get_str("model"), Some("local-test-model"));
    }

    let refuse_in = quick_intake(
        &data,
        "refusal-job",
        "Write an essay: PLANTED_REFUSAL_TRIGGER.",
    );
    fs::write(
        refuse_in.layout.draft_dir().join("full-draft.md"),
        "PLANTED_REFUSAL_TRIGGER",
    )
    .expect("seed refusal draft");
    let err = run_polish_stage(
        &refuse_in.layout,
        &refuse_in.profile_bind,
        &adapter,
        "local-test-model",
    )
    .expect_err("refusal must fail cleanly");
    assert!(matches!(err, DraftError::Refusal { .. }));
    let ref_ledger = read_ledger(&refuse_in.layout.ledger_path()).expect("ref ledger");
    let ref_path =
        write_receipt(&refuse_in.layout, &ref_ledger, 0, &[], None, None).expect("ref receipt");
    let ref_receipt = fs::read_to_string(ref_path).expect("read ref receipt");
    assert!(ref_receipt.contains("\"outcome\": \"refusal\""));
    assert!(ref_receipt.contains("\"auto_rerouted\": false"));

    if let Ok(mut s) = std::net::TcpStream::connect(format!("127.0.0.1:{port}")) {
        let _ = s.write_all(b"GET /STOP_SERVER HTTP/1.1\r\n\r\n");
    }
    let _ = handle.join();
    assert!(call_count.load(Ordering::Relaxed) >= 7);
    let _ = fs::remove_dir_all(&root);
}
