# Output and retention

Finished work and working files are kept apart. Working files may be large and are kept for 180 days by default, then eligible for pruning. Finished output goes to a separate `output/` directory that is never auto-deleted.

## Two kinds of deliverable

Intake decides which kind of output the assignment calls for. A job may be mixed (a short form plus a short write-up); each part is marked.

1. **Fill.** The user was given a worksheet, form, or template. The deliverable is a filled-out copy of that document, with answers in the right fields or blanks, and with name, date, and any required header filled in.
2. **Compose.** The deliverable is a new essay, paper, report, or similar, written to the assignment's formatting rules: structure, citation style, header, name, and date, cleanly laid out.

The date in either kind is the profile's dynamic date, unless the job sets a different one. Formatting follows the assignment first and the profile's locale where the assignment is silent.

Output is still a draft to consider. The user reads it, checks it, and owns it.

Next to the document, `output/` also holds a first-class `study-guide.md` and a short `handoff.md` (two-line summary, stance, and open questions with a quick way to answer). The study guide opens with Quick lessons, a focused brain dump of the key concept in a 2-minute or 15-minute size (including a short example in the 2-minute size), then the full guide (core ideas, key terms, arguments and counterarguments, likely class or quiz questions with short answers, and a quick self-check), written at the profile's level and in its language. Quick lessons is included by default, easy to ignore, skippable, and never extra homework. The deliverable is written first and is never delayed or gated by the study guide, Quiz me, fun mode, or read-aloud. Optional Quiz me results, if any, stay in that job's `work/` folder. See the [README](../README.md), the [roadmap](../ROADMAP.md), [architecture](architecture.md#study-guide-handoff-note-and-retune), and the [Quick lessons design](design/quick-lessons.md). The study guide can be read aloud locally.

## Directory layout

```text
<data-dir>/
  profiles/                 never auto-deleted
  courses/<course-id>/      per-class syllabi, textbooks, notes, and history; never auto-deleted
  tutor-notes/<profile>/    opt-in learner-approved tutor notes; never auto-deleted
  config.json               includes retention_days (default 180), caps, and enabled routes
  work/<job-id>/            working files; eligible for prune
  output/<job-id>/          finished deliverables; never auto-deleted
```

The default data directory follows the usual platform conventions (XDG on Linux) unless the user sets one. `output/` may be pointed at a different path, for example a folder in the user's documents. The recommended default is a sibling of `work/` under the data directory; see [open questions](open-questions.md).

`work/<job-id>/` is the job folder described in [architecture](architecture.md): brief, research, versions, notes, logs, receipts, and a staging copy of the draft. Those files can be extensive.

`output/<job-id>/` holds the finished document or documents, `study-guide.md`, and `handoff.md`. A tiny sidecar may also record the assignment title, the profile name used, the date filled, and the receipt id. It is not pruned when the work folder is. Deleting it is always a deliberate user action. Earlier drafts stay in `work/<job-id>/versions/` after a retune.

## Pruning rules

- Default retention for `work/` is 180 days, counted from the job's last write, and is configurable.
- `output/`, `profiles/`, `courses/`, `tutor-notes/`, and the config file are never auto-deleted.
- Nothing is deleted silently, including at startup. `homeworky prune` lists what would be removed and applies the deletions only with an explicit confirm (`--apply` or an interactive yes).
- A job can pin its work folder (`homeworky pin`) so it is skipped until unpinned.
- Prune never follows symlinks out of `work/`, and it refuses a path that would touch `output/`, `profiles/`, or `courses/`.

## Formats

Core `homeworky` CLI stays zero external dependencies: Compose jobs produce structured Markdown (`deliverable.md`) in `output/<job-id>/` with header, name, and date filled, plus optional sandboxed `.docx` export via system `pandoc --sandbox --from=markdown-raw_html` when `--docx` is passed. Fill jobs write `filled-draft.md`, structured `answers.json` keyed per task, and `original.txt` (from user `source-*.txt` brief files only). Each item in `answers.json` has a `label` with the part, number and letter printed on the sheet. An answer that cannot be paired with its question by that label stays empty and is named in `handoff.md`. Both-mode jobs write both sets cleanly. Companion workspace crate `crates/homeworky-docs` (`unsafe_code = "forbid"`, pure Rust) adds native `.pdf`/`.docx`/`.odt` text and rubric extraction, package-preserving DOCX `<w:sdt>`/legacy and ODT form fill-in, and pure-Rust `.docx` export wired directly into `homeworky-gui`. The survey is in [research/2026-12-06-document-formats.md](research/2026-12-06-document-formats.md). PDF worksheets are covered in [filling in PDF worksheets](pdf-forms.md).
