# Retrieval, Factuality, Psychometrics, and Tutoring Methodology

This note documents the formal algorithms added across Waves 42 through 71 inside `homeworky`'s zero-dependency Rust core (`src/passages.rs`, `src/embeddings.rs`, `src/code_verify.rs`, `src/checks.rs`, `src/synthesis.rs`, `src/coherence.rs`, `src/data_checks.rs`, `src/citations.rs`, `src/qa.rs`, `src/adaptive.rs`, `src/stats.rs`, `src/quiz.rs`, `src/helpers.rs`, `src/eval.rs`, `src/drafting.rs`, and `src/tutor.rs`) and `crates/homeworky-docs`, together with their mathematical assumptions, reproducible ablation benchmarks, verification scope, and explicit scientific limits.

## 1. BM25+ Retrieval, Maximal Marginal Relevance, and Coherent Source Digests (`src/passages.rs`, `src/adaptive.rs`)

### Retrieval Scoring

`retrieve_relevant_passages` splits full stored source texts into bounded, heading-tagged passages (`DEFAULT_PASSAGE_CHARS = 460`) and scores each candidate $d$ against unique query terms $q_1, \dots, q_m$ using BM25+ ($k_1 = 1.2$, $b = 0.75$, $\delta = 0.5$; Lv & Zhai, CIKM 2011) with a positive Lucene-style IDF shift so single- or few-passage workspaces remain informative without over-penalizing long documents:

$$\text{IDF}(t) = \max\left(0, \ln\left(\frac{N - \text{df}(t) + 0.5}{\text{df}(t) + 0.5} + 1\right)\right)$$

$$\text{score}_{\text{body}}(t, d) = \text{IDF}(t) \cdot \left(\frac{\text{tf}(t, d)\,(k_1 + 1)}{\text{tf}(t, d) + k_1\left(1 - b + b\,\frac{|d|}{\text{avgdl}}\right)} + \delta\right)$$

Section heading term frequencies carry a $2.0\times$ weight, matched query bigrams add $+1.5$, normalized numeric matches add $+1.25$, explicit exception/condition cues add $+1.0$ (when at least one query term matched), and independent primary sources (`!ModelResearch`) receive a $+0.5$ tiebreak before quantizing to deterministic integer millipoints (`round(score * 100)`).

### Maximal Marginal Relevance (MMR) Diversity Selection

After Pass 1 retains the highest-scoring passage from each distinct source, Pass 2 fills remaining character budget using Carbonell & Goldstein's Maximal Marginal Relevance (`mmr_rerank_indices`, $\lambda = 0.75$) over token-set Jaccard overlap, preventing near-duplicate boilerplate chunks from crowding out distinct evidence sections.

### Coherent Artifact Digests

`StageDigestManifest::compute` (`src/adaptive.rs`) hashes `sources.jsonl` together with the bounded (up to 16 MiB, non-symlink, safe-relative-path) SHA-256 content digest of every referenced stored reading in deterministic `rec.id` order. Modifying a source document text on disk invalidates `sources_digest` cleanly on `--resume` even if the `sources.jsonl` index entry keeps the same path.

## 2. Atomic Claim Verification and Polish Polarity Guards (`src/passages.rs`, `src/qa.rs`)

Motivated by `FActScore` (Min et al., EMNLP 2023), `VeriScore` (Song et al., EMNLP 2024), and `ALCE` (Gao et al., 2023), `verify_draft_citation_support` separates syntactic citation tags from claim entailment:

