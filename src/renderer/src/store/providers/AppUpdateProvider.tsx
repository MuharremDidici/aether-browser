import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AppUpdateState } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import {
  AppUpdateContext,
  DEFAULT_APP_UPDATE_STATE,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  useApi,
} from '../contexts';
import type { AppUpdateContextValue } from '../types';

export const AppUpdateProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const bootstrapCoordinator = useBootstrapCoordinator();
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [updateState, setUpdateState] = useState<AppUpdateState>(DEFAULT_APP_UPDATE_STATE);
  const [bannerDismissed, setBannerDismissed] = useState(false);
  const updateEpochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = updateEpochRef.current;
    const unsub = api.on.appUpdateState((next) => {
      updateEpochRef.current += 1;
      setUpdateState(next);
      if (next.status === 'available' || next.status === 'ready') {
        setBannerDismissed(false);
      }
    });

    const loadFallback = () => {
      api.updater
        .getState()
        .then((state) => {
          if (active && state && updateEpochRef.current === startEpoch) {
            setUpdateState(state);
          }
        })
        .catch((err) => {
          console.warn('[useBrowserStore] Failed to load updater state:', err);
        });
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (!active || updateEpochRef.current !== startEpoch) return;
        const bootUpdater = snapshot?.bootstrap?.updater;
        if (bootUpdater) {
          setUpdateState(bootUpdater);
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

  const dismissBanner = useCallback(() => setBannerDismissed(true), []);

  const checkForUpdates = useCallback(async () => {
    setBannerDismissed(false);
    const startEpoch = updateEpochRef.current;
    try {
      const next = await api.updater.check();
      if (mountedRef.current && updateEpochRef.current === startEpoch) {
        updateEpochRef.current += 1;
        setUpdateState(next);
      }
      return next;
    } catch (err) {
      console.warn('[useBrowserStore] Failed to check for updates:', err);
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return null;
    }
  }, [api, telemetryDispatch, langRef]);

  const downloadUpdate = useCallback(async () => {
    setBannerDismissed(false);
    const startEpoch = updateEpochRef.current;
    try {
      const next = await api.updater.download();
      if (mountedRef.current && updateEpochRef.current === startEpoch) {
        updateEpochRef.current += 1;
        setUpdateState(next);
      }
      return next;
    } catch (err) {
      console.warn('[useBrowserStore] Failed to download update:', err);
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return null;
    }
  }, [api, telemetryDispatch, langRef]);

  const installAndRestart = useCallback(async () => {
    try {
      const res = await api.updater.installAndRestart();
      return Boolean(res?.ok);
    } catch (err) {
      console.warn('[useBrowserStore] Failed to install update and restart:', err);
      const msg =
        err instanceof Error && err.message.trim()
          ? err.message
          : translateCached(langRef.current, 'common.actionFailed');
      telemetryDispatch?.showToast(msg, 'error');
      return false;
    }
  }, [api, telemetryDispatch, langRef]);

  const value = useMemo<AppUpdateContextValue>(
    () => ({
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    }),
    [
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    ]
  );

  return <AppUpdateContext.Provider value={value}>{children}</AppUpdateContext.Provider>;
};
