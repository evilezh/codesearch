'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  GlassCard,
  GlassCardContent,
  GlassCardHeader,
  PageContainer,
  SectionHeader,
} from '@/components/composed';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Switch } from '@/components/ui/switch';
import { FormField } from '@/components/ui/form-field';
import { Select, type SelectOption } from '@/components/ui/select';
import { NumberInput } from '@/components/ui/number-input';
import { AppShell } from '@/components/layout/AppShell';
import { CodesearchClient } from '@/lib/api/codesearch';
import { useMetricsStore } from '@/stores/metrics';
import { cn } from '@/lib/utils';
import type {
  FileConfig,
  ProviderConfig,
  EmbedderProfile,
  RerankerProfile,
  QdrantTestResponse,
} from '@/types/api';
import { ProviderCard, EmbedderCard, RerankerCard } from './_components';
import { Plus, RotateCcw, Save } from 'lucide-react';
import { Badge } from '@/components/ui/badge';

type MessageState = { kind: 'ok' | 'error'; text: string } | null;

const formatErrorMessage = (error: unknown, fallback: string) => {
  if (error instanceof Error && error.message) {
    const trimmed = error.message.split('\n')[0]?.trim();
    if (!trimmed) return fallback;
    return trimmed.length > 240 ? `${trimmed.slice(0, 240)}…` : trimmed;
  }
  return fallback;
};

const emptyProvider = (): ProviderConfig => ({
  name: '',
  kind: 'openai',
  base_url: '',
  api_key_env: null,
  api_version: null,
});

const emptyEmbedder = (): EmbedderProfile => ({
  name: '',
  provider: '',
  model: '',
  dimension: 1024,
  batch_size: null,
  batch_max_tokens: null,
  tpm_limit: null,
  max_concurrency: null,
  max_retries: null,
  retry_backoff_ms: null,
});

const emptyReranker = (): RerankerProfile => ({
  name: '',
  provider: '',
  model: '',
});

