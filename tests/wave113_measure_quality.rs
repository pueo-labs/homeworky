//! Wave 113: measurements that keywords cannot satisfy, mode comparison, and a reviewer whose
//! claims are checked.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Mutex;

use homeworky::adaptive::{is_short_worksheet, unanswered_parts};
use homeworky::eval::compare::{
    CompareMode, CompareOptions, example_fixture, pick_typical, run_comparison, score_saved,
};
use homeworky::eval::review_set::run_review_set;
use homeworky::harness::evaluate_requirement_coverage;
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::review::{ReviewVerdict, parse_review_reply, read_saved_review};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};

const DBQ: &str = include_str!("../examples/14-grade9-ap-human-geo-dbq-urbanization-en.md");
const DRAFT: &str = include_str!("../examples/review-set/14.md");
const CHEMISTRY: &str = include_str!("../examples/27-undergrad-french-chimie-stoechiometrie-fr.md");
const ALGEBRA: &str = include_str!("../examples/04-grade8-linear-equations-and-punnett-en.md");

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp(label: &str) -> Temp {
    let dir = std::env::temp_dir().join(format!("homeworky-w113-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Temp(dir)
}

fn intake(dir: &Temp, text: &str) -> IntakeResult {
    let data = DataDir::new(dir.0.join("data"));
    let profile = Profile {
        id: "p1".into(),
        name: "Alex".into(),
        level: EducationLevel::Grade(9),
        language: "English".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).unwrap();
    run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "j1".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: text.into(),
            }],
            explicit_date: Some("2026-12-07".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .unwrap()
}

/// Answers with the given replies in order. `DOWN` fails the call.
#[derive(Default)]
struct Scripted {
    replies: Mutex<Vec<String>>,
    seen: Mutex<Vec<ModelRequest>>,
}

impl Scripted {
    fn new(replies: &[&str]) -> Self {
        Self {
            replies: Mutex::new(replies.iter().map(|r| (*r).to_owned()).collect()),
            ..Self::default()
        }
    }

    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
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
        self.seen.lock().unwrap().push(req.clone());
        let mut replies = self.replies.lock().unwrap();
        if replies.is_empty() {
            return Err(RouteError::Protocol("no reply left".into()));
        }
        let text = replies.remove(0);
        if text == "DOWN" {
            return Err(RouteError::Protocol("connection closed".into()));
        }
        Ok(ModelReply {
            completion_tokens: Some(text.split_whitespace().count() as u64),
            text,
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(10),
            finish_reason: Some("stop".into()),
        })
    }
}

/// One issue as a reviewer would report it: draft quote, assignment quote, says, should say, why.
fn reply(issues: &[[&str; 5]], items: &[[&str; 4]]) -> String {
    let quote = |s: &str| format!("{s:?}");
    let issues: Vec<String> = issues
        .iter()
        .map(|i| {
            format!(
                r#"{{"draft_quote":{},"assignment_quote":{},"draft_says":{},"should_say":{},"problem":{}}}"#,
                quote(i[0]),
                quote(i[1]),
                quote(i[2]),
                quote(i[3]),
                quote(i[4])
            )
        })
        .collect();
    let items: Vec<String> = items
        .iter()
        .map(|i| {
            format!(
                r#"{{"id":{},"draft_quote":{},"missing":{},"verdict":{}}}"#,
                quote(i[0]),
                quote(i[1]),
                quote(i[2]),
                quote(i[3])
            )
        })
        .collect();
    format!(
        r#"{{"issues":[{}],"items":[{}]}}"#,
        issues.join(","),
        items.join(",")
    )
}

const THESIS: [&str; 4] = [
    "T1",
    "expanding urban rail transit significantly reduces household transportation emissions",
    "",
    "met",
];

