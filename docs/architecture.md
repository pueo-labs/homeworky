# Architecture

Design only. The code is a skeleton (`src/lib.rs` names the stages). Everything below is the plan the roadmap builds, and sketches are marked as such. Facts about outside tools carry the evidence tags from the [research README](research/README.md).

## Shape

One local binary, `homeworky`, runs one job at a time against a job workspace folder. A job is any long-form deliverable with a brief: homework is the flagship example, and reports, proposals, briefs, white papers and research papers use the same pipeline.

```mermaid
flowchart LR
    CLI["CLI"] --> Core["Job runner"]
    Skill["Agent skill"] --> CLI
    Core --> Stages["Stages 1 to 9"]
    Core --> Planner["Quota planner"]
    Planner --> Adapters["Route adapters"]
    Stages --> Adapters
    Stages --> Job["Job folder on disk"]
    Planner --> Ledger["Local usage ledger"]
    Adapters --> Tools["Official CLIs, API keys, OpenRouter, local models"]
    Stages --> Retonr["retonr CLI"]
```

The CLI is the reference surface. The skill is a thin wrapper over it, the same split retonr uses (INV-I02 in retonr's `docs/invariants.md`).

## Job folder

One folder per job, created by stage 1, plain files only, no database.

```text
<job>/
  brief/            assignment, rubric, formatting rules as given (never edited)
  requirements.json numbered tasks, rubric criteria, format rules, length, citation style
  research/         many documents, one topic each; each lists its sources
  sources.jsonl     one record per source: id, url or citation, retrieved_at, route, excerpt
  outline.md
  outline-check.json   every requirement mapped to the outline sections that satisfy it
  draft/            one file per section or component
  versions/         alternate drafts when the plan asks for several, with scores
  notes/            read-through findings and gap lists
  qa-report.json
  final/            the draft handed to the user, plus retonr's report if it ran
  plan.json         the quota plan for this run
  ledger.jsonl      what each call used, observed after the call
  receipt.json      routes used, versions, loops, scores, retonr outcome, tool limits quoted
```

The default location is under the user's data directory or a path they name. Nothing in it is uploaded anywhere by homeworky.

## Stages

Each stage lists what it reads, what it writes, and the check that lets the next stage start.

| # | Stage | Reads | Writes | Gate to continue |
| --- | --- | --- | --- | --- |
| 1 | Ingest | files or text the user supplies | `brief/`, `requirements.json` | Every requirement has an id. Ambiguous items are listed for the user, not guessed. |
| 2 | Research | `requirements.json`, user notes and sources | `research/`, `sources.jsonl` | Each research document has at least one source record. Claims with no source are marked unsourced. |
| 3 | Outline | requirements, research | `outline.md`, `outline-check.json` | Deterministic check: every task and every format requirement maps to a section. Gaps loop back to stage 2 or 3. |
| 4 | Build | outline, research | `draft/` | Every outline section has text. Length stays inside the requirement's range. |
| 5 | Refine | whole draft | `draft/`, `notes/` | Read-through notes are resolved or turned into gap items. |
| 6 | Loop | gap items | `research/`, `draft/` | No open gap items, or the loop budget is spent and the remainder is listed in the receipt. |
| 7 | QA | draft, requirements, sources | `qa-report.json` | Every rubric criterion and requirement is `met`, `partly`, or `not met` with evidence. Citation, length and format checks pass or are listed. |
| 8 | Polish | draft | `draft/` | Facts, quotes and citations unchanged by the polish. Checked by diff against the pre-polish text. |
| 9 | Voice | draft | `final/`, `receipt.json` | Either the user takes the draft to rewrite, or retonr runs and its report is stored. |

Back edges are explicit: stage 3 can send a gap to stage 2, stage 6 returns to stage 2 and stage 5, stage 7 can send a missed requirement to stage 4. Each back edge costs plan budget and is capped.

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
| Grok Build | `grok` on PATH | `grok -p` or `--prompt-file`; `--output-format json`; headless mode does not read piped stdin as the prompt; `--no-auto-update` for scripts. `[V]` | Not documented. `[U]` |
| OpenRouter | key in `OPENROUTER_API_KEY` and the user enabled it | HTTPS API. | `GET /api/v1/key` returns limit, remaining, and an effective budget with reset time. 402 means credit, 403 budget, 429 rate. `[V]` |
| API key (direct) | key in the environment and the user enabled it | Vendor API. | Response headers vary by vendor. `[U]` |
| Ollama | `GET http://localhost:11434/api/tags` answers | Local HTTP API. | None needed. Local. `[V]` for the endpoint. |
| llama.cpp server | `GET /health` answers on a configured local port | OpenAI-compatible `/v1/chat/completions`. `[V]` | None needed. Local. |

Rules for every adapter:

- Run official binaries as the user. Never read their credential files. Vendor policy for Claude Code limits subscription sign-in to ordinary use of the official tools and forbids intermediating login tokens. `[V]` See [platforms and quota](research/2026-12-05-platforms-and-quota.md).
- Least privilege per call: no file-write or shell tools for drafting calls where the CLI lets us turn them off. The exact flags are pinned by a conformance test against the installed binary in Wave 2, because the flags above come from docs, not from a local run.
- Child environment gets the tool's documented telemetry opt-out where one exists (for example `DISABLE_TELEMETRY=1` for Claude Code `[V]`). Gemini CLI's opt-out is a settings-file value, so homeworky reports its state and does not edit the file. `[V]`
- An API key in the environment is not used unless the user enabled that route. A key silently changes the billing destination (devvy research, `docs/research/subscription-route-readiness.md`).
- Text read from the assignment, from web pages, and from other models is untrusted data. Adapters pass it as data, and it never selects tools, routes or files.

## Quota planner

Input: the detected routes with their `QuotaView`, the requirements (length, number of sections, research depth), and the user's caps. Output: `plan.json`, shown to the user before any call that costs quota, with `homeworky plan` as a dry run that calls nothing.

Principles, adopted from devvy's route policy (issue #42, `docs/PLATFORM.md:65-67`, `ROADMAP.md:122` in `pueo-labs/devvy`):

- Record the billing pool for every route. Subscription, metered, local and unknown are different things.
- Unknown quota is shown as unknown, never as unlimited and never as a made-up number.
- Order of use: local first, then subscription windows, then a capped metered route, and only if the user set the cap. No silent paid fallback.
- Reserve the whole run before starting: research, build, loops, QA, polish, and the retonr handoff. Allocate stage budgets from that reservation, so late stages are not starved by early ones.
- Subscription windows are both rolling (for example a five-hour window) and weekly with a fixed reset. `[V]` for Claude Code's two windows in the status-line docs. The planner stores `resets_at` and does not retry before it.
- Advance to another route only on recorded exhaustion evidence, not on a generic error.
- Re-plan after each call from observed usage in `ledger.jsonl`. The first run has no history, so first estimates are labeled estimates.

What the plan decides: which routes each stage may use, how many versions each stage gets, how many loops stages 5 and 6 get, how many judge passes, and when to stop and wait for a reset. A run that cannot afford the next stage stops cleanly with the job folder intact and a `resume` command.

Default share of any single window one job may use: undecided. The planner needs a measured cost per call before a number means anything. `[U]` See open questions.

## QA pass (stage 7)

Deterministic checks first, model judgment second.

- Citations: every in-text citation resolves to a record in `sources.jsonl`; every record is cited or marked unused; the citation style matches `requirements.json`. Fetching a URL to confirm it exists is off by default and needs the user's opt-in.
- Length: word or page count is inside the range, counted the way the assignment counts.
- Format: required headings, ordering, and required elements are present.
- Rubric: each criterion is scored by a route that did not write the draft, with a quoted excerpt as evidence. Scores are a proxy for choosing between drafts, not a predicted grade (see [rubrics](research/2026-12-05-rubrics.md)).
- Claims: statements with numbers, dates, or quotes are listed for the person to verify, with the source record beside each.

Failures create gap items for stages 4 or 6 and are capped by the plan.

## Voice and the retonr handoff (stage 9)

Two paths, chosen by the user.

1. The slow path. homeworky stores the draft in `final/` with the QA report and stops. The user reads it and rewrites it in their own voice. This always works and needs nothing else.
2. retonr, at scale. homeworky calls retonr's command line from the `final/` copy:
   - `retonr inspect` and `retonr lint --format json` run now. Their reports go into the receipt.
   - `retonr rewrite --profile NAME` runs when retonr has a qualified runtime. Today it exits 3 as a policy refusal. homeworky stores that outcome and keeps the draft unchanged.
   - homeworky never edits wording itself for voice, never builds or stores a style profile, and never runs a detector.

retonr is a light-touch copy editor. It will not rewrite a whole draft into a different voice. If a user wants a full rewrite in their voice, the slow path is the honest one today. The receipt quotes retonr's own statement of what it does and does not do. Source and line numbers: [retonr grounding](research/2026-12-05-retonr-grounding.md). Pin the retonr version, because its machine contract is not frozen until its roadmap 0.6.

## Skill packaging

The same plan can ship as an agent skill in the Agent Skills format (`SKILL.md` with `name` and `description`, optional `scripts/`, `references/`, `assets/`). `[V]` See [skill packaging](research/2026-12-05-skill-packaging.md).

- `skills/homeworky/SKILL.md` tells the host agent when to use it and the order: `homeworky routes`, `homeworky plan`, show the plan, get a yes, `homeworky run`, report the receipt.
- The skill holds no pipeline logic and no credentials. It calls the CLI, so there is one implementation. Retonr's own plan uses the same thin-skill rule.
- A skill-only fallback exists for hosts with no installed binary: the SKILL.md carries the stage list, the job-folder layout, and a budget card the host agent fills in by hand. This path has no quota detection. It is a checklist, not the tool.

## Security and privacy notes

- No network access by homeworky itself, other than what the user enabled for OpenRouter, an API route, or opt-in URL checks. The tools it drives have their own network behavior, which the user already accepted by installing and signing in.
- Consumer subscription terms differ on training use. For Claude Code consumer plans the data-usage page says training use is a user setting. `[V]` The receipt records which routes saw the text, so the user can judge that.
- Assignment text can be private. The planner prefers local routes for it when the user marks it private.
- A run directory holds no API keys and no tokens.
