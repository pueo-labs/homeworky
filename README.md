<p align="center">
  <img src="crates/homeworky-gui/assets/icon.svg" alt="homeworky logo" width="84" height="84" />
</p>

<h1 align="center">homeworky</h1>

Local-first, quota-aware multi-route Rust drafting pipeline that turns an assignment, worksheet, or long-form brief and a local profile into one reviewed draft to consider, plus a study guide and handoff note.

Drop a PDF, Word document (`.docx`), OpenDocument (`.odt`), Markdown, text, or screenshot. Intake builds a framing brief, asks only for gaps it cannot infer, studies your readings and per-class materials, plans from multiple perspectives, drafts, verifies against the rubric and citations, and writes the deliverable first to permanent `output/<job-id>/`. Everything stays on your machine unless you enable a route.

The level adapts to your free-text profile from Kindergarten worksheets through PhD research papers and engineering RFCs, in your language and conventions. Optional extras (Quick lessons, Quiz me, local read-aloud, and animated Study Buddies) come strictly after the deliverable and never gate or delay it.

The output is an exceptional draft. What you do with it is your choice and your responsibility: review it, refine it, redo it, or use it. People can decide for themselves. That choice belongs to you, not to a provider that thinks it knows better. The maker of this project is not in school anymore, built the tool they would want if facing that crunch, and chose to share it. Obviously, if you are in school, using AI to generate responses may not align with your school's or instructor's policy; knowing and following those rules is entirely up to you. See [docs/why.md](docs/why.md) and the [origin story](docs/origin.md).

> **Responsibility and disclaimer:** Don't use homeworky for anything illegal. Follow the rules of your school, instructor, or employer. You are solely responsible for verifying every claim, calculation, citation, and final deliverable. Rubric checks rank revisions only and are never predicted grades. Provided "AS IS" under the [Apache-2.0 License](LICENSE) with no warranties or liability. This is not legal advice.

## Interface

One Rust engine powers every surface: CLI, native TUI, pure native Windows/Linux/macOS desktop app (`homeworky-gui` on Slint with **System**, **Light**, and **Dark** themes, zero Electron or webview), MCP `2026-07-28`, portable Agent Skills, and Agent Plugins 1.0.

| Deliverable & Markdown Tables (Dark) | Drag-and-Drop & Level Override (Light) |
| :---: | :---: |
| [![Rendered Markdown lab report deliverable in Dark theme](docs/screenshots/gui-dark-deliverable.png)](docs/screenshots/gui-dark-deliverable.png) | [![Drag-and-drop file staging, per-job level override, and live progress in Light theme](docs/screenshots/gui-light-drop-cook.png)](docs/screenshots/gui-light-drop-cook.png) |

See [docs/screenshots.md](docs/screenshots.md) for the full desktop gallery (Handoff & QA, Profile Studio, Quick Lessons, Local Routes, and native pixel-art Study Buddies).

## Quick Install

Install the latest release binaries (`homeworky`, `homeworky-gui`, `homeworky-tui`, `homeworky-mcp`) with SHA-256 checksum and GitHub build provenance verification (when `gh` is authenticated):

**macOS (ARM64) & Linux (x64, ARM64):**
```sh
curl -fsSL https://raw.githubusercontent.com/pueo-labs/homeworky/main/install.sh | sh
```

**Windows (PowerShell, x64):**
```powershell
irm https://raw.githubusercontent.com/pueo-labs/homeworky/main/install.ps1 | iex
```

Or run directly from source with Rust (toolchain pinned in `rust-toolchain.toml`):
```console
cargo run -p homeworky-gui --locked     # pure native desktop app
cargo run -p homeworky-tui --locked     # keyboard-first terminal UI
cargo run -p homeworky --locked -- stages
```

## Pipeline

Each job runs in `<data-dir>/work/<job-id>/` (180-day default retention, inspectable and resumable via SHA-256 input digests) and writes permanent results to sibling `<data-dir>/output/<job-id>/` (never auto-deleted).

```mermaid
flowchart LR
    S1["1. Intake & Framing"] --> S2["2. Sources & Class Library"]
    S2 --> S3["3. Perspectives & Outline"]
    S3 --> S4["4. Build Draft"]
    S4 --> S5["5-6. Refine & Gap Loop"]
    S5 --> S7["7. Rubric & ALCE QA"]
    S7 --> S8["8. Diff-Guarded Polish"]
    S8 --> S9["9. Voice & Output"]
    S5 -.->|"gap"| S2
    S7 -.->|"missed rule"| S4
```

Full stage contracts, quota planning, adaptive subject checks, and authority boundaries live in [docs/architecture.md](docs/architecture.md) and [docs/design/a-plus-student-workflow.md](docs/design/a-plus-student-workflow.md).

## Highlights

