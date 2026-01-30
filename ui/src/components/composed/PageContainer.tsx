'use client';

import { ReactNode } from 'react';
import { cn } from '@/lib/utils';
import { MaxWidthContainer, MaxWidthSize } from './MaxWidthContainer';

export type PageBackground = 'none' | 'grid' | 'aurora';

export function PageContainer({
  children,
  className,
  maxWidth = '5xl',
}: {
  children: ReactNode;
  className?: string;
  background?: PageBackground;
  maxWidth?: MaxWidthSize | 'none';
}) {
  const content = (
    <div className="page-content space-y-4">{children}</div>
  );

  return (
    <div className={cn('min-h-screen px-4 py-4 lg:px-6', className)}>
      {maxWidth === 'none' ? content : (
        <MaxWidthContainer size={maxWidth}>
          {content}
        </MaxWidthContainer>
      )}
    </div>
  );
}
