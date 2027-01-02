//! Wave 117 tests: the "Check these first" list through a real run, and the prompts and checks
//! that used to push a writer to invent sources.

use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use homeworky::helpers::detect_citation_styles;
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::trust::TrustReport;

static SEQ: AtomicU64 = AtomicU64::new(1);

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(relative: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative))
        .unwrap()
        .replace("\r\n", "\n")
}

/// Answers every writing call with the same draft and keeps the prompts.
struct Writer {
    draft: String,
    prompts: Mutex<Vec<String>>,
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
        self.prompts
            .lock()
            .unwrap()
            .push(format!("{}\n{}", req.system, req.user));
        let review = req.system.to_lowercase().contains("review");
        Ok(ModelReply {
            text: if review {
                "NONE".into()
            } else {
                self.draft.clone()
            },
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(30),
            completion_tokens: Some(25),
            finish_reason: Some("stop".into()),
        })
    }
}

fn start(assignment: &str) -> (Temp, DataDir, IntakeResult) {
    start_with(assignment, None)
}

fn start_with(assignment: &str, reading: Option<&str>) -> (Temp, DataDir, IntakeResult) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-wave117-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Undergraduate,
        language: "fr".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).unwrap();
    let mut sources = vec![IntakeSource::PastedText {
        label: "task.md".into(),
        content: assignment.into(),
    }];
    if let Some(text) = reading {
        let file = root.join("reading.md");
        fs::write(&file, text).unwrap();
        sources.push(IntakeSource::ReadingFile(file));
    }
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "tp".into(),
            sources,
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .unwrap();
    (Temp(root), data, intake)
}

/// Runs the fast mode and returns the handoff and every prompt.
fn deliver(data: &DataDir, intake: &IntakeResult, draft: &str) -> (String, Vec<String>) {
    deliver_in(ExecutionMode::Fast, data, intake, draft)
}

fn deliver_in(
    mode: ExecutionMode,
    data: &DataDir,
    intake: &IntakeResult,
    draft: &str,
) -> (String, Vec<String>) {
    let writer = Writer {
        draft: draft.into(),
        prompts: Mutex::new(Vec::new()),
    };
    run_pipeline_with_policy_and_progress(
        data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (&writer, "local-mock".into()),
            judge: (&writer, "local-mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        &PipelinePolicyConfig {
            mode,
            ..PipelinePolicyConfig::default()
        },
        |_| {},
    )
    .unwrap();
    let handoff = fs::read_to_string(intake.layout.handoff_path()).unwrap();
    (handoff, writer.prompts.into_inner().unwrap())
}

#[test]
fn an_invented_textbook_opens_the_handoff_and_correct_numbers_are_one_count() {
    let (_temp, data, intake) = start(&read(
        "examples/27-undergrad-french-chimie-stoechiometrie-fr.md",
    ));
    let (handoff, prompts) = deliver(
        &data,
        &intake,
        &read("tests/fixtures/trust/saved-27-fast.md"),
    );

    let list = handoff.find("## Check these first").expect("list");
    let about = handoff.find("## About this draft").expect("about");
    assert!(
        list < about && handoff[..list].lines().count() <= 2,
        "{handoff}"
    );
    let top = &handoff[list..about];
    let first = top
        .lines()
        .find(|l| l.starts_with("1. "))
        .expect("first item");
    assert!(first.contains("Chang, Raymond"), "{top}");
    assert!(
        first.contains("This source is not in your materials. Check that it exists, or remove it.")
    );
    assert!(
        top.contains("every number and quotation is in your materials or was recalculated"),
        "{top}"
    );

    // The calculations used to fill a table of more than twenty rows.
    let rows = handoff
        .lines()
        .filter(|l| l.starts_with('|') && l.contains("| uncited"))
        .count();
    assert!(rows <= 2, "{rows} rows\n{handoff}");
    // `sources d'erreur` are causes of error, not references.
    assert!(!handoff.contains("Cite grounded"), "{handoff}");
    // The assignment is the only stored source, so there is nothing to cite.
    assert!(!handoff.contains("add `[S<n>]` citations"), "{handoff}");

    // The writer is told not to invent a source and is never asked for a reference list.
    assert!(prompts[0].contains("Never invent a source, author, year, study or quotation"));
    assert!(prompts[0].contains("[add your source]"));
    for prompt in &prompts {
        assert!(!prompt.contains("Works Cited"), "{prompt}");
        assert!(!prompt.contains("Citation style: MLA"), "{prompt}");
    }

    // The saved report, the command line and its JSON show the same list.
    let report = TrustReport::read(&intake.layout).expect("saved report");
    assert!(report.matched.len() >= 5, "{report:?}");
    let root = data.root().to_string_lossy().into_owned();
    let status = |extra: &[&str]| {
        let mut args = vec!["--data-dir", &root, "status", "tp"];
        args.extend(extra);
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = homeworky::cli::run(&args, &mut Cursor::new(""), &mut out, &mut err);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        String::from_utf8(out).unwrap()
    };
    let text = status(&[]);
    assert!(text.contains("check these first:"), "{text}");
    for line in report.lines() {
        assert!(text.contains(&line), "{line}\n{text}");
    }
    let json = homeworky::json::parse(&status(&["--json"])).unwrap();
    let listed = json.get_array("check_first").expect("check_first");
    assert_eq!(listed.len(), report.items().len());
    assert_eq!(
        json.get_str("check_first_note"),
        Some(report.note().as_str())
    );
    assert!(
        text.contains("cannot tell whether an argument is good"),
        "{text}"
    );
    assert!(
        top.contains("there was no number or quotation to compare"),
        "{top}"
    );
}

