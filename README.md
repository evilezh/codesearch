# Codesearch

Local-first code indexing and semantic search service with web UI.

## Features

- Index multiple code projects with incremental updates and file watching
- Semantic search with project/path filtering and line-ranged results
- Web UI for configuration, project management, search, and metrics
- MCP server for AI agent integration
- Pluggable embedding providers (OpenAI, Ollama, OpenAI-compatible)
- Honors `.gitignore`/`.ignore` and global Git excludes

## Quick Start

1. Start Qdrant (vector database):
   ```
   docker run -p 6333:6333 qdrant/qdrant
   ```

2. Provide embedding credentials (example: OpenAI):
   ```
   # Windows PowerShell
   $env:OPENAI_API_KEY="..."
   ```
   ```
   # macOS/Linux
   export OPENAI_API_KEY="..."
   ```

3. Run codesearch:
   ```
   codesearch
   ```

4. Open http://localhost:3300 in your browser

## Build

```
cargo build --release
```

Binary: `target/release/codesearch` (or `.exe` on Windows).

The web UI is embedded into the binary. To rebuild the embedded UI:
```
cd ui
pnpm install
pnpm build
pnpm run export
cd ..
cargo build --release
```

## CLI Options

```
codesearch [OPTIONS]

Options:
  --config <PATH>  Path to config.yaml (env: CODESEARCH_CONFIG)
  --host <HOST>    Bind host (overrides config and persists to config file)
  --port <PORT>    Bind port (overrides config and persists to config file)
  --extra-tools    Enable extra MCP tools: configure,status,index (comma-separated)
  --console        Keep console window open on Windows (default: tray mode)
  --help           Print help
  --version        Print version
```

## Configuration

Configuration is managed via the web UI at http://localhost:3300/configuration.

### Requirements

**Required**
- Qdrant reachable at `qdrant.url` (default `http://localhost:6333`)
- At least one embedder profile configured (provider + model + dimension)
- A default embedder set in `defaults.embedder`
 - Embedding provider reachable with required credentials (if applicable)

**Optional**
- Reranker profiles (for LLM re-ranking)
- Project-specific embedder selection
- Non-default server host/port

### Providers

Define embedding provider connections:
- **OpenAI**: Set `API Key Env` to the environment variable holding your API key (default: `OPENAI_API_KEY`)
- **Ollama**: Local inference, no API key needed (default URL: `http://localhost:11434`)
- **OpenAI Compatible**: Any OpenAI-compatible API endpoint

### Embedders

Configure embedding profiles with provider, model, and dimension settings.

### Rerankers (Optional)

Rerankers are optional LLMs used to refine top search results. If enabled, configure one or more reranker profiles and set defaults:
- `defaults.reranker_enabled`
- `defaults.reranker_primary` (and optional `defaults.reranker_secondary`)
- `defaults.reranker_primary_k` / `defaults.reranker_secondary_k`

### Defaults

- **Qdrant**: `http://localhost:6333`, collection `codesearch`
- **Server**: `127.0.0.1:3300`

## HTTP Endpoints

- `/` - Web UI
- `/configuration` - Web UI configuration
- `/sse` - MCP over Server-Sent Events (stateless)
- `/mcp` - MCP over WebSocket (stateful)
- `/health` - Health check
- `/api/*` - REST API for UI

Note: stdio mode is not exposed by the default binary; MCP is available via `/sse` and `/mcp`.

## MCP Tools

MCP tool list depends on `--extra-tools`. Default tools:

| Tool | Purpose |
|------|---------|
| `help` | Get documentation for all tools or specific tool |
| `search` | Semantic code search with project/path filters |
| `read_file` | Read file contents from indexed project |
| `project` | Manage projects (list, add, remove, reindex, watch) |

Additional tools (enabled with `--extra-tools configure,status,index`):

| Tool | Purpose |
|------|---------|
| `configure` | Manage configuration (providers, embedders, rerankers, settings) |
| `status` | Get system status, jobs, diagnostics |
| `index` | Index maintenance (cleanup, reset) |

Use `help()` for full documentation or `help(tool="search")` for specific tool details.

## Docker

```
docker build -t codesearch .
docker run -p 3300:3300 -v $HOME/.codesearch:/data codesearch
```

## Language Support

Tree-sitter chunking for: JavaScript, TypeScript, Python, Rust, Go, Java, C/C++, C#, Bash, HCL, JSON, YAML, HTML, CSS, XML.

Other supported extensions use token-based chunking.

## License

Apache-2.0
