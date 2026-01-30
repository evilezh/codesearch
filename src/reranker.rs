use crate::config::{ConfigStore, ResolvedRerankerProfile};
use crate::core::{ApiKeyOverrides, RerankerSettings, SearchResult};
use anyhow::Context;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tracing::warn;

const MAX_SNIPPET_CHARS: usize = 1600;

#[derive(Clone)]
pub struct Reranker {
    client: Client,
    config: Arc<Mutex<ConfigStore>>,
    api_keys: ApiKeyOverrides,
}

impl Reranker {
    pub fn new(config: Arc<Mutex<ConfigStore>>, api_keys: ApiKeyOverrides) -> Self {
        Self {
            client: Client::new(),
            config,
            api_keys,
        }
    }

    pub async fn rerank(
        &self,
        query: &str,
        results: Vec<SearchResult>,
    ) -> anyhow::Result<Vec<SearchResult>> {
        if results.is_empty() {
            return Ok(results);
        }

        let (settings, primary_profile, secondary_profile) = {
            let guard = self.config.lock().unwrap();
            let settings = guard.reranker_settings();
            if !settings.enabled {
                return Ok(results);
            }
            let primary = guard.resolve_reranker_profile(&settings.primary)?;
            let secondary = if settings.use_top10 {
                if let Some(name) = &settings.secondary {
                    Some(guard.resolve_reranker_profile(name)?)
                } else {
                    None
                }
            } else {
                None
            };
            (settings, primary, secondary)
        };

        let rerank_result = self
            .rerank_with_config(query, results.clone(), &settings, &primary_profile, secondary_profile.as_ref())
            .await;
        match rerank_result {
            Ok(ranked) => Ok(ranked),
            Err(err) => {
                warn!("reranker failed: {err}");
                Ok(results)
            }
        }
    }

    async fn rerank_with_config(
        &self,
        query: &str,
        results: Vec<SearchResult>,
        settings: &RerankerSettings,
        primary_profile: &ResolvedRerankerProfile,
        secondary_profile: Option<&ResolvedRerankerProfile>,
    ) -> anyhow::Result<Vec<SearchResult>> {
        let primary_k = settings.primary_k.max(1).min(results.len());
        let mut ranked = self
            .rerank_with_profile(query, &results[..primary_k], primary_profile)
            .await?;
        ranked.extend(results.into_iter().skip(primary_k));

        if settings.use_top10 {
            if let Some(secondary) = secondary_profile {
                let secondary_k = settings.secondary_k.max(1).min(ranked.len());
                let top_slice = ranked[..secondary_k].to_vec();
                let reranked_top = self
                    .rerank_with_profile(query, &top_slice, secondary)
                    .await?;
                ranked.splice(0..secondary_k, reranked_top);
            }
        }

        Ok(ranked)
    }