#[test]
fn false_reviewer_findings_are_dropped_and_real_ones_stay() {
    let dir = temp("findings");
    let job = intake(&dir, DBQ);
    let planted = DRAFT
        .replace("34% fewer", "43% fewer")
        .replace("added 4,800 apartments", "added 400 apartments");
    let boardings = "increased daily rail boardings by 29%";
    let kept = |issue: [&str; 5]| {
        let (_, issues, dropped) = parse_review_reply(
            &reply(&[issue], &[THESIS]),
            &job.requirements,
            &planted,
            DBQ,
        )
        .unwrap();
        assert_eq!(issues.len() + dropped, 1, "{issue:?}");
        issues.into_iter().next()
    };
    let false_alarms = [
        // The quotation was cut short: the percent sign is there.
        [
            "led to a 29",
            boardings,
            "29",
            "29%",
            "The percent sign is wrong.",
        ],
        [
            "led to a 29% increase",
            boardings,
            "29%",
            "29%",
            "The value differs.",
        ],
        [
            "exceed $110 million per kilometer",
            "exceeded $110 million per kilometer",
            "$110 million",
            "$110 million",
            "No, wait, this matches.",
        ],
        [
            "drove 43% fewer vehicle-kilometers per week",
            "drove 34% fewer vehicle-kilometers per week",
            "34%",
            "61%",
            "It should be 61%.",
        ],
        [
            "must be able to live near these stations",
            "Households living within 800 meters",
            "",
            "",
            "The draft does not mention the 800 meter distance.",
        ],
        [
            "The audit reveals a stark contrast",
            "",
            "",
            "",
            "This claim is too strong.",
        ],
        [
            "nothing like this is in the draft",
            boardings,
            "28%",
            "29%",
            "Wrong number.",
        ],
        [
            "The audit reveals a stark contrast",
            "Write a 350 to 500 word document-based analytical essay",
            "",
            "",
            "The word count is too low.",
        ],
    ];
    for alarm in false_alarms {
        assert_eq!(kept(alarm), None, "{alarm:?}");
    }

    let number = kept([
        "drove 43% fewer vehicle-kilometers per week",
        "drove 34% fewer vehicle-kilometers per week",
        "43%",
        "34%",
        "The census says 34%.",
    ])
    .unwrap();
    assert!(number.confirmed, "43 is nowhere in the assignment");
    assert!(number.assignment_evidence.is_some());
    // The 400 is in the assignment, about the other corridors: real, but a judgment.
    let swapped = kept([
        "upzoned corridors added 400 apartments",
        "upzoned station corridors added 4,800 apartments",
        "400",
        "4,800",
        "The audit gives 4,800.",
    ])
    .unwrap();
    assert!(!swapped.confirmed);
}

#[test]
fn a_right_calculation_and_a_change_of_mind_are_not_findings() {
    let dir = temp("sums");
    let job = intake(&dir, CHEMISTRY);
    let draft = include_str!("../examples/review-set/27.md");
    let kept = |draft: &str, issue: [&str; 5], conclusion: &str| {
        let raw = reply(&[issue], &[["T3", "Le tableau suivant", "", "met"]]).replacen(
            "\"problem\"",
            &format!("\"conclusion\":\"{conclusion}\",\"problem\""),
            1,
        );
        let (_, issues, _) = parse_review_reply(&raw, &job.requirements, draft, CHEMISTRY).unwrap();
        issues.into_iter().next()
    };
    let asked = "Calculez `n(Mg) = 1,20 / 24,3` en `mol`";
    let sum = [
        "1,20/24,3 \u{2248} 0,0494 mol",
        asked,
        "0,0494 mol",
        "",
        "The amount looks wrong.",
    ];
    assert_eq!(kept(draft, sum, "draft_is_wrong"), None);
    let wrong = draft.replace("0,0494 \\text{ mol}$$", "0,0594 \\text{ mol}$$");
    assert_ne!(wrong, draft);
    let found = [
        "1,20/24,3 \u{2248} 0,0594 mol",
        asked,
        "0,0594",
        "0,0494",
        "1,20 / 24,3 is 0,0494.",
    ];
    assert!(kept(&wrong, found, "draft_is_wrong").unwrap().confirmed);
    assert_eq!(kept(&wrong, found, "draft_is_right"), None);
}

