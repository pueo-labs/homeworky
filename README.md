# homeworky

Give it an assignment and a local profile. The assignment can arrive as a PDF, a phone photo, a screenshot, a link, or pasted text; that file is only the starting point. Intake builds a framing brief: the course and unit, what the instructor is actually asking for and why, the rubric, formatting rules, the expected level, prior work or class materials, due date, length, and anything implied but unstated. It asks you only for the gaps it cannot infer. Then it pitches the work at the right level, reads the course book and other sources, reasons through the problem from several angles, outlines, builds, critiques and fixes, and writes a clean deliverable: either a filled-out copy of the homework document you were given, or a well-formatted essay or paper with the header, name and date the assignment requires. Its sister project [retonr](https://github.com/blisspixel/retonr) can do the last voice and wording pass at scale.

The level is adaptive. A tenth-grade essay should be plausible as a tenth grader's work. The same pipeline should handle a second grader's math sheet or a PhD paper, in the language and cultural conventions of the profile.

Homework is the flagship example. The same pipeline fits any long-form deliverable that has a brief, requirements, and sources: reports, proposals, briefs, white papers, literature reviews, and research papers.

The output is a draft to consider. You read it, check it, change it, and own it.

The core function is to get the work done. The deliverable comes first and is never delayed or gated by anything else. Quick lessons, Quiz me, fun mode, and read-aloud are optional extras: a tutor who is there if you want one, who knows you might not have time, and who knows you still need to finish. They are secondary, and they come after the draft. None of them is required. Quick lessons is included by default in the study guide so it is there if you want it, and it is easy to ignore.

## Why homeworky

Almost everyone has had the nightmare where they forgot to do their homework. Shouldn't AI be able to help with that? Yes, it can, and the goal of this project is to help with situations like that as much as possible.

I had been out of school for decades when I woke from that same stress dream: a huge paper due the next day, and I could not find the assignment or the book. It took me back to a college all-nighter. With AI, the question became: how would I actually do that? That is the [origin story](docs/origin.md), and it is the case homeworky is built for: zero time, a real deliverable, and a draft you can use, and learn from if you want.

AI is a tool, like a calculator or Wolfram Alpha. It has fundamentally changed how work gets done efficiently. Refusing to use it is Luddite behavior. It leaves people far less competitive.

If you want to understand the concepts too, that is optional, and it never holds up the draft. Every job comes with a study guide that opens with Quick lessons: a focused brain dump of the key concept, in a 2-minute or 15-minute size, skippable, easy to ignore, and never extra homework.

Saying no doesn't stop people. They'll do the work with AI anyway. homeworky helps them do it better: sources kept, work pitched at the right level, and optional extras if you want to learn something from the work.

The output is an exceptional draft. What you do with it is your choice and your responsibility: review it, refine it, redo it, or use it. People can decide for themselves. That choice belongs to you, not to a provider that thinks it knows better.

The maker of this project is not in school anymore, and built the tool they would want if they were facing that crunch, then decided to share it. Obviously, if you are in school, using AI to generate responses may not align with your school's or instructor's policy; knowing and following those rules is entirely up to you.

Local-first means a provider cannot refuse you on your own hardware. Hosted routes are optional. That matters, because refusals keep growing.

And it isn't only homework. The same pipeline fits reports, proposals, and research.

The fuller write-up, including a short note on responsibility, is in [docs/why.md](docs/why.md).

### Concerns, responsibility, and disclaimer

- Don't use homeworky for anything illegal.
- If your school, instructor, employer, or any policy restricts AI-assisted work, using generated output as a submission may violate those rules. Use homeworky strictly as a research and study draft (or do not use it where prohibited) and follow the rules that apply to you.
- You are solely responsible for verifying every claim, calculation, citation, and final deliverable, and for how you choose to use the output.
- No grade, passing score, or accuracy guarantee is made or implied. Rubric checks rank revisions only.
- Provided "AS IS" under the [Apache-2.0 License](LICENSE) without warranties or liability of any kind. This is not legal advice.

Status: implemented across Waves 1 through 25. Core `homeworky` engine and CLI stay zero external dependencies; companion workspace crates add pure-Rust PDF/DOCX/ODT extraction and `.docx` export (`crates/homeworky-docs`), isolated HTTPS/TLS metered routes with mandatory spend caps (`crates/homeworky-routes`), the MCP `2026-07-28` server (`crates/homeworky-mcp`), native terminal UI (`crates/homeworky-tui`), and pure native Windows/Linux/macOS desktop app (`crates/homeworky-gui` on Slint with System, Light, and Dark themes, zero Electron or webview), alongside the A+ Student agentic workflow, local per-class context library (`<data-dir>/courses/`), 10 Kindergarten-through-PhD multilingual examples (`examples/`), portable Agent Skills (`skills/homeworky/SKILL.md`), and Agent Plugins 1.0 (`homeworky-plugin/`). See [ROADMAP.md](ROADMAP.md) and the [support matrix and qualification pilot](docs/support-matrix.md).

## Interface

One Rust engine sits behind every surface: CLI, Agent Skills, Agent Plugins 1.0, MCP `2026-07-28`, native TUI, and the pure native cross-platform desktop app (**System**, **Light**, and **Dark** themes).

| Deliverable & Markdown Tables (Dark) | Handoff, Citation Support & Digest Reuse (Dark) | Drag-and-Drop & Level Override (Light) |
| :---: | :---: | :---: |
| [![Rendered Markdown lab report deliverable in Dark theme](docs/screenshots/gui-dark-deliverable.png)](docs/screenshots/gui-dark-deliverable.png) | [![Handoff, ALCE citation support, effective level, and adaptive checks in Dark theme](docs/screenshots/gui-dark-handoff-qa.png)](docs/screenshots/gui-dark-handoff-qa.png) | [![Drag-and-drop file staging, per-job level override, and live progress in Light theme](docs/screenshots/gui-light-drop-cook.png)](docs/screenshots/gui-light-drop-cook.png) |
| **Profile & Free-Text Level Studio (Light)** | **Quick Lessons & Read Aloud (Dark)** | **Local-First Routes & Spend Caps (Light)** |
| [![Personal Profile and free-text Level studio in Light theme](docs/screenshots/gui-light-profile.png)](docs/screenshots/gui-light-profile.png) | [![15-minute Quick lessons with inline revealed check answer in Dark theme](docs/screenshots/gui-dark-quick-lessons.png)](docs/screenshots/gui-dark-quick-lessons.png) | [![Local-first routes inventory, loopback endpoint, and USD spend caps in Light theme](docs/screenshots/gui-light-routes.png)](docs/screenshots/gui-light-routes.png) |

## Pipeline

Each job gets a working folder. Every stage reads what the earlier stages wrote there and writes its own files, so a run can stop at any point, be inspected, and resume. Finished documents are written to a separate `output/` directory. Working files are kept 180 days by default; `output/` is never auto-deleted. See [docs/output-and-retention.md](docs/output-and-retention.md).

```mermaid
flowchart TD
    S1["1. Intake: sources plus a framing brief; ask only for gaps"]
    S2["2. Sources: course book, optional Nemalo, lectures, research"]
    S3["3. Outline: planned from several perspectives, checked against the brief"]
    S4["4. Build: write out the sections or components, pitched to the profile"]
    S5["5. Refine: read through the whole draft and refine"]
    S6["6. Loop: more research and refinement where gaps show up"]
    S7["7. QA: critique and fix against the rubric and the brief"]
    S8["8. Polish: writing refinement"]
    S9["9. Voice, then output/: document, study guide, handoff"]
    S1 --> S2 --> S3 --> S4 --> S5 --> S6 --> S7 --> S8 --> S9
    S6 -.->|"gap found"| S2
    S7 -.->|"requirement missed"| S4
    S9 -.->|"retune or answer a gap"| S2
    Prof["Profile: name, dynamic date, level, language, locale, culture"] -.-> S1
    Prof -.-> S4
    Prof -.-> S7
    P["Quota planner: routes, versions per stage, loop budget"] -.-> S2
    P -.-> S4
    P -.-> S6
    P -.-> S7
```

| # | Stage | What it does | Writes |
| --- | --- | --- | --- |
| 1 | Intake | Accepts a PDF, photo, screenshot, link, or pasted text as a starting point, binds the profile, and writes a framing brief: course and unit, what is actually being asked and why, rubric, formatting, expected level, prior materials, due date, length, and unstated implications. Asks you only for gaps it cannot infer. Decides whether the deliverable is a filled document, a composed essay, or both. | `brief/`, `framing-brief.md`, `requirements.json` |
| 2 | Sources (`research`) | Reads the course book and provided readings. Optionally finds a book through [Nemalo](https://github.com/blisspixel/nemalo), a local library tool, if you have it. Learns from lectures such as Khan Academy or YouTube only through transcripts or captions you supply or otherwise authorize, never by scraping. Fans remaining research out across the AI tools you have. Sources are kept. | `research/`, `sources.jsonl` |
| 3 | Outline | Plans the structure agentically, after short passes from several angles (for example the instructor, a critic, and a student at the target level). Checks every task and format requirement. | `outline.md`, `outline-check.json`, `perspectives/` |
| 4 | Build | Writes each section, component, or form answer from the outline and the research, pitched at the profile's level, language, and culture. | `draft/` |
| 5 | Refine | Reads the full draft end to end and fixes flow, gaps, and repetition. | `draft/`, `notes/` |
| 6 | Loop | Where the read-through shows gaps, runs targeted research and another refinement pass. Bounded by the plan. | `research/`, `draft/` |
| 7 | QA | Critique-and-fix loop against the rubric, the framing brief, and the profile's level: citations, length, format, header, name, and date. | `qa-report.json` |
| 8 | Polish | Refines the writing: clarity, concision, consistency, and obvious stock phrasing. | `draft/` |
| 9 | Voice | Hands the draft to you to rewrite in your own voice, or to retonr for a wording pass at scale, then writes to `output/`: the finished document, a first-class study guide, and a short handoff note (two-line summary, stance, and open questions with a quick way to answer them). | `output/`, `study-guide.md`, `handoff.md`, `receipt.json` |

The quota planner decides how many versions and loops each stage gets. A stage with a large budget can produce several independent versions on different routes, judge them against the rubric on a route that did not write them, and merge the best parts. A tight budget gets one version and one loop. Details are in [docs/architecture.md](docs/architecture.md). The stage names are in `src/lib.rs`, and `cargo run -- stages` prints them.

## Profile

The profile stays on your machine. It holds your name, a date that is filled in automatically when a document is written, a grade or level you can set and later advance, language, locale and culture conventions, and optional course or subject context. The pipeline uses it to pitch the work and to fill headers, names, and dates. It is not a writing-style corpus; that belongs to retonr. Details are in [docs/profiles.md](docs/profiles.md).

## Output

Two shapes, chosen from the assignment:

- A filled-out copy of the worksheet, form, or template you were given.
- A well-written essay or paper, cleanly formatted to the assignment's rules, including the header, name, and date.

Every finished job also writes, next to that document in `output/`:

- A first-class **study guide**, written at the profile's level and in its language, in the spirit of a concise study aid (like CliffNotes or SparkNotes, without being either of those products). It comes with every job by default and opens with **Quick lessons**, then the full guide: core ideas, key terms, the main arguments and counterarguments, questions a teacher might ask in class or on a quiz with short answers, and a quick self-check. The point is that you can actually learn a couple of key lessons, if you want to, and talk about the homework or the topic if asked.
- A short **handoff note**: a two-line summary of the work; the stance or perspective the document takes, in one or two lines, so you can say "take this perspective instead"; and open questions the run could not answer, each with a little context and a quick, easy way to answer (a multiple-choice prompt or a one-line reply).

Quick lessons is a focused brain dump of the key concept, done the way a good tutor would, not a second assignment. It has exactly two optional sizes, both skippable, both at the profile's level, and it comes with every job by default, easy to ignore. The deliverable does not depend on it. Each lesson follows a tutor-style shape: the one key concept, why it matters, the usual misconception or slip, a short worked example or instance, and one optional self-explain or check. A tutor insight or likely slip without a source is labeled as judgment. The 2-minute size is two or three headline lessons: the concept, why it matters, the usual slip, and a short worked example or instance (a couple of lines, not just one), kept inside a roughly 200-280 word listening budget, to read or hear aloud. The 15-minute size is those lessons plus a short why or how per lesson, including a worked example and one or two optional checks, tailored to the work: for math, the one big idea, the common slip, a worked example, and one optional near-transfer check; for an essay, how the argument or thesis works; for a book report, the theme and a key passage. Optional check answers are hidden behind a click-to-show (`<details><summary>Show answer</summary>`). For read-aloud, the question is read, then a short pause, then the answer. Quick lessons never adds work: no quizzes required, no streaks, no extra assignments.

### Quiz me

Quiz me is optional and runs only when you ask: `homeworky quiz`, or the same action in the desktop app or a skill or plugin. Quick lessons never requires it and never adds work. It comes after the deliverable.

It generates 20 or more questions from that job's sources, draft, framing brief, and lessons, mixed types at the profile's level and in its language: recall, why, apply, spot-the-slip, and near-transfer for math.

Two ways to take it: a show-all-answers study sheet with click-to-show answers, or an interactive quiz, one question at a time, that says whether you were right and why (citing a source, or labeling a tutor judgment). Open answers can get partial credit, graded on an enabled route, local first. Skip or stop at any time. A short summary at the end lists missed concepts and points back to the matching Quick lesson. No streaks. No scores stored beyond the job's `work/` folder. No telemetry. Results stay local.

### Make it fun

Fun is for the optional extras (Quiz me, and Quick lessons where it fits). It is on by default for those extras, with a tone dial: chill, hype, or unhinged, plus a plain option. It never delays the deliverable, never adds work, and never gates an answer.

The extras should feel like a game, not like more school: over the top, with memes and GIFs, combo and hype moments, a boss-question finale, and silly themed rounds from the topic. Playful roasts target the mistake, never the person. The tone scales to the profile (goofy for first grade, dry wit for a PhD). It stays kind and school-appropriate, with no punching down. In the app, sound and screen effects and retro phosphor green or amber CRT, or a hacker-movie theme, sit next to excellent light and dark defaults.

Memes and GIFs are made locally by default: caption-on-template from a small bundled, permissively licensed set, or templates you drop in; text and ASCII; CLI terminal animations; and local image generation if you have a model. Fetching GIFs from an online service is opt-in only, because search terms would leave the machine, and is off by default under the no-telemetry rule.

The design is in [docs/design/quick-lessons.md](docs/design/quick-lessons.md). The tutoring sources are in [docs/research/2026-12-06-tutoring-quick-lessons.md](docs/research/2026-12-06-tutoring-quick-lessons.md).

The study guide has an optional read-aloud mode, local first: the operating system's text-to-speech (`say` on macOS, SAPI on Windows, speech-dispatcher on Linux), or an optional local TTS engine you already have. Any cloud TTS is opt-in only, through a route you enabled. Which engine to prefer is an [open question](docs/open-questions.md). No TTS library is bundled.

Working files (research, versions, logs) can be extensive. They are kept for 180 days by default, with an explicit prune command. Finished files go to `output/` and are never auto-deleted.

## Feedback and retune

After you read the handoff, you can reply in a line: "retune to include X", "take this perspective instead", or "answer: ..." to one of the open questions. homeworky reruns only the stages that need to change, and it keeps the earlier versions in the job's `work/` folder.

## Use cases

- Coursework: essays, lab reports, case studies, worksheets, and problem-set write-ups, with a rubric and formatting rules.
- Reports and briefs: a topic, a required structure, and sources to cite.
- Proposals and white papers: requirements and a template to fill.
- Research papers and literature reviews: sources are the point, so the research folder and the citation check carry the most weight.

What it does not do: it does not make claims true. Sources are kept so you can check them, and the QA pass flags what it cannot verify. High-stakes work (legal, medical, financial, compliance) needs expert review that this tool cannot replace.

## How it pairs with retonr

homeworky makes the draft. retonr edits it.

- Voice matching, de-slop wording, and anything about hidden marks belong to retonr. homeworky does not reimplement them and does not claim them. A separate retonr issue is the place for more of that wording work.
- homeworky's own generation should already be level-matched, natural, and free of common stock phrasing before that handoff. That is an editorial quality bar, not a detector claim, and it does not replace retonr's pass. homeworky does not claim a draft is undetectable or that it will pass any classifier.
- The handoff goes through retonr's real command line: `retonr inspect`, `retonr lint`, and `retonr rewrite` once retonr has a qualified local runtime. Today retonr's `rewrite` refuses without one, so homeworky reports that refusal as it is, and stage 9 falls back to the slow path: you rewrite it.
- retonr is a light-touch copy editor, not a rewriter, and it states its own limits in its README. homeworky quotes those limits in its receipt and does not go past them.

Details and citations are in [docs/research/2026-12-05-retonr-grounding.md](docs/research/2026-12-05-retonr-grounding.md).

## What it is for

The north star is a tool well made enough to use all the way through school, from first grade through a fifth-year PhD. The bar is A-level work, done exceptionally well and efficiently. The study guide's Quick lessons are there if you want a short dump of the key concept, and they are easy to ignore.

A researched, outlined, checked and refined draft, pitched at the right level, is a better starting point than one model's first answer. It is still a starting point: you read it, check it, and own it.

Your school, instructor, or employer may have rules about AI assistance and disclosure. You are responsible for knowing and following them.

## Principles

- Local first, and local is the guaranteed path. A loopback OpenAI-compatible server is enough to finish a job. Everything runs on your machine, and your text goes only to the routes you choose.
- No telemetry and no phone-home. No hosted service. A maybe-later local web app, if it exists, still runs on your machine.
- Use what you already have. It can drive the official command-line tools you are signed in to, off by default for assignment jobs until you opt in per vendor. It never reads, stores, or forwards their login tokens. A refusal is an end state: no automatic reroute, and no disguising the prompt.
- Quota is a plan, not a guess. Unknown quota stays unknown. A paid route is never used unless you set an explicit cap.
- Sources are kept. Research output is stored as separate documents with where each claim came from.
- Pitch to the profile. Level, language, and culture are inputs to every stage that writes prose, not an afterthought.
- Reason from more than one angle. Plan the structure, then critique and fix.
- Leave something to learn from, if you want to. The study guide is a first-class optional extra, written after the deliverable. It opens with Quick lessons, a focused brain dump of the key concept in a 2-minute or 15-minute size, then the full guide, so you can talk about the topic if you want to. It is included by default, easy to ignore, and it never adds work. Quiz me, fun mode, and read-aloud are also optional and never gate the draft.
- Intake is framing, not only a file drop. The agent builds the brief and asks only for what it cannot infer.
- One engine, several surfaces. Skills, plugins, and MCP servers are packaging. The local app, and a maybe-later local web app, call the same pipeline.
- Exceptionally well made. Typography, accessibility, keyboard-first use, clear empty and error states, and fast startup, to professional December 2026 standards. Phosphor themes are a fun option next to excellent light and dark defaults.
- Rust, few dependencies, fast, and tested. The core `homeworky` engine and CLI have zero external dependencies; companion workspace crates (`homeworky-docs`, `homeworky-routes`, `homeworky-mcp`, `homeworky-tui`, `homeworky-gui`) isolate format, TLS, and surface dependencies cleanly.

The full list, including what homeworky will not do, is in [docs/non-goals.md](docs/non-goals.md). Binding agent rules and invariants are in [AGENTS.md](AGENTS.md).

## Surfaces

homeworky is an engine. Plugins, skills, and MCP servers are packaging. The same pipeline, profile, quota planner, and output rules sit behind every surface, with no second copy of the logic.

- An Agent Plugins 1.0 package (`plugin.json`, `skills/homeworky/SKILL.md`, `mcp.json`), plus small shims where a vendor differs (a Claude Code manifest, and a Cursor `mcp.cursor.json` shim).
- An MCP server (`crates/homeworky-mcp`), pinned to revision `2026-07-28` (stdio and loopback-only Streamable HTTP with `Host` and `Origin` validation, mandatory `server/discover`, SEP-2640 `skills/*` + `resources/read`, no sampling or roots). Open questions use non-secret form-mode elicitation, with a `questions.json` fallback and `homeworky answer`. Job verbs are stateless (`plan`, `start`, `status`, `answer`, `resume`, `receipt`, `quiz`); the job folder is the source of truth.
- A full local app: the CLI (`homeworky`), native TUI (`homeworky-tui`), and pure native cross-platform desktop GUI (`homeworky-gui` on Slint with `AccessKit`). No webview or Electron. An optional self-hostable local web app is a maybe-later wave, still local and private. A hosted service is not on the roadmap.

The CLI is the reference surface. The skill is a thin wrapper over it and is validated with `skills-ref` in CI. See [CLI and surfaces reference](docs/cli-and-surfaces.md), [architecture](docs/architecture.md), and [agent-plugin research](docs/research/2026-12-06-agent-plugins.md).

## Documentation

| Area | Document |
| --- | --- |
| Complete CLI, MCP, Plugin, TUI, and GUI reference | [docs/cli-and-surfaces.md](docs/cli-and-surfaces.md) |
| Security and privacy controls | [docs/security.md](docs/security.md) |
| Release notes and changelog | [CHANGELOG.md](CHANGELOG.md) |
| Why homeworky | [docs/why.md](docs/why.md) |
| Origin story | [docs/origin.md](docs/origin.md) |
| Plan in waves (Waves 0 through 25) | [ROADMAP.md](ROADMAP.md) |
| A+ Student agentic workflow design | [docs/design/a-plus-student-workflow.md](docs/design/a-plus-student-workflow.md) |
| 2026 Kindergarten-through-PhD multilingual examples (10 formats & topics) | [examples/README.md](examples/README.md) |
| Intake and framing, stages, adapters, quota planner, QA, packaging surfaces, design bar | [docs/architecture.md](docs/architecture.md) |
| Local profile, free-text level matching, locale and culture | [docs/profiles.md](docs/profiles.md) |
| Filled vs composed output, `output/`, `courses/`, 180-day work retention | [docs/output-and-retention.md](docs/output-and-retention.md) |
| Boundaries and non-goals | [docs/non-goals.md](docs/non-goals.md) |
| Quick lessons, Quiz me, and the optional tutor extras | [docs/design/quick-lessons.md](docs/design/quick-lessons.md) |
| Tutoring sources for Quick lessons | [docs/research/2026-12-06-tutoring-quick-lessons.md](docs/research/2026-12-06-tutoring-quick-lessons.md) |
| Questions resolved and waiting on decisions | [docs/open-questions.md](docs/open-questions.md) |
| Wave 2 adapter conformance measurements | [docs/research/adapter-conformance.md](docs/research/adapter-conformance.md) |
| Wave 8 local blind A/B evaluation report | [docs/eval/wave8-local-eval.md](docs/eval/wave8-local-eval.md) |
| Wave 17 local multi-model hardening report | [docs/eval/wave17-local-eval.md](docs/eval/wave17-local-eval.md) |
| Wave 25 K-to-PhD multilingual local eval & refinements | [docs/eval/wave25-k-to-phd-local-eval.md](docs/eval/wave25-k-to-phd-local-eval.md) |
| Wave 8 multi-model tool survey | [docs/research/multi-model-survey.md](docs/research/multi-model-survey.md) |
| Wave 10 native GUI spike (Slint vs iced) | [docs/research/gui-spike.md](docs/research/gui-spike.md) |
| Agent plugins, local routes, refusals, and GUI toolkit research | [docs/research/2026-12-06-agent-plugins.md](docs/research/2026-12-06-agent-plugins.md) |
| Agent and contributor rules, including invariants | [AGENTS.md](AGENTS.md) |
| Research notes index | [docs/research/README.md](docs/research/README.md) |

## Quick Start

### CLI (Reference Surface, Zero External Dependencies)

```console
cargo run -p homeworky --locked -- stages
cargo run -p homeworky --locked -- profile set me --name "Alex Rivera" --level "10th grade honors" --locale en-US --style-guide APA
cargo run -p homeworky --locked -- course create chem-201 --title "Chemistry 201" --instructor "Dr. Patel" --term "Fall 2026"
cargo run -p homeworky --locked -- course add-doc chem-201 --file lab-guide.md --role textbook --title "Lab Guide"
cargo run -p homeworky --locked -- routes
cargo run -p homeworky --locked -- intake --job lab-1 --profile me --course chem-201 --file examples/05-grade10-density-lab-and-mcq-en.md
cargo run -p homeworky --locked -- workflow lab-1 --write-notes
cargo run -p homeworky --locked -- plan --job lab-1 --write
cargo run -p homeworky --locked -- run lab-1 --model qwen2.5:14b --judge-model ministral-3:8b --local-url http://127.0.0.1:11434
cargo run -p homeworky --locked -- check lab-1
cargo run -p homeworky --locked -- course remember chem-201 --job lab-1
cargo run -p homeworky --locked -- eval --suite k-to-phd --writer-model qwen2.5:14b --judge-model ministral-3:8b
cargo run -p homeworky --locked -- quiz lab-1 --sheet --tone chill
cargo run -p homeworky --locked -- read lab-1 --2m --script
cargo run -p homeworky --locked -- retune lab-1 --feedback "clarify the density explanation"
cargo run -p homeworky --locked -- prune            # dry-run by default
cargo run -p homeworky --locked -- prune --apply    # deletes old unpinned work/ only; never touches output/, profiles/, or courses/
```

### Agent-First Surfaces (Skills, Plugins 1.0, MCP 2026-07-28)

- **Portable Agent Skill**: [`skills/homeworky/SKILL.md`](skills/homeworky/SKILL.md) (validated in CI with `skills-ref validate`).
- **Agent Plugins 1.0 Package**: [`homeworky-plugin/`](homeworky-plugin/plugin.json) with [`mcp.json`](homeworky-plugin/mcp.json), Claude Code shim [`.claude-plugin/plugin.json`](homeworky-plugin/.claude-plugin/plugin.json), and Cursor shim [`mcp.cursor.json`](homeworky-plugin/mcp.cursor.json).
- **MCP `2026-07-28` Server (`rmcp 3.12.1`)**:
  ```console
  cargo run -p homeworky-mcp --locked                        # stdio transport (default, logs on stderr)
  cargo run -p homeworky-mcp --locked -- --http 127.0.0.1:8765  # loopback Streamable HTTP at /mcp
  ```

### Native Terminal UI and Native Desktop App (Windows, Linux, macOS)

```console
cargo run -p homeworky-tui --locked     # keyboard-first native TUI (ratatui + crossterm)
cargo run -p homeworky-gui --locked     # pure native desktop app (Slint + AccessKit; no Electron or webview)
```

## Development

```console
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p homeworky --locked -- stages
```

CI runs the same commands on the organization's self-hosted Linux runners. This repository is private, which is the only reason it can use them.

Agent and contributor rules, including the invariants, are in [AGENTS.md](AGENTS.md).

## License

Source code is licensed under [Apache-2.0](LICENSE).