    async fn rerank_with_profile(
        &self,
        query: &str,
        results: &[SearchResult],
        profile: &ResolvedRerankerProfile,
    ) -> anyhow::Result<Vec<SearchResult>> {
        if results.is_empty() {
            return Ok(results.to_vec());
        }

        let candidates = build_candidates(results, MAX_SNIPPET_CHARS);

        let scores = match profile.provider.as_str() {
            "openai" | "openai-compatible" => {
                let api_key = self.resolve_openai_key(profile)?;
                self.request_scores_openai(query, &candidates, profile, &api_key)
                    .await?
            }
            "ollama" => self.request_scores_ollama(query, &candidates, profile).await?,
            other => return Err(anyhow::anyhow!("unknown reranker provider: {other}")),
        };

        let mut scored = Vec::new();
        let mut unscored = Vec::new();
        for (idx, result) in results.iter().cloned().enumerate() {
            if let Some(score) = scores.get(&idx).copied() {
                let normalized = (score / 100.0).clamp(0.0, 1.0);
                let mut result = result;
                result.score = normalized;
                scored.push((score, idx, result));
            } else {
                unscored.push((idx, result));
            }
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut ordered = scored.into_iter().map(|(_, _, result)| result).collect::<Vec<_>>();
        unscored.sort_by_key(|(idx, _)| *idx);
        ordered.extend(unscored.into_iter().map(|(_, result)| result));
        Ok(ordered)
    }

    fn resolve_openai_key(&self, profile: &ResolvedRerankerProfile) -> anyhow::Result<String> {
        if let Some(key) = self.api_keys.openai() {
            return Ok(key);
        }
        if let Some(key) = &profile.api_key {
            return Ok(key.clone());
        }
        if let Ok(value) = std::env::var("CODESEARCH_OPENAI_API_KEY")
            && !value.trim().is_empty()
        {
            return Ok(value);
        }
        if let Ok(value) = std::env::var("OPENAI_API_KEY")
            && !value.trim().is_empty()
        {
            return Ok(value);
        }
        Err(anyhow::anyhow!("openai api_key is required for reranking"))
    }

    async fn request_scores_openai(
        &self,
        query: &str,
        candidates: &[Candidate],
        profile: &ResolvedRerankerProfile,
        api_key: &str,
    ) -> anyhow::Result<HashMap<usize, f32>> {
        let system_prompt = "You are a relevance scoring system. Score each candidate by how well it answers the query. Return ONLY JSON as {\"results\": [{\"id\": number, \"score\": 0-100}]}.";
        let url = format!("{}/v1/responses", profile.base_url.trim_end_matches('/'));

        let user_prompt = build_prompt(query, candidates);
        let request = ResponseRequest {
            model: profile.model.to_string(),
            input: vec![ResponseInput {
                role: "user",
                content: vec![ResponseContent {
                    r#type: "input_text",
                    text: &user_prompt,
                }],
            }],
            instructions: Some(system_prompt),
            max_output_tokens: None,
            text: Some(ResponseText {
                format: ResponseFormat { r#type: "json_object" },
            }),
        };

        let response = self
            .client
            .post(&url)
            .bearer_auth(api_key)
            .json(&request)
            .send()
            .await
            .context("reranker request failed")?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("reranker error: {} - {}", status, body));
        }

        let payload: Value = response.json().await.context("reranker response parse failed")?;
        if let Some(output_text) = extract_output_text(&payload) {
            return parse_scores(&output_text);
        }
        if let Some(scores) = extract_scores_from_value(&payload) {
            return Ok(scores);
        }

        let raw = serde_json::to_string(&payload).unwrap_or_default();
        let preview = if raw.len() > 2000 { format!("{}…", &raw[..2000]) } else { raw };
        warn!("reranker output missing text; response preview: {}", preview);
        Err(anyhow::anyhow!("reranker output missing text"))
    }

    async fn request_scores_ollama(
        &self,
        query: &str,
        candidates: &[Candidate],
        profile: &ResolvedRerankerProfile,
    ) -> anyhow::Result<HashMap<usize, f32>> {
        let system_prompt = "You are a relevance scoring system. Score each candidate by how well it answers the query. Return ONLY JSON as {\"results\": [{\"id\": number, \"score\": 0-100}]}.";
        let user_prompt = build_prompt(query, candidates);
        let prompt = format!("{}\n\n{}", system_prompt, user_prompt);

        let url = format!("{}/api/generate", profile.base_url.trim_end_matches('/'));
        let request = OllamaGenerateRequest {
            model: profile.model.clone(),
            prompt,
            stream: false,
            format: Some("json"),
        };

        let response = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .await
            .context("ollama reranker request failed")?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("ollama reranker error: {} - {}", status, body));
        }

        let payload: Value = response.json().await.context("ollama reranker response parse failed")?;
        if let Some(text) = payload.get("response").and_then(|v| v.as_str()) {
            return parse_scores(text);
        }
        if let Some(text) = payload
            .get("message")
            .and_then(|v| v.get("content"))
            .and_then(|v| v.as_str())
        {
            return parse_scores(text);
        }

        let raw = serde_json::to_string(&payload).unwrap_or_default();
        let preview = if raw.len() > 2000 { format!("{}…", &raw[..2000]) } else { raw };
        warn!("ollama reranker output missing text; response preview: {}", preview);
        Err(anyhow::anyhow!("ollama reranker output missing text"))
    }
}

