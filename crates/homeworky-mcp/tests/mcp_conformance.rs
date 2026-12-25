//! MCP 2026-07-28 protocol conformance, Streamable HTTP loopback, Skills extension,
//! CLI-parity elicitation (`questions.json`), and bounded-grant security tests.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use homeworky::cli;
use homeworky::paths::DataDir;
use homeworky::profile::{EducationLevel, Profile, ProfileStore};
use homeworky_mcp::{
    AnswerParams, CheckParams, HomeworkyMcpServer, JobIdParams, MAX_MCP_CHECK_BYTES, PlanParams,
    QuizParams, ResumeParams, SKILL_MD, SKILL_URI, StartParams, TutorParams, serve_http_loopback,
};
use http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use rmcp::ServerHandler;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::ProtocolVersion;
use tower::ServiceExt as _;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-mcp-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn spawn_mock_loopback_openai() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut req_line = String::new();
            if reader.read_line(&mut req_line).is_err() {
                continue;
            }
            let mut content_len = 0usize;
            loop {
                let mut hdr = String::new();
                if reader.read_line(&mut hdr).is_err() || hdr.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = hdr.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body_buf = vec![0u8; content_len];
            let _ = reader.read_exact(&mut body_buf);
            let body_str = String::from_utf8_lossy(&body_buf);

            let json_resp = if req_line.starts_with("GET /v1/models") {
                r#"{"object":"list","data":[{"id":"mock-local-model"}]}"#.to_owned()
            } else {
                let content = if body_str.to_ascii_lowercase().contains("outline") {
                    "# Outline\\n\\n## Core Evidence\\n- Support claim [S1]\\n\\n## Counterargument\\n- Address limits [S1]\\n"
                } else {
                    "## Core Evidence\\n\\nRainwater cisterns cut peak urban runoff by 35 percent in 2025 studies [S1].\\n\\n## Counterargument\\n\\nUpfront installation costs can be offset through municipal rebates [S1].\\n"
                };
                format!(
                    r#"{{"id":"chatcmpl-1","object":"chat.completion","model":"mock-local-model","choices":[{{"index":0,"message":{{"role":"assistant","content":"{content}"}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":40,"completion_tokens":35}}}}"#
                )
            };

            let mut stream = reader.into_inner();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                json_resp.len(),
                json_resp
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
        }
    });
    format!("http://{addr}")
}

