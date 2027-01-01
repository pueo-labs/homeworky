# Roadmap

homeworky should be the homework tool you wish you had, from kindergarten to your fifth PhD: the best help available for finishing the work, private by default, and without a lecture. Learning the material fast is the optional second half, there when you want it. The deliverable always comes first, and nothing optional delays or gates it.

Waves 0 through 111 are finished and recorded in the [wave history](docs/wave-history.md). Wave 112 is below, followed by the plan. Each wave says what it is for and what has to be true before it counts as done.

Rules for every wave: no external dependencies in core `src/`, no telemetry, no hosted service, no paid calls without the owner's approval, at least 80 percent line coverage, and a regression test for every defect fixed. A feature that does not beat the simpler version in a measurement is removed or stays off.

## Shipped in Wave 112: read the whole assignment, then get a second opinion

The agent writer, the fast path and the outline perspectives were given a short excerpt of the framing note. Documents and tables embedded in an assignment never reached the model. They now get the assignment text itself, and so does QA.

An optional reviewer (`homeworky run --mode agent --review`, or `homeworky review` on any draft) reads the assignment and the draft in a fresh context. A verdict or issue counts only when it quotes the draft. One repair pass may follow, and it is kept only when a second review finds less. In a small local test it caught all five planted errors, but all four of its findings on two real drafts were false alarms, so it stays off unless you ask for it. Results and limits are in the [Wave 112 report](docs/eval/wave112-assignment-text-and-review.md).

## Next waves, in order

### Wave 113: Measure quality properly

Everything after this depends on knowing what helps. The current rubric scoreboard counts keywords, and a sorted word list can reach 100. Published runs do not yet show the pipeline beating a single call to the same model.

- Score drafts on recall of facts planted in the assignment, arithmetic that can be recomputed, and quotations that exist.
- Compare every mode with one call, and with several calls that spend the same number of tokens.
- Repeat each case, report spread, and use a judge from a different model family.
- Rename the scoreboard to say what it is: requirement keyword coverage.

Done when one command produces that table offline for the 30 examples, and the README states which mode wins on which kind of work.

### Wave 114: Any assignment in, any answer out

Homework is not only essays, and not everyone can type. A kindergartner talks, points and draws. An eighth grader shows algebra, and a graduate student fills in a form. Each of these has to work well, not only exist.

| Kind of work | Today | What is missing |
| --- | --- | --- |
| Talk instead of type | No voice input. Read-aloud output works. | Push to talk in the desktop app for the assignment, answers and changes, using local speech to text. The transcript is shown or read back before use, and the recording is deleted after |
| Too young to read | Kindergarten-level drafts, in writing | A spoken path: big buttons, one question at a time read aloud, spoken answers, pictures with few words, and a grown-up view of what was made |
| Show it on camera | Image files only | Hold a worksheet or a pile of counting blocks up to the camera and capture a still |
| Learn from or hand in a video | Transcripts the user supplies | Text and key frames from a video file the user owns, and a short narrated slideshow made from the lesson or the draft |
| Photo or scan of a worksheet | Local OCR or a local vision model | Accuracy measured on real handwriting, and unclear words flagged |
| Math | Steps in plain text, with arithmetic, equations and units checked | Typeset equations in the app and in Word, and every final answer recomputed |
| Fill out a form | Word and OpenDocument forms, keeping the layout | Fillable PDF forms, and answers placed on a flat PDF page |
| Draw a picture, graph or diagram | Tables only | Graphs, number lines, geometry figures, labeled diagrams and simple drawings as SVG and PNG, built from checked data so labels and values are right |
| Slides or a poster | Not supported | A short deck or one-page poster from a finished draft |

