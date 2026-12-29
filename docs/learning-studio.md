# Learning Studio (Issue #51)

Learning Studio is an optional, local-first mode for personal interests, open exploration, and aspirational roles (for example AI systems architect, musician, physicist, or artist). It sits beside conventional homework drafting without changing the draft-first homework pipeline, Quick Lessons, `homeworky-mcp`, or existing `work/` and `output/` folders.

## Shipped in this slice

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
- **Deterministic CLI + JSON contract (`homeworky studio ...`):**
  - `init`, `show`, `plan`, `steer`, `record`, `lab`, `export`, and `delete --confirm`.

## Still proposed on Issue #51

- Live multi-turn local LLM agent loop inside Learning Studio comparing dynamic steering against fixed templates and Quick Lessons on held-out delayed transfer tasks.
- Native Slint desktop Learning Studio workspace and optional visual lab drawing widget.
- Optional consent-gated public web research and explicit model-route disclosures.
- Any real learner efficacy study (opt-in, not asserted by CI).
