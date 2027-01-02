//! Figure blocks from the draft to the delivered files, the `homeworky figure` command, and the
//! figure reference (Issue #76).

use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{PipelineRunOptions, VoiceOptions, run_full_pipeline, run_retune};
use homeworky::figures::{kind_names, render};
use homeworky::harness::{HarnessConfig, run_student_agent_harness};
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::json::{self, JsonValue};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{
    PolishEditKind, should_accept_qa_fix, should_accept_whole_draft_revision,
    verify_polish_claim_preservation,
};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};
use homeworky::schema::Requirements;

static SEQ: AtomicU64 = AtomicU64::new(1);

/// A folder of its own, removed when the test ends.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("homeworky-fig-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PETS: &str = r#"{"kind":"bar_chart","title":"Favorite pets","x_label":"Pet","y_label":"Students","categories":["Dog","Cat","Fish"],"values":[9,7,3]}"#;
const IMPOSSIBLE: &str = r#"{"kind":"triangle","title":"Fence","a":1,"b":2,"c":10}"#;

/// Answers every stage and keeps the prompts of the calls that write the draft.
struct Writer {
    draft: String,
    writing_prompts: Mutex<Vec<String>>,
}

impl RouteAdapter for Writer {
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
        let system = req.system.to_ascii_lowercase();
        let text = if system.contains("outline") && system.contains("## ") {
            "# Outline\n\n## Pets\n- Show the survey [T1]\n".to_owned()
        } else if system.contains("qa reviewer") {
            "Plausible and grounded. No changes needed.".to_owned()
        } else {
            self.writing_prompts.lock().unwrap().push(req.user.clone());
            self.draft.clone()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(35),
            finish_reason: Some("stop".into()),
        })
    }
}

struct Delivered {
    requirements: Requirements,
    output: PathBuf,
    deliverable: String,
    handoff: String,
    prompts: Vec<String>,
}

