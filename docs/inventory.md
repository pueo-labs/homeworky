# Reviewing inventory balances

Use this optional CLI check after delivery if a draft copied counts from a source table. A stale row can balance perfectly against its own old inputs. The check joins the two files by item key and compares both inputs as well as the result. It never reads a profile, calls a model, executes formulas or changes either file. It has no effect on draft delivery or scoring.

Save these two synthetic French examples in separate UTF-8 files. Put only one table in each file, without the code fences.

**source.md**

```text
| Article | Initial | Utilisé | Unité |
| --- | --- | --- | --- |
| A | 0,0494 | 0,0400 | kg |
| B | 0,0494 | 0,0100 | kg |
```

**draft.md**

```text
| Article | Reste | Utilisé | Initial | Unité |
| --- | --- | --- | --- | --- |
| B | 0,0394 | 0,0100 | 0,0494 | kg |
| A | 0,0000 | 0,0494 | 0,0494 | kg |
| Total | 0,0394 | | | kg |
```

From a source checkout, run the command from the directory containing both files.

```sh
cargo run --locked -p homeworky -- check --inventory source.md draft.md
```

Item A balances in the draft but uses the wrong amount. Follow `source.md#L3` to column 3. It says `0,0400`, while draft line 4 says `0,0494`. A should have `0,0094` kg remaining. B is unchanged. The expected total is `0,0488` kg. Check that the selected table really represents the task before editing anything.

## Input and results

Use the same language in both files. Column order and row order can differ. Header spelling and case must match. Include all four source headers in the draft and add its result header. An optional note column is ignored.

| Language | Key | Opening | Used | Unit | Draft result | Optional | Decimal mark |
| --- | --- | --- | --- | --- | --- | --- | --- |
| English | Item | Opening | Used | Unit | Remainder | Note | period |
| French | Article | Initial | Utilisé | Unité | Reste | Note | comma |
| Spanish | Artículo | Inicial | Usado | Unidad | Restante | Nota | comma |

- Use a regular file up to 4 MiB, outer pipes and at least three dashes per separator cell. No escaped pipes or extra text. Each file supports 1 to 1,000 unique item keys. Use letters, digits, spaces, underscores or hyphens, at most 100 bytes. Keys must match exactly. Keys differing only by lowercasing in one file are ambiguous.
- Use one identical alphabetic unit throughout, at most 16 bytes. No unit conversion. Values are plain nonnegative decimals with up to 12 whole digits and six fractional digits. Do not use thousands separators. The source must have at least as much as was used. Comparisons default to exact rational equality (`--tolerance exact`), while every non-exact cell reports an exact `discrepancy` (`exact_match`, `within_display_rounding`, or `real_discrepancy` plus signed `delta`). Passing `--tolerance display-rounding` accepts only genuine half-ULP rounding from higher exact precision to fewer displayed decimal places (`|displayed - expected| <= 0.5 * 10^(-displayed_places)`), labeling those rows `rounding_match` (`exact_match: false`) while still rejecting same-precision off-by-one edits and stale values.
- An optional draft row named `Total` must leave both inputs blank and repeat the unit. The check sums all expected source remainders. It never sums a possibly stale draft result to establish the expected total.
- Append `--json` for the file paths, `tolerance`, operation, expected value, displayed result, `discrepancy`, `dependents`, `source_passages` (non-table prose lines in the source document referencing the row key and matching numeric inputs), and input cells. Lines and columns start at 1. Precision records the displayed decimal places. `inputs_match` and `remainder_matches` distinguish a copied input from an arithmetic discrepancy. `matches` applies only to the selected relationship. `Total` rows also expose `precedents` listing each contributing source item row (and mark `[changed]` precedents in `--before` perturbation text output).
- To check an inventory table embedded inside a full Markdown report or deliverable with headings, prose, code fences or earlier tables, pass explicit 1-based table selectors `--source-table N` and `--draft-table N` (fenced code blocks are ignored, and reported `#L` line numbers match the original file). Without a selector, files with surrounding prose or multiple tables still abstain.
- Pass `--before old-source.md` (with optional `--before-table N`) to run a single-input perturbation check across `(before, source, draft)`. It reports `changed_inputs`, `dependent_keys`, `unaffected_keys`, and per-row `finding` labels (`updated_match`, `invariant_match`, `rounding_match`, `stale_copied_from_before`, `unexpected_collateral_change`, `arithmetic_mismatch`, `unrelated_input_drift`).
- Pass `--cell KEY` (an item key or `Total`) to inspect one selected cell, its input precedents, downstream dependents, and supporting source passages alone. Unknown keys fail closed with exit 2.
- Exit 0 means every selected relationship matched. Exit 1 means at least one needs review. Exit 2 means no check could be completed. A missing cell, duplicate key, unsupported formula or mixed unit invalidates the whole comparison.

