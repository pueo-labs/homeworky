# Changelog

All notable changes to `homeworky` are documented in this file.

## [Unreleased]

Waves 11 through 16: correctness hardening, rich personal profiles, modern native Desktop Studio, cross-surface qualification pilot, pure-Rust document engine, isolated HTTPS/TLS metered routes, and daily-driver polish.

### Added

- **Pure-Rust document engine (`crates/homeworky-docs`, `unsafe_code = "forbid"`)**: bounded ZIP/XML/PDF safety guards, `.docx` text + rubric-table extraction, `<w:sdt>`/legacy form-field fill-in, pure-Rust Markdown-to-`.docx` export (zero `pandoc` needed), `.odt` extraction and ODF-compliant fill-in (preserving uncompressed `mimetype` at entry 0), `.pdf` text/`AcroForm` extraction with honest `ScannedOrImageOnly` classification, and an opt-in local `tesseract` CLI OCR bridge.
- **Isolated HTTPS/TLS metered route crate (`crates/homeworky-routes`, `unsafe_code = "forbid"`)**: direct `ureq 3.6` + `rustls` execution for explicitly opted-in metered routes (`openrouter`, `openai-api`, `anthropic-api`, `gemini-api`, `xai-api`) enforcing positive per-run and per-week USD spend caps, known integer-cent pricing, `max_redirects(0)`, scrubbed env-only keys, zero silent fallback, and `lint_quick_lessons`-guarded study-guide tutor enrichment.
- **Modern native Desktop Studio (`crates/homeworky-gui`, Slint 1.19.1)**: restrained neutral Light/Dark defaults alongside Phosphor Green and Amber CRT themes (persisted in `config.json` alongside Quiz tone and shared with `homeworky-tui`), structured Markdown rendering (`StyledText`, paper headers, tables, inline `<details>` disclosures), OS-wide drag-and-drop plus native OS `Browse Files...` dialog (`rfd` with pure-Rust `xdg-portal` on Linux), three-role file staging (`Assignment`, `Reading` indexed into Stage 2 `sources.jsonl`, and `Prior Example`), optional offline `tesseract` OCR toggle, `1/2 Versions` and `1/2 Loops` depth toggles, live 9-stage background drafting progress with post-delivery lint-guarded study-guide tutor enrichment, Personal Profile & Style Studio, one-click pure-Rust `Export .docx` (filling original `.docx`/`.odt` templates in Fill mode or composing `.docx` in Compose mode), sidebar assignment filter, job `Pin` protection, cited sources and receipt audit trail in `Handoff & QA`, keyboard shortcuts (`Ctrl+N`, `Ctrl+1..4`, `Escape`), in-app local endpoint and USD spend-cap settings with policy-gated opt-in route toggles, embedded native window icon, and cross-platform packaging assets (`Packager.toml`, icons, `.desktop`).
- **Rich personal profiles and live CLI routes (`src/profile.rs`, `src/routes.rs`, `src/deliver.rs`)**: optional `about_me`, `style_guide` (explicit assignment rules always win), and `writing_preferences`; opt-in CLI harness resolution (`codex`, `claude`, `gemini`, `grok`); `--nemalo-root`/`--nemalo-query`; `run_full_pipeline_with_progress`; and optional persisted `ui_theme` and `fun_tone` preferences in `config.json`.
- **Cross-surface qualification pilot and support matrix (`docs/support-matrix.md`, `tests/wave14_qualification_pilot.rs`)**: verified start -> clearly labeled draft -> QA/source inspection -> terminal refusal (`auto_rerouted: false`) -> resume recovery across CLI, Desktop, TUI, and MCP `2026-07-28`.

### Fixed and Hardened

