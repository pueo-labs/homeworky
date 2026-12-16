# 2026 Homework Examples & Local Model Evaluation Library (`full-20`)

Twenty realistic, runnable assignments spanning **Kindergarten through PhD and Professional**, **6 languages** (`en-US`, `fr-FR`, `es-ES`, `ja-JP`, `de-DE`, `ko-KR`), and every major assignment shape (worksheets, multiple choice, book reports, DBQ essays, ratio/algebra/calculus problem sets, science labs with units/sig figs and missing rows, formal proofs, Python/algorithms, policy briefs, graduate ML critiques, literature reviews, and executive technical RFCs).

## Full 20-Assignment Catalog

| # | File | Level & Locale | Assignment Types |
| --- | --- | --- | --- |
| 01 | [01-kindergarten-counting-and-sorting-en.md](01-kindergarten-counting-and-sorting-en.md) | Kindergarten (`en-US`) | Counting, phonics, living/non-living fill worksheet |
| 02 | [02-grade3-garden-perimeter-and-honeybees-en.md](02-grade3-garden-perimeter-and-honeybees-en.md) | Grade 3 (`en-US`) | Geometry word problem + passage multiple choice |
| 03 | [03-grade5-water-cycle-and-fractions-en.md](03-grade5-water-cycle-and-fractions-en.md) | Grade 5 (`en-US`) | Fill-in-the-blank science + fraction scaling |
| 04 | [04-grade8-linear-equations-and-punnett-en.md](04-grade8-linear-equations-and-punnett-en.md) | Grade 8 (`en-US`) | Linear algebra, Punnett square probability, quote paragraph |
| 05 | [05-grade10-density-lab-and-mcq-en.md](05-grade10-density-lab-and-mcq-en.md) | Grade 10 Honors (`en-US`) | Chemistry density lab, 2 sig figs, 4-col table, MCQ |
| 06 | [06-lycee-terminale-maths-nsi-fr.md](06-lycee-terminale-maths-nsi-fr.md) | Lycee Terminale (`fr-FR`) | QCM derivative, induction proof, recursive Python NSI |
| 07 | [07-bachillerato-analisis-y-codigo-es.md](07-bachillerato-analisis-y-codigo-es.md) | 2o de Bachillerato (`es-ES`) | Limit MCQ, Bolzano proof, Python palindrome |
| 08 | [08-koukou2-suugaku-jouhou-ja.md](08-koukou2-suugaku-jouhou-ja.md) | High School Year 2 (`ja-JP`) | Convexity MCQ, induction proof, Big-O MCQ |
| 09 | [09-undergrad-stem-oscillator-and-algorithms-en.md](09-undergrad-stem-oscillator-and-algorithms-en.md) | Undergraduate (`en-US`) | Damped driven oscillator derivation + Merge Sort proof/code |
| 10 | [10-phd-nanomaterials-lit-review-critique-en.md](10-phd-nanomaterials-lit-review-critique-en.md) | PhD (`en-US`) | Thematic literature review critique & testable research gap |
| 11 | [11-grade1-story-retell-and-addition-en.md](11-grade1-story-retell-and-addition-en.md) | Grade 1 (`en-US`) | Two-digit addition, story comprehension, MCQ worksheet |
| 12 | [12-grade4-book-report-and-theme-en.md](12-grade4-book-report-and-theme-en.md) | Grade 4 (`en-US`) | Book report theme analysis with direct passage quote |
| 13 | [13-grade6-ratios-and-cell-organelles-en.md](13-grade6-ratios-and-cell-organelles-en.md) | Grade 6 (`en-US`) | Ratio tables, unit-price MCQ, plant vs. animal cell table |
| 14 | [14-grade9-ap-human-geo-dbq-urbanization-en.md](14-grade9-ap-human-geo-dbq-urbanization-en.md) | Grade 9 AP (`en-US`) | 3-document DBQ analytical essay with counterargument |
| 15 | [15-gymnasium-q2-physik-geschichte-de.md](15-gymnasium-q2-physik-geschichte-de.md) | Gymnasium Q2 (`de-DE`) | Energy conservation MCQ/derivation + Weimar source critique |
| 16 | [16-grade11-ap-bio-enzyme-kinetics-lab-en.md](16-grade11-ap-bio-enzyme-kinetics-lab-en.md) | Grade 11 AP Bio (`en-US`) | Enzyme kinetics lab, missing 80 C row honesty, MCQ, control |
| 17 | [17-korean-highschool-math-cs-ko.md](17-korean-highschool-math-cs-ko.md) | High School Year 2 (`ko-KR`) | Geometric series proof (`r = 1` edge case), Big-O MCQ, binary search |
| 18 | [18-undergrad-economics-policy-brief-en.md](18-undergrad-economics-policy-brief-en.md) | Undergraduate (`en-US`) | Municipal transit fare subsidy policy brief & trade-offs |
| 19 | [19-masters-ml-ablation-reproducibility-en.md](19-masters-ml-ablation-reproducibility-en.md) | Masters (`en-US`) | Clinical ML leakage audit, grouped CV protocol, ablation table |
| 20 | [20-professional-security-architecture-rfc-en.md](20-professional-security-architecture-rfc-en.md) | Professional (`en-US`) | Zero-trust local-first mTLS gateway migration RFC |

## Benchmarking Local Models (`$0.00` on Ollama / llama.cpp)

```console
# Inspect all 20 fixtures without calling any model
homeworky eval --suite full-20 --list

# Benchmark any local writer vs. cross-family judge across all 20 assignments
homeworky eval --suite full-20 --writer-model qwen2.5:14b --judge-model ministral-3:8b --out eval-qwen25-14b.md

# Run a targeted slice (for example only non-English, labs, or graduate tasks)
homeworky eval --suite full-20 --filter de --writer-model gemma4:26b --judge-model qwen3.6:27b
homeworky eval --suite full-20 --filter lab --writer-model qwen3-coder:30b --judge-model ministral-3:8b
```
