import * as React from 'react';
import { cn } from '@/lib/utils';

export interface SwitchProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}

export function Switch({ checked, onCheckedChange, className, ...props }: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        'relative inline-flex h-6 w-11 items-center rounded-full border border-border bg-background/60 transition-colors',
        checked && 'bg-primary/80 border-primary',
        className
      )}
      {...props}
    >
      <span
        className={cn(
          'inline-block h-5 w-5 translate-x-0.5 rounded-full bg-card shadow transition-transform',
          checked && 'translate-x-5 bg-primary-foreground'
        )}
      />
    </button>
  );
}
