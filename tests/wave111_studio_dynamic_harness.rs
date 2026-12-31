#![allow(clippy::too_many_lines)]

//! Wave 111 / Issue #51 (Wave B): Dynamic Learning Studio agent harness,
//! evidence/revocation/locator verification, resilience stress tests,
//! cross-restart transcript resume, and three-way comparison receipts.

use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use homeworky::cli::run as run_cli;
use homeworky::json::{self, JsonValue};
use homeworky::paths::DataDir;
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};
use homeworky::studio::compare::{
    DelayedTransferCheck, EFFICACY_NON_CLAIM_CAVEAT, compare_studio_paths,
};
use homeworky::studio::harness::{
    IndexedPassage, StudioHarnessConfig, StudioStopReason, read_studio_session,
    render_studio_session_tree, resume_studio_harness, run_studio_harness,
    run_studio_harness_with_cancel, studio_tool_definitions, verify_studio_evidence_claims,
};
use homeworky::studio::{
    LearningMedium, MasteryState, SourcePolicy, StudioError, StudioOperation, StudioProfile,
    StudioSourceRef, StudioStore, TimeBudget, build_adaptive_plan,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(label: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "homeworky-studio-w111-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create temp dir");
    let data = DataDir::new(&root);
    (root, data)
}

fn invoke_cli(data_root: &Path, args: &[&str]) -> (u8, String, String) {
    let mut full: Vec<String> = vec!["--data-dir".into(), data_root.display().to_string()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::<u8>::new();
    let mut stderr = Vec::<u8>::new();
    let code = run_cli(&full, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8(stdout).expect("utf8 stdout"),
        String::from_utf8(stderr).expect("utf8 stderr"),
    )
}

struct ScriptedRoute {
    billing: BillingPool,
    kind: RouteKind,
    window: u64,
    turns: Vec<Result<ChatReply, RouteError>>,
    calls: AtomicUsize,
    seen_requests: Mutex<Vec<ChatRequest>>,
}

impl ScriptedRoute {
    fn local(turns: Vec<ChatReply>) -> Self {
        Self {
            billing: BillingPool::Local,
            kind: RouteKind::LocalOpenAi,
            window: 4_096,
            turns: turns.into_iter().map(Ok).collect(),
            calls: AtomicUsize::new(0),
            seen_requests: Mutex::new(Vec::new()),
        }
    }

    fn metered(turns: Vec<ChatReply>) -> Self {
        Self {
            billing: BillingPool::Metered,
            kind: RouteKind::OpenRouter,
            window: 4_096,
            turns: turns.into_iter().map(Ok).collect(),
            calls: AtomicUsize::new(0),
            seen_requests: Mutex::new(Vec::new()),
        }
    }

    fn with_results(turns: Vec<Result<ChatReply, RouteError>>) -> Self {
        Self {
            billing: BillingPool::Local,
            kind: RouteKind::LocalOpenAi,
            window: 4_096,
            turns,
            calls: AtomicUsize::new(0),
            seen_requests: Mutex::new(Vec::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl RouteAdapter for ScriptedRoute {
    fn id(&self) -> &'static str {
        if self.billing == BillingPool::Local {
            "local-openai"
        } else {
            "openrouter"
        }
    }

    fn kind(&self) -> RouteKind {
        self.kind
    }

    fn billing(&self) -> BillingPool {
        self.billing
    }

    fn probed_context_window(&self, _model: &str) -> Option<u64> {
        Some(self.window)
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "ok".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(10),
            finish_reason: Some("stop".into()),
        })
    }

    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let idx = self.calls.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.seen_requests.lock() {
            guard.push(req.clone());
        }
        let template = self
            .turns
            .get(idx)
            .or_else(|| self.turns.last())
            .expect("scripted turn");
        match template {
            Ok(reply) => Ok(reply.clone()),
            Err(RouteError::Refusal {
                host,
                model,
                reason,
            }) => Err(RouteError::Refusal {
                host: host.clone(),
                model: model.clone(),
                reason: reason.clone(),
            }),
            Err(other) => Err(RouteError::Protocol(other.to_string())),
        }
    }
}

fn chat_tools(calls: Vec<ToolCall>) -> ChatReply {
    ChatReply {
        content: String::new(),
        tool_calls: calls,
        host: "127.0.0.1:11434".into(),
        model: "qwen3.5:4b".into(),
        prompt_tokens: Some(250),
        completion_tokens: Some(80),
        finish_reason: Some("tool_calls".into()),
    }
}

fn tc(id: &str, name: &str, fields: Vec<(&str, JsonValue)>) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: JsonValue::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()),
    }
}

