import { ApiClient, resolveBaseUrl } from './base';
import type {
  FileConfig,
  LogsResponse,
  QdrantTestResponse,
  UiJob,
  UiMetricsSnapshot,
  UiProject,
  UiSearchResponse,
} from '@/types/api';

export class CodesearchClient extends ApiClient {
  static create(baseUrl?: string) {
    return new CodesearchClient(baseUrl || resolveBaseUrl());
  }

  async getMetrics() {
    return this.request<UiMetricsSnapshot>('/api/metrics');
  }

  async getProjects() {
    return this.request<UiProject[]>('/api/projects');
  }

  async getJobs() {
    return this.request<UiJob[]>('/api/jobs');
  }

  async addProject(payload: { name: string; path: string; watch?: boolean; embedder?: string }) {
    return this.request<UiJob>('/api/projects', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async deleteProject(name: string) {
    return this.request<void>(`/api/projects/${encodeURIComponent(name)}`, {
      method: 'DELETE',
    });
  }

  async updateProjectEmbedder(name: string, embedder: string, reindex = true) {
    return this.request<UiJob | void>(
      `/api/projects/${encodeURIComponent(name)}/embedder`,
      {
        method: 'POST',
        body: JSON.stringify({ embedder, reindex }),
      }
    );
  }

  async setWatch(name: string, enabled: boolean) {
    return this.request<void>(`/api/projects/${encodeURIComponent(name)}/watch`, {
      method: 'POST',
      body: JSON.stringify({ enabled }),
    });
  }

  async indexProject(name: string) {
    return this.request<UiJob>(`/api/projects/${encodeURIComponent(name)}/index`, {
      method: 'POST',
    });
  }

  async indexAll() {
    return this.request<UiJob>('/api/index_all', { method: 'POST' });
  }

  async search(payload: {
    query: string;
    projects?: string[] | null;
    path_filters?: string[] | null;
    min_score?: number | null;
    limit?: number | null;
    use_reranker?: boolean | null;
  }) {
    return this.request<UiSearchResponse>('/api/search', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async updateEmbedderSettings(payload: {
    profile?: string;
    batch_size?: number;
    batch_max_tokens?: number;
    max_concurrency?: number;
    max_retries?: number;
    retry_backoff_ms?: number;
  }) {
    return this.request<void>('/api/settings/embedder', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async updateChunkerSettings(payload: {
    max_tokens?: number;
    overlap_tokens?: number;
    max_file_bytes?: number;
  }) {
    return this.request<void>('/api/settings/chunker', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async updateRerankerSettings(payload: {
    enabled?: boolean;
    use_top10?: boolean;
    primary?: string;
    secondary?: string;
    primary_k?: number;
    secondary_k?: number;
  }) {
    return this.request<void>('/api/settings/reranker', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async setOpenAIKey(apiKey?: string) {
    return this.request<void>('/api/session/openai_key', {
      method: 'POST',
      body: JSON.stringify({ api_key: apiKey ?? null }),
    });
  }

  async getConfig() {
    return this.request<FileConfig>('/api/config');
  }

  async updateConfig(payload: FileConfig) {
    return this.request<void>('/api/config', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  }

  async getLogs(tail?: number) {
    const query = typeof tail === 'number' ? `?tail=${tail}` : '';
    return this.request<LogsResponse>(`/api/logs${query}`);
  }

  async testQdrant(connect = false) {
    return this.request<QdrantTestResponse>('/api/qdrant/test', {
      method: 'POST',
      body: JSON.stringify({ connect }),
    });
  }
}