async fn post_mcp_2026_07_28(
    app: &axum::Router,
    method: &str,
    mcp_name: Option<&str>,
    body: String,
) -> (StatusCode, String) {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header("host", "127.0.0.1")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", method);
    if let Some(name) = mcp_name {
        builder = builder.header("mcp-name", name);
    }
    let req = builder
        .body(axum::body::Body::from(body))
        .expect("build mcp request");
    let resp = app.clone().oneshot(req).await.expect("mcp request");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn streamable_http_2026_07_28_discover_tools_and_skills_conform() {
    let data = temp_data_dir("http-conformance");
    let server = HomeworkyMcpServer::new(data.clone());
    assert!(
        server
            .supported_protocol_versions()
            .contains(&ProtocolVersion::V_2026_07_28)
    );
    let info = server.get_info();
    assert_eq!(info.protocol_version, ProtocolVersion::V_2026_07_28);
    assert!(info.capabilities.tools.is_some());
    assert!(info.capabilities.resources.is_some());
    assert!(info.capabilities.extensions.is_some());

    let app = server.into_streamable_http_router();

    // 1. Mandatory 2026-07-28 `server/discover` over Streamable HTTP (SEP-2243 headers + SEP-2567 _meta).
    let meta = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
    let (status, text) = post_mcp_2026_07_28(
        &app,
        "server/discover",
        None,
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{{{meta}}}}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "discover body: {text}");
    assert!(text.contains("2026-07-28"), "discover response: {text}");
    assert!(text.contains("homeworky-mcp"), "discover response: {text}");
    assert!(!text.contains("sampling"), "must not advertise sampling");
    assert!(!text.contains("roots"), "must not advertise roots");

    // 2. `tools/list` verifies bounded grant + JSON Schema `outputSchema` on every tool.
    let (list_status, list_text) = post_mcp_2026_07_28(
        &app,
        "tools/list",
        None,
        format!(r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{meta}}}}}"#),
    )
    .await;
    assert_eq!(list_status, StatusCode::OK, "tools/list body: {list_text}");
    for tool in [
        "plan", "start", "status", "answer", "resume", "receipt", "quiz", "tutor", "check",
    ] {
        assert!(list_text.contains(tool), "missing tool {tool}");
    }
    assert!(
        list_text.contains("outputSchema"),
        "tools/list must expose outputSchema"
    );
    assert!(!list_text.contains("profile_set"));
    assert!(!list_text.contains("read_file"));

    // 3. SEP-2640 `skills/list` and `resources/read` serve SKILL.md with verified digest.
    let (skill_status, skill_text) = post_mcp_2026_07_28(
        &app,
        "skills/list",
        None,
        format!(r#"{{"jsonrpc":"2.0","id":3,"method":"skills/list","params":{{{meta}}}}}"#),
    )
    .await;
    assert_eq!(
        skill_status,
        StatusCode::OK,
        "skills/list body: {skill_text}"
    );
    assert!(skill_text.contains(SKILL_URI), "got {skill_text}");
    assert!(
        skill_text.contains("sha256:"),
        "missing skill sha256 digest"
    );

    let (read_status, read_text) = post_mcp_2026_07_28(
        &app,
        "resources/read",
        Some(SKILL_URI),
        format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{{"uri":"{SKILL_URI}",{meta}}}}}"#
        ),
    )
    .await;
    assert_eq!(
        read_status,
        StatusCode::OK,
        "resources/read body: {read_text}"
    );
    assert!(read_text.contains("requires homeworky binary on PATH"));
    assert!(SKILL_MD.contains("homeworky run"));

    let _ = fs::remove_dir_all(data.root());
}

