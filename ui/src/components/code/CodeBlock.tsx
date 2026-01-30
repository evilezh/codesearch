'use client';

import { useMemo } from 'react';
import { useTheme } from 'next-themes';
import { Prism as SyntaxHighlighter } from 'react-syntax-highlighter';
import { oneDark, oneLight } from 'react-syntax-highlighter/dist/esm/styles/prism';
import { cn } from '@/lib/utils';

const LANGUAGE_MAP: Record<string, string> = {
  javascript: 'javascript',
  jsx: 'jsx',
  typescript: 'typescript',
  tsx: 'tsx',
  java: 'java',
  kotlin: 'kotlin',
  groovy: 'groovy',
  csharp: 'csharp',
  powershell: 'powershell',
  go: 'go',
  c: 'c',
  cpp: 'cpp',
  python: 'python',
  rust: 'rust',
  bash: 'bash',
  yaml: 'yaml',
  json: 'json',
  markdown: 'markdown',
  html: 'html',
  css: 'css',
  toml: 'toml',
  xml: 'xml',
  hcl: 'hcl',
  log: 'log',
  config: 'text',
  text: 'text',
};

function normalizeLanguage(language?: string | null) {
  if (!language) {
    return 'text';
  }
  const key = language.trim().toLowerCase();
  return LANGUAGE_MAP[key] ?? 'text';
}

export function CodeBlock({
  code,
  language,
  startLine,
  className,
}: {
  code: string;
  language?: string | null;
  startLine?: number;
  className?: string;
}) {
  const { resolvedTheme } = useTheme();
  const themeStyle = resolvedTheme === 'dark' ? oneDark : oneLight;
  const normalized = useMemo(() => normalizeLanguage(language), [language]);

  return (
    <div className={cn('overflow-hidden rounded-xl border border-border/60', className)}>
      <SyntaxHighlighter
        language={normalized}
        style={themeStyle}
        customStyle={{
          margin: 0,
          background: 'transparent',
          padding: '16px',
          fontSize: '0.75rem',
          lineHeight: 1.6,
        }}
        codeTagProps={{ style: { fontFamily: 'var(--font-mono)' } }}
        showLineNumbers
        startingLineNumber={startLine ?? 1}
        lineNumberStyle={{
          minWidth: '3ch',
          paddingRight: '12px',
          opacity: 0.6,
        }}
      >
        {code}
      </SyntaxHighlighter>
    </div>
  );
}
