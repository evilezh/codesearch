---
name: codesearch-installer
description: Install and bootstrap the Codesearch service (local-first code indexing + semantic search) including Qdrant setup, optional Ollama or OpenAI embedding configuration, first-run config generation, and verification. Use when a user asks to spin up Codesearch from a cloned repo, connect to Qdrant, configure embeddings/reranker, or run a dry-run setup plan.
---

# Codesearch Installer

## Overview

Guide the user through a clean Codesearch bring-up: Qdrant, embeddings, config generation, and validation. Support dry-run mode (plan only, no commands).

## Workflow Decision Tree

1) Ask for dry-run vs execute.
2) Auto-detect OS + shell + CPU architecture; ask only if unclear.
3) Ask for Qdrant: existing URL or start local (Docker vs native).
4) Ask for Embeddings: OpenAI vs Ollama (or both).
5) Ask for Codesearch bind host/port and config path override.
6) Ask for API key handling (env var, per-run export, or wrapper script/service).

## Step 1: Collect Inputs

Ask these in order (skip OS/arch if auto-detected):
- Dry-run only, or should I run commands?
- OS + shell + arch (only if unclear)?
- Qdrant: provide URL or start local? (Docker/native)
- Embeddings: OpenAI key, or Ollama local? (URL if remote)
- Any custom bind/port for Codesearch? (defaults 127.0.0.1:3300)
- How should API keys be provided? (shell env, system env, or wrapper script)

## Step 2: Qdrant

If user provides URL, verify it (health/collections).

If Docker:
- Linux/macOS:
  - `docker run -d --name qdrant -p 6333:6333 -v ~/.qdrant/data:/qdrant/storage qdrant/qdrant`
- Windows PowerShell:
  - `docker run -d --name qdrant -p 6333:6333 -v "$env:USERPROFILE\.qdrant\data:/qdrant/storage" qdrant/qdrant`

Verify (use user-specified port if different):
- `curl http://localhost:6333/collections` (or open in browser)

If native: ask user to install Qdrant and start it, then verify the URL.

## Step 3: Embeddings

### OpenAI
Ask for API key. Provide options:
- Per-run: `OPENAI_API_KEY=... ./codesearch`
- Shell env (Windows): `$env:OPENAI_API_KEY="..."`
- Shell env (macOS/Linux): `export OPENAI_API_KEY="..."`
- System env (persistent): add to profile or system env then restart shell.

Default embedder is `text-embedding-3-large` (dimension 3072).

### Ollama
Ask for URL (default `http://localhost:11434`).
If local:
- Start server: `ollama serve`
- Pull a model for embeddings (example): `ollama pull nomic-embed-text`

Recommended Ollama embedding models:
- `nomic-embed-text`
- `mxbai-embed-large`

If using Ollama for embeddings, update config to add an embedder profile that points to `ollama-local`.

### Reranker models (if enabled)
If OpenAI:
- Fast: `gpt-5.1-codex-mini`
- Strong: `gpt-5.2-codex`
If Ollama:
- Code rerank example: `qwen2.5-coder:7b`

## Step 4: First Run (generate config)

Start Codesearch once so it writes the default config:
- `~/.codesearch/config.yaml` (or `CODESEARCH_CONFIG` if set)

Do not ask the user to edit the file manually. Prefer the UI/API configuration steps below. The file location is only for reference.

## Step 5: Install and Start Codesearch

Do not build locally. Download the correct release artifact from GitHub based on OS/arch, then run:

Artifact names (from the release workflow):
- Windows x86_64: `codesearch-x86_64-pc-windows-msvc.exe`
- Linux x86_64: `codesearch-x86_64-unknown-linux-gnu`
- Linux arm64: `codesearch-aarch64-unknown-linux-gnu`
- macOS arm64: `codesearch-aarch64-apple-darwin`

