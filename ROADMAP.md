# Roadmap

The core function is to get the work done. The deliverable comes first and is never delayed or gated by Quick lessons, Quiz me, fun mode, or read-aloud. Those extras are secondary and come after the draft. Quick lessons is included by default in the study guide so it is there if you want it, and it is easy to ignore. Quiz me runs only when you ask. Fun is on by default for the extras, with a plain option.

Waves, in order. A wave starts when the one before it has its exit evidence. Each stage number refers to the nine stages in the [README](README.md). The quota planner (Wave 3) decides how many versions and loops each stage gets. A bound [profile](docs/profiles.md) pitches every writing stage at the right level, language, and culture. Stage 1 is intake: sources plus a framing brief. Stage 2 gathers the course book, optional Nemalo lookups, authorized lecture transcripts, and further research. Reasoning uses several perspectives, then a critique-and-fix loop. Finished files go to `output/` with a study guide and a handoff note; working files follow the [retention](docs/output-and-retention.md) rules. homeworky is an engine; skills, plugins, and MCP servers are packaging. The local app (CLI, then TUI, then a native GUI) is the first-party surface. A self-hostable local web app is a maybe-later wave. Local is the guaranteed model path. The study guide opens with Quick lessons: a focused brain dump of the key concept, in a 2-minute or 15-minute size, skippable, and never extra homework.

Principles for every wave: no telemetry, no hosted service, no new dependency without a written reason and a decision on the open question, `cargo clippy -D warnings` clean, tests for every fixed defect.

## Wave 0: Foundations (complete)

- Private repo, README, architecture, research notes, non-goals, open questions, Apache-2.0 license.
- Compiling skeleton with zero dependencies that names the nine stages.
- CI on the organization's self-hosted Linux runners: fmt, clippy, test.

Exit: CI is green on the default branch. Met.

## Wave 1: Job folder, intake, and profiles (stage 1) (complete)

- Job working-folder layout, a separate `output/` directory, and a versioned `requirements.json` schema, including output mode (`fill`, `compose`, or both).
- Local profiles: name, dynamic date, grade or level, language, locale and culture, optional course context. `homeworky profile` to list, show, set, and propose an advance. A job binds one profile.
- `homeworky intake`: accepts a text file, pasted text, a text-extractable PDF, or an opted-in link as a starting point. Phone photos, screenshots, and scanned PDFs are stored as sources; reading them waits on the image and OCR open question.
- Write a framing brief: course and unit, what the instructor is actually asking for and why, rubric, formatting rules, expected level, prior work or class materials, due date, length, and implied but unstated requirements. Mark each item inferred, quoted, or missing. Ask the user only for gaps the sources and profile cannot fill.
- Detect fill vs compose. Numbered tasks and requirements. Never guess a missing constraint.
- Retention metadata: default 180 days on `work/`, `output/` and `profiles/` never auto-deleted, `homeworky prune` dry-run by default.
- Deterministic helpers: word and page counting, heading extraction, citation-style detection, header/name/date slots.
- A portable `skills/homeworky/SKILL.md` stub (spec frontmatter only, short body, no pipeline logic) and a CI step that runs the official `skills-ref validate` tool on it, so the skill cannot rot. That validator is a CI tool, not a crate of the homeworky binary.

Exit: Met (`tests/wave1_golden.rs`, `tests/wave1_security_and_cli.rs`, `skills-ref validate` green in CI, zero external dependencies).

## Wave 2: Route detection (read-only) (complete)

- `homeworky routes`: PATH probes for Codex, Claude Code, Gemini CLI and Grok Build (listed, but off by default for assignment-class jobs until the user opts in per vendor); environment keys, used only when enabled; one localhost probe for a configured OpenAI-compatible loopback (llama-server, Ollama, vLLM, LM Studio, mistral.rs, and similar). Local and read-only. OpenRouter is checked only when the user enabled it.
- A conformance test per adapter against the real installed binary: exact flags, JSON shape, exit codes, tools off, telemetry opt-out in the child environment.
- Retonr conformance: pin a retonr snapshot and test `inspect`, `lint --format json`, and the `rewrite` refusal.

