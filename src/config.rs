use crate::core::{
    AppConfig, ChunkerConfig, DefaultsConfig, EmbedderConfig, EmbedderProfile, FileConfig,
    ProviderConfig, ProjectConfig, QdrantConfig, QdrantFileConfig, RerankerProfile, RerankerSettings,
    RuntimeSettings, ServerConfig, StorageConfig,
};
use anyhow::Context;
use qdrant_client::qdrant::{
    Condition, CreateCollectionBuilder, CreateFieldIndexCollectionBuilder, DeletePointsBuilder,
    Distance, FieldType, Filter, GetPointsBuilder, PointId, PointStruct, PointsIdsList,
    ScrollPointsBuilder, UpsertPointsBuilder, Value,
    value::Kind as ValueKind, VectorParamsBuilder,
};
use qdrant_client::{Payload, Qdrant};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue};
use std::collections::HashSet;
use std::env;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::task::block_in_place;
use tracing::warn;

const DEFAULT_META_COLLECTION: &str = "codesearch_meta";
const SETTINGS_POINT_KEY: &str = "settings";
const QDRANT_CONNECT_TIMEOUT_SECS: u64 = 2;

#[derive(Clone)]
pub struct ConfigStore {
    source: String,
    file_path: PathBuf,
    file_config: FileConfig,
    config: AppConfig,
    client: Qdrant,
    meta_collection: String,
    persist_settings: bool,
    persist_projects: bool,
}

#[derive(Clone)]
pub struct PersistSnapshot {
    runtime: RuntimeSettings,
    projects: Vec<ProjectConfig>,
    client: Qdrant,
    meta_collection: String,
    persist_settings: bool,
    persist_projects: bool,
}

