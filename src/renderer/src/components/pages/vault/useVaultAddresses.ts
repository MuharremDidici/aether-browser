import { useCallback, useMemo, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultAddress, VaultAddressInput } from '@shared/security-types';
import type { VaultAutofillContextValue } from '../../../store/types';
import type { ShowToastFn, TranslateFn } from './vaultTypes';

interface UseVaultAddressesParams {
  api: AetherAPI;
  vaultAutofillRef: React.RefObject<VaultAutofillContextValue | null>;
  vaultAddresses: VaultAddress[];
  search: string;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  refreshCardsAndAddresses: () => Promise<void>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
  onOpenAddressesView: () => void;
}

export interface VaultAddressesController {
  vaultAddresses: VaultAddress[];
  filteredAddresses: VaultAddress[];
  confirmDeleteAddressId: string | null;
  setConfirmDeleteAddressId: (id: string | null) => void;
  showAddressForm: boolean;
  addressEditId: string | undefined;
  addrLabel: string;
  setAddrLabel: (v: string) => void;
  addrFullName: string;
  setAddrFullName: (v: string) => void;
  addrEmail: string;
  setAddrEmail: (v: string) => void;
  addrPhone: string;
  setAddrPhone: (v: string) => void;
  addrLine1: string;
  setAddrLine1: (v: string) => void;
  addrLine2: string;
  setAddrLine2: (v: string) => void;
  addrCity: string;
  setAddrCity: (v: string) => void;
  addrState: string;
  setAddrState: (v: string) => void;
  addrPostal: string;
  setAddrPostal: (v: string) => void;
  addrCountry: string;
  setAddrCountry: (v: string) => void;
  openNewAddressForm: () => void;
  openEditAddressForm: (addr: VaultAddress) => void;
  closeAddressForm: () => void;
  handleSaveAddress: (e: React.FormEvent) => Promise<void>;
  handleDeleteAddress: (id: string) => Promise<void>;
  resetAddressesState: () => void;
}

