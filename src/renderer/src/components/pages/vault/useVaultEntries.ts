import { useCallback, useMemo } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultEntrySummary } from '@shared/security-types';
import { useVirtualList, type UseVirtualListResult } from '../../../hooks/useVirtualList';
import { normalizeVaultOrigin } from '../../vault/vaultUtils';
import type { EntryFormDraft, ShowToastFn, TranslateFn } from './vaultTypes';

export interface UseVaultEntriesParams {
  api: AetherAPI;
  compact: boolean;
  entries: VaultEntrySummary[];
  search: string;
  selectedEntryId: string | null;
  setSelectedEntryId: React.Dispatch<React.SetStateAction<string | null>>;
  showForm: boolean;
  showFormRef: React.RefObject<boolean>;
  form: EntryFormDraft;
  editIdRef: React.RefObject<string | undefined>;
  setForm: React.Dispatch<React.SetStateAction<EntryFormDraft>>;
  setShowForm: React.Dispatch<React.SetStateAction<boolean>>;
  setConfirmDeleteId: React.Dispatch<React.SetStateAction<string | null>>;
  closeForm: () => void;
  onOpenEntriesView: () => void;
  loadVault: () => Promise<void>;
  invalidateBreachReport: () => void;
  clearRevealedEntry: (id: string) => void;
  copySecret: (text: string, label: string) => Promise<boolean>;
  toggleReveal: (id: string) => Promise<void>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
}

export interface VaultEntriesController {
  filtered: VaultEntrySummary[];
  selectedEntry: VaultEntrySummary | null;
  useMasterDetail: boolean;
  compactVirtual: UseVirtualListResult<VaultEntrySummary>;
  masterVirtual: UseVirtualListResult<VaultEntrySummary>;
  activeTotpTargets: VaultEntrySummary[];
  openEditForm: (entryId: string) => Promise<void>;
  handleSaveEntry: (e: React.FormEvent) => Promise<void>;
  handleDeleteEntry: (id: string) => Promise<void>;
  handleSelectCard: (id: string) => void;
  handleCopyCardUsername: (username: string) => Promise<boolean>;
  handleCopyCardTotp: (code: string) => Promise<boolean>;
  handleEditCard: (id: string) => void;
  handleToggleRevealCard: (id: string) => void;
  handleRequestDeleteCard: (id: string) => void;
  handleConfirmDeleteCard: (id: string) => Promise<void>;
  handleCancelDeleteCard: () => void;
}

