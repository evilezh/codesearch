export type UiProject = {
  name: string;
  path: string;
  watch: boolean;
  indexing: boolean;
  last_indexed: string;
  file_count: number;
  chunk_count: number;
  embedder?: string | null;
};

export type UiActivity = {
  project: string;
  last_activity_ms_ago: number;
  files_seen: number;
};

export type UiProgress = {
  project: string;
  phase: string;
  step?: string | null;
  last_update_ms_ago: number;
  entries_seen: number;
  files_seen: number;
  files_indexed: number;
  last_path?: string | null;
  current_bytes?: number | null;
  current_chunks?: number | null;
};

export type ProviderConfig = {
  name: string;
  kind: string;
  base_url: string;
  api_key_env?: string | null;
  api_version?: string | null;
};

export type EmbedderProfile = {
  name: string;
  provider: string;
  model: string;
  dimension: number;
  batch_size?: number | null;
  batch_max_tokens?: number | null;
  tpm_limit?: number | null;
  max_concurrency?: number | null;
  max_retries?: number | null;
  retry_backoff_ms?: number | null;
};

export type RerankerProfile = {
  name: string;
  provider: string;
  model: string;
};

export type DefaultsConfig = {
  embedder: string;
  reranker_enabled: boolean;
  reranker_use_top10: boolean;
  reranker_primary: string;
  reranker_secondary?: string | null;
  reranker_primary_k: number;
  reranker_secondary_k: number;
};

export type QdrantFileConfig = {
  url: string;
  collection: string;
  api_key_env?: string | null;
  meta_collection?: string | null;
};

export type StorageConfig = {
  metadata_path: string;
};

export type ServerConfig = {
  host: string;
  port: number;
};

export type ChunkerConfig = {
  max_tokens?: number | null;
  overlap_tokens?: number | null;
  max_file_bytes?: number | null;
};

export type FileConfig = {
  version: number;
  providers: ProviderConfig[];
  embedders: EmbedderProfile[];
  rerankers: RerankerProfile[];
  defaults: DefaultsConfig;
  qdrant: QdrantFileConfig;
  storage: StorageConfig;
  server: ServerConfig;
  chunker?: ChunkerConfig;
};

export type UiConfigSnapshot = {
  server_host: string;
  server_port: number;
  qdrant_url: string;
  qdrant_collection: string;
  chunk_max_tokens: number;
  chunk_overlap_tokens: number;
  max_file_bytes?: number | null;
  defaults_embedder: string;
  reranker_enabled: boolean;
  reranker_use_top10: boolean;
  reranker_primary: string;
  reranker_secondary?: string | null;
  reranker_primary_k: number;
  reranker_secondary_k: number;
  providers: ProviderConfig[];
  embedders: EmbedderProfile[];
  rerankers: RerankerProfile[];
};

export type UiQdrantInfo = {
  status?: string | null;
  optimizer_status?: string | null;
  segments_count: number;
  points_count?: number | null;
  indexed_vectors_count?: number | null;
};

export type UiSessionSnapshot = {
  openai_key_set: boolean;
  openai_key_source: string;
  anthropic_key_set: boolean;
};

export type EmbedderMetricsSnapshot = {
  started: number;
  succeeded: number;
  failed: number;
  in_flight: number;
  last_start_ms: number;
  last_finish_ms: number;
  last_error?: string | null;
  inputs_total: number;
  tokens_total: number;
  last_batch_tokens: number;
  last_batch_inputs: number;
};

export type VectorOpCounts = {
  started: number;
  succeeded: number;
  failed: number;
};

export type VectorMetricsSnapshot = {
  started: number;
  succeeded: number;
  failed: number;
  in_flight: number;
  last_start_ms: number;
  last_finish_ms: number;
  last_error?: string | null;
  last_op?: string | null;
  ops: Record<string, VectorOpCounts>;
};

export type RateLimitSnapshot = {
  limit_tpm?: number | null;
  used_tpm: number;
  window_start_ms: number;
  window_elapsed_ms: number;
  window_remaining_ms: number;
  last_rate_limit_ms?: number | null;
};

export type ProjectSearchStats = {
  project: string;
  count: number;
  failed: number;
  avg_ms: number;
  last_ms: number;
  last_at_ms: number;
};

export type QueryLogEntry = {
  query: string;
  projects: string[];
  duration_ms: number;
  result_count: number;
  at_ms: number;
  ok: boolean;
};

export type SearchMetricsSnapshot = {
  started_ms: number;
  total: number;
  failed: number;
  total_ms: number;
  avg_ms: number;
  per_project: ProjectSearchStats[];
  recent: QueryLogEntry[];
};

export type UiJob = {
  id: string;
  kind: string;
  status: string;
  project?: string | null;
  projects: string[];
  started_at: string;
  finished_at?: string | null;
  error?: string | null;
};

export type UiMetricsSnapshot = {
  now_ms: number;
  config: UiConfigSnapshot;
  projects: UiProject[];
  activity: UiActivity[];
  progress: UiProgress[];
  jobs: UiJob[];
  embedder: EmbedderMetricsSnapshot;
  vector: VectorMetricsSnapshot;
  rate_limit?: RateLimitSnapshot | null;
  search: SearchMetricsSnapshot;
  qdrant?: UiQdrantInfo | null;
  session: UiSessionSnapshot;
};

export type LogsResponse = {
  content: string;
};

export type QdrantTestResponse = {
  ok: boolean;
  message: string;
  collections: string[];
  meta_collection: string;
  collection: string;
  meta_exists: boolean;
  collection_exists: boolean;
  meta_points?: number | null;
  collection_points?: number | null;
  loaded_projects?: number | null;
};

export type UiSearchResult = {
  score: number;
  project: string;
  path: string;
  start_line: number;
  end_line: number;
  language: string;
  content: string;
};

export type UiSearchResponse = {
  took_ms: number;
  indexing: boolean;
  indexing_projects: string[];
  results: UiSearchResult[];
};
