import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { ExtensionInstallResult, InstalledExtension } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import {
  ExtensionsContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  useApi,
} from '../contexts';
import type { ExtensionsContextValue } from '../types';

export const ExtensionsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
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

  const [extensions, setExtensions] = useState<InstalledExtension[]>([]);
  const [extensionsLoading, setExtensionsLoading] = useState(false);
  const listSeqRef = useRef(0);
  const mutSeqRef = useRef(0);
  const loadingSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startListSeq = listSeqRef.current;
    const startMutSeq = mutSeqRef.current;
    const unsub = api.on.extensionsUpdated((manifest) => {
      mutSeqRef.current += 1;
      listSeqRef.current += 1;
      setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
    });

    const loadFallback = () => {
      api.extensions
        .list()
        .then((manifest) => {
          if (
            active &&
            mountedRef.current &&
            listSeqRef.current === startListSeq &&
            mutSeqRef.current === startMutSeq
          ) {
            setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
          }
        })
        .catch(() => {});
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (
          !active ||
          !mountedRef.current ||
          listSeqRef.current !== startListSeq ||
          mutSeqRef.current !== startMutSeq
        ) {
          return;
        }
        const bootExt = snapshot?.bootstrap?.extensions;
        if (bootExt) {
          setExtensions(Array.isArray(bootExt.extensions) ? bootExt.extensions : []);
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

  const refreshExtensions = useCallback(async (): Promise<InstalledExtension[]> => {
    const reqListSeq = ++listSeqRef.current;
    const startMutSeq = mutSeqRef.current;
    const loadSeq = ++loadingSeqRef.current;
    setExtensionsLoading(true);
    try {
      const manifest = await api.extensions.list();
      const list = Array.isArray(manifest?.extensions) ? manifest.extensions : [];
      if (
        mountedRef.current &&
        listSeqRef.current === reqListSeq &&
        mutSeqRef.current === startMutSeq
      ) {
        setExtensions(list);
      }
      return list;
    } catch {
      return [];
    } finally {
      if (mountedRef.current && loadingSeqRef.current === loadSeq) {
        setExtensionsLoading(false);
      }
    }
  }, [api]);

  const installUnpackedExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const res = await api.extensions.installUnpacked(path);
        if (res?.manifest && mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setExtensions(Array.isArray(res.manifest.extensions) ? res.manifest.extensions : []);
        }
        return res;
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

  const installArchiveExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const res = await api.extensions.installArchive(path);
        if (res?.manifest && mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setExtensions(Array.isArray(res.manifest.extensions) ? res.manifest.extensions : []);
        }
        return res;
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

  const toggleExtension = useCallback(
    async (id: string, enabled: boolean): Promise<boolean> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const manifest = await api.extensions.toggle(id, enabled);
        if (mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
        }
        return true;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const removeExtension = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const reqMutSeq = ++mutSeqRef.current;
        const manifest = await api.extensions.remove(id);
        if (mountedRef.current && mutSeqRef.current === reqMutSeq) {
          listSeqRef.current += 1;
          setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
        }
        return true;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const value = useMemo<ExtensionsContextValue>(
    () => ({
      extensions,
      extensionsLoading,
      refreshExtensions,
      installUnpackedExtension,
      installArchiveExtension,
      toggleExtension,
      removeExtension,
    }),
    [
      extensions,
      extensionsLoading,
      refreshExtensions,
      installUnpackedExtension,
      installArchiveExtension,
      toggleExtension,
      removeExtension,
    ]
  );

  return <ExtensionsContext.Provider value={value}>{children}</ExtensionsContext.Provider>;
};