1. **Atomic decomposition (`decompose_atomic_claims`)**: Splits compound assertions across semicolons and contrasting/independent conjunction clauses (`;`, `, whereas`, `, while`, `, although`, `, however,`, `, but`, and independent `, and <clause>` with `>= 4` words and a digit or assertion verb) while preserving simple comma-separated noun lists (`"pencils, rulers, and erasers"`), propagating sentence-level `[S<n>]` tags onto split sub-claims.
2. **Selective verifiability (`is_verifiable_claim`)**: Skips transitional/meta prose (`"In this section..."`, `"Overall,..."`) that contains no digits, citations, or empirical/rule verbs so writers are not penalized for structure transitions.
3. **Exhaustive SI-unit-aware numeric grounding**: `normalize_num_token` strips grouping commas and canonicalizes trailing `.0` decimals (`"1,200"` == `"1200"`, `"12.0"` == `"12"`), while `extract_si_quantities` pairs numeric values with SI units (`crate::checks::parse_si_unit`). Every distinct number inside a cited claim must appear in the cited source (or union on multi-citation sentences) or convert identically via `convert_si_quantity` (`2.45 g/cm^3 == 2,450 kg/m^3`), blocking wrong conversions and mismatched physical dimensions.
4. **Sentence-aligned negation and directional polarity guards**: `best_matching_evidence_sentence` and `matching_evidence_sentences` isolate candidate sub-sentences matching the claim tokens before applying `find_negation_contradiction` and `find_directional_contradiction`, preventing an unrelated negated sentence in the same paragraph from poisoning a distinct supported claim. Flags both affirmative claims contradicting negated source findings and unsubstantiated negative claims contradicting affirmative evidence, plus opposing directional/modal/temporal reversals (`increase`/`decrease`, `allow`/`prohibit`, `before`/`after`) across both Stage 7 citation auditing and Stage 8 `check_polish_directional_preservation`.
5. **Summary metrics (`notes/citation-support.json`)**: Emits `atomic_precision = supported_atomic_claims / cited_atomic_claims` and `citation_recall = supported_atomic_claims / verifiable_atomic_claims`.

## 3. Psychometric Evaluation Statistics and Debiased Section Judging (`src/stats.rs`, `src/eval.rs`, `src/drafting.rs`)

`src/stats.rs` implements exact, dependency-free statistical reliability and bias diagnostics for `EvalReport`:

- **Exact two-sided binomial sign test (`exact_binomial_two_sided_p`)**: Computes $2 \sum_{k=0}^{\min(w, n-w)} \binom{n}{k} 2^{-n}$ via log-factorials against $H_0: p = 0.5$ over decisive AB/BA wins.
- **Wilson 95% score interval (`wilson_ci_95`)**: Avoids normal-approximation overshoot near $0\%$ or $100\%$ on small assignment suites (`n = 3..20`).
- **Cohen's kappa (`cohens_kappa`) & Krippendorff's alpha (`krippendorff_alpha_nominal`, `krippendorff_alpha_ordinal`)**: Quantifies inter-rater agreement between AB and BA swapped orderings (`{Pipeline, Baseline, Tie}`) as well as multi-rater nominal/ordinal rubric scoring with arbitrary missing entries (`None`).
- **Judge bias diagnostics (`JudgeBiasDiagnostics`)**: Reports `position_consistency_rate`, `primacy_bias_index` (`(choose_A - choose_B) / (2N)`), `verbosity_bias_rate` (fraction of decisive calls selecting the strictly longer draft), and `mean_chosen_to_rejected_len_ratio`.
- **Stage 4 debiased candidate selection & Bradley-Terry ranking (`score_candidate_deterministic` & `fit_bradley_terry`)**: Replaces raw word-count length rewards with word-budget adherence + stock-phrasing penalties (`-6` per hit), awards pairwise judge points only on position-consistent AB/BA agreements (`(A, B)` / `(B, A)`), and fits Hunter's (2004) iterative Minorization-Maximization Bradley-Terry-Luce tournament strengths across `>= 3` candidates (`btl_win_prob`) alongside paired bootstrap 95% stock-reduction CIs (`paired_bootstrap_mean_diff_ci_95`), Holm-Bonferroni (`holm_bonferroni_adjust`), Benjamini-Hochberg FDR (`benjamini_hochberg_fdr`), Brier score (`brier_score`), and Expected Calibration Error (`expected_calibration_error`).

