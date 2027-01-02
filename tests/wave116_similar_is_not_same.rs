//! Similar text is not the same text, and what the student asks for wins.
//!
//! Cases from an independent test of agent mode: parallel trials, corrections, names that look
//! like markers, refrains, and retune requests.

use std::fs;
use std::sync::Mutex;

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress, run_retune_with_mode,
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
        route
            .reply(2)
            .contains("worded like [P1] in 'Trials'. Both are kept"),
        "{}",
        route.reply(2)
    );
    assert!(res.checks_passed, "{:?}", res.open_problems);
}

#[test]
fn an_insertion_always_inserts() {
    let j = job("insert-longer", LAB);
    let longer = format!("{TRIAL_1} We rinsed the flask afterwards.");
    let route = Scripted::new(vec![
        write("Trials", TRIAL_1),
        edit("P1", "insert_after", &longer),
        edit("P1", "delete", ""),
    ]);
    let res = run(&j, &route, None);
    let reply = route.reply(2);
    assert!(
        reply.contains("Applied insert_after") && reply.contains("Both are kept"),
        "{reply}"
    );
    // The writer can then remove one by name.
    assert_eq!(draft(&res).matches("fizzed at once").count(), 1);
    assert!(draft(&res).contains("rinsed the flask"));
}

const CONTROL: &str = "We filled a beaker with 200 mL of tap water and heated it on the same plate until it boiled. A thermometer hung in the middle of the beaker, and one of us read it every minute while another wrote the numbers down. The water boiled at 100 degrees.";
const SEEDLINGS: &str = "The seedlings on the window shelf were watered every second morning and turned a little so that all leaves got light. After two weeks we measured each of them with a ruler and wrote the heights in a table.";

/// Each pair says different things in nearly the same words.
fn parallel_pairs() -> Vec<(&'static str, String, &'static str, String)> {
    vec![
        (
            "Control run",
            CONTROL.into(),
            "Run with salt",
            CONTROL.replace("tap water", "tap water with 5 g of salt"),
        ),
        (
            "Plants in light",
            SEEDLINGS.into(),
            "Plants in darkness",
            SEEDLINGS
                .replace("on the window shelf", "in the closed cupboard")
                .replace(" so that all leaves got light", ""),
        ),
        (
            "Seedlings",
            SEEDLINGS.into(),
            "Mushrooms",
            SEEDLINGS.replace("seedlings", "mushrooms"),
        ),
        (
            "City",
            "Most people over sixty voted in the autumn election, and the clerks counted the ballots in the town hall until late at night before the result was read out on the steps.".into(),
            "Country",
            "Most people over sixty did not vote in the autumn election, and the clerks counted the ballots in the town hall until late at night before the result was read out on the steps.".into(),
        ),
    ]
}

#[test]
fn a_section_that_looks_alike_is_never_overwritten() {
    for (first, a, second, b) in parallel_pairs() {
        // As sections.
        let j = job("pair-sections", "Write a report about our observations.");
        let route = Scripted::new(vec![write(first, &a), write(second, &b)]);
        let res = run(&j, &route, None);
        let text = draft(&res);
        assert!(text.contains(&format!("## {first}\n\n{a}")), "{text}");
        assert!(text.contains(&format!("## {second}\n\n{b}")), "{text}");
        assert!(!res.rolled_back_to_best);
        assert!(res.checks_passed, "{second}: {:?}", res.open_problems);
        assert!(
            route.reply(2).contains("Both are kept"),
            "{}",
            route.reply(2)
        );

        // In a retune.
        let j = job("pair-retune", "Write a report about our observations.");
        run(&j, &Scripted::new(vec![write(first, &a)]), None);
        let res = run(
            &j,
            &Scripted::new(vec![write(second, &b)]),
            Some(&format!("Add a section '{second}' after '{first}'.")),
        );
        let text = draft(&res);
        assert!(text.contains(&format!("## {first}\n\n{a}")), "{text}");
        assert!(text.contains(&format!("## {second}\n\n{b}")), "{text}");
        assert!(res.checks_passed, "{second}: {:?}", res.open_problems);
    }
}

#[test]
fn a_paragraph_that_looks_alike_is_never_rolled_back() {
    // The last pairs come first: they used to be kept at first and rolled back at the end.
    for (_, a, second, b) in parallel_pairs().into_iter().rev() {
        let j = job("pair-paragraphs", "Write a report about our observations.");
        let route = Scripted::new(vec![
            write("Observations", &a),
            edit("P1", "insert_after", &b),
        ]);
        let res = run(&j, &route, None);
        assert!(
            draft(&res).contains(&format!("{a}\n\n{b}")),
            "{}",
            draft(&res)
        );
        assert!(!res.rolled_back_to_best);
        assert!(res.checks_passed, "{second}: {:?}", res.open_problems);
    }
}