#[derive(Clone)]
pub struct QdrantSnapshot {
    client: Qdrant,
    meta_collection: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedRerankerProfile {
    pub name: String,
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SettingsPayload {
    kind: String,
    runtime: RuntimeSettings,
}

#[derive(Debug, Serialize, Deserialize)]
struct ProjectPayload {
    kind: String,
    name: String,
    path: String,
    watch: bool,
    #[serde(default)]
    embedder: Option<String>,
}

impl ConfigStore {
    pub fn load(
        persist_settings_flag: bool,
        persist_projects: bool,
        config_path: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let file_path = resolve_config_path(config_path)?;
        let file_config = load_file_config(&file_path)?;
        validate_file_config(&file_config)?;

        let qdrant = resolve_qdrant_config(&file_config.qdrant)?;
        let meta_collection = file_config
            .qdrant
            .meta_collection
            .clone()
            .unwrap_or_else(|| DEFAULT_META_COLLECTION.to_string());

        let client = build_qdrant_client(&qdrant)?;
        let mut runtime_settings = RuntimeSettings::default();
        let mut projects = Vec::new();
        let mut meta_ready = false;
        if persist_settings_flag || persist_projects {
            let meta_result = block_on(async {
                ensure_meta_collection(&client, &meta_collection).await?;
                ensure_meta_indexes(&client, &meta_collection).await?;
                Ok::<_, anyhow::Error>(())
            });
            match meta_result {
                Ok(Ok(())) => meta_ready = true,
                Ok(Err(err)) | Err(err) => {
                    warn!("qdrant meta init failed, running without persistence err={}", err);
                }
            }
        }

        if meta_ready {
            let load_result = block_on(async {
                let runtime = load_settings(&client, &meta_collection).await?;
                let projects = load_projects(&client, &meta_collection).await?;
                Ok::<_, anyhow::Error>((runtime, projects))
            });
            match load_result {
                Ok(Ok((runtime, loaded))) => {
                    runtime_settings = runtime;
                    projects = loaded;
                }
                Ok(Err(err)) | Err(err) => {
                    warn!("qdrant settings load failed, using defaults err={}", err);
                }
            }
        }

        let config = build_app_config(file_config.clone(), runtime_settings, projects, qdrant);
        let source = format!("file://{}", file_path.display());

        Ok(Self {
            source,
            file_path,
            file_config,
            config,
            client,
            meta_collection,
            persist_settings: persist_settings_flag,
            persist_projects,
        })
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut AppConfig {
        &mut self.config
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn file_config(&self) -> FileConfig {
        self.file_config.clone()
    }

    pub fn set_file_config(&mut self, file_config: FileConfig) -> anyhow::Result<()> {
        validate_file_config(&file_config)?;
        let qdrant = resolve_qdrant_config(&file_config.qdrant)?;
        let client = build_qdrant_client(&qdrant)?;
        let meta_collection = file_config
            .qdrant
            .meta_collection
            .clone()
            .unwrap_or_else(|| DEFAULT_META_COLLECTION.to_string());
        self.config = build_app_config(
            file_config.clone(),
            self.config.runtime.clone(),
            self.config.projects.clone(),
            qdrant,
        );
        self.file_config = file_config.clone();
        self.client = client;
        self.meta_collection = meta_collection;
        save_file_config(&self.file_path, &file_config)?;
        Ok(())
    }

    pub fn reranker_settings(&self) -> RerankerSettings {
        let defaults = &self.config.defaults;
        let runtime = &self.config.runtime;
        RerankerSettings {
            enabled: runtime
                .reranker_enabled
                .unwrap_or(defaults.reranker_enabled),
            use_top10: runtime
                .reranker_use_top10
                .unwrap_or(defaults.reranker_use_top10),
            primary: runtime
                .reranker_primary
                .clone()
                .unwrap_or_else(|| defaults.reranker_primary.clone()),
            secondary: runtime
                .reranker_secondary
                .clone()
                .or_else(|| defaults.reranker_secondary.clone()),
            primary_k: runtime
                .reranker_primary_k
                .unwrap_or(defaults.reranker_primary_k.max(1)),
            secondary_k: runtime
                .reranker_secondary_k
                .unwrap_or(defaults.reranker_secondary_k.max(1)),
        }
    }

    pub fn default_embedder(&self) -> &str {
        &self.config.defaults.embedder
    }

    pub fn resolve_embedder_config(&self, name: &str) -> anyhow::Result<EmbedderConfig> {
        let profile = self
            .config
            .embedders
            .iter()
            .find(|profile| profile.name == name)
            .ok_or_else(|| anyhow::anyhow!("unknown embedder profile: {name}"))?;
        let provider = resolve_provider(&self.config.providers, &profile.provider)?;
        Ok(EmbedderConfig {
            provider: provider.kind.clone(),
            base_url: Some(provider.base_url.clone()),
            api_key: resolve_env_key(provider.api_key_env.as_deref()),
            api_version: provider.api_version.clone(),
            model: profile.model.clone(),
            dimension: profile.dimension,
            batch_size: profile.batch_size,
            batch_max_tokens: profile.batch_max_tokens,
            tpm_limit: profile.tpm_limit,
            max_concurrency: profile.max_concurrency,
            max_retries: profile.max_retries,
            retry_backoff_ms: profile.retry_backoff_ms,
        })
    }

    pub fn resolve_reranker_profile(&self, name: &str) -> anyhow::Result<ResolvedRerankerProfile> {
        let profile = self
            .config
            .rerankers
            .iter()
            .find(|profile| profile.name == name)
            .ok_or_else(|| anyhow::anyhow!("unknown reranker profile: {name}"))?;
        let provider = resolve_provider(&self.config.providers, &profile.provider)?;
        Ok(ResolvedRerankerProfile {
            name: profile.name.clone(),
            provider: provider.kind.clone(),
            base_url: provider.base_url.clone(),
            model: profile.model.clone(),
            api_key: resolve_env_key(provider.api_key_env.as_deref()),
        })
    }

    pub fn resolve_project_embedder(&self, project: &ProjectConfig) -> anyhow::Result<String> {
        let name = project
            .embedder
            .clone()
            .unwrap_or_else(|| self.config.defaults.embedder.clone());
        if self
            .config
            .embedders
            .iter()
            .any(|profile| profile.name == name)
        {
            return Ok(name);
        }
        Err(anyhow::anyhow!("unknown embedder profile: {name}"))
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.save_with(self.persist_settings, self.persist_projects)
    }

    pub fn set_server(&mut self, host: String, port: u16) -> anyhow::Result<()> {
        self.config.server.host = host.clone();
        self.config.server.port = port;
        self.file_config.server.host = host;
        self.file_config.server.port = port;
        save_file_config(&self.file_path, &self.file_config)?;
        Ok(())
    }

    pub fn save_with(&self, persist_settings_flag: bool, persist_projects: bool) -> anyhow::Result<()> {
        let snapshot = self.persist_snapshot_with(persist_settings_flag, persist_projects);
        let result = block_on(persist_snapshot(snapshot));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(err)) | Err(err) => {
                warn!("qdrant persistence failed, continuing without persistence err={}", err);
            }
        }
        Ok(())
    }

    pub fn upsert_project(&mut self, mut project: ProjectConfig) {
        if project.embedder.is_none() {
            project.embedder = Some(self.config.defaults.embedder.clone());
        }
        if let Some(existing) = self
            .config
            .projects
            .iter_mut()
            .find(|p| p.name == project.name)
        {
            *existing = project;
            return;
        }
        self.config.projects.push(project);
    }

    pub fn remove_project(&mut self, name: &str) -> bool {
        let before = self.config.projects.len();
        self.config.projects.retain(|p| p.name != name);
        before != self.config.projects.len()
    }

    pub fn set_project_watch(&mut self, name: &str, watch: bool) -> bool {
        if let Some(project) = self.config.projects.iter_mut().find(|p| p.name == name) {
            project.watch = watch;
            return true;
        }
        false
    }

    pub fn set_project_embedder(&mut self, name: &str, embedder: String) -> bool {
        if let Some(project) = self.config.projects.iter_mut().find(|p| p.name == name) {
            project.embedder = Some(embedder);
            return true;
        }
        false
    }

    pub fn refresh_from_qdrant(&mut self) -> anyhow::Result<usize> {
        let snapshot = self.qdrant_snapshot();
        let (runtime, projects) = block_on(load_from_qdrant(snapshot))??;
        self.config.runtime = runtime;
        self.config.projects = projects;
        Ok(self.config.projects.len())
    }

    pub fn persist_snapshot(&self) -> PersistSnapshot {
        self.persist_snapshot_with(self.persist_settings, self.persist_projects)
    }

    pub fn persist_snapshot_with(&self, persist_settings: bool, persist_projects: bool) -> PersistSnapshot {
        PersistSnapshot {
            runtime: self.config.runtime.clone(),
            projects: self.config.projects.clone(),
            client: self.client.clone(),
            meta_collection: self.meta_collection.clone(),
            persist_settings,
            persist_projects,
        }
    }

    pub fn qdrant_snapshot(&self) -> QdrantSnapshot {
        QdrantSnapshot {
            client: self.client.clone(),
            meta_collection: self.meta_collection.clone(),
        }
    }

    pub fn apply_loaded(&mut self, runtime: RuntimeSettings, projects: Vec<ProjectConfig>) {
        self.config.runtime = runtime;
        self.config.projects = projects;
    }
}

pub async fn persist_snapshot(snapshot: PersistSnapshot) -> anyhow::Result<()> {
    if snapshot.persist_settings || snapshot.persist_projects {
        ensure_meta_collection(&snapshot.client, &snapshot.meta_collection).await?;
        ensure_meta_indexes(&snapshot.client, &snapshot.meta_collection).await?;
    }
    if snapshot.persist_settings {
        persist_settings(&snapshot.client, &snapshot.meta_collection, &snapshot.runtime).await?;
    }
    if snapshot.persist_projects {
        sync_projects(&snapshot.client, &snapshot.meta_collection, &snapshot.projects).await?;
    }
    Ok(())
}

pub async fn load_from_qdrant(snapshot: QdrantSnapshot) -> anyhow::Result<(RuntimeSettings, Vec<ProjectConfig>)> {
    ensure_meta_collection(&snapshot.client, &snapshot.meta_collection).await?;
    ensure_meta_indexes(&snapshot.client, &snapshot.meta_collection).await?;
    let runtime = load_settings(&snapshot.client, &snapshot.meta_collection).await?;
    let projects = load_projects(&snapshot.client, &snapshot.meta_collection).await?;
    Ok((runtime, projects))
}

fn build_app_config(
    file_config: FileConfig,
    runtime: RuntimeSettings,
    projects: Vec<ProjectConfig>,
    qdrant: QdrantConfig,
) -> AppConfig {
    AppConfig {
        providers: file_config.providers,
        embedders: file_config.embedders,
        rerankers: file_config.rerankers,
        defaults: file_config.defaults,
        runtime,
        projects,
        qdrant,
        storage: file_config.storage,
        server: file_config.server,
        chunker: file_config.chunker,
    }
}

fn resolve_provider<'a>(
    providers: &'a [ProviderConfig],
    name: &str,
) -> anyhow::Result<&'a ProviderConfig> {
    providers
        .iter()
        .find(|provider| provider.name == name)
        .ok_or_else(|| anyhow::anyhow!("unknown provider: {name}"))
}

