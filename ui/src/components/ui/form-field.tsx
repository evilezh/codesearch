'use client';

import * as React from 'react';
import { cn } from '@/lib/utils';

export interface FormFieldProps {
  label: string;
  id?: string;
  description?: string;
  error?: string;
  required?: boolean;
  disabled?: boolean;
  layout?: 'vertical' | 'horizontal';
  children: React.ReactNode;
  className?: string;
}

export function FormField({
  label,
  id,
  description,
  error,
  required,
  disabled,
  layout = 'vertical',
  children,
  className,
}: FormFieldProps) {
  const generatedId = React.useId();
  const fieldId = id || generatedId;

  return (
    <div
      className={cn(
        'group',
        layout === 'horizontal' ? 'flex items-center gap-2' : 'flex flex-col gap-1',
        disabled && 'opacity-60',
        className
      )}
    >
      <label
        htmlFor={fieldId}
        className={cn(
          'text-xs text-muted-foreground',
          layout === 'horizontal' && 'shrink-0',
          disabled && 'cursor-not-allowed'
        )}
      >
        {label}
        {required && <span className="ml-0.5 text-destructive">*</span>}
      </label>
      <div className={cn('flex-1', layout === 'horizontal' && 'min-w-0')}>
        {React.isValidElement(children)
          ? React.cloneElement(children as React.ReactElement<{ id?: string; 'aria-describedby'?: string; 'aria-invalid'?: boolean }>, {
              id: fieldId,
              'aria-describedby': description || error ? `${fieldId}-description` : undefined,
              'aria-invalid': !!error,
            })
          : children}
        {(description || error) && (
          <p
            id={`${fieldId}-description`}
            className={cn(
              'mt-1 text-xs',
              error ? 'text-destructive' : 'text-muted-foreground'
            )}
          >
            {error || description}
          </p>
        )}
      </div>
    </div>
  );
}
