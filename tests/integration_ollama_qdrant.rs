use codesearch::chunker::Chunker;
use codesearch::config::ConfigStore;
use codesearch::core::{ApiKeyOverrides, Embedder, EmbedderProfile, ProjectConfig, SearchFilters, VectorStore};
use codesearch::embedder::{EmbedderMetrics, EmbedderRegistry, InstrumentedEmbedder, OllamaEmbedder};
use codesearch::indexer::{Indexer, ProjectFilter};
use codesearch::metadata::MetadataStore;
use codesearch::reranker::Reranker;
use codesearch::vectorstore::{QdrantVectorStore, VectorMetrics};
use std::fs;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use tokio::time::{sleep, Duration};

fn env_flag(key: &str) -> bool {
    std::env::var(key).ok().as_deref() == Some("1")
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn integration_enabled() -> bool {
    env_flag("CODESEARCH_INTEGRATION")
}

fn integration_debug() -> bool {
    env_flag("CODESEARCH_INTEGRATION_DEBUG")
}

async fn delete_collection(qdrant_url: &str, collection: &str) {
    let client = reqwest::Client::new();
    let url = format!(
        "{}/collections/{}",
        qdrant_url.trim_end_matches('/'),
        collection
    );
    let _ = client.delete(url).send().await;
}

async fn fetch_first_vector(
    qdrant_url: &str,
    collection: &str,
    filter: Option<serde_json::Value>,
) -> anyhow::Result<Vec<f32>> {
    let client = reqwest::Client::new();
    let url = format!(
        "{}/collections/{}/points/scroll",
        qdrant_url.trim_end_matches('/'),
        collection
    );
    let mut body = serde_json::json!({
        "limit": 1,
        "with_vector": true,
        "with_payload": true
    });
    if let Some(filter) = filter {
        body["filter"] = filter;
    }
    let resp = client.post(url).json(&body).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow::anyhow!("scroll failed: {} - {}", status, body));
    }
    let data: serde_json::Value = resp.json().await?;
    let vector = data
        .get("result")
        .and_then(|v| v.get("points"))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get("vector"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("no vectors found in scroll response"))?;

    let mut result = Vec::with_capacity(vector.len());
    for item in vector {
        let value = item
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("vector element is not a number"))?;
        result.push(value as f32);
    }
    Ok(result)
}