fn resolve_env_key(env_key: Option<&str>) -> Option<String> {
    let Some(key) = env_key else {
        return None;
    };
    match env::var(key) {
        Ok(value) if !value.trim().is_empty() => Some(value),
        _ => None,
    }
}

fn resolve_qdrant_config(config: &QdrantFileConfig) -> anyhow::Result<QdrantConfig> {
    Ok(QdrantConfig {
        url: config.url.clone(),
        api_key: resolve_env_key(config.api_key_env.as_deref()),
        collection: config.collection.clone(),
        meta_collection: config.meta_collection.clone(),
    })
}

fn resolve_config_path(path: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(path) = path {
        return Ok(path);
    }
    let home = home_dir().context("failed to resolve home directory")?;
    Ok(home.join(".codesearch").join("config.yaml"))
}

fn load_file_config(path: &Path) -> anyhow::Result<FileConfig> {
    if !path.exists() {
        let default_config = default_file_config();
        save_file_config(path, &default_config)?;
        return Ok(default_config);
    }
    let raw = std::fs::read_to_string(path).context("read config file failed")?;
    let config: FileConfig = serde_yaml::from_str(&raw).context("parse config file failed")?;
    Ok(config)
}

fn save_file_config(path: &Path, config: &FileConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("create config directory failed")?;
    }
    let content = serde_yaml::to_string(config).context("serialize config file failed")?;
    std::fs::write(path, content).context("write config file failed")?;
    Ok(())
}

