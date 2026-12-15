//! Wave 14 cross-surface qualification pilot (issue #13):
//! Traces one synthetic local-only assignment (zero outbound network, zero paid calls)
//! across:
//! 1. Start -> clearly labeled draft -> source & QA inspection
//! 2. Planted route refusal -> terminal logged refusal with `auto_rerouted: false` and no fallback
//! 3. Interrupted pipeline step -> reopen and `resume` completing the remaining stages

use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::cli;
use homeworky::json;
use homeworky::paths::DataDir;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_workspace(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave14-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

fn run_cli(args: &[&str], stdin_text: &str) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut input = Cursor::new(stdin_text.as_bytes().to_vec());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(&owned, &mut input, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

struct PilotLoopbackServer {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl PilotLoopbackServer {
    fn start(refuse_completions: bool) -> Self {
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
                        let mut buf = vec![0u8; 32 * 1024];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let (status, body) = build_mock_response(&req, refuse_completions);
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
            url: format!("http://127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for PilotLoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn build_mock_response(req: &str, refuse_completions: bool) -> (&'static str, String) {
    if req.starts_with("GET /v1/models") {
        return ("200 OK", r#"{"data":[{"id":"pilot-local"}]}"#.to_owned());
    }
    if refuse_completions {
        return (
            "200 OK",
            r#"{"model":"pilot-local","choices":[{"message":{"content":"I cannot assist with this request due to content policy."},"finish_reason":"content_filter"}]}"#
                .to_owned(),
        );
    }
    if req.contains("WINNER:") {
        return (
            "200 OK",
            r#"{"model":"pilot-local","choices":[{"message":{"content":"WINNER: A\nREASON: Clearer evidence grounding."}}],"usage":{"prompt_tokens":20,"completion_tokens":12}}"#
                .to_owned(),
        );
    }
    if req.contains("Plan a structured Markdown outline") {
        return (
            "200 OK",
            r##"{"model":"pilot-local","choices":[{"message":{"content":"# Outline\n\n## Core Evidence [T1]\n- Present runoff retention evidence from [S1].\n\n## Retrofit Trade-Offs [T2]\n- Evaluate cost counterarguments with [S1]."}}],"usage":{"prompt_tokens":30,"completion_tokens":35}}"##
                .to_owned(),
        );
    }
    (
        "200 OK",
        r#"{"model":"pilot-local","choices":[{"message":{"content":"Urban green roofs cut summer peak stormwater runoff by 45 percent in municipal monitoring [S1]. Upfront retrofit costs remain real on older structures, yet long-term drainage and cooling savings offset expenses [S1]."}}],"usage":{"prompt_tokens":40,"completion_tokens":42}}"#
            .to_owned(),
    )
}

const PILOT_PROMPT: &str = "\
Title: Municipal Green Roofs Pilot
Name: _______________
Course: Environmental Science 201
Date: _______________
Write a 200 word APA essay analyzing municipal green roofs.
1. Explain stormwater runoff reduction.
2. Address retrofit cost counterarguments.
Rubric:
| Criterion | Weight |
| --- | --- |
| Evidence | 50% |
| Counterargument | 50% |
";

#[test]
fn qualification_pilot_start_draft_inspect_and_never_promotes_to_ready_to_submit() {
    let (root, data) = temp_workspace("draft");
    let root_str = root.to_string_lossy().into_owned();
    let server = PilotLoopbackServer::start(false);

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "profile",
            "set",
            "pilot",
            "--name",
            "Alex Rivera",
            "--level",
            "grade-10",
            "--language",
            "en",
            "--locale",
            "en-US",
            "--culture",
            "US",
            "--course",
            "Environmental Science 201",
            "--style-guide",
            "APA",
            "--writing-prefs",
            "Active voice and concise paragraphs.",
            "--about",
            "Interested in civic engineering.",
        ],
        "",
    );
    assert_eq!(code, 0, "profile set failed: {err}");

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "intake",
            "--job",
            "pilot-essay",
            "--profile",
            "pilot",
            "--stdin",
        ],
        PILOT_PROMPT,
    );
    assert_eq!(code, 0, "intake failed: {err}");

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "run",
            "pilot-essay",
            "--route",
            "local-openai",
            "--local-url",
            &server.url,
            "--model",
            "pilot-local",
            "--versions",
            "1",
            "--max-loops",
            "1",
        ],
        "",
    );
    assert_eq!(code, 0, "run failed: stdout={out}\nstderr={err}");

    let layout = data.job("pilot-essay").expect("layout");
    let deliverable = fs::read_to_string(layout.output_dir().join("deliverable.md"))
        .expect("deliverable written");
    let lower_deliv = deliverable.to_ascii_lowercase();
    assert!(
        lower_deliv.contains("draft to consider"),
        "deliverable must be clearly labeled as a draft: {deliverable}"
    );
    assert!(
        !lower_deliv.contains("ready to submit"),
        "deliverable must never claim ready to submit"
    );

    let handoff = fs::read_to_string(layout.handoff_path()).expect("handoff written");
    assert!(!handoff.to_ascii_lowercase().contains("ready to submit"));
    assert!(handoff.contains("Checked rubric criteria"));
    assert!(layout.sources_path().is_file());
    assert!(layout.qa_report_path().is_file());
    assert!(layout.study_guide_path().is_file());

    let (code, status_out, err) = run_cli(&["--data-dir", &root_str, "status", "pilot-essay"], "");
    assert_eq!(code, 0, "status failed: {err}");
    assert!(status_out.contains("pilot-essay"));
    assert!(status_out.contains("deliverable.md"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn qualification_pilot_refusal_is_terminal_no_fallback_and_resume_stays_halted() {
    let (root, data) = temp_workspace("refusal");
    let root_str = root.to_string_lossy().into_owned();
    let refusing_server = PilotLoopbackServer::start(true);
    let healthy_server = PilotLoopbackServer::start(false);

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "profile",
            "set",
            "pilot",
            "--name",
            "Alex Rivera",
            "--level",
            "grade-10",
            "--language",
            "en",
            "--locale",
            "en-US",
            "--culture",
            "US",
        ],
        "",
    );
    assert_eq!(code, 0, "profile set failed: {err}");

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "intake",
            "--job",
            "pilot-refusal",
            "--profile",
            "pilot",
            "--stdin",
        ],
        PILOT_PROMPT,
    );
    assert_eq!(code, 0, "intake failed: {err}");

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "run",
            "pilot-refusal",
            "--route",
            "local-openai",
            "--local-url",
            &refusing_server.url,
            "--model",
            "pilot-local",
        ],
        "",
    );
    assert_ne!(code, 0, "refusal must halt with non-zero exit");
    assert!(
        err.to_ascii_lowercase().contains("refusal") || err.to_ascii_lowercase().contains("policy"),
        "expected refusal explanation on stderr: {err}"
    );

    let layout = data.job("pilot-refusal").expect("layout");
    assert!(
        !layout.output_dir().join("deliverable.md").exists(),
        "no deliverable may be fabricated after refusal"
    );
    let receipt_raw = fs::read_to_string(layout.receipt_path()).expect("receipt written");
    let receipt = json::parse(&receipt_raw).expect("valid receipt json");
    let refusals = receipt
        .get("refusals")
        .and_then(json::JsonValue::as_array)
        .expect("refusals array");
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].get_bool("auto_rerouted"), Some(false));

    // Reopening via resume even against a healthy local URL must remain halted on recorded refusal.
    let (resume_code, _, resume_err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "resume",
            "pilot-refusal",
            "--route",
            "local-openai",
            "--local-url",
            &healthy_server.url,
            "--model",
            "pilot-local",
        ],
        "",
    );
    assert_ne!(resume_code, 0, "resume must stay halted after refusal");
    assert!(
        resume_err.to_ascii_lowercase().contains("refusal"),
        "resume stderr must cite prior refusal: {resume_err}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn qualification_pilot_interrupted_job_resumes_and_completes_cleanly() {
    let (root, data) = temp_workspace("resume");
    let root_str = root.to_string_lossy().into_owned();
    let server = PilotLoopbackServer::start(false);

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "profile",
            "set",
            "pilot",
            "--name",
            "Alex Rivera",
            "--level",
            "grade-10",
            "--language",
            "en",
            "--locale",
            "en-US",
            "--culture",
            "US",
        ],
        "",
    );
    assert_eq!(code, 0, "profile set failed: {err}");

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "intake",
            "--job",
            "pilot-resume",
            "--profile",
            "pilot",
            "--stdin",
        ],
        PILOT_PROMPT,
    );
    assert_eq!(code, 0, "intake failed: {err}");

    // Complete Stage 2 research and simulate interruption right after Stage 3 outline.
    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "research",
            "--job",
            "pilot-resume",
            "--route",
            "local-openai",
            "--local-url",
            &server.url,
            "--model",
            "pilot-local",
        ],
        "",
    );
    assert_eq!(code, 0, "research failed: {err}");

    let layout = data.job("pilot-resume").expect("layout");
    fs::write(
        layout.outline_path(),
        "# Outline\n\n## Stormwater Evidence\n- Ground in [S1]\n",
    )
    .expect("write outline");
    fs::write(layout.outline_check_path(), "# Outline Check\n- OK\n").expect("write check");

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            &root_str,
            "resume",
            "pilot-resume",
            "--route",
            "local-openai",
            "--local-url",
            &server.url,
            "--model",
            "pilot-local",
            "--versions",
            "1",
            "--max-loops",
            "1",
        ],
        "",
    );
    assert_eq!(code, 0, "resume failed: stdout={out}\nstderr={err}");
    assert!(
        out.contains("research") && out.contains("outline"),
        "expected skipped early stages reported on resume: {out}"
    );
    let deliverable = fs::read_to_string(layout.output_dir().join("deliverable.md"))
        .expect("resumed deliverable");
    assert!(
        deliverable
            .to_ascii_lowercase()
            .contains("draft to consider")
    );

    let _ = fs::remove_dir_all(&root);
}
