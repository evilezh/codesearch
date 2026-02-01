use crate::chunker::Chunker;
use crate::config::ConfigStore;
use crate::constants::{OPENAI_MAX_INPUTS, OPENAI_MAX_INPUT_TOKENS, OPENAI_MAX_TOTAL_TOKENS};
use crate::core::{Chunk, ChunkMeta, ProjectConfig, ProjectState, SearchFilters, SearchResult, VectorPoint, VectorStore, RateLimitSnapshot, Embedder};
use crate::embedder::EmbedderRegistry;
use crate::metadata::MetadataStore;
use crate::reranker::Reranker;
use crate::utils::{chunk_id, hash_file, normalize_path_separators, now_iso};
use anyhow::Context;
use ignore::{DirEntry, WalkBuilder};
use ignore::gitignore::Gitignore;
use serde_json::json;
use futures::stream::{self, StreamExt};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tiktoken_rs::{cl100k_base, get_bpe_from_model};
use tracing::{debug, info};
use tokio_util::sync::CancellationToken;

const DEFAULT_EMBED_BATCH_SIZE: usize = 64;
const DEFAULT_EMBED_CONCURRENCY: usize = 2;

struct EmbedBatchSettings {
    batch_size: usize,
    max_concurrency: usize,
    provider: String,
    model: String,
    batch_max_tokens: Option<usize>,
}

const SUPPORTED_EXTENSIONS: &[&str] = &[
    "js", "jsx", "ts", "tsx",
    "java", "kt", "kts", "groovy", "gradle",
    "cs", "csx", "ps1", "psm1", "psd1",
    "go",
    "c", "h", "cpp", "hpp", "cc", "cxx", "hxx", "hh",
    "py", "pyi",
    "rs",
    "sh", "bash", "zsh",
    "yaml", "yml", "json", "md", "txt", "log",
    "toml", "xml", "ini", "cfg", "conf", "properties", "html", "htm", "css",
    "tf", "tfvars", "hcl",
];
const IGNORED_DIR_NAMES: &[&str] = &[
    ".git", ".hg", ".svn",
    "node_modules",
    "target", "dist", "build", "out",
    ".cache", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".expo",
    "coverage",
    "test-reports", "test-results", "reports", "playwright-report", "allure-results", "allure-report",
    "logs", "tmp", "temp",
    ".terraform", ".terragrunt-cache",
    ".gradle",
    ".idea", ".vscode",
    ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox",
];
const IGNORED_FILE_NAMES: &[&str] = &[
    ".DS_Store",
    "Thumbs.db",
    ".eslintcache",
    ".stylelintcache",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "poetry.lock",
];
const IGNORED_FILE_SUFFIXES: &[&str] = &[
    ".min.js",
    ".min.mjs",
    ".min.cjs",
    ".min.css",
    ".map",
    ".tsbuildinfo",
];

#[derive(Clone, Copy)]
struct ActivityState {
    last_activity: Instant,
    files_seen: u64,
}

struct PendingFileState {
    file_hash: String,
    remaining_chunks: usize,
}

enum PreparedFile {
    Unchanged,
    Skipped,
    Empty { file_hash: String },
    Chunks { file_hash: String, chunks: Vec<Chunk> },
}

#[derive(Clone)]
pub struct ActivitySnapshot {
    pub project: String,
    pub last_activity: Instant,
    pub files_seen: u64,
}

#[derive(Clone)]
struct ProgressState {
    phase: String,
    step: Option<String>,
    last_update: Instant,
    entries_seen: u64,
    files_seen: u64,
    files_indexed: u64,
    last_path: Option<String>,
    current_bytes: Option<u64>,
    current_chunks: Option<u64>,
}

#[derive(Clone)]
pub struct ProgressSnapshot {
    pub project: String,
    pub phase: String,
    pub step: Option<String>,
    pub last_update: Instant,
    pub entries_seen: u64,
    pub files_seen: u64,
    pub files_indexed: u64,
    pub last_path: Option<String>,
    pub current_bytes: Option<u64>,
    pub current_chunks: Option<u64>,
}

pub struct Indexer {
    config: Arc<Mutex<ConfigStore>>,
    metadata: MetadataStore,
    embedders: Arc<EmbedderRegistry>,
    vector_store: Arc<dyn VectorStore>,
    chunker: Arc<Mutex<Chunker>>,
    reranker: Arc<Reranker>,
    project_filter: ProjectFilter,
    indexing: Arc<Mutex<HashMap<String, usize>>>,
    activity: Arc<Mutex<HashMap<String, ActivityState>>>,
    progress: Arc<Mutex<HashMap<String, ProgressState>>>,
}

#[derive(Debug)]
pub struct IndexCancelled;

impl std::fmt::Display for IndexCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "indexing cancelled")
    }
}

impl std::error::Error for IndexCancelled {}

#[derive(Clone, Default)]
pub struct ProjectFilter {
    include: Option<HashSet<String>>,
    exclude: HashSet<String>,
}

impl ProjectFilter {
    pub fn new(include: Vec<String>, exclude: Vec<String>) -> Self {
        let include = if include.is_empty() {
            None
        } else {
            Some(include.into_iter().collect())
        };
        let exclude = exclude.into_iter().collect();
        Self { include, exclude }
    }

    fn allows(&self, name: &str) -> bool {
        if self.exclude.contains(name) {
            return false;
        }
        if let Some(include) = &self.include {
            return include.contains(name);
        }
        true
    }

