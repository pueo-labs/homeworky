# Architecture

Implemented across Waves 0 through 112 (`src/` core library and CLI with zero external dependencies, plus companion workspace crates `crates/homeworky-docs`, `crates/homeworky-routes`, `crates/homeworky-mcp`, `crates/homeworky-tui`, and `crates/homeworky-gui`, and `homeworky-plugin/`). Facts about outside tools carry the evidence tags from the [research README](research/README.md). Mathematical algorithms for BM25+ (`delta = 0.5`), opt-in loopback `/v1/embeddings` RRF (`k = 60`, `src/embeddings.rs`), and MMR (`lambda = 0.75`) passage retrieval, pre-outline Evidence Matrix contradiction synthesis and draft conflict-resolution auditing (`src/synthesis.rs`), sentence-scoped atomic `FActScore`/`VeriScore` and SI unit-aware claim checks with a `handoff.md` Claim Check Sheet (`src/passages.rs`), enum-constrained section/paragraph `EditSet` editing (`src/edits.rs`), the native zero-dependency Rust Pi-style A+ Student agent harness (`src/harness.rs`), global cross-section coherence audits (`src/coherence.rs`), SI dimensional, inferential CSV/Markdown OLS + Student-t + Spearman + Welch `t`-test stats, and static source checks (`src/checks.rs`, `src/data_checks.rs`, `src/code_verify.rs`), Bradley-Terry-Luce, Holm-Bonferroni/BH-FDR, Rogan-Gladen judge calibration, paired bootstrap, and 2PL IRT/CAT psychometric eval (`src/stats.rs`, `src/quiz.rs`), `MATTR-50` readability calibration (`src/helpers.rs`), citation formatting and BibTeX/CSL-JSON export (`src/citations.rs`), debiased multi-judge selection, coupled `FSRS-4.5` + BKT cognitive tutoring (`src/tutor.rs`), and opt-in `Docling`/`Marker` PDF sidecar integration (`crates/homeworky-docs/src/sidecar.rs`) are documented in [methodology-and-benchmarks.md](research/methodology-and-benchmarks.md). Agent and contributor rules, including the invariants, are in [AGENTS.md](../AGENTS.md); enforced security controls are documented in [security.md](security.md) and surface details in [cli-and-surfaces.md](cli-and-surfaces.md).

## Shape

One local binary, `homeworky`, runs one job at a time against a job working folder, a bound local profile, and a separate `output/` directory. A job is any long-form deliverable with a brief: homework is the flagship example, and reports, proposals, briefs, white papers and research papers use the same pipeline. The work is pitched at the profile's level, language, and culture, from early grades through PhD-level writing.

```mermaid
flowchart LR
    CLI["CLI"] --> Core["Job runner"]
    Plugin["Agent Plugins 1.1 / skill"] --> CLI
    MCP["MCP server"] --> Core
    App["Local app: CLI, TUI, then GUI"] --> Core
    Prof["Local profile"] --> Core
    Core --> Stages["Stages 1 to 9"]
    Core --> Planner["Quota planner"]
    Planner --> Adapters["Route adapters"]
    Stages --> Adapters
    Stages --> Job["work/ job folder"]
    Stages --> Out["output/ never auto-deleted"]
    Planner --> Ledger["Local usage ledger"]
    Adapters --> Local["Local OpenAI-compatible loopback"]
    Adapters --> Tools["OpenRouter, then opt-in CLIs and keys"]
    Stages --> Retonr["retonr CLI"]
```

