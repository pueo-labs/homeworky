# Platforms, driving them locally, telemetry, and quota

Read 2026-12-05 (Pacific time). Tags are defined in [README](README.md). No CLI was run; flags come from vendor documentation.

## Driving the tools

| Tool | Documented non-interactive use | Source |
| --- | --- | --- |
| Codex CLI | `codex exec "prompt"`; progress to stderr, final message to stdout; `--json` for JSONL events (`thread.started`, `turn.completed`, `turn.failed`, `item.*`, `error`); `--ephemeral` avoids session files; read-only sandbox by default; `--ignore-user-config` skips `config.toml`. `[V]` | developers.openai.com/codex/noninteractive |
| Claude Code | `claude -p "prompt"`; `--output-format`; exit 0 on success, non-zero on failure; `--bare` skips hooks, skills, MCP and CLAUDE.md discovery but "doesn't use your subscription login" and needs `ANTHROPIC_API_KEY`. `[V]` | code.claude.com/docs/en/headless |
| Gemini CLI | `-p`; `--output-format json` returns `response`, `stats`, optional `error`; exit codes 0, 1, 42 (input error), 53 (turn limit). `[V]` | geminicli.com/docs/cli/headless |
| Grok Build | `grok -p`; `--prompt-file`; `--output-format plain, json, streaming-json`; `--tools` allowlist and `--max-turns` for headless; headless mode does not read piped stdin as the prompt; `--no-auto-update`. `[V]` | docs.grok.com/build/cli/headless-scripting and the xai-org/grok-build user guide |
| Ollama | `GET http://localhost:11434/api/tags` lists local models (name, size, digest, quantization). `[V]` | docs.ollama.com/api/tags |
| llama.cpp | `llama-server` exposes `GET /health`, `GET /props`, and OpenAI-compatible chat completions. `[V]` | tools/server/README.md in ggml-org/llama.cpp |
| OpenRouter | `GET /api/v1/key` returns limit, remaining, `effective_budget` with `resets_at`. 402 credit, 403 budget, 429 rate. `X-RateLimit-*` headers come only on some errors, not on successful inference responses; honor `Retry-After`. `[V]` | openrouter.ai/docs/api-reference/limits |

Implication: a subscription Claude Code route cannot use `--bare`. Tools stay off through allowed-tool settings instead. Exact flags are an adapter test in Wave 2. `[E]`

## Credentials and vendor terms

Claude Code's legal page says OAuth sign-in is for subscription purchasers and "designed to support ordinary use of Claude Code and other native Anthropic applications". Developers building products with the Agent SDK "should use API key authentication". Third parties may not "collect, store, or intermediate Claude.ai credentials or session tokens". It also says "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK." `[V]` code.claude.com/docs/en/legal-and-compliance.

Consequences (our judgment):
- homeworky only launches the official binary. It never touches token files.
- A pipeline that fans out dozens of calls on a subscription may exceed "ordinary, individual usage". The default fan-out stays small, and the plan makes the call count visible before it runs. Whether larger fan-out is acceptable is the user's call and the vendor's terms. `[U]` See open questions.
- Other vendors' terms were not read in this pass. `[U]`

## Telemetry controls for child processes

- Claude Code: `DISABLE_TELEMETRY=1` stops usage metrics; `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` stops all non-essential traffic; both also silence the session survey. Exception: the WebFetch tool sends the requested hostname to `api.anthropic.com` for a safety check regardless, unless `skipWebFetchPreflight` is set. `[V]` code.claude.com/docs/en/data-usage.
- Gemini CLI: `privacy.usageStatisticsEnabled` defaults to `true` and is opted out in `settings.json`; `telemetry.enabled` and env `GEMINI_TELEMETRY_ENABLED` control the separate telemetry feature. `[V]` geminicli.com/docs/reference/configuration. A settings-file opt-out means homeworky can only report the state, not set it per call without editing the user's file.
- Codex and Grok: opt-out controls were not read in this pass. Grok documents `--no-auto-update`. `[U]` for the rest.

## Quota signals

| Tool | What is exposed | Tag |
| --- | --- | --- |
| Claude Code | Status-line input has `rate_limits.five_hour` and `rate_limits.seven_day` with `used_percentage` and `resets_at` (Unix seconds), only for Pro, Max and Ultra, only after the first response, each window may be absent. | `[V]` |
| Claude Code, headless | `--output-format json` and `stream-json` do not carry rate-limit utilization; a feature request is open (anthropics/claude-code issue 77018 per the source). | `[S]` terminalblog.com, 2026-07-13, updated 2026-10-15 |
| Claude Code windows | Rolling five-hour window plus weekly limits that reset at a fixed time per account. A verified Ultra account has no five-hour window as of 2026-11-04. | `[S]` wmedia.es |
| Codex | `codex exec --json` can carry `rate_limits.primary` and `secondary` with `used_percent`, `window_minutes` (300 for five-hour, 10080 for weekly) and `resets_at`. Older builds report null. Issue openai/codex#14728 ("emit rate_limits in exec mode JSONL output") is closed. | `[S]` agenttop.dev; issue state `[V]` |
| OpenRouter | Remaining credit and budget by key, with reset. | `[V]` |
| Gemini CLI, Grok Build | No remaining-quota field found in the docs read. | `[U]` |

devvy's own observation (2026-10-08, `docs/research/subscription-route-readiness.md`): one Claude Code login hit its weekly quota with overage rejected, and harness fallback-model chains do not trigger on quota errors. `[V]` (read in the private repo). Plan for quota to be missing, stale, or per-window.

## Planner consequences

- Treat each window as its own meter, with `resets_at`, `observed_at` and a source tag.
- Where a tool exposes nothing, count calls and observed tokens in the local ledger and show the figure as an estimate. `[E]`
- Prefer local and quota-bearing routes for bulk research fan-out, and keep metered routes behind a user cap.
