# Open questions

In priority order, each with a recommended answer. Nothing here is decided.

## 1. License

There is no `LICENSE` file on purpose. Recommendation: Apache-2.0, matching retonr, and add it before the repository goes public. Private use needs none.

## 2. AGENTS.md and invariants

No `AGENTS.md` and no invariants section were added. They need review first. Recommendation: draft a short AGENTS.md that mirrors retonr's "start tidy, stop tidy" and a small invariants list: no telemetry, no credential handling, no paid route without a cap, sources kept, never cancel CI runs.

## 3. Positioning against retonr's stated boundaries

Two points to settle:

- The original idea said retonr removes "AI slop and watermarking". retonr's README says it "does not market or offer watermark removal" and "does not target detectors" (`readme.md:30-32`). Recommendation: homeworky never claims mark removal or detector results, and describes stage 9 as a voice and wording pass.
- retonr's docs name "academic misconduct" in its misuse list (`docs/security.md:604-606`) and put high-stakes assessment outside its initial users (`docs/product.md:41,45`). Recommendation: keep the neutral responsibility note in the README, lead with the general long-form use cases, and ask whether retonr wants assignment-style use as a supported workflow.

## 4. retonr dependency today

retonr's `rewrite` refuses without a qualified runtime, and the next retonr checkpoint is not yet reached. Recommendation: stage 9 offers the slow path (user rewrites) as the default, plus `inspect` and `lint` from retonr, and enables `rewrite` when retonr qualifies.

## 5. Subscription fan-out

Vendor terms for subscription sign-in assume ordinary individual use (Claude Code, `[V]`). Recommendation: default to a small fan-out (three versions at most), prefer local and API routes for bulk research, show the call count in the plan, and read each vendor's terms before enabling more.

## 6. Relationship to devvy

devvy has quota and route policy work in design (issue #42 and related). Recommendation: standalone binary now, cite devvy's principles, revisit sharing a route and quota crate after Wave 3.

## 7. CLI first or skill first

Recommendation: CLI first, with the skill as a thin wrapper in Wave 8.

## 8. CI toolchain install

The workflow installs the pinned Rust toolchain through the runner's shared `rustup`, as other pueo-labs Rust repos do. It writes to the runner user's rustup directory and not to `_work/_tool`. Recommendation: keep it. If it should be a permanent install instead, that is a runner change for the ci-runners owner.

## 9. Name

The name is a working name; see the [name check](research/2026-12-05-name-check.md). Recommendation: keep it while private.

## 10. Default budget share per job

How much of a subscription window one job may use. Recommendation: no default until Wave 3 measures real per-call cost.
