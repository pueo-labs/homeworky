# Wave 91 Live `$0` Multi-Fixture Validation: `--attach` Auto-Ingestion, SRaR Rubric Scoreboard, Compound Auto-Math, & Cross-Family Blind Evals

## Environment

- Machine: Local Linux ARM64 CPU-only (`15.2 GiB` RAM, zero GPU, `$0.00` external spend)
- Runtime: Local Ollama `0.35.0` at `http://127.0.0.1:11434` (`--num-ctx 8192 --think off`)
- Writer model: `everyday:latest` (4B Qwen3.5 family, 3.3 GB)
- Cross-family blind judge: `gemma4:e4b` (Google Gemma 4 family, 9.6 GB)

## Scenario A: Sourced Chemistry Lab (`lab-s2-live`, `--attach lab-notes.txt`, `--mode agent`)

Tested Waves 87-90 end-to-end on a real Chemistry Density & Percent Error lab prompt with `--attach lab-notes.txt`:

- **Wave 87 auto-ingestion:** `lab-notes.txt` was preserved cleanly in `brief/` and auto-indexed directly into `sources.jsonl` as `[S2]` (`route: "user-reading"`, title `lab notes`) with **zero unread-binary open questions**.
- **Wave 90 live telemetry:** Every turn, tool invocation, elapsed second, token count, and check status streamed live to `stderr` while keeping `stdout` clean.
- **Wave 88 SRaR scoreboard & self-correction:**
  - Turn 1 (`48.1s`, cold prefill): drafted `## Calculations` with all 3 equations (`13.56 g / 5.00 cm^3 = 2.71 g/cm^3`, `17.9 g / 2.0 cm^3 = 8.95 g/cm^3`, and `|2.71 - 2.70| / 2.70 x 100 = 0.37%`).
  - Turn 2 (`13.1s`, warm KV-cache): drafted `## Comparison` citing `[S2]`.
  - Turn 3 (`5.2s`): `run_checks` flagged 1 unsupported citation.
  - Turn 4 (`14.8s`): surgical `edit_paragraph` on `[P1]` returned **`Math verified (3/3)`** and **`Rubric scoreboard: 100/100 (4/4 checklist items covered)`**.
  - Turn 5 (`7.8s`): `run_checks` confirmed **`1/1` cited claims supported, `0` unsupported, `0` unknown, `3/3` inline calculations verified**.
  - Turn 6 (`9.8s`): `finish_draft` accepted (`checks_passed=true`, `rubric=100%`, `rollback=false`, `compactions=0`).
- **Final `homeworky check lab-s2-live`:** `citation_support: 1/1 cited claims grounded`, `coherence: 100% across 2 section(s) (0 finding(s))`, `citation_exports: present`.

## Scenario B: Grade 2 Narrative (`eval-g2-en`, `--mode auto` Wave 89 Fast Path)

Cross-family blind A/B eval (`everyday:latest` judged by `gemma4:e4b`, `$0.00`):

- **Before Wave 89 (`--mode agent`):** `baseline_win` (`A/B`, 181w vs 235w).
- **After Wave 89 (`--mode auto` elementary fast path):** `tie_or_disagreement` (`A/A`, 176w vs 187w, Header OK, Quick Lessons Lint pass, `0` stock phrasing hits). The pipeline draft won the BA pass (*"provides a more detailed and scientifically accurate explanation for the caterpillar growth fact"*), eliminating the earlier multi-section overhead on short zero-source elementary prompts.

## Scenario C: Grade 10 French Essay (`eval-g10-fr`, `--mode agent`)

Cross-family blind A/B eval (`everyday:latest` judged by `gemma4:e4b`, `$0.00`):

- Both drafts passed Header OK, Quick Lessons Lint, and `0` stock phrasing hits.
- Debiased verdict was `baseline_win` (`299` words vs `225` words, `100%` AB/BA consistency). The judge noted the longer baseline developed deeper nuance on the counterargument.
- **Action taken immediately from this observation:** Tightened the `word_count_min` soft floor in `src/harness.rs` from `10%` to `5%` (preventing a 250-320 word essay from stopping early at 225 words) and added an explicit depth/counterargument instruction for argumentative and analytical essay archetypes in `build_harness_system_prompt`.

## Scenario D: Undergraduate STEM (`ug-stem`, `09-undergrad-stem-oscillator-and-algorithms-en.md`, `--mode agent`)

Live `$0` end-to-end run on `everyday:latest` (`Physics 301 & Computer Science 240`, 4 tasks, 3 rubric criteria, `--max-turns 8`):

- Delivered a **900-word** 4-section STEM solution (`Steady-State Amplitude Derivation for Damped Driven Oscillator` with complex impedance/phasor derivation and dimensional analysis, `Resonance Peak Shift and Existence Condition`, `Merge Sort Complexity Proof by Strong Induction`, and `Stable Merge Sort Implementation in Python`) in `379s`.
- **SRaR Rubric Scoreboard:** `100/100 (7/7 checklist items covered)`, `checks_passed=true`, `compactions=0`.
- **Final `homeworky check ug-stem`:** `citation_support: 3/3 cited claims grounded` (`0` unsupported, `0` unknown), `coherence: 100% across 4 section(s) (0 finding(s))`, `citation_exports: present`.

## Scenario E: PhD Literature Review & Critique (`phd-lit`, `10-phd-nanomaterials-lit-review-critique-en.md`, `--mode agent`)

Live `$0` end-to-end run on `everyday:latest` (`CHEM 810 Materials Science & Chemical Engineering Doctoral Seminar`, 4 tasks, 4 rubric criteria, `--max-turns 8`):

- Delivered a **583-word** 5-section thematic PhD literature review and methodological critique (`Adsorption Capacity Under Humid Flue Gas Conditions`, `Water-Vapor Competitive Binding Mechanisms`, `Cyclic Thermal Stability and Regeneration Energy`, `Methodological Threats to Validity in Comparative Studies`, `Research Gap and Experimental Hypothesis`) in `253s` (`21-26s` per turn even at `5,142` prompt tokens with zero KV-cache prefix bust and `compactions=0`).
- **Final `homeworky check phd-lit`:** `citation_support: 7/9 cited claims grounded` (`0` unknown IDs, `85%` coherence, `citation_exports: present`); the deterministic ALCE polarity detector caught and surfaced 2 subtle negative-vs-affirmative contradictions with exact byte locators (`#p3@bytes:585..1312`) in `handoff.md` and exited non-zero so the researcher reviews those 2 claims directly.

