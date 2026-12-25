//! Agentic "A+ Student" workflow orchestration (zero external dependencies).
//!
//! Models how a strong student approaches real coursework across every level from
//! Kindergarten through `PhD` without forcing a single essay template onto worksheets,
//! math problem sets, multiple-choice packets, lab reports, proofs, or code:
//! 1. **`DecodeTask` ("Read the prompt twice")**: classify the assignment archetype,
//!    list every requested part, units/sig-figs/method rules, and material gaps.
//! 2. **`StudyAndDigest` ("Learn from the book/notes first")**: retrieve relevant passages
//!    from allowed readings and distill `research/concept-notes.md` (definitions,
//!    formulas, rules, and exceptions) before attempting any answer.
//! 3. **`ScratchpadOrPlan` ("Match planning to task scale")**: direct scratchpad and
//!    distractor elimination for short worksheets/MCQs/math; rubric-mapped section
//!    plan for multi-part labs, essays, and graduate literature reviews.
//! 4. **`DraftInRegister`**: pitch methods, vocabulary, and language to the bound profile
//!    with `[S<n>]` citations and explicit units/steps.
//! 5. **`IndependentSelfCheck` ("Check your work like a tough grader")**: run task-fit
//!    deterministic checks (exact rational arithmetic, equation domain substitution,
//!    units and sig figs, missing table rows, proof hypothesis/step inspection, MCQ
//!    option/justification checks, and ALCE passage-level citation support).
//! 6. **`TargetedRepair`**: fix only failing items or sections while keeping sound work
//!    verbatim and skipping unrequested tangents.
//! 7. **`FinalPolishAndDeliver`**: proofread formatting/headers/stock phrasing under the
//!    diff guard, deliver the draft first, and reuse `concept-notes.md` for optional
//!    Study Guide / Quick lessons.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io;

use crate::json::JsonValue;
use crate::passages::{retrieve_relevant_passages, sha256_hex};
use crate::paths::{JobLayout, write_atomic};
use crate::profile::ProfileBind;
use crate::schema::{OutputMode, Requirements};
use crate::sources::SourceRecord;

/// Assignment shape inferred directly from the prompt and requirements (no subject picker needed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignmentArchetype {
    /// Early-grade or fill-in-the-blank worksheet (counting, phonics, sorting, labeling).
    WorksheetFill,
    /// Multiple-choice packet (QCM, opcion multiple, reading comprehension, informatics MCQs).
    MultipleChoice,
    /// Math or STEM calculation / multi-step word problem / ODE problem set.
    MathOrStemProblemSet,
    /// Science lab report combining a data table, units/sig figs, and reading explanation.
    ScienceLabReport,
    /// Formal mathematical proof (induction, contradiction, IVT/Bolzano, algebraic deduction).
    ProofOrFormalReasoning,
    /// Programming or algorithm task (code implementation, recursion, Big-O complexity).
    CodingOrAlgorithm,
    /// Source-based essay, DBQ, comparative analysis, or policy brief.
    SourceBasedEssayOrDbq,
    /// Graduate or `PhD` literature review and methodological critique.
    LiteratureReviewOrCritique,
}

