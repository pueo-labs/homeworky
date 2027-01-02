//! By default, moderate homework gets one direct draft and its checks. Long work, work with
//! supplied readings and explicitly staged runs keep the section-by-section path.

use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use homeworky::adaptive::read_adaptive_decisions;
use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};

const ESSAY: &str = "# City parks\nWrite a 400 to 600 word essay.\n1. Explain two benefits of parks.\n2. Explain one cost.\n3. Recommend a policy.\n";

const PARKS: &str = "Parks give people a free place to exercise and meet. They cost money to keep clean. The city should fund one new park each year.";

/// Answers every call, except that the first `failures` calls fail.
struct Route {
    failures: usize,
    reply: &'static str,
    calls: AtomicUsize,
    stages_seen: Mutex<Vec<&'static str>>,
    prompts: Mutex<Vec<String>>,
}

impl Route {
    fn new(failures: usize) -> Self {
        Self {
            failures,
            reply: PARKS,
            calls: AtomicUsize::new(0),
            stages_seen: Mutex::new(Vec::new()),
            prompts: Mutex::new(Vec::new()),
        }
    }
}

impl RouteAdapter for Route {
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
        self.prompts.lock().expect("lock").push(req.user.clone());
        if self.calls.fetch_add(1, Ordering::AcqRel) < self.failures {
            return Err(RouteError::QuotaExhausted {
                route: "local-openai".into(),
                resets_at: None,
                detail: "stand-in failure".into(),
            });
        }
        Ok(ModelReply {
            text: self.reply.into(),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(100),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

fn job(tag: &str, sources: Vec<IntakeSource>) -> (DataDir, IntakeResult) {
    let root =
        std::env::temp_dir().join(format!("homeworky-one-draft-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(root);
    let profile = Profile {
        id: "sam".into(),
        name: "Sam".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        locale: "en-US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: tag.into(),
            sources,
            explicit_date: Some("2026-12-07".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake");
    (data, intake)
}

fn pasted(text: &str) -> Vec<IntakeSource> {
    vec![IntakeSource::PastedText {
        label: "assignment.md".into(),
        content: text.into(),
    }]
}

/// Runs the job and returns the stage names, or the error text.
fn run(
    data: &DataDir,
    intake: &IntakeResult,
    route: &Route,
    mode: ExecutionMode,
    resume: bool,
) -> Result<Vec<&'static str>, String> {
    route.stages_seen.lock().expect("lock").clear();
    run_pipeline_with_policy_and_progress(
        data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (route, "writer".into()),
            judge: (route, "judge".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume,
        },
        &PipelinePolicyConfig {
            mode,
            ..PipelinePolicyConfig::default()
        },
        |p| route.stages_seen.lock().expect("lock").push(p.stage_name),
    )
    .map_err(|e| e.to_string())?;
    Ok(route.stages_seen.lock().expect("lock").clone())
}

#[test]
fn a_moderate_essay_gets_one_direct_draft_by_default() {
    let (data, intake) = job("moderate", pasted(ESSAY));
    let route = Route::new(0);
    let stages = run(&data, &intake, &route, ExecutionMode::Auto, false).expect("run");
    assert!(!stages.contains(&"outline"), "{stages:?}");
    assert!(route.calls.load(Ordering::Acquire) <= 3);
    let decisions = read_adaptive_decisions(&intake.layout);
    assert_eq!(decisions[0].action, "direct_answer");
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn a_direct_draft_gets_its_formulas_checked_in_the_handoff() {
    let (data, intake) = job("direct-math", pasted(ESSAY));
    let route = Route {
        reply: "Upkeep is $\\frac{12}{4} = 3$ dollars a visit.\n\n$$5 \\times 3 = 16$$\n\nThe city should fund parks.",
        ..Route::new(0)
    };
    let stages = run(&data, &intake, &route, ExecutionMode::Auto, false).expect("run");
    assert!(!stages.contains(&"outline"), "{stages:?}");
    let handoff = fs::read_to_string(intake.layout.handoff_path()).expect("handoff");
    let check = handoff.split("## Math check").nth(1).expect("math check");
    let check = check.split("\n## ").next().unwrap_or_default();
    assert!(check.contains("1 to check, listed at the top"), "{check}");
    let top = handoff.split("## About this draft").next().unwrap();
    assert!(top.contains("the left side works out to 15"), "{top}");
    assert_eq!(handoff.matches("works out to 15").count(), 1, "{handoff}");
    assert!(!check.contains("12"), "{check}");
}

#[test]
fn classic_mode_still_writes_section_by_section() {
    let (data, intake) = job("classic", pasted(ESSAY));
    let route = Route::new(0);
    let stages = run(&data, &intake, &route, ExecutionMode::Classic, false).expect("run");
    assert!(stages.contains(&"outline"), "{stages:?}");
    let decisions = read_adaptive_decisions(&intake.layout);
    assert_eq!(decisions[0].action, "draft_multi_section");
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn a_long_paper_keeps_the_staged_path() {
    let long = ESSAY.replace("400 to 600 word", "2500 to 3000 word");
    let (data, intake) = job("long", pasted(&long));
    let route = Route::new(0);
    let stages = run(&data, &intake, &route, ExecutionMode::Auto, false).expect("run");
    assert!(stages.contains(&"outline"), "{stages:?}");
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn a_failed_direct_draft_restarts_the_same_way_on_resume() {
    let (data, intake) = job("resume", pasted(ESSAY));
    let route = Route::new(1);
    run(&data, &intake, &route, ExecutionMode::Auto, false).expect_err("first call fails");
    let stages = run(&data, &intake, &route, ExecutionMode::Auto, true).expect("resume");
    assert!(!stages.contains(&"outline"), "{stages:?}");
    assert!(intake.layout.output_dir().join("deliverable.md").is_file());
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn resuming_a_staged_run_keeps_its_outline() {
    let (data, intake) = job("staged-resume", pasted(ESSAY));
    fs::create_dir_all(intake.layout.outline_path().parent().expect("parent")).expect("dir");
    fs::write(
        intake.layout.outline_path(),
        "# Outline\n\n## Benefits\n- Exercise\n\n## Cost\n- Upkeep\n",
    )
    .expect("outline");
    let route = Route::new(0);
    run(&data, &intake, &route, ExecutionMode::Auto, true).expect("resume");
    let outline = fs::read_to_string(intake.layout.outline_path()).expect("outline");
    assert!(!outline.contains("Fast Path"), "{outline}");
    let _ = fs::remove_dir_all(data.root());
}

/// A job with the essay and one attached reading that holds a distinctive fact.
fn job_with_reading(tag: &str, assignment: &str) -> (DataDir, IntakeResult) {
    let file =
        std::env::temp_dir().join(format!("homeworky-reading-{tag}-{}.md", std::process::id()));
    fs::write(
        &file,
        "# City parks survey\n\nThe city parks survey found that 7413 residents visit parks each week, and that parks cost 2 dollars per resident.\n",
    )
    .expect("reading");
    let mut sources = pasted(assignment);
    sources.push(IntakeSource::ReadingFile(file.clone()));
    let made = job(tag, sources);
    let _ = fs::remove_file(file);
    made
}

#[test]
fn an_attached_reading_keeps_the_staged_path_on_the_first_run() {
    let (data, intake) = job_with_reading("reading-auto", ESSAY);
    let route = Route::new(0);
    let stages = run(&data, &intake, &route, ExecutionMode::Auto, false).expect("run");
    assert!(stages.contains(&"outline"), "{stages:?}");
    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn a_direct_draft_sees_the_attached_reading() {
    let short = "In no more than 100 words, explain what the city parks survey found.";
    for (tag, text, mode) in [
        ("reading-fast", ESSAY, ExecutionMode::Fast),
        ("reading-short", short, ExecutionMode::Auto),
    ] {
        let (data, intake) = job_with_reading(tag, text);
        let route = Route::new(0);
        run(&data, &intake, &route, mode, false).expect("run");
        let first = route.prompts.lock().expect("lock")[0].clone();
        assert!(first.contains("7413 residents"), "{tag}: {first}");
        let _ = fs::remove_dir_all(data.root());
    }
}

/// Runs each text by default and checks which path it really took.
#[test]
fn length_and_kind_of_work_decide() {
    const TASKS: &str = "\n1. Explain one cause.\n2. Explain one effect.\n3. Give an example.\n";
    let cases = [
        ("a", "Write a 400 to 600 word essay on tides.", true),
        ("b", "Write at least 900 words on tides.", true),
        ("c", "Write at least 2000 words on tides.", false),
        ("d", "Write a 2 page essay on tides.", true),
        ("e", "Write a 10 page essay on tides.", false),
        ("f", "Explain how tides work.", true),
        ("g", "Write a term paper on tides.", false),
        (
            "h",
            "R\u{e9}digez votre m\u{e9}moire de master sur les mar\u{e9}es.",
            false,
        ),
        ("i", "Write a 500 word literature review on tides.", true),
        ("j", "Write a 2,500-word essay on tides.", false),
        ("k", "Write a 10-page essay on tides.", false),
        ("l", "Write three essays of 600 words each on tides.", false),
        ("m", "Write my dissertation on tides.", false),
        ("q", "Write about tides.\nWord count: 2500", false),
        ("r", "Write about tides.\n| Words | 2500 |", false),
        (
            "s",
            "Write three responses of 300 words each on tides.",
            false,
        ),
        (
            "t",
            "Write about tides. Introduction 300 words, method 600 words, discussion 800 words.",
            false,
        ),
        (
            "u",
            "Read Chapter 12, pages 40 to 55, and explain tides.",
            true,
        ),
        ("v", "Explain what a literature review is.", true),
        (
            "n",
            "Explain photosynthesis and state your hypothesis.",
            true,
        ),
        ("o", "Escribe 2.500 palabras sobre las mareas.", false),
        (
            "p",
            "\u{6f6e}\u{6c50}\u{306b}\u{3064}\u{3044}\u{3066}3000\u{5b57}\u{3067}\u{8ff0}\u{3079}\u{3088}\u{3002}",
            false,
        ),
    ];
    for (tag, text, direct) in cases {
        for (suffix, tasks) in [("bare", ""), ("tasks", TASKS)] {
            let (data, intake) = job(
                &format!("len-{tag}-{suffix}"),
                pasted(&format!("{text}{tasks}")),
            );
            let route = Route::new(0);
            let stages = run(&data, &intake, &route, ExecutionMode::Auto, false).expect("run");
            assert_eq!(!stages.contains(&"outline"), direct, "{suffix}: {text}");
            let _ = fs::remove_dir_all(data.root());
        }
    }
}

#[test]
fn most_bundled_examples_get_one_direct_draft() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut staged = Vec::new();
    for entry in fs::read_dir(dir).expect("examples") {
        let path = entry.expect("entry").path();
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        if !name.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read");
        let (data, intake) = job(&format!("ex-{}", &name[..2]), pasted(&text));
        if !homeworky::scope::one_draft_is_enough(&intake.requirements, &text) {
            staged.push(name);
        }
        let _ = fs::remove_dir_all(data.root());
    }
    assert!(staged.is_empty(), "{staged:?}");
}
