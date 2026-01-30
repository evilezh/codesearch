'use client';

import type { ReactNode } from 'react';
import { useEffect } from 'react';
import { CodesearchClient } from '@/lib/api/codesearch';
import { MetricsStream } from '@/lib/streams/metrics';
import { useMetricsStore } from '@/stores/metrics';

export function MetricsProvider({ children }: { children: ReactNode }) {
  const setSnapshot = useMetricsStore((state) => state.setSnapshot);
  const setConnected = useMetricsStore((state) => state.setConnected);

  useEffect(() => {
    const client = CodesearchClient.create();
    client
      .getMetrics()
      .then((data) => setSnapshot(data))
      .catch(() => {
        setConnected(false);
      });

    const stream = MetricsStream.create();
    stream.connect({
      onOpen: () => setConnected(true),
      onError: () => setConnected(false),
      onMessage: (data) => setSnapshot(data),
    });

    return () => stream.close();
  }, [setConnected, setSnapshot]);

  return <>{children}</>;
}