export default function ConfigurationPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);
  const [config, setConfig] = useState<FileConfig | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<MessageState>(null);
  const [qdrantTest, setQdrantTest] = useState<QdrantTestResponse | null>(null);
  const [qdrantTesting, setQdrantTesting] = useState(false);

  const loadConfig = async () => {
    setBusy(true);
    setMessage(null);
    try {
      const client = CodesearchClient.create();
      const data = await client.getConfig();
      setConfig(data);
    } catch (error) {
      setMessage({
        kind: 'error',
        text: error instanceof Error ? error.message : 'Failed to load config.',
      });
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    loadConfig();
  }, []);

  useEffect(() => {
    if (!message) return;
    const timeoutMs = message.kind === 'error' ? 7000 : 4500;
    const handle = window.setTimeout(() => setMessage(null), timeoutMs);
    return () => window.clearTimeout(handle);
  }, [message]);

  const handleSave = async () => {
    if (!config) return;
    setBusy(true);
    setMessage(null);
    try {
      const client = CodesearchClient.create();
      await client.updateConfig(config);
      await loadConfig();
      setMessage({ kind: 'ok', text: 'Configuration saved.' });
    } catch (error) {
      setMessage({
        kind: 'error',
        text: formatErrorMessage(error, 'Failed to save config.'),
      });
    } finally {
      setBusy(false);
    }
  };

  const handleQdrantTest = async (connect: boolean) => {
    setQdrantTesting(true);
    setMessage(null);
    try {
      const client = CodesearchClient.create();
      const result = await client.testQdrant(connect);
      setQdrantTest(result);
      if (connect) {
        await loadConfig();
      }
      setMessage({
        kind: 'ok',
        text: connect ? 'Qdrant connected and settings loaded.' : 'Qdrant reachable.',
      });
    } catch (error) {
      setQdrantTest(null);
      setMessage({
        kind: 'error',
        text: formatErrorMessage(error, 'Failed to reach Qdrant.'),
      });
    } finally {
      setQdrantTesting(false);
    }
  };

  const updateConfig = useCallback((updater: (current: FileConfig) => FileConfig) => {
    setConfig((current) => (current ? updater(current) : current));
  }, []);

  // Provider updaters
  const updateProvider = useCallback(
    <K extends keyof ProviderConfig>(index: number, field: K, value: ProviderConfig[K]) => {
      updateConfig((current) => {
        const providers = [...current.providers];
        providers[index] = { ...providers[index], [field]: value };
        return { ...current, providers };
      });
    },
    [updateConfig]
  );

  const removeProvider = useCallback(
    (index: number) => {
      updateConfig((current) => ({
        ...current,
        providers: current.providers.filter((_, i) => i !== index),
      }));
    },
    [updateConfig]
  );

  const addProvider = useCallback(() => {
    updateConfig((current) => ({
      ...current,
      providers: [...current.providers, emptyProvider()],
    }));
  }, [updateConfig]);

  // Embedder updaters
  const updateEmbedder = useCallback(
    <K extends keyof EmbedderProfile>(index: number, field: K, value: EmbedderProfile[K]) => {
      updateConfig((current) => {
        const embedders = [...current.embedders];
        embedders[index] = { ...embedders[index], [field]: value };
        return { ...current, embedders };
      });
    },
    [updateConfig]
  );

  const removeEmbedder = useCallback(
    (index: number) => {
      updateConfig((current) => ({
        ...current,
        embedders: current.embedders.filter((_, i) => i !== index),
      }));
    },
    [updateConfig]
  );

  const addEmbedder = useCallback(() => {
    updateConfig((current) => ({
      ...current,
      embedders: [...current.embedders, emptyEmbedder()],
    }));
  }, [updateConfig]);

  // Reranker updaters
  const updateReranker = useCallback(
    <K extends keyof RerankerProfile>(index: number, field: K, value: RerankerProfile[K]) => {
      updateConfig((current) => {
        const rerankers = [...current.rerankers];
        rerankers[index] = { ...rerankers[index], [field]: value };
        return { ...current, rerankers };
      });
    },
    [updateConfig]
  );

  const removeReranker = useCallback(
    (index: number) => {
      updateConfig((current) => ({
        ...current,
        rerankers: current.rerankers.filter((_, i) => i !== index),
      }));
    },
    [updateConfig]
  );

  const addReranker = useCallback(() => {
    updateConfig((current) => ({
      ...current,
      rerankers: [...current.rerankers, emptyReranker()],
    }));
  }, [updateConfig]);

  // Options for dropdowns
  const providerSelectOptions: SelectOption[] = useMemo(
    () =>
      (config?.providers ?? []).map((p) => ({
        value: p.name,
        label: p.name || '(unnamed)',
      })),
    [config?.providers]
  );

  const embedderSelectOptions: SelectOption[] = useMemo(
    () =>
      (config?.embedders ?? []).map((e) => ({
        value: e.name,
        label: e.name || '(unnamed)',
      })),
    [config?.embedders]
  );

  const rerankerSelectOptions: SelectOption[] = useMemo(
    () =>
      (config?.rerankers ?? []).map((r) => ({
        value: r.name,
        label: r.name || '(unnamed)',
      })),
    [config?.rerankers]
  );

  return (
    <AppShell>
      <PageContainer maxWidth="5xl">
        {message && (
          <div className="fixed right-4 top-16 z-50 w-[min(420px,calc(100%-2rem))]">
            <div
              className={cn(
                'rounded-lg border px-3 py-2 text-xs shadow-lg backdrop-blur break-words',
                message.kind === 'ok'
                  ? 'border-emerald-500/40 bg-emerald-500/15 text-emerald-100'
                  : 'border-destructive/50 bg-destructive/15 text-destructive'
              )}
            >
              {message.text}
            </div>
          </div>
        )}
        <div className="page-header flex items-center justify-between">
          <div>
            <h1 className="page-title">Configuration</h1>
            <p className="page-description">
              Manage providers, embedders, rerankers, and defaults.
            </p>
          </div>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={loadConfig} disabled={busy}>
              <RotateCcw className="mr-1.5 h-3.5 w-3.5" />
              Reload
            </Button>
            <Button variant="outline" size="sm" onClick={handleSave} disabled={busy || !config}>
              <Save className="mr-1.5 h-3.5 w-3.5" />
              Save
            </Button>
          </div>
        </div>

        {/* Server Info */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader title="Server" description="read-only" />
          </GlassCardHeader>
          <GlassCardContent>
            <div className="flex gap-6 text-sm">
              <div className="flex items-center gap-2">
                <span className="text-muted-foreground">Host:</span>
                <span className="font-medium">{snapshot?.config.server_host ?? '—'}</span>
              </div>
              <div className="flex items-center gap-2">
                <span className="text-muted-foreground">Port:</span>
                <span className="font-medium">{snapshot?.config.server_port ?? '—'}</span>
              </div>
            </div>
          </GlassCardContent>
        </GlassCard>

        {/* Providers */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Providers"
              action={
                <Button variant="ghost" size="sm" onClick={addProvider} disabled={busy} className="h-7 px-2 text-xs">
                  <Plus className="mr-1 h-3.5 w-3.5" />
                  Add
                </Button>
              }
            />
          </GlassCardHeader>
          <GlassCardContent className="space-y-2">
            {(config?.providers ?? []).length === 0 ? (
              <p className="py-4 text-center text-xs text-muted-foreground">
                No providers configured.
              </p>
            ) : (
              (config?.providers ?? []).map((provider, index) => (
                <ProviderCard
                  key={`${provider.name}-${index}`}
                  provider={provider}
                  index={index}
                  onUpdate={(field, value) => updateProvider(index, field, value)}
                  onRemove={() => removeProvider(index)}
                />
              ))
            )}
          </GlassCardContent>
        </GlassCard>

        {/* Embedders */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Embedders"
              action={
                <Button variant="ghost" size="sm" onClick={addEmbedder} disabled={busy} className="h-7 px-2 text-xs">
                  <Plus className="mr-1 h-3.5 w-3.5" />
                  Add
                </Button>
              }
            />
          </GlassCardHeader>
          <GlassCardContent className="space-y-2">
            {(config?.embedders ?? []).length === 0 ? (
              <p className="py-4 text-center text-xs text-muted-foreground">
                No embedders configured.
              </p>
            ) : (
              (config?.embedders ?? []).map((embedder, index) => (
                <EmbedderCard
                  key={`${embedder.name}-${index}`}
                  embedder={embedder}
                  index={index}
                  providerOptions={providerSelectOptions}
                  onUpdate={(field, value) => updateEmbedder(index, field, value)}
                  onRemove={() => removeEmbedder(index)}
                />
              ))
            )}
          </GlassCardContent>
        </GlassCard>

        {/* Rerankers */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader
              title="Rerankers"
              action={
                <Button variant="ghost" size="sm" onClick={addReranker} disabled={busy} className="h-7 px-2 text-xs">
                  <Plus className="mr-1 h-3.5 w-3.5" />
                  Add
                </Button>
              }
            />
          </GlassCardHeader>
          <GlassCardContent className="space-y-2">
            {(config?.rerankers ?? []).length === 0 ? (
              <p className="py-4 text-center text-xs text-muted-foreground">
                No rerankers configured.
              </p>
            ) : (
              (config?.rerankers ?? []).map((reranker, index) => (
                <RerankerCard
                  key={`${reranker.name}-${index}`}
                  reranker={reranker}
                  index={index}
                  providerOptions={providerSelectOptions}
                  onUpdate={(field, value) => updateReranker(index, field, value)}
                  onRemove={() => removeReranker(index)}
                />
              ))
            )}
          </GlassCardContent>
        </GlassCard>

        {/* Defaults */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader title="Defaults" />
          </GlassCardHeader>
          <GlassCardContent>
            <div className="grid gap-4 sm:grid-cols-2">
              {/* Embedding Defaults */}
              <div className="space-y-2">
                <span className="text-xs font-medium text-muted-foreground">Embedding</span>
                <FormField label="Default Embedder" layout="horizontal">
                  <Select
                    options={embedderSelectOptions}
                    placeholder="Select..."
                    value={config?.defaults.embedder ?? ''}
                    size="sm"
                    onChange={(e) =>
                      updateConfig((current) => ({
                        ...current,
                        defaults: { ...current.defaults, embedder: e.target.value },
                      }))
                    }
                  />
                </FormField>
              </div>

              {/* Reranker Defaults */}
              <div className="space-y-2">
                <span className="text-xs font-medium text-muted-foreground">Reranker</span>
                <div className="space-y-2">
                  <div className="flex items-center justify-between text-sm">
                    <span>Enabled</span>
                    <Switch
                      checked={config?.defaults.reranker_enabled ?? false}
                      onCheckedChange={(value) =>
                        updateConfig((current) => ({
                          ...current,
                          defaults: { ...current.defaults, reranker_enabled: value },
                        }))
                      }
                    />
                  </div>
                  <div className="flex items-center justify-between text-sm">
                    <span>Use Secondary</span>
                    <Switch
                      checked={config?.defaults.reranker_use_top10 ?? false}
                      onCheckedChange={(value) =>
                        updateConfig((current) => ({
                          ...current,
                          defaults: { ...current.defaults, reranker_use_top10: value },
                        }))
                      }
                    />
                  </div>
                  <div className="grid grid-cols-2 gap-2">
                    <FormField label="Primary" layout="horizontal">
                      <Select
                        options={rerankerSelectOptions}
                        placeholder="Select..."
                        value={config?.defaults.reranker_primary ?? ''}
                        size="sm"
                        onChange={(e) =>
                          updateConfig((current) => ({
                            ...current,
                            defaults: { ...current.defaults, reranker_primary: e.target.value },
                          }))
                        }
                      />
                    </FormField>
                    <FormField label="K">
                      <NumberInput
                        value={config?.defaults.reranker_primary_k}
                        onChange={(v) =>
                          updateConfig((current) => ({
                            ...current,
                            defaults: { ...current.defaults, reranker_primary_k: v ?? 0 },
                          }))
                        }
                        integerOnly
                        min={1}
                        allowEmpty={false}
                      />
                    </FormField>
                  </div>
                  <div className="grid grid-cols-2 gap-2">
                    <FormField label="Secondary" layout="horizontal">
                      <Select
                        options={[{ value: '', label: 'None' }, ...rerankerSelectOptions]}
                        value={config?.defaults.reranker_secondary ?? ''}
                        size="sm"
                        onChange={(e) =>
                          updateConfig((current) => ({
                            ...current,
                            defaults: {
                              ...current.defaults,
                              reranker_secondary: e.target.value || null,
                            },
                          }))
                        }
                      />
                    </FormField>
                    <FormField label="K">
                      <NumberInput
                        value={config?.defaults.reranker_secondary_k}
                        onChange={(v) =>
                          updateConfig((current) => ({
                            ...current,
                            defaults: { ...current.defaults, reranker_secondary_k: v ?? 0 },
                          }))
                        }
                        integerOnly
                        min={1}
                        allowEmpty={false}
                      />
                    </FormField>
                  </div>
                </div>
              </div>
            </div>
          </GlassCardContent>
        </GlassCard>

        {/* Qdrant */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader title="Qdrant" />
          </GlassCardHeader>
          <GlassCardContent>
            <div className="space-y-2">
              <div className="grid grid-cols-2 gap-2">
                <FormField label="URL">
                  <Input
                    placeholder="http://localhost:6333"
                    value={config?.qdrant.url ?? ''}
                    onChange={(e) =>
                      updateConfig((current) => ({
                        ...current,
                        qdrant: { ...current.qdrant, url: e.target.value },
                      }))
                    }
                  />
                </FormField>
                <FormField label="Collection">
                  <Input
                    placeholder="codesearch"
                    value={config?.qdrant.collection ?? ''}
                    onChange={(e) =>
                      updateConfig((current) => ({
                        ...current,
                        qdrant: { ...current.qdrant, collection: e.target.value },
                      }))
                    }
                  />
                </FormField>
                <FormField label="Meta Collection">
                  <Input
                    placeholder="codesearch_meta"
                    value={config?.qdrant.meta_collection ?? ''}
                    onChange={(e) =>
                      updateConfig((current) => ({
                        ...current,
                        qdrant: { ...current.qdrant, meta_collection: e.target.value || null },
                      }))
                    }
                  />
                </FormField>
                <FormField label="API Key Env">
                  <Input
                    placeholder="QDRANT_API_KEY"
                    value={config?.qdrant.api_key_env ?? ''}
                    onChange={(e) =>
                      updateConfig((current) => ({
                        ...current,
                        qdrant: { ...current.qdrant, api_key_env: e.target.value || null },
                      }))
                    }
                  />
                </FormField>
              </div>
              <div className="flex flex-wrap items-center gap-2 pt-2">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => handleQdrantTest(false)}
                  disabled={busy || qdrantTesting}
                >
                  Test Connection
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => handleQdrantTest(true)}
                  disabled={busy || qdrantTesting}
                >
                  Test & Connect
                </Button>
                {qdrantTest && (
                  <Badge variant={qdrantTest.ok ? 'success' : 'danger'}>
                    {qdrantTest.ok ? 'Connected' : 'Failed'}
                  </Badge>
                )}
              </div>
              {qdrantTest && (
                <div className="rounded-md border border-border bg-background/40 p-3 text-xs text-muted-foreground">
                  <div className="flex flex-wrap gap-4">
                    <span>
                      Collections: <strong>{qdrantTest.collections.length}</strong>
                    </span>
                    <span>
                      Target: <strong>{qdrantTest.collection_exists ? 'exists' : 'missing'}</strong>
                      {qdrantTest.collection_points != null ? ` (${qdrantTest.collection_points} pts)` : ''}
                    </span>
                    <span>
                      Meta: <strong>{qdrantTest.meta_exists ? 'exists' : 'missing'}</strong>
                      {qdrantTest.meta_points != null ? ` (${qdrantTest.meta_points} pts)` : ''}
                    </span>
                    {qdrantTest.loaded_projects != null && (
                      <span>
                        Loaded projects: <strong>{qdrantTest.loaded_projects}</strong>
                      </span>
                    )}
                  </div>
                </div>
              )}
            </div>
          </GlassCardContent>
        </GlassCard>

        {/* Chunker */}
        <GlassCard>
          <GlassCardHeader>
            <SectionHeader title="Chunker" />
          </GlassCardHeader>
          <GlassCardContent>
            <div className="grid grid-cols-3 gap-3">
              <FormField label="Max Tokens">
                <NumberInput
                  value={config?.chunker?.max_tokens ?? undefined}
                  onChange={(v) =>
                    updateConfig((current) => ({
                      ...current,
                      chunker: { ...current.chunker, max_tokens: v ?? null },
                    }))
                  }
                  integerOnly
                  min={1}
                  placeholder="512"
                />
              </FormField>
              <FormField label="Overlap">
                <NumberInput
                  value={config?.chunker?.overlap_tokens ?? undefined}
                  onChange={(v) =>
                    updateConfig((current) => ({
                      ...current,
                      chunker: { ...current.chunker, overlap_tokens: v ?? null },
                    }))
                  }
                  integerOnly
                  min={0}
                  placeholder="50"
                />
              </FormField>
              <FormField label="Max File Bytes">
                <NumberInput
                  value={config?.chunker?.max_file_bytes ?? undefined}
                  onChange={(v) =>
                    updateConfig((current) => ({
                      ...current,
                      chunker: { ...current.chunker, max_file_bytes: v ?? null },
                    }))
                  }
                  integerOnly
                  min={1}
                  placeholder="1048576"
                />
              </FormField>
            </div>
          </GlassCardContent>
        </GlassCard>

      </PageContainer>
    </AppShell>
  );
}