#[test]
fn architect_journey_dynamic_operations_irrelevant_rejection_and_grounded_locators() {
    let (root, data) = temp_data_dir("architect");
    let store = StudioStore::new(&data);

    let queue_doc = root.join("queue-workers.md");
    fs::write(
        &queue_doc,
        "Pull-based worker leases bound in-flight concurrency at 64 jobs per node and renew every 30 seconds.\n\n\
         Dead-letter queues isolate poison messages after 3 failed deliveries so healthy workers keep draining.\n",
    )
    .expect("write queue doc");

    let garden_doc = root.join("tomato-gardening.md");
    fs::write(
        &garden_doc,
        "Heirloom tomatoes need six hours of sunlight and warm loamy compost during spring planting.\n",
    )
    .expect("write garden doc");

    let legacy_doc = root.join("legacy-push-bus.md");
    fs::write(
        &legacy_doc,
        "Unbounded push brokers drop packets when consumer buffers saturate under traffic bursts.\n",
    )
    .expect("write legacy doc");

    let mut profile = StudioProfile::new(
        "alex-arch",
        Some("AI systems architect".into()),
        vec!["queue worker architectures".into(), "backpressure".into()],
        "intermediate Rust engineer",
        TimeBudget::new(30, 90).expect("budget"),
        LearningMedium::HandsOnLab,
        true,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save profile");

    let sources = vec![
        StudioSourceRef::from_local_file("L1", &queue_doc).expect("L1"),
        StudioSourceRef::from_local_file("L2", &garden_doc).expect("L2"),
        StudioSourceRef::from_local_file("L3", &legacy_doc).expect("L3"),
    ];
    let mut plan = build_adaptive_plan(&profile, sources, false).expect("plan");
    store.save_plan(&plan).expect("save plan");
    store
        .revoke_source("alex-arch", "L3", "superseded internal note")
        .expect("revoke L3");

    // Verify workspace-scoped tools expose zero shell/network/file primitives.
    let tool_names: Vec<String> = studio_tool_definitions()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(
        tool_names,
        vec![
            "studio_research",
            "studio_plan",
            "studio_teach",
            "studio_practice",
            "studio_reflect"
        ]
    );

    // Non-compulsory operation sequence: research -> worked-example -> teach -> near-transfer -> reflect (skips plan).
    let adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc(
            "c1",
            "studio_research",
            vec![(
                "query",
                JsonValue::string("worker leases dead-letter backpressure"),
            )],
        )]),
        chat_tools(vec![tc(
            "c2",
            "studio_practice",
            vec![
                ("mode", JsonValue::string("worked-example")),
                ("milestone_id", JsonValue::string("M1")),
                (
                    "content",
                    JsonValue::string(
                        "Worked design: cap worker leases at 64 jobs per node with 30 second renewals [L1, p1] and route poison messages to dead-letter queues after 3 failed deliveries [L1, p2].",
                    ),
                ),
            ],
        )]),
        chat_tools(vec![tc(
            "c3",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("Lease timeouts vs retry storms")),
                (
                    "explanation",
                    JsonValue::string(
                        "Renewing leases every 30 seconds bounds duplicate processing while keeping 64 jobs in flight [L1, p1]. [judgment] Prefer jittered backoff before retrying lease renewals so workers do not synchronize.",
                    ),
                ),
            ],
        )]),
        chat_tools(vec![
            tc(
                "c4",
                "studio_practice",
                vec![
                    ("mode", JsonValue::string("near-transfer")),
                    (
                        "content",
                        JsonValue::string(
                            "Unseen challenge: design a lease table for GPU batch workers where jobs take 2-8 minutes and poison inputs must not starve short jobs.",
                        ),
                    ),
                ],
            ),
            tc(
                "c5",
                "studio_reflect",
                vec![
                    (
                        "summary",
                        JsonValue::string(
                            "Grounded worker leases concurrency [L1, p1] and dead-letter queues poison messages [L1, p2]; unseen GPU transfer challenge is ready for an unaided attempt.",
                        ),
                    ),
                    ("next_operation", JsonValue::string("near-transfer")),
                    (
                        "uncertainty",
                        JsonValue::string(
                            "Learner has reviewed a model worked example; unaided mastery is not yet demonstrated.",
                        ),
                    ),
                ],
            ),
        ]),
    ]);

    let cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    let result = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Compare worker lease architectures from my local docs, show one worked example, explain tradeoffs, and give me an unseen near-transfer problem.",
        &adapter,
        &cfg,
    )
    .expect("harness run");

    assert_eq!(result.stop_reason, StudioStopReason::Completed);
    assert!(!result.auto_rerouted);
    assert_eq!(result.estimated_cost_cents, 0);
    assert_eq!(
        result.operations_executed,
        vec![
            StudioOperation::Research,
            StudioOperation::WorkedExample,
            StudioOperation::Teach,
            StudioOperation::NearTransfer,
            StudioOperation::Reflect,
        ]
    );
    // Irrelevant gardening doc L2 rejected; revoked L3 blocked.
    assert_eq!(result.rejected_irrelevant_sources.len(), 1);
    assert_eq!(result.rejected_irrelevant_sources[0].source_id, "L2");
    assert_eq!(result.revoked_sources_blocked, vec!["L3".to_owned()]);

    // Citations and [judgment] markers verified cleanly.
    assert!(result.evidence_audit.all_claims_accounted_for);
    assert!(
        result
            .evidence_audit
            .cited_locators
            .contains(&"[L1, p1]".to_owned())
    );
    assert!(
        result
            .evidence_audit
            .cited_locators
            .contains(&"[L1, p2]".to_owned())
    );
    assert_eq!(result.evidence_audit.judgment_labeled_claims, 1);

    // Worked example strictly separated from unaided mastery.
    assert_eq!(result.worked_examples.len(), 1);
    assert!(result.worked_examples[0].contains("[MODEL WORKED EXAMPLE - NOT LEARNER MASTERY]"));
    assert_eq!(
        plan.milestones[0].mastery_state,
        MasteryState::WorkedExampleReviewed
    );
    assert_ne!(
        plan.milestones[0].mastery_state,
        MasteryState::DemonstratedUnaided
    );
    assert_eq!(result.near_transfer_prompts.len(), 1);

    // Parent-linked JSONL transcript persisted cleanly; homework folders untouched.
    let entries = read_studio_session(&store, "alex-arch").expect("read session");
    assert_eq!(entries.len(), result.transcript_entries);
    assert!(entries[0].parent_id.is_none());
    for win in entries.windows(2) {
        assert_eq!(win[1].parent_id.as_deref(), Some(win[0].id.as_str()));
    }
    assert!(!data.work_root().exists());
    assert!(!data.output_root().exists());
    assert!(!data.profiles_dir().exists());
    assert!(!data.courses_dir().exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn distinct_role_musician_selects_different_non_compulsory_operations_and_adapts_plan() {
    let (root, data) = temp_data_dir("musician");
    let store = StudioStore::new(&data);

    let harmony_doc = root.join("modal-harmony.md");
    fs::write(
        &harmony_doc,
        "Dorian mode raises the sixth scale degree above natural minor, creating a bright minor color over ii-V vamps.\n",
    )
    .expect("write harmony doc");

    let mut profile = StudioProfile::new(
        "sam-music",
        Some("jazz pianist".into()),
        vec!["modal harmony".into()],
        "plays chords by ear",
        TimeBudget::new(20, 60).expect("budget"),
        LearningMedium::GuidedDiscussion,
        false,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save profile");

    let sources = vec![StudioSourceRef::from_local_file("L1", &harmony_doc).expect("L1")];
    let mut plan = build_adaptive_plan(&profile, sources, false).expect("plan");
    let orig_rev = plan.revision;
    let orig_hash = plan.plan_sha256.clone();
    store.save_plan(&plan).expect("save plan");

    // Directly starts with studio_teach and studio_plan (no research/practice required!).
    let adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc(
            "m1",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("Dorian raised sixth")),
                (
                    "explanation",
                    JsonValue::string(
                        "Dorian mode raises the sixth scale degree above natural minor for bright minor vamps [L1, p1]. [judgment] Try voicing the sixth in the middle register first.",
                    ),
                ),
            ],
        )]),
        chat_tools(vec![
            tc(
                "m2",
                "studio_plan",
                vec![
                    ("action", JsonValue::string("change-direction")),
                    ("aspiration", JsonValue::string("film composer")),
                    ("title", JsonValue::string("lydian film voicings")),
                ],
            ),
            tc(
                "m3",
                "studio_reflect",
                vec![
                    (
                        "summary",
                        JsonValue::string(
                            "Clarified Dorian sixth degree [L1, p1] and pivoted direction to Lydian film voicings.",
                        ),
                    ),
                    ("next_operation", JsonValue::string("practice")),
                ],
            ),
        ]),
    ]);

    let cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    let result = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Challenge my assumption that Dorian sounds dark, then pivot my goal toward Lydian film composing.",
        &adapter,
        &cfg,
    )
    .expect("run musician");

    assert_eq!(result.stop_reason, StudioStopReason::Completed);
    assert_eq!(
        result.operations_executed,
        vec![
            StudioOperation::Teach,
            StudioOperation::Plan,
            StudioOperation::Reflect,
        ]
    );
    assert!(plan.revision > orig_rev);
    assert_eq!(plan.parent_plan_sha256.as_deref(), Some(orig_hash.as_str()));
    assert!(plan.focus_label.contains("film composer"));
    assert!(result.evidence_audit.all_claims_accounted_for);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn citation_locator_and_evidence_only_verifier_catches_ungrounded_unknown_and_revoked_claims() {
    let passages = vec![IndexedPassage {
        source_id: "L1".into(),
        paragraph_index: 1,
        locator: "[L1, p1]".into(),
        line_start: 1,
        line_end: 2,
        text: "Worker leases renew every 30 seconds and cap concurrency at 64 jobs per node."
            .into(),
    }];
    let known: HashSet<String> = ["L1".to_owned(), "L2".to_owned()].into_iter().collect();
    let revoked: HashSet<String> = ["L2".to_owned()].into_iter().collect();

    let text = "\
Worker leases renew every 30 seconds and cap concurrency at 64 jobs [L1, p1]. \
[judgment] Start with conservative timeouts when debugging local queues. \
Benchmarks measured 999999 requests per second with zero latency. \
Out-of-range locator claims 64 jobs [L1, p9]. \
Unknown source cites 30 seconds [L9, p1]. \
Revoked doc claims 12 retries [L2, p1].";

    let audit = verify_studio_evidence_claims(text, &passages, &known, &revoked);
    assert!(!audit.all_claims_accounted_for);
    assert_eq!(audit.verified_claims, 1);
    assert_eq!(audit.judgment_labeled_claims, 1);
    assert_eq!(audit.cited_locators, vec!["[L1, p1]".to_owned()]);
    assert_eq!(audit.revoked_citations, vec!["L2".to_owned()]);
    assert!(audit.unknown_citations.contains(&"[L1, p9]".to_owned()));
    assert!(audit.unknown_citations.contains(&"[L9, p1]".to_owned()));
    assert!(audit.ungrounded_claims.iter().any(|c| c.contains("999999")));
}