Exit: Met (`src/routes.rs`, `src/retonr.rs`, `tests/wave2_routes_and_conformance.rs`, `docs/research/adapter-conformance.md`).

## Wave 3: Quota planner (dry run) (complete)

- `QuotaView` with source, observed time, windows, resets and unknown as a first-class value.
- `homeworky plan`: calls nothing. Shows routes, billing pools, stage budgets, versions and loops per stage, and when it would stop.
- Usage ledger and re-planning from observed cost. Replaces the estimates in the research notes with measured per-route numbers.

Exit: Met (`src/planner.rs`, `tests/wave3_planner_properties.rs`, workspace-wide weekly cap aggregation).

## Wave 4: Sources and research (stage 2) (complete)

- Ingest provided course books and readings into `research/` with source records.
- Optional Nemalo integration: detect a local `nemalo` binary or MCP server, search and evaluate through its official commands, and read bounded text from a library the user controls. Acquisition stays in Nemalo. Off until the user enables it. Pin a Nemalo version and test against it. See [sources research](docs/research/2026-12-06-sources-and-transcripts.md).
- Lecture and video notes only from user-supplied or otherwise authorized transcripts or captions, stored under `transcripts/`, with the lesson link kept. No scraping and no unofficial caption APIs. No new crate until the transcript open question is decided.
- Fan-out research across routes into `research/` and `sources.jsonl`. Depth and reading level follow the bound profile.
- Source records and the unsourced-claim marker. A per-route read-only mode, so research calls cannot write to the user's files.

Exit: Met (`src/sources.rs`, `tests/wave4_sources_and_research.rs`).

## Wave 5: Outline and build (stages 3 and 4) (complete)

- Short perspective passes (default: instructor, critic, student at the profile level) into `perspectives/`.
- Agentic outline from those notes and the framing brief, with `outline-check.json`: every task, format requirement, and form field mapped to a section or answer. Deterministic checker.
- Build per section or field, with one version or several as planned, pitched at the profile's level, language, and culture.
- Judge, consolidate and provenance for multi-version runs (see architecture).

Exit: Met (`src/drafting.rs`, `tests/wave5_outline_and_build.rs`).

## Wave 6: Refine, loop, QA, polish (stages 5 to 8) (complete)

- Read-through notes, gap items, bounded loops back to research.
- Critique-and-fix QA: rubric, framing brief, and the same perspectives, with evidence. Citations, length, format, header, name and date, level plausibility, and known stock phrasing. Unanswered items become easy questions for the handoff. The study guide is drafted here at the profile's level and language, then finalized in Wave 7.
- Polish with a diff guard that blocks changes to facts, quotes and citations, and an editorial pass on obvious stock phrasing. This is not a detector score.
- Back edges and their caps.
- A CI acceptance test: a fixture job completes against only a loopback OpenAI-compatible server, with no other network. Receipts record host and model for each call. A planted refusal is a logged end state with no automatic reroute.

Exit: Met (`src/qa.rs`, `tests/wave6_qa_polish_and_loopback.rs`).

## Wave 7: Voice, formatted output, study guide, handoff, and retune (stage 9) (complete)

- Slow path: `staging/` plus the QA report.
- retonr path: `inspect` and `lint`, plus `rewrite -o <path>` when retonr qualifies a runtime (`docs/research/adapter-conformance.md`). Policy refusals are recorded verbatim and fall back to the slow path.
- Write the finished deliverable to `output/<job-id>/` first, never auto-deleted: a filled copy of the given document, or a clean composed document with header, name, and date. Then, and only then, write a first-class `study-guide.md` and `handoff.md` (two-line summary, stance, open questions with a quick way to answer). The learning extras never delay or gate the deliverable.
- The study guide includes **Quick lessons** (2-minute and 15-minute sizes, tutor-style shape, labeled `[judgment]` insights, click-to-show `<details><summary>Show answer</summary>` answers, deterministic `lint_quick_lessons` guard). See [Quick lessons design](docs/design/quick-lessons.md) and [tutoring research](docs/research/2026-12-06-tutoring-quick-lessons.md).
- Optional `homeworky quiz` generates 20 or more mixed questions (study sheet or interactive mode, tone dial `Plain`/`Chill`/`Hype`/`Unhinged`, zero streaks, results strictly in `work/<job-id>/quiz-session.json`).
- Optional `homeworky read` speaks the study guide locally via OS TTS (`say`, Windows SAPI, `spd-say`) with spoken formula glosses and check pauses.
- `homeworky retune` accepts a one-line reply, reruns only the affected stages with user feedback forwarded, and archives earlier versions under `work/<job-id>/versions/retune-NN/`.
- First compose path writes structured Markdown in `output/` plus optional sandboxed `pandoc --docx` export; Fill mode writes `filled-draft.md`, `answers.json`, and `original.txt`.
- Receipt quotes `retonr`'s limits verbatim.

