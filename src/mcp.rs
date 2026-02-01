use crate::config::{persist_snapshot, ConfigStore};
use crate::core::{ApiKeyOverrides, EmbedderProfile, ProjectConfig, ProviderConfig as CoreProviderConfig, RerankerProfile, SearchFilters};
use crate::indexer::{IndexCancelled, Indexer};
use crate::metadata::MetadataStore;
use crate::ui;
use crate::watcher::WatchManager;
use crate::utils::{now_iso, translate_project_path};
use rmcp::{
    ErrorData as McpError, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, Content, Implementation, Meta, ServerCapabilities, ServerInfo},
    tool, tool_handler, tool_router,
};
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService, stdio};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use tokio_util::sync::CancellationToken;
use axum::routing::get;
use axum::Router;
use axum::http::StatusCode;
use uuid::Uuid;
use tracing::error;

// ============================================================================
// State & Job Management
// ============================================================================

#[derive(Clone)]
pub struct McpState {
    pub config: Arc<Mutex<ConfigStore>>,
    pub indexer: Arc<Indexer>,
    pub metadata: MetadataStore,
    pub watchers: Arc<Mutex<WatchManager>>,
    pub jobs: Arc<JobManager>,
    pub index_queue: Arc<IndexQueue>,
    pub enabled_tools: Arc<HashSet<String>>,
    pub embedders: Arc<crate::embedder::EmbedderRegistry>,
    pub vector_metrics: Arc<crate::vectorstore::VectorMetrics>,
    pub search_metrics: Arc<crate::metrics::SearchMetrics>,
    pub api_keys: ApiKeyOverrides,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub project: Option<String>,
    pub projects: Vec<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct JobManager {
    jobs: Mutex<HashMap<String, JobInfo>>,
}

impl JobManager {
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
        }
    }

    pub fn start_queued(&self, kind: &str, project: Option<String>, projects: Vec<String>) -> JobInfo {
        let id = Uuid::new_v4().to_string();
        let job = JobInfo {
            id: id.clone(),
            kind: kind.to_string(),
            status: "queued".to_string(),
            project,
            projects,
            started_at: now_iso(),
            finished_at: None,
            error: None,
        };
        self.jobs.lock().unwrap().insert(id, job.clone());
        job
    }

    pub fn mark_running(&self, id: &str) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            if job.status == "queued" {
                job.status = "running".to_string();
            }
        }
    }

    pub fn finish_ok(&self, id: &str) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            job.status = "succeeded".to_string();
            job.finished_at = Some(now_iso());
        }
    }

    pub fn finish_err(&self, id: &str, error: String) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            job.status = "failed".to_string();
            job.finished_at = Some(now_iso());
            job.error = Some(error);
        }
    }

    pub fn finish_cancelled(&self, id: &str) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            job.status = "cancelled".to_string();
            job.finished_at = Some(now_iso());
        }
    }

    pub fn cancel(&self, id: &str) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(id) {
            match job.status.as_str() {
                "queued" => {
                    job.status = "cancelled".to_string();
                    job.finished_at = Some(now_iso());
                }
                "running" => {
                    job.status = "cancelling".to_string();
                }
                _ => {}
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<JobInfo> {
        self.jobs.lock().unwrap().get(id).cloned()
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let mut jobs: Vec<JobInfo> = self.jobs.lock().unwrap().values().cloned().collect();
        jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        jobs
    }
}

enum IndexJob {
    All { job_id: String, token: CancellationToken },
    Project { job_id: String, project: ProjectConfig, token: CancellationToken },
    Paths {
        job_id: String,
        project: ProjectConfig,
        paths: Vec<PathBuf>,
        token: CancellationToken,
    },
}

pub struct IndexQueue {
    sender: mpsc::Sender<IndexJob>,
    jobs: Arc<JobManager>,
    tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl IndexQueue {
    pub fn new(indexer: Arc<Indexer>, jobs: Arc<JobManager>) -> Self {
        let (tx, rx) = mpsc::channel::<IndexJob>();
        let jobs_clone = jobs.clone();
        let tokens: Arc<Mutex<HashMap<String, CancellationToken>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let tokens_clone = tokens.clone();
        thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    error!("index queue runtime failed err={}", err);
                    return;
                }
            };

            for job in rx {
                match job {
                    IndexJob::All { job_id, token } => {
                        if token.is_cancelled() {
                            jobs_clone.finish_cancelled(&job_id);
                            tokens_clone.lock().unwrap().remove(&job_id);
                            continue;
                        }
                        jobs_clone.mark_running(&job_id);
                        let result = runtime.block_on(async { indexer.index_all_with_cancel(token.clone()).await });
                        match result {
                            Ok(()) => jobs_clone.finish_ok(&job_id),
                            Err(err) => {
                                if err.downcast_ref::<IndexCancelled>().is_some() {
                                    jobs_clone.finish_cancelled(&job_id);
                                } else {
                                    error!("index_all failed err={}", err);
                                    jobs_clone.finish_err(&job_id, err.to_string());
                                }
                            }
                        }
                        tokens_clone.lock().unwrap().remove(&job_id);
                    }
                    IndexJob::Project { job_id, project, token } => {
                        if token.is_cancelled() {
                            jobs_clone.finish_cancelled(&job_id);
                            tokens_clone.lock().unwrap().remove(&job_id);
                            continue;
                        }
                        jobs_clone.mark_running(&job_id);
                        let result = runtime.block_on(async {
                            indexer.index_project_with_cancel(&project, token.clone()).await
                        });
                        match result {
                            Ok(()) => jobs_clone.finish_ok(&job_id),
                            Err(err) => {
                                if err.downcast_ref::<IndexCancelled>().is_some() {
                                    jobs_clone.finish_cancelled(&job_id);
                                } else {
                                    error!("index_project failed project={} err={}", project.name, err);
                                    jobs_clone.finish_err(&job_id, err.to_string());
                                }
                            }
                        }
                        tokens_clone.lock().unwrap().remove(&job_id);
                    }
                    IndexJob::Paths { job_id, project, paths, token } => {
                        if token.is_cancelled() {
                            jobs_clone.finish_cancelled(&job_id);
                            tokens_clone.lock().unwrap().remove(&job_id);
                            continue;
                        }
                        jobs_clone.mark_running(&job_id);
                        let result = runtime.block_on(async {
                            indexer.index_paths_with_cancel(&project, &paths, token.clone()).await
                        });
                        match result {
                            Ok(()) => jobs_clone.finish_ok(&job_id),
                            Err(err) => {
                                if err.downcast_ref::<IndexCancelled>().is_some() {
                                    jobs_clone.finish_cancelled(&job_id);
                                } else {
                                    error!("index_paths failed project={} err={}", project.name, err);
                                    jobs_clone.finish_err(&job_id, err.to_string());
                                }
                            }
                        }
                        tokens_clone.lock().unwrap().remove(&job_id);
                    }
                }
            }
        });

        Self { sender: tx, jobs, tokens }
    }

    pub fn enqueue_all(&self, project_names: Vec<String>) -> JobInfo {
        let job = self.jobs.start_queued("index_all", None, project_names);
        let job_id = job.id.clone();
        let token = CancellationToken::new();
        self.tokens.lock().unwrap().insert(job_id.clone(), token.clone());
        if self.sender.send(IndexJob::All { job_id: job_id.clone(), token }).is_err() {
            self.jobs.finish_err(&job_id, "index queue unavailable".to_string());
            self.tokens.lock().unwrap().remove(&job_id);
        }
        job
    }

    pub fn enqueue_project(&self, project: ProjectConfig) -> JobInfo {
        let job = self.jobs.start_queued("index_project", Some(project.name.clone()), Vec::new());
        let job_id = job.id.clone();
        let token = CancellationToken::new();
        self.tokens.lock().unwrap().insert(job_id.clone(), token.clone());
        if self
            .sender
            .send(IndexJob::Project { job_id: job_id.clone(), project, token })
            .is_err()
        {
            self.jobs.finish_err(&job_id, "index queue unavailable".to_string());
            self.tokens.lock().unwrap().remove(&job_id);
        }
        job
    }

    pub fn enqueue_paths(&self, project: ProjectConfig, paths: Vec<PathBuf>) -> JobInfo {
        let job = self.jobs.start_queued("index_paths", Some(project.name.clone()), Vec::new());
        let job_id = job.id.clone();
        let token = CancellationToken::new();
        self.tokens.lock().unwrap().insert(job_id.clone(), token.clone());
        if self
            .sender
            .send(IndexJob::Paths {
                job_id: job_id.clone(),
                project,
                paths,
                token,
            })
            .is_err()
        {
            self.jobs.finish_err(&job_id, "index queue unavailable".to_string());
            self.tokens.lock().unwrap().remove(&job_id);
        }
        job
    }

    pub fn cancel(&self, job_id: &str) -> bool {
        if let Some(token) = self.tokens.lock().unwrap().get(job_id) {
            token.cancel();
        } else {
            return false;
        }
        self.jobs.cancel(job_id);
        true
    }

    pub fn cancel_by_project(&self, project: &str) -> usize {
        let jobs = self.jobs.list();
        let mut cancelled = 0usize;
        for job in jobs {
            if job.project.as_deref() == Some(project) {
                if self.cancel(&job.id) {
                    cancelled = cancelled.saturating_add(1);
                }
                continue;
            }
            if job.kind == "index_all" {
                continue;
            }
            if job.projects.iter().any(|name| name == project) {
                if self.cancel(&job.id) {
                    cancelled = cancelled.saturating_add(1);
                }
            }
        }
        cancelled
    }
}

