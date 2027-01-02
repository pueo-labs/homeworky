# Support Matrix and Cross-Surface Qualification Pilot

This document records the current support status per surface and target platform, alongside the reproducible offline qualification pilot completed for issue `#13`.

Status legend:
- **shipped**: built, exercised end-to-end on the target platform, and backed by automated checks in this repository.
- **preview**: builds and runs through automated or headless checks, with packaging, live interactive desktop validation, or platform verification still incomplete.
- **planned**: designed on the roadmap ([ROADMAP.md](../ROADMAP.md)) and not yet implemented or verified on target hardware.
- **intentionally absent**: excluded by product or security boundaries ([non-goals.md](non-goals.md), [security.md](security.md)).

## Surface and Target Matrix

| Surface | Target | Status | Evidence | Notes |
| --- | --- | --- | --- | --- |
| CLI (`homeworky`) | Windows x86_64 | shipped | [ci.yml](../.github/workflows/ci.yml), [wave14_qualification_pilot.rs](../tests/wave14_qualification_pilot.rs) | Built and tested in public GitHub-hosted Windows x86_64 CI (`--workspace --locked`); zero external dependencies, local vision intake, Piper local neural TTS, and interactive Study Buddy tutor. |
| CLI (`homeworky`) | Linux x86_64 | shipped | [ci.yml](../.github/workflows/ci.yml) | Built and tested in public GitHub-hosted Linux x86_64 CI (`--workspace --locked`); includes `skills-ref validate`. |
| CLI (`homeworky`) | macOS arm64 | shipped | [ci.yml](../.github/workflows/ci.yml) | Built and tested in public GitHub-hosted macOS ARM64 CI (`--workspace --locked`); zero external dependencies. |
| CLI (`homeworky`) | Linux arm64 | preview | [ci.yml](../.github/workflows/ci.yml), [release.yml](../.github/workflows/release.yml) | Built and tested in public GitHub-hosted Linux ARM64 CI (`--workspace --locked`) and run on a Snapdragon X2 laptop with Arch Linux. |
| CLI (`homeworky`) | macOS x86_64 | planned (untested) | [ROADMAP.md](../ROADMAP.md) | Standard Rust `std` only; no CI runner or device run recorded for this architecture yet. |
| Native Desktop (`homeworky-gui`, Slint) | Windows x86_64 | preview | [ci.yml](../.github/workflows/ci.yml), [gui_smoke.rs](../crates/homeworky-gui/tests/gui_smoke.rs) | Public Windows x86_64 CI, release build, embedded native window icon, System/Light/Dark themes, headless software-renderer tests, 6 audited 1280x800 PNGs, OS drag-and-drop + native file picker (`rfd`), class-context chips, local `.pdf`/`.docx`/`.odt` intake, optional local vision-model input, pure-Rust `.docx` export, Study Guide interactive tutor drawer, profile studio, and in-app route/spend-cap controls; signed `.msi`/NSIS installer and live NVDA/IME pass untested. |
| Native Desktop (`homeworky-gui`, Slint) | Linux x86_64 | preview | [ci.yml](../.github/workflows/ci.yml) | Headless software-renderer tests with `fontconfig-dlopen`, System/Light/Dark themes, and pure-Rust `rfd` `xdg-portal` in Linux x86_64 CI; `.AppImage`/`.deb` bundle install and live Orca screen-reader pass untested. |
| Native Desktop (`homeworky-gui`, Slint) | macOS arm64 | preview | [ci.yml](../.github/workflows/ci.yml), [release.yml](../.github/workflows/release.yml) | Built and tested in public macOS ARM64 CI (headless Slint renderer, System/Light/Dark themes, native `rfd`/`arboard` integration); signed/notarized `.app`/`.dmg` and live VoiceOver pass untested. |
| Native Desktop (`homeworky-gui`, Slint) | Linux arm64 | preview | [ci.yml](../.github/workflows/ci.yml), [release.yml](../.github/workflows/release.yml) | Headless software-renderer tests in Linux ARM64 CI; opens on a Snapdragon X2 laptop with Hyprland (Wayland). `.AppImage`/`.deb` bundle install and live Orca screen-reader pass untested. |
| Native Desktop (`homeworky-gui`, Slint) | macOS x86_64 | planned (untested) | [Packager.toml](../crates/homeworky-gui/Packager.toml) | Packaging config prepared (`minimum-system-version = "12.0"`), untested on this architecture. |
| Pure-Rust Document Engine (`homeworky-docs`) | Windows x86_64, Linux x86_64, macOS arm64 | shipped | [docs_roundtrip_and_security.rs](../crates/homeworky-docs/tests/docs_roundtrip_and_security.rs), [sidecar_pdf_bridge.rs](../crates/homeworky-docs/tests/sidecar_pdf_bridge.rs), [ci.yml](../.github/workflows/ci.yml) | Bounded PDF, DOCX, and ODT extraction, form fill-in, pure-Rust `.docx` export, optional local `tesseract` CLI OCR bridge, and opt-in local `Docling`/`Marker` PDF layout/formula sidecar verified across 3-OS CI with `unsafe_code = "forbid"`. |
| Metered HTTPS Routes (`homeworky-routes`) | Windows x86_64, Linux x86_64, macOS arm64 | shipped | [metered_routes_security.rs](../crates/homeworky-routes/tests/metered_routes_security.rs), [hybrid_pq_tls_qualification.rs](../crates/homeworky-routes/tests/hybrid_pq_tls_qualification.rs), [hybrid-pq-tls.md](hybrid-pq-tls.md), [ci.yml](../.github/workflows/ci.yml) | Isolated `ureq` + `rustls` metered routes enforcing explicit opt-in, per-run/per-week spend caps, known pricing, zero redirects, zero silent fallback, and RFC 10024 `X25519MLKEM768` preferred/strict TLS 1.3 key exchange (`ring` + `libcrux-ml-kem`, `unsafe_code = "forbid"`). |
| Native TUI (`homeworky-tui`, ratatui) | Windows x86_64, Linux x86_64, macOS arm64 | shipped | [tui_render.rs](../crates/homeworky-tui/tests/tui_render.rs), [ci.yml](../.github/workflows/ci.yml) | Verified across all 5 tabs, 4 themes, and interactive Study Buddy tutor (`u`) showing live BKT mastery, review horizon, and `LearnLM` pedagogy score (`TestBackend`) across 3-OS CI. |
| MCP Server (`homeworky-mcp`, MCP `2026-07-28`) | Windows x86_64, Linux x86_64, macOS arm64 | shipped | [mcp_conformance.rs](../crates/homeworky-mcp/tests/mcp_conformance.rs), [ci.yml](../.github/workflows/ci.yml) | Stdio + loopback Streamable HTTP with `Host`/`Origin` checks, `server/discover`, `skills/*`, and bounded job verbs (including read-only `check` and stateless `tutor` reporting session-only mastery & pedagogy fields) verified across 3-OS CI. |
| Agent Skill and Plugin (`skills/homeworky`, `homeworky-plugin/`) | Cross-platform agent clients | shipped | [wave8_skill_and_eval.rs](../tests/wave8_skill_and_eval.rs), [agent_plugins_1_1_qualification.rs](../crates/homeworky-mcp/tests/agent_plugins_1_1_qualification.rs), [wave107_agent_plugins_1_1_cli_mcp_parity.rs](../tests/wave107_agent_plugins_1_1_cli_mcp_parity.rs) | Agent Plugins 1.1.0 `plugin.json`/`mcp.json` contract, hook absence, `SKILL.md` parity (`skills-ref validate` in CI), clean-profile `--checks-only` stdio negative controls, and deterministic CLI/MCP parity verified offline; live external native host UI discovery remains tracked separately in #53. |
| Voice input (`homeworky listen`, Talk button) | Linux, macOS, Windows | preview | [voice_panel.rs](../crates/homeworky-gui/tests/voice_panel.rs), [voice-input.md](voice-input.md) | Tested with recorded speech and stand-in recorders. No live microphone session has been recorded on any system yet, and young children's voices are untested. Needs `whisper-cli` and a model file. |
| Word export of math and figures | All platforms | preview | [math.md](math.md), [figures.md](figures.md) | Checked against the file format and rendered in LibreOffice. Not opened in Microsoft Word yet. |
| Electron / WebView desktop wrapper | All platforms | intentionally absent | [non-goals.md](non-goals.md) | Pure native Rust and Slint only. |
| Hosted service / cloud account / telemetry | All platforms | intentionally absent | [security.md](security.md) | Local-first only; zero telemetry or phone-home code. |
| AI detector checks or evasion | All platforms | intentionally absent | [non-goals.md](non-goals.md) | Editorial stock-phrasing lints only; never detector claims. |

