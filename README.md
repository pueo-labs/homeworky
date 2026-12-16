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

| Deliverable & Markdown Tables (Dark) | Handoff, Citation Support & Digest Reuse (Dark) | Drag-and-Drop & Level Override (Light) |
| :---: | :---: | :---: |
| [![Rendered Markdown lab report deliverable in Dark theme](docs/screenshots/gui-dark-deliverable.png)](docs/screenshots/gui-dark-deliverable.png) | [![Handoff, ALCE citation support, effective level, and adaptive checks in Dark theme](docs/screenshots/gui-dark-handoff-qa.png)](docs/screenshots/gui-dark-handoff-qa.png) | [![Drag-and-drop file staging, per-job level override, and live progress in Light theme](docs/screenshots/gui-light-drop-cook.png)](docs/screenshots/gui-light-drop-cook.png) |
| **Profile & Free-Text Level Studio (Light)** | **Quick Lessons & Read Aloud (Dark)** | **Local-First Routes & Spend Caps (Light)** |
| [![Personal Profile and free-text Level studio in Light theme](docs/screenshots/gui-light-profile.png)](docs/screenshots/gui-light-profile.png) | [![15-minute Quick lessons with inline revealed check answer in Dark theme](docs/screenshots/gui-dark-quick-lessons.png)](docs/screenshots/gui-dark-quick-lessons.png) | [![Local-first routes inventory, loopback endpoint, and USD spend caps in Light theme](docs/screenshots/gui-light-routes.png)](docs/screenshots/gui-light-routes.png) |

## Quick Install

Install the latest release binaries (`homeworky`, `homeworky-gui`, `homeworky-tui`, `homeworky-mcp`) with SHA-256 verification:

**macOS (ARM64) & Linux (x64):**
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

- **Local-first and private**: Works 100% offline with Ollama, LM Studio, Apple Silicon MLX (`mlx-lm`), `llama.cpp`, vLLM, or `mistral.rs` ([docs/local-models.md](docs/local-models.md)). Zero telemetry, zero phone-home, zero token scraping. Hosted/metered routes stay off until you opt in with explicit per-run and per-week USD caps ([docs/security.md](docs/security.md)).
- **Human profiles, conversational perspective & multi-year growth**: Set your free-text Level (`"Kindergarten"`, `"10th grade honors"`, `"Gymnasium Q2"`, `"PhD"`), plain location (`"Houston, TX, USA"` instead of raw locale codes), chat naturally about yourself and your perspective, and organize classes by academic year (`<data-dir>/courses/`) or run 1-off assignments. Over semesters and years, homeworky locally remembers your classes and preferred refinements so drafts improve with you ([docs/profiles.md](docs/profiles.md), [docs/output-and-retention.md](docs/output-and-retention.md)).
- **Filled worksheets or formatted papers**: Handles Fill-in-place worksheets (including native pure-Rust `.docx`/`.odt` template filling and `.docx` export) as well as composed essays, lab reports, proofs, coding tasks, and policy briefs.
- **Deliverable first, optional study extras second**: Every job delivers the primary draft first, followed by a concise `handoff.md` (with one-line `retune`) and a level-matched `study-guide.md` opening with skippable 2-minute and 15-minute **Quick lessons**, optional **Quiz me**, local OS **Read aloud**, and optional animated **Study Buddies** (`Pip`, `Byte`, `Nibble`, `Kitsune`; off by default) ([docs/design/quick-lessons.md](docs/design/quick-lessons.md)).
- **20-assignment K-to-PhD multilingual eval library**: Benchmark local GPU models `$0` across 20 assignments spanning Kindergarten through PhD & Professional in 6 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`, `de-DE`, `ko-KR`) via `homeworky eval --suite full-20` ([examples/README.md](examples/README.md)).
- **Clean boundary with [retonr](https://github.com/blisspixel/retonr)**: `homeworky` writes sourced, level-matched drafts; optional voice copy-editing belongs to `retonr`. Neither claims AI detector bypasses ([docs/non-goals.md](docs/non-goals.md)).

## Quick Start (CLI)

```console
homeworky profile set me --name "Alex Rivera" --level "10th grade honors" --language English --location "Houston, TX, USA" --style-guide APA
homeworky course create chem-201 --title "Chemistry 201" --instructor "Dr. Patel" --year 2026-2027 --term "Fall 2026"
homeworky course add-doc chem-201 --file lab-guide.md --role textbook --title "Lab Guide"
homeworky intake --job lab-1 --profile me --course chem-201 --file examples/05-grade10-density-lab-and-mcq-en.md
homeworky plan --job lab-1 --write
homeworky run lab-1 --model qwen2.5:14b --judge-model ministral-3:8b --local-url http://127.0.0.1:11434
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
| Roadmap (Waves 0 through 30 + future waves) | [ROADMAP.md](ROADMAP.md) |
| Local `$0` evaluation reports | [Wave 8](docs/eval/wave8-local-eval.md), [Wave 17](docs/eval/wave17-local-eval.md), [Wave 25](docs/eval/wave25-k-to-phd-local-eval.md) |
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
