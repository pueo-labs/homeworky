---
name: homeworky
description: Draft and refine assignments, essays, worksheets, reports, and research papers using the local homeworky CLI pipeline; use when the user provides a prompt, rubric, brief, or study material.
license: Apache-2.0
compatibility: requires homeworky binary on PATH
---

# homeworky

Thin wrapper over the local `homeworky` binary. Do not duplicate pipeline logic or store credentials in this skill.

## Commands

- `homeworky stages`: list the nine pipeline stages.
- `homeworky profile list | show | set | advance`: manage local profiles (name, level, language, locale, culture, course).
- `homeworky intake`: create a job folder, bind a profile, build a framing brief, extract requirements, and list only real gaps.
- `homeworky prune`: dry-run retention check on `work/` folders (never touches `output/` or `profiles/`).

Run `homeworky --help` for full flags and usage.
