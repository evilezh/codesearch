import * as React from 'react';
import { cn } from '@/lib/utils';

export const Input = React.forwardRef<HTMLInputElement, React.InputHTMLAttributes<HTMLInputElement>>(
  ({ className, type, ...props }, ref) => (
    <input
      ref={ref}
      type={type}
      className={cn(
        'flex h-8 w-full rounded-md border border-border bg-card px-2.5 text-sm text-foreground placeholder:text-muted-foreground/60',
        'transition-all duration-150',
        'hover:border-ring/50 hover:shadow-[0_0_8px_rgba(64,180,150,0.15)]',
        'focus-visible:outline-none focus-visible:border-ring focus-visible:shadow-[0_0_12px_rgba(64,180,150,0.25)]',
        'disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:border-border disabled:hover:shadow-none',
        className
      )}
      {...props}
    />
  )
);
Input.displayName = 'Input';