// ============================================================================
// Server Definition
// ============================================================================

#[derive(Clone)]
pub struct CodesearchServer {
    state: Arc<McpState>,
    tool_router: ToolRouter<Self>,
}

impl CodesearchServer {
    pub fn new(state: McpState) -> Self {
        let enabled = state.enabled_tools.clone();
        let mut tool_router = Self::tool_router();
        let disabled: Vec<String> = tool_router
            .map
            .keys()
            .filter(|name| !enabled.contains(name.as_ref()))
            .map(|name| name.to_string())
            .collect();
        for name in disabled {
            tool_router.remove_route(&name);
        }
        Self {
            state: Arc::new(state),
            tool_router,
        }
    }

    fn with_state(state: Arc<McpState>) -> Self {
        let enabled = state.enabled_tools.clone();
        let mut tool_router = Self::tool_router();
        let disabled: Vec<String> = tool_router
            .map
            .keys()
            .filter(|name| !enabled.contains(name.as_ref()))
            .map(|name| name.to_string())
            .collect();
        for name in disabled {
            tool_router.remove_route(&name);
        }
        Self {
            state,
            tool_router,
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for CodesearchServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: Default::default(),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            server_info: Implementation {
                name: "codesearch".to_string(),
                title: Some("Codesearch MCP Server".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some("Semantic code search over indexed repositories. Use help() for documentation or help(tool=\"<name>\") for specific tool details.".to_string()),
        }
    }
}

// ============================================================================
// Tool Arguments
// ============================================================================

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct HelpArgs {
    /// Tool name to get help for. Omit for overview of all tools.
    pub tool: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Natural language search query
    pub query: String,
    /// Projects to search. Use ["__all__"] for all projects.
    pub projects: Option<Vec<String>>,
    /// Path filters (e.g., ["src/", "*.rs", "!test/"])
    #[serde(rename = "pathFilters")]
    pub path_filters: Option<Vec<String>>,
    /// Maximum results (default: 10)
    pub limit: Option<u64>,
    /// Minimum similarity score (0.0-1.0)
    #[serde(rename = "minScore")]
    pub min_score: Option<f32>,
    /// Override reranker setting for this search
    #[serde(rename = "useReranker")]
    pub use_reranker: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReadFileArgs {
    /// Project name
    pub project: String,
    /// File path relative to project root
    pub path: String,
    /// Start line (1-indexed)
    #[serde(rename = "startLine")]
    pub start_line: Option<u64>,
    /// End line (inclusive)
    #[serde(rename = "endLine")]
    pub end_line: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ProjectArgs {
    /// Action: "list", "add", "remove", "reindex", "reindex_all", "watch"
    pub action: String,
    /// Project name (required for add, remove, reindex, watch)
    pub name: Option<String>,
    /// Project path (required for add)
    pub path: Option<String>,
    /// Enable file watching (for add, default: false)
    pub watch: Option<bool>,
    /// Embedder profile name (for add)
    pub embedder: Option<String>,
    /// Watch enabled state (required for watch action)
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConfigureArgs {
    /// Action: "get", "provider_set", "provider_remove", "embedder_set", "embedder_remove", "reranker_set", "reranker_remove", "defaults_set", "chunker_set", "qdrant_set"
    pub action: String,

    // Provider fields
    /// Provider/embedder/reranker name
    pub name: Option<String>,
    /// Provider kind: "openai", "ollama", "openai-compatible"
    pub kind: Option<String>,
    /// API base URL
    #[serde(rename = "baseUrl")]
    pub base_url: Option<String>,
    /// Environment variable for API key
    #[serde(rename = "apiKeyEnv")]
    pub api_key_env: Option<String>,
    /// API version (for Azure)
    #[serde(rename = "apiVersion")]
    pub api_version: Option<String>,

    // Embedder fields
    /// Provider name for embedder/reranker
    pub provider: Option<String>,
    /// Model name
    pub model: Option<String>,
    /// Embedding dimension
    pub dimension: Option<u32>,
    /// Batch size
    #[serde(rename = "batchSize")]
    pub batch_size: Option<u64>,
    /// Max tokens per batch
    #[serde(rename = "batchMaxTokens")]
    pub batch_max_tokens: Option<u64>,
    /// Tokens per minute limit
    #[serde(rename = "tpmLimit")]
    pub tpm_limit: Option<u64>,
    /// Max concurrent requests
    #[serde(rename = "maxConcurrency")]
    pub max_concurrency: Option<u64>,
    /// Max retries on failure
    #[serde(rename = "maxRetries")]
    pub max_retries: Option<u32>,
    /// Retry backoff in milliseconds
    #[serde(rename = "retryBackoffMs")]
    pub retry_backoff_ms: Option<u64>,

    // Defaults fields
    /// Default embedder profile
    #[serde(rename = "defaultEmbedder")]
    pub default_embedder: Option<String>,
    /// Enable reranker
    #[serde(rename = "rerankerEnabled")]
    pub reranker_enabled: Option<bool>,
    /// Use secondary reranker
    #[serde(rename = "rerankerUseSecondary")]
    pub reranker_use_secondary: Option<bool>,
    /// Primary reranker profile
    #[serde(rename = "rerankerPrimary")]
    pub reranker_primary: Option<String>,
    /// Secondary reranker profile
    #[serde(rename = "rerankerSecondary")]
    pub reranker_secondary: Option<String>,
    /// Primary reranker top-k
    #[serde(rename = "rerankerPrimaryK")]
    pub reranker_primary_k: Option<u64>,
    /// Secondary reranker top-k
    #[serde(rename = "rerankerSecondaryK")]
    pub reranker_secondary_k: Option<u64>,

    // Chunker fields
    /// Max tokens per chunk
    #[serde(rename = "maxTokens")]
    pub max_tokens: Option<u64>,
    /// Overlap tokens between chunks
    #[serde(rename = "overlapTokens")]
    pub overlap_tokens: Option<u64>,
    /// Max file size in bytes
    #[serde(rename = "maxFileBytes")]
    pub max_file_bytes: Option<u64>,

    // Qdrant fields
    /// Qdrant server URL
    pub url: Option<String>,
    /// Vector collection name
    pub collection: Option<String>,
    /// Metadata collection name
    #[serde(rename = "metaCollection")]
    pub meta_collection: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StatusArgs {
    /// Action: "overview", "jobs", "job", "diagnostics"
    pub action: String,
    /// Job ID (required for action="job")
    #[serde(rename = "jobId")]
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct IndexArgs {
    /// Action: "cleanup", "reset"
    pub action: String,
    /// Dry run for cleanup (default: false)
    #[serde(rename = "dryRun")]
    pub dry_run: Option<bool>,
    /// Confirmation string, must be "RESET" for reset action
    pub confirm: Option<String>,
}

// ============================================================================
// Help Documentation
// ============================================================================

fn help_overview(enabled_tools: &HashSet<String>) -> String {
    let mut lines = Vec::new();
    lines.push("# Codesearch MCP Server".to_string());
    lines.push("".to_string());
    lines.push("Semantic code search over indexed repositories using embeddings.".to_string());
    lines.push("".to_string());
    lines.push("## Available Tools".to_string());
    lines.push("".to_string());
    lines.push("| Tool | Purpose |".to_string());
    lines.push("|------|---------|".to_string());

    let tool_rows = [
        ("help", "Get documentation (this message)"),
        ("search", "Semantic code search"),
        ("read_file", "Read file contents from indexed project"),
        ("project", "Manage projects (list, add, remove, reindex, watch)"),
        ("configure", "Manage configuration (providers, embedders, rerankers, settings)"),
        ("status", "Get system status, jobs, diagnostics"),
        ("index", "Index maintenance (cleanup orphaned data, reset)"),
    ];

    for (tool, desc) in tool_rows.iter() {
        if enabled_tools.contains(*tool) {
            lines.push(format!("| {} | {} |", tool, desc));
        }
    }

    lines.push("".to_string());
    lines.push("## Quick Start".to_string());
    lines.push("".to_string());
    lines.push("1. **List current projects:**".to_string());
    lines.push("   `project(action=\"list\")`".to_string());
    lines.push("".to_string());
    lines.push("2. **Add a project:**".to_string());
    lines.push("   `project(action=\"add\", name=\"my-repo\", path=\"/path/to/repo\", watch=true)`".to_string());
    lines.push("".to_string());
    lines.push("3. **Search code:**".to_string());
    lines.push("   `search(query=\"authentication middleware\", projects=[\"my-repo\"])`".to_string());
    lines.push("   or search all: `search(query=\"error handling\", projects=[\"__all__\"])`".to_string());
    lines.push("".to_string());
    lines.push("4. **Read a file:**".to_string());
    lines.push("   `read_file(project=\"my-repo\", path=\"src/auth.rs\", startLine=10, endLine=50)`".to_string());
    lines.push("".to_string());
    lines.push("## Getting Detailed Help".to_string());
    lines.push("".to_string());
    lines.push("Use `help(tool=\"<name>\")` for detailed documentation:".to_string());
    if enabled_tools.contains("search") {
        lines.push("- `help(tool=\"search\")` - Search parameters and examples".to_string());
    }
    if enabled_tools.contains("project") {
        lines.push("- `help(tool=\"project\")` - Project management actions".to_string());
    }
    if enabled_tools.contains("configure") {
        lines.push("- `help(tool=\"configure\")` - Configuration options".to_string());
    }
    if enabled_tools.contains("status") {
        lines.push("- `help(tool=\"status\")` - Status and diagnostics".to_string());
    }
    if enabled_tools.contains("index") {
        lines.push("- `help(tool=\"index\")` - Index maintenance".to_string());
    }

    lines.join("\n")
}

fn help_search() -> String {
    r#"# search - Semantic Code Search

Performs embedding-based semantic search over indexed code repositories.

## Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| query | string | Yes | Natural language search query |
| projects | string[] | No | Projects to search. Use ["__all__"] for all. |
| pathFilters | string[] | No | Filter by path patterns |
| limit | number | No | Max results (default: 10, max: 100) |
| minScore | number | No | Minimum similarity score (0.0-1.0) |
| useReranker | boolean | No | Override reranker setting |

## Path Filters

- Include patterns: `"src/"`, `"*.rs"`, `"lib/**/*.ts"`
- Exclude patterns: `"!test/"`, `"!*.spec.ts"`

## Examples

**Basic search in one project:**
```json
{
  "query": "database connection pooling",
  "projects": ["backend-api"]
}
```

**Search all projects with filters:**
```json
{
  "query": "authentication middleware",
  "projects": ["__all__"],
  "pathFilters": ["src/", "!test/"],
  "limit": 20,
  "minScore": 0.5
}
```

**Search with reranker override:**
```json
{
  "query": "error handling patterns",
  "projects": ["my-project"],
  "useReranker": true
}
```

## Response

Returns matching code chunks with:
- File path and project name
- Line range (start-end)
- Similarity score
- Code content

## Tips

- Use natural language queries, not exact code
- Broader queries return more diverse results
- Use pathFilters to narrow scope
- Results may be incomplete during indexing (indicated in response)
"#.to_string()
}

fn help_read_file() -> String {
    r#"# read_file - Read File Contents

Read file contents from an indexed project. Path is relative to project root.

## Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| project | string | Yes | Project name |
| path | string | Yes | File path relative to project root |
| startLine | number | No | Start line (1-indexed, default: 1) |
| endLine | number | No | End line (inclusive, default: startLine) |

## Examples

**Read entire file:**
```json
{
  "project": "my-app",
  "path": "src/main.rs"
}
```

**Read specific lines:**
```json
{
  "project": "my-app",
  "path": "src/auth/middleware.ts",
  "startLine": 45,
  "endLine": 80
}
```

## Tips

- Use after search to get more context around results
- Line numbers from search results can be passed directly
- Path should not include the project root directory
"#.to_string()
}

fn help_project() -> String {
    r#"# project - Project Management

Manage indexed code projects.

## Actions

### list
List all registered projects with status.

```json
{"action": "list"}
```

Returns: project name, path, watch status, indexing state, last indexed time.

---

### add
Add a new project and start indexing.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| name | string | Yes | Unique project name |
| path | string | Yes | Absolute path to project directory |
| watch | boolean | No | Enable file watching (default: false) |
| embedder | string | No | Embedder profile (default: from config) |

```json
{
  "action": "add",
  "name": "backend-api",
  "path": "/home/user/projects/backend-api",
  "watch": true
}
```

---

### remove
Remove a project and delete all indexed data.

```json
{
  "action": "remove",
  "name": "backend-api"
}
```

**Warning:** This deletes all indexed vectors and metadata for the project.

---

### reindex
Trigger full reindex of a single project.

```json
{
  "action": "reindex",
  "name": "backend-api"
}
```

---

### reindex_all
Trigger full reindex of all projects.

```json
{"action": "reindex_all"}
```

---

### watch
Enable or disable file watching for a project.

```json
{
  "action": "watch",
  "name": "backend-api",
  "enabled": true
}
```

When enabled, file changes are detected and indexed automatically.

## Notes

- Indexing runs in background; use `status(action="jobs")` to monitor
- Watch mode requires the project path to be accessible
- Project names must be unique
"#.to_string()
}

fn help_configure() -> String {
    r#"# configure - Configuration Management

Manage providers, embedders, rerankers, and settings. Changes are persisted to config.yaml.

## Actions

### get
Get current configuration.

```json
{"action": "get"}
```

Returns: providers, embedders, rerankers, defaults, chunker settings, qdrant settings.

---

### provider_set
Add or update an embedding/reranking provider.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| name | string | Yes | Unique provider name |
| kind | string | Yes | "openai", "ollama", or "openai-compatible" |
| baseUrl | string | No | API base URL |
| apiKeyEnv | string | No | Environment variable for API key |
| apiVersion | string | No | API version (for Azure) |

**Provider kinds:**
- `openai` - OpenAI API (default URL: https://api.openai.com/v1)
- `ollama` - Local Ollama (default URL: http://localhost:11434, no API key)
- `openai-compatible` - Any OpenAI-compatible API

```json
{
  "action": "provider_set",
  "name": "openai-main",
  "kind": "openai",
  "apiKeyEnv": "OPENAI_API_KEY"
}
```

### provider_remove
Remove a provider.

```json
{"action": "provider_remove", "name": "openai-main"}
```

---

### embedder_set
Add or update an embedder profile.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| name | string | Yes | Unique profile name |
| provider | string | Yes | Provider name |
| model | string | Yes | Model name (e.g., "text-embedding-3-small") |
| dimension | number | Yes | Embedding dimension |
| batchSize | number | No | Batch size for embedding |
| batchMaxTokens | number | No | Max tokens per batch |
| tpmLimit | number | No | Tokens per minute limit |
| maxConcurrency | number | No | Max concurrent requests |
| maxRetries | number | No | Max retries on failure |
| retryBackoffMs | number | No | Retry backoff in ms |

```json
{
  "action": "embedder_set",
  "name": "openai-small",
  "provider": "openai-main",
  "model": "text-embedding-3-small",
  "dimension": 1536,
  "batchSize": 100,
  "tpmLimit": 1000000
}
```

### embedder_remove
Remove an embedder profile.

```json
{"action": "embedder_remove", "name": "openai-small"}
```

---

### reranker_set
Add or update a reranker profile.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| name | string | Yes | Unique profile name |
| provider | string | Yes | Provider name |
| model | string | Yes | Model name |

```json
{
  "action": "reranker_set",
  "name": "cohere-rerank",
  "provider": "cohere-main",
  "model": "rerank-english-v3.0"
}
```

### reranker_remove
Remove a reranker profile.

```json
{"action": "reranker_remove", "name": "cohere-rerank"}
```

---

### defaults_set
Update default settings.

| Parameter | Type | Description |
|-----------|------|-------------|
| defaultEmbedder | string | Default embedder profile |
| rerankerEnabled | boolean | Enable reranking |
| rerankerUseSecondary | boolean | Use secondary reranker |
| rerankerPrimary | string | Primary reranker profile |
| rerankerSecondary | string | Secondary reranker profile |
| rerankerPrimaryK | number | Primary reranker top-k |
| rerankerSecondaryK | number | Secondary reranker top-k |

```json
{
  "action": "defaults_set",
  "defaultEmbedder": "openai-small",
  "rerankerEnabled": true,
  "rerankerPrimaryK": 20
}
```

---

### chunker_set
Update chunker settings. Reindex required to apply to existing data.

| Parameter | Type | Description |
|-----------|------|-------------|
| maxTokens | number | Max tokens per chunk |
| overlapTokens | number | Overlap between chunks |
| maxFileBytes | number | Max file size to index |

```json
{
  "action": "chunker_set",
  "maxTokens": 512,
  "overlapTokens": 50
}
```

---

### qdrant_set
Update Qdrant vector database settings. Requires restart.

| Parameter | Type | Description |
|-----------|------|-------------|
| url | string | Qdrant server URL |
| collection | string | Vector collection name |
| metaCollection | string | Metadata collection name |
| apiKeyEnv | string | Environment variable for API key |

```json
{
  "action": "qdrant_set",
  "url": "http://localhost:6333",
  "collection": "codesearch"
}
```

## Notes

- Provider must exist before creating embedder/reranker using it
- Cannot remove provider if embedder/reranker depends on it
- Cannot remove default embedder without setting new default first
- Qdrant changes may require restart to take effect
"#.to_string()
}

fn help_status() -> String {
    r#"# status - System Status

Get system status, job information, and diagnostics.

## Actions

### overview
Get general system overview.

```json
{"action": "overview"}
```

Returns: server info, project count, indexing state, watch status.

---

### jobs
List all indexing jobs.

```json
{"action": "jobs"}
```

Returns: job ID, kind, status, target project(s), timestamps, errors.

---

### job
Get specific job details.

```json
{"action": "job", "jobId": "abc-123-def"}
```

---

### diagnostics
Get full internal diagnostics.

```json
{"action": "diagnostics"}
```

Returns detailed information:
- Embedder metrics (tokens, batches, errors, rate limits)
- Vector store metrics (operations, failures)
- Chunker settings
- Reranker settings
- Qdrant status
- Active indexing progress
- File watcher state

## Tips

- Use `overview` for quick health check
- Use `jobs` to monitor indexing progress
- Use `diagnostics` for debugging issues
"#.to_string()
}

fn help_index() -> String {
    r#"# index - Index Maintenance

Maintenance operations for the vector index.

## Actions

### cleanup
Remove orphaned index data for projects no longer in configuration.

| Parameter | Type | Description |
|-----------|------|-------------|
| dryRun | boolean | Preview without deleting (default: false) |

**Preview orphaned data:**
```json
{"action": "cleanup", "dryRun": true}
```

**Delete orphaned data:**
```json
{"action": "cleanup", "dryRun": false}
```

---

### reset
**DESTRUCTIVE:** Delete ALL indexed data and recreate collections.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| confirm | string | Yes | Must be "RESET" |

```json
{"action": "reset", "confirm": "RESET"}
```

**Warning:** This permanently deletes:
- All vector embeddings
- All metadata
- All indexing state

Projects remain in configuration but must be reindexed.

## When to Use

**cleanup:** After removing projects from config, to reclaim storage.

**reset:** When:
- Changing embedding model/dimension
- Corrupted index state
- Starting fresh

## Notes

- Cannot reset while indexing is in progress
- Cleanup is safe; only removes orphaned data
- Reset requires explicit confirmation
"#.to_string()
}

fn help_for_tool(tool: &str, enabled_tools: &HashSet<String>) -> Option<String> {
    if !enabled_tools.contains(tool) {
        return None;
    }

    match tool {
        "help" => Some(help_overview(enabled_tools)),
        "search" => Some(help_search()),
        "read_file" => Some(help_read_file()),
        "project" => Some(help_project()),
        "configure" => Some(help_configure()),
        "status" => Some(help_status()),
        "index" => Some(help_index()),
        _ => None,
    }
}

// ============================================================================
// Tool Implementations
// ============================================================================

#[tool_router]
impl CodesearchServer {
    #[tool(description = "Get documentation. Call with no args for overview, or tool=\"search\"|\"read_file\"|\"project\"|\"configure\"|\"status\"|\"index\" for specific help.")]
    pub async fn help(&self, Parameters(args): Parameters<HelpArgs>) -> Result<CallToolResult, McpError> {
        let enabled = &self.state.enabled_tools;
        let text = match args.tool {
            Some(tool) => {
                if !enabled.contains(&tool) {
                    format!("Tool disabled: {}. Enable with --extra-tools {}", tool, tool)
                } else {
                    help_for_tool(&tool, enabled).unwrap_or_else(|| {
                        format!("Unknown tool: {}. Available: help, search, read_file, project, configure, status, index", tool)
                    })
                }
            }
            None => help_overview(enabled),
        };
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(description = "Semantic code search. Requires projects (use [\"__all__\"] for all). See help(tool=\"search\") for details.", annotations(read_only_hint = true))]
    pub async fn search(&self, Parameters(args): Parameters<SearchArgs>) -> Result<CallToolResult, McpError> {
        let project_names = match self.state.indexer.list_projects() {
            Ok(projects) => projects.into_iter().map(|p| p.name).collect::<Vec<_>>(),
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to list projects: {err}"
                ))]));
            }
        };

        let projects = args.projects.clone().unwrap_or_default();
        if projects.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(
                "projects is required. Use [\"__all__\"] to search all projects, or specify project names."
            )]));
        }

