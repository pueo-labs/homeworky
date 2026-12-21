# Retrieval, Factuality, Psychometrics, and Tutoring Methodology

This note documents the formal algorithms added across Waves 42 through 44 inside `homeworky`'s zero-dependency Rust core (`src/passages.rs`, `src/qa.rs`, `src/adaptive.rs`, `src/stats.rs`, `src/eval.rs`, `src/drafting.rs`, and `src/tutor.rs`), together with their mathematical assumptions, verification scope, and explicit scientific limits.

## 1. Okapi BM25 Retrieval and Coherent Source Digests (`src/passages.rs`, `src/adaptive.rs`)

### Retrieval Scoring

`retrieve_relevant_passages` splits full stored source texts into bounded, heading-tagged passages (`DEFAULT_PASSAGE_CHARS = 460`) and scores each candidate $d$ against unique query terms $q_1, \dots, q_m$ using Robertson-Zaragoza Okapi BM25 ($k_1 = 1.2$, $b = 0.75$) with a positive Lucene-style IDF shift so single- or few-passage workspaces remain strictly informative:

$$\text{IDF}(t) = \max\left(0, \ln\left(\frac{N - \text{df}(t) + 0.5}{\text{df}(t) + 0.5} + 1\right)\right)$$

$$\text{score}_{\text{body}}(t, d) = \text{IDF}(t) \cdot \frac{\text{tf}(t, d)\,(k_1 + 1)}{\text{tf}(t, d) + k_1\left(1 - b + b\,\frac{|d|}{\text{avgdl}}\right)}$$

Section heading term frequencies carry a $2.0\times$ weight, matched query bigrams add $+1.5$, normalized numeric matches add $+1.25$, explicit exception/condition cues add $+1.0$ (when at least one query term matched), and independent primary sources (`!ModelResearch`) receive a $+0.5$ tiebreak before quantizing to deterministic integer millipoints (`round(score * 100)`).

### Coherent Artifact Digests

`StageDigestManifest::compute` (`src/adaptive.rs`) hashes `sources.jsonl` together with the bounded (up to 16 MiB, non-symlink, safe-relative-path) SHA-256 content digest of every referenced stored reading in deterministic `rec.id` order. Modifying a source document text on disk invalidates `sources_digest` cleanly on `--resume` even if the `sources.jsonl` index entry keeps the same path.

## 2. Atomic Claim Verification and Polish Polarity Guards (`src/passages.rs`, `src/qa.rs`)

Motivated by `FActScore` (Min et al., EMNLP 2023), `VeriScore` (Song et al., EMNLP 2024), and `ALCE` (Gao et al., 2023), `verify_draft_citation_support` separates syntactic citation tags from claim entailment:

1. **Atomic decomposition (`decompose_atomic_claims`)**: Splits compound assertions across semicolons and contrasting/independent conjunction clauses (`;`, `, whereas`, `, while`, `, although`, `, however,`, `, but`, and independent `, and <clause>` with `>= 4` words and a digit or assertion verb) while preserving simple comma-separated noun lists (`"pencils, rulers, and erasers"`), propagating sentence-level `[S<n>]` tags onto split sub-claims.
2. **Selective verifiability (`is_verifiable_claim`)**: Skips transitional/meta prose (`"In this section..."`, `"Overall,..."`) that contains no digits, citations, or empirical/rule verbs so writers are not penalized for structure transitions.
3. **Exhaustive normalized numeric grounding**: `normalize_num_token` strips grouping commas and canonicalizes trailing `.0` decimals (`"1,200"` == `"1200"`, `"12.0"` == `"12"`). Every distinct number inside a cited claim must appear in the cited source (or the union of cited sources on multi-citation sentences), closing false-positive loopholes where one matching year masked a second fabricated percentage.
4. **Bidirectional negation & directional polarity checks**: Flags both affirmative claims contradicting negated source findings and unsubstantiated negative claims contradicting affirmative evidence, plus opposing directional/modal reversals (`increase`/`decrease`, `allow`/`prohibit`, `before`/`after`) across both Stage 7 citation auditing and Stage 8 `check_polish_directional_preservation`.
5. **Summary metrics (`notes/citation-support.json`)**: Emits `atomic_precision = supported_atomic_claims / cited_atomic_claims` and `citation_recall = supported_atomic_claims / verifiable_atomic_claims`.

