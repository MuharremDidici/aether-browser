import React, { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  ForgetfulDomainToggleResult,
  PermissionDecision,
  PermissionPromptPayload,
} from '@shared/security-types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import {
  PermissionPromptContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  useApi,
} from '../contexts';
import { useDeferredBootstrap } from './useDeferredBootstrap';

import type { PermissionPromptContextValue } from '../types';

export const PermissionPromptProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [queue, setQueue] = useState<PermissionPromptPayload[]>([]);
  const queueRef = useRef<PermissionPromptPayload[]>(queue);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    queueRef.current = queue;
  }, [queue]);

  useDeferredBootstrap({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    subscribe: () =>
      api.on.permissionPrompt((payload) => {
        if (!payload?.requestId) return;
        setQueue((prev) => {
          if (prev.some((p) => p.requestId === payload.requestId)) return prev;
          return [...prev, payload];
        });
      }),
  });

  const respondPermissionPrompt = useCallback(
    async (decision: PermissionDecision, remember = false) => {
      const prompt = queueRef.current[0];
      if (!prompt) return;
      queueRef.current = queueRef.current.slice(1);
      setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
      try {
        await api.security.respondPermissionPrompt({
          requestId: prompt.requestId,
          origin: prompt.origin,
          permission: prompt.permission,
          decision,
          remember,
        });
      } catch (err) {
        console.warn('[useBrowserStore] Failed to respond to permission prompt:', err);
        queueRef.current = [
          prompt,
          ...queueRef.current.filter((p) => p.requestId !== prompt.requestId),
        ];
        if (mountedRef.current) {
          setQueue((prev) => [prompt, ...prev.filter((p) => p.requestId !== prompt.requestId)]);
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'common.actionFailed'),
            'error'
          );
        }
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const dismissPermissionPrompt = useCallback(() => {
    const prompt = queueRef.current[0];
    if (!prompt) return;
    queueRef.current = queueRef.current.slice(1);
    setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
    api.security
      .respondPermissionPrompt({
        requestId: prompt.requestId,
        origin: prompt.origin,
        permission: prompt.permission,
        decision: 'deny',
        remember: false,
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to dismiss permission prompt:', err);
        queueRef.current = [
          prompt,
          ...queueRef.current.filter((p) => p.requestId !== prompt.requestId),
        ];
        if (mountedRef.current) {
          setQueue((prev) => [prompt, ...prev.filter((p) => p.requestId !== prompt.requestId)]);
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'common.actionFailed'),
            'error'
          );
        }
      });
  }, [api, telemetryDispatch, langRef]);

  const toggleForgetfulDomain = useCallback(
    async (domain: string): Promise<ForgetfulDomainToggleResult> => {
      const res = await api.security.toggleForgetfulDomain(domain);
      if (settingsDispatch) {
        settingsDispatch.setSettings((prev) => ({
          ...prev,
          shield: {
            ...prev.shield,
            forgetfulDomains: res.forgetfulDomains,
          },
        }));
      }
      return res;
    },
    [api, settingsDispatch]
  );

  const currentPrompt = queue[0] ?? null;
  const pendingCount = queue.length;

  const value = useMemo<PermissionPromptContextValue>(
    () => ({
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    }),
    [
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    ]
  );

  return (
    <PermissionPromptContext.Provider value={value}>
      {children}
    </PermissionPromptContext.Provider>
  );
};
