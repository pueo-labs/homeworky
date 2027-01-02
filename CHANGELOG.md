# Changelog

All notable changes to `homeworky` are documented in this file.

## [Unreleased]

- Fix the name, course and date appearing twice at the top of some drafts.
- Limit the size of text read from a PDF.
- A file named like homework, such as "Reading Comprehension Worksheet" or "Chapter 5 Questions", is now treated as the assignment and not as background reading.

## [0.21.0] - 2027-01-02

### Changed

- Ordinary homework is now written as one draft and then checked. Long work and work with supplied readings still go through every stage, and `--mode classic` always does. In a small blind reading the old default wrote the weakest drafts and took three to four times as long ([results and limits](docs/eval/wave113-quality-measurement.md)).
- The handoff opens with "Check these first": sources, numbers and quotations that are not in your materials, sums that do not work out, and gaps to fill in. The same list shows in the desktop and terminal apps, `status` and MCP.
- The rubric scoreboard is now called "requirement keyword coverage", which is what it measures.
- The desktop window works down to 480 pixels wide, and "Export .docx" is now "Export File".

### Added

- Talk instead of typing: a Talk button for assignments, answers, changes and quizzes, and `homeworky listen`. Speech becomes text on your computer with whisper.cpp, and recordings are deleted.
- `homeworky figure` and `figure` blocks in drafts: 17 kinds of exact graphs, number lines, shapes and diagrams with alt text, in Word exports too. A label that contradicts the drawing is refused.
- Readable formulas in the desktop and terminal apps, spoken formulas in read-aloud, and native Word equations. `check --formulas` and a Math check in the handoff work calculations out again.
- `--mode fast`, and `--review` in every mode. `eval --score`, `--compare`, `--rescore` and `--review-set` measure drafts.

### Fixed

- Local models that think before they answer could use up their whole output limit and hand back an empty draft. Hidden thinking is now off unless you choose `--think on`, and an empty reply is asked for again with more room. This also applies in the desktop app.
- Attached readings never reached drafts written on the short path.
- The writer could invent a textbook or a study. One cause: "(Licence 1)" in a title was read as a citation, which then asked for a list of works cited. Writers now leave "[add your source]" instead.
- A Word or OpenDocument worksheet could get another question's answer in a box when the draft skipped a question. Now the export is the whole draft instead, so nothing looks finished that is not.
- Drafts cut off at the output limit are continued, or clearly marked "Unfinished draft".
- Agent mode could lose, repeat or overwrite text while revising, such as writing Trial 2 over Trial 1. An edit now changes only the text it names, and refused requests and dropped figures are listed.
- "Chapter 12, pages 40 to 55" was read as a 12-page assignment.
- The reviewer raised many false alarms. Findings that are provably wrong are dropped and counted.
- Word export crashed on text starting with a letter such as É, and wrote files that broke the Word format in places.
- Text for read-aloud no longer appears in the system's process list.

## [0.20.0] - 2027-01-01

