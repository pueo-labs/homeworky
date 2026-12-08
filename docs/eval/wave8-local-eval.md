# Evaluation Report: Single-Route Baseline vs Pipeline

- Writer model: `gemma4:e2b`
- Blind judge model: `qwen2.5:14b`
- Summary: 1 pipeline win(s), 2 baseline win(s), 0 tie/position-disagreement(s) across 3 fixture(s).

| Fixture | Level / Locale | Baseline Words | Pipeline Words | Header OK | Quick Lessons Lint | AB / BA | Blind Verdict |
| :--- | :--- | ---: | ---: | :---: | :---: | :---: | :--- |
| eval-g2-en | grade-2 (en-US) | 126 | 192 | yes | pass | A / B | baseline_win |
| eval-g10-fr | grade-10 (fr-FR) | 185 | 662 | yes | pass | B / A | pipeline_win |
| eval-ug-es | undergraduate (es-MX) | 280 | 663 | yes | pass | A / B | baseline_win |

## Per-fixture notes and judge rationales

### eval-g2-en (Grade 2 English (en-US) - Butterfly Life Cycle Short Report)
- Stock phrasing hits: baseline 0, pipeline 0.
- AB pass (`A`=baseline, `B`=pipeline): A (Draft A clearly and concisely explains the four stages of a butterfly's life cycle and includes a fun fact about caterpillars, meeting all assignment requirements directly and coherently.)
- BA pass (`A`=pipeline, `B`=baseline): B (Draft B clearly and concisely outlines the four stages of a butterfly's life cycle and includes an interesting fact about caterpillars' eating habits, making it more engaging and informative for second graders.)
- Combined debiased verdict: `baseline_win`

### eval-g10-fr (Grade 10 French (fr-FR) - Energy Transition Short Essay)
- Stock phrasing hits: baseline 0, pipeline 0.
- AB pass (`A`=baseline, `B`=pipeline): B (Draft B provides a more detailed and structured approach, covering the criteria comprehensively with clear sections on benefits, challenges, and future perspectives.)
- BA pass (`A`=pipeline, `B`=baseline): A (Draft A provides a more comprehensive and structured argument, covering both advantages and limitations of solar energy in urban settings, and includes a detailed discussion on the challenges and solutions for solar energy implementation.)
- Combined debiased verdict: `pipeline_win`

### eval-ug-es (Undergraduate Spanish (es-MX) - Water Scarcity Policy Brief)
- Stock phrasing hits: baseline 0, pipeline 0.
- AB pass (`A`=baseline, `B`=pipeline): A (Draft A provides a clearer and more structured analysis of the impact of rainwater harvesting on urban aquifers and includes a well-articulated discussion on an economic or technical obstacle and its mitigation, aligning better with the ass)
- BA pass (`A`=pipeline, `B`=baseline): B (Draft B provides a clearer and more concise analysis of the impact of rainwater harvesting on urban aquifers and includes a specific obstacle and mitigation measure, aligning well with the assignment criteria.)
- Combined debiased verdict: `baseline_win`

## Honest analysis and negative findings

1. **Outcome on small local writer (`gemma4:e2b`)**: Across the three held-out multilingual fixtures judged blindly by a distinct model family (`qwen2.5:14b`), the full pipeline won **1 of 3** (`eval-g10-fr`, French Grade 10 argumentative essay) and lost **2 of 3** (`eval-g2-en`, Grade 2 short report; `eval-ug-es`, Spanish undergraduate short policy brief). There were **0 position-swap disagreements** across all three AB/BA pairs.
2. **Root cause of the two baseline wins (length inflation on short briefs)**:
   - `eval-g2-en` requested 120 to 180 words. The single-route baseline wrote 126 words, while the multi-section pipeline wrote 192 words because Stage 3 outlined multiple subsections for a short report.
   - `eval-ug-es` requested 300 to 450 words. The baseline wrote 280 words (concise), while the pipeline expanded to 663 words. The blind judge explicitly favored concision and tighter prompt adherence.
3. **Where the pipeline helped**:
   - Deterministic delivery gates passed 3/3: required `Name:`/`Date:` header present (3/3), Quick lessons deterministic lint clean (3/3), stock phrasing hits 0 (3/3), and sibling `output/<job-id>/` + `study-guide.md` + `handoff.md` + `receipt.json` generated cleanly.
   - On `eval-g10-fr` (rubric-backed argumentative essay), the multi-perspective outline and QA stages produced stronger counterargument coverage that beat the baseline in both AB and BA orderings.
4. **Actionable next steps (without hard-coding a "best writer")**:
   - Tighten Stage 3 outline section count caps proportionally to `word_count_max` so short briefs (<= 450 words) stay within 2 to 3 compact sections instead of expanding past the target length ceiling.
   - Re-run this same held-out harness across larger local writer families (`qwen3:30b`, `gemma4:26b`, `devstral-small-2:24b`) paired with human review to measure judge-vs-human agreement on level plausibility.