- **Native Pi-style Rust A+ Student agent harness & adaptive fast path**: Choose `--mode auto` (routes short zero-source tasks and elementary narratives through a tight 2-3 call fast path and uses the full pipeline for long/sourced work), `--mode agent` (minimalist zero-dependency 6-tool workspace-scoped agent loop with static KV-cache-safe tool prefixes proven 7.2x-7.6x faster on Turn 2, Step-Wise Rubric-as-Reward (`SRaR`) `0-100` live scoreboard, Best-of-Last-K automatic rollback protection, composable `HarnessHook` extensions, `<1ms` instant ALCE + unit-aware & percentage-error auto-math micro-checks, live streaming progress, mid-flight `homeworky steer`, parent-linked multi-branch `harness-session.jsonl` trees via `homeworky workflow <job-id> --session`, branched `retune --mode agent`, `eval --mode agent`, semantic `PROGRESS` compaction, and deterministic `finish_draft` self-checks), or `--mode classic`, across CLI, Desktop GUI, and MCP. Long-form drafts (`> 1,200` words) use enum-constrained exact-ID `EditSet` paragraph editing (`src/edits.rs`) so papers survive past 2,000+ words without whole-draft truncation, and every `handoff.md` and Desktop GUI Handoff & QA view surfaces a deduplicated **Claims to check** table (`## Claims to check`) with one-click GUI claim repair.
- **Local-first and private**: Works 100% offline with Ollama (including native `/api/chat` `--num-ctx` / `--think off` and `/api/ps` context-window probing), LM Studio, Apple Silicon MLX (`mlx-lm`), `llama.cpp` (`/props` `n_ctx` probing), vLLM, or `mistral.rs` ([docs/local-models.md](docs/local-models.md)). Zero telemetry, zero phone-home, zero token scraping. Hosted/metered routes stay off until you opt in with explicit per-run and per-week USD caps tracked per call in `ledger.jsonl` ([docs/security.md](docs/security.md)).
- **Human profiles, conversational perspective & multi-year growth**: Set your free-text Level (`"Kindergarten"`, `"10th grade honors"`, `"Gymnasium Q2"`, `"PhD"`), plain location (`"Houston, TX, USA"` instead of raw locale codes), chat naturally about yourself and your perspective, and organize classes by academic year (`<data-dir>/courses/`) or run 1-off assignments. Over semesters and years, homeworky locally remembers your classes and preferred refinements so drafts improve with you ([docs/profiles.md](docs/profiles.md), [docs/output-and-retention.md](docs/output-and-retention.md)).
- **Filled worksheets, local vision scans, layout-preserving PDFs, or formatted papers**: Handles Fill-in-place worksheets (including native pure-Rust `.docx`/`.odt` template filling and `.docx` export), strictly local loopback vision transcription for handwritten scans (`--vision-model` or Desktop Studio input), opt-in local `Docling` / `Marker` Markdown+LaTeX PDF layout extraction sidecars (`homeworky-docs`), as well as composed essays, lab reports, proofs, coding tasks, and policy briefs.
- **Deliverable first, optional study extras second**: Every job delivers the primary draft first, followed by a QA-bound `handoff.md`, `receipt.json` (with one-line `retune`), and `references.bib` / `references.csl.json` citation exports (`APA 7`, `MLA 9`, `Chicago`, `IEEE`). Research and QA combine Okapi BM25+ (`delta = 0.5`), optional loopback `/v1/embeddings` Reciprocal Rank Fusion (`k = 60`), and MMR (`lambda = 0.75`) retrieval, pre-outline Evidence Matrix contradiction synthesis (`research/evidence-matrix.json`) and Stage 7 conflict-resolution auditing (`notes/conflict-resolution.json`), sentence-scoped atomic `FActScore`/`VeriScore` citation auditing (`notes/citation-support.json`), global cross-section coherence/acronym/repetition audits (`notes/coherence-report.json`), Bradley-Terry-Luce + Holm-Bonferroni/BH-FDR multi-draft ranking, exact SI dimensional/algebraic/unit-conversion, RFC-4180 CSV/Markdown inferential statistics (OLS 95% CIs, Student-t `p`-values, tie-aware Spearman `rho`, Welch's `t`-test + Hedges' `g`), and opt-in sandboxed local code checks (`homeworky check` / `--csv` / `--welch-a` / `--welch-b` / `--code --allow-exec`, plus read-only MCP `check`), optional permission-gated fresh web lookup (`--saved-web`, `--event-date`, `--published-date`, `--updated-date`), and a level-matched `study-guide.md` opening with skippable **Quick lessons**, optional **Quiz me** (2PL IRT adaptive selection), local OS or Piper neural **Read aloud** (`--piper-model`), optional **Study Buddy tutor** (`homeworky tutor` with coupled `FSRS-4.5` spaced repetition + BKT mastery tracking and `LearnLM` pedagogy audits across CLI, GUI drawer, TUI `u`, and stateless MCP `tutor`; memory stays session-only unless approved in `tutor-notes/`), and animated **Study Buddies** ([docs/design/quick-lessons.md](docs/design/quick-lessons.md)).
- **20-assignment K-to-PhD multilingual eval library & psychometric diagnostics**: Benchmark local GPU models `$0` across 20 assignments spanning Kindergarten through PhD & Professional in 6 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`, `de-DE`, `ko-KR`) via `homeworky eval --suite full-20` with exact sign tests, Wilson 95% CIs, Cohen's kappa, and primacy/verbosity bias diagnostics ([examples/README.md](examples/README.md), [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md)).
- **Clean boundary with [retonr](https://github.com/blisspixel/retonr)**: `homeworky` writes sourced, level-matched drafts; optional voice copy-editing belongs to `retonr`. Neither claims AI detector bypasses ([docs/non-goals.md](docs/non-goals.md)).

## Quick Start (CLI)

```console
homeworky profile set me --name "Alex Rivera" --level "10th grade honors" --language English --location "Houston, TX, USA" --style-guide APA
homeworky course create chem-201 --title "Chemistry 201" --instructor "Dr. Patel" --year 2026-2027 --term "Fall 2026"
homeworky course add-doc chem-201 --file lab-guide.md --role textbook --title "Lab Guide"
homeworky intake --job lab-1 --profile me --course chem-201 --file examples/05-grade10-density-lab-and-mcq-en.md --reading lab-notes.txt
homeworky plan --job lab-1 --write
homeworky run lab-1 --mode agent --model qwen2.5:14b --judge-model ministral-3:8b --local-url http://127.0.0.1:11434
homeworky check lab-1
homeworky course remember chem-201 --job lab-1
homeworky eval --suite full-20 --list
```

Full CLI, Desktop GUI, Native TUI, MCP `2026-07-28`, Agent Skill, and Agent Plugin commands live in [docs/cli-and-surfaces.md](docs/cli-and-surfaces.md).

## Documentation

| Topic | Document |
| --- | --- |
| Running local $0 models (Ollama, LM Studio, Apple Silicon MLX, llama.cpp) | [docs/local-models.md](docs/local-models.md) |
| Complete CLI, GUI, TUI, MCP, Skill, and Plugin reference | [docs/cli-and-surfaces.md](docs/cli-and-surfaces.md) |
| Desktop screenshots gallery (workspace, QA, & pixel-art Study Buddies) | [docs/screenshots.md](docs/screenshots.md) |
| Architecture, 9 stages, quota planner, and authority boundaries | [docs/architecture.md](docs/architecture.md) |
| A+ Student 7-step agentic workflow | [docs/design/a-plus-student-workflow.md](docs/design/a-plus-student-workflow.md) |
| 20-assignment K-to-PhD multilingual examples & local benchmarks | [examples/README.md](examples/README.md) |
| Security, privacy, spend caps, and isolation | [docs/security.md](docs/security.md) |
| Profiles, free-text levels, and locale rules | [docs/profiles.md](docs/profiles.md) |
| Output modes, `courses/`, and 180-day `work/` retention | [docs/output-and-retention.md](docs/output-and-retention.md) |
| Quick lessons, Quiz me, fun mode, and Study Buddies | [docs/design/quick-lessons.md](docs/design/quick-lessons.md) |
| Why homeworky & origin story | [docs/why.md](docs/why.md), [docs/origin.md](docs/origin.md) |
| Boundaries and non-goals | [docs/non-goals.md](docs/non-goals.md) |
| Support matrix & cross-surface qualification pilot | [docs/support-matrix.md](docs/support-matrix.md) |
| Roadmap (Waves 0 through 91 + future waves) | [ROADMAP.md](ROADMAP.md) |
| Retrieval, factuality, psychometrics, and tutoring methodology | [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md) |
| Local `$0` evaluation reports | [Wave 8](docs/eval/wave8-local-eval.md), [Wave 17](docs/eval/wave17-local-eval.md), [Wave 25](docs/eval/wave25-k-to-phd-local-eval.md), [Wave 78](docs/eval/wave78-agent-harness-local-eval.md), [Wave 85](docs/eval/wave85-kv-cache-and-agent-eval.md), [Wave 91](docs/eval/wave91-srar-attach-and-cross-family-eval.md) |
| Open questions & research index | [docs/open-questions.md](docs/open-questions.md), [docs/research/README.md](docs/research/README.md) |
| Release changelog & contributor rules | [CHANGELOG.md](CHANGELOG.md), [AGENTS.md](AGENTS.md) |

## Development

```console
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p homeworky --locked --quiet -- stages
```

Source code is licensed under [Apache-2.0](LICENSE).
