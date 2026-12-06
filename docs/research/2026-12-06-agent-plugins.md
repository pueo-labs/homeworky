# Agent plugins, local-first architecture, refusal risk, and GUI toolkit for homeworky

Read-only research, written 2026-12-06 (Pacific time), about 8:00 AM PT, grounded on main at `9df15b1`. Folded into this repository the same day against `048308a`. Machine descriptions were generalized; no private account or household details are included.

Tags: [P] primary doc or vendor page read this session. [M] measured live by me this session (GitHub or crates.io API, local file read). [S] secondary (aggregator, blog, third-party benchmark). [J] my judgment. [U] not verified.
Primary sources dated before 2026 are flagged where they matter.

## 0. Grounding brief (repo-grounding-before-proposals)

Project: pueo-labs/homeworky @ 9df15b1 (main, committed 2026-12-06 07:43 AM PT), read 2026-12-06 via gh. [M]
- Own words: "Local-first. Everything runs on your machine, and your text goes only to the routes you choose." (README, Principles). "One engine, several surfaces. The skill, plugin or MCP server, and local app all call the same pipeline." (README)
- Surfaces plan: skill = thin wrapper over CLI; MCP "stdio first, then a loopback transport if needed"; local app = CLI, then TUI, then GUI (docs/architecture.md "Surfaces"). Build order is open question 12: CLI, skill (Wave 8), MCP/plugin (Wave 9), TUI/GUI (Wave 10).
- Routes: Codex CLI, Claude Code, Gemini CLI, Grok Build, OpenRouter, direct API key, Ollama, llama.cpp server (architecture "Detection" table). Local is two rows of eight; "the planner prefers local routes when the user marks a job private".
- Skill research (docs/research/2026-12-05-skill-packaging.md) covers agentskills.io only. No mention of Agent Plugins, MCP revision, elicitation or Tasks anywhere in the repo (grep, [M]).
- Non-goals: no hosted service, no telemetry, no detector claims, no watermark removal (docs/non-goals.md, open question 3).
- Not read: src/ beyond the stage names, retonr repo, devvy. No AGENTS.md exists yet.

## 1. What "agent plugins" are in Dec 2026

Short answer: a plugin is a directory that bundles Agent Skills and MCP servers (plus vendor-only extras). As of Aug 2026 there is an open portable format for the shared part.

### 1.1 Agent Skills (agentskills.io) [P]
- Dir with `SKILL.md`; optional `scripts/`, `references/`, `assets/`.
- Frontmatter: `name` (<=64, lowercase/digits/hyphens, no `--`, must match dir), `description` (<=1024, say what and when), optional `license`, `compatibility` (<=500), `metadata` (string map), experimental `allowed-tools`.
- Progressive disclosure: metadata ~100 tokens at startup; body "< 5000 tokens recommended", "under 500 lines"; resources on demand; references one level deep. Validate with `skills-ref validate`.
- Vendor extensions: Claude Code adds `when_to_use`, `disable-model-invocation`, `context: fork`, `model`, `paths`, hooks etc.; outside Claude Code only the spec fields are portable, and claude.ai rejects unknown keys (error text lists allowed: allowed-tools, compatibility, description, license, metadata, name). [P code.claude.com/docs/en/skills]
- Codex: same format, plus optional `agents/openai.yaml` (`policy.allow_implicit_invocation`, UI metadata, tool deps). Initial skill list budget is 2% of context or 8,000 chars, so descriptions get shortened: "Front-load the key use case and trigger words". Repo skills scan `.agents/skills`. [P developers.openai.com/codex/skills]

