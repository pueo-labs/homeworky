# homeworky

Give it a long-form assignment and it does the groundwork. It reads the brief, the rubric and the formatting rules, researches across the AI tools you already have, outlines against the requirements, builds the sections, refines, loops back on gaps, checks the result against the rubric, polishes the writing, and hands you a draft to put in your own voice. Its sister project [retonr](https://github.com/blisspixel/retonr) can do that last step at scale.

Homework is the flagship example. The same pipeline fits any long-form deliverable that has a brief, requirements, and sources: reports, proposals, briefs, white papers, literature reviews, and research papers.

The output is a draft to consider. You read it, check it, change it, and own it.

Status: private, docs-first. The code is a compiling skeleton that names the pipeline stages. Nothing calls a model yet. The plan is in [ROADMAP.md](ROADMAP.md).

## Pipeline

Each job gets its own workspace folder. Every stage reads what the earlier stages wrote there and writes its own files, so a run can stop at any point, be inspected, and resume.

```mermaid
flowchart TD
    S1["1. Ingest: assignment, rubric, formatting rules into the job folder"]
    S2["2. Research: fan-out across tools and sources into research/, sources kept"]
    S3["3. Outline: checked against the assignment's tasks and formatting rules"]
    S4["4. Build: write out the sections or components"]
    S5["5. Refine: read through the whole draft and refine"]
    S6["6. Loop: more research and refinement where gaps show up"]
    S7["7. QA: rubric and requirements, citations, length, format"]
    S8["8. Polish: writing refinement"]
    S9["9. Voice: you rewrite it in your voice, or retonr does it at scale"]
    S1 --> S2 --> S3 --> S4 --> S5 --> S6 --> S7 --> S8 --> S9
    S6 -.->|"gap found"| S2
    S7 -.->|"requirement missed"| S4
    P["Quota planner: routes, versions per stage, loop budget"] -.-> S2
    P -.-> S4
    P -.-> S6
    P -.-> S7
```

| # | Stage | What it does | Writes to the job folder |
| --- | --- | --- | --- |
| 1 | Ingest | Reads the assignment, the rubric, and the formatting rules. Splits the assignment into numbered tasks and requirements. | `brief/`, `requirements.json` |
| 2 | Research | Fans deep research out across the AI tools and sources you have. Keeps many separate documents, each with its sources. | `research/` |
| 3 | Outline | Drafts an outline and checks every task and format requirement against it. | `outline.md`, `outline-check.json` |
| 4 | Build | Writes each section or component, from the outline and the research. | `draft/` |
| 5 | Refine | Reads the full draft end to end and fixes flow, gaps, and repetition. | `draft/`, `notes/` |
| 6 | Loop | Where the read-through shows gaps, runs targeted research and another refinement pass. Bounded by the plan. | `research/`, `draft/` |
| 7 | QA | Checks the draft against the rubric and the requirements: citations, length, format. | `qa-report.json` |
| 8 | Polish | Refines the writing: clarity, concision, consistency. | `draft/` |
| 9 | Voice | Hands the draft back to you to rewrite in your own voice, which is the slow path, or to retonr for a wording pass at scale. | `final/`, `receipt.json` |

The quota planner decides how many versions and loops each stage gets. A stage with a large budget can produce several independent versions on different routes, judge them against the rubric on a route that did not write them, and merge the best parts. A tight budget gets one version and one loop. Details are in [docs/architecture.md](docs/architecture.md). The stage names are in `src/lib.rs`, and `cargo run -- stages` prints them.

## Use cases

- Coursework: essays, lab reports, case studies, and problem-set write-ups, with a rubric and formatting rules.
- Reports and briefs: a topic, a required structure, and sources to cite.
- Proposals and white papers: requirements and a template to fill.
- Research papers and literature reviews: sources are the point, so the research folder and the citation check carry the most weight.

What it does not do: it does not make claims true. Sources are kept so you can check them, and the QA pass flags what it cannot verify. High-stakes work (legal, medical, financial, compliance) needs expert review that this tool cannot replace.

## How it pairs with retonr

homeworky makes the draft. retonr edits it.

- Voice matching, de-slop wording, and anything about hidden marks belong to retonr. homeworky does not reimplement them and does not claim them.
- The handoff goes through retonr's real command line: `retonr inspect`, `retonr lint`, and `retonr rewrite` once retonr has a qualified local runtime. Today retonr's `rewrite` refuses without one, so homeworky reports that refusal as it is, and stage 9 falls back to the slow path: you rewrite it.
- retonr is a light-touch copy editor, not a rewriter, and it states its own limits in its README. homeworky quotes those limits in its receipt and does not go past them.

Details and citations are in [docs/research/2026-12-05-retonr-grounding.md](docs/research/2026-12-05-retonr-grounding.md).

## What it is for

Producing a first draft you will think through. A researched, outlined, checked and refined draft is a better starting point than one model's first answer. It is still a starting point.

Your school, instructor, or employer may have rules about AI assistance and disclosure. You are responsible for knowing and following them.

## Principles

- Local first. Everything runs on your machine, and your text goes only to the routes you choose.
- No telemetry and no phone-home. No hosted service.
- Use what you already have. It drives the official command-line tools you are signed in to. It never reads, stores, or forwards their login tokens.
- Quota is a plan, not a guess. Unknown quota stays unknown. A paid route is never used unless you set an explicit cap.
- Sources are kept. Research output is stored as separate documents with where each claim came from.
- Rust, few dependencies, fast, and tested. The skeleton has zero dependencies.

The full list, including what homeworky will not do, is in [docs/non-goals.md](docs/non-goals.md).

## Documentation

| Area | Document |
| --- | --- |
| Plan in waves | [ROADMAP.md](ROADMAP.md) |
| Stages, job folder, adapter layer, quota planner, versions, QA, retonr handoff, skill packaging | [docs/architecture.md](docs/architecture.md) |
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

There is no license file yet. See [docs/open-questions.md](docs/open-questions.md).
