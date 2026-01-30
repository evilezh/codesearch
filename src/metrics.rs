use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default, Clone)]
struct ProjectCounts {
    count: u64,
    failed: u64,
    total_ms: u64,
    last_ms: u64,
    last_at_ms: u64,
}

#[derive(Clone, Serialize)]
pub struct ProjectSearchStats {
    pub project: String,
    pub count: u64,
    pub failed: u64,
    pub avg_ms: u64,
    pub last_ms: u64,
    pub last_at_ms: u64,
}

#[derive(Clone, Serialize)]
pub struct QueryLogEntry {
    pub query: String,
    pub projects: Vec<String>,
    pub duration_ms: u64,
    pub result_count: usize,
    pub at_ms: u64,
    pub ok: bool,
}

#[derive(Clone, Serialize)]
pub struct SearchMetricsSnapshot {
    pub started_ms: u64,
    pub total: u64,
    pub failed: u64,
    pub total_ms: u64,
    pub avg_ms: u64,
    pub per_project: Vec<ProjectSearchStats>,
    pub recent: Vec<QueryLogEntry>,
}

pub struct SearchMetrics {
    started_ms: u64,
    total: AtomicU64,
    failed: AtomicU64,
    total_ms: AtomicU64,
    per_project: Mutex<HashMap<String, ProjectCounts>>,
    recent: Mutex<VecDeque<QueryLogEntry>>,
    max_recent: usize,
}

impl SearchMetrics {
    pub fn new(max_recent: usize) -> Self {
        Self {
            started_ms: Self::now_ms(),
            total: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            total_ms: AtomicU64::new(0),
            per_project: Mutex::new(HashMap::new()),
            recent: Mutex::new(VecDeque::with_capacity(max_recent)),
            max_recent,
        }
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn record_search(
        &self,
        query: &str,
        projects: &[String],
        duration_ms: u64,
        result_count: usize,
        ok: bool,
    ) {
        self.total.fetch_add(1, Ordering::Relaxed);
        self.total_ms.fetch_add(duration_ms, Ordering::Relaxed);
        if !ok {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }

        let now_ms = Self::now_ms();
        let mut per_project = self.per_project.lock().unwrap();
        let mut target_projects: Vec<String> = projects.to_vec();
        if target_projects.is_empty() {
            target_projects.push("(unknown)".to_string());
        }
        for project in &target_projects {
            let entry = per_project.entry(project.clone()).or_default();
            entry.count = entry.count.saturating_add(1);
            if !ok {
                entry.failed = entry.failed.saturating_add(1);
            }
            entry.total_ms = entry.total_ms.saturating_add(duration_ms);
            entry.last_ms = duration_ms;
            entry.last_at_ms = now_ms;
        }

        let mut recent = self.recent.lock().unwrap();
        if recent.len() >= self.max_recent {
            recent.pop_front();
        }
        recent.push_back(QueryLogEntry {
            query: truncate_query(query),
            projects: target_projects,
            duration_ms,
            result_count,
            at_ms: now_ms,
            ok,
        });
    }

    pub fn snapshot(&self) -> SearchMetricsSnapshot {
        let total = self.total.load(Ordering::Relaxed);
        let total_ms = self.total_ms.load(Ordering::Relaxed);
        let failed = self.failed.load(Ordering::Relaxed);
        let avg_ms = if total == 0 { 0 } else { total_ms / total };

        let per_project = {
            let guard = self.per_project.lock().unwrap();
            let mut stats: Vec<ProjectSearchStats> = guard
                .iter()
                .map(|(project, counts)| ProjectSearchStats {
                    project: project.clone(),
                    count: counts.count,
                    failed: counts.failed,
                    avg_ms: if counts.count == 0 {
                        0
                    } else {
                        counts.total_ms / counts.count
                    },
                    last_ms: counts.last_ms,
                    last_at_ms: counts.last_at_ms,
                })
                .collect();
            stats.sort_by(|a, b| b.count.cmp(&a.count));
            stats
        };

        let recent = self.recent.lock().unwrap().iter().cloned().collect();

        SearchMetricsSnapshot {
            started_ms: self.started_ms,
            total,
            failed,
            total_ms,
            avg_ms,
            per_project,
            recent,
        }
    }
}

fn truncate_query(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.len() <= 200 {
        return trimmed.to_string();
    }
    let mut shortened = trimmed.chars().take(200).collect::<String>();
    shortened.push_str("...");
    shortened
}
