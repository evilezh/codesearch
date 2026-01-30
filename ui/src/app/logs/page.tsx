'use client';

import { useState } from 'react';
import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  PageContainer,
  SectionHeader,
} from '@/components/composed';
import { AppShell } from '@/components/layout/AppShell';
import { Switch } from '@/components/ui/switch';
import { TerminalLog } from '@/components/TerminalLog';

export default function LogsPage() {
  const [follow, setFollow] = useState(true);

  return (
    <AppShell>
      <PageContainer background="grid">
        <div className="page-header flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div>
            <h1 className="page-title">Logs</h1>
            <p className="page-description">
              Live server logs with ANSI coloring and searchable output.
            </p>
          </div>
          <div className="flex items-center gap-2 text-sm text-muted-foreground">
            <Switch checked={follow} onCheckedChange={setFollow} />
            Auto-follow
          </div>
        </div>

        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Runtime Logs"
              description="Streaming diagnostics for indexing, search, and background tasks."
            />
          </GlassCardHeader>
          <GlassCardContent>
            <div className="h-[60vh] rounded-lg border border-border bg-background/40">
              <TerminalLog follow={follow} />
            </div>
          </GlassCardContent>
        </GlassCard>
      </PageContainer>
    </AppShell>
  );
}