#[test]
fn a_clean_answer_says_so_in_one_sentence() {
    let (_temp, data, intake) = start("Solve 2x + 3 = 11 for x. Show each step.\n");
    let (handoff, _) = deliver(&data, &intake, "1. 2x + 3 = 11 gives 2x = 8, so x = 4.");
    let list = handoff.find("## Check these first").unwrap();
    let about = handoff.find("## About this draft").unwrap();
    assert!(
        handoff[list..about].contains("found nothing to point out"),
        "{handoff}"
    );
    assert!(handoff[list..about].contains("cannot tell whether an argument is good"));
}

#[test]
fn a_level_or_a_label_with_a_number_is_not_an_author_with_a_page() {
    for plain in [
        "Compte Rendu de TP de Chimie (Licence 1)",
        "Algebra (Grade 9)",
        "Read the chart (Figure 2).",
        "Ensayo (Parte 2)",
        "Aufsatz (Klasse 10)",
    ] {
        assert_eq!(detect_citation_styles(plain), Vec::new(), "{plain}");
    }
    assert_eq!(
        detect_citation_styles("As argued by the author (Lowry 42).").len(),
        1
    );
}

#[test]
fn a_named_style_without_sources_does_not_ask_for_a_reference_list() {
    let (_temp, _data, intake) =
        start("Write a 300 word essay in APA style on why cities plant trees.\n");
    let framing = fs::read_dir(intake.layout.work_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .chain(
            fs::read_dir(intake.layout.notes_dir())
                .unwrap()
                .flatten()
                .map(|e| e.path()),
        )
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| fs::read_to_string(p).unwrap_or_default())
        .collect::<String>();
    // Readings can be added later. Then the list is wanted, and it holds only them.
    assert!(
        framing.contains("If readings were supplied, add a Works Cited / References section"),
        "{framing}"
    );
    assert!(
        framing.contains("If none were, leave it out and write [add your source]"),
        "{framing}"
    );
    assert!(!framing.contains("Include a Works Cited"), "{framing}");
}

#[test]
fn the_prompt_forbids_citations_only_without_readings() {
    let (_temp, data, intake) = start("Write 100 words on why iron rusts.\n");
    let (_, prompts) = deliver(&data, &intake, "Iron rusts in wet air.");
    assert!(prompts[0].contains("no citations unless the assignment asks"));

    let (_temp, data, intake) = start_with(
        "Write 100 words on why iron rusts.\n",
        Some("Rust\n\nIron turns into iron oxide in wet air.\n"),
    );
    let (_, prompts) = deliver(&data, &intake, "Iron rusts in wet air [S2].");
    assert!(
        prompts[0].contains("Never invent a source"),
        "{}",
        prompts[0]
    );
    assert!(
        !prompts[0].contains("no citations unless"),
        "{}",
        prompts[0]
    );
}

