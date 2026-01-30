use sha2::{Digest, Sha256};
use std::path::Path;
use uuid::Uuid;

pub fn hash_file(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn hash_chunk(file_hash: &str, start_line: usize, end_line: usize, content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(file_hash.as_bytes());
    hasher.update(start_line.to_string().as_bytes());
    hasher.update(end_line.to_string().as_bytes());
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn normalize_path_separators(path: &str) -> String {
    path.replace('\\', "/")
}

pub fn now_iso() -> String {
    let now = chrono::Utc::now();
    now.to_rfc3339()
}

pub fn chunk_id(chunk_hash: &str) -> String {
    Uuid::new_v5(&Uuid::NAMESPACE_OID, chunk_hash.as_bytes()).to_string()
}

pub fn translate_project_path(path: &str) -> (String, Option<String>) {
    if cfg!(windows) {
        return (path.to_string(), None);
    }

    if let Some(mapped) = map_windows_path_to_mnt(path) {
        return (mapped, Some(path.to_string()));
    }

    (path.to_string(), None)
}

pub fn grpc_url_for_qdrant(raw: &str) -> anyhow::Result<String> {
    let raw = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{}", raw)
    };
    let mut url = url::Url::parse(&raw).map_err(|_| anyhow::anyhow!("invalid qdrant url"))?;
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

fn map_windows_path_to_mnt(path: &str) -> Option<String> {
    if path.len() < 2 {
        return None;
    }
    let mut chars = path.chars();
    let drive = chars.next()?;
    let colon = chars.next()?;
    if !drive.is_ascii_alphabetic() || colon != ':' {
        return None;
    }

    let mut rest = &path[2..];
    if rest.starts_with('\\') || rest.starts_with('/') {
        rest = &rest[1..];
    }
    let rest = rest.replace('\\', "/");
    let drive = drive.to_ascii_lowercase();
    let mount = format!("/mnt/{drive}");
    if !Path::new(&mount).exists() {
        return None;
    }

    if rest.is_empty() {
        Some(mount)
    } else {
        Some(format!("{mount}/{rest}"))
    }
}
