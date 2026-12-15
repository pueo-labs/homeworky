# 2026 Example Assignments (Kindergarten through PhD)

A diverse, runnable corpus of realistic 2026 assignments spanning **Kindergarten through PhD**, **four languages** (`en-US`, `fr-FR`, `es-ES`, `ja-JP`), and **all eight assignment archetypes** (worksheets, multiple choice, math problem sets, science lab reports, formal proofs, coding/algorithms, essays/briefs, and graduate literature reviews).

Every file here is verified in automated tests (`tests/wave23_student_workflow_and_evals.rs`) to parse cleanly through `homeworky intake`, classify into the right A+ student workflow archetype, and run matching deterministic checks.

| # | File | Level | Language | Archetype | Key Deterministic Checks |
| --- | --- | --- | --- | --- | --- |
| 01 | [01-kindergarten-counting-and-sorting-en.md](01-kindergarten-counting-and-sorting-en.md) | Kindergarten | `en-US` | Worksheet / Fill-in | Required fields, exact counting |
| 02 | [02-grade3-garden-perimeter-and-honeybees-en.md](02-grade3-garden-perimeter-and-honeybees-en.md) | 3rd grader | `en-US` | Multiple Choice + Math | Exact perimeter arithmetic, MCQ justification |
| 03 | [03-grade5-water-cycle-and-fractions-en.md](03-grade5-water-cycle-and-fractions-en.md) | 5th grader | `en-US` | Math / Fill Worksheet | Exact fractions, required labels |
| 04 | [04-grade8-linear-equations-and-punnett-en.md](04-grade8-linear-equations-and-punnett-en.md) | 8th grade | `en-US` | Math / STEM Problem Set | Equation substitution, probability check |
| 05 | [05-grade10-density-lab-and-mcq-en.md](05-grade10-density-lab-and-mcq-en.md) | 10th grade honors | `en-US` | Science Lab Report | Table row check, `g/cm^3` + 2 sig figs vs older 4-sig-fig sample |
| 06 | [06-lycee-terminale-maths-nsi-fr.md](06-lycee-terminale-maths-nsi-fr.md) | lycee terminale | `fr-FR` | Formal Proof + QCM + Python NSI | Induction base/step, QCM derivative, recursion |
| 07 | [07-bachillerato-analisis-y-codigo-es.md](07-bachillerato-analisis-y-codigo-es.md) | 2o de Bachillerato | `es-ES` | Formal Proof + Opcion Multiple + Code | Bolzano/IVT uniqueness, MCQ limit, code |
| 08 | [08-koukou2-suugaku-jouhou-ja.md](08-koukou2-suugaku-jouhou-ja.md) | 高校2年生 | `ja-JP` | Formal Proof + MCQ + Joho I | Induction proof, convexity MCQ, Big-O MCQ |
| 09 | [09-undergrad-stem-oscillator-and-algorithms-en.md](09-undergrad-stem-oscillator-and-algorithms-en.md) | Undergraduate | `en-US` | Coding / STEM Problem Set | Exact algebraic check, complexity & edge cases |
| 10 | [10-phd-nanomaterials-lit-review-critique-en.md](10-phd-nanomaterials-lit-review-critique-en.md) | PhD | `en-US` | Literature Review / Critique | ALCE passage support, conflicting evidence synthesis |

## Try Any Example Locally

```console
homeworky profile set student --name "Alex Rivera" --level "10th grade honors" --locale en-US
homeworky intake --job lab-demo --profile student --file examples/05-grade10-density-lab-and-mcq-en.md
homeworky workflow lab-demo --write-notes
homeworky check --value 2.7 --unit "g/cm^3" --expected "13.56 / 5.00" --sig-figs 2
```

Run the full K-to-PhD blind evaluation suite against your local model:

```console
homeworky eval --suite k-to-phd --writer-model qwen2.5:14b --judge-model ministral-3:8b
```
