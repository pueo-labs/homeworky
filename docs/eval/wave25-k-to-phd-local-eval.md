# Wave 25 Local $0 Evaluation Report: Kindergarten-to-High-School Multilingual & Multi-Format Refinements

## Setup

- **Date:** 2026-12-15
- **Cost:** `$0.00` (100% local loopback Ollama at `http://127.0.0.1:11434`, zero external API calls)
- **Models:** `qwen2.5:14b` (writer, Stage 2-6 & 8) paired with `ministral-3:8b` (cross-family judge/QA, Stage 7)
- **Settings:** `--versions 1 --max-loops 1`, full Stages 1 through 9 plus `homeworky workflow --write-notes` and `homeworky check <job-id>`
- **Assignments tested (from `examples/`):**
  1. `live-k-fill`: `examples/01-kindergarten-counting-and-sorting-en.md` (`Kindergarten`, `en-US`, Fill worksheet)
  2. `live-g10-lab`: `examples/05-grade10-density-lab-and-mcq-en.md` (`10th grade honors`, `en-US`, Lab report + 4-column table + MCQ, with permanent `chem-201` class library attached via `homeworky course add-doc`)
  3. `live-fr-term`: `examples/06-lycee-terminale-maths-nsi-fr.md` (`lycee terminale`, `fr-FR`, QCM + recurrence proof + recursive Python NSI)
  4. `live-ja-k2`: `examples/08-koukou2-suugaku-jouhou-ja.md` (`高校2年生`, `ja-JP`, convexity MCQ + mathematical induction proof + Big-O MCQ)

## Defects Uncovered by the Initial Live Run (Before Fixes)

Running the full pipeline against real local models immediately surfaced four concrete pipeline defects that mock-only unit tests had not caught:

1. **Multi-line task truncation (`src/helpers.rs` `extract_numbered_tasks`):** Indented follow-up lines, sort item lists (`- Dog`, `- Rock`, `- Tree`, `- Plastic truck`), proof equations (`1^2 + 2^2 + ... + n^2 = n(n + 1)(2n + 1) / 6`), and multiple-choice options (`A)` through `D)`) under numbered tasks were dropped during intake. As a result, downstream outline and drafting stages never saw the exact sub-questions, formulas, or letter choices.
2. **Missing multilingual and STEM output-mode cues (`src/helpers.rs` `detect_output_mode`):** French (`Devoir de`, `QCM`, `Choix Multiple`, `Demontrer par recurrence`), Spanish (`Tarea de`, `Opcion multiple`, `Demuestra ... teorema`), Japanese (`演習課題`, `選択問題`, `証明問題`), and English STEM problem sets fell through to `output_mode: missing`, emitting an unnecessary `Q1` output-mode question.
3. **Stage 7 QA rewriting a completed Fill worksheet into a blank teacher worksheet (`src/drafting.rs`, `src/qa.rs`):** On `live-k-fill`, `ministral-3:8b` critiqued the student's completed worksheet as though it were a teacher-designed blank worksheet and rewrote `full-draft.md` into empty `______` blanks with substituted vocabulary (`cat`, `flower`, `pencil`, `milk`) and a separate `**Answer Key**`.
4. **Per-task `answers.json` fallback collision (`src/deliver.rs` `write_fill_deliverable`):** Because Stage 4's `clean_display_heading` strips `[T1]` tags from `## ` headings, `extract_task_answer` failed to locate `T1`/`T2`/`T3` and fell back to `body.lines().take(3)` (`"--- **Counting Day** "`) for all three tasks.

## Pipeline Fixes Shipped in Wave 25

- `src/helpers.rs`: updated `extract_numbered_tasks` to preserve indented sub-questions, sort items, formulas, excerpts, and `A)`..`E)` multiple-choice options on the parent `RequirementTask`; expanded `detect_output_mode` with multilingual and STEM fill/compose cues while preserving `None` on genuinely ambiguous prompts.
- `src/drafting.rs`: injected verbatim mapped `RequirementTask` items and bounded `<class_context_data>` (`research/course-context.md`) directly into Stage 3/4 prompts; hardened Fill/Both prompts to forbid blank underscores, item substitution, and Answer Key generation.
- `src/qa.rs`: passed exact assignment tasks into Stage 7 QA, clarified that the draft is a student's completed response, and strengthened deterministic `should_accept_qa_fix` to reject candidates that introduce blank `___` placeholders, fabricate an `Answer Key`, or drop `## ` section headings in Fill/Both mode.
- `src/deliver.rs`: upgraded `answers.json` extraction to match explicit heading task IDs, dedicated section heading keywords (prioritized ahead of summary `## Conclusion` sections), 1-to-1 section order, and numbered items while skipping `---` rules and stripping duplicate leading `# ` titles in `filled-draft.md`.
- Regression tests added in `tests/wave25_live_eval_refinements.rs`.

