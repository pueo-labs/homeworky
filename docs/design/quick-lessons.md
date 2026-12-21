# Quick lessons, Quiz me, and the optional tutor extras

The core function of homeworky is to get the work done. The deliverable comes first and is never delayed or gated by Quick lessons, Quiz me, fun mode, or read-aloud. Those extras are secondary. They are like a tutor who is there if you want one, who knows you might not have time, and who knows you still need to finish. Quick lessons is included by default in the study guide so it is easy to find, and it is easy to ignore. Quiz me, fun mode, and read-aloud run only if you want them (fun is on by default for the extras, with a plain option).

This file started as a design draft written 2026-12-06 against main at `c20b18f`, then folded into the repository against `3c0d2a0` with later owner decisions applied: unsourced slips and tutor insights are allowed when labeled as judgment; the 2-minute size includes a short worked example of a couple of lines; check answers use click-to-show; an optional Quiz me mode; and a fun layer.

Implementation status: implemented in Waves 7 and 10 across `src/study_guide.rs` (Quick lessons + deterministic `lint_quick_lessons`), `src/quiz.rs` (`homeworky quiz`), `src/fun.rs` (tone dial and local ASCII cards), `src/read_aloud.rs` (`homeworky read`), `crates/homeworky-tui`, and `crates/homeworky-gui`. Section 1 below is preserved as the historical 2026-12-06 grounding snapshot.

Evidence tags: `[P]` primary page opened when the design was first drafted (2026-12-06 morning). Those pages were not re-opened when this file was added to the repository unless a later note says so. `[K]` cited in that draft from prior reading and not re-checked live when this file was added. Do not treat a `[K]` cite as re-verified. `[E]` estimate or judgment. "research note :NN" means docs/research/2026-12-06-tutoring-quick-lessons.md line NN at the time of the draft; later line numbers may have moved.

---

## 0. Conflicts and surprises (read first)

1. **The tutoring research note landed mid-read, and the repo now defines the lesson shape.** `docs/research/2026-12-06-tutoring-quick-lessons.md` (156 lines) arrived in c20b18f at 08:26 PT, together with edits to README.md:19, 98 and 145, ROADMAP.md:3 and 79, docs/architecture.md:136, and docs/why.md:19. A first version of this draft was written against b0bff1d; it was then re-read and revised against the note and the new text. There is no other branch, and the repo has no pull requests, open or closed. The repo-defined per-lesson shape is now: "the one key concept, why it matters, the usual misconception or slip, a worked example or instance, and one optional self-explain or check" (README.md:98; docs/architecture.md:136). This design implements that shape and does not replace it.
2. **"Doing the homework for the student" is not a failure mode in this repo's own terms.** homeworky's deliverable *is* the homework draft: "writes a clean deliverable: either a filled-out copy of the homework document you were given, or a well-formatted essay or paper" (README.md:3), and "What you do with it is your choice and your responsibility" (README.md:23, docs/why.md:31). Integrity rules are the user's to follow (README.md:33-36, docs/why.md:51-56). So section 3.7 does not add an answer-withholding guard. The reframed guard is that Quick lessons must teach the concept rather than re-read the draft's answers, which serves "so you can learn more efficiently than you would grinding alone" (README.md:19).
3. **Evidence tension, recorded but not acted on.** The strongest field study of student AI use found that unrestricted GPT-4 access raised practice scores but lowered later unaided exam scores by 17%. A tutor that gave hints and used teacher-written solutions and common mistakes avoided that drop (Bastani et al., PNAS 2025) `[P]`. Delivering the full draft is a settled project decision (docs/why.md:27-31), so this draft does not propose changing it. The finding does argue that Quick lessons should transfer to a *similar* problem, not just restate this job's answer (section 3.2).
4. **Doc drift (resolved).** An earlier revision left output-and-retention.md and docs/README.md on the old "headline lessons" wording, and a few docs used typographic dashes. That was fixed in `3c0d2a0`. This design matches the current docs.
5. **The AI-tutor field is Socratic and interactive. Quick lessons, by the repo's definition, are not.** Quick lessons "never add work" and are "skippable" (ROADMAP.md:79). The research note reaches the same conclusion: "Give the concept; do not withhold it ... state the concept clearly, show the slip and an example, then offer an optional 'say it back' or near-transfer check" (docs/research/2026-12-06-tutoring-quick-lessons.md:145), and "Do not treat 'Socratic is always better' as settled" (:133).
6. **The 2-minute example (resolved).** The 2-minute size includes a real short worked example or instance, a couple of lines, inside the roughly 200-280 word listening budget. A one-line instance is not enough.

---

## 1. Grounding brief (cited)

**What homeworky is, in its own words.** It takes an assignment and a local profile. Intake builds a framing brief, then the pipeline "pitches the work at the right level, reads the course book and other sources, reasons through the problem from several angles, outlines, builds, critiques and fixes, and writes a clean deliverable" (README.md:3). "The output is a draft to consider" (README.md:9). Status: "docs-first. The code is a compiling skeleton that names the pipeline stages. Nothing calls a model yet" (README.md:38; src/lib.rs:4-5).

**Who it is for.** The zero-time case: "a huge paper due the next day" (README.md:15; docs/origin.md:3-7). The north star is "a tool well made enough to use all the way through school, from first grade through a fifth-year PhD", and the bar is "A-level work, done exceptionally well and efficiently." Quick lessons are there if you want them, and they are easy to ignore (README.md). It also serves non-homework long-form work: "reports, proposals, briefs, white papers, literature reviews, and research papers" (README.md:7).

**What a job is.** "A job is any long-form deliverable with a brief" (docs/architecture.md:7). It runs one at a time against `work/<job-id>/`, a bound profile, and `output/` (docs/architecture.md:7, 34-58). Output mode is `fill`, `compose`, or both (ROADMAP.md:17; docs/output-and-retention.md:7-10). Named use cases: "essays, lab reports, case studies, worksheets, and problem-set write-ups ... reports and briefs ... proposals and white papers ... research papers and literature reviews" (README.md:110-113). The Wave 7 sample jobs are "an essay, a book report, and a math set" (ROADMAP.md:85).

