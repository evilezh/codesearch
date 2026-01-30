use crate::constants::{OPENAI_MAX_INPUTS, OPENAI_MAX_INPUT_TOKENS, OPENAI_MAX_TOTAL_TOKENS};
use crate::core::{ApiKeyOverrides, Embedder, EmbedderConfig, EmbedderProfile, RateLimitSnapshot};
use anyhow::Context;
use async_trait::async_trait;
use openai_api_rust::embeddings::{EmbeddingsApi, EmbeddingsBody};
use openai_api_rust::{Auth, Error as OpenAIError, OpenAI};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::task::spawn_blocking;
use tokio::time::sleep;
use tiktoken_rs::{cl100k_base, get_bpe_from_model, CoreBPE};
use std::collections::{HashMap, VecDeque};
use std::env;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct EmbedderMetrics {
    started: AtomicU64,
    succeeded: AtomicU64,
    failed: AtomicU64,
    in_flight: AtomicUsize,
    last_start_ms: AtomicU64,
    last_finish_ms: AtomicU64,
    last_error: Mutex<Option<String>>,
    inputs_total: AtomicU64,
    tokens_total: AtomicU64,
    last_batch_tokens: AtomicU64,
    last_batch_inputs: AtomicU64,
}

impl EmbedderMetrics {
    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn record_start(&self) {
        self.started.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        self.last_start_ms.store(Self::now_ms(), Ordering::Relaxed);
    }

    fn record_success(&self) {
        self.succeeded.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
        self.last_finish_ms.store(Self::now_ms(), Ordering::Relaxed);
    }

    fn record_failure(&self, error: String) {
        self.failed.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
        self.last_finish_ms.store(Self::now_ms(), Ordering::Relaxed);
        *self.last_error.lock().unwrap() = Some(error);
    }