async fn collection_points_count(qdrant_url: &str, collection: &str) -> anyhow::Result<u64> {
    let client = reqwest::Client::new();
    let url = format!(
        "{}/collections/{}/points/count",
        qdrant_url.trim_end_matches('/'),
        collection
    );
    let body = serde_json::json!({ "exact": true });
    let resp = client.post(url).json(&body).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow::anyhow!("collection info failed: {} - {}", status, body));
    }
    let data: serde_json::Value = resp.json().await?;
    let count = data
        .get("result")
        .and_then(|v| v.get("count"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Ok(count)
}

async fn wait_for_points(qdrant_url: &str, collection: &str) -> anyhow::Result<u64> {
    for _ in 0..10 {
        let count = collection_points_count(qdrant_url, collection).await?;
        if count > 0 {
            return Ok(count);
        }
        sleep(Duration::from_millis(200)).await;
    }
    collection_points_count(qdrant_url, collection).await
}

#[tokio::test]
async fn integration_ollama_qdrant_end_to_end() -> anyhow::Result<()> {
    if !integration_enabled() {
        return Ok(());
    }

    let ollama_url = env_value("CODESEARCH_OLLAMA_URL")
        .unwrap_or_else(|| "http://localhost:11500".to_string());
    let ollama_model = env_value("CODESEARCH_OLLAMA_MODEL")
        .unwrap_or_else(|| "mxbai-embed-large".to_string());
    let qdrant_url = env_value("CODESEARCH_QDRANT_URL")
        .unwrap_or_else(|| "http://localhost:6333".to_string());

    let embedder = Arc::new(OllamaEmbedder::new(ollama_url.clone(), ollama_model.clone()));
    let dim_vec = embedder.embed(&[String::from("dimension check")]).await?;
    let dimension = dim_vec
        .first()
        .map(|vec| vec.len())
        .unwrap_or(0);
    if dimension == 0 {
        return Err(anyhow::anyhow!("embedding dimension is zero"));
    }

    let collection = format!("codesearch_test_{}", Uuid::new_v4());
    if integration_debug() {
        println!("integration collection: {}", collection);
    }
    let vector_metrics = Arc::new(VectorMetrics::default());
    let vector_store = Arc::new(QdrantVectorStore::new(
        qdrant_url.clone(),
        None,
        collection.clone(),
        dimension,
        vector_metrics,
    )?);
    let vector_store_for_indexer = vector_store.clone();

    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    fs::create_dir_all(&project_root)?;
    fs::write(
        project_root.join("main.ts"),
        "export function dockerHealthCheck() { return \"ok\"; }\n",
    )?;
    fs::write(
        project_root.join("Dockerfile"),
        "FROM alpine:3.18\nRUN echo hello\n",
    )?;

    let mut config_store =
        ConfigStore::load(true, true, Some(temp.path().join("config.yaml")))?;
    config_store.config_mut().storage.metadata_path = temp.path().join("metadata");
    config_store.config_mut().runtime.reranker_enabled = Some(false);
    config_store.config_mut().defaults.embedder = "embed-ollama-test".to_string();
    config_store.config_mut().embedders = vec![EmbedderProfile {
        name: "embed-ollama-test".to_string(),
        provider: "ollama-local".to_string(),
        model: ollama_model.clone(),
        dimension,
        batch_size: None,
        batch_max_tokens: None,
        tpm_limit: None,
        max_concurrency: None,
        max_retries: None,
        retry_backoff_ms: None,
    }];
    config_store.config_mut().qdrant.url = qdrant_url.clone();
    config_store.config_mut().qdrant.collection = collection.clone();

    let project = ProjectConfig {
        name: "integration-project".to_string(),
        path: project_root.clone(),
        watch: false,
        embedder: None,
    };
    config_store.config_mut().projects = vec![project.clone()];

    let metadata = MetadataStore::open(&config_store.config().storage.metadata_path)?;
    let metadata_check = metadata.clone();
    let config = Arc::new(Mutex::new(config_store));
    let default_embedder = config.lock().unwrap().config().defaults.embedder.clone();
    let profiles = config.lock().unwrap().config().embedders.clone();
    let profile_map = profiles
        .into_iter()
        .map(|profile| (profile.name.clone(), profile))
        .collect::<HashMap<_, _>>();
    let metrics = Arc::new(EmbedderMetrics::default());
    let instrumented = Arc::new(InstrumentedEmbedder::new(
        embedder.clone(),
        metrics,
        ollama_model.clone(),
    ));
    let mut embedder_map = HashMap::new();
    embedder_map.insert(default_embedder.clone(), instrumented);
    let embedders = Arc::new(EmbedderRegistry::new(
        default_embedder,
        embedder_map,
        profile_map,
    ));
    let reranker = Arc::new(Reranker::new(config.clone(), ApiKeyOverrides::default()));
    let indexer = Indexer::new(
        config,
        metadata,
        embedders,
        vector_store_for_indexer,
        Chunker::new(None, None, None),
        reranker,
        ProjectFilter::default(),
    );

    if let Err(err) = indexer.index_project(&project).await {
        delete_collection(&qdrant_url, &collection).await;
        return Err(err);
    }

    let file_count = metadata_check.count_paths(&project.name)?;
    let chunk_count = metadata_check.count_chunks(&project.name)?;
    let points_count = wait_for_points(&qdrant_url, &collection).await?;
    if integration_debug() {
        println!(
            "metadata files={}, chunks={}, qdrant points={}",
            file_count, chunk_count, points_count
        );
    }
    if file_count == 0 || chunk_count == 0 || points_count == 0 {
        delete_collection(&qdrant_url, &collection).await;
        return Err(anyhow::anyhow!(
            "index produced no data (files: {}, chunks: {}, points: {})",
            file_count,
            chunk_count,
            points_count
        ));
    }

    let filters = SearchFilters {
        projects: Some(vec![project.name.clone()]),
        path_filters: Vec::new(),
        min_score: None,
        limit: 5,
        use_reranker: Some(false),
    };

    let vector = fetch_first_vector(&qdrant_url, &collection, None).await?;
    let results = vector_store.search(vector, &filters).await;
    delete_collection(&qdrant_url, &collection).await;
    let results = results?;
    assert!(!results.is_empty());

    Ok(())
}


