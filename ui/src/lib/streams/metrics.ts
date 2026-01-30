import { EventStream, type StreamHandlers } from './base';
import type { UiMetricsSnapshot } from '@/types/api';
import { resolveBaseUrl } from '@/lib/api/base';

export class MetricsStream extends EventStream<UiMetricsSnapshot> {
  constructor(baseUrl: string) {
    super(`${baseUrl.replace(/\/$/, '')}/events`);
  }

  static create(baseUrl?: string) {
    return new MetricsStream(baseUrl || resolveBaseUrl());
  }

  connect(handlers: StreamHandlers<UiMetricsSnapshot>) {
    const source = super.connect(handlers);
    source.addEventListener('snapshot', (event) => {
      try {
        const data = JSON.parse((event as MessageEvent).data) as UiMetricsSnapshot;
        handlers.onMessage?.(data);
      } catch {
        handlers.onError?.();
      }
    });
    return source;
  }
}
