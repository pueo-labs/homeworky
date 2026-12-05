# Grounding: retonr and devvy

Grounding brief, read live on 2026-12-05 (Pacific time).

## retonr

Project: `blisspixel/retonr` at `426d732` (main, committed 2026-12-05 05:04 PT). Public. Apache-2.0 (`readme.md` License section). `[V]`

pueo-labs/retonr does not exist. The repository lives under `blisspixel`. `[V]`

### What it is, in its own words

> "Retonr is a local-first copy editor for AI-assisted and rough drafts." (`readme.md:5`)

> "Retonr is a light-touch pass, not a rewriter. It makes slight, subtle refinements that change a small fraction of the text and leave the rest exactly as written." (`readme.md:11-13`)

> "Generation proposes. Retonr validates, selects, or abstains. The user remains the final editor." (`readme.md:25-26`)

> "Retonr does not target detectors, does not market or offer watermark removal, and does not claim any detection result." (`readme.md:30-32`)

### Goals and boundaries

- Local-first, offline after setup, no content telemetry. `docs/invariants.md` INV-E01 and `docs/governance/editorial-sovereignty.md`.
- The user is the final editor (INV-P01). Fidelity dominates style (INV-P02). Unsupported means unsupported (INV-P03).
- Agent integrations are thin and least privileged, with no duplicated product logic (INV-I02, `docs/invariants.md`).
- Not a detector tool: "Detector scores used as a live candidate-selection objective" is on the list of things the product must not contain (`docs/governance/editorial-sovereignty.md`, Architectural consequences).
- Initial users include "Researchers and educators working outside high-stakes assessment workflows" (`docs/product.md:41`). High-stakes professional uses are not initial target claims (`docs/product.md:45`).
- Its own misuse list names "academic misconduct" next to impersonation and spam (`docs/security.md:604-606`).
- It "does not act as a transparent provider gateway and does not store provider credentials or make an upstream inference request" in 1.0 (`docs/interfaces.md`, Compatibility adapter and gateway boundary).

### Current state versus plan

- Implemented now: `check` (validate a caller-supplied candidate against a source), `lint`, `inspect`, `doctor`, `model` administration, an experimental read-only `tui`, `links clean`. Source: `readme.md:93-154` and `docs/current-state.md`. `[V]`
- `rewrite` "refuses unless a qualified local artifact is selected, and it does not start a runtime" (`readme.md:134-135`). Without one it exits 3 as a policy refusal and writes no output (`docs/current-state.md`, rewrite paragraph near line 947). "No model and runtime combination is qualified" (`readme.md:73`). `[V]`
- The next retonr checkpoint is "one qualified, clean-install Linux plain-text rewrite that repeats offline" (`readme.md:81-83`). Issue #134 says wave 10 is the next qualification. `[V]`
- Planned: `retonr rewrite draft.txt --profile personal` (`docs/interfaces.md`, CLI text entry), profiles (roadmap 0.3), `retonr mcp serve --transport stdio` and an Agent Skill (roadmap 0.6, `docs/roadmap.md:566-621`; `docs/interfaces.md`, Agent and MCP use). `[V]`
- There is no installer. Development snapshots are unsigned prereleases (`readme.md:178-184`). The newest at read time is `snapshot-2026-12-05.1`. `[V]`

### Interface homeworky uses

Commands and exit codes, from `readme.md:97-110` and `docs/current-state.md`:

| Call | Use in homeworky | Notes |
| --- | --- | --- |
| `retonr inspect FILE` | Handoff: record the pre-edit inventory (invisible characters, links). | Read-only. |
| `retonr lint FILE --format json` | Handoff: list assistant residue in the consolidated draft. `--fail-on-findings` exits 3. | A clean result "does not mean the text has no assistant residue" (`readme.md:131-133`). |
| `retonr rewrite FILE --profile NAME` | Handoff, once retonr qualifies a runtime. | Planned form. Today it exits 3 with a policy refusal. homeworky records that outcome verbatim and keeps the pre-handoff draft. |
| `retonr check SOURCE CANDIDATE --format json -o OUT` | Optional: validate a candidate edit someone else produced. | `check` accepts only `touch-up` changes: punctuation and capitalization (`readme.md:117-125`). |
| `--format json` or `RETONR_FORMAT=json` | Machine-readable reports. | "Structured JSON is versioned and stable for its declared range" (`docs/interfaces.md`). The CLI machine contract is not frozen until roadmap 0.6, so homeworky pins a retonr version and tests against it. |

