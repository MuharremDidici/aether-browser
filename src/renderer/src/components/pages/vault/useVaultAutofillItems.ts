import { useCallback, useContext, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultAddress, VaultCardSummary } from '@shared/security-types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { VaultAutofillContext } from '../../../store/useBrowserStore';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { useVaultAddresses, type VaultAddressesController } from './useVaultAddresses';
import { useVaultCards, type VaultCardsController } from './useVaultCards';
import type { ShowToastFn, TranslateFn } from './vaultTypes';

interface UseVaultAutofillItemsParams {
  api: AetherAPI;
  search: string;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
  onOpenCardsView: () => void;
  onOpenAddressesView: () => void;
}

export interface VaultAutofillItemsController {
  cards: VaultCardsController;
  addresses: VaultAddressesController;
  refreshCardsAndAddresses: () => Promise<void>;
  resetAutofillItems: () => void;
}

export function useVaultAutofillItems({
  api,
  search,
  mountedRef,
  vaultEpochRef,
  setActionError,
  showToastRef,
  tRef,
  onOpenCardsView,
  onOpenAddressesView,
}: UseVaultAutofillItemsParams): VaultAutofillItemsController {
  const vaultAutofillCtx = useContext(VaultAutofillContext);
  const vaultAutofillRef = useLatestRef(vaultAutofillCtx);

  const [fallbackCards, setFallbackCards] = useState<VaultCardSummary[]>([]);
  const [fallbackAddresses, setFallbackAddresses] = useState<VaultAddress[]>([]);
  const vaultCards = vaultAutofillCtx ? vaultAutofillCtx.vaultCards : fallbackCards;
  const vaultAddresses = vaultAutofillCtx ? vaultAutofillCtx.vaultAddresses : fallbackAddresses;

  const refreshCardsAndAddresses = useCallback(async () => {
    const epoch = vaultEpochRef.current;
    const ctx = vaultAutofillRef.current;
    if (ctx) {
      await ctx.refreshVaultCardsAndAddresses();
      return;
    }
    try {
      const [cardsList, addressesList] = await Promise.all([
        typeof api.vault.getCards === 'function'
          ? api.vault.getCards().catch((err) => {
              logIgnoredError('useVaultAutofillItems.getCards', err);
              return [] as VaultCardSummary[];
            })
          : Promise.resolve([] as VaultCardSummary[]),
        typeof api.vault.getAddresses === 'function'
          ? api.vault.getAddresses().catch((err) => {
              logIgnoredError('useVaultAutofillItems.getAddresses', err);
              return [] as VaultAddress[];
            })
          : Promise.resolve([] as VaultAddress[]),
      ]);
      if (mountedRef.current && vaultEpochRef.current === epoch) {
        setFallbackCards(Array.isArray(cardsList) ? cardsList : []);
        setFallbackAddresses(Array.isArray(addressesList) ? addressesList : []);
      }
    } catch (err) {
      logIgnoredError('useVaultAutofillItems.refresh', err);
    }
  }, [api, mountedRef, vaultAutofillRef, vaultEpochRef]);

  const cards = useVaultCards({
    api,
    vaultAutofillRef,
    vaultCards,
    search,
    mountedRef,
    vaultEpochRef,
    refreshCardsAndAddresses,
    setActionError,
    showToastRef,
    tRef,
    onOpenCardsView,
  });

  const addresses = useVaultAddresses({
    api,
    vaultAutofillRef,
    vaultAddresses,
    search,
    mountedRef,
    vaultEpochRef,
    refreshCardsAndAddresses,
    setActionError,
    showToastRef,
    tRef,
    onOpenAddressesView,
  });

  const resetAutofillItems = useCallback(() => {
    setFallbackCards([]);
    setFallbackAddresses([]);
    cards.resetCardsState();
    addresses.resetAddressesState();
  }, [addresses.resetAddressesState, cards.resetCardsState]);

  return {
    cards,
    addresses,
    refreshCardsAndAddresses,
    resetAutofillItems,
  };
}