## Cross-Surface Qualification Pilot Record (Issue #13)

- **Version and baseline commit**: `homeworky 0.8.3` (continuous cross-surface verification on public 3-OS CI through `ci.yml` and [wave14_qualification_pilot.rs](../tests/wave14_qualification_pilot.rs)).
- **Verified OS and architecture**: Windows x86_64 (`cargo test --workspace --locked`, Rust toolchain pinned in `rust-toolchain.toml`).
- **Route and network posture**: `local-openai` against an ephemeral local loopback fixture (`http://127.0.0.1:<port>`). Zero outbound network calls, zero paid routes, zero real coursework.
- **Native conventions preserved**: CLI keeps scriptable stdin/stdout flags, TUI keeps keyboard navigation (`1`-`5`, `j`/`k`, `t`, `Space`), Desktop keeps native window chrome, OS drag-and-drop, `AccessKit` roles/labels, and Markdown rendering, and MCP stays strictly stateless JSON-RPC over stdio or loopback HTTP.

### Traced Journey

1. **Start and clearly labeled draft**:
   - **CLI (`homeworky`)**: `profile set` -> `intake --stdin` -> `run --route local-openai` wrote `output/pilot-essay/deliverable.md` first, followed by `study-guide.md` and `handoff.md`.
   - **Draft labeling verified**: `deliverable.md` explicitly carries `"Draft to consider. Review all claims, verify citations, edit in your own voice, and own the final work."` Neither `deliverable.md` nor `handoff.md` promotes the draft to `"ready to submit"`.
