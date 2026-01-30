'use client';

import { ReactNode, useMemo, useState } from 'react';
import {
  BarChart3,
  Clock,
  Database,
  LayoutDashboard,
  Menu,
  Search,
  SlidersHorizontal,
  Terminal,
  X,
} from 'lucide-react';
import { usePathname } from 'next/navigation';
import { AppSidebar, type NavItem, type NavSection } from '@/components/layout/AppSidebar';
import { ThemeToggle } from '@/components/theme/ThemeToggle';
import { Button } from '@/components/ui/button';
import { useMetricsStore } from '@/stores/metrics';
import { cn } from '@/lib/utils';

const DEFAULT_SECTIONS: NavSection[] = [
  {
    id: 'main',
    label: 'Main',
    items: [
      { id: 'overview', label: 'Overview', href: '/', icon: <LayoutDashboard size={16} /> },
      { id: 'projects', label: 'Projects', href: '/projects', icon: <Database size={16} /> },
    ],
  },
  {
    id: 'search',
    label: 'Search',
    items: [
      { id: 'search', label: 'Search', href: '/search', icon: <Search size={16} /> },
      { id: 'search-log', label: 'Search Log', href: '/search-log', icon: <Clock size={16} /> },
    ],
  },
  {
    id: 'system',
    label: 'System',
    items: [
      { id: 'configuration', label: 'Configuration', href: '/configuration', icon: <SlidersHorizontal size={16} /> },
      { id: 'metrics', label: 'Metrics', href: '/metrics', icon: <BarChart3 size={16} /> },
      { id: 'logs', label: 'Logs', href: '/logs', icon: <Terminal size={16} /> },
    ],
  },
];

const flattenSections = (sections: NavSection[]): NavItem[] =>
  sections.flatMap((s) => s.items);

export function AppShell({
  children,
  headerActions,
  navSections = DEFAULT_SECTIONS,
}: {
  children: ReactNode;
  headerActions?: ReactNode;
  navSections?: NavSection[];
}) {
  const pathname = usePathname();
  const normalizedPath =
    pathname !== '/' && pathname.endsWith('/') ? pathname.slice(0, -1) : pathname;
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const allItems = useMemo(() => flattenSections(navSections), [navSections]);
  const activeId =
    allItems.find((item) => item.href === normalizedPath)?.id ?? allItems[0]?.id ?? '';
  const connected = useMetricsStore((state) => state.connected);

  const onNavigate = () => {
    setSidebarOpen(false);
  };

  return (
    <div className="min-h-screen bg-background text-foreground flex flex-col">
      {/* Top Header Bar - Full Width */}
      <header className="sticky top-0 z-30 flex items-center gap-3 border-b border-border bg-background px-4 py-2.5">
        <Button
          variant="ghost"
          size="icon"
          className="lg:hidden"
          onClick={() => setSidebarOpen((open) => !open)}
          aria-label="Toggle navigation"
        >
          {sidebarOpen ? <X size={18} /> : <Menu size={18} />}
        </Button>

        <div className="flex items-center gap-2">
          <span className="text-xs font-semibold tracking-[0.25em] text-foreground">C O D E S E A R C H</span>
        </div>

        <div className="ml-auto flex items-center gap-3">
          {headerActions}
          <div className={cn(
            'flex items-center gap-1.5 px-2 py-1 rounded-md text-xs font-medium',
            connected
              ? 'bg-emerald-500/10 text-emerald-500'
              : 'bg-muted text-muted-foreground'
          )}>
            <span className={cn(
              'h-1.5 w-1.5 rounded-full',
              connected ? 'bg-emerald-500' : 'bg-muted-foreground'
            )} />
            {connected ? 'Live' : 'Offline'}
          </div>
          <ThemeToggle />
        </div>
      </header>

      {/* Mobile Sidebar Overlay */}
      {sidebarOpen && (
        <button
          type="button"
          onClick={() => setSidebarOpen(false)}
          className="fixed inset-0 z-20 bg-black/40 lg:hidden"
          aria-label="Close navigation"
        />
      )}

      {/* Content Area with Sidebar */}
      <div className="flex flex-1">
        {/* Mobile Sidebar */}
        <div
          className={cn(
            'fixed inset-y-0 left-0 top-[53px] z-20 w-56 transform transition-transform duration-200 lg:hidden',
            sidebarOpen ? 'translate-x-0' : '-translate-x-full'
          )}
        >
          <AppSidebar
            sections={navSections}
            activeId={activeId}
            onNavigate={onNavigate}
            className="h-full rounded-none border-t-0"
            showHeader={false}
          />
        </div>

        {/* Desktop Sidebar */}
        <div className="hidden lg:block lg:w-56 lg:flex-shrink-0 border-r border-border">
          <AppSidebar
            sections={navSections}
            activeId={activeId}
            onNavigate={onNavigate}
            className="h-full rounded-none border-0"
            showHeader={false}
          />
        </div>

        {/* Main Content */}
        <main key={normalizedPath} className="flex-1 min-w-0">{children}</main>
      </div>
    </div>
  );
}