    fn record_batch(&self, tokens: u64, inputs: usize) {
        self.inputs_total
            .fetch_add(inputs as u64, Ordering::Relaxed);
        self.tokens_total.fetch_add(tokens, Ordering::Relaxed);
        self.last_batch_tokens.store(tokens, Ordering::Relaxed);
        self.last_batch_inputs
            .store(inputs as u64, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> EmbedderMetricsSnapshot {
        EmbedderMetricsSnapshot {
            started: self.started.load(Ordering::Relaxed),
            succeeded: self.succeeded.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            in_flight: self.in_flight.load(Ordering::Relaxed),
            last_start_ms: self.last_start_ms.load(Ordering::Relaxed),
            last_finish_ms: self.last_finish_ms.load(Ordering::Relaxed),
            last_error: self.last_error.lock().unwrap().clone(),
            inputs_total: self.inputs_total.load(Ordering::Relaxed),
            tokens_total: self.tokens_total.load(Ordering::Relaxed),
            last_batch_tokens: self.last_batch_tokens.load(Ordering::Relaxed),
            last_batch_inputs: self.last_batch_inputs.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone)]
pub struct InstrumentedEmbedder {
    inner: Arc<dyn Embedder>,
    metrics: Arc<EmbedderMetrics>,
    tokenizer: Option<Arc<CoreBPE>>,
}

impl InstrumentedEmbedder {
    pub fn new(inner: Arc<dyn Embedder>, metrics: Arc<EmbedderMetrics>, model: String) -> Self {
        let tokenizer = get_bpe_from_model(&model)
            .or_else(|_| cl100k_base())
            .ok()
            .map(Arc::new);
        Self {
            inner,
            metrics,
            tokenizer,
        }
    }

    pub fn metrics(&self) -> Arc<EmbedderMetrics> {
        Arc::clone(&self.metrics)
    }

    fn estimate_tokens(&self, texts: &[String]) -> Option<u64> {
        let tokenizer = self.tokenizer.as_ref()?;
        Some(
            texts
                .iter()
                .map(|text| tokenizer.encode_ordinary(text).len() as u64)
                .sum(),
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EmbedderMetricsSnapshot {
    pub started: u64,
    pub succeeded: u64,
    pub failed: u64,
    pub in_flight: usize,
    pub last_start_ms: u64,
    pub last_finish_ms: u64,
    pub last_error: Option<String>,
    pub inputs_total: u64,
    pub tokens_total: u64,
    pub last_batch_tokens: u64,
    pub last_batch_inputs: u64,
}

#[derive(Clone)]
pub struct EmbedderRegistry {
    default: String,
    embedders: HashMap<String, Arc<InstrumentedEmbedder>>,
    profiles: HashMap<String, EmbedderProfile>,
}

impl EmbedderRegistry {
    pub fn new(
        default: String,
        embedders: HashMap<String, Arc<InstrumentedEmbedder>>,
        profiles: HashMap<String, EmbedderProfile>,
    ) -> Self {
        Self {
            default,
            embedders,
            profiles,
        }
    }

    pub fn default_name(&self) -> &str {
        &self.default
    }

    pub fn get(&self, name: &str) -> Option<Arc<InstrumentedEmbedder>> {
        self.embedders.get(name).cloned()
    }

    pub fn profile(&self, name: &str) -> Option<&EmbedderProfile> {
        self.profiles.get(name)
    }

    pub fn snapshot(&self) -> EmbedderMetricsSnapshot {
        let mut snapshot = EmbedderMetricsSnapshot {
            started: 0,
            succeeded: 0,
            failed: 0,
            in_flight: 0,
            last_start_ms: 0,
            last_finish_ms: 0,
            last_error: None,
            inputs_total: 0,
            tokens_total: 0,
            last_batch_tokens: 0,
            last_batch_inputs: 0,
        };

        for embedder in self.embedders.values() {
            let metrics = embedder.metrics().snapshot();
            snapshot.started += metrics.started;
            snapshot.succeeded += metrics.succeeded;
            snapshot.failed += metrics.failed;
            snapshot.in_flight += metrics.in_flight;
            snapshot.inputs_total += metrics.inputs_total;
            snapshot.tokens_total += metrics.tokens_total;

            if metrics.last_start_ms > snapshot.last_start_ms {
                snapshot.last_start_ms = metrics.last_start_ms;
            }
            if metrics.last_finish_ms > snapshot.last_finish_ms {
                snapshot.last_finish_ms = metrics.last_finish_ms;
                snapshot.last_batch_tokens = metrics.last_batch_tokens;
                snapshot.last_batch_inputs = metrics.last_batch_inputs;
                snapshot.last_error = metrics.last_error.clone();
            }
        }

        snapshot
    }

    pub fn rate_limit_snapshot(&self, name: &str) -> Option<RateLimitSnapshot> {
        self.embedders
            .get(name)
            .and_then(|embedder| embedder.rate_limit_snapshot())
    }
}

pub struct EmbedderFactory;

impl EmbedderFactory {
    pub fn from_config(
        config: &EmbedderConfig,
        api_keys: ApiKeyOverrides,
    ) -> anyhow::Result<Box<dyn Embedder>> {
        match config.provider.as_str() {
            "ollama" => Ok(Box::new(OllamaEmbedder::new(
                config
                    .base_url
                    .clone()
                    .unwrap_or_else(|| "http://localhost:11434".to_string()),
                config.model.clone(),
            ))),
            "openai" | "openai-compatible" => Ok(Box::new(OpenAIEmbedder::new(
                config
                    .base_url
                    .clone()
                    .unwrap_or_else(|| "https://api.openai.com".to_string()),
                resolve_api_key(
                    config.api_key.clone(),
                    &["CODESEARCH_OPENAI_API_KEY"],
                ),
                config.model.clone(),
                config.tpm_limit,
                config.max_retries.unwrap_or(3),
                config.retry_backoff_ms.unwrap_or(1000),
                api_keys,
            ))),
            "anthropic" => Ok(Box::new(AnthropicEmbedder::new(
                config
                    .base_url
                    .clone()
                    .unwrap_or_else(|| "https://api.anthropic.com".to_string()),
                resolve_api_key(
                    config.api_key.clone(),
                    &["CODESEARCH_ANTHROPIC_API_KEY"],
                ),
                config.model.clone(),
                config.api_version.clone(),
                api_keys,
            ))),
            other => Err(anyhow::anyhow!("unknown embedder provider: {other}")),
        }
    }
}

#[derive(Clone)]
pub struct OllamaEmbedder {
    client: Client,
    base_url: String,
    model: String,
}

impl OllamaEmbedder {
    pub fn new(base_url: String, model: String) -> Self {
        Self {
            client: Client::new(),
            base_url,
            model,
        }
    }
}

#[derive(Serialize)]
struct OllamaEmbedRequest {
    model: String,
    input: Vec<String>,
}

#[derive(Deserialize)]
struct OllamaEmbedResponse {
    embeddings: Vec<Vec<f32>>,
}

#[async_trait]
impl Embedder for OllamaEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let url = format!("{}/api/embed", self.base_url.trim_end_matches('/'));
        let payload = OllamaEmbedRequest {
            model: self.model.clone(),
            input: texts.to_vec(),
        };
        let response = self.client.post(url).json(&payload).send().await?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("ollama embed failed: {} - {}", status, body));
        }
        let data: OllamaEmbedResponse = response.json().await?;
        Ok(data.embeddings)
    }
}

#[derive(Clone)]
pub struct OpenAIEmbedder {
    base_url: String,
    fallback_api_key: Option<String>,
    api_keys: ApiKeyOverrides,
    model: String,
    max_retries: u32,
    retry_backoff_ms: u64,
    tokenizer: CoreBPE,
    rate_limiter: Arc<tokio::sync::Mutex<TokenRateLimiter>>,
}

impl OpenAIEmbedder {
    pub fn new(
        base_url: String,
        fallback_api_key: Option<String>,
        model: String,
        tpm_limit: Option<u64>,
        max_retries: u32,
        retry_backoff_ms: u64,
        api_keys: ApiKeyOverrides,
    ) -> Self {
        let base_url = normalize_openai_base_url(&base_url);
        let tokenizer = get_bpe_from_model(&model)
            .or_else(|_| cl100k_base())
            .expect("failed to init tokenizer");
        let tpm_limit = resolve_tpm_limit(tpm_limit);
        let rate_limiter = Arc::new(tokio::sync::Mutex::new(TokenRateLimiter::new(tpm_limit)));
        Self {
            base_url,
            fallback_api_key,
            api_keys,
            model,
            max_retries,
            retry_backoff_ms,
            tokenizer,
            rate_limiter,
        }
    }

    fn resolve_api_key(&self) -> anyhow::Result<String> {
        if let Some(key) = self.api_keys.openai() {
            return Ok(key);
        }
        if let Some(key) = &self.fallback_api_key {
            return Ok(key.clone());
        }
        Err(anyhow::anyhow!("openai api_key is required"))
    }
}

#[derive(Clone)]
pub struct AnthropicEmbedder {
    client: Client,
    base_url: String,
    fallback_api_key: Option<String>,
    model: String,
    api_version: Option<String>,
    api_keys: ApiKeyOverrides,
}

impl AnthropicEmbedder {
    pub fn new(
        base_url: String,
        fallback_api_key: Option<String>,
        model: String,
        api_version: Option<String>,
        api_keys: ApiKeyOverrides,
    ) -> Self {
        Self {
            client: Client::new(),
            base_url,
            fallback_api_key,
            model,
            api_version,
            api_keys,
        }
    }

    fn resolve_api_key(&self) -> anyhow::Result<String> {
        if let Some(key) = self.api_keys.anthropic() {
            return Ok(key);
        }
        if let Some(key) = &self.fallback_api_key {
            return Ok(key.clone());
        }
        Err(anyhow::anyhow!("anthropic api_key is required"))
    }
}

#[derive(Serialize)]
struct AnthropicEmbedRequest {
    model: String,
    input: Vec<String>,
}

#[derive(Deserialize)]
struct AnthropicEmbedItem {
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
struct AnthropicEmbedResponse {
    data: Vec<AnthropicEmbedItem>,
}

#[async_trait]
impl Embedder for OpenAIEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let batches = self.split_batches(texts)?;
        let mut queue: VecDeque<Vec<String>> = batches.into();
        let mut results = Vec::with_capacity(texts.len());
        let api_key = self.resolve_api_key()?;
        let client = OpenAI::new(Auth::new(&api_key), &self.base_url);

        while let Some(batch) = queue.pop_front() {
            let mut batch = batch;
            let tokens = self.count_tokens(&batch);
            let mut attempt = 0;
            loop {
                wait_for_tokens(&self.rate_limiter, tokens).await;

                let client = client.clone();
                let model = self.model.clone();
                let input = batch.clone();
                let response = spawn_blocking(move || {
                    let body = EmbeddingsBody {
                        model,
                        input,
                        user: None,
                    };
                    client.embeddings_create(&body)
                })
                .await
                .context("openai embed task failed")?;

                match response {
                    Ok(response) => {
                        let data = response
                            .data
                            .context("openai embeddings missing data")?;
                        for item in data {
                            let embedding = item
                                .embedding
                                .context("openai embedding missing vector")?;
                            results.push(embedding.into_iter().map(|v| v as f32).collect());
                        }
                        break;
                    }
                    Err(err) => {
                        if is_max_tokens_per_request(&err) {
                            if batch.len() <= 1 {
                                return Err(anyhow::anyhow!(
                                    "openai embed failed: batch exceeds max tokens after retries"
                                ));
                            }
                            let midpoint = batch.len() / 2;
                            let right = batch.split_off(midpoint);
                            queue.push_front(right);
                            queue.push_front(batch);
                            break;
                        }
                        if let Some(info) = parse_rate_limit(&err) {
                            {
                                let mut guard = self.rate_limiter.lock().await;
                                if let Some(limit) = info.limit_tpm {
                                    guard.update_limit(limit);
                                }
                                guard.note_rate_limit();
                            }
                            let wait = info.retry_after.unwrap_or_else(|| {
                                Duration::from_millis(
                                    self.retry_backoff_ms.saturating_mul(2_u64.saturating_pow(attempt)),
                                )
                            });
                            sleep(wait).await;
                            continue;
                        }

                        let retryable = should_retry_openai_error(&err);
                        if attempt < self.max_retries && retryable {
                            let wait_ms = self.retry_backoff_ms.saturating_mul(2_u64.saturating_pow(attempt));
                            sleep(Duration::from_millis(wait_ms)).await;
                            attempt += 1;
                            continue;
                        }
                        return Err(anyhow::anyhow!("openai embed failed: {}", err));
                    }
                }
            }
        }

        Ok(results)
    }

    fn rate_limit_snapshot(&self) -> Option<RateLimitSnapshot> {
        let guard = self.rate_limiter.try_lock().ok()?;
        Some(guard.snapshot())
    }
}

impl OpenAIEmbedder {
    fn count_tokens(&self, texts: &[String]) -> u64 {
        texts
            .iter()
            .map(|text| self.tokenizer.encode_ordinary(text).len() as u64)
            .sum()
    }

