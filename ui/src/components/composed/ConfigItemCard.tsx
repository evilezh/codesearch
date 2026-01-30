'use client';

import * as React from 'react';
import { cn } from '@/lib/utils';
import { X } from 'lucide-react';
import { Button } from '@/components/ui/button';

export interface ConfigItemCardProps {
  title?: string;
  subtitle?: string;
  icon?: React.ReactNode;
  onRemove?: () => void;
  removeLabel?: string;
  children: React.ReactNode;
  className?: string;
}

export function ConfigItemCard({
  title,
  subtitle,
  icon,
  onRemove,
  removeLabel = 'Remove',
  children,
  className,
}: ConfigItemCardProps) {
  return (
    <div
      className={cn(
        'relative rounded-lg border border-border bg-card p-3',
        className
      )}
    >
      {(title || onRemove) && (
        <div className="mb-3 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            {icon && (
              <div className="flex h-6 w-6 items-center justify-center text-primary">
                {icon}
              </div>
            )}
            {(title || subtitle) && (
              <div className="flex items-baseline gap-2">
                {title && (
                  <h4 className="text-sm font-medium text-foreground">{title}</h4>
                )}
                {subtitle && (
                  <span className="text-xs text-muted-foreground">{subtitle}</span>
                )}
              </div>
            )}
          </div>
          {onRemove && (
            <Button
              variant="ghost"
              size="sm"
              onClick={onRemove}
              className="h-6 w-6 p-0 text-muted-foreground hover:text-destructive"
              aria-label={removeLabel}
            >
              <X className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      )}
      {children}
    </div>
  );
}