fn default_file_config() -> FileConfig {
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let metadata_path = home.join(".codesearch").join("metadata");

    FileConfig {
        version: 1,
        providers: vec![
            ProviderConfig {
                name: "openai-main".to_string(),
                kind: "openai".to_string(),
                base_url: "https://api.openai.com".to_string(),
                api_key_env: Some("OPENAI_API_KEY".to_string()),
                api_version: None,
            },
            ProviderConfig {
                name: "ollama-local".to_string(),
                kind: "ollama".to_string(),
                base_url: "http://localhost:11434".to_string(),
                api_key_env: None,
                api_version: None,
            },
        ],
        embedders: vec![EmbedderProfile {
            name: "embed-openai-large".to_string(),
            provider: "openai-main".to_string(),
            model: "text-embedding-3-large".to_string(),
            dimension: 3072,
            batch_size: Some(2048),
            batch_max_tokens: Some(300_000),
            tpm_limit: Some(300_000),
            max_concurrency: Some(20),
            max_retries: Some(3),
            retry_backoff_ms: Some(1000),
        }],
        rerankers: vec![
            RerankerProfile {
                name: "rerank-openai-fast".to_string(),
                provider: "openai-main".to_string(),
                model: "gpt-5.1-codex-mini".to_string(),
            },
            RerankerProfile {
                name: "rerank-openai-strong".to_string(),
                provider: "openai-main".to_string(),
                model: "gpt-5.2-codex".to_string(),
            },
            RerankerProfile {
                name: "rerank-ollama-code".to_string(),
                provider: "ollama-local".to_string(),
                model: "qwen2.5-coder:7b".to_string(),
            },
        ],
        defaults: DefaultsConfig {
            embedder: "embed-openai-large".to_string(),
            reranker_enabled: true,
            reranker_use_top10: true,
            reranker_primary: "rerank-openai-fast".to_string(),
            reranker_secondary: Some("rerank-openai-strong".to_string()),
            reranker_primary_k: 50,
            reranker_secondary_k: 10,
        },
        qdrant: QdrantFileConfig {
            url: "http://localhost:6333".to_string(),
            collection: "codesearch".to_string(),
            api_key_env: None,
            meta_collection: Some(DEFAULT_META_COLLECTION.to_string()),
        },
        storage: StorageConfig { metadata_path },
        server: ServerConfig {
            host: "127.0.0.1".to_string(),
            port: 3300,
        },
        chunker: ChunkerConfig {
            max_tokens: Some(2048),
            overlap_tokens: Some(200),
            max_file_bytes: None,
        },
    }
}