        let search_projects = if projects.iter().any(|p| p == "__all__") {
            if project_names.is_empty() {
                return Ok(CallToolResult::error(vec![Content::text(
                    "no projects available to search"
                )]));
            }
            project_names.clone()
        } else {
            let allowed: HashSet<String> = project_names.iter().cloned().collect();
            let unknown: Vec<String> = projects.iter()
                .filter(|name| !allowed.contains(*name))
                .cloned()
                .collect();
            if !unknown.is_empty() {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "unknown project(s): {}. Available: {}",
                    unknown.join(", "),
                    project_names.join(", ")
                ))]));
            }
            projects
        };

        let search_filters = SearchFilters {
            projects: Some(search_projects.clone()),
            path_filters: args.path_filters.unwrap_or_default(),
            min_score: args.min_score,
            limit: args.limit.unwrap_or(10) as usize,
            use_reranker: args.use_reranker,
        };

        let query = args.query;
        let started = std::time::Instant::now();
        let result = self.state.indexer.search(&query, &search_filters).await;
        let duration_ms = started.elapsed().as_millis() as u64;

        match result {
            Ok(results) => {
                self.state.search_metrics.record_search(
                    &query,
                    &search_projects,
                    duration_ms,
                    results.len(),
                    true,
                );
                let (indexing, indexing_projects) =
                    search_indexing_info(&self.state, Some(&search_projects));

                if results.is_empty() {
                    let mut output = format!("No results found for query: \"{}\"", query);
                    if indexing {
                        output.push_str(&format!(
                            "\nIndexing in progress for: {} (results may be incomplete)",
                            indexing_projects.join(", ")
                        ));
                    }
                    return Ok(tool_result_with_meta(output, indexing, indexing_projects));
                }

                let mut output = String::new();
                output.push_str(&format!(
                    "Found {} results for: \"{}\"\n\n",
                    results.len(),
                    query
                ));
                if indexing {
                    output.push_str(&format!(
                        "Indexing in progress for: {} (results may be incomplete)\n\n",
                        indexing_projects.join(", ")
                    ));
                }

                for result in results {
                    output.push_str(&format!(
                        "File: `{}` (Project: {}) (L{}-{}) (Score: {:.3})\n```\n{}\n```\n\n",
                        result.path,
                        result.project,
                        result.start_line,
                        result.end_line,
                        result.score,
                        result.content
                    ));
                }

                Ok(tool_result_with_meta(output, indexing, indexing_projects))
            }
            Err(err) => {
                self.state.search_metrics.record_search(&query, &search_projects, duration_ms, 0, false);
                Ok(CallToolResult::error(vec![Content::text(format!("search failed: {err}"))]))
            }
        }
    }

    #[tool(description = "Read file contents from a project. Path is relative to project root. See help(tool=\"read_file\") for details.", annotations(read_only_hint = true))]
    pub async fn read_file(&self, Parameters(args): Parameters<ReadFileArgs>) -> Result<CallToolResult, McpError> {
        let project = match get_project(&self.state, &args.project) {
            Some(project) => project,
            None => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "unknown project: {}",
                    args.project
                ))]));
            }
        };

        let full_path = project.path.join(&args.path);
        let content = match std::fs::read_to_string(&full_path) {
            Ok(content) => content,
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to read file: {err}"
                ))]));
            }
        };

        let lines: Vec<&str> = content.lines().collect();
        if lines.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text("file is empty")]));
        }

        let start_line = args.start_line.unwrap_or(1) as usize;
        let end_line = args.end_line.unwrap_or(lines.len() as u64) as usize;
        let start = start_line.saturating_sub(1);
        let end = usize::min(end_line, lines.len());
        if start >= end {
            return Ok(CallToolResult::error(vec![Content::text("invalid line range")]));
        }

        let snippet = lines[start..end].join("\n");
        Ok(CallToolResult::success(vec![Content::text(snippet)]))
    }

    #[tool(description = "Manage projects. Actions: list, add, remove, reindex, reindex_all, watch. See help(tool=\"project\") for details.", annotations(read_only_hint = false))]
    pub async fn project(&self, Parameters(args): Parameters<ProjectArgs>) -> Result<CallToolResult, McpError> {
        match args.action.as_str() {
            "list" => self.project_list().await,
            "add" => self.project_add(args).await,
            "remove" => self.project_remove(args).await,
            "reindex" => self.project_reindex(args).await,
            "reindex_all" => self.project_reindex_all().await,
            "watch" => self.project_watch(args).await,
            _ => Ok(CallToolResult::error(vec![Content::text(format!(
                "unknown action: {}. Use: list, add, remove, reindex, reindex_all, watch",
                args.action
            ))])),
        }
    }

    #[tool(description = "Manage configuration. Actions: get, provider_set, provider_remove, embedder_set, embedder_remove, reranker_set, reranker_remove, defaults_set, chunker_set, qdrant_set. See help(tool=\"configure\") for details.", annotations(read_only_hint = false))]
    pub async fn configure(&self, Parameters(args): Parameters<ConfigureArgs>) -> Result<CallToolResult, McpError> {
        if !self.state.enabled_tools.contains("configure") {
            return Ok(CallToolResult::error(vec![Content::text(
                "configure is disabled. Enable with --extra-tools configure",
            )]));
        }
        match args.action.as_str() {
            "get" => self.configure_get().await,
            "provider_set" => self.configure_provider_set(args).await,
            "provider_remove" => self.configure_provider_remove(args).await,
            "embedder_set" => self.configure_embedder_set(args).await,
            "embedder_remove" => self.configure_embedder_remove(args).await,
            "reranker_set" => self.configure_reranker_set(args).await,
            "reranker_remove" => self.configure_reranker_remove(args).await,
            "defaults_set" => self.configure_defaults_set(args).await,
            "chunker_set" => self.configure_chunker_set(args).await,
            "qdrant_set" => self.configure_qdrant_set(args).await,
            _ => Ok(CallToolResult::error(vec![Content::text(format!(
                "unknown action: {}. Use: get, provider_set, provider_remove, embedder_set, embedder_remove, reranker_set, reranker_remove, defaults_set, chunker_set, qdrant_set",
                args.action
            ))])),
        }
    }

    #[tool(description = "Get system status. Actions: overview, jobs, job, diagnostics. See help(tool=\"status\") for details.", annotations(read_only_hint = true))]
    pub async fn status(&self, Parameters(args): Parameters<StatusArgs>) -> Result<CallToolResult, McpError> {
        if !self.state.enabled_tools.contains("status") {
            return Ok(CallToolResult::error(vec![Content::text(
                "status is disabled. Enable with --extra-tools status",
            )]));
        }
        match args.action.as_str() {
            "overview" => self.status_overview().await,
            "jobs" => self.status_jobs().await,
            "job" => self.status_job(args).await,
            "diagnostics" => self.status_diagnostics().await,
            _ => Ok(CallToolResult::error(vec![Content::text(format!(
                "unknown action: {}. Use: overview, jobs, job, diagnostics",
                args.action
            ))])),
        }
    }

    #[tool(description = "Index maintenance. Actions: cleanup, reset. See help(tool=\"index\") for details.", annotations(read_only_hint = false, destructive_hint = true))]
    pub async fn index(&self, Parameters(args): Parameters<IndexArgs>) -> Result<CallToolResult, McpError> {
        if !self.state.enabled_tools.contains("index") {
            return Ok(CallToolResult::error(vec![Content::text(
                "index is disabled. Enable with --extra-tools index",
            )]));
        }
        match args.action.as_str() {
            "cleanup" => self.index_cleanup(args).await,
            "reset" => self.index_reset(args).await,
            _ => Ok(CallToolResult::error(vec![Content::text(format!(
                "unknown action: {}. Use: cleanup, reset",
                args.action
            ))])),
        }
    }
}

