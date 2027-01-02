//! Comprehensive CLI, loopback server, read-aloud, fun tone, and word-budget regression tests.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use homeworky::cli;
use homeworky::drafting::{
    clean_display_heading, recommended_outline_section_cap, target_word_budget,
};
use homeworky::fun::{FunTone, quick_lessons_opener, quiz_feedback_line, render_local_meme_card};
use homeworky::paths::DataDir;
use homeworky::profile::EducationLevel;
use homeworky::read_aloud::{
    LocalTtsBackend, ReadSlice, build_read_aloud_script, prefer_spoken_gloss, speak_local,
};
use homeworky::schema::{FormatRules, OutputMode, Requirements, SCHEMA_VERSION, SlotStatus};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-cli-cov-{tag}-{}-{n}",
        std::process::id()
    ));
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

struct MockOpenAiServer {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockOpenAiServer {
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
                        let mut req_buf = vec![0u8; 32 * 1024];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req_text = String::from_utf8_lossy(&req_buf[..n]);
                        let body = if req_text.starts_with("GET /v1/models") {
                            r#"{"data":[{"id":"mock-local"}]}"#.to_owned()
                        } else if req_text.contains("WINNER:") {
                            r#"{"model":"mock-judge","choices":[{"message":{"content":"WINNER: A\nREASON: Clearer and more grounded."}}],"usage":{"prompt_tokens":20,"completion_tokens":12}}"#.to_owned()
                        } else if req_text.contains("Plan a structured Markdown outline") {
                            r##"{"model":"mock-local","choices":[{"message":{"content":"# Outline\n\n## Core Analysis [T1]\n- Present evidence from [S1].\n\n## Conclusion [T2]\n- Summarize the takeaway with [S1]."}}],"usage":{"prompt_tokens":30,"completion_tokens":35}}"##.to_owned()
                        } else {
                            r#"{"model":"mock-local","choices":[{"message":{"content":"Solar microgrids lowered peak outage duration by 32 percent in community trials [S1]. Local batteries paired with rooftops balanced evening demand reliably across four neighborhoods [S1]."}}],"usage":{"prompt_tokens":40,"completion_tokens":38}}"#.to_owned()
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

impl Drop for MockOpenAiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn setup_profile_routes_and_intake(root_s: &str, data: &DataDir, server_url: &str) {
    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "profile",
            "set",
            "alex",
            "--name",
            "Alex Rivera",
            "--level",
            "grade-10",
            "--locale",
            "en-US",
            "--course",
            "Environmental Science",
        ],
        "",
    );
    assert_eq!(code, 0, "profile set stderr: {err}");

    let (code, out, _) = run_cli(&["--data-dir", root_s, "profile", "list"], "");
    assert_eq!(code, 0);
    assert!(out.contains("alex"));

    let (code, out, _) = run_cli(
        &[
            "--data-dir",
            root_s,
            "routes",
            "--local-url",
            server_url,
            "--json",
        ],
        "",
    );
    assert_eq!(code, 0);
    assert!(out.contains("mock-local"));

    let (code, _, _) = run_cli(&["--data-dir", root_s, "routes", "enable", "codex"], "");
    assert_eq!(code, 2, "must require --accept-policy");

    let (code, out, _) = run_cli(
        &[
            "--data-dir",
            root_s,
            "routes",
            "enable",
            "codex",
            "--accept-policy",
        ],
        "",
    );
    assert_eq!(code, 0);
    assert!(out.contains("enabled"));

    let (code, out, _) = run_cli(&["--data-dir", root_s, "routes", "disable", "codex"], "");
    assert_eq!(code, 0);
    assert!(out.contains("disabled"));

    let prompt = "Title: Solar Microgrids\nName: ____________ Date: ____________\nWrite a 150-350 word essay.\n1. Explain how microgrids reduce outage duration.\n2. Summarize community battery trade-offs.\n";
    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "intake",
            "--job",
            "grid-01",
            "--profile",
            "alex",
            "--stdin",
        ],
        prompt,
    );
    assert_eq!(code, 0, "intake stderr: {err}");
    assert!(out.contains("Intake complete"));

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "plan",
            "--job",
            "grid-01",
            "--local-url",
            server_url,
            "--write",
            "--json",
        ],
        "",
    );
    assert_eq!(code, 0, "plan stderr: {err}");
    assert!(out.contains("grid-01"));
    assert!(data.job("grid-01").expect("job").plan_path().is_file());
}

