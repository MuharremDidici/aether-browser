import { useCallback, useEffect, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Tab } from '@shared/types';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { tl } from '../../../i18n';

interface UseBrowserMenuActionsArgs {
  api: AetherAPI;
  activeTab: Tab | null;
  activeTabId: string | null;
  activeWorkspaceId: string;
  isWebPage: boolean;
  isHttpPage: boolean;
  zoom: number;
  close: () => void;
  setConfirmRemovePwaId: (id: string | null) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export function useBrowserMenuActions({
  api,
  activeTab,
  activeTabId,
  activeWorkspaceId,
  isWebPage,
  isHttpPage,
  zoom,
  close,
  setConfirmRemovePwaId,
  showToast,
  t,
}: UseBrowserMenuActionsArgs) {
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleInstallPwa = useCallback(async () => {
    if (!activeTab || !isHttpPage || !api.pwa?.installApp) return;
    close();
    try {
      const origin = new URL(activeTab.url).origin;
      const manifestUrl = `${origin}/manifest.webmanifest`;
      let inspected = null;
      if (typeof api.pwa.inspectManifest === 'function') {
        try {
          inspected = await api.pwa.inspectManifest(manifestUrl);
        } catch {
          inspected = null;
        }
      }
      const summary = inspected
        ? {
            ...inspected,
            manifestUrl: inspected.manifestUrl || manifestUrl,
            startUrl: inspected.startUrl || activeTab.url,
            scope: inspected.scope || `${origin}/`,
            name: inspected.name || activeTab.title || origin,
            workspaceId: activeWorkspaceId,
          }
        : {
            appId: '',
            manifestUrl,
            startUrl: activeTab.url,
            scope: `${origin}/`,
            name: activeTab.title || origin,
            display: 'standalone' as const,
            windowControlsOverlay: false,
            workspaceId: activeWorkspaceId,
          };
      const app = await api.pwa.installApp(summary, activeWorkspaceId);
      if (!mountedRef.current) return;
      const installedName = app?.name || activeTab.title || origin;
      showToast(
        tl(t, 'pwa.installSuccess', `Installed "${installedName}" as an app`, {
          name: installedName,
        }),
        'success'
      );
    } catch (err) {
      if (mountedRef.current) {
        showToast(
          err instanceof Error && err.message ? err.message : t('common.actionFailed'),
          'error'
        );
      }
    }
  }, [api, activeTab, isHttpPage, activeWorkspaceId, close, showToast, t]);

  const handleLaunchPwa = useCallback(
    async (appId: string) => {
      if (!api.pwa?.launchApp) return;
      close();
      try {
        const res = await api.pwa.launchApp(appId);
        if (!res?.ok && mountedRef.current) {
          showToast(tl(t, 'pwa.launchFailed', 'Failed to launch app'), 'error');
        }
      } catch {
        if (mountedRef.current) {
          showToast(tl(t, 'pwa.launchFailed', 'Failed to launch app'), 'error');
        }
      }
    },
    [api, close, showToast, t]
  );

  const handleRemovePwa = useCallback(
    async (appId: string, name: string) => {
      if (!api.pwa?.removeApp) return;
      try {
        const res = await api.pwa.removeApp(appId);
        if (!mountedRef.current) return;
        setConfirmRemovePwaId(null);
        if (res?.ok === false) {
          showToast(t('common.actionFailed'), 'error');
          return;
        }
        showToast(tl(t, 'pwa.removedToast', `Removed "${name}"`, { name }), 'info');
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, setConfirmRemovePwaId, showToast, t]
  );

  const adjustZoom = useCallback(
    async (delta: number) => {
      if (!activeTabId || !isWebPage) return;
      const next = Math.max(
        MIN_ZOOM_FACTOR,
        Math.min(MAX_ZOOM_FACTOR, Number((zoom + delta).toFixed(2)))
      );
      try {
        await api.tabs.setZoom(activeTabId, next);
        if (mountedRef.current) showToast(`${t('menu.zoom')} ${Math.round(next * 100)}%`, 'info');
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, activeTabId, isWebPage, zoom, showToast, t]
  );

  const resetZoom = useCallback(async () => {
    if (!activeTabId || !isWebPage) return;
    try {
      await api.tabs.setZoom(activeTabId, 1);
      if (mountedRef.current) showToast(`${t('menu.zoom')} 100%`, 'info');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  }, [api, activeTabId, isWebPage, showToast, t]);

  const handleExit = useCallback(async () => {
    close();
    try {
      await api.window.close();
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  }, [api, close, showToast, t]);

  return {
    handleInstallPwa,
    handleLaunchPwa,
    handleRemovePwa,
    adjustZoom,
    resetZoom,
    handleExit,
  };
}
