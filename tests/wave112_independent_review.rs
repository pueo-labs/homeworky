//! Wave 112: the writer sees the whole assignment, and a fresh reviewer backs verdicts with quotes.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::fun::FunTone;
use homeworky::harness::{HarnessConfig, evaluate_rubric_scoreboard, run_student_agent_harness};
use homeworky::intake::{
    IntakeRequest, IntakeResult, IntakeSource, read_assignment_packet, read_assignment_text,
    run_intake,
};
use homeworky::json::JsonValue;
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::review::{
    ReviewReport, ReviewVerdict, parse_review_reply, review_path, run_independent_review,
};
use homeworky::routes::{
    BillingPool, ChatReply, ChatRequest, ModelReply, ModelRequest, RouteAdapter, RouteError,
    RouteKind, ToolCall,
};

const DBQ: &str = include_str!("../examples/14-grade9-ap-human-geo-dbq-urbanization-en.md");
const DENSITY: &str = include_str!("../examples/05-grade10-density-lab-and-mcq-en.md");

struct Job {
    dir: PathBuf,
    data: DataDir,
    intake: IntakeResult,
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn job(label: &str, sources: Vec<IntakeSource>) -> Job {
    let dir = std::env::temp_dir().join(format!("homeworky-w112-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(10),
        language: "English".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).unwrap();
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "j1".into(),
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
    .unwrap();
    Job { dir, data, intake }
}

fn pasted(text: &str) -> Vec<IntakeSource> {
    vec![IntakeSource::PastedText {
        label: "prompt.txt".into(),
        content: text.into(),
    }]
}

/// One tool call the scripted writer makes: tool name, then named string arguments.
type ScriptedCall = (&'static str, Vec<(&'static str, String)>);

/// Scripted route: `chat` feeds the writer, `calls` feeds reviewer and QA. Records every prompt.
#[derive(Default)]
struct Scripted {
    chat: Mutex<Vec<ScriptedCall>>,
    reviews: Mutex<Vec<String>>,
    seen_chat: Mutex<Vec<ChatRequest>>,
    seen_calls: Mutex<Vec<ModelRequest>>,
}

impl RouteAdapter for Scripted {
    fn id(&self) -> &'static str {
        "scripted-local"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        self.seen_calls.lock().unwrap().push(req.clone());
        let text = if req.system.contains("independent reviewer") {
            let next = self.reviews.lock().unwrap().remove(0);
            if next == "ROUTE_DOWN" {
                return Err(RouteError::Protocol("connection closed".into()));
            }
            next
        } else {
            "No fixes needed.".to_owned()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(10),
            completion_tokens: Some(10),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        self.seen_chat.lock().unwrap().push(req.clone());
        let (name, args) = self.chat.lock().unwrap().remove(0);
        Ok(ChatReply {
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "c1".into(),
                name: name.into(),
                arguments: JsonValue::Object(
                    args.into_iter()
                        .map(|(k, v)| (k.to_owned(), JsonValue::string(v)))
                        .collect(),
                ),
            }],
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(10),
            completion_tokens: Some(10),
            finish_reason: Some("tool_calls".into()),
        })
    }
}

fn run_agent(j: &Job, route: &Scripted, review: bool) -> String {
    run_pipeline_with_policy_and_progress(
        &j.data,
        &j.intake.layout,
        &PipelineRunOptions {
            writer: (route, "writer".into()),
            judge: (route, "judge".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Plain,
            },
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Agent,
            review,
            ..PipelinePolicyConfig::default()
        },
        |_| {},
    )
    .unwrap();
    fs::read_to_string(j.intake.layout.draft_dir().join("full-draft.md")).unwrap()
}

fn section(body: &str) -> ScriptedCall {
    (
        "write_section",
        vec![("heading", "Density".into()), ("body", body.into())],
    )
}

fn finish() -> ScriptedCall {
    ("finish_draft", vec![("summary", "done".into())])
}

const LAB: &str = "Calculate the density of copper.\n\n| Sample | Mass (g) | Volume (cm^3) |\n| --- | --- | --- |\n| Copper | 17.9 | 2.0 |\n\nTasks:\n1. Calculate the density of copper in g/cm^3.\n";

