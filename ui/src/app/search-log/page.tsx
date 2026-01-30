'use client';

import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  PageContainer,
  SectionHeader,
} from '@/components/composed';
import { Badge } from '@/components/ui/badge';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { AppShell } from '@/components/layout/AppShell';
import { useMetricsStore } from '@/stores/metrics';

export default function SearchLogPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);

  return (
    <AppShell>
      <PageContainer background="grid">
        <div className="page-header">
          <h1 className="page-title">Search Log</h1>
          <p className="page-description">
            Recent search queries observed since the MCP server started.
          </p>
        </div>

        <GlassCard>
            <GlassCardHeader>
              <SectionHeader
                title="Recent Searches"
                description="Status, duration, and project scope for the latest queries."
              />
            </GlassCardHeader>
            <GlassCardContent>
              <div className="overflow-x-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Query</TableHead>
                      <TableHead>Projects</TableHead>
                      <TableHead>Results</TableHead>
                      <TableHead>Duration</TableHead>
                      <TableHead>Status</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(snapshot?.search.recent ?? []).slice().reverse().map((entry, idx) => (
                      <TableRow key={`${entry.at_ms}-${idx}`}>
                        <TableCell className="max-w-xs truncate text-xs">{entry.query}</TableCell>
                        <TableCell className="text-xs text-muted-foreground">
                          {entry.projects.join(', ')}
                        </TableCell>
                        <TableCell>{entry.result_count}</TableCell>
                        <TableCell>{entry.duration_ms} ms</TableCell>
                        <TableCell>
                          <Badge variant={entry.ok ? 'success' : 'danger'}>
                            {entry.ok ? 'OK' : 'Error'}
                          </Badge>
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </div>
              {(snapshot?.search.recent?.length ?? 0) === 0 && (
                <p className="text-sm text-muted-foreground">No searches yet.</p>
              )}
            </GlassCardContent>
        </GlassCard>
      </PageContainer>
    </AppShell>
  );
}
