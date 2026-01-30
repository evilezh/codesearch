import { create } from 'zustand';
import type { UiMetricsSnapshot } from '@/types/api';

type MetricsState = {
  snapshot?: UiMetricsSnapshot;
  connected: boolean;
  lastUpdateMs?: number;
  setSnapshot: (snapshot: UiMetricsSnapshot) => void;
  setConnected: (connected: boolean) => void;
};

export const useMetricsStore = create<MetricsState>((set) => ({
  snapshot: undefined,
  connected: false,
  lastUpdateMs: undefined,
  setSnapshot: (snapshot) => set({ snapshot, lastUpdateMs: Date.now() }),
  setConnected: (connected) => set({ connected }),
}));