2. **Source and QA inspection**:
   - **CLI**: `homeworky status pilot-essay` verified `deliverable.md`, `sources.jsonl`, `qa-report.json`, and `handoff.md` reporting observed `"Checked rubric criteria (for revision ranking only, not a grade or proof of truth)"`.
   - **Native Desktop (`homeworky-gui`)**: `GuiState::load` loaded the same job folder, rendered formatted Markdown blocks (paper header, headings, inline styles, inline study-guide disclosures), and displayed QA summary, rubric check lines, and open questions from disk.
   - **Native TUI (`homeworky-tui`)**: `TuiApp::load` rendered the same job folder across Dashboard, Deliverable & Handoff, Quick Lessons, Quiz Me, and Routes views.
   - **MCP / Agent Client (`homeworky-mcp` + `skills/homeworky/SKILL.md`)**: Executed allowed stateless verbs (`plan`, `start`, `status`, `answer`, `resume`, `receipt`) over loopback Streamable HTTP and verified identical `questions.json` and `output/` artifacts with the CLI.
3. **Planted refusal and no-fallback guarantee**:
   - **CLI**: Running `pilot-refusal` against a loopback server returning `finish_reason: "content_filter"` exited non-zero, fabricated no `deliverable.md`, and wrote `work/pilot-refusal/receipt.json` containing `refusals[0].auto_rerouted = false`.
   - **Reopen after refusal**: Calling `homeworky resume pilot-refusal` even against a healthy loopback server stayed halted on the recorded refusal. Opening the same workspace in `homeworky-gui` surfaced `has_refusal = true` with a refusal status badge and truthful handoff message (`auto_rerouted: false`).
4. **Interrupted step and resume recovery**:
   - **CLI**: After Stage 1 intake, Stage 2 research, and a partial stop right after Stage 3 `outline.md`, calling `homeworky resume pilot-resume` skipped the already-written `research` and `outline` stages, executed Stages 4 through 9, and produced a complete clearly labeled draft in `output/pilot-resume/deliverable.md`.

### Operations Unavailable by Design to MCP and Skill Clients

The MCP server (`crates/homeworky-mcp`) intentionally refuses or omits authority that belongs exclusively to the local user:

- **No profile creation, editing, or deletion**: clients cannot create or mutate `<data-dir>/profiles/` or advance a learner's education level.
- **No credential, API key, or session token access**: clients never receive, store, proxy, or read subscription cookies or API keys, and elicitation schemas never request secret fields.
- **No MCP sampling or roots**: `homeworky-mcp` does not ask the host client to run arbitrary completions (`sampling`) or enumerate arbitrary filesystem `roots`.
- **No silent route opt-in or fallback**: clients cannot enable hosted/metered routes, bypass spend caps, or auto-reroute around a recorded vendor refusal.
- **No deletion of `output/` or `profiles/`**: retention pruning is never exposed as an unguarded remote destructive tool, and sibling `output/` and `profiles/` stay outside prunable `work/`.

## Native Desktop Packaging Blueprint

Pure native desktop packaging assets live under `crates/homeworky-gui/`:

- [`crates/homeworky-gui/Packager.toml`](../crates/homeworky-gui/Packager.toml): `cargo-packager` manifest for Windows (`.msi` / NSIS `.exe`), macOS (`.app` / `.dmg`), and Linux (`.AppImage` / `.deb`).
- [`crates/homeworky-gui/assets/icon.svg`](../crates/homeworky-gui/assets/icon.svg), [`crates/homeworky-gui/assets/icon.png`](../crates/homeworky-gui/assets/icon.png), and [`crates/homeworky-gui/assets/icon.ico`](../crates/homeworky-gui/assets/icon.ico): native vector, 256x256 raster, and 5-frame multi-resolution Windows `.ico` icons (verified in `gui_smoke.rs`).
- [`crates/homeworky-gui/assets/homeworky.desktop`](../crates/homeworky-gui/assets/homeworky.desktop): FreeDesktop launcher entry for Linux distributions.

Installer artifact generation, code signing/notarization, and cross-OS interactive assistive-technology passes are tracked in [ROADMAP.md](../ROADMAP.md).
