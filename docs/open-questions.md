# Open questions

In priority order, each with a recommended answer. The license is decided; the rest are not. No `AGENTS.md` has been added; that draft still waits on a review.

## 1. License

Resolved 2026-12-05 (Pacific time): Apache-2.0. See [LICENSE](../LICENSE). `Cargo.toml` and the README record it.

## 2. AGENTS.md and invariants

No `AGENTS.md` and no invariants section have been added. They need review first. Recommendation: draft a short AGENTS.md that mirrors retonr's "start tidy, stop tidy" and a small invariants list: no telemetry, no credential handling, no paid route without a cap, sources kept, profiles and `output/` never auto-deleted, never cancel CI runs. Do not add the file until that draft is approved.

## 3. Positioning against retonr's stated boundaries

Two points to settle:

- The original idea said retonr removes "AI slop and watermarking". retonr's README says it "does not market or offer watermark removal" and "does not target detectors" (`readme.md:30-32`). Recommendation: homeworky never claims mark removal or detector results. It describes stage 9 as a voice and wording pass in retonr, and treats obvious stock phrasing in its own draft as an editorial defect before that handoff. Further naturalness work stays a retonr issue, not a second engine here.
- retonr's docs name "academic misconduct" in its misuse list (`docs/security.md:604-606`) and put high-stakes assessment outside its initial users (`docs/product.md:41,45`). Recommendation: keep the neutral responsibility note in the README, lead with the general long-form use cases, and ask whether retonr wants assignment-style use as a supported workflow.

## 4. Document format support and dependencies

Filled worksheets and clean office documents are in scope, but no format crate has been added. The survey is in [research/2026-12-06-document-formats.md](research/2026-12-06-document-formats.md). Recommendation: ship Wave 7 first as structured plain text or Markdown in `output/`, with header, name, and date. Optionally shell out to pandoc when it is on PATH, to write a `.docx`, as a system tool rather than a Cargo dependency. For fill-in, start with DOCX content controls and legacy fields, and ODT `form:current-value`, using a package edit that needs at most a ZIP crate or a system zip tool. Any crate should be named here and approved before it is added. PDF AcroForm filling comes later. Image-only scanned PDFs stay out of scope until a later decision.

## 5. Image, photo, screenshot, and scanned-PDF intake

Intake should accept a phone photo, a screenshot, or a scanned PDF as a starting point. That needs some way to read the page (local OCR, a vision route the user already has, or both), and may imply a crate or a system tool. Recommendation: do not add an OCR or computer-vision crate in Wave 1. Accept text, text-extractable PDFs, and opted-in links first. Keep the original image or scan in `brief/` as a source. Record an intake gap when the text cannot be read yet. Revisit a local, optional system tool (for example a packaged OCR binary the user installs) or an opted-in vision call on an existing route before adding a dependency. Any crate is named here and approved before it is added.

## 6. Video lessons, transcripts, and terms

Learning from Khan Academy, YouTube, or similar lessons should use transcripts or captions, locally and with opt-in. Official interfaces do not give a general-purpose download: YouTube's `captions.download` requires permission to edit that video, and its policies forbid scraping and undocumented APIs; Khan Academy's player has captions and an interactive transcript, and its terms forbid scraping and using its content or data to train, test, or develop AI models. See [sources research](research/2026-12-06-sources-and-transcripts.md). Recommendation: add no transcript or downloader crate. Do not scrape. Accept a transcript or caption file the user supplies, keep the lesson link, and prefer local model routes for that text. Official YouTube caption download only if the user can authorize as an editor of the video. Whether a user-pasted Khan Academy transcript may be sent to a third-party API is for the user to decide; homeworky should default to local routes and show the destination before the call. This is not legal advice.

## 7. Optional Nemalo integration

Nemalo is a public, local-first book library and discovery tool (`blisspixel/nemalo`). Recommendation: keep the integration optional and off by default. Call only the official CLI or MCP (`search`, `evaluate`, `content read`, and the matching tools). Leave acquire and import to Nemalo. Pin a Nemalo version in Wave 4 and test against it. Do not claim it can find every textbook. No Nemalo code is vendored, and no Go dependency is added to this Rust repo.

## 8. Read-aloud engine for the study guide

The study guide should have an optional read-aloud mode, local first. Recommendation: add no TTS crate. Try the operating system's speech first: `say` on macOS, SAPI (for example `System.Speech.Synthesis`) on Windows, and speech-dispatcher (`spd-say`) on Linux. If none of those is installed, look for a local TTS binary the user has already chosen, and otherwise print how to enable OS speech or install a local engine. Cloud TTS is never the default; it runs only if the user enabled that route, the same way other metered routes work. Revisit a bundled or optional local engine (for example a user-installed Piper or similar) only after those OS backends are working, and name any crate here before adding it.