fn take_in(temp: &Temp, assignment: &str) -> (DataDir, IntakeResult) {
    let data = DataDir::new(temp.0.join("data"));
    let profile = Profile {
        id: "me".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(4),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("profile");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "pets".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.md".into(),
                content: assignment.into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");
    (data, intake)
}

fn deliver(temp: &Temp, assignment: &str, draft: &str, retune: bool) -> Delivered {
    let (data, intake) = take_in(temp, assignment);
    let route = Writer {
        draft: draft.into(),
        writing_prompts: Mutex::new(Vec::new()),
    };
    let opts = PipelineRunOptions {
        writer: (&route, "mock-model".into()),
        judge: (&route, "mock-model".into()),
        versions: 1,
        max_loops: 0,
        voice: VoiceOptions::default(),
        resume: false,
    };
    let result = run_full_pipeline(&data, &intake.layout, &opts).expect("pipeline");
    let path = result.delivery.deliverable_path;
    let deliverable = fs::read_to_string(&path).expect("deliverable");
    let output = intake.layout.output_dir().to_path_buf();
    let handoff = fs::read_to_string(output.join("handoff.md")).expect("handoff");
    if retune {
        run_retune(
            &intake.layout,
            "Make it shorter",
            Some((&route, "mock-model")),
            Some((&route, "mock-model")),
            &opts.voice,
        )
        .expect("retune");
    }
    Delivered {
        requirements: intake.requirements,
        output,
        deliverable,
        handoff,
        prompts: route.writing_prompts.into_inner().unwrap(),
    }
}

#[test]
fn a_good_block_is_drawn_and_a_bad_one_is_explained() {
    let temp = Temp::new("deliver");
    let draft = format!(
        "## Pets\n\nNine students chose dogs, seven chose cats and three chose fish.\n\n```figure\n{PETS}\n```\n\nThe fence has three sides.\n\n```figure\n{IMPOSSIBLE}\n```\n\nDogs were the most popular pet.\n"
    );
    let done = deliver(
        &temp,
        "# Pet survey\n1. Draw a bar graph of the survey: 9 dogs, 7 cats, 3 fish.\n",
        &draft,
        false,
    );

    let svg = fs::read_to_string(done.output.join("figures").join("figure-1.svg")).expect("svg");
    assert_eq!(svg, render(PETS).unwrap().svg);
    assert!(
        done.deliverable.contains("](figures/figure-1.svg)")
            && done.deliverable.contains("Dog: 9; Cat: 7; Fish: 3"),
        "{}",
        done.deliverable
    );
    // The impossible triangle does not take the rest of the work down with it.
    assert!(!done.deliverable.contains("```"), "{}", done.deliverable);
    assert!(done.deliverable.contains("Figure 2 could not be drawn"));
    assert!(done.deliverable.contains("Dogs were the most popular pet."));
    assert!(!done.output.join("figures").join("figure-2.svg").exists());
    assert!(done.output.join("figures").join("figure-2.json").is_file());
    assert!(
        done.handoff.contains("`figure-2` was NOT drawn") && done.handoff.contains("longer than"),
        "{}",
        done.handoff
    );
    assert!(done.prompts.iter().any(|p| p.contains("```figure")));
}

#[test]
fn work_without_a_drawing_is_left_alone() {
    let temp = Temp::new("plain");
    let done = deliver(
        &temp,
        "# Pets\n1. Explain in two sentences why dogs need daily walks.\n",
        "## Pets\n\nDogs need walks to stay healthy. Walks also keep them calm.\n",
        false,
    );
    assert!(!done.output.join("figures").exists());
    assert!(!done.handoff.contains("## Figures"));
    assert_ne!(done.prompts, Vec::<String>::new());
    for prompt in &done.prompts {
        assert!(!prompt.contains("figure"), "{prompt}");
    }
}

#[test]
fn retune_keeps_the_figures_of_the_archived_draft() {
    let temp = Temp::new("retune");
    let draft = format!("## Pets\n\nHere is the survey.\n\n```figure\n{PETS}\n```\n");
    let done = deliver(&temp, "# Pets\n1. Draw a bar graph.\n", &draft, true);
    assert!(done.output.join("figures").join("figure-1.svg").is_file());
    let copies = count_files(&temp.0, "figure-1.svg");
    assert!(copies >= 2, "{copies} copies");
}

#[test]
fn a_blocked_figures_folder_does_not_cost_the_deliverable() {
    let temp = Temp::new("blocked");
    let (data, intake) = take_in(&temp, "# Pets\n1. Draw a bar graph.\n");
    let output = intake.layout.output_dir().to_path_buf();
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("figures"), "in the way").unwrap();
    let route = Writer {
        draft: format!("## Pets\n\nDogs won the survey.\n\n```figure\n{PETS}\n```\n"),
        writing_prompts: Mutex::new(Vec::new()),
    };
    let opts = PipelineRunOptions {
        writer: (&route, "mock-model".into()),
        judge: (&route, "mock-model".into()),
        versions: 1,
        max_loops: 0,
        voice: VoiceOptions::default(),
        resume: false,
    };
    let result = run_full_pipeline(&data, &intake.layout, &opts).expect("pipeline");
    let text = fs::read_to_string(result.delivery.deliverable_path).expect("deliverable");
    assert!(text.contains("Dogs won the survey."), "{text}");
    assert!(
        text.contains("Figure 1 could not be drawn") && !text.contains("figure-1.svg"),
        "{text}"
    );
    let handoff = fs::read_to_string(output.join("handoff.md")).expect("handoff");
    assert!(
        handoff.contains("`figure-1` was NOT drawn") && handoff.contains("could not be written"),
        "{handoff}"
    );
    assert!(!handoff.contains("Fix `figures/"), "{handoff}");
    let kept = fs::read_to_string(output.join("figures")).unwrap();
    assert_eq!(kept, "in the way");
}

#[test]
fn a_study_guide_retune_still_reports_the_figures() {
    let temp = Temp::new("guide");
    let (data, intake) = take_in(&temp, "# Pets\n1. Draw a bar graph.\n");
    let route = Writer {
        draft: format!(
            "## Pets\n\nHere.\n\n```figure\n{PETS}\n```\n\nAnd.\n\n```figure\n{IMPOSSIBLE}\n```\n"
        ),
        writing_prompts: Mutex::new(Vec::new()),
    };
    let opts = PipelineRunOptions {
        writer: (&route, "mock-model".into()),
        judge: (&route, "mock-model".into()),
        versions: 1,
        max_loops: 0,
        voice: VoiceOptions::default(),
        resume: false,
    };
    run_full_pipeline(&data, &intake.layout, &opts).expect("pipeline");
    let feedback = "Redo the study guide";
    run_retune(&intake.layout, feedback, None, None, &opts.voice).expect("retune");
    let handoff = fs::read_to_string(intake.layout.handoff_path()).expect("handoff");
    assert!(
        handoff.contains("`figure-2` was NOT drawn") && handoff.contains("`figures/figure-1.svg`"),
        "{handoff}"
    );
    let guide = fs::read_to_string(intake.layout.study_guide_path()).expect("guide");
    assert!(!guide.contains("\"kind\""), "{guide}");
}

/// Writes an impossible figure, tries to finish, then repairs it.
struct Agent {
    turn: AtomicU64,
    seen: Mutex<Vec<String>>,
}

