//! Wave 12 tests: rich personal profiles (`about_me`, `style_guide`, `writing_preferences`),
//! backward-compatible profile loading, style-guide precedence, strict opt-in route resolution,
//! and live stage-by-stage pipeline progress callbacks.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use homeworky::cli;
use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, StageProgress, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::drafting::profile_pitch_instructions;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::retention::Config;
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
    resolve_route_adapter,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave12-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn run_cli(args: &[&str]) -> (u8, String, String) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(&owned, &mut stdin, &mut stdout, &mut stderr);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

struct MockProgressRoute;

impl RouteAdapter for MockProgressRoute {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let sys_lower = req.system.to_ascii_lowercase();
        let text = if sys_lower.contains("outline") {
            "## Urban Transit Benefits [T1]\n- Cite [S1] ridership data.\n\n## Cost Tradeoffs [T2]\n- Address upfront retrofit costs [S1].\n".into()
        } else if sys_lower.contains("rubric") {
            "RATING: met\nEVIDENCE: Cited [S1].\nCRITIQUE: none".into()
        } else {
            "Bus rapid transit cuts commute delays by 25 percent in mid-sized cities [S1]. Upfront corridor upgrades remain a budget tradeoff, yet lifecycle savings justify the investment [S1].".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(30),
            finish_reason: Some("stop".into()),
        })
    }
}

#[test]
fn rich_profile_fields_round_trip_stay_backward_compatible_and_pitch_prompts() {
    let data = temp_data_dir("profile");
    let dd = data.root().to_string_lossy().into_owned();

    // Legacy JSON without about_me / style_guide / writing_preferences must still load cleanly.
    let legacy_json = r#"{
        "schema_version": 1,
        "id": "legacy",
        "name": "Sam Lee",
        "level": "grade-9",
        "language": "en",
        "locale": "en-US",
        "culture": "US",
        "course": null
    }"#;
    let legacy = Profile::from_json_str(legacy_json).expect("legacy profile loads");
    assert_eq!(legacy.about_me, None);
    assert_eq!(legacy.style_guide, None);
    assert_eq!(legacy.writing_preferences, None);

    // CLI profile set/show round-trip with rich personalization fields.
    let (code, out, err) = run_cli(&[
        "--data-dir",
        &dd,
        "profile",
        "set",
        "alex",
        "--name",
        "Alex Rivera",
        "--level",
        "grade-11",
        "--language",
        "en",
        "--locale",
        "en-GB",
        "--culture",
        "UK",
        "--course",
        "Geography",
        "--style-guide",
        "APA",
        "--writing-prefs",
        "Active voice, direct sentences, British spelling",
        "--about",
        "Varsity debater interested in clean transit and urban design",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("Saved profile 'alex'"));

    let (code, show_out, _) = run_cli(&["--data-dir", &dd, "profile", "show", "alex"]);
    assert_eq!(code, 0);
    assert!(show_out.contains("style_guide: APA"));
    assert!(show_out.contains("writing_preferences: Active voice"));
    assert!(show_out.contains("about_me: Varsity debater"));

    let loaded = ProfileStore::new(&data).load("alex").expect("load");
    let today = CivilDate {
        year: 2026,
        month: 12,
        day: 14,
    };

    // When assignment is silent on citation style, profile style_guide becomes default.
    let silent = run_intake(
        &data,
        &loaded,
        &IntakeRequest {
            job_id: "silent-style".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "# Transit Essay\nWrite a 400 word essay.\n1. Compare rail and BRT.\n"
                    .into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("silent intake");
    assert_eq!(
        silent.requirements.format_rules.citation_style.as_deref(),
        Some("APA")
    );

    // Explicit assignment citation style (MLA) ALWAYS overrides profile default (APA).
    let explicit = run_intake(
        &data,
        &loaded,
        &IntakeRequest {
            job_id: "explicit-style".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "# Transit Essay\nWrite a 400 word essay using MLA citations.\n1. Compare rail and BRT.\n".into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today,
        },
    )
    .expect("explicit intake");
    assert_eq!(
        explicit.requirements.format_rules.citation_style.as_deref(),
        Some("MLA")
    );

    let bind = ProfileBind::read_from_job(&silent.layout).expect("bind");
    let pitch = profile_pitch_instructions(&bind, silent.requirements.output_mode);
    assert!(pitch.contains("APA"));
    assert!(pitch.contains("Active voice"));
    assert!(pitch.contains("Varsity debater"));
    assert!(pitch.contains("do not repeat personal details verbatim"));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn route_resolution_enforces_opt_in_and_pipeline_emits_stage_progress() {
    let data = temp_data_dir("routes-progress");
    let cfg = Config::default();

    // Disabled CLI & metered routes must refuse without silent fallback.
    for disabled in ["codex", "claude", "gemini", "grok", "openrouter"] {
        let err = resolve_route_adapter(disabled, &cfg, None, Duration::from_secs(5))
            .err()
            .expect("disabled route must fail");
        assert!(
            err.contains("disabled by default"),
            "unexpected error for {disabled}: {err}"
        );
    }
    let unknown_err = resolve_route_adapter("unknown-vendor", &cfg, None, Duration::from_secs(5))
        .err()
        .expect("unknown route must fail");
    assert!(unknown_err.contains("unknown route"));

    // Local loopback resolves cleanly by default.
    let local = resolve_route_adapter("local-openai", &cfg, None, Duration::from_secs(5))
        .expect("local-openai resolves");
    assert_eq!(local.id(), "local-openai");

    // Pipeline with progress callback emits stages 2..=9 in order and never leaks about_me into meta.
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Civics".into()),
        about_me: Some("PRIVATE_BIO_SENTINEL_42".into()),
        style_guide: Some("APA".into()),
        writing_preferences: Some("PRIVATE_PREF_SENTINEL_99".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "progress-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "# Urban Transit\nWrite a 200 word essay.\n1. Explain transit benefits.\n2. Address cost tradeoffs.\n".into(),
            }],
            explicit_date: Some("2026-12-14".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )
    .expect("intake");

    let route = MockProgressRoute;
    let mut seen: Vec<StageProgress> = Vec::new();
    let res = run_pipeline_with_policy_and_progress(
        &data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&route, "mock-writer".into()),
            judge: (&route, "mock-judge".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Classic,
            ..PipelinePolicyConfig::default()
        },
        |ev| seen.push(ev),
    )
    .expect("pipeline");

    let stage_nums: Vec<usize> = seen.iter().map(|s| s.stage_number).collect();
    assert_eq!(stage_nums, vec![2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(seen.first().map(|s| s.stage_name), Some("research"));
    assert_eq!(seen.last().map(|s| s.stage_name), Some("voice"));

    // Privacy invariant: personal bio & preferences never leak into deliverable-meta.json.
    let meta = fs::read_to_string(&res.delivery.meta_path).expect("meta");
    assert!(!meta.contains("PRIVATE_BIO_SENTINEL_42"));
    assert!(!meta.contains("PRIVATE_PREF_SENTINEL_99"));

    let _ = fs::remove_dir_all(data.root());
}
