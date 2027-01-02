//! Revising never makes a draft worse: replays of agent runs that lost, repeated or inflated text.
//!
//! Every case here comes from a live run on a public example assignment (18, 25 or 14).
#![allow(clippy::too_many_lines)]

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

const POLICY_BRIEF: &str = include_str!("../examples/18-undergrad-economics-policy-brief-en.md");
const HISTORY_ESSAY: &str =
    include_str!("../examples/25-grade11-spanish-historia-america-latina-es.md");

const EXEC: &str = "The City Council should adopt a targeted off-peak fare subsidy ($1.00 during off-peak hours, $2.50 during peak) rather than universal fare-free transit. This recommendation balances fiscal sustainability with equity and better use of off-peak capacity. Universal fare-free transit is simple, but it requires $14.4 million in replacement general-fund revenue and delays fleet upgrades. A time-differentiated price keeps most farebox revenue while it fills midday buses that currently run at only 31% capacity, compared with 94% during peak hours. The council can put the new price in place with the next fare table, measure boardings for two quarters, and then decide whether to widen the discount. That sequence keeps the decision reversible, which matters when the budget is tight, and it gives riders who travel outside commuting hours a visible benefit in the first month instead of a promise that depends on new taxes.";

const FISCAL_FREE: &str = "The choice between targeted subsidies and universal fare-free transit hinges on marginal cost and revenue. Currently, farebox revenue covers 24% ($14.4 million) of the $60.0 million annual bus operating budget. Universal fare-free transit eliminates this revenue stream entirely, so the city would have to find the same amount in new general-fund taxes. In prior municipal pilots this policy raised off-peak ridership by 28%, but it also delayed the fleet frequency upgrades that riders were promised.";

const FISCAL_TARGETED: &str = "In contrast, a targeted off-peak subsidy preserves peak revenue while it lowers the price of trips that cost the city almost nothing to provide. A midday bus that runs two thirds empty already has its driver, fuel and maintenance paid for, so the marginal cost of one more passenger is close to zero. Peak buses are different, because every added rider slows boarding and brings forward the day when another vehicle must be bought.";

const EQUITY_CRITICS: &str = "Critics of time-differentiated pricing argue that it creates administrative complexity and inequitable outcomes for low-income riders. The strongest counterargument is that means-tested or time-based subsidies may exclude the most vulnerable people, who rely on transit for essential trips such as medical appointments or night-shift work. Dynamic pricing also requires sophisticated ticketing infrastructure and staff training, which increases administrative costs.";

const EQUITY_REPLY: &str = "However, these concerns can be mitigated through policy design. The city could offer discounted monthly passes for low-income residents that apply to both peak and off-peak travel, ensuring equity without abandoning fiscal responsibility. The current flat fare already imposes a regressive burden on low-income riders, so a targeted subsidy can improve equity by making off-peak travel more affordable for those who need it most. The key is to ensure that any pricing structure does not penalize essential travel but encourages efficient use of public resources.";

/// The model's shorter version of the whole fiscal section, sent for `P2`.
const FISCAL_REWRITE: &str = "The trade-off hinges on marginal cost versus revenue. Currently, farebox revenue covers 24% ($14.4 million) of the $60.0 million annual bus operating budget. Universal fare-free transit eliminates this revenue stream entirely, so the city would have to find the same amount in new general-fund taxes. In prior municipal pilots it raised off-peak ridership by 28%, but it also delayed fleet frequency upgrades.\n\nIn contrast, a targeted off-peak subsidy preserves peak revenue while it lowers the price of trips that cost the city almost nothing to provide. A midday bus already has its driver, fuel and maintenance paid for, so the marginal cost of one more passenger is close to zero.";

/// The model's shorter version of the whole equity section, sent for `P3` ("section 3").
const EQUITY_REWRITE: &str = "Critics argue that time-differentiated pricing creates administrative complexity and inequity for low-income riders who rely on transit for essential trips, such as medical appointments. Dynamic pricing also requires sophisticated ticketing infrastructure, increasing administrative costs.\n\nHowever, these concerns can be mitigated. The city could offer discounted monthly passes for low-income residents that apply to both peak and off-peak travel, ensuring equity without abandoning fiscal responsibility. The current flat fare already imposes a regressive burden, so a targeted subsidy can improve equity by making off-peak travel more affordable. The key is to ensure that pricing does not penalize essential travel but encourages efficient use of public resources.";