Tracked in [#75](https://github.com/pueo-labs/homeworky/issues/75) (voice and early learners) and [#76](https://github.com/pueo-labs/homeworky/issues/76) (everything else). Build order: voice and the spoken path first, because without them the youngest learners cannot use the app at all. Then PDF forms, typeset math, figures, camera, slides and video. All of it stays local and optional, and the core keeps zero external dependencies.

Done when a test set with at least five real-looking assignments per row passes a check of the finished file, opened and rendered, from kindergarten through graduate level. For the spoken path, a child who cannot read finishes a worksheet with a grown-up nearby and no typing.

### Wave 115: Make small local models dependable

- Name tools and arguments the way common models already expect, and measure the change in malformed calls.
- Keep the repeat blocker and completion checks that research finds carry small models, and remove any step that does not earn its tokens.
- Test on one model that fits in 8 GB, one in 24 GB and one in 64 GB.

Done when each size has a recommended model and settings in [local models](docs/local-models.md), backed by Wave 113 numbers.

### Wave 116: Short, focused skills

The portable skill is one long command reference. Split it into a few short skills (start an assignment, check a draft, study it), with the full reference loaded only when needed. Qualify the package in real host applications for [#53](https://github.com/pueo-labs/homeworky/issues/53).

Done when a fresh agent completes each job with fewer wrong commands than with today's skill, and at least two hosts have a recorded install.

### Wave 117: Review everywhere, by subject

- Show review findings beside the paragraph they quote in the desktop app and TUI, with accept, edit or dismiss.
- Add checks that suit the subject: recompute the math, trace the table, confirm the quotation, match the citation.
- Cut false alarms first. With the local model tested, all four findings on two real drafts were wrong.
- Turn review on by default only if Wave 113 shows that it helps and its false alarms are rare.

Done when a person can go from finding to fixed paragraph without leaving the page.

### Wave 118: Memory you can read and edit

Learn from retunes and teacher feedback, for example "this instructor wants claims before evidence". Store each lesson as a plain sentence in the class folder with the job it came from, show it before it is used, and let the user change or delete it. Nothing is remembered silently.

Done when a second assignment in the same class needs fewer corrections than the first in a held-out test.

### Wave 119: Learn it fast, if you want to

- Bring Learning Studio ([#51](https://github.com/pueo-labs/homeworky/issues/51)) into the desktop app.
- Lead with recall practice, worked examples that fade, and a short check days later. Chat explanations alone show weaker evidence.
- Keep it honest: practicing is not mastering, and a model's worked example never counts as the learner's work.

Done when a learner can turn a finished draft into a 10-minute session and a later check, and can skip all of it with one click.

### Wave 120: Work with other tools

Support long runs through the MCP Tasks extension, and show the review and study views through MCP Apps where a host supports them. Keep the local stdio server and its narrow permissions.

Done when a run can be started, left and collected from a second client without losing state.

### Wave 121: Finish the platform work

| Item | What is left |
| --- | --- |
| Live appearance ([#57](https://github.com/pueo-labs/homeworky/issues/57)) | Real Windows and macOS sessions, and more Linux desktops |
| Narrow windows ([#77](https://github.com/pueo-labs/homeworky/issues/77)) | Keep every control and the full draft reachable below 980 pixels |
| Hybrid post-quantum TLS ([#50](https://github.com/pueo-labs/homeworky/issues/50)) | An installed macOS check, and a provider call the owner has approved |
| Copied balances ([#55](https://github.com/pueo-labs/homeworky/issues/55)) | Time real readers finding a changed input, and count false alerts |
| Installers | Signed Windows and macOS packages, Linux `.AppImage` and `.deb` |
| Accessibility | Passes with NVDA, VoiceOver and Orca |

## Considered, not planned yet

- **Self-tuning prompts.** Searching over harness settings with local models has good published results. It needs the Wave 113 measurement first, or it will tune toward a score that can be gamed.
- **Groups of debating agents.** Studies at equal token budgets find little or no gain over one agent. The one split with good support is a separate reviewer, which Wave 112 adds.
- **A local web page over the same engine.** Possible later. It would still run only on the user's machine.
- **Shared quota and route code with `devvy`.** Worth a look once both settle.

The evidence behind this order is in the [agent harness research note](docs/research/2027-01-01-agent-harnesses-and-learning.md).

## Not planned

A hosted service, cloud accounts, telemetry, AI detector scoring or bypass claims, credential harvesting, or an Electron or webview desktop wrapper. See [non-goals](docs/non-goals.md).