// ============================================================================
// Project Action Implementations
// ============================================================================

impl CodesearchServer {
    async fn project_list(&self) -> Result<CallToolResult, McpError> {
        let projects = match self.state.indexer.list_projects() {
            Ok(projects) => projects,
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to list projects: {err}"
                ))]));
            }
        };

        if projects.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No projects registered. Use project(action=\"add\", name=\"...\", path=\"...\") to add one."
            )]));
        }

        let mut lines = Vec::new();
        for project in projects {
            let watch = self.state.watchers.lock().unwrap().is_watching(&project.name);
            let state_info = self.state.metadata.get_project_state(&project.name).ok().flatten();
            let indexed_at = state_info
                .and_then(|s| s.last_indexed_at)
                .unwrap_or_else(|| "never".to_string());
            let indexing = self.state.indexer.is_indexing(&project.name);
            let file_count = self.state.metadata.count_paths(&project.name).unwrap_or(0);
            let chunk_count = self.state.metadata.count_chunks(&project.name).unwrap_or(0);
            lines.push(format!(
                "{} | {} | files={} chunks={} | watch={} | indexing={} | last_indexed={}",
                project.name,
                project.path.display(),
                file_count,
                chunk_count,
                watch,
                indexing,
                indexed_at
            ));
        }

        Ok(CallToolResult::success(vec![Content::text(lines.join("\n"))]))
    }

    async fn project_add(&self, args: ProjectArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required for add")])),
        };
        let path = match args.path {
            Some(path) => path,
            None => return Ok(CallToolResult::error(vec![Content::text("path is required for add")])),
        };

        let (path, mapped_from) = translate_project_path(&path);
        let watch = args.watch.unwrap_or(false);
        let default_embedder = self.state.config.lock().unwrap().config().defaults.embedder.clone();

        let project = ProjectConfig {
            name: name.clone(),
            path: PathBuf::from(path.clone()),
            watch,
            embedder: args.embedder.clone().or(Some(default_embedder)),
        };

        let snapshot = {
            let mut config = self.state.config.lock().unwrap();
            config.upsert_project(project.clone());
            config.persist_snapshot()
        };
        if let Err(err) = persist_snapshot(snapshot).await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to save config: {err}"
            ))]));
        }

        if watch {
            let mut watchers = self.state.watchers.lock().unwrap();
            if let Err(err) = watchers.set_watch(project.clone(), true, self.state.index_queue.clone()) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "watch failed: {err}"
                ))]));
            }
        }

        let job = self.state.index_queue.enqueue_project(project.clone());

        let message = if let Some(original) = mapped_from {
            format!(
                "project {} added (path mapped from {} to {}), indexing started (job {})",
                name, original, path, job.id
            )
        } else {
            format!("project {} added, indexing started (job {})", name, job.id)
        };

        Ok(job_started_result(message, &job))
    }

    async fn project_remove(&self, args: ProjectArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required for remove")])),
        };

        let snapshot = {
            let mut config = self.state.config.lock().unwrap();
            if !config.remove_project(&name) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "project not found: {}",
                    name
                ))]));
            }
            config.persist_snapshot()
        };
        self.state.index_queue.cancel_by_project(&name);
        if let Err(err) = persist_snapshot(snapshot).await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to save config: {err}"
            ))]));
        }

        if let Err(err) = self.state.indexer.delete_project(&name).await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to delete index: {err}"
            ))]));
        }

        self.state.watchers.lock().unwrap().stop_watch(&name);

        Ok(CallToolResult::success(vec![Content::text(format!(
            "project {} removed",
            name
        ))]))
    }

    async fn project_reindex(&self, args: ProjectArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required for reindex")])),
        };

        let project = match get_project(&self.state, &name) {
            Some(project) => project,
            None => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "project not found: {}",
                    name
                ))]));
            }
        };

        let job = self.state.index_queue.enqueue_project(project.clone());

        let message = format!("indexing started for {} (job {})", name, job.id);
        Ok(job_started_result(message, &job))
    }

    async fn project_reindex_all(&self) -> Result<CallToolResult, McpError> {
        let projects = match self.state.indexer.list_projects() {
            Ok(projects) => projects,
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to list projects: {err}"
                ))]));
            }
        };

        if projects.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text("no projects to reindex")]));
        }

        let project_names = projects.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let job = self.state.index_queue.enqueue_all(project_names.clone());

        let message = format!("indexing started for all {} projects (job {})", project_names.len(), job.id);
        Ok(job_started_result(message, &job))
    }

    async fn project_watch(&self, args: ProjectArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required for watch")])),
        };
        let enabled = match args.enabled {
            Some(enabled) => enabled,
            None => return Ok(CallToolResult::error(vec![Content::text("enabled is required for watch")])),
        };

        let project = match get_project(&self.state, &name) {
            Some(project) => project,
            None => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "project not found: {}",
                    name
                ))]));
            }
        };

        let snapshot = {
            let mut config = self.state.config.lock().unwrap();
            config.set_project_watch(&name, enabled);
            config.persist_snapshot()
        };
        if let Err(err) = persist_snapshot(snapshot).await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to save config: {err}"
            ))]));
        }

        let mut watchers = self.state.watchers.lock().unwrap();
        if let Err(err) = watchers.set_watch(project, enabled, self.state.index_queue.clone()) {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "watch update failed: {err}"
            ))]));
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "watch set to {} for {}",
            enabled, name
        ))]))
    }
}