#[test]
fn agent_writer_receives_embedded_documents_and_tables_verbatim() {
    let j = job("packet", pasted(DBQ));
    let route = Scripted {
        chat: Mutex::new(vec![
            section("Rail works best with infill zoning near stations."),
            finish(),
            finish(),
        ]),
        ..Scripted::default()
    };
    run_agent(&j, &route, false);

    let seen = route.seen_chat.lock().unwrap();
    let first = &seen[0].messages[1].content;
    for fact in [
        "34% fewer",
        "4,800 apartments",
        "$110 million per kilometer",
    ] {
        assert!(first.contains(fact), "writer never saw {fact}");
    }
    // The whole assignment fits, so there is nothing further to read.
    assert!(seen[0].tools.iter().all(|t| t.name != "read_source"));
    // QA cannot judge accuracy without the same documents.
    assert!(
        route.seen_calls.lock().unwrap()[0]
            .user
            .contains("34% fewer")
    );

    // Same result for a file saved on Windows, on every platform.
    let crlf = DENSITY.replace("\r\n", "\n").replace('\n', "\r\n");
    let lab = job("table", pasted(&crlf));
    assert!(
        read_assignment_packet(&lab.intake.layout, 2_000)
            .text
            .contains("| Aluminum | 13.56 | 5.00 |\n| Copper | 17.9 | 2.0 |"),
        "tables must keep their rows"
    );
}

#[test]
fn long_assignment_is_cut_on_a_line_and_says_so() {
    let long = format!("{LAB}{}", "Background line about metals.\n".repeat(400));
    let j = job(
        "long",
        vec![
            IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: long,
            },
            IntakeSource::PriorExampleText {
                label: "old.txt".into(),
                content: "OLD EXAMPLE 2.712".into(),
            },
        ],
    );
    assert!(!read_assignment_text(&j.intake.layout).contains("OLD EXAMPLE"));
    let packet = read_assignment_packet(&j.intake.layout, 300);
    assert!(packet.truncated);
    assert!(packet.text.contains("| Copper | 17.9 | 2.0 |"));
    assert!(packet.text.ends_with("metals."), "never cuts mid-line");

    let route = Scripted {
        chat: Mutex::new(vec![section("Copper is 9.0 g/cm^3."), finish(), finish()]),
        ..Scripted::default()
    };
    run_agent(&j, &route, false);
    let seen = route.seen_chat.lock().unwrap();
    assert!(seen[0].messages[1].content.contains("Call read_source"));
    assert!(seen[0].tools.iter().any(|t| t.name == "read_source"));
}

#[test]
fn keyword_list_reaches_full_coverage_but_cannot_pass_review() {
    let j = job("salad", pasted(DENSITY));
    let reqs = &j.intake.requirements;
    let mut words: Vec<String> = reqs
        .tasks
        .iter()
        .map(|t| t.description.clone())
        .chain(
            reqs.rubric
                .iter()
                .map(|r| format!("{} {}", r.name, r.description)),
        )
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    words.sort();
    words.dedup();
    let salad = words.join(" ");
    // Known limit of keyword coverage, recorded so nobody reads it as quality.
    assert_eq!(
        evaluate_rubric_scoreboard(&salad, reqs, &[], 0).score_pct,
        100
    );

    // A reviewer that waves it through without real quotations is not believed.
    let rubber_stamp = r#"{"issues":[],"items":[{"id":"T1","draft_quote":"Aluminum has a density of 2.7 g/cm^3","note":"ok","verdict":"met"}]}"#;
    assert!(parse_review_reply(rubber_stamp, reqs, &salad, DENSITY).is_err());
}

