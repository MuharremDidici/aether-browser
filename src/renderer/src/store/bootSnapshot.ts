import type { AetherAPI } from '@shared/ipc';
import type { BrowserSnapshot } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';

let pendingBootSnapshot: {
  api: AetherAPI;
  promise: Promise<BrowserSnapshot>;
} | null = null;

/**
 * Starts `api.app.getSnapshot()` early (e.g. in parallel with `loadLocale` in `main.tsx`)
 * so `TabsProvider` consumes the already-in-flight promise on mount without a duplicate IPC round-trip.
 */
export function prefetchInitialSnapshot(api: AetherAPI): Promise<BrowserSnapshot> | null {
  if (typeof api?.app?.getSnapshot !== 'function') return null;
  if (pendingBootSnapshot && pendingBootSnapshot.api === api) {
    return pendingBootSnapshot.promise;
  }
  const promise = api.app.getSnapshot();
  promise.catch((err) => {
    logIgnoredError('bootSnapshot.prefetch', err);
    if (pendingBootSnapshot?.promise === promise) {
      pendingBootSnapshot = null;
    }
  });
  pendingBootSnapshot = { api, promise };
  return promise;
}

/**
 * Consumes the prefetched initial snapshot promise once if it belongs to the same `api` instance.
 */
export function consumeInitialSnapshot(api: AetherAPI): Promise<BrowserSnapshot> | null {
  if (!pendingBootSnapshot || pendingBootSnapshot.api !== api) {
    return null;
  }
  const { promise } = pendingBootSnapshot;
  pendingBootSnapshot = null;
  return promise;
}
