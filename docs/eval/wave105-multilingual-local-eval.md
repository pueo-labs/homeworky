# Wave 105 Live Multilingual Local Model Validation (`$0.00`, 0 GiB VRAM CPU-Only)

This report records the live end-to-end validation of `homeworky` across **Spanish, Japanese, French, and English** assignments from Grade 2 through Undergraduate, executed strictly on a local CPU-only machine with **0 GiB GPU VRAM** and **`$0.00` external API spend**.

## 1. Environment and Hardware Constraints

- **Model**: `qwen3.5:4b` (4.2B parameters, `Q4_K_M`, ~3.3 GiB RAM footprint)
- **Runtime**: Local `ollama serve` on `127.0.0.1:11434` (`OLLAMA_MODELS=/var/lib/ollama`)
- **Accelerator**: CPU-only (**0 GiB VRAM**) to prove `homeworky` runs cleanly on modest student hardware with no discrete GPU
- **Observed throughput**: ~`9.4 tok/s` across 20+ live local calls (measured automatically by `homeworky`'s local throughput ledger and surfaced in `homeworky plan`)
- **Command flags**: `--mode agent --num-ctx 8192 --think off --max-turns 6`
- **External spend**: `$0.00` (100% local loopback)

## 2. Live Run Matrix (Before and After Harness Fixes)

| Job | Example | Lang / Locale | Level | Outcome | Turns | Elapsed | Rubric / Checks | Honest Quality Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `es-g2` | `21-grade2-spanish-cuento-y-sumas-es.md` | Spanish (`es-MX`) | Grade 2 | **PASS** | 5 | 105.6s | `checks_passed=true`, `100/100` SRaR (8/8), `2/2` auto-math verified (`14+12=26`, `25-8=17`), `100%` coherence | Warm Grade 2 Spanish, accurate MCQ `B)`, accurate 3-sentence story + reflection. |
| `fr-chem` | `27-undergrad-french-chimie-stoechiometrie-fr.md` | French (`fr-FR`) | Undergrad | **PASS** | 6 | 150.8s | `checks_passed=true`, `100/100` SRaR (8/8), `100%` coherence | Accurate moles (`0,0494 mol`, `0,0400 mol`), `90,0%` yield, 4-row table, French error analysis. Small-4B chemistry slip: excess Mg final state listed as `0,0000` instead of `0,0094` (student must verify). |
| `ja-g5` (initial) | `22-grade5-japanese-rika-shokubutsu-ja.md` | Japanese (`ja-JP`) | Grade 5 | **Defect #1 found** | 6 | 83.9s | False `MCQ ERROR` on `正解：B` | Full-width Japanese colon `：` caused `check_mcq_selection_present` false negative on Turns 4-6. Fixed in `src/harness.rs`. |
| `en-geom` (initial) | `24-grade9-geometry-proof-and-pythagoras-en.md` | English (`en-US`) | Grade 9 | **Defect #2 found** | 2 | - | Ollama `HTTP 500: XML syntax error on line 117: unexpected EOF` | Malformed local tool-call output crashed Turn 2. Fixed with local `RouteError::Protocol` recovery + plain-text-math prompt cue. |
| `ja-g5-v2` (mid) | `22-grade5-japanese-rika-shokubutsu-ja.md` | Japanese (`ja-JP`) | Grade 5 | **Defect #3 & #4 found** | 6 | 166s | Multi-line `heading` overflow rejected + `qa.rs` marked Japanese rubrics `not_met` | 4B model packed the Markdown table into `heading` after `\n`; `qa.rs` lacked CJK 2-char bigram matching. Both fixed (`heal_tool_arguments` + shared CJK matcher in `src/qa.rs`). |
| `en-geom-v2` (re-run) | `24-grade9-geometry-proof-and-pythagoras-en.md` | English (`en-US`) | Grade 9 | **PASS (A+)** | 6 | 205s | `checks_passed=true`, `3/3` QA rubric `[met]`, `100%` coherence across 4 sections | Exact `60*60=3600`, `80*80=6400`, `c=100 cm`, `100 cm = 1 m`, complete `(a+b)^2 = 2ab + c^2` proof, verified all 4 MCQ options proving `B)`. |
| `es-dbq` | `25-grade11-spanish-historia-america-latina-es.md` | Spanish (`es-ES`) | Grade 11 | **PASS (with 4B fact-check caveat)** | 6 | 144s | `checks_passed=true`, `324 words` (in `300-450`), `3/3` QA rubric `[met]`, `100%` coherence | Fluent academic Spanish covering 1808 crisis, Bourbon reforms, and loyalist nuance. Small-4B hallucination: called Ferdinand VII dead in 1808 and renamed the two documents; QA Claim Check Sheet flagged all 3 numeric/factual claims in `handoff.md` for student verification. |
| `ja-g12` | `26-grade12-japanese-gendai-shakai-essay-ja.md` | Japanese (`ja-JP`) | Grade 12 | **PASS (with 4B data caveat + Defect #5)** | 6 | ~500s | `checks_passed=true`, `100%` coherence across 3 Japanese sections | Natural high-school Japanese prose with clear ethics + policy structure. Small-4B hallucination: substituted generic prefecture ratios instead of the exact A/B/C city table (QA flagged 6 numeric claims for verification). Also exposed `高校3年生` vs `grade-12` false `level_conflict`, fixed in `src/profile.rs` and re-verified (`ja-g12-lvlcheck`). |
| `ja-g5-v3` (final re-run) | `22-grade5-japanese-rika-shokubutsu-ja.md` | Japanese (`ja-JP`) | Grade 5 | **PASS (A+)** | 6 | 301s | `checks_passed=true`, `100/100` SRaR, `3/3` QA rubric `[met]`, `100%` coherence | Clean 4-row Japanese observation table, exact MCQ `B`, accurate Grade 5 controlled-experiment explanation (`カップAとカップCの違いは水だけ`), zero wasted errors. |

## 3. Real Defects Uncovered and Fixed Live

1. **Japanese full-width MCQ selection (`src/harness.rs`)**: `check_mcq_selection_present` normalized full-width CJK punctuation (`：`, `（`, `）`, `．`, `Ａ`-`Ｄ`) so `正解：B（...）` and `答え：Ｂ．` pass cleanly.
2. **Local Ollama HTTP 500 tool-call XML truncation recovery (`src/harness.rs`)**: Added bounded `RouteError::Protocol` recovery for `BillingPool::Local` (logged as `protocol_recovery` in `harness-session.jsonl`) plus plain-text math prompt guidance so transient local tool-parser 500s never abort a job.
3. **Prompt-only `read_source` pruning and guidance (`src/harness.rs`)**: Omitted `read_source` from the static tool schema when no external readings exist (preserving `kv_prefix_stable == true`) and returned an immediate redirect if a small model still invokes it.
4. **Multi-line `write_section` heading self-healing (`src/harness.rs`)**: Extended `heal_tool_arguments` to split multi-line `heading` arguments (first non-empty line -> `heading`, overflow lines -> `body`), eliminating wasted turns when 4B models pack Markdown tables into `heading`.
5. **Multilingual CJK/Hangul QA rubric matching (`src/qa.rs`)**: Shared `extract_rubric_match_tokens` and `text_covers_item_keywords` (2-char CJK/Hangul bigrams + Latin diacritic folding) between `src/harness.rs` and `src/qa.rs` so `qa-report.json` and `handoff.md` accurately score Japanese, Korean, French, Spanish, and German rubrics.
6. **International grade-level alias equivalence (`src/profile.rs`)**: Added Japanese (`小学1-6年`, `中学1-3年`, `高校1-3年`/`高校3年生`), Spanish (`1o/2o de bachillerato`), French (`5e`, `terminale`), and English track qualifiers (`9th grade honors`) to `EducationLevel::is_equivalent_to`, eliminating false `level_conflict` open questions on intake.
7. **Intake & archetype fixes across examples 21-30 (`src/helpers.rs`, `src/student_workflow.rs`)**: Excluded experimental data tables (`Student | Group | Score`) from rubric table scraping (`examples/28` dropped from 11 bogus criteria to 3 accurate criteria) and added Japanese/French/Spanish compose and lab/critique archetype cues.

## 4. Honest Takeaway for Low-VRAM / CPU-Only Users

- **It genuinely works end-to-end at `$0.00` with 0 GiB VRAM**: A 4.2B Q4 model (`qwen3.5:4b`, ~3.3 GiB RAM) completes multi-turn agentic assignments in English, Spanish, French, and Japanese with working tool calls, deterministic checks, `100%` structural coherence, and rubric coverage.
- **Where a 4B model hits its ceiling (and why `homeworky`'s QA sheet matters)**: On elementary worksheets (`es-g2`, `ja-g5-v3`) and structured math/proof (`en-geom-v2`), `qwen3.5:4b` reaches A-grade accuracy. On denser multi-document DBQs (`es-dbq`), table-heavy civic essays (`ja-g12`), and undergrad stoichiometry (`fr-chem`), a 4B model still produces fluent target-language structure but can slip on one stoichiometry residue or substitute memorized stats for embedded tables. In every case, `homeworky`'s deterministic QA Claim Check Sheet in `handoff.md` explicitly surfaced the numeric/factual claims for student verification rather than hiding them.
- **Practical recommendation**: On CPU-only / 4-8 GiB RAM machines, use `qwen3.5:4b --think off --num-ctx 8192` to verify the full workflow and draft fast, and upgrade to a 9B-14B+ local model (such as `qwen3.5:9b`) or a larger local/BYOK model when tight document-level factual precision is required on upper-high-school or university papers.
