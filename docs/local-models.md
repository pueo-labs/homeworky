# Running Local $0 Models with homeworky

`homeworky` works 100% locally against any loopback OpenAI-compatible server (`http://127.0.0.1:<port>`, `http://localhost:<port>`, or `http://[::1]:<port>`). Your assignments, readings, profiles, and drafts never leave your machine unless you explicitly opt into a remote route.

## How homeworky picks your local server

Every CLI command, Desktop GUI session, TUI session, and MCP server resolves your local loopback URL in this order:

1. Explicit `--local-url <url>` flag on the CLI (or the **Local Loopback Endpoint** box in Desktop `Routes`)
2. `HOMEWORKY_LOCAL_URL` environment variable
3. `local_endpoint` saved in `<data-dir>/config.json`
4. Default: `http://127.0.0.1:11434` (Ollama)

Run `homeworky routes` at any time to confirm your server is reachable and see detected local models.

---

## 1. Ollama (Windows, macOS, Linux)

Default endpoint: `http://127.0.0.1:11434`

```console
# Pull a strong writer and a distinct-family judge model (recommended)
ollama pull qwen2.5:14b
ollama pull ministral-3:8b

# Or for smaller 8-12 GB laptops:
ollama pull gemma4:e2b
ollama pull ministral-3:8b

# Verify homeworky sees your models:
homeworky routes

# Run a job:
homeworky run my-job --model qwen2.5:14b --judge-model ministral-3:8b
```

**Hardware guide for Ollama:**

| Machine / VRAM | Fast writer | Distinct-family judge | Notes |
| --- | --- | --- | --- |
| 8-12 GB RAM/VRAM laptop | `gemma4:e2b` or `ministral-3:8b` | `qwen2.5:7b` | Great for K-12 worksheets, short essays, and study guides |
| 16 GB VRAM / 24 GB Apple Silicon | `qwen2.5:14b` | `ministral-3:8b` | Crisp multilingual quality (`en`, `fr`, `es`, `de`, `ja`, `ko`) |
| 24 GB VRAM (RTX 4090 / 3090) or 32-64 GB Mac | `devstral-small-2:24b`, `qwen3:30b`, `gemma4:26b`, or `qwen2.5:14b` | `qwen2.5:14b` or `ministral-3:8b` | Fast high-rigor AP/undergrad/graduate/RFC drafts; `<think>` tags stripped cleanly |

Tip for 24 GB GPUs with long-context models (like `ministral-3:8b`, `devstral-small-2:24b`, `gemma4:26b`, or `qwen3:30b`): if your Ollama host sets a very large global `OLLAMA_CONTEXT_LENGTH` (such as `262144`), lower it to `16384` or `32768` so writer and judge models swap cleanly in VRAM without excessive KV-cache allocation.

**Context window and thinking controls (`--num-ctx`, `--think`, `--mode agent`):**
- Ollama defaults to `context_length = 4096` on CPU or low-VRAM hosts (`vram-based default context`). `homeworky` probes Ollama `/api/ps` and `llama.cpp` `/props` automatically and warns if an estimated prompt + output budget exceeds the served context window.
- Hidden thinking is off unless you ask for it. Some models think before they answer, that text counts toward the output limit, and a model can use all of it without writing a word. `homeworky` asks Ollama whether the model thinks and turns it off. On any server, a reply that ends before it says anything is asked for once more, without thinking and with more room. `--think on` lets the model think, and needs more time and a larger context window.
- Pass `--num-ctx 8192` (or `16384` for longer source-backed papers) to ask Ollama for a larger context window.
- Pass `--mode agent` to run the native zero-dependency Rust Pi-style A+ Student agent harness (`--max-turns <n>`, `homeworky workflow <job-id> --session`), or leave the default `--mode auto`, which writes moderate work (up to 1,000 words or 3 pages, no supplied readings) as one direct draft in 2 to 4 calls instead of about 12. `--mode classic` runs every stage.