// ============================================================================
// Configure Action Implementations
// ============================================================================

impl CodesearchServer {
    async fn configure_get(&self) -> Result<CallToolResult, McpError> {
        let config = self.state.config.lock().unwrap();
        let file_config = config.file_config();

        let structured = json!({
            "providers": file_config.providers,
            "embedders": file_config.embedders,
            "rerankers": file_config.rerankers,
            "defaults": {
                "embedder": file_config.defaults.embedder,
                "rerankerEnabled": file_config.defaults.reranker_enabled,
                "rerankerUseSecondary": file_config.defaults.reranker_use_top10,
                "rerankerPrimary": file_config.defaults.reranker_primary,
                "rerankerSecondary": file_config.defaults.reranker_secondary,
                "rerankerPrimaryK": file_config.defaults.reranker_primary_k,
                "rerankerSecondaryK": file_config.defaults.reranker_secondary_k,
            },
            "chunker": file_config.chunker,
            "qdrant": file_config.qdrant,
            "storage": file_config.storage,
        });

        Ok(CallToolResult {
            content: vec![Content::text("configuration retrieved")],
            structured_content: Some(structured),
            is_error: Some(false),
            meta: None,
        })
    }

    async fn configure_provider_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };
        let kind = match args.kind {
            Some(kind) => kind,
            None => return Ok(CallToolResult::error(vec![Content::text("kind is required (openai, ollama, openai-compatible)")])),
        };

        if !["openai", "ollama", "openai-compatible"].contains(&kind.as_str()) {
            return Ok(CallToolResult::error(vec![Content::text(
                "kind must be: openai, ollama, or openai-compatible"
            )]));
        }

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            let provider = CoreProviderConfig {
                name: name.clone(),
                kind: kind.clone(),
                base_url: args.base_url.unwrap_or_default(),
                api_key_env: args.api_key_env,
                api_version: args.api_version,
            };

            if let Some(existing) = file_config.providers.iter_mut().find(|p| p.name == name) {
                *existing = provider;
            } else {
                file_config.providers.push(provider);
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "provider {} configured (kind={})",
            name, kind
        ))]))
    }

    async fn configure_provider_remove(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            // Check if any embedder or reranker uses this provider
            let used_by_embedder = file_config.embedders.iter().any(|e| e.provider == name);
            let used_by_reranker = file_config.rerankers.iter().any(|r| r.provider == name);

            if used_by_embedder || used_by_reranker {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "cannot remove provider {}: still used by embedder or reranker",
                    name
                ))]));
            }

            let original_len = file_config.providers.len();
            file_config.providers.retain(|p| p.name != name);

            if file_config.providers.len() == original_len {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "provider not found: {}",
                    name
                ))]));
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "provider {} removed",
            name
        ))]))
    }

    async fn configure_embedder_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };
        let provider = match args.provider {
            Some(provider) => provider,
            None => return Ok(CallToolResult::error(vec![Content::text("provider is required")])),
        };
        let model = match args.model {
            Some(model) => model,
            None => return Ok(CallToolResult::error(vec![Content::text("model is required")])),
        };
        let dimension = match args.dimension {
            Some(dimension) => dimension,
            None => return Ok(CallToolResult::error(vec![Content::text("dimension is required")])),
        };

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            // Verify provider exists
            if !file_config.providers.iter().any(|p| p.name == provider) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "provider not found: {}. Create it first with configure(action=\"provider_set\", ...)",
                    provider
                ))]));
            }

            let embedder = EmbedderProfile {
                name: name.clone(),
                provider: provider.clone(),
                model: model.clone(),
                dimension: dimension as usize,
                batch_size: args.batch_size.map(|v| v as usize),
                batch_max_tokens: args.batch_max_tokens.map(|v| v as usize),
                tpm_limit: args.tpm_limit,
                max_concurrency: args.max_concurrency.map(|v| v as usize),
                max_retries: args.max_retries,
                retry_backoff_ms: args.retry_backoff_ms,
            };

            if let Some(existing) = file_config.embedders.iter_mut().find(|e| e.name == name) {
                *existing = embedder;
            } else {
                file_config.embedders.push(embedder);
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "embedder {} configured (provider={}, model={}, dimension={})",
            name, provider, model, dimension
        ))]))
    }

    async fn configure_embedder_remove(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            // Check if this is the default embedder
            if file_config.defaults.embedder == name {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "cannot remove default embedder {}. Set a new default first with configure(action=\"defaults_set\", defaultEmbedder=\"...\")",
                    name
                ))]));
            }

            let original_len = file_config.embedders.len();
            file_config.embedders.retain(|e| e.name != name);

            if file_config.embedders.len() == original_len {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "embedder not found: {}",
                    name
                ))]));
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "embedder {} removed",
            name
        ))]))
    }

    async fn configure_reranker_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };
        let provider = match args.provider {
            Some(provider) => provider,
            None => return Ok(CallToolResult::error(vec![Content::text("provider is required")])),
        };
        let model = match args.model {
            Some(model) => model,
            None => return Ok(CallToolResult::error(vec![Content::text("model is required")])),
        };

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            // Verify provider exists
            if !file_config.providers.iter().any(|p| p.name == provider) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "provider not found: {}. Create it first with configure(action=\"provider_set\", ...)",
                    provider
                ))]));
            }

            let reranker = RerankerProfile {
                name: name.clone(),
                provider: provider.clone(),
                model: model.clone(),
            };

            if let Some(existing) = file_config.rerankers.iter_mut().find(|r| r.name == name) {
                *existing = reranker;
            } else {
                file_config.rerankers.push(reranker);
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "reranker {} configured (provider={}, model={})",
            name, provider, model
        ))]))
    }

    async fn configure_reranker_remove(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let name = match args.name {
            Some(name) => name,
            None => return Ok(CallToolResult::error(vec![Content::text("name is required")])),
        };

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            // Check if this is the primary or secondary reranker
            if file_config.defaults.reranker_primary == name {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "cannot remove primary reranker {}. Set a new primary first.",
                    name
                ))]));
            }
            if file_config.defaults.reranker_secondary.as_ref() == Some(&name) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "cannot remove secondary reranker {}. Clear it first with configure(action=\"defaults_set\", rerankerSecondary=\"\").",
                    name
                ))]));
            }

            let original_len = file_config.rerankers.len();
            file_config.rerankers.retain(|r| r.name != name);

            if file_config.rerankers.len() == original_len {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "reranker not found: {}",
                    name
                ))]));
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "reranker {} removed",
            name
        ))]))
    }

    async fn configure_defaults_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let mut changes = Vec::new();

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            if let Some(embedder) = args.default_embedder {
                if !file_config.embedders.iter().any(|e| e.name == embedder) {
                    return Ok(CallToolResult::error(vec![Content::text(format!(
                        "embedder not found: {}",
                        embedder
                    ))]));
                }
                file_config.defaults.embedder = embedder.clone();
                changes.push(format!("defaultEmbedder={}", embedder));
            }

            if let Some(enabled) = args.reranker_enabled {
                file_config.defaults.reranker_enabled = enabled;
                changes.push(format!("rerankerEnabled={}", enabled));
            }

            if let Some(use_secondary) = args.reranker_use_secondary {
                file_config.defaults.reranker_use_top10 = use_secondary;
                changes.push(format!("rerankerUseSecondary={}", use_secondary));
            }

            if let Some(primary) = args.reranker_primary {
                if !file_config.rerankers.iter().any(|r| r.name == primary) {
                    return Ok(CallToolResult::error(vec![Content::text(format!(
                        "reranker not found: {}",
                        primary
                    ))]));
                }
                file_config.defaults.reranker_primary = primary.clone();
                changes.push(format!("rerankerPrimary={}", primary));
            }

            if let Some(secondary) = args.reranker_secondary {
                if secondary.is_empty() {
                    file_config.defaults.reranker_secondary = None;
                    changes.push("rerankerSecondary=none".to_string());
                } else {
                    if !file_config.rerankers.iter().any(|r| r.name == secondary) {
                        return Ok(CallToolResult::error(vec![Content::text(format!(
                            "reranker not found: {}",
                            secondary
                        ))]));
                    }
                    file_config.defaults.reranker_secondary = Some(secondary.clone());
                    changes.push(format!("rerankerSecondary={}", secondary));
                }
            }

            if let Some(k) = args.reranker_primary_k {
                if k == 0 {
                    return Ok(CallToolResult::error(vec![Content::text("rerankerPrimaryK must be > 0")]));
                }
                file_config.defaults.reranker_primary_k = k as usize;
                changes.push(format!("rerankerPrimaryK={}", k));
            }

            if let Some(k) = args.reranker_secondary_k {
                if k == 0 {
                    return Ok(CallToolResult::error(vec![Content::text("rerankerSecondaryK must be > 0")]));
                }
                file_config.defaults.reranker_secondary_k = k as usize;
                changes.push(format!("rerankerSecondaryK={}", k));
            }

            if changes.is_empty() {
                return Ok(CallToolResult::error(vec![Content::text(
                    "no settings provided. Available: defaultEmbedder, rerankerEnabled, rerankerUseSecondary, rerankerPrimary, rerankerSecondary, rerankerPrimaryK, rerankerSecondaryK"
                )]));
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "defaults updated: {}",
            changes.join(", ")
        ))]))
    }

    async fn configure_chunker_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let mut changes = Vec::new();

        if let Some(max_tokens) = args.max_tokens {
            if max_tokens == 0 {
                return Ok(CallToolResult::error(vec![Content::text("maxTokens must be > 0")]));
            }
            self.state.indexer.set_chunk_max_tokens(max_tokens as usize);
            changes.push(format!("maxTokens={}", max_tokens));
        }

        if let Some(overlap) = args.overlap_tokens {
            let current_max = args.max_tokens
                .map(|v| v as usize)
                .unwrap_or_else(|| self.state.indexer.chunk_max_tokens());
            if overlap as usize >= current_max {
                return Ok(CallToolResult::error(vec![Content::text(
                    "overlapTokens must be less than maxTokens"
                )]));
            }
            self.state.indexer.set_chunk_overlap_tokens(overlap as usize);
            changes.push(format!("overlapTokens={}", overlap));
        }

        if let Some(max_bytes) = args.max_file_bytes {
            if max_bytes == 0 {
                return Ok(CallToolResult::error(vec![Content::text("maxFileBytes must be > 0")]));
            }
            changes.push(format!("maxFileBytes={}", max_bytes));
        }

        if changes.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(
                "no settings provided. Available: maxTokens, overlapTokens, maxFileBytes"
            )]));
        }

        let snapshot = {
            let mut config = self.state.config.lock().unwrap();
            let chunker = &mut config.config_mut().chunker;
            if let Some(max_tokens) = args.max_tokens {
                chunker.max_tokens = Some(max_tokens as usize);
            }
            if let Some(overlap) = args.overlap_tokens {
                chunker.overlap_tokens = Some(overlap as usize);
            }
            if let Some(max_bytes) = args.max_file_bytes {
                chunker.max_file_bytes = Some(max_bytes);
            }
            config.persist_snapshot()
        };
        if let Err(err) = persist_snapshot(snapshot).await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to save config: {err}"
            ))]));
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "chunker settings updated: {} (reindex required to apply to existing data)",
            changes.join(", ")
        ))]))
    }

    async fn configure_qdrant_set(&self, args: ConfigureArgs) -> Result<CallToolResult, McpError> {
        let mut changes = Vec::new();

        {
            let mut config = self.state.config.lock().unwrap();
            let mut file_config = config.file_config();

            if let Some(url) = args.url {
                file_config.qdrant.url = url.clone();
                changes.push(format!("url={}", url));
            }

            if let Some(collection) = args.collection {
                file_config.qdrant.collection = collection.clone();
                changes.push(format!("collection={}", collection));
            }

            if let Some(meta) = args.meta_collection {
                file_config.qdrant.meta_collection = Some(meta.clone());
                changes.push(format!("metaCollection={}", meta));
            }

            if let Some(api_key_env) = args.api_key_env {
                file_config.qdrant.api_key_env = Some(api_key_env.clone());
                changes.push(format!("apiKeyEnv={}", api_key_env));
            }

            if changes.is_empty() {
                return Ok(CallToolResult::error(vec![Content::text(
                    "no settings provided. Available: url, collection, metaCollection, apiKeyEnv"
                )]));
            }

            if let Err(err) = config.set_file_config(file_config) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to save config: {err}"
                ))]));
            }
        }

        Ok(CallToolResult::success(vec![Content::text(format!(
            "qdrant settings updated: {} (restart may be required)",
            changes.join(", ")
        ))]))
    }
}

