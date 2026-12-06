# Roadmap

The core function is to get the work done. The deliverable comes first and is never delayed or gated by Quick lessons, Quiz me, fun mode, or read-aloud. Those extras are secondary and come after the draft. Quick lessons is included by default in the study guide so it is there if you want it, and it is easy to ignore. Quiz me runs only when you ask. Fun is on by default for the extras, with a plain option.

Waves, in order. A wave starts when the one before it has its exit evidence. Each stage number refers to the nine stages in the [README](README.md). The quota planner (Wave 3) decides how many versions and loops each stage gets. A bound [profile](docs/profiles.md) pitches every writing stage at the right level, language, and culture. Stage 1 is intake: sources plus a framing brief. Stage 2 gathers the course book, optional Nemalo lookups, authorized lecture transcripts, and further research. Reasoning uses several perspectives, then a critique-and-fix loop. Finished files go to `output/` with a study guide and a handoff note; working files follow the [retention](docs/output-and-retention.md) rules. homeworky is an engine; skills, plugins, and MCP servers are packaging. The local app (CLI, then TUI, then a native GUI) is the first-party surface. A self-hostable local web app is a maybe-later wave. Local is the guaranteed model path. The study guide opens with Quick lessons: a focused brain dump of the key concept, in a 2-minute or 15-minute size, skippable, and never extra homework.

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
- A portable `skills/homeworky/SKILL.md` stub (spec frontmatter only, short body, no pipeline logic) and a CI step that runs the official `skills-ref validate` tool on it, so the skill cannot rot. That validator is a CI tool, not a crate of the homeworky binary.

Exit: golden tests on sample assignments, including a rubric table, a missing-rubric case, a worksheet-style fill, a compose essay with a header, and a brief that leaves only real gaps as questions. Profile load and bind have tests. `skills-ref validate` is green. No model call and no new Rust crate in this wave.

## Wave 2: Route detection (read-only)

- `homeworky routes`: PATH probes for Codex, Claude Code, Gemini CLI and Grok Build (listed, but off by default for assignment-class jobs until the user opts in per vendor); environment keys, used only when enabled; one localhost probe for a configured OpenAI-compatible loopback (llama-server, Ollama, vLLM, LM Studio, mistral.rs, and similar). Local and read-only. OpenRouter is checked only when the user enabled it.
- A conformance test per adapter against the real installed binary: exact flags, JSON shape, exit codes, tools off, telemetry opt-out in the child environment.
- Retonr conformance: pin a retonr snapshot and test `inspect`, `lint --format json`, and the `rewrite` refusal.

Exit: `routes` output matches reality on a machine with and without each tool. Any flag that came from docs and failed on the real binary is fixed in the adapter notes. The loopback route is the one that later fixture jobs are required to complete against with no other network.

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

- A CI acceptance test: a fixture job completes against only a loopback OpenAI-compatible server, with no other network. Receipts record host and model for each call. A planted refusal is a logged end state with no automatic reroute.

Exit: planted gaps are found and closed within the loop budget; the polish guard rejects a planted fact change; a planted stock opener is flagged; a planted critique is applied or listed; the local-only fixture job is green.

## Wave 7: Voice, formatted output, study guide, handoff, and retune (stage 9)

