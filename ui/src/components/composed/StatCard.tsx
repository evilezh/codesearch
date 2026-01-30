'use client';

import { ReactNode } from 'react';
import { GlassCard } from '@/components/composed/GlassCard';
import { NumberTicker } from '@/components/magicui/NumberTicker';
import { cn } from '@/lib/utils';

export function StatCard({
  title,
  value,
  icon,
  footer,
  highlight,
}: {
  title: string;
  value: number;
  icon?: ReactNode;
  footer?: ReactNode;
  highlight?: boolean;
}) {
  return (
    <GlassCard className={cn('relative p-5', highlight && 'ring-1 ring-primary/30')}>
      <div className="flex items-start justify-between">
        <div>
          <p className="text-xs uppercase tracking-[0.2em] text-muted-foreground">
            {title}
          </p>
          <NumberTicker value={value} className="mt-2 text-3xl font-semibold" />
        </div>
        {icon && <div className="text-muted-foreground">{icon}</div>}
      </div>
      {footer && <div className="mt-4 text-xs text-muted-foreground">{footer}</div>}
    </GlassCard>
  );
}