impl AssignmentArchetype {
    /// Canonical lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorksheetFill => "worksheet_fill",
            Self::MultipleChoice => "multiple_choice",
            Self::MathOrStemProblemSet => "math_or_stem_problem_set",
            Self::ScienceLabReport => "science_lab_report",
            Self::ProofOrFormalReasoning => "proof_or_formal_reasoning",
            Self::CodingOrAlgorithm => "coding_or_algorithm",
            Self::SourceBasedEssayOrDbq => "source_based_essay_or_dbq",
            Self::LiteratureReviewOrCritique => "literature_review_or_critique",
        }
    }

    /// Plain-English label shown in workflow plans and CLI summaries.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WorksheetFill => "Worksheet / Fill-in",
            Self::MultipleChoice => "Multiple Choice",
            Self::MathOrStemProblemSet => "Math / STEM Problem Set",
            Self::ScienceLabReport => "Science Lab Report",
            Self::ProofOrFormalReasoning => "Formal Proof / Deduction",
            Self::CodingOrAlgorithm => "Coding / Algorithm Analysis",
            Self::SourceBasedEssayOrDbq => "Source-Based Essay / Brief",
            Self::LiteratureReviewOrCritique => "Literature Review / Critique",
        }
    }

    /// Returns `true` when a compact scratchpad beats a multi-stage essay outline.
    #[must_use]
    pub const fn prefers_fast_path(self) -> bool {
        matches!(
            self,
            Self::WorksheetFill | Self::MultipleChoice | Self::MathOrStemProblemSet
        )
    }

    /// Primary deterministic self-checks suited to this archetype.
    #[must_use]
    pub const fn recommended_checks(self) -> &'static [&'static str] {
        match self {
            Self::WorksheetFill => &["required_fields", "exact_arithmetic"],
            Self::MultipleChoice => &["mcq_option_and_justification", "citation_support"],
            Self::MathOrStemProblemSet => {
                &["exact_arithmetic", "equation_domain", "units_and_sig_figs"]
            }
            Self::ScienceLabReport => &[
                "missing_table_inputs",
                "units_and_sig_figs",
                "citation_support",
            ],
            Self::ProofOrFormalReasoning => &["proof_assumptions_and_steps", "domain_restrictions"],
            Self::CodingOrAlgorithm => &["edge_cases", "complexity_and_trace"],
            Self::SourceBasedEssayOrDbq => {
                &["citation_support", "rubric_coverage", "length_bounds"]
            }
            Self::LiteratureReviewOrCritique => &[
                "citation_support",
                "conflicting_evidence_synthesis",
                "methodological_critique",
            ],
        }
    }
}

fn is_science_lab_prompt(folded: &str) -> bool {
    const LAB_CUES: &[&str] = &[
        "lab report",
        "lab handout",
        "compte rendu",
        "significant figures",
        "sig figs",
        "chiffres significatifs",
        "stoechiometrie",
        "error analysis",
        "analyse d'incertitude",
        "statistics lab",
    ];
    const DATA_CUES: &[&str] = &[
        "table", "tableau", "g/cm", "g/mol", "density", "mass", "masse", "dataset",
    ];
    LAB_CUES.iter().any(|c| folded.contains(c)) && DATA_CUES.iter().any(|c| folded.contains(c))
}

fn is_literature_critique_prompt(folded: &str) -> bool {
    const CUES: &[&str] = &[
        "literature review",
        "systematic synthesis",
        "research gap",
        "threats to validity",
        "peer-reviewed",
        "critique methodologique",
        "revision critica",
        "estudios en conflicto",
    ];
    CUES.iter().any(|c| folded.contains(c))
}