- Slow path: `staging/` plus the QA report.
- retonr path: `inspect` and `lint` now, `rewrite --profile` when retonr qualifies a runtime. The refusal is recorded as it is.
- Write the finished deliverable to `output/<job-id>/` first, never auto-deleted: a filled copy of the given document, or a clean composed document with header, name, and date. Then, and only then, write a first-class `study-guide.md` and `handoff.md` (two-line summary, stance, open questions with a quick way to answer). The learning extras never delay or gate the deliverable.
- The study guide includes **Quick lessons**, a small feature of the guide itself: a focused brain dump of the key concept, done the way a good tutor would, not a second assignment. It is written at the profile's level and in its language, and it comes with every job by default, easy to ignore. The deliverable does not depend on it. Each lesson follows a tutor-style shape: the one key concept, why it matters, the usual misconception or slip, a short worked example or instance, and one optional self-explain or check. A tutor insight or likely slip without a source is labeled as judgment. There are exactly two optional sizes. The 2-minute size is two or three headline lessons: the concept, why it matters, the usual slip, and a short worked example or instance (a couple of lines, not just one), kept inside a roughly 200-280 word listening budget, to read or hear aloud. The 15-minute size is those lessons plus a short why or how per lesson, including a worked example and one or two optional checks, tailored to the work: for math, the one big idea, the common slip, a worked example, and one optional near-transfer check; for an essay, how the argument or thesis works; for a book report, the theme and a key passage. Optional check answers are hidden behind a click-to-show (`<details><summary>Show answer</summary>`). After Quick lessons, the full guide remains (core ideas, key terms, arguments and counterarguments, likely class or quiz questions with short answers, and a self-check). Quick lessons never add work: no quizzes required, no streaks, no extra assignments. They are skippable. The design is in [Quick lessons design](docs/design/quick-lessons.md). Sources are in [tutoring research](docs/research/2026-12-06-tutoring-quick-lessons.md).
- Optional `homeworky quiz` (also a desktop-app and skill or plugin action) runs only when the user asks, after the deliverable is written. It generates 20 or more mixed questions from that job's sources, draft, framing brief, and lessons, at the profile's level and in its language. Two play modes: a show-all-answers study sheet with click-to-show, and an interactive quiz (one question at a time, right-or-wrong with a why, source or labeled tutor judgment, partial credit for open answers on an enabled route, local first). Skip or stop at any time. A short end summary of missed concepts points back to the matching Quick lesson. No streaks. Results stay in that job's `work/` folder. No telemetry.
- **Make it fun.** Fun is for the optional extras (Quiz me, and Quick lessons where it fits), on by default with a tone dial (chill, hype, unhinged) plus a plain option. It never adds work and never gates an answer. Local-first memes (bundled permissively licensed templates or user-dropped ones, text and ASCII, CLI animations, local image gen if the user has a model). Fetching GIFs from an online service is opt-in only, off by default, because search terms would leave the machine. Kind, school-appropriate, scaled to the profile; roasts target the mistake, never the person. App sound and screen effects, and retro CRT or hacker-movie themes, land with the GUI in Wave 10.
- Optional `homeworky read` for the study guide, including either Quick lessons size, local first (OS text-to-speech, or a local TTS binary if present). Cloud TTS only through an enabled route. For a check question, read the question, a short pause, then the answer. No TTS crate until the open question is decided.
- `homeworky retune` accepts a one-line reply, reruns only the affected stages, and keeps earlier versions in `work/`.
- First compose path is structured plain text or Markdown in `output/`. A richer office format, and fill-in for DOCX, ODT, or PDF, wait on the format open question and add no crate until that is decided. See [format research](docs/research/2026-12-06-document-formats.md).
- Receipt that quotes retonr's own limits.

Exit: end to end on sample jobs with retonr absent, present without a qualified runtime, and present with one (when retonr reaches that point). A compose job writes the deliverable first (header, name, date), then a complete study guide with both Quick lessons sizes (including a short example in the 2-minute size, and click-to-show answers) and a handoff note to `output/`. Sample jobs include an essay, a book report, and a math set. `homeworky quiz` is not part of the default write; when asked, it produces 20 or more questions and does not store scores outside that job's `work/` folder. Fun has a plain option and does not gate answers. `homeworky read` uses a local OS TTS when one is present, and does not call a cloud voice unless the user enabled that route. A fill job writes answers next to a copy of the original. A retune line changes only the named stages and leaves the previous draft in `work/`. `homeworky prune` dry-run leaves `output/` untouched.

## Wave 8: Skill packaging and evaluation