fn verify_research_and_pipeline(root: &std::path::Path, root_s: &str, server_url: &str) {
    let reading_file = root.join("reading.txt");
    fs::write(
        &reading_file,
        "Community microgrids reduced outage duration by 32 percent across four trials.",
    )
    .expect("reading");
    let transcript_file = root.join("lecture.txt");
    fs::write(
        &transcript_file,
        "Transcript excerpt discussing distributed rooftop storage.",
    )
    .expect("transcript");

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "research",
            "--job",
            "grid-01",
            "--scrape-url",
            "https://www.youtube.com/watch?v=demo",
        ],
        "",
    );
    assert_eq!(code, 2);
    assert!(err.contains("never scrapes"));

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "research",
            "--job",
            "grid-01",
            "--reading",
            &reading_file.to_string_lossy(),
            "--transcript",
            &transcript_file.to_string_lossy(),
            "https://www.khanacademy.org/science/demo",
            "--local-url",
            server_url,
            "--model",
            "mock-local",
        ],
        "",
    );
    assert_eq!(code, 0, "research stderr: {err}");
    assert!(out.contains("Stage 2 research complete"));

    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "run",
            "grid-01",
            "--model",
            "mock-local",
            "--versions",
            "0",
        ],
        "",
    );
    assert_eq!(code, 2, "expected exit 2 for --versions 0: {err}");

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "run",
            "grid-01",
            "--model",
            "mock-local",
            "--local-url",
            server_url,
            "--versions",
            "1",
            "--max-loops",
            "1",
            "--tone",
            "hype",
        ],
        "",
    );
    assert_eq!(code, 0, "run stderr: {err}");
    assert!(out.contains("Job 'grid-01' delivered."));

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "resume",
            "grid-01",
            "--model",
            "mock-local",
            "--local-url",
            server_url,
        ],
        "",
    );
    assert_eq!(code, 0, "resume stderr: {err}");
    assert!(out.contains("resumed_skipped:"));
}

fn verify_retune_quiz_and_read(root_s: &str, server_url: &str) {
    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "retune",
            "grid-01",
            "--feedback",
            "Make the wording tighter and keep citations.",
            "--model",
            "mock-local",
            "--local-url",
            server_url,
            "--tone",
            "chill",
        ],
        "",
    );
    assert_eq!(code, 0, "retune stderr: {err}");
    assert!(out.contains("Retuned 'grid-01'"));

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "quiz",
            "grid-01",
            "--sheet",
            "--tone",
            "unhinged",
        ],
        "",
    );
    assert_eq!(code, 0, "quiz sheet stderr: {err}");
    assert!(out.contains("<details><summary>Show answer</summary>"));

    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "quiz",
            "grid-01",
            "--interactive",
            "--limit",
            "2",
            "--save",
            "--tone",
            "plain",
        ],
        "skip\nquit\n",
    );
    assert_eq!(code, 0, "quiz interactive stderr: {err}");
    assert!(out.contains("Saved quiz session"));

    for flag in ["--2m", "--15m", "--full"] {
        let (code, out, err) = run_cli(
            &["--data-dir", root_s, "read", "grid-01", flag, "--script"],
            "",
        );
        assert_eq!(code, 0, "read {flag} stderr: {err}");
        assert!(out.contains("[pause="));
    }
}

fn verify_eval_prune_and_corrupt_config(
    root: &std::path::Path,
    root_s: &str,
    data: &DataDir,
    server_url: &str,
) {
    let eval_out = root.join("eval-report.json");
    let (code, out, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "eval",
            "--writer-model",
            "mock-local",
            "--judge-model",
            "mock-judge",
            "--local-url",
            server_url,
            "--json",
            "--out",
            &eval_out.to_string_lossy(),
        ],
        "",
    );
    assert_eq!(code, 0, "eval stderr: {err}");
    assert!(out.contains("mock-local"));
    assert!(eval_out.is_file());

    let (code, _, _) = run_cli(&["--data-dir", root_s, "pin", "grid-01"], "");
    assert_eq!(code, 0);
    let (code, out, _) = run_cli(&["--data-dir", root_s, "prune", "--days", "0"], "");
    assert_eq!(code, 0);
    assert!(out.contains("skipped_pinned: 1"));
    let (code, _, _) = run_cli(&["--data-dir", root_s, "unpin", "grid-01"], "");
    assert_eq!(code, 0);
    let (code, out, _) = run_cli(
        &["--data-dir", root_s, "prune", "--days", "0", "--apply"],
        "",
    );
    assert_eq!(code, 0);
    assert!(out.contains("deleted: 1"));
    assert!(
        data.job("grid-01")
            .expect("job")
            .output_dir()
            .join("deliverable.md")
            .is_file(),
        "output/<job-id>/ must never be deleted by prune --apply"
    );

    fs::write(data.config_path(), "{not-valid-json").expect("corrupt config");
    let (code, _, err) = run_cli(
        &[
            "--data-dir",
            root_s,
            "run",
            "grid-01",
            "--model",
            "mock-local",
        ],
        "",
    );
    assert_eq!(code, 1, "corrupt config must error explicitly: {err}");
}