#[test]
fn a_quotation_with_one_changed_word_is_a_finding() {
    let dir = temp("misquote");
    let job = intake(&dir, DBQ);
    let real = "argued that dedicated bus rapid transit corridors could serve lower-density outer neighborhoods sooner";
    let kept = |words: &str| {
        let draft = format!("{DRAFT}\n\nCritics \"{words}\".\n");
        let issue = [words, real, "", "", "The passage misquotes Document C."];
        parse_review_reply(&reply(&[issue], &[THESIS]), &job.requirements, &draft, DBQ)
            .unwrap()
            .1
            .len()
    };
    assert_eq!(kept(&real.replace("sooner", "later")), 1);
    assert_eq!(
        kept(real),
        0,
        "an exact quotation cannot contradict its source"
    );
}

#[test]
fn a_gap_is_kept_only_when_the_draft_really_lacks_it() {
    use ReviewVerdict::{Met, NotMet, Partial, Unverified};

    let dir = temp("gaps");
    let job = intake(&dir, DBQ);
    let without_c = {
        let start = DRAFT.find("However, the fiscal").unwrap();
        let end = DRAFT.find("Despite the valid").unwrap();
        format!("{}{}", &DRAFT[..start], &DRAFT[end..])
    };
    let gap = "rail capital construction exceeded $110 million per kilometer";
    let raw = reply(
        &[],
        &[
            THESIS,
            ["T2", "", "34% fewer vehicle-kilometers per week", "not_met"],
            ["T3", "", gap, "not_met"],
            ["R1", "Document A provides compelling proof", "", "partial"],
            [
                "R4",
                "",
                "350 to 500 word target: the word count is not met",
                "partial",
            ],
        ],
    );
    let verdicts = |draft: &str| {
        let (items, _, _) = parse_review_reply(&raw, &job.requirements, draft, DBQ).unwrap();
        ["T1", "T2", "T3", "R1", "R4"].map(|id| items.iter().find(|i| i.id == id).unwrap().verdict)
    };
    assert_eq!(
        verdicts(DRAFT),
        [Met, Unverified, Unverified, Unverified, Unverified]
    );
    assert_eq!(
        verdicts(&without_c)[2],
        NotMet,
        "the real omission must survive"
    );
    // The reviewer reads the assignment and takes it for the draft.
    let mistaken = reply(
        &[],
        &[
            THESIS,
            [
                "T3",
                "counterargument... dedicated bus rapid transit corridors could serve lower-density outer neighborhoods sooner",
                "",
                "met",
            ],
        ],
    );
    let third = |draft: &str| {
        let (items, _, _) = parse_review_reply(&mistaken, &job.requirements, draft, DBQ).unwrap();
        items.into_iter().find(|i| i.id == "T3").unwrap()
    };
    assert_eq!(third(&without_c).verdict, Partial);
    assert!(third(&without_c).note.contains("bus rapid transit"));
    assert_eq!(
        third(DRAFT).verdict,
        Unverified,
        "the draft says it in its own words"
    );

    // Cut to a stub, the length complaint is true.
    let stub: String = DRAFT.lines().take(3).collect::<Vec<_>>().join("\n");
    assert_eq!(verdicts(&stub)[4], Partial);
}