    fn filter_projects(&self, projects: Vec<ProjectConfig>) -> Vec<ProjectConfig> {
        projects
            .into_iter()
            .filter(|project| self.allows(&project.name))
            .collect()
    }
}

fn check_cancel(token: &CancellationToken) -> anyhow::Result<()> {
    if token.is_cancelled() {
        return Err(IndexCancelled.into());
    }
    Ok(())
}

impl Indexer {
    pub fn new(
        config: Arc<Mutex<ConfigStore>>,
        metadata: MetadataStore,
        embedders: Arc<EmbedderRegistry>,
        vector_store: Arc<dyn VectorStore>,
        chunker: Chunker,
        reranker: Arc<Reranker>,
        project_filter: ProjectFilter,
    ) -> Self {
        Self {
            config,
            metadata,
            embedders,
            vector_store,
            chunker: Arc::new(Mutex::new(chunker)),
            reranker,
            project_filter,
            indexing: Arc::new(Mutex::new(HashMap::new())),
            activity: Arc::new(Mutex::new(HashMap::new())),
            progress: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn ensure_ready(&self) -> anyhow::Result<()> {
        self.vector_store.ensure_collection().await
    }

    pub async fn reset_index(&self) -> anyhow::Result<()> {
        self.vector_store.reset_collection().await?;
        self.metadata.clear_all()?;
        self.metadata.flush()?;
        Ok(())
    }

    pub fn list_projects(&self) -> anyhow::Result<Vec<ProjectConfig>> {
        let config = self.config.lock().unwrap();
        Ok(self.project_filter.filter_projects(
            config.config().projects.clone(),
        ))
    }

    fn project_exists(&self, name: &str) -> bool {
        if !self.project_filter.allows(name) {
            return false;
        }
        let config = self.config.lock().unwrap();
        config.config().projects.iter().any(|project| project.name == name)
    }

    pub async fn index_all(&self) -> anyhow::Result<()> {
        self.index_all_with_cancel(CancellationToken::new()).await
    }

    pub async fn index_all_with_cancel(&self, token: CancellationToken) -> anyhow::Result<()> {
        let projects = self.list_projects()?;
        for project in projects {
            check_cancel(&token)?;
            if let Err(err) = self.index_project_with_cancel(&project, token.clone()).await {
                if err.downcast_ref::<IndexCancelled>().is_some() && !token.is_cancelled() {
                    continue;
                }
                return Err(err);
            }
        }
        Ok(())
    }

    async fn prepare_file(
        &self,
        project: &ProjectConfig,
        relative_path: &str,
        full_path: &Path,
    ) -> anyhow::Result<PreparedFile> {
        self.record_activity(&project.name, 0);
        self.set_progress_step(&project.name, "read");
        if let Some(max_bytes) = self.max_file_bytes()
            && let Ok(metadata) = std::fs::metadata(full_path)
            && metadata.len() > max_bytes
        {
            debug!(
                "skip large file project={} path={} bytes={} limit={}",
                project.name,
                relative_path,
                metadata.len(),
                max_bytes
            );
            self.vector_store
                .delete_by_project_path(&project.name, relative_path)
                .await?;
            self.metadata.delete_path(&project.name, relative_path)?;
            self.record_activity(&project.name, 1);
            return Ok(PreparedFile::Skipped);
        }
        let bytes = match std::fs::read(full_path) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.record_activity(&project.name, 1);
                return Ok(PreparedFile::Skipped);
            }
        };
        self.set_progress_current_bytes(&project.name, bytes.len() as u64);
        self.set_progress_step(&project.name, "hash");
        let file_hash = hash_file(&bytes);

        if let Some(existing) = self.metadata.get_file_hash(&project.name, relative_path)
            && existing == file_hash
        {
            self.record_activity(&project.name, 1);
            return Ok(PreparedFile::Unchanged);
        }

        let content = String::from_utf8_lossy(&bytes).to_string();

        self.set_progress_step(&project.name, "delete");
        self.vector_store
            .delete_by_project_path(&project.name, relative_path)
            .await?;
        self.metadata.delete_path(&project.name, relative_path)?;

        self.set_progress_step(&project.name, "chunk");
        let chunks = {
            let guard = self.chunker.lock().unwrap();
            guard.chunk_file(&project.name, relative_path, &content)
        };
        self.set_progress_current_chunks(&project.name, chunks.len() as u64);
        if chunks.is_empty() {
            return Ok(PreparedFile::Empty { file_hash });
        }

        Ok(PreparedFile::Chunks { file_hash, chunks })
    }

