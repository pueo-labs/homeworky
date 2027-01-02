//! Similar text is not the same text, and what the student asks for wins.
//!
//! Cases from an independent test of agent mode: parallel trials, corrections, names that look
//! like markers, refrains, and retune requests.

use std::fs;
use std::sync::Mutex;

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::harness::{HarnessConfig, HarnessRunResult, run_student_agent_harness};
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ChatRole, ModelReply, ModelRequest, RouteAdapter,
    RouteError, RouteKind, ToolCall,
};

const LAB: &str = "Write a lab report on how fast metals react with acid. Describe each trial in its own section and compare the results.";
const LAB_WITH_DATA: &str = "Write a lab report on how fast metals react with acid. Trial 1: 0.50 g of magnesium in 25 mL of acid, 48 seconds, 31 degrees. Trial 2: 0.75 g of zinc in 20 mL of acid, 190 seconds, 24 degrees. Describe each trial in its own section and compare the results.";
const TRIAL_1: &str = "We placed 0.50 g of magnesium in a clean flask and poured 25 mL of acid over it from a measuring cylinder. The metal fizzed at once, and the last bubbles stopped after 48 seconds. The thermometer in the flask rose to 31 degrees before it slowly fell back to the temperature of the room.";
const TRIAL_2: &str = "We placed 0.75 g of zinc in a clean flask and poured 20 mL of acid over it from a measuring cylinder. The metal fizzed at once, and the last bubbles stopped after 190 seconds. The thermometer in the flask rose to 24 degrees before it slowly fell back to the temperature of the room.";

type Call = (&'static str, Vec<(&'static str, String)>);

struct Scripted {
    calls: Mutex<Vec<Call>>,
    seen: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(calls: Vec<Call>) -> Self {
        Self {
            calls: Mutex::new(calls),
            seen: Mutex::new(Vec::new()),
        }
    }

    /// The reply to call `n`, counted from 1.
    fn reply(&self, n: usize) -> String {
        self.seen.lock().unwrap()[n].clone()
    }
}

impl RouteAdapter for Scripted {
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
        Ok(ModelReply {
            text: "Looks complete.".into(),
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(1),
            completion_tokens: Some(1),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        let last = req
            .messages
            .iter()
            .rev()
            .find(|m| matches!(m.role, ChatRole::Tool | ChatRole::User));
        self.seen
            .lock()
            .unwrap()
            .push(last.map_or_else(String::new, |m| m.content.clone()));
        let mut calls = self.calls.lock().unwrap();
        let (name, args) = if calls.is_empty() {
            ("finish_draft", vec![("summary", "Done.".into())])
        } else {
            calls.remove(0)
        };
        Ok(ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "c".into(),
                name: name.into(),
                arguments: JsonValue::Object(
                    args.into_iter()
                        .map(|(k, v)| (k.into(), JsonValue::string(v)))
                        .collect(),
                ),
            }],
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(1),
            completion_tokens: Some(1),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

fn write(heading: &str, body: &str) -> Call {
    (
        "write_section",
        vec![("heading", heading.into()), ("body", body.into())],
    )
}

fn edit(id: &str, op: &str, text: &str) -> Call {
    (
        "edit_paragraph",
        vec![("id", id.into()), ("op", op.into()), ("text", text.into())],
    )
}

struct Job {
    data: DataDir,
    intake: IntakeResult,
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.data.root());
    }
}

fn job(tag: &str, assignment: &str) -> Job {
    let data = DataDir::new(std::env::temp_dir().join(format!(
        "homeworky-wave116-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    )));
    let profile = Profile {
        id: "p".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Undergraduate,
        language: "English".into(),
        location: None,
        locale: "en-US".into(),
        culture: "United States".into(),
        course: None,
        style_guide: None,
        writing_preferences: None,
        about_me: None,
        personal_notes: Vec::new(),
        learning_patterns: Vec::new(),
    };
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: tag.into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: assignment.into(),
            }],
            explicit_date: None,
            today: CivilDate::today_utc(),
            level_override: None,
        },
    )
    .unwrap();
    Job { data, intake }
}

