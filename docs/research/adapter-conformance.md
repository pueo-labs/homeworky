# Adapter Conformance Notes (Wave 2)

Verified against locally installed binaries on 2026-12-07 (Pacific time). Any flag that came from docs and failed or differed on the real binary is recorded here and reflected in `src/routes.rs` and `src/retonr.rs`.

## 1. Loopback OpenAI-Compatible Route (`local-openai`)

- Verified live against Ollama at `http://127.0.0.1:11434`.
- `GET /v1/models` returns `{"object":"list","data":[{"id":"..."}, ...]}`.
- `POST /v1/chat/completions` accepts `model`, `messages`, `temperature`, `stream: false`, optional `max_tokens`, and optional `response_format` (`json_schema`).
- `src/http.rs` strictly enforces loopback-only hosts (`127.0.0.1`, `::1`, `localhost`), timeouts, and a 16 MiB response cap with zero external crates.

## 2. Retonr CLI (`retonr`)

- Pinned installed version: `retonr 0.1.0`, commit `6bc5a7fbfe7906ee0b00a8f1957792f6bcc7e4f2`, snapshot `snapshot-2026-10-20.2`.
- `retonr -f json version` -> exit `0`, returns `schema_version`, `command`, `status: "ok"`, `result.{product, product_version, commit, snapshot, local_only}`.
- `retonr -f json inspect <file>` -> exit `0`, returns `result.{encoding, digest, controls, derivative, provenance_notice, statistical_watermark_notice}`.
- `retonr -f json lint <file>` -> exit `0` (or `3` with `--fail-on-findings`), returns `result.{status, findings_count, findings[]}`.
- `retonr -f json rewrite <file> -o <out>` -> exit `3` when no qualified local runtime artifact is installed, emitting the JSON error envelope on **stderr** (not stdout):
  `{"schema_version":1,"command":"rewrite","status":"error","error":{"category":"policy","code":"policy_refusal","retryable":false,"reason":"no_qualified_artifact"}}`.
- **Doc discrepancies fixed:**
  - Earlier sketches mentioned `retonr rewrite --profile NAME`. In `retonr 0.1.0`, `rewrite` does not accept `--profile`; it accepts `-o <PATH>`, `--artifact-id <ID>`, and `--protect <TERM>`.
  - Error JSON envelopes from `retonr rewrite` are emitted on `stderr`, so `src/retonr.rs` checks `stdout` and falls back to `stderr` for policy refusal envelopes.

## 3. Subscription CLI Harnesses (Opt-In Only, Off by Default)

- **Codex CLI (`codex`)**: verified `codex exec --json --ephemeral --sandbox read-only [-m <MODEL>]`, prompt passed via stdin.
- **Claude Code (`claude`)**: verified `claude -p --output-format json --no-session-persistence --tools "" [--model <MODEL>]`, child environment sets `DISABLE_TELEMETRY=1`.
- **Grok Build (`grok`)**: verified `grok -p <PROMPT> --output-format json --tools "" --disable-web-search [-m <MODEL>]`.
  - **Doc discrepancy fixed:** Earlier docs listed `--no-auto-update` for `grok`. The installed binary does not expose `--no-auto-update` (`update` is a subcommand instead). `src/routes.rs` omits `--no-auto-update`.
- **Gemini CLI (`gemini`)**: not installed on the verification host (tested as absent). Documented flags: `gemini -p <PROMPT> --output-format json [--model <MODEL>]`. `homeworky` reads `~/.gemini/settings.json` read-only to report telemetry state and never edits it.
