# homeworky

Local-first, quota-aware multi-route drafting pipeline that turns an assignment or long-form brief and a local profile into one reviewed draft to consider, plus a study guide and handoff note. The deliverable comes first and is never delayed or gated by optional learning extras. See [README.md](README.md) and [ROADMAP.md](ROADMAP.md).

## Layout and seams

- Core Rust library and CLI: `src/` (`src/lib.rs`, `src/main.rs`, zero external dependencies). Companion workspace crates isolate surface dependencies: `crates/homeworky-mcp` (MCP `2026-07-28`), `crates/homeworky-tui` (native TUI), and `crates/homeworky-gui` (pure native Slint desktop app). One engine; skills, plugins, MCP, TUI, and GUI stay thin wrappers over the job folder and JSON contracts.
- Job data layout: `<data-dir>/profiles/`, `<data-dir>/config.json`, `<data-dir>/work/<job-id>/` (180-day default retention), and sibling `<data-dir>/output/<job-id>/` (never auto-deleted).
- Portable agent skill and plugin: `skills/homeworky/SKILL.md` and `homeworky-plugin/` (both skill copies validated in CI with `skills-ref validate`).
- Sources of truth: [README.md](README.md), [ROADMAP.md](ROADMAP.md), [docs/architecture.md](docs/architecture.md), [docs/open-questions.md](docs/open-questions.md). Source, tests, and lockfiles outrank prose.
- Agent scratch directory: `.agents/` (gitignored). Nothing a later session needs may live only there.

<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->
## Working agreements

### Start tidy, stop tidy
Work here may come from several agent tools, and sessions can end partway through a task.
- **Check first.** Before new work, run `git fetch --prune`, then check `git worktree list`, local and remote branches, and open PRs. Finish, merge or park leftover work instead of starting a parallel attempt. Squash merges hide merged work from ancestry, so check PR state, not only `git branch --merged`.
- **Checkpoint and hand off.** Commit and push at meaningful checkpoints. Before stopping, leave a short handoff note in the PR or commit message saying what is done and what is next.
- **Keep the tree clean.** Fixtures, scratch scripts, logs and generated output go only in the designated test or temp locations or this repository's gitignored agent scratch directory. Remove scratch artifacts before finishing.
- **Leave no orphans.** Merge promptly, delete merged branches, and close finished PRs and issues. Remove a worktree or branch only once its work is merged or pushed, never with `--force`. Run `git worktree prune` for entries whose directories are gone.
- **Goal state.** One `main` with CI passing. Never leave `main` red or work stranded on a side branch.
- **Ask when unclear.** If it is unclear whether leftover work should be finished, kept or removed, stop and ask instead of guessing.

### Evidence over assertion
- Done means the repository's own checks pass on the exact revision and the evidence matches the claim: a test, a smoke run, a measurement. Say which commands ran and what they showed.
- The author of a change never certifies its own work. Tests you wrote or changed are judged by CI or an independent reviewer, not by your summary.
- Never weaken, skip or delete a check, test or lint rule to get green. Fix the root cause, or stop and report.

### Stay current
- Use the latest stable release of dependencies, toolchains, actions and base images. Pins and lockfiles exist for reproducibility and are bumped by automation; they are never a reason to stay on an old version.
- Never downgrade or pin back to make CI pass. A hold needs a reason, a linked upstream issue and an expiry date, and is tracked as debt.
- Fix security advisories by updating.

### Privacy, spend and CI
- Privacy first: no telemetry, analytics or phone-home code. Network calls only for the product's stated purpose.
- No paid service calls, cloud resources or new spend without the owner's explicit approval. Add a dependency only with a stated need.
- Private repositories run CI only on the self-hosted runners, with no hosted fallback. Public repositories never use self-hosted runners.
- Never cancel CI runs, and never set `cancel-in-progress: true`.

### Writing and attribution
- No AI or tool attribution anywhere: no `Co-authored-by` trailer naming a tool, model or bot, no "Generated with" lines, and no tool names as credit in commits, PRs, issues, release notes, comments or docs.
- No em dashes, en dashes or emoji in anything written to the repository or forge.
- Instruction files name no individuals. Say "the owner" or "the maintainer".
<!-- end agent-baseline v1 -->

## Verify

Run these commands (matching `.github/workflows/ci.yml`):

```console
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p homeworky --locked --quiet -- stages
```

Also validate `skills/homeworky` and `homeworky-plugin/skills/homeworky` with `skills-ref validate` (CI runs both on the self-hosted Linux runner) and maintain at least 80 percent line coverage for implemented Rust code.

Toolchain: pinned in `rust-toolchain.toml`. Do not restate the version here.

## Repository gates

- Local-first product constraints: hosted routes stay optional until the user enables them. Assignment text, drafts, rubrics, and scores stay on disk unless sent to a route the user enabled, for the call that needs them.
- Never read, copy, store, proxy, or forward a subscription login token or session cookie. Drive only official, unmodified command-line tools and let them use their own sign-in.
- API keys come only from the environment or a key the user names, and are never written to a run directory, log, or receipt.
- No paid route runs without a user-set cap per run and per week. Unknown pricing blocks the route. No silent fallback to a paid route.
- Every claim in a draft keeps its source. Research docs and citations stay in the run's workspace; nothing unsourced is presented as fact; a tutor insight or likely slip without a source is labeled as judgment.
- Voice, style, and anything about hidden marks in text belong to retonr. homeworky does not duplicate them, run or optimize against AI detectors, or claim detection results.
- A rubric score ranks drafts. It is never shown as a predicted grade.
- The output is a draft for a person to review, never presented as finished work.
- Add regression fixtures for every fixed intake, pipeline, or output defect, and prefer deterministic validation at trust boundaries without claiming probabilistic checks give formal guarantees.
- Keep `output/` and `profiles/` outside prunable `work/` folders and never auto-delete them.

## Deeper docs

- [README.md](README.md)
- [ROADMAP.md](ROADMAP.md)
- [docs/architecture.md](docs/architecture.md)
- [docs/cli-and-surfaces.md](docs/cli-and-surfaces.md)
- [docs/security.md](docs/security.md)
- [docs/profiles.md](docs/profiles.md)
- [docs/output-and-retention.md](docs/output-and-retention.md)
- [docs/non-goals.md](docs/non-goals.md)
- [docs/open-questions.md](docs/open-questions.md)
- [docs/design/quick-lessons.md](docs/design/quick-lessons.md)
