# Roadmap

The core function is to get the work done. The deliverable comes first and is never delayed or gated by Quick lessons, Quiz me, Study Buddies, fun mode, or read-aloud. Those extras are secondary and come after the draft.

Waves are ordered sequentially from foundations through `v0.2.0` release readiness, followed by optional future waves. Principles for every wave: zero external dependencies in core `src/`, no telemetry, no hosted service, `cargo clippy --workspace --all-targets --locked -- -D warnings` clean, `>= 80%` Rust line coverage, and regression tests for every fixed defect.

## Checking copied balances

The source build has an optional [inventory comparison](docs/inventory.md). On 120 paired synthetic families, recalculating from the draft alone missed 48 of 144 stale results. Checking against the selected source caught all 144. [#55](https://github.com/pueo-labs/homeworky/issues/55) still needs a comparison with actual handoff readers on unseen layouts. Measure time to locate the changed input and count false alerts before broadening the supported table patterns.

## Desktop appearance qualification

[System appearance and readability](docs/appearance.md) has synthetic transition tests and scaled renders. Keep [#57](https://github.com/pueo-labs/homeworky/issues/57) open until real Windows, macOS and Linux sessions including Wayland confirm that desktop changes reach an already open window. A software renderer cannot exercise the native notification path.

## Completed waves (Waves 0 through 45)

### Wave 0: Foundations (complete)
- Repository setup, Apache-2.0 license, architecture/non-goals/research notes, zero-dependency Rust CLI naming the nine stages, and CI checks (`fmt`, `clippy`, `test`).

### Wave 1: Job folder, intake, and profiles (complete)
- Job working-folder layout (`work/` vs permanent `output/` and `profiles/`), versioned `requirements.json`, local profiles (`homeworky profile`), `homeworky intake` framing brief + gap questions (`questions.json`), Fill/Compose/Both mode detection, 180-day retention dry-run (`homeworky prune`), deterministic helpers, and portable `skills/homeworky/SKILL.md` validated with `skills-ref validate` (`tests/wave1_golden.rs`, `tests/wave1_security_and_cli.rs`).

### Wave 2: Route detection and conformance (complete)
- Read-only `homeworky routes` probes for loopback OpenAI-compatible servers, official CLI harnesses (`codex`, `claude`, `gemini`, `grok`, opt-in only), env API keys, and `retonr` CLI conformance (`src/routes.rs`, `src/retonr.rs`, `tests/wave2_routes_and_conformance.rs`, [adapter-conformance.md](docs/research/adapter-conformance.md)).

### Wave 3: Quota planner (complete)
- First-class `Unknown` quota handling (`QuotaView`), dry-run `homeworky plan`, whole-run stage reservations, workspace-wide weekly cap aggregation across `work/*/ledger.jsonl`, and re-planning from observed usage (`src/planner.rs`, `tests/wave3_planner_properties.rs`).

### Wave 4: Sources and research (complete)
- Provided course reading ingestion into `research/` and `sources.jsonl`, optional local read-only `Nemalo` CLI lookup, authorized transcript ingestion (with unconditional video-scrape refusal), and multi-route fan-out research (`src/sources.rs`, `tests/wave4_sources_and_research.rs`).

### Wave 5: Outline and build (complete)
- Multi-perspective passes (`instructor`, `critic`, `student`), agentic `outline.md` + deterministic `outline-check.json`, level/locale-matched section drafting, multi-version distinct-family judging, and provenance-preserving consolidation (`src/drafting.rs`, `tests/wave5_outline_and_build.rs`).

### Wave 6: Refine, loop, QA, and diff-guarded polish (complete)
- End-to-end read-through notes, bounded gap loops, rubric/citation/format/length/stock-phrasing critique-and-fix QA, deterministic Stage 8 diff guard blocking fact/quote/citation tampering, and CI loopback acceptance + terminal refusal tests (`src/qa.rs`, `tests/wave6_qa_polish_and_loopback.rs`).

### Wave 7: Voice, delivery, Quick lessons, Quiz me, read-aloud, and retune (complete)
- Deliverable-first Stage 9 delivery to `output/<job-id>/`, optional `retonr` inspect/lint/rewrite path with verbatim limits quote, `study-guide.md` opening with 2-minute and 15-minute **Quick lessons** (`lint_quick_lessons`), `handoff.md`, opt-in `homeworky quiz`, local OS TTS `homeworky read`, and `homeworky retune` archiving previous revisions under `work/<job-id>/versions/retune-NN/` (`src/deliver.rs`, `src/study_guide.rs`, `src/quiz.rs`, `src/fun.rs`, `src/read_aloud.rs`, `tests/wave7_deliver_lessons_quiz_retune.rs`).

### Wave 8: Skill packaging and blind evaluation (complete)
- Thin portable `skills/homeworky/SKILL.md` validated in CI, position-debiased AB/BA `homeworky eval` harness, live `$0` local multi-family evaluation ([docs/eval/wave8-local-eval.md](docs/eval/wave8-local-eval.md)), and multi-model survey ([docs/research/multi-model-survey.md](docs/research/multi-model-survey.md)).

### Wave 9: MCP `2026-07-28` server and Agent Plugins 1.0 (complete)
- Isolated companion crate `crates/homeworky-mcp` (`rmcp 3.15.0`, stdio + loopback Streamable HTTP with `Host`/`Origin` checks, mandatory `server/discover`, SEP-2640 `skills/*`, no sampling/roots, bounded stateless job verbs sharing `questions.json`) and `homeworky-plugin/` with Claude Code and Cursor shims (`crates/homeworky-mcp/tests/mcp_conformance.rs`).

### Wave 10: Hardening, native TUI, and native Slint GUI (complete)
- Parser/intake/lint fuzz stress tests and adversarial security regressions (`tests/wave10_hardening_fuzz_and_prune.rs`, `tests/security_and_bug_regressions.rs`), symlink-safe `prune --apply`, native TUI `crates/homeworky-tui` (`ratatui`), and Slint-vs-iced spike ([gui-spike.md](docs/research/gui-spike.md)) launching `crates/homeworky-gui` (Slint + `AccessKit`, zero Electron/webview).

### Wave 11: Correctness, retention locking, rubric precedence, and exact quiz grading (complete)
- Per-job locked retention pruning (`src/retention.rs`), order-independent source-role separation (`--example` never overrides current rubrics), evidence-grounded `handoff.md`, and exact rational `i128` `NumericAnswerContract` quiz grading (`tests/wave11_correctness_and_boundaries.rs`).

### Wave 12: Rich personal profiles and live multi-route execution (complete)
- Backward-compatible profile style guide, writing preferences, and local-only `about_me`, opt-in CLI harness resolution (`codex`, `claude`, `gemini`, `grok`), opt-in Nemalo CLI wiring, and `run_full_pipeline_with_progress` (`tests/wave12_profiles_and_routes.rs`).

### Wave 13: Modern native desktop studio (complete)
- Restrained monochrome Slint studio chrome with real typographic Markdown rendering (`ui/markdown.slint`), OS drag-and-drop overlay, live 9-stage background drafting, inline `questions.json` answering, QA/Sources inspector, one-line Retune, and Personal Profile & Style Studio.

### Wave 14: Cross-surface qualification pilot and desktop packaging assets (complete)
- End-to-end local qualification pilot tracing start, clearly labeled draft, QA/source inspection, terminal refusal (`auto_rerouted: false`), and interrupted resume across CLI, GUI, TUI, and MCP (`tests/wave14_qualification_pilot.rs`, [docs/support-matrix.md](docs/support-matrix.md), `crates/homeworky-gui/Packager.toml`, icons, `.desktop`).

### Wave 15: Pure-Rust document formats, TLS metered routes, and Desktop Studio v2 (complete)
- `crates/homeworky-docs` (`unsafe_code = "forbid"`): bounded PDF/DOCX/ODT extraction, package-preserving DOCX/ODT worksheet fill-in, pure-Rust `.docx` export, and opt-in local `tesseract` OCR bridge (`crates/homeworky-docs/tests/docs_roundtrip_and_security.rs`).
- `crates/homeworky-routes` (`unsafe_code = "forbid"`): isolated `ureq` + `rustls` metered HTTPS routes with mandatory per-run/per-week USD spend caps, known pricing, zero redirects, scrubbed keys, and lint-guarded study-guide enrichment (`crates/homeworky-routes/tests/metered_routes_security.rs`).
- Desktop Studio v2: native `Browse Files...` (`rfd`), 3-role file staging, 1-click `.docx` export, sidebar search/pin, keyboard shortcuts, and in-app spend-cap + policy-confirmed route toggles (`crates/homeworky-gui/tests/gui_callbacks.rs`).

### Wave 16: Live multi-model pipeline hardening (complete; formerly Wave 17)
- `<think>`/`<thought>` reasoning-tag stripping, OpenAI array-content parsing, deterministic Stage 7 QA fix acceptance gates (`should_accept_qa_fix`), placeholder header-slot filtering, abbreviation-safe claim splitting, 5-frame Windows icon, and live `$0` local eval report ([docs/eval/wave17-local-eval.md](docs/eval/wave17-local-eval.md)).

### Wave 17: Free-text Unicode Level and effective-level transparency (complete; formerly Wave 18)
- Replaced closed level gates with free-text Unicode Level (or blank/unspecified with zero silent Grade 10 fallback), explicit precedence across profile default / assignment stated / `--level` override, `<profile_context_data>` framing, and `RouteContextDisclosure` (`tests/wave18_free_text_level.rs`).

### Wave 18: Passage retrieval, web-evidence boundary, and ALCE citation verification (complete; formerly Wave 19)
- Zero-dependency SHA-256 digests, section/paragraph passage indexing, relevance-ranked bounded retrieval (`research/retrieved-passages.json`), `SavedWebEvidence` / allowlisted `AuthorizedWebFetch`, and deterministic ALCE claim-support verification (`notes/citation-support.json`, `tests/wave19_passages_and_alce.rs`).

### Wave 19: Typed source-to-action authority boundaries (complete; formerly Wave 20)
- Formalized `ArtifactRole` and trusted `ExecutionAuthorization` across intake, retrieval, drafting, QA, retune, and restart/resume (`src/authority.rs`, `tests/wave20_authority_boundary.rs`).

### Wave 20: Adaptive next-step checks, input-digest reuse, and stop statuses (complete; formerly Wave 21)
- `StageDigestManifest` (`stage-digests.json`) SHA-256 resume verification, `choose_next_adaptive_action` (`adaptive-decisions.jsonl`), pure-Rust subject checks (`src/checks.rs`: exact math, equations/domains, units/sig-figs, proofs, missing tables), and structured `StopStatus` partial progress (`tests/wave21_adaptive_and_checks.rs`).

### Wave 21: System/Light/Dark Desktop Studio and cross-surface parity (complete; formerly Wave 22)
- `homeworky check`, `homeworky research --saved-web`, shared citation-support / digest-reuse / adaptive-decision reporting across CLI, GUI, TUI, and MCP, System/Light/Dark desktop themes, arbitrary-column Markdown tables, refreshed 2x3 screenshots, and responsibility/AS-IS disclaimers (`tests/wave22_surface_parity.rs`).

### Wave 22: A+ Student agentic workflow and K-to-PhD multilingual examples (complete; formerly Wave 23)
- 7-step A+ student workflow across 8 assignment archetypes (`src/student_workflow.rs`, [docs/design/a-plus-student-workflow.md](docs/design/a-plus-student-workflow.md), `homeworky workflow`) and 10 initial 2026 Kindergarten-through-PhD multilingual examples (`tests/wave23_student_workflow_and_evals.rs`).

### Wave 23: Local per-class context library across assignments (complete; formerly Wave 24)
- Permanent, prune-protected `<data-dir>/courses/<course-id>/` storage for syllabi, textbooks, lecture notes, formula sheets, and remembered prior assignments with strict cross-class isolation, SHA-256 deduplication, and current-assignment rubric precedence (`src/courses.rs`, `tests/wave24_course_context_library.rs`).

### Wave 24: Live K-to-PhD local eval refinements and 3-OS native CI (complete; formerly Wave 25)
- Live `$0` local Ollama evals uncovered and fixed 4 real defects: multi-line sub-bullet/MCQ/formula task extraction, multilingual/STEM `detect_output_mode`, Fill-mode student-response drafting/QA prompts + blank-worksheet/Answer-Key regression guard, and accurate per-task `answers.json` + duplicate H1 stripping ([docs/eval/wave25-k-to-phd-local-eval.md](docs/eval/wave25-k-to-phd-local-eval.md), `tests/wave25_live_eval_refinements.rs`), plus 3-OS native CI (Linux x64, Windows x64, macOS ARM64).

### Wave 25: Study-first concept-notes wiring, source tiering, and multilingual polish (complete; formerly Wave 26)
- Auto-distilled `research/concept-notes.md` after Stage 2 and injected bounded `<concept_notes_data>` into Stage 3/4, added `[primary]` vs `[model-note]` source tiering in Stage 4, added French/Spanish/Japanese header extraction, tailored `LabReport` & `ResearchPaper` Quick lessons, and removed the final non-test `.expect()` in production code (`tests/wave26_pipeline_and_multilingual_polish.rs`).

### Wave 26: 20-assignment eval library, optional Study Buddies, Desktop Class Studio, and MCP/TUI parity (complete; formerly Wave 27)
- Expanded the benchmark library to 20 assignments (`examples/01..20`, 6 languages: `en-US`, `fr-FR`, `es-ES`, `ja-JP`, `de-DE`, `ko-KR`, Grades K through PhD & Professional) wired into `homeworky eval --suite full-20 [--filter <text>] [--list]` ([examples/README.md](examples/README.md)).
- Added optional animated pure-Slint **Study Buddies** (`Off`, `Pip`, `Byte`, `Nibble`, `Kitsune` in `crates/homeworky-gui/ui/buddy.slint` and `src/fun.rs`) shared with the `homeworky-tui` footer (`b` keybinding), completed the Desktop **Class Context Studio** (`Classes` view + PDF/DOCX/ODT ingestion + 1-click `Remember`), and added read-only `course_id`/`level_override` support to MCP `start`/`status` (`tests/wave27_library_buddies_and_parity.rs`).

### Wave 27: Concise documentation, one-line installers, public hosted 3-OS CI, and `v0.2.0` release (complete; Waves 28-29)
- Tightened `README.md` with deep technical details housed cleanly in linked `docs/`, updated `ROADMAP.md`, `docs/architecture.md`, `docs/security.md`, `docs/cli-and-surfaces.md`, `docs/open-questions.md`, `docs/support-matrix.md`, and `SKILL.md`.
- Shipped SHA-256-verified one-line installers (`install.sh` for macOS ARM64 & Linux x64, `install.ps1` for Windows x64) and migrated all CI and release workflows to GitHub-hosted 3-OS runners (`ubuntu-latest`, `windows-latest`, `macos-latest`) for public visibility. Tag `v0.2.0` runs the release workflow, which publishes native 3-OS binary bundles and checksums (`tests/wave29_installers_and_release.rs`).

### Wave 30: Human profiles, local-model guide, and deliverable cleanup (complete)
- Plain location text (for example `"Houston, TX, USA"`) infers locale and culture when those fields are blank, `homeworky profile tell` stores conversational perspective notes, and a local learning-pattern ledger records retune preferences and remembered classes across academic years (`--year` on `homeworky course`, Desktop Class Studio).
- Added [docs/local-models.md](docs/local-models.md) for Ollama, LM Studio, Apple Silicon MLX, `llama.cpp`, vLLM, and `mistral.rs`, plus a refreshed desktop mark and 2x3 screenshots.
- Fixed Round 1 and Round 2 local-eval deliverable defects: multilingual header slots, `[T1, T2]` heading tags, line-leading task prefixes, bold heading repeats, fenced Markdown tables, internal research-synthesis bibliography lines, equivalent `staff-engineer` level comparison, locator citations (`[S1, p4]`), and multi-source ALCE numeric checks. Raised the Stage 5-8 completion floor to 2400 tokens (`tests/wave30_ux_and_4090_refinements.rs`).
- Hardened profile flag order, class-field control characters, same-source ALCE numeric checks, and installer version tags (`tests/wave30_ux_and_4090_refinements.rs`, `tests/wave29_installers_and_release.rs`).

### Wave 31: Atomic intake and single-prefix CLI error reporting (complete)
- Rolled back newly created `work/<job-id>/` folders cleanly when intake preflight or source reading fails so `prune` never sees empty stubs, and normalized unknown-job and missing-file errors across CLI commands (`src/intake.rs`, `src/drafting.rs`, `src/cli.rs`, `tests/wave31_intake_and_cli_errors.rs`).

### Wave 32: QA-bound handoffs, receipts, and diff-guarded polish (complete)
- Bound `handoff.md`, `deliverable-meta.json`, and `receipt.json` to the exact QA-verified draft digest (`draft/qa-checked-draft.md`), enforced negation/qualifier/citation-binding preservation in `verify_polish_claim_preservation`, and enabled zero-call digest-verified resume (`tests/wave32_handoff_qa_binding.rs`).

### Wave 33: Optional fresh public web lookup and date-disambiguation checks (complete)
- Added permission-gated optional public web search with stripped minimal queries, syndication deduplication, separate `event_date` / `published_date` / `updated_date` headers, temporal grounding audits, frozen web snapshots, and distinct `web_lookup_status` reporting in `handoff.md`, `receipt.json`, and `status` (`tests/wave33_fresh_web_lookup.rs`).

### Wave 34: Optional Study Buddy tutor pilot with learner-controlled memory (complete)
- Added optional `homeworky tutor` (`src/tutor.rs`), Study Guide `"Talk through the key lessons"` GUI drawer, subtle TUI hint, `Plain`-first and `StudyBuddy` modes, approach switching, denominator-addition fraction diagnosis built on `ExactRational`, anti-parasocial and local-only boundaries, private learner-approved `tutor-notes/` memory, and offline held-out transfer evaluation (`tests/wave34_study_buddy_tutor.rs`).

### Wave 35: Bug hunt, security hardening, and cross-surface edge polish (complete)
- Bounded metadata readers in `src/sources.rs`, normalized MCP missing-job errors in `crates/homeworky-mcp`, added `MAX_NOTES_PER_BUNDLE` and symlink rejection in `TutorNoteStore`, unwrapped double `I/O error:` wrappers, and updated `subcommand_help` flags (`tests/security_and_bug_regressions.rs`).

### Wave 36: Compact README screenshot gallery and documentation sync (complete)
- Kept two representative desktop screenshots in `README.md` with a dedicated six-view [screenshots gallery](docs/screenshots.md) and synchronized documentation and skill instructions across Waves 31 through 36 (`tests/wave36_docs_and_readme.rs`).

### Wave 37: Public v0.3.0 release and issue resolution (complete)
- Shipped `v0.3.0` with green 3-OS GitHub CI (`50875817443`), closed issues #19 through #24, and published native 3-OS binaries and installers via tag `v0.3.0`.

### Wave 38: Strictly local vision-model intake (complete)
- Added zero-dependency `src/vision.rs` with RFC 4648 base64 encoding, PNG/JPEG/WEBP magic-byte verification, 10 MiB / symlink guards, and loopback-only OpenAI multimodal `/v1/chat/completions`, wired into `homeworky intake --vision-model` and Desktop Studio while preserving raw scans untouched in `brief/` (`tests/wave38_local_vision_intake.rs`).

### Wave 39: Local Piper neural TTS and interactive TUI/MCP Study Buddy tutor parity (complete)
- Added local neural voice synthesis via `piper` ONNX models (`synthesize_piper_wav` and `homeworky read --piper-model --out`) with non-symlink `.onnx` checks and scrubbed env keys (`src/read_aloud.rs`, `tests/wave39_piper_and_tutor_parity.rs`).
- Added interactive Study Buddy tutor controls directly in `homeworky-tui` (`u` in Study Guide, `h/e/p/w/i/n/x`) and exposed stateless session-only `tutor` in `homeworky-mcp` (`crates/homeworky-tui`, `crates/homeworky-mcp`).

### Wave 40: Workspace coverage audit, refreshed screenshots, hardening, and docs sync (complete)
- Verified workspace Rust line coverage via `cargo llvm-cov --workspace --locked`, regenerated all six 1280x800 desktop PNGs against live engine data, ran cross-crate security/dash audits, and updated `docs/support-matrix.md`, `docs/open-questions.md`, `docs/security.md`, `docs/cli-and-surfaces.md`, `README.md`, and `SKILL.md`.

### Wave 42: Okapi BM25 retrieval, atomic `FActScore`/`VeriScore` verification, and coherent digests (complete)
- Upgraded `src/passages.rs` from unweighted set matching to Robertson-Zaragoza Okapi BM25 (`k1=1.2, b=0.75`) with document-length normalization and `2.0x` heading weight, added `decompose_atomic_claims` (`FActScore`), selective `is_verifiable_claim` (`VeriScore`), normalized exhaustive numeric grounding, bidirectional negation, and directional antonym checks (`increase`/`decrease`, `allow`/`prohibit`, `before`/`after`).
- Added `check_polish_directional_preservation` and atomic precision/recall telemetry in `src/qa.rs`, plus stored-source content hashing inside `StageDigestManifest::compute` (`src/adaptive.rs`, `tests/wave42_bm25_factscore_and_invariants.rs`).

### Wave 43: Psychometric evaluation statistics and debiased section judging (complete)
- Added `src/stats.rs` computing exact two-sided binomial sign-test `p`-values, Wilson 95% score intervals, Cohen's kappa, nominal/ordinal Krippendorff's alpha, and `JudgeBiasDiagnostics` wired into `EvalReport` (`src/eval.rs`).
- Upgraded Stage 4 candidate selection (`src/drafting.rs`) with `score_candidate_deterministic` (budget adherence + stock-phrasing penalties replacing raw length rewards) and position-consistent-only AB/BA judge credit (`tests/wave43_psychometrics_and_debiased_judging.rs`).

### Wave 44: Bayesian Knowledge Tracing, spaced review, and `LearnLM` pedagogy audit (complete)
- Added `BktSkillState`, `MasteryBand`, exponential forgetting-curve review scheduling, concept-anchored general tutoring with multilingual reasoning cues, and deterministic 5-principle `PedagogicalAudit` in `src/tutor.rs`, surfaced in `homeworky-tui` and stateless MCP `tutor` (`tests/wave44_bkt_cognitive_tutor_and_learnlm.rs`).

### Wave 45: Methodology specification, final audit, and `v0.4.0` readiness (complete)
- Published [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md), ran final workspace security/dash/coverage checks, and synchronized documentation, skills, and release notes for `v0.4.0`.

### Wave 47: SI dimensional analysis and scientific-notation exact arithmetic (complete)
- Added 7-axis SI dimensional parsing and unit conversion (`SiDimension`, `parse_si_unit`, `are_dimensionally_compatible`, `convert_si_quantity`, `verify_quantity_dimensional`), scientific notation in `ExactRat::parse`, right-associative/unary-precedence `^`/`**` exponentiation in `src/checks.rs`, and `homeworky check --expected-unit --allow-si-convert` / `--convert-from --convert-to` (`tests/wave47_dimensional_and_algebraic_checks.rs`).

### Wave 48: 2PL Bayesian EAP IRT adaptive quiz selection and readability calibration (complete)
- Added 2PL Bayesian EAP posterior estimation (`estimate_irt_eap`) and Maximum Fisher Information CAT (`select_next_cat_item`) wired into `src/quiz.rs`, plus length-invariant `MATTR-50`, `FKGL`, `ARI`, and `assess_level_readability_calibration` surfaced in Stage 7 QA (`src/stats.rs`, `src/helpers.rs`, `src/qa.rs`, `tests/wave48_irt_cat_and_readability.rs`).

### Wave 49: OCR subprocess hardening and security/coverage expansion (complete)
- Hardened `crates/homeworky-docs/src/ocr.rs` against symlinked scans, relative leading-dash arguments, and pipe deadlocks via concurrent bounded `stderr` draining with mock `tesseract` regression tests, and added security/coverage tests across `src/authority.rs`, `src/read_aloud.rs`, and `src/http.rs` (`tests/wave49_security_and_coverage_hardening.rs`).

### Wave 50: Sentence-level entailment scoping, ablation benchmarks, coverage audit, and `v0.5.0` release (complete)
- Scoped `find_negation_contradiction` and `find_directional_contradiction` (`src/passages.rs`) to matching sub-sentences, added reproducible ablation benchmarks (`tests/wave50_ablation_and_benchmarks.rs`), verified `84.58%` workspace line coverage via `cargo llvm-cov --workspace --locked`, updated [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md), and bumped manifests to `0.5.0`.

### Wave 52: BM25+ retrieval with Maximal Marginal Relevance (MMR) and SI-unit-aware factuality grounding (complete)
- Upgraded `src/passages.rs` to Lv & Zhai BM25+ (`delta = 0.5`), added `mmr_rerank_indices` (`lambda = 0.75`) budget selection eliminating duplicate-chunk crowding, and added `extract_si_quantities` / `convert_si_quantity` verification (`tests/wave52_ir_mmr_and_unit_grounding.rs`).

### Wave 53: Bradley-Terry-Luce ranking, Holm/BH adjustment, paired bootstrap CI, and calibration (complete)
- Added `fit_bradley_terry`, `btl_win_prob`, `holm_bonferroni_adjust`, `benjamini_hochberg_fdr`, `paired_bootstrap_mean_diff_ci_95`, `brier_score`, and `expected_calibration_error` (`src/stats.rs`), 3+ candidate BTL selection in `src/drafting.rs`, and `stock_reduction_ci95` in `EvalReport` (`tests/wave53_btl_fdr_bootstrap_and_calibration.rs`).

### Wave 54: `FSRS-4.5` DSR power-law spaced repetition and tutor CLI/notes coverage (complete)
- Added `FsrsRating` and `FsrsMemoryState` (`R(t, S) = (1 + (19/81)*t/S)^(-0.5)`, `R(S, S) = 0.90`, desirable-difficulty spacing) coupled onto `BktSkillState` (`src/tutor.rs`) alongside full `homeworky tutor` and `tutor notes` CLI coverage (`tests/wave54_fsrs_and_tutor_coverage.rs`).

### Wave 55: Structured thematic Evidence Matrix and contradiction synthesis (complete, closes Issue #26)
- Added `src/synthesis.rs` building `research/evidence-matrix.json` and `research/evidence-matrix.md`, flagging polarity, directional, and non-SI-equivalent numeric conflicts before Stage 3 outlining and Stage 4 drafting (`tests/wave55_evidence_matrix_and_contradictions.rs`).

### Wave 56: Global cross-section coherence, repetition, and acronym auditor (complete, closes Issue #27)
- Added `src/coherence.rs` wired into Stage 7 QA (`notes/coherence-report.json`) and `handoff.md`, flagging `>= 0.65` 3-shingle duplicate paragraphs, unhedged cross-section directional contradictions, undefined acronyms, and conflicting acronym expansions (`tests/wave56_global_coherence_auditor.rs`).

### Wave 57: Pure-Rust RFC-4180 CSV/TSV and Markdown data-table statistical analyzer (complete, closes Issue #28)
- Added `src/data_checks.rs` computing exact descriptive stats and paired `OLS` regression (`slope`, `intercept`, `pearson_r`, `r_squared`) exposed via `homeworky check --csv <path> [--x <col> --y <col>] [--json]` with regular non-symlink and 4 MiB bounds (`tests/wave57_csv_data_table_analyzer.rs`).

### Wave 58: Publication citation formatting (`APA 7`, `MLA 9`, `Chicago`, `IEEE`) & `BibTeX` / `CSL-JSON` export (complete, closes Issue #29)
- Added `src/citations.rs` formatting `APA 7`, `MLA 9`, `Chicago`, and `IEEE` citations and exporting `references.bib` and `references.csl.json` alongside delivered outputs (`tests/wave58_citations_bibtex_csl.rs`).

### Wave 59: Unified `v0.6.0` ablation suite, `85.53%` workspace coverage audit, and release readiness (complete)
- Added `tests/wave59_v060_ablations.rs`, verified `85.53%` workspace line coverage via `cargo llvm-cov --workspace --locked`, updated [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md) and docs/skills, and bumped to `0.6.0`.

### Wave 61: Opt-in local embedding hybrid retrieval (`RRF` over BM25+ and loopback `/v1/embeddings`) (complete, closes Issue #30)
- Added `src/embeddings.rs` (`LocalOpenAiEmbeddingAdapter`, `cosine_similarity`, `reciprocal_rank_fusion` with `k = 60`, `1,024`-entry `embeddings-cache.json`), `Config::embedding_model` in `src/retention.rs`, and `retrieve_relevant_passages_hybrid` in `src/passages.rs` wired into `src/sources.rs` and `src/drafting.rs` with deterministic BM25+ + MMR fallback (`tests/wave61_hybrid_rrf_embeddings.rs`).

### Wave 62. Earlier code verification harness (superseded by Wave 107)
- Added `src/code_verify.rs` with static safety scanning (`scan_code_safety`), strict opt-in (`--allow-exec`), `env_clear()`, isolated RAII scratch directory, loopback proxy traps, and wall-clock kill timeouts across Python, Node, and Rust via `homeworky check --code <path> [--lang python|node|rust] [--timeout-secs <n>] [--allow-exec] [--json]` (`tests/wave62_sandboxed_code_verifier.rs`).

### Wave 63: Opt-in layout-preserving `Docling` / `Marker` PDF sidecar bridge (complete, closes Issue #31 Part B)
- Added `crates/homeworky-docs/src/sidecar.rs` (`PdfSidecarKind::Auto | Docling | Marker`, `%PDF-` magic-byte check, API-key scrubbing, wall-clock timeout, LaTeX math and GFM table counters) integrated into `ExtractOptions::pdf_sidecar` with fallback to the pure-Rust PDF extractor (`crates/homeworky-docs/tests/sidecar_pdf_bridge.rs`).

### Wave 64: Cross-surface read-only MCP `check` tool parity (complete)
- Added stateless `check` tool (`job`, `math`, `si_convert`, `table` modes, bounded `256 KiB`, zero execution/network) to `crates/homeworky-mcp` (`crates/homeworky-mcp/tests/mcp_conformance.rs`).

### Wave 65: Unified `v0.7.0` ablations, unit-exponent synthesis fix, `85.18%` coverage audit, and release readiness (complete)
- Fixed unit-exponent numeric filtering (`cm^3`/`m^3`) in `src/synthesis.rs`, added `tests/wave65_v070_ablations.rs`, verified `85.18%` workspace line coverage across `37,076` lines via `cargo llvm-cov --workspace --locked`, updated docs/skills, and bumped to `0.7.0`.

### Wave 67: Epistemic Evidence Matrix conflict-resolution auditing (complete)
- Added `ConflictResolutionStatus` (`Reconciled`, `BothCitedUnhedged`, `CherryPickedSingleSide`, `NeitherCited`) and `audit_conflict_resolution` in `src/synthesis.rs`, wired into Stage 7 QA (`src/qa.rs`, emitting `notes/conflict-resolution.json` and `[conflict-cherry-picked]` warnings) and Stage 9 `handoff.md` (`src/deliver.rs`), verified in `tests/wave67_conflict_resolution_audit.rs`.

### Wave 68: Inferential statistics, OLS 95% CI, Spearman rho, and Welch two-sample t-test (complete)
- Added pure-Rust Student-t CDF / critical values, OLS slope SE/`t`/`p`/95% CI, midrank Spearman `rho`, and Welch's `t`-test + Hedges' `g` in `src/data_checks.rs`, exposed via `--welch-a <col> --welch-b <col>` in CLI `homeworky check --csv` and `welch_a`/`welch_b` in MCP `check` (`tests/wave68_inferential_stats_and_welch.rs`).

### Wave 69: Static code safety hardening, BibTeX escaping, and embeddings edge coverage (complete)
- Added quote-aware Python and C-style comment stripping and expanded unsafe token scanning in `src/code_verify.rs`, added `%`/control-char/key escaping against `BibTeX` record injection in `src/citations.rs`, and added multi-batch/stale-dim/FIFO-eviction/strided-pool tests for `src/embeddings.rs` in `tests/wave69_security_hardening_and_edge_coverage.rs`.

### Wave 70: CLI, TUI, and Desktop GUI QA parity (complete)
- Exposed coherence summaries, conflict-resolution summaries, citation export presence, and fenced-code safety finding counts across CLI (`status`, `check <job-id>`), `homeworky-tui`, and `homeworky-gui`, with regression coverage confirming GUI route settings preserve `embedding_model`.

### Wave 71: Unified `v0.8.0` ablations, `85.53%` coverage audit, and release readiness (complete)
- Added `tests/wave71_v080_ablations.rs`, verified `85.53%` workspace line coverage across `37,883` lines via `cargo llvm-cov --workspace --locked`, updated docs/skills, and bumped to `0.8.0`.

### Wave 73: Security whitespace hardening, conflict reconciliation scoping, and 4-surface MCP parity (complete)
- Hardened `scan_code_safety` (`src/code_verify.rs`) with operator-whitespace normalization and standalone `unsafe` keyword matching, narrowed `classify_conflict_item` (`src/synthesis.rs`) to same-paragraph or adjacent-paragraph cross-citations to prevent false `Reconciled` ratings from unrelated paragraphs, and added `coherence_summary`/`conflict_resolution_summary`/`has_citation_exports`/`code_safety_findings` parity to `crates/homeworky-mcp` (`tests/wave73_security_synthesis_mcp_polish.rs`), preparing `0.8.1`.

### Wave 74: Pricing refresh, live metered spend caps, dynamic token budgets, plan probing, and version batching (complete, closes Issues #32, #33, #39, #41, #42)
- Updated conservative provider pricing tables and dated step rules in `crates/homeworky-routes` (Issue #32), recorded exact `observed_cost_cents` into `ledger.jsonl` across every stage and enforced cross-run/cross-retune weekly caps via `resolve_full_route_adapter_for_job` (Issue #33).
- Replaced the hidden `.max(2400)` ceiling with dynamic `whole_draft_max_tokens`, truncation/structural-regression rejection, and `notes/stage-warnings.jsonl` surfaced in `handoff.md` (Issue #39).
- Wired `homeworky plan` and `ensure_plan_written` to probe custom `--local-url`, honor `--model`/`--judge-model`/`--versions`/`--max-loops`, and skip embedding models (Issue #41); batched all Stage 4 writer calls before judge calls with distinct version angles and `--version-models` (Issue #42; `tests/wave74_money_truncation_plan_versions.rs`).

### Wave 75: Local context window probing, timing ledger, measured stage policy, and adaptive fast path (complete, closes Issues #37, #38, #40)
- Added native Ollama `/api/chat` (`--num-ctx`, `--think auto|on|off`), `/api/ps` and `llama.cpp` `/props` context-window probing, and CJK-aware context fit warnings (Issue #37).
- Recorded `elapsed_ms` and `finish_reason` in `ledger.jsonl`, wrote `stage_timings` into `receipt.json`, added Rogan-Gladen judge calibration (`JudgeCalibration::calibrate`), and added `homeworky eval --ablate ... --write-policy` (`StagePolicy`, Issue #38).
- Wired `choose_next_adaptive_action` into `run_pipeline_with_policy_and_progress` (`--mode auto`, `--full-pipeline`) so short direct tasks complete in 2-3 calls with zero-call resume markers (Issue #40; `tests/wave75_context_timing_adaptive_policy.rs`).

### Wave 76: Section-scoped `EditSet` editing and Claim Check Sheet in `handoff.md` (complete, closes Issues #35, #36)
- Added zero-dependency `src/edits.rs` (`IndexedDocument` preserving headings and backtick/tilde code fences, `EditSet::json_schema_for_doc` constraining `"id"` with an exact `P1..Pn` enum, exact-ID apply, dynamic long-form outline cap up to 12 sections, and guarded whole-draft fallback) and wired it into Stages 5 and 8 for drafts `> 1,200` words (Issue #35).
- Preserved matched passage locators in ALCE verification and rendered a deduplicated, severity-sorted `## Claims to check` table in `handoff.md` labeled as lexical matching (Issue #36; `tests/wave76_edits_and_claim_sheet.rs`).

### Wave 77: Native zero-dependency Rust Pi-style A+ Student agent harness (complete)
- Added multi-turn tool calling on `RouteAdapter::call_chat` (`src/routes.rs`) and built `src/harness.rs` (`--mode agent`, `--max-turns`): 6 strictly workspace-scoped tools (`read_brief`, `read_source`, `write_section`, `edit_paragraph`, `run_checks`, `finish_draft`), parent-linked JSONL session tree (`work/<job-id>/harness-session.jsonl`), served-context-window compaction, deterministic `finish_draft` verification gate, dynamic tool phase progression, and guaranteed direct synthesis fallback (`tests/wave77_pi_rust_agent_harness.rs`).

### Wave 78: Multi-round `$0` local Ollama validation and refinements (complete)
- Executed 3 iterative validation and refinement rounds on local CPU Ollama (`everyday:latest`, 4.2B Q4_K_M, `$0.00`) across English short-direct (`live-ice`), Grade 10 Chemistry Lab + class library (`live-lab`), Kindergarten Fill worksheet (`live-kindy`), French Lycee Terminale Maths/NSI (`live-fr`), and live 5-paragraph `EditSet` JSON schema checks, fixing city shoehorning, prompt-H1 word overruns, double `## ##` headings, `[Reference: [S1]]` noise, and unconstrained `EditSet` IDs ([docs/eval/wave78-agent-harness-local-eval.md](docs/eval/wave78-agent-harness-local-eval.md)).

### Waves 79-82: Bug hunt, security hardening, 4-surface UI/UX refinements, and `v0.9.0` release (complete)
- Wave 79 bug hunt: skipped backtick/tilde fenced code blocks during ALCE prose claim extraction, preserved math ellipses (`1 + 2 + ... + n`), added balanced JSON extraction in `EditSet::parse_from_json`, blocked empty `finish_draft` loops, and normalized malformed tool arguments (`tests/wave79_bug_hunt_regressions.rs`).
- Wave 80 security hardening: added `MAX_TOOL_CALLS_PER_TURN = 8`, branch sanitization, symlink rejection, secret scrubbing in `harness-session.jsonl`, `num_ctx` clamping, invalid model-ID rejection, and HTML/pipe/backtick escaping in Claim Check Sheet cells (`tests/wave80_security_hardening.rs`).
- Wave 81 UI/UX parity: added Desktop GUI execution mode picker (`Auto`, `A+ Agent`, `Classic`), embedding-model filtering + served context hint, `homeworky workflow <job-id> --session`, and Claim Check Sheet / A+ Harness / Stage Timing reporting across CLI, Desktop GUI, Native TUI, and MCP (`resume` `mode`/`max_turns`).
- Wave 82 docs, skills, and `0.9.0` release preparation across all manifests and installers.

### Wave 83: Expressive native pixel-art Study Buddies (complete, closes Issue #49)
- Added four original Apache-2.0 `288 x 32` transparent PNG sprite atlases (`pip.png`, `byte.png`, `nibble.png`, `kitsune.png`, documented in `crates/homeworky-gui/assets/buddies/PROVENANCE.md`) with 9 discrete poses (`Idle`, `Blink`, `WorkingA`, `WorkingB`, `Thoughtful`, `SavedNod`, `Attention`, `Wave`, `IdleBreathe` planted-feet breathing dip).
- Built `crates/homeworky-gui/src/buddies.rs` (exact integer nearest-neighbor scaling, safe corrupt-asset fallback, deterministic presentation-only `BuddyController`), upgraded `ui/buddy.slint` with a discoverable side-by-side Study Buddy Picker modal, live `Try pose:` preview strip, persisted `buddy_reduced_motion` toggle stopping the timer completely (`0` idle repaints), and headless Slint + deliverable-invariance tests (`crates/homeworky-gui/tests/buddy_pixel_art.rs`).

### Waves 84-86: Pi-style 100x KV-cache harness, branched retuning, auto-math micro-checks, & `v0.10.0` release (complete)
- Wave 84: added branched Pi-style agent retuning (`homeworky retune --mode agent` creating parent-linked `retune-01` session branches) and `homeworky eval --mode agent` (`tests/wave84_branched_retune_and_agent_eval.rs`).
- Wave 85: eliminated KV-cache prefix busts via static tool arrays (measured live on local CPU Ollama: Turn 2 dropped from `57.1s` to `7.6s-7.9s`, a `7.2x-7.6x` speedup), added `<1ms` instant ALCE + unit-aware inline auto-math micro-checks on `write_section`/`edit_paragraph`, added derived-arithmetic ALCE grounding (`src/passages.rs`), added `HarnessEvent` lifecycle events, mid-flight `homeworky steer` (`steering.jsonl` with zero branch replay), multi-branch ASCII session tree (`homeworky workflow <job-id> --session`), level-calibrated agent voice, and Desktop GUI Claim Check Sheet rows (`tests/wave85_kv_cache_microcheck_steering.rs`, [docs/eval/wave85-kv-cache-and-agent-eval.md](docs/eval/wave85-kv-cache-and-agent-eval.md)).
- Wave 86: security edge-case audit (`checked_mul` pixel buffers, `MAX_STEERING_BYTES`, control-char stripping, chained-expression math guard), docs/skills/screenshots sync, and `0.10.0` release across all manifests.

### Waves 87-91: Auto-ingested readings, `SRaR` Rubric Scoreboard, Best-of-Last-K rollback, live telemetry/steering, & `v0.11.0` release (complete)
- Wave 87: added `intake --reading` and symlink/size-guarded plain-text `--attach` auto-ingestion directly into numbered `sources.jsonl` `ProvidedReading` records (`[S2..Sn]`) with zero unread-binary gap questions.
- Wave 88: added deterministic Step-Wise Rubric-as-Reward (`SRaR`) `0-100` scoreboard (`evaluate_rubric_scoreboard`) reported live on every tool call, Best-of-Last-K verified snapshot (`draft/best-snapshot.md`) with automatic rollback on late-turn regressions, composable `HarnessHook` trait, and semantic `PROGRESS` compaction.
- Wave 89: extended inline auto-math verification to parenthesized multi-operator and absolute-value percentage-error calculations (`|2.71 - 2.70| / 2.70 * 100 = 0.37%`), upgraded `--mode auto` elementary zero-source routing, locked Classic Stage 4 KV-cache prefixes across sections and versions, and tightened essay word floors (`tests/wave87_89_srar_attach_compound_math.rs`).
- Wave 90: wired live per-turn/tool/rubric `stderr` streaming in CLI, inline mid-flight steering in Desktop GUI drafting banner, and one-click `Fix` buttons on Claim Check Sheet rows in GUI Handoff & QA (`crates/homeworky-gui/tests/wave90_steer_and_claim_fix.rs`).
- Wave 91: validated end-to-end at `$0` on local CPU Ollama (`everyday:latest` + `gemma4:e4b` cross-family blind judge) across sourced chemistry density + percent-error lab (`100/100` SRaR, `3/3` math, `1/1` ALCE, `100%` coherence), Grade 2 `--mode auto`, Grade 10 French essay, Undergraduate STEM (`100/100` SRaR, `3/3` ALCE, `100%` coherence), and PhD literature review ([docs/eval/wave91-srar-attach-and-cross-family-eval.md](docs/eval/wave91-srar-attach-and-cross-family-eval.md)), completed security hardening, refreshed screenshots, and bumped to `0.11.0`.

### Waves 92-95: Pure-Rust ecosystem patterns & modern optional `nemalo` contract (`v0.12.0`, complete)
- Wave 92: Distilled the highest-leverage patterns from `distillr`, `deepr`, and `nemalo` directly into pure Rust with zero external dependencies: fail-closed refusal of cloud-proxied Ollama tags (`:cloud` / `remote_host`) on local routes, automatic wall-clock ETA in `homeworky plan` from observed `ledger.jsonl` throughput, canonical-URL / DOI / arXiv / 5-word shingle echo corroboration detection in `handoff.md` + `trace_source_impact_paragraphs` blast-radius tracing, and explicit per-page PDF coverage-gap warnings in `homeworky-docs` (`tests/wave92_ecosystem_patterns.rs`, `crates/homeworky-docs/tests/wave92_pdf_coverage_gaps.rs`).
- Wave 93: Modernized the single optional read-only `nemalo` CLI integration (`src/sources.rs`, `src/cli.rs`) to match live `nemalo v0.5.0+` JSON envelopes (`content search <library>`, `content read <library> --root=<library> --evidence --json` with fallback), strict `is_safe_nemalo_evidence_ref` validation for `nemaloevidence2:` / `nemaloevidence1:` tokens, `library citation` CSL-JSON bibliographic summaries, batch `library evidence-check` (`items` / `status: "current"`), located coverage-gap notes, and portable evidence-token counts in `homeworky check <job-id>`.
- Wave 94: Added pure-Rust class material supersession (`--replaces <M<n>>`, `--valid-from`, `--valid-until` on `homeworky course add-doc`, skipping superseded IDs on attach and research) and retraction-impact retuning (`homeworky retune --source-changed <S<n>>`).
- Wave 95: Added `homeworky research --preview` zero-write, zero-call source shortlist preview with byte/token estimates and observed local model speed (`tests/wave93_95_nemalo_supersession_preview.rs`).

### Waves 96-100: Prompt, Context, Loop, & Harness Engineering 2.0, Live `nemalo` Evidence Check, & Cross-Surface Parity (`v0.13.0`, complete)
- Wave 96: Added bounded multi-hit `NemaloBackend::lookup_bounded_multi` (up to 3 deduplicated `(asset_id, unit)` hits), validated `--representation=<rep>` forwarding (`pdf-text/1`, `epub-text/2`), real-length 2,048-byte `is_safe_nemalo_evidence_ref`, and live `homeworky check <job-id> --nemalo-root <dir>` evidence-check + echo-warning reporting.
- Wave 97: Wired `<1ms` inline SI unit conversion checking (`verify_inline_si_conversions_in_text`), unclosed code-fence detection (`has_unclosed_code_fence`), static code safety advisories, source echo-corroboration advisories, and single-action `SRaR` `NEXT:` guidance directly into the A+ Agent Harness.
- Wave 98: Shipped 4-surface parity across MCP `2026-07-28` (`plan` ETA, `status`/`check` echo + Nemalo counts), Native TUI Dashboard, and Desktop GUI (observed speed hint, Handoff echo/Nemalo lines, Class Studio `[superseded]` badges).
- Wave 99: Implemented 2025-2026 Prompt, Context, Loop, & Harness Engineering 2.0 in `src/harness.rs`: static XML-delimited prompt with uncertainty calibration and anti-evasion `SRaR` detail density, 3-tier context ladder (disk offloading to `notes/tool-outputs/` -> 65% rolling observation masking -> 82% `PROGRESS` compaction), sliding-window `DoomLoopDetector` (`tool_cycle`, whitespace-normalized `state_oscillation`, `failure_stagnation`), and programmatic small-model argument self-healing (`heal_tool_arguments`; `tests/wave99_context_loop_harness_engineering.rs`).
- Wave 100: Verified end-to-end against the real installed `nemalo` Go binary (`1/1 current`, `1/1 cited claims grounded`, `100%` coherence), catching and fixing PDF `--representation` forwarding and 725-byte `nemaloevidence2:` token bounds ([docs/eval/wave100-nemalo-and-harness2-eval.md](docs/eval/wave100-nemalo-and-harness2-eval.md)), and bumped to `0.13.0`.

### Waves 101-103: All-20 K-to-PhD Multilingual A+ Verification Matrix (`v0.14.0`, complete)
- Wave 101: Fixed multi-task sub-paragraph word-limit poisoning in `extract_length_bounds` (`src/helpers.rs`), added German `woerter`/`woertern` support, and expanded Korean/German/Japanese archetype classification (`src/student_workflow.rs`).
- Wave 102: Added CJK/Hangul 2-char bigram + Latin diacritic-folded `SRaR` scoring, European decimal-comma arithmetic/SI normalization (`0,50 * 9,8 = 4,9`), and four deterministic A+ grading gates in `src/harness.rs` (Markdown table integrity, MCQ selection, multilingual induction proof structure, and target-language fidelity).
- Wave 103: Added `tests/wave101_103_all_20_aplus_matrix.rs` auditing all 20 benchmark assignments (`examples/01..20`) and bumped to `0.14.0`.

### Waves 104-106: 30-Assignment Multilingual Benchmark & Live `$0` 0-VRAM CPU Validation (`v0.15.0`, complete)
- Wave 104: Added 10 new assignments (`examples/21..30`) across Spanish, Japanese, French, and English from Grade 2 through PhD, wired `--suite full-30` (`src/eval.rs`, `src/cli.rs`), excluded experimental data tables from rubric scraping (`src/helpers.rs`), and expanded FR/ES/JA output-mode and lab/critique archetype cues (`src/student_workflow.rs`).
- Wave 105: Executed live `$0.00` CPU-only (0 GiB VRAM) validation on local `qwen3.5:4b` across Spanish, Japanese, French, and English; uncovered and fixed 6 real defects (full-width Japanese MCQ selection, local Ollama HTTP 500 XML truncation recovery, prompt-only `read_source` pruning, multi-line `write_section` heading self-healing, shared CJK/Hangul bigram rubric matching in `src/qa.rs`, and international grade-level alias equivalence in `src/profile.rs`), documented honestly in [docs/eval/wave105-multilingual-local-eval.md](docs/eval/wave105-multilingual-local-eval.md).
- Wave 106: Expanded `tests/wave101_103_all_20_aplus_matrix.rs` to audit all 30 benchmark assignments plus Wave 105 regressions, verified full workspace CI green across all 4 OS runners, and released `v0.15.0`.

### Wave 107. Static assignment review and release packaging

- Retired native assignment execution across all supported hosts. Added explicit capability receipts, source review guidance and refusal tests for #52.
- Release maintainers should push the version tag after green main CI and let the packaging workflow create and publish the draft with all assets. Publishing an empty release first leaves the assets locked out.

## Future and optional waves

- **Signed and notarized OS bundles + assistive-technology QA**: code-signed Windows `.msi`/NSIS `.exe`, notarized macOS `.app`/`.dmg`, Linux `.AppImage`/`.deb`, and live NVDA, VoiceOver, Orca, and CJK IME validation.
- **Self-hostable local web app (maybe later)**: an optional local-only browser UI over the exact same engine, job folder, and receipts (still zero telemetry and zero hosted service).
- **Shared quota/route crate consolidation**: evaluate sharing route and quota accounting primitives with `devvy` once both schemas stabilize.

## Not scheduled (permanent non-goals)

A hosted service, cloud accounts, telemetry or analytics, AI detector scoring or bypass claims, credential harvesting, or an Electron/webview desktop wrapper. See [docs/non-goals.md](docs/non-goals.md).