    async fn flush_pending_chunks(
        &self,
        project: &ProjectConfig,
        embedder: Arc<dyn crate::core::Embedder>,
        pending_chunks: &mut Vec<Chunk>,
        pending_files: &mut HashMap<String, PendingFileState>,
        settings: &EmbedBatchSettings,
        token: &CancellationToken,
    ) -> anyhow::Result<()> {
        if pending_chunks.is_empty() {
            return Ok(());
        }

        check_cancel(token)?;
        self.set_progress_step(&project.name, "embed");
        let embeddings = self
            .embed_chunks_batched(embedder.clone(), pending_chunks, settings, token)
            .await?;

        let mut points = Vec::with_capacity(pending_chunks.len());
        let mut completed_files = Vec::new();
        for (chunk, vector) in pending_chunks.iter().cloned().zip(embeddings.into_iter()) {
            let payload = json!({
                "project": chunk.project,
                "path": chunk.path,
                "language": chunk.language,
                "start_line": chunk.start_line,
                "end_line": chunk.end_line,
                "chunk_hash": chunk.chunk_hash,
                "file_hash": chunk.file_hash,
                "content": chunk.content,
            });

            points.push(VectorPoint {
                id: chunk_id(&chunk.chunk_hash),
                vector,
                payload,
            });

            self.metadata.set_chunk_meta(
                &project.name,
                &chunk.path,
                &ChunkMeta {
                    start_line: chunk.start_line,
                    end_line: chunk.end_line,
                    language: chunk.language,
                    chunk_hash: chunk.chunk_hash,
                },
            )?;

            if let Some(state) = pending_files.get_mut(&chunk.path) {
                state.remaining_chunks = state.remaining_chunks.saturating_sub(1);
                if state.remaining_chunks == 0 {
                    completed_files.push((chunk.path.clone(), state.file_hash.clone()));
                }
            }
        }

        self.set_progress_step(&project.name, "upsert");
        check_cancel(token)?;
        self.vector_store.upsert(points).await?;
        self.set_progress_step(&project.name, "metadata");

        for (path, file_hash) in completed_files {
            self.metadata.set_file_hash(&project.name, &path, &file_hash)?;
            self.record_activity(&project.name, 1);
            self.record_progress_files_indexed(&project.name, 1);
            pending_files.remove(&path);
        }

        pending_chunks.clear();
        Ok(())
    }

    pub async fn index_project(&self, project: &ProjectConfig) -> anyhow::Result<()> {
        self.index_project_with_cancel(project, CancellationToken::new()).await
    }

