'use client';

import * as React from 'react';
import { cn } from '@/lib/utils';

export interface NumberInputProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange' | 'type'> {
  value: number | undefined;
  onChange: (value: number | undefined) => void;
  allowEmpty?: boolean;
  integerOnly?: boolean;
  min?: number;
  max?: number;
}

export const NumberInput = React.forwardRef<HTMLInputElement, NumberInputProps>(
  ({ className, value, onChange, allowEmpty = true, integerOnly = false, min, max, ...props }, ref) => {
    const [displayValue, setDisplayValue] = React.useState<string>(
      value !== undefined ? String(value) : ''
    );

    React.useEffect(() => {
      setDisplayValue(value !== undefined ? String(value) : '');
    }, [value]);

    const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
      const raw = e.target.value;
      setDisplayValue(raw);

      if (raw === '' || raw === '-') {
        if (allowEmpty) {
          onChange(undefined);
        }
        return;
      }

      const parsed = integerOnly ? parseInt(raw, 10) : parseFloat(raw);

      if (isNaN(parsed)) {
        return;
      }

      let finalValue = parsed;
      if (min !== undefined && finalValue < min) finalValue = min;
      if (max !== undefined && finalValue > max) finalValue = max;

      onChange(finalValue);
    };

    const handleBlur = () => {
      if (value !== undefined) {
        setDisplayValue(String(value));
      } else if (!allowEmpty && min !== undefined) {
        onChange(min);
        setDisplayValue(String(min));
      }
    };

    return (
      <input
        ref={ref}
        type="text"
        inputMode={integerOnly ? 'numeric' : 'decimal'}
        value={displayValue}
        onChange={handleChange}
        onBlur={handleBlur}
        className={cn(
          'flex h-8 w-full rounded-md border border-border bg-card px-2.5 text-sm text-foreground',
          'placeholder:text-muted-foreground/60',
          'transition-all duration-150',
          'hover:border-ring/50 hover:shadow-[0_0_8px_rgba(64,180,150,0.15)]',
          'focus-visible:outline-none focus-visible:border-ring focus-visible:shadow-[0_0_12px_rgba(64,180,150,0.25)]',
          'disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:border-border disabled:hover:shadow-none',
          className
        )}
        {...props}
      />
    );
  }
);
NumberInput.displayName = 'NumberInput';