    fn split_batches(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<String>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let max_input_tokens = OPENAI_MAX_INPUT_TOKENS.max(1);
        let max_total_tokens = OPENAI_MAX_TOTAL_TOKENS.max(max_input_tokens);
        let mut batches = Vec::new();
        let mut current = Vec::new();
        let mut current_tokens = 0usize;

        for text in texts {
            let tokens = self.tokenizer.encode_ordinary(text).len();
            if tokens > max_input_tokens {
                return Err(anyhow::anyhow!(
                    "openai input exceeds max tokens ({} > {})",
                    tokens,
                    max_input_tokens
                ));
            }

            if !current.is_empty()
                && (current_tokens + tokens > max_total_tokens || current.len() >= OPENAI_MAX_INPUTS)
            {
                batches.push(current);
                current = Vec::new();
                current_tokens = 0;
            }

            current.push(text.clone());
            current_tokens += tokens;

            if current.len() >= OPENAI_MAX_INPUTS {
                batches.push(current);
                current = Vec::new();
                current_tokens = 0;
            }
        }

        if !current.is_empty() {
            batches.push(current);
        }

        Ok(batches)
    }
}

fn resolve_api_key(config_value: Option<String>, env_keys: &[&str]) -> Option<String> {
    if let Some(value) = config_value
        && !value.trim().is_empty()
    {
        return Some(value);
    }
    for key in env_keys {
        if let Ok(value) = env::var(key)
            && !value.trim().is_empty()
        {
            return Some(value);
        }
    }
    None
}

fn normalize_openai_base_url(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.ends_with("/v1") {
        format!("{}/", trimmed)
    } else {
        format!("{}/v1/", trimmed)
    }
}

fn should_retry_openai_error(err: &openai_api_rust::Error) -> bool {
    match err {
        openai_api_rust::Error::RequestError(_) => true,
        openai_api_rust::Error::ApiError(msg) => {
            let msg = msg.to_lowercase();
            msg.contains("rate_limit") || msg.contains("too many") || msg.contains("429")
        }
    }
}

fn resolve_tpm_limit(config_value: Option<u64>) -> Option<u64> {
    config_value
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Default, Clone)]
struct RateLimitInfo {
    limit_tpm: Option<u64>,
    retry_after: Option<Duration>,
}