## 4. Bayesian Knowledge Tracing and LearnLM Pedagogical Audits (`src/tutor.rs`, `homeworky-tui`, `homeworky-mcp`)

The optional Study Buddy tutor tracks learner proficiency strictly in-session (never written to `tutor-notes/` unless explicitly previewed and saved by the learner) using two grounded models:

- **Corbett & Anderson BKT + FSRS-4.5 DSR Spaced Repetition (`BktSkillState`, `FsrsMemoryState`)**: Maintains prior/posterior mastery $P(L_n)$ (`p_known = 0.25`, `p_transit = 0.20`, `p_slip = 0.10`, `p_guess = 0.15`) alongside a coupled `FsrsMemoryState` power-law forgetting model:

$$R(t, S) = \left(1 + \frac{19}{81}\frac{t}{S}\right)^{-1/2}$$

  satisfying $R(S, S) = 0.90$, exact inverse optimal intervals `interval_for_retention`, and desirable-difficulty stability updates scaled by $1 - R(t, S)$ on `Again`/`Hard`/`Good`/`Easy` ratings. Hint-assisted successes apply an attenuated transition (`0.5 * p_transit`) without an unassisted Bayes likelihood jump.
- **Concept-anchored Socratic general tutoring**: Extracts domain keywords from assignment briefs, tasks, and sources (`extract_concept_keywords`), checks concept coverage alongside multilingual causal connectives (`because`, `parce que`, `porque`, `weil`, `から`, `때문에`, or `[S<n>]`), and adapts follow-up prompts by mastery band (`Novice` -> scaffold, `Developing` -> reflection check, `Mastered` -> boundary/transfer check).
- **LearnLM 5-principle turn audit (`audit_tutor_pedagogy`)**: Checks each turn for (1) active learner prompt (`?` or action verb), (2) bounded cognitive load (`<= 120` words), (3) zero premature solution spoilers on `Hint` turns, (4) metacognitive reflection cues (`why`/`how`/`explain`/`unit`) upon check resolution, and (5) strict anti-parasocial, anti-secrecy, and integrity boundaries. Readouts appear cleanly in `homeworky-tui` (`Mastery` + `Pedagogy`) and stateless MCP `tutor`.

## 5. SI Dimensional Analysis and Exact Scientific-Notation Arithmetic (`src/checks.rs`, `homeworky check`)

To eliminate floating-point drift and dimensional mistakes in STEM verification, `src/checks.rs` provides an exact rational algebraic engine with zero external crates:

- **Scientific notation and right-associative exponentiation**: `ExactRat::parse` parses exact decimal and scientific notation (`1.5e-3 = 3/2000`, `1.2e+6 = 1200000/1`) via checked 128-bit integer scaling, and `eval_exact_arithmetic` evaluates `^` and `**` right-associatively with tighter binding than unary negation (`-2^2 + 2^3^2 = -4 + 512 = 508`), backed by checked integer exponentiation (`checked_pow_i32`).
- **7-axis SI rational exponent basis (`SiDimension`)**: `parse_si_unit` parses SI base/derived/prefixed units (e.g., `N*m`, `J`, `W`, `Pa`, `kg/(m*s^2)`, `g/cm^3`, `mL`, `MHz`, `kWh`, `degC`/`K`), mapping every unit to exact integer exponents across `(M, L, T, I, Theta, N, J)`, a rational scale factor (`ExactRat`), and an optional affine temperature offset.
- **Exact conversion and dimensional verification**: `are_dimensionally_compatible`, `convert_si_quantity`, and `verify_quantity_dimensional` (`homeworky check --value ... --unit ... --expected ... --expected-unit ... --allow-si-convert` and `--convert-from ... --convert-to ...`) enforce dimensional homogeneity and significant-figure precision simultaneously.