---

## 2. LM Studio (Windows, macOS, Linux)

Default endpoint: `http://127.0.0.1:1234`

1. Open **LM Studio**, download a GGUF or MLX model (for example `Qwen2.5-14B-Instruct` or `Mistral-Small` / `Gemma-4`), and load it.
2. Open the **Developer** (Local Server) tab and click **Start Server** (or from a terminal: `lms server start --port 1234`).
3. Point `homeworky` at LM Studio once (in Desktop `Routes`, set **Local Loopback Endpoint** to `http://127.0.0.1:1234` and click **Save Settings**, or pass `--local-url` / `HOMEWORKY_LOCAL_URL`):

```console
homeworky routes --local-url http://127.0.0.1:1234
homeworky run my-job --local-url http://127.0.0.1:1234 --model <loaded-model-id>
```

Tip: copy the exact model identifier printed by `homeworky routes --local-url http://127.0.0.1:1234`.

---

## 3. Apple Silicon MLX (`mlx-lm` / `vllm-mlx` on macOS M1/M2/M3/M4)

Default endpoint: `http://127.0.0.1:8080`

Apple Silicon unified memory runs 4-bit and 8-bit MLX models at native Metal bandwidth with low power draw:

```sh
# Install mlx-lm (Python 3.10+ or uv)
pip install -U mlx-lm
# or: uv tool install mlx-lm

# Start the local OpenAI-compatible MLX server on loopback only
mlx_lm.server --model mlx-community/Qwen2.5-14B-Instruct-4bit --host 127.0.0.1 --port 8080
```

For faster batching on newer Macs, `vllm-mlx` also exposes an OpenAI-compatible loopback API on port `8000` or `8080`. Then point `homeworky` at it:

```sh
homeworky routes --local-url http://127.0.0.1:8080
homeworky run my-job --local-url http://127.0.0.1:8080 --model mlx-community/Qwen2.5-14B-Instruct-4bit
```

In Desktop `homeworky-gui`, save `http://127.0.0.1:8080` once in **Routes** -> **Local Loopback Endpoint** and pick your MLX model directly in **New Assignment**.

---

## 4. `llama.cpp` (`llama-server`), vLLM, and `mistral.rs`

Any server implementing `/v1/models` and `/v1/chat/completions` on loopback works out of the box:

- **`llama-server` (`llama.cpp`)**:
  ```sh
  llama-server -m path/to/model.gguf --host 127.0.0.1 --port 8080 --ctx-size 16384
  homeworky run my-job --local-url http://127.0.0.1:8080 --model local
  ```
- **vLLM (Linux / CUDA)**:
  ```sh
  vllm serve Qwen/Qwen2.5-14B-Instruct --host 127.0.0.1 --port 8000
  homeworky run my-job --local-url http://127.0.0.1:8000 --model Qwen/Qwen2.5-14B-Instruct
  ```
- **`mistral.rs` (pure Rust inference)**:
  ```sh
  mistralrs-server --port 1234 --isq Q4K plain -m Qwen/Qwen2.5-14B-Instruct
  homeworky run my-job --local-url http://127.0.0.1:1234 --model Qwen/Qwen2.5-14B-Instruct
  ```

---

## 5. Benchmarking your local models on the 20-assignment library

Once any local server above is running, test your hardware and models `$0` across 20 assignments (Grades K through PhD & Professional across 6 languages):

```console
homeworky eval --suite full-20 --list
homeworky eval --suite full-20 --filter de-de --writer-model qwen2.5:14b --judge-model ministral-3:8b
homeworky eval --suite k-to-phd --writer-model qwen2.5:14b --judge-model ministral-3:8b --out local-eval.md
```

## Security note

`homeworky`'s local adapter strictly allows loopback addresses only (`127.0.0.1`, `localhost`, `::1`), verifies resolved IPs are loopback before connecting, never follows redirects, and never sends API keys to local servers. See [docs/security.md](security.md).
