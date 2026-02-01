use clap::Parser;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codesearch::chunker::Chunker;
use codesearch::config::ConfigStore;
use codesearch::core::ApiKeyOverrides;
use codesearch::embedder::{EmbedderFactory, EmbedderRegistry, EmbedderMetrics, InstrumentedEmbedder};
use codesearch::indexer::Indexer;
use codesearch::metadata::MetadataStore;
use codesearch::metrics::SearchMetrics;
use codesearch::mcp::{serve_both, IndexQueue, JobManager, McpState};
use codesearch::reranker::Reranker;
use codesearch::{logs, tray};
use codesearch::vectorstore::{QdrantVectorStore, VectorMetrics};
use codesearch::watcher::WatchManager;
use tracing::{info, warn};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

#[derive(Parser)]
#[command(name = "codesearch", version, about = "Local-first code indexing and semantic search service")]
struct Cli {
    /// Path to config.yaml (env: CODESEARCH_CONFIG)
    #[arg(long, env = "CODESEARCH_CONFIG")]
    config: Option<PathBuf>,
    /// Keep console window open on Windows (default: tray mode)
    #[arg(long, default_value_t = false)]
    console: bool,
    /// Bind host (overrides config and persists to config file)
    #[arg(long)]
    host: Option<String>,
    /// Bind port (overrides config and persists to config file)
    #[arg(long)]
    port: Option<u16>,
    /// Enable extra MCP tools (configure,index,status). Comma-separated or repeatable.
    #[arg(long, value_delimiter = ',')]
    extra_tools: Vec<String>,
    /// Internal: marks background-spawned process
    #[arg(long, hide = true)]
    spawned: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    #[cfg(target_os = "windows")]
    if !cli.console && !cli.spawned {
        if spawn_background_process()? {
            return Ok(());
        }
    }

    let console_enabled = if cfg!(target_os = "windows") { cli.console } else { true };

    let log_writer = logs::init(console_enabled);
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,codesearch=info,rmcp=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(log_writer)
        .init();

    let state = build_state(cli.config, &cli.extra_tools, cli.host, cli.port)?;
    if cfg!(target_os = "windows") && !console_enabled {
        tray::hide_console_window();
        let config = state.config.lock().unwrap().config().clone();
        let url = ui_url(&config.server.host, config.server.port);
        tray::spawn_tray(url);
    }
    log_startup(&state).await;
    start_index_watchdog(&state);
    let server_state = state.clone();
    let server_handle = tokio::spawn(async move { serve_both(server_state).await });
    let indexing_state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Err(err) = start_startup_indexing(&indexing_state) {
            warn!("startup indexing scheduling failed err={}", err);
        }
    });
    server_handle.await??;

    Ok(())
}

fn build_state(
    config_path: Option<PathBuf>,
    extra_tools: &[String],
    host: Option<String>,
    port: Option<u16>,
) -> anyhow::Result<McpState> {
    let mut enabled_tools: std::collections::HashSet<String> = [
        "help",
        "search",
        "read_file",
        "project",
    ]
    .iter()
    .map(|value| value.to_string())
    .collect();

    let mut extras: Vec<String> = extra_tools
        .iter()
        .map(|value| value.trim().to_lowercase())
        .filter(|value| !value.is_empty())
        .collect();
    if extras.iter().any(|value| value == "all") {
        extras = vec!["configure", "status", "index"]
            .into_iter()
            .map(|value| value.to_string())
            .collect();
    }
    for extra in extras {
        match extra.as_str() {
            "configure" | "status" | "index" => {
                enabled_tools.insert(extra);
            }
            _ => {
                return Err(anyhow::anyhow!(
                    "unknown extra tool: {} (allowed: configure,status,index,all)",
                    extra
                ));
            }
        }
    }
    let mut config_store = ConfigStore::load(true, true, config_path)?;
    if host.is_some() || port.is_some() {
        let current = config_store.config().server.clone();
        let host = host.unwrap_or(current.host);
        let port = port.unwrap_or(current.port);
        config_store.set_server(host, port)?;
    }
    let config_store = Arc::new(Mutex::new(config_store));

    let config = config_store.lock().unwrap().config().clone();
    let metadata = MetadataStore::open(&config.storage.metadata_path)?;

    let api_keys = ApiKeyOverrides::default();
    let mut embedder_map: HashMap<String, Arc<InstrumentedEmbedder>> = HashMap::new();
    let mut profile_map = HashMap::new();
    for profile in &config.embedders {
        let embedder_config = config_store
            .lock()
            .unwrap()
            .resolve_embedder_config(&profile.name)?;
        let embedder = EmbedderFactory::from_config(&embedder_config, api_keys.clone())?;
        let embedder = Arc::from(embedder);
        let metrics = Arc::new(EmbedderMetrics::default());
        let instrumented = Arc::new(InstrumentedEmbedder::new(
            embedder,
            metrics,
            profile.model.clone(),
        ));
        embedder_map.insert(profile.name.clone(), instrumented);
        profile_map.insert(profile.name.clone(), profile.clone());
    }
    let embedder_registry = Arc::new(EmbedderRegistry::new(
        config.defaults.embedder.clone(),
        embedder_map,
        profile_map,
    ));

    let vector_metrics = Arc::new(VectorMetrics::default());
    let default_embedder = config
        .embedders
        .iter()
        .find(|profile| profile.name == config.defaults.embedder)
        .ok_or_else(|| anyhow::anyhow!("default embedder profile not found"))?;
    let vector_store = Arc::new(QdrantVectorStore::new(
        config.qdrant.url.clone(),
        config.qdrant.api_key.clone(),
        config.qdrant.collection.clone(),
        default_embedder.dimension,
        vector_metrics.clone(),
    )?);

    let chunker = Chunker::new(
        config.chunker.max_tokens,
        config.chunker.overlap_tokens,
        Some(default_embedder.model.clone()),
    );
    let reranker = Arc::new(Reranker::new(config_store.clone(), api_keys.clone()));
    let indexer = Arc::new(Indexer::new(
        config_store.clone(),
        metadata.clone(),
        embedder_registry.clone(),
        vector_store,
        chunker,
        reranker,
        codesearch::indexer::ProjectFilter::default(),
    ));

    let watchers = Arc::new(Mutex::new(WatchManager::new()));
    let jobs = Arc::new(JobManager::new());
    let index_queue = Arc::new(IndexQueue::new(indexer.clone(), jobs.clone()));
    let enabled_tools = Arc::new(enabled_tools);
    let search_metrics = Arc::new(SearchMetrics::new(200));

    let state = McpState {
        config: config_store,
        indexer,
        metadata,
        watchers,
        jobs,
        index_queue,
        enabled_tools,
        embedders: embedder_registry,
        vector_metrics,
        search_metrics,
        api_keys,
    };

    start_configured_watchers(&state)?;

    Ok(state)
}