Exit: Met (`src/deliver.rs`, `src/study_guide.rs`, `src/quiz.rs`, `src/fun.rs`, `src/read_aloud.rs`, `tests/wave7_deliver_lessons_quiz_retune.rs`, plus live local Ollama validation).

## Wave 8: Skill packaging and evaluation (complete)

- Finished `skills/homeworky/SKILL.md` as a thin portable wrapper over the CLI, validated by `skills-ref validate` in CI.
- Built `homeworky eval` held-out multi-level / multi-language AB/BA blind evaluation harness (`src/eval.rs`, `tests/wave8_skill_and_eval.rs`) and ran a live local `$0` multi-family eval (`gemma4:e2b` writer vs `qwen2.5:14b` judge) recorded honestly in [docs/eval/wave8-local-eval.md](docs/eval/wave8-local-eval.md).
- Completed survey of multi-model tools in [docs/research/multi-model-survey.md](docs/research/multi-model-survey.md).

Exit: Met (`docs/eval/wave8-local-eval.md`, `docs/research/multi-model-survey.md`, `tests/wave8_skill_and_eval.rs`).

## Wave 9: MCP server and agent plugin (complete)

- One `homeworky-plugin/` directory in Agent Plugins 1.0 layout (`plugin.json`, `skills/homeworky/SKILL.md`, `mcp.json`), plus Claude Code `.claude-plugin/plugin.json` and Cursor `mcp.cursor.json` shims.
- MCP `2026-07-28` server in separate workspace crate `crates/homeworky-mcp` on `rmcp 3.12.1` (keeping core `homeworky` zero external dependencies): stdio + loopback Streamable HTTP with `Host` and `Origin` validation, mandatory `server/discover`, SEP-2640 `skills/*` and `resources/read`, no sampling or roots, diagnostics strictly on stderr.
- Stateless job verbs over the job folder: `plan`, `start`, `status`, `answer`, `resume`, `receipt`, and `quiz`, each with `outputSchema`, non-secret form elicitation (`enum` choices), per-job concurrency locking, and `questions.json` parity with `homeworky answer`.

Exit: Met (`crates/homeworky-mcp/tests/mcp_conformance.rs`, `homeworky-plugin/`, CI validation).

## Wave 10: Hardening, TUI, and the native GUI (complete)

- Fuzz/stress tests across parsers, intake, sources, and Quick lessons lint (`tests/wave10_hardening_fuzz_and_prune.rs`), plus two full rounds of adversarial bug hunting and security auditing (`tests/security_and_bug_regressions.rs`).
- Enabled `homeworky prune --apply` with symlink-safe boundary enforcement protecting `output/` and `profiles/`.
- Native TUI in `crates/homeworky-tui` (`ratatui 0.30.2`, 5 views, 4 themes, headless `TestBackend` tests).
- Completed Slint-vs-iced spike ([docs/research/gui-spike.md](docs/research/gui-spike.md)) and built pure native cross-platform desktop app `crates/homeworky-gui` on `Slint 1.19.1` (`AccessKit`, Linux `fontconfig-dlopen`, Light/Dark/Phosphor CRT/Amber CRT themes, `AboutSlint` royalty-free 2.0 attribution, zero Electron or webview, headless software-renderer tests, 4 real 1280x800 interface screenshots in `README.md`).

Exit: Met (`tests/wave10_hardening_fuzz_and_prune.rs`, `tests/security_and_bug_regressions.rs`, `crates/homeworky-tui/tests/tui_render.rs`, `crates/homeworky-gui/tests/gui_smoke.rs`, green Linux CI).

