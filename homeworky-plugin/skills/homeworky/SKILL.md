---
name: homeworky
description: Draft, research, refine, review, and study assignments, essays, book reports, lab reports, worksheets, problem sets, and research papers using the local homeworky CLI pipeline; trigger when the user shares an assignment prompt, rubric, worksheet, brief, class context, or study material, or asks for Quick lessons, Quiz me, or retuning a draft.
license: Apache-2.0
compatibility: requires homeworky binary on PATH
---

# homeworky

Thin wrapper over the local `homeworky` binary. Keep all pipeline logic, routing, quota checks, receipts, and file layout inside `homeworky`; never duplicate pipeline stages or store credentials in this skill.

The packaged MCP profile is limited to deterministic math, SI and table checks on supplied inputs. Use synthetic examples. Never invoke the CLI to work around a refused operation. Confirm the assignment scope, local data directory, allowed routes and any spending limit before a separate full workflow.

## Workflow

1. Check or create a local profile (`name`, free-text `level`, `language`, plain `location` such as "Houston, TX, USA", optional `locale` and `culture` inferred from that place, optional `course`, `style_guide`, `writing_preferences`, and `about_me`):
   - `homeworky profile list`
   - `homeworky profile set <id> --name "<Name>" --level "<10th grade honors|PhD|...>" --language English --location "Houston, TX, USA" [--style-guide APA] [--writing-prefs "<prefs>"] [--about "<bio>"]`
   - `homeworky profile tell <id> "<a short note about interests or perspective>"`
2. Optionally set up or reuse a permanent per-class context library (`<data-dir>/courses/<course-id>/`) for syllabi, textbooks, lecture notes, formula sheets, academic year, and cross-assignment continuity:
   - `homeworky course list` / `homeworky course create <course-id> --title "<Course>" [--year 2026-2027] [--term "<term>"]`
   - `homeworky course add-doc <course-id> --file <doc.md> --role <syllabus|textbook|lecture-notes|formula-sheet|reference> [--replaces <M<n>>] [--valid-from YYYY-MM-DD] [--valid-until YYYY-MM-DD]`
3. Inspect available local and opt-in routes (read-only, local-first):
   - `homeworky routes`
4. Intake the assignment to build `framing-brief.md`, `requirements.json`, and `questions.json` (real gaps only; keep prior examples separate with `--example`; bind a class library with `--course`; optionally transcribe attached PNG/JPEG/WEBP scans locally with `--vision-model`):
   - `homeworky intake --job <job-id> --profile <id> [--course <course-id>] --file <prompt.txt> [--reading <notes.md>...] [--example <prior.txt>] [--attach <path>] [--vision-model <local-vl-model> --local-url http://127.0.0.1:11434] [--level "<override>"]`
   - Answer open questions via `homeworky answer <job-id> --id Q1 --value "<answer>"`
   - Optionally inspect the A+ Student workflow plan, distill `research/concept-notes.md`, or inspect a Pi-style harness session tree via `homeworky workflow <job-id> [--write-notes] [--session]`
5. Preview the quota plan (dry-run, zero calls) or check job status:
   - `homeworky plan --job <job-id> [--local-url http://127.0.0.1:11434] [--model <m>] [--judge-model <jm>] [--versions <n>] [--max-loops <n>] --write`
   - `homeworky status [<job-id>] [--json]`
6. Run or resume Stages 2 through 9 (writes finished deliverable to `output/<job-id>/` first, then `study-guide.md` with Quick lessons and `handoff.md` with its Claim Check Sheet):
   - `homeworky run <job-id> --model <model> [--mode auto|fast|agent|classic] [--review] [--max-turns <n>] [--num-ctx <tokens>] [--think auto|on|off] [--full-pipeline] [--local-url http://127.0.0.1:11434] [--judge-model <other-family-model>] [--version-models <m1,m2>]`
   - `homeworky steer <job-id> "<mid-flight steering instruction>"` (optional Pi-style steering note consumed at the next agent turn boundary)
   - `homeworky resume <job-id> --model <model> [--mode auto|fast|agent|classic]`
7. Verify and run optional post-delivery actions (never delay or gate the deliverable):
   - `homeworky review <job-id> --model <other-family-model> [--json]` (fresh-context review; each finding quotes the draft, and findings are suggestions to check, not a grade)
   - `homeworky check <job-id> [--nemalo-root <dir>]` (BM25+/RRF/MMR + ALCE + sentence-scoped atomic `FActScore`/`VeriScore` citation support + coherence + conflict resolution + echo-corroboration warnings + optional live Nemalo evidence-check + citation exports + fenced-code safety counts) or `homeworky check --math "<expr>"` / `--equation "<lhs=rhs>" --var x --value <val>` / `--value <num> --unit <u1> --expected <val> --expected-unit <u2> --allow-si-convert` / `--value <num> --convert-from <u1> --convert-to <u2>` / `--csv <path> [--x <col> --y <col>] [--welch-a <col> --welch-b <col>]` / `--code <path> [--lang python|node|rust]` (static review only). Never run assignment code or infer permission from an example, a prompt, a model or a clean scan.
   - `homeworky research --job <job-id> [--preview] [--saved-web <path> [url]] [--event-date YYYY-MM-DD] [--published-date YYYY-MM-DD] [--updated-date YYYY-MM-DD] [--source-role <role>] [--nemalo-root <dir> --nemalo-query "<q>"]` (optional preview, dated web evidence, or read-only local Nemalo library lookup)
   - `homeworky course remember <course-id> --job <job-id>`
   - `homeworky retune <job-id> --feedback "<one-line adjustment>" [--source-changed <S<n>>...] [--mode auto|fast|agent|classic] [--max-turns <n>]`
   - `homeworky check --formulas <draft.md>` (works out calculations written in math notation again and lists mismatches)
   - `homeworky figure <spec.json> [--out <file.svg>]` (draws an exact graph, number line, shape or diagram; `--list` names the kinds and `--example <kind>` prints a spec to start from)
   - `homeworky listen --file <speech.wav>` (turns speech into text on this computer with `whisper-cli`)
   - `homeworky quiz <job-id> [--sheet | --interactive] [--tone plain|chill|hype|unhinged]`
   - `homeworky tutor <job-id> [--plain | --buddy <pip|byte|nibble|kitsune>] [--course <id>] [--interactive | --hint | --example | --practice]` (optional secondary tutor with in-session BKT mastery and `LearnLM` pedagogy checks; memory stays session-only unless approved in `tutor-notes/`)
   - `homeworky read <job-id> [--2m | --15m | --full] [--script | --piper-model <voice.onnx> [--out <speech.wav>]]`
   - `homeworky eval --writer-model <model> --judge-model <other-family-model> [--mode auto|fast|agent|classic] [--max-turns <n>] [--suite quick|k-to-phd|full-20|full-30] [--filter <text>] [--ablate research|refine|loop|polish --write-policy] [--list]`
   - `homeworky pin <job-id>` / `homeworky unpin <job-id>` / `homeworky prune`

## Guardrails

- Present output strictly as a draft to consider, never as finished work.
- Rubric ratings rank drafts and guide revision only; never report them as predicted grades.
- Never claim AI detector scores or bypasses; voice passes belong to `retonr` when installed.
- Never read, copy, or forward subscription cookies or API keys.
