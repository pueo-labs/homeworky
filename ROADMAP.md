# Roadmap

Waves, in order. A wave starts when the one before it has its exit evidence. Each stage number refers to the nine stages in the [README](README.md). The quota planner (Wave 3) decides how many versions and loops each stage gets.

Principles for every wave: no telemetry, no hosted service, no new dependency without a written reason, `cargo clippy -D warnings` clean, tests for every fixed defect.

## Wave 0: Foundations (this commit)

- Private repo, README, architecture, research notes, non-goals, open questions.
- Compiling skeleton with zero dependencies that names the nine stages.
- CI on the organization's self-hosted Linux runners: fmt, clippy, test.

Exit: CI is green on the default branch.

## Wave 1: Job folder and ingest (stage 1)

- Job folder layout and a versioned `requirements.json` schema.
- `homeworky ingest`: assignment, rubric and formatting rules from files or stdin. Numbered tasks and requirements. Ambiguities listed, never guessed.
- Deterministic helpers: word and page counting, heading extraction, citation-style detection.

Exit: golden tests on a set of sample assignments, including a rubric table and a missing-rubric case. No model call anywhere in this wave.

## Wave 2: Route detection (read-only)

- `homeworky routes`: PATH probes for Codex, Claude Code, Gemini CLI and Grok Build; environment keys; localhost probes for Ollama and llama.cpp. Local and read-only. OpenRouter checks only when the user enabled them.
- A conformance test per adapter against the real installed binary: exact flags, JSON shape, exit codes, tools off, telemetry opt-out in the child environment.
- Retonr conformance: pin a retonr snapshot and test `inspect`, `lint --format json`, and the `rewrite` refusal.

Exit: `routes` output matches reality on a machine with and without each tool. Any flag that came from docs and failed on the real binary is fixed in the adapter notes.

## Wave 3: Quota planner (dry run)

- `QuotaView` with source, observed time, windows, resets and unknown as a first-class value.
- `homeworky plan`: calls nothing. Shows routes, billing pools, stage budgets, versions and loops per stage, and when it would stop.
- Usage ledger and re-planning from observed cost. Replaces the estimates in the research notes with measured per-route numbers.

Exit: plans are deterministic for the same inputs, unknown quota is never shown as a number, and no plan includes a metered route without a user cap. Property tests for the reservation arithmetic.

## Wave 4: Research (stage 2)

- Fan-out research across routes into `research/` and `sources.jsonl`. Many documents, one topic each, sources kept.
- Source records and the unsourced-claim marker.
- A per-route read-only mode, so research calls cannot write to the user's files.

Exit: a research run on three sample assignments produces documents whose cited sources all have records. Claims without a source are marked.

## Wave 5: Outline and build (stages 3 and 4)

- Outline with `outline-check.json`: every task and format requirement mapped to a section. Deterministic checker.
- Build per section, with one version or several as planned.
- Judge, consolidate and provenance for multi-version runs (see architecture).

Exit: the checker catches a planted missing requirement. Multi-version consolidation records which version each part came from.

## Wave 6: Refine, loop, QA, polish (stages 5 to 8)

- Read-through notes, gap items, bounded loops back to research.
- QA report: citations, length, format, rubric with evidence, a list of claims to verify.
- Polish with a diff guard that blocks changes to facts, quotes and citations.
- Back edges and their caps.

Exit: planted gaps are found and closed within the loop budget; the polish guard rejects a planted fact change.

## Wave 7: Voice and the retonr handoff (stage 9)

- Slow path: `final/` plus the QA report and a handoff note for the user.
- retonr path: `inspect` and `lint` now, `rewrite --profile` when retonr qualifies a runtime. The refusal is recorded as it is.
- Receipt that quotes retonr's own limits.

Exit: end to end on sample jobs with retonr absent, present without a qualified runtime, and present with one (when retonr reaches that point).

## Wave 8: Skill packaging and evaluation

- `skills/homeworky/SKILL.md` as a thin wrapper over the CLI, validated against the Agent Skills specification.
- Evaluation harness: single-route baseline versus the pipeline, scored by blind human review and by the rubric judges, on a held-out set. Report where judges and humans disagree.
- Survey of existing multi-model tools before any claim of novelty.

Exit: a written result, including a negative one if the pipeline does not beat the baseline.

## Wave 9: Hardening

- Linux, macOS and Windows. Fuzz the ingest and source-record parsers. Resume after interrupted runs. Release builds. Packaging decisions.

## Not scheduled

A GUI, a hosted service, a detector, or any telemetry. See [non-goals](docs/non-goals.md).