fn validate_file_config(config: &FileConfig) -> anyhow::Result<()> {
    ensure_unique_names("provider", config.providers.iter().map(|p| &p.name))?;
    ensure_unique_names("embedder", config.embedders.iter().map(|p| &p.name))?;
    ensure_unique_names("reranker", config.rerankers.iter().map(|p| &p.name))?;

    for embedder in &config.embedders {
        resolve_provider(&config.providers, &embedder.provider)?;
    }
    for reranker in &config.rerankers {
        resolve_provider(&config.providers, &reranker.provider)?;
    }

    if !config
        .embedders
        .iter()
        .any(|p| p.name == config.defaults.embedder)
    {
        anyhow::bail!(
            "default embedder '{}' not found in embedders list",
            config.defaults.embedder
        );
    }
    if !config
        .rerankers
        .iter()
        .any(|p| p.name == config.defaults.reranker_primary)
    {
        anyhow::bail!(
            "default reranker primary '{}' not found in rerankers list",
            config.defaults.reranker_primary
        );
    }
    if let Some(secondary) = &config.defaults.reranker_secondary {
        if !config.rerankers.iter().any(|p| &p.name == secondary) {
            anyhow::bail!(
                "default reranker secondary '{}' not found in rerankers list",
                secondary
            );
        }
    }

    let default_dim = config
        .embedders
        .iter()
        .find(|p| p.name == config.defaults.embedder)
        .map(|p| p.dimension)
        .unwrap_or(0);
    for embedder in &config.embedders {
        if embedder.dimension != default_dim {
            anyhow::bail!(
                "embedder '{}' dimension {} does not match default dimension {}",
                embedder.name,
                embedder.dimension,
                default_dim
            );
        }
    }

    Ok(())
}

fn ensure_unique_names<'a, I>(label: &str, names: I) -> anyhow::Result<()>
where
    I: IntoIterator<Item = &'a String>,
{
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(name) {
            anyhow::bail!("duplicate {} name: {}", label, name);
        }
    }
    Ok(())
}

async fn ensure_meta_collection(client: &Qdrant, collection: &str) -> anyhow::Result<()> {
    let exists = client
        .collection_exists(qdrant_client::qdrant::CollectionExistsRequest {
            collection_name: collection.to_string(),
        })
        .await
        .context("meta collection exists check failed")?;
    if exists {
        return Ok(());
    }

    let request = CreateCollectionBuilder::new(collection.to_string())
        .vectors_config(VectorParamsBuilder::new(1, Distance::Cosine));
    client
        .create_collection(request)
        .await
        .context("create meta collection failed")?;
    Ok(())
}

async fn ensure_meta_indexes(client: &Qdrant, collection: &str) -> anyhow::Result<()> {
    let fields = ["kind", "name"];
    for field in fields {
        let _ = client
            .create_field_index(
                CreateFieldIndexCollectionBuilder::new(
                    collection.to_string(),
                    field,
                    FieldType::Keyword,
                ),
            )
            .await;
    }
    Ok(())
}

