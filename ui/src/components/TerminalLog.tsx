'use client';

import { useEffect, useRef } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebLinksAddon } from '@xterm/addon-web-links';
import '@xterm/xterm/css/xterm.css';
import { resolveBaseUrl } from '@/lib/api/base';

type TerminalLogProps = {
  follow: boolean;
};

const LOG_TAIL_BYTES = 200_000;

export function TerminalLog({ follow }: TerminalLogProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const followRef = useRef(follow);

  useEffect(() => {
    followRef.current = follow;
  }, [follow]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) {
      return;
    }

    const term = new Terminal({
      convertEol: true,
      fontFamily:
        'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Liberation Mono", "Courier New", monospace',
      fontSize: 12,
      lineHeight: 1.35,
      scrollback: 10000,
      theme: {
        background: 'transparent',
        foreground: '#e2e8f0',
        cursor: '#94a3b8',
        selectionBackground: 'rgba(148, 163, 184, 0.35)',
        black: '#0b0f14',
        red: '#f87171',
        green: '#4ade80',
        yellow: '#facc15',
        blue: '#60a5fa',
        magenta: '#f472b6',
        cyan: '#22d3ee',
        white: '#e2e8f0',
        brightBlack: '#1f2937',
        brightRed: '#fca5a5',
        brightGreen: '#86efac',
        brightYellow: '#fde047',
        brightBlue: '#93c5fd',
        brightMagenta: '#f9a8d4',
        brightCyan: '#67e8f9',
        brightWhite: '#f8fafc',
      },
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.loadAddon(new WebLinksAddon());
    term.open(container);
    fitAddon.fit();
    term.focus();
    terminalRef.current = term;

    const resizeObserver = new ResizeObserver(() => fitAddon.fit());
    resizeObserver.observe(container);

    const baseUrl = resolveBaseUrl().replace(/\/$/, '');
    const logsUrl = `${baseUrl}/api/logs?tail=${LOG_TAIL_BYTES}`;
    const eventsUrl = `${baseUrl}/events/logs`;

    let closed = false;
    fetch(logsUrl)
      .then(async (res) => {
        if (!res.ok) {
          throw new Error('log tail fetch failed');
        }
        return res.json() as Promise<{ content: string }>;
      })
      .then((data) => {
        if (!closed && data?.content) {
          term.write(data.content);
          if (followRef.current) {
            term.scrollToBottom();
          }
        }
      })
      .catch(() => {
        if (!closed) {
          term.writeln('\x1b[31mFailed to load log history.\x1b[0m');
        }
      });

    const eventSource = new EventSource(eventsUrl);
    eventSource.onmessage = (event) => {
      if (closed) {
        return;
      }
      term.write(event.data);
      if (followRef.current) {
        term.scrollToBottom();
      }
    };
    eventSource.onerror = () => {
      if (!closed) {
        term.writeln('\x1b[31mLog stream disconnected.\x1b[0m');
      }
    };

    return () => {
      closed = true;
      eventSource.close();
      resizeObserver.disconnect();
      term.dispose();
      terminalRef.current = null;
    };
  }, []);

  return <div ref={containerRef} className="h-full w-full" />;
}
