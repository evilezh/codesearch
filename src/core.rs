use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    pub path: PathBuf,
    pub watch: bool,
    #[serde(default)]
    pub embedder: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub api_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedderProfile {
    pub name: String,
    pub provider: String,
    pub model: String,
    pub dimension: usize,
    #[serde(default)]
    pub batch_size: Option<usize>,
    #[serde(default)]
    pub batch_max_tokens: Option<usize>,
    #[serde(default)]
    pub tpm_limit: Option<u64>,
    #[serde(default)]
    pub max_concurrency: Option<usize>,
    #[serde(default)]
    pub max_retries: Option<u32>,
    #[serde(default)]
    pub retry_backoff_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RerankerProfile {
    pub name: String,
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultsConfig {
    pub embedder: String,
    pub reranker_enabled: bool,
    pub reranker_use_top10: bool,
    pub reranker_primary: String,
    pub reranker_secondary: Option<String>,
    pub reranker_primary_k: usize,
    pub reranker_secondary_k: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RuntimeSettings {
    pub reranker_enabled: Option<bool>,
    pub reranker_use_top10: Option<bool>,
    pub reranker_primary: Option<String>,
    pub reranker_secondary: Option<String>,
    pub reranker_primary_k: Option<usize>,
    pub reranker_secondary_k: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedderConfig {
    pub provider: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub dimension: usize,
    pub batch_size: Option<usize>,
    pub batch_max_tokens: Option<usize>,
    pub tpm_limit: Option<u64>,
    pub max_concurrency: Option<usize>,
    pub max_retries: Option<u32>,
    pub retry_backoff_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantConfig {
    pub url: String,
    pub api_key: Option<String>,
    pub collection: String,
    #[serde(default)]
    pub meta_collection: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantFileConfig {
    pub url: String,
    pub collection: String,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub meta_collection: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageConfig {
    pub metadata_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChunkerConfig {
    pub max_tokens: Option<usize>,
    pub overlap_tokens: Option<usize>,
    pub max_file_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RerankerSettings {
    pub enabled: bool,
    pub use_top10: bool,
    pub primary: String,
    pub secondary: Option<String>,
    pub primary_k: usize,
    pub secondary_k: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub providers: Vec<ProviderConfig>,
    pub embedders: Vec<EmbedderProfile>,
    pub rerankers: Vec<RerankerProfile>,
    pub defaults: DefaultsConfig,
    pub runtime: RuntimeSettings,
    pub projects: Vec<ProjectConfig>,
    pub qdrant: QdrantConfig,
    pub storage: StorageConfig,
    pub server: ServerConfig,
    #[serde(default)]
    pub chunker: ChunkerConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileConfig {
    pub version: u32,
    pub providers: Vec<ProviderConfig>,
    pub embedders: Vec<EmbedderProfile>,
    pub rerankers: Vec<RerankerProfile>,
    pub defaults: DefaultsConfig,
    pub qdrant: QdrantFileConfig,
    pub storage: StorageConfig,
    pub server: ServerConfig,
    #[serde(default)]
    pub chunker: ChunkerConfig,
}

#[derive(Debug, Clone)]
pub struct Chunk {
    pub project: String,
    pub path: String,
    pub language: String,
    pub start_line: usize,
    pub end_line: usize,
    pub content: String,
    pub chunk_hash: String,
    pub file_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkMeta {
    pub start_line: usize,
    pub end_line: usize,
    pub language: String,
    pub chunk_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectState {
    pub last_indexed_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchFilters {
    pub projects: Option<Vec<String>>,
    pub path_filters: Vec<String>,
    pub min_score: Option<f32>,
    pub limit: usize,
    pub use_reranker: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub score: f32,
    pub project: String,
    pub path: String,
    pub start_line: usize,
    pub end_line: usize,
    pub language: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct VectorPoint {
    pub id: String,
    pub vector: Vec<f32>,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitSnapshot {
    pub limit_tpm: Option<u64>,
    pub used_tpm: u64,
    pub window_start_ms: u64,
    pub window_elapsed_ms: u64,
    pub window_remaining_ms: u64,
    pub last_rate_limit_ms: Option<u64>,
}

#[derive(Clone, Default)]
pub struct ApiKeyOverrides {
    openai: Arc<Mutex<Option<String>>>,
    anthropic: Arc<Mutex<Option<String>>>,
}

impl ApiKeyOverrides {
    pub fn openai(&self) -> Option<String> {
        self.openai.lock().unwrap().clone()
    }

    pub fn set_openai(&self, key: Option<String>) {
        *self.openai.lock().unwrap() = key;
    }

    pub fn openai_set(&self) -> bool {
        self.openai.lock().unwrap().is_some()
    }

    pub fn anthropic(&self) -> Option<String> {
        self.anthropic.lock().unwrap().clone()
    }

    pub fn set_anthropic(&self, key: Option<String>) {
        *self.anthropic.lock().unwrap() = key;
    }

    pub fn anthropic_set(&self) -> bool {
        self.anthropic.lock().unwrap().is_some()
    }
}

#[async_trait::async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>>;
    fn rate_limit_snapshot(&self) -> Option<RateLimitSnapshot> {
        None
    }
}

#[async_trait::async_trait]
pub trait VectorStore: Send + Sync {
    async fn ensure_collection(&self) -> anyhow::Result<()>;
    async fn reset_collection(&self) -> anyhow::Result<()>;
    async fn upsert(&self, points: Vec<VectorPoint>) -> anyhow::Result<()>;
    async fn search(&self, vector: Vec<f32>, filters: &SearchFilters) -> anyhow::Result<Vec<SearchResult>>;
    async fn delete_by_project(&self, project: &str) -> anyhow::Result<()>;
    async fn delete_by_project_path(&self, project: &str, path: &str) -> anyhow::Result<()>;
}
