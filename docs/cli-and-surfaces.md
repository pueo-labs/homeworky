# CLI and Surfaces Reference

`homeworky` is a single Rust engine (`src/`). Every interface -- CLI, portable Agent Skill, Agent Plugins 1.1 package, MCP `2026-07-28` server, native terminal UI, and pure native desktop app -- calls the same job folder, `requirements.json`, `questions.json`, `plan.json`, and `output/<job-id>/` contracts.

## 1. CLI (`homeworky`)

Zero external runtime dependencies.

### Global options

- `--data-dir <dir>` (or `--data-dir=<dir>`): overrides the platform data directory (`HOMEWORKY_DATA_DIR`, platform app data dir, or `.homeworky`). Also respects `output_dir` in `<data-dir>/config.json` while refusing any `output/` inside `work/`.
- `<subcommand> --help` / `-h`: prints usage for any individual subcommand and exits `0`.

### Commands

| Command | Summary | Key flags |
| --- | --- | --- |
| `stages` | Print the nine ordered pipeline stages (`intake` through `voice`). | None |
| `profile list` | List all local profiles under `<data-dir>/profiles/`. | None |
| `profile show <id>` | Show one local profile. | None |
| `profile set <id>` | Create or update a local profile (free-text Unicode Level or blank/unspecified). A plain `--location` infers locale and culture after the other flags on that command, and only when both fields are still blank. | `--name <name>`, `--level <text|unspecified>`, `--language <lang>`, `--location <place>`, `--locale <locale>`, `--culture <culture>`, `--course <course>`, `--style-guide <guide>`, `--writing-prefs <prefs>`, `--about <bio>`, `--note <note>` |
| `profile tell <id> <message>` | Append one local conversational note about interests or perspective. | None |
| `profile advance <id>` | Propose advancing a legacy grade/level profile (applies only after confirmation; never mutates custom text). | `--yes` |
| `course list\|create\|show\|add-doc\|attach\|remember` | Manage permanent per-class context libraries under `<data-dir>/courses/<course-id>/` (syllabi, textbooks, lecture notes, formula sheets, academic year, supersession via `--replaces`, and cross-assignment continuity). `remember` also records a short milestone on the bound profile. | `--title <title>`, `--instructor <name>`, `--year <year>`, `--term <term>`, `--style-guide <guide>`, `--notes <text>`, `--file <path>`, `--role <syllabus\|textbook\|lecture-notes\|formula-sheet\|rubric\|prior-work\|reference>`, `--replaces <M<n>>`, `--valid-from <date>`, `--valid-until <date>`, `--job <id>` |
| `routes` | Read-only probe of local loopback OpenAI-compatible server, env API keys, and official CLIs (`codex`, `claude`, `gemini`, `grok`, `retonr`). | `--local-url <url>`, `--json`, `enable <route> --accept-policy`, `disable <route>` |
| `intake` | Stage 1: preserve sources in `brief/`, auto-ingest `--reading` and plain-text `--attach` files into numbered `ProvidedReading` sources (`[S2..Sn]`), optionally transcribe local image scans via loopback vision model, bind profile (and optional class library), write `framing-brief.md`, `requirements.json`, and `questions.json`. | `--job <id>`, `--profile <id>`, `--course <course-id>`, `--file <path>`, `--reading <path>`, `--example <path>`, `--stdin`, `--attach <path>`, `--vision-model <model>`, `--local-url <url>`, `--link <url>`, `--date <date>`, `--level <override>` |
| `workflow <job-id>` | Classify the assignment archetype, generate the 7-step A+ student workflow plan, distill `research/concept-notes.md`, or render a multi-branch Pi-style ASCII harness session tree (`harness-session.jsonl`). | `--write-notes`, `--session`, `--json` |
| `review <job-id>` | Independent review of a finished draft. One fresh model call sees only the assignment and the draft. Findings must quote the draft, and results go to `work/<job-id>/review.json`. Exits `1` when no usable review came back. | `--model <model>`, `--route <id>`, `--local-url <url>`, `--num-ctx <n>`, `--think auto\|on\|off`, `--json` |
| `steer <job-id> "<note>"` | Queue a secret-scrubbed mid-flight steering instruction into `work/<job-id>/steering.jsonl` consumed cleanly at the next agent turn boundary without invalidating the KV-cache prefix or replaying on later retune branches. | `--json` |
| `status` | List all local jobs with milestone progress, effective level, citation support, Claim Check Sheet counts, A+ harness turns, stage timing totals, global coherence, conflict resolution, citation exports, stage digests, adaptive decisions, open questions, and pin state. | `[<job-id>]`, `--json` |
| `answer <job-id>` | Record a non-secret answer in shared `questions.json` (same file used by MCP `answer`). | `--id <Q1>`, `--value <answer>` |
| `plan` | Dry-run quota planner (zero model calls). Probes custom `--local-url` (including served context window), skips embedding and cloud-proxied models, estimates local wall-clock ETA from observed `work/*/ledger.jsonl` throughput, and aggregates workspace weekly spend. | `--job <id>`, `--local-url <url>`, `--model <m>`, `--judge-model <jm>`, `--versions <n>`, `--max-loops <n>`, `--write`, `--json` |
| `research` | Stage 2: preview (`--preview`) or ingest provided readings, saved offline web pages with optional event/published/updated dates and source role, optional local Nemalo book lookups (`content search` + `content read --evidence` + `library citation`), authorized transcripts, and fan-out research. | `--job <id>`, `--preview`, `--reading <path>`, `--saved-web <path> [url]`, `--event-date YYYY-MM-DD`, `--published-date YYYY-MM-DD`, `--updated-date YYYY-MM-DD`, `--source-role <role>`, `--transcript <path> [lesson-url]`, `--nemalo-root <dir>`, `--nemalo-query <q>`, `--route <id>`, `--local-url <url>`, `--model <model>` |
| `run <job-id>` | Execute Stages 2 through 9 (`--mode auto`: one direct draft and its checks for moderate work, every stage for work over 1,000 words or 3 pages, supplied readings and long forms such as a thesis; `--mode fast`: always one direct draft; `--mode agent`: Pi-style A+ harness; `--mode classic`: every stage) and deliver `output/<job-id>/` (deliverable first, then `study-guide.md`, `handoff.md` with Claim Check Sheet, `receipt.json` with `stage_timings`). An answer that stops at the output limit is continued at most twice. If its end is still missing, the deliverable and `handoff.md` say `Unfinished draft`. | `--model <model>`, `--judge-model <model>`, `--route <id>`, `--judge-route <id>`, `--local-url <url>`, `--mode <auto\|fast\|agent\|classic>`, `--max-turns <n>`, `--num-ctx <tokens>`, `--think <auto\|on\|off>`, `--full-pipeline`, `--versions <n>`, `--version-models <m1,m2>`, `--max-loops <n>`, `--retonr <path>`, `--docx`, `--tone <plain\|chill\|hype\|unhinged>`, `--review` (independent review of the finished draft; agent mode also makes at most one repair) |
| `resume <job-id>` | Resume an interrupted run cleanly using SHA-256 `stage-digests.json` verification (halts cleanly if a terminal refusal was recorded). | Same flags as `run` |
| `check` | [Inventory balance review](inventory.md), deterministic verification for exact math expressions (scientific notation & right-associative exponents), equations/domains, SI dimensional conversion & significant figures, RFC-4180 CSV/TSV descriptive stats + OLS slope CI/Student-t/Spearman `rho`/Welch two-sample `t`-test, [formulas in a Markdown draft](math.md) (`--formulas <draft.md>`), [static Python/Node/Rust source review](security.md#checking-assignment-code), or a job's BM25+/RRF + ALCE citation support, coherence, conflict resolution, echo-corroboration warnings, optional live `--nemalo-root` evidence-check verification, citation exports, and fenced-code safety scan. | `--math <expr> [--expected <val>]`, `--equation <lhs=rhs> --var <x> --value <val> [--forbid <v>]`, `--value <str> --unit <u1> --expected <val> [--expected-unit <u2>] [--allow-si-convert] [--sig-figs <n>]`, `--value <str> --convert-from <u1> --convert-to <u2>`, `--inventory <source.md> <draft.md> [--before <old.md>] [--source-table <n>] [--draft-table <n>] [--before-table <n>] [--cell <key>] [--tolerance exact|display-rounding]`, `--csv <path> [--x <col> --y <col>] [--welch-a <col> --welch-b <col>]`, `--code <path> [--lang python\|node\|rust]`, `<job-id> [--nemalo-root <dir>]`, `--json` |
| `retune <job-id>` | Rerun only stages affected by one-line feedback (optionally scoped to exact `[P<n>]` paragraphs affected by `--source-changed <S<n>>`, or creating a parent-linked `retune-NN` Pi-style agent branch under `--mode agent`), archiving earlier drafts/guides/handoffs in `work/<job-id>/versions/retune-NN/`. | `--feedback <text>`, `--source-changed <S<n>>`, `--route <id>`, `--model <model>`, `--mode <auto\|fast\|agent\|classic>`, `--max-turns <n>`, `--num-ctx <tokens>`, `--think <auto\|on\|off>`, `--local-url <url>`, `--tone <tone>` |
| `quiz <job-id>` | Opt-in `Quiz me` (20 or more mixed questions, or a shorter set for Kindergarten to grade 5, grounded in job sources, draft, and Quick lessons; never required or tracked across jobs). | `--sheet` (default), `--interactive`, `--limit <n>`, `--tone <tone>`, `--save` |
| `tutor <job-id>` | Opt-in Study Buddy tutor anchored to Quick lessons (`Plain` first or with a `StudyBuddy`, guilt-free `stop`, approach switching, learner-approved `tutor-notes/` memory, local-only optional route enrichment). `tutor notes` manages saved notes (`list`, `show`, `edit`, `delete`, `export`, `restore`). | `--plain`, `--buddy <pip\|byte\|nibble\|kitsune>`, `--course <id>`, `--without-note`, `--interactive`, `--hint`, `--example`, `--practice`, `--switch`, `--answer <text>`, `--explain <text>`, `--local-url <url>`, `--model <model>` |
| `read <job-id>` | Local-first read-aloud of `study-guide.md` via OS TTS (`say`, Windows SAPI, `spd-say`) or opt-in local neural `piper` ONNX voice synthesis with pauses before check answers. | `--2m`, `--15m`, `--full`, `--script`, `--piper-model <voice.onnx>`, `--out <speech.wav>`, `--piper-bin <path>` |
| `listen` | Turn speech into text on this computer with `whisper-cli` from whisper.cpp. Prints the words for you to check. See [voice input](voice-input.md). | `--file <speech.wav>`, `--record`, `--seconds <n>`, `--model <ggml-model.bin>`, `--whisper-bin <path>`, `--language <en>`, `--remember` |
| `eval` | Run held-out multi-level / multi-language blind A/B evaluation (`quick`, 10-assignment `k-to-phd`, 20-assignment `full-20`, or 30-assignment `full-30` suite, position-debiased AB/BA, supporting `--mode auto\|fast\|agent\|classic`) or measure stage ablations (`--ablate`, `--write-policy`). | `--writer-model <model>`, `--judge-model <other-family-model>`, `--mode <auto\|fast\|agent\|classic>`, `--max-turns <n>`, `--num-ctx <tokens>`, `--think <auto\|on\|off>`, `--suite <quick\|k-to-phd\|full-20\|full-30>`, `--filter <text>`, `--ablate <research\|refine\|loop\|polish>`, `--write-policy`, `--list`, `--local-url <url>`, `--json`, `--out <report.md>` |
| `eval --score <draft.md>` | Measure one draft without a model: assignment facts present and facts only in copied text, figures with no source, quotations that are not in the sources, arithmetic that does not recompute, and the word limit. Separate measurements, never a grade. | `--example <01-30>` or `--assignment <file>`, `--source <file>`, `--json` |
| `eval --compare <modes>` | Write drafts of the bundled examples in several ways (`one` plain call, `fast`, `auto`, `agent`, `agent-review`, `equal-tokens`) and measure each, with tokens, time, spread and how many drafts were cut off at the output limit. Run it again to continue after an interruption. `eval --rescore <folder>` measures saved drafts again without a model. | `--examples <14,26>`, `--writer-model <model>`, `--repeats <n>`, `--retry-failed`, `--dir <folder>`, `--num-ctx <tokens>`, `--think <auto\|on\|off>`, `--local-url <url>`, `--json`, `--out <file>` |
| `eval --review-set <develop\|held-out>` | Run the independent reviewer on drafts with known errors and count catches and false alarms. Without a model it checks the saved replies again. | `--writer-model <model>`, `--dir <folder>`, `--num-ctx <tokens>`, `--think <auto\|on\|off>`, `--local-url <url>`, `--json`, `--out <file>` |
| `pin <job-id>` / `unpin <job-id>` | Protect a `work/<job-id>/` folder from retention pruning. | None |
| `prune` | Retention check on `work/` (default 180 days, dry-run by default; never touches `output/`, `profiles/`, `courses/`, or `config.json`). | `--apply`, `--days <n>` |

### Local endpoint resolution order

All commands and companion binaries resolve the local OpenAI-compatible loopback URL in strict precedence order:
1. Explicit `--local-url <url>` flag
2. `HOMEWORKY_LOCAL_URL` environment variable
3. `local_endpoint` in `<data-dir>/config.json`
4. `http://127.0.0.1:11434`

## 2. Portable Agent Skill and Agent Plugins 1.1

- **Portable Agent Skill**: [`skills/homeworky/SKILL.md`](../skills/homeworky/SKILL.md) (validated in CI with `skills-ref validate`). Holds portable Agent Skills frontmatter and thin CLI routing only, with zero pipeline logic or credentials.
- **Agent Plugins 1.1 Package**: [`homeworky-plugin/`](../homeworky-plugin/plugin.json) bundles:
  - `plugin.json` (Agent Plugins 1.1 manifest)
  - `skills/homeworky/SKILL.md` (byte-for-byte identical copy, also validated in CI)
  - `mcp.json` (stdio MCP `2026-07-28` server descriptor)
  - `.claude-plugin/plugin.json` (Claude Code manifest shim)
  - `mcp.cursor.json` (Cursor MCP shim using `homeworky-mcp` on `PATH`)

Start with a verified, matching build of `homeworky` and `homeworky-mcp` on a trusted PATH. Check both versions before enabling the package. If either is absent or mismatched, stop. Do not install or fetch a substitute. The portable files target the [1.1.0 specification](https://github.com/agentplugins/agent-plugins-spec/blob/3d00b03add3144cf21697ece5b233cb2af41d886/spec/1.1.0.md). The host discovers components by location. Native adapters require separate host testing.

Install `homeworky-mcp` 0.15.2 or newer before enabling this plugin. The packaged stdio server passes `--checks-only`. It offers only the deterministic `check` tool for supplied math, unit conversion and table inputs. It rejects job IDs, job access, HTTP and data-directory overrides. No account, model, student record or shell invocation is needed. If a host cannot honor these arguments, leave the adapter disabled. The full job workflow below requires a separately authorized server or CLI session.

Automated offline qualification (`crates/homeworky-mcp/tests/agent_plugins_1_1_qualification.rs` and `tests/wave107_agent_plugins_1_1_cli_mcp_parity.rs`) verifies the Agent Plugins 1.1.0 `plugin.json` and `mcp.json` schemas, absence of hooks, byte-for-byte `SKILL.md` parity, clean temporary-profile launch with zero job-store writes, `--checks-only` capability and negative controls, and exact `math`/`si_convert`/`table` parity between `homeworky` and `homeworky-mcp`. External native host UI discovery remains a separate live host check.

## 3. MCP `2026-07-28` Server (`homeworky-mcp`)

Built in `crates/homeworky-mcp` on `rmcp 3.15.0` (keeping the core `homeworky` crate zero external dependencies).

### Transports

```console
homeworky-mcp [--data-dir <dir>]                         # stdio (default; diagnostics strictly on stderr)
homeworky-mcp [--data-dir <dir>] --http 127.0.0.1:8765   # loopback-only Streamable HTTP at /mcp
```

### Protocol capabilities and bounded tool grant

- Pinned to MCP revision `2026-07-28` (with `2025-11-25` fallback): supports mandatory `server/discover`, SEP-2243 `Mcp-Method`/`Mcp-Name` headers, SEP-2567 per-request `_meta`, SEP-2640 `skills/list` and `skills/get`, and `resources/read` for `homeworky://skills/homeworky/SKILL.md`.
- Advertises **neither `sampling` nor `roots`**.
- Streamable HTTP rejects non-loopback bind addresses, enforces `Host` allowlist (`localhost`, `127.0.0.1`, `::1`), and enforces `Origin` validation (403 on cross-origin browser requests).
- Serializes concurrent mutations per `job_id` with per-job async locks and offloads blocking I/O to `spawn_blocking`.

| MCP Tool | Purpose | Key inputs |
| --- | --- | --- |
| `plan` | Dry-run quota planner (`0` model calls) | `job_id`, optional `local_url`, `write` |
| `start` | Stage 1 intake + non-secret form elicitation schema (with `enum` choices) and optional read-only class attach | `job_id`, `profile_id`, `prompt_text` (<= 1 MiB), `explicit_date`, `course_id`, `level_override`, `overwrite` |
| `status` | Completed stages, effective level, attached class, ALCE citation support, Claim Check Sheet counts, A+ harness turns, coherence, conflict resolution, citation exports, stage-digest reuse, adaptive decision count, pending `questions.json` gaps, sibling `output/` paths, Quick lessons lint count | `job_id` |
| `answer` | Record a non-secret answer in shared `questions.json` | `job_id`, `question_id`, `value` |
| `resume` | Execute or resume Stages 2..=9 (`auto`, `agent`, or `classic`) against a local loopback server | `job_id`, `model`, `judge_model`, `local_url`, `mode`, `max_turns` (1..=24), `versions` (1..=5), `max_loops` (0..=10), `tone` |
| `receipt` | Read `work/<job-id>/receipt.json` (hosts, models, refusals, `retonr` limits) | `job_id` |
| `check` | Read-only deterministic verification (zero code execution or network calls; job mode includes citation support, coherence, evidence matrix, conflict resolution, citation exports, and fenced-code static safety) | `mode` (`job\|math\|si_convert\|table`), `job_id`, `expr`, `value`/`from_unit`/`to_unit`, `table_text`, `x_col`/`y_col`, `welch_a`/`welch_b` |
| `quiz` | Opt-in study sheet of 20 or more questions (fewer for Kindergarten to grade 5) with click-to-show answers | `job_id`, `tone` |
| `tutor` | Stateless opt-in Study Buddy tutor over Quick lessons (session-only; never reads/writes `tutor-notes/`) | `job_id`, `action` (`open\|hint\|example\|practice\|switch\|answer\|explain\|stop`), `input`, `buddy` |

## 4. Native Terminal UI (`homeworky-tui`)

Built in `crates/homeworky-tui` on `ratatui 0.30.2` and `crossterm 0.29.0`.

```console
homeworky-tui [--data-dir <dir>]
```

### Keybindings

- `1`-`5` or `Tab`: switch views (1: Jobs Dashboard, 2: Deliverable & Handoff, 3: Quick Lessons & Study Guide, 4: Opt-in Quiz Me, 5: Local Routes)
- `j` / `k` or `Down` / `Up`: select job on Dashboard, or scroll content on all reading/quiz/routes views
- `t`: cycle themes (`Dark`, `Light`, `Phosphor Green CRT`, `Amber CRT`)
- `s`: cycle Study Guide slice (`2 Minutes`, `15 Minutes`, `Full Study Guide`)
- `Space`: reveal or hide optional check / quiz answer (never gated)
- `u` (on Study Guide): toggle interactive Study Buddy tutor (`h` hint, `e` example, `p` practice, `w` switch approach, `i` enter answer + `Enter`, `n` continue without note, `x` stop)
- `n` / `p`: move to next or previous Quiz Me question
- `m`: cycle Fun Mode tone dial (`Plain`, `Chill`, `Hype`, `Unhinged`)
- `b`: cycle optional Study Buddy footer badge (`Off`, `Pip`, `Byte`, `Nibble`, `Kitsune`, persisted in `config.json`)
- `r`: reload jobs and local route inventory from disk
- `q`, `Esc`, or `Ctrl+C`: clean exit (RAII guard always restores raw mode and alternate screen)

## 5. Pure Native Desktop App (`homeworky-gui`)

Built in `crates/homeworky-gui` on `Slint 1.19.1` (`backend-winit`, `renderer-femtovg`, `renderer-software`, `accessibility` via `AccessKit`, Linux `fontconfig-dlopen`, native OS file dialog via `rfd`, embedded native window icon, zero Electron or webview). Links companion crates `homeworky-docs` (local `.pdf`/`.docx`/`.odt` extraction and pure-Rust `.docx` export) and `homeworky-routes` (optional spend-capped HTTPS metered routes). Includes the execution mode picker (`Auto`, `A+ Agent`, `Classic`), live turn/tool drafting banner with inline mid-flight steering, Handoff & QA Claim Check Sheet rows with one-click `Fix` prefill, and the optional native pixel-art Study Buddy Picker (off by default, with live `Try pose:` preview and persisted Reduced Motion zero-repaint mode). See [GUI spike](research/gui-spike.md) and [Desktop Screenshots](screenshots.md).

```console
homeworky-gui [--data-dir <dir>] [file...]
homeworky-gui [--data-dir <dir>] --render-screenshots <out-dir>
```

### Views and themes

- **Assignment workspace**: `Document` (rendered Markdown including arbitrary-column tables, Copy Markdown, pure-Rust `Export File` that fills original `.docx`/`.odt` templates in Fill mode or composes `.docx` in Compose mode, Open Folder, Pin/Unpin retention protection, and Resume actions), `Handoff & QA` (rendered handoff note including Claim Check Sheet, effective level, attached class badge with 1-click `Remember` into class history, ALCE citation support, Claim Check Sheet / A+ Harness / Stage Timing lines, global coherence, conflict-resolution summary, citation export indicator, digest-reuse and adaptive-decision panels, one-line Retune, QA summary, cited `sources.jsonl` entries, `receipt.json`/ledger audit trail, and inline `questions.json` answering), `Study Guide` (2-min, 15-min, full guide with inline clickable disclosures, non-blocking local OS read-aloud, and an optional `"Talk through the key lessons"` tutor drawer with preview-before-save memory controls), and `Quiz Me` (opt-in tone dial, Enter-to-check, never-gated reveal).
- **New Assignment (drag-and-drop and live drafting)**: native OS file drop anywhere in the window, native `Browse Files...` OS dialog, and keyboard file-path attach; local extraction of `.pdf`, `.docx`, `.odt`, `.md`, and `.txt` (with optional offline `tesseract` OCR toggle and optional local `Vision Model` loopback transcription input; scanned PDFs and screenshots stay untouched in `brief/`); three-role per-file toggle (`Assignment`, `Reading` indexed into Stage 2 `sources.jsonl`, or `Prior Example`); optional per-job Level override and saved `Class context` chips (`<data-dir>/courses/`); execution mode toggle (`Mode: Auto`, `Mode: A+ Agent`, `Mode: Classic`), `1/2 Versions`, and `1/2 Loops` depth toggles; embedding-filtered local model detection with probed context-window hint; profile/route/model selection; and live background progress with post-delivery lint-guarded tutor enrichment.
- **Class Context Studio (`Classes`)**: create and edit permanent per-class libraries (`<data-dir>/courses/<course-id>/`), including academic year, ingest `.pdf`/`.docx`/`.odt`/`.md`/`.txt` syllabi, textbooks, lecture notes, formula sheets, and prior work via `homeworky-docs`, and inspect remembered prior assignments across the term.
- **Sidebar, Study Buddies & keyboard shortcuts**: automatic assignment filter box when multiple jobs exist, optional animated pure-Slint Study Buddy sidebar card (`Off`, `Pip` owl, `Byte` CRT cube bot, `Nibble` focus cat, `Kitsune` citation fox; click to cycle helpful tips or dismiss anytime, persisted in `config.json` and shared with `homeworky-tui`), persisted theme and Quiz tone, and keyboard shortcuts (`Ctrl+N` new assignment, `Ctrl+1..4` job tabs, `Escape` dismiss modal/banner).
- **Profile & Style**: create/edit local profiles including free-text Unicode Level (with two-step confirmation for `Advance Level` on legacy canonical grades), language, plain location (locale and culture fill in when blank), default style guide, writing preferences, local "About You" notes, conversational perspective notes, and the remembered learning-pattern list.
- **Routes, Study Buddy Picker & About**: read-only local route inventory with refresh button, in-app Local Loopback Endpoint and per-run / per-week USD spend-cap controls, per-route `Enable`/`Disable` toggles backed by an explicit vendor policy confirmation banner, optional Study Buddy selector (`Off | Pip | Byte | Nibble | Kitsune`), plus an on-demand `About` dialog carrying `AboutSlint` royalty-free 2.0 attribution.
- **3 desktop themes**: `System` (follows [live desktop appearance](appearance.md) and labels the Dark fallback when unavailable), `Light`, and `Dark`.

## 6. Companion Engine Crates (`homeworky-docs` and `homeworky-routes`)

- **`crates/homeworky-docs`** (`unsafe_code = "forbid"`): pure-Rust `.pdf`, `.docx`, and `.odt` extraction (including rubric tables), package-preserving DOCX/ODT form fill-in, pure-Rust Markdown-to-`.docx` export, strict ZIP/XML/PDF size and entry caps, strictly local opt-in `tesseract` CLI OCR, and opt-in local `Docling` / `Marker` PDF layout and formula sidecar integration.
- **`crates/homeworky-routes`** (`unsafe_code = "forbid"`): isolated `ureq 3.6` + `rustls` HTTPS client for explicitly opted-in metered routes (`openrouter`, `openai-api`, `anthropic-api`, `gemini-api`, `xai-api`), enforcing positive per-run and per-week USD spend caps, known integer-cent pricing, zero redirects (`max_redirects(0)` + explicit `3xx` refusal), scrubbed environment-only keys, zero silent fallback, and preferred or fail-closed strict RFC 10024 `X25519MLKEM768` TLS 1.3 key exchange (`ring` + `libcrux-ml-kem`, zero CMake/NASM) with observable negotiated group/version diagnostics; see [hybrid-pq-tls.md](hybrid-pq-tls.md).