## 6. 2-Parameter IRT Adaptive Diagnostics and Readability Calibration (`src/stats.rs`, `src/quiz.rs`, `src/helpers.rs`, `src/qa.rs`)

- **Bayesian EAP 2PL Item Response Theory (`estimate_irt_eap`, `select_next_cat_item`)**: Models binary item correctness under the 2-parameter logistic (2PL) curve:

$$P(\theta) = \frac{1}{1 + \exp\left(-a(\theta - b)\right)}, \qquad I(\theta) = a^2\,P(\theta)\,\bigl(1 - P(\theta)\bigr)$$

  Quadrature over a uniform 41-point latent grid $\theta \in [-4.0, 4.0]$ ($\Delta\theta = 0.2$) under an $\mathcal{N}(0, 1)$ standard normal prior computes the Expected A Posteriori (EAP) proficiency estimate $\hat{\theta}$, posterior standard deviation (`SEM`), summed test Fisher information $\sum I(\hat{\theta})$, and readiness band (`Foundation < -0.5`, `Proficient < 0.75`, `Stretch >= 0.75`). `select_next_adaptive_question_index` in `src/quiz.rs` picks the unanswered quiz item maximizing Fisher information at current $\hat{\theta}$.
- **Length-invariant `MATTR-50` & psycholinguistic readability calibration (`compute_readability_metrics`, `assess_level_readability_calibration`)**: Replaces text-length-biased type-token ratio with exact $\mathcal{O}(N)$ 50-token Moving-Average Type-Token Ratio (`mattr50`), paired with English syllable estimation (`estimate_syllables_en`), Flesch-Kincaid Grade Level (`FKGL`), and Automated Readability Index (`ARI`). Stage 7 QA appends deterministic level-calibration notes inside `level_plausibility_note`.

## 7. Multi-Source Synthesis, Global Coherence, Verifiable Tables, and Benchmarks (`Wave 50` & `Wave 59`)

- **Thematic Evidence Matrix (`src/synthesis.rs`)**: `build_evidence_matrix` aligns source passages across assignment tasks into `research/evidence-matrix.json` and `research/evidence-matrix.md`, detecting cross-source polarity flips, directional reversals, and non-SI-equivalent numeric divergences before outlining and drafting (`<evidence_matrix_data>` in Stages 3 and 4).
- **Global Cross-Section Coherence (`src/coherence.rs`)**: `audit_document_coherence` checks full drafts during Stage 7 QA (`notes/coherence-report.json` + `handoff.md`), flagging `>= 0.65` 3-word shingle paragraph repetition, unhedged cross-section directional contradictions, undefined repeated acronyms, and conflicting acronym expansions.
- **Verifiable Inferential Statistics & Data-Table OLS (`src/data_checks.rs`) & Publication Citations (`src/citations.rs`)**: RFC-4180 CSV/TSV and Markdown tables yield exact descriptive stats, paired OLS regression with slope standard error, Student-t `t`/`p`/95% CI, tie-aware midrank Spearman rank correlation `rho`, and Welch's unequal-variance two-sample `t`-test + Hedges' `g` (`homeworky check --csv ... [--x ... --y ...] [--welch-a ... --welch-b ...]`), while `write_citation_exports` writes APA 7 / MLA 9 / Chicago / IEEE-ready `references.bib` (with `%` and control-char injection escaping) and `references.csl.json` alongside delivered outputs.
- **Epistemic Conflict-Resolution Audit (`src/synthesis.rs`, `src/qa.rs`)**: Compares Stage 7/9 drafts against flagged Evidence Matrix conflicts and writes `notes/conflict-resolution.json`, requiring same-paragraph co-citation or adjacent-paragraph cross-citation alongside explicit contrast cues to mark `Reconciled` rather than `BothCitedUnhedged`, `CherryPickedSingleSide`, or `NeitherCited`.

