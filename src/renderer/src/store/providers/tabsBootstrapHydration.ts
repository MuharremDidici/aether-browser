import type { AetherAPI } from '@shared/ipc';
import type { Bookmark, BrowserSnapshot, DownloadItem, SiteBoostConfig } from '@shared/types';
import { normalizeBoostConfig } from '../../services/aetherClient';
import { seedDownloadNotificationSets } from '../../utils/downloads';
import { consumeInitialSnapshot } from '../bootSnapshot';

export async function fetchSnapshotWithRetry(
  api: AetherAPI,
  isMounted: () => boolean,
  onRetryTimer: (timer: ReturnType<typeof setTimeout> | null) => void
): Promise<BrowserSnapshot> {
  const delays = [200, 500];
  let lastErr: unknown = null;
  for (let attempt = 0; attempt <= delays.length; attempt++) {
    try {
      const prefetched = attempt === 0 ? consumeInitialSnapshot(api) : null;
      return await (prefetched ?? api.app.getSnapshot());
    } catch (err) {
      lastErr = err;
      if (!isMounted() || attempt >= delays.length) {
        throw err;
      }
      await new Promise<void>((resolve) => {
        const timer = setTimeout(() => {
          onRetryTimer(null);
          resolve();
        }, delays[attempt]);
        onRetryTimer(timer);
      });
      if (!isMounted()) {
        throw err;
      }
    }
  }
  throw lastErr;
}

export interface HydrateAuxiliaryParams {
  api: AetherAPI;
  boot: BrowserSnapshot['bootstrap'] | undefined;
  isMounted: () => boolean;
  startBookmarksEpoch: number;
  getBookmarksEpoch: () => number;
  setBookmarks: (bms: Bookmark[]) => void;
  startDownloadsEpoch: number;
  getDownloadsEpoch: () => number;
  downloadsBootstrappedRef: { current: boolean };
  notifiedStartedIdsRef: { current: Set<string> };
  notifiedTerminalIdsRef: { current: Set<string> };
  setDownloads: (dls: DownloadItem[]) => void;
  startBoostsEpoch: number;
  getBoostsEpoch: () => number;
  setBoosts: (boosts: Record<string, SiteBoostConfig>) => void;
}

export function hydrateAuxiliaryBootstrapCollections(params: HydrateAuxiliaryParams): void {
  const {
    api,
    boot,
    isMounted,
    startBookmarksEpoch,
    getBookmarksEpoch,
    setBookmarks,
    startDownloadsEpoch,
    getDownloadsEpoch,
    downloadsBootstrappedRef,
    notifiedStartedIdsRef,
    notifiedTerminalIdsRef,
    setDownloads,
    startBoostsEpoch,
    getBoostsEpoch,
    setBoosts,
  } = params;

  const applyDownloads = (dls: DownloadItem[]) => {
    if (getDownloadsEpoch() !== startDownloadsEpoch) return;
    if (!downloadsBootstrappedRef.current) {
      seedDownloadNotificationSets(
        dls,
        notifiedStartedIdsRef.current,
        notifiedTerminalIdsRef.current
      );
      downloadsBootstrappedRef.current = true;
    }
    setDownloads(dls);
  };

  if (Array.isArray(boot?.bookmarks)) {
    if (getBookmarksEpoch() === startBookmarksEpoch) {
      setBookmarks(boot.bookmarks);
    }
  } else {
    api.bookmarks
      .list()
      .then((bms) => {
        if (isMounted() && getBookmarksEpoch() === startBookmarksEpoch) {
          setBookmarks(bms);
        }
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to load bookmarks:', err);
      });
  }

  if (Array.isArray(boot?.downloads)) {
    applyDownloads(boot.downloads);
  } else {
    api.downloads
      .list()
      .then((dls) => {
        if (isMounted()) applyDownloads(dls);
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to load downloads:', err);
      });
  }

  if (boot?.boosts && typeof boot.boosts === 'object' && !Array.isArray(boot.boosts)) {
    if (getBoostsEpoch() === startBoostsEpoch) {
      const normalizedBoosts: Record<string, SiteBoostConfig> = {};
      for (const [origin, cfg] of Object.entries(boot.boosts)) {
        normalizedBoosts[origin] = normalizeBoostConfig(origin, cfg);
      }
      setBoosts(normalizedBoosts);
    }
  } else {
    api.boosts
      .list()
      .then((b) => {
        if (isMounted() && getBoostsEpoch() === startBoostsEpoch) {
          setBoosts(b);
        }
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to load site boosts:', err);
      });
  }
}