## Wave 11: Correctness, retention locking, rubric precedence, and exact quiz grading (complete)

- Removed erroneous `cooldown` on `rust-toolchain` in `.github/dependabot.yml` (issue #7), aligned `.github/workflows/dependency-auto-merge.yml` with security updates, enabled repository auto-merge and Dependabot security updates, and activated the `main` required-checks ruleset (`fmt, clippy, test`).
- Hardened `prune_apply` (`src/retention.rs`, issue #10): requires valid `meta.json` whose `job_id` matches the directory name (preserving legacy/unverified directories), coordinates `pin`, `refresh`, and deletion through per-job locks, and rechecks pin/age eligibility inside the lock before removal.
- Enforced intake source-role separation and order-independent conflict surfacing (`src/intake.rs`, `src/schema.rs`, `src/cli.rs`, issue #11): prior examples (`--example` or labeled prior samples) never override the current assignment rubric, citation style, or word/page bounds; genuinely incomparable current sources surface explicit contradiction gaps.
- Grounded `handoff.md` strictly in observed evidence (`src/deliver.rs`, issue #12): reports actual QA status (including when QA did not run), unresolved citations, checked rubric criteria without grade claims, and worksheet vs essay mode honestly.
- Implemented typed `NumericAnswerContract` and an exact rational `i128` oracle (`src/quiz.rs`, issue #14): rejects multi-value contradictions, honors question-level notation and unit policy, abstains (`AnswerGrade::NeedsReview`) on ambiguous prose, overflow, or mixed locale separators, and aligns structured and displayed outcomes.

Exit: Met (`tests/wave11_correctness_and_boundaries.rs`, green CI on `main`).

## Wave 12: Rich personal profiles and live multi-route execution (complete)

- Expanded local `Profile` and `ProfileBind` (`src/profile.rs`, `src/cli.rs`, `src/intake.rs`, `src/drafting.rs`) with backward-compatible optional personal context (`about_me`), default citation/style guide preference (`style_guide`, used when the assignment is silent while explicit assignment rules always win), and personal writing preferences (`writing_preferences`). Voice-corpus copy-editing and hidden-mark handling stay cleanly delegated to `retonr`, and personal profile notes never leak into `output/`.
- Wired opt-in CLI harness route resolution (`resolve_route_adapter` for `codex`, `claude`, `gemini`, `grok` with strict opt-in enforcement and zero silent fallback), opt-in `--nemalo-root` / `--nemalo-query` research lookups, and `run_full_pipeline_with_progress` (`StageProgress` across Stages 2 through 9).

Exit: Met (`tests/wave12_profiles_and_routes.rs`).

## Wave 13: Modern 2026+ native desktop studio (`crates/homeworky-gui`) (complete)

- Redesigned `homeworky-gui` (pure native Rust + Slint 1.19.1, zero Electron/webview, Windows/macOS/Linux) with restrained monochrome surfaces, subtle hairline borders, one calm semantic accent, refined Light/Dark defaults alongside cohesive Phosphor Green and Amber CRT options, and zero developer/marketing badges in the chrome (`AboutSlint` housed cleanly in an on-demand About dialog).
- Implemented real typographic Markdown rendering (`crates/homeworky-gui/src/markdown.rs` + `ui/markdown.slint`: paper header cards, `H1`/`H2`/`H3`, inline styled paragraphs via `StyledText`, lists, blockquotes, code blocks, tables, dividers, italic notices, and inline click-to-expand `<details>` disclosures) plus Copy Markdown and Open Output Folder actions.
- Added native OS drag-and-drop (`winit` file hover/drop with full-window drop overlay), staged file role toggles (`Assignment` vs `Prior Example`), live background 9-stage drafting via `run_full_pipeline_with_progress`, inline open-question answering (`questions.json`), QA/Sources inspector, one-line Retune, and an in-app Personal Profile & Style Studio.

Exit: Met (`crates/homeworky-gui/src/markdown.rs`, `crates/homeworky-gui/src/workspace.rs`, `crates/homeworky-gui/tests/gui_smoke.rs`, visually audited 1280x800 screenshots).

## Wave 14: Cross-surface qualification pilot (issue #13) and native desktop packaging (complete)

- Executed an offline synthetic local-only qualification pilot (`tests/wave14_qualification_pilot.rs`, `crates/homeworky-gui/tests/gui_smoke.rs`, `crates/homeworky-tui/tests/tui_render.rs`, `crates/homeworky-mcp/tests/mcp_conformance.rs`) tracing start -> clearly labeled draft -> QA/source inspection -> terminal refusal (`auto_rerouted: false`, no fallback) -> interrupted step resume recovery across CLI, native desktop, native TUI, and MCP `2026-07-28`.
- Published [docs/support-matrix.md](docs/support-matrix.md) with per-surface and per-OS/arch support statuses (`shipped`, `preview`, `planned`, `intentionally absent`), concrete evidence links, explicitly labeled untested targets, and operations unavailable by design to MCP/skill clients.
- Added cross-platform native desktop packaging assets (`crates/homeworky-gui/Packager.toml`, `assets/icon.svg`, `assets/icon.png`, and `assets/homeworky.desktop`).

Exit: Met (`docs/support-matrix.md`, `tests/wave14_qualification_pilot.rs`, `crates/homeworky-gui/Packager.toml`, issue #13).

## Wave 15: Pure-Rust document formats, TLS metered routes, and Desktop Studio v2 (core complete; release distribution planned)

Implemented in isolated companion workspace crates (keeping the core `homeworky` engine and CLI strictly zero external dependencies):

- **Pure-Rust document engine (`crates/homeworky-docs`, `unsafe_code = "forbid"`)**: bounded ZIP/XML/PDF safety guards (`24 MiB` file cap, `16 MiB` per-entry / `48 MiB` total stream caps, `512` entry limit, path-traversal checks), DOCX text and rubric-table extraction + `<w:sdt>`/legacy form-field discovery and package-preserving fill-in + pure-Rust `.docx` Markdown export (zero `pandoc` needed), ODT text extraction and ODF-compliant fill-in (preserving uncompressed `mimetype` at entry 0), pure-Rust PDF text + `AcroForm` extraction with honest `ScannedOrImageOnly` classification, and strictly local opt-in `tesseract` CLI OCR bridge (`tests/docs_roundtrip_and_security.rs`).
- **Isolated HTTPS/TLS metered route crate (`crates/homeworky-routes`, `unsafe_code = "forbid"`)**: direct `ureq 3.6` + `rustls` HTTPS execution for explicitly opted-in metered providers (`openrouter`, `openai-api`, `anthropic-api`, `gemini-api`, `xai-api`) with mandatory positive per-run and per-week USD spend caps, known integer-cent pricing enforcement, `max_redirects(0)`, environment-only API keys scrubbed from all errors, zero silent fallback, and `lint_quick_lessons`-guarded optional study-guide enrichment (`tests/metered_routes_security.rs`).
- **Desktop Studio v2 (`crates/homeworky-gui`)**: wired `homeworky-docs` into drag-and-drop and native OS `Browse Files...` dialog (`rfd`, pure-Rust `xdg-portal` on Linux), three-role file staging (`Assignment` / `Reading` indexed into Stage 2 `sources.jsonl` / `Prior Example`), optional offline `tesseract` OCR toggle, `1/2 Versions` and `1/2 Loops` controls, one-click pure-Rust `Export .docx` (filling original `.docx`/`.odt` worksheet templates in Fill mode or composing `.docx` in Compose mode), sidebar search filter, retention `Pin` toggle, cited sources and receipt audit trail in `Handoff & QA`, keyboard shortcuts (`Ctrl+N`, `Ctrl+1..4`, `Escape`), persisted UI theme and Quiz tone shared with `homeworky-tui`, post-delivery lint-guarded study-guide enrichment, in-app Local Endpoint + USD Spend Cap controls with policy-confirmation opt-in route toggles, and embedded native OS window icon (`crates/homeworky-gui/tests/gui_smoke.rs`, `crates/homeworky-gui/tests/gui_callbacks.rs`; `83.10%` measured workspace line coverage).

Remaining Wave 15 distribution items (require code-signing credentials or live assistive-tech QA):

- Signed and notarized multi-OS installers (`.msi`/NSIS `.exe`, macOS `.app`/`.dmg`, Linux `.AppImage`/`.deb`) and live NVDA / VoiceOver / Orca screen-reader and CJK IME passes.

## Wave 16 (maybe later): self-hostable local web app

An optional web app the user can run themselves, still local and privacy-first: no homeworky-operated host, no account system, no telemetry. Same engine, same job folder, same receipts. This wave is not scheduled until the native surfaces are solid. A hosted service remains a non-goal.

## Wave 17: Live multi-model pipeline hardening (complete)

- Added `<think>`/`<thought>` reasoning-tag stripping and OpenAI array-content parsing (`src/routes.rs`, `crates/homeworky-routes`), deterministic Stage 7 QA fix acceptance gates (`should_accept_qa_fix`), placeholder header-slot filtering (`## Name: [Your Name]`, `## Date: [Date]`), improved rubric evidence matching, abbreviation-safe claim splitting, exact cited-vs-stored counts in `handoff.md`, and a 5-frame Windows desktop icon (`assets/icon.ico`).
- Recorded live local `$0` evaluation measurements in [docs/eval/wave17-local-eval.md](docs/eval/wave17-local-eval.md).

Exit: Met (`docs/eval/wave17-local-eval.md`, green CI on `main`).

## Wave 18: Free-text Level field and effective-level transparency (complete)

- Replaced the closed level gate with a free-text Unicode Level field (`src/profile.rs`, `src/intake.rs`, `crates/homeworky-gui`, `crates/homeworky-tui`, issue #16) preserving original wording (`"5th grader"`, `"PhD"`, `"first-year apprentice"`, multilingual labels, or blank/unspecified with zero silent Grade 10 fallback).
- Added explicit precedence between saved profile default, assignment-stated level, and per-job override (`--level`), moved free-text profile fields into bounded `<profile_context_data>` user blocks, and added `RouteContextDisclosure`.

Exit: Met (`tests/wave18_free_text_level.rs`, issue #16 closed).

## Wave 19: Section/lexical passage retrieval, web-evidence boundary, and ALCE claim verification (complete)

- Added zero-dependency SHA-256 digests and section/paragraph passage indexing (`src/passages.rs`, issue #18), relevance-ranked bounded passage delivery logged to `research/retrieved-passages.json` and `versions/provenance.json`, `SourceKind::SavedWebEvidence` and host-allowlisted `SourceKind::AuthorizedWebFetch` (`WebFetchPolicy`, off by default), and deterministic ALCE citation-support verification (`notes/citation-support.json`).

Exit: Met (`tests/wave19_passages_and_alce.rs`, issue #18 closed).

## Wave 20: Typed source-to-action authority boundary qualification (complete)

- Formalized typed provenance roles (`ArtifactRole`) and trusted `ExecutionAuthorization` checks (`src/authority.rs`, `src/deliver.rs`, `docs/security.md`, issue #15) ensuring user-approved assignments govern deliverable constraints and quoted readings inform cited facts, while neither nor OCR/prior-example/derived intermediates can authorize routes, network scope, budget changes, profile mutations, tool launches, or submission; rechecks route authorization on restart/resume.

Exit: Met (`tests/wave20_authority_boundary.rs`, issue #15 closed).

## Wave 21: Adaptive next-step drafting, input-digest reuse, subject checks, and stop statuses (complete)

- Added `StageDigestManifest` (`stage-digests.json`) proving SHA-256 input consistency before stage reuse on resume, `choose_next_adaptive_action` and `run_targeted_section_repair_pass` (`adaptive-decisions.jsonl`), `evaluate_clarification_need`, independent subject checks (`src/checks.rs`: exact arithmetic, equation/domain verification, units and significant figures, proof skeleton inspection, missing-table detection), and structured `StopStatus` handling preserving independently answerable parts without silent switching (`src/adaptive.rs`, `src/deliver.rs`, issue #17).

Exit: Met (`tests/wave21_adaptive_and_checks.rs`, issue #17 closed).

## Wave 22: System/Light/Dark Desktop Studio and cross-surface Wave 18-21 parity (complete)

- Added `homeworky check`, `homeworky research --saved-web`, and shared citation-support / stage-digest / adaptive-decision reporting across CLI `status`, Desktop `Handoff & QA`, TUI Dashboard, and MCP `status`.
- Upgraded `homeworky-gui` to **System | Light | Dark** themes with OS appearance detection, upgraded `MarkdownView` to render arbitrary-column Markdown tables, refreshed the 2x3 Light/Dark screenshot showcase in `README.md`, and clarified the responsibility and AS-IS disclaimers in `README.md` and `docs/why.md`.

Exit: Met (`tests/wave22_surface_parity.rs`, green CI on `main`).

## Wave 23: A+ Student agentic workflow and 2026 Kindergarten-through-PhD examples & evals (complete)

- Encoded the 7-step A+ student workflow across 8 automatically classified assignment archetypes (`src/student_workflow.rs`, [docs/design/a-plus-student-workflow.md](docs/design/a-plus-student-workflow.md)): `DecodeTask`, study-first `StudyAndDigest` (`research/concept-notes.md`), scaled `ScratchpadOrPlan`, `DraftInRegister`, `IndependentSelfCheck` (including multilingual `verify_multiple_choice_answer`), `TargetedRepair`, and `FinalPolishAndDeliver`, exposed via `homeworky workflow <job-id> [--write-notes] [--json]`.
- Added 10 runnable 2026 examples in [examples/](examples/README.md) spanning Kindergarten through PhD in 4 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`) across worksheets, multiple choice, math/algebra, science labs, formal proofs, coding/algorithms, and PhD literature reviews, wired into `homeworky eval --suite k-to-phd`.

Exit: Met (`tests/wave23_student_workflow_and_evals.rs`, green CI on `main`).

## Wave 24: Local per-class context library across assignments (complete)

- Added permanent, prune-protected `<data-dir>/courses/<course-id>/` storage (`src/courses.rs`, `src/paths.rs`, `src/retention.rs`, `src/cli.rs`, `crates/homeworky-gui`) for syllabi, textbooks, lecture notes, formula sheets, and remembered prior-assignment continuity across assignments (`homeworky course list|create|show|add-doc|attach|remember`, `homeworky intake --course <id>`, GUI Class Context chips and Handoff badges) with strict cross-class isolation, SHA-256 deduplication, and current-assignment rubric precedence.

Exit: Met (`tests/wave24_course_context_library.rs`, green CI on `main`).

## Wave 25: Live local K-to-PhD eval refinements, 3-OS native CI, and release packaging (complete)

- Ran live `$0` local Ollama evaluations across Kindergarten Fill worksheets, Grade 10 Chemistry lab + MCQ with attached `chem-201` class library, French Terminale Maths/NSI, and Japanese Koukou-2 Math/Info assignments, uncovering and fixing four real pipeline defects: multi-line task/sub-bullet/MCQ-choice extraction (`src/helpers.rs`), multilingual and STEM `detect_output_mode` cues, Fill-mode student-response drafting/QA prompts plus deterministic blank-worksheet / Answer Key regression guards (`src/drafting.rs`, `src/qa.rs`), and accurate per-task `answers.json` extraction with duplicate H1 removal (`src/deliver.rs`).
- Added native Windows x64 (`pueo-windows`) and macOS ARM64 (`pueo-macos`) CI verification alongside Linux x64 (`pueo-linux`) in `.github/workflows/ci.yml` plus self-hosted 3-OS release packaging in `.github/workflows/release.yml`, and published before/after local eval evidence in [docs/eval/wave25-k-to-phd-local-eval.md](docs/eval/wave25-k-to-phd-local-eval.md).

Exit: Met (`tests/wave25_live_eval_refinements.rs`, `docs/eval/wave25-k-to-phd-local-eval.md`, 3-OS self-hosted CI green on `main`).

## Not scheduled

A hosted service, a detector, any telemetry, or a webview/Electron app. See [non-goals](docs/non-goals.md). Image-only PDF worksheets as a fill target, and intake from photos or screenshots, stay out of scope until the image and OCR question is decided.