    pub async fn index_project_with_cancel(
        &self,
        project: &ProjectConfig,
        token: CancellationToken,
    ) -> anyhow::Result<()> {
        check_cancel(&token)?;
        if !self.project_exists(&project.name) {
            return Err(IndexCancelled.into());
        }
        let _guard = self.start_indexing(&project.name);
        self.ensure_ready().await?;
        let root = &project.path;
        let root = root.canonicalize().with_context(|| format!("invalid project path {}", root.display()))?;
        info!("index_project start project={} root={}", project.name, root.display());

        self.init_progress(&project.name, "scan");
        let embedder_name = {
            let guard = self.config.lock().unwrap();
            guard.resolve_project_embedder(project)?
        };
        let settings = self.embed_settings(&embedder_name)?;
        let embedder = self
            .embedders
            .get(&embedder_name)
            .ok_or_else(|| anyhow::anyhow!("embedder not found: {}", embedder_name))?;
        let use_token_packing = settings.provider == "openai";
        let tokenizer = if use_token_packing {
            Some(
                get_bpe_from_model(&settings.model)
                    .or_else(|_| cl100k_base())
                    .context("failed to init tokenizer for token packing")?,
            )
        } else {
            None
        };
        let max_total_tokens = if use_token_packing {
            settings
                .batch_max_tokens
                .unwrap_or(OPENAI_MAX_TOTAL_TOKENS)
                .clamp(1, OPENAI_MAX_TOTAL_TOKENS)
        } else {
            0
        };
        let mut pending_chunks = Vec::new();
        let mut pending_files: HashMap<String, PendingFileState> = HashMap::new();
        let mut pending_tokens = 0usize;
        let mut pending_inputs = 0usize;
        let mut current_paths = HashSet::new();
        let walker = WalkBuilder::new(&root)
            .hidden(false)
            .follow_links(false)
            .git_ignore(true)
            .git_exclude(true)
            .git_global(true)
            .ignore(true)
            .filter_entry(|entry| !should_skip_entry(entry))
            .build();

        let mut existence_check = 0usize;
        for entry in walker {
            check_cancel(&token)?;
            existence_check = existence_check.saturating_add(1);
            if existence_check % 128 == 0 && !self.project_exists(&project.name) {
                return Err(IndexCancelled.into());
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            if !entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            self.record_progress_entry(&project.name, path);
            if is_ignored_file_name(path) {
                continue;
            }
            if !is_supported_path(path) {
                continue;
            }

            let relative_path = match relative_path_for(&root, path) {
                Some(relative_path) => relative_path,
                None => continue,
            };
            if is_ignored_relative_path(Path::new(&relative_path)) {
                continue;
            }

            current_paths.insert(relative_path.clone());

            self.record_progress_files_seen(&project.name, 1);
            match self.prepare_file(project, &relative_path, path).await? {
                PreparedFile::Unchanged | PreparedFile::Skipped => {
                    self.record_progress_files_indexed(&project.name, 1);
                }
                PreparedFile::Empty { file_hash } => {
                    self.metadata.set_file_hash(&project.name, &relative_path, &file_hash)?;
                    self.record_activity(&project.name, 1);
                    self.record_progress_files_indexed(&project.name, 1);
                }
                PreparedFile::Chunks { file_hash, chunks } => {
                    pending_files.insert(
                        relative_path.clone(),
                        PendingFileState {
                            file_hash,
                            remaining_chunks: chunks.len(),
                        },
                    );
                    for chunk in chunks {
                        if use_token_packing {
                            let tokens = tokenizer
                                .as_ref()
                                .expect("tokenizer missing")
                                .encode_ordinary(&chunk.content)
                                .len();
                            if tokens > OPENAI_MAX_INPUT_TOKENS {
                                return Err(anyhow::anyhow!(
                                    "chunk exceeds max input tokens ({} > {})",
                                    tokens,
                                    OPENAI_MAX_INPUT_TOKENS
                                ));
                            }
                            if tokens > max_total_tokens {
                                return Err(anyhow::anyhow!(
                                    "chunk exceeds max batch tokens ({} > {})",
                                    tokens,
                                    max_total_tokens
                                ));
                            }
                            if !pending_chunks.is_empty()
                                && (pending_inputs >= OPENAI_MAX_INPUTS
                                    || pending_tokens + tokens > max_total_tokens)
                            {
                                self.flush_pending_chunks(
                                    project,
                                    embedder.clone(),
                                    &mut pending_chunks,
                                    &mut pending_files,
                                    &settings,
                                    &token,
                                )
                                .await?;
                                pending_tokens = 0;
                                pending_inputs = 0;
                            }
                            pending_tokens += tokens;
                        } else if !pending_chunks.is_empty()
                            && pending_chunks.len() >= settings.batch_size
                        {
                            self.flush_pending_chunks(
                                project,
                                embedder.clone(),
                                &mut pending_chunks,
                                &mut pending_files,
                                &settings,
                                &token,
                            )
                            .await?;
                            pending_tokens = 0;
                            pending_inputs = 0;
                        }
                        pending_inputs = pending_inputs.saturating_add(1);
                        pending_chunks.push(chunk);
                    }
                }
            }
        }

        self.flush_pending_chunks(
            project,
            embedder.clone(),
            &mut pending_chunks,
            &mut pending_files,
            &settings,
            &token,
        )
        .await?;

        self.set_progress_phase(&project.name, "reconcile");
        check_cancel(&token)?;
        self.reconcile_removed(&project.name, &current_paths).await?;
        self.set_progress_phase(&project.name, "complete");
        let timestamp = now_iso();
        self.metadata
            .set_project_state(&project.name, &ProjectState { last_indexed_at: Some(timestamp.clone()) })?;
        self.metadata.flush()?;
        info!(
            "index_project complete project={} files={} last_indexed={}",
            project.name,
            current_paths.len(),
            timestamp
        );
        Ok(())
    }

    pub async fn index_paths(&self, project: &ProjectConfig, paths: &[PathBuf]) -> anyhow::Result<()> {
        self.index_paths_with_cancel(project, paths, CancellationToken::new()).await
    }

    pub async fn index_paths_with_cancel(
        &self,
        project: &ProjectConfig,
        paths: &[PathBuf],
        token: CancellationToken,
    ) -> anyhow::Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        check_cancel(&token)?;
        if !self.project_exists(&project.name) {
            return Err(IndexCancelled.into());
        }
        let _guard = self.start_indexing(&project.name);
        self.ensure_ready().await?;
        self.init_progress(&project.name, "watch");
        let root = &project.path;
        let root = root.canonicalize().with_context(|| format!("invalid project path {}", root.display()))?;
        let embedder_name = {
            let guard = self.config.lock().unwrap();
            guard.resolve_project_embedder(project)?
        };
        let settings = self.embed_settings(&embedder_name)?;
        let embedder = self
            .embedders
            .get(&embedder_name)
            .ok_or_else(|| anyhow::anyhow!("embedder not found: {}", embedder_name))?;
        let use_token_packing = settings.provider == "openai";
        let tokenizer = if use_token_packing {
            Some(
                get_bpe_from_model(&settings.model)
                    .or_else(|_| cl100k_base())
                    .context("failed to init tokenizer for token packing")?,
            )
        } else {
            None
        };
        let max_total_tokens = if use_token_packing {
            settings
                .batch_max_tokens
                .unwrap_or(OPENAI_MAX_TOTAL_TOKENS)
                .clamp(1, OPENAI_MAX_TOTAL_TOKENS)
        } else {
            0
        };
        let mut pending_chunks = Vec::new();
        let mut pending_files: HashMap<String, PendingFileState> = HashMap::new();
        let mut pending_tokens = 0usize;
        let mut pending_inputs = 0usize;
        let mut touched = false;
        debug!(
            "index_paths start project={} paths={}",
            project.name,
            paths.len()
        );

        for path in paths {
            check_cancel(&token)?;
            if !self.project_exists(&project.name) {
                return Err(IndexCancelled.into());
            }
            let relative_path = match relative_path_for(&root, path) {
                Some(relative_path) => relative_path,
                None => continue,
            };
            let full_path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                root.join(path)
            };

            if is_ignored_relative_path(Path::new(&relative_path)) {
                self.delete_path_and_prefix(&project.name, &relative_path).await?;
                touched = true;
                continue;
            }

            if is_gitignored(&root, &full_path) {
                self.delete_path_and_prefix(&project.name, &relative_path).await?;
                touched = true;
                continue;
            }

            if !full_path.exists() {
                self.delete_path_and_prefix(&project.name, &relative_path).await?;
                touched = true;
                continue;
            }

            if full_path.is_dir() {
                continue;
            }

            if is_ignored_file_name(&full_path) {
                self.delete_path_and_prefix(&project.name, &relative_path).await?;
                touched = true;
                continue;
            }

            if !is_supported_path(&full_path) {
                self.delete_path_and_prefix(&project.name, &relative_path).await?;
                touched = true;
                continue;
            }

            self.record_progress_entry(&project.name, &full_path);
            self.record_progress_files_seen(&project.name, 1);
            match self.prepare_file(project, &relative_path, &full_path).await? {
                PreparedFile::Unchanged | PreparedFile::Skipped => {
                    self.record_progress_files_indexed(&project.name, 1);
                }
                PreparedFile::Empty { file_hash } => {
                    self.metadata.set_file_hash(&project.name, &relative_path, &file_hash)?;
                    self.record_activity(&project.name, 1);
                    self.record_progress_files_indexed(&project.name, 1);
                }
                PreparedFile::Chunks { file_hash, chunks } => {
                    pending_files.insert(
                        relative_path.clone(),
                        PendingFileState {
                            file_hash,
                            remaining_chunks: chunks.len(),
                        },
                    );
                    for chunk in chunks {
                        if use_token_packing {
                            let tokens = tokenizer
                                .as_ref()
                                .expect("tokenizer missing")
                                .encode_ordinary(&chunk.content)
                                .len();
                            if tokens > OPENAI_MAX_INPUT_TOKENS {
                                return Err(anyhow::anyhow!(
                                    "chunk exceeds max input tokens ({} > {})",
                                    tokens,
                                    OPENAI_MAX_INPUT_TOKENS
                                ));
                            }
                            if tokens > max_total_tokens {
                                return Err(anyhow::anyhow!(
                                    "chunk exceeds max batch tokens ({} > {})",
                                    tokens,
                                    max_total_tokens
                                ));
                            }
                            if !pending_chunks.is_empty()
                                && (pending_inputs >= OPENAI_MAX_INPUTS
                                    || pending_tokens + tokens > max_total_tokens)
                            {
                                self.flush_pending_chunks(
                                    project,
                                    embedder.clone(),
                                    &mut pending_chunks,
                                    &mut pending_files,
                                    &settings,
                                    &token,
                                )
                                .await?;
                                pending_tokens = 0;
                                pending_inputs = 0;
                            }
                            pending_tokens += tokens;
                        } else if !pending_chunks.is_empty()
                            && pending_chunks.len() >= settings.batch_size
                        {
                            self.flush_pending_chunks(
                                project,
                                embedder.clone(),
                                &mut pending_chunks,
                                &mut pending_files,
                                &settings,
                                &token,
                            )
                            .await?;
                            pending_tokens = 0;
                            pending_inputs = 0;
                        }
                        pending_inputs = pending_inputs.saturating_add(1);
                        pending_chunks.push(chunk);
                    }
                }
            }
            touched = true;
        }

