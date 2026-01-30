import { EventStream, type StreamHandlers } from './base';
import { resolveBaseUrl } from '@/lib/api/base';

export class LogsStream extends EventStream<string> {
  constructor(baseUrl: string) {
    super(`${baseUrl.replace(/\/$/, '')}/events/logs`);
  }

  static create(baseUrl?: string) {
    return new LogsStream(baseUrl || resolveBaseUrl());
  }

  connect(handlers: StreamHandlers<string>) {
    const source = super.connect(handlers);
    source.addEventListener('log', (event) => {
      handlers.onMessage?.((event as MessageEvent).data);
    });
    return source;
  }
}