// ============================================================================
// Status Action Implementations
// ============================================================================

impl CodesearchServer {
    async fn status_overview(&self) -> Result<CallToolResult, McpError> {
        let config = self.state.config.lock().unwrap().config().clone();
        let config_source = self.state.config.lock().unwrap().source().to_string();
        let projects = self.state.indexer.list_projects().unwrap_or_default();
        let indexing_projects = self.state.indexer.indexing_projects();
        let watched = self.state.watchers.lock().unwrap().watched_projects();

        let mut lines = Vec::new();
        lines.push(format!("server: {}:{}", config.server.host, config.server.port));
        lines.push(format!("config: {}", config_source));
        lines.push(format!("projects: {} total, {} indexing, {} watching",
            projects.len(), indexing_projects.len(), watched.len()));
        lines.push(format!("default_embedder: {}", config.defaults.embedder));
        lines.push(format!("reranker: {} (primary={})",
            if config.defaults.reranker_enabled { "enabled" } else { "disabled" },
            config.defaults.reranker_primary));
        lines.push(format!("qdrant: {} (collection={})", config.qdrant.url, config.qdrant.collection));

        if !indexing_projects.is_empty() {
            lines.push(format!("currently_indexing: {}", indexing_projects.join(", ")));
        }

        match self.state.indexer.ensure_ready().await {
            Ok(()) => lines.push("qdrant_status: ok".to_string()),
            Err(err) => lines.push(format!("qdrant_status: error ({})", err)),
        }

        Ok(CallToolResult::success(vec![Content::text(lines.join("\n"))]))
    }