        self.flush_pending_chunks(
            project,
            embedder.clone(),
            &mut pending_chunks,
            &mut pending_files,
            &settings,
            &token,
        )
        .await?;

        if touched {
            let timestamp = now_iso();
            self.metadata
                .set_project_state(&project.name, &ProjectState { last_indexed_at: Some(timestamp.clone()) })?;
            self.metadata.flush()?;
            debug!(
                "index_paths updated project={} last_indexed={}",
                project.name,
                timestamp
            );
        } else {
            debug!("index_paths no changes project={}", project.name);
        }

        Ok(())
    }

    pub async fn search(&self, query: &str, filters: &SearchFilters) -> anyhow::Result<Vec<SearchResult>> {
        let mut query_text = String::from("search_code: ");
        query_text.push_str(query);

        let mut results = Vec::new();
        let groups = self.group_projects_by_embedder(filters)?;
        for (embedder_name, projects) in groups {
            let embedder = self
                .embedders
                .get(&embedder_name)
                .ok_or_else(|| anyhow::anyhow!("embedder not found: {}", embedder_name))?;
            let embeddings = embedder.embed(&[query_text.clone()]).await?;
            let vector = embeddings.into_iter().next().context("missing embedding")?;
            let mut group_filters = filters.clone();
            group_filters.projects = Some(projects);
            let mut group_results = self.vector_store.search(vector, &group_filters).await?;
            results.append(&mut group_results);
        }

        if !filters.path_filters.is_empty() {
            let filters_lower: Vec<String> = filters.path_filters.iter().map(|f| f.to_string()).collect();
            results.retain(|result| {
                filters_lower.iter().any(|f| result.path.contains(f))
            });
        }

        let use_reranker = filters.use_reranker.unwrap_or_else(|| {
            let guard = self.config.lock().unwrap();
            guard.reranker_settings().enabled
        });
        if use_reranker {
            self.reranker.rerank(query, results).await
        } else {
            Ok(results)
        }
    }

    pub async fn search_batch(&self, queries: &[(String, SearchFilters)]) -> anyhow::Result<Vec<Vec<SearchResult>>> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }

        let mut results_batch = Vec::with_capacity(queries.len());
        for (query, filters) in queries.iter() {
            let mut results = Vec::new();
            let groups = self.group_projects_by_embedder(filters)?;
            for (embedder_name, projects) in groups {
                let embedder = self
                    .embedders
                    .get(&embedder_name)
                    .ok_or_else(|| anyhow::anyhow!("embedder not found: {}", embedder_name))?;
                let mut text = String::from("search_code: ");
                text.push_str(query);
                let embeddings = embedder.embed(&[text]).await?;
                let vector = embeddings.into_iter().next().context("missing embedding")?;
                let mut group_filters = filters.clone();
                group_filters.projects = Some(projects);
                let mut group_results = self.vector_store.search(vector, &group_filters).await?;
                results.append(&mut group_results);
            }
            if !filters.path_filters.is_empty() {
                let filters_lower: Vec<String> = filters.path_filters.iter().map(|f| f.to_string()).collect();
                results.retain(|result| {
                    filters_lower.iter().any(|f| result.path.contains(f))
                });
            }
            let use_reranker = filters.use_reranker.unwrap_or_else(|| {
                let guard = self.config.lock().unwrap();
                guard.reranker_settings().enabled
            });
            if use_reranker {
                let reranked = self.reranker.rerank(query, results).await?;
                results_batch.push(reranked);
            } else {
                results_batch.push(results);
            }
        }

        Ok(results_batch)
    }

    fn group_projects_by_embedder(
        &self,
        filters: &SearchFilters,
    ) -> anyhow::Result<HashMap<String, Vec<String>>> {
        let mut projects = self.list_projects()?;
        if let Some(targets) = &filters.projects {
            projects.retain(|project| targets.contains(&project.name));
        }

        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        for project in projects {
            let embedder_name = {
                let guard = self.config.lock().unwrap();
                guard.resolve_project_embedder(&project)?
            };
            groups.entry(embedder_name).or_default().push(project.name);
        }
        Ok(groups)
    }

    pub async fn delete_project(&self, project: &str) -> anyhow::Result<()> {
        self.vector_store.delete_by_project(project).await?;
        let paths = self.metadata.list_paths(project)?;
        for path in paths {
            self.metadata.delete_path(project, &path)?;
        }
        self.metadata.flush()?;
        Ok(())
    }

    pub fn is_indexing(&self, project: &str) -> bool {
        let guard = self.indexing.lock().unwrap();
        guard.get(project).copied().unwrap_or(0) > 0
    }

    pub fn indexing_projects(&self) -> Vec<String> {
        let guard = self.indexing.lock().unwrap();
        guard
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub fn embedder_rate_limit_snapshot(&self) -> Option<RateLimitSnapshot> {
        self.embedders
            .rate_limit_snapshot(self.embedders.default_name())
    }

    pub fn chunk_max_tokens(&self) -> usize {
        let guard = self.chunker.lock().unwrap();
        guard.max_tokens()
    }

    pub fn set_chunk_max_tokens(&self, max_tokens: usize) {
        let mut guard = self.chunker.lock().unwrap();
        guard.set_max_tokens(max_tokens);
    }

    pub fn chunk_overlap_tokens(&self) -> usize {
        let guard = self.chunker.lock().unwrap();
        guard.overlap_tokens()
    }

    pub fn set_chunk_overlap_tokens(&self, overlap_tokens: usize) {
        let mut guard = self.chunker.lock().unwrap();
        guard.set_overlap_tokens(overlap_tokens);
    }

    pub fn max_file_bytes(&self) -> Option<u64> {
        let config = self.config.lock().unwrap();
        config.config().chunker.max_file_bytes
    }

    pub fn activity_snapshot(&self) -> Vec<ActivitySnapshot> {
        let guard = self.activity.lock().unwrap();
        guard
            .iter()
            .map(|(project, state)| ActivitySnapshot {
                project: project.clone(),
                last_activity: state.last_activity,
                files_seen: state.files_seen,
            })
            .collect()
    }

    pub fn progress_snapshot(&self) -> Vec<ProgressSnapshot> {
        let guard = self.progress.lock().unwrap();
        guard
            .iter()
            .map(|(project, state)| ProgressSnapshot {
                project: project.clone(),
                phase: state.phase.clone(),
                step: state.step.clone(),
                last_update: state.last_update,
                entries_seen: state.entries_seen,
                files_seen: state.files_seen,
                files_indexed: state.files_indexed,
                last_path: state.last_path.clone(),
                current_bytes: state.current_bytes,
                current_chunks: state.current_chunks,
            })
            .collect()
    }

    async fn reconcile_removed(&self, project: &str, current_paths: &HashSet<String>) -> anyhow::Result<()> {
        let existing_paths = self.metadata.list_paths(project)?;
        for path in existing_paths {
            if !current_paths.contains(&path) {
                self.vector_store.delete_by_project_path(project, &path).await?;
                self.metadata.delete_path(project, &path)?;
            }
        }
        Ok(())
    }

    async fn delete_path_and_prefix(&self, project: &str, relative_path: &str) -> anyhow::Result<()> {
        self.vector_store.delete_by_project_path(project, relative_path).await?;
        self.metadata.delete_path(project, relative_path)?;

        let prefix = relative_path.trim_end_matches('/');
        if prefix.is_empty() {
            return Ok(());
        }
        let prefix = format!("{}/", prefix);
        let paths = self.metadata.list_paths(project)?;
        for path in paths {
            if path.starts_with(&prefix) {
                self.vector_store.delete_by_project_path(project, &path).await?;
                self.metadata.delete_path(project, &path)?;
            }
        }

        Ok(())
    }

    fn start_indexing(&self, project: &str) -> IndexingGuard {
        let mut guard = self.indexing.lock().unwrap();
        let entry = guard.entry(project.to_string()).or_insert(0);
        *entry += 1;
        self.record_activity(project, 0);
        IndexingGuard {
            project: project.to_string(),
            indexing: Arc::clone(&self.indexing),
        }
    }

    fn record_activity(&self, project: &str, files_delta: u64) {
        let mut guard = self.activity.lock().unwrap();
        let now = Instant::now();
        let entry = guard.entry(project.to_string()).or_insert(ActivityState {
            last_activity: now,
            files_seen: 0,
        });
        entry.last_activity = now;
        entry.files_seen = entry.files_seen.saturating_add(files_delta);
    }

    fn init_progress(&self, project: &str, phase: &str) {
        let mut guard = self.progress.lock().unwrap();
        guard.insert(
            project.to_string(),
            ProgressState {
                phase: phase.to_string(),
                step: None,
                last_update: Instant::now(),
                entries_seen: 0,
                files_seen: 0,
                files_indexed: 0,
                last_path: None,
                current_bytes: None,
                current_chunks: None,
            },
        );
    }

    fn set_progress_phase(&self, project: &str, phase: &str) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.phase = phase.to_string();
            state.last_update = Instant::now();
        }
    }

    fn set_progress_step(&self, project: &str, step: &str) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.step = Some(step.to_string());
            state.last_update = Instant::now();
        }
    }

    fn record_progress_entry(&self, project: &str, path: &Path) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.entries_seen = state.entries_seen.saturating_add(1);
            state.last_update = Instant::now();
            state.last_path = Some(normalize_path_separators(path.to_string_lossy().as_ref()));
            state.current_bytes = None;
            state.current_chunks = None;
        }
    }

    fn record_progress_files_seen(&self, project: &str, delta: u64) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.files_seen = state.files_seen.saturating_add(delta);
            state.last_update = Instant::now();
        }
    }

    fn record_progress_files_indexed(&self, project: &str, delta: u64) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.files_indexed = state.files_indexed.saturating_add(delta);
            state.last_update = Instant::now();
        }
    }

    fn set_progress_current_bytes(&self, project: &str, bytes: u64) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.current_bytes = Some(bytes);
            state.last_update = Instant::now();
        }
    }

    fn set_progress_current_chunks(&self, project: &str, chunks: u64) {
        let mut guard = self.progress.lock().unwrap();
        if let Some(state) = guard.get_mut(project) {
            state.current_chunks = Some(chunks);
            state.last_update = Instant::now();
        }
    }

    fn embed_settings(&self, embedder_name: &str) -> anyhow::Result<EmbedBatchSettings> {
        let config = self.config.lock().unwrap();
        let profile = config
            .config()
            .embedders
            .iter()
            .find(|profile| profile.name == embedder_name)
            .ok_or_else(|| anyhow::anyhow!("embedder profile not found: {}", embedder_name))?
            .clone();
        let resolved = config.resolve_embedder_config(embedder_name)?;
        let batch_size = profile.batch_size.unwrap_or(DEFAULT_EMBED_BATCH_SIZE).max(1);
        let max_concurrency = profile
            .max_concurrency
            .unwrap_or(DEFAULT_EMBED_CONCURRENCY)
            .max(1);
        Ok(EmbedBatchSettings {
            batch_size,
            max_concurrency,
            provider: resolved.provider,
            model: profile.model,
            batch_max_tokens: profile.batch_max_tokens,
        })
    }

    async fn embed_chunks_batched(
        &self,
        embedder: Arc<dyn crate::core::Embedder>,
        chunks: &[Chunk],
        settings: &EmbedBatchSettings,
        token: &CancellationToken,
    ) -> anyhow::Result<Vec<Vec<f32>>> {
        if chunks.is_empty() {
            return Ok(Vec::new());
        }

        check_cancel(token)?;
        let batches = self.build_embed_batches(chunks, settings)?;

        let total_batches = batches.len();
        let embedder = Arc::clone(&embedder);

        let results = stream::iter(batches.into_iter().map(|(idx, texts)| {
            let embedder = Arc::clone(&embedder);
            let token = token.clone();
            async move {
                check_cancel(&token)?;
                let embeddings = embedder.embed(&texts).await?;
                if embeddings.len() != texts.len() {
                    return Err(anyhow::anyhow!("embedding count mismatch"));
                }
                Ok::<_, anyhow::Error>((idx, embeddings))
            }
        }))
        .buffer_unordered(settings.max_concurrency)
        .collect::<Vec<_>>()
        .await;

        let mut ordered: Vec<Option<Vec<Vec<f32>>>> = vec![None; total_batches];
        for result in results {
            let (idx, embeddings) = result?;
            ordered[idx] = Some(embeddings);
        }

        let mut merged = Vec::with_capacity(chunks.len());
        for batch in ordered {
            let embeddings = batch.ok_or_else(|| anyhow::anyhow!("missing embeddings batch"))?;
            merged.extend(embeddings);
        }

        Ok(merged)
    }

    fn build_embed_batches(
        &self,
        chunks: &[Chunk],
        settings: &EmbedBatchSettings,
    ) -> anyhow::Result<Vec<(usize, Vec<String>)>> {
        let provider = settings.provider.as_str();
        let use_token_packing = provider == "openai";
        if use_token_packing {
            let max_total_tokens = settings
                .batch_max_tokens
                .unwrap_or(OPENAI_MAX_TOTAL_TOKENS)
                .min(OPENAI_MAX_TOTAL_TOKENS);
            return build_batches_by_tokens(chunks, &settings.model, max_total_tokens);
        }

        Ok(chunks
            .chunks(settings.batch_size)
            .enumerate()
            .map(|(idx, slice)| {
                let texts = slice.iter().map(|c| c.content.clone()).collect::<Vec<_>>();
                (idx, texts)
            })
            .collect())
    }
}

