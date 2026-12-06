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

## 6. When the assignment's level and the profile disagree

A tenth-grade profile and a college brief, or the reverse. Recommendation: say so at intake, pitch to the profile by default, and let the user override the level for that job without changing the stored profile.

## 7. How a grade or level advances

The profile can track a level over time. Recommendation: never advance it silently. After a run, homeworky may suggest an advance; `homeworky profile advance` applies it only after a yes. The user can also set the level outright.

## 8. Where `output/` lives

Recommendation: default to `<data-dir>/output/<job-id>/`, a sibling of `work/`, following platform data-directory conventions, with a config value to point it at some other folder (for example in the user's documents). Never place `output/` inside a prunable work folder. Never auto-delete it.

## 9. retonr dependency today

retonr's `rewrite` refuses without a qualified runtime, and the next retonr checkpoint is not yet reached. Recommendation: stage 9 offers the slow path (user rewrites) as the default, plus `inspect` and `lint` from retonr, and enables `rewrite` when retonr qualifies.

## 10. Subscription fan-out

Vendor terms for subscription sign-in assume ordinary individual use (Claude Code, `[V]`). Recommendation: default to a small fan-out (three versions at most), prefer local and API routes for bulk research, show the call count in the plan, and read each vendor's terms before enabling more.

## 11. Relationship to devvy

devvy has quota and route policy work in design (issue #42 and related). Recommendation: standalone binary now, cite devvy's principles, revisit sharing a route and quota crate after Wave 3.

## 12. Packaging surfaces and build order

The same engine should be exposed as an agent skill (`SKILL.md`) for other harnesses, as an agent plugin or MCP server, and as a full local app (CLI first, then a TUI, then a GUI). Recommendation: keep a single engine. Build the CLI first, as the reference surface. Next, the thin skill in Wave 8, so other agents can call it. Then the MCP server and plugin in Wave 9. Then a TUI, and a GUI last, still local, never a hosted service. A skill-only checklist, with no binary, is a fallback and not the product.

## 13. CI toolchain install

The workflow installs the pinned Rust toolchain through the runner's shared `rustup`, as other pueo-labs Rust repos do. It writes to the runner user's rustup directory and not to `_work/_tool`. Recommendation: keep it. If it should be a permanent install instead, that is a runner change for the ci-runners owner.

## 14. Name

The name is a working name; see the [name check](research/2026-12-05-name-check.md). Recommendation: keep it while private.

## 15. Default budget share per job

How much of a subscription window one job may use. Recommendation: no default until Wave 3 measures real per-call cost.
