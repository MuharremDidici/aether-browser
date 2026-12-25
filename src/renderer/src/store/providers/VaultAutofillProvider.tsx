import React, { useCallback, useContext, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  VaultAddress,
  VaultAddressInput,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
} from '@shared/security-types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { getOriginFromUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { useDeferredBootstrap } from './useDeferredBootstrap';
import {
  SettingsDispatchContext,
  TelemetryDispatchContext,
  VaultAutofillContext,
  useApi,
} from '../contexts';
import type { VaultAutofillContextValue } from '../types';

export const VaultAutofillProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [vaultCards, setVaultCards] = useState<VaultCardSummary[]>([]);
  const [vaultAddresses, setVaultAddresses] = useState<VaultAddress[]>([]);
  const [inlineAutofillPrompt, setInlineAutofillPrompt] = useState<InlineAutofillRequest | null>(
    null
  );
  const inlinePromptRef = useRef<InlineAutofillRequest | null>(inlineAutofillPrompt);
  useLayoutEffect(() => {
    inlinePromptRef.current = inlineAutofillPrompt;
  }, [inlineAutofillPrompt]);

  const epochRef = useRef(0);
  const refreshRef = useRef<() => Promise<void>>(async () => {});

  const bootMountedRef = useDeferredBootstrap({
    api,
    hasExplicitApiProp: Boolean(apiProp),
    subscribe: () => {
      const unsubs = [
        api.on.vaultCardsUpdated((cards) => {
          epochRef.current += 1;
          setVaultCards(Array.isArray(cards) ? cards : []);
        }),
        api.on.vaultAddressesUpdated((addresses) => {
          epochRef.current += 1;
          setVaultAddresses(Array.isArray(addresses) ? addresses : []);
        }),
        api.on.inlineAutofillRequested((req) => {
          if (!req) {
            setInlineAutofillPrompt(null);
            return;
          }
          setInlineAutofillPrompt(
            req.protectionMode !== undefined
              ? { ...req, protectionMode: req.protectionMode }
              : { ...req }
          );
        }),
        api.on.dismissOverlays(() => {
          setInlineAutofillPrompt(null);
        }),
        api.on.tabsUpdated(({ tabs, activeTabId }) => {
          const prompt = inlinePromptRef.current;
          if (!prompt) return;
          if (activeTabId && prompt.tabId && activeTabId !== prompt.tabId) {
            setInlineAutofillPrompt(null);
            return;
          }
          if (prompt.tabId && Array.isArray(tabs)) {
            const promptTab = tabs.find((tb) => tb.id === prompt.tabId);
            if (!promptTab) {
              setInlineAutofillPrompt(null);
              return;
            }
            const promptOrigin = getOriginFromUrl(prompt.origin);
            const tabOrigin = getOriginFromUrl(promptTab.url);
            if (promptOrigin && tabOrigin !== promptOrigin) {
              setInlineAutofillPrompt(null);
            }
          }
        }),
        api.on.vaultStatus((status) => {
          if (!status?.unlocked) {
            epochRef.current += 1;
            setVaultCards([]);
            setVaultAddresses([]);
            setInlineAutofillPrompt(null);
          } else {
            void refreshRef.current();
          }
        }),
      ];
      return () => unsubs.forEach((u) => u());
    },
    canHydrate: () => epochRef.current === 0,
    hydrateFromSnapshot: (snapshot) => {
      const bootVaultStatus = snapshot?.bootstrap?.vaultStatus;
      if (bootVaultStatus === undefined) return false;
      if (bootVaultStatus.unlocked) {
        void refreshRef.current();
      }
      return true;
    },
    loadFallback: () => {
      const startEpoch = epochRef.current;
      api.vault
        .getStatus()
        .then((status) => {
          if (bootMountedRef.current && status?.unlocked && epochRef.current === startEpoch) {
            void refreshRef.current();
          }
        })
        .catch((err) => {
          logIgnoredError('VaultAutofillProvider.loadFallback', err);
        });
    },
  });

  const refreshVaultCardsAndAddresses = useCallback(async () => {
    const reqEpoch = ++epochRef.current;
    try {
      const [cards, addresses] = await Promise.all([
        api.vault.getCards().catch((err) => {
          logIgnoredError('VaultAutofillProvider.getCards', err);
          return null;
        }),
        api.vault.getAddresses().catch((err) => {
          logIgnoredError('VaultAutofillProvider.getAddresses', err);
          return null;
        }),
      ]);
      if (bootMountedRef.current && epochRef.current === reqEpoch) {
        if (Array.isArray(cards)) {
          setVaultCards(cards);
        }
        if (Array.isArray(addresses)) {
          setVaultAddresses(addresses);
        }
      }
    } catch (err) {
      logIgnoredError('VaultAutofillProvider.refreshAll', err);
    }
  }, [api, bootMountedRef]);

  useLayoutEffect(() => {
    refreshRef.current = refreshVaultCardsAndAddresses;
  }, [refreshVaultCardsAndAddresses]);

  const getVaultCard = useCallback(
    async (id: string): Promise<VaultCard | null> => {
      try {
        return await api.vault.getCard(id);
      } catch (err) {
        logIgnoredError('VaultAutofillProvider.getCard', err);
        return null;
      }
    },
    [api]
  );

  const saveVaultCard = useCallback(
    async (card: VaultCardInput): Promise<VaultCardSummary | null> => {
      try {
        const saved = await api.vault.saveCard(card);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getCards().catch((err) => {
          logIgnoredError('VaultAutofillProvider.saveCard.refresh', err);
          return null;
        });
        if (list && bootMountedRef.current && epochRef.current === reqEpoch) {
          setVaultCards(list);
        }
        return saved;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, bootMountedRef, telemetryDispatch, langRef]
  );

  const deleteVaultCard = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteCard(id);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getCards().catch((err) => {
          logIgnoredError('VaultAutofillProvider.deleteCard.refresh', err);
          return null;
        });
        if (list && bootMountedRef.current && epochRef.current === reqEpoch) {
          setVaultCards(list);
        }
        return ok;
      } catch (err) {
        logIgnoredError('VaultAutofillProvider.deleteCard', err);
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, bootMountedRef, telemetryDispatch, langRef]
  );

  const saveVaultAddress = useCallback(
    async (address: VaultAddressInput): Promise<VaultAddress | null> => {
      try {
        const saved = await api.vault.saveAddress(address);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getAddresses().catch((err) => {
          logIgnoredError('VaultAutofillProvider.saveAddress.refresh', err);
          return null;
        });
        if (list && bootMountedRef.current && epochRef.current === reqEpoch) {
          setVaultAddresses(list);
        }
        return saved;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, bootMountedRef, telemetryDispatch, langRef]
  );

  const deleteVaultAddress = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteAddress(id);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getAddresses().catch((err) => {
          logIgnoredError('VaultAutofillProvider.deleteAddress.refresh', err);
          return null;
        });
        if (list && bootMountedRef.current && epochRef.current === reqEpoch) {
          setVaultAddresses(list);
        }
        return ok;
      } catch (err) {
        logIgnoredError('VaultAutofillProvider.deleteAddress', err);
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, bootMountedRef, telemetryDispatch, langRef]
  );

  const triggerInlineAutofill = useCallback(
    async (params: {
      tabId?: string;
      kind: InlineAutofillKind;
      itemId?: string;
    }): Promise<InlineAutofillResult> => {
      try {
        const res = await api.vault.autofillInline(params);
        if (res.ok) {
          setInlineAutofillPrompt(null);
        }
        return res;
      } catch (err) {
        logIgnoredError('VaultAutofillProvider.triggerInlineAutofill', err);
        return { ok: false, reason: 'ipc-error' };
      }
    },
    [api]
  );

  const dismissInlineAutofillPrompt = useCallback(() => {
    setInlineAutofillPrompt(null);
  }, []);

  const value = useMemo<VaultAutofillContextValue>(
    () => ({
      vaultCards,
      vaultAddresses,
      inlineAutofillPrompt,
      refreshVaultCardsAndAddresses,
      getVaultCard,
      saveVaultCard,
      deleteVaultCard,
      saveVaultAddress,
      deleteVaultAddress,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    }),
    [
      vaultCards,
      vaultAddresses,
      inlineAutofillPrompt,
      refreshVaultCardsAndAddresses,
      getVaultCard,
      saveVaultCard,
      deleteVaultCard,
      saveVaultAddress,
      deleteVaultAddress,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    ]
  );

  return <VaultAutofillContext.Provider value={value}>{children}</VaultAutofillContext.Provider>;
};
