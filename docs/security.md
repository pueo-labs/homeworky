# Security and Privacy Architecture

This document summarizes the concrete security, privacy, and trust-boundary controls enforced in the `homeworky` workspace. Binding project invariants live in [AGENTS.md](../AGENTS.md) and [non-goals.md](non-goals.md).

## 1. Local-First Network and Loopback Controls

- **Zero telemetry and zero phone-home**: `homeworky` makes no analytics, update-check, crash-report, or background network calls.
- **Strict loopback HTTP client (`src/http.rs`)**:
  - Accepts only `http://127.0.0.1`, `http://localhost`, and `http://[::1]`.
  - Resolves target hostnames and verifies `addr.ip().is_loopback()` before connecting (DNS-rebinding defense).
  - Rejects URL authority credentials (`user:pass@`), redacts any userinfo before formatting error strings, and rejects control characters, whitespace, `?`, `#`, `\`, or `..` segments in `base_path` (prevents CRLF HTTP request smuggling).
  - Enforces a 16 MiB response cap (`MAX_RESPONSE_BYTES`), checked integer addition on `Content-Length` and chunk sizes, strict rejection of conflicting `Content-Length` + `Transfer-Encoding` headers, and a total wall-clock request deadline (anti-Slowloris).
  - Never follows HTTP redirects.
- **MCP Streamable HTTP hardening (`crates/homeworky-mcp`)**:
  - Refuses non-loopback bind addresses (`!addr.ip().is_loopback()`).
  - Enforces loopback `Host` allowlist (`localhost`, `127.0.0.1`, `::1`) and `Origin` header validation (HTTP `403 Forbidden` on cross-origin browser requests).
  - Caps request prompt size (`1 MiB`), read-only `check` inputs (`256 KiB`, zero code execution or network access), `versions` (`1..=5`), and `max_loops` (`0..=10`), and serializes concurrent mutations per `job_id`.
  - Advertises neither `sampling` nor `roots` capabilities, keeps all diagnostics strictly on `stderr`, and restricts `course_id` on `start` to read-only attachment of existing local class libraries (never creates or mutates `profiles/` or `courses/`).

## 2. Filesystem, Symlink, and Retention Boundaries

- **Identifier validation (`src/paths.rs`)**: `validate_id` restricts job and profile IDs to `[A-Za-z0-9_-]{1,64}`, rejects leading `.` and `-`, rejects separators and non-ASCII, and rejects Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`) case-insensitively on all platforms.
- **Atomic and user-private writes (`src/paths.rs`, `src/profile.rs`, `src/retention.rs`)**:
  - State, schema, draft, and output files are written via sibling temporary files + `sync_all` + rename (`write_atomic`) to prevent crash truncation.
  - Local profiles (`profiles/<id>.json`), `config.json`, and approved tutor notes (`tutor-notes/<profile-id>/<course-id>.json`) use `0o600` file permissions and `0o700` parent directories on Unix.
  - **Study Buddy tutor memory & safety boundaries (`src/tutor.rs`, `crates/homeworky-mcp`)**: tutor sessions remain session-only in memory unless the learner explicitly previews and approves saving under `<data-dir>/tutor-notes/<profile-id>/<course-id>.json` (strictly outside `work/` and `output/`, separated into `preferences`, `observed_attempts`, and `tentative_guesses`, symlink-checked, profile/class-isolated, capped at 64 notes per restore bundle). Anti-parasocial, anti-secrecy, and integrity guards block fake feelings, grade guarantees, and concealment prompts; optional tutor LLM turns allow strictly `BillingPool::Local` routes, and MCP `tutor` runs strictly session-only without reading or writing `tutor-notes/`.
  - **Strictly local vision-model and embedding endpoints (`src/vision.rs`, `src/embeddings.rs`)**: enforce loopback-only URLs (`http://127.0.0.1`, `localhost`, `[::1]`) and `BillingPool::Local` before disk reads or requests; vision intake rejects symlinks, empty files, non-PNG/JPEG/WEBP magic bytes, and files over `10 MiB`, framing prompts as `<vision_intake_data>`, preserving raw scans in `brief/`, and keeping refusals terminal; local `/v1/embeddings` caps batch/payload lengths (`256` inputs, `2,000` chars) and bounds `<work-dir>/research/embeddings-cache.json` to `1,024` entries with offline BM25+ + MMR fallback.
  - **[Static code review](#checking-assignment-code) and bibliography escaping**. `BibTeX` export escapes `{`, `}`, `\`, and `%` and strips/collapses control characters (`\r`, `\n`, `\t`) and unsafe key delimiters so untrusted source metadata cannot inject synthetic `@misc`/`@article` entries.
  - **Local neural TTS (`src/read_aloud.rs`)**: `piper` synthesis validates regular non-symlink `.onnx` model paths and non-symlink WAV destinations, strips metered API keys from child processes, and pipes text via `stdin`.
  - **Voice input (`src/listen.rs`)**: recordings stay in memory, bounded to 120 seconds by the clock and by size, and reach `whisper-cli` through a pipe, so no audio file is written. Recorders and speech tools run in their own process group, which ends with homeworky on Unix (`src/tool_group.rs`). Tool and model paths that are URLs, network shares or `host:port` are refused, the model file must start with the whisper.cpp marker, and tool output is bounded and cleaned before it is shown.
- **`output/`, `profiles/`, and `courses/` protection (`src/paths.rs`, `src/retention.rs`, `src/courses.rs`)**:
  - `DataDir::with_output_root` resolves relative paths against CWD, canonicalizes the deepest existing ancestor, and compares case-insensitively on Windows to block any `output/` overlapping `work/`.
  - `homeworky prune` is dry-run by default and deletes only under `--apply`.
  - `validate_prunable_target` rejects `work/` if `work/` itself is a symlink, rejects any symlink job folder, rejects any canonical overlap with `output/`, `profiles/`, or `courses/`, and rejects any nested symlink inside a candidate job directory.
  - Per-class context libraries (`<data-dir>/courses/<course-id>/`) enforce strict cross-class isolation (materials from Class A are never loaded into Class B unless explicitly attached) and never override an explicit current-assignment rubric.
- **Bounded document parsing, OCR, and PDF layout sidecar (`crates/homeworky-docs`)**:
  - Enforces strict caps on `.pdf`, `.docx`, and `.odt` ingestion (`24 MiB` archive file limit, `16 MiB` single-entry / `48 MiB` total decompressed stream limits, `512` ZIP entry limit, path-traversal checks), runs opt-in local `tesseract` OCR (`crates/homeworky-docs/src/ocr.rs`) with `fs::symlink_metadata` symlink rejection, relative leading-dash filename guarding (`./-file`), API key environment variables stripped, and concurrent bounded `stderr` pipe draining, and supports opt-in local `Docling` / `Marker` layout and LaTeX sidecars (`crates/homeworky-docs/src/sidecar.rs`) with `%PDF-` magic-byte checks, `50 MiB` PDF / `8 MiB` output caps, stripped API keys, ephemeral output directories, wall-clock kills, and pure-Rust fallback.
- **Isolated HTTPS metered routes (`crates/homeworky-routes`)**:
  - Uses `ureq` + `rustls` with `max_redirects(0)` plus explicit `3xx` redirect refusal, rejects non-HTTPS remote URLs, reads API keys from environment variables only, scrubs keys, prefixes, and prompt text from error diagnostics, and enforces mandatory positive per-run and per-week USD spend caps before any network request.
  - Supports preferred hybrid and optional fail-closed strict TLS 1.3 hybrid post-quantum key exchange following RFC 10024 (`X25519MLKEM768`, `0x11EC`) via pure-Rust `libcrux-ml-kem` + `ring` (zero CMake/NASM), keeping hybrid confidentiality strictly distinct from classical X.509 `WebPKI` certificate authentication with no claim of PQ identity or NIST FIPS validation; see [hybrid-pq-tls.md](hybrid-pq-tls.md).

## 3. Credentials, Subprocesses, and Spend Caps

- **Zero credential harvesting (`src/routes.rs`)**: `homeworky` never reads, copies, stores, proxies, or forwards subscription login tokens or session cookies. API keys are checked for presence in the environment only and are never written to `work/`, `output/`, logs, or `receipt.json`.
- **Subprocess isolation (`src/routes.rs`, `src/retonr.rs`, `src/sources.rs`, `src/deliver.rs`, `src/read_aloud.rs`)**:
  - `strip_api_key_env` removes metered API key environment variables (`OPENROUTER_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `XAI_API_KEY`, `GROK_API_KEY`, `COHERE_API_KEY`, `MISTRAL_API_KEY`, `AZURE_OPENAI_API_KEY`, `HF_TOKEN`) from child processes (`codex`, `claude`, `gemini`, `grok`, `retonr`, `pandoc`, `nemalo`, and OS TTS helpers).
  - Official CLI harnesses receive untrusted prompts strictly via `stdin` (never argv), validate model identifiers (`is_safe_model_id`), apply least-privilege read-only/tool-disabled flags (`codex --ephemeral --sandbox read-only`, `claude --tools "" --no-session-persistence`, `gemini --approval-mode plan`, `grok --tools "" --disable-web-search`), and pass documented telemetry opt-outs (`DISABLE_TELEMETRY=1`).
  - `pandoc` `.docx` export runs strictly with `--sandbox --from=markdown-raw_html --output=<path> -- <markdown_path>` to prevent SSRF and arbitrary local file inclusion via Markdown image tags.
  - Local OS TTS (`speak_local`) pipes text via `stdin` on every system (macOS `say -f -`, Linux `spd-say --pipe-mode`, Windows PowerShell SAPI with `-NoProfile -NonInteractive`), so it is never in the process list. It strips NUL and control characters and the `!-!` mark that `spd-say` takes as a command.
  - `nemalo` lookups pass `<library>`, `--query=<query>`, `--asset=<asset_id>`, validated `--representation=<rep>` (`[A-Za-z0-9/_-]{1,48}`, no leading dash), validate `asset_id` before invoking `content read` or `library citation`, validate portable `nemaloevidence2:` / `nemaloevidence1:` tokens (`is_safe_nemalo_evidence_ref`, no leading dashes, whitespace, or control chars, <= 2,048 bytes) before passing `--ref=` to `library evidence-check`, and sanitize returned bibliographic fields.
  - Harness Tier-1 tool-output offloading writes only inside symlink-checked `work/<job-id>/notes/tool-outputs/` with ASCII-alphanumeric sanitized filenames.
  - `observe_local_throughput` (`src/planner.rs`) skips symlinked job directories and reads `ledger.jsonl` via `read_bounded_text_file`.
  - `find_in_path` skips empty `PATH` segments (no CWD hijack) and checks Unix executable permission bits.
- **Spend caps and terminal refusals (`src/planner.rs`, `src/deliver.rs`)**:
  - Hosted APIs and subscription CLIs stay disabled until explicit per-route opt-in (`homeworky routes enable <route> --accept-policy`).
  - Metered routes require both `paid_cap_per_run_cents` and `paid_cap_per_week_cents` plus positive known pricing (`pricing_cents_per_1k_tokens > 0`). Weekly spend aggregates across all `work/*/ledger.jsonl` files in the trailing 7-day window.
  - Policy refusals are terminal logged end states in `ledger.jsonl` and `receipt.json` (`auto_rerouted: false`); subsequent `resume` or `retune` calls halt cleanly rather than silently rerouting.

## 4. Untrusted Input, Prompt Injection, and Output Integrity

- **Untrusted data boundaries**:
  - Untrusted assignment text, section titles, and source excerpts are kept out of system instructions and delimited as data.
  - Class single-line fields (`title`, `instructor`, `academic_year`, `term`, `default_style_guide`, and material or history lines) are control-stripped, whitespace-collapsed, and length-capped before they are stored or interpolated into `research/course-context.md`. Syllabus notes keep newlines and tabs, drop other controls, and are capped. `homeworky course create` rejects control characters with exit 2.
  - `install.sh` and `install.ps1` accept only `latest` or a slash-free release tag (`v` plus letters, digits, `.`, `_`, `+`, and `-`) so `HOMEWORKY_VERSION` cannot retarget the download path.
  - `ProvidedReading` records store only sanitized file basenames in `url_or_citation` (never leaking local user home paths into model prompts), and Fill mode `original.txt` copies only regular `source-*.txt` files (never `sources-manifest.json`).
  - HTML-escaping is applied to untrusted fields interpolated inside `<details><summary>Show answer</summary>...</details>` blocks in `study-guide.md` and `quiz` sheets.
  - Terminal stdout output strips ANSI/OSC control characters from untrusted intake/quiz/read-aloud strings.
- **Typed authority and execution boundaries (`src/authority.rs`, `tests/wave20_authority_boundary.rs`)**:
  - Provenance roles (`ArtifactRole`: `TrustedSettings`, `ApprovedAssignment`, `QuotedReading`, `PriorExample`, `OcrDerivedText`, `DerivedIntermediate`, `UserProfileData`) stay distinct across intake, retrieval, drafting, QA, and retune.
  - User-approved assignment text may define deliverable constraints (rubric, length, citation style), never permissions; quoted readings inform cited content; prior examples, OCR text, and derived intermediates cannot self-promote into instructions or execution permissions.
  - Execution actions (`UseRoute`, `ChangeBudget`, `FetchWebUrl`, `AuthorizeNewSource`, `MutateProfile`, `WriteOutputPath`, `LaunchTool`, `SubmitWork`) require trusted `ExecutionAuthorization` from local `config.json` and explicit task scope, rechecked across restarts (`verify_route_authorized_for_run`) so revoked routes or web scopes take effect immediately without keyword-filtering legitimate poems, URLs, or imperative prose.
- **Deterministic guards**:
  - Stage 7 ALCE/atomic verification (`verify_draft_citation_support`) decomposes compound claims cleanly, enforces exhaustive normalized numeric grounding across cited sources, flags reverse-negation and directional-antonym flips, and records coherent stored-file SHA-256 hashes in `StageDigestManifest::compute` (`src/adaptive.rs`).
  - Stage 8 Polish diff guard (`verify_polish_diff_guard` + `check_polish_directional_preservation`) rejects empty outputs, altered/swapped/duplicated numeric facts (including negative signs and `[S10+]` multi-digit citation separation), altered direct quotes (ASCII, curly, guillemets), altered `[S<n>]` citation counts, and directional polarity inversions (`increase`/`decrease`, `allow`/`prohibit`, `before`/`after`).
  - Stage 7 QA fix rewrites strip unknown citations through `filter_citations_to_known_sources` before saving.
  - **Pi-style Rust A+ agent harness & `EditSet` boundaries (`src/harness.rs`, `src/edits.rs`, `src/deliver.rs`, Wave 80)**:
    - The 6 harness tools (`read_brief`, `read_source`, `write_section`, `edit_paragraph`, `run_checks`, `finish_draft`) operate strictly inside the current job's `JobLayout` with zero shell execution, zero arbitrary filesystem paths, and zero network calls.
    - Enforces `MAX_HARNESS_TURNS_CEILING = 24`, `MAX_TOOL_CALLS_PER_TURN = 8`, `MAX_SECTION_BODY_BYTES = 32 KiB`, `MAX_DRAFT_SECTIONS = 24`, `MAX_EDITS_PER_SET = 64`, `MAX_SESSION_BYTES = 512 KiB`, `MAX_STEERING_BYTES = 64 KiB`, sanitized branch names, control-character heading and steering-note rejection, symlink rejection on `work/`, `draft/`, `draft/best-snapshot.md`, `harness-session.jsonl`, `steering.jsonl`, and plain-text `--attach`/`--reading` intake files (`symlink_metadata` + `MAX_TEXT_FILE_BYTES` checked before reading), secret prefix scrubbing (`sk-`, `Bearer `, `AIza`, `gsk_`, `xai-`, `ghp_`, `github_pat_`, `or-v1-`) before writing session or steering entries, `num_ctx` clamping (`1,024..=1,048,576`) and invalid model-ID rejection on local HTTP adapters, checked integer pixel-buffer allocation in `crates/homeworky-gui/src/buddies.rs`, and HTML/pipe/backtick/control-character escaping in `handoff.md` Claim Check Sheet cells.
  - Video platform scraping (`refuse_video_scrape`) is unconditionally refused.
  - Local-only routes (`LocalOpenAiAdapter`, `probe_local_openai`) fail closed on cloud-proxied model tags (`:cloud`, `-cloud`, `/cloud`) and Ollama `/api/tags` `remote_host`/`remote_model` metadata so loopback alone can never silently route local `$0` runs to remote cloud billing.
  - Memory safety: `#![forbid(unsafe_code)]` across `homeworky`, `homeworky-docs`, `homeworky-routes`, `homeworky-mcp`, and `homeworky-tui` (`deny` in `homeworky-gui` due to Slint's generated `ItemTreeVTable_static!` macro).

## Checking assignment code

On Linux, macOS and Windows, the CLI and library scan text only. The MCP
check stays read-only. No platform has a supported OS isolation backend for
assignment code. The previous temporary directory, filtered environment,
proxy settings and time limits left host file access, network access and
child processes outside any enforced boundary. The assignment runner has
been removed. No VM, container, interpreter or paid route is required.

Select a single UTF-8 Python, JavaScript or Rust file up to 256 KiB.
`homeworky check --code example.py --json` rejects a symlink at the final
path component and requires a regular file. The scanner searches for common
patterns. It does no compilation, dependency loading or evaluation. Read
the findings yourself. A model suggestion, skill example or lack of
warnings grants no permission to run the file.

The version 2 receipt records the source language, byte count, single-source
scope and whether execution was requested. It includes no source body or
input path. Execution is always disabled. The isolation backend and exit
code are null, the process never starts, and both runtime and program output
budgets are zero.

| Status | Meaning |
| --- | --- |
| `static_only` | No listed pattern matched. Correctness and safety remain unknown. |
| `blocked_by_static_scan` | Check the warnings. This takes precedence even if execution was requested. |
| `execution_unavailable` | A legacy `--allow-exec` request was refused. Setting a timeout cannot enable it. |

All three return exit 1 and `passed=false` because no executable result
was verified. If you choose to run trusted code independently, review the
exact source and inputs first. Keep untrusted code outside that workflow.
