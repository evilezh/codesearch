export const PROVIDER_KINDS = [
  { value: 'openai', label: 'OpenAI' },
  { value: 'ollama', label: 'Ollama (Local)' },
  { value: 'openai-compatible', label: 'OpenAI Compatible' },
] as const;

export type ProviderKind = (typeof PROVIDER_KINDS)[number]['value'];
