import { useCallback, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserSnapshot } from '@shared/types';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { useDeferredBootstrap } from './useDeferredBootstrap';

export interface UseVersionedManifestOptions<TManifest> {
  api: AetherAPI;
  hasExplicitApiProp: boolean;
  scope: string;
  subscribe: (applyPush: (manifest: TManifest) => void) => () => void;
  extractFromSnapshot: (snapshot: BrowserSnapshot | null) => TManifest | null | undefined;
  fetchManifest: () => Promise<TManifest>;
  onApply: (manifest: TManifest) => void;
  onLoadingChange?: (loading: boolean) => void;
}

/**
 * Shared sequence-guarded manifest loader for domain providers (`ExtensionsProvider`,
 * `ProfilesProvider`). Ensures stale async list/bootstrap responses can never overwrite
 * newer push events or completed mutations.
 */
export function useVersionedManifest<TManifest>({
  api,
  hasExplicitApiProp,
  scope,
  subscribe,
  extractFromSnapshot,
  fetchManifest,
  onApply,
  onLoadingChange,
}: UseVersionedManifestOptions<TManifest>) {
  const listSeqRef = useRef(0);
  const mutSeqRef = useRef(0);
  const loadingSeqRef = useRef(0);

  const applyPush = useCallback(
    (manifest: TManifest) => {
      mutSeqRef.current += 1;
      listSeqRef.current += 1;
      onApply(manifest);
    },
    [onApply]
  );

  const mountedRef = useDeferredBootstrap({
    api,
    hasExplicitApiProp,
    subscribe: () => subscribe(applyPush),
    canHydrate: () => listSeqRef.current === 0 && mutSeqRef.current === 0,
    hydrateFromSnapshot: (snapshot) => {
      const bootManifest = extractFromSnapshot(snapshot);
      if (!bootManifest) return false;
      onApply(bootManifest);
      return true;
    },
    loadFallback: () => {
      const startListSeq = listSeqRef.current;
      const startMutSeq = mutSeqRef.current;
      fetchManifest()
        .then((manifest) => {
          if (
            mountedRef.current &&
            manifest &&
            listSeqRef.current === startListSeq &&
            mutSeqRef.current === startMutSeq
          ) {
            onApply(manifest);
          }
        })
        .catch((err) => {
          logIgnoredError(`${scope}.loadFallback`, err);
        });
    },
  });

  const runRefresh = useCallback(async (): Promise<TManifest | null> => {
    const reqListSeq = ++listSeqRef.current;
    const startMutSeq = mutSeqRef.current;
    const loadSeq = ++loadingSeqRef.current;
    onLoadingChange?.(true);
    try {
      const manifest = await fetchManifest();
      if (
        mountedRef.current &&
        manifest &&
        listSeqRef.current === reqListSeq &&
        mutSeqRef.current === startMutSeq
      ) {
        onApply(manifest);
      }
      return manifest;
    } catch (err) {
      logIgnoredError(`${scope}.refresh`, err);
      return null;
    } finally {
      if (mountedRef.current && loadingSeqRef.current === loadSeq) {
        onLoadingChange?.(false);
      }
    }
  }, [fetchManifest, mountedRef, onApply, onLoadingChange, scope]);

  const beginMutation = useCallback(() => {
    const startMutSeq = mutSeqRef.current;
    return {
      isCurrent: () => mountedRef.current && mutSeqRef.current === startMutSeq,
      commit: (manifest: TManifest) => {
        if (mountedRef.current && mutSeqRef.current === startMutSeq) {
          mutSeqRef.current += 1;
          listSeqRef.current += 1;
          onApply(manifest);
        }
      },
      refetchAndCommit: async () => {
        if (mutSeqRef.current !== startMutSeq) return;
        const reqListSeq = ++listSeqRef.current;
        const manifest = await fetchManifest().catch((err) => {
          logIgnoredError(`${scope}.refetchAfterMutation`, err);
          return null;
        });
        if (
          manifest &&
          mountedRef.current &&
          mutSeqRef.current === startMutSeq &&
          listSeqRef.current === reqListSeq
        ) {
          mutSeqRef.current += 1;
          onApply(manifest);
        }
      },
    };
  }, [fetchManifest, mountedRef, onApply, scope]);

  return { mountedRef, runRefresh, beginMutation };
}