fn start_configured_watchers(state: &McpState) -> anyhow::Result<()> {
    let projects = state.indexer.list_projects()?;
    let mut watchers = state.watchers.lock().unwrap();
    for project in projects {
        if project.watch {
            watchers.set_watch(project, true, state.index_queue.clone())?;
        }
    }
    Ok(())
}

fn start_startup_indexing(state: &McpState) -> anyhow::Result<()> {
    let projects = state.indexer.list_projects()?;
    if projects.is_empty() {
        return Ok(());
    }
    let project_names = projects.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    let job = state.index_queue.enqueue_all(project_names);
    info!("startup indexing queued job={}", job.id);
    Ok(())
}

async fn log_startup(state: &McpState) {
    let config = state.config.lock().unwrap().config().clone();
    let config_source = state.config.lock().unwrap().source().to_string();
    let watch_count = config.projects.iter().filter(|p| p.watch).count();
    let addr = format!("{}:{}", config.server.host, config.server.port);

    info!(
        "codesearch starting addr={} projects={} watching={} config={}",
        addr,
        config.projects.len(),
        watch_count,
        config_source
    );
    if let Some(profile) = config
        .embedders
        .iter()
        .find(|profile| profile.name == config.defaults.embedder)
    {
        info!(
            "embedder profile={} model={} dimension={}",
            profile.name, profile.model, profile.dimension
        );
    }
    info!(
        "qdrant url={} collection={}",
        config.qdrant.url, config.qdrant.collection
    );

    match state.indexer.ensure_ready().await {
        Ok(()) => info!("qdrant status=ok"),
        Err(err) => warn!("qdrant status=error err={}", err),
    }

    info!("http ready: /sse, /mcp, /health, UI at /");
}

#[cfg(target_os = "windows")]
fn spawn_background_process() -> anyhow::Result<bool> {
    let exe = std::env::current_exe()?;
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if !args.iter().any(|arg| arg == "--spawned") {
        args.push("--spawned".into());
    }
    // Remove the executable path before passing args.
    let _ = args.first();
    let args = args.into_iter().skip(1).collect::<Vec<_>>();

    let mut command = Command::new(exe);
    command.args(args);
    const DETACHED_PROCESS: u32 = 0x00000008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    command.spawn()?;
    Ok(true)
}

fn start_index_watchdog(state: &McpState) {
    let indexer = state.indexer.clone();
    tokio::spawn(async move {
        let tick = Duration::from_secs(60);
        let stall = Duration::from_secs(600);
        loop {
            tokio::time::sleep(tick).await;
            let now = Instant::now();
            for snapshot in indexer.activity_snapshot() {
                if !indexer.is_indexing(&snapshot.project) {
                    continue;
                }
                let idle = now.saturating_duration_since(snapshot.last_activity);
                if idle >= stall {
                    warn!(
                        "indexing watchdog idle project={} idle_secs={} files_seen={}",
                        snapshot.project,
                        idle.as_secs(),
                        snapshot.files_seen
                    );
                }
            }
        }
    });
}

fn ui_url(host: &str, port: u16) -> String {
    let host = match host {
        "0.0.0.0" | "::" | "[::]" => "localhost",
        other => other,
    };
    format!("http://{}:{}/", host, port)
}