homeworky is an engine; plugins, skills, and MCP servers are packaging. The CLI is the reference app surface. The Agent Plugins 1.1 package, the MCP server, and a later TUI or native GUI are thin wrappers over that engine, the same split retonr uses (INV-I01 and INV-I02 in retonr's `docs/invariants.md`). A self-hostable local web app is a maybe-later wave. Build order is recorded in the [roadmap](../ROADMAP.md); remaining surface questions are in [open questions](open-questions.md).

## Job folder and output

Working files and finished documents are kept apart. See [output and retention](output-and-retention.md) and [profiles](profiles.md).

```text
<data-dir>/
  config.json            local endpoint, opt-in routes, spend caps, theme, tone, optional Study Buddy
  profiles/              local profiles; never auto-deleted
  courses/<course-id>/   permanent per-class context libraries (syllabus, textbooks, notes, academic year, prior work); never auto-deleted
  tutor-notes/<profile>/ opt-in learner-approved study tutor notes per class; never auto-deleted
  work/<job-id>/         working files; prune after 180 days by default
    brief/               sources as given (PDF, DOCX, ODT, image, link, text), never edited
    framing-brief.md     course, intent, rubric, format, level, materials, due date, length, implications
    requirements.json    tasks, rubric, format rules, output mode (fill, compose, or both), open gaps
    profile-bind.json    bound profile, effective level provenance, and formatted date
    course-bind.json     optional bound class library snapshot
    research/            books, class sources, concept-notes.md, retrieved-passages.json, web-lookup-status.json, topic docs
    sources.jsonl        one record per source: id, kind, url or citation, retrieved_at, route, excerpt
    transcripts/         user-supplied or authorized lecture transcripts, opt-in
    outline.md
    outline-check.json   every requirement mapped to the outline sections that satisfy it
    perspectives/        short passes from distinct angles before the outline is locked
    draft/               one file per section, component, or form answer, edits-<stage>.json, plus qa-checked-draft.md
    versions/            alternate drafts, provenance.json, and earlier versions kept after a retune
    notes/               readthrough.md, citation-support.json (ALCE + Claim Check Sheet), edit-apply-stats.jsonl, stage-warnings.jsonl, polish-report.json, gap lists
    qa-report.json
    stage-digests.json   SHA-256 input digests gating safe resume reuse
    adaptive-decisions.jsonl  concise adaptive step rationale log (no private reasoning)
    review.json               independent review: verdicts, quoted findings, draft hash, model (when a review ran)
    harness-session.jsonl     parent-linked Pi-style A+ agent harness session tree (when --mode agent runs)
    retune.jsonl         user feedback lines and which stages were rerun
    plan.json            the quota plan for this run
    ledger.jsonl         what each call used, observed after the call
    questions.json       gaps waiting on the user; same file the CLI, GUI, and MCP answer through
    receipt.json         host and model per call, routes used, versions, loops, scores, retonr outcome, refusals, tool limits quoted
    staging/             the post-voice draft before it is written to output/
  output/<job-id>/       finished document, study-guide.md, handoff.md; never auto-deleted
```

The default data directory follows platform conventions, or a path the user names. Nothing in it is uploaded anywhere by homeworky.

## Intake (stage 1)

Intake is about context and framing, not only "do this assignment." The file, photo, or paste the user hands over is a starting point. The agent has to understand the assignment and the bound profile well enough to pitch the rest of the pipeline.

Accepted sources:

- Pasted text or a plain file
- A PDF
- A phone photo or a screenshot of a worksheet, prompt, or board
- A link

In `homeworky-gui`, `crates/homeworky-docs` extracts text, rubric tables, and form fields from `.pdf`, `.docx`, and `.odt` locally in pure Rust and supports opt-in offline `tesseract` OCR for scanned PDFs and images. For handwritten scans and diagrams, `src/vision.rs` (`homeworky intake --vision-model <model>` and the Desktop New Assignment input) transcribes images through strictly loopback OpenAI-compatible vision endpoints (`BillingPool::Local`) while keeping original photos untouched in `brief/`. Local read-aloud (`src/read_aloud.rs`) supports OS speech backends plus opt-in local neural voice synthesis via `piper` ONNX models (`--piper-model <voice.onnx>`), and the optional Study Buddy tutor runs across CLI, Desktop Studio, TUI, and stateless MCP.

From those sources, plus the bound profile and any prior work or class materials the user includes, intake writes a framing brief:

- The course and unit
- What the instructor is actually asking for, and why (the point of the work, not only the prompt wording)
- The rubric
- Formatting rules
- The expected level, compared with the profile
- Prior work or class materials that should shape the draft
- Due date and length
- Anything implied but unstated (genre, audience, required examples, things the class has already covered)

The brief marks each of those as inferred, quoted from the source, or missing. homeworky asks the user only for the gaps it cannot infer. It does not stall the run with questions it can answer from the assignment, the profile, or the attached materials.

The nine ordered stages are defined in `src/lib.rs` (`Stage::Intake` through `Stage::Voice`), and `homeworky stages` prints them.

## Stages

Each stage lists what it reads, what it writes, and the check that lets the next stage start.

| # | Stage | Reads | Writes | Gate to continue |
| --- | --- | --- | --- | --- |
| 1 | Intake | sources (PDF, photo, screenshot, link, or text), bound profile, optional prior materials | `brief/`, `framing-brief.md`, `requirements.json`, `profile-bind.json` | The framing brief is complete enough to start, or the only remaining items are listed questions for the user. Every requirement has an id. Output mode is `fill`, `compose`, or both. |
| 2 | Sources | framing brief, profile, provided readings, optional Nemalo library, authorized transcripts | `research/`, `sources.jsonl`, `transcripts/` | Course readings are represented. Each research document has at least one source record. Claims with no source are marked unsourced. Depth fits the profile. |
| 3 | Outline | requirements, research, profile, perspective notes | `outline.md`, `outline-check.json`, `perspectives/` | Structure is planned after the perspective passes. Every task and format requirement maps to a section or form field. Gaps loop back to stage 2 or 3. |
| 4 | Build | outline, research, profile | `draft/` | Every outline section or field has content, pitched at the profile's level, language, and culture. Length stays inside the requirement's range. |
| 5 | Refine | whole draft | `draft/`, `notes/` | Read-through notes are resolved or turned into gap items. |
| 6 | Loop | gap items | `research/`, `draft/` | No open gap items, or the loop budget is spent and the remainder is listed in the receipt. |
| 7 | QA | draft, requirements, sources, profile, perspective notes | `qa-report.json` | Critique-and-fix loop: every rubric criterion and requirement is `met`, `partly`, or `not met` with evidence. Citation, length, format, header, name, date, and level-plausibility checks pass or are listed. Remaining unanswered items are written as easy questions for the handoff. |
| 8 | Polish | draft | `draft/` | Facts, quotes and citations unchanged by the polish. Checked by diff against the pre-polish text. Obvious stock phrasing is flagged or removed here as an editorial pass, not as a detector score. |
| 9 | Voice | draft, profile, original template if filling | `staging/`, `output/`, `study-guide.md`, `handoff.md`, `receipt.json` | The user rewrites, or retonr runs, then the finished document, the study guide, and the handoff note are written to `output/` and are never auto-deleted. |

Back edges are explicit: stage 3 can send a gap to stage 2, stage 6 returns to stage 2 and stage 5, stage 7 can send a missed requirement to stage 4. A later retune reruns only the affected stages. Each back edge costs plan budget and is capped.

## Sources (stage 2)

Stage 2 is more than web research. It first gathers what the assignment is actually built on, then fans out.

- **Provided readings.** The course book, packet, or other materials the user already has are copied or referenced into `research/` with source records. homeworky does not assume it may fetch a copyrighted book from the network.
- **Optional Nemalo.** If the [Nemalo](https://github.com/blisspixel/nemalo) CLI or MCP server is installed, homeworky may use it to search for a book and to read bounded text from a library the user already controls. The real commands are `nemalo search`, `nemalo evaluate`, and `nemalo content read` (and the matching read-only MCP tools). Acquisition and import stay in Nemalo. A catalog hit is not a promise that a file can be downloaded, and Nemalo itself treats textbook providers as later work. See [sources research](research/2026-12-06-sources-and-transcripts.md). The integration is optional, local, and off until the user enables it.
- **Lectures and videos.** Khan Academy, YouTube, and similar lessons are learned from transcripts or captions, not by downloading the video. homeworky does not scrape those sites or call unofficial caption endpoints. The user pastes or attaches a transcript, or authorizes an official API only where that API actually permits it. The lesson link is kept. This is always opt-in. Terms and API limits are in the same research note, and any helper tool is an [open question](open-questions.md).
- **Further research.** Only after those sources are in place does the pipeline fan out across the user's AI routes, at a depth that fits the profile, with sources kept.

## Multi-perspective reasoning

Before the outline is locked, the planner runs short passes from more than one angle. The default set is the instructor, a critic, and a student at the profile's level. The user can add, remove, or replace personas. Each pass writes a brief note in `perspectives/`. The outline then plans the structure agentically from those notes and the framing brief, and the deterministic checker still requires every task and format rule to be covered.

The same angles can return in the QA critique: what would the instructor mark, what would a critic attack, and is the draft still plausible at the target level. Fixes are applied in a bounded loop, not as an endless rewrite.

## Study guide, handoff note, and retune

`output/<job-id>/` always contains the finished document, a first-class `study-guide.md`, and a short `handoff.md`.

The core function is to get the work done. The study guide and its extras are written after the deliverable and never delay or gate it. The study guide is written at the bound profile's level and in its language. It is there if the person wants a short way to talk about the material, in the spirit of a concise study aid (like CliffNotes or SparkNotes, without affiliation to either). It comes with every job by default, is easy to ignore, and opens with Quick lessons, then the full guide:

- The core ideas
- Key terms
- The main arguments and the main counterarguments
- Questions a teacher might ask in class or on a quiz, each with a short answer
- A quick self-check

Quick lessons is a small feature of the study guide, not a separate wave: a focused brain dump of the key concept, done the way a good tutor would, not a second assignment. It comes with every job by default and is easy to ignore. The finished deliverable does not depend on using it. Each lesson follows a tutor-style shape: the one key concept, why it matters, the usual misconception or slip, a short worked example or instance, and one optional self-explain or check. A tutor insight or likely slip without a source is labeled as judgment. There are exactly two optional sizes, both skippable, both at the profile's level. The 2-minute size is two or three headline lessons: the concept, why it matters, the usual slip, and a short worked example or instance (a couple of lines, not just one), kept inside a roughly 200-280 word listening budget, to read or hear aloud. The 15-minute size is those lessons plus a short why or how per lesson, including a worked example and one or two optional checks, tailored to the work: for math, the one big idea, the common slip, a worked example, and one optional near-transfer check; for an essay, how the argument or thesis works; for a book report, the theme and a key passage. Optional check answers are hidden behind a click-to-show (`<details><summary>Show answer</summary>`). Quick lessons never adds work: no quizzes required, no streaks, no extra assignments. The design is in [Quick lessons design](design/quick-lessons.md). Sources and design choices are also in the [tutoring research](research/2026-12-06-tutoring-quick-lessons.md).

An optional read-aloud mode, `homeworky read`, speaks the study guide. It is local first: the operating system's text-to-speech, with no bundled engine: `say` on macOS, SAPI on Windows, and speech-dispatcher (`spd-say`) on Linux. If none of those is present, homeworky can use an optional local TTS binary the user has already installed. Any cloud TTS is opt-in only, through a route the user enabled, and is never the default. For a check question, the question is read, then a short pause, then the answer. Which local engine to prefer, and whether to add a crate later, is an [open question](open-questions.md). No TTS dependency is added until that is decided.

### Optional Quiz me

`homeworky quiz` (and the same action in the desktop app or a skill or plugin) runs only when the user asks, after the deliverable is written. Quick lessons never requires it. It generates 20 or more questions, or a shorter set for Kindergarten to grade 5, agentically from that job's sources, draft, framing brief, and lessons, mixed types at the profile's level and in its language: recall, why, apply, spot-the-slip, and near-transfer for math. Two modes: a show-all-answers study sheet with click-to-show, and an interactive quiz, one question at a time, that says whether the answer is correct and why, citing a source or labeling tutor judgment. Open answers can receive partial credit, graded on an enabled route, local first. Skip or stop at any time. A short end summary of missed concepts points back to the matching Quick lesson. No streaks. No scores stored beyond the job's `work/` folder. No telemetry. Results stay local.

### Make it fun

Fun is for the optional extras (Quiz me, and Quick lessons where it fits). It is on by default for those extras, with a tone dial (chill, hype, unhinged) plus a plain option. It never delays the deliverable, never adds work, and never gates an answer. Memes and GIFs are made locally by default (caption-on-template from a small bundled, permissively licensed set or user-dropped templates; text and ASCII; CLI animations; local image generation if the user has a model). Fetching GIFs from an online service is an opt-in route only, off by default, because search terms would leave the machine; that falls under the no-telemetry invariant. The tone scales to the profile (goofy for first grade, dry wit for a PhD), stays kind and school-appropriate, and roasts the mistake, never the person. The GUI can add sound and screen effects and retro phosphor green or amber CRT, or a hacker-movie theme, next to excellent light and dark defaults.

The handoff note is the short operator card:

- A two-line summary of the work
- The stance or perspective the document takes, in one or two lines
- Open questions the run could not answer, each with brief context and a quick way to answer (a multiple-choice prompt or a one-line reply)

The user can then send a single line of feedback: "retune to include X", "take this perspective instead", or "answer: ..." to one of those questions. `homeworky retune` maps that line to the stages that have to change, reruns only those, and keeps the previous draft, study guide, and handoff under `work/<job-id>/versions/`. The new finished files replace the copies in `output/`; the old ones remain in `work/`.

## Versions, judging and consolidation

A stage can run as one version or several. The quota planner decides, per stage. Several versions are most useful for stages 2, 4, and 6, where independent attempts differ.

1. Fan out. Each version is written on a distinct route from the same inputs, without seeing the other versions. Seeing them first makes versions converge.
2. Judge. Each version is scored against the rubric on a route that did not write it, preferably another model family. Candidate order is randomized and scoring repeats. Close scores go to pairwise comparison. Reason: judges favor their own output and the first position (see [prior art](research/2026-12-05-prior-art.md), findings 3 and 5).
3. Consolidate. An editor route merges the strongest parts into one version and records, per section, which version each part came from. Facts and citations carry over only if their source record exists.
4. Deterministic checks sit next to every model score: length, required sections, citation presence, format.

With a tight budget the planner gives each stage one version, no judging beyond the QA pass, and one loop.

## Adapter layer

An adapter turns one way of reaching a model into one interface. Sketch, not code:

```rust
trait Route {
    fn id(&self) -> RouteId;
    fn kind(&self) -> RouteKind;          // Cli, ApiKey, OpenRouter, Local
    fn billing(&self) -> Billing;         // Subscription, Metered, Local, Unknown
    fn detect(env: &Env) -> Option<Self>; // read-only probe, no network unless opted in
    fn quota(&self) -> QuotaView;         // may be Unknown
    fn run(&self, call: Call) -> Result<Reply, RouteError>;
}
```

### Detection

`homeworky routes` lists what it found and what it will and will not use. All probes are local and read-only by default.

| Route | Detect | Drive | Quota signal |
| --- | --- | --- | --- |
| Codex CLI | `codex` on PATH | `codex exec` with the prompt on stdin or as an argument; `--json` gives a JSONL event stream; `--ephemeral` skips session files; the default sandbox is read-only. `[V]` | Rate-limit windows appear in some JSONL events. `[S]` Confirm per installed version. |
| Claude Code | `claude` on PATH | `claude -p`; `--output-format json`; exit code non-zero on failure. `[V]` | `rate_limits.five_hour` and `seven_day` are exposed to a status line command, not to `-p` JSON output. `[V]` for the status line, `[S]` for the headless gap. |
| Gemini CLI | `gemini` on PATH | `gemini -p`; `--output-format json` returns `response`, `stats`, `error`; exit codes 0, 1, 42, 53. `[V]` | Token stats in the JSON. No remaining-quota field documented. `[U]` |
| Grok Build | `grok` on PATH | `grok -p "" --output-format json --tools "" --disable-web-search` with prompt piped on stdin (conformance-verified in Wave 2; `--no-auto-update` is not supported on the installed binary). `[V]` | Not documented. `[U]` |
| OpenRouter | key in `OPENROUTER_API_KEY` and the user enabled it | HTTPS API. | `GET /api/v1/key` returns limit, remaining, and an effective budget with reset time. 402 means credit, 403 budget, 429 rate. `[V]` |
| API key (direct) | key in the environment and the user enabled it | Vendor API. | Response headers vary by vendor. `[U]` |
| Local OpenAI-compatible loopback | A configured loopback base URL answers (llama-server, Ollama, vLLM, LM Studio, mistral.rs, and similar) | OpenAI-compatible `/v1/chat/completions` (and `/v1/responses` or `/v1/embeddings` when the server offers them). JSON-schema-constrained output where the server supports it. This is the guaranteed local path. | None needed. Local. `[V]` for llama.cpp, Ollama, and mistral.rs OpenAI-style endpoints; see [agent-plugin research](research/2026-12-06-agent-plugins.md). |

Rules for every adapter:

- Run official binaries as the user. Never read their credential files. Vendor policy for Claude Code limits subscription sign-in to ordinary use of the official tools and forbids intermediating login tokens. `[V]` See [platforms and quota](research/2026-12-05-platforms-and-quota.md).
- Least privilege per call: prompts are piped via stdin (never argv), model IDs are validated, metered API key env vars are scrubbed from child harnesses, and tools are disabled or read-only (`codex --ephemeral --sandbox read-only`, `claude --tools "" --no-session-persistence`, `gemini --approval-mode plan`, `grok --tools "" --disable-web-search`). Exact flags were verified in Wave 2; see [adapter conformance](research/adapter-conformance.md).
- Child environment gets the tool's documented telemetry opt-out where one exists (for example `DISABLE_TELEMETRY=1` for Claude Code `[V]`). Gemini CLI's opt-out is a settings-file value, so homeworky reports its state and does not edit the file. `[V]`
- An API key in the environment is not used unless the user enabled that route. A key silently changes the billing destination (devvy research, `docs/research/subscription-route-readiness.md`).
- Subscription CLIs (Codex, Claude Code, Gemini CLI, Grok Build) are opt-in per vendor and off by default for assignment-class jobs. When the user enables one, homeworky shows that vendor's relevant policy lines once. OpenRouter is the next tier after local, and only with a key the user enabled. See [agent-plugin research](research/2026-12-06-agent-plugins.md) section 4.
- A refusal, block, or policy denial is a logged end state in the receipt. There is no automatic reroute to another vendor or to local, and no rewriting of the prompt to disguise the task or avoid a classifier. The user may pick a different route themselves.
- Every call in the receipt names the host and the model so a refusal or an enforcement event can be traced.
- Text read from the assignment, from web pages, and from other models is untrusted data. Adapters pass it as data, and it never selects tools, routes or files.

## Quota planner

Input: the detected routes with their `QuotaView`, the requirements (length, number of sections, research depth), and the user's caps. Output: `plan.json`, shown to the user before any call that costs quota, with `homeworky plan` as a dry run that calls nothing.

Principles, adopted from devvy's route policy (issue #42, `docs/PLATFORM.md:65-67`, `ROADMAP.md:122` in `pueo-labs/devvy`):

- Record the billing pool for every route. Subscription, metered, local and unknown are different things.
- Unknown quota is shown as unknown, never as unlimited and never as a made-up number.
- Order of use: local first, then subscription windows, then a capped metered route, and only if the user set the cap. No silent paid fallback.
- Reserve the whole run before starting: research, build, loops, QA, polish, and the retonr handoff. Allocate stage budgets from that reservation, so late stages are not starved by early ones.
- Subscription windows are both rolling (for example a five-hour window) and weekly with a fixed reset. `[V]` for Claude Code's two windows in the status-line docs. The planner stores `resets_at` and does not retry before it.
- Advance to another route only on recorded exhaustion evidence, not on a generic error, and never after a refusal or policy block. A refusal is an end state; see the adapter rules above.
- Re-plan after each call from observed usage in `ledger.jsonl`. The first run has no history, so first estimates are labeled estimates.

What the plan decides: which routes each stage may use, how many versions each stage gets, how many loops stages 5 and 6 get, how many judge passes, and when to stop and wait for a reset. A run that cannot afford the next stage stops cleanly with the job folder intact and a `resume` command.

Default share of any single window one job may use: undecided. The planner needs a measured cost per call before a number means anything. `[U]` See open questions.

## Generation quality and level

Stages 2 through 8 take the bound profile as an input, not only the assignment.

- Research depth, examples, vocabulary, and structure should be plausible at the stated level, whether that is early-grade math or PhD writing, and should follow the profile's language and cultural conventions.
- Stock assistant phrasing (empty openers, filler transitions, hollow emphasis) is treated as an editorial defect in build, polish, and QA. homeworky should already be level-matched, natural, and free of the obvious cases before it hands the draft to retonr.
- This is an editorial quality bar. It is not a detector target, not a claim that the text is undetectable, and not a claim that it will pass or fail any classifier. See [non-goals](non-goals.md).
- The wording pass that tunes the draft toward the user's own voice still belongs to retonr. homeworky does not build a style corpus.

## QA pass (stage 7)

Deterministic checks first, model judgment second.

- Citations: every in-text citation resolves to a record in `sources.jsonl`; every record is cited or marked unused; the citation style matches `requirements.json`. Fetching a URL to confirm it exists is off by default and needs the user's opt-in.
- Length: word or page count is inside the range, counted the way the assignment counts.
- Format: required headings, ordering, header, name, date, and required elements are present, in the assignment's format and the profile's locale where the assignment is silent.
- Level: a reviewer who knows the profile's grade or level should find the draft plausible at that level. This is a QA judgment, not a predicted grade.
- Rubric: each criterion is scored by a route that did not write the draft, with a quoted excerpt as evidence. Scores are a proxy for choosing between drafts, not a predicted grade (see [rubrics](research/2026-12-05-rubrics.md)).
- Claims: statements with numbers, dates, or quotes are listed for the person to verify, with the source record beside each.
- Stock phrasing: known assistant residue is listed. A clean result means those patterns were not found, not that the text would pass a detector.

Failures create gap items for stages 4 or 6 and are capped by the plan.

## Adaptive next-step checks and digest-verified resume

Durable job folders and stage artifacts remain the source of truth, without forcing every short question or targeted revision through every stage by rote (`src/adaptive.rs`, `src/checks.rs`):

- **Input-digest-verified reuse:** Each run records `stage-digests.json` (SHA-256 digests of the normalized brief, allowed sources, bound profile, format/task rules, and rubric). On resume, updating only the rubric invalidates QA and delivery while reusing research, outline, and unaffected draft sections with zero duplicate early-stage route calls.
- **Next-step selection:** `choose_next_adaptive_action` picks direct answers for short worksheets, targeted allowed-source passage reads when evidence is missing, single-section repair preserving sound sections verbatim, one focused clarification only when an ambiguity materially changes the answer, subject-appropriate checks, or a clean stop, logging the decision rationale and input digest in `adaptive-decisions.jsonl` (never private reasoning).
- **Subject checks:** Independent pure-Rust checks cover exact rational arithmetic, equation substitution with domain restrictions, units and significant figures, missing table rows, proof assumption/step inspection (flagging missing hypotheses or example-only claims as `[unverified: ...]`), and ALCE passage-level citation support.
- **Stop statuses and partial progress:** Provider refusals, unstructured or mid-stream declines, missing material, material ambiguities, unavailable routes, and partial answers are tracked separately. Mid-stream declines are never treated as verified answers, and independently answerable parts continue inside existing permissions with no silent rerouting.

## Voice, formatted output, and the retonr handoff (stage 9)

Two wording paths, chosen by the user, then a write to `output/`.

1. The slow path. homeworky leaves the polished draft in `staging/` with the QA report. The user reads it and rewrites it in their own voice. This always works and needs nothing else.
2. retonr, at scale. homeworky calls retonr's command line from the staging copy:
   - `retonr inspect` and `retonr lint --format json` run now. Their reports go into the receipt.
   - `retonr -f json rewrite -o <output_path> -- <source>` runs when `retonr` has a qualified runtime (`docs/research/adapter-conformance.md`). Today `retonr 0.1.0` exits 3 as a policy refusal (`no_qualified_artifact`); homeworky records that outcome verbatim with `retonr`'s limits quote and keeps the draft unchanged.
   - homeworky never builds or stores a retonr-style writing profile, and never runs a detector. Further voice and naturalness work belongs in retonr, including any issue filed there for this kind of draft.

After the wording path, homeworky writes the deliverable, `study-guide.md`, and `handoff.md` into `output/<job-id>/` and does not auto-delete them:

- **Fill:** writes `filled-draft.md`, structured `answers.json`, and `original.txt` (from user `source-*.txt` brief files only). In `homeworky-gui`, pure-Rust `homeworky-docs` also fills original `.docx` (`<w:sdt>` / legacy fields) and `.odt` worksheet templates in place on `Export .docx`. See [output and retention](output-and-retention.md).
- **Compose:** writes a clean `deliverable.md` following the assignment's formatting rules, including header, name, and date, plus pure-Rust `.docx` export in `homeworky-gui` or optional sandboxed system `pandoc --sandbox --from=markdown-raw_html` in CLI (`--docx`).

retonr is a light-touch copy editor. It will not rewrite a whole draft into a different voice. If a user wants a full rewrite in their voice, the slow path is the honest one today. The receipt quotes retonr's own statement of what it does and does not do. Source and line numbers: [retonr grounding](research/2026-12-05-retonr-grounding.md). Pin the retonr version, because its machine contract is not frozen until its roadmap 0.6.

## Surfaces: the engine, and packaging

homeworky is an engine. Plugins, skills, and MCP servers are packaging. Every surface calls the same pipeline through the job folder and a stable JSON contract. None of them gets a second copy of the stages.

1. **Agent skill and Agent Plugins 1.1.** One `homeworky-plugin/` directory with root `plugin.json`, `skills/homeworky/SKILL.md`, and `mcp.json`, as specified by Agent Plugins 1.1.0, plus a Claude Code `.claude-plugin/plugin.json` shim and a Cursor `mcp.cursor.json` shim. The skill stays portable (spec frontmatter only), short, and thin: it holds no pipeline logic and no credentials. `skills-ref validate` runs in CI on both `skills/homeworky` and `homeworky-plugin/skills/homeworky`. Details and sources: [agent-plugin research](research/2026-12-06-agent-plugins.md).
2. **MCP server**, pinned to revision `2026-07-28` (`crates/homeworky-mcp` on `rmcp 3.15.0`, isolated in a companion workspace crate so core `homeworky` stays dependency-free). Supports stdio and loopback-only Streamable HTTP (`/mcp` with `Host` and `Origin` validation), mandatory `server/discover`, SEP-2640 `skills/list` + `skills/get` + `resources/read`, and neither `sampling` nor `roots`. Tools are stateless job verbs over the job folder: `plan`, `start`, `status`, `answer`, `resume`, `receipt`, and `quiz`, each with an `outputSchema`. The job folder is the source of truth.
3. **Elicitation and answers.** Interactive hosts use non-secret form-mode elicitation (with JSON Schema `enum` choices when applicable), never for credentials. Every gap is also written to `questions.json`; `homeworky answer` and MCP `answer` operate on the exact same file.
4. **A full local app.** The CLI (`homeworky`), native TUI (`crates/homeworky-tui` on `ratatui`), and pure native cross-platform desktop GUI (`crates/homeworky-gui` on `Slint 1.19.1` with `AccessKit` accessibility and `AboutSlint` royalty-free 2.0 attribution) all share the core engine, with zero webview or Electron. See [GUI spike](research/gui-spike.md) and [CLI and surfaces reference](cli-and-surfaces.md). A self-hostable local web app remains a maybe-later wave; a hosted service is out of scope.

## Design and UX bar

The visual and interaction bar is "exceptionally well made and professional" by December 2026 standards, on every surface that a person looks at, including composed documents, the study guide, the TUI, and the GUI.

- **Typography.** Readable document rendering. Prefer good system fonts, or bundled fonts whose licenses have been checked, before any font is shipped. Font choice is an [open question](open-questions.md).
- **Accessibility.** Keyboard-first use. A screen-reader pass is part of the GUI spike (NVDA, VoiceOver, Orca). Clear empty states and error states. Contrast that holds up in light, dark, and phosphor themes.
- **Themes.** Desktop `homeworky-gui` focuses on restrained **System**, **Light**, and **Dark** themes; retro phosphor green and amber CRT themes live in `homeworky-tui` alongside Dark and Light.
- **Performance.** Fast startup. The GUI and any later local web app stay thin wrappers over the engine.
- **No webview, no Electron** for the first-party app.

The Wave 10 GUI spike evaluated Slint 1.19.1 and iced 0.14.0 ([GUI spike](research/gui-spike.md)) and selected Slint 1.19.1 (`AccessKit` accessibility, Linux `fontconfig-dlopen`, `AboutSlint` royalty-free 2.0 attribution inside the on-demand `About` dialog, and OS system fonts with zero bundled font files).

## Models

Models are chosen by homeworky's own blind evaluation (`homeworky eval`), not by a vendor leaderboard. Writer and judge being different families is a pipeline rule. The first local `$0` multi-family eval (`gemma4:e2b` writer vs `qwen2.5:14b` blind judge) is recorded honestly in [Wave 8 local eval](eval/wave8-local-eval.md); nothing is hard-coded as "the best writer." See also [multi-model survey](research/multi-model-survey.md) and [agent-plugin research](research/2026-12-06-agent-plugins.md).

## Security and privacy notes

The binding invariants (no telemetry, no credential handling, no paid route without a cap, sources kept, no detector or mark claims, a draft for a person to review, never cancel CI) are in [AGENTS.md](../AGENTS.md). This section is the architectural context for them.

- No network access by homeworky itself, other than what the user enabled for OpenRouter, an API route, or opt-in URL checks. The tools it drives have their own network behavior, which the user already accepted by installing and signing in.
- Consumer subscription terms differ on training use. For Claude Code consumer plans the data-usage page says training use is a user setting. `[V]` The receipt records which routes saw the text, so the user can judge that.
- Assignment text and the profile can be private. Local is the guaranteed path: a fixture job must complete against only a loopback OpenAI-compatible server, with no other network. The planner prefers local routes when the user marks a job private, and for assignment-class jobs unless a hosted route was explicitly enabled.
- A run directory holds no API keys and no tokens. The profile file is never copied into `output/` in full; only the name and date that belong on the document appear there.
