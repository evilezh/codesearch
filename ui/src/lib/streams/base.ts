export type StreamHandlers<T> = {
  onOpen?: () => void;
  onError?: () => void;
  onMessage?: (data: T) => void;
};

export class EventStream<T> {
  protected source?: EventSource;
  protected url: string;

  constructor(url: string) {
    this.url = url;
  }

  connect(handlers: StreamHandlers<T>) {
    this.close();
    this.source = new EventSource(this.url);

    this.source.onopen = () => {
      handlers.onOpen?.();
    };

    this.source.onerror = () => {
      handlers.onError?.();
    };

    return this.source;
  }

  close() {
    if (this.source) {
      this.source.close();
      this.source = undefined;
    }
  }
}