#[derive(Clone)]
struct Candidate {
    id: usize,
    path: String,
    language: String,
    content: String,
}

#[derive(Serialize)]
struct ResponseRequest<'a> {
    model: String,
    input: Vec<ResponseInput<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<ResponseText>,
}

#[derive(Serialize)]
struct ResponseInput<'a> {
    role: &'static str,
    content: Vec<ResponseContent<'a>>,
}

#[derive(Serialize)]
struct ResponseContent<'a> {
    #[serde(rename = "type")]
    r#type: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct ResponseText {
    format: ResponseFormat,
}

#[derive(Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    r#type: &'static str,
}

#[derive(Serialize)]
struct OllamaGenerateRequest {
    model: String,
    prompt: String,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'static str>,
}

fn build_prompt(query: &str, candidates: &[Candidate]) -> String {
    let mut prompt = String::new();
    prompt.push_str("Query:\n");
    prompt.push_str(query);
    prompt.push_str("\n\nCandidates:\n");
    for candidate in candidates {
        prompt.push_str(&format!(
            "[{}] {} ({})\n{}\n\n",
            candidate.id,
            candidate.path,
            candidate.language,
            candidate.content
        ));
    }
    prompt.push_str("Return ONLY JSON object with a \"results\" array.");
    prompt
}

fn trim_snippet_with_limit(content: &str, limit: usize) -> String {
    let trimmed = content.trim();
    if trimmed.len() <= limit {
        return trimmed.to_string();
    }
    let mut shortened = trimmed.chars().take(limit).collect::<String>();
    shortened.push_str("...");
    shortened
}

fn build_candidates(results: &[SearchResult], limit: usize) -> Vec<Candidate> {
    results
        .iter()
        .enumerate()
        .map(|(idx, result)| Candidate {
            id: idx,
            path: result.path.clone(),
            language: result.language.clone(),
            content: trim_snippet_with_limit(&result.content, limit),
        })
        .collect()
}

fn extract_output_text(value: &Value) -> Option<String> {
    if let Some(text) = value.get("output_text").and_then(|v| v.as_str()) {
        if !text.trim().is_empty() {
            return Some(text.to_string());
        }
    }
    if let Some(texts) = value.get("output_text").and_then(|v| v.as_array()) {
        let joined = texts
            .iter()
            .filter_map(|item| item.as_str())
            .collect::<Vec<_>>()
            .join("");
        if !joined.trim().is_empty() {
            return Some(joined);
        }
    }

    if let Some(output) = value.get("output").and_then(|v| v.as_array()) {
        let mut parts = Vec::new();
        for item in output {
            if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                parts.push(text.to_string());
                continue;
            }
            if let Some(text) = item.get("output_text").and_then(|v| v.as_str()) {
                parts.push(text.to_string());
                continue;
            }
            if let Some(text) = item.get("summary_text").and_then(|v| v.as_str()) {
                parts.push(text.to_string());
                continue;
            }
            if let Some(content) = item.get("content").and_then(|v| v.as_str()) {
                parts.push(content.to_string());
                continue;
            }
            if let Some(content) = item.get("content").and_then(|v| v.as_object()) {
                if let Some(text) = content.get("text").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                    continue;
                }
                if let Some(text) = content.get("output_text").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                    continue;
                }
                if let Some(text) = content.get("summary_text").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                    continue;
                }
                if let Some(text) = content.get("refusal").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                    continue;
                }
            }
            if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                for part in content {
                    if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                        parts.push(text.to_string());
                        continue;
                    }
                    if let Some(text) = part.get("output_text").and_then(|v| v.as_str()) {
                        parts.push(text.to_string());
                        continue;
                    }
                    if let Some(text) = part.get("summary_text").and_then(|v| v.as_str()) {
                        parts.push(text.to_string());
                        continue;
                    }
                    if let Some(text) = part.get("refusal").and_then(|v| v.as_str()) {
                        parts.push(text.to_string());
                        continue;
                    }
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join(""));
        }
    }

    if let Some(output) = value.get("output").and_then(|v| v.as_object()) {
        if let Some(text) = output.get("text").and_then(|v| v.as_str()) {
            return Some(text.to_string());
        }
        if let Some(text) = output.get("output_text").and_then(|v| v.as_str()) {
            return Some(text.to_string());
        }
        if let Some(text) = output.get("summary_text").and_then(|v| v.as_str()) {
            return Some(text.to_string());
        }
    }

    if let Some(choices) = value.get("choices").and_then(|v| v.as_array()) {
        for choice in choices {
            if let Some(text) = choice
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
            {
                return Some(text.to_string());
            }
        }
    }

    None
}

