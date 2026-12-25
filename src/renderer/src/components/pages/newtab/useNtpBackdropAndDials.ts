import { useCallback, useEffect, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { NtpWidgetConfig } from '@shared/types';
import {
  BACKDROP_KEY,
  BACKDROPS,
  QUICK_DIALS_KEY,
  loadBackdrop,
  loadQuickDials,
  saveQuickDials,
  type BackdropId,
  type QuickDial,
} from './ntpTypes';

interface UseNtpBackdropAndDialsParams {
  instanceIdRef: React.MutableRefObject<string>;
  apiRef: React.MutableRefObject<AetherAPI>;
  widgetsRef: React.MutableRefObject<NtpWidgetConfig>;
  newTabPageSettingRef: React.MutableRefObject<string>;
  showToastRef: React.MutableRefObject<
    (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void
  >;
  tRef: React.MutableRefObject<(key: string, params?: Record<string, string | number>) => string>;
}

export function useNtpBackdropAndDials({
  instanceIdRef,
  apiRef,
  widgetsRef,
  newTabPageSettingRef,
  showToastRef,
  tRef,
}: UseNtpBackdropAndDialsParams) {
  const [dials, setDials] = useState<QuickDial[]>(() => loadQuickDials());
  const [backdrop, setBackdrop] = useState<BackdropId>(() => loadBackdrop());

  useEffect(() => {
    const onBackdropChanged = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail as BackdropId | undefined;
      if (detail && BACKDROPS.some((b) => b.id === detail)) setBackdrop(detail);
    };
    const onDialsChanged = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; dials?: QuickDial[] }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
      if (Array.isArray(detail.dials)) setDials(detail.dials);
    };
    const onStorage = (e: StorageEvent) => {
      if (e.key === BACKDROP_KEY) setBackdrop(loadBackdrop());
      else if (e.key === QUICK_DIALS_KEY) setDials(loadQuickDials());
    };
    window.addEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
    window.addEventListener('aether:quick-dials-changed', onDialsChanged);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
      window.removeEventListener('aether:quick-dials-changed', onDialsChanged);
      window.removeEventListener('storage', onStorage);
    };
  }, [instanceIdRef]);

  const updateWidgets = useCallback(
    (patch: Partial<NtpWidgetConfig>) => {
      const nextWidgets = { ...widgetsRef.current, ...patch };
      widgetsRef.current = nextWidgets;
      apiRef.current.settings
        .update({ ntpWidgets: nextWidgets })
        .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
    },
    [apiRef, widgetsRef, showToastRef, tRef]
  );

  const handleApplyWallpaper = useCallback(
    (validUrl: string) => {
      const nextWidgets = { ...widgetsRef.current, customWallpaperUrl: validUrl };
      widgetsRef.current = nextWidgets;
      newTabPageSettingRef.current = 'custom';
      apiRef.current.settings
        .update({
          newTabPage: 'custom',
          ntpWidgets: nextWidgets,
        })
        .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
    },
    [apiRef, newTabPageSettingRef, widgetsRef, showToastRef, tRef]
  );

  const handleClearWallpaper = useCallback(() => {
    const currentNewTabPage = newTabPageSettingRef.current;
    const nextNewTabPage = currentNewTabPage === 'custom' ? 'aether' : currentNewTabPage;
    const nextWidgets = { ...widgetsRef.current, customWallpaperUrl: '' };
    widgetsRef.current = nextWidgets;
    newTabPageSettingRef.current = nextNewTabPage;
    apiRef.current.settings
      .update({
        newTabPage: nextNewTabPage,
        ntpWidgets: nextWidgets,
      })
      .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
  }, [apiRef, newTabPageSettingRef, widgetsRef, showToastRef, tRef]);

  const handleSelectBackdrop = useCallback(
    (id: BackdropId) => {
      setBackdrop(id);
      try {
        localStorage.setItem(BACKDROP_KEY, id);
      } catch {
        // ignore
      }
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent('aether:ntp-backdrop-changed', { detail: id }));
      }
      if (widgetsRef.current.customWallpaperUrl || newTabPageSettingRef.current === 'custom') {
        handleClearWallpaper();
      }
    },
    [handleClearWallpaper, newTabPageSettingRef, widgetsRef]
  );

  const handleChangeDials = useCallback(
    (next: QuickDial[]) => {
      setDials(next);
      saveQuickDials(next);
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('aether:quick-dials-changed', {
            detail: { sourceId: instanceIdRef.current, dials: next },
          })
        );
      }
    },
    [instanceIdRef]
  );

  return {
    dials,
    backdrop,
    updateWidgets,
    handleApplyWallpaper,
    handleClearWallpaper,
    handleSelectBackdrop,
    handleChangeDials,
  };
}
