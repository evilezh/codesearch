import { useCallback, type Dispatch, type SetStateAction } from 'react';
import type { FileConfig, ProviderConfig, EmbedderProfile, RerankerProfile } from '@/types/api';

type ConfigSection = 'providers' | 'embedders' | 'rerankers';
type SectionType<S extends ConfigSection> = S extends 'providers'
  ? ProviderConfig
  : S extends 'embedders'
    ? EmbedderProfile
    : RerankerProfile;

export function useConfigUpdater<S extends ConfigSection>(
  setConfig: Dispatch<SetStateAction<FileConfig | null>>,
  section: S
) {
  return useCallback(
    <K extends keyof SectionType<S>>(index: number, field: K, value: SectionType<S>[K]) => {
      setConfig((current) => {
        if (!current) return current;
        const items = [...(current[section] as SectionType<S>[])];
        items[index] = { ...items[index], [field]: value };
        return { ...current, [section]: items };
      });
    },
    [setConfig, section]
  );
}

export function useConfigRemover(
  setConfig: Dispatch<SetStateAction<FileConfig | null>>,
  section: ConfigSection
) {
  return useCallback(
    (index: number) => {
      setConfig((current) => {
        if (!current) return current;
        const items = (current[section] as unknown[]).filter((_, i) => i !== index);
        return { ...current, [section]: items };
      });
    },
    [setConfig, section]
  );
}

export function useConfigAdder<T>(
  setConfig: Dispatch<SetStateAction<FileConfig | null>>,
  section: ConfigSection,
  factory: () => T
) {
  return useCallback(() => {
    setConfig((current) => {
      if (!current) return current;
      return {
        ...current,
        [section]: [...(current[section] as T[]), factory()],
      };
    });
  }, [setConfig, section, factory]);
}

export function toOptionalNumber(value: string): number | undefined {
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) ? parsed : undefined;
}