impl RouteAdapter for Agent {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn probed_context_window(&self, _model: &str) -> Option<u64> {
        Some(8_192)
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "Plausible and grounded. No changes needed.".into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(35),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        self.seen.lock().unwrap().push(format!("{req:?}"));
        let section = |spec: &str| {
            let body = format!("Nine students chose dogs.\n\n```figure\n{spec}\n```");
            (
                "write_section",
                JsonValue::Object(vec![
                    ("heading".into(), JsonValue::string("Pets")),
                    ("body".into(), JsonValue::string(body)),
                ]),
            )
        };
        let (name, arguments) = match self.turn.fetch_add(1, Ordering::Relaxed) {
            0 => section(IMPOSSIBLE),
            2 => section(PETS),
            _ => (
                "finish_draft",
                JsonValue::Object(vec![("summary".into(), JsonValue::string("Done"))]),
            ),
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments,
            }],
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(40),
            completion_tokens: Some(35),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

#[test]
fn the_agent_repairs_a_figure_before_it_can_finish() {
    let temp = Temp::new("agent");
    let (_, intake) = take_in(
        &temp,
        "# Pet survey\n1. Draw a bar graph of the survey: 9 dogs, 7 cats, 3 fish.\n",
    );
    let agent = Agent {
        turn: AtomicU64::new(0),
        seen: Mutex::new(Vec::new()),
    };
    fs::write(intake.layout.sources_path(), "").expect("sources");
    run_student_agent_harness(
        &intake.layout,
        &intake.requirements,
        &ProfileBind::read_from_job(&intake.layout).expect("bind"),
        &agent,
        &HarnessConfig::for_model("mock-model"),
        |_| {},
    )
    .expect("agent");
    let seen = agent.seen.into_inner().unwrap().join("\n");
    assert!(
        seen.contains("```figure"),
        "the agent was not told about figures"
    );
    assert!(seen.contains("FIGURE ERROR") && seen.contains("longer than"));
    let draft = fs::read_to_string(intake.layout.draft_dir().join("full-draft.md")).expect("draft");
    assert!(
        draft.contains("bar_chart") && !draft.contains("triangle"),
        "{draft}"
    );
}

#[test]
fn a_revision_may_not_lose_or_break_a_figure() {
    let temp = Temp::new("guards");
    let draft = format!("## Pets\n\nHere is the survey of our class.\n\n```figure\n{PETS}\n```\n");
    let reqs = deliver(&temp, "# Pets\n1. Draw a bar graph.\n", &draft, false).requirements;
    let better = draft.replace("Here is", "This is");
    let lost = "## Pets\n\nThis is the survey of our class.\n".to_owned();
    let broken = better.replace("[9,7,3]", "[9,7]");
    let changed = better.replace("[9,7,3]", "[9,7,4]");
    let ids = HashSet::new();

    assert_eq!(
        should_accept_whole_draft_revision(&draft, &better, &reqs),
        Ok(())
    );
    assert!(should_accept_qa_fix(&draft, &better, &reqs, &ids));
    for bad in [&lost, &broken] {
        let why = should_accept_whole_draft_revision(&draft, bad, &reqs).unwrap_err();
        assert!(why.contains("figure"), "{why}");
        assert!(!should_accept_qa_fix(&draft, bad, &reqs, &ids));
    }
    // Polish is about wording, so it may not touch the data either.
    let (kind, why) = verify_polish_claim_preservation(&draft, &changed, &temp.0, &[]);
    assert_eq!(kind, PolishEditKind::RejectedPreservedQaDraft);
    assert!(why.iter().any(|v| v.contains("figure")), "{why:?}");
}

fn count_files(dir: &Path, name: &str) -> usize {
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.path().is_dir() {
                    count_files(&e.path(), name)
                } else {
                    usize::from(e.file_name() == name)
                }
            })
            .sum()
    })
}

fn cli(args: &[&str], stdin: &str) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = homeworky::cli::run(&args, &mut Cursor::new(stdin), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn the_command_draws_a_file_and_standard_input() {
    let temp = Temp::new("cli");
    let spec = temp.0.join("pets.json");
    fs::write(&spec, PETS).unwrap();
    let spec = spec.to_string_lossy().into_owned();

    let (code, out, err) = cli(&["figure", &spec], "");
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.contains("pets.svg") && out.contains("Dog: 9"), "{out}");
    let svg = temp.0.join("pets.svg");
    assert_eq!(fs::read_to_string(&svg).unwrap(), render(PETS).unwrap().svg);
    // Drawing again replaces our own file.
    assert_eq!(cli(&["figure", &spec], "").0, 0);

    // Not when somebody changed it.
    let edited = fs::read_to_string(&svg).unwrap().replace("Dog", "Hound");
    fs::write(&svg, &edited).unwrap();
    let (code, _, err) = cli(&["figure", &spec], "");
    assert!(code == 2 && err.contains("edited"), "{code} {err}");
    assert_eq!(fs::read_to_string(&svg).unwrap(), edited);

    let named = temp.0.join("other.svg").to_string_lossy().into_owned();
    let (code, out, _) = cli(&["figure", "-", "--out", &named, "--json"], PETS);
    assert_eq!(code, 0);
    let report = json::parse(&out).unwrap();
    assert_eq!(report.get_str("kind"), Some("bar_chart"));
    assert_eq!(report.get_str("path"), Some(named.as_str()));
}