fn extract_scores_from_value(value: &Value) -> Option<HashMap<usize, f32>> {
    if let Some(scores) = parse_scores_from_value(value) {
        return Some(scores);
    }
    None
}

fn parse_scores_from_value(value: &Value) -> Option<HashMap<usize, f32>> {
    match value {
        Value::Array(array) => {
            if array.iter().all(|item| item.get("id").is_some() && (item.get("score").is_some() || item.get("score_0_100").is_some())) {
                return parse_score_items(array);
            }
            for item in array {
                if let Some(scores) = parse_scores_from_value(item) {
                    return Some(scores);
                }
            }
        }
        Value::Object(map) => {
            for key in ["results", "scores", "items"] {
                if let Some(Value::Array(array)) = map.get(key) {
                    if let Some(scores) = parse_score_items(array) {
                        return Some(scores);
                    }
                }
            }
            for value in map.values() {
                if let Some(scores) = parse_scores_from_value(value) {
                    return Some(scores);
                }
            }
        }
        _ => {}
    }
    None
}

fn parse_score_items(items: &[Value]) -> Option<HashMap<usize, f32>> {
    let mut scores = HashMap::new();
    for item in items {
        let id_value = item.get("id");
        let score_value = item.get("score").or_else(|| item.get("score_0_100"));
        let Some(score_value) = score_value else { continue };

        let score = score_value.as_f64().unwrap_or(0.0) as f32;
        let id = if let Some(id) = id_value.and_then(|v| v.as_u64()) {
            id as usize
        } else if let Some(id) = id_value.and_then(|v| v.as_str()) {
            id.parse::<usize>().unwrap_or(0)
        } else {
            continue;
        };
        scores.insert(id, score);
    }
    if scores.is_empty() {
        None
    } else {
        Some(scores)
    }
}

fn parse_scores(text: &str) -> anyhow::Result<HashMap<usize, f32>> {
    let json_text = extract_json(text).unwrap_or(text.trim());
    let value: Value = serde_json::from_str(json_text).context("reranker output invalid JSON")?;

    let mut items = Vec::new();
    match value {
        Value::Array(array) => items = array,
        Value::Object(mut map) => {
            if let Some(array) = map.remove("results").and_then(|v| v.as_array().cloned()) {
                items = array;
            } else if let Some(array) = map.remove("scores").and_then(|v| v.as_array().cloned()) {
                items = array;
            } else if let Some(array) = map.remove("items").and_then(|v| v.as_array().cloned()) {
                items = array;
            }
        }
        _ => {}
    }

    let mut scores = HashMap::new();
    for item in items {
        let id_value = item.get("id");
        let score_value = item.get("score").or_else(|| item.get("score_0_100"));
        let Some(score_value) = score_value else { continue };

        let score = score_value.as_f64().unwrap_or(0.0) as f32;
        let id = if let Some(id) = id_value.and_then(|v| v.as_u64()) {
            id as usize
        } else if let Some(id) = id_value.and_then(|v| v.as_str()) {
            id.parse::<usize>().unwrap_or(0)
        } else {
            continue;
        };
        scores.insert(id, score);
    }

    Ok(scores)
}

fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('[').or_else(|| text.find('{'))?;
    let end = text.rfind(']').or_else(|| text.rfind('}'))?;
    if end <= start {
        return None;
    }
    Some(&text[start..=end])
}