    async fn status_jobs(&self) -> Result<CallToolResult, McpError> {
        let jobs = self.state.jobs.list();
        if jobs.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text("no jobs")]));
        }

        let mut lines = Vec::new();
        for job in &jobs {
            let target = job.project.clone().unwrap_or_else(|| job.projects.join(", "));
            if let Some(error) = &job.error {
                lines.push(format!(
                    "{} | {} | status={} | target={} | error={}",
                    job.id, job.kind, job.status, target, error
                ));
            } else {
                lines.push(format!(
                    "{} | {} | status={} | target={}",
                    job.id, job.kind, job.status, target
                ));
            }
        }

        Ok(CallToolResult {
            content: vec![Content::text(lines.join("\n"))],
            structured_content: Some(json!(jobs)),
            is_error: Some(false),
            meta: None,
        })
    }

    async fn status_job(&self, args: StatusArgs) -> Result<CallToolResult, McpError> {
        let job_id = match args.job_id {
            Some(id) => id,
            None => return Ok(CallToolResult::error(vec![Content::text("jobId is required")])),
        };

        let job = match self.state.jobs.get(&job_id) {
            Some(job) => job,
            None => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "job not found: {}",
                    job_id
                ))]));
            }
        };

        let target = job.project.clone().unwrap_or_else(|| job.projects.join(", "));
        let message = if let Some(error) = &job.error {
            format!(
                "{} | {} | status={} | target={} | started={} | finished={} | error={}",
                job.id, job.kind, job.status, target, job.started_at,
                job.finished_at.as_deref().unwrap_or("running"), error
            )
        } else {
            format!(
                "{} | {} | status={} | target={} | started={} | finished={}",
                job.id, job.kind, job.status, target, job.started_at,
                job.finished_at.as_deref().unwrap_or("running")
            )
        };

        Ok(CallToolResult {
            content: vec![Content::text(message)],
            structured_content: Some(json!(job)),
            is_error: Some(false),
            meta: None,
        })
    }

    async fn status_diagnostics(&self) -> Result<CallToolResult, McpError> {
        let config = self.state.config.lock().unwrap().config().clone();
        let now = std::time::Instant::now();

        let mut activity_rows = Vec::new();
        for snapshot in self.state.indexer.activity_snapshot() {
            let idle = now.saturating_duration_since(snapshot.last_activity);
            activity_rows.push(json!({
                "project": snapshot.project,
                "idleSecs": idle.as_secs(),
                "filesSeen": snapshot.files_seen,
            }));
        }

        let mut progress_rows = Vec::new();
        for snapshot in self.state.indexer.progress_snapshot() {
            let idle = now.saturating_duration_since(snapshot.last_update);
            progress_rows.push(json!({
                "project": snapshot.project,
                "phase": snapshot.phase,
                "step": snapshot.step,
                "idleSecs": idle.as_secs(),
                "entriesSeen": snapshot.entries_seen,
                "filesSeen": snapshot.files_seen,
                "filesIndexed": snapshot.files_indexed,
                "lastPath": snapshot.last_path,
                "currentBytes": snapshot.current_bytes,
                "currentChunks": snapshot.current_chunks,
            }));
        }

        let watched_projects = self.state.watchers.lock().unwrap().watched_projects();
        let jobs = self.state.jobs.list();

        let embedder_metrics = self.state.embedders.snapshot();
        let vector_metrics = self.state.vector_metrics.snapshot();
        let rate_limit = self.state.indexer.embedder_rate_limit_snapshot();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let embedder_inflight_age_ms = if embedder_metrics.in_flight > 0 {
            now_ms.saturating_sub(embedder_metrics.last_start_ms)
        } else {
            0
        };
        let vector_inflight_age_ms = if vector_metrics.in_flight > 0 {
            now_ms.saturating_sub(vector_metrics.last_start_ms)
        } else {
            0
        };
        let reranker_settings = self.state.config.lock().unwrap().reranker_settings();

        let structured = json!({
            "embedder": {
                "default": config.defaults.embedder,
                "profiles": config.embedders.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                "metrics": {
                    "started": embedder_metrics.started,
                    "succeeded": embedder_metrics.succeeded,
                    "failed": embedder_metrics.failed,
                    "inFlight": embedder_metrics.in_flight,
                    "lastStartMs": embedder_metrics.last_start_ms,
                    "lastFinishMs": embedder_metrics.last_finish_ms,
                    "lastError": embedder_metrics.last_error,
                    "inFlightAgeMs": embedder_inflight_age_ms,
                },
                "rateLimit": rate_limit,
            },
            "chunker": {
                "maxTokens": self.state.indexer.chunk_max_tokens(),
                "overlapTokens": self.state.indexer.chunk_overlap_tokens(),
                "maxFileBytes": config.chunker.max_file_bytes,
            },
            "reranker": {
                "enabled": reranker_settings.enabled,
                "useSecondary": reranker_settings.use_top10,
                "primary": reranker_settings.primary,
                "secondary": reranker_settings.secondary,
                "primaryK": reranker_settings.primary_k,
                "secondaryK": reranker_settings.secondary_k,
            },
            "vectorStore": {
                "metrics": {
                    "started": vector_metrics.started,
                    "succeeded": vector_metrics.succeeded,
                    "failed": vector_metrics.failed,
                    "inFlight": vector_metrics.in_flight,
                    "lastStartMs": vector_metrics.last_start_ms,
                    "lastFinishMs": vector_metrics.last_finish_ms,
                    "lastError": vector_metrics.last_error,
                    "lastOp": vector_metrics.last_op,
                    "inFlightAgeMs": vector_inflight_age_ms,
                    "ops": vector_metrics.ops,
                }
            },
            "qdrant": {
                "url": config.qdrant.url,
                "collection": config.qdrant.collection,
            },
            "watching": {
                "count": watched_projects.len(),
                "projects": watched_projects,
            },
            "indexingProjects": self.state.indexer.indexing_projects(),
            "activity": activity_rows,
            "progress": progress_rows,
            "jobs": jobs,
        });

        Ok(CallToolResult {
            content: vec![Content::text("diagnostics collected")],
            structured_content: Some(structured),
            is_error: Some(false),
            meta: None,
        })
    }
}

