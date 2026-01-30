'use client';

import { ReactNode } from 'react';
import { cn } from '@/lib/utils';

export function GlassCard({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cn('section-card shine-border', className)}>
      {children}
    </div>
  );
}

export function GlassCardHeader({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('section-header', className)}>{children}</div>;
}

export function GlassCardContent({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={className}>{children}</div>;
}

export function GlassCardFooter({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('mt-3 pt-3 border-t border-border', className)}>{children}</div>;
}

export function GlassCardTitle({ children, className }: { children: ReactNode; className?: string }) {
  return <h3 className={cn('section-title', className)}>{children}</h3>;
}

export function GlassCardDescription({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return <p className={cn('section-description', className)}>{children}</p>;
}
