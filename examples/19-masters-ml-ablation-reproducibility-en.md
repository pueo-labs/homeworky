Title: Masters Machine Learning Critique: Ablation Design and Leakage Audit
Course: CS 642 Applied Machine Learning Seminar
Level: Masters
Name: ___________  Date: ___________

Write a 400 to 600 word methodological critique (IEEE citation style) evaluating a clinical tabular-classification benchmark study that reports a 0.94 AUROC improvement from adding an engineered feature pipeline.

Provided Experimental Summary:
- Dataset: 4,200 patient visits across 1,650 unique patients from two hospitals (Hospital A and Hospital B).
- Reported protocol: random 80/20 visit-level train/test split; missing numeric lab values imputed using full-dataset medians before splitting; feature scaling fit on all 4,200 rows; single random seed without confidence intervals; no ablation isolating imputation from model architecture.

Requirements:
1. Identify every distinct data-leakage and group-splitting validity threat in the reported protocol and explain how each biases AUROC upward.
2. Specify a clean leakage-free evaluation protocol (patient-grouped cross-validation, hospital holdout generalization check, in-fold preprocessing, and bootstrap confidence intervals).
3. Design a minimal 3-row ablation table separating baseline features, clean preprocessing, and the proposed architecture so causal contribution is measurable.

Rubric:
| Criterion | Weight |
| --- | --- |
| Complete identification of leakage and patient-level split errors | 35% |
| Rigorous leakage-free validation and uncertainty protocol | 35% |
| Clear causal ablation table and graduate precision | 30% |