/// Classifies an assignment into its primary [`AssignmentArchetype`] across languages and levels.
#[must_use]
pub fn classify_assignment_archetype(reqs: &Requirements, raw_prompt: &str) -> AssignmentArchetype {
    let mut combined = String::from(&reqs.title);
    combined.push(' ');
    for t in &reqs.tasks {
        combined.push_str(&t.description);
        combined.push(' ');
    }
    combined.push_str(raw_prompt);
    let lower = combined.to_ascii_lowercase();

    let has_mcq_options = (lower.contains("a)") && lower.contains("b)") && lower.contains("c)"))
        || (lower.contains("a.") && lower.contains("b.") && lower.contains("c."))
        || lower.contains("multiple choice")
        || lower.contains("multiple-choice")
        || lower.contains("qcm")
        || lower.contains("opcion multiple")
        || lower.contains("opción múltiple")
        || lower.contains("auswahlaufgabe")
        || combined.contains("選択問題")
        || combined.contains("객관식");

    let folded = crate::helpers::fold_latin_diacritics(&combined);
    if is_science_lab_prompt(&folded) {
        return AssignmentArchetype::ScienceLabReport;
    }

    if is_literature_critique_prompt(&folded) {
        return AssignmentArchetype::LiteratureReviewOrCritique;
    }

    if lower.contains("prove ")
        || lower.contains("proof")
        || lower.contains("par récurrence")
        || lower.contains("par recurrence")
        || lower.contains("demuestra")
        || lower.contains("beweis")
        || lower.contains("beweisen")
        || lower.contains("vollständige induktion")
        || lower.contains("vollstaendige induktion")
        || combined.contains("証明")
        || combined.contains("数学的帰納法")
        || combined.contains("증명")
        || combined.contains("귀납법")
        || lower.contains("bolzano")
    {
        return AssignmentArchetype::ProofOrFormalReasoning;
    }

    if lower.contains("python")
        || lower.contains("pseudocode")
        || lower.contains("big-o")
        || lower.contains("complexity")
        || lower.contains("def ")
        || lower.contains("algorithm")
        || lower.contains("recursive function")
        || lower.contains("fonction récursive")
    {
        return AssignmentArchetype::CodingOrAlgorithm;
    }

    if has_mcq_options && !lower.contains("write a 400") && !lower.contains("write a 500") {
        return AssignmentArchetype::MultipleChoice;
    }

    let worksheet_signals = reqs.output_mode == Some(OutputMode::Fill)
        || lower.contains("kindergarten")
        || lower.contains("circle the correct")
        || lower.contains("cut-and-paste")
        || lower.contains("fill in the blank")
        || lower.contains("fill-in-the-blank")
        || lower.contains("trace uppercase")
        || lower.contains("_______");
    if worksheet_signals
        && !lower.contains("solve for x")
        && !lower.contains("equation")
        && !lower.contains("harmonic oscillator")
    {
        return AssignmentArchetype::WorksheetFill;
    }

    if lower.contains("solve ")
        || lower.contains("calculate ")
        || lower.contains("perimeter")
        || lower.contains("punnett square")
        || lower.contains("stoichiometry")
        || lower.contains("harmonic oscillator")
        || lower.contains("linear equation")
        || lower.contains("slope-intercept")
        || lower.contains("fraction")
        || lower.contains("rechenaufgabe")
        || lower.contains("energieerhaltung")
        || combined.contains("등비수열")
    {
        return AssignmentArchetype::MathOrStemProblemSet;
    }

    AssignmentArchetype::SourceBasedEssayOrDbq
}

/// Seven concrete habits of an A+ student mapped to agentic execution steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudentStepKind {
    /// Read the prompt and rubric twice; inventory every part and flag only material gaps.
    DecodeTask,
    /// Read allowed course books, lab guides, and notes first; distill `concept-notes.md`.
    StudyAndDigest,
    /// Work on a compact scratchpad (short work/MCQs/math) or rubric-mapped section outline.
    ScratchpadOrPlan,
    /// Draft in the learner's exact level, language, and allowed methods with `[S<n>]` tags.
    DraftInRegister,
    /// Independently self-check answers like a strict grader (math, units, proofs, MCQs, ALCE).
    IndependentSelfCheck,
    /// Repair only failing items or sections while reusing sound parts verbatim.
    TargetedRepair,
    /// Final proofread under the diff guard, deliver first, then hand off study notes.
    FinalPolishAndDeliver,
}

impl StudentStepKind {
    /// Canonical lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DecodeTask => "decode_task",
            Self::StudyAndDigest => "study_and_digest",
            Self::ScratchpadOrPlan => "scratchpad_or_plan",
            Self::DraftInRegister => "draft_in_register",
            Self::IndependentSelfCheck => "independent_self_check",
            Self::TargetedRepair => "targeted_repair",
            Self::FinalPolishAndDeliver => "final_polish_and_deliver",
        }
    }

    /// Short human-readable title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::DecodeTask => "1. Read the prompt and rubric twice",
            Self::StudyAndDigest => "2. Learn the material first (concept notes)",
            Self::ScratchpadOrPlan => "3. Work it out on scratchpad or outline",
            Self::DraftInRegister => "4. Draft clearly in level with sources",
            Self::IndependentSelfCheck => "5. Self-check like a tough grader",
            Self::TargetedRepair => "6. Fix only the weak spots",
            Self::FinalPolishAndDeliver => "7. Final proofread and deliver first",
        }
    }
}

