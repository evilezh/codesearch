import { ReactNode } from 'react';
import { cn } from '@/lib/utils';

export function SectionHeader({
  title,
  description,
  action,
  className,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn('flex items-center justify-between gap-3', className)}>
      <div className="flex items-baseline gap-2">
        <h2 className="text-base font-semibold">{title}</h2>
        {description && <span className="text-xs text-muted-foreground">{description}</span>}
      </div>
      {action}
    </div>
  );
}