### 1.2 Agent Plugins 1.0.0 (agent-plugins.org, published Aug 6 2026) [P agent-plugins.org; Vercel blog 2026-08-06]
- Root `plugin.json` (min: `$schema` + `name`), `skills/<name>/SKILL.md`, root `mcp.json` (stdio, Streamable HTTP, legacy SSE), vendor extension namespaces (`extensions.com.openai`, folder `com.example.client/`). Hooks, commands, agents, rules, LSP are deliberately left to vendors in 1.0.0. TSC includes Amazon, Cursor, Microsoft, OpenAI, Vercel.
- Codex: portable root `plugin.json` + `mcp.json` supported; old `.codex-plugin/plugin.json` still loads; OpenAI's scaffold still generates the legacy layout. [P developers.openai.com/codex/plugins/build]
- Cursor (page now titled with Grok Build): loads spec-conformant plugins; does not expand `${PLUGIN_ROOT}`/`${PLUGIN_DATA}`, use `${CURSOR_PLUGIN_ROOT}` in `mcp.json`; native `.cursor-plugin/plugin.json` adds rules/agents/commands/hooks. [P cursor.com/docs/plugins]
- Claude Code: native format is `.claude-plugin/plugin.json` + `.claude-plugin/marketplace.json`; components skills, commands (merged into skills), agents, hooks, MCP, LSP, output styles, `userConfig` (with `sensitive`). Its plugin reference page has no mention of Agent Plugins (grep, [M]). A `plugins` CLI that translates is reported [S tomrochette.com, flaviocopes.com]. Treat Claude Code as needing its own manifest shim.
- Gemini CLI: `gemini-extension.json` + `mcpServers`, `GEMINI.md` context, `commands/*.toml`, `hooks/hooks.json`, `skills/`, `agents/`, `policies/*.toml`; settings with `sensitive` go to keychain; extension policies cannot auto-allow. No Agent Plugins support stated on the page I read. [P geminicli.com/docs/extensions/reference, updated Nov 25 2026]

Shared: SKILL.md folders and MCP servers. Vendor-specific: manifest path and variables, commands/hooks/agents/rules, marketplaces, invocation policy, install consent.