Run examples:
- Windows: `codesearch-x86_64-pc-windows-msvc.exe --console --host 127.0.0.1 --port 3300`
- macOS/Linux: `./codesearch-<target> --host 127.0.0.1 --port 3300`

If `--host`/`--port` are provided, Codesearch updates the config file to use those defaults.

Verify:
- UI: `http://127.0.0.1:3300/`
- Health: `http://127.0.0.1:3300/health`

## Step 6: Post-Start Configuration (API or UI)

Once the server is running, finish setup using either UI or API.

UI:
- Open `http://127.0.0.1:3300/configuration`
- Set providers, embedders, rerankers, defaults
- Set Qdrant URL/collection and use the Test / Test & Connect buttons

API examples (use correct host/port):

### 6.1 Configure providers/embedders/rerankers/defaults

POST `http://127.0.0.1:3300/api/config`

```json
{
  "providers": [
    {
      "name": "openai-main",
      "type": "openai",
      "base_url": "https://api.openai.com",
      "api_key_env": "OPENAI_API_KEY"
    },
    {
      "name": "ollama-local",
      "type": "ollama",
      "base_url": "http://localhost:11434"
    }
  ],
  "embedders": [
    {
      "name": "embed-openai-large",
      "provider": "openai-main",
      "model": "text-embedding-3-large",
      "dimension": 3072,
      "batch_size": 2048,
      "batch_max_tokens": 300000,
      "max_concurrency": 20
    },
    {
      "name": "embed-ollama",
      "provider": "ollama-local",
      "model": "nomic-embed-text",
      "dimension": 768
    }
  ],
  "rerankers": [
    {
      "name": "rerank-openai-fast",
      "provider": "openai-main",
      "model": "gpt-5.1-codex-mini"
    },
    {
      "name": "rerank-openai-strong",
      "provider": "openai-main",
      "model": "gpt-5.2-codex"
    },
    {
      "name": "rerank-ollama-code",
      "provider": "ollama-local",
      "model": "qwen2.5-coder:7b"
    }
  ],
  "defaults": {
    "embedder": "embed-openai-large",
    "reranker_enabled": true,
    "reranker_use_top10": true,
    "reranker_primary": "rerank-openai-fast",
    "reranker_secondary": "rerank-openai-strong",
    "reranker_primary_k": 50,
    "reranker_secondary_k": 10
  },
  "chunker": {
    "max_tokens": 2048,
    "overlap_tokens": 200
  },
  "qdrant": {
    "url": "http://localhost:6333",
    "collection": "codesearch"
  }
}
```

### 6.2 Verify Qdrant connectivity

POST `http://127.0.0.1:3300/api/qdrant/test`

```json
{ "connect": true }
```

### 6.3 Tune embedder settings

POST `http://127.0.0.1:3300/api/settings/embedder`

```json
{
  "profile": "embed-openai-large",
  "batch_size": 1024,
  "batch_max_tokens": 250000,
  "max_concurrency": 10
}
```

After config changes, reindex as needed.

## Step 7: First Index

Add a project via UI or CLI:
- `codesearch project add --name <name> --path <path>`
- Or use UI "Add Project".

## Step 8: MCP Client Configuration Examples

### Codex CLI

Add to `~/.codex/config.toml` or project `.codex/config.toml`:

```toml
[mcp_servers.codesearch]
command = "npx.cmd"
args = ["-y", "mcp-remote", "http://localhost:3300/sse"]
```

### Claude Code

Use the Claude CLI:

```
claude mcp add --transport http codesearch http://localhost:3300/sse
claude mcp list
```

## Dry-Run Mode

If dry-run, do not execute commands. Instead, outline:
1) Qdrant command (with correct port/path)
2) Env var strategy for API keys
3) Codesearch download + run
4) Verification URLs
5) Optional API payloads

## Troubleshooting

- Qdrant unreachable -> check Docker running, URL, firewall.
- Embeddings errors -> verify API key or Ollama URL/model.
- Port conflicts -> change `server.port` in config.
