<p align="center">
  <img src="crates/homeworky-gui/assets/icon.svg" alt="homeworky logo" width="84" height="84" />
</p>

<h1 align="center">homeworky</h1>

The homework tool you wish you had. Give it an assignment and it hands back a finished draft to consider, a note on what to check, and a study guide if you want one. It runs on your own computer, with your own models, for $0.

Drop in a PDF, Word or OpenDocument file, Markdown, text or a screenshot. homeworky reads the whole assignment, asks only about gaps it cannot fill, uses your readings and class materials, drafts at your level and in your language, and checks the result against the assignment. It works from kindergarten worksheets to PhD papers, and for reports and proposals too.

**Finishing the work comes first.** The draft is written before anything else, and nothing optional delays it.

**Learning it fast is there when you want it.** Quick lessons take 2 or 15 minutes. Quiz me, read-aloud, a Study Buddy tutor and [Learning Studio](docs/learning-studio.md) go further. Skip all of them and lose nothing.

**Your words and your choices stay yours.** No account, telemetry or hosted service. Nothing leaves your machine unless you turn on a route. homeworky does not judge what you ask about or how you use the draft. See [why](docs/why.md) and the [origin story](docs/origin.md).

> **Your responsibility:** We recommend following the policies of your school, instructor or employer, and you must follow the law. Check claims, calculations and citations before you rely on them. Rubric checks guide revision and are never predicted grades. Provided "AS IS" under the [Apache-2.0 License](LICENSE), without warranties or liability. This is not legal advice.

## Interface

One Rust engine powers every surface: CLI, native TUI, pure native Windows/Linux/macOS desktop app (`homeworky-gui` on Slint with **System**, **Light**, and **Dark** themes, zero Electron or webview), MCP `2026-07-28`, portable Agent Skills, and Agent Plugins 1.1.

| Deliverable & Markdown Tables (Dark) | Drag-and-Drop & Level Override (Light) |
| :---: | :---: |
| [![Urban Green Roofs essay draft with citations in Dark theme](docs/screenshots/gui-dark-deliverable.png)](docs/screenshots/gui-dark-deliverable.png) | [![Drag-and-drop file staging, per-job level override, and live progress in Light theme](docs/screenshots/gui-light-drop-cook.png)](docs/screenshots/gui-light-drop-cook.png) |

System follows live appearance changes reported by the desktop. [Appearance and readability](docs/appearance.md) covers the fallback and scaled examples.

See [docs/screenshots.md](docs/screenshots.md) for the full desktop gallery (Handoff & QA, Profile Studio, Quick Lessons, Local Routes, and native pixel-art Study Buddies).

## What you can do with it

| You have | You get |
| --- | --- |
| An essay, report or problem set | One checked draft at your level, usually in a few minutes on a local model |
| A long paper, or readings of your own | The full path: sources, outline, sections, checks and polish |
| Trouble typing, or you would rather talk | Press **Talk**. Speech becomes text on your computer, and you see the words before they are used. [Voice input](docs/voice-input.md) |
| Math, physics or chemistry | Readable formulas, real Word equations, and calculations worked out again to catch mistakes. [Math](docs/math.md) |
| A graph, number line, shape or diagram to draw | An exact picture from checked data, in 17 kinds, that also goes into Word. [Figures](docs/figures.md) |
| A Word or OpenDocument worksheet | A filled copy that keeps its layout, when the draft answers every question |
| A draft you want changed | Say what to change. Only the named part is replaced, and the note lists any figure that disappeared |

Not there yet: filling in PDF forms, slides, video, and holding a page up to the camera. See the [roadmap](ROADMAP.md).

## Know what to check

Every job comes with `handoff.md`. It opens with a short list, **Check these first**: sources that are not in your materials, numbers that do not match the assignment, sums that do not work out, and gaps left for you to fill in. homeworky does not look sources up, so it says "check that it exists", never that a source is fake. [How it works, and what it misses](docs/trust-check.md).

For a second opinion, add `--review` to a run, or review any finished draft:

```console
homeworky run lab-1 --model <model> --judge-model <other-model> --review
homeworky review lab-1 --model <other-model>
```

The reviewer starts fresh, with only the assignment and the draft, and every finding has to quote the draft. It misses some mistakes and is sometimes wrong, so it is off by default. A model from a different family gives a more independent view.

## Which mode to use

Leave it on `auto`. It writes ordinary homework as one draft and then checks it, and runs every stage for long work and for work with supplied readings.

We changed this default after measuring it. In a blind reading of 18 drafts of three assignments, one checked draft averaged 7.6 out of 10, one plain call to the same model 7.0, and the old section-by-section default 4.8, at three to four times the time. That is three assignments, one local model and one AI reader, so treat it as a hint. [Full results and limits](docs/eval/wave113-quality-measurement.md).

`--mode agent` lets the model plan, write and revise with tools. `--mode classic` always runs every stage. `homeworky eval --compare one,fast,agent` runs the same comparison with your own model.

## Checking inventory tables

In a source build, use `homeworky check --inventory source.md draft.md` after delivery to find balances copied from stale inputs. It traces opening and used amounts back to the selected source rows. [See the supported English, French and Spanish tables](docs/inventory.md). Neither file is changed.

## Reviewing code

Use `homeworky check --code example.py --json` to inspect source without running it.
Review the warnings yourself. A clean static scan cannot verify a result or establish safety.
[See supported inputs and receipt fields](docs/security.md#checking-assignment-code).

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

- **Agent mode when you want it**: `--mode agent` gives the model six tools that only reach the job's own folder. An edit changes only the text it names, you can steer a run while it works (`homeworky steer`), and `retune --mode agent` revises a finished draft. Requests it could not carry out are listed in the handoff ([A+ Student Workflow](docs/design/a-plus-student-workflow.md)).
- **Local-first and private (`$0` by default)**: Runs 100% offline with Ollama, LM Studio, Apple Silicon MLX (`mlx-lm`), `llama.cpp`, vLLM, or `mistral.rs`, including automatic served context-window probing and `--think off` controls ([docs/local-models.md](docs/local-models.md)). Zero telemetry, zero phone-home, and hosted/metered routes stay off until opted in with strict per-run and per-week USD caps ([docs/security.md](docs/security.md)).
- **Human profiles, class libraries, & multi-year continuity**: Set a free-text Level (`"Kindergarten"`, `"10th grade honors"`, `"Gymnasium Q2"`, `"PhD"`), plain location (`"Houston, TX, USA"`), and permanent per-class libraries (`<data-dir>/courses/`) for syllabi, readings, and formula sheets ([docs/profiles.md](docs/profiles.md), [docs/output-and-retention.md](docs/output-and-retention.md)).
- **Worksheets, readings, scans, & long-form papers**: Auto-ingests `--reading` and plain-text `--attach` sources into `[S2..Sn]`, supports Fill-in-place `.docx`/`.odt` worksheets and `.docx` export, strictly local vision transcription for handwritten scans (`--vision-model`), and opt-in local `Docling`/`Marker` PDF layout extraction. Long-form drafts (`> 1,200` words) use exact-ID paragraph edits so papers scale cleanly without truncation.
- **Deliverable first, verifiable QA, & optional study extras**: Always writes `deliverable.md` first, followed by a QA-bound `handoff.md` with a deduplicated **Claims to check** table (with one-click repair in Desktop GUI), `receipt.json`, `references.bib` / `references.csl.json`, deterministic math/SI/statistics/code checks (`homeworky check`), and skippable post-delivery study extras (**Quick lessons**, **Quiz me**, local **Read aloud**, optional **Study Buddy tutor**, and native pixel-art **Study Buddies**). See [methodology & benchmarks](docs/research/methodology-and-benchmarks.md) and [Quick lessons & Study Buddies](docs/design/quick-lessons.md).
- **30-assignment K-to-PhD multilingual eval library**: Benchmark `$0` local models across 30 assignments from Kindergarten through PhD & Professional in 6 languages (`en`, `fr`, `es`, `ja`, `de`, `ko`) via `homeworky eval --suite full-30` (or `full-20`) with position-debiased cross-family judging ([examples/README.md](examples/README.md), [Wave 105 CPU-only multilingual local eval](docs/eval/wave105-multilingual-local-eval.md), [Wave 91 local eval](docs/eval/wave91-srar-attach-and-cross-family-eval.md)).
- **Clean boundary with [retonr](https://github.com/blisspixel/retonr)**: `homeworky` writes sourced, level-matched drafts; optional voice copy-editing belongs to `retonr`. Neither claims AI detector bypasses ([docs/non-goals.md](docs/non-goals.md)).

## Quick Start (CLI)

```console
homeworky profile set me --name "Alex Rivera" --level "10th grade honors" --language English --location "Houston, TX, USA" --style-guide APA
homeworky course create chem-201 --title "Chemistry 201" --instructor "Dr. Patel" --year 2026-2027 --term "Fall 2026"
homeworky course add-doc chem-201 --file lab-guide.md --role textbook --title "Lab Guide"
homeworky intake --job lab-1 --profile me --course chem-201 --file examples/05-grade10-density-lab-and-mcq-en.md --reading lab-notes.txt
homeworky plan --job lab-1 --write
homeworky run lab-1 --model qwen2.5:14b --judge-model ministral-3:8b --local-url http://127.0.0.1:11434
homeworky check lab-1
homeworky course remember chem-201 --job lab-1
homeworky eval --suite full-30 --list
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
| 30-assignment K-to-PhD multilingual examples & local benchmarks | [examples/README.md](examples/README.md) |
| Live `$0` CPU-only (0 VRAM) multilingual validation report (`es`/`ja`/`fr`/`en`) | [docs/eval/wave105-multilingual-local-eval.md](docs/eval/wave105-multilingual-local-eval.md) |
| Voice input, and how to set it up | [docs/voice-input.md](docs/voice-input.md) |
| Figures, graphs and diagrams | [docs/figures.md](docs/figures.md) |
| Math, Word equations and the Math check | [docs/math.md](docs/math.md) |
| What the "Check these first" list finds and misses | [docs/trust-check.md](docs/trust-check.md) |
| Security, privacy, spend caps, and isolation | [docs/security.md](docs/security.md) |
| Profiles, free-text levels, and locale rules | [docs/profiles.md](docs/profiles.md) |
| Output modes, `courses/`, and 180-day `work/` retention | [docs/output-and-retention.md](docs/output-and-retention.md) |
| Learning Studio for your own interests and goals | [docs/learning-studio.md](docs/learning-studio.md) |
| Quick lessons, Quiz me, fun mode, and Study Buddies | [docs/design/quick-lessons.md](docs/design/quick-lessons.md) |
| Why homeworky & origin story | [docs/why.md](docs/why.md), [docs/origin.md](docs/origin.md) |
| Boundaries and non-goals | [docs/non-goals.md](docs/non-goals.md) |
| Support matrix & cross-surface qualification pilot | [docs/support-matrix.md](docs/support-matrix.md) |
| What comes next, and what each wave shipped | [ROADMAP.md](ROADMAP.md), [docs/wave-history.md](docs/wave-history.md) |
| Retrieval, factuality, psychometrics, and tutoring methodology | [docs/research/methodology-and-benchmarks.md](docs/research/methodology-and-benchmarks.md) |
| Local `$0` evaluation reports | [Wave 8](docs/eval/wave8-local-eval.md), [Wave 17](docs/eval/wave17-local-eval.md), [Wave 25](docs/eval/wave25-k-to-phd-local-eval.md), [Wave 78](docs/eval/wave78-agent-harness-local-eval.md), [Wave 85](docs/eval/wave85-kv-cache-and-agent-eval.md), [Wave 91](docs/eval/wave91-srar-attach-and-cross-family-eval.md), [Wave 100](docs/eval/wave100-nemalo-and-harness2-eval.md), [Wave 112](docs/eval/wave112-assignment-text-and-review.md), [Wave 113](docs/eval/wave113-quality-measurement.md) |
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
