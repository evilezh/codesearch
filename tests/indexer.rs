use async_trait::async_trait;
use codesearch::chunker::Chunker;
use codesearch::config::ConfigStore;
use codesearch::core::{ApiKeyOverrides, ProjectConfig, SearchFilters, SearchResult, VectorPoint, VectorStore};
use codesearch::embedder::{EmbedderMetrics, EmbedderRegistry, InstrumentedEmbedder, MockEmbedder};
use codesearch::indexer::{Indexer, ProjectFilter};
use codesearch::metadata::MetadataStore;
use codesearch::reranker::Reranker;
use serde_json::Value;
use std::fs;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
struct TestVectorStore {
    points: Arc<Mutex<Vec<VectorPoint>>>,
}

impl TestVectorStore {
    fn count(&self) -> usize {
        self.points.lock().unwrap().len()
    }

    fn matches_project(payload: &Value, project: &str) -> bool {
        payload
            .get("project")
            .and_then(|v| v.as_str())
            .map(|value| value == project)
            .unwrap_or(false)
    }

    fn matches_project_path(payload: &Value, project: &str, path: &str) -> bool {
        let project_match = payload
            .get("project")
            .and_then(|v| v.as_str())
            .map(|value| value == project)
            .unwrap_or(false);
        let path_match = payload
            .get("path")
            .and_then(|v| v.as_str())
            .map(|value| value == path)
            .unwrap_or(false);
        project_match && path_match
    }

    fn payload_to_result(payload: &Value, score: f32) -> Option<SearchResult> {
        let project = payload.get("project")?.as_str()?.to_string();
        let path = payload.get("path")?.as_str()?.to_string();
        let language = payload.get("language")?.as_str()?.to_string();
        let content = payload.get("content")?.as_str()?.to_string();
        let start_line = payload.get("start_line")?.as_u64()? as usize;
        let end_line = payload.get("end_line")?.as_u64()? as usize;

        Some(SearchResult {
            score,
            project,
            path,
            start_line,
            end_line,
            language,
            content,
        })
    }
}

#[async_trait]
impl VectorStore for TestVectorStore {
    async fn ensure_collection(&self) -> anyhow::Result<()> {
        Ok(())
    }

    async fn reset_collection(&self) -> anyhow::Result<()> {
        self.points.lock().unwrap().clear();
        Ok(())
    }

    async fn upsert(&self, points: Vec<VectorPoint>) -> anyhow::Result<()> {
        let mut guard = self.points.lock().unwrap();
        guard.extend(points);
        Ok(())
    }

    async fn search(&self, _vector: Vec<f32>, filters: &SearchFilters) -> anyhow::Result<Vec<SearchResult>> {
        let guard = self.points.lock().unwrap();
        let mut results = Vec::new();

        for point in guard.iter() {
            if let Some(projects) = &filters.projects
                && !projects.iter().any(|project| Self::matches_project(&point.payload, project))
            {
                continue;
            }

            let score = 1.0;
            if let Some(min_score) = filters.min_score
                && score < min_score
            {
                continue;
            }

            if let Some(result) = Self::payload_to_result(&point.payload, score) {
                results.push(result);
            }
        }

        results.truncate(filters.limit);
        Ok(results)
    }

    async fn delete_by_project(&self, project: &str) -> anyhow::Result<()> {
        let mut guard = self.points.lock().unwrap();
        guard.retain(|point| !Self::matches_project(&point.payload, project));
        Ok(())
    }