#[test]
fn saved_replies_are_checked_again_without_a_model() {
    let dir = temp("reviewset");
    let clean = reply(&[], &[THESIS]);
    let caught = reply(
        &[[
            "drove 43% fewer vehicle-kilometers per week",
            "drove 34% fewer vehicle-kilometers per week",
            "43%",
            "34%",
            "The census says 34%.",
        ]],
        &[THESIS],
    );
    // The first example answers; every later call fails and is reported, not hidden.
    let route = Scripted::new(&[&clean, &caught]);
    let first = run_review_set(&dir.0, "develop", Some((&route, "m")), |_| {}).unwrap();
    {
        // The omitted counterargument is pointed out before the reviewer starts.
        let seen = route.seen.lock().unwrap();
        assert!(!seen[0].user.contains("nowhere in the draft"));
        let omitted = &seen
            .iter()
            .find(|r| !r.user.contains("bus rapid transit (BRT)"));
        assert!(
            omitted
                .unwrap()
                .user
                .contains("nowhere in the draft: 110 million")
        );
    }
    assert_eq!(first.cases.len(), 10);
    assert_eq!(first.cases[0].kind, "clean");
    assert_eq!(first.cases[0].false_alarms, Vec::<String>::new());
    assert_eq!(first.cases[1].caught, Some(true));
    assert!(first.cases[2].unavailable.is_some());
    assert!(first.render_markdown().contains("Caught 1 of 8"));

    let again = run_review_set(&dir.0, "develop", None, |_| {}).unwrap();
    assert_eq!(again.cases.len(), 2, "only saved reviews are counted");
    assert_eq!(again.cases[1].caught, Some(true));
    assert!(run_review_set(&dir.0, "other", None, |_| {}).is_err());

    // A review belongs to one exact draft.
    let layout = DataDir::new(&dir.0).job("r14-0").unwrap();
    let reqs =
        homeworky::schema::Requirements::read_from_file(&layout.requirements_path()).unwrap();
    let draft = DRAFT.replace("\r\n", "\n");
    assert!(read_saved_review(&layout, &reqs, &draft).is_some());
    assert!(read_saved_review(&layout, &reqs, "another draft").is_none());
}

fn options(modes: &str, repeats: usize) -> CompareOptions {
    CompareOptions {
        examples: vec!["14".into()],
        modes: CompareMode::parse_list(modes).unwrap(),
        repeats,
        model: "m".into(),
        settings: "num_ctx=8192".into(),
        retry_failed: false,
    }
}

#[test]
fn comparison_resumes_keeps_failures_and_rescores_offline() {
    let dir = temp("compare");
    let route = Scripted::new(&[DRAFT, "DOWN"]);
    let first = run_comparison(&dir.0, &route, &options("one", 2), |_| {}).unwrap();
    assert_eq!(route.calls(), 2);
    assert_eq!(first.trials.len(), 2);
    let good = first.trials[0].quality.as_ref().unwrap();
    assert!(good.facts_used >= 4, "{good:?}");
    assert!(first.trials[1].quality.is_none());
    let table = first.render_markdown();
    assert!(table.contains("| 14 | one | 1 of 2 |"), "{table}");
    assert!(table.contains("No draft: 14 one #2"), "{table}");

    // A trial without its final record was interrupted, so only that one runs again.
    fs::remove_file(dir.0.join("14/one-1/trial.json")).unwrap();
    let route = Scripted::new(&[DRAFT]);
    run_comparison(&dir.0, &route, &options("one", 2), |_| {}).unwrap();
    assert_eq!(route.calls(), 1);

    // Failures run again only when asked.
    let route = Scripted::new(&[DRAFT]);
    let mut retry = options("one", 2);
    retry.retry_failed = true;
    let all = run_comparison(&dir.0, &route, &retry, |_| {}).unwrap();
    assert!(all.trials.iter().all(|t| t.quality.is_some()));

    // Trials with other settings never mix.
    let mut other = options("one", 2);
    other.settings = "num_ctx=4096".into();
    assert!(run_comparison(&dir.0, &route, &other, |_| {}).is_err());

    // An edited draft is measured anew from disk.
    fs::write(dir.0.join("14/one-1/draft.md"), "Trains are nice.").unwrap();
    let saved = score_saved(&dir.0).unwrap();
    assert_eq!(saved.trials[0].quality.as_ref().unwrap().facts_used, 0);
    assert!(score_saved(&dir.0.join("nothing")).is_err());
}