#[test]
fn verdicts_and_issues_need_real_quotations() {
    let j = job("quotes", pasted(DENSITY));
    let reqs = &j.intake.requirements;
    let draft =
        "## Density\n\nAluminum is **2.7 g/cm^3** and copper is 8.0 g/cm^3.\n\nThe answer is B.";
    let raw = r#"```json
{"issues":[
 {"draft_quote":"copper is 8.0 g/cm^3","assignment_quote":"| Copper | 17.9 | 2.0 |","problem":"17.9 / 2.0 is 9.0."},
 {"draft_quote":"silver is 10.5 g/cm^3","assignment_quote":"","problem":"Not in the draft."}],
 "items":[
 {"id":"T1","draft_quote":"aluminum is 2.7 g/cm^3","note":"Copper is wrong.","verdict":"partial"},
 {"id":"T2","draft_quote":"| Aluminum | 13.56 |","note":"Table present.","verdict":"met"},
 {"id":"T3","draft_quote":"","note":"No explanation.","verdict":"not_met"}]}
```"#;
    let (items, issues, discarded) = parse_review_reply(raw, reqs, draft, DENSITY).unwrap();
    let verdict = |id: &str| items.iter().find(|i| i.id == id).unwrap().verdict;
    assert_eq!(items.len(), reqs.tasks.len() + reqs.rubric.len());
    assert_eq!(verdict("T1"), ReviewVerdict::Partial);
    assert_eq!(
        verdict("T2"),
        ReviewVerdict::Unverified,
        "invented evidence"
    );
    assert_eq!(verdict("T3"), ReviewVerdict::NotMet);
    assert_eq!(verdict("T4"), ReviewVerdict::Unverified, "skipped row");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].paragraph.as_deref(), Some("P1"));
    assert!(issues[0].assignment_evidence.is_some());
    assert_eq!(discarded, 2);

    for bad in ["", "Looks great!", "{\"items\":[", "{\"issues\":[]}"] {
        assert!(parse_review_reply(bad, reqs, draft, DENSITY).is_err());
    }
}

fn review_json(quote: &str, problem: Option<&str>, verdict: &str) -> String {
    let issues = problem.map_or_else(String::new, |p| {
        format!(r#"{{"draft_quote":"{quote}","assignment_quote":"","problem":"{p}"}}"#)
    });
    format!(
        r#"{{"issues":[{issues}],"items":[{{"id":"T1","draft_quote":"{quote}","note":"n","verdict":"{verdict}"}}]}}"#
    )
}

#[test]
fn repair_is_kept_only_when_a_second_review_finds_less() {
    let wrong = "The density of copper is 17.9 / 2.0 = 8.95, reported as 8.0 g/cm^3.";
    let right = "The density of copper is 17.9 / 2.0 = 8.95, reported as 9.0 g/cm^3.";
    for (second_review, expect_repair) in [
        (review_json("reported as 9.0 g/cm^3", None, "met"), true),
        (
            review_json("reported as 9.0 g/cm^3", Some("Still wrong."), "not_met"),
            false,
        ),
        ("garbage".to_owned(), false),
    ] {
        let j = job(
            &format!("repair-{expect_repair}-{}", second_review.len()),
            pasted(LAB),
        );
        let route = Scripted {
            chat: Mutex::new(vec![
                section(wrong),
                finish(),
                section(right),
                finish(),
                finish(),
            ]),
            reviews: Mutex::new(vec![
                review_json("reported as 8.0 g/cm^3", Some("Rounds to 9.0."), "not_met"),
                second_review.clone(),
                second_review,
            ]),
            ..Scripted::default()
        };
        let draft = run_agent(&j, &route, true);
        assert_eq!(draft.contains("9.0 g/cm^3"), expect_repair, "{draft}");

        // The reviewer starts clean: it gets the draft and assignment, not the writer's transcript.
        let calls = route.seen_calls.lock().unwrap();
        assert!(calls[0].user.contains("| Copper | 17.9 | 2.0 |"));
        assert!(!calls[0].user.contains("write_section"));
        assert!(calls[0].json_schema.is_some());

        let handoff = fs::read_to_string(j.intake.layout.output_dir().join("handoff.md")).unwrap();
        assert!(handoff.contains("## Independent review"));
        assert_eq!(handoff.contains("Rounds to 9.0."), !expect_repair);
        let saved = fs::read_to_string(review_path(&j.intake.layout)).unwrap();
        let parsed = ReviewReport::from_json(&homeworky::json::parse(&saved).unwrap()).unwrap();
        assert!(parsed.unavailable.is_none());
    }
}

#[test]
fn unreadable_review_is_unavailable_and_never_a_pass() {
    let j = job("unavailable", pasted(LAB));
    let route = Scripted {
        reviews: Mutex::new(vec!["I think it is great".into(), "{\"items\":[".into()]),
        ..Scripted::default()
    };
    let report = run_independent_review(
        &j.intake.layout,
        &j.intake.requirements,
        "Copper is 9.0 g/cm^3.",
        &route,
        "judge",
    )
    .unwrap();
    assert!(report.unavailable.is_some());
    assert!(report.repair_note().is_none());
    assert!(report.summary_line().contains("unavailable"));
}

#[test]
fn finished_draft_survives_a_failed_reviewer() {
    for reviews in [
        vec!["ROUTE_DOWN".to_owned()],
        vec![
            review_json("copper is 8.0 g/cm^3", Some("Should be 9.0."), "not_met"),
            "ROUTE_DOWN".to_owned(),
        ],
    ] {
        let j = job(&format!("down-{}", reviews.len()), pasted(LAB));
        let route = Scripted {
            chat: Mutex::new(vec![
                section("The density of copper is 8.0 g/cm^3."),
                finish(),
                section("The density of copper is 9.0 g/cm^3."),
                finish(),
                finish(),
            ]),
            reviews: Mutex::new(reviews),
            ..Scripted::default()
        };
        assert!(run_agent(&j, &route, true).contains("8.0 g/cm^3"));
        assert!(
            j.intake
                .layout
                .output_dir()
                .join("deliverable.md")
                .is_file()
        );
    }
}

#[test]
fn rollback_never_drops_a_finished_section() {
    // From a live run: two sections passed every check, the third pushed the draft over the word
    // limit, and the rollback delivered the draft without its counterargument.
    let limited = LAB.replace("Tasks:", "Write 20 to 40 words.\n\nTasks:");
    let j = job("rollback", pasted(&limited));
    let part = |heading: &str, body: &str| {
        (
            "write_section",
            vec![("heading", heading.to_owned()), ("body", body.to_owned())],
        )
    };
    let route = Scripted {
        chat: Mutex::new(vec![
            part(
                "Density",
                "Calculate the density of copper in g/cm^3 by dividing mass by volume: 17.9 / 2.0 = 8.95, which rounds to 9.0 g/cm^3 for this copper sample.",
            ),
            part(
                "Limits",
                "COUNTERARGUMENT The volume reading has only two significant figures, so a small misreading of the water line would move the answer by several tenths, and a trapped bubble would lower it further still. Repeating the reading three times, drying the sample before weighing it, and recording each trial in the table would show how much of the difference from the accepted value comes from the method and how much comes from chance.",
            ),
        ]),
        ..Scripted::default()
    };
    assert_eq!(
        j.intake.requirements.format_rules.word_count_max,
        Some(40),
        "the finished draft must break this limit for the rollback to trigger"
    );
    let bind = ProfileBind::read_from_job(&j.intake.layout).unwrap();
    let mut cfg = HarnessConfig::for_model("writer");
    cfg.max_turns = Some(2);
    let res = run_student_agent_harness(
        &j.intake.layout,
        &j.intake.requirements,
        &bind,
        &route,
        &cfg,
        |_| {},
    )
    .unwrap();
    assert!(
        !res.checks_passed,
        "the over-long draft is reported, not hidden: {}",
        res.summary
    );
    let draft = fs::read_to_string(&res.draft_path).unwrap();
    assert!(draft.contains("COUNTERARGUMENT"), "{draft}");
}

#[test]
fn cut_off_reply_gets_one_retry_and_lists_are_bounded() {
    // From a live run: the reviewer repeated itself until it hit the output limit.
    let j = job("retry", pasted(LAB));
    let route = Scripted {
        reviews: Mutex::new(vec![
            "{\"issues\":[{\"draft_quote\":\"Copper".into(),
            review_json("Copper is 9.0 g/cm^3", None, "met"),
        ]),
        ..Scripted::default()
    };
    let report = run_independent_review(
        &j.intake.layout,
        &j.intake.requirements,
        "Copper is 9.0 g/cm^3.",
        &route,
        "judge",
    )
    .unwrap();
    assert!(report.unavailable.is_none());
    let calls = route.seen_calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    let schema = calls[0].json_schema.as_ref().unwrap().to_pretty_string();
    assert_eq!(schema.matches("maxItems").count(), 2);
}
