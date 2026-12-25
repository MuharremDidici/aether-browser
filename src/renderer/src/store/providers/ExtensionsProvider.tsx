import React, { useCallback, useContext, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { ExtensionInstallResult, ExtensionsManifest, InstalledExtension } from '@shared/types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { useVersionedManifest } from './useVersionedManifest';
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
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [extensions, setExtensions] = useState<InstalledExtension[]>([]);
  const [extensionsLoading, setExtensionsLoading] = useState(false);

  const applyManifest = useCallback((manifest: ExtensionsManifest) => {
    setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
  }, []);

  const fetchManifest = useCallback(() => api.extensions.list(), [api]);

  const { runRefresh, beginMutation } = useVersionedManifest<ExtensionsManifest>({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    scope: 'ExtensionsProvider',
    subscribe: (applyPush) => api.on.extensionsUpdated(applyPush),
    extractFromSnapshot: (snapshot) => snapshot?.bootstrap?.extensions,
    fetchManifest,
    onApply: applyManifest,
    onLoadingChange: setExtensionsLoading,
  });

  const refreshExtensions = useCallback(async (): Promise<InstalledExtension[]> => {
    const manifest = await runRefresh();
    return Array.isArray(manifest?.extensions) ? manifest.extensions : [];
  }, [runRefresh]);

  const installUnpackedExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const mut = beginMutation();
        const res = await api.extensions.installUnpacked(path);
        if (res?.manifest) {
          mut.commit(res.manifest);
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
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const installArchiveExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const mut = beginMutation();
        const res = await api.extensions.installArchive(path);
        if (res?.manifest) {
          mut.commit(res.manifest);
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
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const toggleExtension = useCallback(
    async (id: string, enabled: boolean): Promise<boolean> => {
      try {
        const mut = beginMutation();
        const manifest = await api.extensions.toggle(id, enabled);
        mut.commit(manifest);
        return true;
      } catch (err) {
        logIgnoredError('ExtensionsProvider.toggle', err);
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, beginMutation, telemetryDispatch, langRef]
  );

  const removeExtension = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const mut = beginMutation();
        const manifest = await api.extensions.remove(id);
        mut.commit(manifest);
        return true;
      } catch (err) {
        logIgnoredError('ExtensionsProvider.remove', err);
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, beginMutation, telemetryDispatch, langRef]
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