fn build_batches_by_tokens(
    chunks: &[Chunk],
    model: &str,
    max_total_tokens: usize,
) -> anyhow::Result<Vec<(usize, Vec<String>)>> {
    let tokenizer = get_bpe_from_model(model)
        .or_else(|_| cl100k_base())
        .context("failed to init tokenizer for token packing")?;

    let max_input_tokens = OPENAI_MAX_INPUT_TOKENS.max(1);
    let max_total_tokens = max_total_tokens.max(1);
    let mut batches = Vec::new();
    let mut current = Vec::new();
    let mut current_tokens = 0usize;

    for chunk in chunks {
        let tokens = tokenizer.encode_ordinary(&chunk.content).len();
        if tokens > max_input_tokens {
            return Err(anyhow::anyhow!(
                "chunk exceeds max input tokens ({} > {})",
                tokens,
                max_input_tokens
            ));
        }
        if tokens > max_total_tokens {
            return Err(anyhow::anyhow!(
                "chunk exceeds max batch tokens ({} > {})",
                tokens,
                max_total_tokens
            ));
        }

        if !current.is_empty()
            && (current_tokens + tokens > max_total_tokens || current.len() >= OPENAI_MAX_INPUTS)
        {
            let idx = batches.len();
            batches.push((idx, current));
            current = Vec::new();
            current_tokens = 0;
        }

        current.push(chunk.content.clone());
        current_tokens += tokens;

        if current.len() >= OPENAI_MAX_INPUTS {
            let idx = batches.len();
            batches.push((idx, current));
            current = Vec::new();
            current_tokens = 0;
        }
    }

    if !current.is_empty() {
        let idx = batches.len();
        batches.push((idx, current));
    }

    Ok(batches)
}

