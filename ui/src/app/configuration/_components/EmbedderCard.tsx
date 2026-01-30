'use client';

import { ConfigItemCard } from '@/components/composed/ConfigItemCard';
import { FormField } from '@/components/ui/form-field';
import { FormSection } from '@/components/ui/form-section';
import { Input } from '@/components/ui/input';
import { Select, type SelectOption } from '@/components/ui/select';
import { NumberInput } from '@/components/ui/number-input';
import type { EmbedderProfile } from '@/types/api';

interface EmbedderCardProps {
  embedder: EmbedderProfile;
  index: number;
  providerOptions: SelectOption[];
  onUpdate: <K extends keyof EmbedderProfile>(field: K, value: EmbedderProfile[K]) => void;
  onRemove: () => void;
}

export function EmbedderCard({
  embedder,
  index,
  providerOptions,
  onUpdate,
  onRemove,
}: EmbedderCardProps) {
  return (
    <ConfigItemCard
      title={embedder.name || `Embedder ${index + 1}`}
      subtitle={embedder.model || undefined}
      onRemove={onRemove}
      removeLabel="Remove embedder"
    >
      <div className="space-y-2">
        <div className="grid grid-cols-5 gap-2">
          <FormField label="Name">
            <Input
              placeholder="text-embedding-3"
              value={embedder.name}
              onChange={(e) => onUpdate('name', e.target.value)}
            />
          </FormField>
          <FormField label="Provider">
            <Select
              options={providerOptions}
              placeholder="Select..."
              value={embedder.provider}
              size="sm"
              onChange={(e) => onUpdate('provider', e.target.value)}
            />
          </FormField>
          <FormField label="Model" className="col-span-2">
            <Input
              placeholder="text-embedding-3-small"
              value={embedder.model}
              onChange={(e) => onUpdate('model', e.target.value)}
            />
          </FormField>
          <FormField label="Dimension">
            <NumberInput
              value={embedder.dimension}
              onChange={(v) => onUpdate('dimension', v ?? 0)}
              integerOnly
              min={1}
              allowEmpty={false}
              placeholder="1024"
            />
          </FormField>
        </div>

        <FormSection title="Advanced" collapsible defaultCollapsed>
          <div className="grid grid-cols-6 gap-2">
            <FormField label="Batch Size">
              <NumberInput
                value={embedder.batch_size ?? undefined}
                onChange={(v) => onUpdate('batch_size', v ?? null)}
                integerOnly
                min={1}
                placeholder="Auto"
              />
            </FormField>
            <FormField label="Batch Tokens">
              <NumberInput
                value={embedder.batch_max_tokens ?? undefined}
                onChange={(v) => onUpdate('batch_max_tokens', v ?? null)}
                integerOnly
                min={1}
                placeholder="Auto"
              />
            </FormField>
            <FormField label="TPM Limit">
              <NumberInput
                value={embedder.tpm_limit ?? undefined}
                onChange={(v) => onUpdate('tpm_limit', v ?? null)}
                integerOnly
                min={1}
                placeholder="None"
              />
            </FormField>
            <FormField label="Concurrency">
              <NumberInput
                value={embedder.max_concurrency ?? undefined}
                onChange={(v) => onUpdate('max_concurrency', v ?? null)}
                integerOnly
                min={1}
                placeholder="Auto"
              />
            </FormField>
            <FormField label="Retries">
              <NumberInput
                value={embedder.max_retries ?? undefined}
                onChange={(v) => onUpdate('max_retries', v ?? null)}
                integerOnly
                min={0}
                placeholder="3"
              />
            </FormField>
            <FormField label="Backoff (ms)">
              <NumberInput
                value={embedder.retry_backoff_ms ?? undefined}
                onChange={(v) => onUpdate('retry_backoff_ms', v ?? null)}
                integerOnly
                min={0}
                placeholder="1000"
              />
            </FormField>
          </div>
        </FormSection>
      </div>
    </ConfigItemCard>
  );
}
