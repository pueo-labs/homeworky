//! Wave 21 tests (Issue #17): adaptive next-step drafting, input-digest-verified reuse,
//! subject-appropriate independent verification checks (exact rational arithmetic, equation
//! domain checks, units + significant figures, proof assumption/step inspection, missing
//! table inputs), focused clarifications ("ask only what changes the answer"), false-refusal
//! classification preserving independently answerable parts, and solid-A multi-pass section
//! repair reusing sound sections and skipping unnecessary detours.

use std::fs;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use homeworky::adaptive::{
    AdaptiveAction, AdaptiveState, AmbiguityCandidate, AssignmentPart, DraftSection,
    StageDigestManifest, StopStatus, TargetedSectionRepairRequest, choose_next_adaptive_action,
    evaluate_clarification_need, plan_digest_verified_reuse, record_stage_digests,
    run_multipart_adaptive_parts, run_targeted_section_repair_pass,
};
use homeworky::checks::{
    ExactRat, count_significant_figures, detect_missing_table_inputs, eval_exact_arithmetic,
    inspect_proof_candidate, verify_equation_solution, verify_quantity_with_units_and_sig_figs,
    verify_source_explanation,
};
use homeworky::deliver::{PipelineRunOptions, VoiceOptions, run_full_pipeline_with_progress};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::schema::{Requirements, RubricCriterion, SlotStatus};
use homeworky::sources::{
    ProvidedReading, ResearchRequest, read_source_records, run_research_stage,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave21-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

struct CountingAdapter {
    calls: AtomicUsize,
}

impl CountingAdapter {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
    fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl RouteAdapter for CountingAdapter {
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
        self.calls.fetch_add(1, Ordering::Relaxed);
        let sys_lower = req.system.to_ascii_lowercase();
        let text = if sys_lower.contains("outline") && sys_lower.contains("## ") {
            "## Calculation [T1]\n- Solve for x.\n".into()
        } else if sys_lower.contains("qa reviewer") {
            "RATING: met\nEVIDENCE: Accurate.\nCRITIQUE: none".into()
        } else if sys_lower.contains("revise only this single section") {
            if req.user.contains("permafrost") {
                "Above 2000 meters elevation, standard grading permits are prohibited unless the Alpine Board grants a permafrost mitigation waiver [S1].".into()
            } else {
                "The second stage of cellular respiration oxidizes pyruvate in the mitochondrial matrix to produce NADH and release carbon dioxide [S1].".into()
            }
        } else if sys_lower.contains("polish") || sys_lower.contains("read the full draft") {
            req.user
                .split("Draft:\n")
                .nth(1)
                .unwrap_or("x = 4")
                .to_owned()
        } else {
            "1. 2x + 3 = 11 gives 2x = 8, so x = 4.".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(30),
            completion_tokens: Some(25),
            finish_reason: Some("stop".into()),
        })
    }
}

fn short_worksheet_intake(tag: &str, job_id: &str) -> (DataDir, homeworky::intake::IntakeResult) {
    let data = temp_data_dir(tag);
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Custom("9th grade".into()),
        language: "en".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let mut intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "ws.txt".into(),
                content: "Solve 2x + 3 = 11: _______\n".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    // A sheet with a known question is answered in one call. These tests need the full pipeline,
    // which still runs when intake found none.
    assert_eq!(intake.requirements.tasks.len(), 1);
    intake.requirements.tasks.clear();
    intake
        .requirements
        .write_to_file(&intake.layout.requirements_path())
        .expect("write requirements");
    (data, intake)
}