#[test]
fn a_section_prompt_asks_for_tags_or_forbids_citations_but_not_both() {
    for (reading, asks) in [
        (None, false),
        (Some("Rust\n\nIron rusts in wet air.\n"), true),
    ] {
        let (_temp, data, intake) = start_with("Write 300 words on why iron rusts.\n", reading);
        let draft = "## Rust\n\nIron rusts in wet air.\n";
        let (_, prompts) = deliver_in(ExecutionMode::Classic, &data, &intake, draft);
        let section = prompts
            .iter()
            .find(|p| p.contains("Write one deliverable section"))
            .expect("section prompt");
        assert_eq!(section.contains("Cite real sources using bare [S1]"), asks);
        assert_eq!(
            section.contains("no citations unless the assignment asks"),
            !asks
        );
        assert!(section.contains("Never invent a source"));
    }
}

#[test]
fn a_question_without_an_answer_opens_the_handoff() {
    let sheet = "Worksheet: fill in the answers.\n1. What is the capital of France?\n2. Name the longest river of Africa.\n";
    let (_temp, data, mut intake) = start(sheet);
    intake.requirements.output_mode = Some(homeworky::schema::OutputMode::Fill);
    assert_eq!(intake.requirements.tasks.len(), 2);
    let (handoff, _) = deliver(
        &data,
        &intake,
        "## 1. What is the capital of France?\n\nParis.\n",
    );
    let (top, _) = handoff.split_once("## About this draft").unwrap();
    assert!(top.contains("1. No answer: `"), "{top}");
    assert!(top.contains("longest river"), "{top}");
    let item = top.lines().find(|l| l.contains("No answer:")).unwrap();
    assert!(!item.contains("France"), "{item}");

    let both = "## 1. What is the capital of France?\n\nParis.\n\n## 2. Name the longest river of Africa.\n\nThe Nile.\n";
    let (handoff, _) = deliver(&data, &intake, both);
    assert!(!handoff.contains("No answer:"), "{handoff}");
}

#[test]
fn a_wrong_formula_is_shown_once() {
    let (_temp, data, intake) = start("Write 100 words on how to add and multiply.\n");
    let draft = "First, $2(3) = 7$ and then 12 + 4 = 17. Also $5 \\times 4 = 20$.";
    let (handoff, _) = deliver(&data, &intake, draft);
    let (top, rest) = handoff.split_once("## About this draft").unwrap();
    assert_eq!(top.matches("Calculation:").count(), 2, "{top}");
    assert!(top.contains("the left side works out to 6"), "{top}");
    assert!(rest.contains("to check, listed at the top"), "{rest}");
    assert!(!rest.contains("- Check:"), "{rest}");
    for sum in ["2(3) = 7", "12 + 4 = 17"] {
        assert_eq!(handoff.matches(sum).count(), 1, "{sum}: {handoff}");
    }
}

/// The rubric comment for a row, from a run without supplied readings.
fn rubric_comment(row: &str) -> String {
    let task = format!(
        "Write a 100 word lab note on rust.\n\nRubric:\n| Criterion | Weight |\n| --- | --- |\n| {row} | 100% |\n"
    );
    let (_temp, data, intake) = start(&task);
    let (_, _) = deliver(
        &data,
        &intake,
        "Iron reacts with water and air and turns into rust.",
    );
    fs::read_to_string(intake.layout.qa_report_path()).unwrap()
}

#[test]
fn only_a_rubric_row_about_sources_asks_for_sources() {
    for row in [
        "Analyse critique des sources d'erreur experimentale",
        "Accuracy of the sources of error",
        "Accurate evidence from the experiment",
    ] {
        let report = rubric_comment(row);
        assert!(
            !report.contains("Cite grounded") && !report.contains("asks for sources"),
            "{row}: {report}"
        );
    }
    let asked = rubric_comment("Use of outside sources and citations");
    assert!(
        asked.contains("none were supplied. Add your own"),
        "{asked}"
    );
    let unique: HashSet<&str> = asked.matches("Cite grounded").collect();
    assert!(unique.is_empty());
}