#[test]
fn equal_tokens_spends_the_agents_output_and_picks_the_typical_draft() {
    let dir = temp("equal");
    let agent = dir.0.join("14/agent-1");
    fs::create_dir_all(&agent).unwrap();
    fs::write(
        agent.join("trial.json"),
        r#"{"example":"14","mode":"agent","repeat":1,"error":null,"calls":5,"prompt_tokens":900,"output_tokens":1100,"elapsed_ms":1000}"#,
    )
    .unwrap();
    fs::write(agent.join("draft.md"), DRAFT).unwrap();
    // `one` is reused as the first candidate, then calls continue until 1,100 words are written.
    let route = Scripted::new(&[DRAFT, DRAFT, DRAFT, DRAFT]);
    let got = run_comparison(
        &dir.0,
        &route,
        &options("one,agent,equal-tokens", 1),
        |_| {},
    )
    .unwrap();
    let equal = got
        .trials
        .iter()
        .find(|t| t.trial.mode == "equal-tokens")
        .unwrap();
    assert_eq!(equal.trial.calls, 3);
    assert!(equal.trial.output_tokens >= 1100);
    assert_eq!(route.calls(), 3);

    let drafts = [
        "cats sleep all day",
        "dogs run in the park",
        "dogs run in a park",
    ]
    .map(str::to_owned);
    assert_eq!(pick_typical("Write about pets.", &drafts), 1);
    assert!(CompareMode::parse_list("equal-tokens").is_err());
    assert!(CompareMode::parse_list("one,best").is_err());
}

const WORKSHEET_ANSWER: &str = "1. 3x + 5 = 2x - 11, so x = -16. Check: 3(-16) + 5 = -43 and 2(-16) - 11 = -43.\n\n2. m = (10 - 4) / (3 - 0) = 2, so y = 2x + 4.\n\n3. Crossing Bb x Bb gives BB, Bb, Bb, bb. The probability of bb is 1/4 = 25%.\n\n4. The central claim is that libraries serve everyone. The excerpt calls them \"one of the few indoor spaces where residents of every income level can read, study, and connect to broadband\".";

#[test]
fn a_worksheet_takes_one_call_unless_a_check_finds_something() {
    let run = |answer: &str, label: &str| {
        let dir = temp(label);
        let route = Scripted::new(&[answer, "No fixes needed.", "No fixes needed."]);
        let mut wanted = options("auto", 1);
        wanted.examples = vec!["04".into()];
        let got = run_comparison(&dir.0, &route, &wanted, |_| {}).unwrap();
        let text = fs::read_to_string(dir.0.join("04/auto-1/draft.md")).unwrap_or_default();
        let handoff =
            fs::read_to_string(dir.0.join("jobs/output/e04-auto-1-a1/handoff.md")).unwrap();
        assert_eq!(
            handoff.contains("no second model read it"),
            route.calls() == 1,
            "the learner is told which checks ran"
        );
        (route.calls(), got.trials[0].trial.error.clone(), text)
    };
    let (calls, error, text) = run(WORKSHEET_ANSWER, "sheet-good");
    assert_eq!((calls, error), (1, None));
    assert!(text.contains("y = 2x + 4"));
    // A false equation or a skipped part brings the reviewer back.
    let wrong = WORKSHEET_ANSWER.replace("(10 - 4) / (3 - 0) = 2", "(10 - 4) / (3 - 0) = 3");
    assert!(run(&wrong, "sheet-wrong").0 > 1);
    let short = WORKSHEET_ANSWER.split("\n\n4.").next().unwrap();
    assert!(run(short, "sheet-short").0 > 1);
}