// ============================================================================
// Index Action Implementations
// ============================================================================

impl CodesearchServer {
    async fn index_cleanup(&self, args: IndexArgs) -> Result<CallToolResult, McpError> {
        let dry_run = args.dry_run.unwrap_or(false);
        let configured = match self.state.indexer.list_projects() {
            Ok(projects) => projects,
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to list projects: {err}"
                ))]));
            }
        };
        let configured_names: HashSet<String> = configured.into_iter().map(|p| p.name).collect();

        let metadata_projects = match self.state.metadata.list_projects() {
            Ok(projects) => projects,
            Err(err) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to list metadata projects: {err}"
                ))]));
            }
        };

        let mut unknown: Vec<String> = metadata_projects
            .into_iter()
            .filter(|name| !configured_names.contains(name))
            .collect();
        unknown.sort();

        if unknown.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text("no cleanup needed")]));
        }

        if dry_run {
            let message = format!(
                "cleanup dry-run: would remove {} project(s): {}",
                unknown.len(),
                unknown.join(", ")
            );
            return Ok(CallToolResult {
                content: vec![Content::text(message)],
                structured_content: Some(json!({
                    "dryRun": true,
                    "projects": unknown
                })),
                is_error: Some(false),
                meta: None,
            });
        }

        let mut removed = Vec::new();
        for project in &unknown {
            if let Err(err) = self.state.indexer.delete_project(project).await {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to delete project {}: {err}",
                    project
                ))]));
            }
            if let Err(err) = self.state.metadata.delete_project(project) {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "failed to purge metadata for {}: {err}",
                    project
                ))]));
            }
            removed.push(project.clone());
        }

        if let Err(err) = self.state.metadata.flush() {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "failed to flush metadata: {err}"
            ))]));
        }

        let message = format!(
            "cleanup removed {} project(s): {}",
            removed.len(),
            removed.join(", ")
        );
        Ok(CallToolResult {
            content: vec![Content::text(message)],
            structured_content: Some(json!({
                "dryRun": false,
                "projects": removed
            })),
            is_error: Some(false),
            meta: None,
        })
    }

    async fn index_reset(&self, args: IndexArgs) -> Result<CallToolResult, McpError> {
        let confirm = args.confirm.unwrap_or_default();
        if confirm != "RESET" {
            return Ok(CallToolResult::error(vec![Content::text(
                "reset requires confirm=\"RESET\""
            )]));
        }

        let indexing_projects = self.state.indexer.indexing_projects();
        if !indexing_projects.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "cannot reset while indexing is active: {}",
                indexing_projects.join(", ")
            ))]));
        }

        if let Err(err) = self.state.indexer.reset_index().await {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "reset failed: {err}"
            ))]));
        }

        Ok(CallToolResult::success(vec![Content::text(
            "reset completed: collection recreated and metadata cleared"
        )]))
    }
}

// ============================================================================
// HTTP Server
// ============================================================================

pub async fn serve_stdio(state: McpState) -> anyhow::Result<()> {
    let server = CodesearchServer::new(state);
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

pub async fn serve_http(state: McpState) -> anyhow::Result<()> {
    serve_streamable_http(state).await
}

pub async fn serve_sse(state: McpState) -> anyhow::Result<()> {
    serve_streamable_http(state).await
}

pub async fn serve_both(state: McpState) -> anyhow::Result<()> {
    serve_streamable_http(state).await
}

async fn serve_streamable_http(state: McpState) -> anyhow::Result<()> {
    let config = state.config.lock().unwrap().config().clone();
    let addr = format!("{}:{}", config.server.host, config.server.port);
    let service_state = Arc::new(state);
    let service_factory = {
        let state = service_state.clone();
        move || Ok(CodesearchServer::with_state(state.clone()))
    };
    let stateless_service: StreamableHttpService<CodesearchServer, LocalSessionManager> =
        StreamableHttpService::new(
            service_factory.clone(),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig {
                stateful_mode: false,
                cancellation_token: CancellationToken::new(),
                ..StreamableHttpServerConfig::default()
            },
        );
    let stateful_service: StreamableHttpService<CodesearchServer, LocalSessionManager> =
        StreamableHttpService::new(
            service_factory,
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig {
                stateful_mode: true,
                cancellation_token: CancellationToken::new(),
                ..StreamableHttpServerConfig::default()
            },
        );

    let app = Router::new()
        .nest_service("/sse", stateless_service)
        .nest_service("/mcp", stateful_service)
        .route("/health", get(health_handler))
        .merge(ui::router(service_state.clone()));

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health_handler() -> StatusCode {
    StatusCode::OK
}

// ============================================================================
// Utility Functions
// ============================================================================

fn tool_result_with_meta(text: String, indexing: bool, indexing_projects: Vec<String>) -> CallToolResult {
    let mut meta = Meta::new();
    meta.insert("indexing".to_string(), json!(indexing));
    meta.insert("indexingProjects".to_string(), json!(indexing_projects));
    CallToolResult {
        content: vec![Content::text(text)],
        structured_content: None,
        is_error: Some(false),
        meta: Some(meta),
    }
}

fn job_started_result(message: String, job: &JobInfo) -> CallToolResult {
    let mut meta = Meta::new();
    meta.insert("jobId".to_string(), json!(job.id));
    meta.insert("jobStatus".to_string(), json!(job.status));
    meta.insert("job".to_string(), json!(job));
    CallToolResult {
        content: vec![Content::text(message)],
        structured_content: None,
        is_error: Some(false),
        meta: Some(meta),
    }
}

fn get_project(state: &McpState, name: &str) -> Option<ProjectConfig> {
    state
        .indexer
        .list_projects()
        .ok()?
        .into_iter()
        .find(|project| project.name == name)
}

fn search_indexing_info(state: &McpState, projects: Option<&[String]>) -> (bool, Vec<String>) {
    if let Some(projects) = projects {
        let mut indexing_projects = Vec::new();
        for project in projects {
            if state.indexer.is_indexing(project) {
                indexing_projects.push(project.clone());
            }
        }
        let indexing = !indexing_projects.is_empty();
        return (indexing, indexing_projects);
    }

    let projects = state.indexer.indexing_projects();
    let indexing = !projects.is_empty();
    (indexing, projects)
}
