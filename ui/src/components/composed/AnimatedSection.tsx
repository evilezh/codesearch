'use client';

import { ReactNode } from 'react';
import { cn } from '@/lib/utils';

export function AnimatedSection({
  children,
  delay: _delay = 0,
  id,
  className,
}: {
  children: ReactNode;
  delay?: number;
  id?: string;
  className?: string;
}) {
  return (
    <section id={id} className={cn(className)}>
      {children}
    </section>
  );
}