fn run(j: &Job, route: &Scripted, feedback: Option<&str>) -> HarnessRunResult {
    let bind = ProfileBind::read_from_job(&j.intake.layout).unwrap();
    let mut cfg = HarnessConfig::for_model("writer");
    cfg.max_turns = Some(12);
    cfg.retune_feedback = feedback.map(str::to_owned);
    run_student_agent_harness(
        &j.intake.layout,
        &j.intake.requirements,
        &bind,
        route,
        &cfg,
        |_| {},
    )
    .unwrap()
}

fn draft(res: &HarnessRunResult) -> String {
    fs::read_to_string(&res.draft_path).unwrap()
}

#[test]
fn a_parallel_trial_gets_its_own_section() {
    for (tag, brief) in [("trial-plain", LAB), ("trial-data", LAB_WITH_DATA)] {
        let j = job(tag, brief);
        let route = Scripted::new(vec![write("Trial 1", TRIAL_1), write("Trial 2", TRIAL_2)]);
        let res = run(&j, &route, None);
        let text = draft(&res);
        assert!(text.contains(&format!("## Trial 1\n\n{TRIAL_1}")), "{text}");
        assert!(text.contains(&format!("## Trial 2\n\n{TRIAL_2}")), "{text}");
        assert!(
            !res.open_problems.iter().any(|p| p.contains("duplicate")),
            "{:?}",
            res.open_problems
        );
    }
}

#[test]
fn inserting_a_parallel_paragraph_keeps_the_existing_one() {
    let j = job("insert-parallel", LAB);
    let route = Scripted::new(vec![
        write("Trials", TRIAL_1),
        edit("P1", "insert_after", TRIAL_2),
    ]);
    let res = run(&j, &route, None);
    let text = draft(&res);
    assert!(text.contains(&format!("{TRIAL_1}\n\n{TRIAL_2}")), "{text}");
    assert!(
        route.reply(2).contains("text was kept"),
        "{}",
        route.reply(2)
    );
    assert!(res.checks_passed, "{:?}", res.open_problems);
}

#[test]
fn an_insertion_that_replaces_says_so() {
    let j = job("insert-longer", LAB);
    let longer = format!("{TRIAL_1} We rinsed the flask afterwards.");
    let route = Scripted::new(vec![
        write("Trials", TRIAL_1),
        edit("P1", "insert_after", &longer),
    ]);
    let res = run(&j, &route, None);
    assert_eq!(draft(&res).matches("fizzed at once").count(), 1);
    let reply = route.reply(2);
    assert!(
        reply.contains("nothing was inserted") && !reply.contains("Applied insert_after"),
        "{reply}"
    );
}