#[tokio::test]
async fn mcp_plan_start_answer_resume_receipt_matches_cli_and_enforces_security() {
    let data = temp_data_dir("cli-parity");
    let profile = Profile {
        id: "student1".into(),
        name: "Casey Kim".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Civics 10".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data)
        .save(&profile)
        .expect("save profile");

    let server = HomeworkyMcpServer::new(data.clone());
    let mock_url = spawn_mock_loopback_openai();

    verify_start_and_answer_parity(&server, &data).await;

    // 3. Dry-run `plan` writes `plan.json`.
    let planned = server
        .plan(Parameters(PlanParams {
            job_id: "rainwater-mcp".into(),
            local_url: Some(mock_url.clone()),
            write: true,
        }))
        .await
        .expect("plan")
        .0;
    assert!(planned.plan_path.is_some());

    // 4. `resume` runs Stages 2..=9 against local loopback and delivers output/<job-id>/.
    let resumed = server
        .resume(Parameters(ResumeParams {
            job_id: "rainwater-mcp".into(),
            model: "mock-local-model".into(),
            judge_model: None,
            local_url: Some(mock_url),
            versions: Some(1),
            max_loops: Some(1),
            tone: Some("chill".into()),
            mode: Some("auto".into()),
            max_turns: None,
        }))
        .await
        .expect("resume")
        .0;
    assert!(std::path::Path::new(&resumed.deliverable_path).is_file());
    assert!(std::path::Path::new(&resumed.study_guide_path).is_file());
    assert!(std::path::Path::new(&resumed.handoff_path).is_file());
    assert_eq!(resumed.quick_lessons_lint_issues, 0);

    verify_delivered_status_receipt_quiz(&server, "rainwater-mcp").await;
    verify_stateless_mcp_tutor(&server, &data).await;
    verify_mcp_security_boundaries(&server, &data).await;

    let _ = fs::remove_dir_all(data.root());
}

async fn verify_start_and_answer_parity(server: &HomeworkyMcpServer, data: &DataDir) {
    let course_store = homeworky::courses::CourseStore::new(data);
    let mut civics = homeworky::courses::CourseContext::new("civics-10", "Civics 10");
    civics.term = Some("Fall 2026".into());
    course_store.save(&civics).expect("save civics course");

    let started = server
        .start(Parameters(StartParams {
            job_id: "rainwater-mcp".into(),
            profile_id: "student1".into(),
            prompt_text: "Title: Urban Rainwater Harvesting\n1. Explain how cisterns reduce runoff.\n2. Address installation cost trade-offs.\n".into(),
            explicit_date: Some("2026-12-07".into()),
            course_id: Some("civics-10".into()),
            level_override: None,
            overwrite: false,
        }))
        .await
        .expect("start")
        .0;
    assert_eq!(started.attached_course.as_deref(), Some("civics-10"));
    assert!(!started.open_questions.is_empty());
    assert!(started.open_questions.iter().all(|q| !q.secret));
    let schema = started
        .elicitation_form_schema
        .as_ref()
        .expect("form schema");
    let q1_field = &started.open_questions[0];
    if !q1_field.choices.is_empty() {
        assert!(schema["properties"][&q1_field.id]["enum"].is_array());
    }

    assert!(
        server
            .start(Parameters(StartParams {
                job_id: "rainwater-mcp".into(),
                profile_id: "student1".into(),
                prompt_text: "Overwrite attempt".into(),
                explicit_date: None,
                course_id: None,
                level_override: None,
                overwrite: false,
            }))
            .await
            .is_err()
    );

    // Bounded-grant check: attaching an unknown course_id must fail without creating a course.
    assert!(
        server
            .start(Parameters(StartParams {
                job_id: "unknown-course-job".into(),
                profile_id: "student1".into(),
                prompt_text: "Write a 200 word note.".into(),
                explicit_date: None,
                course_id: Some("does-not-exist".into()),
                level_override: Some("undergrad".into()),
                overwrite: false,
            }))
            .await
            .is_err()
    );
    assert!(course_store.load("does-not-exist").is_err());

    let q1 = started.open_questions[0].id.clone();
    let ans = server
        .answer(Parameters(AnswerParams {
            job_id: "rainwater-mcp".into(),
            question_id: q1.clone(),
            value: "  compose  ".into(),
        }))
        .await
        .expect("mcp answer")
        .0;
    assert_eq!(ans.question_id, q1);
    assert_eq!(ans.value, "compose");

    if started.open_questions.len() > 1 {
        let q2 = started.open_questions[1].id.clone();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = cli::run(
            &[
                "--data-dir".into(),
                data.root().to_string_lossy().into_owned(),
                "answer".into(),
                "rainwater-mcp".into(),
                "--id".into(),
                q2,
                "--value".into(),
                "No rubric".into(),
            ],
            &mut std::io::Cursor::new(Vec::new()),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    }
}

async fn verify_delivered_status_receipt_quiz(server: &HomeworkyMcpServer, job_id: &str) {
    let st = server
        .status(Parameters(JobIdParams {
            job_id: job_id.into(),
        }))
        .await
        .expect("status")
        .0;
    for stage in ["intake", "research", "outline", "build", "qa", "voice"] {
        assert!(
            st.completed_stages.iter().any(|s| s == stage),
            "missing completed stage {stage}"
        );
    }
    assert!(st.has_receipt);
    assert!(st.stage_digests_present);
    assert!(st.effective_level.is_some());
    assert_eq!(
        st.effective_level_source.as_deref(),
        Some("profile default")
    );
    assert_eq!(st.attached_course.as_deref(), Some("civics-10 (Civics 10)"));
    assert!(st.citation_support.is_some());
    assert!(st.coherence_summary.is_some());
    assert_eq!(st.quick_lessons_lint_issues, Some(0));

    let rcpt = server
        .receipt(Parameters(JobIdParams {
            job_id: job_id.into(),
        }))
        .await
        .expect("receipt")
        .0;
    assert_eq!(rcpt.receipt["job_id"], job_id);

    let qz = server
        .quiz(Parameters(QuizParams {
            job_id: job_id.into(),
            tone: Some("plain".into()),
        }))
        .await
        .expect("quiz")
        .0;
    assert!(qz.question_count >= 20);
    assert!(
        qz.markdown_sheet
            .contains("<details><summary>Show answer</summary>")
    );
}

async fn verify_stateless_mcp_tutor(server: &HomeworkyMcpServer, data: &DataDir) {
    let opened = server
        .tutor(Parameters(TutorParams {
            job_id: "rainwater-mcp".into(),
            action: "open".into(),
            input: None,
            buddy: Some("pip".into()),
        }))
        .await
        .expect("tutor open")
        .0;
    assert!(opened.message.contains("[Pip]"));
    assert!(
        opened
            .message
            .contains("Want a hint, a worked example, or a practice problem?")
    );

    let switched = server
        .tutor(Parameters(TutorParams {
            job_id: "rainwater-mcp".into(),
            action: "switch".into(),
            input: None,
            buddy: None,
        }))
        .await
        .expect("tutor switch")
        .0;
    assert_eq!(switched.approach, "Visual Bar Model");
    assert!(!data.tutor_notes_dir().exists());

    verify_mcp_check_modes(server).await;
}

async fn verify_mcp_check_modes(server: &HomeworkyMcpServer) {
    let job_chk = server
        .check(Parameters(CheckParams {
            mode: "job".into(),
            job_id: Some("rainwater-mcp".into()),
            expr: None,
            value: None,
            from_unit: None,
            to_unit: None,
            table_text: None,
            x_col: None,
            y_col: None,
            welch_a: None,
            welch_b: None,
        }))
        .await
        .expect("check job")
        .0;
    assert_eq!(job_chk.mode, "job");
    assert!(job_chk.summary.contains("coherence="));
    assert!(job_chk.details.get("citation_support").is_some());
    assert!(job_chk.details.get("conflict_resolution").is_some());
    assert!(job_chk.details.get("has_citation_exports").is_some());
    assert_eq!(job_chk.details["code_safety_findings"], 0);

    let math_chk = server
        .check(Parameters(CheckParams {
            mode: "math".into(),
            job_id: None,
            expr: Some("2^3 + 3/4".into()),
            value: None,
            from_unit: None,
            to_unit: None,
            table_text: None,
            x_col: None,
            y_col: None,
            welch_a: None,
            welch_b: None,
        }))
        .await
        .expect("check math")
        .0;
    assert!(math_chk.passed);
    assert_eq!(math_chk.details["exact"], "35/4");

    let si_chk = server
        .check(Parameters(CheckParams {
            mode: "si_convert".into(),
            job_id: None,
            expr: None,
            value: Some("2.5".into()),
            from_unit: Some("km".into()),
            to_unit: Some("m".into()),
            table_text: None,
            x_col: None,
            y_col: None,
            welch_a: None,
            welch_b: None,
        }))
        .await
        .expect("check si")
        .0;
    assert!(si_chk.passed);
    assert_eq!(si_chk.details["exact"], "2500");

    let table_chk = server
        .check(Parameters(CheckParams {
            mode: "table".into(),
            job_id: None,
            expr: None,
            value: None,
            from_unit: None,
            to_unit: None,
            table_text: Some("| x | y |\n|---|---|\n| 1 | 3 |\n| 2 | 5 |\n| 3 | 7 |\n".into()),
            x_col: Some("x".into()),
            y_col: Some("y".into()),
            welch_a: Some("x".into()),
            welch_b: Some("y".into()),
        }))
        .await
        .expect("check table")
        .0;
    assert!(table_chk.passed);
    assert_eq!(table_chk.details["regression"]["slope"], 2.0);
    assert!(
        table_chk.details["welch_test"]["p_value"]
            .as_f64()
            .is_some()
    );
}

async fn verify_missing_job_errors(server: &HomeworkyMcpServer) {
    assert!(
        server
            .status(Parameters(JobIdParams {
                job_id: "nonexistent-job-id".into(),
            }))
            .await
            .is_err()
    );
    let missing_plan = server
        .plan(Parameters(PlanParams {
            job_id: "nonexistent-job-id".into(),
            local_url: None,
            write: false,
        }))
        .await
        .err()
        .expect("missing plan job");
    assert!(missing_plan.message.contains("not found"));
    let missing_receipt = server
        .receipt(Parameters(JobIdParams {
            job_id: "nonexistent-job-id".into(),
        }))
        .await
        .err()
        .expect("missing receipt job");
    assert!(missing_receipt.message.contains("not found"));
    let missing_quiz = server
        .quiz(Parameters(QuizParams {
            job_id: "nonexistent-job-id".into(),
            tone: None,
        }))
        .await
        .err()
        .expect("missing quiz job");
    assert!(missing_quiz.message.contains("not found"));
    let missing_tutor = server
        .tutor(Parameters(TutorParams {
            job_id: "nonexistent-job-id".into(),
            action: "open".into(),
            input: None,
            buddy: None,
        }))
        .await
        .err()
        .expect("missing tutor job");
    assert!(missing_tutor.message.contains("not found"));
    verify_invalid_check_errors(server).await;
}

async fn verify_invalid_check_errors(server: &HomeworkyMcpServer) {
    let missing_check_job = server
        .check(Parameters(CheckParams {
            mode: "job".into(),
            job_id: Some("nonexistent-job-id".into()),
            expr: None,
            value: None,
            from_unit: None,
            to_unit: None,
            table_text: None,
            x_col: None,
            y_col: None,
            welch_a: None,
            welch_b: None,
        }))
        .await
        .err()
        .expect("missing check job");
    assert!(missing_check_job.message.contains("not found"));

    assert!(
        server
            .check(Parameters(CheckParams {
                mode: "unknown_mode".into(),
                job_id: None,
                expr: None,
                value: None,
                from_unit: None,
                to_unit: None,
                table_text: None,
                x_col: None,
                y_col: None,
                welch_a: None,
                welch_b: None,
            }))
            .await
            .is_err()
    );

    assert!(
        server
            .check(Parameters(CheckParams {
                mode: "table".into(),
                job_id: None,
                expr: None,
                value: None,
                from_unit: None,
                to_unit: None,
                table_text: Some("a,b\n".repeat(MAX_MCP_CHECK_BYTES / 2)),
                x_col: None,
                y_col: None,
                welch_a: None,
                welch_b: None,
            }))
            .await
            .is_err()
    );
}

async fn verify_mcp_security_boundaries(server: &HomeworkyMcpServer, data: &DataDir) {
    assert!(
        server
            .status(Parameters(JobIdParams {
                job_id: "../escape".into(),
            }))
            .await
            .is_err()
    );
    verify_missing_job_errors(server).await;
    // Non-loopback and CRLF local_url must be rejected.
    assert!(
        server
            .resume(Parameters(ResumeParams {
                job_id: "rainwater-mcp".into(),
                model: "m".into(),
                judge_model: None,
                local_url: Some("https://evil.example".into()),
                versions: None,
                max_loops: None,
                tone: None,
                mode: None,
                max_turns: None,
            }))
            .await
            .is_err()
    );
    assert!(
        server
            .plan(Parameters(PlanParams {
                job_id: "rainwater-mcp".into(),
                local_url: Some("http://127.0.0.1:11434/api\r\nX-Injected: 1".into()),
                write: false,
            }))
            .await
            .is_err()
    );

    // H-4: Streamable HTTP must reject cross-origin requests and non-loopback Host headers.
    let app = HomeworkyMcpServer::new(data.clone()).into_streamable_http_router();
    let bad_origin_req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header("host", "127.0.0.1")
        .header("origin", "https://evil.example")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", "server/discover")
        .body(axum::body::Body::from(
            r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{}}"#,
        ))
        .expect("build bad origin req");
    let bad_origin_resp = app.clone().oneshot(bad_origin_req).await.expect("oneshot");
    assert_eq!(bad_origin_resp.status(), StatusCode::FORBIDDEN);

    let bad_host_req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header("host", "evil.example")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", "server/discover")
        .body(axum::body::Body::from(
            r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{}}"#,
        ))
        .expect("build bad host req");
    let bad_host_resp = app.oneshot(bad_host_req).await.expect("oneshot");
    assert_eq!(bad_host_resp.status(), StatusCode::FORBIDDEN);

    let non_loopback: std::net::SocketAddr = "0.0.0.0:9876".parse().expect("addr");
    assert!(
        serve_http_loopback(data.clone(), non_loopback)
            .await
            .is_err()
    );
}
