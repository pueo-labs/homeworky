# Changelog

All notable changes to `homeworky` are documented in this file.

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