#[test]
fn a_repeat_is_taken_out_without_losing_what_came_after_it() {
    let brief = "Write a report about seedlings.\n\n1. Describe how the seedlings were watered and measured.\n2. Explain what the heights in the table show about light.";
    let good = "Light explains the heights in the table, because the pots nearest to the glass grew twice as fast as the others.";
    let j = job("exact-repeat", brief);
    let route = Scripted::new(vec![
        write("Seedlings", SEEDLINGS),
        edit("P1", "insert_after", SEEDLINGS),
        edit("P2", "insert_after", good),
    ]);
    let res = run(&j, &route, None);
    let text = draft(&res);
    assert!(text.contains(good), "{text}");
    assert_eq!(text.matches("window shelf").count(), 1, "{text}");
    assert!(!res.rolled_back_to_best);
    assert!(res.checks_passed, "{:?}", res.open_problems);

    // Nobody can tell which copy in two sections is the right one.
    let j = job("repeat-elsewhere", brief);
    let route = Scripted::new(vec![
        write("Seedlings", SEEDLINGS),
        write("Results", &format!("{SEEDLINGS}\n\n{good}")),
    ]);
    let res = run(&j, &route, None);
    let text = draft(&res);
    assert!(text.contains(good) && !res.rolled_back_to_best, "{text}");
    assert!(
        res.open_problems
            .iter()
            .any(|p| p.contains("duplicate text")),
        "{:?}",
        res.open_problems
    );
}

#[test]
fn text_that_a_rollback_discards_is_named() {
    let j = job("undone", "Write a report about our observations.");
    let bad = "The two flasks held 12 + 30 = 45 drops, which surprised all of us that afternoon.";
    let route = Scripted::new(vec![
        write("Seedlings", SEEDLINGS),
        edit("P1", "insert_after", bad),
    ]);
    let (text, handoff) = deliver(&j, &route);
    assert!(!text.contains("two flasks"), "{text}");
    assert!(
        handoff.contains("starting with \"The two flasks held"),
        "{handoff}"
    );
    let undone = fs::read_to_string(j.intake.layout.notes_dir().join("undone-draft.md")).unwrap();
    assert!(undone.contains(bad));
}

#[test]
fn one_of_two_sections_that_look_alike_can_be_deleted_by_name() {
    let j = job("delete-twin", "Write a report about our observations.");
    let route = Scripted::new(vec![
        write("Seedlings", SEEDLINGS),
        write("Plants", &format!("{SEEDLINGS} Nobody forgot a day.")),
        edit("P1", "delete", ""),
    ]);
    let res = run(&j, &route, None);
    let text = draft(&res);
    assert!(!text.contains("## Seedlings"), "{}", route.reply(3));
    assert!(text.contains("Nobody forgot a day."), "{text}");
    assert!(!res.rolled_back_to_best);
}

