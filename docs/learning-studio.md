# Learning Studio (Issue #51)

Learning Studio is an optional, local-first mode for personal interests, open exploration, and aspirational roles (for example AI systems architect, musician, physicist, or artist). It sits beside conventional homework drafting without changing the draft-first homework pipeline, Quick Lessons, `homeworky-mcp`, or existing `work/` and `output/` folders.

## Shipped (Wave A + Wave B)

### Wave A: Private storage, typed profile, bounded planning, and deterministic visual lab

- **Private per-profile storage (`<data-dir>/learning-studio/<profile-id>/`):**
  - Strictly separate from `work/`, `output/`, `profiles/`, and `courses/`.
  - Atomic `0o600` (on Unix) writes, symlink rejection, cross-profile scope checks (`ScopeMismatch`), explicit export (`homeworky studio export`), and confirmation-gated deletion (`homeworky studio delete <id> --confirm`).
- **Typed Learning Studio profile and bounded time-budget scheduling (`src/studio.rs`):**
  - Optional free-text `aspiration`, personal `interests` (may be empty for `"surprise me"` exploration), free-text `experience`, `LearningMedium`, `TimeBudget` (`session_minutes` in `5..=240`, `weekly_minutes` in `session_minutes..=2400`), `$0` local-only default (`SourcePolicy::LocalOnly`, `max_cost_cents = 0`, `allow_remote_profile_sharing = false`), and explicit `consent_portfolio` (default `false`).
  - Deterministic `build_adaptive_plan` schedules editable milestones strictly within `session_minutes` and `weekly_minutes`, binds SHA-256 receipts for attached local documents (`L1`, `L2`, ...), and records canonical `plan_sha256` digests.
  - Dynamic learner steering (`Pause`, `Resume`, `SkipMilestone`, `SurpriseMe`, `RequestWorkedExample`, `TryNearTransfer`, `AskCritique`, `ChangeDirection`) updates plans with monotonic `revision`, `parent_plan_sha256`, and `steering_history` provenance.
- **Authorship separation and honest mastery states (`record_artifact`):**
  - Strictly separates `ArtifactAuthor::ModelWorkedExample`, `ArtifactAuthor::LearnerAttempt`, and `ArtifactAuthor::LearnerNearTransfer`.
  - A model-authored worked example can only record `MasteryState::WorkedExampleReviewed` and fails closed (`UnearnedMasteryClaim`) if asked to claim `DemonstratedUnaided`.
  - `MasteryState::DemonstratedUnaided` requires both `unaided = true` and `independently_verified = true` with a non-empty verifier note. Every plan, artifact, and export marks `not_a_credential: true` and `not_a_school_submission: true`.
- **Deterministic visual laboratory data model (`src/studio/visual_lab.rs`):**
  - Pure-Rust linear and exponential relationship evaluation with checked sample tables, axis labels/units, cause-and-effect callouts, full W3C text equivalents, reduced-motion static defaults, and independent `verify_visual_lab_samples` verification.

### Wave B: Dynamic agent harness, evidence/revocation verification, and three-way comparison receipts

- **Workspace-scoped dynamic operations (`src/studio/harness.rs`):**
  - Exposes `studio_research`, `studio_plan`, `studio_teach`, `studio_practice`, and `studio_reflect` as available tools over existing `RouteAdapter::call_chat` contracts, never as compulsory linear stages. Exposes zero shell execution, network, or arbitrary filesystem tools.
  - Rejects irrelevant local sources deterministically (`rejected_irrelevant_sources`) and blocks explicitly revoked (`homeworky studio revoke <profile-id> --source <L<n>>`) or on-disk modified/deleted sources fail-closed (`revoked_sources_blocked`).
  - Verifies `[L<n>, p<m>]` paragraph citation locators and `[judgment]` markers (`verify_studio_evidence_claims`), catching ungrounded factual/numeric assertions, unknown or out-of-range locators, and revoked citations.
- **Resilience, cost ceilings, compaction, and cross-restart resume (`src/studio/harness.rs`, `src/studio/cli.rs`):**
  - Enforces `$0` local-only defaults (`StudioError::CostCeilingExceeded` with 0 calls on non-local routes) and explicit per-session cost ceilings (`StudioStopReason::CostCeilingReached`, `auto_rerouted: false`).
  - Handles malformed tool calls (`TOOL_ERROR`), policy-violating tool refusals (`TOOL_REFUSED`), terminal route refusals (`StudioStopReason::RouteRefusal`, `auto_rerouted: false`), bounded loops (`StudioStopReason::LoopBounded`), deterministic context-window compaction (`<studio_compaction_summary>`), mid-session cancellation (`StudioStopReason::Cancelled`), and secret-scrubbed parent-linked JSONL transcripts (`studio-session.jsonl`, inspected via `homeworky studio session <profile-id>`) with `resume_studio_harness` continuity across restarts.
- **Three-way structural comparison receipts (`src/studio/compare.rs`):**
  - Compares a static fixed exercise template, untouched Quick Lessons (`generate_study_guide` + `lint_quick_lessons` verified clean in memory), and the dynamic Learning Studio harness on identical synthetic scenarios, plus `DelayedTransferCheck` receipts kept strictly separate from model-worked examples.
  - Every `learning-studio-comparison.v1` receipt includes the explicit caveat: *"Synthetic structural comparison receipt only; does not establish general human learning efficacy."*

Reproduce offline Wave A + Wave B qualification:

```console
cargo test --locked -p homeworky --test wave110_learning_studio
cargo test --locked -p homeworky --test wave111_studio_dynamic_harness
```

## Still proposed on Issue #51

- Live multi-turn local LLM benchmark runs comparing dynamic steering against fixed templates and Quick Lessons on held-out delayed transfer tasks.
- Native Slint desktop Learning Studio workspace (Wave C) with optional interactive authored visual lab widget and optional Study Buddy tutor view.
- Optional consent-gated public web research and explicit model-route disclosures.
- Any real learner delayed-transfer study (opt-in, not asserted by CI).
