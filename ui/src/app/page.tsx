'use client';

import { useMemo } from 'react';
import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  GlassCardTitle,
  PageContainer,
  StatCard,
} from '@/components/composed';
import { Badge } from '@/components/ui/badge';
import { AppShell } from '@/components/layout/AppShell';
import { useMetricsStore } from '@/stores/metrics';
import {
  Activity,
  CloudDownload,
  Database,
  ShieldCheck,
  Sparkles,
} from 'lucide-react';

export default function OverviewPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);
  const connected = useMetricsStore((state) => state.connected);

  const totals = useMemo(() => {
    if (!snapshot) {
      return { files: 0, chunks: 0, projects: 0 };
    }
    const files = snapshot.projects.reduce((sum, project) => sum + project.file_count, 0);
    const chunks = snapshot.projects.reduce((sum, project) => sum + project.chunk_count, 0);
    return { files, chunks, projects: snapshot.projects.length };
  }, [snapshot]);

  const numberFormat = useMemo(() => new Intl.NumberFormat('en-US'), []);
  const indexingProjects = snapshot?.progress?.filter((item) => item.phase !== 'complete') ?? [];

  const headerActions = (
    <Badge variant={connected ? 'success' : 'danger'}>
      {connected ? 'Live' : 'Offline'}
    </Badge>
  );

  return (
    <AppShell headerActions={headerActions}>
      <PageContainer background="aurora">
        <div className="page-header">
          <h1 className="page-title">Overview</h1>
          <p className="page-description">
            Quick summaries of indexing, storage, and search activity.
          </p>
        </div>

        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-4">
          <StatCard title="Projects" value={totals.projects} icon={<Database size={20} />} />
          <StatCard title="Files" value={totals.files} icon={<Activity size={20} />} />
          <StatCard title="Chunks" value={totals.chunks} icon={<CloudDownload size={20} />} />
          <StatCard
            title="Search Queries"
            value={snapshot?.search.total ?? 0}
            icon={<ShieldCheck size={20} />}
          />
        </div>

        <GlassCard>
            <GlassCardHeader>
              <GlassCardTitle className="flex items-center gap-2">
                <Sparkles size={18} />
                Highlights
              </GlassCardTitle>
            </GlassCardHeader>
            <GlassCardContent>
              <div className="grid gap-4 text-sm lg:grid-cols-2">
                <div className="rounded-lg border border-border/60 p-4">
                  <p className="text-xs uppercase tracking-[0.2em] text-muted-foreground">
                    Active Indexing
                  </p>
                  {indexingProjects.length === 0 ? (
                    <p className="mt-2 text-sm">No active indexing.</p>
                  ) : (
                    <ul className="mt-2 space-y-1 text-sm">
                      {indexingProjects.map((entry) => (
                        <li key={entry.project}>
                          {entry.project} • {entry.phase}
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
                <div className="rounded-lg border border-border/60 p-4">
                  <p className="text-xs uppercase tracking-[0.2em] text-muted-foreground">
                    Storage & Embedder
                  </p>
                  <div className="mt-2 space-y-2">
                    <div className="flex items-center justify-between">
                      <span>Qdrant points</span>
                      <span>{numberFormat.format(snapshot?.qdrant?.points_count ?? 0)}</span>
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
                      <span>Last embed error</span>
                      <span className="max-w-[180px] truncate text-xs text-muted-foreground">
                        {snapshot?.embedder.last_error || '—'}
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            </GlassCardContent>
        </GlassCard>
      </PageContainer>
    </AppShell>
  );
}