export function useVaultEntries({
  api,
  compact,
  entries,
  search,
  selectedEntryId,
  setSelectedEntryId,
  showForm,
  showFormRef,
  form,
  editIdRef,
  setForm,
  setShowForm,
  setConfirmDeleteId,
  closeForm,
  onOpenEntriesView,
  loadVault,
  invalidateBreachReport,
  clearRevealedEntry,
  copySecret,
  toggleReveal,
  setActionError,
  showToastRef,
  tRef,
}: UseVaultEntriesParams): VaultEntriesController {
  const openEditForm = useCallback(
    async (entryId: string) => {
      setActionError('');
      try {
        const full = await api.vault.get(entryId);
        if (!full) return;
        setSelectedEntryId(full.id);
        setForm({
          editId: full.id,
          title: full.title,
          origin: full.origin,
          username: full.username,
          password: full.password,
          showFormPassword: false,
          notes: full.notes ?? '',
          totpSecret: full.totpSecret ?? '',
        });
        setShowForm(true);
        onOpenEntriesView();
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.editEntry'));
      }
    },
    [api, onOpenEntriesView, setActionError, setForm, setSelectedEntryId, setShowForm, tRef]
  );

  const handleSaveEntry = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      const t = tRef.current;
      if (!form.title.trim()) {
        setActionError(t('vault.siteTitle'));
        return;
      }
      if (!form.username.trim()) {
        setActionError(t('vault.username'));
        return;
      }
      if (!form.password) {
        setActionError(t('vault.password'));
        return;
      }
      const normalizedOrigin = normalizeVaultOrigin(form.origin);
      if (normalizedOrigin === null) {
        setActionError(t('vault.origin'));
        return;
      }
      setActionError('');
      const cleanedTotp = /^otpauth:\/\//i.test(form.totpSecret.trim())
        ? form.totpSecret.trim()
        : form.totpSecret.trim().replace(/\s+/g, '');
      try {
        await api.vault.save({
          id: form.editId,
          title: form.title.trim(),
          origin: normalizedOrigin,
          username: form.username.trim(),
          password: form.password,
          notes: form.notes.trim() || undefined,
          totpSecret: cleanedTotp || undefined,
        });
        invalidateBreachReport();
        closeForm();
        await loadVault();
        showToastRef.current(t('vault.saveEncrypted'), 'success');
      } catch (err) {
        setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
      }
    },
    [api, closeForm, form, invalidateBreachReport, loadVault, setActionError, showToastRef, tRef]
  );

  const handleDeleteEntry = useCallback(
    async (id: string) => {
      setActionError('');
      try {
        await api.vault.delete(id);
        invalidateBreachReport();
        clearRevealedEntry(id);
        if (showFormRef.current && editIdRef.current === id) {
          closeForm();
        }
        setSelectedEntryId((prev) => (prev === id ? null : prev));
        await loadVault();
        showToastRef.current(tRef.current('common.delete'), 'info');
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
      }
    },
    [
      api,
      clearRevealedEntry,
      closeForm,
      editIdRef,
      invalidateBreachReport,
      loadVault,
      setActionError,
      setSelectedEntryId,
      showFormRef,
      showToastRef,
      tRef,
    ]
  );

  const handleSelectCard = useCallback(
    (id: string) => {
      closeForm();
      setSelectedEntryId(id);
    },
    [closeForm, setSelectedEntryId]
  );

  const handleCopyCardUsername = useCallback(
    (uname: string) => copySecret(uname, tRef.current('vault.userBtn')),
    [copySecret, tRef]
  );

  const handleCopyCardTotp = useCallback(
    (code: string) => copySecret(code, tRef.current('vault.totpCode')),
    [copySecret, tRef]
  );

  const handleEditCard = useCallback(
    (id: string) => {
      void openEditForm(id);
    },
    [openEditForm]
  );

  const handleToggleRevealCard = useCallback(
    (id: string) => {
      void toggleReveal(id);
    },
    [toggleReveal]
  );

  const handleRequestDeleteCard = useCallback(
    (id: string) => {
      setConfirmDeleteId(id);
    },
    [setConfirmDeleteId]
  );

  const handleConfirmDeleteCard = useCallback(
    async (id: string) => {
      setConfirmDeleteId(null);
      await handleDeleteEntry(id);
    },
    [handleDeleteEntry, setConfirmDeleteId]
  );

  const handleCancelDeleteCard = useCallback(() => {
    setConfirmDeleteId(null);
  }, [setConfirmDeleteId]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter(
      (e) =>
        e.title.toLowerCase().includes(q) ||
        e.origin.toLowerCase().includes(q) ||
        e.username.toLowerCase().includes(q) ||
        (e.notes && e.notes.toLowerCase().includes(q))
    );
  }, [entries, search]);

  const selectedEntry = useMemo(() => {
    if (filtered.length === 0) return null;
    return filtered.find((e) => e.id === selectedEntryId) ?? filtered[0] ?? null;
  }, [filtered, selectedEntryId]);

  const useMasterDetail = !compact && (entries.length > 0 || showForm);

  const compactVirtual = useVirtualList<VaultEntrySummary>({
    items: filtered,
    itemHeight: 112,
    overscan: 4,
  });

  const masterVirtual = useVirtualList<VaultEntrySummary>({
    items: filtered,
    itemHeight: 68,
    overscan: 4,
  });

  const activeTotpTargets = useMemo(() => {
    const base = useMasterDetail
      ? masterVirtual.visibleItems.map((v) => v.item)
      : compactVirtual.visibleItems.map((v) => v.item);
    if (selectedEntry && selectedEntry.hasTotp && !base.some((e) => e.id === selectedEntry.id)) {
      return [...base, selectedEntry];
    }
    return base;
  }, [useMasterDetail, masterVirtual.visibleItems, compactVirtual.visibleItems, selectedEntry]);

  return {
    filtered,
    selectedEntry,
    useMasterDetail,
    compactVirtual,
    masterVirtual,
    activeTotpTargets,
    openEditForm,
    handleSaveEntry,
    handleDeleteEntry,
    handleSelectCard,
    handleCopyCardUsername,
    handleCopyCardTotp,
    handleEditCard,
    handleToggleRevealCard,
    handleRequestDeleteCard,
    handleConfirmDeleteCard,
    handleCancelDeleteCard,
  };
}