## 3. Psychometric Evaluation Statistics and Debiased Section Judging (`src/stats.rs`, `src/eval.rs`, `src/drafting.rs`)

`src/stats.rs` implements exact, dependency-free statistical reliability and bias diagnostics for `EvalReport`:

- **Exact two-sided binomial sign test (`exact_binomial_two_sided_p`)**: Computes $2 \sum_{k=0}^{\min(w, n-w)} \binom{n}{k} 2^{-n}$ via log-factorials against $H_0: p = 0.5$ over decisive AB/BA wins.
- **Wilson 95% score interval (`wilson_ci_95`)**: Avoids normal-approximation overshoot near $0\%$ or $100\%$ on small assignment suites (`n = 3..20`).
- **Cohen's kappa (`cohens_kappa`) & Krippendorff's alpha (`krippendorff_alpha_nominal`, `krippendorff_alpha_ordinal`)**: Quantifies inter-rater agreement between AB and BA swapped orderings (`{Pipeline, Baseline, Tie}`) as well as multi-rater nominal/ordinal rubric scoring with arbitrary missing entries (`None`).
- **Judge bias diagnostics (`JudgeBiasDiagnostics`)**: Reports `position_consistency_rate`, `primacy_bias_index` (`(choose_A - choose_B) / (2N)`), `verbosity_bias_rate` (fraction of decisive calls selecting the strictly longer draft), and `mean_chosen_to_rejected_len_ratio`.
- **Stage 4 debiased candidate selection (`score_candidate_deterministic` & `choose_best_candidate`)**: Replaces raw word-count length rewards with word-budget adherence + stock-phrasing penalties (`-6` per hit), and awards pairwise LLM judge points (`+30`) only when swapped `AB` and `BA` presentations agree consistently (`(A, B)` or `(B, A)`), giving `0` points to inconsistent `(A, A)` / `(B, B)` primacy artifacts.

## 4. Bayesian Knowledge Tracing and LearnLM Pedagogical Audits (`src/tutor.rs`, `homeworky-tui`, `homeworky-mcp`)

The optional Study Buddy tutor tracks learner proficiency strictly in-session (never written to `tutor-notes/` unless explicitly previewed and saved by the learner) using two grounded models:

- **Corbett & Anderson Bayesian Knowledge Tracing (`BktSkillState`)**: Maintains prior/posterior mastery $P(L_n)$ (`p_known = 0.25`, `p_transit = 0.20`, `p_slip = 0.10`, `p_guess = 0.15`), classifying `Novice (< 0.65)`, `Developing (< 0.95)`, and `Mastered (>= 0.95)`. Hint-assisted successes apply an attenuated transition (`0.5 * p_transit`) without an unassisted Bayes likelihood jump so scaffolding never inflates mastery. Memory stability $S$ drives exponential recall estimation $R(t) = e^{-t/S}$ and suggests spaced review intervals solving $R(t) = 0.85$.
- **Concept-anchored Socratic general tutoring**: Extracts domain keywords from assignment briefs, tasks, and sources (`extract_concept_keywords`), checks concept coverage alongside multilingual causal connectives (`because`, `parce que`, `porque`, `weil`, `から`, `때문에`, or `[S<n>]`), and adapts follow-up prompts by mastery band (`Novice` -> scaffold, `Developing` -> reflection check, `Mastered` -> boundary/transfer check).
- **LearnLM 5-principle turn audit (`audit_tutor_pedagogy`)**: Checks each turn for (1) active learner prompt (`?` or action verb), (2) bounded cognitive load (`<= 120` words), (3) zero premature solution spoilers on `Hint` turns, (4) metacognitive reflection cues (`why`/`how`/`explain`/`unit`) upon check resolution, and (5) strict anti-parasocial, anti-secrecy, and integrity boundaries. Readouts appear cleanly in `homeworky-tui` (`Mastery` + `Pedagogy`) and stateless MCP `tutor`.

## 5. Known Scientific Limits

- Deterministic atomic decomposition and lexical/numeric/directional entailment are fast, reproducible sanity checks, not a calibrated neural NLI theorem prover or substitute for reading source documents directly.
- `is_verifiable_claim` and stock-phrasing rules use explicit syntactic/lexical heuristics (`[citation-unverified]`, never AI-detector claims).
- In-session BKT state is diagnostic feedback for self-study only and is never stored in `output/`, graded, or exported as an academic assessment.