type Call = (&'static str, Vec<(&'static str, String)>);

struct Scripted {
    calls: Mutex<Vec<Call>>,
    /// Tool results and nudges in the order the model saw them.
    seen: Mutex<Vec<String>>,
    /// Answers for plain model calls (fast path and QA). The last one repeats.
    texts: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(calls: Vec<Call>) -> Self {
        Self {
            calls: Mutex::new(calls),
            seen: Mutex::new(Vec::new()),
            texts: Mutex::new(vec!["Looks complete.".into()]),
        }
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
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
        let mut texts = self.texts.lock().unwrap();
        let text = if texts.len() > 1 {
            texts.remove(0)
        } else {
            texts[0].clone()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1".into(),
            model: req.model.clone(),
            prompt_tokens: Some(1),
            completion_tokens: Some(1),
            finish_reason: Some("stop".into()),
        })
    }
    fn call_chat(&self, req: &ChatRequest) -> Result<ChatReply, RouteError> {
        if let Some(last) = req
            .messages
            .iter()
            .rev()
            .find(|m| matches!(m.role, ChatRole::Tool | ChatRole::User))
        {
            self.seen.lock().unwrap().push(last.content.clone());
        }
        let mut calls = self.calls.lock().unwrap();
        let (name, args) = if calls.is_empty() {
            ("run_checks", Vec::new())
        } else {
            calls.remove(0)
        };
        if name == "text" {
            return Ok(ChatReply {
                content: args[0].1.clone(),
                tool_calls: Vec::new(),
                host: "127.0.0.1".into(),
                model: req.model.clone(),
                prompt_tokens: Some(1),
                completion_tokens: Some(1),
                finish_reason: Some("stop".into()),
            });
        }
        // An extra `cut` argument stands for a reply that stopped at the output limit.
        let cut = args.iter().any(|(k, _)| *k == "cut");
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
            finish_reason: Some(if cut { "length" } else { "tool_calls" }.into()),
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

fn finish() -> Call {
    ("finish_draft", vec![("summary", "Done.".into())])
}

/// Three sections as in the live runs: P1, then P2 and P3, then P4 and P5.
fn policy_sections() -> Vec<Call> {
    vec![
        write("Executive Recommendation", EXEC),
        write(
            "Fiscal and Capacity Trade-offs",
            &format!("{FISCAL_FREE}\n\n{FISCAL_TARGETED}"),
        ),
        write(
            "Equity and Administrative Counterarguments",
            &format!("{EQUITY_CRITICS}\n\n{EQUITY_REPLY}"),
        ),
    ]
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
        "homeworky-wave115-{tag}-{}-{}",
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

fn run(j: &Job, route: &Scripted, max_turns: usize, feedback: Option<&str>) -> HarnessRunResult {
    let bind = ProfileBind::read_from_job(&j.intake.layout).unwrap();
    let mut cfg = HarnessConfig::for_model("writer");
    cfg.max_turns = Some(max_turns);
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

/// Runs the whole pipeline and returns the deliverable and the handoff.
fn deliver(j: &Job, route: &Scripted, mode: ExecutionMode, max_turns: usize) -> (String, String) {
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
            mode,
            force_full_pipeline: false,
            stage_policy: None,
            version_models: Vec::new(),
            max_turns: Some(max_turns),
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

fn words(text: &str) -> usize {
    homeworky::helpers::count_words(text)
}

fn draft(res: &HarnessRunResult) -> String {
    fs::read_to_string(&res.draft_path).unwrap()
}

#[test]
fn whole_section_sent_for_one_paragraph_points_to_the_rest_of_the_section() {
    // Run 1 and run 2 on example 18: 501 -> 603 and 567 -> 711 words.
    let j = job("section-as-paragraph", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(edit("P2", "replace", FISCAL_REWRITE));
    calls.push(edit("P4", "delete", ""));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 6, None);
    let text = draft(&res);
    assert_eq!(text.matches("preserves peak revenue").count(), 1, "{text}");
    assert_eq!(text.matches("revenue stream entirely").count(), 1, "{text}");
    assert!(text.contains("Critics of time-differentiated"), "{text}");
    let reply = &route.seen()[4];
    assert!(reply.contains("worded like [P4] in 'Fiscal"), "{reply}");
    assert!(reply.contains("Draft went from"), "{reply}");
}

#[test]
fn paragraph_id_used_as_a_section_number_rewrites_the_matching_section() {
    // Run 1 on example 18: the equity section was sent for "P3", which is a fiscal paragraph. The
    // fiscal section then repeated the equity section and lost half of its comparison.
    let j = job("id-as-section", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(edit("P3", "replace", EQUITY_REWRITE));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 5, None);
    let text = draft(&res);
    assert!(text.contains("preserves peak revenue"), "{text}");
    assert_eq!(
        text.matches("discounted monthly passes").count(),
        1,
        "{text}"
    );
    assert_eq!(text.matches("regressive burden").count(), 1, "{text}");
    let fiscal = text.split("## ").nth(2).unwrap();
    assert!(!fiscal.contains("Critics"), "{fiscal}");
}

#[test]
fn inserting_text_that_is_already_there_names_the_twin() {
    let j = job("insert-repeat", "Write a policy brief about bus fares.");
    let mut calls = policy_sections();
    calls.push(edit("P2", "insert_after", FISCAL_REWRITE));
    calls.push(edit("P5", "delete", ""));
    calls.push(edit("P2", "delete", ""));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 7, None);
    let reply = &route.seen()[4];
    assert!(reply.contains("Applied insert_after"), "{reply}");
    assert!(
        reply.contains("[P2] in 'Fiscal") && reply.contains("[P5] in 'Fiscal"),
        "{reply}"
    );
    assert!(reply.contains("Draft went from"), "{reply}");
    let text = draft(&res);
    assert_eq!(text.matches("preserves peak revenue").count(), 1, "{text}");
    assert_eq!(text.matches("revenue stream entirely").count(), 1, "{text}");
}

#[test]
fn length_feedback_says_how_many_words_to_cut_and_where() {
    let j = job("length-feedback", POLICY_BRIEF);
    let mut calls = policy_sections();
    // Pad one section so the draft passes the limit, as in both live runs.
    calls[2] = write(
        "Equity and Administrative Counterarguments",
        &format!(
            "{EQUITY_CRITICS}\n\n{EQUITY_REPLY}\n\nSeveral neighbouring cities publish a one page guide with the off-peak hours printed in large type, and drivers report that most passengers learn the rule within a few weeks. A short trial on two routes would show whether the same holds here, and the council could review complaints, boardings and cash handling before it extends the scheme to every route in the network."
        ),
    );
    let route = Scripted::new(calls);
    let res = run(&j, &route, 4, None);
    let total = words(&draft(&res));
    assert!((501..=549).contains(&total), "{total}");
    let reply = &route.seen()[3];
    let cut = total - 500;
    assert!(
        reply.contains(&format!(
            "{total} words, limit 500: cut at least {cut} words"
        )),
        "{reply}"
    );
    assert!(
        reply.contains("Longest section is 'Equity and Administrative Counterarguments'"),
        "{reply}"
    );
    assert!(!reply.contains("address R4"), "{reply}");
    assert!(reply.contains("[P4]"), "{reply}");
    // A few words over is still a known problem, in the result and in its summary.
    assert!(!res.checks_passed);
    assert!(res.summary.contains("limit 500"), "{}", res.summary);
}

#[test]
fn deleting_a_required_part_to_fit_the_limit_is_refused() {
    // Run 2 on example 18: P2 was deleted, and the fare-free half of the comparison went with it.
    let j = job("delete-required", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(edit("P2", "delete", ""));
    calls.push(finish());
    calls.push(finish());
    let route = Scripted::new(calls);
    let res = run(&j, &route, 7, None);
    let text = draft(&res);
    assert!(text.contains("eliminates this revenue stream"), "{text}");
    assert!(text.contains("28%"), "{text}");
    let reply = &route.seen()[4];
    assert!(reply.contains("NOT APPLIED"), "{reply}");
    assert!(reply.contains("28") && reply.contains("60"), "{reply}");
}

#[test]
fn rewriting_a_section_without_its_comparison_is_refused() {
    let j = job("rewrite-drops", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(write("Fiscal and Capacity Trade-offs", FISCAL_TARGETED));
    let res = run(&j, &Scripted::new(calls), 5, None);
    assert!(draft(&res).contains("$60.0 million"));
}

#[test]
fn deleting_the_only_paragraph_of_a_section_is_refused() {
    let j = job("empty-section", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(edit("P1", "delete", ""));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 5, None);
    assert!(
        route.seen()[4].contains("without text"),
        "{}",
        route.seen()[4]
    );
    assert!(draft(&res).contains("The City Council should adopt"));
}

#[test]
fn an_edit_that_inflates_a_long_draft_is_refused() {
    let j = job("inflate", POLICY_BRIEF);
    let mut calls = policy_sections();
    let filler = "Neighbouring towns tried several ticket designs before settling on one, and their planners describe a slow process in which paper leaflets, station posters, radio notices and evening meetings each reached a different group of residents, so the council should expect to repeat its message often and in more than one language before habits change. ";
    calls.push(edit(
        "P5",
        "insert_after",
        &format!("{filler}{}", filler.replace("tried", "tested")),
    ));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 5, None);
    assert!(words(&draft(&res)) <= 500, "{}", words(&draft(&res)));
    assert!(
        route.seen()[4].contains("NOT APPLIED"),
        "{}",
        route.seen()[4]
    );
}

#[test]
fn repeated_paragraphs_block_the_checks_and_reach_the_handoff() {
    let j = job("repeat-blocks", POLICY_BRIEF);
    let calls = vec![
        write("Executive Recommendation", EXEC),
        write(
            "Fiscal and Capacity Trade-offs",
            &format!("{FISCAL_FREE}\n\n{EQUITY_REPLY}"),
        ),
        write(
            "Equity and Administrative Counterarguments",
            &format!("{EQUITY_CRITICS}\n\n{EQUITY_REPLY}\n\n{FISCAL_TARGETED}"),
        ),
        finish(),
        finish(),
    ];
    let route = Scripted::new(calls);
    let (_, handoff) = deliver(&j, &route, ExecutionMode::Agent, 6);
    let blocked = &route.seen()[4];
    assert!(blocked.contains("FINISH BLOCKED"), "{blocked}");
    assert!(blocked.contains("duplicate text"), "{blocked}");
    assert!(
        handoff.contains("Known problem in this draft: duplicate text"),
        "{handoff}"
    );
    // It opens the handoff, and it is there once.
    let (top, rest) = handoff.split_once("## About this draft").unwrap();
    assert!(top.contains("Known problem in this draft"), "{top}");
    assert!(!rest.contains("Known problem in this draft"), "{rest}");
    let log = fs::read_to_string(j.intake.layout.work_dir().join("harness-session.jsonl")).unwrap();
    assert!(log.contains("checks_passed=false"), "{log}");
}

#[test]
fn running_out_of_turns_delivers_the_complete_draft_and_names_the_problem() {
    let j = job("out-of-turns", POLICY_BRIEF);
    let long_reply = format!(
        "{EQUITY_REPLY} Several neighbouring cities publish a one page guide with the off-peak hours printed in large type, and drivers report that most passengers learn the rule within a few weeks. A short trial on two routes would show whether the same holds here, and the council could review complaints, boardings and cash handling before it extends the scheme to every route in the network."
    );
    let mut calls = policy_sections();
    calls[2] = write(
        "Equity and Administrative Counterarguments",
        &format!("{EQUITY_CRITICS}\n\n{long_reply}"),
    );
    calls.push(edit("P2", "delete", ""));
    let (text, handoff) = deliver(&j, &Scripted::new(calls), ExecutionMode::Agent, 4);
    for kept in [
        "28%",
        "$60.0 million",
        "preserves peak revenue",
        "regressive burden",
    ] {
        assert!(text.contains(kept), "missing {kept}: {text}");
    }
    assert!(handoff.contains("limit 500"), "{handoff}");
}

const ESSAY_INTRO: &str = "La independencia de Hispanoamérica no fue un evento súbito, sino el resultado de la convergencia entre una crisis externa y tensiones internas acumuladas. La tesis central es que la invasión napoleónica de 1808 actuó como catalizador externo que rompió la legitimidad del rey Fernando VII, permitiendo que las tensiones criollas preexistentes bajo las reformas borbónicas se manifestaran abiertamente. Este ensayo analiza cómo ambos factores interactuaron para desestabilizar el dominio español en América.";
const ESSAY_SOURCES: &str = "El Documento 1, del Cabildo de Buenos Aires (mayo de 1810), refleja la justificación institucional para asumir el poder: \"Ausente el monarca legitimo por la invasion napoleonica en la peninsula, la soberania revierte temporalmente a los pueblos y a sus cabildos locales para resguardar el orden y el comercio\". Esta perspectiva se centra en la vacante de autoridad legítima. Por otro lado, el Documento 2, una carta de un comerciante criollo de Caracas (1811), expone el agravio económico-político: \"Durante decadas, las reformas borbonicas elevaron los impuestos fiscales y reservaron los cargos mas altos a funcionarios peninsulares, excluyendo a los criollos educados del gobierno de su propia tierra\". Mientras el primero aborda la crisis política inmediata, el segundo revela el descontento estructural acumulado.";
const ESSAY_NUANCE: &str = "Es importante reconocer que no todos los sectores apoyaron inicialmente la independencia. Muchos criollos conservadores, así como las élites eclesiásticas y los indígenas, mantuvieron su lealtad a la Corona por temor al caos social, por intereses económicos vinculados al comercio español o por una genuina devoción religiosa al rey. Sin embargo, esta lealtad se erosionó cuando las juntas criollas demostraron capacidad de gobierno. En conclusión, la independencia fue posible porque la crisis externa de 1808 proporcionó la oportunidad política que las tensiones internas bajo las reformas borbónicas habían preparado durante décadas.";

#[test]
fn a_short_draft_made_of_quotations_is_not_called_finished() {
    // Run 1 on example 25: 306 words with title and headings, under 300 without them, and both
    // documents quoted whole. The checks passed, and the only advice was to add [S1] tags.
    let j = job("short-quotes", HISTORY_ESSAY);
    let route = Scripted::new(vec![
        write("Introducción", ESSAY_INTRO),
        write("Análisis de las fuentes primarias", ESSAY_SOURCES),
        write("Matiz y conclusión", ESSAY_NUANCE),
        ("run_checks", Vec::new()),
        finish(),
        finish(),
    ]);
    let (_, handoff) = deliver(&j, &route, ExecutionMode::Agent, 8);
    let seen = route.seen();
    assert!(seen[3].contains("is mostly quotation"), "{}", seen[3]);
    assert!(seen[4].contains("minimum 300: add about"), "{}", seen[4]);
    assert!(!seen[4].contains("TIP: cite"), "{}", seen[4]);
    assert!(seen[5].contains("FINISH BLOCKED"), "{}", seen[5]);
    assert!(handoff.contains("is mostly quotation"), "{handoff}");
    assert!(handoff.contains("minimum 300"), "{handoff}");
}

#[test]
fn a_sound_draft_still_passes() {
    let j = job("sound", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls.push(finish());
    let res = run(&j, &Scripted::new(calls), 6, None);
    assert!(res.checks_passed, "{}", res.summary);
    assert_eq!(res.open_problems, Vec::<String>::new());
    assert_eq!(res.summary, "Done.");
    assert_eq!(res.turns_executed, 4);
}

#[test]
fn student_feedback_can_confirm_a_removal() {
    let j = job("confirm", POLICY_BRIEF);
    run(&j, &Scripted::new(policy_sections()), 3, None);
    let route = Scripted::new(vec![
        edit("P2", "delete", ""),
        edit("P2", "delete", ""),
        finish(),
        finish(),
    ]);
    let res = run(
        &j,
        &route,
        5,
        Some("Remove the paragraph about fare-free transit."),
    );
    assert!(
        route.seen()[1].contains("send the same call again"),
        "{}",
        route.seen()[1]
    );
    let text = draft(&res);
    assert!(!text.contains("eliminates this revenue stream"), "{text}");
    assert!(text.contains("preserves peak revenue"), "{text}");
}

#[test]
fn a_bare_source_name_stays_as_the_writer_wrote_it() {
    // "(S1)" is also a heart sound and a spin state, so it is never turned into a citation.
    let j = job("bare-source", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls[1] = write(
        "Fiscal and Capacity Trade-offs",
        &format!(
            "{} (S1).\n\n{FISCAL_TARGETED}",
            FISCAL_FREE.trim_end_matches('.')
        ),
    );
    calls.push(finish());
    let (text, _) = deliver(&j, &Scripted::new(calls), ExecutionMode::Agent, 6);
    assert!(text.contains("promised (S1)."), "{text}");
}

#[test]
fn unverified_citation_markers_move_to_the_handoff() {
    // Fast path runs on examples 14 and 25 delivered "[citation-unverified]".
    let j = job(
        "unverified",
        "Explain in 40 to 120 words why rail expansion is expensive.",
    );
    let route = Scripted::new(Vec::new());
    *route.texts.lock().unwrap() = vec![
        "Rail lines need land, tunnels and stations. Construction can exceed $110 million per kilometer, which is a barrier for small cities [citation-unverified]. A bus corridor costs less because it reuses streets, so a city can open it sooner and spend the difference on frequent service for outer neighborhoods.".into(),
        "Looks complete.".into(),
    ];
    let (text, handoff) = deliver(&j, &route, ExecutionMode::Auto, 4);
    assert!(!text.contains("citation-unverified"), "{text}");
    assert!(text.contains("for small cities. A bus"), "{text}");
    assert!(
        handoff.contains("No source could be matched to this claim"),
        "{handoff}"
    );
    assert!(handoff.contains("$110 million per kilometer"), "{handoff}");
}

#[test]
fn a_draft_sent_as_plain_text_is_guarded_too() {
    // A live run answered with the whole draft as text and never called write_section.
    let j = job("plain-text", POLICY_BRIEF);
    let whole = format!(
        "## Executive Recommendation\n\n{EXEC}\n\n## Trade-offs\n\n{FISCAL_FREE}\n\n{FISCAL_TARGETED} {}\n\n## Counterarguments\n\n{EQUITY_CRITICS}\n\n{EQUITY_REPLY}",
        "A trial on two routes, with a printed guide and a phone line for questions, would show within one season whether drivers, riders and the finance office can all live with the change, and it would cost the city very little to stop if the answer turned out to be no at the end of it."
    );
    let route = Scripted::new(vec![
        ("text", vec![("content", whole)]),
        edit("P2", "delete", ""),
    ]);
    let res = run(&j, &route, 3, None);
    assert!(route.seen()[1].contains("limit 500"), "{}", route.seen()[1]);
    assert!(draft(&res).contains("$60.0 million"));
    assert!(!res.checks_passed);
}

#[test]
fn an_invented_source_keeps_the_checks_open() {
    let j = job("invented-source", POLICY_BRIEF);
    let mut calls = policy_sections();
    calls[1] = write(
        "Fiscal and Capacity Trade-offs",
        &format!("{FISCAL_FREE} [S9]\n\n{FISCAL_TARGETED}"),
    );
    calls.push(finish());
    calls.push(finish());
    let (text, handoff) = deliver(&j, &Scripted::new(calls), ExecutionMode::Agent, 7);
    assert!(
        !text.contains("S9") && !text.contains("unverified"),
        "{text}"
    );
    assert!(
        handoff.contains("cite a source that does not exist"),
        "{handoff}"
    );
}

/// A section whose reply stopped at the output limit.
fn write_cut(heading: &str, body: &str) -> Call {
    let (name, mut args) = write(heading, body);
    args.push(("cut", String::new()));
    (name, args)
}

#[test]
fn a_rewrite_that_was_cut_off_does_not_replace_the_complete_section() {
    let j = job("cut-rewrite", POLICY_BRIEF);
    let whole = format!("{EQUITY_CRITICS}\n\n{EQUITY_REPLY}");
    let mut calls = policy_sections();
    calls.push(write_cut(
        "Equity and Administrative Counterarguments",
        whole
            .strip_suffix("encourages efficient use of public resources.")
            .unwrap(),
    ));
    calls.extend([finish(), finish()]);
    let res = run(&j, &Scripted::new(calls), 7, None);
    let text = draft(&res);
    assert!(text.contains("efficient use of public resources"), "{text}");
    assert!(
        !res.open_problems.iter().any(|p| p.contains("cut short")),
        "{:?}",
        res.open_problems
    );
}

#[test]
fn a_section_that_was_cut_off_can_be_completed_and_is_reported_until_then() {
    let whole = format!(
        "{EQUITY_CRITICS}\n\n{EQUITY_REPLY}\n\n{}",
        "The council should publish the boardings for each quarter, so that residents can see whether the discount works and whether the riders who need it most are the ones who use it. If boardings at midday do not rise within a year, the discount should end and the money should go to more frequent service on the busiest routes, where crowding already turns riders away every morning. Either way the decision then rests on evidence from this city and not on pilots run elsewhere."
    );
    for completed in [true, false] {
        let j = job(
            if completed { "cut-done" } else { "cut-left" },
            POLICY_BRIEF,
        );
        let heading = "Equity and Administrative Counterarguments";
        let mut calls = policy_sections();
        calls[2] = write_cut(heading, EQUITY_CRITICS);
        if completed {
            calls.push(write(heading, &whole));
        }
        calls.extend([finish(), finish()]);
        let route = Scripted::new(calls);
        let res = run(&j, &route, 7, None);
        assert_eq!(draft(&res).contains("can be mitigated"), completed);
        let reported = res.open_problems.iter().any(|p| p.contains("cut short"));
        assert_eq!(reported, !completed, "{:?}", res.open_problems);
        // The complete version is over the limit, which is a problem of its own.
        assert!(!res.checks_passed);
        assert!(!route.seen().iter().any(|s| s.contains("NOT APPLIED")));
    }
}

#[test]
fn ids_with_brackets_work_and_an_unchanged_rewrite_gets_a_sentence_to_drop() {
    // A live run on example 18 stayed at 516 of 500 words for eight turns: it copied `[P2]` from
    // the reply, which was unknown, and sent the same text again, which was "saved".
    let j = job("bracketed-id", POLICY_BRIEF);
    let heading = "Equity and Administrative Counterarguments";
    let equity = format!(
        "{EQUITY_CRITICS}\n\n{EQUITY_REPLY} A pass of this kind already exists in many cities, and staff can check eligibility once a year. The same office can answer questions about the new price, so riders need only one place to go. Notices at stops and on vehicles should explain the hours in plain language and in the languages that riders speak at home."
    );
    let mut calls = policy_sections();
    calls[2] = write(heading, &equity);
    // Not byte for byte the same call, which the loop detector stops earlier.
    calls.push(write(heading, &format!("## {heading}\n\n{equity}")));
    calls.push(edit("[P3]", "replace", FISCAL_TARGETED));
    calls.push(edit(
        "[p2]",
        "replace",
        &FISCAL_FREE.replace("Currently, farebox", "Farebox"),
    ));
    let route = Scripted::new(calls);
    let res = run(&j, &route, 7, None);
    let seen = route.seen();
    for reply in [&seen[4], &seen[5]] {
        assert!(reply.contains("same as the text already there"), "{reply}");
        assert_eq!(reply.matches("Paragraph IDs").count(), 1, "{reply}");
        let dropped = reply.split('"').nth(1).unwrap_or_default();
        assert!(
            draft(&res).contains(dropped) && dropped.len() > 30,
            "{reply}"
        );
        // Never a sentence with a figure from the assignment.
        assert!(!dropped.contains("14.4"), "{reply}");
    }
    assert!(seen[6].contains("Applied replace"), "{}", seen[6]);
    assert!(!draft(&res).contains("Currently, farebox"));
}

#[test]
fn cutting_quotations_short_must_leave_one_from_each_document() {
    // A live run on example 25: told that a section was mostly quotation, the model removed every
    // quotation, although the assignment asks for short ones.
    let j = job("quotes-gone", HISTORY_ESSAY);
    let heading = "Análisis de las fuentes primarias";
    let paraphrase = "El Documento 1, del Cabildo de Buenos Aires (mayo de 1810), ilustra la justificación institucional de la crisis dinástica: si falta el monarca, los pueblos y los cabildos deciden. En contraste, el Documento 2, de un comerciante criollo de Caracas (1811), muestra el agravio económico y político que dejaron las reformas borbónicas, porque los impuestos subieron y los criollos quedaron fuera del gobierno.";
    let short = format!(
        "{paraphrase} El Cabildo sostiene que \u{ab}la soberanía revierte temporalmente a los pueblos\u{bb}, y el comerciante protesta porque los peninsulares ocupan \"los cargos mas altos\"."
    );
    let route = Scripted::new(vec![
        write("Introducción", ESSAY_INTRO),
        write(heading, ESSAY_SOURCES),
        write(heading, paraphrase),
        write(heading, &short),
    ]);
    let res = run(&j, &route, 5, None);
    let seen = route.seen();
    assert!(seen[3].contains("NOT APPLIED"), "{}", seen[3]);
    assert!(
        seen[3].contains("quotation from documento 1; the only quotation from documento 2"),
        "{}",
        seen[3]
    );
    assert!(seen[4].contains("Saved section"), "{}", seen[4]);
    assert!(draft(&res).contains("los cargos mas altos"));
}
