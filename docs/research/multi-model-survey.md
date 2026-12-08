# Survey of Existing Multi-Model Drafting and Research Tools

Before making any claims of novelty for `homeworky`, this note surveys existing multi-model drafting, research, and agentic workflow tools as of December 2026 and maps where `homeworky` overlaps with them and where it makes distinct product trade-offs.

## Existing categories and tools

### 1. Multi-model chat and routing frontends
- **OpenRouter, LiteLLM, LibreChat, Open WebUI, TypingMind**: Let users call models from many providers, compare two responses side by side, or route by cost/latency.
- **Overlap**: Model-family diversity, OpenAI-compatible HTTP endpoints, local Ollama/LM Studio/vLLM integration.
- **Difference**: These tools are interactive chat canvases, not structured stage-by-stage assignment/brief pipelines with persistent job workspaces (`framing-brief.md`, `requirements.json`, `sources.jsonl`, diff-guarded polish, and separated `output/` vs `work/` retention).

### 2. Multi-agent research and writing frameworks
- **STORM (Stanford) / Co-STORM**: Multi-perspective question generation before outlining, grounded synthesis with citations, and structured article generation. `homeworky`'s Stage 3 multi-perspective pass before locking `outline.md` draws directly on this established idea rather than claiming to invent it.
- **GPT-Researcher, LangGraph / CrewAI / AutoGen / OpenAI Agents SDK**: General orchestration frameworks capable of fan-out research, critic/reviewer loops, and multi-model judging.
- **Overlap**: Planner/researcher/writer/critic decomposition, bounded revision loops, citation tracking.
- **Difference**: General frameworks are Python/TypeScript SDKs aimed at developers building custom workflows; they leave local profile pitching, quota-aware reservation across free local + subscription CLI + capped metered pools, refusal non-rerouting, and non-gating study guides/Quick lessons to the application author.

### 3. Pairwise judging and self-refinement patterns
- **LLM-as-a-Judge (MT-Bench / Chatbot Arena literature), Self-Refine, Constitutional / Rubric Critique**: Position-debiased AB/BA pairwise judging, distinct judge model families, and rubric-guided revision are well-documented techniques in the literature.
- **Difference**: `homeworky` applies these specifically with deterministic guards first (length bounds, heading checks, citation resolution against `sources.jsonl`, polish diff guard blocking fact/quote/citation mutation) and treats rubric ratings strictly as draft-ranking signals, never as predicted grades.

### 4. Study-aid and tutoring tools
- **Khanmigo, NotebookLM, Quizlet / Anki, Readwise**: Generate audio overviews, flashcards, and guided Socratic questions from uploaded documents.
- **Overlap**: Grounded study guides, audio/read-aloud overviews, opt-in quiz generation.
- **Difference**: Most hosted study tools require cloud accounts, upload source documents to vendor servers, or tie progress to streaks and gated flows. `homeworky` keeps the deliverable first and unblocked, keeps Quick lessons and `Quiz me` strictly local, optional, and streak-free, and uses OS-native local TTS first.

## Summary of `homeworky`'s scope (without novelty hype)

`homeworky` does not invent multi-perspective outlining, fan-out research, or position-debiased pairwise judging. Its value is combining those proven building blocks inside one zero-dependency, local-first Rust engine with:
1. Strict privacy and boundary invariants (loopback-first, no token/cookie scraping, no telemetry, explicit opt-in caps, terminal refusal receipts without silent rerouting).
2. Deterministic verification at trust boundaries (intake schema validation, outline checks, citation verification, polish diff guard, Quick lessons linter).
3. Clean separation between prunable `work/<job-id>/` and permanent `output/<job-id>/`, with one engine shared across CLI, Agent Skills, Agent Plugins 1.0, MCP, TUI, and native GUI.