#[test]
fn the_command_refuses_without_writing() {
    let temp = Temp::new("refuse");
    let out = temp.0.join("out.svg");
    let named = out.to_string_lossy().into_owned();
    let (code, _, err) = cli(&["figure", "-", "--out", &named], IMPOSSIBLE);
    assert_eq!(code, 1);
    assert!(err.contains("longer than"), "{err}");
    assert!(!out.exists());

    // A picture from somewhere else is never replaced.
    fs::write(&out, "<svg>mine</svg>").unwrap();
    assert_eq!(cli(&["figure", "-", "--out", &named], PETS).0, 2);
    assert_eq!(fs::read_to_string(&out).unwrap(), "<svg>mine</svg>");

    let spec = temp.0.join("spec.svg");
    fs::write(&spec, PETS).unwrap();
    assert_eq!(cli(&["figure", &spec.to_string_lossy()], "").0, 2);
    assert_eq!(fs::read_to_string(&spec).unwrap(), PETS);

    let png = temp.0.join("a.png").to_string_lossy().into_owned();
    for args in [
        &["figure"][..],
        &["figure", "-"],
        &["figure", "-", "--out"],
        &["figure", "-", "--out", &png],
        &["figure", "a.json", "b.json"],
        &["figure", "a.json", "--nope"],
        &["figure", "--example", "pie"],
    ] {
        let (code, _, err) = cli(args, PETS);
        assert_eq!(code, 2, "{args:?}");
        assert!(err.contains("error:"), "{args:?}: {err}");
    }
    let missing = temp.0.join("none.json").to_string_lossy().into_owned();
    assert_eq!(cli(&["figure", &missing], "").0, 1);
    let huge = " ".repeat(homeworky::figures::MAX_SPEC_BYTES + 10) + PETS;
    fs::remove_file(&out).unwrap();
    assert_eq!(cli(&["figure", "-", "--out", &named], &huge).0, 1);
}

#[test]
fn every_kind_has_an_example_that_the_command_draws() {
    let temp = Temp::new("kinds");
    let named = temp.0.join("x.svg").to_string_lossy().into_owned();
    let (code, list, _) = cli(&["figure", "--list"], "");
    assert_eq!(code, 0);
    assert_eq!(
        list.lines().collect::<Vec<_>>(),
        kind_names().collect::<Vec<_>>()
    );
    for kind in list.lines() {
        let (code, spec, _) = cli(&["figure", "--example", kind], "");
        assert_eq!(code, 0);
        let (code, _, err) = cli(&["figure", "-", "--out", &named], &spec);
        assert_eq!(code, 0, "{kind}: {err}");
    }
}

#[test]
fn the_reference_shows_every_kind_and_all_its_specs_draw() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join("figures.md");
    let text = fs::read_to_string(path)
        .expect("docs/figures.md")
        .replace("\r\n", "\n");
    assert!(!text.contains(['\u{2013}', '\u{2014}']));
    let mut drawn = 0;
    for block in text.split("```json\n").skip(1) {
        let spec = block.split("\n```").next().unwrap();
        render(spec).unwrap_or_else(|e| panic!("{spec}: {e}"));
        drawn += 1;
    }
    assert!(drawn >= 15, "only {drawn} examples were found");
    for kind in kind_names() {
        assert!(
            text.contains(&format!("`{kind}`")),
            "{kind} is not described"
        );
    }
}

#[test]
fn hostile_text_stays_text() {
    for field in ["title", "x_label", "y_label"] {
        let bad = "</text><script>alert(1)</script><image href='https://x.test/a.png'/>]]>";
        let spec = PETS.replacen(
            &format!("\"{field}\":\""),
            &format!("\"{field}\":\"{bad} "),
            1,
        );
        let svg = render(&spec).unwrap_or_else(|e| panic!("{field}: {e}")).svg;
        for tag in [
            "<script",
            "<image",
            "<a ",
            "<foreignObject",
            "<use",
            "<style",
        ] {
            assert!(!svg.contains(tag), "{field}: {tag}");
        }
    }
}
