export const uiConfig = {
  animation: {
    fast: 160,
    normal: 260,
    slow: 420,
  },
  effects: {
    grid: true,
    glassmorphism: true,
    shimmer: true,
  },
  backgrounds: {
    dashboard: 'aurora',
    default: 'none',
  },
  glass: {
    blur: 14,
    opacity: 0.62,
    borderOpacity: 0.14,
  },
  layout: {
    maxWidth: '7xl',
    sidebarWidth: 256,
    contentPadding: {
      x: { default: 24, lg: 48 },
      y: 40,
    },
  },
  transitions: {
    fast: '150ms cubic-bezier(0.4, 0, 0.2, 1)',
    normal: '250ms cubic-bezier(0.4, 0, 0.2, 1)',
  },
} as const;

export type UIConfig = typeof uiConfig;
