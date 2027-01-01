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
| [Adapter conformance](adapter-conformance.md) | Wave 2 measured CLI flags, JSON envelopes, and `retonr 0.1.0` conformance against installed binaries. |
| [Multi-model survey](multi-model-survey.md) | Wave 8 survey of multi-model drafting and blind-evaluation tooling prior to novelty claims. |
| [GUI spike](gui-spike.md) | Wave 10 evaluation of Slint 1.19.1 vs iced 0.14.0 (accessibility, binary footprint, system fonts, license). |
| [Agent harnesses, review, memory and learning](2027-01-01-agent-harnesses-and-learning.md) | Which recent agent ideas fit homeworky, which to skip, and the evidence for each. |
| [Methodology and benchmarks](methodology-and-benchmarks.md) | Waves 42-44 mathematical specs for Okapi BM25, `FActScore`/`VeriScore` atomic checks, psychometric stats, BKT mastery, and `LearnLM` audits. |


## Measured verification

The dated notes from 2026-12-05 and 2026-12-06 were compiled from primary documentation before model calls ran. Wave 2 verified installed binaries in [adapter-conformance.md](adapter-conformance.md), Wave 8 ran live local `$0` multi-family blind evaluation in [../eval/wave8-local-eval.md](../eval/wave8-local-eval.md), Wave 10 verified the native Slint GUI in [gui-spike.md](gui-spike.md), Wave 17 measured multi-model hardening in [../eval/wave17-local-eval.md](../eval/wave17-local-eval.md), and Wave 25 measured before/after `$0` local Ollama runs across Kindergarten-to-PhD multilingual fixtures in [../eval/wave25-k-to-phd-local-eval.md](../eval/wave25-k-to-phd-local-eval.md).