/// One planned step in an A+ student agentic workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudentWorkflowStep {
    /// Step kind.
    pub kind: StudentStepKind,
    /// Whether this step is required for this task (`false` when skippable on short work).
    pub required: bool,
    /// Why this step is included or scaled down for this assignment.
    pub rationale: String,
    /// Deterministic checks executed at this step.
    pub deterministic_checks: Vec<&'static str>,
}

/// Complete A+ student workflow plan tailored to a specific job and bound learner profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudentWorkflowPlan {
    /// Detected assignment archetype.
    pub archetype: AssignmentArchetype,
    /// Effective level string (`"Kindergarten"`, `"10th grade honors"`, `"PhD"`, etc.).
    pub target_level: String,
    /// Whether the assignment uses the compact fast path instead of full multi-perspective essays.
    pub fast_path: bool,
    /// Ordered workflow steps.
    pub steps: Vec<StudentWorkflowStep>,
    /// Key conceptual questions to answer while studying readings before drafting.
    pub study_questions: Vec<String>,
}

impl StudentWorkflowPlan {
    /// Serializes this workflow plan to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let steps_arr = self
            .steps
            .iter()
            .map(|s| {
                JsonValue::Object(vec![
                    ("step".into(), JsonValue::string(s.kind.as_str())),
                    ("title".into(), JsonValue::string(s.kind.title())),
                    ("required".into(), JsonValue::Bool(s.required)),
                    ("rationale".into(), JsonValue::string(&s.rationale)),
                    (
                        "checks".into(),
                        JsonValue::Array(
                            s.deterministic_checks
                                .iter()
                                .map(|c| JsonValue::string(*c))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        JsonValue::Object(vec![
            (
                "archetype".into(),
                JsonValue::string(self.archetype.as_str()),
            ),
            (
                "archetype_label".into(),
                JsonValue::string(self.archetype.label()),
            ),
            ("target_level".into(), JsonValue::string(&self.target_level)),
            ("fast_path".into(), JsonValue::Bool(self.fast_path)),
            ("steps".into(), JsonValue::Array(steps_arr)),
            (
                "study_questions".into(),
                JsonValue::Array(self.study_questions.iter().map(JsonValue::string).collect()),
            ),
        ])
    }

    /// Formats a clean human-readable CLI summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "A+ Student Workflow Plan ({} | level: {} | path: {})",
            self.archetype.label(),
            self.target_level,
            if self.fast_path {
                "direct-fast-path"
            } else {
                "structured-multi-pass"
            }
        );
        for s in &self.steps {
            let tag = if s.required { "required" } else { "optional" };
            let _ = writeln!(out, "  {} [{tag}]: {}", s.kind.title(), s.rationale);
            if !s.deterministic_checks.is_empty() {
                let _ = writeln!(out, "    checks: {}", s.deterministic_checks.join(", "));
            }
        }
        if !self.study_questions.is_empty() {
            let _ = writeln!(out, "Study-first questions:");
            for q in &self.study_questions {
                let _ = writeln!(out, "  - {q}");
            }
        }
        out
    }
}

/// Builds a tailored A+ student workflow plan from requirements, bound profile, and sources.
#[must_use]
pub fn build_student_workflow_plan(
    reqs: &Requirements,
    profile: &ProfileBind,
    raw_prompt: &str,
    sources: &[SourceRecord],
) -> StudentWorkflowPlan {
    let archetype = classify_assignment_archetype(reqs, raw_prompt);
    let target_level = profile.effective_level().as_canonical();
    let fast_path = matches!(
        archetype,
        AssignmentArchetype::WorksheetFill | AssignmentArchetype::MultipleChoice
    ) || (archetype.prefers_fast_path() && reqs.rubric.len() <= 2);
    let has_sources = !sources.is_empty();
    let checks = archetype.recommended_checks().to_vec();

    let steps = vec![
        StudentWorkflowStep {
            kind: StudentStepKind::DecodeTask,
            required: true,
            rationale: format!(
                "Identified {} with {} task(s) and {} rubric criterion/criteria; ask only if a material ambiguity changes the answer.",
                archetype.label(),
                reqs.tasks.len(),
                reqs.rubric.len()
            ),
            deterministic_checks: vec!["task_inventory", "rubric_precedence"],
        },
        StudentWorkflowStep {
            kind: StudentStepKind::StudyAndDigest,
            required: has_sources
                || matches!(
                    archetype,
                    AssignmentArchetype::ScienceLabReport
                        | AssignmentArchetype::SourceBasedEssayOrDbq
                        | AssignmentArchetype::LiteratureReviewOrCritique
                ),
            rationale: if has_sources {
                format!(
                    "Retrieve relevant passages across {} allowed source(s) and distill key rules, formulas, and exceptions into research/concept-notes.md before drafting.",
                    sources.len()
                )
            } else {
                "No attached readings yet; extract governing rules and definitions directly from the prompt and any class notes.".into()
            },
            deterministic_checks: vec!["passage_retrieval", "concept_notes"],
        },
        StudentWorkflowStep {
            kind: StudentStepKind::ScratchpadOrPlan,
            required: true,
            rationale: if fast_path {
                "Use a compact scratchpad (work calculations step-by-step or eliminate wrong MCQ options) with zero bloated essay outline.".into()
            } else {
                "Map every task, rubric criterion, and [S<n>] source passage into a concise section outline before drafting.".into()
            },
            deterministic_checks: if fast_path {
                vec!["scratchpad_coverage"]
            } else {
                vec!["outline_task_mapping"]
            },
        },
        StudentWorkflowStep {
            kind: StudentStepKind::DraftInRegister,
            required: true,
            rationale: format!(
                "Draft clearly at level '{target_level}' using methods the learner can explain, attaching [S<n>] tags and showing units/steps."
            ),
            deterministic_checks: vec!["level_register", "citation_presence"],
        },
        StudentWorkflowStep {
            kind: StudentStepKind::IndependentSelfCheck,
            required: true,
            rationale: "Independently verify work against subject-fit deterministic checks before accepting any draft.".into(),
            deterministic_checks: checks,
        },
        StudentWorkflowStep {
            kind: StudentStepKind::TargetedRepair,
            required: !fast_path,
            rationale: "If any self-check flags a gap, re-read the missing passage or recompute only the failing part while keeping sound sections verbatim.".into(),
            deterministic_checks: vec!["recheck_changed_candidate"],
        },
        StudentWorkflowStep {
            kind: StudentStepKind::FinalPolishAndDeliver,
            required: true,
            rationale: "Verify header/name/date formatting and clear prose without changing verified facts, numbers, or citations; deliver first, then generate study notes.".into(),
            deterministic_checks: vec!["diff_guard", "header_and_date", "draft_notice"],
        },
    ];

    let mut study_questions = Vec::new();
    for task in reqs.tasks.iter().take(4) {
        study_questions.push(format!(
            "What rule, formula, or evidence directly answers {} ({})?",
            task.id,
            task.description.trim()
        ));
    }
    if study_questions.is_empty() {
        study_questions
            .push("What core concept, method, or exception is the instructor testing here?".into());
    }

    StudentWorkflowPlan {
        archetype,
        target_level,
        fast_path,
        steps,
        study_questions,
    }
}

/// Distilled study-first concept notes written before drafting (`research/concept-notes.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConceptNotes {
    /// Core domain terms and section headings extracted from allowed sources.
    pub key_terms: Vec<String>,
    /// Formulas, definitions, numeric thresholds, and governing rules extracted from passages.
    pub formulas_and_rules: Vec<String>,
    /// Exceptions, edge cases, domain limits, and caveats that commonly trap rushed drafts.
    pub exceptions_and_edge_cases: Vec<String>,
    /// Grounded passage locators (`[S1] Section 3.2`) read to produce these notes.
    pub source_locators: Vec<String>,
    /// Deterministic SHA-256 digest of the concept-notes markdown.
    pub notes_digest: String,
}

impl ConceptNotes {
    /// Renders clean Markdown suitable for `work/<job-id>/research/concept-notes.md`.
    #[must_use]
    pub fn render_markdown(&self, title: &str) -> String {
        let mut out = format!("# Concept Notes (Study Before Drafting): {title}\n\n");
        out.push_str("## Sources Studied\n");
        if self.source_locators.is_empty() {
            out.push_str("- Prompt-only task (no external readings attached).\n");
        } else {
            for loc in &self.source_locators {
                let _ = writeln!(out, "- {loc}");
            }
        }
        out.push_str("\n## Key Concepts & Sections\n");
        for term in &self.key_terms {
            let _ = writeln!(out, "- {term}");
        }
        out.push_str("\n## Rules, Definitions & Formulas\n");
        if self.formulas_and_rules.is_empty() {
            out.push_str("- Verify stated constraints directly against the prompt.\n");
        } else {
            for rule in &self.formulas_and_rules {
                let _ = writeln!(out, "- {rule}");
            }
        }
        out.push_str("\n## Exceptions, Edge Cases & Pitfalls to Watch\n");
        if self.exceptions_and_edge_cases.is_empty() {
            out.push_str("- Check units, edge cases, and rubric constraints before finalizing.\n");
        } else {
            for exc in &self.exceptions_and_edge_cases {
                let _ = writeln!(out, "- {exc}");
            }
        }
        out
    }
}

/// Studies allowed job sources via bounded passage retrieval and writes
/// `work/<job-id>/research/concept-notes.md` BEFORE drafting.
///
/// # Errors
///
/// Returns `io::Error` if writing `concept-notes.md` fails.
pub fn build_concept_notes_from_sources(
    layout: &JobLayout,
    reqs: &Requirements,
    sources: &[SourceRecord],
) -> io::Result<ConceptNotes> {
    let query = format!(
        "{} {}",
        reqs.title,
        reqs.tasks
            .iter()
            .map(|t| t.description.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let passages = retrieve_relevant_passages(layout.work_dir(), sources, &query, 3_600, false);

    let mut seen_terms = HashSet::new();
    let mut key_terms = Vec::new();
    let mut formulas_and_rules = Vec::new();
    let mut exceptions_and_edge_cases = Vec::new();
    let mut source_locators = Vec::new();

    for p in &passages {
        source_locators.push(format!("[{}] {}", p.source_id, p.locator));
        if !p.locator.trim().is_empty() && seen_terms.insert(p.locator.clone()) {
            key_terms.push(format!("[{}] {}", p.source_id, p.locator));
        }
        for sentence in p.text.split(['.', '\n']) {
            let clean = sentence.trim();
            if clean.len() < 16 {
                continue;
            }
            let lower = clean.to_ascii_lowercase();
            let is_exception = lower.contains("unless")
                || lower.contains("except")
                || lower.contains("prohibited")
                || lower.contains("however")
                || lower.contains("!= 0")
                || lower.contains("warning")
                || lower.contains("only if");
            if is_exception && exceptions_and_edge_cases.len() < 6 {
                exceptions_and_edge_cases.push(format!("[{}] {clean}.", p.source_id));
            } else if (clean.contains('=')
                || lower.contains("defined as")
                || lower.contains("because")
                || lower.contains("requires")
                || clean.chars().any(|c| c.is_ascii_digit()))
                && formulas_and_rules.len() < 8
            {
                formulas_and_rules.push(format!("[{}] {clean}.", p.source_id));
            }
        }
    }

    let mut notes = ConceptNotes {
        key_terms,
        formulas_and_rules,
        exceptions_and_edge_cases,
        source_locators,
        notes_digest: String::new(),
    };
    let md = notes.render_markdown(&reqs.title);
    notes.notes_digest = sha256_hex(md.as_bytes());
    if let Err(err) = layout.create_work_tree() {
        return Err(match err {
            crate::paths::PathError::Io(io_err) => io_err,
            other => io::Error::other(other.to_string()),
        });
    }
    write_atomic(
        &layout.research_dir().join("concept-notes.md"),
        md.as_bytes(),
    )?;
    Ok(notes)
}

/// Deterministic verification outcome for a multiple-choice answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McqCheckResult {
    /// Detected chosen option letter (e.g. `Some('B')`).
    pub selected_option: Option<char>,
    /// Whether the chosen option is in the allowed option set (and matches `expected_option` if given).
    pub option_valid: bool,
    /// Whether the response explains why the chosen option is correct.
    pub justifies_selection: bool,
    /// Whether the response explains why at least one distractor is wrong.
    pub eliminates_distractor: bool,
    /// Human-readable verification detail.
    pub detail: String,
}

impl McqCheckResult {
    /// Returns `true` when a valid expected option was selected with an explanation.
    #[must_use]
    pub const fn is_verified(&self) -> bool {
        self.option_valid && self.justifies_selection
    }
}

/// Checks a multiple-choice response for a clear option letter (`A`-`E`), optional expected-key
/// match, selection justification, and distractor elimination.
#[must_use]
pub fn verify_multiple_choice_answer(
    response: &str,
    allowed_options: &[char],
    expected_option: Option<char>,
) -> McqCheckResult {
    let selected = extract_selected_mcq_letter(response);
    let upper_allowed: Vec<char> = allowed_options
        .iter()
        .map(char::to_ascii_uppercase)
        .collect();
    let in_set = selected.is_some_and(|ch| upper_allowed.contains(&ch));
    let matches_expected =
        expected_option.is_none_or(|exp| selected == Some(exp.to_ascii_uppercase()));
    let option_valid = in_set && matches_expected;

    let lower = response.to_ascii_lowercase();
    let justifies_selection = response.split_whitespace().count() >= 6
        && (lower.contains("because")
            || lower.contains("since")
            || lower.contains("therefore")
            || lower.contains("gives")
            || lower.contains("equals")
            || lower.contains("car ")
            || lower.contains("porque")
            || response.contains("ため")
            || response.contains("から"));
    let eliminates_distractor = lower.contains("eliminat")
        || lower.contains("not a")
        || lower.contains("not b")
        || lower.contains("not c")
        || lower.contains("not d")
        || lower.contains("other options")
        || lower.contains("distractor")
        || lower.contains("incorrect")
        || lower.contains("wrong")
        || lower.contains("fails because")
        || lower.contains("rule out");

    let detail = match (selected, option_valid, expected_option) {
        (None, _, _) => "No clear multiple-choice option letter (A-E) detected.".into(),
        (Some(ch), false, Some(exp)) if ch != exp.to_ascii_uppercase() => {
            format!(
                "Selected option {ch}, expected {}.",
                exp.to_ascii_uppercase()
            )
        }
        (Some(ch), false, _) => format!("Selected option {ch} is outside allowed options."),
        (Some(ch), true, _) if justifies_selection && eliminates_distractor => {
            format!("Option {ch} verified with justification and distractor elimination.")
        }
        (Some(ch), true, _) if justifies_selection => {
            format!("Option {ch} verified with reasoning.")
        }
        (Some(ch), true, _) => {
            format!("Option {ch} selected, but reasoning justification is missing.")
        }
    };

    McqCheckResult {
        selected_option: selected,
        option_valid,
        justifies_selection,
        eliminates_distractor,
        detail,
    }
}

fn extract_selected_mcq_letter(text: &str) -> Option<char> {
    let lower = text.to_ascii_lowercase();
    for cue in [
        "answer:",
        "answer is",
        "correct answer:",
        "choice:",
        "option ",
        "respuesta:",
        "réponse:",
        "reponse:",
        "正解:",
        "答え:",
    ] {
        if let Some(idx) = lower.find(cue) {
            let tail = &text[idx + cue.len()..];
            for ch in tail.chars().take(12) {
                if matches!(ch.to_ascii_uppercase(), 'A'..='E') {
                    return Some(ch.to_ascii_uppercase());
                }
            }
        }
    }
    let first = text.trim();
    let mut chars = first.chars();
    let first_ch = chars.next()?.to_ascii_uppercase();
    if matches!(first_ch, 'A'..='E') {
        match chars.next() {
            None | Some(')' | '.' | ':' | ' ' | '\n') => return Some(first_ch),
            _ => {}
        }
    }
    None
}
