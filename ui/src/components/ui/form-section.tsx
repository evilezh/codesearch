'use client';

import * as React from 'react';
import { cn } from '@/lib/utils';
import { ChevronDown } from 'lucide-react';

export interface FormSectionProps {
  title?: string;
  description?: string;
  collapsible?: boolean;
  defaultCollapsed?: boolean;
  badge?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}

export function FormSection({
  title,
  description,
  collapsible = false,
  defaultCollapsed = false,
  badge,
  children,
  className,
}: FormSectionProps) {
  const [collapsed, setCollapsed] = React.useState(defaultCollapsed);

  const header = (title || description || badge) && (
    <div
      className={cn(
        'flex items-center justify-between gap-2',
        collapsible && 'cursor-pointer select-none',
        (title || description) && 'mb-2'
      )}
      onClick={collapsible ? () => setCollapsed(!collapsed) : undefined}
      onKeyDown={
        collapsible
          ? (e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                setCollapsed(!collapsed);
              }
            }
          : undefined
      }
      role={collapsible ? 'button' : undefined}
      tabIndex={collapsible ? 0 : undefined}
      aria-expanded={collapsible ? !collapsed : undefined}
    >
      <div className="flex items-center gap-2">
        {title && (
          <span className="text-xs font-medium text-muted-foreground">
            {title}
          </span>
        )}
        {badge}
      </div>
      {collapsible && (
        <ChevronDown
          className={cn(
            'h-3.5 w-3.5 text-muted-foreground transition-transform duration-200',
            collapsed && '-rotate-90'
          )}
        />
      )}
    </div>
  );

  return (
    <div className={cn('pt-2 border-t border-border/50', className)}>
      {header}
      {(!collapsible || !collapsed) && children}
    </div>
  );
}
