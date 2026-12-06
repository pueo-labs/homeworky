# Roadmap

Waves, in order. A wave starts when the one before it has its exit evidence. Each stage number refers to the nine stages in the [README](README.md). The quota planner (Wave 3) decides how many versions and loops each stage gets. A bound [profile](docs/profiles.md) pitches every writing stage at the right level, language, and culture. Stage 1 is intake: sources plus a framing brief. Stage 2 gathers the course book, optional Nemalo lookups, authorized lecture transcripts, and further research. Reasoning uses several perspectives, then a critique-and-fix loop. Finished files go to `output/` with a study guide and a handoff note; working files follow the [retention](docs/output-and-retention.md) rules. One engine is exposed as a skill, as an MCP server or plugin, and as a local app.

Principles for every wave: no telemetry, no hosted service, no new dependency without a written reason and a decision on the open question, `cargo clippy -D warnings` clean, tests for every fixed defect.

## Wave 0: Foundations (complete)

- Private repo, README, architecture, research notes, non-goals, open questions, Apache-2.0 license.
- Compiling skeleton with zero dependencies that names the nine stages.
- CI on the organization's self-hosted Linux runners: fmt, clippy, test.

Exit: CI is green on the default branch. Met.

## Wave 1: Job folder, intake, and profiles (stage 1)

- Job working-folder layout, a separate `output/` directory, and a versioned `requirements.json` schema, including output mode (`fill`, `compose`, or both).
- Local profiles: name, dynamic date, grade or level, language, locale and culture, optional course context. `homeworky profile` to list, show, set, and propose an advance. A job binds one profile.
- `homeworky intake` (the skeleton still prints `ingest` until this wave renames it). Accept a text file, pasted text, a text-extractable PDF, or an opted-in link as a starting point. Phone photos, screenshots, and scanned PDFs are stored as sources; reading them waits on the image and OCR open question.
- Write a framing brief: course and unit, what the instructor is actually asking for and why, rubric, formatting rules, expected level, prior work or class materials, due date, length, and implied but unstated requirements. Mark each item inferred, quoted, or missing. Ask the user only for gaps the sources and profile cannot fill.
- Detect fill vs compose. Numbered tasks and requirements. Never guess a missing constraint.
- Retention metadata: default 180 days on `work/`, `output/` and `profiles/` never auto-deleted, `homeworky prune` dry-run by default.
- Deterministic helpers: word and page counting, heading extraction, citation-style detection, header/name/date slots.

Exit: golden tests on sample assignments, including a rubric table, a missing-rubric case, a worksheet-style fill, a compose essay with a header, and a brief that leaves only real gaps as questions. Profile load and bind have tests. No model call and no new crate in this wave.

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

## Wave 4: Sources and research (stage 2)

- Ingest provided course books and readings into `research/` with source records.
- Optional Nemalo integration: detect a local `nemalo` binary or MCP server, search and evaluate through its official commands, and read bounded text from a library the user controls. Acquisition stays in Nemalo. Off until the user enables it. Pin a Nemalo version and test against it. See [sources research](docs/research/2026-12-06-sources-and-transcripts.md).
- Lecture and video notes only from user-supplied or otherwise authorized transcripts or captions, stored under `transcripts/`, with the lesson link kept. No scraping and no unofficial caption APIs. No new crate until the transcript open question is decided.
- Fan-out research across routes into `research/` and `sources.jsonl`. Depth and reading level follow the bound profile.
- Source records and the unsourced-claim marker. A per-route read-only mode, so research calls cannot write to the user's files.

Exit: a run on three sample assignments, at two profile levels, records provided readings, an optional Nemalo miss-and-hit fixture, and a user-supplied transcript. Every cited source has a record. Claims without a source are marked. A scrape-style fetch of Khan Academy or YouTube is not implemented and is tested as refused.

## Wave 5: Outline and build (stages 3 and 4)

- Short perspective passes (default: instructor, critic, student at the profile level) into `perspectives/`.
- Agentic outline from those notes and the framing brief, with `outline-check.json`: every task, format requirement, and form field mapped to a section or answer. Deterministic checker.
- Build per section or field, with one version or several as planned, pitched at the profile's level, language, and culture.
- Judge, consolidate and provenance for multi-version runs (see architecture).

