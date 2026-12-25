import { createContext, useContext } from 'react';
import type { BrowserSnapshot } from '@shared/types';

export interface BootstrapCoordinator {
  waitForSnapshot(): Promise<BrowserSnapshot | null>;
  publishSnapshot(snapshot: BrowserSnapshot | null): void;
  reset(): void;
}

/**
 * Coordinates the single cold-start `app:get-snapshot` IPC across `TabsProvider`
 * and auxiliary domain providers so `snapshot.bootstrap` hydrates all providers
 * in one round-trip while still falling back cleanly when a provider mounts standalone.
 */
export function createBootstrapCoordinator(): BootstrapCoordinator {
  let settled = false;
  let latestSnapshot: BrowserSnapshot | null = null;
  let waiters: Array<(snapshot: BrowserSnapshot | null) => void> = [];

  return {
    waitForSnapshot() {
      if (settled) {
        return Promise.resolve(latestSnapshot);
      }
      return new Promise<BrowserSnapshot | null>((resolve) => {
        waiters.push(resolve);
      });
    },
    publishSnapshot(snapshot) {
      settled = true;
      latestSnapshot = snapshot;
      if (waiters.length === 0) return;
      const pending = waiters;
      waiters = [];
      for (const resolve of pending) {
        resolve(snapshot);
      }
    },
    reset() {
      settled = false;
      latestSnapshot = null;
      if (waiters.length > 0) {
        const stale = waiters;
        waiters = [];
        for (const resolve of stale) {
          resolve(null);
        }
      }
    },
  };
}

export const BootstrapCoordinatorContext = createContext<BootstrapCoordinator | null>(null);

export function useBootstrapCoordinator(): BootstrapCoordinator | null {
  return useContext(BootstrapCoordinatorContext);
}