## 9. When the assignment's level and the profile disagree

A tenth-grade profile and a college brief, or the reverse. Recommendation: say so at intake, pitch to the profile by default, and let the user override the level for that job without changing the stored profile.

## 10. How a grade or level advances

The profile can track a level over time. Recommendation: never advance it silently. After a run, homeworky may suggest an advance; `homeworky profile advance` applies it only after a yes. The user can also set the level outright.

## 11. Where `output/` lives

Recommendation: default to `<data-dir>/output/<job-id>/`, a sibling of `work/`, following platform data-directory conventions, with a config value to point it at some other folder (for example in the user's documents). Never place `output/` inside a prunable work folder. Never auto-delete it.

## 12. retonr dependency today

retonr's `rewrite` refuses without a qualified runtime, and the next retonr checkpoint is not yet reached. Recommendation: stage 9 offers the slow path (user rewrites) as the default, plus `inspect` and `lint` from retonr, and enables `rewrite` when retonr qualifies.

## 13. Subscription fan-out and hosted-route policy

Vendor terms for subscription sign-in assume ordinary individual use (Claude Code, `[V]`; quotes and neighboring vendor lines are in [agent-plugin research](research/2026-12-06-agent-plugins.md) section 4). Working plan: local is the guaranteed path; OpenRouter (with a key the user enabled) is next; subscription CLIs are opt-in per vendor and off by default for assignment-class jobs, with that vendor's policy lines shown once; a refusal is a logged end state with no automatic reroute and no prompt disguising; the receipt records host and model per call. Recommendation: adopt that plan. Still open: read OpenRouter's terms before treating it as a default second tier, and treat "is bulk orchestration ordinary individual use?" as unresolved for each vendor.

## 14. Relationship to devvy

devvy has quota and route policy work in design (issue #42 and related). Recommendation: standalone binary now, cite devvy's principles, revisit sharing a route and quota crate after Wave 3.

## 15. Packaging surfaces and build order

Working plan, from the [agent-plugin research](research/2026-12-06-agent-plugins.md): homeworky is the engine; skills, plugins, and MCP servers are packaging. Build the CLI first (the reference surface). Add a portable `SKILL.md` stub and `skills-ref validate` in CI in Wave 1, and finish the skill in Wave 8. In Wave 9, ship an Agent Plugins 1.0 package (`plugin.json`, `skills/homeworky/SKILL.md`, `mcp.json`) plus a Claude Code shim and a Cursor variable shim, and an MCP server pinned to 2026-07-28 (`rmcp` in a separate feature-gated crate; stateless job verbs; elicitation with a `questions.json` fallback and `homeworky answer`). Then a TUI, then a native GUI after the Slint-vs-iced spike (Wave 10). A self-hostable local web app is a maybe-later wave (Wave 11), still local. A hosted service is a non-goal. A skill-only checklist, with no binary, is a fallback and not the product. Recommendation: adopt this order. Remaining GUI questions are 19 and 20 below.

## 16. CI toolchain install

The workflow installs the pinned Rust toolchain through the runner's shared `rustup`, as other pueo-labs Rust repos do. It writes to the runner user's rustup directory and not to `_work/_tool`. Recommendation: keep it. If it should be a permanent install instead, that is a runner change for the ci-runners owner.

## 17. Name

The name is a working name; see the [name check](research/2026-12-05-name-check.md). Recommendation: keep it while private.

## 18. Default budget share per job

How much of a subscription window one job may use. Recommendation: no default until Wave 3 measures real per-call cost.

## 19. Slint royalty-free attribution

Slint can be used under GPL-3.0, a paid commercial license, or the Royalty-free License v2.0. GPL-3.0 would not match this repo's Apache-2.0 license, so a distributed Slint GUI would rely on the royalty-free terms. Those terms require an AboutSlint panel (or splash) that is reachable from the top-level menu, or a Slint attribution badge on a public download page. Not legal advice; the primary text is in the [agent-plugin research](research/2026-12-06-agent-plugins.md). Recommendation: decide after the Wave 10 spike, not before. If the attribution is acceptable, keep Slint as first pick. If it is not, iced becomes first pick and accessibility has to be solved another way, because released iced has no AccessKit support.

## 20. Typography and font licensing

The design bar calls for readable document rendering and good typography, using system fonts or bundled fonts whose licenses have been checked. Recommendation: default to high-quality system fonts (no extra file, no license work) in the first TUI and GUI, and only bundle a font after a short license check written into the research notes. No font file is added until that check is done. Phosphor themes change color, not the typeface, unless a later spike shows a reason to.
