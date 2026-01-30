'use client';

import { useEffect, useMemo, useState } from 'react';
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
import { FormField } from '@/components/ui/form-field';
import { FormSection } from '@/components/ui/form-section';
import { NumberInput } from '@/components/ui/number-input';
import { AppShell } from '@/components/layout/AppShell';
import { CodesearchClient } from '@/lib/api/codesearch';
import { useMetricsStore } from '@/stores/metrics';
import { Search, X } from 'lucide-react';
import { CodeBlock } from '@/components/code/CodeBlock';
import type { UiSearchResponse } from '@/types/api';

export default function SearchPage() {
  const snapshot = useMetricsStore((state) => state.snapshot);
  const [searchQuery, setSearchQuery] = useState('');
  const [searchProjects, setSearchProjects] = useState<string[]>([]);
  const [searchPathFilters, setSearchPathFilters] = useState('');
  const [searchMinScore, setSearchMinScore] = useState<number | undefined>(undefined);
  const [searchLimit, setSearchLimit] = useState<number>(12);
  const [searchResults, setSearchResults] = useState<UiSearchResponse | null>(null);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [searchBusy, setSearchBusy] = useState(false);
  const [useReranker, setUseReranker] = useState(false);

  const projectOptions = snapshot?.projects ?? [];

  useEffect(() => {
    if (snapshot) {
      setUseReranker(snapshot.config.reranker_enabled);
    }
  }, [snapshot]);

  const toggleProject = (name: string) => {
    setSearchProjects((current) =>
      current.includes(name) ? current.filter((item) => item !== name) : [...current, name]
    );
  };

  const clearProjects = () => setSearchProjects([]);

  const handleSearch = async () => {
    if (!searchQuery.trim()) {
      setSearchError('Enter a search query.');
      return;
    }
    setSearchBusy(true);
    setSearchError(null);
    try {
      const client = CodesearchClient.create();
      const pathFilters = searchPathFilters
        .split(',')
        .map((item) => item.trim())
        .filter(Boolean);
      const limitValue = Math.max(1, Math.min(100, searchLimit || 12));
      const response = await client.search({
        query: searchQuery.trim(),
        projects: searchProjects.length ? searchProjects : undefined,
        path_filters: pathFilters.length ? pathFilters : undefined,
        min_score: searchMinScore,
        limit: limitValue,
        use_reranker: useReranker,
      });
      setSearchResults(response);
    } catch (error) {
      setSearchError(error instanceof Error ? error.message : 'Search failed');
    } finally {
      setSearchBusy(false);
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter' && !searchBusy) {
      handleSearch();
    }
  };

  const numberFormat = useMemo(() => new Intl.NumberFormat('en-US'), []);

  return (
    <AppShell>
      <PageContainer maxWidth="5xl">
        <div className="page-header">
          <h1 className="page-title">Search</h1>
          <p className="page-description">
            Semantic search with project/path filters, scoring, and language-aware rendering.
          </p>
        </div>

        <GlassCard>
            <GlassCardHeader>
              <SectionHeader
                title="Search Console"
                description="Tune search inputs and review matching fragments."
              />
            </GlassCardHeader>
            <GlassCardContent className="space-y-6">
              {/* Search Query Input */}
              <FormField label="Search Query" required>
                <div className="flex gap-3">
                  <div className="flex-1">
                    <Input
                      placeholder="Enter your search query..."
                      value={searchQuery}
                      onChange={(e) => setSearchQuery(e.target.value)}
                      onKeyDown={handleKeyDown}
                    />
                  </div>
                  <Button onClick={handleSearch} disabled={searchBusy}>
                    <Search className="mr-2 h-4 w-4" />
                    {searchBusy ? 'Searching...' : 'Search'}
                  </Button>
                </div>
              </FormField>

              {/* Search Options */}
              <div className="form-grid-3">
                <FormField label="Min Score" description="Minimum similarity score (0-1)">
                  <NumberInput
                    value={searchMinScore}
                    onChange={setSearchMinScore}
                    min={0}
                    max={1}
                    placeholder="No minimum"
                  />
                </FormField>
                <FormField label="Result Limit" description="Maximum results to return">
                  <NumberInput
                    value={searchLimit}
                    onChange={(v) => setSearchLimit(v ?? 12)}
                    integerOnly
                    min={1}
                    max={100}
                    allowEmpty={false}
                  />
                </FormField>
                <FormField label="Path Filters" description="Comma-separated path patterns">
                  <Input
                    placeholder="src/, *.ts, !test/"
                    value={searchPathFilters}
                    onChange={(e) => setSearchPathFilters(e.target.value)}
                  />
                </FormField>
              </div>

              {/* Project Filters */}
              <FormSection
                title="Project Filters"
                description="Select specific projects to search. Leave empty to search all."
              >
                <div className="space-y-3">
                  <div className="flex flex-wrap gap-2">
                    {projectOptions.length === 0 && (
                      <span className="text-xs text-muted-foreground">No projects indexed yet.</span>
                    )}
                    {projectOptions.map((project) => (
                      <button
                        key={project.name}
                        type="button"
                        onClick={() => toggleProject(project.name)}
                        data-active={searchProjects.includes(project.name)}
                        className="rounded-full border border-border/70 px-3 py-1.5 text-xs font-medium transition hover:bg-muted/50 data-[active=true]:border-primary/60 data-[active=true]:bg-primary/10 data-[active=true]:text-primary"
                      >
                        {project.name}
                        {searchProjects.includes(project.name) && (
                          <X className="ml-1.5 inline h-3 w-3" />
                        )}
                      </button>
                    ))}
                  </div>
                  {searchProjects.length > 0 && (
                    <Button variant="ghost" size="sm" onClick={clearProjects} className="h-7 text-xs">
                      Clear selection
                    </Button>
                  )}
                </div>
              </FormSection>

              {/* Reranker Toggle */}
              <div className="flex items-center justify-between rounded-xl border border-border/60 bg-background/30 p-4">
                <div>
                  <span className="text-sm font-medium">Use Reranker</span>
                  <p className="text-xs text-muted-foreground">
                    Override default reranker setting for this search
                  </p>
                </div>
                <Switch checked={useReranker} onCheckedChange={setUseReranker} />
              </div>

              {/* Error Display */}
              {searchError && (
                <div className="rounded-lg border border-destructive/50 bg-destructive/10 p-3 text-sm text-destructive">
                  {searchError}
                </div>
              )}

              {/* Results */}
              {searchResults && (
                <div className="space-y-4 pt-2">
                  <div className="flex flex-wrap items-center gap-3">
                    <Badge variant="default">
                      {numberFormat.format(searchResults.results.length)} results
                    </Badge>
                    <span className="text-xs text-muted-foreground">
                      in {searchResults.took_ms} ms
                    </span>
                    {searchResults.indexing && (
                      <Badge variant="warn">
                        Indexing: {searchResults.indexing_projects.join(', ')}
                      </Badge>
                    )}
                  </div>

                  {searchResults.results.length === 0 && (
                    <div className="py-12 text-center">
                      <p className="text-sm text-muted-foreground">No matches found.</p>
                      <p className="mt-1 text-xs text-muted-foreground">
                        Try broadening your search or adjusting filters.
                      </p>
                    </div>
                  )}

                  {searchResults.results.map((result, idx) => (
                    <div
                      key={`${result.project}-${result.path}-${idx}`}
                      className="rounded-2xl border border-border/60 bg-card/40 p-4 transition hover:border-border/80"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div>
                          <p className="text-sm font-semibold">{result.path}</p>
                          <p className="text-xs text-muted-foreground">
                            {result.project} • lines {result.start_line}-{result.end_line}
                          </p>
                        </div>
                        <div className="flex items-center gap-2 text-xs">
                          <Badge variant="info">{result.language}</Badge>
                          <span className="font-mono text-muted-foreground">
                            {result.score.toFixed(3)}
                          </span>
                        </div>
                      </div>
                      <CodeBlock
                        code={result.content}
                        language={result.language}
                        startLine={result.start_line}
                        className="mt-3"
                      />
                    </div>
                  ))}
                </div>
              )}
            </GlassCardContent>
        </GlassCard>
      </PageContainer>
    </AppShell>
  );
}
