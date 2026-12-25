import { useEffect, useRef, type MutableRefObject } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserSnapshot } from '@shared/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import { useLatestRef } from '../../hooks/useLatestRef';

export interface DeferredBootstrapOptions {
  api: AetherAPI;
  hasExplicitApiProp: boolean;
  /** Subscribe to push IPC events before async hydration starts; returns cleanup function. */
  subscribe: () => () => void;
  /** Hydrates provider state from the shared cold-start snapshot. Return true if handled. */
  hydrateFromSnapshot?: (snapshot: BrowserSnapshot | null) => boolean;
  /** Fallback IPC fetch when standalone or when `snapshot.bootstrap` lacks this slice. */
  loadFallback?: () => void;
  /** Returns false when a newer push/mutation event superseded this initial load. */
  canHydrate?: () => boolean;
}

/**
 * Shared deferred bootstrap hook for auxiliary store providers:
 * 1. Tracks mounted lifecycle via `mountedRef`.
 * 2. Registers push IPC subscriptions before issuing any async hydration.
 * 3. Consumes the coordinated cold-start snapshot when mounted inside `BrowserProvider`.
 * 4. Falls back to the domain's standalone IPC loader when needed.
 */
export function useDeferredBootstrap(
  options: DeferredBootstrapOptions
): MutableRefObject<boolean> {
  const bootstrapCoordinator = useBootstrapCoordinator();
  const mountedRef = useRef(true);
  const optionsRef = useLatestRef(options);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const { api, hasExplicitApiProp } = options;

  useEffect(() => {
    let active = true;
    const unsubscribe = optionsRef.current.subscribe();
    const shouldHydrate = () => active && mountedRef.current && (optionsRef.current.canHydrate?.() ?? true);

    const runFallback = () => {
      if (!shouldHydrate()) return;
      optionsRef.current.loadFallback?.();
    };

    if (optionsRef.current.hydrateFromSnapshot || optionsRef.current.loadFallback) {
      if (bootstrapCoordinator && !hasExplicitApiProp && optionsRef.current.hydrateFromSnapshot) {
        void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
          if (!shouldHydrate()) return;
          const hydrated = optionsRef.current.hydrateFromSnapshot?.(snapshot) ?? false;
          if (!hydrated) {
            runFallback();
          }
        });
      } else {
        runFallback();
      }
    }

    return () => {
      active = false;
      unsubscribe();
    };
  }, [api, hasExplicitApiProp, bootstrapCoordinator]);

  return mountedRef;
}
