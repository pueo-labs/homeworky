# Wave 100 Validation: Real `nemalo` Binary Interop & Prompt / Context / Loop / Harness Engineering 2.0

- **Date**: 2026-12-25
- **External service spend**: `$0.00`
- **Live binaries tested**:
  - `homeworky 0.13.0` (zero external dependencies in core `src/`)
  - `nemalo 0.5.0 (ea4bacc62766)` (local Go CLI; verified contract identical against `blisspixel/nemalo` `v0.5.1` commit `912a99d`)

## 1. Real `nemalo` Live End-to-End Validation (`$0.00`)

Running `homeworky` against a freshly initialized real `nemalo` library containing a real 1-page PDF (`Calorimetry Handbook`) exercised the entire read-only evidence pipeline:

1. `nemalo library init <lib> --json` + `nemalo library import <lib> thermo.pdf --apply --json`
2. `homeworky intake --job cal-live --profile s1 --file prompt.md`
3. `homeworky research --job cal-live --nemalo-root <lib> --nemalo-query "specific heat capacity"`
4. `homeworky check cal-live --nemalo-root <lib> --json`

### Real Bugs Uncovered and Fixed During Live Testing

1. **PDF `--representation` requirement**: Real `nemalo content read` returns `"this asset is a PDF; request representation pdf-text/1"` unless `--representation=<rep>` (returned in `content search`'s `hit.representation`) is forwarded. Fixed in `src/sources.rs` (`is_safe_nemalo_representation` + forwarding `--representation=<rep>` on primary and fallback `content read`).
2. **Real `nemaloevidence2:` token length**: Real base64url `nemaloevidence2:` tokens carrying 6 SHA-256 digests are ~725 bytes long; our initial 512-byte ceiling silently dropped them. Raised `is_safe_nemalo_evidence_ref` cap to `2,048` bytes (still rejecting whitespace, leading dashes, control characters, and payloads `> 2,048` bytes).

### Verified Live Output After Fixes

- `Stage 2 research`: wrote `research/nemalo-01.md` and `sources.jsonl` `[S1]` with the real 725-byte `nemaloevidence2:...` token.
- `homeworky check cal-live --nemalo-root <lib>`:
  - `citation_support`: `1/1 cited claims grounded`
  - `coherence`: `100% across 1 section(s) (0 finding(s))`
  - `nemalo_evidence_refs`: `1 portable token(s)`
  - `nemalo_evidence_verified`: `1/1 current (0 stale)` (exit code `0`)

## 2. Prompt, Context, Loop, & Harness Engineering 2.0 Verification (Wave 99)

Deterministic regression suites (`tests/wave96_98_nemalo_harness_and_parity.rs` and `tests/wave99_context_loop_harness_engineering.rs`) verify every Wave 96-99 mechanism:

| Mechanism | Engineering Discipline | Verified Behavior |
| --- | --- | --- |
| Front-loaded `<role>/<workflow>/<constraints>/<uncertainty>/<voice>` static prompt | Prompt Engineering | Keeps `kv_prefix_stable = true`; instructs uncertainty calibration & anti-evasion |
| Anti-evasion `word_count_min` check in `evaluate_rubric_scoreboard` | Verifiable Rubrics (`SRaR`) | Penalizes 5-word evasive drafts below 100/100 and emits `Develop detail to >= ...` |
| 3-tier context ladder (`offload_large_tool_output` > 1,600 chars -> 65% `mask_stale_observations` -> 82% `PROGRESS` compaction) | Context Engineering | Offloads raw outputs to `notes/tool-outputs/` and masks stale tool turns outside 4-message tail (`HarnessEvent::ObservationMasked`) |
| `DoomLoopDetector` (`tool_cycle`, whitespace-normalized `state_oscillation`, `failure_stagnation`) | Loop Engineering | Catches A-B-A-B tool repeats and A->B->A draft oscillations (`HarnessEvent::DoomLoopDetected`) |
| `heal_tool_arguments` + `NEXT:` directive | Harness Engineering | Self-heals small-model alias keys (`title`->`heading`, `content`->`body`, `paragraph_id`->`id`, `new_text`->`text`, `q`->`query`, `note`->`summary`) and emits single highest-priority `NEXT:` action |
| Inline SI unit conversions + unclosed code-fence checks + echo advisories | Verifier-Guided Loop | Catches `500 g = 5.0 kg`, unclosed ` ``` `, and mirrored sources in `< 1 ms` during drafting |
