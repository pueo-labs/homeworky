# Wave 17 Live Local Multi-Model Dogfooding and Blind Evaluation

- **Date**: 2026-12-15 (Pacific time)
- **Host**: Local loopback Ollama (`http://127.0.0.1:11434`, `Ollama cloud disabled: true`, `$0.00` spend) plus installed local `retonr.exe`
- **Writer model**: `qwen2.5:14b`
- **Cross-family blind judge / QA model**: `ministral-3:8b`

## 1. End-to-End 9-Stage Live Dogfood Findings and Fixes

Running the complete 9-stage pipeline (`profile set` -> `intake` -> `plan` -> `research --reading` -> `run --retonr retonr.exe` -> `status` -> `read --2m --script`) on an Environmental Science policy brief with a supplied course packet (`[S1]`) surfaced six concrete real-world defects, all fixed with deterministic guards and regression fixtures (`tests/wave17_live_quality_regressions.rs`):

1. **Stage 7 QA citation preservation and length-budget gate (`src/qa.rs`)**: Without explicit `[S<n>]` preservation instructions and a deterministic acceptance gate (`should_accept_qa_fix`), the cross-family QA judge advised replacing `[S1]`/`[S2]` with invented author-year citations and expanded the draft from ~520 words to 671 words (over the 450-550 word ceiling). Adding explicit workspace-citation rules and rejecting fixer candidates that wipe valid `[S<n>]` tags or worsen word-ceiling/floor compliance lifted citation coverage from `0/3` (with fabricated studies) to `3/3` stored workspace sources cited with `0` unresolved citations.
2. **Placeholder header-slot heading cleanup (`src/drafting.rs`, `src/deliver.rs`)**: Outline models sometimes emit `## Name: [Your Name]` and `## Date: [Date]` as body sections even though Stage 9 injects the resolved profile header. `is_header_slot_section` now skips drafting header slots as essay sections and strips stray placeholder headings before writing `deliverable.md`.
3. **Rubric evaluation accuracy (`src/qa.rs`)**: Structural criteria (`Organization & Clarity`) and grounded-evidence criteria (`Technical Accuracy & Evidence`) previously searched for literal criterion keywords in the essay body and duplicated Paragraph 1 as evidence. They now evaluate deterministic structure and grounded `[S<n>]` citation coverage while content criteria quote the best-matching paragraph (`3/3` rubric criteria `met` with distinct evidence on the post-fix live run).
4. **Abbreviation-safe claim sentence splitting (`src/qa.rs`)**: `extract_claims_to_verify` no longer splits sentences inside abbreviations such as `U.S.`, `Dr.`, or `et al.`.
5. **Truthful handoff source reporting (`src/deliver.rs`)**: `handoff.md` now reports exact `N of M` cited sources and emits an explicit review warning if `0` stored workspace sources are cited.
6. **Reasoning-tag stripping and array content parts (`src/routes.rs`, `crates/homeworky-routes/src/lib.rs`)**: `strip_reasoning_blocks` strips closed `<think>...</think>` and `<thought>...</thought>` blocks and `extract_openai_message_text` supports OpenAI array-of-text-parts replies cleanly for thinking-capable local and hosted models.

## 2. Held-Out Multi-Level / Multi-Language Blind A/B Evaluation (`homeworky eval`)

Recorded honestly without tuning or biasing the blind judge (`qwen2.5:14b` writer vs `ministral-3:8b` position-debiased AB/BA judge):

| Fixture | Level / Locale | Baseline Words | Pipeline Words | Header OK | Quick Lessons Lint | AB / BA | Blind Verdict |
| :--- | :--- | ---: | ---: | :---: | :---: | :---: | :--- |
| `eval-g2-en` | `grade-2` (`en-US`) | 83 | 149 | yes | pass | A / B | `baseline_win` |
| `eval-g10-fr` | `grade-10` (`fr-FR`) | 410 | 284 | yes | pass | A / B | `baseline_win` |
| `eval-ug-es` | `undergraduate` (`es-MX`) | 556 | 349 | yes | pass | A / A | `tie_or_disagreement` |

### Honest Takeaways

- **Constraint compliance**: The pipeline stayed strictly within target word budgets (`149`, `284`, `349`), passed `Header OK` (`3/3`), passed `Quick Lessons Lint` (`3/3`), and had `0` stock phrasing hits across English, French, and Spanish. By contrast, the single-shot baseline exceeded the word limits on `eval-g10-fr` (410 words) and `eval-ug-es` (556 words), yet the blind prose judge rewarded its extra verbosity on `eval-g10-fr` and penalized multi-section repetition on short 80-150 word `eval-g2-en` pieces.
- **Next prose-quality focus**: Tightening short-brief (`<= 160` words) outlines to avoid multi-section repetition and passing fuller substantive detail into Stage 4 Build for medium essays without sacrificing strict word-limit compliance.
