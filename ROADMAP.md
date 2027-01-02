# Roadmap

homeworky should be the homework tool you wish you had, from kindergarten to your fifth PhD: the best help available for finishing the work, private by default, and without a lecture. Learning the material fast is the optional second half, there when you want it. The deliverable always comes first, and nothing optional delays or gates it.

Waves 0 through 112 are finished and recorded in the [wave history](docs/wave-history.md). What shipped most recently is below, followed by the plan. Each wave says what it is for and what has to be true before it counts as done.

Rules for every wave: no external dependencies in core `src/`, no telemetry, no hosted service, no paid calls without the owner's approval, at least 80 percent line coverage, and a regression test for every defect fixed. A feature that does not beat the simpler version in a measurement is removed or stays off.

## Shipped in 0.21.0

- **Measured the writing (Wave 113).** `homeworky eval --score` and `--compare` check planted facts, sums, quotations and length, and compare modes with one plain call. Separate blind readings of the drafts showed that the old default wrote the weakest ones. Ordinary homework now gets one checked draft.
- **Kinds of homework (Wave 114, first part).** Talk instead of typing, 17 kinds of exact figures, and typeset math with real Word equations.
- **Trust.** The handoff opens with what to check first, including sources that are not in the student's materials. Agent mode no longer loses or overwrites text while revising.

## Next waves, in order

### Wave 113, what is left: a wider measurement

Three assignments, one local model and one AI reader are enough to drop a clearly worse default. They are not enough to rank close results.

- Compare modes on at least ten more examples, including proofs, work with readings and papers of 650 to 3,000 words.
- Measure with a second writer model, and with two readers from different model families. Ask a few teachers or students to read blind too.
- Find out what the long path should keep. Its extra calls made moderate work worse, and it has not been tested on long work.

Done when the README can say which mode wins on which kind of work, with the spread.

### Wave 114: Any assignment in, any answer out

Homework is not only essays, and not everyone can type. A kindergartner talks, points and draws. An eighth grader shows algebra, and a graduate student fills in a form. Each of these has to work well, not only exist.

| Kind of work | Today | What is missing |
| --- | --- | --- |
| Talk instead of type | **Shipped.** Talk button and `homeworky listen`, with local speech to text | Real microphones on each system, and young children's voices |
| Too young to read | Built, in review: one question at a time, read aloud, answered by tapping or talking, with a page for the grown-up | It still misread directions and stories on some new worksheets, so it has not shipped. A grown-up will see the questions first. Then a real child has to try it |
| Fill out a form | Word and OpenDocument forms, keeping the layout | PDF forms are built, in review. They wait until no answer can land in a wrong box |
| Math | **Shipped.** Readable formulas, Word equations, calculations worked out again | Solutions put back into their equations, and logarithms, sums and integrals |
| Draw a picture, graph or diagram | **Shipped.** 17 kinds from checked data | Simple free drawings, and a test with more models |
| Photo or scan of a worksheet | Local OCR or a local vision model | Accuracy measured on real handwriting, and unclear words flagged |
| Show it on camera | Image files only | Hold a worksheet or a pile of counting blocks up to the camera and capture a still |
| Learn from or hand in a video | Transcripts the user supplies | Text and key frames from a video file the user owns, and a short narrated slideshow made from the lesson or the draft |
| Slides or a poster | Not supported | A short deck or one-page poster from a finished draft |

Tracked in [#75](https://github.com/pueo-labs/homeworky/issues/75) (voice and early learners) and [#76](https://github.com/pueo-labs/homeworky/issues/76) (everything else). Build order from here: the spoken path for young learners, PDF forms, photos and camera, then slides and video. All of it stays local and optional, and the core keeps zero external dependencies.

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
- Add checks that suit the subject. Sums, quotations and unknown sources are checked now. Proofs, code and data tables are next.
- Keep false alarms low. Wave 113 removed most of them, and the reviewer still misses some real mistakes.
- Turn review on by default only if a wider measurement shows that it helps and its false alarms are rare.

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
| Narrow windows ([#77](https://github.com/pueo-labs/homeworky/issues/77)) | Works down to 480 pixels in tests. Needs a check on real tiled desktops |
| Hybrid post-quantum TLS ([#50](https://github.com/pueo-labs/homeworky/issues/50)) | An installed macOS check, and a provider call the owner has approved |
| Copied balances ([#55](https://github.com/pueo-labs/homeworky/issues/55)) | Time real readers finding a changed input, and count false alerts |
| Installers | Signed Windows and macOS packages, Linux `.AppImage` and `.deb` |
| Accessibility | Passes with NVDA, VoiceOver and Orca |

## Considered, not planned yet

- **Self-tuning prompts.** Searching over harness settings with local models has good published results. It needs the wider Wave 113 measurement first, or it will tune toward a score that can be gamed.
- **Groups of debating agents.** Studies at equal token budgets find little or no gain over one agent. The one split with good support is a separate reviewer, which Wave 112 adds.
- **A local web page over the same engine.** Possible later. It would still run only on the user's machine.
- **Shared quota and route code with `devvy`.** Worth a look once both settle.

The evidence behind this order is in the [agent harness research note](docs/research/2027-01-01-agent-harnesses-and-learning.md).

## Not planned

A hosted service, cloud accounts, telemetry, AI detector scoring or bypass claims, credential harvesting, or an Electron or webview desktop wrapper. See [non-goals](docs/non-goals.md).
