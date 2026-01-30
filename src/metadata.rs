use crate::core::{ChunkMeta, ProjectState};
use anyhow::Context;
use sled::IVec;
use std::path::Path;
use std::collections::HashSet;

#[derive(Clone)]
pub struct MetadataStore {
    db: sled::Db,
    project_path: sled::Tree,
    chunk_meta: sled::Tree,
    project_state: sled::Tree,
}

impl MetadataStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let db = sled::open(path).with_context(|| format!("failed to open metadata db at {}", path.display()))?;
        let project_path = db.open_tree("project_path")?;
        let chunk_meta = db.open_tree("chunk_meta")?;
        let project_state = db.open_tree("project_state")?;
        Ok(Self { db, project_path, chunk_meta, project_state })
    }

    pub fn get_file_hash(&self, project: &str, path: &str) -> Option<String> {
        let key = project_path_key(project, path);
        self.project_path.get(key).ok().flatten().map(decode_string)
    }

    pub fn set_file_hash(&self, project: &str, path: &str, hash: &str) -> anyhow::Result<()> {
        let key = project_path_key(project, path);
        self.project_path.insert(key, hash.as_bytes())?;
        Ok(())
    }

    pub fn delete_path(&self, project: &str, path: &str) -> anyhow::Result<()> {
        let prefix = format!("{project}\u{0}");
        let path_key = project_path_key(project, path);
        self.project_path.remove(path_key)?;

        let chunk_prefix = format!("{project}\u{0}{path}\u{0}");
        for item in self.chunk_meta.scan_prefix(chunk_prefix.as_bytes()) {
            let (key, _) = item?;
            self.chunk_meta.remove(key)?;
        }

        if self.project_path.scan_prefix(prefix.as_bytes()).next().is_none() {
            self.project_state.remove(project.as_bytes())?;
        }
        Ok(())
    }

    pub fn list_paths(&self, project: &str) -> anyhow::Result<Vec<String>> {
        let prefix = format!("{project}\u{0}");
        let mut paths = Vec::new();
        for item in self.project_path.scan_prefix(prefix.as_bytes()) {
            let (key, _) = item?;
            if let Some(path) = project_path_key_to_path(&key, project) {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    pub fn list_projects(&self) -> anyhow::Result<Vec<String>> {
        let mut projects: HashSet<String> = HashSet::new();
        for item in self.project_state.iter() {
            let (key, _) = item?;
            if let Ok(name) = String::from_utf8(key.to_vec()) {
                projects.insert(name);
            }
        }
        for item in self.project_path.iter() {
            let (key, _) = item?;
            if let Some(project) = project_from_key(&key) {
                projects.insert(project);
            }
        }
        let mut list: Vec<String> = projects.into_iter().collect();
        list.sort();
        Ok(list)
    }

    pub fn count_paths(&self, project: &str) -> anyhow::Result<usize> {
        let prefix = format!("{project}\u{0}");
        let mut count = 0;
        for item in self.project_path.scan_prefix(prefix.as_bytes()) {
            item?;
            count += 1;
        }
        Ok(count)
    }

    pub fn count_chunks(&self, project: &str) -> anyhow::Result<usize> {
        let prefix = format!("{project}\u{0}");
        let mut count = 0;
        for item in self.chunk_meta.scan_prefix(prefix.as_bytes()) {
            item?;
            count += 1;
        }
        Ok(count)
    }


    pub fn set_chunk_meta(&self, project: &str, path: &str, meta: &ChunkMeta) -> anyhow::Result<()> {
        let key = chunk_meta_key(project, path, &meta.chunk_hash);
        let value = bincode::serialize(meta)?;
        self.chunk_meta.insert(key, value)?;
        Ok(())
    }

    pub fn delete_project(&self, project: &str) -> anyhow::Result<()> {
        let prefix = format!("{project}\u{0}");
        for item in self.project_path.scan_prefix(prefix.as_bytes()) {
            let (key, _) = item?;
            self.project_path.remove(key)?;
        }
        for item in self.chunk_meta.scan_prefix(prefix.as_bytes()) {
            let (key, _) = item?;
            self.chunk_meta.remove(key)?;
        }
        self.project_state.remove(project.as_bytes())?;
        Ok(())
    }

    pub fn clear_all(&self) -> anyhow::Result<()> {
        self.project_path.clear()?;
        self.chunk_meta.clear()?;
        self.project_state.clear()?;
        Ok(())
    }

    pub fn set_project_state(&self, project: &str, state: &ProjectState) -> anyhow::Result<()> {
        let value = bincode::serialize(state)?;
        self.project_state.insert(project.as_bytes(), value)?;
        Ok(())
    }

    pub fn get_project_state(&self, project: &str) -> anyhow::Result<Option<ProjectState>> {
        if let Some(value) = self.project_state.get(project.as_bytes())? {
            let state = bincode::deserialize::<ProjectState>(&value)?;
            return Ok(Some(state));
        }
        Ok(None)
    }

    pub fn flush(&self) -> anyhow::Result<()> {
        self.db.flush()?;
        Ok(())
    }
}

fn project_path_key(project: &str, path: &str) -> Vec<u8> {
    format!("{project}\u{0}{path}").into_bytes()
}

fn project_path_key_to_path(key: &IVec, project: &str) -> Option<String> {
    let prefix = format!("{project}\u{0}");
    let key_str = String::from_utf8_lossy(key);
    if key_str.starts_with(&prefix) {
        return Some(key_str[prefix.len()..].to_string());
    }
    None
}

fn project_from_key(key: &IVec) -> Option<String> {
    let key_str = String::from_utf8_lossy(key);
    key_str.split_once('\u{0}').map(|(project, _)| project.to_string())
}

fn chunk_meta_key(project: &str, path: &str, chunk_hash: &str) -> Vec<u8> {
    format!("{project}\u{0}{path}\u{0}{chunk_hash}").into_bytes()
}

fn decode_string(value: IVec) -> String {
    String::from_utf8_lossy(&value).to_string()
}