struct IndexingGuard {
    project: String,
    indexing: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for IndexingGuard {
    fn drop(&mut self) {
        let mut guard = self.indexing.lock().unwrap();
        if let Some(count) = guard.get_mut(&self.project) {
            if *count > 1 {
                *count -= 1;
            } else {
                guard.remove(&self.project);
            }
        }
    }
}

fn is_supported_path(path: &Path) -> bool {
    let ext = match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => ext.to_lowercase(),
        None => return false,
    };
    SUPPORTED_EXTENSIONS.contains(&ext.as_str())
}

fn is_ignored_file_name(path: &Path) -> bool {
    let name = match path.file_name().and_then(|name| name.to_str()) {
        Some(name) => name,
        None => return false,
    };
    if IGNORED_FILE_NAMES.iter().any(|ignored| ignored.eq_ignore_ascii_case(name)) {
        return true;
    }
    IGNORED_FILE_SUFFIXES
        .iter()
        .any(|suffix| name.to_ascii_lowercase().ends_with(suffix))
}

fn should_skip_entry(entry: &DirEntry) -> bool {
    if let Some(file_type) = entry.file_type()
        && file_type.is_dir()
    {
        return is_ignored_dir_name(entry.file_name());
    }
    false
}

fn is_ignored_relative_path(path: &Path) -> bool {
    path.components().any(|component| {
        if let std::path::Component::Normal(name) = component {
            is_ignored_dir_name(name)
        } else {
            false
        }
    })
}