**Files a lesson can draw on**, all per job (docs/architecture.md:38-58):
- `framing-brief.md`: "what the instructor is actually asking for, and why (the point of the work, not only the prompt wording)" (docs/architecture.md:79). Each item is marked inferred, quoted, or missing (:87).
- `requirements.json` and the rubric (:40).
- `perspectives/`, whose default passes are "the instructor, a critic, and a student at the profile's level" (:120).
- `outline-check.json` (:46), `research/` and `sources.jsonl` (:42-43), `draft/` (:48), `qa-report.json` (:51, :103).

**The handoff**, which the repo uses in two senses:
- (a) `handoff.md`, "the short operator card: a two-line summary of the work; the stance or perspective the document takes, in one or two lines; open questions the run could not answer, each with brief context and a quick way to answer" (docs/architecture.md:140-144; README.md:96).
- (b) "the retonr handoff" in stage 9, the voice and wording pass (docs/architecture.md:240-255; README.md:117-124).

**The retune.** "The user can then send a single line of feedback: 'retune to include X', 'take this perspective instead', or 'answer: ...' to one of those questions. `homeworky retune` maps that line to the stages that have to change, reruns only those, and keeps the previous draft, study guide, and handoff under `work/<job-id>/versions/`" (docs/architecture.md:146; ROADMAP.md:81; README.md:106). The feedback is logged in `retune.jsonl` (docs/architecture.md:52).

**What exists for lessons today** (design only, no code):
- The study guide is "first-class" and "comes with every job by default and opens with Quick lessons, then the full guide": core ideas, key terms, arguments and counterarguments, likely class or quiz questions with short answers, and a quick self-check (docs/architecture.md:128-134; README.md:95).
- Quick lessons is "a small feature of the study guide, not a separate wave. There are exactly two optional sizes, both skippable, both at the profile's level" (docs/architecture.md:136).
- It is "a focused brain dump of the key concept, done the way a good tutor would, not a second assignment" (docs/architecture.md:136; README.md:98; ROADMAP.md:79).
- Each lesson has a fixed shape: "the one key concept, why it matters, the usual misconception or slip, a worked example or instance, and one optional self-explain or check" (docs/architecture.md:136).
- The 2-minute size (updated when this file was folded in): two or three headline lessons, each with the concept, why it matters, the usual slip, and a short worked example or instance of a couple of lines, inside a roughly 200-280 word listening budget, to read or hear aloud.
- The 15-minute size: "those lessons plus a short why or how per lesson, including a worked example and one or two optional checks, tailored to the work" (docs/architecture.md:136).
- Per-type specifics: "for math, the one big idea, the common slip, a worked example, and one optional near-transfer check; for an essay, how the argument or thesis works; for a book report, the theme and a key passage" (docs/architecture.md:136).
- Research note conclusions (docs/research/2026-12-06-tutoring-quick-lessons.md:137-147):
  - Keep it small and default, and "Never claim two-sigma results" (:141).
  - Use one tutor-style pattern per lesson (:143) and exactly two sizes; the 15-minute size "must not become a problem set" (:144).
  - "Give the concept; do not withhold it" (:145).
  - "Pitch to the profile ... Do not build a separate product per level" (:146).
  - Do not turn it into an "unguided answer-bot" (:147).
- The note's own limits: no misconception-first literature opened (:89), and no tutoring RCT on a 2-minute artifact at first grade or PhD found (:155).
- "Quick lessons never adds work: no quizzes required, no streaks, no extra assignments. The finished deliverable does not depend on using it" (docs/architecture.md:136; ROADMAP.md:79; README.md:98).
- The study guide "is drafted here [Wave 6 QA] at the profile's level and language, then finalized in Wave 7" (ROADMAP.md:66). It is written to `output/` "after the wording path" (docs/architecture.md:250).
- Read-aloud: "Optional `homeworky read` for the study guide, including either Quick lessons size, local first (OS text-to-speech, or a local TTS binary if present). Cloud TTS only through an enabled route. No TTS crate until the open question is decided" (ROADMAP.md:80; docs/architecture.md:138; docs/open-questions.md:36-38).
- Wave 7 exit: "a complete study guide with both Quick lessons sizes" (ROADMAP.md:85).

**Invariants** (AGENTS.md:54-64):
- No telemetry or phone-home of any kind (:56).
- "Every claim in a draft keeps its source ... nothing unsourced is presented as fact" (:60).
- Voice and style belong to retonr (:61).
- "A rubric score ranks drafts. It is never shown as a predicted grade" (:62).
- "The output is a draft for a person to review, never presented as finished work" (:63).

**Engineering and style rules** (AGENTS.md):
- "Prefer small, explicit interfaces and deterministic validation at trust boundaries" (:21).
- "Do not claim that probabilistic semantic checks provide formal guarantees" (:22).
- "Add regression fixtures for every fixed intake, pipeline, or output defect" (:23).
- At least 80 percent line coverage (:13).
- No emojis (:6), no en or em dashes (:7), and no tool attribution (:5).

**Non-goals** (docs/non-goals.md):
- No telemetry or analytics (:7). No hosted service or accounts (:8). Data stays on disk except for an enabled route (:9).
- "Not a voice engine" (:26). "Not a grader of record" (:27). "Not a citation or fact oracle. It flags claims and sources a person must verify" (:28).
- "Not a replacement for the person" (:29). No legal advice (:30).
- "No automatic reroute after a vendor refusal ... and no rewriting of a prompt to disguise the task" (:33).

