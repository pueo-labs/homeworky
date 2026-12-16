# Profiles

A homeworky profile is the local, private record of who the work is for and how it should read. It is not a retonr style profile. retonr still owns voice matching and the wording pass; this file is name, level, language, location, locale, culture, course context, and optional notes the learner chooses to keep.

The agent is expected to understand both the assignment and this profile, and to pitch the work at the right level. A tenth-grade essay should be plausible as a tenth grader's work. The same pipeline should handle a second grader's math sheet and a PhD paper, in any language and culture the profile names. That pitch applies to research depth, outline, wording, examples, and the QA bar, not only to a line in the prompt.

## Fields

| Field | Role |
| --- | --- |
| Name | Used in headers, title pages, and form fields the assignment asks for. |
| Date | Not a stored calendar value. At output time, homeworky fills the current date automatically, in the profile's locale and in the assignment's date format when one is given. A job may set an explicit date when the assignment requires a particular one. |
| Grade or level | Optional free-text Unicode field (for example `"5th grader"`, `"PhD"`, `"first-year apprentice"`, `"advanced in biology, new to statistics"`, `"lycee terminale"`, or blank/unspecified). Presets in the UI are optional examples, never validation gates. Existing canonical category values (`grade-1` through `grade-12`, `undergraduate`, `masters`, `phd`, `professional`) remain recognized for backward compatibility and explicit grade advancement only; custom text is never advanced automatically, and blank is never silently turned into grade 10. |
| Language | Optional primary language of the deliverable (independent from level and style guide), unless the assignment itself is in a different language, in which case the assignment wins and the difference is recorded. Everyday names such as `English` or `Deutsch` are stored as language codes. |
| Location | Optional plain place, such as `Houston, TX, USA` or `Osaka, Japan`. When locale and culture are still blank after the other fields on that save, homeworky infers them from the place and the language named on the profile. An unrecognized place stays blank rather than becoming US English. |
| Locale and culture | Optional date, number, and name conventions, formality, and other cultural defaults. homeworky does not assume English or a US format. An explicit locale or culture always wins over location inference. |
| Course or subject | Optional context: the course, subject, or program the work sits in. A job may narrow or override it. A saved class can also carry an academic year (`2026-2027`) under `<data-dir>/courses/`. |
| Personal notes | Optional short notes from `homeworky profile tell` or the desktop "Add Note" field. They stay on the profile and are shared with a route only inside `<profile_context_data>`. |
| Learning patterns | Optional local ledger of retune preferences and remembered class milestones. homeworky appends these on `retune` and `course remember`. They are not a grade record. |
| Style guide preference | Optional default citation or formatting guide (such as `APA`, `MLA`, `Chicago`, or `IEEE`) used when an assignment is silent. Explicit assignment rules always take precedence. |
| Writing preferences | Optional concise preferences (such as active voice, direct sentences, or spelling conventions) applied across drafting stages. Full writing-style corpora remain in `retonr`. |
| About you | Optional personal context (background, interests, goals) that helps pitch examples and framing to the learner. Stored locally and never written verbatim into `output/`. |

Profiles live under the data directory, not in a job's working folder, and they are never auto-deleted. They are not uploaded by homeworky. When a job runs, only the fields that job needs may be sent to a route the user enabled, and the receipt records that.

Commands: `homeworky profile list`, `show`, `set` (`--location`, `--language`, `--note`), `tell` (one conversational note), and `advance` (the last proposes a new level and waits for confirmation or `--yes`). A job binds one profile via `--profile`.

## Level matching and route context disclosure

- Each job distinguishes the saved profile's default level, any level explicitly stated by the current assignment, and any explicit per-job override (`--level` on `homeworky intake` or the per-job override field in `homeworky-gui`).
- If the assignment's stated level and the saved profile disagree, homeworky explains the conflict and lets you override for that job without modifying your saved profile.
- Only job-relevant profile context is shared with the chosen route, and all free-text profile fields are passed inside a bounded `<profile_context_data>` data block in the user prompt rather than injected as privileged system instructions. Display names (`display_name`), dates (`resolved_date`), and superseded default style guides stay local only.
- CLI (`homeworky intake`), TUI, GUI (`New Assignment` and `Handoff & QA`), `framing-brief.md`, and `handoff.md` show the effective level, its source, any conflict, and the exact context shared with routes.
- "Plausible at this level" is a QA check next to the rubric: scope and vocabulary fit the stated level without caricature or overriding the assignment rubric.
- Recognized sequential categories never advance by themselves; custom free-text levels never advance automatically. See [open questions](open-questions.md).

## Privacy

The profile is local-first, like everything else in this project. It is not a network identity, not a shared cloud object, and not input to a detector.
