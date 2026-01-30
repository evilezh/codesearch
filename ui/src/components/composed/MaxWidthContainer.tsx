'use client';

import * as React from 'react';
import { cn } from '@/lib/utils';

export type MaxWidthSize = 'sm' | 'md' | 'lg' | 'xl' | '2xl' | '3xl' | '4xl' | '5xl' | '6xl' | '7xl' | 'full';

const maxWidthClasses: Record<MaxWidthSize, string> = {
  sm: 'max-w-screen-sm',
  md: 'max-w-screen-md',
  lg: 'max-w-screen-lg',
  xl: 'max-w-screen-xl',
  '2xl': 'max-w-screen-2xl',
  '3xl': 'max-w-[1600px]',
  '4xl': 'max-w-[1800px]',
  '5xl': 'max-w-[2000px]',
  '6xl': 'max-w-[2200px]',
  '7xl': 'max-w-[2400px]',
  full: 'max-w-full',
};

export interface MaxWidthContainerProps {
  size?: MaxWidthSize;
  centered?: boolean;
  children: React.ReactNode;
  className?: string;
}

export function MaxWidthContainer({
  size = '7xl',
  centered = true,
  children,
  className,
}: MaxWidthContainerProps) {
  return (
    <div
      className={cn(
        maxWidthClasses[size],
        centered && 'mx-auto',
        className
      )}
    >
      {children}
    </div>
  );
}