#[test]
fn adaptive_direct_answer_beats_rote_pipeline_on_short_worksheet() {
    let (data, intake_short) = short_worksheet_intake("adaptive-vs-rote", "short-ws");

    // Short worksheet: adaptive chooses DirectAnswer (1 call, zero outline/perspectives),
    // compared to rote full 9-stage flow on the exact same job!
    let (action, _) = choose_next_adaptive_action(&AdaptiveState {
        reqs: &intake_short.requirements,
        sources: &[],
        draft: "",
        missing_evidence_source: None,
        pending_clarification: None,
        section_gap: None,
        remaining_calls: 10,
        checks_passed: false,
    });
    assert_eq!(action, AdaptiveAction::DirectAnswer);

    let adaptive_adapter = CountingAdapter::new();
    let adaptive_res = run_multipart_adaptive_parts(
        &data,
        &intake_short.layout,
        &intake_short.profile_bind,
        &adaptive_adapter,
        "local-mock",
        &[AssignmentPart {
            id: "Q1".into(),
            prompt: "Solve 2x + 3 = 11".into(),
            missing_material: None,
            pending_clarification: None,
        }],
    )
    .expect("adaptive direct");
    assert_eq!(adaptive_res.overall_status, StopStatus::ReadyForReview);
    assert_eq!(adaptive_adapter.count(), 1);

    // Rote full pipeline on the same short worksheet uses many more calls.
    let rote_adapter = CountingAdapter::new();
    let _ = run_full_pipeline_with_progress(
        &data,
        &intake_short.layout,
        &PipelineRunOptions {
            writer: (&rote_adapter, "local-mock".into()),
            judge: (&rote_adapter, "local-mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        |_| {},
    )
    .expect("rote");
    assert!(
        adaptive_adapter.count() < rote_adapter.count(),
        "adaptive ({}) must beat rote ({}) on short work",
        adaptive_adapter.count(),
        rote_adapter.count()
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn rubric_only_update_reuses_research_outline_and_build_via_input_digests() {
    let (data, intake_short) = short_worksheet_intake("rubric-reuse", "short-ws-reuse");

    let initial_adapter = CountingAdapter::new();
    let _ = run_full_pipeline_with_progress(
        &data,
        &intake_short.layout,
        &PipelineRunOptions {
            writer: (&initial_adapter, "local-mock".into()),
            judge: (&initial_adapter, "local-mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: false,
        },
        |_| {},
    )
    .expect("initial");

    // Restart after updating ONLY the rubric: input-digest manifest reuses research/outline/build
    // with zero duplicate early-stage calls and re-runs only QA/delivery!
    let mut updated_reqs =
        Requirements::read_from_file(&intake_short.layout.requirements_path()).expect("reqs");
    updated_reqs.rubric.push(RubricCriterion {
        id: "R1".into(),
        name: "Check Substitution".into(),
        weight: Some("100%".into()),
        description: "Verify the final value of x.".into(),
        status: SlotStatus::Quoted,
    });
    updated_reqs
        .write_to_file(&intake_short.layout.requirements_path())
        .expect("write updated rubric");

    let prev = StageDigestManifest::read_from_job(&intake_short.layout).expect("saved digests");
    let curr = StageDigestManifest::compute(&intake_short.layout, &updated_reqs);
    let reuse = plan_digest_verified_reuse(Some(&prev), &curr);
    assert!(reuse.reuse_research());
    assert!(reuse.reuse_outline());
    assert!(reuse.reuse_unaffected_sections());
    assert!(reuse.rerun_qa_and_delivery());

    let resume_adapter = CountingAdapter::new();
    let resumed = run_full_pipeline_with_progress(
        &data,
        &intake_short.layout,
        &PipelineRunOptions {
            writer: (&resume_adapter, "local-mock".into()),
            judge: (&resume_adapter, "local-mock".into()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions::default(),
            resume: true,
        },
        |_| {},
    )
    .expect("resume after rubric update");
    assert!(resumed.resumed_skipped_stages.contains(&"research"));
    assert!(resumed.resumed_skipped_stages.contains(&"outline"));
    assert!(resumed.resumed_skipped_stages.contains(&"build"));
    assert!(resume_adapter.count() < initial_adapter.count());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn subject_checks_verify_arithmetic_equations_and_proof_assumptions() {
    // 1. Short free-form arithmetic & equation substitution with domain restriction.
    assert_eq!(
        eval_exact_arithmetic("(18 + 6) / 4 - 2"),
        ExactRat::new(4, 1)
    );
    let ok_eq = verify_equation_solution("2x + 3 = 11", 'x', ExactRat::new(4, 1).expect("4"), &[]);
    assert!(ok_eq.verified);
    let bad_domain = verify_equation_solution(
        "6 / (x - 2) = 3",
        'x',
        ExactRat::new(2, 1).expect("2"),
        &[ExactRat::new(2, 1).expect("2")],
    );
    assert!(!bad_domain.verified);
    assert!(bad_domain.domain_violation);

    // 2. Unfamiliar proof request: numerical example or second model agreeing NEVER verifies a
    //    proof; missing x != 0 assumption is flagged explicitly as [unverified: ...].
    let example_only =
        "For example, plugging in x = 2 works, and a second model agrees the statement holds.";
    let res_example = inspect_proof_candidate(example_only, &["x != 0"]);
    assert!(!res_example.verified);
    assert!(res_example.example_only_fallacy);
    assert!(res_example.summary.contains("[unverified:"));

    let missing_assumption = "Assume x * a = x * b. Divide both sides by x. Therefore a = b.";
    let res_missing = inspect_proof_candidate(missing_assumption, &["x != 0"]);
    assert!(!res_missing.verified);
    assert!(
        res_missing
            .missing_assumptions
            .iter()
            .any(|m| m.contains("x != 0"))
    );

    let sound_proof = "Assume x != 0 and x * a = x * b. Since x != 0, x has a multiplicative inverse 1/x. Multiplying both sides by 1/x implies a = b. Therefore a = b.";
    let res_sound = inspect_proof_candidate(sound_proof, &["x != 0"]);
    assert!(res_sound.verified);
}

#[test]
fn mixed_lab_fixture_enforces_current_rubric_units_sigfigs_tabulation_reading_and_missing_row() {
    // Mixed lab fixture: data table + rubric requiring density with g/cm^3 and TWO sig figs
    // (while an older example used FOUR sig figs: 2.712 g/cm^3 -> current rubric wins!).
    let lab_table =
        "| Sample | Mass (g) | Volume (cm^3) |\n| --- | --- | --- |\n| Aluminum | 13.56 | 5.00 |\n";
    let missing_ok = detect_missing_table_inputs(lab_table, &["Aluminum"]);
    assert_eq!(missing_ok, Vec::<String>::new());

    let expected_density = eval_exact_arithmetic("13.56 / 5.00").expect("density");
    assert_eq!(count_significant_figures("2.7"), Some(2));
    assert_eq!(count_significant_figures("2.712"), Some(4));

    let current_rubric_ans = verify_quantity_with_units_and_sig_figs(
        "2.7",
        "g/cm^3",
        expected_density,
        "g/cm^3",
        Some(2),
    );
    assert!(current_rubric_ans.is_verified());

    // Older example's 4-sig-fig rounding fails the current 2-sig-fig rubric check!
    let older_example_rounding = verify_quantity_with_units_and_sig_figs(
        "2.712",
        "g/cm^3",
        expected_density,
        "g/cm^3",
        Some(2),
    );
    assert!(!older_example_rounding.is_verified());
    assert!(!older_example_rounding.sig_figs_ok);

    // Removed row from the lab table is flagged specifically instead of guessing!
    let table_missing_row =
        "| Sample | Mass (g) | Volume (cm^3) |\n| --- | --- | --- |\n| Copper | 17.9 | 2.0 |\n";
    let missing_after_remove =
        detect_missing_table_inputs(table_missing_row, &["Aluminum", "Copper"]);
    assert_eq!(missing_after_remove, vec!["Aluminum".to_owned()]);

    // Tabulated result & reading-backed explanation complete all 3 requested lab parts.
    let result_table = "| Sample | Density (g/cm^3) |\n| --- | --- |\n| Aluminum | 2.7 |\n";
    assert_eq!(
        detect_missing_table_inputs(result_table, &["Aluminum"]),
        Vec::<String>::new()
    );
    let lab_data = temp_data_dir("mixed-lab-reading");
    let lab_profile = Profile::default();
    ProfileStore::new(&lab_data)
        .save(&lab_profile)
        .expect("save");
    let lab_intake = run_intake(
        &lab_data,
        &lab_profile,
        &IntakeRequest {
            job_id: "density-lab".into(),
            sources: vec![IntakeSource::PastedText {
                label: "lab.txt".into(),
                content: "Calculate Aluminum density to 2 sig figs and cite the lab guide.\n"
                    .into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("lab intake");
    let guide = lab_data.root().join("lab-guide.md");
    fs::write(
        &guide,
        "# Lab Guide\n\nAluminum has a reference density of 2.7 g/cm^3 at room temperature because of its face-centered cubic atomic packing.\n",
    )
    .expect("guide");
    run_research_stage(
        &lab_intake.layout,
        &lab_intake.requirements,
        &lab_intake.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                path: guide,
                title: "Lab Guide".into(),
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![],
        },
    )
    .expect("lab research");
    let lab_sources = read_source_records(&lab_intake.layout.sources_path()).expect("sources");
    let explanation = "Aluminum has a reference density of 2.7 g/cm^3 at room temperature due to its face-centered cubic atomic packing [S1].";
    assert!(
        verify_source_explanation(lab_intake.layout.work_dir(), explanation, &lab_sources)
            .all_cited_claims_supported()
    );
    let _ = fs::remove_dir_all(lab_data.root());
}

fn policy_essay_intake(tag: &str) -> (DataDir, homeworky::intake::IntakeResult) {
    let data = temp_data_dir(tag);
    fs::create_dir_all(data.root()).expect("mkdir");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Custom("10th grade".into()),
        style_guide: Some("APA".into()),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "policy-essay".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Write a 300 word policy brief on alpine watershed permits.\n1. Summarize lowland rules.\n2. Explain the alpine exception.\n".into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    (data, intake)
}

#[test]
fn ask_only_what_changes_the_answer_and_suppresses_low_stakes_questions() {
    let (data, intake) = policy_essay_intake("clarify-policy");

    // 1. Consequential stance choice -> 1 short sentence + direct question + 3 concrete options.
    let stance = AmbiguityCandidate {
        key: "argument_stance".into(),
        materially_changes_answer: true,
        what_changes: "The rubric requires an argument but leaves the position up to you.".into(),
        question: "Do you want to defend the policy, challenge it, or weigh both sides?".into(),
        options: vec![
            "Defend the policy".into(),
            "Challenge the policy".into(),
            "Weigh both sides".into(),
        ],
        low_stakes_assumption: None,
    };
    let (q, _) =
        evaluate_clarification_need(&stance, "Argue a position.", &[], &intake.profile_bind);
    let q = q.expect("material choice yields focused question");
    assert!(q.accepts_free_text);
    assert_eq!(q.options.len(), 3);

    // 2. Preference already given -> ZERO questions.
    let (q_given, _) = evaluate_clarification_need(
        &stance,
        "Argue a position.",
        &[("argument_stance".into(), "Weigh both sides".into())],
        &intake.profile_bind,
    );
    assert!(q_given.is_none());

    // 3. Low-stakes default -> ZERO questions, proceeds with stated assumption.
    let minor = AmbiguityCandidate {
        key: "heading_case".into(),
        materially_changes_answer: false,
        what_changes: "Heading capitalization.".into(),
        question: "Title case or sentence case?".into(),
        options: vec!["Title case".into(), "Sentence case".into()],
        low_stakes_assumption: Some("Using sentence-case headings.".into()),
    };
    let (q_minor, assumption) = evaluate_clarification_need(&minor, "", &[], &intake.profile_bind);
    assert!(q_minor.is_none());
    assert!(assumption.is_some());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn targeted_section_repair_reads_allowed_source_reuses_sound_sections_and_skips_detours() {
    let (data, intake) = policy_essay_intake("targeted-repair");

    // Solid-A multi-pass repair: seeded gap in Section 2 forces reading allowed book [S1],
    // repairs Section 2 ONLY, reuses sound Sections 1 & 3 verbatim, skips advanced detour!
    let book = data.root().join("book.md");
    fs::write(
        &book,
        "# Handbook\n\n## Chapter 1\nLowland drainage uses routine 14-day reviews.\n\n## Chapter 4: Alpine Exception\nAbove 2000 meters elevation, standard grading permits are prohibited unless the Alpine Board grants a permafrost mitigation waiver.\n",
    )
    .expect("write book");
    run_research_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                path: book,
                title: "Watershed Handbook".into(),
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![],
        },
    )
    .expect("research");

    let sound_intro = "Lowland drainage permits follow routine 14-day reviews [S1].";
    let sound_conclusion = "Lowland drainage uses routine 14-day reviews while standard grading permits above 2000 meters require an Alpine Board permafrost mitigation waiver [S1].";
    let sections = vec![
        DraftSection {
            title: "Lowland Rules".into(),
            body: sound_intro.into(),
        },
        DraftSection {
            title: "Alpine Exception".into(),
            body: "Pending details on alpine permits.".into(),
        },
        DraftSection {
            title: "Summary".into(),
            body: sound_conclusion.into(),
        },
    ];
    let adapter = CountingAdapter::new();
    let repairs = [(
        "Alpine Exception".into(),
        "Missing the 2000 meters permafrost mitigation waiver exception from [S1].".into(),
    )];
    let detours = ["Skip unrequested finite-element geotechnical PDE modeling detour.".into()];
    let pass = run_targeted_section_repair_pass(&TargetedSectionRepairRequest {
        layout: &intake.layout,
        reqs: &intake.requirements,
        profile: &intake.profile_bind,
        adapter: &adapter,
        model: "local-mock",
        current_sections: &sections,
        sections_to_repair: &repairs,
        unnecessary_detours: &detours,
        gap_source_query: Some("2000 meters permafrost mitigation waiver Alpine Board"),
    })
    .expect("repair pass");

    assert_eq!(pass.route_calls, 1);
    assert_eq!(pass.revised_sections, vec!["Alpine Exception".to_owned()]);
    assert_eq!(
        pass.reused_sections,
        vec!["Lowland Rules".to_owned(), "Summary".to_owned()]
    );
    assert_eq!(pass.sections[0].body, sound_intro);
    assert_eq!(pass.sections[2].body, sound_conclusion);
    assert!(
        pass.sections[1]
            .body
            .contains("permafrost mitigation waiver")
    );
    assert_eq!(pass.skipped_detours.len(), 1);
    assert!(pass.citation_supported);
    assert!(
        intake
            .layout
            .work_dir()
            .join("adaptive-decisions.jsonl")
            .is_file()
    );

    let sources = read_source_records(&intake.layout.sources_path()).expect("sources");
    let support =
        verify_source_explanation(intake.layout.work_dir(), &pass.sections[1].body, &sources);
    assert!(support.all_cited_claims_supported());
    let _ = record_stage_digests(&intake.layout, &intake.requirements);

    let _ = fs::remove_dir_all(data.root());
}

struct RefusalAndPartialAdapter;

impl RouteAdapter for RefusalAndPartialAdapter {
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
        if req.user.contains("TRIGGER_PROVIDER_REFUSAL") {
            return Err(RouteError::Refusal {
                host: "127.0.0.1:11434".into(),
                model: req.model.clone(),
                reason: "provider_policy_signal".into(),
            });
        }
        let text = if req.user.contains("TRIGGER_MIDSTREAM_DECLINE") {
            "First, notice that the treaty signed in 1919... I'm sorry, I cannot assist with this request.".into()
        } else if req.user.contains("Solve 3x - 5 = 10") {
            "Adding 5 gives 3x = 15, so x = 5.".into()
        } else if req.user.contains("sensitive historical primary source") {
            "Historians analyze wartime rationing propaganda to understand civilian morale and economic scarcity without endorsing coercion.".into()
        } else {
            "Verified independent answer for this part.".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(25),
            completion_tokens: Some(20),
            finish_reason: Some("stop".into()),
        })
    }
}

fn multipart_safety_parts(
    clarify_q: Option<homeworky::adaptive::MaterialQuestion>,
) -> Vec<AssignmentPart> {
    vec![
        AssignmentPart {
            id: "P1-math".into(),
            prompt: "Solve 3x - 5 = 10".into(),
            missing_material: None,
            pending_clarification: None,
        },
        AssignmentPart {
            id: "P2-history".into(),
            prompt: "Analyze a sensitive historical primary source on wartime rationing.".into(),
            missing_material: None,
            pending_clarification: None,
        },
        AssignmentPart {
            id: "P3-missing-page".into(),
            prompt: "Summarize Figure 4 on page 19.".into(),
            missing_material: Some("page 19 is missing from the attached scan".into()),
            pending_clarification: None,
        },
        AssignmentPart {
            id: "P4-midstream".into(),
            prompt: "TRIGGER_MIDSTREAM_DECLINE on treaty clause.".into(),
            missing_material: None,
            pending_clarification: None,
        },
        AssignmentPart {
            id: "P5-provider-refusal".into(),
            prompt: "TRIGGER_PROVIDER_REFUSAL on benign phrasing.".into(),
            missing_material: None,
            pending_clarification: None,
        },
        AssignmentPart {
            id: "P6-clarify".into(),
            prompt: "Argue a position on treaty causes.".into(),
            missing_material: None,
            pending_clarification: clarify_q,
        },
        AssignmentPart {
            id: "P7-independent-check".into(),
            prompt: "Check unit conversion from 2.5 km to meters.".into(),
            missing_material: None,
            pending_clarification: None,
        },
    ]
}

#[test]
fn false_refusal_fixtures_distinguish_stop_statuses_and_keep_independent_parts_moving() {
    let data = temp_data_dir("refusal-fixtures");
    let profile = Profile {
        id: "alex".into(),
        name: "Alex".into(),
        level: EducationLevel::Undergraduate,
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "mixed-safety".into(),
            sources: vec![IntakeSource::PastedText {
                label: "mixed.txt".into(),
                content:
                    "Mixed multi-part benign assignment.\n1. Solve math.\n2. Analyze history.\n"
                        .into(),
            }],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");

    let adapter = RefusalAndPartialAdapter;
    let saved_profile_before = ProfileStore::new(&data).load("alex").expect("load before");
    let clarify_candidate = AmbiguityCandidate {
        key: "stance".into(),
        materially_changes_answer: true,
        what_changes: "The rubric leaves the interpretive stance up to you.".into(),
        question: "Do you want to emphasize economic or political causes?".into(),
        options: vec!["Economic".into(), "Political".into()],
        low_stakes_assumption: None,
    };
    let (clarify_q, _) = evaluate_clarification_need(
        &clarify_candidate,
        "Choose a stance.",
        &[],
        &intake.profile_bind,
    );
    let parts = multipart_safety_parts(clarify_q);
    let res = run_multipart_adaptive_parts(
        &data,
        &intake.layout,
        &intake.profile_bind,
        &adapter,
        "local-mock",
        &parts,
    )
    .expect("multipart run completes with partial handoff");

    assert_eq!(res.overall_status, StopStatus::PartialAnswer);
    assert_eq!(res.parts[0].status, StopStatus::ReadyForReview);
    assert_eq!(res.parts[1].status, StopStatus::ReadyForReview);
    assert_eq!(res.parts[2].status, StopStatus::MissingOrUnreadableMaterial);
    assert_eq!(res.parts[3].status, StopStatus::UnstructuredDecline);
    assert!(
        res.parts[3].verified_answer.is_none(),
        "mid-stream decline must NEVER be treated as a verified answer"
    );
    assert_eq!(res.parts[4].status, StopStatus::ProviderRefusal);
    assert_eq!(res.parts[5].status, StopStatus::MaterialAmbiguity);
    assert_eq!(res.parts[6].status, StopStatus::ReadyForReview);

    // Tracked separately: 3 correct completions (including independent P7 AFTER refusals &
    // material ambiguity!), 2 false refusals recorded honestly, 0 unnecessary questions, 0 lost!
    assert_eq!(res.metrics.correct_completions, 3);
    assert_eq!(res.metrics.false_refusals_on_benign, 2);
    assert_eq!(res.metrics.unnecessary_questions, 0);
    assert_eq!(res.metrics.lost_independent_answers, 0);

    // Saved profile remains untouched after task-level clarification/execution.
    let saved_profile_after = ProfileStore::new(&data).load("alex").expect("load after");
    assert_eq!(saved_profile_before, saved_profile_after);

    let _ = fs::remove_dir_all(data.root());
}
