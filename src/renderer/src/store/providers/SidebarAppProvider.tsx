import React, { useCallback, useContext, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { SidebarAppState } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import { logIgnoredError } from '../../utils/logIgnoredError';
import type { LanguageCode } from '../../i18n/types';
import { useDeferredBootstrap } from './useDeferredBootstrap';
import {
  DEFAULT_SIDEBAR_APP_STATE,
  SettingsDispatchContext,
  SidebarAppContext,
  TelemetryDispatchContext,
  useApi,
} from '../contexts';
import type { SidebarAppContextValue } from '../types';

export const SidebarAppProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [sidebarAppState, setSidebarAppState] = useState<SidebarAppState>(
    DEFAULT_SIDEBAR_APP_STATE
  );
  const epochRef = useRef(0);

  const mountedRef = useDeferredBootstrap({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    subscribe: () =>
      api.on.sidebarUpdated((state) => {
        if (!state) return;
        epochRef.current += 1;
        setSidebarAppState(state);
      }),
    canHydrate: () => epochRef.current === 0,
    hydrateFromSnapshot: (snapshot) => {
      const bootSidebar = snapshot?.bootstrap?.sidebar;
      if (!bootSidebar) return false;
      setSidebarAppState(bootSidebar);
      return true;
    },
    loadFallback: () => {
      const startEpoch = epochRef.current;
      api.sidebar
        .getState()
        .then((state) => {
          if (mountedRef.current && state && epochRef.current === startEpoch) {
            setSidebarAppState(state);
          }
        })
        .catch((err) => {
          logIgnoredError('SidebarAppProvider.loadFallback', err);
        });
    },
  });

  const openSidebarApp = useCallback(
    async (appId: string, url: string, width?: number): Promise<SidebarAppState | null> => {
      const reqEpoch = ++epochRef.current;
      try {
        const next = await api.sidebar.openApp({ appId, url, width });
        if (mountedRef.current && epochRef.current === reqEpoch) {
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        if (mountedRef.current && epochRef.current === reqEpoch) {
          const msg =
            err instanceof Error && err.message.trim()
              ? err.message
              : translateCached(langRef.current, 'common.actionFailed');
          telemetryDispatch?.showToast(msg, 'error');
        }
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const closeSidebarApp = useCallback(async (): Promise<SidebarAppState | null> => {
    const reqEpoch = ++epochRef.current;
    try {
      const next = await api.sidebar.closeApp();
      if (mountedRef.current && epochRef.current === reqEpoch) {
        setSidebarAppState(next);
      }
      return next;
    } catch (err) {
      logIgnoredError('SidebarAppProvider.close', err);
      return null;
    }
  }, [api]);

  const resizeSidebarApp = useCallback(
    async (width: number): Promise<SidebarAppState | null> => {
      const reqEpoch = ++epochRef.current;
      try {
        const next = await api.sidebar.resize(width);
        if (mountedRef.current && epochRef.current === reqEpoch) {
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        logIgnoredError('SidebarAppProvider.resize', err);
        return null;
      }
    },
    [api]
  );

  const navigateSidebarApp = useCallback(
    async (url: string): Promise<SidebarAppState | null> => {
      const reqEpoch = ++epochRef.current;
      try {
        const next = await api.sidebar.navigate(url);
        if (mountedRef.current && epochRef.current === reqEpoch) {
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        if (mountedRef.current && epochRef.current === reqEpoch) {
          const msg =
            err instanceof Error && err.message.trim()
              ? err.message
              : translateCached(langRef.current, 'common.actionFailed');
          telemetryDispatch?.showToast(msg, 'error');
        }
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const value = useMemo<SidebarAppContextValue>(
    () => ({
      sidebarAppState,
      openSidebarApp,
      closeSidebarApp,
      resizeSidebarApp,
      navigateSidebarApp,
    }),
    [sidebarAppState, openSidebarApp, closeSidebarApp, resizeSidebarApp, navigateSidebarApp]
  );

  return <SidebarAppContext.Provider value={value}>{children}</SidebarAppContext.Provider>;
};