## Measured Before vs. After Results ($0.00 Local Ollama)

| Job | Before Fixes | After Fixes (`qwen2.5:14b` + `ministral-3:8b`) |
| --- | --- | --- |
| `live-k-fill` (`en-US`, Fill) | Dropped `7 + 3 = 10` and `Dog/Rock/Tree/Plastic truck`; QA replaced completed sheet with blank `______` worksheet + `Answer Key`; `answers.json` repeated `"--- **Counting Day** "` for T1/T2/T3. | Completed filled draft with exact `7`, `10`, `mouse, moon, monkey, mitten`, and `Dog=Living, Rock=Non-Living, Tree=Living, Plastic truck=Non-Living`; zero blank underscores; zero duplicate H1; `answers.json` maps distinct answers to T1, T2, and T3. |
| `live-g10-lab` (`en-US`, Both, `chem-201`) | Computed `2.7` and `9.0 g/cm^3` and cited `[S1]` from `chem-201`, but omitted explicit MCQ choice letter `B)` because choices were dropped at intake. | `output_mode: both`; exact `2.7` and `9.0 g/cm^3` (2 sig figs); clean 4-column Markdown summary table; grounded `[S1]` citation to `Chemistry Lab Guide [Chemistry 201]` (`26.98 u`, face-centered cubic packing); explicit `B) 2.7 g/cm^3` in `deliverable.md` and `answers.json["T4"]`. `homeworky check live-g10-lab` confirmed `[S1]` grounded (1/1 primary class doc) and honestly flagged `[S2]` as `model-note-only`. |
| `live-fr-term` (`fr-FR`, Both) | Intake returned `output_mode: missing`, dropped all QCM choices `A)..D)`, and dropped the recurrence formula `1 + 2 + ... + n = n(n + 1)/2`. | `output_mode: both`; exact QCM answer `B) (x + 2)e^x` with derivative justification; complete 4-part French recurrence proof (`Initialisation`, `Hypothese de recurrence`, `Heredite`, `Conclusion`); working recursive Python `compte_occurrences(elt, tableau)` with base case and termination in French. Follow-up `deliver.rs` priority tweak ensures `answers.json` prefers dedicated `## QCM` and `## Preuve` sections over a summary `## Conclusion` mentioning `[T1]`/`[T2]` together. |
| `live-ja-k2` (`ja-JP`, Both) | Intake returned `output_mode: missing`, dropped both sets of choices `A)..D)`, and dropped `1^2 + 2^2 + ... + n^2 = n(n + 1)(2n + 1) / 6`. | `output_mode: both`; exact `C) y = e^x` with explicit second-derivative elimination of distractors A, B, and D in Japanese; complete mathematical induction proof factoring `(k + 1)(2k^2 + 7k + 6) / 6 = (k + 1)(k + 2)(2k + 3) / 6`; exact `C) O(n^2)` with `n(n - 1)/2` worst-case justification; `answers.json` mapped all 3 distinct Japanese answers cleanly. |

## Honest Remaining Observations

- **ALCE primary vs. model-note separation:** On `live-g10-lab`, `qwen2.5:14b` cited `[S1]` (the primary class textbook doc from `chem-201`, verified grounded) and also cited `[S2]` (Stage 2 `model_research` notes). `homeworky check` caught and reported `[S2]` as `model-note-only`, demonstrating that deterministic claim auditing stays accurate on live outputs.
- **Deterministic Study Guide template language:** The zero-dependency deterministic `study-guide.md` generator builds localized headings, level metadata, and task items (`高校2年生`, Japanese task prompts), while its static fallback tutor scaffolding remains English unless optional post-delivery enrichment runs. Full static template localization for non-English profiles is a clean follow-up candidate.
