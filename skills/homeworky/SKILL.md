---
name: homeworky
description: Draft, research, refine, review, and study assignments, essays, book reports, lab reports, worksheets, and research papers using the local homeworky CLI pipeline; trigger when the user shares an assignment prompt, rubric, worksheet, brief, or study material, or asks for Quick lessons, Quiz me, or retuning a draft.
license: Apache-2.0
compatibility: requires homeworky binary on PATH
---

# homeworky

Thin wrapper over the local `homeworky` binary. Keep all pipeline logic, routing, quota checks, receipts, and file layout inside `homeworky`; never duplicate pipeline stages or store credentials in this skill.

## Workflow

1. Check or create a local profile (`name`, `level`, `language`, `locale`, `culture`, optional `course`, `style_guide`, `writing_preferences`, and `about_me`):
   - `homeworky profile list`
   - `homeworky profile set <id> --name "<Name>" --level <grade-10|undergraduate|...> --locale <en-US> [--style-guide APA] [--writing-prefs "<prefs>"] [--about "<bio>"]`
2. Inspect available local and opt-in routes (read-only, local-first):
   - `homeworky routes`
3. Intake the assignment to build `framing-brief.md`, `requirements.json`, and `questions.json` (real gaps only; keep prior examples separate with `--example`):
   - `homeworky intake --job <job-id> --profile <id> --file <prompt.txt> [--example <prior.txt>]`
   - Answer open questions via `homeworky answer <job-id> --id Q1 --value "<answer>"`
4. Preview the quota plan (dry-run, zero calls) or check job status:
   - `homeworky plan --job <job-id> --write`
   - `homeworky status [<job-id>] [--json]`
5. Run or resume Stages 2 through 9 (writes finished deliverable to `output/<job-id>/` first, then `study-guide.md` with Quick lessons and `handoff.md`):
   - `homeworky run <job-id> --model <model> [--local-url http://127.0.0.1:11434] [--judge-model <other-family-model>]`
   - `homeworky resume <job-id> --model <model>`
6. Optional post-delivery actions (never delay or gate the deliverable):
   - `homeworky retune <job-id> --feedback "<one-line adjustment>"`
   - `homeworky quiz <job-id> [--sheet | --interactive] [--tone plain|chill|hype|unhinged]`
   - `homeworky read <job-id> [--2m | --15m | --full] [--script]`
   - `homeworky eval --writer-model <model> --judge-model <other-family-model>`
   - `homeworky pin <job-id>` / `homeworky unpin <job-id>` / `homeworky prune`

## Guardrails

- Present output strictly as a draft to consider, never as finished work.
- Rubric ratings rank drafts and guide revision only; never report them as predicted grades.
- Never claim AI detector scores or bypasses; voice passes belong to `retonr` when installed.
- Never read, copy, or forward subscription cookies or API keys.
