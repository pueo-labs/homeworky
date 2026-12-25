# Wave 85 Live `$0` Local Ollama Validation: KV-Cache Stability, Instant Micro-Checks, Branched Retune, & Cross-Family Blind Eval

## Environment

- Machine: Local Linux ARM64 CPU-only (`15.2 GiB` RAM, zero GPU, `$0.00` spend)
- Runtime: Local Ollama `0.35.0` at `http://127.0.0.1:11434` (`OLLAMA_MAX_LOADED_MODELS=1`, `OLLAMA_NUM_PARALLEL=1`, `--num-ctx 8192 --think off`)
- Writer model: `everyday:latest` (4B Qwen3.5 family, 3.3 GB)
- Cross-family blind judge: `gemma4:e4b` (Google Gemma 4 family, 9.6 GB)

## 1. KV-Cache Prefix Stability Speedup (`live-lab`, `--mode agent`)

Prior to Wave 85 (see `docs/eval/wave78-agent-harness-local-eval.md`, Round 3 `live-lab`), mutating the `tools` JSON array mid-loop caused Ollama / `llama.cpp` to invalidate the prompt KV-cache prefix on Turn 2 (`57.1s` for 3,217 prompt tokens). Wave 85 keeps `static_tools` invariant across every turn and appends steering/loop-breakers strictly at the tail of `messages`.

| Run | Branch | Turn 1 (cold prefill) | Turn 2 (warm prefix) | Turn 3 | Total Turns | Compactions | Turn-2 Speedup vs Pre-Wave-85 |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| Pre-Wave-85 Round 3 | `main` | 35.4s | **57.1s** (prefix bust) | 14.2s | 7 | 0 | baseline (`1.0x`) |
| Wave 85 Live Round 1 | `main` | 30.6s | **7.6s** | 3.5s | 5 | 0 | **7.5x faster** |
| Wave 85 Live Round 2 | `main` | 18.6s | **7.9s** | 8.4s | 8 | 0 | **7.2x faster** |
| Wave 85 Live Round 2 | `retune-01` (from `e27`) | 14.1s | **7.5s** | 7.6s | 5 | 0 | **7.6x faster** |

## 2. Live Defects Discovered and Fixed During `$0` Validation Loops

Running real multi-turn tasks and branched retunes on a 4B local CPU model surfaced three concrete defects that deterministic mocks alone would not have shown:

1. **Steering replay on branched retune (fixed + regression tested):** In Round 1, a steering note queued via `homeworky steer live-lab` and consumed on `main` was re-injected on `retune-01`. Initializing `steering_consumed` from the count of prior `"steering"` entries in `harness-session.jsonl` eliminated replay completely in Round 2 (`retune-01` ran cleanly in `44.1s` with zero steering replay).
2. **Unit-bearing inline arithmetic (fixed + regression tested):** In Round 1, the model naturally wrote `13.56 g / 5.00 cm³ = 2.71 g/cm³` and `17.9 g / 2.0 cm³ = 8.95 g/cm³`. Extending both `verify_inline_arithmetic_in_text` and ALCE derived-number grounding (`extract_verified_derived_rhs_numbers`) to skip optional 1-token unit suffixes enabled Round 2 to verify `Math verified (2/2)` immediately on Turn 1 `write_section` (`<1ms`).
3. **Actionable unknown-citation repair hint (fixed + verified live):** When the model cited `[S2]` while only `[S1]` existed in the workspace, listing valid workspace IDs (`valid workspace IDs: [S1]; fix [citation-unverified] with edit_paragraph`) enabled the model to self-correct cleanly. Combined with the `<1ms` ALCE micro-check (`IMMEDIATE FIX in [P2]`), Turn 5 surgically repaired `[P2]` to **100% ALCE citation support (`1/1` supported, `0` unsupported, `0` unknown)** and `Auto-math check: 2/2 inline calculation(s) verified`.

## 3. Honest Cross-Family Blind A/B Eval (`eval-g2-en`, `--mode agent`)

We ran `homeworky eval --writer-model everyday:latest --judge-model gemma4:e4b --mode agent --max-turns 6 --num-ctx 8192 --think off --filter eval-g2-en` (Grade 2 English - Butterfly Life Cycle Short Report, zero external sources):

- Both baseline and agent pipeline drafts passed Header OK, Quick Lessons Lint, and `0` stock phrasing hits.
- Debiased AB/BA cross-family judge (`gemma4:e4b`, `100.0%` order consistency, Cohen's kappa `1.000`, primacy bias `0.000`) selected `baseline_win` on both passes (`152` vs `176` words before elementary voice calibration; `181` vs `235` words after adding elementary voice calibration), noting that a simpler single-pass narrative is tighter and more natural for a short second-grade report with no attached readings or calculations.
- **Takeaway:** Multi-turn tool-loop execution excels on tasks with attached readings, citations, arithmetic/SI verification, rubrics, and branched retunes (`live-lab`, `retune-01`). For short, zero-source elementary narrative prompts, single-pass drafting remains tighter and faster. Keeping `--mode auto` selective (fast path for simple prompts, Pi-style agent loop where tools and verification matter) matches this empirical trade-off directly.
