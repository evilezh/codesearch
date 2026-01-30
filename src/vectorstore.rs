use crate::core::{SearchFilters, SearchResult, VectorPoint, VectorStore};
use crate::utils::grpc_url_for_qdrant;
use anyhow::Context;
use async_trait::async_trait;
use qdrant_client::{Payload, Qdrant};
use qdrant_client::qdrant::{
    CollectionExistsRequest, Condition, CreateCollectionBuilder,
    CreateFieldIndexCollectionBuilder, DeleteCollectionBuilder, DeletePointsBuilder,
    Distance, FieldType, Filter, PointStruct, SearchPointsBuilder,
    UpsertPointsBuilder, Value, VectorParamsBuilder, value::Kind as ValueKind,
};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::error;

#[derive(Default, Clone, Debug, Serialize)]
pub struct OpCountsSnapshot {
    pub started: u64,
    pub succeeded: u64,
    pub failed: u64,
}

#[derive(Default, Clone)]
struct OpCounts {
    started: u64,
    succeeded: u64,
    failed: u64,
}

#[derive(Default)]
pub struct VectorMetrics {
    started: AtomicU64,
    succeeded: AtomicU64,
    failed: AtomicU64,
    in_flight: AtomicUsize,
    last_start_ms: AtomicU64,
    last_finish_ms: AtomicU64,
    last_error: Mutex<Option<String>>,
    last_op: Mutex<Option<String>>,
    ops: Mutex<HashMap<String, OpCounts>>,
}

impl VectorMetrics {
    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn record_start(&self, op: &str) {
        self.started.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        self.last_start_ms.store(Self::now_ms(), Ordering::Relaxed);
        *self.last_op.lock().unwrap() = Some(op.to_string());
        let mut ops = self.ops.lock().unwrap();
        let entry = ops.entry(op.to_string()).or_default();
        entry.started = entry.started.saturating_add(1);
    }

    fn record_success(&self, op: &str) {
        self.succeeded.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
        self.last_finish_ms.store(Self::now_ms(), Ordering::Relaxed);
        let mut ops = self.ops.lock().unwrap();
        let entry = ops.entry(op.to_string()).or_default();
        entry.succeeded = entry.succeeded.saturating_add(1);
    }

    fn record_failure(&self, op: &str, error: String) {
        self.failed.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
        self.last_finish_ms.store(Self::now_ms(), Ordering::Relaxed);
        *self.last_error.lock().unwrap() = Some(error);
        let mut ops = self.ops.lock().unwrap();
        let entry = ops.entry(op.to_string()).or_default();
        entry.failed = entry.failed.saturating_add(1);
    }