async fn load_settings(
    client: &Qdrant,
    collection: &str,
) -> anyhow::Result<RuntimeSettings> {
    let response = client
        .get_points(
            GetPointsBuilder::new(collection, vec![point_id_from_key(SETTINGS_POINT_KEY)])
                .with_payload(true)
                .with_vectors(false),
        )
        .await
        .context("get settings failed")?;
    let Some(point) = response.result.into_iter().next() else {
        return Ok(RuntimeSettings::default());
    };
    let payload = payload_to_json(&point.payload);
    let kind = payload.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    if kind != "settings" {
        return Ok(RuntimeSettings::default());
    }
    let runtime_value = payload.get("runtime").cloned().unwrap_or(JsonValue::Null);
    if runtime_value.is_null() {
        return Ok(RuntimeSettings::default());
    }
    let runtime: RuntimeSettings =
        serde_json::from_value(runtime_value).context("settings runtime invalid")?;
    Ok(runtime)
}

async fn load_projects(client: &Qdrant, collection: &str) -> anyhow::Result<Vec<ProjectConfig>> {
    let mut projects = Vec::new();
    let mut offset: Option<PointId> = None;
    loop {
        let mut builder = ScrollPointsBuilder::new(collection.to_string())
            .filter(Filter::must([Condition::matches("kind", "project".to_string())]))
            .limit(256)
            .with_payload(true)
            .with_vectors(false);
        if let Some(cursor) = offset {
            builder = builder.offset(cursor);
        }
        let response = client
            .scroll(builder)
            .await
            .context("scroll projects failed")?;
        for point in response.result {
            if let Some(project) = project_from_payload(&point.payload) {
                projects.push(project);
            }
        }
        if response.next_page_offset.is_none() {
            break;
        }
        offset = response.next_page_offset;
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(projects)
}

async fn persist_settings(
    client: &Qdrant,
    collection: &str,
    runtime: &RuntimeSettings,
) -> anyhow::Result<()> {
    let payload = SettingsPayload {
        kind: "settings".to_string(),
        runtime: runtime.clone(),
    };
    let payload = serde_json::to_value(payload).context("serialize settings payload failed")?;
    let payload = Payload::try_from(payload).context("settings payload must be object")?;
    let point = PointStruct::new(point_id_from_key(SETTINGS_POINT_KEY), vec![0.0f32], payload);
    client
        .upsert_points(
            UpsertPointsBuilder::new(collection.to_string(), vec![point]).wait(true),
        )
        .await
        .context("upsert settings failed")?;
    Ok(())
}

async fn sync_projects(
    client: &Qdrant,
    collection: &str,
    projects: &[ProjectConfig],
) -> anyhow::Result<()> {
    let mut existing = HashSet::new();
    for project in load_projects(client, collection).await? {
        existing.insert(project.name);
    }

    let mut desired = HashSet::new();
    for project in projects {
        desired.insert(project.name.clone());
    }

    let mut delete_ids = Vec::new();
    for name in existing.difference(&desired) {
        delete_ids.push(point_id_from_key(&project_point_key(name)));
    }

    if !delete_ids.is_empty() {
        client
            .delete_points(
                DeletePointsBuilder::new(collection.to_string())
                    .points(PointsIdsList { ids: delete_ids })
                    .wait(true),
            )
            .await
            .context("delete old projects failed")?;
    }

    if projects.is_empty() {
        return Ok(());
    }

    let mut points = Vec::with_capacity(projects.len());
    for project in projects {
        let payload = ProjectPayload {
            kind: "project".to_string(),
            name: project.name.clone(),
            path: project.path.to_string_lossy().to_string(),
            watch: project.watch,
            embedder: project.embedder.clone(),
        };
        let payload = serde_json::to_value(payload).context("serialize project payload failed")?;
        let payload = Payload::try_from(payload).context("project payload must be object")?;
        let point = PointStruct::new(
            point_id_from_key(&project_point_key(&project.name)),
            vec![0.0f32],
            payload,
        );
        points.push(point);
    }

    client
        .upsert_points(
            UpsertPointsBuilder::new(collection.to_string(), points).wait(true),
        )
        .await
        .context("upsert projects failed")?;
    Ok(())
}

fn project_from_payload(payload: &std::collections::HashMap<String, Value>) -> Option<ProjectConfig> {
    let json = payload_to_json(payload);
    let kind = json.get("kind")?.as_str()?;
    if kind != "project" {
        return None;
    }
    let name = json.get("name")?.as_str()?.to_string();
    let path = json.get("path")?.as_str()?.to_string();
    let watch = json.get("watch").and_then(|v| v.as_bool()).unwrap_or(false);
    let embedder = json.get("embedder").and_then(|v| v.as_str()).map(|v| v.to_string());
    Some(ProjectConfig {
        name,
        path: PathBuf::from(path),
        watch,
        embedder,
    })
}

fn project_point_key(name: &str) -> String {
    format!("project::{name}")
}

fn point_id_from_key(key: &str) -> PointId {
    let uuid = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, key.as_bytes());
    PointId::from(uuid.to_string())
}

