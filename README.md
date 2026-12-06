# homeworky

Give it an assignment and a local profile. The assignment can arrive as a PDF, a phone photo, a screenshot, a link, or pasted text; that file is only the starting point. Intake builds a framing brief: the course and unit, what the instructor is actually asking for and why, the rubric, formatting rules, the expected level, prior work or class materials, due date, length, and anything implied but unstated. It asks you only for the gaps it cannot infer. Then it pitches the work at the right level, researches across the AI tools you already have, outlines, builds, refines, loops on gaps, checks the rubric, and writes a clean deliverable: either a filled-out copy of the homework document you were given, or a well-formatted essay or paper with the header, name and date the assignment requires. Its sister project [retonr](https://github.com/blisspixel/retonr) can do the last voice and wording pass at scale.

The level is adaptive. A tenth-grade essay should be plausible as a tenth grader's work. The same pipeline should handle a second grader's math sheet or a PhD paper, in the language and cultural conventions of the profile.

Homework is the flagship example. The same pipeline fits any long-form deliverable that has a brief, requirements, and sources: reports, proposals, briefs, white papers, literature reviews, and research papers.

The output is a draft to consider. You read it, check it, change it, and own it.

Status: private, docs-first. The code is a compiling skeleton that names the pipeline stages. Nothing calls a model yet. The plan is in [ROADMAP.md](ROADMAP.md).

## Pipeline

Each job gets a working folder. Every stage reads what the earlier stages wrote there and writes its own files, so a run can stop at any point, be inspected, and resume. Finished documents are written to a separate `output/` directory. Working files are kept 180 days by default; `output/` is never auto-deleted. See [docs/output-and-retention.md](docs/output-and-retention.md).

```mermaid
flowchart TD
    S1["1. Intake: sources plus a framing brief; ask only for gaps"]
    S2["2. Research: fan-out across tools and sources into research/, sources kept"]
    S3["3. Outline: checked against the assignment's tasks and formatting rules"]
    S4["4. Build: write out the sections or components, pitched to the profile"]
    S5["5. Refine: read through the whole draft and refine"]
    S6["6. Loop: more research and refinement where gaps show up"]
    S7["7. QA: rubric, requirements, level, citations, length, format"]
    S8["8. Polish: writing refinement"]
    S9["9. Voice: you rewrite it, or retonr does it at scale; write output/"]
    S1 --> S2 --> S3 --> S4 --> S5 --> S6 --> S7 --> S8 --> S9
    S6 -.->|"gap found"| S2
    S7 -.->|"requirement missed"| S4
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
| 2 | Research | Fans deep research out across the AI tools and sources you have, at a depth that fits the profile. Keeps many separate documents, each with its sources. | `research/` |
| 3 | Outline | Drafts an outline and checks every task and format requirement against it. | `outline.md`, `outline-check.json` |
| 4 | Build | Writes each section, component, or form answer from the outline and the research, pitched at the profile's level, language, and culture. | `draft/` |
| 5 | Refine | Reads the full draft end to end and fixes flow, gaps, and repetition. | `draft/`, `notes/` |
| 6 | Loop | Where the read-through shows gaps, runs targeted research and another refinement pass. Bounded by the plan. | `research/`, `draft/` |
| 7 | QA | Checks the draft against the rubric, the requirements, and the profile's level: citations, length, format, header, name, and date. | `qa-report.json` |
| 8 | Polish | Refines the writing: clarity, concision, consistency, and obvious stock phrasing. | `draft/` |
| 9 | Voice | Hands the draft to you to rewrite in your own voice, or to retonr for a wording pass at scale, then writes the finished file to `output/`. | `output/`, `receipt.json` |

The quota planner decides how many versions and loops each stage gets. A stage with a large budget can produce several independent versions on different routes, judge them against the rubric on a route that did not write them, and merge the best parts. A tight budget gets one version and one loop. Details are in [docs/architecture.md](docs/architecture.md). The stage names are in `src/lib.rs`, and `cargo run -- stages` prints them.

## Profile

The profile stays on your machine. It holds your name, a date that is filled in automatically when a document is written, a grade or level you can set and later advance, language, locale and culture conventions, and optional course or subject context. The pipeline uses it to pitch the work and to fill headers, names, and dates. It is not a writing-style corpus; that belongs to retonr. Details are in [docs/profiles.md](docs/profiles.md).

## Output

Two shapes, chosen from the assignment:

- A filled-out copy of the worksheet, form, or template you were given.
- A well-written essay or paper, cleanly formatted to the assignment's rules, including the header, name, and date.

Working files (research, versions, logs) can be extensive. They are kept for 180 days by default, with an explicit prune command. Finished files go to `output/` and are never auto-deleted.

## Use cases

- Coursework: essays, lab reports, case studies, worksheets, and problem-set write-ups, with a rubric and formatting rules.
- Reports and briefs: a topic, a required structure, and sources to cite.
- Proposals and white papers: requirements and a template to fill.
- Research papers and literature reviews: sources are the point, so the research folder and the citation check carry the most weight.

What it does not do: it does not make claims true. Sources are kept so you can check them, and the QA pass flags what it cannot verify. High-stakes work (legal, medical, financial, compliance) needs expert review that this tool cannot replace.

## How it pairs with retonr

homeworky makes the draft. retonr edits it.

- Voice matching, de-slop wording, and anything about hidden marks belong to retonr. homeworky does not reimplement them and does not claim them. A separate retonr issue is the place for more of that wording work.
- homeworky's own generation should already be level-matched and free of common stock phrasing before that handoff. That is an editorial bar, not a detector claim, and it does not replace retonr's pass.
- The handoff goes through retonr's real command line: `retonr inspect`, `retonr lint`, and `retonr rewrite` once retonr has a qualified local runtime. Today retonr's `rewrite` refuses without one, so homeworky reports that refusal as it is, and stage 9 falls back to the slow path: you rewrite it.
- retonr is a light-touch copy editor, not a rewriter, and it states its own limits in its README. homeworky quotes those limits in its receipt and does not go past them.

Details and citations are in [docs/research/2026-12-05-retonr-grounding.md](docs/research/2026-12-05-retonr-grounding.md).

## What it is for

Producing a first draft you will think through. A researched, outlined, checked and refined draft, pitched at the right level, is a better starting point than one model's first answer. It is still a starting point.

Your school, instructor, or employer may have rules about AI assistance and disclosure. You are responsible for knowing and following them.

## Principles

- Local first. Everything runs on your machine, and your text goes only to the routes you choose.
- No telemetry and no phone-home. No hosted service.
- Use what you already have. It drives the official command-line tools you are signed in to. It never reads, stores, or forwards their login tokens.
- Quota is a plan, not a guess. Unknown quota stays unknown. A paid route is never used unless you set an explicit cap.
- Sources are kept. Research output is stored as separate documents with where each claim came from.
- Pitch to the profile. Level, language, and culture are inputs to every stage that writes prose, not an afterthought.
- Intake is framing, not only a file drop. The agent builds the brief and asks only for what it cannot infer.
- One engine, several surfaces. The skill, plugin or MCP server, and local app all call the same pipeline.
- Rust, few dependencies, fast, and tested. The skeleton has zero dependencies. Format libraries are an open question and have not been added.

The full list, including what homeworky will not do, is in [docs/non-goals.md](docs/non-goals.md).

## Surfaces

The value is one engine: the same nine-stage pipeline, profile, quota planner, and output rules. That engine is exposed three ways:

- An agent skill (`SKILL.md`) so other agentic harnesses can run the pipeline.
- An agent plugin or MCP server, still calling the same engine, with no second copy of the logic.
- A full local app: the CLI first, then a TUI, and a GUI later.

The recommended order is an [open question](docs/open-questions.md). Until that is decided, the CLI remains the reference surface, and the skill is a thin wrapper over it.

## Documentation

| Area | Document |
| --- | --- |
| Plan in waves | [ROADMAP.md](ROADMAP.md) |
| Intake and framing, stages, adapters, quota planner, QA, one engine and three surfaces | [docs/architecture.md](docs/architecture.md) |
| Local profile, level matching, locale and culture | [docs/profiles.md](docs/profiles.md) |
| Filled vs composed output, `output/`, 180-day work retention | [docs/output-and-retention.md](docs/output-and-retention.md) |
| Boundaries | [docs/non-goals.md](docs/non-goals.md) |
| Questions waiting on a decision | [docs/open-questions.md](docs/open-questions.md) |
| Research notes with sources | [docs/research/README.md](docs/research/README.md) |

## Development

```console
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo run --locked -- stages
```

CI runs the same commands on the organization's self-hosted Linux runners. This repository is private, which is the only reason it can use them.

## License

Source code is licensed under [Apache-2.0](LICENSE).