## Paired trial on 27 December 2026

The [frozen generator](../src/inventory/paired.rs) defines 120 paired families, 20 per language and layout. Each pair includes an original and an update to one used amount. The two items have equal opening counts. The draft reverses their order and changes unrelated notes. The second layout changes the column order on both sides and uses disjoint values. The fixture was fixed before implementation. Both layouts ran on the first test pass, with no tuning between them. This is a regression test, not an independent blind evaluation.

An integer answer key in hundredths scores each item and total separately. The checker uses the engine's exact rational arithmetic. Each group of five changes includes a correct update, an entire stale row with a stale total, one copied result, swapped balances and a stale total alone. Score a skipped planted error as a miss.

| Language | Supported results | Planted errors | Inline arithmetic misses | Draft-only misses | Linked misses | Linked false alerts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| English | 240 | 48 | 48 | 16 | 0 | 0 of 192 |
| French | 240 | 48 | 48 | 16 | 0 | 0 of 192 |
| Spanish | 240 | 48 | 48 | 16 | 0 | 0 of 192 |
| Total | 720 | 144 | 144 | 48 | 0 | 0 of 576 |

The existing inline arithmetic check found no equations in the tables. The simpler control recomputes from the draft inputs alone, including its total. It misses both stale results whenever the old row and old total agree. All 720 supported results received a linked decision. Each layout had 72 errors, 24 draft-only misses and zero linked misses. [Separate rejection tests](../src/inventory/tests.rs) cover ambiguous and unsupported inputs.

## Unseen Markdown layouts and handoff comparison

A second held-out suite ([`tests/wave108_inventory_sensitivity_and_handoff.rs`](../tests/wave108_inventory_sensitivity_and_handoff.rs)) evaluates 120 additional paired families across two unseen Markdown document layouts (20 per language and layout): a prose report with a preceding decoy apparatus table (`--source-table 2 --draft-table 2`, 3 items with two tied opening values) and a multi-section report with a fenced code block containing a decoy pipe table (`--source-table 1 --draft-table 1`, 4 items with two tied opening values and varying trailing zeros). It compares today's actual handoff checks (`verify_inline_arithmetic_in_text`, `extract_claims_to_verify`, `verify_draft_citation_support`, `build_claim_check_sheet`, and `parse_markdown_table`/`analyze_table`), the simpler independent draft-only row check (`check_draft_only_rows`), and the linked and perturbation checks (`compare_tables`, `compare_perturbation`) on identical drafts:

| Language | Supported results | Planted errors | Current handoff misses | Draft-only misses | Linked / perturbation misses | False alerts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| English | 180 | 52 | 52 | 22 | 0 | 0 of 128 |
| French | 180 | 52 | 52 | 22 | 0 | 0 of 128 |
| Spanish | 180 | 52 | 52 | 22 | 0 | 0 of 128 |
| Total | 540 | 156 | 156 | 66 | 0 | 0 of 384 |

Across the 156 planted errors, the perturbation trace classified 84 `stale_copied_from_before`, 36 `unexpected_collateral_change`, and 36 `arithmetic_mismatch` findings with 100% coverage on supported rows and 0% false alerts on correct rows, while abstaining on ambiguous, multi-table-without-selector, formula-containing, and cross-unit inputs.

Run `cargo test --locked -p homeworky --lib inventory`, `cargo test --locked -p homeworky --test wave108_inventory_sensitivity_and_handoff`, and `cargo test --locked -p homeworky --test wave109_inventory_dependency_and_rounding` to reproduce. No human review time or real-assignment error rate was measured here. Keep [#55](https://github.com/pueo-labs/homeworky/issues/55) open for human reader timing comparisons before broadening supported table patterns. A useful next trial would randomly assign readers the full handoff or the linked output and time how long they take to locate the changed source cell. No human speedup or general error reduction follows from these synthetic counts.

The [ContraTable preprint](https://arxiv.org/abs/2606.23667) motivated changing a value while holding structure constant. [Excel formula auditing](https://support.microsoft.com/en-us/excel/display-the-relationships-between-formulas-and-cells) inspired the input references. Neither validates this implementation.