    async fn delete_by_project_path(&self, project: &str, path: &str) -> anyhow::Result<()> {
        let mut guard = self.points.lock().unwrap();
        guard.retain(|point| !Self::matches_project_path(&point.payload, project, path));
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn indexer_indexes_and_searches() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    fs::create_dir_all(&project_root)?;

    let file_path_tf = project_root.join("main.tf");
    fs::write(
        &file_path_tf,
        "resource \"aws_s3_bucket\" \"test\" {\n  bucket = \"demo\"\n}\n",
    )?;
    let file_path_java = project_root.join("Main.java");
    fs::write(
        &file_path_java,
        "public class Main {\n  public static void main(String[] args) {\n    System.out.println(\"hi\");\n  }\n}\n",
    )?;

    let mut config_store =
        ConfigStore::load(true, true, Some(temp.path().join("config.yaml")))?;
    config_store.config_mut().storage.metadata_path = temp.path().join("metadata");
    config_store.config_mut().runtime.reranker_enabled = Some(false);

    let project = ProjectConfig {
        name: "test-project".to_string(),
        path: project_root.clone(),
        watch: false,
        embedder: None,
    };
    config_store.config_mut().projects = vec![project.clone()];

    let metadata = MetadataStore::open(&config_store.config().storage.metadata_path)?;
    let config = Arc::new(Mutex::new(config_store));
    let default_embedder = config.lock().unwrap().config().defaults.embedder.clone();
    let profiles = config.lock().unwrap().config().embedders.clone();
    let profile_map = profiles
        .into_iter()
        .map(|profile| (profile.name.clone(), profile))
        .collect::<HashMap<_, _>>();
    let embedder = Arc::new(MockEmbedder);
    let metrics = Arc::new(EmbedderMetrics::default());
    let instrumented =
        Arc::new(InstrumentedEmbedder::new(embedder, metrics, "mock".to_string()));
    let mut embedder_map = HashMap::new();
    embedder_map.insert(default_embedder.clone(), instrumented);
    let embedders = Arc::new(EmbedderRegistry::new(
        default_embedder,
        embedder_map,
        profile_map,
    ));
    let vector_store = Arc::new(TestVectorStore::default());
    let chunker = Chunker::new(None, None, None);
    let reranker = Arc::new(Reranker::new(config.clone(), ApiKeyOverrides::default()));

    let indexer = Indexer::new(
        config,
        metadata.clone(),
        embedders,
        vector_store.clone(),
        chunker,
        reranker,
        ProjectFilter::default(),
    );

    indexer.index_project(&project).await?;

    assert_eq!(metadata.count_paths(&project.name)?, 2);
    assert!(vector_store.count() > 0);

    let filters = SearchFilters {
        projects: Some(vec![project.name.clone()]),
        path_filters: Vec::new(),
        min_score: None,
        limit: 5,
        use_reranker: Some(false),
    };

    let results = indexer.search("s3 bucket", &filters).await?;
    assert!(!results.is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn indexer_updates_and_deletes_paths() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    fs::create_dir_all(&project_root)?;

    let file_path_tf = project_root.join("main.tf");
    fs::write(
        &file_path_tf,
        "resource \"aws_s3_bucket\" \"test\" {\n  bucket = \"demo\"\n}\n",
    )?;
    let file_path_java = project_root.join("Main.java");
    fs::write(
        &file_path_java,
        "public class Main {\n  public static void main(String[] args) {\n    System.out.println(\"hi\");\n  }\n}\n",
    )?;

    let mut config_store =
        ConfigStore::load(true, true, Some(temp.path().join("config.yaml")))?;
    config_store.config_mut().storage.metadata_path = temp.path().join("metadata");
    config_store.config_mut().runtime.reranker_enabled = Some(false);

    let project = ProjectConfig {
        name: "test-project".to_string(),
        path: project_root.clone(),
        watch: false,
        embedder: None,
    };
    config_store.config_mut().projects = vec![project.clone()];

    let metadata = MetadataStore::open(&config_store.config().storage.metadata_path)?;
    let config = Arc::new(Mutex::new(config_store));
    let default_embedder = config.lock().unwrap().config().defaults.embedder.clone();
    let profiles = config.lock().unwrap().config().embedders.clone();
    let profile_map = profiles
        .into_iter()
        .map(|profile| (profile.name.clone(), profile))
        .collect::<HashMap<_, _>>();
    let embedder = Arc::new(MockEmbedder);
    let metrics = Arc::new(EmbedderMetrics::default());
    let instrumented =
        Arc::new(InstrumentedEmbedder::new(embedder, metrics, "mock".to_string()));
    let mut embedder_map = HashMap::new();
    embedder_map.insert(default_embedder.clone(), instrumented);
    let embedders = Arc::new(EmbedderRegistry::new(
        default_embedder,
        embedder_map,
        profile_map,
    ));
    let vector_store = Arc::new(TestVectorStore::default());
    let chunker = Chunker::new(None, None, None);
    let reranker = Arc::new(Reranker::new(config.clone(), ApiKeyOverrides::default()));

    let indexer = Indexer::new(
        config,
        metadata.clone(),
        embedders,
        vector_store.clone(),
        chunker,
        reranker,
        ProjectFilter::default(),
    );

    indexer.index_project(&project).await?;
    let initial_count = vector_store.count();
    assert!(initial_count > 0);
    assert_eq!(metadata.count_paths(&project.name)?, 2);

    fs::write(
        &file_path_java,
        "public class Main {\n  public static void main(String[] args) {\n    System.out.println(\"changed\");\n  }\n}\n",
    )?;
    indexer.index_paths(&project, std::slice::from_ref(&file_path_java)).await?;
    assert_eq!(metadata.count_paths(&project.name)?, 2);

    fs::remove_file(&file_path_tf)?;
    indexer.index_paths(&project, std::slice::from_ref(&file_path_tf)).await?;
    assert_eq!(metadata.count_paths(&project.name)?, 1);
    assert!(vector_store.count() < initial_count);

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn indexer_search_batch_returns_results() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    fs::create_dir_all(&project_root)?;

    fs::write(
        project_root.join("main.tf"),
        "resource \"aws_s3_bucket\" \"test\" {\n  bucket = \"demo\"\n}\n",
    )?;
    fs::write(
        project_root.join("Main.java"),
        "public class Main {\n  public static void main(String[] args) {\n    System.out.println(\"hi\");\n  }\n}\n",
    )?;

    let mut config_store =
        ConfigStore::load(true, true, Some(temp.path().join("config.yaml")))?;
    config_store.config_mut().storage.metadata_path = temp.path().join("metadata");
    config_store.config_mut().runtime.reranker_enabled = Some(false);

    let project = ProjectConfig {
        name: "test-project".to_string(),
        path: project_root.clone(),
        watch: false,
        embedder: None,
    };
    config_store.config_mut().projects = vec![project.clone()];

    let metadata = MetadataStore::open(&config_store.config().storage.metadata_path)?;
    let config = Arc::new(Mutex::new(config_store));
    let default_embedder = config.lock().unwrap().config().defaults.embedder.clone();
    let profiles = config.lock().unwrap().config().embedders.clone();
    let profile_map = profiles
        .into_iter()
        .map(|profile| (profile.name.clone(), profile))
        .collect::<HashMap<_, _>>();
    let embedder = Arc::new(MockEmbedder);
    let metrics = Arc::new(EmbedderMetrics::default());
    let instrumented =
        Arc::new(InstrumentedEmbedder::new(embedder, metrics, "mock".to_string()));
    let mut embedder_map = HashMap::new();
    embedder_map.insert(default_embedder.clone(), instrumented);
    let embedders = Arc::new(EmbedderRegistry::new(
        default_embedder,
        embedder_map,
        profile_map,
    ));
    let vector_store = Arc::new(TestVectorStore::default());
    let chunker = Chunker::new(None, None, None);
    let reranker = Arc::new(Reranker::new(config.clone(), ApiKeyOverrides::default()));

    let indexer = Indexer::new(
        config,
        metadata.clone(),
        embedders,
        vector_store,
        chunker,
        reranker,
        ProjectFilter::default(),
    );

    indexer.index_project(&project).await?;

    let filters = SearchFilters {
        projects: Some(vec![project.name.clone()]),
        path_filters: Vec::new(),
        min_score: None,
        limit: 5,
        use_reranker: Some(false),
    };

    let queries = vec![
        ("s3 bucket".to_string(), filters.clone()),
        ("main class".to_string(), filters),
    ];

    let results = indexer.search_batch(&queries).await?;
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|batch| !batch.is_empty()));

    Ok(())
}