**Privacy and data.**
- "Local is the guaranteed path" (docs/architecture.md:288).
- Profiles are never uploaded as a file (docs/non-goals.md:9).
- Text from the assignment, the web, and other models is untrusted data and "never selects tools, routes or files" (docs/architecture.md:197).

**Stack and performance.**
- Rust with zero dependencies: "Rust, few dependencies, fast, and tested" (README.md:149; Cargo.toml:10).
- "No new dependency without a written reason and a decision on the open question" (ROADMAP.md:5).
- Clippy with `-D warnings` (ROADMAP.md:5).
- The design bar covers "the study guide" too: "exceptionally well made and professional" (docs/architecture.md:268).

**Profile.** Name, dynamic date, grade or level, language, locale and culture, and course (docs/profiles.md:9-16). "homeworky does not assume English or a US format" (:15). If the assignment's language differs, "the assignment wins and the difference is recorded" (:14). The pitch "applies to research depth, outline, wording, examples, and the QA bar, not only to a line in the prompt" (:5).

**Issues.**
- 8 open, all Wave 1 setup (#1-#8). None mentions the study guide or Quick lessons; #8 mentions "handoff" only in the AGENTS sense.
- 0 closed, so nothing has been closed as not planned.
- No PRs.

**Code paths.** "job", "handoff" and "retune" have no code yet. src/lib.rs defines only the `Stage` enum: ingest through voice (src/lib.rs:16-49), plus three name tests. src/main.rs only prints the stages and the version (src/main.rs:9-27).

**Not read in full.** The tutoring note was read in full. Other docs/research notes besides README, rubrics and prior-art were searched for relevant terms (study, guide, level, language, TTS, lesson, learn), and nothing bore on Quick lessons. Issue bodies were scanned for keywords, not read line by line.

---

## 2. Evidence (brief)

The repo's tutoring note (section 1 above) already covers expert tutors (Lepper; Chi), Bloom and its critiques, high-dosage tutoring, worked examples and fading, retrieval and self-explanation, and the Harvard AI-tutor RCT. The points below add only what that note does not open, or confirm it independently.

- **Tutoring effect size.** Bloom's 1984 "2 sigma" claim (Educational Researcher 13(6), doi:10.3102/0013189X013006004) `[K]` came from narrow tests on unfamiliar topics, and from tutoring bundled with extra quizzes, corrective feedback and retesting. Rigorous meta-analyses find about 0.33-0.37 SD, and none of 96 RCTs reached two sigma (von Hippel, Education Next 2024, citing Nickow, Oreopoulos and Quan 2020, NBER w27476) `[P]`. Consequence: do not promise tutor-level gains. The low-cost active parts are feedback and optional retrieval.
- **Worked examples, and guidance for novices.** Studying worked examples beats unguided problem solving for novices (Atkinson et al. 2000, RER, doi:10.3102/00346543070002181; Kirschner, Sweller and Clark 2006, doi:10.1207/s15326985ep4102_1) `[K]`.
- **Expertise reversal.** Detail that helps novices becomes redundant load for experts and can hurt them (Kalyuga et al. 2003, doi:10.1207/S15326985EP3801_4) `[K]`. Consequence: the PhD level gets no basic worked examples.
- **Retrieval practice.** Testing yourself improves long-term retention more than restudying (Roediger and Karpicke 2006, doi:10.1111/j.1467-9280.2006.01693.x). Dunlosky et al. 2013 rate practice testing as high-utility (doi:10.1177/1529100612453266) `[K]`. Consequence: one or two optional check questions, answers shown, never scored.
- **Misconception-targeted explanation.** This fills the gap the note leaves open (research note :89). Refutation texts, which state the misconception, say why it is wrong, and give the correct idea, beat plain exposition for conceptual change (Tippett 2010 review, doi:10.1007/s10763-010-9203-x) `[K]`. The Bastani GPT Tutor fed in teacher-written common mistakes `[P]`. The Kestin tutor was "enriched ... with comprehensive, step-by-step answers" for accuracy (research note :125).
- **Cognitive load and segmenting.** Working memory is narrow, so extraneous load competes with learning (Sweller 1988, doi:10.1207/s15516709cog1202_4) `[K]`. Learner-paced segments beat one continuous stream (Mayer, Multimedia Learning, 3rd ed., 2021, segmenting principle) `[K]`.
- **Reading and listening rates.** Adult silent reading of English non-fiction averages 238 wpm. Oral reading averages 183 wpm and is "in line with maximum listening speed". Rates are lower for children and second-language readers, and other languages differ by how many words they need for the same message (Brysbaert 2019, doi:10.1016/j.jml.2019.104047) `[P]`.
- **Readability.** Text complexity is qualitative plus quantitative plus reader and task, not a formula score alone (Common Core Appendix A, corestandards.org/assets/Appendix_A.pdf) `[K]`. Formula readability scores are English-normed `[E]`.
- **Writing for the ear.** Spoken math needs explicit verbalization rules (ClearSpeak and MathSpeak styles, implemented by MathCAT, nsoiffer.github.io/MathCAT) `[K]`. Pause and emphasis markup exists (W3C SSML 1.1) but OS engines support it unevenly `[K]`. Short sentences and the main point first are standard plain-language practice `[K]`.
- **Culturally responsive explanation.** Examples and references drawn from learners' contexts improve engagement and understanding (Gay 2002, doi:10.1177/0022487102053002003; Ladson-Billings 1995, doi:10.3102/00028312032003465) `[K]`. Notation and conventions are local data, for example number and date formats in Unicode CLDR (cldr.unicode.org) `[K]`.
- **Current AI tutors.**
  - ChatGPT study mode (2025-07-29) uses Socratic questions, hints and knowledge checks, and is "powered by custom system instructions" with admitted "inconsistent behavior" `[P]`.
  - Gemini Guided Learning (2025-08-06) is built on LearnLM and adds quizzes and multimodal material `[P]`.
  - Claude added a "Learning" style for all users on 2025-08-14 `[P]`.
  - LearnLM's report: "generative AI systems are tuned to present information by default, rather than engage users ... as a human tutor would" `[P]`.
  - Khanmigo is Socratic and avoids giving answers `[K]`.
  - Where they slip into generic summaries: their lessons do not know the student's actual assignment, rubric, or draft. They default to topic-level exposition, and their quality depends on prompt adherence `[E]`. All are interactive and session-based, which homeworky's Quick lessons deliberately are not.

---

## 3. Design

### 3.1 Content structure

The shape is common to every job (both sizes are always written, per ROADMAP.md:85). Serves: "exactly two optional sizes, both skippable" (docs/architecture.md:136).

```text
## Quick lessons
(Skip this any time. Nothing here is required.)

### 2 minutes
1. <Lesson title, a plain claim, not a topic label>
   <The concept; why it matters for this job; the usual slip, labeled if it is tutor judgment; a short worked example or instance, a couple of lines, not one line; where it shows in your draft (section ref). All of this stays inside the 200-280 word listening budget for the whole 2-minute size.>
2. ...
3. ... (optional third)

### 15 minutes
For each lesson above, same numbering:
- The idea, said once more in one line
- Why or how: the mechanism (the "why the method works" or "how the argument works")
- The usual slip: the misconception, named, then corrected (refutation shape)
- A worked example or instance, by type (table below)
- In your draft: the section ref and one line on how it is applied there
- Optional: one "say it back" prompt (self-explain) or one near-transfer check
Across the size: 1 or 2 optional checks in total (docs/architecture.md). A check answer is hidden behind a click-to-show Markdown block: `<details><summary>Show answer</summary>...</details>`. For read-aloud, the question is read, then a short pause, then the answer.
```

**Budgets.** These are `[E]`, derived from Brysbaert's rates. Serves "a few lines each, to read or hear aloud" (docs/architecture.md:136).
- Time is the binding budget, because the text must work read aloud (ROADMAP.md:80). Spoken pace is set at about 150 wpm for adults and lower for young listeners, slower than the 183 wpm oral mean, to leave room for pauses.
  - 2 minutes: 200-280 words for adults; 140-200 words for grades 1-3.
  - 15 minutes: 1,300-1,800 words for adults. That is about 12 minutes of speech, plus about 3 minutes for the optional check question. Grades 1-3 get 700-1,000 words.
- Per-language word ceilings are scaled by a small factor table, because languages differ in words per message (Brysbaert `[P]`). Example: languages written without spaces, such as Japanese, are budgeted in characters `[E]`.
- The checks are deterministic. They reuse the Wave 1 word-counting helper (ROADMAP.md:23) and need no new crate.

**By work type.** Within the shape above, the "why or how" and "slip" slots change. The type comes from intake (fill, compose, or mixed; docs/output-and-retention.md:7) plus the framing brief's genre (docs/architecture.md:85).

| Work type (repo source) | Typical lessons (2 or 3) | Why or how slot | Usual slip slot | Sibling worked example |
| --- | --- | --- | --- | --- |
| Essay or argument (README.md:110) | "how the argument or thesis works" (docs/architecture.md:136): the thesis move this prompt asks for; how evidence earns a claim; the counterargument the instructor expects | How the draft's argument is built: claim, reason, evidence, warrant | A missing claim, a hidden assumption, or evidence that does not support the thesis (research note :102) | "a tight walk-through of that structure, not a second essay" (research note :102), quoting the draft's own thesis and one supporting paragraph |
| Book report (ROADMAP.md:85) | "the theme and a key passage" (docs/architecture.md:136); one character or structural choice that carries it | What the theme is and how the text shows it, with page refs from the course book in `research/` | "a plot-only reading, or a theme too broad to be in the text" (research note :103) | "The passage is the worked example" (research note :103), cited to its source record |
| Math set or worksheet, fill (README.md:110; ROADMAP.md:85) | "the one big idea" (docs/architecture.md:136) the set practices, and the condition that tells you when it applies | Why the method works, in words first, then the notation | "the common slip" (:136) for this method, for example distributing a minus sign | A worked example with different numbers from any job problem, then "one optional near-transfer check" (:136) with its answer below |
| Lab report or science (README.md:110) | The hypothesis-to-evidence chain; the variable controlled; what the error source means | Why the measurement supports or limits the conclusion | Confusing correlation with cause; reporting precision the instruments cannot give | A short parallel setup |
| Research paper or literature review (README.md:113) | The gap the paper claims; how its sources position against each other; the method's main limit | How the argument in the literature is structured, with source ids | Listing sources instead of synthesizing them; overclaiming from one study | No basic example at advanced levels (expertise reversal); a contrasting source pair instead |
| Report, brief, proposal or white paper (README.md:111-112) | What the audience must decide; the requirement the template is checking; the trade-off the recommendation rests on | Why this structure serves the reader's decision | Burying the recommendation; restating requirements without meeting them | Not needed at professional levels; a two-line before and after |
| Mixed (docs/output-and-retention.md:7) | At most one lesson per part, still 3 lessons in total | Per part | Per part | Per part |

Lesson count: "two or three headline lessons" (README.md:98), never more; the note says "one to three ideas" (research note :95). For grades 1-3, the default is 2 `[E]`. Rows other than essay, book report and math are my judgment, reusing the same pattern, as the note does for its three (research note :99).

### 3.2 Picking the key concept and the usual slip from the actual job

Serves: "what the instructor is actually asking for, and why" (docs/architecture.md:79), and "tailored to the work" (docs/architecture.md:136).

Inputs come only from this job folder. Each lesson candidate must pass four tests:

1. **Asked for.** The concept is named or implied in `framing-brief.md` (its quoted, inferred or implied items) or in a rubric criterion in `requirements.json`. A lesson that maps to no brief item or criterion is dropped.
2. **Load-bearing.** The concept is applied in the draft: it maps through `outline-check.json` to at least one section or answer. Each lesson carries that section or field reference, so "In your draft" can point to it.
3. **Sourced or labeled.** Factual content traces to `sources.jsonl` records. Tutor insights and unsourced likely slips are allowed and labeled as judgment (AGENTS.md).
4. **Ranked.** Candidates are ranked by rubric weight, then by how much of the draft depends on the concept. Ties go to the concept the "student at the profile's level" perspective note (docs/architecture.md:120) flagged as hard.

**Choosing the misconception**, in priority order:
- (a) A slip actually observed in this run: a `partly` or `not met` QA item, or a fix that QA applied (docs/architecture.md:103), described in general terms.
- (b) A slip named in the course materials or in `research/`, with its source id.
- (c) A slip the student perspective pass predicted.

Slips with no source are allowed. They are labeled as a tutor's judgment. Every lesson mixes sourced points with tutor insights, and the insights are labeled. That matches the AGENTS.md invariant: nothing unsourced is presented as fact; a tutor insight or likely slip without a source is labeled as judgment.

**Worked example placement.** For math and other fill work, the worked example uses a parallel problem and points back to the draft; it does not replay the draft's own solution. For essays and book reports, the repo's own examples (a walk-through of the argument's structure, and a key passage) do draw on the work itself. Reasons for the math rule:
- Transfer to a similar problem is what Bastani's exam measured `[P]`.
- A replay adds nothing the deliverable does not already contain.
- It serves "you can actually learn a couple of key lessons, if you want to, and talk about the homework or the topic if asked" (README.md), and the repo's "one optional near-transfer check" (docs/architecture.md). The deliverable does not depend on using it.

**Recording the picks.** No new working file. Each lesson in `study-guide.md` carries its anchors inline: the brief item or criterion id, the draft section, and the source ids. This serves "Prefer small, explicit interfaces" (AGENTS.md:21) and keeps the job folder layout (docs/architecture.md:34-58) unchanged.

### 3.3 Scaling by level, locale and culture

Serves: "written at the profile's level and in its language" (ROADMAP.md:79), and the profile's "Level, language, and culture are inputs to every stage that writes prose" (README.md:143).

| Band (docs/profiles.md:13) | Sentence target `[E]` | Register | Worked example | Abstraction |
| --- | --- | --- | --- | --- |
| Grades 1-3 | 8-12 words, one idea per sentence | Warm, concrete, second person | Always; everyday objects drawn from the assignment's own context | Concrete first, then one named idea |
| Grades 4-8 | 10-15 | Direct, friendly | Always | Names the method or term once it has been shown |
| Grades 9-12 | 12-18 | Plain, peer-respectful | Usually | Mechanism and conditions |
| Undergraduate | 15-20 | Academic but spoken | When the method is new | Assumptions and limits |
| Master's and PhD | 15-22 | Colleague to colleague | Rarely (expertise reversal); a contrasting case instead | The contested move, method limits, positioning in the literature |
| Professional | 12-18 | Executive, decision-first | No | Trade-offs and the decision |

- **One pattern, scaled.** "The profile, not a separate product, is what scales" (research note :115). The bands above refine the note's three (research note :111-113).
- **Level source.** The bound profile's level wins by default when the assignment implies a different level, following open question 9's recommendation (docs/open-questions.md:42). Quick lessons inherit that pitch and add no setting of their own.
- **Language.** The profile language, unless the assignment is in another language, which wins (docs/profiles.md:14). Lessons are written natively in that language, not translated from English. The term for the concept is the one the course uses, from `research/` or the brief.
- **Notation and conventions.** These come from the profile's locale (docs/profiles.md:15):
  - Decimal comma or point, digit grouping, and units.
  - Long-division layout and the order-of-operations mnemonic the class uses: PEMDAS, BODMAS or BEDMAS is a regional choice `[K]`. Only one is named, matched to the course materials.
  - Citation style from `requirements.json`.
  - Essay structure conventions. For example, the five-paragraph form is a US school convention, and other systems teach different argumentative shapes, such as the French dissertation plan `[K]`. Shapes are named only when the brief implies them.
- **Examples and culture.** Use the assignment's and the course's own context first, since it is already culturally situated. Then use neutral everyday contexts from the profile's locale. Never use stereotyped "cultural" decoration (Gay 2002 `[K]`). Avoid idioms that do not travel.

### 3.4 Read-aloud shape

Serves: "to read or hear aloud" (docs/architecture.md:136), and `homeworky read` with OS TTS and no crate (ROADMAP.md:80; docs/open-questions.md:38).

One file serves both readers and listeners: `study-guide.md` stays the single source. Rules:
- **Ear-first sentences.** The main point comes first. One clause per sentence where the level allows. No parentheticals carrying content. No "see above" or "as shown in the table".
- **No visual-only content.** Quick lessons contain no tables, diagrams or images. Lists are at most 3 items and are spoken as "first ... second ...". When a figure in the draft matters, it is described in words.
- **Spoken math.** Every formula is written twice on one line: the notation, then a spoken gloss in the profile language, ClearSpeak style `[K]`. Example: "x² + 3x = 0, read as: x squared plus three x equals zero". The gloss is model-written text, so no math-speech crate is needed. `homeworky read` reads the gloss and skips the raw notation; the exact marker is a small format detail for Wave 7.
- **Pause points.** A blank line between segments is the pause, and each lesson is one segment (segmenting `[K]`). Before an optional check question there is a spoken cue ("Optional. Pause here if you want to try it."). The question is read, then a short pause, then the answer. In the Markdown file the answer stays hidden behind a click-to-show `<details>` block. No SSML is required in the file; OS engine support varies `[K]`, and a short pause can be a brief silence the reader inserts, or a small engine-specific gap when one is available. Plain Markdown stays readable. The choice of local TTS engine stays an [open question](../open-questions.md).
- **Numbers, dates and units** are written the way the locale speaks them where the TTS might misread them, for example ordinal dates and unit names, not symbols.
- **No visual-only style signals.** No emoji (AGENTS.md:6). Nothing depends on color or bold to carry meaning.

### 3.5 Tie-in to the handoff and the retune

**Handoff (`handoff.md`).**
- Quick lessons are not copied into `handoff.md`. It stays "the short operator card" (docs/architecture.md:140).
- Lesson 1 is chosen to be consistent with the handoff's stance line (docs/architecture.md:143), so the person can explain the position the draft takes, which serves "talk about it" (docs/why.md:19).
- When intake or QA leaves a level mismatch or a concept gap open, it appears as one of the handoff's open questions, with a one-line way to answer (docs/architecture.md:144). It is not raised inside Quick lessons.

**retonr handoff (stage 9).**
- The study guide is not sent through retonr. retonr owns the deliverable's voice (AGENTS.md:61; docs/non-goals.md:26), and the guide is homeworky's own explanatory text.
- The guide is written "after the wording path" (docs/architecture.md:250), so its draft references point at the final staging text.

**Retune.**
- Any retune that reruns build, refine, QA or polish (stages 4-8) also regenerates both Quick lessons sizes, because lessons anchor to draft sections. That includes "take this perspective instead".
- A retune aimed only at the guide uses the existing forms, for example "retune to include the quadratic formula in Quick lessons" or "retune to include a simpler explanation". It maps to the study-guide write alone and does not rerun the deliverable.
- Earlier guides are kept under `work/<job-id>/versions/` (docs/architecture.md:146), and the line is logged in `retune.jsonl` (:52).
- No new verb and no new file. This serves "reruns only the affected stages" (ROADMAP.md:81).

**Which stage drafts it.** The guide is drafted during QA, using the same perspectives and evidence (ROADMAP.md:66), and finalized in stage 9 (ROADMAP.md:79). Lessons reuse the QA findings instead of new model calls where possible, so they cost little plan budget (docs/architecture.md:213).

### 3.6 What makes it exceptional, not a generic AI summary

1. **Swap test.** A lesson that would read the same for a different student's job on the same topic is generic, and it fails. Every lesson names this brief's ask, this rubric's criterion, and this draft's section. Serves "tailored to the work" (docs/architecture.md:136).
2. **The instructor's "why", not the topic.** Lessons teach what the work is testing, taken from the framing brief's "why" (docs/architecture.md:79), not an encyclopedia entry.
3. **One named slip, refuted.** Not a list of tips. The refutation shape `[K]`.
4. **Teaches transfer.** For math, a worked example and near-transfer check on new numbers, not a replay of the answer `[P]` (Bastani); for essays and books, the draft's own structure or a key passage.
5. **Sourced or labeled, and level-plausible.** Factual claims carry source ids. Tutor insights and unsourced slips are labeled as judgment (AGENTS.md). The level is checked by the same QA bar as the draft (docs/profiles.md).
6. **Ear-first and strictly bounded.** Exactly two sizes with time budgets, checked deterministically.
7. **It stops.** No "want to learn more?", no prompts to chat, no streaks, no progress tracking. Nothing records whether it was read, which serves AGENTS.md:56 and README.md:98. This is the clearest difference from interactive study modes that "track progress" `[P]`.
8. **Judged by a different family** than the writer, with order randomized (docs/architecture.md:153).
9. **No inflated claims.** The guide never claims learning gains or tutor equivalence: "Never claim two-sigma results" (research note :141).

### 3.7 Failure modes and guards

| Failure | Guard | Serves |
| --- | --- | --- |
| Wrong concept (a topic adjacent to what is assessed) | The asked-for test (3.2.1) requires a brief item or rubric id; a judge on another route checks fit against the brief | docs/architecture.md:79, 153 |
| Hallucinated facts or quotes | The source id is required for every factual sentence. The polish-style diff guard blocks changes to facts and quotes (ROADMAP.md:67). Claims with numbers or dates join the QA verify list (docs/architecture.md:235) | AGENTS.md:60; docs/non-goals.md:28 |
| Replays the answer instead of teaching (the repo's version of "doing the homework"; see conflict 2) | For math and fill work, the worked example and near-transfer check must differ from every job problem; a deterministic check compares numbers and text against `requirements.json` tasks. Essays and book reports instead quote the draft's structure or a passage, as the repo intends | README.md:19, 95; research note :147 |
| Claims of learning gains | No sentence claims tutor-level or measured gains | research note :55, 141 |
| Adds work, or becomes a problem set | At most 1 or 2 checks per size, each labeled optional; a near-transfer check hides its answer behind click-to-show, and never gates the answer ("must not become a problem set", research note :144). Wording that implies a requirement (must, due, score, streak, unlock) is flagged per language. Nothing is stored about use | docs/architecture.md:136; AGENTS.md:56 |
| Talking down, or talking past | The level-plausibility QA check applies to lessons. The expertise-reversal rule applies at master's level and above. The register table (3.3) | docs/profiles.md:25; ROADMAP.md:79 |
| Cultural or notation misfit | Locale-driven notation; course terms first; a fixture per locale with planted wrong notation | docs/profiles.md:15 |
| Length creep | Deterministic word and character ceilings per size, level and language; the guide build fails over budget, and the overflow is trimmed, not reflowed | README.md:98 ("a few lines each") |
| Stock assistant phrasing ("Great question", "Let's dive in") | The same stock-phrasing pass as the draft | docs/architecture.md:222, 236 |
| Unreadable aloud (raw symbols, tables) | A deterministic lint: no tables or images in Quick lessons; a spoken gloss on every formula line | ROADMAP.md:80 |
| Untrusted text steering the lesson (assignment or web text trying to inject instructions) | Assignment and web text pass as data only | docs/architecture.md:197 |
| Presented as authoritative grading | Lessons never mention a score or a predicted grade | AGENTS.md:62 |

No guard claims a formal guarantee; the semantic checks are probabilistic (AGENTS.md:22).

### 3.8 Testing quality

Serves: "golden tests on sample assignments" (ROADMAP.md:26), the Wave 7 exit (ROADMAP.md:85), the Wave 8 eval "on a held-out set that includes more than one level and more than one language" (ROADMAP.md:90), and "regression fixtures for every fixed ... output defect" (AGENTS.md:23).

**Deterministic, in `cargo test`, no model** (counts toward 80 percent coverage, AGENTS.md:13). Each check is a golden test:
- exactly two sizes;
- 2 or 3 lessons;
- budget ceilings per size, level and language;
- every lesson has its anchors (brief or criterion id, draft section, source ids) and each one resolves;
- checks are labeled optional, number 1 or 2 per size, and answers are in click-to-show `<details>` blocks;
- every lesson has the tutor-style slots (in the 2-minute size: the concept, why it matters, the usual slip, and a short worked example or instance of a couple of lines); unsourced insights are labeled as judgment;
- no tables or images in Quick lessons;
- a spoken gloss on every formula line;
- the per-language required-work wording list;
- no emoji.

**Fixture matrix.** Work type, level and locale. At minimum:
- Work types: essay, book report, and math set (the Wave 7 trio), plus a fill worksheet, a lab report, and a literature review.
- Levels: grade 2, grade 10, undergraduate, and PhD.
- Locales: en-US; es-MX; fr-FR (decimal comma, a different essay shape); de-DE; and one language written without spaces (ja-JP) for character budgets.
- Not the full cross product: each work type appears at two or more levels and in two or more locales `[E]`.

**Planted-defect fixtures**, in the style of the Wave 6 exit (ROADMAP.md:72):
- a wrong concept;
- an unsourced fact presented as fact (a labeled tutor judgment is allowed);
- a streak or "required" phrase;
- an over-budget lesson;
- a raw formula without a gloss;
- a math worked example identical to a job problem;
- US notation in an fr-FR profile.

Each defect must be caught.

**Rubric for the judged pass.** It is analytic and has three levels (met, partly, not met), following docs/research/2026-12-05-rubrics.md:16-17. The judge runs on a route that did not write the lessons, with order randomized (docs/architecture.md:153). Criteria:
1. Concept fit to the brief and rubric
2. Misconception specificity, with a refutation, plus the tutor shape (all five slots present)
3. Anchored to this draft (the swap test)
4. Accuracy and sourcing
5. Level plausibility
6. Locale and notation fit
7. Ear-readiness
8. Within budget
9. Adds no work and makes no claims of learning gains

Scores rank versions only, never as quality grades shown to the user (AGENTS.md:62).

**Read-aloud checks.**
- In CI: deterministic lint only. The self-hosted runner may lack a TTS engine, and no crate is added.
- Manual: a listening pass on macOS `say`, Windows SAPI and Linux `spd-say` for each fixture locale, in Wave 10's cross-platform hardening (ROADMAP.md:108), recording any symbol the engine misreads as a regression fixture.

**Human review.** In Wave 8, a teacher or tutor reviews the lessons at two or more levels, and disagreements with the judge are reported (ROADMAP.md:90). There is no usage measurement and no telemetry (AGENTS.md:56).

---

### 3.9 Optional Quiz me

Quiz me is a separate, opt-in mode. It runs only when the user asks (`homeworky quiz`, the same action in the desktop app, or a skill or plugin action). Quick lessons stays as it is and never requires a quiz. The deliverable is already written before any quiz is offered. Fun never gates an answer, and the quiz never adds required work: skip or stop at any time.

`homeworky quiz` generates 20 or more questions agentically from that job's sources, draft, framing brief, and lessons. Question types are mixed, at the profile's level and in its language: recall, why, apply, spot-the-slip, and near-transfer for math.

Two ways to take it:

1. **Show all answers.** A study sheet. Each question has its answer and a short explanation, hidden behind click-to-show (`<details><summary>Show answer</summary>...</details>`).
2. **Interactive quiz.** One question at a time. After each answer, say whether it is correct and why, citing a source or labeling the reason as tutor judgment. Open answers can receive partial credit. Grading open answers uses an enabled route, with local first.

A short summary at the end lists missed concepts and points back to the matching Quick lesson. No streaks. No scores stored beyond the job's own `work/` folder. No telemetry. Results stay local.

This is optional retrieval practice with feedback that explains the why, as discussed in the [tutoring research note](../research/2026-12-06-tutoring-quick-lessons.md) (Roediger and Pyc 2012 on retrieval practice `[P]` in that note). It is not a claim of measured learning gains.

### 3.10 Make it fun

Fun is for the optional extras (Quiz me, and Quick lessons where it fits). It is not the core product. It never delays the deliverable, never adds work, and never gates an answer.

Fun is on by default for those extras, with a tone dial: chill, hype, or unhinged. There is also a plain option for anyone who wants it straight.

The aim is that Quiz me feels like a game, not like more school: over the top, with memes and GIFs, while staying kind and school-appropriate. Scale the tone to the profile's level and culture: goofy for first grade, dry wit for a PhD. No punching down. Playful roasts target the mistake, never the person. Add combo and hype moments, a boss-question finale, and silly themed rounds pulled from the topic. In the desktop app, add sound effects and screen effects, and tie them to the retro themes (phosphor green or amber CRT, a hacker-movie vibe).

Memes and GIFs are privacy-first:

- By default, everything is made locally: caption-on-template memes from a small bundled, permissively licensed template set, or templates the user drops in; text and ASCII art; terminal animations in the CLI; and local image generation if the user has a model. Bundled template licenses are recorded before any asset is shipped. User-dropped assets stay local and are the user's to license.
- Fetching GIFs from an online service (Tenor, GIPHY, and the like) is an opt-in route only, because search terms would leave the machine. It is off by default and falls under the no-telemetry invariant (AGENTS.md). It is never required to see an answer or finish a quiz.

Repo docs themselves stay in the AGENTS.md style: no emoji, no typographic dashes. This section describes the fun; it does not fill the docs with it.


## 4. Decisions

Owner decisions, applied in this file:

1. **Slips and insights without a source.** Allowed, and labeled as a tutor's judgment. Every lesson mixes sourced points with tutor insights, and the insights are labeled. The AGENTS.md invariant now reads that nothing unsourced is presented as fact; a tutor insight or likely slip without a source is labeled as judgment.
2. **The 2-minute example.** Each 2-minute lesson gets a real short worked example or instance, a couple of lines, inside the roughly 200-280 word listening budget. A one-line instance is not enough. The 2-minute size is: the concept, why it matters, the usual slip, and a short example.
3. **Check answers.** Hidden behind click-to-show (`<details><summary>Show answer</summary>...</details>`). For read-aloud, the question is read, then a short pause, then the answer. Fun never gates the answer.

Still open, and unchanged:

4. **Read-aloud engine preference.** Already an open question: which local engine to prefer, and whether to add a crate later (docs/architecture.md; docs/open-questions.md). This design needs no crate either way. The spoken-gloss marker is a format choice inside `study-guide.md`.

---

## 5. Non-goals check (last step)

Re-read against AGENTS.md, docs/non-goals.md, README.md, ROADMAP.md, and the research note's section 6, after this file was folded in and the later owner decisions were applied.

- **Telemetry, analytics, phone-home** (AGENTS.md; docs/non-goals.md): none. Quick lessons records nothing about reading or progress. Optional Quiz me may keep results in that job's `work/` folder only. Fetching GIFs from an online service is an opt-in route, off by default, because search terms would leave the machine.
- **Hosted service or accounts** (docs/non-goals.md): none. All of it is local file output, except enabled routes the user already opted into.
- **Data leaves only via enabled routes** (docs/non-goals.md): lessons use the same routes and plan as the guide. Read-aloud is OS-local, and cloud TTS stays opt-in. Open-answer grading uses an enabled route, local first. Online GIF fetch, if ever used, is the same kind of opt-in route.
- **Credentials** (AGENTS.md): not touched.
- **Paid routes** (AGENTS.md): no new calls outside the plan. Lessons reuse QA findings. Quiz grading uses an already-enabled route.
- **Sources kept** (AGENTS.md): every factual sentence carries a source id, and judgment is labeled.
- **Voice and style belong to retonr; no detectors** (AGENTS.md; docs/non-goals.md): the guide is not sent through retonr, and there is no detector claim.
- **No score as a grade** (AGENTS.md): none. Quiz results are not a predicted grade and are not stored outside the job's `work/` folder.
- **Draft for a person to review** (AGENTS.md): Quick lessons sit inside the guide next to that draft and change no framing. The deliverable comes first.
- **No CI cancellation** (AGENTS.md): no CI change proposed.
- **No new dependency** (ROADMAP.md): none. No TTS, math-speech, readability, or GIF-client crate.
- **No streaks, no required quizzes, no extra assignments** (README.md): respected. Check questions are optional, with answers behind click-to-show. Quiz me runs only when asked.
- **Not a separate product wave** (docs/architecture.md): Quick lessons stays inside the Wave 7 study guide. Optional `homeworky quiz` is a later Wave 7 verb and does not delay the deliverable. Fun's GUI effects land with Wave 10.
- **No emoji, no en or em dash, no tool attribution** (AGENTS.md): this file was checked for emoji and typographic dash characters. Repo docs describe the fun layer; they do not fill themselves with it.
- **Not a replacement for the person, no legal advice** (docs/non-goals.md): unchanged.
- **Integrity**: the design adds no answer-withholding gate, and it does not weaken the responsibility note.

- **The research note's own rules**: one pattern per lesson, exactly two sizes, no problem set, the concept given rather than withheld, scaled by the profile, no answer-bot. All are kept.

Result: no violation found. The remaining open item is the existing read-aloud engine question. The deliverable still comes first; Quick lessons, Quiz me, fun mode, and read-aloud stay optional and never gate the work.

---

## 6. Optional animated Study Buddies

Desktop (`homeworky-gui`) and TUI (`homeworky-tui`) share an optional local Study Buddy (`src/fun.rs::StudyBuddy`, `crates/homeworky-gui/ui/buddy.slint`, persisted via `config.json::study_buddy`):

- **Off by default (`Off`)**: never appears unless selected in Desktop `Routes` or cycled in TUI with `b`.
- **Four pure-vector / ASCII companions**: `Pip` (owl strategist), `Byte` (CRT cube bot), `Nibble` (focus cat), and `Kitsune` (citation fox). Zero external image/GIF fetches, zero telemetry, zero modal popups, zero interruptions.
- **Stage-aware tips and instant dismiss**: reacts gently to `Idle`, `Cooking`, `WaitingOnQuestion`, `Delivered`, and `NeedsAttention` states (respecting `FunTone::Plain` when chosen); click to rotate a practical tip or click `x` to dismiss anytime.

## 7. Optional Study Buddy Tutor (`homeworky tutor`)

- **Secondary and learner-paced**: launched explicitly via `homeworky tutor <job-id>` or **"Talk through the key lessons"** inside the Study Guide view, never touching `output/<job-id>/`.
- **Plain first, non-parasocial always**: works cleanly in `Plain` mode or with any `StudyBuddy` persona, starts with one grounded sentence plus a choice (`hint`, `worked example`, or `practice problem`), switches explanations genuinely (`NumberLine`, `VisualBar`, `CommonUnitSteps`), and supports guilt-free `stop` anytime.
- **Learner-controlled memory**: nothing is stored beyond the active session unless previewed and approved under `<data-dir>/tutor-notes/<profile-id>/<course-id>.json` with explicit Edit, Delete, and Continue-without-note controls on future sessions.
