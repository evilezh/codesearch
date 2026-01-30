'use client';

import { useMemo } from 'react';
import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  GlassCardTitle,
  PageContainer,
  SectionHeader,
} from '@/components/composed';
import { Badge } from '@/components/ui/badge';
import { AppShell } from '@/components/layout/AppShell';
import { useMetricsStore } from '@/stores/metrics';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';

export default function MetricsPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);
  const numberFormat = useMemo(() => new Intl.NumberFormat('en-US'), []);

  const totals = useMemo(() => {
    const projects = snapshot?.projects ?? [];
    return projects.reduce(
      (acc, project) => {
        acc.projects += 1;
        acc.files += project.file_count;
        acc.chunks += project.chunk_count;
        return acc;
      },
      { projects: 0, files: 0, chunks: 0 }
    );
  }, [snapshot?.projects]);

  const defaultEmbedder = snapshot?.config.embedders.find(
    (profile) => profile.name === snapshot?.config.defaults_embedder
  );
  const defaultProvider = snapshot?.config.providers.find(
    (provider) => provider.name === defaultEmbedder?.provider
  );

  return (
    <AppShell>
      <PageContainer background="aurora">
        <div className="page-header">
          <h1 className="page-title">Metrics</h1>
          <p className="page-description">
            Track search traffic, embedding throughput, and vector store health.
          </p>
        </div>

        <div className="grid gap-4 lg:grid-cols-3">
            <GlassCard>
              <GlassCardHeader>
                <GlassCardTitle>Projects</GlassCardTitle>
              </GlassCardHeader>
              <GlassCardContent className="text-3xl font-semibold">
                {numberFormat.format(totals.projects)}
              </GlassCardContent>
            </GlassCard>
            <GlassCard>
              <GlassCardHeader>
                <GlassCardTitle>Files</GlassCardTitle>
              </GlassCardHeader>
              <GlassCardContent className="text-3xl font-semibold">
                {numberFormat.format(totals.files)}
              </GlassCardContent>
            </GlassCard>
            <GlassCard>
              <GlassCardHeader>
                <GlassCardTitle>Chunks</GlassCardTitle>
              </GlassCardHeader>
              <GlassCardContent className="text-3xl font-semibold">
                {numberFormat.format(totals.chunks)}
              </GlassCardContent>
          </GlassCard>
        </div>

        <div className="grid gap-6 lg:grid-cols-2">
            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Search Metrics"
                  description="Query volume and response time since startup."
                />
              </GlassCardHeader>
              <GlassCardContent className="space-y-3 text-sm">
                <div className="flex items-center justify-between">
                  <span>Total queries</span>
                  <span>{numberFormat.format(snapshot?.search.total ?? 0)}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Failed queries</span>
                  <span>{numberFormat.format(snapshot?.search.failed ?? 0)}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Average latency</span>
                  <span>{snapshot?.search.avg_ms ?? 0} ms</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Reranker</span>
                  <span>
                    {snapshot?.config.reranker_enabled ? 'enabled' : 'disabled'}
                    {snapshot?.config.reranker_use_top10 ? ' + top10' : ''}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Uptime</span>
                  <span>
                    {snapshot?.search.started_ms
                      ? `${Math.floor((Date.now() - snapshot.search.started_ms) / 60000)} min`
                      : '—'}
                  </span>
                </div>
              </GlassCardContent>
            </GlassCard>

            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Embedder Throughput"
                  description="Token and request activity for embeddings."
                />
              </GlassCardHeader>
              <GlassCardContent className="space-y-3 text-sm">
                <div className="flex items-center justify-between">
                  <span>Profile</span>
                  <span>{defaultEmbedder?.name ?? '—'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Model</span>
                  <span className="max-w-[200px] truncate text-xs text-muted-foreground">
                    {defaultEmbedder?.model ?? '—'}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Provider</span>
                  <span>{defaultProvider?.kind ?? '—'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Tokens (est)</span>
                  <span>{numberFormat.format(snapshot?.embedder.tokens_total ?? 0)}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Inputs</span>
                  <span>{numberFormat.format(snapshot?.embedder.inputs_total ?? 0)}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Last batch</span>
                  <span className="text-xs text-muted-foreground">
                    {snapshot?.embedder.last_batch_inputs ?? 0} inputs •{' '}
                    {snapshot?.embedder.last_batch_tokens ?? 0} tokens
                  </span>
                </div>
                {snapshot?.rate_limit && (
                  <div className="flex items-center justify-between">
                    <span>TPM used</span>
                    <span>
                      {snapshot.rate_limit.used_tpm}
                      {snapshot.rate_limit.limit_tpm
                        ? ` / ${snapshot.rate_limit.limit_tpm}`
                        : ''}
                    </span>
                  </div>
                )}
                <div className="flex items-center justify-between">
                  <span>Last error</span>
                  <span className="max-w-[200px] truncate text-xs text-muted-foreground">
                    {snapshot?.embedder.last_error || '—'}
                  </span>
                </div>
              </GlassCardContent>
          </GlassCard>
        </div>

        <div className="grid gap-6 lg:grid-cols-2">
            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Search by Project"
                  description="Query counts and latency by project."
                />
              </GlassCardHeader>
              <GlassCardContent>
                <div className="overflow-x-auto">
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>Project</TableHead>
                        <TableHead>Queries</TableHead>
                        <TableHead>Failed</TableHead>
                        <TableHead>Avg ms</TableHead>
                        <TableHead>Last ms</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {(snapshot?.search.per_project ?? []).map((project) => (
                        <TableRow key={project.project}>
                          <TableCell className="font-medium">{project.project}</TableCell>
                          <TableCell>{numberFormat.format(project.count)}</TableCell>
                          <TableCell>{numberFormat.format(project.failed)}</TableCell>
                          <TableCell>{project.avg_ms}</TableCell>
                          <TableCell>{project.last_ms}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                  {(snapshot?.search.per_project?.length ?? 0) === 0 && (
                    <p className="mt-3 text-xs text-muted-foreground">No search activity yet.</p>
                  )}
                </div>
              </GlassCardContent>
            </GlassCard>

            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Recent Queries"
                  description="Latest searches and durations."
                />
              </GlassCardHeader>
              <GlassCardContent className="space-y-3">
                {(snapshot?.search.recent ?? []).slice().reverse().map((entry, idx) => (
                  <div
                    key={`${entry.query}-${idx}`}
                    className="rounded-xl border border-border/60 px-4 py-3 text-sm"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="font-medium">{entry.query}</span>
                      <Badge variant={entry.ok ? 'info' : 'danger'}>
                        {entry.ok ? 'ok' : 'failed'}
                      </Badge>
                    </div>
                    <div className="mt-1 text-xs text-muted-foreground">
                      {entry.projects.join(', ') || 'all projects'} • {entry.duration_ms} ms •{' '}
                      {entry.result_count} results
                    </div>
                  </div>
                ))}
                {(snapshot?.search.recent?.length ?? 0) === 0 && (
                  <p className="text-xs text-muted-foreground">No recent queries.</p>
                )}
              </GlassCardContent>
          </GlassCard>
        </div>

        <div className="grid gap-6 lg:grid-cols-2">
            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Vector Store"
                  description="Qdrant status and vector operations."
                />
              </GlassCardHeader>
              <GlassCardContent className="space-y-3 text-sm">
                <div className="flex items-center justify-between">
                  <span>Collection</span>
                  <span className="max-w-[200px] truncate text-xs text-muted-foreground">
                    {snapshot?.config.qdrant_collection ?? '—'}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Ops started</span>
                  <span>{snapshot?.vector.started ?? 0}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Ops failed</span>
                  <span>{snapshot?.vector.failed ?? 0}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Last op</span>
                  <span className="text-xs text-muted-foreground">
                    {snapshot?.vector.last_op || '—'}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Points</span>
                  <span>{snapshot?.qdrant?.points_count ?? 0}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Segments</span>
                  <span>{snapshot?.qdrant?.segments_count ?? 0}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Status</span>
                  <span>{snapshot?.qdrant?.status ?? '—'}</span>
                </div>
              </GlassCardContent>
            </GlassCard>

            <GlassCard>
              <GlassCardHeader>
                <SectionHeader
                  title="Chunking"
                  description="Current chunker limits for new indexing."
                />
              </GlassCardHeader>
              <GlassCardContent className="space-y-3 text-sm">
                <div className="flex items-center justify-between">
                  <span>Max tokens</span>
                  <span>{snapshot?.config.chunk_max_tokens ?? '—'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Overlap tokens</span>
                  <span>{snapshot?.config.chunk_overlap_tokens ?? '—'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Max file bytes</span>
                  <span>{snapshot?.config.max_file_bytes ?? 'auto'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Embed batch size</span>
                  <span>{defaultEmbedder?.batch_size ?? 'auto'}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span>Batch max tokens</span>
                  <span>{defaultEmbedder?.batch_max_tokens ?? 'auto'}</span>
                </div>
              </GlassCardContent>
          </GlassCard>
        </div>
      </PageContainer>
    </AppShell>
  );
}