Exit: the checker catches a planted missing requirement. A tenth-grade fixture and a second-grade fixture are pitched differently. Perspective notes exist before the outline is locked. Multi-version consolidation records which version each part came from.

## Wave 6: Refine, loop, QA, polish (stages 5 to 8)

- Read-through notes, gap items, bounded loops back to research.
- Critique-and-fix QA: rubric, framing brief, and the same perspectives, with evidence. Citations, length, format, header, name and date, level plausibility, and known stock phrasing. Unanswered items become easy questions for the handoff. The study guide is drafted here at the profile's level and language, then finalized in Wave 7.
- Polish with a diff guard that blocks changes to facts, quotes and citations, and an editorial pass on obvious stock phrasing. This is not a detector score.
- Back edges and their caps.

Exit: planted gaps are found and closed within the loop budget; the polish guard rejects a planted fact change; a planted stock opener is flagged; a planted critique is applied or listed.

## Wave 7: Voice, formatted output, study guide, handoff, and retune (stage 9)

- Slow path: `staging/` plus the QA report.
- retonr path: `inspect` and `lint` now, `rewrite --profile` when retonr qualifies a runtime. The refusal is recorded as it is.
- Write the finished deliverable to `output/<job-id>/`, never auto-deleted: a filled copy of the given document, or a clean composed document with header, name, and date; a first-class `study-guide.md` (core ideas, key terms, arguments and counterarguments, likely class or quiz questions with short answers, and a self-check, at the profile's level and language); and `handoff.md` (two-line summary, stance, open questions with a quick way to answer).
- Optional `homeworky read` for the study guide, local first (OS text-to-speech, or a local TTS binary if present). Cloud TTS only through an enabled route. No TTS crate until the open question is decided.
- `homeworky retune` accepts a one-line reply, reruns only the affected stages, and keeps earlier versions in `work/`.
- First compose path is structured plain text or Markdown in `output/`. A richer office format, and fill-in for DOCX, ODT, or PDF, wait on the format open question and add no crate until that is decided. See [format research](docs/research/2026-12-06-document-formats.md).
- Receipt that quotes retonr's own limits.

Exit: end to end on sample jobs with retonr absent, present without a qualified runtime, and present with one (when retonr reaches that point). A compose job writes header, name, date, a complete study guide, and a handoff note to `output/`. `homeworky read` uses a local OS TTS when one is present, and does not call a cloud voice unless the user enabled that route. A fill job writes answers next to a copy of the original. A retune line changes only the named stages and leaves the previous draft in `work/`. `homeworky prune` dry-run leaves `output/` untouched.

## Wave 8: Skill packaging and evaluation

- `skills/homeworky/SKILL.md` as a thin wrapper over the CLI, validated against the Agent Skills specification, so other agentic harnesses can run the same pipeline.
- Evaluation harness: single-route baseline versus the pipeline, scored by blind human review and by the rubric judges, on a held-out set that includes more than one level and more than one language. Report where judges and humans disagree, including on level plausibility.
- Survey of existing multi-model tools before any claim of novelty.

Exit: a written result, including a negative one if the pipeline does not beat the baseline. The skill adds no pipeline logic of its own.

## Wave 9: MCP server and agent plugin

- An MCP server (stdio first) and, if useful, a packaged agent plugin, both calling the same engine.
- Bounded routine tools: no profile administration, credentials, or arbitrary filesystem authority in the default grant.
- The same receipts and refusal behavior as the CLI.

Exit: a plan-and-run cycle through MCP matches the CLI on a fixture job. Official protocol checks pass for the pinned revision.

## Wave 10: Hardening and the rest of the local app

- Linux, macOS and Windows. Fuzz the intake, framing-brief, and source-record parsers. Resume after interrupted runs. Release builds.
- Retention: `homeworky prune --apply` on work folders older than the configured window, with pin support, never touching `output/` or `profiles/`.
- A TUI over the same engine. A GUI is later work in this wave or after it, still local, still not a hosted service.

## Not scheduled

A hosted service, a detector, or any telemetry. See [non-goals](docs/non-goals.md). Image-only PDF worksheets as a fill target, and intake from photos or screenshots, stay out of scope until the image and OCR question is decided.