- Finish `skills/homeworky/SKILL.md` as a thin wrapper over the CLI (the Wave 1 stub already validates in CI). Keep only portable Agent Skills frontmatter, a short body, trigger words first in `description`, and `compatibility: requires homeworky binary on PATH`.
- Evaluation harness: single-route baseline versus the pipeline, scored by homeworky's own blind eval and by human review, on a held-out set that includes more than one level and more than one language. First local candidates: Qwen4-35B-A3B as a writer, and a judge from a different family. Report where judges and humans disagree, including on level plausibility. Do not hard-code a "best writer" before this eval runs.
- Survey of existing multi-model tools before any claim of novelty.

Exit: a written result, including a negative one if the pipeline does not beat the baseline. The skill adds no pipeline logic of its own.

## Wave 9: MCP server and agent plugin

- Packaging, not a second engine: one `homeworky-plugin/` directory in the Agent Plugins 1.0 layout (`plugin.json`, `skills/homeworky/SKILL.md`, `mcp.json`), plus a Claude Code `.claude-plugin/plugin.json` shim and a Cursor `${CURSOR_PLUGIN_ROOT}` variable shim.
- An MCP server pinned to revision 2026-07-28: Streamable HTTP as the remote transport, mandatory `server/discover`, no sampling or roots, logs on stderr. Implementation in a separate crate on `rmcp` 3.12.x, behind a Cargo feature, so the core stays dependency-free.
- Stateless job verbs over the job folder: `plan`, `start`, `status`, `answer`, `resume`, `receipt`, each with an `outputSchema`. The job folder is the source of truth. The MCP Tasks extension is optional, not the mechanism.
- Elicitation (form mode, non-secret gaps only) with a `questions.json` fallback and `homeworky answer`. The CLI and MCP use the same file.
- Bounded default tool grant: no profile administration, credentials, or arbitrary filesystem authority.
- The same receipts and refusal behavior as the CLI (host and model per call; a refusal is a logged end state).

Exit: a plan-and-run cycle through MCP matches the CLI on a fixture job, including an elicitation fallback via `questions.json`. Official protocol checks pass for 2026-07-28.

## Wave 10: Hardening, TUI, and the native GUI

- Linux, macOS and Windows. Fuzz the intake, framing-brief, and source-record parsers. Resume after interrupted runs. Release builds.
- Retention: `homeworky prune --apply` on work folders older than the configured window, with pin support, never touching `output/` or `profiles/`.
- A TUI over the same engine.
- Before any GUI work: a short spike of Slint (first pick) and iced (runner-up) against the same spec: an intake form, a Markdown viewer with selection, a phosphor theme plus light and dark defaults, a screen-reader pass (NVDA, VoiceOver, Orca), an IME check, and a record of binary size and dependency counts. No webview or Electron. The spike also records the typography choice (system fonts, or bundled fonts whose licenses have been checked).
- Then a native GUI that meets the design bar in [architecture](docs/architecture.md#design-and-ux-bar): exceptionally well made and professional by December 2026 standards, keyboard-first, accessible, with clear empty and error states, fast startup, excellent light and dark defaults, and phosphor themes as a fun option. If the optional fun layer is on, the GUI can add sound and screen effects and retro phosphor green or amber CRT, or a hacker-movie theme; fun never gates an answer or the deliverable. Slint's royalty-free attribution (an AboutSlint panel or a download-page badge) stays an [open question](docs/open-questions.md); if it is not acceptable, iced becomes the first pick and accessibility is solved another way.

## Wave 11 (maybe later): self-hostable local web app

An optional web app the user can run themselves, still local and privacy-first: no homeworky-operated host, no account system, no telemetry. Same engine, same job folder, same receipts. This wave is not scheduled until the native surfaces are solid. A hosted service remains a non-goal.

## Not scheduled

A hosted service, a detector, any telemetry, or a webview/Electron app. See [non-goals](docs/non-goals.md). Image-only PDF worksheets as a fill target, and intake from photos or screenshots, stay out of scope until the image and OCR question is decided.