    pub fn snapshot(&self) -> VectorMetricsSnapshot {
        let ops = self.ops.lock().unwrap();
        let mut ops_snapshot = HashMap::new();
        for (name, counts) in ops.iter() {
            ops_snapshot.insert(
                name.clone(),
                OpCountsSnapshot {
                    started: counts.started,
                    succeeded: counts.succeeded,
                    failed: counts.failed,
                },
            );
        }
        VectorMetricsSnapshot {
            started: self.started.load(Ordering::Relaxed),
            succeeded: self.succeeded.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            in_flight: self.in_flight.load(Ordering::Relaxed),
            last_start_ms: self.last_start_ms.load(Ordering::Relaxed),
            last_finish_ms: self.last_finish_ms.load(Ordering::Relaxed),
            last_error: self.last_error.lock().unwrap().clone(),
            last_op: self.last_op.lock().unwrap().clone(),
            ops: ops_snapshot,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VectorMetricsSnapshot {
    pub started: u64,
    pub succeeded: u64,
    pub failed: u64,
    pub in_flight: usize,
    pub last_start_ms: u64,
    pub last_finish_ms: u64,
    pub last_error: Option<String>,
    pub last_op: Option<String>,
    pub ops: HashMap<String, OpCountsSnapshot>,
}

pub struct QdrantVectorStore {
    client: Qdrant,
    collection: String,
    dimension: usize,
    metrics: Arc<VectorMetrics>,
}

impl QdrantVectorStore {
    pub fn new(
        url: String,
        api_key: Option<String>,
        collection: String,
        dimension: usize,
        metrics: Arc<VectorMetrics>,
    ) -> anyhow::Result<Self> {
        let grpc_url = grpc_url_for_qdrant(&url)?;
        let client = Qdrant::from_url(&grpc_url)
            .api_key(api_key)
            .skip_compatibility_check()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(60))
            .build()
            .context("failed to create qdrant client")?;
        Ok(Self {
            client,
            collection,
            dimension,
            metrics,
        })
    }

    async fn collection_exists(&self) -> anyhow::Result<bool> {
        let op = "collection_exists";
        self.metrics.record_start(op);
        let request = CollectionExistsRequest {
            collection_name: self.collection.clone(),
        };
        let result: anyhow::Result<bool> = self
            .client
            .collection_exists(request)
            .await
            .context("collection_exists failed");
        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn create_collection(&self) -> anyhow::Result<()> {
        let op = "create_collection";
        self.metrics.record_start(op);
        let request = CreateCollectionBuilder::new(self.collection.clone())
            .vectors_config(VectorParamsBuilder::new(
                self.dimension as u64,
                Distance::Cosine,
            ));
        let result: anyhow::Result<()> = self
            .client
            .create_collection(request)
            .await
            .context("create_collection failed")
            .map(|_| ());

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                error!("qdrant create_collection failed err={}", err);
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn ensure_payload_indexes(&self) -> anyhow::Result<()> {
        let op = "ensure_payload_indexes";
        self.metrics.record_start(op);
        let result: anyhow::Result<()> = async {
            let fields = ["project", "path", "language"];
            for field in fields {
                let _ = self
                    .client
                    .create_field_index(
                        CreateFieldIndexCollectionBuilder::new(
                            self.collection.clone(),
                            field,
                            FieldType::Keyword,
                        ),
                    )
                    .await;
            }
            Ok(())
        }
        .await;

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    fn filter_by_project(project: &str) -> Filter {
        Filter::must([Condition::matches("project", project.to_string())])
    }

    fn filter_by_projects(projects: &[String]) -> Filter {
        if projects.len() == 1 {
            return Self::filter_by_project(&projects[0]);
        }

        let conditions = projects
            .iter()
            .cloned()
            .map(|project| Condition::matches("project", project))
            .collect::<Vec<_>>();
        Filter::min_should(1, conditions)
    }

    fn filter_by_project_path(project: &str, path: &str) -> Filter {
        Filter::must([
            Condition::matches("project", project.to_string()),
            Condition::matches("path", path.to_string()),
        ])
    }
}

#[async_trait]
impl VectorStore for QdrantVectorStore {
    async fn ensure_collection(&self) -> anyhow::Result<()> {
        let op = "ensure_collection";
        self.metrics.record_start(op);
        let result: anyhow::Result<()> = async {
            if !self.collection_exists().await? {
                self.create_collection().await?;
            }
            self.ensure_payload_indexes().await?;
            Ok(())
        }
        .await;

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn reset_collection(&self) -> anyhow::Result<()> {
        let op = "reset_collection";
        self.metrics.record_start(op);
        let result: anyhow::Result<()> = async {
            let _ = self
                .client
                .delete_collection(DeleteCollectionBuilder::new(self.collection.clone()))
                .await;
            self.create_collection().await?;
            self.ensure_payload_indexes().await?;
            Ok(())
        }
        .await;

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn upsert(&self, points: Vec<VectorPoint>) -> anyhow::Result<()> {
        if points.is_empty() {
            return Ok(());
        }

        let op = "upsert";
        self.metrics.record_start(op);
        let collection = self.collection.clone();
        let result: anyhow::Result<()> = async {
            let mut payload_points = Vec::with_capacity(points.len());
            for point in points {
                let payload = payload_from_json(point.payload)?;
                let point = PointStruct::new(point.id, point.vector, payload);
                payload_points.push(point);
            }
            self.client
                .upsert_points(
                    UpsertPointsBuilder::new(collection, payload_points).wait(true),
                )
                .await
                .context("upsert_points failed")?;
            Ok(())
        }
        .await;

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                error!("qdrant upsert failed err={}", err);
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn search(&self, vector: Vec<f32>, filters: &SearchFilters) -> anyhow::Result<Vec<SearchResult>> {
        let op = "search";
        self.metrics.record_start(op);
        let filter = filters
            .projects
            .as_ref()
            .map(|projects| Self::filter_by_projects(projects));
        let mut request = SearchPointsBuilder::new(
            self.collection.clone(),
            vector,
            filters.limit as u64,
        )
        .with_payload(true);
        if let Some(filter) = filter {
            request = request.filter(filter);
        }
        if let Some(min_score) = filters.min_score {
            request = request.score_threshold(min_score);
        }

        let result: anyhow::Result<Vec<SearchResult>> = async {
            let response = self
                .client
                .search_points(request)
                .await
                .context("search_points failed")?;
            let mut results = Vec::new();
            for point in response.result {
                if let Some(result) = payload_to_result(point.score, &point.payload) {
                    results.push(result);
                }
            }
            Ok(results)
        }
        .await;

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                error!("qdrant search failed err={}", err);
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn delete_by_project(&self, project: &str) -> anyhow::Result<()> {
        let op = "delete_by_project";
        self.metrics.record_start(op);
        let filter = Self::filter_by_project(project);
        let result: anyhow::Result<()> = self
            .client
            .delete_points(
                DeletePointsBuilder::new(self.collection.clone())
                    .points(filter)
                    .wait(true),
            )
            .await
            .context("delete_points failed")
            .map(|_| ());

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                error!("qdrant delete_by_project failed err={}", err);
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }

    async fn delete_by_project_path(&self, project: &str, path: &str) -> anyhow::Result<()> {
        let op = "delete_by_project_path";
        self.metrics.record_start(op);
        let filter = Self::filter_by_project_path(project, path);
        let result: anyhow::Result<()> = self
            .client
            .delete_points(
                DeletePointsBuilder::new(self.collection.clone())
                    .points(filter)
                    .wait(true),
            )
            .await
            .context("delete_points failed")
            .map(|_| ());

        match result {
            Ok(value) => {
                self.metrics.record_success(op);
                Ok(value)
            }
            Err(err) => {
                error!("qdrant delete_by_project_path failed err={}", err);
                self.metrics.record_failure(op, err.to_string());
                Err(err)
            }
        }
    }
}

fn payload_from_json(payload: serde_json::Value) -> anyhow::Result<Payload> {
    Payload::try_from(payload).context("payload must be an object")
}

fn payload_to_result(score: f32, payload: &HashMap<String, Value>) -> Option<SearchResult> {
    let project = payload_string(payload, "project")?;
    let path = payload_string(payload, "path")?;
    let start_line = payload_u64(payload, "start_line")? as usize;
    let end_line = payload_u64(payload, "end_line")? as usize;
    let language = payload_string(payload, "language")?;
    let content = payload_string(payload, "content")?;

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

fn payload_string(payload: &HashMap<String, Value>, key: &str) -> Option<String> {
    match payload.get(key)?.kind.as_ref()? {
        ValueKind::StringValue(value) => Some(value.clone()),
        ValueKind::IntegerValue(value) => Some(value.to_string()),
        ValueKind::DoubleValue(value) => Some(value.to_string()),
        ValueKind::BoolValue(value) => Some(value.to_string()),
        _ => None,
    }
}

fn payload_u64(payload: &HashMap<String, Value>, key: &str) -> Option<u64> {
    match payload.get(key)?.kind.as_ref()? {
        ValueKind::IntegerValue(value) => u64::try_from(*value).ok(),
        ValueKind::DoubleValue(value) => {
            if *value < 0.0 {
                None
            } else {
                Some(*value as u64)
            }
        }
        ValueKind::StringValue(value) => value.parse::<u64>().ok(),
        _ => None,
    }
}