export function useVaultAddresses({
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
}: UseVaultAddressesParams): VaultAddressesController {
  const savingAddressRef = useRef(false);
  const [confirmDeleteAddressId, setConfirmDeleteAddressId] = useState<string | null>(null);
  const [showAddressForm, setShowAddressForm] = useState(false);
  const [addressEditId, setAddressEditId] = useState<string | undefined>(undefined);
  const [addrLabel, setAddrLabel] = useState('');
  const [addrFullName, setAddrFullName] = useState('');
  const [addrEmail, setAddrEmail] = useState('');
  const [addrPhone, setAddrPhone] = useState('');
  const [addrLine1, setAddrLine1] = useState('');
  const [addrLine2, setAddrLine2] = useState('');
  const [addrCity, setAddrCity] = useState('');
  const [addrState, setAddrState] = useState('');
  const [addrPostal, setAddrPostal] = useState('');
  const [addrCountry, setAddrCountry] = useState('');

  const closeAddressForm = useCallback(() => {
    setShowAddressForm(false);
    setAddressEditId(undefined);
    setAddrLabel('');
    setAddrFullName('');
    setAddrEmail('');
    setAddrPhone('');
    setAddrLine1('');
    setAddrLine2('');
    setAddrCity('');
    setAddrState('');
    setAddrPostal('');
    setAddrCountry('');
  }, []);

  const resetAddressesState = useCallback(() => {
    setConfirmDeleteAddressId(null);
    closeAddressForm();
  }, [closeAddressForm]);

  const openNewAddressForm = useCallback(() => {
    setActionError('');
    closeAddressForm();
    setShowAddressForm(true);
    onOpenAddressesView();
  }, [closeAddressForm, onOpenAddressesView, setActionError]);

  const openEditAddressForm = useCallback(
    (addr: VaultAddress) => {
      setActionError('');
      setAddressEditId(addr.id);
      setAddrLabel(addr.label);
      setAddrFullName(addr.fullName);
      setAddrEmail(addr.email);
      setAddrPhone(addr.phone);
      setAddrLine1(addr.line1);
      setAddrLine2(addr.line2);
      setAddrCity(addr.city);
      setAddrState(addr.state);
      setAddrPostal(addr.postalCode);
      setAddrCountry(addr.country);
      setShowAddressForm(true);
      onOpenAddressesView();
    },
    [onOpenAddressesView, setActionError]
  );

  const handleSaveAddress = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      if (savingAddressRef.current) return;
      const epoch = vaultEpochRef.current;
      const t = tRef.current;
      if (!addrFullName.trim() && !addrLine1.trim() && !addrLabel.trim()) {
        setActionError(t('vault.addressFullName'));
        return;
      }
      setActionError('');
      const payload: VaultAddressInput = {
        ...(addressEditId ? { id: addressEditId } : {}),
        label: addrLabel.trim() || addrFullName.trim() || addrLine1.trim(),
        fullName: addrFullName.trim(),
        email: addrEmail.trim(),
        phone: addrPhone.trim(),
        line1: addrLine1.trim(),
        line2: addrLine2.trim(),
        city: addrCity.trim(),
        state: addrState.trim(),
        postalCode: addrPostal.trim(),
        country: addrCountry.trim(),
      };
      savingAddressRef.current = true;
      try {
        const ctx = vaultAutofillRef.current;
        let saved: VaultAddress | null = null;
        if (ctx) {
          saved = await ctx.saveVaultAddress(payload);
        } else if (typeof api.vault.saveAddress === 'function') {
          saved = await api.vault.saveAddress(payload);
          if (mountedRef.current && vaultEpochRef.current === epoch) {
            await refreshCardsAndAddresses();
          }
        }
        if (!saved || !mountedRef.current || vaultEpochRef.current !== epoch) return;
        closeAddressForm();
        showToastRef.current(t('vault.addressSavedToast'), 'success');
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
        }
      } finally {
        savingAddressRef.current = false;
      }
    },
    [
      addrCity,
      addrCountry,
      addrEmail,
      addrFullName,
      addrLabel,
      addrLine1,
      addrLine2,
      addrPhone,
      addrPostal,
      addrState,
      addressEditId,
      api,
      closeAddressForm,
      mountedRef,
      refreshCardsAndAddresses,
      setActionError,
      showToastRef,
      tRef,
      vaultAutofillRef,
      vaultEpochRef,
    ]
  );

  const handleDeleteAddress = useCallback(
    async (id: string) => {
      if (savingAddressRef.current) return;
      const epoch = vaultEpochRef.current;
      setActionError('');
      savingAddressRef.current = true;
      try {
        const ctx = vaultAutofillRef.current;
        const ok = ctx
          ? await ctx.deleteVaultAddress(id)
          : typeof api.vault.deleteAddress === 'function'
            ? await api.vault.deleteAddress(id)
            : false;
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        if (!ctx && ok) {
          await refreshCardsAndAddresses();
          if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        }
        if (ok) {
          if (addressEditId === id) {
            closeAddressForm();
          }
          showToastRef.current(tRef.current('vault.addressDeletedToast'), 'info');
        }
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
        }
      } finally {
        savingAddressRef.current = false;
      }
    },
    [api, addressEditId, closeAddressForm, mountedRef, refreshCardsAndAddresses, setActionError, showToastRef, tRef, vaultAutofillRef, vaultEpochRef]
  );

  const filteredAddresses = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return vaultAddresses;
    return vaultAddresses.filter(
      (a) =>
        a.label.toLowerCase().includes(q) ||
        a.fullName.toLowerCase().includes(q) ||
        a.email.toLowerCase().includes(q) ||
        a.line1.toLowerCase().includes(q) ||
        a.city.toLowerCase().includes(q) ||
        a.country.toLowerCase().includes(q)
    );
  }, [vaultAddresses, search]);

  return {
    vaultAddresses,
    filteredAddresses,
    confirmDeleteAddressId,
    setConfirmDeleteAddressId,
    showAddressForm,
    addressEditId,
    addrLabel,
    setAddrLabel,
    addrFullName,
    setAddrFullName,
    addrEmail,
    setAddrEmail,
    addrPhone,
    setAddrPhone,
    addrLine1,
    setAddrLine1,
    addrLine2,
    setAddrLine2,
    addrCity,
    setAddrCity,
    addrState,
    setAddrState,
    addrPostal,
    setAddrPostal,
    addrCountry,
    setAddrCountry,
    openNewAddressForm,
    openEditAddressForm,
    closeAddressForm,
    handleSaveAddress,
    handleDeleteAddress,
    resetAddressesState,
  };
}
