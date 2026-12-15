# The A+ Student Agentic Workflow

Most AI wrappers treat every assignment like a generic one-shot text box (or force every short worksheet through a rigid multi-draft essay pipeline). Real A+ students do neither. Whether facing a 3rd-grade perimeter word problem, a 10th-grade density lab, a French Baccalaureat induction proof, or a PhD literature review, they follow the same disciplined seven-step loop, scaled cleanly to the task.

`homeworky` encodes this workflow directly in the zero-dependency core engine (`src/student_workflow.rs`, `src/adaptive.rs`, `src/checks.rs`, `src/passages.rs`) over the durable job folder.

## The Seven Habits (Human -> Agentic Mapping)

| # | What an A+ Student Does | Agentic Step in `homeworky` | Durable Artifact & Gate |
| --- | --- | --- | --- |
| 1 | **Read the prompt and rubric twice** before touching the answer. Spot every sub-question, required method, unit, rounding rule, and missing piece. | `DecodeTask` (`classify_assignment_archetype`, `run_intake`) | `framing-brief.md`, `requirements.json`, `questions.json` (asks ONLY what materially changes the answer; current rubric beats older examples). |
| 2 | **Open the textbook and notes first** to actually understand the topic, definitions, formulas, and sneaky exceptions before writing. | `StudyAndDigest` (`retrieve_relevant_passages`, `build_concept_notes_from_sources`) | `research/concept-notes.md`, `research/retrieved-passages.json`, `sources.jsonl` (reads deep sections with SHA-256 digests, not only the first 200 chars). |
| 3 | **Match scratchpad/planning to task scale**: solve short worksheets, math, and MCQs directly; outline multi-section labs, essays, and papers by rubric. | `ScratchpadOrPlan` (`build_student_workflow_plan`, `choose_next_adaptive_action`) | Compact scratchpad on fast-path tasks (zero wasted outline calls) vs `outline.md` + `outline-check.json` on multi-part papers. |
| 4 | **Draft clearly in your own level and language** using methods you can explain, keeping every source attached and showing steps/units. | `DraftInRegister` (`run_build_stage` / `run_multipart_adaptive_parts`) | `draft/full-draft.md`, `versions/provenance.json`, `<profile_context_data>` bounded user context (Kindergarten through PhD, any Unicode language). |
| 5 | **Check your work like a tough grader** using independent verification rather than assuming the first draft is right. | `IndependentSelfCheck` (`src/checks.rs`, `verify_draft_citation_support`, `verify_multiple_choice_answer`) | Exact rational arithmetic, equation substitution + domain restrictions, units + sig figs, missing table inputs, proof hypothesis/step inspection, MCQ distractor elimination, and ALCE citation verification (`notes/citation-support.json`). |
| 6 | **Fix only the weak spots** instead of rewriting what is already strong, and skip unrequested tangents. | `TargetedRepair` (`run_targeted_section_repair_pass`, `plan_digest_verified_reuse`) | Re-reads allowed sources for gaps, repairs only affected sections, reuses sound sections verbatim, logs rationale + input digest to `adaptive-decisions.jsonl` (never private reasoning). |
| 7 | **Quick final proofread, stop cleanly, deliver first**, and keep concise study notes so you can explain the topic if asked. | `FinalPolishAndDeliver` (`run_polish_stage`, `run_voice_and_deliver`) | Diff guard protects facts/numbers/citations; writes deliverable to `output/<job-id>/` first, then `study-guide.md` (Quick lessons) and `handoff.md`. Never predicts a grade. |

## Scaling Across Eight Assignment Archetypes

No manual subject picker is required. `classify_assignment_archetype` detects the task shape automatically across English, French, Spanish, Japanese, and other languages:

- **Worksheet / Fill-in** (Kindergarten to elementary counting, phonics, sorting, labeling): direct fill path, required-field check, zero bloated essay stages.
- **Multiple Choice** (reading comprehension, QCM, opcion multiple, informatics): selects valid option letter, justifies why it holds, eliminates distractors against passages.
- **Math / STEM Problem Set** (word problems, linear equations, stoichiometry, ODEs): step-by-step exact rational arithmetic, substitution & domain checks (`x != 0`, `x != 2`), units and sig figs.
- **Science Lab Report**: verifies table inputs (flagging removed rows), enforces current rubric units & significant figures over older examples, grounds discussion in lab readings.
- **Formal Proof / Deduction**: checks hypotheses (e.g., base case for induction, `x != 0`, continuity/monotonicity for Bolzano); rejects numerical examples or second-model agreement as proof.
- **Coding / Algorithm Analysis**: checks base cases, recursion termination, edge cases, and Big-O complexity reasoning.
- **Source-Based Essay / DBQ / Policy Brief**: rubric-mapped outline, counterargument coverage, ALCE passage-level claim verification, header/date formatting.
- **Literature Review / Critique (PhD)**: thematic synthesis of conflicting primary studies (not chronological summary), methodological critique, threats to validity, and explicit research gap formulation.

## Inspecting a Job's Workflow Plan

```console
homeworky workflow <job-id> --write-notes
homeworky workflow <job-id> --json
```

`--write-notes` runs Step 2 (`build_concept_notes_from_sources`) and writes `work/<job-id>/research/concept-notes.md` directly from the job's allowed local sources.
