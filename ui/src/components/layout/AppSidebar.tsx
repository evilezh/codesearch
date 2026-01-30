'use client';

import type { ReactNode } from 'react';
import Link from 'next/link';
import { cn } from '@/lib/utils';

export type NavItem = {
  id: string;
  label: string;
  href: string;
  icon: ReactNode;
};

export type NavSection = {
  id: string;
  label: string;
  items: NavItem[];
};

function itemsToSections(items: NavItem[]): NavSection[] {
  return [{ id: 'main', label: '', items }];
}

export function AppSidebar({
  items,
  sections,
  activeId,
  onNavigate,
  footer,
  className,
  showHeader = true,
}: {
  items?: NavItem[];
  sections?: NavSection[];
  activeId?: string;
  onNavigate?: (id: string) => void;
  footer?: ReactNode;
  className?: string;
  showHeader?: boolean;
}) {
  const navSections = sections || (items ? itemsToSections(items) : []);

  return (
    <aside className={cn('sidebar-base flex h-full w-56 flex-col', className)}>
      {/* Header */}
      {showHeader && (
        <div className="flex items-center gap-2.5 border-b border-border px-4 py-3">
          <div className="grid h-7 w-7 place-items-center rounded-md bg-primary text-primary-foreground text-xs font-semibold">
            CS
          </div>
          <div>
            <p className="text-sm font-medium text-foreground">Codesearch</p>
          </div>
        </div>
      )}

      {/* Navigation */}
      <nav className="flex-1 overflow-y-auto py-2">
        {navSections.map((section, sectionIndex) => (
          <div key={section.id} className={cn(sectionIndex > 0 && 'mt-2')}>
            {section.label && (
              <div className="sidebar-label">{section.label}</div>
            )}
            <div className="sidebar-section space-y-0.5">
              {section.items.map((item) => (
                <Link
                  key={item.id}
                  href={item.href}
                  data-active={activeId === item.id}
                  onClick={() => onNavigate?.(item.id)}
                  className="sidebar-item"
                  prefetch={false}
                >
                  <span className="w-4 h-4 flex items-center justify-center">{item.icon}</span>
                  <span>{item.label}</span>
                </Link>
              ))}
            </div>
          </div>
        ))}
      </nav>

      {/* Footer */}
      {footer && (
        <div className="border-t border-border px-4 py-3">
          {footer}
        </div>
      )}
    </aside>
  );
}