- Fix agent mode, the fast path and outline perspectives working from a short excerpt instead of the assignment. Documents and tables embedded in an assignment now reach the model, and QA sees them too. This affected every agent run since 0.9.0.
- Fix agent mode sometimes delivering a draft without its last section. The end-of-run rollback could restore a snapshot taken before the draft was finished.
- Fix worksheet answers running into the next question or losing their last lines, which also affected filled Word and OpenDocument forms. Fill the date blank beside the name.
- Add `homeworky review` and `run --mode agent --review`. A reviewer in a fresh context checks the draft against the assignment, its findings must quote the draft, and one repair is kept only when a second review finds less. It is off by default because it raises false alarms.
- Extend Learning Studio with a local agent harness, source revocation, resume and comparison receipts (#51, #73).
- Rewrite the roadmap as a forward wave plan and move finished waves to `docs/wave-history.md`.
- Bump the pinned Rust toolchain from 1.100.1 to 1.101.0. Leave workspace `rust-version` (MSRV) at 1.100.1.

## [0.19.0] - 2026-12-29

- Add opt-in local Learning Studio (`homeworky::studio` and `homeworky studio`), bounded time-budget adaptive planning, steering provenance, authorship/mastery honesty checks, deterministic visual lab data model, and private per-profile storage isolated from conventional homework mode (#51, #69).

## [0.18.0] - 2026-12-29

- Add cell-level dependency/passage tracing, `DisplayRounding` exact-rational tolerance (`--tolerance display-rounding`), and planted negative controls for stale-table inventory verification (#55, #67).

## [0.17.0] - 2026-12-29

- Add Agent Plugins 1.1.0 contract and checks-only qualification suite for `homeworky-mcp` (#53, #63).
- Add perturbation sensitivity tracing and table selection for inventory verification (#55, #64).
- Add appearance contrast qualifier, transition receipts, and Paper & Ink palette in the desktop GUI (#65).

## [0.16.0] - 2026-12-28

- Qualify RFC 10024 hybrid post-quantum TLS 1.3 (`X25519MLKEM768` with TLS 1.3 minimum floor and explicit `RouteTlsPolicy::HybridPqRequired` downgrade rejection) for opted-in metered routes while keeping default loopback routes strictly plaintext and offline (#50, #61).
- Trace copied inventory balances to source cells after delivery (#60).
- Follow live desktop appearance and improve reading contrast at study scales (#59).

## [0.15.2] - 2026-12-26

- Install the matching native binary before enabling the plugin. Earlier binaries cannot start in checks-only mode. Keep the adapter disabled if the host cannot pass the required argument.

- Align portable discovery with Agent Plugins 1.1.0 and limit packaged stdio to deterministic checks on supplied inputs (#53).

## [0.15.1] - 2026-12-26

- Assignment code checks now inspect text only on every OS. Legacy execution requests are refused. The CLI and library report version 2 [capability receipts](docs/security.md#checking-assignment-code). Consumers should handle `static_only` and `execution_unavailable` and rebuild against the updated Rust report.
- Updated both skills to remove execution advice. MCP remains read-only.
- Repackage the 0.15.0 changes with the native downloads missing from the immutable 0.15.0 release.

## [0.15.0] - 2026-12-25

### Added and Fixed
- **30-Assignment K-to-PhD Multilingual Benchmark Library & `--suite full-30` (`examples/21..30`, `src/eval.rs`, `src/cli.rs`, `examples/README.md`, Wave 104)**: added 10 new assignments spanning Grade 2 through PhD across Spanish (`es-MX`, `es-ES`), Japanese (`ja-JP`), French (`fr-FR`), and English (`en-US`), including Grade 2 Spanish story/math, Grade 5 Japanese plant science, Grade 7 French climate geography with decimal commas, Grade 9 Honors Geometry proof + SI, Grade 11 Spanish historical DBQ, Grade 12 Japanese civic robotics essay, Undergrad French stoichiometry lab, Undergrad English statistics lab, Master's Spanish AI bioethics review, and PhD French staggered DiD econometrics critique; wired into `homeworky eval --suite full-30` (`full_30_eval_fixtures`).
- **Multilingual intake & experimental-table precision (`src/helpers.rs`, `src/student_workflow.rs`, `src/profile.rs`, Waves 104-105)**: prevented experimental data tables (`| Student | Group | Score |`) from being scraped as rubric criteria (`examples/28`), expanded Japanese/French/Spanish `detect_output_mode` and lab/critique archetype cues, and added international grade-level alias equivalence (`小学1-6年`, `中学1-3年`, `高校1-3年`/`高校3年生`, `1o/2o de bachillerato`, `5e`, `terminale`, `9th grade honors`) to `EducationLevel::is_equivalent_to` so intake never raises false `level_conflict` questions.
- **Live `$0` 0-VRAM CPU-Only Multilingual Harness Hardening (`src/harness.rs`, `src/qa.rs`, `docs/eval/wave105-multilingual-local-eval.md`, Wave 105)**:
  - Normalized Japanese/CJK full-width punctuation and letters (`：`, `（`, `）`, `．`, `Ａ`-`Ｄ`) inside `check_mcq_selection_present` so answers like `正解：B（...）` verify cleanly.
  - Added bounded `RouteError::Protocol` recovery on local routes (`protocol_recovery` event in `harness-session.jsonl`) plus plain-text math formatting cues so transient Ollama tool-call XML truncation 500s recover without aborting jobs.
  - Omitted `read_source` from static tool definitions when no external readings are attached (saving a full Turn-1 round-trip on local models while preserving `kv_prefix_stable == true`) and added a direct redirect if a small model invokes it anyway.
  - Extended `heal_tool_arguments` to self-heal multi-line `write_section` `heading` overflows (splitting the first line into `heading` and moving overflow table/body lines into `body`).
  - Shared CJK/Hangul 2-char bigram + Latin diacritic-folded rubric matching (`extract_rubric_match_tokens` / `text_covers_item_keywords`) between `src/harness.rs` and `src/qa.rs` so `qa-report.json` and `handoff.md` accurately verify Japanese, Korean, French, Spanish, and German rubrics.
  - Published honest empirical validation results across Spanish, Japanese, French, and English on CPU-only `qwen3.5:4b` (0 GiB VRAM, `$0.00`) in `docs/eval/wave105-multilingual-local-eval.md` and expanded `tests/wave101_103_all_20_aplus_matrix.rs` to audit all 30 benchmark examples plus Wave 105 regressions.

## [0.14.0] - 2026-12-25

### Fixed and Added
- **Multi-task sub-paragraph length isolation & German/Korean/Japanese intake precision (`src/helpers.rs`, `src/student_workflow.rs`, Wave 101)**: prevents numbered sub-task paragraph budgets (such as `"4. Write one short paragraph (80 to 120 words)"` in Grade 8 STEM/Humanities or `"3. Quellenkritik ... 100 bis 150 Woertern"` in German Gymnasium Q2) from poisoning whole-document `word_count_max` across multi-task assignments, adds German `woerter`/`woertern`/`wortern` length tokens, and adds Korean (`증명`/`귀납법`/`객관식`/`등비수열`) and German (`beweis`/`beweisen`/`auswahlaufgabe`/`rechenaufgabe`) archetype classification.
- **Multilingual CJK/Hangul `SRaR`, European decimal-comma math/SI, and 4 multi-archetype A+ grading gates (`src/harness.rs`, Wave 102)**:
  - Upgrades `evaluate_rubric_scoreboard` (`text_covers_item_keywords`) with CJK/Hangul 2-character overlapping bigram matching and Latin diacritic folding so Japanese, Korean, French, Spanish, and German rubrics score accurately without external tokenizers.
  - Adds European decimal-comma normalization (`0,50 * 9,8 = 4,9`, `0,50 kg = 500 g`, while preserving `1,000` thousands separators) to `<1ms` inline arithmetic and SI conversion checks.
  - Adds four deterministic A+ grading gates inside `evaluate_draft_checks`: Markdown table integrity (`check_markdown_table_integrity`, catching empty/placeholder cells and mismatched column counts), MCQ option-letter selection (`check_mcq_selection_present`), multilingual mathematical induction structure (`check_induction_proof_structure`, requiring both base case and inductive step in EN/FR/ES/DE/JA/KO), and target-language fidelity (`check_target_language_fidelity`, catching accidental English output on non-English assignments).
- **All-20 K-to-PhD Multilingual Verification Matrix (`tests/wave101_103_all_20_aplus_matrix.rs`, Wave 103)**: audits all 20 benchmark assignments (`examples/01..20`) through intake, workflow classification, length bounds, CJK/Hangul `SRaR`, European decimal-comma math/SI, and all four deterministic A+ grading gates.

## [0.13.0] - 2026-12-25

### Added
- **Multi-hit bounded `nemalo` retrieval & live `homeworky check --nemalo-root` verification (`src/sources.rs`, `src/cli.rs`, Wave 96)**: adds `NemaloBackend::lookup_bounded_multi` (up to 3 deduplicated `(asset_id, unit)` hits per query with per-asset citation caching), forwards validated `--representation=<rep>` (`pdf-text/1`, `epub-text/2`) on `content read`, raises `is_safe_nemalo_evidence_ref` cap to `2,048` bytes for real ~725-byte base64url `nemaloevidence2:` tokens, and wires `--nemalo-root <dir>` into `homeworky check <job-id>` to run live `nemalo library evidence-check` and report `current` vs `stale` tokens alongside `echo_corroboration_warnings`.
- **A+ Agent Harness scientific & academic verification upgrades (`src/harness.rs`, Wave 97)**: adds `<1ms` inline SI unit conversion verification (`verify_inline_si_conversions_in_text`, catching blunders like `500 g = 5.0 kg`), unclosed Markdown code-fence detection (`has_unclosed_code_fence`), static fenced-code safety advisories, source echo-corroboration advisories, and crisp 1-line `NEXT:` directives in `run_checks` and `instant_section_micro_check`.
- **Cross-surface parity across MCP `2026-07-28`, Native TUI, and Desktop GUI (`crates/homeworky-mcp`, `crates/homeworky-tui`, `crates/homeworky-gui`, Wave 98)**: surfaces ledger-observed wall-clock ETA in MCP `plan` and Desktop GUI model hints, exposes `echo_corroboration_warnings` and `nemalo_evidence_refs` across MCP `status`/`check`, Native TUI Dashboard, and Desktop GUI Handoff & QA, and shows `[superseded]` / `[replaces M<n>]` badges in Desktop Class Context Studio.
- **Prompt, Context, Loop, & Harness Engineering 2.0 (`src/harness.rs`, `src/deliver.rs`, Wave 99)**:
  - Front-loaded XML-delimited static system prompt (`<role>`, `<workflow>`, `<constraints>`, `<uncertainty>`, `<voice>`) with uncertainty calibration and anti-evasion `word_count_min` detail-density scoring in `SRaR`.
  - 3-tier context engineering ladder: Tier-1 disk offloading (`work/<job-id>/notes/tool-outputs/` for tool outputs `> 1,600` chars), Tier-2 rolling-window observation masking at 65% of served context (`HarnessEvent::ObservationMasked`), and Tier-3 `PROGRESS` compaction at 82%.
  - Sliding-window `DoomLoopDetector` catching A-B-A-B `tool_cycle` repeats, whitespace-normalized A->B->A `state_oscillation`, and `failure_stagnation` (`HarnessEvent::DoomLoopDetected`).
  - Programmatic small-model schema self-healing (`heal_tool_arguments` normalizing `title`/`content`/`paragraph_id`/`new_text`/`q`/`note` aliases).
- **Live real-binary `nemalo` & Wave 99 validation report ([docs/eval/wave100-nemalo-and-harness2-eval.md](docs/eval/wave100-nemalo-and-harness2-eval.md), Wave 100)**: verified end-to-end against real `nemalo 0.5.0` / `v0.5.1` (`1/1 current`, `1/1 cited claims grounded`, `100%` coherence) plus deterministic Wave 96-99 tests (`tests/wave96_98_nemalo_harness_and_parity.rs`, `tests/wave99_context_loop_harness_engineering.rs`).

## [0.12.0] - 2026-12-25

### Added
- **Fail-closed local cloud-proxy guard (`src/routes.rs`, Wave 92)**: refuses cloud-proxied tags (`:cloud`, `-cloud`, `/cloud`) on `LocalOpenAiAdapter` and filters Ollama `/api/tags` models carrying `remote_host` or `remote_model` metadata during `probe_local_openai` so loopback alone can never silently route to cloud billing.
- **Automatic local wall-clock ETA in `homeworky plan` (`src/planner.rs`, `src/cli.rs`, Wave 92)**: computes observed `tok/s` and mean seconds per call purely from prior `work/*/ledger.jsonl` records (`observe_local_throughput`) and displays `Estimated wall-clock time` in dry-run plans with zero extra subcommands or model calls.
- **Source echo corroboration detection & retraction-impact tracing (`src/passages.rs`, `src/deliver.rs`, Wave 92)**: `detect_echo_corroboration` flags independent sources sharing a canonical URL, DOI, arXiv ID, or `>= 50%` 5-word text shingle overlap directly under `### Source independence notes` in `handoff.md`; `trace_source_impact_paragraphs` deterministically identifies exact `[P<n>]` paragraphs affected when a source changes (`tests/wave92_ecosystem_patterns.rs`).
- **Explicit per-page PDF coverage-gap reporting (`crates/homeworky-docs/src/pdf.rs`, `lib.rs`, Wave 92)**: records 1-based `unreadable_pages` on mixed text + scanned PDFs and emits a plain-language `PDF coverage gap` warning instead of silently dropping image-only pages (`crates/homeworky-docs/tests/wave92_pdf_coverage_gaps.rs`).
- **Modern optional `nemalo` evidence & citation contract (`src/sources.rs`, `src/cli.rs`, Wave 93)**: aligns `NemaloCli` with live `nemalo v0.5.0+` JSON envelopes (`content search <library> --query=... --json`, `content read <library> --root=<library> --asset=... --unit=... --max-bytes=... --evidence --json` with fallback), validates portable `nemaloevidence2:` / `nemaloevidence1:` tokens (`is_safe_nemalo_evidence_ref`), fetches compact CSL-JSON bibliographic metadata via `nemalo library citation`, adds batch `NemaloCli::verify_evidence_refs` (`nemalo library evidence-check`), persists located coverage gaps into `research/nemalo-NN.md`, and reports portable Nemalo evidence token counts in `homeworky check <job-id>`.
- **Pure-Rust class material supersession & retraction-impact retuning (`src/courses.rs`, `src/cli.rs`, Wave 94)**: adds optional `--replaces <M<n>>`, `--valid-from <date>`, and `--valid-until <date>` metadata to `homeworky course add-doc` (automatically skipping superseded documents in `attach_course_to_job` and `course_readings_for_research` with self-replacement defense-in-depth) and adds `--source-changed <S<n>>` to `homeworky retune` to trace exact affected `[P<n>]` paragraphs before surgical revision.
- **Pure-Rust `homeworky research --preview` shortlist (`src/cli.rs`, Wave 95)**: prints candidate readings, saved web files, transcripts, Nemalo queries, estimated token totals, and observed local model speed without writing `sources.jsonl` or making model calls (`tests/wave93_95_nemalo_supersession_preview.rs`).

### Security
- Hardened `observe_local_throughput` (`src/planner.rs`) to reject symlinked job directories and read `ledger.jsonl` via `read_bounded_text_file`, hardened `is_safe_nemalo_evidence_ref` against whitespace/empty tokens, sanitized single-line CSL citation metadata from `nemalo`, and prevented self-replacement suppression in `CourseStore::add_material_file_with_meta`.

## [0.11.0] - 2026-12-25

### Added
- **Zero-friction `--reading` and plain-text `--attach` auto-ingestion (`src/intake.rs`, `src/cli.rs`, `src/deliver.rs`, Wave 87)**: readable attachments (`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.html`, `.tex`, code files) passed via `intake --reading` or `--attach` are validated against symlink and size bounds and automatically indexed into `sources.jsonl` as numbered `ProvidedReading` records (`[S2]`, `[S3]`, ...) with zero unread-binary gap questions.
- **Step-Wise Rubric-as-Reward (`SRaR`) scoreboard, Best-of-Last-K rollback, & composable `HarnessHook` (`src/harness.rs`, Wave 88)**: compiles every task, rubric criterion, required heading, and attached reading into a deterministic `0..100` `RubricScoreboard` reported live on every `write_section`, `edit_paragraph`, and `run_checks` tool call, snapshots the highest-scoring verified draft (`draft/best-snapshot.md`) with automatic rollback (`HarnessEvent::RolledBackToBest`) if a late turn regresses, upgrades context compaction to a semantic `PROGRESS` card, and exposes a `pi-mono`-inspired `HarnessHook` trait (`run_student_agent_harness_with_hook`).
- **Compound & percentage-error auto-math, smart `--mode auto` routing, & Classic KV-cache prefix reuse (`src/harness.rs`, `src/deliver.rs`, `src/drafting.rs`, Wave 89)**: extends `verify_inline_arithmetic_in_text` to parenthesized multi-operator and absolute-value percentage-error equations (`(13.56 + 13.60) / 2 = 13.58`, `|2.71 - 2.70| / 2.70 * 100 = 0.37%`), routes short zero-source elementary narratives down the cohesive single-pass fast path under `--mode auto`, moves Stage 4 version-angle suffixes to the prompt tail for cross-section/version KV-cache prefix reuse, and tightens essay word-count floors and counterargument depth (`tests/wave87_89_srar_attach_compound_math.rs`).
- **Live streaming telemetry, GUI mid-flight steering, & one-click Claim-to-Fix (`src/cli.rs`, `crates/homeworky-gui`, Wave 90)**: streams live per-turn, per-tool, timing, and rubric updates to CLI `stderr` and Desktop GUI, adds an inline `"Steer run mid-flight..."` bar during drafting (`steering.jsonl`), and adds a one-click `Fix` button on Claim Check Sheet rows in Desktop GUI Handoff & QA (`crates/homeworky-gui/tests/wave90_steer_and_claim_fix.rs`).
- **Wave 91 live `$0` multi-fixture validation report (`docs/eval/wave91-srar-attach-and-cross-family-eval.md`)**: empirical proof on local CPU Ollama (`everyday:latest` writer + `gemma4:e4b` cross-family judge) covering sourced density + percent-error lab (`100/100` SRaR, `3/3` math verified, `1/1` ALCE grounded, `100%` coherence), Grade 2 `--mode auto` fast path, and Grade 10 French essay eval.

### Security
- Enforced `symlink_metadata` + `MAX_TEXT_FILE_BYTES` bounds before reading plain-text `--attach` candidates in `src/cli.rs`, bounded reading ingestion via `read_bounded_text_file` in `src/deliver.rs`, and symlink rejection on `draft/best-snapshot.md` in `src/harness.rs`.

## [0.10.0] - 2026-12-25

### Added
- **Expressive native pixel-art Study Buddies (`crates/homeworky-gui/src/buddies.rs`, `ui/buddy.slint`, Issue `#49`, Wave 83)**: four original Apache-2.0 `288 x 32` transparent PNG sprite atlases (`Pip` owl strategist, `Byte` CRT bot, `Nibble` focus cat, `Kitsune` citation fox; `PROVENANCE.md` included) with 9 discrete poses (`Idle`, `Blink`, `WorkingA`, `WorkingB`, `Thoughtful`, `SavedNod`, `Attention`, `Wave`, `IdleBreathe` planted-feet breathing dip), exact integer nearest-neighbor scaling in Rust (`image-rendering: pixelated;`), discoverable side-by-side Study Buddy Picker modal with live `Try pose:` preview strip, persisted `buddy_reduced_motion` toggle that stops the animation timer completely for zero idle repaints, safe corrupt-asset fallback, and deterministic headless Slint + deliverable-invariance tests (`crates/homeworky-gui/tests/buddy_pixel_art.rs`).
- **Pi-style 100x Rust A+ Agent Harness upgrades (`src/harness.rs`, `src/cli.rs`, `src/passages.rs`, Waves 84-85)**:
  - **Zero KV-cache prefix busting**: static tool schemas kept byte-identical across every turn (`kv_prefix_stable` telemetry, compaction threshold raised to 82%), proven live on CPU Ollama to cut Turn 2 latency from `57.1s` to `7.6s-7.9s` (**7.2x-7.6x speedup**).
  - **Instant `<1ms` micro-check & auto-math verification**: `write_section` and `edit_paragraph` immediately run ALCE passage-support checks (returning exact `[P<n>]` IDs, valid workspace `[S<n>]` IDs, and source excerpts) plus inline binary arithmetic verification (`A [unit] op B [unit] = C`, supporting `+`, `-`, `*`, `/`, unicode division/multiply, and rounding tolerance while skipping fenced code blocks and compound expressions).
  - **Derived-arithmetic ALCE grounding (`src/passages.rs`)**: verified inline calculations (`13.56 g / 5.00 cm^3 = 2.71 g/cm^3`) grounded in cited source operands are accepted without false unsupported-number flags.
  - **Branched agent retuning, agent eval, mid-flight steering, and ASCII session tree**: `homeworky retune --mode agent` creates parent-linked `retune-01` session branches (`tests/wave84_branched_retune_and_agent_eval.rs`), `homeworky eval --mode agent` evaluates the Pi-style agent loop against single-call baselines, `homeworky steer <job-id> "<note>"` queues secret-scrubbed mid-flight steering (`work/<job-id>/steering.jsonl`) consumed once per branch without replaying on later retune branches, `homeworky workflow <job-id> --session` renders a multi-branch ASCII session tree, and `run_student_agent_harness_with_events` emits typed `HarnessEvent` lifecycle events.
  - **Level-calibrated agent voice & GUI Claim Check Sheet rows**: age/level voice calibration in `build_harness_system_prompt` and top Claim Check Sheet rows surfaced directly inside Desktop GUI Handoff & QA.
- **Wave 85 live `$0` validation report (`docs/eval/wave85-kv-cache-and-agent-eval.md`)**: empirical Turn-by-Turn KV-cache speedup benchmarks, live bug-fix evidence, and honest cross-family blind A/B eval (`everyday:latest` vs `gemma4:e4b`).

## [0.9.0] - 2026-12-25

### Added
- **Native zero-dependency Rust Pi-style A+ Student agent harness (`src/harness.rs`, `--mode agent`, Wave 77)**: minimalist 6-tool workspace-scoped agent loop (`read_brief`, `read_source`, `write_section`, `edit_paragraph`, `run_checks`, `finish_draft`) with zero shell, network, or arbitrary filesystem access, parent-linked JSONL session tree (`work/<job-id>/harness-session.jsonl`, inspectable via `homeworky workflow <job-id> --session`), served-context-window compaction at 75% budget, deterministic `finish_draft` verification gate, dynamic tool phase progression, and guaranteed single-call synthesis fallback for small local models (`tests/wave77_pi_rust_agent_harness.rs`).
- **Section- and paragraph-scoped structured editing (`src/edits.rs`, Issue `#35`, Wave 76)**: engine-numbered `P1..Pn` document indexing preserving headings and backtick/tilde fenced code blocks, document-specific `EditSet::json_schema_for_doc` constraining `"id"` with an exact `"enum"` of valid paragraph IDs, exact-ID edit application (`draft/edits-<stage>.json`, `notes/edit-apply-stats.jsonl`), dynamic long-form outline section cap up to 12 sections, and automatic guarded whole-draft fallback (`tests/wave76_edits_and_claim_sheet.rs`).
- **Claim Check Sheet in `handoff.md` (`src/passages.rs`, `src/deliver.rs`, Issue `#36`, Wave 76)**: deduplicated, severity-sorted `## Claims to check` table showing claim status (`unsupported`, `unknown source`, `uncited`, `model note only`, `matched`), exact source title + locator, and matched passage excerpt, clearly labeled as lexical matching rather than formal verification.
- **Native Ollama `/api/chat` context & thinking controls + served context probing (`src/routes.rs`, `src/planner.rs`, Issue `#37`, Wave 75)**: probes Ollama `/api/ps` `context_length` and `llama.cpp` `/props` `n_ctx`, adds `--num-ctx <tokens>` and `--think auto|on|off` (disabling default thinking budgets on small models), and warns when CJK-aware estimated prompt + output tokens exceed the served window (`tests/wave75_context_timing_adaptive_policy.rs`).
- **Per-stage timing ledger, measured `StagePolicy`, and Rogan-Gladen judge calibration (`src/planner.rs`, `src/stats.rs`, `src/eval.rs`, Issue `#38`, Wave 75)**: records `elapsed_ms` and `finish_reason` in `ledger.jsonl`, writes `stage_timings` into `receipt.json`, adds `JudgeCalibration::calibrate`, and adds `homeworky eval --ablate research|refine|loop|polish --write-policy`.
- **Wired adaptive fast path (`--mode auto`, `--full-pipeline`, Issue `#40`, Wave 75)**: short direct tasks (`<= 180` words) take a 2-3 call fast path logging `adaptive-decisions.jsonl` with deterministic zero-call resume markers instead of running 13 calls.
- **Cross-surface UI/UX parity (Wave 81)**: Desktop GUI execution mode picker (`Auto`, `A+ Agent`, `Classic`), embedding-model filtering + served context hint in Routes/New Assignment, Claim Check Sheet / A+ Harness / Stage Timing visibility across CLI (`status`, `workflow --session`), Desktop GUI Handoff & QA, Native TUI Dashboard, and MCP (`status` + `resume` `mode`/`max_turns`).
- **Local `$0` empirical validation report (`docs/eval/wave78-agent-harness-local-eval.md`, Wave 78)**: 3 iterative refinement rounds on local CPU Ollama (`everyday:latest`, 4.2B Q4_K_M, `$0.00`) across English short-direct, Grade 10 Chemistry Lab + class library, Kindergarten Fill worksheet, French Lycee Terminale Maths/NSI, and live 5-paragraph `EditSet` JSON schema testing.

### Fixed and Hardened
- **Current provider pricing table & dated rules (`crates/homeworky-routes`, Issue `#32`, Wave 74)**: updated conservative reference pricing for `gpt-6-astra`, specific `gpt-5.x` tiers above `gpt-5`, `gpt-4.1-mini`, retired `claude-opus-4-1`/`4-0`, dated Gemini Flash and Gemini 4 Carbon cache-write rates, retired `grok-4-fast`, and Grok `>= 200k` long-context input escalation.
- **Live metered spend recording & cross-run weekly caps (`src/routes.rs`, `crates/homeworky-routes`, `crates/homeworky-gui`, Issue `#33`, Wave 74)**: wired `RouteAdapter::observed_call_cost_cents` into `ledger.jsonl` across every stage and `resolve_full_route_adapter_for_job` so prior job and workspace spend carries cleanly across runs and retunes (`tests/wave74_money_truncation_plan_versions.rs`).
- **Dynamic whole-draft token budgets & truncation protection (`src/qa.rs`, Issue `#39`, Wave 74)**: removed the hidden `.max(2400)` cap, added `whole_draft_max_tokens`, rejected truncated (`finish_reason=length`) or structurally regressed revisions while preserving earlier drafts and logging `notes/stage-warnings.jsonl` in `handoff.md`.
- **Custom `--local-url` probing, plan overrides, & embedding-model filtering (`src/planner.rs`, `src/cli.rs`, Issue `#41`, Wave 74)**: `homeworky plan` and `ensure_plan_written` probe the configured `--local-url`, respect `--model`/`--judge-model`/`--versions`/`--max-loops`, and skip embedding/reranker models.
- **Multi-version batching, distinct angles, & `--version-models` (`src/drafting.rs`, `src/deliver.rs`, Issue `#42`, Wave 74)**: batches all writer calls before any judge calls to prevent writer/judge model swaps, assigns distinct version angles/temperatures, records `versions_shared_route`, and supports `--version-models <m1,m2,...>`.
- **Bug hunt & security hardening (Waves 79-80)**: excluded backtick/tilde fenced code blocks from ALCE prose claim extraction, preserved math ellipses (`1 + 2 + ... + n`), hardened balanced JSON object extraction in `EditSet`, tightened `location_context` wording against city shoehorning, added `MAX_TOOL_CALLS_PER_TURN = 8`, branch sanitization, symlink rejection, secret scrubbing in `harness-session.jsonl`, `num_ctx` clamping, invalid model-ID rejection, and HTML/backtick/pipe escaping in the `handoff.md` Claim Check Sheet (`tests/wave79_bug_hunt_regressions.rs`, `tests/wave80_security_hardening.rs`).

## [0.8.3] - 2026-12-24

### Added
- **Linux ARM64 releases (`.github/workflows/release.yml`, `install.sh`)**: release archives, checksums and attestations now cover Linux ARM64, `install.sh` selects them, and CI runs Clippy and the tests on a Linux ARM64 runner.

### Fixed
- **Opening files from a Linux file manager (`crates/homeworky-gui`)**: the desktop entry passes files to `homeworky-gui`, which rejected them as unknown arguments and exited. It now stages them for drop-and-cook.
- **Window identity on Wayland (`crates/homeworky-gui`)**: the window now sets the application ID `homeworky`, so desktops can match it to its launcher and icon.
- **Flaky PDF sidecar test (`crates/homeworky-docs/tests/sidecar_pdf_bridge.rs`)**: two tests that write and run mock programs no longer overlap, which could fail with "Text file busy".

## [0.8.2] - 2026-12-23

### Hardened and Changed
- **Release provenance & installer verification (`.github/workflows/release.yml`, `install.sh`, `install.ps1`)**: added GitHub build provenance attestations (`actions/attest-build-provenance`), switched tagged releases to draft-before-publish, and updated the shell/PowerShell installers to enforce `gh attestation verify` pinned to `pueo-labs/homeworky/.github/workflows/release.yml` when `gh` is authenticated (with an explicit SHA-256-only notice when `gh` is absent or unauthenticated).

## [0.8.1] - 2026-12-21

### Fixed and Hardened
- **Whitespace obfuscation & standalone `unsafe` static-scan hardening (`src/code_verify.rs`, Wave 73)**: added `compact_operator_whitespace` and token-boundary `contains_standalone_keyword` to block space-split operator bypasses (`std :: fs`, `include_str ! (`, `open (`, `eval (`, `require ( 'fs' )`) and multi-line/standalone `unsafe\n{` blocks while preserving zero false positives on legitimate identifiers such as `is_unsafe_flag` or `reopened_score`.
- **Epistemic conflict-resolution reconciliation scoping (`src/synthesis.rs`, Wave 73)**: tightened `classify_conflict_item` so `ConflictResolutionStatus::Reconciled` requires same-paragraph co-citation or adjacent-paragraph cross-citation paired with explicit contrast cues, eliminating false-positive reconciliation from unrelated distant paragraphs.
- **Complete 4-surface QA parity on MCP `status` and `check` (`crates/homeworky-mcp`, Wave 73)**: surfaced `coherence_summary`, `conflict_resolution_summary`, and `has_citation_exports` in `StatusOutput`, and added `conflict_resolution`, `has_citation_exports`, and `code_safety_findings` to read-only `check` (`mode = "job"`), matching CLI, Native TUI, and Desktop GUI (`tests/wave73_security_synthesis_mcp_polish.rs`).
- Refreshed `docs/support-matrix.md` to reference current green 3-OS CI run `50968591063` and `homeworky 0.8.1`.

## [0.8.0] - 2026-12-21

### Added
- **Epistemic Evidence Matrix conflict-resolution auditing (`src/synthesis.rs`, `src/qa.rs`, `src/deliver.rs`, Wave 67)**: audits drafts during Stage 7 QA against `research/evidence-matrix.json`, classifying every flagged cross-source conflict as `Reconciled`, `BothCitedUnhedged`, `CherryPickedSingleSide`, or `NeitherCited`, persisting `notes/conflict-resolution.json`, surfacing `[conflict-cherry-picked]` QA warnings, and reporting summaries in `handoff.md`.
- **Publication-grade inferential statistics & Welch two-sample test (`src/data_checks.rs`, `src/cli.rs`, `crates/homeworky-mcp`, Wave 68)**: added pure-Rust regularized incomplete beta / Student-t CDF (`student_t_two_sided_p`, `student_t_crit_95`), OLS slope SE/`t`/`p`/95% CI, midrank tie-aware Spearman rank correlation (`spearman_rank_correlation`), and Welch's unequal-variance two-sample `t`-test + Hedges' `g` (`--welch-a <col> --welch-b <col>` on CLI `homeworky check --csv` and `welch_a`/`welch_b` on MCP `check`).
- **Cross-surface QA parity across CLI, TUI, and GUI (`src/cli.rs`, `crates/homeworky-tui`, `crates/homeworky-gui`, Wave 70)**: exposed coherence summaries, conflict-resolution summaries, citation export presence (`references.bib` / `references.csl.json`), and fenced-code static safety counts across `homeworky status`, `homeworky check <job-id>`, TUI Dashboard, and Slint Desktop Handoff & QA panels while preserving `config.embedding_model` in GUI route-settings saves.
- **Unified `v0.8.0` ablation benchmark suite (`tests/wave71_v080_ablations.rs`, Wave 71)**: benchmarks `100%` precision/recall across all 4 conflict-resolution classes, `< 1e-6` Student-t / OLS CI / Spearman / Welch / Hedges' `g` agreement against analytical references, and `0/5` FP + `8/8` TP hardened static code safety scanning.

### Hardened and Changed
- Hardened `scan_code_safety` in `src/code_verify.rs` (Wave 69) with quote-aware Python (`#`) and C-style (`//`, `/* ... */`) comment stripping and expanded static blocks for dynamic loading, file inclusion, and unsafe blocks (while keeping runtime secret-scrubbing verification intact), plus `BibTeX` `%`/newline/control-char escaping and key sanitization in `src/citations.rs`.
- Expanded `src/embeddings.rs` integration coverage (`tests/wave69_security_hardening_and_edge_coverage.rs`) covering multi-batch `/v1/embeddings` splitting, stale-dimension cache re-embedding, corrupt cache recovery, `1,024`-entry FIFO eviction, and `> 260`-chunk strided pool sampling (`src/embeddings.rs` line coverage raised from `73.98%` to `82.65%`).
- Verified workspace test coverage at **`85.53%` lines** (`37,883` lines total), **`81.96%` regions**, and **`84.22%` functions** via `cargo llvm-cov --workspace --locked --summary-only`, and synchronized docs, manifests, packaging metadata, and portable skills for `0.8.0`.

## [0.7.0] - 2026-12-21

### Added
- **Opt-in loopback local embedding hybrid retrieval with Reciprocal Rank Fusion (`src/embeddings.rs`, `src/passages.rs`, `src/retention.rs`, Issue `#30`, Wave 61)**: added zero-dependency `LocalOpenAiEmbeddingAdapter` strictly enforcing `http://127.0.0.1`/`localhost`/`[::1]` and `BillingPool::Local` against `/v1/embeddings`, exact `cosine_similarity`, Cormack `reciprocal_rank_fusion` (`k = 60`), content-addressed disk caching (`research/embeddings-cache.json`, bounded to `1,024` entries), optional `Config::embedding_model`, and deterministic offline fallback to BM25+ + MMR across Stages 2 and 4 (`research/retrieved-passages.json` `retrieval_mode`).
- **Opt-in sandboxed local code verification harness (`src/code_verify.rs`, `src/cli.rs`, Issue `#31`, Wave 62)**: added deterministic static safety pre-scanning (`scan_code_safety`) plus scrubbed-env (`env_clear()`), isolated ephemeral scratch-dir, wall-clock timeout-bounded verification (`python3`/`python`, `node`, `rustc`) gated explicitly behind `--allow-exec` via `homeworky check --code <path> [--lang python|node|rust] [--timeout-secs <n>] [--allow-exec] [--json]`.
- **Opt-in layout-preserving PDF and formula sidecar (`crates/homeworky-docs/src/sidecar.rs`, Issue `#31`, Wave 63)**: added bounded local `Docling` / `Marker` CLI integration (`ExtractOptions::pdf_sidecar`, `%PDF-` magic-byte check, symlink rejection, API-key scrubbing, wall-clock timeout, LaTeX math and GFM table counters) with transparent fallback to the pure-Rust PDF extractor.
- **Read-only MCP `check` tool (`crates/homeworky-mcp`, Wave 64)**: added stateless `check` tool covering `job` (citation support, global coherence, Evidence Matrix), `math`, `si_convert`, and `table` (Markdown/CSV/TSV stats + OLS) with zero subprocess execution or network calls.
- **Unified `v0.7.0` ablation suite (`tests/wave65_v070_ablations.rs`, Wave 65)**: benchmarks `0/4 -> 4/4` multi-topic paraphrase Recall@1 lift under Hybrid RRF, `0/5` FP + `5/5` TP static code scanning, and end-to-end Evidence Matrix + Coherence + citations + exact math/SI/OLS grounding.

### Fixed and Changed
- Fixed unit-exponent number filtering (`cm^3`, `kg/m^3`) in `src/synthesis.rs` (`extract_non_year_numbers`) so dimensional exponents no longer masquerade as overlapping data scalars when detecting `NumericDivergence`.
- Raised verified workspace test coverage to **`85.18%` lines** (`37,076` lines total), **`81.52%` regions**, and **`83.64%` functions** via `cargo llvm-cov --workspace --locked --summary-only`, and updated all workspace docs and portable skills for `0.7.0`.

## [0.6.0] - 2026-12-21

### Added
- **BM25+ retrieval with Maximal Marginal Relevance and SI-unit-aware factuality grounding (`src/passages.rs`, Wave 52)**: added Lv & Zhai BM25+ (`delta = 0.5`) lower-bound TF normalization, Carbonell & Goldstein `mmr_rerank_indices` (`lambda = 0.75`) budget selection eliminating duplicate-chunk crowding, and cross-module `extract_si_quantities` / `convert_si_quantity` verification accepting exact unit conversions (`2.45 g/cm^3 == 2,450 kg/m^3`) while strictly rejecting bad numbers or mismatched dimensions.
- **Bradley-Terry-Luce ranking, multiple-testing control, paired bootstrap CIs, and calibration (`src/stats.rs`, `src/drafting.rs`, `src/eval.rs`, Wave 53)**: added Hunter MM `fit_bradley_terry` tournament estimation (wired into `choose_best_candidate` for `>= 3` candidates), `holm_bonferroni_adjust`, `benjamini_hochberg_fdr`, deterministic `paired_bootstrap_mean_diff_ci_95` (surfaced as `stock_reduction_ci95` in `EvalReport`), `brier_score`, and `expected_calibration_error`.
- **`FSRS-4.5` DSR power-law spaced repetition (`src/tutor.rs`, Wave 54)**: added `FsrsRating` and `FsrsMemoryState` (`R(t, S) = (1 + (19/81)*t/S)^(-0.5)`, exact `R(S, S) = 0.90`, `interval_for_retention`, desirable-difficulty spacing updates) coupled onto `BktSkillState` alongside comprehensive `homeworky tutor` and `tutor notes` CLI lifecycle coverage.
- **Structured thematic Evidence Matrix and contradiction synthesis (`src/synthesis.rs`, `src/drafting.rs`, Issue `#26`, Wave 55)**: builds `research/evidence-matrix.json` and `research/evidence-matrix.md` across assignment tasks, flagging numeric divergence (respecting SI unit equivalence), explicit negation conflicts, and directional reversals, injected as bounded `<evidence_matrix_data>` into Stages 3 and 4.
- **Global cross-section coherence, repetition, and acronym auditor (`src/coherence.rs`, `src/qa.rs`, `src/deliver.rs`, Issue `#27`, Wave 56)**: emits `notes/coherence-report.json` and `handoff.md` summaries detecting 3-shingle paragraph duplication, unhedged cross-section directional contradictions, undefined repeated acronyms, and conflicting acronym expansions.
- **Pure-Rust RFC-4180 CSV/TSV and Markdown data-table statistical analyzer (`src/data_checks.rs`, `src/cli.rs`, Issue `#28`, Wave 57)**: computes exact `count`, `mean`, `median`, unbiased `sample_sd`, `min`/`max`, and paired `OLS` regression (`slope`, `intercept`, Pearson `r`, `R^2`) via `homeworky check --csv <path> [--x <col> --y <col>] [--json]` with symlink and 4 MiB file bounds.
- **Publication-grade citation formatting and `BibTeX` / `CSL-JSON` export (`src/citations.rs`, `src/deliver.rs`, Issue `#29`, Wave 58)**: added `APA 7`, `MLA 9`, `Chicago`, and `IEEE` in-text/bibliography formatters and Stage 9 post-deliverable emission of `output/<job-id>/references.bib` and `output/<job-id>/references.csl.json`.
- **Unified `v0.6.0` ablation benchmark suite (`tests/wave59_v060_ablations.rs`, Wave 59)**: validates MMR diversity, `0/5` FP + `5/5` TP SI-unit entailment, BTL/FDR/bootstrap/calibration/`FSRS` invariants, Evidence Matrix + Coherence + CSV OLS + `BibTeX`/`CSL-JSON` round-trips.

### Changed
- Raised verified workspace test coverage to **`85.53%` lines**, **`81.78%` regions**, and **`84.42%` functions** via `cargo llvm-cov --workspace --locked --summary-only`, updated [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md), and filed roadmap frontier issues `#30` and `#31`.

## [0.5.0] - 2026-12-21

### Added
- Exact SI dimensional analysis and scientific-notation arithmetic (`src/checks.rs`, `src/cli.rs`, Wave 47): added 7-axis SI rational exponent basis (`SiDimension`, `parse_si_unit`, `are_dimensionally_compatible`, `convert_si_quantity`, `verify_quantity_dimensional`) supporting prefixed units, compound expressions, and Celsius/Kelvin offset conversions; exact scientific-notation parsing in `ExactRat::parse`; right-associative `^`/`**` exponentiation with tighter binding than unary negation; and `homeworky check --allow-si-convert` / `--expected-unit` / `--convert-from --convert-to`.
- 2-parameter IRT adaptive testing and readability calibration (`src/stats.rs`, `src/quiz.rs`, `src/helpers.rs`, `src/qa.rs`, Wave 48): added 41-point Bayesian EAP `estimate_irt_eap` (`N(0,1)` prior on `[-4, 4]`), Maximum Fisher Information CAT item selection (`select_next_cat_item`, wired into `select_next_adaptive_question_index` and `estimate_quiz_readiness`), length-invariant `O(N)` `MATTR-50` lexical diversity, Flesch-Kincaid Grade Level (`FKGL`), Automated Readability Index (`ARI`), and `assess_level_readability_calibration` surfaced into Stage 7 `level_plausibility_note`.
- Quantitative deterministic ablation and benchmark suite (`tests/wave50_ablation_and_benchmarks.rs`, Wave 50): benchmarks Okapi BM25 (`MRR >= 0.90`, `> baseline + 0.30`), sentence-aligned factuality auditing (`FPR = 0.0`, `TPR = 1.0` across 6 defect classes), 10-item Max-Fisher CAT vs balanced fixed sequential baseline across 3 proficiency bands plus `1.0` primacy bias detection, and 10 exact STEM dimensional/algebraic checks.

### Fixed and Hardened
- Sentence-level entailment scoping (`src/passages.rs`, Wave 50): added `best_matching_evidence_sentence` and `matching_evidence_sentences` so unrelated negated sentences inside a multi-sentence passage do not poison adjacent supported claims in `find_negation_contradiction` and `find_directional_contradiction`.
- Local OCR subprocess and filesystem hardening (`crates/homeworky-docs/src/ocr.rs`, Wave 49): enforced `fs::symlink_metadata` symlink rejection, relative leading-dash filename protection (`./-name`), and concurrent bounded `stderr` drain with mock `tesseract` regression tests, alongside expanded coverage tests across `src/authority.rs`, `src/read_aloud.rs`, and `src/http.rs`.

### Changed
- Audited final workspace test coverage at **`84.58%` lines**, `80.48%` regions, and `83.19%` functions via `cargo llvm-cov --workspace --locked --summary-only`, and expanded [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md) with formal equations, ablation results, and scientific limits.

## [0.4.0] - 2026-12-21

### Added
- Strictly local vision-model intake (`src/vision.rs`, `homeworky intake --vision-model`, and desktop intake Vision Model input) supporting PNG, JPEG, and WEBP scans over loopback HTTP endpoints while keeping raw image files untouched in `brief/`.
- Local offline neural speech synthesis via Piper (`src/read_aloud.rs`, `homeworky read --piper-model --piper-bin --out`) with `.onnx` regular-file and symlink validation plus environment-stripped `stdin` text piping.
- Cross-surface Study Buddy tutor parity with Bayesian Knowledge Tracing mastery and pedagogy audits (`src/tutor.rs`, `crates/homeworky-tui` Tab 3, stateless session-only MCP `tutor` tool in `crates/homeworky-mcp`) featuring `BktSkillState`, `MasteryBand`, exponential forgetting-curve review scheduling, concept-anchored general tutoring with multilingual reasoning cues, and `LearnLM` 5-principle `PedagogicalAudit`.
- Okapi BM25 passage retrieval (`k1=1.2, b=0.75`), `FActScore`/`VeriScore` atomic claim decomposition and selective verifiability filtering, normalized exhaustive numeric grounding, bidirectional negation and directional antonym checks (`increase`/`decrease`, `allow`/`prohibit`, `before`/`after`), Stage 8 directional polish guards, and content-coherent `StageDigestManifest` source hashing (`src/passages.rs`, `src/qa.rs`, `src/adaptive.rs`).
- Psychometric evaluation statistics (`src/stats.rs`, `src/eval.rs`, `src/drafting.rs`): exact two-sided binomial sign-test `p`-values, Wilson 95% score intervals, Cohen's kappa, nominal and ordinal Krippendorff's alpha, `JudgeBiasDiagnostics` (primacy and verbosity bias rates), word-budget-calibrated `score_candidate_deterministic`, and position-consistent-only pairwise section judging.
- Formal methodology and limitations specification ([docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md)).

### Changed
- Audited workspace test coverage (`84.22%` lines, `80.73%` regions, `82.53%` functions), regenerated and verified all 6 desktop screenshots, and synchronized support matrix, CLI, security, architecture, methodology, roadmap, README, and skill docs.

## [0.3.0] - 2026-12-21

Deliverable reliability, QA-provenance binding, date-aware evidence verification, optional Study Buddy tutor, security hardening, and refreshed documentation (Waves 31 through 36).

### Added

- **Optional Study Buddy tutor pilot with learner-controlled memory (Wave 34, `src/tutor.rs`, `src/study_guide.rs`, `crates/homeworky-gui`, `crates/homeworky-tui`, `tests/wave34_study_buddy_tutor.rs`)**: added opt-in `homeworky tutor` (`Plain` first and `StudyBuddy` personas), `"Talk through the key lessons"` entry inside the Desktop Study Guide view, subtle TUI Study Guide pointer, concise grounded openers, guilt-free `stop`, approach switching (`Number Line`, `Visual Bar Model`, `Common-Unit Steps`), fraction mis-step diagnosis built on `ExactRational`, anti-parasocial and local-only boundaries, private `tutor-notes/<profile-id>/<course-id>.json` storage with preview-before-save approval, resurface Edit/Delete/Continue-without-note controls, bounded export/restore, and an offline held-out transfer evaluation.
- **Optional permission-gated fresh public web lookup and date-disambiguation checks (Wave 33, `src/sources.rs`, `src/passages.rs`, `src/deliver.rs`, `src/qa.rs`, `src/cli.rs`, `tests/wave33_fresh_web_lookup.rs`)**: added fresh web lookup when assignments need current public sources with minimal stripped queries, syndication deduplication, distinct `event_date` / `published_date` / `updated_date` and `WebSourceRole` metadata, frozen workspace web snapshots, and structured `web_lookup_status` surfacing in `handoff.md`, `receipt.json`, and `homeworky status`.
- **QA-bound handoffs, receipts, and claim-preserving diff guard (Wave 32, `src/qa.rs`, `src/passages.rs`, `src/deliver.rs`, `tests/wave32_handoff_qa_binding.rs`)**: bound `handoff.md`, `deliverable-meta.json`, and `receipt.json` to `draft/qa-checked-draft.md` SHA-256 provenance, rejected polish edits that drop negations, alter qualifier scope, or swap `[S<n>]` citations while keeping `qa-checked-draft.md` intact, and preserved zero-call resume on unchanged restarts.
- **Desktop screenshots gallery and documentation sync (Wave 36, `README.md`, `docs/screenshots.md`, `tests/wave36_docs_and_readme.rs`)**: narrowed `README.md` to two representative screenshots while moving all six views into [docs/screenshots.md](docs/screenshots.md), and synchronized docs and portable `SKILL.md` copies.

### Fixed

- **Atomic intake rollback and single-prefix CLI/MCP errors (Waves 31 & 35, `src/intake.rs`, `src/drafting.rs`, `src/deliver.rs`, `src/student_workflow.rs`, `src/cli.rs`, `crates/homeworky-mcp`, `tests/wave31_intake_and_cli_errors.rs`, `tests/security_and_bug_regressions.rs`)**: rolled back newly created `work/<job-id>/` folders when intake preflight or source reading fails, eliminated double `I/O error:` prefixes across CLI and MCP job commands, bounded temporal metadata and web-status readers, enforced symlink and 64-note bundle limits in `TutorNoteStore`, and synced `subcommand_help` flags.

## [0.2.0] - 2026-12-15

Major feature, workflow, native desktop studio, multilingual eval library, and 3-OS release milestone (Waves 11 through 30).

### Added

- **Human location, conversational notes, and academic-year class memory (Wave 30, `src/profile.rs`, `src/courses.rs`, `src/cli.rs`, `crates/homeworky-gui`, `docs/local-models.md`)**: plain location text such as `"Houston, TX, USA"` infers locale and culture when those fields are blank; `homeworky profile tell` stores local perspective notes; retune and `course remember` append a bounded learning-pattern ledger; classes carry an academic year (`--year`, Desktop Class Studio); and the local-model guide covers Ollama, LM Studio, Apple Silicon MLX, `llama.cpp`, vLLM, and `mistral.rs`.
- **One-line SHA-256-verified installers and automated 3-OS release publishing (`install.sh`, `install.ps1`, `.github/workflows/release.yml`, `tests/wave29_installers_and_release.rs`)**: added `install.sh` (macOS ARM64 & Linux x64) and `install.ps1` (Windows x64) installing `homeworky`, `homeworky-gui`, `homeworky-tui`, and `homeworky-mcp` with mandatory SHA-256 checksum verification prior to extraction, switched CI and release workflows to GitHub-hosted 3-OS runners (`ubuntu-latest`, `windows-latest`, `macos-latest`) for public release, and added automated GitHub Release asset publishing on `v*` tags.
- **20-assignment K-to-PhD & Professional multilingual eval library, optional animated Study Buddies, Desktop Class Context Studio, and MCP/TUI parity (`examples/01..20`, `src/eval.rs`, `src/fun.rs`, `crates/homeworky-gui/ui/buddy.slint`, `crates/homeworky-gui`, `crates/homeworky-mcp`, `crates/homeworky-tui`, `tests/wave27_library_buddies_and_parity.rs`)**: expanded the benchmark library to 20 assignments spanning Grades K through PhD & Professional in 6 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`, `de-DE`, `ko-KR`) via `homeworky eval --suite full-20 [--filter <text>] [--list]`; added optional pure-Slint animated Study Buddies (`Off`, `Pip`, `Byte`, `Nibble`, `Kitsune`, persisted in `config.json` and shared with the TUI footer via `b`); added the full Desktop `Classes` studio with PDF/DOCX/ODT ingestion and 1-click `Remember`; and added read-only `course_id` / `level_override` support to MCP `start`/`status`.
- **Study-first concept-notes wiring, source tiering, and multilingual polish (`src/deliver.rs`, `src/drafting.rs`, `src/passages.rs`, `src/helpers.rs`, `src/study_guide.rs`, `tests/wave26_pipeline_and_multilingual_polish.rs`)**: automatically distills `research/concept-notes.md` after Stage 2 and injects bounded `<concept_notes_data>` into Stages 3 and 4; distinguishes `[primary]` readings from `[model-note]` notes; extracts French, Spanish, and Japanese headers (ASCII `:` and full-width `：`); tailors `LabReport` and `ResearchPaper` Quick lessons; and removes the last non-test `.expect()` across all 6 crates.
- **Native 3-OS CI and release packaging (`.github/workflows/ci.yml`, `.github/workflows/release.yml`, `docs/eval/wave25-k-to-phd-local-eval.md`)**: verified Linux x64, Windows x64, and macOS ARM64 workspace `clippy` + `test` + binary smoke checks, and published measured before/after `$0` local Ollama evaluation results (`qwen2.5:14b` + `ministral-3:8b`) across Kindergarten Fill, Grade 10 Chemistry lab + class library, French Terminale Maths/NSI, and Japanese Koukou-2 Math/Info assignments.
- **Local per-class context library across assignments (`src/courses.rs`, `src/paths.rs`, `src/retention.rs`, `src/cli.rs`, `crates/homeworky-gui`, `tests/wave24_course_context_library.rs`)**: added permanent `<data-dir>/courses/<course-id>/` storage (protected from `prune` alongside `output/` and `profiles/`) for syllabi, textbooks, lecture notes, formula sheets, prior-work continuity, and remembered prior assignments (`homeworky course list|create|show|add-doc|attach|remember` and `homeworky intake --course <id>`), wired class context chips and Handoff badges into `homeworky-gui`, and enforced strict cross-class isolation, SHA-256 deduplication, and current-assignment rubric precedence.
- **A+ Student agentic workflow and 2026 Kindergarten-through-PhD examples & eval suite (`src/student_workflow.rs`, `src/eval.rs`, `docs/design/a-plus-student-workflow.md`, `examples/01..10`, `tests/wave23_student_workflow_and_evals.rs`)**: encoded the 7-step A+ student workflow (`DecodeTask`, `StudyAndDigest` distilling `research/concept-notes.md` before drafting, scaled `ScratchpadOrPlan`, `DraftInRegister`, `IndependentSelfCheck` including multilingual `verify_multiple_choice_answer`, `TargetedRepair`, and `FinalPolishAndDeliver`) across 8 automatically detected assignment archetypes via `homeworky workflow <job-id> [--write-notes] [--json]`; added 10 realistic 2026 runnable examples spanning Kindergarten through PhD in 4 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`) covering worksheets, multiple choice, math/algebra, science labs, formal proofs, coding/algorithms, and PhD literature reviews; and wired `homeworky eval --suite k-to-phd`.
- **Cross-surface Wave 18-21 parity, `System | Light | Dark` desktop themes, and arbitrary-column Markdown tables (`src/cli.rs`, `src/passages.rs`, `src/adaptive.rs`, `crates/homeworky-gui`, `crates/homeworky-tui`, `crates/homeworky-mcp`, `tests/wave22_surface_parity.rs`)**: added `homeworky check` CLI verification (`--math`, `--equation`, `--value`/`--unit`/`--expected`/`--sig-figs`, and job ALCE citation checks), `homeworky research --saved-web`, and shared `read_citation_support_summary` / `read_adaptive_decisions` reporting across CLI `status`, Desktop `Handoff & QA`, TUI Dashboard, and MCP `status`; upgraded `homeworky-gui` to native **System | Light | Dark** theme switching with OS appearance detection; upgraded `MarkdownView` to render arbitrary-column Markdown tables cleanly; and refreshed the 6 Light/Dark screenshots in a 2x3 `README.md` grid.

- **Pure-Rust document engine (`crates/homeworky-docs`, `unsafe_code = "forbid"`)**: bounded ZIP/XML/PDF safety guards, `.docx` text + rubric-table extraction, `<w:sdt>`/legacy form-field fill-in, pure-Rust Markdown-to-`.docx` export (zero `pandoc` needed), `.odt` extraction and ODF-compliant fill-in (preserving uncompressed `mimetype` at entry 0), `.pdf` text/`AcroForm` extraction with honest `ScannedOrImageOnly` classification, and an opt-in local `tesseract` CLI OCR bridge.
- **Isolated HTTPS/TLS metered route crate (`crates/homeworky-routes`, `unsafe_code = "forbid"`)**: direct `ureq 3.6` + `rustls` execution for explicitly opted-in metered routes (`openrouter`, `openai-api`, `anthropic-api`, `gemini-api`, `xai-api`) enforcing positive per-run and per-week USD spend caps, known integer-cent pricing, `max_redirects(0)`, scrubbed env-only keys, zero silent fallback, and `lint_quick_lessons`-guarded study-guide tutor enrichment.
- **Modern native Desktop Studio (`crates/homeworky-gui`, Slint 1.19.1)**: restrained neutral Light/Dark defaults alongside Phosphor Green and Amber CRT themes (persisted in `config.json` alongside Quiz tone and shared with `homeworky-tui`), structured Markdown rendering (`StyledText`, paper headers, tables, inline `<details>` disclosures), OS-wide drag-and-drop plus native OS `Browse Files...` dialog (`rfd` with pure-Rust `xdg-portal` on Linux), three-role file staging (`Assignment`, `Reading` indexed into Stage 2 `sources.jsonl`, and `Prior Example`), optional offline `tesseract` OCR toggle, `1/2 Versions` and `1/2 Loops` depth toggles, live 9-stage background drafting progress with post-delivery lint-guarded study-guide tutor enrichment, Personal Profile & Style Studio, one-click pure-Rust `Export .docx` (filling original `.docx`/`.odt` templates in Fill mode or composing `.docx` in Compose mode), sidebar assignment filter, job `Pin` protection, cited sources and receipt audit trail in `Handoff & QA`, keyboard shortcuts (`Ctrl+N`, `Ctrl+1..4`, `Escape`), in-app local endpoint and USD spend-cap settings with policy-gated opt-in route toggles, embedded native window icon, and cross-platform packaging assets (`Packager.toml`, icons, `.desktop`).
- **Rich personal profiles and live CLI routes (`src/profile.rs`, `src/routes.rs`, `src/deliver.rs`)**: optional `about_me`, `style_guide` (explicit assignment rules always win), and `writing_preferences`; opt-in CLI harness resolution (`codex`, `claude`, `gemini`, `grok`); `--nemalo-root`/`--nemalo-query`; `run_full_pipeline_with_progress`; and optional persisted `ui_theme` and `fun_tone` preferences in `config.json`.
- **Cross-surface qualification pilot and support matrix (`docs/support-matrix.md`, `tests/wave14_qualification_pilot.rs`)**: verified start -> clearly labeled draft -> QA/source inspection -> terminal refusal (`auto_rerouted: false`) -> resume recovery across CLI, Desktop, TUI, and MCP `2026-07-28`.

### Fixed and Hardened

- **Dependency refresh (`crates/homeworky-mcp`)**: bumped `rmcp` from 3.12.1 to 3.15.0 and refreshed `tokio` to 1.54.2 and `serde` to 1.0.230 within their existing ranges. The Rust toolchain stays on 1.100.1.
- **Release-candidate hardening (`src/cli.rs`, `src/courses.rs`, `src/passages.rs`, `install.sh`, `install.ps1`, `tests/wave30_ux_and_4090_refinements.rs`)**: location inference now runs after every `profile set` flag so `--location` before `--language` still matches the named language, while an explicit locale or culture and any already saved locale stay put; class single-line fields are control-stripped and length-capped before they reach `course.json` or the class brief, and `course create` rejects control characters with exit 2; ALCE accepts a number that appears in any passage of a cited source and still rejects a number that appears in no cited source; installers accept only `latest` or a slash-free `v*` tag; and the class status line includes the academic year when the job bind recorded one.
- **Local-eval deliverable cleanup (`src/deliver.rs`, `src/drafting.rs`, `src/passages.rs`, `src/qa.rs`, `tests/wave30_ux_and_4090_refinements.rs`)**: Stage 9 now strips `[T1, T2]` heading tags, line-leading `[T1]` task prefixes, and bold heading repeats that still carry an outline tag; drops multilingual header-slot sections, fenced Markdown tables, and internal `Research synthesis (...)` bibliography lines; treats `staff-engineer` and `professional:staff-engineer` as the same level; extracts locator citations such as `[S1, p4]`; checks numeric claims across the union of `[S1][S2]`; and raises the Stage 5-8 completion floor to 2400 tokens so long local drafts are not cut off.
- **Live K-to-PhD multilingual pipeline refinements (`src/helpers.rs`, `src/drafting.rs`, `src/qa.rs`, `src/deliver.rs`, `tests/wave25_live_eval_refinements.rs`)**: preserved indented sub-questions, sort items, formulas, and `A)`..`E)` multiple-choice options during `extract_numbered_tasks`; added multilingual (French, Spanish, Japanese) and STEM cues to `detect_output_mode` while keeping genuinely ambiguous prompts `None`; injected verbatim mapped tasks and `<class_context_data>` into Stage 3/4/7 prompts; hardened `should_accept_qa_fix` to reject blank-worksheet (`___`), Teacher `Answer Key`, and dropped `## ` heading regressions; and upgraded `write_fill_deliverable` `answers.json` extraction to match dedicated per-task sections reliably and strip duplicate leading H1 titles.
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