#[test]
fn a_text_for_another_paragraph_needs_a_second_call() {
    let j = job("wrong-target", "Write a report about our observations.");
    let other = SEEDLINGS.replace("two weeks", "three weeks");
    let calls = || {
        vec![
            write("Water", CONTROL),
            write("Plants", SEEDLINGS),
            edit("P1", "replace", &other),
        ]
    };
    let route = Scripted::new(calls());
    let res = run(&j, &route, None);
    assert!(
        route.reply(3).contains("send the same call again"),
        "{}",
        route.reply(3)
    );
    assert!(draft(&res).contains(CONTROL));
    assert!(res.checks_passed, "{:?}", res.open_problems);

    let j = job("meant-target", "Write a report about our observations.");
    let mut twice = calls();
    twice.push(edit("P1", "replace", &other));
    let res = run(&j, &Scripted::new(twice), None);
    assert!(
        draft(&res).contains(&format!("## Water\n\n{other}")),
        "{}",
        draft(&res)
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
    for body in [
        body,
        "The valves make two sounds. First tone (S1). Second tone (S2).",
        "Der erste Ton ist dumpf. Man nennt ihn erster Herzton (S1), und er ist leise.",
        "Light lifts the electron to an excited level (S1). It then falls back.",
    ] {
        let j = job(
            "heart-again",
            include_str!("../examples/18-undergrad-economics-policy-brief-en.md"),
        );
        let (text, _) = deliver(&j, &Scripted::new(vec![write("Answer", body)]));
        assert!(text.contains(body), "{text}");
    }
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

const PARAGRAPHS: [&str; 3] = [
    "Nobody knows who built the first lighthouse on the northern cape, although two letters mention a fire kept there by monks.",
    "Fishermen paid for the second tower with a tax on herring, which the town council renewed every spring for thirty years.",
    "Visitors now climb the stairs for the view, and a small museum in the cellar shows the old lamp and its brass clockwork.",
];

fn three_paragraphs(tag: &str) -> Job {
    let j = job(
        tag,
        "Explain the history.\n\nThere were 36 ships and 48 sailors.",
    );
    let first = format!("{} It served 36 ships.", PARAGRAPHS[0]);
    let second = format!("{} It warned 48 sailors.", PARAGRAPHS[1]);
    let body = [first.as_str(), &second, PARAGRAPHS[2]].join("\n\n");
    run(&j, &Scripted::new(vec![write("History", &body)]), None);
    j
}

fn not_made(res: &HarnessRunResult) -> usize {
    res.open_problems
        .iter()
        .filter(|p| p.contains("was tried but not made"))
        .count()
}

#[test]
fn a_refused_request_stays_open_when_its_neighbour_is_edited() {
    // Another paragraph of the same section is edited after the refusal.
    let j = three_paragraphs("open-after-edit");
    let shorter = "Visitors now climb the stairs for the view over the cape.";
    let route = Scripted::new(vec![
        edit("P2", "delete", ""),
        edit("P3", "replace", shorter),
    ]);
    let res = run(
        &j,
        &route,
        Some("Remove the second paragraph and shorten the third."),
    );
    assert!(
        draft(&res).contains("herring") && draft(&res).contains(shorter),
        "{}\n{}",
        draft(&res),
        route.reply(2)
    );
    assert_eq!(not_made(&res), 1, "{:?}", res.open_problems);
    assert!(!res.checks_passed);
}

#[test]
fn two_refused_requests_are_both_reported() {
    let j = three_paragraphs("open-twice");
    let route = Scripted::new(vec![edit("P1", "delete", ""), edit("P2", "delete", "")]);
    let res = run(&j, &route, Some("Remove the first two paragraphs."));
    assert_eq!(not_made(&res), 2, "{:?}", res.open_problems);
}

#[test]
fn an_edit_of_a_paragraph_that_does_not_exist_is_reported() {
    let j = three_paragraphs("open-unknown");
    let route = Scripted::new(vec![edit("P9", "delete", "")]);
    let res = run(&j, &route, Some("Remove the last paragraph."));
    assert_eq!(not_made(&res), 1, "{:?}", res.open_problems);
    assert!(!res.checks_passed);
}

#[test]
fn a_request_that_was_carried_out_later_is_closed() {
    // The right paragraph after a wrong ID.
    let j = three_paragraphs("closed-unknown");
    let route = Scripted::new(vec![edit("P9", "delete", ""), edit("P3", "delete", "")]);
    let res = run(&j, &route, Some("Remove the last paragraph."));
    assert!(!draft(&res).contains("museum"));
    assert!(res.checks_passed, "{:?}", res.open_problems);

    // After another deletion `P1` names a different paragraph, which must not go unasked.
    let j = three_paragraphs("moved-id");
    let route = Scripted::new(vec![
        edit("P1", "delete", ""),
        write(
            "History",
            &format!(
                "{} It warned 48 sailors. It served 36 ships.",
                PARAGRAPHS[1]
            ),
        ),
        edit("P1", "delete", ""),
    ]);
    let res = run(&j, &route, Some("Remove the first paragraph."));
    assert!(draft(&res).contains("herring"), "{}", draft(&res));
}

#[test]
fn a_section_can_be_renamed_by_its_present_name() {
    let brief = "Write about places that change in winter.";
    let rename = || {
        (
            "write_section",
            vec![
                ("heading", "Early Days".to_owned()),
                ("rename_from", "Background".to_owned()),
            ],
        )
    };
    let j = job("rename-by-name", brief);
    run(&j, &Scripted::new(two_sections()), None);
    let res = run(
        &j,
        &Scripted::new(vec![rename()]),
        Some("Give the second section a better title."),
    );
    let text = draft(&res);
    assert!(text.contains("## Early Days\n\nNobody knows"), "{text}");
    assert!(!text.contains("## Background"), "{text}");
    assert!(res.checks_passed, "{:?}", res.open_problems);

    // Nobody asked for it here.
    let j = job("rename-unasked", brief);
    let mut calls = two_sections();
    calls.push(rename());
    let res = run(&j, &Scripted::new(calls), None);
    assert!(draft(&res).contains("## Background"), "{}", draft(&res));
}

fn rename(old: &str, new: &str) -> Call {
    (
        "write_section",
        vec![("heading", new.into()), ("rename_from", old.into())],
    )
}

#[test]
fn a_rename_that_was_refused_is_reported() {
    let brief = "Write about places that change in winter.";
    for (tag, old, new) in [
        ("rename-wrong", "Backgrounds", "Early Days"),
        ("rename-taken", "Background", "Opening"),
    ] {
        let j = job(tag, brief);
        run(&j, &Scripted::new(two_sections()), None);
        let res = run(
            &j,
            &Scripted::new(vec![rename(old, new)]),
            Some("Give the second section a better title."),
        );
        assert!(!res.checks_passed);
        assert_eq!(not_made(&res), 1, "{:?}", res.open_problems);

        let res = run(
            &j,
            &Scripted::new(vec![rename(old, new), rename("Background", "Early Days")]),
            Some("Give the second section a better title."),
        );
        assert!(draft(&res).contains("## Early Days"), "{}", draft(&res));
        assert!(res.checks_passed, "{:?}", res.open_problems);
    }
}

#[test]
fn the_handoff_names_figures_that_a_first_run_dropped() {
    let j = job("figures-run", "Write about the bus fares of the city.");
    let route = Scripted::new(vec![
        write(
            "Plan",
            "The plan cuts the fare by 60% for two years and costs $3.5 million a year to run.",
        ),
        write(
            "Plan",
            "The plan cuts the fare for two years and costs $3,500,000 a year to run.",
        ),
    ]);
    let (_, handoff) = deliver(&j, &route);
    assert!(
        handoff
            .contains("1. These figures were in an earlier draft and are not in this one: 60%.\n"),
        "{handoff}"
    );
}

#[test]
fn the_handoff_names_figures_that_a_retune_dropped() {
    let j = job("figures-gone", "Write about the bus fares of the city.");
    let old = "The plan cuts the fare by 60% for two years, from $2.50 to $1.00, and the whole system costs $60.0 million a year to run. Buses are 31% full at noon and carry 1200 riders.";
    let new = "The plan cuts the fare for two years, down to $1.00, and the whole system costs $60,000,000 a year to run. Buses are 31 percent full at noon and carry 1,200 riders.";
    let (_, handoff) = deliver(&j, &Scripted::new(vec![write("Plan", old)]));
    assert!(!handoff.contains("previous version"), "{handoff}");
    let route = Scripted::new(vec![write("Plan", new)]);
    let res = run_retune_with_mode(
        &j.intake.layout,
        "Make the plan section easier to read.",
        Some((&route, "writer")),
        None,
        &VoiceOptions::default(),
        ExecutionMode::Agent,
        None,
    )
    .unwrap();
    let handoff = fs::read_to_string(res.handoff_path).unwrap();
    assert!(
        handoff.contains(
            "1. These figures were in the previous version and are not in this one: 60%; $2.50.\n"
        ),
        "{handoff}"
    );
    let log = fs::read_to_string(j.intake.layout.work_dir().join("harness-session.jsonl")).unwrap();
    let last = log.lines().rfind(|l| l.contains("checks_passed=")).unwrap();
    assert!(last.contains("checks_passed=true"), "{last}");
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
    let res = run(&j, &Scripted::new(vec![write("Essay", &filler(110))]), None);
    assert!(!res.checks_passed);
    assert!(
        res.open_problems.iter().any(|p| p.contains("limit 2")),
        "{:?}",
        res.open_problems
    );
}

#[test]
fn page_limits_follow_the_line_spacing() {
    // Ten words a sentence, and two for the title and heading marks at most.
    for (tag, brief, sentences, problem) in [
        (
            "single",
            "Write an essay about winter, 1-2 pages single-spaced.",
            64,
            false,
        ),
        (
            "single-long",
            "Write an essay about winter, 1-2 pages single-spaced.",
            110,
            true,
        ),
        (
            "double",
            "Write an essay about winter, 1-2 pages double-spaced.",
            64,
            true,
        ),
        (
            "unknown",
            "Write an essay about winter, 1-2 pages.",
            64,
            false,
        ),
        (
            "unknown-long",
            "Write an essay about winter, 1-2 pages.",
            110,
            true,
        ),
    ] {
        let j = job(tag, brief);
        let res = run(
            &j,
            &Scripted::new(vec![write("Essay", &filler(sentences))]),
            None,
        );
        assert_eq!(
            res.open_problems.iter().any(|p| p.contains("page(s)")),
            problem,
            "{tag}: {:?}",
            res.open_problems
        );
        assert_eq!(
            res.checks_passed, !problem,
            "{tag}: {:?}",
            res.open_problems
        );
    }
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