fn parse_rate_limit(err: &OpenAIError) -> Option<RateLimitInfo> {
    let OpenAIError::ApiError(msg) = err else {
        return None;
    };

    let mut info = RateLimitInfo::default();
    let mut rate_message = msg.to_string();

    if let Ok(value) = serde_json::from_str::<serde_json::Value>(msg) {
        if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
            rate_message = message.to_string();
        }
        let code = value.pointer("/error/code").and_then(|v| v.as_str());
        let err_type = value.pointer("/error/type").and_then(|v| v.as_str());
        if !(code == Some("rate_limit_exceeded")
            || err_type == Some("tokens")
            || rate_message.to_lowercase().contains("rate limit"))
        {
            return None;
        }
    } else if !rate_message.to_lowercase().contains("rate limit") {
        return None;
    }

    info.limit_tpm = parse_int_after(&rate_message, "Limit ");
    info.retry_after = parse_retry_after(&rate_message);
    Some(info)
}

fn is_max_tokens_per_request(err: &OpenAIError) -> bool {
    let OpenAIError::ApiError(msg) = err else {
        return false;
    };
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(msg) {
        let code = value.pointer("/error/code").and_then(|v| v.as_str());
        if code == Some("max_tokens_per_request") {
            return true;
        }
        if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
            if message.to_lowercase().contains("max_tokens_per_request") {
                return true;
            }
        }
    }
    msg.to_lowercase().contains("max_tokens_per_request")
}

