//! Wave 113: measurements that keywords cannot satisfy, mode comparison, and a reviewer whose
//! claims are checked.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Mutex;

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
use homeworky::worksheet::{is_short_worksheet, unanswered_parts};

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

/// Answers with the given replies in order. `DOWN` fails the call, and a reply that starts with
/// `CUT:` stops at the output limit.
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
        let (text, reason) = match text.strip_prefix("CUT:") {
            Some(cut) => (cut.to_owned(), "length"),
            None => (text, "stop"),
        };
        Ok(ModelReply {
            completion_tokens: Some(text.split_whitespace().count() as u64),
            text,
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(10),
            finish_reason: Some(reason.into()),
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
    assert!(good.facts_present >= 4, "{good:?}");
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
    assert_eq!(saved.trials[0].quality.as_ref().unwrap().facts_present, 0);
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
    // The others hold a proof, an open explanation, a longer text, or university work.
    assert_eq!(short, [1, 2, 3, 4, 11, 13, 21, 22]);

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
        let facts = val.get("facts").unwrap();
        facts.get_u64("present").unwrap() - facts.get_u64("only_copied").unwrap()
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

/// Whether a one-part assignment at `level` takes the one-call path.
fn short_path(dir: &Temp, level: &str, header: &str, task: &str) -> bool {
    let text = format!("Title: Homework\nCourse: Class\n{header}\n\n1. {task}\n");
    let job = intake(dir, &text);
    let level = EducationLevel::parse(level).unwrap();
    is_short_worksheet(&job.requirements, &text, &level)
}

#[test]
fn unknown_or_advanced_levels_keep_every_stage() {
    let dir = temp("levels");
    let task = "Solve `3x + 5 = 2x - 11` for `x`.";
    for school in [
        "grade-9",
        "9th grade",
        "Grade 11",
        "Kindergarten",
        "high school",
        "9th grade honors",
        "2o de Bachillerato",
        "lycee terminale",
        "高校2年生",
        "고등학교 2학년",
    ] {
        assert!(short_path(&dir, school, "", task), "{school}");
    }
    for other in [
        "",
        "PhD",
        "Undergraduate",
        "graduate student",
        "college sophomore",
        "Grade 14",
        "year 3 medical student",
        "大学2年生",
        "self-taught",
        "high level",
    ] {
        assert!(!short_path(&dir, other, "", task), "'{other}'");
    }
    assert!(short_path(&dir, "grade-9", "Level: 9th grade honors", task));
    for header in ["Level: PhD", "Level: wizard", "**Level:** Graduate seminar"] {
        assert!(!short_path(&dir, "grade-9", header, task), "{header}");
    }
}

#[test]
fn only_parts_with_recognizably_short_answers_skip_planning() {
    let dir = temp("parts-short");
    for short in [
        "Fill in the blank: water vapor cools into ________.",
        "Choose the best answer.\n   A) 5 cm\n   B) 6 cm\n   C) 7 cm",
        "List three planets.",
        "Write the letter M three times.",
        "Write the letter that starts the word moon.",
        "In two clear sentences, explain why ice floats.",
        "Match each word to its meaning.",
        "How many minutes are in 3 hours?",
    ] {
        assert!(short_path(&dir, "grade-11", "", short), "{short}");
    }
    for long in [
        "Write five paragraphs arguing that school should start later.",
        "Write two pages on the causes of the First World War.",
        "Write a short story about a lighthouse keeper.",
        "Write a letter to the mayor.",
        "Write a thank-you letter.",
        "Write about the area where you live.",
        "Escribe una carta al alcalde.",
        "Écrivez une lettre au maire.",
        "Schreibe einen Brief an den Bürgermeister.",
        "Choose one of these two essays and respond to it.",
        "Prove that the square root of 2 is irrational.",
        "Calculate the mean, then discuss in depth what it hides.",
        "Explain why Rome fell.",
        "Describe the moon in at least 50 words.",
        "Read the poem.\n   a) Describe the speaker.\n   b) Discuss the tone.\n   c) Interpret the ending.",
        "Why did these empires fall?\n   a) Why did Rome fall?\n   b) Why did Carthage fall?\n   c) Why did Athens fall?",
        "Think about your summer.",
        "Scrivi un tema sull'importanza della lettura nella vita dei giovani.",
        "Elabore uma redação sobre os desafios da educação no Brasil.",
        "请写一篇议论文，谈谈你对网络学习的看法。",
        "다음 주제에 대해 논설문을 쓰세요: 학교 급식의 미래.",
        "Напишите сочинение о роли природы в романе.",
        "Escribe un cuento sobre el mar.",
        "学校の制服について、あなたの考えを論じなさい。",
    ] {
        assert!(!short_path(&dir, "grade-11", "", long), "{long}");
    }
    // One long part is enough, wherever it stands.
    assert!(!short_path(
        &dir,
        "grade-11",
        "Write an essay of your own after the questions.",
        "Solve 2x = 8."
    ));
}

#[test]
fn skipped_parts_are_noticed_however_they_look() {
    let dir = temp("skipped");
    let job = intake(&dir, ALGEBRA);
    let skipped = |draft: &str| unanswered_parts(&job.requirements, draft);
    let steps = "1. Solving for x:\n\nStep 1: subtract 2x.\nStep 2: x + 5 = -11.\nStep 3: subtract 5.\nStep 4: x = -16.";
    assert_eq!(skipped(steps), [2, 3, 4]);
    assert_eq!(
        skipped("1. x = -16\n2. I do not know.\n3. TODO\n4."),
        [2, 3, 4]
    );
    assert_eq!(
        skipped("1. x = -16 2. I do not know. 3. TODO 4."),
        [2, 3, 4]
    );
    assert_eq!(
        skipped("1. Work:\n1. subtract 2x\n2. subtract 5\n3. x = -16\n4. check it"),
        [2, 3, 4],
        "a numbered list inside part 1 answers nothing else"
    );
    assert_eq!(
        skipped(
            "### 1. Linear Equations\nx = -16\n### 2. Slope-Intercept Form\n### 3) Genetics\n1/4\n### 4\nLibraries matter."
        ),
        [2]
    );
    assert_eq!(
        skipped(
            "Question 1: -16\n\n**2)** y = 2x + 4\n\n(3) 25%\n\nPart 4 - Libraries serve everyone."
        ),
        Vec::<u64>::new()
    );
}

/// What the checks make of one issue, with the reviewer's final conclusion.
fn judged(
    assignment: &str,
    draft: &str,
    issue: [&str; 5],
    conclusion: &str,
) -> Option<homeworky::review::ReviewIssue> {
    let dir = temp(&format!("judged-{}", issue[4].len()));
    let job = intake(&dir, assignment);
    let first_line = draft.lines().find(|l| l.len() > 30).unwrap();
    let raw = reply(&[issue], &[["T1", first_line, "", "met"]]).replacen(
        "\"problem\"",
        &format!("\"conclusion\":\"{conclusion}\",\"problem\""),
        1,
    );
    let (_, issues, _) = parse_review_reply(&raw, &job.requirements, draft, assignment).unwrap();
    issues.into_iter().next()
}

const STATISTICS: &str = include_str!("../examples/28-undergrad-data-statistics-csv-lab-en.md");

#[test]
fn a_finding_is_dropped_only_when_it_is_provably_wrong() {
    let planted = format!(
        "{}\n\nIn short, 34% is less than 29%.\n\nCritics said corridors \"could serve outer neighborhoods later\" than rail.\n",
        DRAFT.replace("34% fewer", "43% fewer")
    );
    let census = "drove 34% fewer vehicle-kilometers per week";
    for issue in [
        [
            "drove 43% fewer vehicle-kilometers per week",
            census,
            "43%",
            "34%",
            "The draft says 43%, but the census figure of 34% is correct.",
        ],
        [
            "34% is less than 29%",
            census,
            "34% is less than 29%",
            "34% is greater than 29%",
            "The draft claims 34% is less than 29%, which is false.",
        ],
        [
            "could serve outer neighborhoods later",
            "could serve lower-density outer neighborhoods sooner",
            "outer neighborhoods later",
            "lower-density outer neighborhoods sooner",
            "It omits lower-density and changes sooner to later.",
        ],
    ] {
        assert!(
            judged(DBQ, &planted, issue, "draft_is_wrong").is_some(),
            "{issue:?}"
        );
        assert_eq!(judged(DBQ, &planted, issue, "draft_is_right"), None);
    }

    let lab = "The Retrieval group had a mean score of 84 out of 100 after seven days.\n\nThe difference between the two group means was 12 points in this trial.\n\nThe Rereading mean is (84 + 88 + 92 + 80) / 4 = 86 points.\n";
    for issue in [
        [
            "had a mean score of 84",
            "(84 + 88 + 92 + 80) / 4",
            "84",
            "86",
            "The mean is miscalculated.",
        ],
        [
            "difference between the two group means was 12",
            "plus the raw mean difference (`Retrieval - Rereading`)",
            "12",
            "14",
            "86 minus 72 gives 14.",
        ],
        [
            "The Rereading mean is (84 + 88 + 92 + 80) / 4 = 86",
            "Rereading (`(70 + 74 + 68 + 76) / 4`)",
            "86",
            "72",
            "These are the Retrieval scores.",
        ],
    ] {
        let kept = judged(STATISTICS, lab, issue, "draft_is_wrong");
        assert!(kept.is_some(), "{issue:?}");
    }

    // A judgment nobody can check stays, and says so.
    let doubtful = [
        "The audit reveals a stark contrast",
        "",
        "",
        "",
        "The comparison is unfair.",
    ];
    let kept = judged(DBQ, DRAFT, doubtful, "draft_is_wrong").unwrap();
    assert!(!kept.confirmed);

    // These are wrong whatever the reviewer concludes.
    for wrong in [
        [
            "led to a 29",
            "increased daily rail boardings by 29%",
            "29",
            "29%",
            "The percent sign is missing.",
        ],
        [
            "led to a 29% increase",
            "increased daily rail boardings by 29%",
            "29%",
            "29%",
            "The value differs.",
        ],
        ["nothing like this", census, "1%", "34%", "Wrong number."],
    ] {
        assert_eq!(
            judged(DBQ, DRAFT, wrong, "draft_is_wrong"),
            None,
            "{wrong:?}"
        );
    }
}

#[test]
fn saying_that_a_part_is_left_out_does_not_answer_it() {
    let dir = temp("left-out");
    let job = intake(&dir, DBQ);
    let start = DRAFT.find("However, the fiscal").unwrap();
    let end = DRAFT.find("Despite the valid").unwrap();
    let draft = format!(
        "{}This essay does not discuss rail capital construction that exceeded $110 million per kilometer.\n\n{}",
        &DRAFT[..start],
        &DRAFT[end..]
    );
    let raw = reply(
        &[],
        &[
            THESIS,
            [
                "T3",
                "",
                "rail capital construction exceeded $110 million per kilometer",
                "not_met",
            ],
        ],
    );
    let (items, _, _) = parse_review_reply(&raw, &job.requirements, &draft, DBQ).unwrap();
    let third = items.iter().find(|i| i.id == "T3").unwrap();
    assert_eq!(third.verdict, ReviewVerdict::NotMet, "{third:?}");
}

#[test]
fn the_handoff_counts_dropped_findings_and_says_where_they_are() {
    let dir = temp("dropped");
    let job = intake(&dir, DBQ);
    fs::create_dir_all(job.layout.draft_dir()).unwrap();
    fs::write(job.layout.draft_dir().join("full-draft.md"), DRAFT).unwrap();
    let same = [
        "led to a 29% increase",
        "increased daily rail boardings by 29%",
        "29%",
        "29%",
        "The value differs.",
    ];
    let gone = ["nothing like this", "", "", "", "Wrong number."];
    let route = Scripted::new(&[&reply(&[same, gone], &[THESIS])]);
    homeworky::review::run_independent_review(&job.layout, &job.requirements, DRAFT, &route, "m")
        .unwrap();
    let shown = homeworky::review::read_review_markdown(&job.layout).unwrap();
    assert!(
        shown.contains("2 reviewer statements were dropped"),
        "{shown}"
    );
    assert!(shown.contains("work/j1/review.json"), "{shown}");
}

/// `facts` from `eval --score --json` for a draft of example 14.
fn fact_counts(dir: &Temp, draft: &str) -> [u64; 2] {
    let path = dir.0.join("scored.md");
    fs::write(&path, draft).unwrap();
    let path = path.to_str().unwrap();
    let (_, out, _) = cli(&["eval", "--score", path, "--example", "14", "--json"]);
    let val = homeworky::json::parse(&out).unwrap();
    let facts = val.get("facts").unwrap();
    ["present", "only_copied"].map(|k| facts.get_u64(k).unwrap_or(99))
}

#[test]
fn copied_facts_are_present_and_counted_apart() {
    let dir = temp("copied");
    let copied = DBQ
        .lines()
        .find(|l| l.contains("4,800 apartments"))
        .and_then(|l| l.split('"').nth(1))
        .unwrap();
    assert_eq!(fact_counts(&dir, copied), [3, 3]);
    for lead in ["Document B shows that", "I think that"] {
        assert_eq!(
            fact_counts(&dir, &format!("{lead} {copied}")),
            [3, 3],
            "a short lead-in does not make the sentence the writer's own"
        );
    }
}

fn unsupported(assignment: &str, draft: &str) -> Vec<String> {
    homeworky::quality::score_draft(assignment, &[], &[], draft).unsupported
}

#[test]
fn right_figures_are_not_called_unsupported() {
    assert_eq!(
        unsupported(
            STATISTICS,
            "Retrieval averaged 86 and Rereading averaged 72, so the gap was 14 points.\n\nThe four retrieval scores give 344/4 = 86."
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        unsupported(STATISTICS, "Retrieval averaged 87 points, a gap of 23."),
        ["87", "23"]
    );
    // A table with no written formula.
    let table = "| Plant | Height (cm) |\n| --- | --- |\n| sun | 31 |\n| sun | 36 |\n| shade | 18 |\n| shade | 13 |\n";
    assert_eq!(
        unsupported(
            table,
            "Sunny plants averaged 33.5 cm and shaded ones 15.5 cm."
        ),
        Vec::<String>::new()
    );
    let moles = "On trouve n(Mg) = 1,20 / 24,3 = 4,94 × 10^-2 mol.";
    assert_eq!(unsupported(CHEMISTRY, moles), Vec::<String>::new());
    assert_eq!(
        unsupported(
            CHEMISTRY,
            "On trouve 4,94 × 10⁻² mol de Mg, soit 1,20 / 24,3."
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        unsupported(CHEMISTRY, &moles.replace("10^-2", "10^-3")).len(),
        1
    );
    let physics = include_str!("../examples/15-gymnasium-q2-physik-geschichte-de.md");
    let speed = "v = sqrt(2 * 9,8 * 5,0) = 9,9 m/s, also etwa 35,6 km/h.";
    assert_eq!(unsupported(physics, speed), Vec::<String>::new());
    assert_eq!(
        unsupported(physics, &speed.replace("35,6", "53,6")),
        ["53,6"]
    );
    assert_eq!(
        unsupported(
            physics,
            "Vgl. Lehrbuch, S. 214, und Meyer (S. 31-33); see p. 87."
        ),
        Vec::<String>::new()
    );
}

#[test]
fn numbers_written_as_words_count() {
    let words = "Rail cuts driving when homes sit beside it. Document A reports that people within eight hundred meters of light rail drove thirty-four percent less each week. \
Zoning decides how many people that is: corridors kept for single houses gained under four hundred homes, but upzoned ones gained four thousand eight hundred apartments, and boardings rose twenty-nine percent.\n\n\
Critics object that rail costs over one hundred ten million dollars per kilometer and that bus rapid transit could reach outer areas sooner.";
    let dir = temp("words");
    assert_eq!(fact_counts(&dir, words), [7, 0]);
    assert_eq!(unsupported(DBQ, words), Vec::<String>::new());
    assert_eq!(
        unsupported(DBQ, &words.replace("thirty-four", "forty-three")),
        ["forty-three percent"]
    );
    let first = include_str!("../examples/01-kindergarten-counting-and-sorting-en.md");
    let facts = homeworky::quality::example_facts("01").unwrap();
    let counted = homeworky::quality::score_draft(
        first,
        &facts[..2],
        &[],
        "I count seven apples. Three more apples make ten in total.",
    );
    assert!(counted.facts_missing.is_empty(), "{counted:?}");

    let task = "34 % ; 4 800 ; 26,5 % ; 91";
    for spelled in [
        "El informe dice que el treinta y cuatro por ciento de los hogares y cuatro mil ochocientos pisos son para noventa y una familias.",
        "Selon le rapport, trente-quatre pour cent des foyers et quatre mille huit cents logements sont pour quatre-vingt-onze familles.",
        "Der Bericht sagt, dass vierunddreißig Prozent der Haushalte und viertausendachthundert Wohnungen für die einundneunzig Familien sind.",
        "報告によると、三十四パーセントの世帯と四千八百戸の住宅が九十一の家族のためである。",
        "보고서에 따르면 삼십사 퍼센트의 가구와 사천팔백 채의 집이 구십일 가구를 위한 것이다.",
    ] {
        let report = homeworky::quality::score_draft(task, &[], &[], spelled);
        assert_eq!(report.unsupported, Vec::<String>::new(), "{spelled}");
        assert_eq!(report.quantities, 3, "{spelled}: {report:?}");
    }
    // Words that only look like numbers in another language.
    assert_eq!(
        unsupported(
            "Write about cats.",
            "The cat ate once. That was the end of the day, and it was quite enough for me."
        ),
        Vec::<String>::new()
    );
}

#[test]
fn the_spanish_history_list_accepts_the_writers_own_words() {
    let own = "En 1808 la crisis de la monarquía dejó el trono sin rey, y muchos americanos pensaron que el poder soberano volvía al pueblo. \
Por eso los ayuntamientos de cada ciudad asumieron el gobierno en nombre de sus vecinos. \
Además, las medidas de los Borbones habían subido los impuestos durante varias décadas seguidas. \
Los criollos veían cómo los mejores puestos se daban siempre a españoles llegados de la península.";
    let facts = homeworky::quality::example_facts("25").unwrap();
    let task = include_str!("../examples/25-grade11-spanish-historia-america-latina-es.md");
    let report = homeworky::quality::score_draft(task, &facts, &[], own);
    assert!(report.facts_missing.is_empty(), "{report:?}");
}

#[test]
fn example_numbers_are_normalized_and_damaged_setups_are_kept() {
    let dir = temp("normalize");
    let runs = dir.0.join("runs");
    let (code, out, err) = cli(&[
        "eval",
        "--compare",
        "one",
        "--examples",
        "0014,14",
        "--writer-model",
        "m",
        "--local-url",
        "http://127.0.0.1:1",
        "--dir",
        runs.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("| 14 | one | 0 of 1 |"), "{out}");

    let setup = dir.0.join("setup.txt");
    let damaged = [0xff, 0xfe, b'm'];
    fs::write(&setup, damaged).unwrap();
    let route = Scripted::new(&[DRAFT]);
    assert!(run_comparison(&dir.0, &route, &options("one", 1), |_| {}).is_err());
    assert_eq!(route.calls(), 0);
    assert_eq!(fs::read(&setup).unwrap(), damaged);
}

#[test]
fn a_draft_full_of_numbers_is_scored_quickly_and_says_what_it_skipped() {
    use std::fmt::Write as _;
    let mut many = String::new();
    for n in 0..60_000u32 {
        let _ = write!(many, "{} ", n * 7 + 11);
    }
    let started = std::time::Instant::now();
    let report = homeworky::quality::score_draft(DBQ, &[], &[], &many);
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    assert!(report.render_text().contains("numbers were not checked"));
}

#[test]
fn a_worksheet_honors_an_asked_for_review_and_judge() {
    use homeworky::deliver::{
        PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
        run_pipeline_with_policy_and_progress,
    };
    let run = |label: &str, review: bool, judge: &str| {
        let dir = temp(label);
        let job = intake(&dir, ALGEBRA);
        let verdict = reply(&[], &[["T1", "3x + 5 = 2x - 11, so x = -16", "", "met"]]);
        let second = if review {
            verdict.as_str()
        } else {
            "No fixes needed."
        };
        let route = Scripted::new(&[WORKSHEET_ANSWER, second, "No fixes needed."]);
        let done = run_pipeline_with_policy_and_progress(
            &DataDir::new(dir.0.join("data")),
            &job.layout,
            &PipelineRunOptions {
                writer: (&route, "m".into()),
                judge: (&route, judge.into()),
                versions: 1,
                max_loops: 1,
                voice: VoiceOptions::default(),
                resume: false,
            },
            &PipelinePolicyConfig {
                review,
                ..PipelinePolicyConfig::default()
            },
            |_| {},
        )
        .unwrap();
        let handoff = fs::read_to_string(done.delivery.handoff_path).unwrap();
        let models: Vec<String> = route
            .seen
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.model.clone())
            .collect();
        (models, handoff)
    };
    let (models, handoff) = run("asked-review", true, "judge");
    assert_eq!(models, ["m", "judge"]);
    assert!(handoff.contains("## Independent review"), "{handoff}");
    assert!(!handoff.contains("no second model read it"));
    let (models, handoff) = run("asked-judge", false, "judge");
    assert!(models.contains(&"judge".to_owned()), "{models:?}");
    assert!(!handoff.contains("no second model read it"));
    assert_eq!(run("asked-nothing", false, "m").0, ["m"]);

    let (_, _, err) = cli(&["run", "no-such-job", "--model", "m", "--review"]);
    assert!(!err.contains("needs --mode agent"), "{err}");
}

/// One comparison trial of example 27: its draft, handoff, saved record and the whole result table.
fn chemistry_trial(label: &str, mode: &str, route: &Scripted) -> [String; 4] {
    let dir = temp(label);
    let mut wanted = options(mode, 1);
    wanted.examples = vec!["27".into()];
    let got = run_comparison(&dir.0, route, &wanted, |_| {}).unwrap();
    let read = |path: String| fs::read_to_string(dir.0.join(path)).unwrap_or_default();
    [
        read(format!("27/{mode}-1/draft.md")),
        read(format!("jobs/output/e27-{mode}-1-a1/handoff.md")),
        read(format!("27/{mode}-1/trial.json")),
        got.render_markdown(),
    ]
}

const CUT_REPORT: &str = "CUT:## 3. R\u{e9}actif limitant\n\nIl faut 2 mol de HCl pour 1 mol de Mg. La quantit\u{e9} restante de Mg est 0,04";

#[test]
fn a_cut_off_answer_goes_on_where_it_stopped() {
    // The second reply repeats the last words, and is cut off as well.
    let route = Scripted::new(&[
        CUT_REPORT,
        "CUT:restante de Mg est 0,0494 mol.\n\n## 4.",
        "## 4. Volume\n\nV = 0,98 L.",
        "No corrections needed.",
    ]);
    let [draft, handoff, trial, table] = chemistry_trial("goes-on", "fast", &route);
    assert!(
        draft.contains(
            "La quantit\u{e9} restante de Mg est 0,0494 mol.\n\n## 4. Volume\n\nV = 0,98 L."
        ),
        "{draft}"
    );
    assert_eq!(draft.matches("restante de Mg").count(), 1, "{draft}");
    assert!(!draft.contains("Unfinished") && !handoff.contains("Unfinished"));
    assert!(trial.contains(r#""finish_reason": "stop""#), "{trial}");
    assert!(table.contains("| 27 | fast | 1 of 1 | 0 of 1 |"), "{table}");
    // The follow-up sees the assignment and the answer so far.
    let seen = route.seen.lock().unwrap();
    assert!(seen[1].user.contains("Mg") && seen[1].user.contains("quantit\u{e9} restante"));
    // There is room for a whole lab report.
    assert!(
        seen[0].max_tokens.unwrap() >= 4_000,
        "{:?}",
        seen[0].max_tokens
    );
}

#[test]
fn a_draft_that_stays_cut_off_says_so_in_both_files() {
    let twice = Scripted::new(&[
        CUT_REPORT,
        "CUT:0,0494 mol. Le volume est donc",
        "CUT:de 0,98 L, et la masse",
        "No corrections needed.",
    ]);
    let down = Scripted::new(&[CUT_REPORT, "DOWN", "No corrections needed."]);
    for (label, route) in [("stays-cut", &twice), ("no-follow-up", &down)] {
        let [draft, handoff, trial, table] = chemistry_trial(label, "fast", route);
        assert!(draft.contains("> **Unfinished draft.**"), "{draft}");
        assert!(draft.contains("restante de Mg est 0,04"), "{draft}");
        assert!(handoff.contains("**Unfinished draft.**"), "{handoff}");
        assert!(trial.contains(r#""finish_reason": "length""#), "{trial}");
        assert!(table.contains("| 27 | fast | 1 of 1 | 1 of 1 |"), "{table}");
    }
}

#[test]
fn a_plain_call_gets_as_much_room_as_the_fast_path() {
    let plain = Scripted::new(&["CUT:Une r\u{e9}ponse"]);
    let [_, _, trial, table] = chemistry_trial("plain-room", "one", &plain);
    assert!(trial.contains(r#""finish_reason": "length""#), "{trial}");
    assert!(table.contains("| 27 | one | 1 of 1 | 1 of 1 |"), "{table}");
    let fast = Scripted::new(&[CUT_REPORT, "CUT:0,0494 mol. Le", "CUT:volume est", "Ok."]);
    chemistry_trial("fast-room", "fast", &fast);
    let room = |r: &Scripted, n: usize| -> u64 {
        let seen = r.seen.lock().unwrap();
        seen.iter().take(n).filter_map(|q| q.max_tokens).sum()
    };
    assert_eq!(room(&plain, 1), room(&fast, 3));
    // Trials saved before this was recorded do not pass as complete.
    let dir = temp("old-trial");
    let old = dir.0.join("14/one-1");
    fs::create_dir_all(&old).unwrap();
    fs::write(dir.0.join("setup.txt"), "model=m").unwrap();
    fs::write(
        old.join("trial.json"),
        r#"{"example":"14","mode":"one","repeat":1,"error":null,"calls":1,"prompt_tokens":9,"output_tokens":9,"elapsed_ms":9}"#,
    )
    .unwrap();
    fs::write(old.join("draft.md"), DRAFT).unwrap();
    let table = score_saved(&dir.0).unwrap().render_markdown();
    assert!(
        table.contains("| 14 | one | 1 of 1 | not recorded |"),
        "{table}"
    );
}

#[test]
fn an_agent_section_that_was_cut_off_is_asked_for_again() {
    let section = |heading: &str, body: &str| {
        format!(r#"{{"tool":"write_section","args":{{"heading":"{heading}","body":"{body}"}}}}"#)
    };
    let (first, second) = (
        section("1. Mole", "n = 1,20 / 24,3 = 0,0494 mol de Mg."),
        section("2. Volume", "V = 0,98 L de dihydrog\u{e8}ne."),
    );
    let finish = r#"{"tool":"finish_draft","args":{"summary":"ok"}}"#;
    let count = |s: &Scripted| s.calls();

    // A tool call that never closed must not end the run with one section.
    let lost = format!("CUT:{}", &second[..second.len() - 20]);
    let route = Scripted::new(&[&first, &lost, &second, finish, finish, "Ok.", "Ok.", "Ok."]);
    let [draft, _, trial, _] = chemistry_trial("agent-lost", "agent", &route);
    assert!(
        draft.contains("0,0494") && draft.contains("V = 0,98 L"),
        "{draft}"
    );
    assert!(!draft.contains("Unfinished"), "{draft}");
    assert!(
        trial.contains(r#""finish_reason": "stop""#),
        "{} {trial}",
        count(&route)
    );

    // A section that is never written again is named.
    let cut = format!("CUT:{second}");
    let route = Scripted::new(&[&first, &cut, finish, finish, "Ok.", "Ok.", "Ok."]);
    let [draft, handoff, trial, _] = chemistry_trial("agent-cut", "agent", &route);
    assert!(draft.contains("Cut short: 2. Volume."), "{draft}");
    assert!(handoff.contains("Cut short: 2. Volume."), "{handoff}");
    assert!(trial.contains(r#""finish_reason": "length""#), "{trial}");
}

/// Stops every section at the output limit, follow-ups included.
struct ShortOfRoom;

impl RouteAdapter for ShortOfRoom {
    fn id(&self) -> &'static str {
        "short-of-room"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let section = req.system.starts_with("Write one deliverable section");
        Ok(ModelReply {
            text: if section {
                "The train saves"
            } else {
                "No change."
            }
            .into(),
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(1),
            completion_tokens: Some(1),
            finish_reason: Some(if section { "length" } else { "stop" }.into()),
        })
    }
}

#[test]
fn cut_off_sections_of_the_staged_pipeline_are_named() {
    use homeworky::deliver::{
        ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
        run_pipeline_with_policy_and_progress,
    };
    let dir = temp("staged-cut");
    let job = intake(&dir, DBQ);
    let done = run_pipeline_with_policy_and_progress(
        &DataDir::new(dir.0.join("data")),
        &job.layout,
        &PipelineRunOptions {
            writer: (&ShortOfRoom, "m".into()),
            judge: (&ShortOfRoom, "m".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode: ExecutionMode::Classic,
            ..PipelinePolicyConfig::default()
        },
        |_| {},
    )
    .unwrap();
    let draft = fs::read_to_string(done.delivery.deliverable_path).unwrap();
    let handoff = fs::read_to_string(done.delivery.handoff_path).unwrap();
    assert!(draft.contains("> **Unfinished draft.**"), "{draft}");
    assert!(handoff.contains("**Unfinished draft.**"), "{handoff}");
}
