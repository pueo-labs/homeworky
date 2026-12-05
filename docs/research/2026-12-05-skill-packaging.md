# Packaging the plan as an agent skill

Read 2026-12-05 (Pacific time). Tags are defined in [README](README.md).

## The format

Source: agentskills.io/specification. `[V]`

- A skill is a directory with a required `SKILL.md`. Optional `scripts/`, `references/`, `assets/`.
- `SKILL.md` has YAML frontmatter then Markdown.
- `name`: required, at most 64 characters, lowercase letters, numbers and hyphens, no leading, trailing or consecutive hyphens, must match the directory name.
- `description`: required, 1 to 1024 characters, says what the skill does and when to use it.
- Optional: `license`, `compatibility` (up to 500 characters, for environment needs), `metadata`, and an experimental `allowed-tools`.
- Clients are told to load leniently: a name that does not match the directory only warns, a missing description skips the skill. `[V]` agentskills.io/client-implementation/adding-skills-support.

## Fit for homeworky

- A skill with name `homeworky` and a description such as "Plans and runs a researched, outlined, QA-checked draft for a long-form assignment or report; use when the user hands over an assignment, rubric or brief" fits the limits. `[E]`
- The skill wraps the CLI. It lists the order (`routes`, `plan`, confirm, `run`, receipt) and holds no pipeline logic or credentials. This matches retonr's thin-skill rule (INV-I02, `docs/invariants.md`; `docs/roadmap.md:566-621`).
- `compatibility` should say it needs the `homeworky` binary on PATH.
- A quota-plan-only skill is possible without the binary: a budget card in SKILL.md that the host agent fills in. It cannot detect quota. It is a checklist.
- Wave 8 validates the file against the specification's reference validator. `[U]` until run.
