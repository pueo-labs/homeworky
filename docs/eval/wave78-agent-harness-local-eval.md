# Wave 78 Local $0 Validation: Pi-Style Rust A+ Agent Harness, Adaptive Fast Path, and EditSet

## Summary

- **Hardware**: Linux `aarch64`, 18 CPU cores, 15.2 GiB RAM (10.5 GiB available), CPU-only inference (`size_vram = 0`, `$0.00` total spend).
- **Local runtime**: Ollama `0.35.0` on `127.0.0.1:11434` (`OLLAMA_MAX_LOADED_MODELS=1 OLLAMA_NUM_PARALLEL=1`).
- **Local model**: `everyday:latest` (`qwen3.5:4b` Q4_K_M, 4.2B parameters, `completion` + `vision` + `tools` + `thinking`), invoked through native Ollama `POST /api/chat` with `--num-ctx 8192 --think off`.
- **Observed Ollama default context**: Confirmed Ollama's startup log reports `vram-based default context total_vram="0 B" default_num_ctx=4096` (confirming Issue #37 empirically). Native `/api/chat` with `options.num_ctx = 8192` and `think = false` prevented silent context truncation and empty-content thinking exhaustion.

## Iterative $0 Refinement Rounds (Round 1 -> Round 3)

### Round 1 (Baseline after Waves 74-77)

| Scenario | Mode | Result | Concrete Defects Found |
| --- | --- | --- | --- |
| `live-ice` (<=100 word physics) | `--mode auto` | Delivered in 3 calls (down from 13) | 1) `location_context` wording tempted the 4B model to mention "Houston winters" in a generic physics prompt. 2) Auto-prepended H1 repeated the 12-word prompt sentence, pushing total words to 109 (>100) and failing `length_ok`. |
| `live-lab` (G10 Density Lab + `chem-201` class library) | `--mode agent --max-turns 7` | Failed downstream QA (`os error 2`) | 1) Model looped 6 times calling `read_source` looking for "Section 3.2" without ever calling `write_section`. 2) Empty `draft/full-draft.md` caused Stage 7 QA to fail with missing file. |

**Fixes applied for Round 2**:
- Tightened `ProfileBind` `location_context` instruction (`src/profile.rs`) to forbid mentioning city/state/country names unless explicitly requested.
- Pre-loaded grounded source excerpts in the initial harness user message (`src/harness.rs`), added dynamic tool phase progression (hiding `read_brief`/`read_source` once exhausted or repeated), and added a guaranteed single-call synthesis fallback when the turn loop yields an empty workspace.
- Skipped prepending the long prompt sentence as an H1 on short capped fast-path answers (`src/deliver.rs`).

### Round 2 (Post-Refinement Verification + Issue #35 First Check)

| Scenario | Mode | Result | Concrete Defects Found |
| --- | --- | --- | --- |
| `live-ice` | `--mode auto` | Delivered in 2 calls (46.8s total); zero "Houston" mention | Body was 105 words; QA fix pass did not trigger on word-limit overrun alone unless critique literally contained `"fix:"`. |
| `live-lab` | `--mode agent --max-turns 7` | Delivered cleanly (4 sections + table + MCQ); ALCE `run_checks` live-caught unsupported `Section 3.2` claim and surfaced exact byte-span locator in `handoff.md` Claim Check Sheet | 1) Model passed `"## Results"` to `write_section`, creating `"## ## Results"` double hashes. 2) `run_checks` listed `P1..P7` without identifying which `[P<n>]` held the unsupported claim. |
| `live-kindy` (Kindergarten Fill worksheet) | `--mode agent --max-turns 5` | Delivered `filled-draft.md` + `answers.json`; live `edit_paragraph(P1)` succeeded (`checks_passed=true`) | 1) Double `## ##` headings. 2) Noisy `[Reference: [S1]]` tags appended to Kindergarten answers when no external readings existed. |
| Issue #35 First Check (5-paragraph `EditSet` JSON schema) | Direct `/api/chat` `format` | Unconstrained `"id": {"type":"string"}`: 0% valid IDs (`"edit_1"`..`"edit_5"` in 9.78s). Enum-constrained `"id": {"enum":["P1".."P5"]}`: 100% valid exact ID (`"P1"` in 2.10s). | Confirmed `EditSet::json_schema_for_doc(&indexed)` must constrain `"id"` with an exact `"enum"` of the document's `P1..Pn` IDs. |

**Fixes applied for Round 3**:
- Added `EditSet::json_schema_for_doc` (`src/edits.rs`) with `"enum"` over `P1..Pn` and wired it into `try_structured_edit_pass` (`src/qa.rs`).
- Stripped leading `#` hashes in `DraftWorkspace::upsert_section` (`src/harness.rs`), normalized `[Reference: [S<n>]]` wrappers, suppressed citation nags on pure Fill worksheets with no external readings, and pointed `run_checks` directly at flagged `[P<n>]` IDs with paragraph previews.
- Triggered QA's single bounded fix pass whenever `apply_fix` is set and `word_count > word_count_max` (`src/qa.rs`).

### Round 3 (Final Verified $0 Local Runs)

| Scenario | Profile / Archetype | Mode | Calls / Turns | Outcome & Key Metrics |
| --- | --- | --- | --- | --- |
| `live-ice` | G10 Honors / Short Direct | `--mode auto` | 2 calls (`build`, `qa`) | **PASS**: exact `100` words (`length_ok: true`, `deterministic_ok: true`), zero location shoehorning, zero stock phrasing. |
| `live-lab` | G10 Honors + `chem-201` / Science Lab Report (`both`) | `--mode agent --max-turns 8` | 8 harness turns + 1 QA call | **PASS**: 4/4 rubric criteria `[met]`, 100% coherence across 5 sections, clean headings, exact 2-sig-fig calculations (`2.7 g/cm^3`, `9.0 g/cm^3`), live `edit_paragraph(P6)` repair, ALCE Claim Check Sheet surfaced unsupported `Section 3.2` with byte locator. |
| `live-kindy` | Kindergarten / Worksheet Fill (`fill`) | `--mode agent --max-turns 5` | 5 harness turns + 1 QA call | **PASS**: `checks_passed=true`, 3/3 rubric criteria `[met]`, clean headings, zero `___` blanks, zero `[Reference: [S1]]` noise, accurate counting/phonics/sorting. |
| `live-fr` | Lycee Terminale (French, `fr-FR`) / Proof & NSI (`both`) | `--mode agent --max-turns 6` | 6 harness turns + 1 QA call | **PASS**: 3/3 rubric criteria `[met]`, 100% coherence across 3 sections, exact derivative `B) (x + 2)e^x`, complete induction proof, valid recursive Python function with base case and termination proof, natural French with zero Lyon mention. |

## Follow-up Item Discovered for Wave 79 Bug Hunt

- `live-fr`'s Claim Check Sheet showed two Python code lines (`if len(tableau) == 0:` and `return compte_occurrences(...)`) as uncited prose claims because `verify_draft_citation_support` scanned inside fenced code blocks (` ```python ... ``` `). Fixed in Wave 79 so fenced code blocks are excluded from prose claim extraction.