| Benchmark | Sample / Design | Baseline / Contrasts | Measured Outcome |
| --- | --- | --- | --- |
| IR retrieval ablation (`Wave 50`) | `6` multi-section technical queries with decoys containing preface keywords | Opening `120`-char excerpt baseline vs Okapi BM25 / BM25+ | `MRR >= 0.90`, outperforms excerpt baseline by `> +0.30` MRR (`6/6` tests pass) |
| MMR diversity & SI entailment (`Wave 59`) | Duplicate-heavy storage chunks + `10` physical unit claims (`5` exact conversions, `5` defects) | Duplicate crowding / bare token checks vs `MMR` (`lambda=0.70..0.75`) + `convert_si_quantity` | MMR surfaces distinct safety/venting sections under budget; `0/5` FP on SI conversions (`FPR = 0.0`) and `5/5` defects caught (`TPR = 1.0`) |
| Factuality & entailment ablation (`Wave 50`) | `12` labeled claims (`6` valid multi-sentence/multi-source, `6` adversarial defects) | Paragraph-level cross-talk vs sentence-aligned entailment (`src/passages.rs`) | `0/6` false positives (`FPR = 0.0`), `6/6` defects caught (`TPR = 1.0`: hallucinated clause, wrong figure, negation flip, `increase`/`decrease`, `prohibited`/`permitted`, `before`/`after`) |
| 2PL CAT, BTL, FDR & FSRS (`Wave 50` & `Wave 59`) | `20`-item 2PL bank (`theta in {-1.2, 0.0, 1.2}`), `4`-item BTL tournament, Holm/BH, FSRS spacing | Fixed linear form / naive scores / cramming (`0.1d`) vs Max-Fisher CAT, Hunter MM BTL, and `5.0d` spaced `FSRS-4.5` | Higher Fisher info across all `3/3` levels; exact BTL monotone recovery; `Holm >= BH >= raw p`; exact `R(S, S) = 0.90` & higher spaced stability |
| Evidence Matrix, Coherence & OLS (`Wave 59`) | Multi-source conflicting wet/density corpus, clean vs 4-defect draft, `y = 2x + 1` CSV | Flat prompts / single-section QA / guessed stats vs `synthesis` + `coherence` + `data_checks` + `citations` | SI-equivalent `2.45 g/cm^3` vs `2450 kg/m^3` non-conflict; `0` FP on clean draft + all defect classes flagged; `slope = 2.0, R^2 = 1.0`; `BibTeX` & `CSL-JSON` valid |
| STEM dimensional & algebraic suite (`Wave 50`) | `10` exact physics/chemistry/math verification checks | Float heuristics & non-normalized units vs `ExactRat` + `SiDimension` | `10/10` exact passes (`N*m = J`, `m/s != m^2/s`, `2.45 g/cm^3 -> 2450 kg/m^3`, `1.5e-3 = 3/2000`, `-2^2 + 2^3^2 = 508`, `x^2 - 9 = 0` at `-3`) |
| Workspace test coverage (`Wave 65`) | `cargo llvm-cov --workspace --locked --summary-only` across all 6 crates | Minimum threshold: `80%` lines | **`85.18%` lines** (`37,076` total / `5,495` missed), `81.52%` regions, `83.64%` functions (`src/synthesis.rs` `97.19%`, `crates/homeworky-docs/src/sidecar.rs` `81.82%`, `src/code_verify.rs` `80.96%`, `crates/homeworky-mcp/src/lib.rs` `75.64%`, `src/embeddings.rs` `73.98%`) |
| Hybrid RRF embedding recall & sandbox scanner (`Wave 65`) | `4`-topic paraphrase benchmark + `10`-snippet Python/Node/Rust static safety suite (`tests/wave65_v070_ablations.rs`) | Lexical BM25+ only vs Hybrid `RRF(k=60)` + loopback `/v1/embeddings` | `0/4 -> 4/4` Recall@1 on conceptual paraphrase queries (`+1.00` lift); `0/5` FP (`FPR = 0.0`) and `5/5` catches (`TPR = 1.0`) in static safety scanner |
| Conflict-resolution, inferential stats & hardened code scan (`Wave 71`) | `4`-class matrix audit + Student-t/OLS-CI/Spearman/Welch suite + `13`-snippet adversarial comment-bypass suite (`tests/wave71_v080_ablations.rs`) | Exact analytical identities & naive comment-line scan vs `synthesis`/`data_checks`/`code_verify` | `100%` conflict-resolution P/R (`4/4`); `< 1e-6` Student-t (`df=1,2,10`), OLS 95% CI, Spearman ties, and Welch/Hedges' `g` error; `0/5` FP and `8/8` TP on comment-obfuscated payloads |
| Workspace test coverage (`Wave 71`) | `cargo llvm-cov --workspace --locked --summary-only` across all 6 crates | Minimum threshold: `80%` lines | **`85.53%` lines** (`37,883` total / `5,480` missed), `81.96%` regions, `84.22%` functions (`src/synthesis.rs` `97.74%`, `src/coherence.rs` `97.25%`, `src/data_checks.rs` `93.75%`, `src/citations.rs` `90.65%`, `src/code_verify.rs` `83.36%`, `src/embeddings.rs` `82.65%`) |

