# Profiles

A homeworky profile is the local, private record of who the work is for and how it should read. It is not a retonr style profile. retonr still owns voice matching and the wording pass; this file is name, level, language, locale, culture, and course context.

The agent is expected to understand both the assignment and this profile, and to pitch the work at the right level. A tenth-grade essay should be plausible as a tenth grader's work. The same pipeline should handle a second grader's math sheet and a PhD paper, in any language and culture the profile names. That pitch applies to research depth, outline, wording, examples, and the QA bar, not only to a line in the prompt.

## Fields

| Field | Role |
| --- | --- |
| Name | Used in headers, title pages, and form fields the assignment asks for. |
| Date | Not a stored calendar value. At output time, homeworky fills the current date automatically, in the profile's locale and in the assignment's date format when one is given. A job may set an explicit date when the assignment requires a particular one. |
| Grade or level | Set by the user, and can be tracked over time and advanced. Values range from early grades through secondary school, undergraduate, master's, and PhD, and can also be a named professional level. |
| Language | The language of the deliverable, unless the assignment itself is in a different language, in which case the assignment wins and the difference is recorded. |
| Locale and culture | Date, number, and name conventions, formality, and other cultural defaults. homeworky does not assume English or a US format. |
| Course or subject | Optional context: the course, subject, or program the work sits in. A job may narrow or override it. |
| Style guide preference | Optional default citation or formatting guide (such as `APA`, `MLA`, `Chicago`, or `IEEE`) used when an assignment is silent. Explicit assignment rules always take precedence. |
| Writing preferences | Optional concise preferences (such as active voice, direct sentences, or spelling conventions) applied across drafting stages. Full writing-style corpora remain in `retonr`. |
| About you | Optional personal context (background, interests, goals) that helps pitch examples and framing to the learner. Stored locally and never written verbatim into `output/`. |

Profiles live under the data directory, not in a job's working folder, and they are never auto-deleted. They are not uploaded by homeworky. When a job runs, only the fields that job needs may be sent to a route the user enabled, and the receipt records that.

Commands: `homeworky profile list`, `show`, `set`, and `advance` (the last proposes a new level and waits for confirmation or `--yes`). A job binds one profile via `--profile`.

## Level matching

- Generation, judging, and QA all see the bound profile's level and locale.
- "Plausible at this level" is a QA check, next to the rubric: the draft should meet the assignment without reading as the work of a different stage of education.
- If the assignment's implied level and the profile disagree, homeworky says so and, by default, pitches to the profile unless the user overrides it for that job. See [open questions](open-questions.md).
- The grade or level does not advance by itself. After a run, homeworky may suggest an advance; the user accepts it. See [open questions](open-questions.md).

## Privacy

The profile is local-first, like everything else in this project. It is not a network identity, not a shared cloud object, and not input to a detector.