#[test]
fn only_short_worksheets_skip_planning() {
    let mut short = Vec::new();
    for n in 1..=30 {
        let id = format!("{n:02}");
        let fixture = example_fixture(&id).unwrap();
        let dir = temp(&format!("sheet{id}"));
        let job = intake(&dir, fixture.prompt);
        if is_short_worksheet(&job.requirements, fixture.prompt, &fixture.level) {
            short.push(n);
        }
    }
    for school in [4, 24] {
        assert!(short.contains(&school), "{short:?}");
    }
    // Essays, reports, briefs and university work keep every stage.
    for long in [10, 12, 14, 18, 19, 20, 25, 26, 27, 28, 29, 30] {
        assert!(!short.contains(&long), "{short:?}");
    }

    let dir = temp("parts");
    let job = intake(&dir, ALGEBRA);
    assert_eq!(
        unanswered_parts(&job.requirements, WORKSHEET_ANSWER),
        Vec::<u64>::new()
    );
    assert_eq!(
        unanswered_parts(
            &job.requirements,
            "**1.** x = -16\n\n### Part 2\ny = 2x + 4\n\n4) Yes."
        ),
        [3]
    );
}

fn cli(args: &[&str]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = homeworky::cli::run(&args, &mut Cursor::new(""), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn eval_score_tells_a_draft_from_a_word_list_and_a_copy() {
    let dir = temp("cli");
    let file = |name: &str, text: &str| {
        let path = dir.0.join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let mut words: Vec<&str> = DBQ.split_whitespace().collect();
    words.sort_unstable();
    words.dedup();
    let facts = |path: &str| {
        let (code, out, err) = cli(&["eval", "--score", path, "--example", "14", "--json"]);
        assert_eq!(code, 0, "{err}");
        let val = homeworky::json::parse(&out).unwrap();
        assert!(!out.contains("grade\":"), "no predicted grade");
        val.get("facts").unwrap().get_u64("used").unwrap()
    };
    let draft = facts(&file("draft.md", DRAFT));
    assert!(draft >= 4, "{draft}");
    assert_eq!(facts(&file("list.md", &words.join(" "))), 0);
    assert!(facts(&file("copy.md", DBQ)) * 5 <= draft);

    // Without a fact list, the other measurements still work on any assignment.
    let assignment = file(
        "task.md",
        "The sample has a mass of 12 g and a volume of 4 mL.\n",
    );
    let answer = file(
        "answer.md",
        "The density is 12 / 4 = 3 g/mL, not 7.5 g/mL.\n",
    );
    let (code, out, _) = cli(&["eval", "--score", &answer, "--assignment", &assignment]);
    assert_eq!(code, 0);
    assert!(out.contains("7.5"), "{out}");

    for bad in [
        vec!["eval", "--score", &answer],
        vec!["eval", "--compare", "one"],
        vec![
            "eval",
            "--compare",
            "one",
            "--examples",
            "14",
            "--writer-model",
            "m",
            "--repeats",
            "0",
        ],
        vec!["eval", "--score", &answer, "--rescore", "x"],
    ] {
        let (code, _, err) = cli(&bad);
        assert_eq!(code, 2, "{bad:?}");
        assert!(err.contains("usage: ") || err.contains("homeworky eval --score"));
    }
    let (code, _, err) = cli(&["eval", "--score", "no-such-file.md", "--example", "14"]);
    assert_eq!(code, 1);
    assert!(err.contains("no-such-file.md"));
}

#[test]
fn keyword_coverage_is_named_for_what_it_counts() {
    let dir = temp("coverage");
    let job = intake(&dir, DBQ);
    let coverage = evaluate_requirement_coverage(DRAFT, &job.requirements, &[], 0);
    let line = coverage.format_compact();
    assert!(line.starts_with("Requirement keyword coverage: "), "{line}");
    // The former names still work for existing callers.
    let old: homeworky::harness::RubricScoreboard =
        homeworky::harness::evaluate_rubric_scoreboard(DRAFT, &job.requirements, &[], 0);
    assert_eq!(old, coverage);
}

#[test]
fn eval_commands_report_an_unreachable_model_and_work_offline_afterwards() {
    let dir = temp("cli-runs");
    let root = dir.0.to_str().unwrap();
    let (runs, set) = (dir.0.join("runs"), dir.0.join("set"));
    let (runs, set) = (runs.to_str().unwrap(), set.to_str().unwrap());
    let out_file = dir.0.join("table.md");
    let common = |rest: &[&str]| {
        let mut args = vec!["--data-dir", root, "eval"];
        args.extend_from_slice(rest);
        cli(&args)
    };
    // Nothing listens on port 1, so every call fails at once.
    let model = ["--writer-model", "m", "--local-url", "http://127.0.0.1:1"];
    let mut compare = vec!["--compare", "one,fast", "--examples", "4", "--dir", runs];
    compare.extend(model);
    compare.extend(["--num-ctx", "8192", "--think", "off", "--out"]);
    compare.push(out_file.to_str().unwrap());
    let (code, out, err) = common(&compare);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("| 04 | one | 0 of 1 |"), "{out}");
    assert!(out.contains("No draft: 04 fast #1"), "{out}");
    assert!(out.contains("num_ctx=8192 think=off"), "{out}");
    assert!(err.contains("04 one #1"), "progress: {err}");
    assert!(fs::read_to_string(&out_file).unwrap().contains("| 04 |"));

    let (code, out, _) = common(&["--rescore", runs, "--json"]);
    assert_eq!(code, 0);
    let val = homeworky::json::parse(&out).unwrap();
    assert_eq!(val.get_array("trials").unwrap().len(), 2);
    assert_eq!(common(&["--rescore", set]).0, 1);

    let mut review = vec!["--review-set", "develop", "--dir", set];
    review.extend(model);
    let (code, out, _) = common(&review);
    assert_eq!(code, 0);
    assert!(out.contains("| 14-0 | clean | no review |"), "{out}");
    let (code, out, _) = common(&["--review-set", "develop", "--dir", set, "--json"]);
    assert_eq!(code, 0);
    let val = homeworky::json::parse(&out).unwrap();
    assert_eq!(val.get_u64("caught"), Some(0));
    assert_eq!(val.get_str("part"), Some("develop"));

    for (bad, why) in [
        (vec!["--score"], "missing value"),
        (
            vec!["--review-set", "develop", "--think", "maybe"],
            "invalid --think",
        ),
        (
            vec!["--review-set", "develop", "--num-ctx", "big"],
            "invalid --num-ctx",
        ),
        (vec!["--review-set", "develop", "--colour"], "unknown flag"),
    ] {
        let (code, _, err) = common(&bad);
        assert_eq!(code, 2, "{bad:?}");
        assert!(err.contains(why), "{err}");
    }
    assert_eq!(common(&["--review-set", "everything"]).0, 1);
}

#[test]
fn a_false_alarm_is_listed_in_full_and_counted_in_json() {
    let dir = temp("alarms");
    // The clean draft gets a wrong finding that no check can refute.
    let alarm = reply(
        &[[
            "The audit reveals a stark contrast",
            "Households living within 800 meters of high-frequency light rail",
            "",
            "",
            "The draft mixes up the two sources.",
        ]],
        &[
            THESIS,
            ["T3", "", "a cost table for bus corridors", "partial"],
        ],
    );
    let route = Scripted::new(&[&alarm]);
    let got = run_review_set(&dir.0, "develop", Some((&route, "m")), |_| {}).unwrap();
    assert_eq!(got.cases[0].false_alarms.len(), 2);
    let text = got.render_markdown();
    assert!(text.contains("- 14-0 \"The audit reveals"), "{text}");
    assert!(text.contains("- 14-0 T3 partial: a cost table"), "{text}");
    assert_eq!(got.to_json().get_u64("false_alarms"), Some(2));
}