fn is_ignored_dir_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    IGNORED_DIR_NAMES
        .iter()
        .any(|ignored| ignored.eq_ignore_ascii_case(name.as_ref()))
}

fn is_gitignored(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let mut decision = ignore::Match::None;
    let is_dir = path.is_dir();

    let (global, _) = Gitignore::global();
    let global_match = global.matched_path_or_any_parents(path, is_dir);
    if !global_match.is_none() {
        decision = global_match.map(|_| ());
    }

    let info_exclude = root.join(".git").join("info").join("exclude");
    if info_exclude.is_file() {
        let (gi, _) = Gitignore::new(&info_exclude);
        let matched = gi.matched_path_or_any_parents(path, is_dir);
        if !matched.is_none() {
            decision = matched.map(|_| ());
        }
    }

    for dir in gitignore_dirs(root, relative) {
        let gitignore = dir.join(".gitignore");
        if gitignore.is_file() {
            let (gi, _) = Gitignore::new(&gitignore);
            let matched = gi.matched_path_or_any_parents(path, is_dir);
            if !matched.is_none() {
                decision = matched.map(|_| ());
            }
        }

        let ignore = dir.join(".ignore");
        if ignore.is_file() {
            let (gi, _) = Gitignore::new(&ignore);
            let matched = gi.matched_path_or_any_parents(path, is_dir);
            if !matched.is_none() {
                decision = matched.map(|_| ());
            }
        }
    }

    decision.is_ignore()
}

fn gitignore_dirs(root: &Path, relative: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut current = root.to_path_buf();
    dirs.push(current.clone());
    let parent = relative.parent().unwrap_or(Path::new(""));
    for component in parent.components() {
        current.push(component);
        dirs.push(current.clone());
    }
    dirs
}

fn relative_path_for(root: &Path, path: &Path) -> Option<String> {
    if path.is_absolute() {
        if let Ok(rel) = path.strip_prefix(root) {
            return Some(normalize_path_separators(rel.to_string_lossy().as_ref()));
        }
        if cfg!(windows) {
            let root_lossy = root.to_string_lossy();
            let path_lossy = path.to_string_lossy();
            let root_str = strip_windows_prefix(&root_lossy);
            let path_str = strip_windows_prefix(&path_lossy);
            let root_norm = normalize_path_separators(root_str).trim_end_matches('/').to_string();
            let path_norm = normalize_path_separators(path_str);
            let root_prefix = format!("{}/", root_norm);
            if path_norm.to_lowercase().starts_with(&root_prefix.to_lowercase()) {
                let rel = path_norm[root_prefix.len()..].to_string();
                return Some(rel);
            }
        }
        return None;
    }

    Some(normalize_path_separators(path.to_string_lossy().as_ref()))
}

#[cfg(windows)]
fn strip_windows_prefix(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

#[cfg(not(windows))]
fn strip_windows_prefix(path: &str) -> &str {
    path
}
