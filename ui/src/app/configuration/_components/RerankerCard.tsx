'use client';

import { ConfigItemCard } from '@/components/composed/ConfigItemCard';
import { FormField } from '@/components/ui/form-field';
import { Input } from '@/components/ui/input';
import { Select, type SelectOption } from '@/components/ui/select';
import type { RerankerProfile } from '@/types/api';

interface RerankerCardProps {
  reranker: RerankerProfile;
  index: number;
  providerOptions: SelectOption[];
  onUpdate: <K extends keyof RerankerProfile>(field: K, value: RerankerProfile[K]) => void;
  onRemove: () => void;
}

export function RerankerCard({
  reranker,
  index,
  providerOptions,
  onUpdate,
  onRemove,
}: RerankerCardProps) {
  return (
    <ConfigItemCard
      title={reranker.name || `Reranker ${index + 1}`}
      subtitle={reranker.model || undefined}
      onRemove={onRemove}
      removeLabel="Remove reranker"
    >
      <div className="grid grid-cols-3 gap-2">
        <FormField label="Name">
          <Input
            placeholder="cohere-rerank"
            value={reranker.name}
            onChange={(e) => onUpdate('name', e.target.value)}
          />
        </FormField>
        <FormField label="Provider">
          <Select
            options={providerOptions}
            placeholder="Select..."
            value={reranker.provider}
            size="sm"
            onChange={(e) => onUpdate('provider', e.target.value)}
          />
        </FormField>
        <FormField label="Model">
          <Input
            placeholder="rerank-english-v3.0"
            value={reranker.model}
            onChange={(e) => onUpdate('model', e.target.value)}
          />
        </FormField>
      </div>
    </ConfigItemCard>
  );
}