#[test]
fn cli_full_lifecycle_routes_plan_research_run_resume_retune_quiz_read_and_prune() {
    let (root, data) = temp_dir("lifecycle");
    let root_s = root.to_string_lossy().into_owned();
    let server = MockOpenAiServer::start();

    setup_profile_routes_and_intake(&root_s, &data, &server.url);
    verify_research_and_pipeline(&root, &root_s, &server.url);
    verify_retune_quiz_and_read(&root_s, &server.url);
    verify_eval_prune_and_corrupt_config(&root, &root_s, &data, &server.url);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn word_budget_section_cap_heading_cleanup_read_aloud_and_fun_tones() {
    let mut reqs = Requirements {
        schema_version: SCHEMA_VERSION,
        job_id: "short-brief".into(),
        title: "Butterfly Report".into(),
        output_mode: Some(OutputMode::Compose),
        output_mode_status: SlotStatus::Quoted,
        tasks: Vec::new(),
        rubric: Vec::new(),
        rubric_source: None,
        format_rules: FormatRules {
            word_count_min: Some(120),
            word_count_max: Some(180),
            page_count_min: None,
            page_count_max: None,
            citation_style: None,
            required_headings: Vec::new(),
            header_required: false,
            name_slot: false,
            date_slot: false,
            date_format: None,
        },
        open_gaps: Vec::new(),
        has_more_questions: false,
    };
    assert_eq!(target_word_budget(&reqs), (Some(120), Some(180)));
    assert_eq!(recommended_outline_section_cap(&reqs), 2);

    reqs.format_rules.word_count_max = Some(450);
    assert_eq!(recommended_outline_section_cap(&reqs), 3);

    reqs.format_rules.required_headings = vec![
        "Intro".into(),
        "Methods".into(),
        "Results".into(),
        "Discussion".into(),
    ];
    assert_eq!(recommended_outline_section_cap(&reqs), 4);

    assert_eq!(
        clean_display_heading("Core Analysis [T1] [T2]"),
        "Core Analysis"
    );
    assert_eq!(clean_display_heading("[T3] Conclusion"), "Conclusion");

    // Multilingual length-bound extraction (French `mots`, Spanish `palabras`, German `Worter`).
    let fr_bounds = homeworky::helpers::extract_length_bounds(
        "R\u{00E9}digez un essai de 250 \u{00E0} 350 mots.",
    );
    assert_eq!(fr_bounds.word_min, Some(250));
    assert_eq!(fr_bounds.word_max, Some(350));
    let es_bounds = homeworky::helpers::extract_length_bounds(
        "Escriba un informe de 300 a 450 palabras (2 a 3 p\u{00E1}ginas).",
    );
    assert_eq!(es_bounds.word_min, Some(300));
    assert_eq!(es_bounds.word_max, Some(450));
    assert_eq!(es_bounds.page_min, Some(2));
    assert_eq!(es_bounds.page_max, Some(3));

    // Read-aloud decodes HTML entities and prefers spoken ClearSpeak glosses.
    let guide = "## Quick lessons\n\n### 2 minutes\n- Compare x &lt; 5 &amp; y &gt; 2, read as: x is less than five and y is greater than two.\n<details><summary>Show answer</summary>x &lt; 5</details>\n\n### 15 minutes\n- Second slice.\n";
    let segs = build_read_aloud_script(guide, ReadSlice::TwoMinutes);
    assert!(segs.iter().any(|s| s.text.contains("x is less than five")));
    assert!(segs.iter().any(|s| s.text == "Answer: x < 5"));
    assert!(segs.iter().any(|s| s.pause_after_ms == 3_000));
    assert_eq!(
        prefer_spoken_gloss(
            "Parallel example: 3x + 2 = 14, read as: three x plus two equals fourteen"
        ),
        "Parallel example: three x plus two equals fourteen"
    );
    assert!(speak_local(&segs, LocalTtsBackend::Unavailable).is_err());

    // Fun tone variants across all education level bands.
    let levels = [
        EducationLevel::Grade(2),
        EducationLevel::Grade(7),
        EducationLevel::Grade(11),
        EducationLevel::Phd,
    ];
    for tone in [
        FunTone::Plain,
        FunTone::Chill,
        FunTone::Hype,
        FunTone::Unhinged,
    ] {
        assert_eq!(FunTone::parse(tone.as_str()).expect("parse"), tone);
        for lvl in &levels {
            let opener = quick_lessons_opener(tone, lvl);
            let card = render_local_meme_card(tone, lvl, "Review check");
            let ok_fb = quiz_feedback_line(tone, lvl, true, 3, false);
            let boss_fb = quiz_feedback_line(tone, lvl, true, 5, true);
            let miss_fb = quiz_feedback_line(tone, lvl, false, 0, false);
            if tone == FunTone::Plain {
                assert!(opener.is_none());
                assert_eq!(card, "");
            } else {
                assert!(opener.is_some());
                assert_ne!(card, "");
            }
            assert_ne!(ok_fb, "");
            assert_ne!(boss_fb, "");
            assert_ne!(miss_fb, "");
        }
    }
    assert!(FunTone::parse("invalid-tone").is_err());
}

#[test]
fn cli_status_and_check_job_report_coherence_conflicts_exports_and_code_safety() {
    let dir = std::env::temp_dir().join(format!("homeworky-cli-w70-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let data = DataDir::new(&dir);
    let profile = homeworky::profile::Profile {
        id: "p1".into(),
        name: "Maya".into(),
        level: EducationLevel::Undergraduate,
        ..homeworky::profile::Profile::default()
    };
    homeworky::profile::ProfileStore::new(&data)
        .save(&profile)
        .expect("save");
    let intake = homeworky::intake::run_intake(
        &data,
        &profile,
        &homeworky::intake::IntakeRequest {
            job_id: "parity-cli".into(),
            sources: vec![homeworky::intake::IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 300 word report.\n1. Compare trials.\n".into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: homeworky::profile::CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");
    fs::create_dir_all(intake.layout.output_dir()).expect("mkdir output");
    fs::write(
        intake.layout.output_dir().join("deliverable.md"),
        "## Analysis\n\nTrial data analyzed cleanly.\n\n```python\nimport socket\n```\n",
    )
    .expect("deliverable");
    fs::write(
        intake.layout.notes_dir().join("coherence-report.json"),
        r#"{"schema_version":1,"sections_checked":1,"paragraphs_checked":1,"coherence_score_pct":95,"finding_count":0,"findings":[]}"#,
    )
    .expect("coherence");
    fs::write(
        intake.layout.notes_dir().join("conflict-resolution.json"),
        r#"{"schema_version":1,"total_conflicts":1,"reconciled":1,"both_cited_unhedged":0,"cherry_picked":0,"neither_cited":0,"summary":"1/1 reconciled (0 unhedged, 0 cherry-picked, 0 uncited)","items":[]}"#,
    )
    .expect("conflict");
    fs::write(
        intake.layout.output_dir().join("references.bib"),
        "@misc{s1, title={Source}}\n",
    )
    .expect("bib");

    let root_s = dir.to_string_lossy().into_owned();
    let (sc, st_json, st_err) = run_cli(
        &["--data-dir", &root_s, "status", "parity-cli", "--json"],
        "",
    );
    assert_eq!(sc, 0, "status stderr: {st_err}");
    let status_val = homeworky::json::parse(&st_json).expect("status json");
    assert_eq!(
        status_val.get_str("coherence_summary"),
        Some("95% across 1 section(s) (0 finding(s))")
    );
    assert_eq!(
        status_val.get_str("conflict_resolution_summary"),
        Some("1/1 reconciled (0 unhedged, 0 cherry-picked, 0 uncited)")
    );
    assert_eq!(status_val.get_bool("has_citation_exports"), Some(true));

    let (st_txt_code, st_txt, _) = run_cli(&["--data-dir", &root_s, "status", "parity-cli"], "");
    assert_eq!(st_txt_code, 0);
    assert!(st_txt.contains("coherence: 95%"));
    assert!(st_txt.contains("conflict_resolution: 1/1 reconciled"));
    assert!(st_txt.contains("citation_exports: present"));

    let (cc, ck_json, ck_err) = run_cli(
        &["--data-dir", &root_s, "check", "parity-cli", "--json"],
        "",
    );
    assert_eq!(cc, 0, "check stderr: {ck_err}");
    let ck_val = homeworky::json::parse(&ck_json).expect("check json");
    assert!(ck_val.get("coherence").is_some());
    assert_eq!(ck_val.get_bool("has_citation_exports"), Some(true));
    assert_eq!(ck_val.get_u64("code_safety_findings"), Some(1));

    let (ck_txt_code, ck_txt, _) = run_cli(&["--data-dir", &root_s, "check", "parity-cli"], "");
    assert_eq!(ck_txt_code, 0);
    assert!(ck_txt.contains("coherence:"));
    assert!(ck_txt.contains("citation_exports: present"));
    assert!(ck_txt.contains("code_safety_findings: 1"));

    let _ = fs::remove_dir_all(&dir);
}