### 1.3 MCP: current revision is 2026-07-28 [P modelcontextprotocol.io/specification/versioning, /latest/changelog]
- Stateless: no `initialize` handshake, no `Mcp-Session-Id`; every request carries protocol version and client capabilities in `_meta`; mandatory `server/discover`; `resultType` on all results.
- Elicitation survives but is now carried by Multi Round-Trip Requests: server returns `InputRequiredResult`, client retries with `inputResponses`. Form mode and URL mode. Form mode "MUST NOT" request passwords, API keys, tokens or payment credentials; names/emails are allowed at server discretion. [P /client/elicitation]
- Sampling, Roots, Logging are Deprecated; use own provider integration, stderr logging. HTTP+SSE deprecated; Streamable HTTP is the remote transport. DCR deprecated for Client ID Metadata Documents.
- Tools: `outputSchema`/`structuredContent` loosened to any JSON Schema 2020-12; deterministic tool order SHOULD; `ttlMs`/`cacheScope` on list results; "there SHOULD always be a human in the loop" for tool calls. [P /server/tools]
- Extensions (opt-in): Tasks (`io.modelcontextprotocol/tasks`: `tasks/get`, `tasks/update`, `input_required`, durable handle), Skills over MCP (`io.modelcontextprotocol/skills`, SEP-2640 Final, `skills/list`/`skills/get`, `skill://` URIs, hosts treat skill content as untrusted and gate `allowed-tools`), MCP Apps (inline interactive UI; not relevant to a CLI-first tool). [P modelcontextprotocol.io/extensions/*]
- Rust SDK: Tier 1; rmcp 3.12.1 released 2026-12-02, with MRTR, discover, and Skills extension support in its release notes. [P modelcontextprotocol.io/docs/2026-07-28/sdk; M github releases]
- Claude Code client: connects on 2026-07-28; MCP tasks need v2.1.304+; stdio server's tasks stop when Claude Code exits; in `claude -p` runs a task that asks for input is cancelled without elicitation; elicitation dialogs and `Elicitation` hooks exist interactively. [P code.claude.com/docs/en/mcp]

## 2. Is homeworky basically an agent plugin?

No, not by itself. The plugin/skill/MCP layers are packaging and distribution surfaces for an engine. homeworky's engine (a nine-stage, resumable, quota-planned pipeline with its own routes) is a standalone program that can be wrapped by those formats. The plan already says this. A plugin that merely contained a SKILL.md would hand the pipeline to the host's model and policy, which is the opposite of the standalone goal. [J]

### Where homeworky already follows best practice
- One engine, thin skill, thin MCP; no logic in wrappers (README, architecture). Matches Agent Plugins' "small interoperability floor" and Skills guidance of "prefer instructions over scripts unless you need deterministic behavior" (Codex docs). [P]
- Job folder with resumable stages and receipts is the right shape for hosts whose process dies (Claude Code stdio tasks end at exit). [J]
- Bounded default tool grant, no credential access (Wave 9). Fits MCP security guidance. [P]
- Skill spec facts in docs/research/2026-12-05-skill-packaging.md match agentskills.io today (checked field by field, [M]).

### Gaps and best-practice changes (each with source)
1. **Name Agent Plugins 1.0.0 as the packaging target.** Ship one `homeworky-plugin/` with root `plugin.json`, `skills/homeworky/SKILL.md`, `mcp.json`; add tiny shims only where a vendor differs (`.claude-plugin/plugin.json`, `${CURSOR_PLUGIN_ROOT}` in mcp.json, optional `agents/openai.yaml`). Today's docs say "plugin" generically. Sources: agent-plugins.org; developers.openai.com/codex/plugins/build; cursor.com/docs/plugins; code.claude.com/docs/en/plugins-reference. [P]
2. **Pin MCP to 2026-07-28 and fix the transport wording.** Wave 9 says "stdio first, then a loopback transport"; the spec's remote transport is Streamable HTTP, sessions are gone, and `server/discover` is mandatory. Do not rely on sampling or roots (deprecated); log to stderr. Source: /specification/latest/changelog. [P]
3. **Map the open-questions step to MRTR elicitation, with a non-interactive fallback.** Use form-mode elicitation only for non-secret gaps (due date, rubric choice, level override); never for credentials (spec MUST NOT). Because `claude -p` cancels a task that elicits, and many hosts lack elicitation, also write `questions.json` to the job folder, return an `input_required`-style status, and resume via `homeworky answer <job> answers.json` (the CLI uses the same file). Sources: /client/elicitation; code.claude.com/docs/en/mcp. [P]
4. **Design MCP tools as stateless job verbs over the job folder:** `plan` (read-only), `start`, `status`, `answer`, `resume`, `receipt`, each with `outputSchema`. Treat the Tasks extension as an optional enhancement, not the mechanism, since stdio tasks die with the host. Sources: extensions/tasks; claude MCP docs; tools spec. [P] [J on design]
5. **Skill hygiene beyond "validate in Wave 8":** keep only spec frontmatter (portable), body under 500 lines and about 5k tokens, references one level deep, trigger words first in `description` (Codex shortens descriptions), `compatibility: requires homeworky binary on PATH`, and do not depend on `allowed-tools` (experimental; hosts require per-skill approval). Run `skills-ref validate` in CI from Wave 1 so it cannot rot. Sources: agentskills.io/specification; Codex skills docs; ext-skills security text. [P]
6. **Serve the same skill over MCP (Skills extension) from the one binary** so install is one step on hosts that support it; rmcp has Skills support. Optional, Wave 9. Source: extensions/skills; rmcp releases. [P/M]
7. **Make local the guaranteed path in the docs and tests.** Collapse "Ollama" and "llama.cpp" rows into one `openai-compat` loopback route (llama-server, Ollama, vLLM, LM Studio, mistral.rs all expose OpenAI-style endpoints), and add an acceptance test: a fixture job completes with only a local endpoint and no other network. Use JSON-schema-constrained output for `requirements.json`/`qa-report.json`. Sources: llama.cpp tools/server README (OpenAI chat completions, responses, embeddings, schema-constrained JSON); Ollama v0.40.16/0.40.20 notes (`/v1/responses`, OpenAI-compatible endpoints); mistral.rs v0.9.2 (`/v1/responses`). [P/M]
8. **Say what is unknown about hosted routes' policy.** Open question 10 covers fan-out; add the policy quotes in section 4 to docs/research, and record host + model per call in the receipt so a refusal or enforcement event is traceable. [J]

## 3. Standalone local architecture

### Facts (all as of 2026-12-06)
- llama.cpp: latest build b13032, 2026-12-06 15:24 UTC (7:24 AM PT); server offers OpenAI chat/completions/responses/embeddings, Anthropic Messages, reranking, JSON-schema output, tool use, speculative decoding. Release assets include Vulkan, ROCm 10.0, Metal. [M/P]
- Ollama: v0.40.21 (2026-12-03 PT/Dec 4 UTC) adds Qwen4-35B-A3B; v0.40.22-rc0 2026-12-05. [P releases page]
- A 192GB unified-memory desktop (vendor measurements for a Ryzen AI Max+ PRO 495 / 192GB LPDDR5X system, Framework blog 2026-09-30): same software stack as Strix Halo (llama.cpp, vLLM, LM Studio, Ollama, Lemonade), about 7% more bandwidth (256 to ~273 GB/s), DeepSeek V4.1 Flash Q2 (163GB) near 14 tok/s at 2K context, two models resident possible. [P frame.work/blog]. Third-party bench (Petronella, Nov 2026): Qwen3.8 Flash Next ~90 tok/s code / 69 prose on one engine, 192GB buys capacity not speed. [S]
- A 64GB unified-memory workstation: no measurement for that exact config was found. llama.cpp b13030 (Dec 6) added native F8 on Metal, measured on a 256GB M5 Ultra by the contributor. [P] No 64GB claim made. [U]

### Models released or updated in the last 30 days (since Nov 6) that fit the plan
| Model | Date | Size | License | Notes | Evidence |
|---|---|---|---|---|---|
| Qwen4-35B-A3B | 2026-12-04 | ~35B + 20.5B PLE (~56B total), 3.8B active, 1M ctx | Apache-2.0 [M HF API] | day-0 llama.cpp/vLLM/MLX/GGUF; Ollama 0.40.21 supports it; reasoning_effort levels | [P] HF blog + model card; self-reported benchmarks |
| Sarvam-105B-1711 | created 2026-11-15, updated 11-23 | 105B MoE, 10.3B active | Apache-2.0 [M] | WritingBench 86.5 (self-run, Qwen critic), IFEval 96.5; card documents vLLM on NVIDIA; no llama.cpp/AMD recipe [U] | [P] model card, vendor-reported |
| Ling-3.2-air | 2026-11-23 | 124B, 5.5B active | MIT [M] | card recipes use SGLang on 4x141GB GPUs; ~78GB community NVFP4 reported [S GPUwerk]; local AMD path [U] | [P]/[S] |
| Inkling 2 Mini | HF 2026-11-17, updated 11-30 | 26.4B, 3.4B active (Ollama says 5.4B active; sources conflict) | Apache-2.0 [M] | in Ollama; ~20GB on Apple silicon | [P] Ollama notes/[S] |

Conflict noted: Inkling 2 Mini active parameters differ between GPUwerk (3.4B) and Ollama notes (5.4B). Not resolved.

No independent primary source ranks open models for long-form writing. The official WritingBench board has not scored models released after Nov 2025 [S benchmarkalmanac.com], and the new numbers above are lab self-reports. So do not hard-code a "best writer". Pick by homeworky's own Wave 8 blind eval. [J]

Practical shortlist to evaluate, not endorse: Qwen4-35B-A3B (fastest, GGUF exists, fits both a 64GB and a 192GB class of machine; ~31GB at 4.5 bits is an estimate [estimate: 56B x 4.5 / 8]), plus one different-family judge for the QA stage (Sarvam-105B-1711 or Ling-3.2-air) on a 192GB unified-memory desktop, subject to a working AMD/GGUF build. Writer and judge being different families matches the repo's own rule that judges run on a route that did not write. [J]

### Recommended architecture (few lines)
- Core: Rust lib + CLI, zero or near-zero deps, owns job folder, planner, receipts. Pipeline never imports a harness.
- Routes: `local-openai` (loopback llama-server or Ollama/vLLM; optionally spawns a user-installed `llama-server` as a child) is tier 0 and the only route required for CI e2e; `openrouter`; `cli-harness` adapters (Codex, Claude Code, Gemini, Grok Build) opt-in per vendor.
- Calls: plain HTTP/1.1 to loopback with a small std-only client (no TLS needed on 127.0.0.1); TLS routes (OpenRouter) behind a feature in a separate crate so the core stays dep-free. Rust-native in-process inference (mistral.rs v0.9.5 Oct 19, candle-based) is possible but adds a very large dependency tree and trails llama.cpp on new architectures (Qwen4 day-0 was llama.cpp/vLLM/MLX) so keep it out of core. [J]
- Retrieval: user-supplied sources first; URL fetch only on opt-in; optional local SearXNG on loopback [S]; embeddings via the local server's `/v1/embeddings` (EmbeddingGemma 2 is in Ollama 0.40.22 notes [P]); BM25 in-process. [J]
- Wrappers: `plugin/` (Agent Plugins layout), `mcp/` (separate crate on rmcp 3.12.x, behind a feature), and the GUI, all talk to the core through the job folder + a stable JSON contract.

## 4. Refusal and enforcement risk (primary quotes)

Takeaway: hosted vendors name this kind of use explicitly, and enforcement is on the account, not just the output. So hosted harnesses must be optional adapters; local is the guaranteed path.

- **Anthropic Usage Policy, effective Nov 12 2026** [P anthropic.com/legal/aup], under "Do Not Engage in Fraudulent, Abusive, or Predatory Practices": "Plagiarize or submit AI-assisted work without proper permission or attribution". Same section: "Engage in actions or behaviors that circumvent the guardrails or terms of other platforms or services". Enforcement: "we may warn you or throttle, limit, suspend, or terminate your access", and "real-time safeguards that may block or limit certain outputs, but encountering a block does not by itself indicate a violation". Also "Resell, proxy, or otherwise provide access to Claude through unauthorized means, including services that route requests through consumer subscriptions".
- **Claude Code legal and compliance** [P code.claude.com/docs/en/legal-and-compliance]: "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK." "Developers building products or services that interact with Claude's capabilities ... should use API key authentication". "developers may not collect, store, or intermediate Claude.ai credentials or session tokens". It also says an end user may sign in to the unmodified Claude Code binary with their own subscription. homeworky's rule (official unmodified CLI, never touch tokens) matches the permitted lane, but mass fan-out is not "ordinary, individual usage". Whether a local orchestrator driving `claude -p` in bulk counts is unresolved. [J/U]
- **OpenAI Usage Policies, effective Nov 20 2026** [P openai.com/policies/usage-policies]: services may not be used "to interfere with their ability to get an education ... including any use for: academic dishonesty". (Changelog: updated 2026-10-21.)
- **Google Generative AI Prohibited Use Policy** [P policies.google.com/terms/generative-ai/use-policy]: in force text is dated Dec 17 2024 (not a 2026 document), says "Misrepresenting the provenance of generated content by claiming it was created solely by a human, in order to deceive." An updated version takes effect Jan 5 2027 and shortens this to "Misrepresenting the provenance of generated content." (the "in order to deceive" qualifier is gone), per Google's preview page. Exceptions are allowed "based on educational, documentary, scientific, or artistic considerations".
- **xAI Acceptable Use Policy (page branded SpaceX Super Intelligence), effective Aug 14 2026** [P x.ai/legal/acceptable-use-policy]: forbids "Stripping, altering or circumventing embedded provenance metadata or watermarks", "Misleading others or not being transparent regarding your use of AI", "Accessing the Services through unauthorized automated or non-human means".

Design implications [J]:
1. Hosted harness routes are optional adapters, off by default for assignment-class jobs, enabled per vendor with the vendor's policy lines shown once. Local and OpenRouter-with-own-key are the default tiers. OpenRouter's own terms and the upstream providers' policies were not read. [U]
2. A refusal or block is a terminal, logged outcome in `receipt.json`. No automatic re-route to another vendor or local model after a refusal, and no prompt rewriting to avoid classifiers. That would be circumventing safeguards, which Anthropic, xAI and Google each name. The user can pick a different route themselves.
3. Never claim watermark removal, detector evasion or "won't seem AI-made". This matches README and open question 3; keep it, and add the xAI/Anthropic quotes as the reason.
4. Account risk is real: enforcement can hit the user's primary subscriptions. Keep assignment-class jobs off the user's primary subscription accounts unless they opt in knowingly.
5. Local models have no vendor policy, but school, employer and law rules still apply. The README's responsibility note stays.

## 5. Native desktop GUI toolkit (added on request)

Requirement: CLI plus native desktop app on Windows, macOS, Linux; no Electron or webview; local models, OpenRouter and subscription CLIs; retro phosphor themes next to great light and dark; exceptional quality; few dependencies. GUI is Wave 10 in ROADMAP.md, so this decision is not urgent. [M repo]

All version/date values below are from GitHub or crates.io APIs read 2026-12-06 [M] unless stated.

| | iced | Slint | GPUI (Zed) | egui | Dioxus native (Blitz) |
|---|---|---|---|---|---|
| Latest release | 0.14.0, 2025-12-07 (12 months old; master active, last commit 2026-12-05) | 1.19.1, 2026-11-24 (1.19.0 on 11-16, 1.18.1 on 9-21: roughly monthly) | gpui 0.2.2, 2025-10-22 (no crates.io release since; issues #66275/#67338 asked for one, closed); main moves; gpui-component 0.12.0, 2026-11-30 | 0.38.0, 2026-12-01 (about every 6 to 8 weeks) | dioxus-native 0.8.0-alpha.4, 2026-11-27; blitz-dom 0.3.0-beta.6; last stable dioxus-native 0.7.10 |
| License | MIT | GPL-3.0, or Royalty-free 2.0, or paid commercial (see below) | Apache-2.0 (crates.io metadata). Zed's own `ui` crates are GPL and unpublished [S] | MIT OR Apache-2.0 | Apache-2.0 OR MIT (Blitz README) |
| Accessibility (AccessKit) | None in released iced. Issue #552 "Implement accessibility support" open since 2020, last activity 2026-02-04; #809 doc request open. No accesskit feature in Cargo.toml. [M] | Yes: AccessKit on by default in the winit backend, Windows/macOS/Linux; text input contents and selection exposed since 1.18 (2026-09-16); 1.19.x fixes. [P changelog, crates.io] | None in 0.2.2. AccessKit merged to gpui main 2026-05-27 (plumbing only), Zed itself opted out after nightly panics [S]. gpui-kit README claims AccessKit roles/actions in its components [P vendor claim, untested by me] | Yes: AccessKit on by default in eframe. README text says it "currently implements" Windows and macOS (may be stale, AccessKit has a Unix adapter; Linux unverified) [P] | In progress: many open AccessKit issues updated Nov to Dec 2026 (tree refactor, ARIA, labels) [M]; Blitz README lists it as a goal |
| IME / text input | winit-based; IME support exists with open bugs (#3189 Windows Japanese popup, #3290 preedit slicing, #3525 opt out of platform IME); fcitx5 position bug fixed Apr 2026 [M] | Winit IME; 1.19.1 "Qt: Fixed input methods replacing the wrong text"; rich `TextInput`/`TextEdit` [P] | Real IME via `EntityInputHandler` on mac, Win, X11, Wayland; you implement it per widget; Windows candidate window bug #56149 [S] | Open IME bugs, including a Nov 2026 composition-interruption issue (#8813) and Korean IME web (#9004) [M] | Not verified; text input in Blitz is still early [U] |
| Rich text / documents | `markdown` widget (feature flag), `rich_text` spans, `text_editor` (plain). Good for rendered Markdown; no document layout/pagination [M] | `StyledText` with `@markdown`, links, selectable text and copy (1.19); `TextEdit`; virtualized `ListView`. No page-layout engine [P changelog] | gpui-component ships Markdown and HTML rendering, code editor to 200K lines, data tables, dock layout [P vendor claim] | `RichText` is styled labels; Markdown only via third-party; weak for long documents [J] | Best document model: real HTML/CSS (Stylo + Taffy + Parley); Markdown viewer example [P README] |
| Theming | 20 built-in themes (Light, Dark, Dracula, Nord, Solarized, Gruvbox, Catppuccin x4, Tokyo Night x3, Kanagawa x3, Moonfly, Nightfly, Oxocarbon, Ferra) plus `Theme::custom` from a seed palette and per-widget styles [M]. Easiest route to phosphor green/amber palettes | Styles Fluent, Material, Cupertino, Cosmic, Qt; `Palette` global with `color-scheme`; light/dark follows OS; custom look via your own components or a theme global [P/J] | Semantic themes in gpui-component [P vendor claim] | `Visuals` fully editable, easy phosphor palette, but look is generic [J] | CSS variables and media queries: phosphor themes are trivial in CSS [J] |
| Packaging | No installer tooling of its own; use cargo-dist (v0.34.0, 2026-11-02) or cargo-packager (last release 2025-11-27) [M]. Wayland/X11/DX12/Metal features. | Same external tools; `.slint` files compile into the binary; Slint ships docs for desktop targets [U details] | macOS needs full Xcode for Metal; Windows needs no features; git-dep or `gpui-unofficial` snapshot crates [S] | Same external tools; simplest build | Same; git dependency recommended for latest [P README] |
| Maturity / notable apps | README: "currently experimental software". Halloy, icebreaker (README showcase); libcosmic (MPL-2.0 toolkit based on iced, pushed 2026-12-04) powers COSMIC desktop apps [M/P] | Commercial vendor (SixtyFPS GmbH); desktop, mobile, embedded; ships a Slint "agent skill" in the crate (1.19.1) [P]; notable third-party desktop apps not verified [U] | Zed editor; Longbridge Pro built on gpui-component [P vendor claim]; Kalem chose gpui for an editor (Sep 2026) [S] | Rerun Viewer (README); 32.7k GitHub stars, 35M crate downloads | Pre-1.0, "beta" per README; no major shipped app verified [U] |

### Slint license terms [P slint.dev/terms-and-conditions, Slint README]
You may use Slint under any of: (1) Royalty-free License v2.0 for proprietary desktop, mobile or web apps; (2) GPL-3.0 for open source; (3) paid commercial license (also needed for embedded). Royalty-free conditions: free of charge, but you must "Display the `AboutSlint` widget in an 'About' screen or dialog that is accessible from the top level menu" (or splash screen if none) **or** "Display the Slint attribution badge on a public webpage, preferably where the binaries of your Application can be downloaded"; no embedded use; you may not distribute an Application that exposes Slint's APIs; license notices must be kept; Slint cannot be distributed alone. The GPL option would make a distributed binary GPL-3.0, which does not match homeworky's Apache-2.0 license, so Apache-2.0 + Slint would rely on the royalty-free license and its attribution term. Not legal advice. [J on interaction]

### Verdict on iced: not confirmed. My recommendation is Slint first, iced second, decide by a spike
Reasons [J, grounded in the table]:
- **Accessibility is the biggest gap.** iced has no accessibility support in any release and the tracking issue has been open since 2020. Slint and egui ship AccessKit today; Slint also exposes text-input contents and selection (1.18). For a text-heavy app that aims to be exceptional, a toolkit with no screen-reader path is a hard limit. I did not test any screen reader (NVDA, VoiceOver, Orca); claims come from docs and changelogs.
- **iced's release story is weak:** last tag is 12 months old and the README says "experimental". Pinning a git revision is possible but breaks "current versions" hygiene.
- **Where iced wins:** pure Rust, MIT, simplest licensing, the best built-in theme system for phosphor palettes, strong text-editing widgets, a real showcase (Halloy, COSMIC via libcosmic).
- **Where Slint wins:** monthly releases, AccessKit by default on all three desktops, StyledText/Markdown with selection, declarative `.slint` UI that separates design from engine (fits "thin wrapper"), commercial maintainer. **Costs:** attribution term, a DSL besides Rust, a license owner that can change terms for future versions (the license says it applies to versions made available to you), and phosphor-style CRT effects (glow, scanlines) unverified. [U]
- **GPUI** is the strongest on paper for rich content (gpui-kit) but is pre-1.0, its crates.io release is stale, accessibility lives only on main, and the best components come from one third party. Watch, do not pick. **egui** is mature and accessible but weak for document-style text and generic-looking. **Dioxus native/Blitz** has the best document and CSS-theming story and no webview (own renderer), but is beta with accessibility unfinished; revisit mid-2027.
- Tauri stays ruled out (webview). No webview or Electron.

Spike to decide before Wave 10 (about 2 days each, same spec): intake form + framing-brief viewer (Markdown with selection) + job list + one phosphor theme and one light/dark default + screen-reader pass on Windows (NVDA), macOS (VoiceOver), Linux (Orca) + IME check with Japanese and Korean + release build size and `cargo tree` count. Keep the GUI behind the job-folder/JSON contract so the toolkit is swappable. Dependency counts were not measured because disk is low.

## 6. Open questions, with recommended answers
1. Make local the guaranteed path, with a local-only CI acceptance test, and treat harnesses as optional adapters? Recommend yes.
2. Subscription CLI routes off by default for assignment-class jobs, opt-in per vendor with the policy lines shown once; recommend yes, default tiers local then OpenRouter with the user's own key. (Read OpenRouter's terms first.)
3. No automatic reroute after a hosted refusal, no prompt disguising? Recommend yes (policy and trust reasons above).
4. MCP crate on rmcp 3.12.x behind a feature, in a separate crate so the core stays dependency-free, versus a hand-rolled stdio JSON-RPC server? Recommend rmcp in a separate crate: the spec is now stateless with MRTR, Tasks and Skills extensions, which is a lot to hand-roll correctly.
5. Ship `plugin.json` + `skills/` + `mcp.json` (Agent Plugins 1.0.0) plus a Claude Code shim? Recommend yes, in Wave 9; run `skills-ref validate` from Wave 1.
6. GUI: run the Slint-vs-iced spike (not decide today)? Recommend yes. Is the Slint royalty-free attribution (AboutSlint or website badge) acceptable? If not, iced becomes first pick and accessibility is accepted as a known gap or solved later.
7. Model picks: let the Wave 8 blind eval choose; first candidates Qwen4-35B-A3B plus a different-family judge. Recommend yes.

## 7. Not verified / limits
- No screen reader, IME or packaging test was run on any toolkit. No model was downloaded. No `cargo tree` counts.
- gpui AccessKit status on main comes from third-party reports (GoldStrikeArch survey, Kalem book) plus gpui README listing an Accessibility topic.
- Aggregator sites (GPUwerk, benchmarkalmanac, Petronella, flaviocopes) are [S]; model cards are vendor claims.
- Google's in-force policy text is from 2024; only the Jan 5 2027 preview is 2026-dated.
- Cursor's docs page now speaks of "Grok Build"; I report it as published.
- Gemini CLI support for Agent Plugins, OpenRouter policy, OpenAI/Google/xAI CLI subscription terms for bulk automation were not read.
