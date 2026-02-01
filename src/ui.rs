use crate::config::{load_from_qdrant, persist_snapshot};
use crate::core::{AppConfig, ProjectConfig, SearchFilters};
use crate::logs;
use crate::metrics::SearchMetricsSnapshot;
use crate::mcp::{JobInfo, McpState};
use crate::utils::{grpc_url_for_qdrant, translate_project_path};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Json;
use axum::Router;
use qdrant_client::qdrant::{
    CollectionInfo, CollectionStatus, GetCollectionInfoRequest, CollectionExistsRequest,
};
use qdrant_client::Qdrant;
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{BroadcastStream, IntervalStream};
use tower_http::cors::{Any, CorsLayer};

#[derive(RustEmbed)]
#[folder = "ui/out"]
struct UiAssets;

#[derive(Clone, Serialize)]
pub struct UiProject {
    pub name: String,
    pub path: String,
    pub watch: bool,
    pub indexing: bool,
    pub last_indexed: String,
    pub file_count: usize,
    pub chunk_count: usize,
    pub embedder: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct UiActivity {
    pub project: String,
    pub last_activity_ms_ago: u64,
    pub files_seen: u64,
}

#[derive(Clone, Serialize)]
pub struct UiProgress {
    pub project: String,
    pub phase: String,
    pub step: Option<String>,
    pub last_update_ms_ago: u64,
    pub entries_seen: u64,
    pub files_seen: u64,
    pub files_indexed: u64,
    pub last_path: Option<String>,
    pub current_bytes: Option<u64>,
    pub current_chunks: Option<u64>,
}

#[derive(Clone, Serialize)]
pub struct UiConfigSnapshot {
    pub server_host: String,
    pub server_port: u16,
    pub qdrant_url: String,
    pub qdrant_collection: String,
    pub chunk_max_tokens: usize,
    pub chunk_overlap_tokens: usize,
    pub max_file_bytes: Option<u64>,
    pub defaults_embedder: String,
    pub reranker_enabled: bool,
    pub reranker_use_top10: bool,
    pub reranker_primary: String,
    pub reranker_secondary: Option<String>,
    pub reranker_primary_k: usize,
    pub reranker_secondary_k: usize,
    pub providers: Vec<crate::core::ProviderConfig>,
    pub embedders: Vec<crate::core::EmbedderProfile>,
    pub rerankers: Vec<crate::core::RerankerProfile>,
}

#[derive(Clone, Serialize)]
pub struct UiQdrantInfo {
    pub status: Option<String>,
    pub optimizer_status: Option<String>,
    pub segments_count: u64,
    pub points_count: Option<u64>,
    pub indexed_vectors_count: Option<u64>,
}

#[derive(Clone, Serialize)]
pub struct UiSessionSnapshot {
    pub openai_key_set: bool,
    pub openai_key_source: String,
    pub anthropic_key_set: bool,
}

#[derive(Clone, Serialize)]
pub struct UiSnapshot {
    pub now_ms: u64,
    pub config: UiConfigSnapshot,
    pub projects: Vec<UiProject>,
    pub activity: Vec<UiActivity>,
    pub progress: Vec<UiProgress>,
    pub jobs: Vec<JobInfo>,
    pub embedder: crate::embedder::EmbedderMetricsSnapshot,
    pub vector: crate::vectorstore::VectorMetricsSnapshot,
    pub rate_limit: Option<crate::core::RateLimitSnapshot>,
    pub search: SearchMetricsSnapshot,
    pub qdrant: Option<UiQdrantInfo>,
    pub session: UiSessionSnapshot,
}

#[derive(Default)]
struct QdrantCache {
    last_fetch_ms: u64,
    info: Option<UiQdrantInfo>,
}

#[derive(Default)]
struct ProjectsCache {
    last_fetch_ms: u64,
    projects: Vec<UiProject>,
}

static QDRANT_CACHE: OnceLock<Mutex<QdrantCache>> = OnceLock::new();
static PROJECTS_CACHE: OnceLock<Mutex<ProjectsCache>> = OnceLock::new();
const QDRANT_CONNECT_TIMEOUT_SECS: u64 = 2;

#[derive(Debug, Deserialize)]
struct AddProjectRequest {
    name: String,
    path: String,
    watch: Option<bool>,
    embedder: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProjectEmbedderRequest {
    embedder: String,
    reindex: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct WatchRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct EmbedderSettingsRequest {
    profile: Option<String>,
    batch_size: Option<u64>,
    batch_max_tokens: Option<u64>,
    max_concurrency: Option<u64>,
    max_retries: Option<u32>,
    retry_backoff_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ChunkerSettingsRequest {
    max_tokens: Option<u64>,
    overlap_tokens: Option<u64>,
    max_file_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RerankerSettingsRequest {
    enabled: Option<bool>,
    use_top10: Option<bool>,
    primary: Option<String>,
    secondary: Option<String>,
    primary_k: Option<u64>,
    secondary_k: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ApiKeyRequest {
    api_key: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LogsQuery {
    tail: Option<usize>,
}

#[derive(Clone, Serialize)]
struct LogsResponse {
    content: String,
}

#[derive(Debug, Deserialize)]
struct QdrantTestRequest {
    connect: Option<bool>,
}

#[derive(Clone, Serialize)]
struct QdrantTestResponse {
    ok: bool,
    message: String,
    collections: Vec<String>,
    meta_collection: String,
    collection: String,
    meta_exists: bool,
    collection_exists: bool,
    meta_points: Option<u64>,
    collection_points: Option<u64>,
    loaded_projects: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct SearchRequest {
    query: String,
    projects: Option<Vec<String>>,
    path_filters: Option<Vec<String>>,
    min_score: Option<f32>,
    limit: Option<usize>,
    use_reranker: Option<bool>,
}

#[derive(Clone, Serialize)]
struct UiSearchResult {
    score: f32,
    project: String,
    path: String,
    start_line: usize,
    end_line: usize,
    language: String,
    content: String,
}

#[derive(Clone, Serialize)]
struct UiSearchResponse {
    took_ms: u64,
    indexing: bool,
    indexing_projects: Vec<String>,
    results: Vec<UiSearchResult>,
}

pub fn router(state: Arc<McpState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/api/metrics", get(api_metrics))
        .route("/api/projects", get(api_projects).post(api_add_project))
        .route("/api/projects/:name", delete(api_delete_project))
        .route("/api/projects/:name/embedder", post(api_set_project_embedder))
        .route("/api/projects/:name/watch", post(api_watch_project))
        .route("/api/projects/:name/index", post(api_index_project))
        .route("/api/index_all", post(api_index_all))
        .route("/api/jobs", get(api_jobs))
        .route("/api/search", post(api_search))
        .route("/api/settings/embedder", post(api_set_embedder_settings))
        .route("/api/settings/chunker", post(api_set_chunker_settings))
        .route("/api/settings/reranker", post(api_set_reranker_settings))
        .route("/api/session/openai_key", post(api_set_openai_key))
        .route("/api/config", get(api_get_config).post(api_set_config))
        .route("/api/logs", get(api_get_logs))
        .route("/api/qdrant/test", post(api_test_qdrant))
        .route("/events", get(api_events))
        .route("/events/logs", get(api_log_events))
        .route("/", get(ui_index))
        .route("/*path", get(ui_static))
        .with_state(state)
        .layer(cors)
}

async fn api_metrics(State(state): State<Arc<McpState>>) -> Result<Json<UiSnapshot>, StatusCode> {
    let snapshot = build_snapshot(&state).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(snapshot))
}

async fn api_projects(State(state): State<Arc<McpState>>) -> Result<Json<Vec<UiProject>>, StatusCode> {
    let projects = build_projects(&state).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(projects))
}

async fn api_jobs(State(state): State<Arc<McpState>>) -> Json<Vec<JobInfo>> {
    Json(state.jobs.list())
}

async fn api_add_project(
    State(state): State<Arc<McpState>>,
    Json(request): Json<AddProjectRequest>,
) -> Result<Json<JobInfo>, StatusCode> {
    let (path, _) = translate_project_path(&request.path);
    let watch = request.watch.unwrap_or(false);
    let default_embedder = state
        .config
        .lock()
        .unwrap()
        .config()
        .defaults
        .embedder
        .clone();
    let embedder_name = request
        .embedder
        .as_ref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default_embedder.clone());
    {
        let config = state.config.lock().unwrap();
        if !config
            .config()
            .embedders
            .iter()
            .any(|profile| profile.name == embedder_name)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let project = ProjectConfig {
        name: request.name.clone(),
        path: path.into(),
        watch,
        embedder: Some(embedder_name),
    };

    let snapshot = {
        let mut config = state.config.lock().unwrap();
        config.upsert_project(project.clone());
        config.persist_snapshot()
    };
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if watch {
        let mut watchers = state.watchers.lock().unwrap();
        watchers
            .set_watch(project.clone(), true, state.index_queue.clone())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    let job = state.index_queue.enqueue_project(project.clone());

    Ok(Json(job))
}

async fn api_delete_project(
    State(state): State<Arc<McpState>>,
    Path(name): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let snapshot = {
        let mut config = state.config.lock().unwrap();
        if !config.remove_project(&name) {
            return Err(StatusCode::NOT_FOUND);
        }
        config.persist_snapshot()
    };
    state.index_queue.cancel_by_project(&name);
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    state
        .indexer
        .delete_project(&name)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state.watchers.lock().unwrap().stop_watch(&name);
    Ok(StatusCode::NO_CONTENT)
}

async fn api_set_project_embedder(
    State(state): State<Arc<McpState>>,
    Path(name): Path<String>,
    Json(request): Json<ProjectEmbedderRequest>,
) -> Result<Response, StatusCode> {
    let embedder = request.embedder.trim().to_string();
    if embedder.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let (project, snapshot) = {
        let mut config = state.config.lock().unwrap();
        if !config
            .config()
            .embedders
            .iter()
            .any(|profile| profile.name == embedder)
        {
            return Err(StatusCode::BAD_REQUEST);
        }

        let project = config
            .config_mut()
            .projects
            .iter_mut()
            .find(|project| project.name == name)
            .ok_or(StatusCode::NOT_FOUND)?;
        project.embedder = Some(embedder.clone());
        let project = project.clone();
        let snapshot = config.persist_snapshot();
        (project, snapshot)
    };
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let should_reindex = request.reindex.unwrap_or(true);
    if !should_reindex {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }

    let job = state.index_queue.enqueue_project(project.clone());

    Ok(Json(job).into_response())
}

async fn api_watch_project(
    State(state): State<Arc<McpState>>,
    Path(name): Path<String>,
    Json(request): Json<WatchRequest>,
) -> Result<StatusCode, StatusCode> {
    let project = state
        .indexer
        .list_projects()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .find(|p| p.name == name)
        .ok_or(StatusCode::NOT_FOUND)?;

    let snapshot = {
        let mut config = state.config.lock().unwrap();
        config.set_project_watch(&name, request.enabled);
        config.persist_snapshot()
    };
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut watchers = state.watchers.lock().unwrap();
    watchers
        .set_watch(project, request.enabled, state.index_queue.clone())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn api_index_project(
    State(state): State<Arc<McpState>>,
    Path(name): Path<String>,
) -> Result<Json<JobInfo>, StatusCode> {
    let project = state
        .indexer
        .list_projects()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .find(|p| p.name == name)
        .ok_or(StatusCode::NOT_FOUND)?;

    let job = state.index_queue.enqueue_project(project.clone());

    Ok(Json(job))
}

async fn api_index_all(State(state): State<Arc<McpState>>) -> Result<Json<JobInfo>, StatusCode> {
    let projects = state
        .indexer
        .list_projects()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let project_names = projects.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    let job = state.index_queue.enqueue_all(project_names);
    Ok(Json(job))
}

async fn api_set_embedder_settings(
    State(state): State<Arc<McpState>>,
    Json(request): Json<EmbedderSettingsRequest>,
) -> Result<StatusCode, StatusCode> {
    if request.batch_size.is_none()
        && request.batch_max_tokens.is_none()
        && request.max_concurrency.is_none()
        && request.max_retries.is_none()
        && request.retry_backoff_ms.is_none()
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    {
        let mut config = state.config.lock().unwrap();
        let profile_name = request
            .profile
            .as_ref()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| config.config().defaults.embedder.clone());

        let mut file_config = config.file_config();
        let embedder = file_config
            .embedders
            .iter_mut()
            .find(|profile| profile.name == profile_name)
            .ok_or(StatusCode::BAD_REQUEST)?;

        if let Some(batch_size) = request.batch_size {
            if batch_size == 0 {
                return Err(StatusCode::BAD_REQUEST);
            }
            embedder.batch_size = Some(batch_size as usize);
        }
        if let Some(batch_max_tokens) = request.batch_max_tokens {
            if batch_max_tokens == 0 {
                return Err(StatusCode::BAD_REQUEST);
            }
            embedder.batch_max_tokens = Some(batch_max_tokens as usize);
        }
        if let Some(max_concurrency) = request.max_concurrency {
            if max_concurrency == 0 {
                return Err(StatusCode::BAD_REQUEST);
            }
            embedder.max_concurrency = Some(max_concurrency as usize);
        }
        if let Some(max_retries) = request.max_retries {
            embedder.max_retries = Some(max_retries);
        }
        if let Some(retry_backoff_ms) = request.retry_backoff_ms {
            embedder.retry_backoff_ms = Some(retry_backoff_ms);
        }

        config
            .set_file_config(file_config)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    Ok(StatusCode::NO_CONTENT)
}

async fn api_set_chunker_settings(
    State(state): State<Arc<McpState>>,
    Json(request): Json<ChunkerSettingsRequest>,
) -> Result<StatusCode, StatusCode> {
    if request.max_tokens.is_none()
        && request.overlap_tokens.is_none()
        && request.max_file_bytes.is_none()
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let max_tokens = request.max_tokens.map(|value| value as usize);
    let overlap_tokens = request.overlap_tokens.map(|value| value as usize);
    let max_file_bytes = request.max_file_bytes;

    if let Some(value) = max_tokens
        && value == 0
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Some(value) = overlap_tokens
        && max_tokens.unwrap_or_else(|| state.indexer.chunk_max_tokens()) <= value
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Some(value) = max_file_bytes
        && value == 0
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    if let Some(value) = max_tokens {
        state.indexer.set_chunk_max_tokens(value);
    }
    if let Some(value) = overlap_tokens {
        state.indexer.set_chunk_overlap_tokens(value);
    }

    let snapshot = {
        let mut config = state.config.lock().unwrap();
        let chunker = &mut config.config_mut().chunker;
        if let Some(value) = request.max_tokens {
            chunker.max_tokens = Some(value as usize);
        }
        if let Some(value) = request.overlap_tokens {
            chunker.overlap_tokens = Some(value as usize);
        }
        if let Some(value) = request.max_file_bytes {
            chunker.max_file_bytes = Some(value);
        }
        config.persist_snapshot()
    };
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn api_set_reranker_settings(
    State(state): State<Arc<McpState>>,
    Json(request): Json<RerankerSettingsRequest>,
) -> Result<StatusCode, StatusCode> {
    if request.enabled.is_none()
        && request.use_top10.is_none()
        && request.primary.is_none()
        && request.secondary.is_none()
        && request.primary_k.is_none()
        && request.secondary_k.is_none()
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    if let Some(value) = request.primary_k
        && value == 0
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Some(value) = request.secondary_k
        && value == 0
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let snapshot = {
        let mut config = state.config.lock().unwrap();
        let mut file_config = config.file_config();
        let rerankers = file_config.rerankers.clone();

        if let Some(enabled) = request.enabled {
            file_config.defaults.reranker_enabled = enabled;
        }
        if let Some(use_top10) = request.use_top10 {
            file_config.defaults.reranker_use_top10 = use_top10;
        }
        if let Some(primary) = request.primary {
            let trimmed = primary.trim();
            if trimmed.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            if !rerankers.iter().any(|profile| profile.name == trimmed) {
                return Err(StatusCode::BAD_REQUEST);
            }
            file_config.defaults.reranker_primary = trimmed.to_string();
        }
        if let Some(secondary) = request.secondary {
            let trimmed = secondary.trim();
            if trimmed.is_empty() {
                file_config.defaults.reranker_secondary = None;
            } else if rerankers.iter().any(|profile| profile.name == trimmed) {
                file_config.defaults.reranker_secondary = Some(trimmed.to_string());
            } else {
                return Err(StatusCode::BAD_REQUEST);
            }
        }
        if let Some(primary_k) = request.primary_k {
            file_config.defaults.reranker_primary_k = primary_k as usize;
        }
        if let Some(secondary_k) = request.secondary_k {
            file_config.defaults.reranker_secondary_k = secondary_k as usize;
        }

        if file_config.defaults.reranker_secondary_k > file_config.defaults.reranker_primary_k {
            file_config.defaults.reranker_secondary_k = file_config.defaults.reranker_primary_k;
        }

        config
            .set_file_config(file_config)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        config.config_mut().runtime = crate::core::RuntimeSettings::default();
        config.persist_snapshot()
    };
    persist_snapshot(snapshot)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn api_set_openai_key(
    State(state): State<Arc<McpState>>,
    Json(request): Json<ApiKeyRequest>,
) -> Result<StatusCode, StatusCode> {
    let key = request
        .api_key
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    state.api_keys.set_openai(key);
    Ok(StatusCode::NO_CONTENT)
}

async fn api_test_qdrant(
    State(state): State<Arc<McpState>>,
    Json(request): Json<QdrantTestRequest>,
) -> Result<Json<QdrantTestResponse>, Response> {
    let config = {
        let guard = state.config.lock().unwrap();
        guard.config().clone()
    };
    let grpc_url = grpc_url_for_qdrant(&config.qdrant.url)
        .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()).into_response())?;
    let mut builder = Qdrant::from_url(&grpc_url)
        .skip_compatibility_check()
        .connect_timeout(Duration::from_secs(QDRANT_CONNECT_TIMEOUT_SECS));
    if let Some(api_key) = &config.qdrant.api_key {
        builder = builder.api_key(api_key.clone());
    }
    let client = builder
        .build()
        .map_err(|err| (StatusCode::BAD_GATEWAY, err.to_string()).into_response())?;

    let collections = client
        .list_collections()
        .await
        .map(|response| {
            response
                .collections
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        })
        .map_err(|err| (StatusCode::BAD_GATEWAY, err.to_string()).into_response())?;

    let meta_collection = config
        .qdrant
        .meta_collection
        .clone()
        .unwrap_or_else(|| "codesearch_meta".to_string());
    let collection = config.qdrant.collection.clone();
    let meta_exists = client
        .collection_exists(CollectionExistsRequest {
            collection_name: meta_collection.clone(),
        })
        .await
        .unwrap_or(false);
    let collection_exists = client
        .collection_exists(CollectionExistsRequest {
            collection_name: collection.clone(),
        })
        .await
        .unwrap_or(false);

    let meta_points = if meta_exists {
        client
            .collection_info(GetCollectionInfoRequest {
                collection_name: meta_collection.clone(),
            })
            .await
            .ok()
            .and_then(|resp| resp.result)
            .and_then(|info| info.points_count)
    } else {
        None
    };
    let collection_points = if collection_exists {
        client
            .collection_info(GetCollectionInfoRequest {
                collection_name: collection.clone(),
            })
            .await
            .ok()
            .and_then(|resp| resp.result)
            .and_then(|info| info.points_count)
    } else {
        None
    };

    let mut loaded_projects = None;
    if request.connect.unwrap_or(false) {
        let snapshot = {
            let config_store = state.config.lock().unwrap();
            config_store.qdrant_snapshot()
        };
        if let Ok((runtime, projects)) = load_from_qdrant(snapshot).await {
            loaded_projects = Some(projects.len());
            let mut config_store = state.config.lock().unwrap();
            config_store.apply_loaded(runtime, projects);
        }
        refresh_watchers(&state)
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response())?;
        let _ = state.indexer.ensure_ready().await;
        if let Ok(projects) = state.indexer.list_projects() {
            if !projects.is_empty() {
                let project_names = projects.into_iter().map(|p| p.name).collect::<Vec<_>>();
                state.index_queue.enqueue_all(project_names);
            }
        }
    }

    Ok(Json(QdrantTestResponse {
        ok: true,
        message: "connected".to_string(),
        collections,
        meta_collection,
        collection,
        meta_exists,
        collection_exists,
        meta_points,
        collection_points,
        loaded_projects,
    }))
}

async fn api_get_logs(
    Query(query): Query<LogsQuery>,
) -> Result<Json<LogsResponse>, StatusCode> {
    let tail = query.tail.unwrap_or(5 * 1024 * 1024);
    let content = logs::tail(tail);
    Ok(Json(LogsResponse { content }))
}

async fn api_log_events() -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let receiver = logs::subscribe();
    let stream = BroadcastStream::new(receiver).filter_map(|item| match item {
        Ok(line) => Some(Ok(Event::default().data(line))),
        Err(_) => None,
    });

    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
}

async fn api_get_config(
    State(state): State<Arc<McpState>>,
) -> Result<Json<crate::core::FileConfig>, StatusCode> {
    let config = state.config.lock().unwrap().file_config();
    Ok(Json(config))
}

async fn api_set_config(
    State(state): State<Arc<McpState>>,
    Json(mut request): Json<crate::core::FileConfig>,
) -> Result<StatusCode, (StatusCode, String)> {
    let snapshot = {
        let mut config = state.config.lock().unwrap();
        let existing = config.file_config();
        request.server = existing.server.clone();
        if let Err(err) = config.set_file_config(request) {
            return Err((StatusCode::BAD_REQUEST, err.to_string()));
        }
        config.config_mut().runtime = crate::core::RuntimeSettings::default();
        config.persist_snapshot()
    };
    if let Err(err) = persist_snapshot(snapshot).await {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string()));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_search(
    State(state): State<Arc<McpState>>,
    Json(request): Json<SearchRequest>,
) -> Result<Json<UiSearchResponse>, StatusCode> {
    let query = request.query.trim();
    if query.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let projects = request.projects.filter(|items| !items.is_empty());
    let mut path_filters = request.path_filters.unwrap_or_default();
    path_filters.retain(|item| !item.trim().is_empty());
    let limit = request.limit.unwrap_or(10).clamp(1, 100);

    let filters = SearchFilters {
        projects: projects.clone(),
        path_filters,
        min_score: request.min_score,
        limit,
        use_reranker: request.use_reranker,
    };

    let started = Instant::now();
    let result = state.indexer.search(query, &filters).await;
    let took_ms = started.elapsed().as_millis() as u64;

    match result {
        Ok(results) => {
            let indexing_projects = state.indexer.indexing_projects();
            let response_results = results
                .into_iter()
                .map(|result| UiSearchResult {
                    score: result.score,
                    project: result.project,
                    path: result.path,
                    start_line: result.start_line,
                    end_line: result.end_line,
                    language: result.language,
                    content: result.content,
                })
                .collect::<Vec<_>>();

            let project_list = projects.unwrap_or_default();
            state.search_metrics.record_search(
                query,
                &project_list,
                took_ms,
                response_results.len(),
                true,
            );

            Ok(Json(UiSearchResponse {
                took_ms,
                indexing: !indexing_projects.is_empty(),
                indexing_projects,
                results: response_results,
            }))
        }
        Err(_) => {
            let project_list = projects.unwrap_or_default();
            state.search_metrics.record_search(query, &project_list, took_ms, 0, false);
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

async fn api_events(
    State(state): State<Arc<McpState>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let interval = IntervalStream::new(tokio::time::interval(Duration::from_secs(3)));
    let stream = interval.then(move |_| {
        let state = state.clone();
        async move {
            let payload = match build_snapshot(&state).await {
                Ok(snapshot) => serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string()),
                Err(_) => "{}".to_string(),
            };
            Ok(Event::default().event("snapshot").data(payload))
        }
    });

    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
}

async fn ui_index() -> Response {
    ui_asset_response("index.html")
}

async fn ui_static(Path(path): Path<String>) -> Response {
    let path = path.trim_start_matches('/');
    if path.is_empty() {
        return ui_asset_response("index.html");
    }

    if UiAssets::get(path).is_some() {
        return ui_asset_response(path);
    }

    let trimmed = path.trim_end_matches('/');
    if !trimmed.is_empty() {
        let candidate = format!("{}/index.html", trimmed);
        if UiAssets::get(candidate.as_str()).is_some() {
            return ui_asset_response(candidate.as_str());
        }
    }

    ui_asset_response("index.html")
}

fn ui_asset_response(path: &str) -> Response {
    let Some(asset) = UiAssets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Response::new(axum::body::Body::from(asset.data.into_owned()));
    let header_value = header::HeaderValue::from_str(&mime.to_string())
        .unwrap_or_else(|_| header::HeaderValue::from_static("application/octet-stream"));
    response.headers_mut().insert(header::CONTENT_TYPE, header_value);
    response
}

async fn build_snapshot(state: &Arc<McpState>) -> anyhow::Result<UiSnapshot> {
    let now_ms = now_ms();
    let config = state.config.lock().unwrap().config().clone();
    let projects = build_projects(state)?;
    let activity = build_activity(state);
    let progress = build_progress(state);
    let jobs = state.jobs.list();
    let embedder = state.embedders.snapshot();
    let vector = state.vector_metrics.snapshot();
    let rate_limit = state.indexer.embedder_rate_limit_snapshot();
    let search = state.search_metrics.snapshot();
    let qdrant = get_qdrant_info(&config).await;
    let openai_key_source = if state.api_keys.openai_set() {
        "session"
    } else if std::env::var("CODESEARCH_OPENAI_API_KEY").ok().filter(|v| !v.trim().is_empty()).is_some()
        || std::env::var("OPENAI_API_KEY").ok().filter(|v| !v.trim().is_empty()).is_some()
    {
        "env"
    } else {
        "none"
    };
    let session = UiSessionSnapshot {
        openai_key_set: openai_key_source != "none",
        openai_key_source: openai_key_source.to_string(),
        anthropic_key_set: state.api_keys.anthropic_set(),
    };
    let reranker_settings = state.config.lock().unwrap().reranker_settings();
    let config_snapshot = UiConfigSnapshot {
        server_host: config.server.host.clone(),
        server_port: config.server.port,
        qdrant_url: config.qdrant.url.clone(),
        qdrant_collection: config.qdrant.collection.clone(),
        chunk_max_tokens: state.indexer.chunk_max_tokens(),
        chunk_overlap_tokens: state.indexer.chunk_overlap_tokens(),
        max_file_bytes: state.indexer.max_file_bytes(),
        defaults_embedder: config.defaults.embedder.clone(),
        reranker_enabled: reranker_settings.enabled,
        reranker_use_top10: reranker_settings.use_top10,
        reranker_primary: reranker_settings.primary,
        reranker_secondary: reranker_settings.secondary,
        reranker_primary_k: reranker_settings.primary_k,
        reranker_secondary_k: reranker_settings.secondary_k,
        providers: config.providers.clone(),
        embedders: config.embedders.clone(),
        rerankers: config.rerankers.clone(),
    };

    Ok(UiSnapshot {
        now_ms,
        config: config_snapshot,
        projects,
        activity,
        progress,
        jobs,
        embedder,
        vector,
        rate_limit,
        search,
        qdrant,
        session,
    })
}

fn build_projects(state: &Arc<McpState>) -> anyhow::Result<Vec<UiProject>> {
    let cache = PROJECTS_CACHE.get_or_init(|| Mutex::new(ProjectsCache::default()));
    let now_ms = now_ms();
    {
        let guard = cache.lock().unwrap();
        if now_ms.saturating_sub(guard.last_fetch_ms) < 5_000 {
            return Ok(guard.projects.clone());
        }
    }

    let projects = build_projects_fresh(state)?;
    let mut guard = cache.lock().unwrap();
    guard.last_fetch_ms = now_ms;
    guard.projects = projects.clone();
    Ok(projects)
}

fn build_projects_fresh(state: &Arc<McpState>) -> anyhow::Result<Vec<UiProject>> {
    let mut projects = Vec::new();
    for project in state.indexer.list_projects()? {
        let state_info = state.metadata.get_project_state(&project.name).ok().flatten();
        let last_indexed = state_info
            .and_then(|s| s.last_indexed_at)
            .unwrap_or_else(|| "never".to_string());
        let watch = state.watchers.lock().unwrap().is_watching(&project.name);
        let indexing = state.indexer.is_indexing(&project.name);
        let file_count = state.metadata.count_paths(&project.name).unwrap_or(0);
        let chunk_count = state.metadata.count_chunks(&project.name).unwrap_or(0);
        projects.push(UiProject {
            name: project.name.clone(),
            path: project.path.display().to_string(),
            watch,
            indexing,
            last_indexed,
            file_count,
            chunk_count,
            embedder: project.embedder.clone(),
        });
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(projects)
}

fn build_activity(state: &Arc<McpState>) -> Vec<UiActivity> {
    let now = Instant::now();
    let mut items = state
        .indexer
        .activity_snapshot()
        .into_iter()
        .map(|entry| UiActivity {
            project: entry.project,
            last_activity_ms_ago: now.duration_since(entry.last_activity).as_millis() as u64,
            files_seen: entry.files_seen,
        })
        .collect::<Vec<_>>();
    items.sort_by(|a, b| a.project.cmp(&b.project));
    items
}

fn build_progress(state: &Arc<McpState>) -> Vec<UiProgress> {
    let now = Instant::now();
    let mut items = state
        .indexer
        .progress_snapshot()
        .into_iter()
        .map(|entry| UiProgress {
            project: entry.project,
            phase: entry.phase,
            step: entry.step,
            last_update_ms_ago: now.duration_since(entry.last_update).as_millis() as u64,
            entries_seen: entry.entries_seen,
            files_seen: entry.files_seen,
            files_indexed: entry.files_indexed,
            last_path: entry.last_path,
            current_bytes: entry.current_bytes,
            current_chunks: entry.current_chunks,
        })
        .collect::<Vec<_>>();
    items.sort_by(|a, b| a.project.cmp(&b.project));
    items
}

async fn get_qdrant_info(config: &AppConfig) -> Option<UiQdrantInfo> {
    let cache = QDRANT_CACHE.get_or_init(|| Mutex::new(QdrantCache::default()));
    let now_ms = now_ms();
    {
        let guard = cache.lock().unwrap();
        if now_ms.saturating_sub(guard.last_fetch_ms) < 10_000 {
            return guard.info.clone();
        }
    }

    let info = fetch_qdrant_info(config).await;
    let mut guard = cache.lock().unwrap();
    guard.last_fetch_ms = now_ms;
    guard.info = info.clone();
    info
}

async fn fetch_qdrant_info(config: &AppConfig) -> Option<UiQdrantInfo> {
    let grpc_url = grpc_url_for_qdrant(&config.qdrant.url).ok()?;
    let mut builder = Qdrant::from_url(&grpc_url)
        .skip_compatibility_check()
        .connect_timeout(Duration::from_secs(QDRANT_CONNECT_TIMEOUT_SECS));
    if let Some(api_key) = &config.qdrant.api_key {
        builder = builder.api_key(api_key.clone());
    }
    let client = builder.build().ok()?;
    let response = client
        .collection_info(GetCollectionInfoRequest {
            collection_name: config.qdrant.collection.clone(),
        })
        .await
        .ok()?;
    let info = response.result?;
    Some(map_collection_info(&info))
}

fn map_collection_info(info: &CollectionInfo) -> UiQdrantInfo {
    let status = CollectionStatus::try_from(info.status).ok().map(|value| format!("{value:?}"));
    UiQdrantInfo {
        status,
        optimizer_status: info.optimizer_status.as_ref().map(|value| format!("{value:?}")),
        segments_count: info.segments_count,
        points_count: info.points_count,
        indexed_vectors_count: info.indexed_vectors_count,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn refresh_watchers(state: &Arc<McpState>) -> anyhow::Result<()> {
    let projects = state.indexer.list_projects()?;
    let mut watchers = state.watchers.lock().unwrap();
    let current: std::collections::HashSet<String> =
        projects.iter().map(|p| p.name.clone()).collect();
    for name in watchers.watched_projects() {
        if !current.contains(&name) {
            watchers.stop_watch(&name);
        }
    }
    for project in projects {
        watchers.set_watch(project.clone(), project.watch, state.index_queue.clone())?;
    }
    Ok(())
}