fn payload_to_json(payload: &std::collections::HashMap<String, Value>) -> JsonValue {
    let mut map = Map::new();
    for (key, value) in payload {
        map.insert(key.clone(), value_to_json(value));
    }
    JsonValue::Object(map)
}

fn value_to_json(value: &Value) -> JsonValue {
    match value.kind.as_ref() {
        Some(ValueKind::StringValue(value)) => JsonValue::String(value.clone()),
        Some(ValueKind::IntegerValue(value)) => JsonValue::Number((*value).into()),
        Some(ValueKind::DoubleValue(value)) => serde_json::Number::from_f64(*value)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        Some(ValueKind::BoolValue(value)) => JsonValue::Bool(*value),
        Some(ValueKind::StructValue(value)) => {
            let mut map = Map::new();
            for (key, value) in &value.fields {
                map.insert(key.clone(), value_to_json(value));
            }
            JsonValue::Object(map)
        }
        Some(ValueKind::ListValue(value)) => {
            let items = value.values.iter().map(value_to_json).collect();
            JsonValue::Array(items)
        }
        Some(ValueKind::NullValue(_)) => JsonValue::Null,
        None => JsonValue::Null,
    }
}

fn to_grpc_url(raw: &str) -> anyhow::Result<String> {
    let raw = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{}", raw)
    };
    let mut url = url::Url::parse(&raw).context("invalid qdrant url")?;
    if let Some(host) = url.host_str() {
        if host.eq_ignore_ascii_case("localhost") || host == "::1" {
            url.set_host(Some("127.0.0.1"))
                .map_err(|_| anyhow::anyhow!("invalid qdrant host"))?;
        }
    }
    let port = url.port().unwrap_or(6333);
    let target_port = if port == 6333 { 6334 } else { port };
    url.set_port(Some(target_port))
        .map_err(|_| anyhow::anyhow!("invalid qdrant port"))?;
    Ok(url.to_string())
}

fn build_qdrant_client(config: &QdrantConfig) -> anyhow::Result<Qdrant> {
    let mut builder = Qdrant::from_url(&to_grpc_url(&config.url)?)
        .skip_compatibility_check()
        .connect_timeout(Duration::from_secs(QDRANT_CONNECT_TIMEOUT_SECS));
    if let Some(key) = &config.api_key {
        builder = builder.api_key(key.clone());
    }
    Ok(builder.build()?)
}

fn block_on<F>(future: F) -> anyhow::Result<F::Output>
where
    F: Future,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        Ok(block_in_place(|| handle.block_on(future)))
    } else {
        let runtime = tokio::runtime::Runtime::new().context("failed to create tokio runtime")?;
        Ok(runtime.block_on(future))
    }
}

fn home_dir() -> Option<PathBuf> {
    if let Some(home) = env::var_os("HOME") {
        return Some(PathBuf::from(home));
    }
    if let Some(user_profile) = env::var_os("USERPROFILE") {
        return Some(PathBuf::from(user_profile));
    }
    let drive = env::var_os("HOMEDRIVE");
    let path = env::var_os("HOMEPATH");
    match (drive, path) {
        (Some(drive), Some(path)) => {
            let mut home = PathBuf::from(drive);
            home.push(path);
            Some(home)
        }
        _ => None,
    }
}
