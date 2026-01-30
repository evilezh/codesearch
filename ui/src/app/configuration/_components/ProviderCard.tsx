'use client';

import { ConfigItemCard } from '@/components/composed/ConfigItemCard';
import { FormField } from '@/components/ui/form-field';
import { FormSection } from '@/components/ui/form-section';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { PROVIDER_KINDS } from '@/constants/provider-options';
import type { ProviderConfig } from '@/types/api';

interface ProviderCardProps {
  provider: ProviderConfig;
  index: number;
  onUpdate: <K extends keyof ProviderConfig>(field: K, value: ProviderConfig[K]) => void;
  onRemove: () => void;
}

export function ProviderCard({ provider, index, onUpdate, onRemove }: ProviderCardProps) {
  const needsApiKey = provider.kind !== 'ollama';
  const defaultApiKeyEnv = provider.kind === 'openai' ? 'OPENAI_API_KEY' : '';

  return (
    <ConfigItemCard
      title={provider.name || `Provider ${index + 1}`}
      subtitle={provider.kind ? PROVIDER_KINDS.find((k) => k.value === provider.kind)?.label : undefined}
      onRemove={onRemove}
      removeLabel="Remove provider"
    >
      <div className="space-y-2">
        <div className={needsApiKey ? 'grid grid-cols-5 gap-2' : 'grid grid-cols-4 gap-2'}>
          <FormField label="Name">
            <Input
              placeholder="openai-main"
              value={provider.name}
              onChange={(e) => onUpdate('name', e.target.value)}
            />
          </FormField>
          <FormField label="Kind">
            <Select
              options={PROVIDER_KINDS.map((k) => ({ value: k.value, label: k.label }))}
              value={provider.kind}
              size="sm"
              onChange={(e) => onUpdate('kind', e.target.value)}
            />
          </FormField>
          <FormField label="Base URL" className="col-span-2">
            <Input
              placeholder={provider.kind === 'ollama' ? 'http://localhost:11434' : 'https://api.openai.com/v1'}
              value={provider.base_url}
              onChange={(e) => onUpdate('base_url', e.target.value)}
            />
          </FormField>
          {needsApiKey && (
            <FormField label="API Key Env">
              <Input
                placeholder={defaultApiKeyEnv || 'ENV_VAR_NAME'}
                value={provider.api_key_env ?? ''}
                onChange={(e) => onUpdate('api_key_env', e.target.value || null)}
              />
            </FormField>
          )}
        </div>

        <FormSection title="Advanced" collapsible defaultCollapsed>
          <FormField label="API Version">
            <Input
              placeholder="2024-02-15-preview"
              value={provider.api_version ?? ''}
              onChange={(e) => onUpdate('api_version', e.target.value || null)}
            />
          </FormField>
        </FormSection>
      </div>
    </ConfigItemCard>
  );
}