Exit codes seen in the docs: 3 for an abstention under `--fail-on-abstain`, a lint finding under `--fail-on-findings`, and the `rewrite` policy refusal; 4 for a limit; 1 for a non-UTF-8 input. `[V]` (`docs/current-state.md`, near lines 677, 947, 998, 1055). The full list is `[U]` until homeworky's conformance test exists.

### What belongs to retonr, not homeworky

Voice matching, style profiles, de-slop wording, mark handling, fidelity gating, and the user's writing evidence. homeworky never edits wording itself after consolidation, never trains or stores a style profile, and never runs a detector.

### Open questions the retonr docs leave open

- Which interface homeworky should prefer once it exists: subprocess CLI now, MCP stdio after roadmap 0.6. The CLI is "the reference product surface" (INV-I01).
- Whether retonr wants an "assignment-like" use as a supported workflow, given `docs/product.md:41` and `docs/security.md:604-606`. This is a question for the owner, not a retonr bug.

### Open and closed issues read

Open: #134 (execution order, wave 10 next), #135 (paste, light pass, copy; "Out of scope: Watermark removal, detector scores"), #136 (bounded PPTX). Closed items touching homeworky's contract: #133 (light-touch edits are not mark removal), #132 (provider ledger), #122 (runtime capability records), #113 (JSON error shape) and #172 (non-UTF-8 input is exit 1, not a usage error). All 40 issues in the tracker were listed; the ones above were read in full. `[V]`

## devvy

Project: `pueo-labs/devvy` at `5abbb9b` (main, 2026-12-05 10:31 PT). Private. `[V]`

devvy is "Quality-first, conversational development orchestration", a Rust workspace for coding work. It already has quota and subscription budgeting, in design and partly in code:

- Issue #42: "Route policy: quota-first coordination route with a steward-pre-authorized, budget-capped paid continuation". Open. It proposes a versioned route ladder with per-rung limits, advancing only on recorded exhaustion evidence, and inert paid rungs until a hosted ceiling is set.
- `docs/PLATFORM.md:65-67`: routes record authentication mode, billing pool, shared quota group and overage setting; exhaustion checkpoints or blocks, and must not activate paid credentials without authorization.
- `ROADMAP.md:122`: "Wait or checkpoint at exhaustion and recheck eligibility at reset. No silent paid fallback."
- Related open issues: #47 (routes and reliable quota telemetry), #274 (approved API budget pool), #278 (typed refusals and parsed resets), #277 (OpenRouter key limit as outer cap), #279, #280, #344 (quota-aware clean handoff), #347 (capacity order: local first, quota second, capped paid last).
- Adapter research: `docs/research/subscription-route-readiness.md` (observed 2026-10-08) found Codex and Grok completed public prompts through native account sign-in, one Claude Code login was blocked by weekly quota, and that an API key in the environment silently changes the billing destination. Its recommendation: do not extract OAuth credentials into a proxy.

### Decision: reuse the approach, not the code

homeworky adopts devvy's quota principles (record billing pool, unknown stays unknown, no silent paid fallback, reserve the whole task, advance on evidence) and cites them. It does not depend on devvy crates. devvy is a private coding orchestrator with a large surface. homeworky should stay a small standalone binary. If devvy later publishes a route and quota crate, homeworky can adopt it (open question 6).

## Not read

devvy source under `crates/`; retonr crate source beyond the docs; retonr's `docs/research/` notes except where cited; retonr's fuzz and eval suites.
