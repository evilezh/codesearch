import * as React from 'react';
import { cva, type VariantProps } from 'class-variance-authority';
import { cn } from '@/lib/utils';

const badgeVariants = cva(
  'inline-flex items-center rounded-full px-2.5 py-1 text-xs font-medium',
  {
    variants: {
      variant: {
        default: 'bg-muted text-muted-foreground dark:bg-muted/60',
        success: 'bg-emerald-100 text-emerald-800 dark:bg-emerald-500/20 dark:text-emerald-200',
        warn: 'bg-amber-100 text-amber-800 dark:bg-amber-500/20 dark:text-amber-200',
        danger: 'bg-rose-100 text-rose-800 dark:bg-rose-500/20 dark:text-rose-200',
        info: 'bg-sky-100 text-sky-800 dark:bg-sky-500/20 dark:text-sky-200',
      },
    },
    defaultVariants: {
      variant: 'default',
    },
  }
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, variant, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ variant }), className)} {...props} />;
}
