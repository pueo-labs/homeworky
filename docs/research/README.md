# Research notes

Notes are dated in their titles. Each note says what is a measured or documented fact, what is an estimate, and what is unverified.

## Evidence tags

| Tag | Meaning |
| --- | --- |
| `[V]` | Verified: the primary page or repository was opened on the note's date and the figure or statement is quoted or paraphrased closely. |
| `[V-paper]` | Verified in the paper's abstract. The number is the authors' own result on their own benchmarks. Treat it as self-reported. |
| `[S]` | Secondary source (blog, third-party summary). Not confirmed against the vendor's own page or binary. |
| `[E]` | Estimate. Our arithmetic or judgment, not a measurement. |
| `[U]` | Unverified. Stated so the gap is visible. |

The [agent-plugin note](2026-12-06-agent-plugins.md) also uses `[P]` (primary doc read that session), `[M]` (measured live that session), and `[J]` (judgment). Those tags are kept as written in that note.

## Notes

| Note | Question |
| --- | --- |
| [retonr grounding](2026-12-05-retonr-grounding.md) | What does retonr do, what is its interface, and where does homeworky stop? Includes the devvy quota work. |
| [Prior art](2026-12-05-prior-art.md) | Multi-model drafting, best-of-n, judge and consolidate, QA. |
| [Platforms and quota](2026-12-05-platforms-and-quota.md) | Detecting and driving the user's AI platforms locally, telemetry, and quota-aware scheduling. |
| [Rubrics](2026-12-05-rubrics.md) | Rubric-based grading toward A+ work, and how far to trust it. |
| [Skill packaging](2026-12-05-skill-packaging.md) | The SKILL.md format and how the plan fits it. |
| [Name check](2026-12-05-name-check.md) | Is "homeworky" free? |
| [Document formats](2026-12-06-document-formats.md) | DOCX, ODT, and PDF form filling, and Markdown to DOCX. |
| [Sources and transcripts](2026-12-06-sources-and-transcripts.md) | Nemalo's real interface, and Khan Academy and YouTube transcript terms. |
| [Agent plugins, local routes, refusals, and GUI toolkit](2026-12-06-agent-plugins.md) | Agent Plugins 1.0, MCP 2026-07-28, local loopback path, vendor policy quotes, and a Slint-vs-iced comparison. |
| [Provider rules and refusals](2026-12-06-provider-rules.md) | Hosted usage-policy pointers, and a short factual note on EU AI Act Article 50(2) as a provider-side marking duty. |
| [Tutoring and Quick lessons](2026-12-06-tutoring-quick-lessons.md) | How expert tutors use a short session, and what that means for a focused key-concept dump. The later design, including Quiz me, is in [docs/design/quick-lessons.md](../design/quick-lessons.md). |


## What is not covered

No model was called and no vendor CLI was run for these notes. Every CLI flag below comes from vendor documentation, not from an installed binary on this machine. Wave 2 in the [roadmap](../../ROADMAP.md) turns each one into a conformance test against the real binary.
