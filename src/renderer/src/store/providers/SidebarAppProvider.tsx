import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { SidebarAppState } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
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
  const bootstrapCoordinator = useBootstrapCoordinator();
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [sidebarAppState, setSidebarAppState] = useState<SidebarAppState>(
    DEFAULT_SIDEBAR_APP_STATE
  );
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
    const unsub = api.on.sidebarUpdated((state) => {
      if (!state) return;
      epochRef.current += 1;
      setSidebarAppState(state);
    });

    const loadFallback = () => {
      api.sidebar
        .getState()
        .then((state) => {
          if (active && state && epochRef.current === startEpoch) {
            setSidebarAppState(state);
          }
        })
        .catch(() => {});
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (!active || epochRef.current !== startEpoch) return;
        const bootSidebar = snapshot?.bootstrap?.sidebar;
        if (bootSidebar) {
          setSidebarAppState(bootSidebar);
          return;
        }
        loadFallback();
      });
    } else {
      loadFallback();
    }

    return () => {
      active = false;
      unsub();
    };
  }, [api, apiProp, bootstrapCoordinator]);

  const openSidebarApp = useCallback(
    async (appId: string, url: string, width?: number): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.openApp({ appId, url, width });
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const closeSidebarApp = useCallback(async (): Promise<SidebarAppState | null> => {
    try {
      const next = await api.sidebar.closeApp();
      if (mountedRef.current) {
        epochRef.current += 1;
        setSidebarAppState(next);
      }
      return next;
    } catch {
      return null;
    }
  }, [api]);

  const resizeSidebarApp = useCallback(
    async (width: number): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.resize(width);
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch {
        return null;
      }
    },
    [api]
  );

  const navigateSidebarApp = useCallback(
    async (url: string): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.navigate(url);
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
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
