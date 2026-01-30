# AGENTS.md

This file is for contributors and coding agents. It summarizes what the project is, how it works, and where to make changes.

## Purpose and scope

Codesearch is a local-first code indexing + semantic search service. It scans projects, chunks files, embeds content, stores vectors in Qdrant, and exposes an MCP server for agents. The current scope (v1) is multi-project indexing for local folders. Git-aware indexing is planned for v2.

## Architecture overview

Data flow:

1) Scan project paths and filter by supported extensions.
2) Chunk each file (tree-sitter when available, token-based splitter otherwise).
3) Embed chunks via the configured provider.
4) Upsert vectors + payload into Qdrant.
5) Track file and chunk metadata in an embedded KV store (sled).
6) Serve MCP tools for search and project management.

Modules:

- `src/main.rs`: CLI entrypoint and server bootstrap.
- `src/mcp.rs`: MCP server built on rmcp (tools, stdio, streamable HTTP).
- `src/indexer.rs`: scan, hash, chunk, embed, upsert, delete, and search logic.
- `src/chunker.rs`: tree-sitter queries + fallback chunker.
- `src/embedder.rs`: embedder implementations and factory.
- `src/vectorstore.rs`: Qdrant adapter.
- `src/metadata.rs`: sled-backed metadata store.
- `src/watcher.rs`: file watcher with debounce and incremental reindex.
- `src/config.rs`: config loader, defaults, and project registry.
- `src/core.rs`: shared types and traits.
- `src/utils.rs`: hashing, id helpers, path normalization.

## Storage model

Qdrant payload fields (per chunk):

- `project`: project name
- `path`: project-relative path
- `language`: detected language
- `start_line`, `end_line`: line range
- `chunk_hash`, `file_hash`: hashes for dedupe and updates
- `content`: chunk text

Qdrant indexes are created for `project`, `path`, and `language`.

Metadata store (sled):

- Project path -> file hash
- Project path -> chunk meta (line ranges, language, chunk hash)
- Project state -> last indexed time

## Indexing behavior

- Incremental: file hashes are compared before re-embedding.
- Updates: old vectors for a file are deleted before inserting new ones.
- Deletes: removed files are removed from Qdrant and metadata.
- `.gitignore`/`.ignore` and global Git excludes are honored; watcher triggers a full reindex when ignore rules change.
- Watcher: uses `notify` with recursive watches, debounced to avoid reindex storms.
- Indexing state: in-memory tracking per project; search responses include indexing flags.

## MCP server

Protocols and endpoints:

- Stdio (`codesearch mcp --mode stdio`)
- Streamable HTTP: `/sse` (stateless) and `/mcp` (stateful)
- Health: GET `/health`

Tools (short form):

- `search_code`: semantic search by query with optional filters.
- `search_code_batch`: multi-query semantic search.
- `open_code`: read a project-relative file slice.
- `add_project`: add a project and start indexing (async, returns job id).
- `list_projects`: list registered projects.
- `delete_project`: remove a project and its vectors.
- `watch_project`: enable/disable a watch.
- `get_status`: last indexed time per project.
- `get_metrics`: file and chunk counts per project.
- `get_server_status`: runtime info and path mapping hints.
- `index_project`: start full reindex of one project (async).
- `index_all`: start full reindex of all projects (async).
- `list_jobs`: list indexing jobs.
- `get_job`: fetch job status by id.
- `cleanup_index`: remove index data for projects not present in config.
- `reset_index`: drop all vectors/metadata and recreate the collection (requires `confirm="RESET"`).
- `get_diagnostics`: internal diagnostics (indexing activity, watcher state, settings, embedder + vector store metrics).
- `set_embedder_settings`: update batch/concurrency/retry settings dynamically.
- `set_chunker_settings`: update chunker `max_tokens`/overlap (reindex required).

Search metadata:

- Single search returns `_meta.indexing` and `_meta.indexingProjects` when indexing is active.
- Batch search returns `_meta.queryIndexing` with per-query indexing flags.

Indexing jobs:

- Long-running indexing is done in background jobs.
- Tools that start indexing return `_meta.jobId` and `_meta.job`.
- Use `list_jobs` or `get_job` to poll for completion.

Search filters:

- `project` or `projects`: applied at the vector store.
- `pathFilters`: substring filters applied after vector search.
- `minScore`: score threshold applied at the vector store.
- `limit`: number of results.

## CLI commands

- `codesearch mcp`: run the MCP server (`--mode stdio|sse|http|both`).
- `codesearch index`: reindex all projects or one project (`--project NAME`).
- `codesearch project`: `add`, `list`, `delete`, `watch`, `status`, `metrics`.

Watchers start automatically for projects with `watch=true` when `codesearch mcp` runs, and all configured projects are reindexed on MCP startup.

## Configuration

Configuration is stored in Qdrant (`codesearch_meta` collection).

Important fields:

- `embedder.provider`: `ollama`, `openai`, or `anthropic`.
- `embedder.base_url`: endpoint for embeddings.
- `embedder.model`: embedding model name.
- `embedder.dimension`: must match model output size.
- `embedder.batch_size`: optional embedding batch size (default 64).
- `embedder.max_concurrency`: optional embedding parallelism (default 2).
- `embedder.max_retries`: optional retry count for rate limits (default 3).
- `embedder.retry_backoff_ms`: optional base backoff for rate limits (default 1000ms).
- `qdrant.url`: base URL for Qdrant.
- `qdrant.collection`: collection name.
- `server.host`, `server.port`: MCP server binding.
- `chunker.max_tokens`: optional chunk size cap (default 2048 tokens).

Windows path mapping in containers:

If the server is running in a container and `/mnt/<drive>` exists, a Windows path like `E:\repo` is mapped to `/mnt/e/repo`. The `get_server_status` tool reports runtime and mapping hints.

API key discovery:

OpenAI and Anthropic API keys can be provided via config or environment:

- `CODESEARCH_OPENAI_API_KEY`
- `CODESEARCH_ANTHROPIC_API_KEY`

## Language support and chunking

Tree-sitter chunking is enabled for:

- JS/TS/TSX, Java, Go, Python, C/C++, C#, Rust, Bash, HCL, JSON, YAML, HTML, CSS, XML

Fallback token chunking is used for other supported extensions. Supported extensions are listed in `src/indexer.rs` as `SUPPORTED_EXTENSIONS`.

Adding a new language:

1) Add the tree-sitter crate in `Cargo.toml`.
2) Wire the language into `src/chunker.rs` and add a query.
3) Add the file extension in `SUPPORTED_EXTENSIONS`.
4) Add fixture + test in `tests/`.

## Tests

Run all tests:

```
cargo test
```

Integration test (requires Ollama + Qdrant):

```
$env:CODESEARCH_INTEGRATION='1'
$env:CODESEARCH_OLLAMA_URL='http://localhost:11500'
$env:CODESEARCH_QDRANT_URL='http://localhost:6333'
cargo test --test integration_ollama_qdrant
```

## Design decisions

- Ports and adapters: traits define interfaces; providers implement them.
- One shared Qdrant collection, filtered by project metadata.
- Sled is used for metadata to keep dependencies local and lightweight.
- Search query text is prefixed with `search_code: ` before embedding to nudge embeddings toward search intent.

## Roadmap (v2)

- Git-aware indexing (branch overlays and commit diffs).
- Optional reranking layer for higher precision.