## 8. Opt-In Loopback Hybrid RRF Embeddings, Sandboxed Code Verification, and Layout-Preserving PDF Sidecar (`Waves 61` - `65`)

- **Reciprocal Rank Fusion over BM25+ & Loopback `/v1/embeddings` (`src/embeddings.rs`, `src/passages.rs`)**: Computes normalized cosine similarity against strictly loopback (`127.0.0.1`, `localhost`, `[::1]`, `BillingPool::Local`) embeddings cached content-addressed in `research/embeddings-cache.json` (`1,024`-entry cap). Positive lexical ranks $r_{\text{bm25}}$ and cosine ranks ($c \ge 0.05$) fuse via Cormack et al. (2009) $S_{\text{RRF}}(d) = \sum_{l} (k + r_l(d))^{-1}$ ($k = 60$), breaking exact RRF ties by continuous cosine similarity before MMR budget pruning and degrading deterministically to BM25+ + MMR offline.
- **Sandboxed Local Code Verifier (`src/code_verify.rs`, `homeworky check --code`)**: Requires explicit `--allow-exec`, blocks network/process/destructive primitives statically before spawn, runs user scripts inside an RAII ephemeral scratch dir with `env_clear()`, unreachable loopback proxy vars, isolated `HOME`/`TMP`/`TEMP`, closed `stdin`, `64 KiB` bounded output pipes, and hard wall-clock timeouts (`1..=30` seconds).
- **Layout-Preserving PDF Sidecar & Read-Only MCP `check` (`crates/homeworky-docs/src/sidecar.rs`, `crates/homeworky-mcp`)**: Supports optional local `Docling` / `Marker` Markdown + LaTeX + GFM table extraction with `%PDF-` magic validation, stripped API keys, and fallback to the pure-Rust extractor, paired with stateless MCP `check` (`job`, `math`, `si_convert`, `table` modes).

## 9. Known Scientific Limits

- Deterministic atomic decomposition and lexical/numeric/directional entailment are fast, reproducible sanity checks, not a calibrated neural NLI theorem prover or substitute for reading source documents directly.
- `is_verifiable_claim` and stock-phrasing rules use explicit syntactic/lexical heuristics (`[citation-unverified]`, never AI-detector claims).
- English syllable counts (`estimate_syllables_en`), `FKGL`, and `ARI` provide rough readability bounds for English prose only and do not serve as formal proficiency measurements on non-English drafts.
- 2PL IRT quadrature assumes pre-specified nominal discrimination/difficulty priors calibrated for study-question bands rather than empirically fit item parameters from large student cohorts.
- In-session BKT state is diagnostic feedback for self-study only and is never stored in `output/`, graded, or exported as an academic assessment.
