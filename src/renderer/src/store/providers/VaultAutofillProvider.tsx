import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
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
import { getOriginFromUrl } from '../../components/shell/inline-autofill/anchorPosition';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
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
  const bootstrapCoordinator = useBootstrapCoordinator();
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [vaultCards, setVaultCards] = useState<VaultCardSummary[]>([]);
  const [vaultAddresses, setVaultAddresses] = useState<VaultAddress[]>([]);
  const [inlineAutofillPrompt, setInlineAutofillPrompt] = useState<InlineAutofillRequest | null>(
    null
  );
  const inlinePromptRef = useRef<InlineAutofillRequest | null>(null);
  inlinePromptRef.current = inlineAutofillPrompt;
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refreshVaultCardsAndAddresses = useCallback(async () => {
    const reqEpoch = ++epochRef.current;
    try {
      const [cards, addresses] = await Promise.all([
        api.vault.getCards().catch(() => [] as VaultCardSummary[]),
        api.vault.getAddresses().catch(() => [] as VaultAddress[]),
      ]);
      if (mountedRef.current && epochRef.current === reqEpoch) {
        setVaultCards(Array.isArray(cards) ? cards : []);
        setVaultAddresses(Array.isArray(addresses) ? addresses : []);
      }
    } catch {
      // ignore
    }
  }, [api]);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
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
          void refreshVaultCardsAndAddresses();
        }
      }),
    ];

    const loadFallback = () => {
      api.vault
        .getStatus()
        .then((status) => {
          if (active && status?.unlocked && epochRef.current === startEpoch) {
            void refreshVaultCardsAndAddresses();
          }
        })
        .catch(() => {});
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (!active || epochRef.current !== startEpoch) return;
        const bootVaultStatus = snapshot?.bootstrap?.vaultStatus;
        if (bootVaultStatus !== undefined) {
          if (bootVaultStatus.unlocked) {
            void refreshVaultCardsAndAddresses();
          }
          return;
        }
        loadFallback();
      });
    } else {
      loadFallback();
    }

    return () => {
      active = false;
      unsubs.forEach((u) => u());
    };
  }, [api, apiProp, bootstrapCoordinator, refreshVaultCardsAndAddresses]);

  const getVaultCard = useCallback(
    async (id: string): Promise<VaultCard | null> => {
      try {
        return await api.vault.getCard(id);
      } catch {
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
        const list = await api.vault.getCards().catch(() => null);
        if (list && mountedRef.current && epochRef.current === reqEpoch) {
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
    [api, telemetryDispatch, langRef]
  );

  const deleteVaultCard = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteCard(id);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getCards().catch(() => null);
        if (list && mountedRef.current && epochRef.current === reqEpoch) {
          setVaultCards(list);
        }
        return ok;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const saveVaultAddress = useCallback(
    async (address: VaultAddressInput): Promise<VaultAddress | null> => {
      try {
        const saved = await api.vault.saveAddress(address);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getAddresses().catch(() => null);
        if (list && mountedRef.current && epochRef.current === reqEpoch) {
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
    [api, telemetryDispatch, langRef]
  );

  const deleteVaultAddress = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteAddress(id);
        const reqEpoch = ++epochRef.current;
        const list = await api.vault.getAddresses().catch(() => null);
        if (list && mountedRef.current && epochRef.current === reqEpoch) {
          setVaultAddresses(list);
        }
        return ok;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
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
      } catch {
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