- **Retention identity and locking (`src/retention.rs`, issue #10)**: `prune_apply` verifies `meta.json` identity against directory names, coordinates `pin`/`refresh`/`prune` under per-job locks, and rechecks eligibility inside the lock before deletion.
- **Intake rubric precedence and conflict detection (`src/intake.rs`, issue #11)**: separated `--example` prior samples from governing assignment instructions and surfaced order-independent contradictions as explicit open gaps.
- **Evidence-grounded handoff (`src/deliver.rs`, issue #12)**: `handoff.md` reports observed QA status, unresolved citations, checked rubric criteria without grade claims, and worksheet vs essay mode honestly.
- **Exact rational numeric quiz grading (`src/quiz.rs`, issue #14)**: typed `NumericAnswerContract` + checked `i128` `ExactRational` oracle rejecting multi-value contradictions and abstaining cleanly (`AnswerGrade::NeedsReview`) on ambiguity or mixed locale separators.
- **Live multi-model pipeline hardening (`src/routes.rs`, `crates/homeworky-routes`, `src/qa.rs`, `src/drafting.rs`, `src/deliver.rs`, `docs/eval/wave17-local-eval.md`)**: added `<think>`/`<thought>` reasoning-tag stripping and OpenAI array-content parsing; added deterministic Stage 7 QA fixer acceptance gates (`should_accept_qa_fix`) blocking citation wiping and word-ceiling/floor regression; filtered placeholder header-slot sections (`## Name: [Your Name]`, `## Date: [Date]`) out of essay bodies; upgraded deterministic rubric assessment for structural and grounded-evidence criteria with per-criterion best-paragraph evidence; preserved abbreviations (`U.S.`, `Dr.`, `et al.`) in claim splitting; reported exact cited-vs-stored source counts in `handoff.md`; and added a 5-frame multi-resolution Windows `assets/icon.ico` synced in `Packager.toml`.
- **Adaptive next-step drafting, input-digest reuse, subject checks, and stop-status handling (`src/adaptive.rs`, `src/checks.rs`, `src/deliver.rs`, `tests/wave21_adaptive_and_checks.rs`, issue #17)**: added `StageDigestManifest` (`stage-digests.json`) proving SHA-256 input consistency before reusing stages on resume so rubric-only updates reuse research, outline, and unaffected sections without duplicate calls; added `choose_next_adaptive_action`, `run_targeted_section_repair_pass` (reusing sound sections verbatim, reading allowed sources for evidence gaps, skipping unrequested advanced detours, and logging rationale + input digest to `adaptive-decisions.jsonl`), `evaluate_clarification_need` (asking only material choices with 1-sentence context and optional choices), independent subject checks (`eval_exact_arithmetic`, `verify_equation_solution` with domain checks, `verify_quantity_with_units_and_sig_figs`, `inspect_proof_candidate`, `detect_missing_table_inputs`), and structured `StopStatus` handling (`ProviderRefusal`, `UnstructuredDecline`, `MissingOrUnreadableMaterial`, `MaterialAmbiguity`, `UnavailableRouteOrTool`, `PartialAnswer`) preserving independently answerable parts without silent switching or retries.
- **Typed source-to-action authority boundary qualification (`src/authority.rs`, `src/deliver.rs`, `docs/security.md`, `tests/wave20_authority_boundary.rs`, issue #15)**: formalized typed provenance roles (`ArtifactRole`) and trusted `ExecutionAuthorization` boundary checks (`authorize_proposed_action`, `verify_route_authorized_for_run`) ensuring user-approved assignments govern deliverable constraints, quoted readings inform cited facts, and neither nor OCR/prior-example/derived intermediates can authorize routes, network scope, budget changes, profile mutations, tool launches, or work submission; rechecks route authorization on restart/resume so revoked scopes take effect immediately; and qualified benign poems, URLs, and imperative prose alongside out-of-scope sentinel proposals with zero content-based keyword filtering.
- **Section/lexical passage retrieval, web-evidence separation, and ALCE claim-support verification (`src/passages.rs`, `src/sources.rs`, `src/drafting.rs`, `src/qa.rs`, issue #18)**: added pure-Rust zero-dependency SHA-256 digests and section/paragraph passage indexing (`PassageRef` with stable `artifact_version`, hierarchical `locator`, and `passage_digest`); replaced first-200-char excerpt-only context in Stage 2 research and Stage 4 per-section drafting with relevance-ranked bounded passage delivery logged to `research/retrieved-passages.json` and `versions/provenance.json`; added `SourceKind::SavedWebEvidence` (offline saved web material preserving original URL) and `SourceKind::AuthorizedWebFetch` (`WebFetchPolicy` enforcing opt-in, host allowlist, max bytes, and zero external private-context leakage) while ensuring `ModelResearch` notes never count as independent web evidence; and added `verify_draft_citation_support` (`notes/citation-support.json`) rejecting valid `[S<n>]` tags attached to wrong claims or contradicted exceptions.
- **Free-text Level field and effective-level transparency (`src/profile.rs`, `src/intake.rs`, `src/drafting.rs`, `src/sources.rs`, `src/qa.rs`, `src/cli.rs`, `crates/homeworky-gui`, `crates/homeworky-tui`, issue #16)**: replaced the closed level gate with a free-text Unicode Level field preserving original wording (`"5th grader"`, `"PhD"`, `"first-year apprentice"`, `"advanced in biology, new to statistics"`, multilingual text, or blank/unspecified with zero silent Grade 10 substitution); preserved backward-compatible loading and explicit grade advancement for legacy canonical categories while never auto-advancing custom text; distinguished profile default, assignment-stated level, and per-job overrides with clear conflict explanations that never mutate saved profiles; added `RouteContextDisclosure` and moved all free-text profile fields out of privileged `system` prompts into bounded `<profile_context_data>` user blocks; kept `About You`, language/locale/culture, and style preferences independent and optional; and explained rejected control characters or over-length levels in the GUI without discarding unsaved form edits.
- **Dependabot & repository ruleset hygiene (issue #7)**: removed invalid `cooldown` on `rust-toolchain`, aligned dependency auto-merge workflow with security updates, and activated required `fmt, clippy, test` checks on `main`.

## [0.1.2] - 2026-12-08

Round 4 security hardening, crash-resume savings, and CLI/TUI quality-of-life release.

### Added

- **`homeworky status [<job-id>] [--json]` (`src/cli.rs`)**: list all local jobs with milestone progress, open question counts, and pin status, or inspect one job's stages, deliverables, receipt, and refusal state in text or JSON.
- **Per-subcommand help (`homeworky <subcommand> --help` / `-h`)**: returns clean usage and exits `0` for every subcommand.
- **TUI navigation and live reload (`crates/homeworky-tui`)**: added `p` (previous Quiz Me question) and `r` (reload jobs and routes from disk preserving active theme, tab, tone, and selected job), plus scroll/reveal state resets when changing quiz questions or guide slices.

### Fixed and Hardened

- **Header injection & control-character defense (`src/profile.rs`, `src/deliver.rs`, `src/cli.rs`)**: added `sanitize_header_field` to strip newlines, tabs, and control characters from profile metadata (`name`, `course`, `date`, `language`, `locale`, `culture`) in `Profile::bind` and deliverable headers, and rejected control characters in `homeworky profile set`.
- **Bounded `--stdin` intake (`src/cli.rs`)**: capped `homeworky intake --stdin` to `MAX_TEXT_FILE_BYTES` (16 MiB) matching file-intake bounds.
- **Retune preconditions & symlink safety (`src/deliver.rs`)**: rejected empty feedback and missing writer routes before creating any `versions/retune-NN/` archive folder, normalized multiline feedback into single-line notes, and skipped symlinks during output archiving.
- **Crash-resume Stage 5 skip (`src/deliver.rs`)**: `resume` now skips Stage 5 (`refine`) when `notes/readthrough.md` is already present, recomputing deterministic gaps locally instead of repeating the Refine LLM call.
- **Safe JSON hex-escape bounds check (`src/json.rs`)**: switched `parse_hex4` length check to `saturating_sub`.

## [0.1.1] - 2026-12-08

Quality, multilingual length-budgeting, CLI hardening, and test coverage polish release.

### Improved

- **Multilingual length-bound extraction (`src/helpers.rs`)**: `extract_length_bounds` now parses French (`mot`/`mots`), Spanish (`palabra`/`palabras`, `pagina`/`paginas`), and German (`wort`/`worter`, `seite`/`seiten`) units and range connectors (`a`, `et`, `y`, `bis`) with Latin diacritic folding.
- **Word-budgeted drafting and tightening (`src/drafting.rs`, `src/qa.rs`)**:
  - Stage 3 Outline receives explicit word/page bounds and proportional section-count caps (`recommended_outline_section_cap`) so short briefs do not fragment across excessive subsections.
  - Stage 4 Build allocates per-section word budgets and proportional `max_tokens`, strips internal `[T<n>]` outline tags from rendered section headings (`clean_display_heading`), and removes duplicate leading headings.
  - Stages 5 through 8 include explicit length-budget tightening guidance and suppress assistant preamble/commentary.
  - Verified on live local Ollama (`gemma4:e2b` writer vs `qwen2.5:14b` blind judge): length-window adherence improved from 0/3 (`192`, `662`, `663` words) to **3/3** (`148`, `329`, `336` words); see `docs/eval/wave8-local-eval.md`.
- **CLI, read-aloud, and conformance hardening (`src/cli.rs`, `src/read_aloud.rs`, `tests/`)**:
  - `homeworky run` rejects `--versions 0` with exit code 2, and `research`/`run`/`resume`/`retune`/`eval` report corrupt `config.json` explicitly instead of silently falling back to defaults.
  - `homeworky read` decodes HTML entities (`&lt;`, `&gt;`, `&amp;`, `&quot;`, `&#39;`) before local OS speech synthesis.
  - `retonr` live conformance test accepts local dev builds reporting `"snapshot": "none"` alongside pinned `"snapshot-*"` releases.
- **Test coverage**: added end-to-end CLI lifecycle and module tests (`tests/cli_and_module_coverage.rs`), raising workspace tests to 86 passing and core line coverage from 82.43% to 85.10% (`cli.rs` 76.29%, `fun.rs` 98.88%).

## [0.1.0] - 2026-12-08

First complete milestone implementing Waves 0 through 10 across all surfaces.

### Added

- **Core zero-dependency Rust engine and CLI (`homeworky`)**:
  - **Stage 1 (Intake & Profiles)**: local user profiles (`list`, `show`, `set`, confirmation-gated `advance`), sibling `work/<job-id>/` and permanent `output/<job-id>/` layout, deterministic framing brief, versioned `requirements.json`, shared `questions.json` + `homeworky answer`, dynamic locale-aware date formatting, and 180-day `work/` retention with `pin`/`unpin` and `prune [--apply]`.
  - **Wave 2 (Routes & Conformance)**: read-only `homeworky routes` probe for loopback OpenAI-compatible servers, env API keys, official CLIs (`codex`, `claude`, `gemini`, `grok`), and pinned `retonr 0.1.0` conformance adapter (`inspect`, `lint`, `rewrite` refusal handling).
  - **Wave 3 (Quota Planner)**: deterministic dry-run `homeworky plan`, first-class `Unknown` quota views, whole-run stage reservations, workspace-wide weekly spend cap aggregation (`work/*/ledger.jsonl`), unknown/zero metered pricing block, and terminal refusal halts.
  - **Stage 2 (Sources & Research)**: provided readings, optional local Nemalo book lookups, authorized transcripts with Khan Academy CC BY-NC-SA attribution, unconditional refusal of video scraping, and profile-pitched fan-out research with deterministic `[unsourced]` marking.
  - **Stages 3 & 4 (Outline & Build)**: multi-perspective passes (`instructor`, `critic`, `student`), deterministic `outline-check.json` requirement coverage, section-by-section Build pitched to profile level/locale/culture, multi-version fan-out, position-debiased round-robin blind judging, and citation provenance filtering.
  - **Stages 5 to 8 (Refine, Loop, QA, Polish)**: read-through gap extraction, bounded gap-closing loops with stable gap keys, deterministic + rubric QA (`qa-report.json`, never shown as a predicted grade), and Stage 8 Polish guarded by a strict numeric/quote/citation/non-empty diff guard.
  - **Stage 9 (Voice, Delivery, Study Guide, Quiz Me, Read-Aloud, Retune)**: primary deliverable written to `output/<job-id>/` first (Compose, Fill, Both, plus optional sandboxed `pandoc --docx` and optional `retonr` slow-path fallback), default `study-guide.md` opening with 2-minute and 15-minute Quick lessons + deterministic lint, concise `handoff.md`, opt-in 20+ question `homeworky quiz` with fun tone dial, local OS `homeworky read` with spoken glosses and check pauses, and minimal-scope `homeworky retune` with version archiving.
  - **Wave 8 (Agent Skill & Blind Eval)**: thin portable `skills/homeworky/SKILL.md` validated by `skills-ref validate` in CI, `homeworky eval` held-out multi-level/multi-language AB/BA blind evaluation harness, live local `$0` eval report (`docs/eval/wave8-local-eval.md`), and multi-model survey (`docs/research/multi-model-survey.md`).
- **MCP `2026-07-28` server (`crates/homeworky-mcp`, `rmcp 3.12.1`)**:
  - `stdio` and loopback-only Streamable HTTP (`/mcp`) with mandatory `server/discover`, `Host` + `Origin` validation, SEP-2640 `skills/list` + `skills/get` + `resources/read`, bounded job verbs (`plan`, `start`, `status`, `answer`, `resume`, `receipt`, `quiz`), per-job locking, and form-mode non-secret elicitation backed by shared `questions.json`.
- **Agent Plugins 1.0 package (`homeworky-plugin/`)**:
  - `plugin.json`, `mcp.json`, synced `skills/homeworky/SKILL.md`, Claude Code `.claude-plugin/plugin.json` shim, and Cursor `mcp.cursor.json` shim.
- **Native Terminal UI (`crates/homeworky-tui`, `ratatui 0.30.2`)**:
  - Five keyboard-first views, four themes (`Dark`, `Light`, `Phosphor Green CRT`, `Amber CRT`), RAII terminal cleanup, Windows `KeyEventKind::Press` filtering, and headless `TestBackend` tests.
- **Pure Native Desktop App (`crates/homeworky-gui`, `Slint 1.19.1`)**:
  - Cross-platform Windows/Linux/macOS desktop app with zero Electron/webview, built-in `AccessKit` accessibility, Linux `fontconfig-dlopen`, non-blocking local read-aloud, four themes, `AboutSlint` royalty-free 2.0 attribution, and 4 real 1280x800 interface screenshots.
- **Security & Hardening**:
  - Two full rounds of adversarial bug hunting and security auditing covering HTTP request smuggling/overflows, `pandoc --sandbox`, subprocess API-key scrubbing, stdin-only CLI prompts, symlink-safe `prune --apply`, atomic writes, `<details>` HTML escaping, and 83 automated workspace tests at >82% core line coverage.

### Known Limitations

- Image/photo/scanned-PDF OCR intake, native DOCX/ODT/AcroForm form fill-in, and official YouTube editor caption OAuth remain open design questions (`docs/open-questions.md`).
- `retonr 0.1.0` currently refuses `rewrite` without a qualified local runtime; Stage 9 records the refusal verbatim and falls back to the slow path.
- Local `$0` small-model blind eval (`gemma4:e2b` writer vs `qwen2.5:14b` judge in `docs/eval/wave8-local-eval.md`) showed mixed results (1 pipeline win, 2 baseline wins) driven by multi-section expansion past short-brief word ceilings; larger local writers and tighter section word budgeting remain active tuning areas.