fn parse_retry_after(message: &str) -> Option<Duration> {
    let needle = "Please try again in ";
    let start = message.find(needle)? + needle.len();
    let tail = &message[start..];
    let mut end = 0usize;
    for ch in tail.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    let value = &tail[..end];
    let secs = value.parse::<f64>().ok()?;
    Some(Duration::from_millis((secs * 1000.0).ceil() as u64))
}

fn parse_int_after(message: &str, needle: &str) -> Option<u64> {
    let start = message.find(needle)? + needle.len();
    let tail = &message[start..];
    let mut end = 0usize;
    for ch in tail.chars() {
        if ch.is_ascii_digit() {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    tail[..end].parse::<u64>().ok()
}

struct TokenRateLimiter {
    limit_per_minute: Option<u64>,
    window_start: Instant,
    window_start_ms: u64,
    used_tokens: u64,
    last_rate_limit_ms: Option<u64>,
}

impl TokenRateLimiter {
    fn new(limit_per_minute: Option<u64>) -> Self {
        Self {
            limit_per_minute,
            window_start: Instant::now(),
            window_start_ms: now_ms(),
            used_tokens: 0,
            last_rate_limit_ms: None,
        }
    }

    fn update_limit(&mut self, limit: u64) {
        self.limit_per_minute = Some(limit);
    }

    fn note_rate_limit(&mut self) {
        self.last_rate_limit_ms = Some(now_ms());
    }

    fn try_reserve(&mut self, tokens: u64) -> bool {
        let Some(limit) = self.limit_per_minute else {
            return true;
        };
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_secs(60) {
            self.window_start = Instant::now();
            self.window_start_ms = now_ms();
            self.used_tokens = 0;
        }
        if self.used_tokens.saturating_add(tokens) <= limit {
            self.used_tokens = self.used_tokens.saturating_add(tokens);
            return true;
        }
        false
    }

    fn snapshot(&self) -> RateLimitSnapshot {
        let elapsed = self.window_start.elapsed();
        let remaining = if self.limit_per_minute.is_some() {
            Duration::from_secs(60).saturating_sub(elapsed)
        } else {
            Duration::ZERO
        };
        RateLimitSnapshot {
            limit_tpm: self.limit_per_minute,
            used_tpm: self.used_tokens,
            window_start_ms: self.window_start_ms,
            window_elapsed_ms: elapsed.as_millis() as u64,
            window_remaining_ms: remaining.as_millis() as u64,
            last_rate_limit_ms: self.last_rate_limit_ms,
        }
    }
}

async fn wait_for_tokens(limiter: &tokio::sync::Mutex<TokenRateLimiter>, tokens: u64) {
    loop {
        let ready = {
            let mut guard = limiter.lock().await;
            guard.try_reserve(tokens)
        };
        if ready {
            break;
        }
        sleep(Duration::from_secs(1)).await;
    }
}

#[async_trait]
impl Embedder for AnthropicEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let api_key = self.resolve_api_key()?;
        let url = format!("{}/v1/embeddings", self.base_url.trim_end_matches('/'));
        let payload = AnthropicEmbedRequest {
            model: self.model.clone(),
            input: texts.to_vec(),
        };

        let mut request = self
            .client
            .post(url)
            .header("x-api-key", &api_key)
            .json(&payload);

        if let Some(version) = &self.api_version {
            request = request.header("anthropic-version", version);
        }

        let response = request.send().await?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("anthropic embed failed: {} - {}", status, body));
        }

        let data: AnthropicEmbedResponse = response.json().await?;
        Ok(data.data.into_iter().map(|item| item.embedding).collect())
    }
}

#[async_trait]
impl Embedder for InstrumentedEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        if let Some(tokens) = self.estimate_tokens(texts) {
            self.metrics.record_batch(tokens, texts.len());
        }
        self.metrics.record_start();
        match self.inner.embed(texts).await {
            Ok(result) => {
                self.metrics.record_success();
                Ok(result)
            }
            Err(err) => {
                self.metrics.record_failure(err.to_string());
                Err(err)
            }
        }
    }

    fn rate_limit_snapshot(&self) -> Option<RateLimitSnapshot> {
        self.inner.rate_limit_snapshot()
    }
}

#[derive(Clone)]
pub struct MockEmbedder;

#[async_trait]
impl Embedder for MockEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let mut results = Vec::new();
        for text in texts {
            let score = text.len() as f32;
            results.push(vec![score]);
        }
        Ok(results)
    }
}
