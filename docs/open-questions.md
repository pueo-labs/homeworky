# Open questions

In priority order, each with its current status and recommendation. Waves 0 through 10 resolved the core architectural and surface questions; remaining open items cover future optional capabilities (OCR, native office form fill-in, YouTube editor OAuth, and crate sharing with devvy).

## 1. License

Resolved 2026-12-05 (Pacific time): Apache-2.0. See [LICENSE](../LICENSE). `Cargo.toml` and the README record it.

## 2. AGENTS.md and invariants

Resolved 2026-12-06 (Pacific time): [AGENTS.md](../AGENTS.md) is in the repository. It follows retonr's authorship, quality, engineering, and "start tidy, stop tidy" rules, adapted to homeworky, plus the approved invariants. Retention for `profiles/` and `output/` remains in [output and retention](output-and-retention.md).

## 3. Positioning against retonr's stated boundaries (partially resolved)

Baseline shipped in Waves 2 and 7 (`src/retonr.rs`, `src/deliver.rs`, `README.md`): homeworky never claims mark removal or detector results, quotes `retonr`'s limits verbatim in receipts, and keeps a neutral responsibility note. Still open: upstream discussion with retonr on assignment-style workflows.

- The original idea said retonr removes "AI slop and watermarking". retonr's README says it "does not market or offer watermark removal" and "does not target detectors" (`readme.md:30-32`). Recommendation: homeworky never claims mark removal or detector results. It describes stage 9 as a voice and wording pass in retonr, and treats obvious stock phrasing in its own draft as an editorial defect before that handoff. Further naturalness work stays a retonr issue, not a second engine here.
- retonr's docs name "academic misconduct" in its misuse list (`docs/security.md:604-606`) and put high-stakes assessment outside its initial users (`docs/product.md:41,45`). Recommendation: keep the neutral responsibility note in the README, lead with the general long-form use cases, and ask whether retonr wants assignment-style use as a supported workflow.

## 4. Document format support and dependencies (partially resolved)

Baseline shipped in Wave 7 (`src/deliver.rs`): Compose writes structured Markdown (`deliverable.md`) plus optional sandboxed `.docx` export via system `pandoc --sandbox --from=markdown-raw_html` (zero Cargo format crates added); Fill writes `filled-draft.md`, `answers.json`, and `original.txt`. Still open: native DOCX/ODT/PDF AcroForm form-field fill-in. The survey is in [research/2026-12-06-document-formats.md](research/2026-12-06-document-formats.md).

## 5. Image, photo, screenshot, and scanned-PDF intake (open)

Intake preserves images, screenshots, and unread PDFs in `brief/` and records open gaps (`src/intake.rs`, Wave 1). Local OCR or opted-in vision intake remains open before adding any OCR/CV dependency.

## 6. Video lessons, transcripts, and terms (partially resolved)

Baseline shipped in Wave 4 (`src/sources.rs`): video scraping is unconditionally refused (`refuse_video_scrape`), user-supplied transcripts are ingested into `transcripts/` with lesson links and Khan Academy CC BY-NC-SA attribution, and local routes are preferred. Still open: official YouTube `captions.download` OAuth flow for video editors. See [sources research](research/2026-12-06-sources-and-transcripts.md).

## 7. Optional Nemalo integration (resolved)

Resolved in Wave 4 (`src/sources.rs`): optional, local, read-only `NemaloCli` integration off by default, calling only official Nemalo commands (`content search` and `content read`) with zero vendored code or Go dependencies.

## 8. Read-aloud engine for the study guide (partially resolved)

Baseline shipped in Wave 7 (`src/read_aloud.rs`): local OS TTS (`say` on macOS, Windows SAPI via PowerShell stdin, `spd-say` on Linux) plus `--script` output, zero TTS crates added. Still open: optional user-installed neural local TTS binary (such as Piper).

## 9. When the assignment's level and the profile disagree (resolved)

Resolved in Wave 1 (`src/intake.rs`): intake flags the mismatch, pitches to the bound profile by default, and supports `--level <override>` per job without mutating the stored profile.

## 10. How a grade or level advances (resolved)

Resolved in Wave 1 (`src/profile.rs`, `src/cli.rs`): never mutated silently; `homeworky profile advance` proposes the next level and applies only after explicit confirmation (`--yes` or interactive `yes`).

## 11. Where `output/` lives (resolved)

Resolved in Wave 1 (`src/paths.rs`, `src/retention.rs`): defaults to sibling `<data-dir>/output/<job-id>/`, supports custom `output_dir` in `config.json`, enforces that `output/` can never overlap `work/`, and is never auto-deleted.

## 12. retonr dependency today (resolved)

Resolved in Waves 2 and 7 (`src/retonr.rs`, `src/deliver.rs`): Stage 9 uses the slow path by default, supports optional `retonr inspect`/`lint`/`rewrite`, and records `retonr 0.1.0` exit-3 policy refusals verbatim with `RETONR_LIMITS_QUOTE`.

## 13. Subscription fan-out and hosted-route policy (partially resolved)

Baseline shipped in Waves 2, 3, and 6 (`src/routes.rs`, `src/planner.rs`, `src/deliver.rs`): local is the guaranteed path; hosted APIs and subscription CLIs stay off until per-route `--accept-policy` opt-in; policy refusals are terminal logged end states (`auto_rerouted: false`); receipts record host and model per call. Still open: formal OpenRouter terms review and vendor interpretation of bulk orchestration under individual plans.

## 14. Relationship to devvy (open)

devvy has quota and route policy work in design (issue #42 and related). Recommendation: standalone binary now, cite devvy's principles, revisit sharing a route and quota crate in a later consolidation.

## 15. Packaging surfaces and build order (resolved)

Resolved across Waves 1, 8, 9, and 10: CLI (`homeworky`), portable Agent Skill (`skills/homeworky/SKILL.md`), Agent Plugins 1.0 (`homeworky-plugin/`), MCP `2026-07-28` server (`crates/homeworky-mcp` workspace crate on `rmcp 3.12.1`), native TUI (`crates/homeworky-tui`), and native desktop GUI (`crates/homeworky-gui` on Slint 1.19.1) all share the single core engine. See [cli-and-surfaces.md](cli-and-surfaces.md).

## 16. CI toolchain install (resolved)

Resolved in `.github/workflows/ci.yml`: uses the self-hosted Linux runner's shared `rustup` to install the toolchain pinned in `rust-toolchain.toml`.

## 17. Name (open)

The name is a working name; see the [name check](research/2026-12-05-name-check.md). Recommendation: keep it while private.

## 18. Default budget share per job (partially resolved)

Baseline shipped in Wave 3 (`src/planner.rs`): deterministic whole-run stage reservations and `ledger.jsonl` re-planning are implemented. Still open: empirical default window share percentage across subscription tiers.

## 19. Slint royalty-free attribution (resolved)

Resolved in Wave 10 ([GUI spike](research/gui-spike.md)): Slint 1.19.1 under Royalty-Free License v2.0 was selected for built-in `AccessKit` accessibility, with an `AboutSlint` panel reachable from Tab 5 (`Routes & About`) in `crates/homeworky-gui`.

## 20. Typography and font licensing (resolved)

Resolved in Wave 10 ([GUI spike](research/gui-spike.md)): `homeworky-gui` uses OS system fonts (via `fontique` with `fontconfig-dlopen` on Linux/FreeBSD) with zero bundled font files.