/// Prose without repeats, `n` sentences of ten words.
fn filler(n: usize) -> String {
    const NOUNS: &[&str] = &[
        "harbor", "garden", "market", "bridge", "school", "river", "forest", "station", "library",
        "valley", "museum", "village", "island", "meadow", "castle", "factory", "desert",
        "theater",
    ];
    const VERBS: &[&str] = &[
        "shelters",
        "feeds",
        "divides",
        "connects",
        "surprises",
        "teaches",
        "delays",
    ];
    (0..n)
        .map(|i| {
            format!(
                "Every {} quietly {} another {} when {} weather reaches {}.",
                NOUNS[i % 18],
                VERBS[i % 7],
                NOUNS[(i * 5 + 3) % 18],
                ["cold", "wet", "dry", "calm", "rough"][i % 5],
                NOUNS[(i * 7 + 1) % 18],
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_requested_addition_stays_even_over_the_limit() {
    let j = job(
        "over-limit",
        "Write an essay of 300 to 500 words about places that change in winter.",
    );
    run(&j, &Scripted::new(vec![write("Places", &filler(40))]), None);
    let added = [
        "My grandmother kept a brass lantern burning beside the ferry steps through every storm that winter, and nobody thanked her.",
        "Bakers on Mill Lane opened at four so that the night crews could warm their hands on fresh loaves.",
        "I remember the silence after the snow more clearly than any of the songs we learned that year.",
    ];
    let route = Scripted::new(
        added
            .iter()
            .map(|s| edit("P1", "insert_after", s))
            .collect(),
    );
    let res = run(
        &j,
        &route,
        Some("Add these three sentences. Go over the limit if needed."),
    );
    let text = draft(&res);
    for sentence in added {
        assert!(text.contains(sentence), "{sentence}\n{text}");
    }
    assert!(!res.rolled_back_to_best);
    // The length is reported and not hidden.
    assert!(!res.checks_passed);
    assert!(
        res.open_problems.iter().any(|p| p.contains("limit 500")),
        "{:?}",
        res.open_problems
    );
}

/// Runs the whole pipeline, which also lists the assignment as source `S1`.
fn deliver(j: &Job, route: &Scripted) -> (String, String) {
    let res = run_pipeline_with_policy_and_progress(
        &j.data,
        &j.intake.layout,
        &PipelineRunOptions {
            writer: (route, "writer".into()),
            judge: (route, "judge".into()),
            versions: 1,
            max_loops: 0,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Agent,
            force_full_pipeline: false,
            stage_policy: None,
            version_models: Vec::new(),
            max_turns: Some(8),
            review: false,
        },
        |_| {},
    )
    .unwrap();
    (
        fs::read_to_string(&res.delivery.deliverable_path).unwrap(),
        fs::read_to_string(&res.delivery.handoff_path).unwrap(),
    )
}

#[test]
fn names_that_look_like_a_source_are_left_alone() {
    // This assignment prints its data, so the brief itself is source S1.
    let j = job(
        "heart",
        include_str!("../examples/18-undergrad-economics-policy-brief-en.md"),
    );
    let body = "The valves between the chambers close, and this makes the first heart sound (S1). In a dye, light lifts an electron into the excited singlet state (S1), which lasts for nanoseconds.";
    let (text, handoff) = deliver(&j, &Scripted::new(vec![write("Answer", body)]));
    assert!(text.contains(body), "{text}");
    assert!(!handoff.contains("unsupported citation"), "{handoff}");
}

const PLANTS: &str = "Explain the frost experiment. There were 36 plants in the greenhouse and 12 died in the night. The city paid $60.0 million for the greenhouse.";

#[test]
fn a_correction_toward_the_assignment_is_accepted() {
    let j = job("correction", PLANTS);
    let first = "The gardeners left the vents open by mistake. Frost killed 36 of them before morning came. The greenhouse had cost $60.0 million to build.";
    let route = Scripted::new(vec![
        write("Result", first),
        edit("P1", "replace", &first.replace("36", "12")),
        edit(
            "P1",
            "replace",
            &first
                .replace("36", "12")
                .replace("$60.0 million", "$60,000,000"),
        ),
        // A figure that the assignment does not give is no correction.
        edit(
            "P1",
            "replace",
            &first
                .replace("36", "17")
                .replace("$60.0 million", "$60,000,000"),
        ),
    ]);
    let res = run(&j, &route, None);
    let text = draft(&res);
    assert!(text.contains("killed 12 of them"), "{text}");
    assert!(text.contains("$60,000,000"), "{text}");
    assert!(
        route.reply(4).contains("lose assignment figure(s) 12"),
        "{}",
        route.reply(4)
    );
}

#[test]
fn a_refrain_may_come_back() {
    let j = job(
        "refrain",
        "Write a song in verses with a chorus that comes back.",
    );
    let chorus = "Oh the lanterns burn for the boats tonight\nand the harbor bell rings low\ncome home, come home by the yellow light\nbefore the north winds blow";
    let verse = "My father mended nets by the door\nand counted the gulls at dawn\nhe never said what the sea was for\nbut he watched till the sails were gone";
    let route = Scripted::new(vec![
        write("Song", &format!("{verse}\n\n{chorus}")),
        edit(
            "P2",
            "insert_after",
            "The town slept under a quilt of snow\nwhile the tide crept over the stone\nand nobody cared to let me know\nthat I walked the pier alone",
        ),
        edit("P3", "insert_after", chorus),
    ]);
    let res = run(&j, &route, None);
    assert_eq!(
        draft(&res).matches("harbor bell").count(),
        2,
        "{}",
        route.reply(3)
    );
}

fn two_sections() -> Vec<Call> {
    vec![
        write("Opening", &filler(6)),
        write(
            "Background",
            "Nobody knows who built the first lighthouse on the northern cape, although two letters mention a fire kept there by monks.",
        ),
    ]
}

#[test]
fn the_student_can_remove_or_rename_a_section() {
    let brief = "Write about places that change in winter.";
    let j = job("remove-section", brief);
    run(&j, &Scripted::new(two_sections()), None);
    let route = Scripted::new(vec![edit("P2", "delete", ""), edit("P2", "delete", "")]);
    let res = run(&j, &route, Some("Remove the background section."));
    let text = draft(&res);
    assert!(
        !text.contains("lighthouse") && !text.contains("## Background"),
        "{text}"
    );
    assert!(text.contains("## Opening"), "{text}");
    assert!(res.checks_passed, "{:?}", res.open_problems);

    let j = job("rename-section", brief);
    run(&j, &Scripted::new(two_sections()), None);
    let background = two_sections()[1].1[1].1.clone();
    let route = Scripted::new(vec![write("The First Lighthouse", &background)]);
    let res = run(
        &j,
        &route,
        Some("Rename Background to The First Lighthouse."),
    );
    let text = draft(&res);
    assert!(
        text.contains("## The First Lighthouse") && !text.contains("## Background"),
        "{text}"
    );
    assert_eq!(text.matches("kept there by monks").count(), 1);
}

#[test]
fn a_request_that_was_not_carried_out_is_reported() {
    let j = job(
        "dropped-request",
        "Write about places that change in winter.",
    );
    run(&j, &Scripted::new(two_sections()), None);
    let route = Scripted::new(vec![edit("P2", "delete", "")]);
    let res = run(&j, &route, Some("Remove the background section."));
    assert!(draft(&res).contains("lighthouse"));
    assert!(!res.checks_passed);
    assert!(
        res.open_problems
            .iter()
            .any(|p| p.starts_with("a change to 'Background' was tried but not made")),
        "{:?}",
        res.open_problems
    );
}

#[test]
fn no_length_advice_while_the_number_of_parts_is_unknown() {
    let j = job(
        "six-sections",
        "Research paper on winter harbors, 1200 to 1500 words.",
    );
    let route = Scripted::new(vec![
        write("Introduction", &filler(9)),
        ("run_checks", Vec::new()),
    ]);
    run(&j, &route, None);
    assert!(
        !route.reply(1).contains("minimum 1200"),
        "{}",
        route.reply(1)
    );
    assert!(!route.reply(2).contains("add about"), "{}", route.reply(2));
    assert!(
        route.reply(3).contains("minimum 1200"),
        "{}",
        route.reply(3)
    );
}

#[test]
fn an_inserted_line_that_starts_with_a_number_sign_is_kept() {
    let j = job("number-sign", LAB);
    let route = Scripted::new(vec![
        write("Trials", TRIAL_1),
        edit(
            "P1",
            "insert_after",
            "# of trials: 3\n\nEach trial used a fresh flask.",
        ),
    ]);
    let res = run(&j, &route, None);
    assert!(draft(&res).contains("# of trials: 3"), "{}", draft(&res));
}

#[test]
fn a_page_limit_counts_for_the_checks() {
    let j = job(
        "pages",
        "Write an essay about winter harbors, maximum 2 pages.",
    );
    let res = run(&j, &Scripted::new(vec![write("Essay", &filler(70))]), None);
    assert!(!res.checks_passed);
    assert!(
        res.open_problems.iter().any(|p| p.contains("limit 2")),
        "{:?}",
        res.open_problems
    );
}

#[test]
fn a_concentration_is_not_a_paragraph_marker() {
    let j = job("concentration", "Describe the phosphorus solution.");
    let body =
        "The flask held white phosphorus in solvent.\n\n[P4] = 0.20 mol/L at the start of the run.";
    let res = run(&j, &Scripted::new(vec![write("Answer", body)]), None);
    assert!(draft(&res).contains("[P4] = 0.20 mol/L"));
    let bind = ProfileBind::read_from_job(&j.intake.layout).unwrap();
    let out = homeworky::deliver::run_voice_and_deliver(
        &j.intake.layout,
        &j.intake.requirements,
        &bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .unwrap();
    let text = fs::read_to_string(out.deliverable_path).unwrap();
    assert!(text.contains("[P4] = 0.20 mol/L"), "{text}");
}
