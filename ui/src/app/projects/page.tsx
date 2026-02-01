'use client';

import { useEffect, useState } from 'react';
import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  PageContainer,
  SectionHeader,
} from '@/components/composed';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Switch } from '@/components/ui/switch';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { AppShell } from '@/components/layout/AppShell';
import { CodesearchClient } from '@/lib/api/codesearch';
import { useMetricsStore } from '@/stores/metrics';
import type { UiProject } from '@/types/api';

export default function ProjectsPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);
  const [formState, setFormState] = useState({
    name: '',
    path: '',
    watch: false,
    embedder: '',
  });
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState(false);
  const embedderOptions = snapshot?.config.embedders ?? [];

  useEffect(() => {
    if (snapshot?.config.defaults_embedder && !formState.embedder) {
      setFormState((prev) => ({
        ...prev,
        embedder: snapshot.config.defaults_embedder,
      }));
    }
  }, [snapshot, formState.embedder]);

  const handleAddProject = async () => {
    setActionBusy(true);
    setActionMessage(null);
    try {
      const client = CodesearchClient.create();
      const job = await client.addProject({
        name: formState.name,
        path: formState.path,
        watch: formState.watch,
        embedder: formState.embedder || undefined,
      });
      setActionMessage(`Indexing started: ${job.id}`);
      setFormState({
        name: '',
        path: '',
        watch: false,
        embedder: snapshot?.config.defaults_embedder ?? '',
      });
    } catch (error) {
      setActionMessage(error instanceof Error ? error.message : 'Failed to add project');
    } finally {
      setActionBusy(false);
    }
  };

  const handleProjectAction = async (project: UiProject, action: 'index' | 'delete') => {
    setActionBusy(true);
    setActionMessage(null);
    try {
      const client = CodesearchClient.create();
      if (action === 'index') {
        const job = await client.indexProject(project.name);
        setActionMessage(`Indexing ${project.name}: ${job.id}`);
      } else {
        await client.deleteProject(project.name);
        setActionMessage(`${project.name} removed`);
      }
    } catch (error) {
      setActionMessage(error instanceof Error ? error.message : 'Action failed');
    } finally {
      setActionBusy(false);
    }
  };

  const handleIndexAll = async () => {
    setActionBusy(true);
    setActionMessage(null);
    try {
      const client = CodesearchClient.create();
      const job = await client.indexAll();
      setActionMessage(`Indexing all projects: ${job.id}`);
    } catch (error) {
      setActionMessage(error instanceof Error ? error.message : 'Index all failed');
    } finally {
      setActionBusy(false);
    }
  };

  const handleEmbedderChange = async (project: UiProject, embedder: string) => {
    if (!embedder || embedder === project.embedder) {
      return;
    }
    setActionBusy(true);
    setActionMessage(null);
    try {
      const client = CodesearchClient.create();
      const job = await client.updateProjectEmbedder(project.name, embedder, true);
      if (job && 'id' in job) {
        setActionMessage(`Reindexing ${project.name}: ${job.id}`);
      } else {
        setActionMessage(`${project.name} embedder updated`);
      }
    } catch (error) {
      setActionMessage(error instanceof Error ? error.message : 'Embedder update failed');
    } finally {
      setActionBusy(false);
    }
  };

  const handleWatchToggle = async (project: UiProject, enabled: boolean) => {
    try {
      const client = CodesearchClient.create();
      await client.setWatch(project.name, enabled);
    } catch (error) {
      setActionMessage(error instanceof Error ? error.message : 'Watch update failed');
    }
  };

  return (
    <AppShell>
      <PageContainer background="grid">
        <div className="page-header">
          <h1 className="page-title">Projects</h1>
          <p className="page-description">
            Register new projects, control watch mode, and trigger reindex jobs.
          </p>
        </div>

        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Projects"
              description="Manage watch, indexing, and removal for each project."
            />
          </GlassCardHeader>
            <GlassCardContent>
              <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
                <p className="text-xs text-muted-foreground">
                  Trigger a full reindex across all configured projects.
                </p>
                <Button variant="outline" onClick={handleIndexAll} disabled={actionBusy}>
                  Index All
                </Button>
              </div>
              <div className="overflow-x-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Name</TableHead>
                      <TableHead>Path</TableHead>
                      <TableHead>Files</TableHead>
                      <TableHead>Chunks</TableHead>
                      <TableHead>Embedder</TableHead>
                      <TableHead>Watch</TableHead>
                      <TableHead>Status</TableHead>
                      <TableHead>Actions</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(snapshot?.projects ?? []).map((project) => (
                      <TableRow key={project.name}>
                        <TableCell className="font-medium">{project.name}</TableCell>
                        <TableCell className="max-w-xs truncate text-xs text-muted-foreground">
                          {project.path}
                        </TableCell>
                        <TableCell>{project.file_count}</TableCell>
                        <TableCell>{project.chunk_count}</TableCell>
                        <TableCell>
                          <select
                            className="h-9 w-44 rounded-md border border-border/60 bg-background/60 px-2 text-xs"
                            value={project.embedder ?? snapshot?.config.defaults_embedder ?? ''}
                            onChange={(event) =>
                              handleEmbedderChange(project, event.target.value)
                            }
                          >
                            {embedderOptions.map((profile) => (
                              <option key={profile.name} value={profile.name}>
                                {profile.name}
                              </option>
                            ))}
                          </select>
                        </TableCell>
                        <TableCell>
                          <Switch
                            checked={project.watch}
                            onCheckedChange={(value) => handleWatchToggle(project, value)}
                          />
                        </TableCell>
                        <TableCell>
                          <Badge variant={project.indexing ? 'info' : 'success'}>
                            {project.indexing ? 'Indexing' : 'Idle'}
                          </Badge>
                        </TableCell>
                        <TableCell className="space-x-2">
                          <Button
                            variant="outline"
                            size="sm"
                            onClick={() => handleProjectAction(project, 'index')}
                          >
                            Reindex
                          </Button>
                          <Button
                            variant="destructive"
                            size="sm"
                            onClick={() => handleProjectAction(project, 'delete')}
                          >
                            Remove
                          </Button>
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </div>
            </GlassCardContent>
        </GlassCard>

        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Indexing Jobs"
              description="Recent indexing activity across projects."
            />
          </GlassCardHeader>
            <GlassCardContent>
              <div className="space-y-3">
                {(snapshot?.jobs ?? []).slice(0, 12).map((job) => (
                  <div
                    key={job.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/60 px-4 py-3"
                  >
                    <div>
                      <p className="text-sm font-semibold">{job.kind}</p>
                      <p className="text-xs text-muted-foreground">
                        {job.project || job.projects.join(', ')}
                      </p>
                    </div>
                    <Badge
                      variant={
                        job.status === 'failed'
                          ? 'danger'
                          : job.status === 'running' || job.status === 'queued'
                            ? 'info'
                            : job.status === 'cancelled' || job.status === 'cancelling'
                              ? 'warn'
                              : 'success'
                      }
                    >
                      {job.status}
                    </Badge>
                  </div>
                ))}
                {(snapshot?.jobs?.length ?? 0) === 0 && (
                  <div className="text-sm text-muted-foreground">No jobs yet.</div>
                )}
              </div>
            </GlassCardContent>
        </GlassCard>

        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Add Project"
              description="Register a new project and kick off indexing."
            />
          </GlassCardHeader>
            <GlassCardContent>
              <div className="grid gap-4 lg:grid-cols-[2fr_3fr_1.4fr_auto_auto]">
                <Input
                  placeholder="Project name"
                  value={formState.name}
                  onChange={(event) => setFormState({ ...formState, name: event.target.value })}
                />
                <Input
                  placeholder="Project path"
                  value={formState.path}
                  onChange={(event) => setFormState({ ...formState, path: event.target.value })}
                />
                <select
                  className="h-11 w-full rounded-md border border-border/60 bg-background/60 px-3 text-sm"
                  value={formState.embedder}
                  onChange={(event) =>
                    setFormState({ ...formState, embedder: event.target.value })
                  }
                >
                  {embedderOptions.map((profile) => (
                    <option key={profile.name} value={profile.name}>
                      {profile.name}
                    </option>
                  ))}
                </select>
                <div className="flex items-center gap-2">
                  <Switch
                    checked={formState.watch}
                    onCheckedChange={(value) => setFormState({ ...formState, watch: value })}
                  />
                  <span className="text-xs text-muted-foreground">Watch</span>
                </div>
                <Button
                  onClick={handleAddProject}
                  disabled={actionBusy || !formState.name || !formState.path}
                >
                  Add
                </Button>
              </div>
              {actionMessage && (
                <p className="mt-3 text-xs text-muted-foreground">{actionMessage}</p>
              )}
            </GlassCardContent>
        </GlassCard>
      </PageContainer>
    </AppShell>
  );
}