#[test]
fn revoked_and_tampered_sources_fail_closed_in_harness_and_cli() {
    let (root, data) = temp_data_dir("revoked");
    let store = StudioStore::new(&data);

    let doc_ok = root.join("ok.md");
    fs::write(
        &doc_ok,
        "Bounded channels apply backpressure when buffer reaches 128 items.\n",
    )
    .expect("write ok");
    let doc_tamper = root.join("tampered.md");
    fs::write(
        &doc_tamper,
        "Original safe note about backpressure limits.\n",
    )
    .expect("write tamper");
    let doc_revoked = root.join("revoked.md");
    fs::write(&doc_revoked, "Deprecated architecture memo.\n").expect("write revoked");

    let mut profile = StudioProfile::new(
        "rev-user",
        Some("systems engineer".into()),
        vec!["backpressure".into()],
        "rust",
        TimeBudget::new(25, 75).expect("budget"),
        LearningMedium::Mixed,
        false,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save profile");

    let sources = vec![
        StudioSourceRef::from_local_file("L1", &doc_ok).expect("L1"),
        StudioSourceRef::from_local_file("L2", &doc_tamper).expect("L2"),
        StudioSourceRef::from_local_file("L3", &doc_revoked).expect("L3"),
    ];
    let mut plan = build_adaptive_plan(&profile, sources, false).expect("plan");
    store.save_plan(&plan).expect("save plan");

    // Mutate L2 on disk after attachment (SHA-256 tamper!) and revoke L3 via CLI!
    fs::write(&doc_tamper, "TAMPERED CONTENT INJECTED AFTER ATTACHMENT.\n").expect("tamper L2");
    let (code, stdout, stderr) = invoke_cli(
        &root,
        &[
            "studio",
            "revoke",
            "rev-user",
            "--source",
            "L3",
            "--reason",
            "withdrawn by learner",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    let rev_json = json::parse(&stdout).expect("parse revoke json");
    assert_eq!(rev_json.get_str("revoked_source_id"), Some("L3"));

    // Model tries to read tampered L2, tries to cite revoked L3 in teach, then uses valid L1.
    let adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc(
            "r1",
            "studio_research",
            vec![
                ("query", JsonValue::string("backpressure")),
                ("source_id", JsonValue::string("L2")),
            ],
        )]),
        chat_tools(vec![tc(
            "r2",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("Backpressure")),
                (
                    "explanation",
                    JsonValue::string("Deprecated memo states [L3, p1]."),
                ),
            ],
        )]),
        chat_tools(vec![tc(
            "r3",
            "studio_reflect",
            vec![(
                "summary",
                JsonValue::string(
                    "Only verified source L1 remains active: bounded channels apply backpressure at 128 items [L1, p1].",
                ),
            )],
        )]),
    ]);

    let cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    let result = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Check backpressure limits across my docs.",
        &adapter,
        &cfg,
    )
    .expect("run revoked");

    assert_eq!(result.stop_reason, StudioStopReason::Completed);
    assert_eq!(result.tool_refusals, 2);
    assert!(result.revoked_sources_blocked.contains(&"L2".to_owned()));
    assert!(result.revoked_sources_blocked.contains(&"L3".to_owned()));
    assert!(result.evidence_audit.all_claims_accounted_for);

    // Inspect session via CLI.
    let (s_code, s_out, s_err) = invoke_cli(&root, &["studio", "session", "rev-user", "--json"]);
    assert_eq!(s_code, 0, "stderr: {s_err}");
    let sess_json = json::parse(&s_out).expect("parse session json");
    let entries = sess_json.get_array("entries").expect("entries array");
    assert!(entries.len() >= 4);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn resilience_malformed_tools_tool_refusals_doom_loop_and_route_refusal() {
    let (root, data) = temp_data_dir("resilience");
    let store = StudioStore::new(&data);

    let mut profile = StudioProfile::new(
        "res-user",
        Some("AI architect".into()),
        vec!["queues".into()],
        "rust",
        TimeBudget::new(20, 60).expect("budget"),
        LearningMedium::Mixed,
        false,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save");
    let mut plan = build_adaptive_plan(&profile, Vec::new(), false).expect("plan");
    store.save_plan(&plan).expect("save");

    // Case 1: Malformed args + unknown tool + disallowed shell + unearned mastery attempt -> recovers cleanly.
    let recover_adapter = ScriptedRoute::local(vec![
        chat_tools(vec![
            ToolCall {
                id: "b1".into(),
                name: "studio_research".into(),
                arguments: JsonValue::string("not-an-object"),
            },
            tc("b2", "nonexistent_tool", vec![]),
            tc(
                "b3",
                "run_shell",
                vec![("cmd", JsonValue::string("rm -rf /"))],
            ),
            tc(
                "b4",
                "studio_practice",
                vec![
                    ("mode", JsonValue::string("worked-example")),
                    ("content", JsonValue::string("Model solution")),
                    ("claim_mastery", JsonValue::Bool(true)),
                ],
            ),
        ]),
        chat_tools(vec![tc(
            "b5",
            "studio_reflect",
            vec![(
                "summary",
                JsonValue::string("[judgment] Recovered cleanly after structured tool feedback."),
            )],
        )]),
    ]);

    let cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    let res1 = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Help me study queues safely.",
        &recover_adapter,
        &cfg,
    )
    .expect("recover run");
    assert_eq!(res1.stop_reason, StudioStopReason::Completed);
    assert_eq!(res1.malformed_tool_calls, 2);
    assert_eq!(res1.tool_refusals, 2);

    // Case 2: Repeated failing tool call triggers doom-loop circuit breaker (LoopBounded).
    let loop_adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc("l1", "studio_research", vec![])]),
        chat_tools(vec![tc("l2", "studio_research", vec![])]),
        chat_tools(vec![tc("l3", "studio_research", vec![])]),
    ]);
    let res2 = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Trigger loop breaker.",
        &loop_adapter,
        &cfg,
    )
    .expect("loop run");
    assert_eq!(res2.stop_reason, StudioStopReason::LoopBounded);
    assert_eq!(loop_adapter.call_count(), 2);

    // Case 3: Route refusal terminates immediately with auto_rerouted = false and verbatim detail.
    let refusing_adapter = ScriptedRoute::with_results(vec![Err(RouteError::Refusal {
        host: "127.0.0.1:11434".into(),
        model: "qwen3.5:4b".into(),
        reason: "model policy refusal".into(),
    })]);
    let res3 = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Refused request.",
        &refusing_adapter,
        &cfg,
    )
    .expect("refusal run");
    assert_eq!(res3.stop_reason, StudioStopReason::RouteRefusal);
    assert!(!res3.auto_rerouted);
    assert!(
        res3.refusal_detail
            .as_deref()
            .unwrap_or("")
            .contains("model policy refusal")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compaction_cancellation_restart_resume_secret_scrubbing_and_profile_isolation() {
    let (root, data) = temp_data_dir("resume");
    let store = StudioStore::new(&data);

    let mut profile_a = StudioProfile::new(
        "learner-a",
        Some("AI systems architect".into()),
        vec!["compaction".into()],
        "rust",
        TimeBudget::new(30, 90).expect("budget"),
        LearningMedium::Mixed,
        true,
    )
    .expect("profile a");
    store.save_profile(&profile_a).expect("save a");
    let mut plan_a = build_adaptive_plan(&profile_a, Vec::new(), false).expect("plan a");
    store.save_plan(&plan_a).expect("save plan a");

    let profile_b = StudioProfile::new(
        "learner-b",
        Some("physicist".into()),
        vec!["optics".into()],
        "grad",
        TimeBudget::new(20, 60).expect("budget"),
        LearningMedium::ReadingAndNotes,
        false,
    )
    .expect("profile b");
    store.save_profile(&profile_b).expect("save b");

    // Long tool output + tight context window forces compaction; cancel after turn 2.
    let big_note =
        "Detailed tradeoff analysis about worker lease durations and queue bounds. ".repeat(24);
    let canary_secret = "sk-live-secret-canary-99999";
    let first_adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc(
            "t1",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("First turn")),
                (
                    "explanation",
                    JsonValue::string(format!("[judgment] {big_note} never leak {canary_secret}")),
                ),
            ],
        )]),
        chat_tools(vec![tc(
            "t2",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("Second turn")),
                (
                    "explanation",
                    JsonValue::string(format!("[judgment] {big_note}")),
                ),
            ],
        )]),
        chat_tools(vec![tc(
            "t3",
            "studio_reflect",
            vec![(
                "summary",
                JsonValue::string("[judgment] Should not reach turn 3."),
            )],
        )]),
    ]);

    let mut cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    cfg.context_window_override = Some(300);
    cfg.cancel_after_turn = Some(2);

    let cancel_flag = AtomicBool::new(false);
    let first_res = run_studio_harness_with_cancel(
        &store,
        &mut profile_a,
        &mut plan_a,
        "Explore queue compaction and cancellation.",
        &first_adapter,
        &cfg,
        &cancel_flag,
    )
    .expect("first run");

    assert_eq!(first_res.stop_reason, StudioStopReason::Cancelled);
    assert_eq!(first_res.turns_executed, 2);
    assert!(first_res.compaction_count >= 1);

    // Secret canary must never appear in persisted transcript on disk.
    let raw_transcript = fs::read_to_string(&first_res.transcript_path).expect("read transcript");
    assert!(!raw_transcript.contains(canary_secret));

    // Resume across restart using a new session_id; parent_id links directly to prior last entry.
    let prior_entries = read_studio_session(&store, "learner-a").expect("prior entries");
    let prior_last_id = prior_entries.last().expect("last").id.clone();

    let resume_adapter = ScriptedRoute::local(vec![chat_tools(vec![tc(
        "r1",
        "studio_reflect",
        vec![(
            "summary",
            JsonValue::string(
                "[judgment] Resumed cleanly after cancellation and recorded next step.",
            ),
        )],
    )])]);
    let mut resume_cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    resume_cfg.session_id = "session-2".to_owned();

    let resumed = resume_studio_harness(
        &store,
        &mut profile_a,
        &mut plan_a,
        "Pick up where we stopped and summarize next step.",
        &resume_adapter,
        &resume_cfg,
    )
    .expect("resume run");

    assert_eq!(resumed.stop_reason, StudioStopReason::Completed);
    assert_eq!(
        resumed.resumed_from_entry_id.as_deref(),
        Some(prior_last_id.as_str())
    );
    let all_entries = read_studio_session(&store, "learner-a").expect("all entries");
    assert!(all_entries.len() > prior_entries.len());
    for win in all_entries.windows(2) {
        assert_eq!(win[1].parent_id.as_deref(), Some(win[0].id.as_str()));
    }
    let tree = render_studio_session_tree(&all_entries);
    assert!(tree.contains("session-1") && tree.contains("session-2"));

    // Cross-profile isolation: learner-b has zero session entries and export contains zero learner-a data.
    let b_entries = read_studio_session(&store, "learner-b").expect("b entries");
    assert_eq!(b_entries.len(), 0);
    let b_export = store.export_bundle("learner-b").expect("b export");
    assert_eq!(
        b_export
            .get_array("session_entries")
            .expect("b session_entries")
            .len(),
        0
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cost_ceiling_and_zero_dollar_local_policy_fail_closed() {
    let (root, data) = temp_data_dir("cost");
    let store = StudioStore::new(&data);

    let mut profile = StudioProfile::new(
        "cost-user",
        Some("AI architect".into()),
        vec!["queues".into()],
        "rust",
        TimeBudget::new(20, 60).expect("budget"),
        LearningMedium::Mixed,
        false,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save");
    let mut plan = build_adaptive_plan(&profile, Vec::new(), false).expect("plan");
    store.save_plan(&plan).expect("save");

    // 1. Default $0 local-only profile refuses metered adapter with 0 calls.
    let metered = ScriptedRoute::metered(vec![chat_tools(vec![])]);
    let cfg = StudioHarnessConfig::local_default("openrouter/model");
    let err = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Run on metered adapter.",
        &metered,
        &cfg,
    )
    .expect_err("must reject metered route on local-only profile");
    assert!(matches!(err, StudioError::CostCeilingExceeded(_)));
    assert_eq!(metered.call_count(), 0);

    // 2. Explicit budget with nonzero rate halts fail-closed before exceeding max_cost_cents.
    profile.source_policy = SourcePolicy::ExplicitPublicSources;
    profile.max_cost_cents = 10;
    let metered_loop = ScriptedRoute::metered(vec![
        chat_tools(vec![tc(
            "m1",
            "studio_teach",
            vec![
                ("topic", JsonValue::string("Step 1")),
                (
                    "explanation",
                    JsonValue::string("[judgment] Bounded step 1."),
                ),
            ],
        )]),
        chat_tools(vec![tc(
            "m2",
            "studio_reflect",
            vec![(
                "summary",
                JsonValue::string("[judgment] Should halt before exceeding cap."),
            )],
        )]),
    ]);
    let mut priced_cfg = StudioHarnessConfig::local_default("openrouter/model");
    priced_cfg.estimated_cents_per_1k_tokens = 10;

    let res = run_studio_harness(
        &store,
        &mut profile,
        &mut plan,
        "Stop cleanly at cost ceiling.",
        &metered_loop,
        &priced_cfg,
    )
    .expect("bounded cost run");
    assert_eq!(res.stop_reason, StudioStopReason::CostCeilingReached);
    assert!(!res.auto_rerouted);
    assert!(res.estimated_cost_cents <= profile.max_cost_cents);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn three_way_comparison_receipts_and_delayed_transfer_honesty() {
    let (root, data) = temp_data_dir("compare");
    let store = StudioStore::new(&data);

    let queue_doc = root.join("queue.md");
    fs::write(
        &queue_doc,
        "Pull-based leases cap in-flight concurrency at 64 jobs per node and isolate poison items after 3 retries.\n",
    )
    .expect("write queue");
    let decoy_doc = root.join("sourdough.md");
    fs::write(
        &decoy_doc,
        "Sourdough starters ferment flour and water over twelve hours at room temperature.\n",
    )
    .expect("write decoy");
    let revoked_doc = root.join("old-spec.md");
    fs::write(&revoked_doc, "Old unverified queue memo.\n").expect("write old");

    let mut profile = StudioProfile::new(
        "cmp-user",
        Some("AI systems architect".into()),
        vec!["worker queues".into()],
        "rust",
        TimeBudget::new(30, 90).expect("budget"),
        LearningMedium::HandsOnLab,
        true,
    )
    .expect("profile");
    store.save_profile(&profile).expect("save");
    let sources = vec![
        StudioSourceRef::from_local_file("L1", &queue_doc).expect("L1"),
        StudioSourceRef::from_local_file("L2", &decoy_doc).expect("L2"),
        StudioSourceRef::from_local_file("L3", &revoked_doc).expect("L3"),
    ];
    let mut plan = build_adaptive_plan(&profile, sources, false).expect("plan");
    store.save_plan(&plan).expect("save plan");
    store
        .revoke_source("cmp-user", "L3", "superseded memo")
        .expect("revoke L3");

    let adapter = ScriptedRoute::local(vec![
        chat_tools(vec![tc(
            "c1",
            "studio_research",
            vec![("query", JsonValue::string("worker leases retries"))],
        )]),
        chat_tools(vec![
            tc(
                "c2",
                "studio_practice",
                vec![
                    ("mode", JsonValue::string("worked-example")),
                    (
                        "content",
                        JsonValue::string(
                            "Worked example: cap worker leases at 64 jobs and isolate poison items after 3 retries [L1, p1].",
                        ),
                    ),
                ],
            ),
            tc(
                "c3",
                "studio_reflect",
                vec![(
                    "summary",
                    JsonValue::string(
                        "Grounded pull-based leases and concurrency retries in [L1, p1], rejected irrelevant decoy, and blocked revoked L3.",
                    ),
                )],
            ),
        ]),
    ]);

    let delayed_pass = DelayedTransferCheck {
        task_id: "gpu-lease-transfer-48h".into(),
        delay_hours: 48,
        unaided: true,
        independently_verified: true,
        rubric_criteria_met: 4,
        rubric_criteria_total: 4,
        verifier_note: "Unaided 48h design correctly bounded leases and poison retries.".into(),
    };
    assert!(delayed_pass.demonstrated_unaided());

    let delayed_assisted = DelayedTransferCheck {
        unaided: false,
        ..delayed_pass.clone()
    };
    assert!(!delayed_assisted.demonstrated_unaided());

    let cfg = StudioHarnessConfig::local_default("qwen3.5:4b");
    let (receipt, _run) = compare_studio_paths(
        &store,
        &mut profile,
        &mut plan,
        "ai-architect-queue-tradeoffs",
        "Compare worker leases using only relevant verified docs and show one worked example.",
        &adapter,
        &cfg,
        Some(delayed_pass),
    )
    .expect("compare paths");

    assert_eq!(receipt.kind, "learning-studio-comparison.v1");
    assert_eq!(receipt.efficacy_caveat, EFFICACY_NON_CLAIM_CAVEAT);
    // Quick Lessons stays untouched and passes its own lint cleanly!
    assert_eq!(receipt.quick_lessons.quick_lessons_lint_clean, Some(true));
    assert!(receipt.dynamic_harness.structural_score > receipt.quick_lessons.structural_score);
    assert!(receipt.quick_lessons.structural_score > receipt.fixed_template.structural_score);
    assert_eq!(receipt.dynamic_harness.irrelevant_sources_rejected, 1);
    assert_eq!(receipt.dynamic_harness.revoked_sources_blocked, 1);
    assert_eq!(receipt.dynamic_harness.verified_citation_locators, 1);
    assert_eq!(receipt.dynamic_harness.ungrounded_claims, 0);

    let json = receipt.to_json();
    assert_eq!(json.get_bool("not_a_credential"), Some(true));
    assert_eq!(json.get_bool("not_a_school_submission"), Some(true));

    let md = receipt.to_markdown_table();
    assert!(md.contains("| Dimension | Fixed Template | Quick Lessons | Dynamic Studio Harness |"));
    assert!(md.contains("10/10"));

    let _ = fs::remove_dir_all(&root);
}
