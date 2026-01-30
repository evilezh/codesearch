use crate::core::ProjectConfig;
use crate::indexer::Indexer;
use anyhow::Context;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};
use tracing::{debug, info, warn};

const WATCH_DEBOUNCE_MS: u64 = 500;
const WATCH_IDLE_MS: u64 = 3_600_000;

pub struct WatchManager {
    watchers: HashMap<String, RecommendedWatcher>,
}

impl WatchManager {
    pub fn new() -> Self {
        Self {
            watchers: HashMap::new(),
        }
    }

    pub fn is_watching(&self, name: &str) -> bool {
        self.watchers.contains_key(name)
    }

    pub fn watch_count(&self) -> usize {
        self.watchers.len()
    }

    pub fn watched_projects(&self) -> Vec<String> {
        let mut names: Vec<String> = self.watchers.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn stop_watch(&mut self, name: &str) {
        self.watchers.remove(name);
    }

    pub fn set_watch(
        &mut self,
        project: ProjectConfig,
        enabled: bool,
        indexer: Arc<Indexer>,
    ) -> anyhow::Result<()> {
        if enabled {
            if self.watchers.contains_key(&project.name) {
                return Ok(());
            }

            info!(
                "watch enabled project={} path={}",
                project.name,
                project.path.display()
            );
            let (tx, mut rx) = mpsc::unbounded_channel();
            let project_clone = project.clone();
            let indexer_clone = indexer.clone();

            let mut watcher = notify::recommended_watcher(move |res| {
                let _ = tx.send(res);
            })?;

            watcher
                .watch(&project.path, RecursiveMode::Recursive)
                .with_context(|| format!("failed to watch {}", project.path.display()))?;

            tokio::spawn(async move {
                let mut pending: HashSet<PathBuf> = HashSet::new();
                let debounce = tokio::time::sleep(Duration::from_millis(WATCH_IDLE_MS));
                tokio::pin!(debounce);

                loop {
                    tokio::select! {
                        Some(res) = rx.recv() => {
                            if let Ok(event) = res {
                                for path in event.paths {
                                    pending.insert(path);
                                }
                                debug!(
                                    "watch event project={} pending_paths={}",
                                    project_clone.name,
                                    pending.len()
                                );
                                debounce.as_mut().reset(Instant::now() + Duration::from_millis(WATCH_DEBOUNCE_MS));
                            }
                        }
                        _ = &mut debounce => {
                            if !pending.is_empty() {
                                let paths: Vec<PathBuf> = pending.drain().collect();
                                if paths.iter().any(|path| is_ignore_config_path(path)) {
                                    debug!(
                                        "watch indexing project={} reason=ignore-config-change",
                                        project_clone.name
                                    );
                                    if let Err(err) = indexer_clone.index_project(&project_clone).await {
                                        warn!(
                                            "watch reindex failed project={} err={}",
                                            project_clone.name,
                                            err
                                        );
                                    }
                                } else {
                                    debug!(
                                        "watch indexing project={} paths={}",
                                        project_clone.name,
                                        paths.len()
                                    );
                                    if let Err(err) = indexer_clone.index_paths(&project_clone, &paths).await {
                                        warn!(
                                            "watch indexing failed project={} err={}",
                                            project_clone.name,
                                            err
                                        );
                                    }
                                }
                            }
                            debounce.as_mut().reset(Instant::now() + Duration::from_millis(WATCH_IDLE_MS));
                        }
                        else => {
                            break;
                        }
                    }
                }
            });

            self.watchers.insert(project.name.clone(), watcher);
        } else {
            if self.watchers.contains_key(&project.name) {
                info!(
                    "watch disabled project={} path={}",
                    project.name,
                    project.path.display()
                );
            }
            self.watchers.remove(&project.name);
        }
        Ok(())
    }
}

impl Default for WatchManager {
    fn default() -> Self {
        Self::new()
    }
}

fn is_ignore_config_path(path: &std::path::Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    if name == ".gitignore" || name == ".ignore" {
        return true;
    }
    let mut components = path.components().rev();
    let Some(file) = components.next() else {
        return false;
    };
    let Some(info) = components.next() else {
        return false;
    };
    let Some(git) = components.next() else {
        return false;
    };
    file.as_os_str() == "exclude" && info.as_os_str() == "info" && git.as_os_str() == ".git"
}
