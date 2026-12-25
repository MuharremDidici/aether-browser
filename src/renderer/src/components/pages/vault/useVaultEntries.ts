import { useCallback, useMemo, useRef } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultEntrySummary } from '@shared/security-types';
import { useVirtualList, type UseVirtualListResult } from '../../../hooks/useVirtualList';
import { normalizeTimestampMs, normalizeVaultOrigin } from '../../vault/vaultUtils';
import type {
  EntryFormDraft,
  EntryQuickFilter,
  EntrySortOption,
  ShowToastFn,
  TranslateFn,
  VaultView,
} from './vaultTypes';

interface UseVaultEntriesParams {
  api: AetherAPI;
  compact: boolean;
  view: VaultView;
  entries: VaultEntrySummary[];
  search: string;
  quickFilter: EntryQuickFilter;
  sortBy: EntrySortOption;
  selectedTag: string | null;
  issueEntryIds: ReadonlySet<string>;
  selectedEntryId: string | null;
  setSelectedEntryId: React.Dispatch<React.SetStateAction<string | null>>;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  showForm: boolean;
  showFormRef: React.RefObject<boolean>;
  form: EntryFormDraft;
  editIdRef: React.RefObject<string | undefined>;
  setForm: React.Dispatch<React.SetStateAction<EntryFormDraft>>;
  setShowForm: React.Dispatch<React.SetStateAction<boolean>>;
  setConfirmDeleteId: React.Dispatch<React.SetStateAction<string | null>>;
  closeForm: () => void;
  onOpenEntriesView: () => void;
  onOpenNotesView: () => void;
  loadVault: () => Promise<void>;
  invalidateBreachReport: () => void;
  clearRevealedEntry: (id: string) => void;
  copySecret: (text: string, label: string) => Promise<boolean>;
  toggleReveal: (id: string) => Promise<void>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
}

export interface VaultEntrySaveOverrides {
  origin?: string;
  tags?: string[];
}

export interface VaultEntriesController {
  loginEntries?: VaultEntrySummary[];
  noteEntries?: VaultEntrySummary[];
  availableTags?: string[];
  filtered: VaultEntrySummary[];
  selectedEntry: VaultEntrySummary | null;
  useMasterDetail: boolean;
  compactVirtual: UseVirtualListResult<VaultEntrySummary>;
  masterVirtual: UseVirtualListResult<VaultEntrySummary>;
  activeTotpTargets: VaultEntrySummary[];
  openEditForm: (entryId: string) => Promise<void>;
  handleDuplicateEntry?: (entryId: string) => Promise<void>;
  handleToggleFavorite?: (entry: VaultEntrySummary) => Promise<void>;
  handleRotatePassword?: (entryId: string) => Promise<void>;
  handleSaveEntry: (e: React.FormEvent, overrides?: VaultEntrySaveOverrides) => Promise<void>;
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
  view,
  entries,
  search,
  quickFilter,
  sortBy,
  selectedTag,
  issueEntryIds,
  selectedEntryId,
  setSelectedEntryId,
  mountedRef,
  vaultEpochRef,
  showForm,
  showFormRef,
  form,
  editIdRef,
  setForm,
  setShowForm,
  setConfirmDeleteId,
  closeForm,
  onOpenEntriesView,
  onOpenNotesView,
  loadVault,
  invalidateBreachReport,
  clearRevealedEntry,
  copySecret,
  toggleReveal,
  setActionError,
  showToastRef,
  tRef,
}: UseVaultEntriesParams): VaultEntriesController {
  const editReqSeqRef = useRef(0);
  const savingRef = useRef(false);
  const deletingIdRef = useRef<string | null>(null);
  const favBusyRef = useRef<Set<string>>(new Set());

  const loginEntries = useMemo(
    () => entries.filter((e) => e.category !== 'note'),
    [entries]
  );

  const noteEntries = useMemo(
    () => entries.filter((e) => e.category === 'note'),
    [entries]
  );

  const availableTags = useMemo(() => {
    const tagSet = new Set<string>();
    const source = view === 'all' || view === 'favorites' ? entries : loginEntries;
    for (const item of source) {
      for (const tg of item.tags ?? []) {
        const clean = tg.trim();
        if (clean) tagSet.add(clean);
      }
    }
    return Array.from(tagSet).sort((a, b) => a.localeCompare(b));
  }, [entries, loginEntries, view]);

  const openEditForm = useCallback(
    async (entryId: string) => {
      const epoch = vaultEpochRef.current;
      const reqSeq = ++editReqSeqRef.current;
      setActionError('');
      try {
        const full = await api.vault.get(entryId);
        if (
          !full ||
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          editReqSeqRef.current !== reqSeq
        ) {
          return;
        }
        const cat = full.category === 'note' ? 'note' : 'login';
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
          category: cat,
          favorite: Boolean(full.favorite),
          tags: full.tags ?? [],
        });
        setShowForm(true);
        if (cat === 'note') {
          onOpenNotesView();
        } else {
          onOpenEntriesView();
        }
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          editReqSeqRef.current === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.editEntry'));
        }
      }
    },
    [api, mountedRef, onOpenEntriesView, onOpenNotesView, setActionError, setForm, setSelectedEntryId, setShowForm, tRef, vaultEpochRef]
  );

  const handleDuplicateEntry = useCallback(
    async (entryId: string) => {
      const epoch = vaultEpochRef.current;
      const reqSeq = ++editReqSeqRef.current;
      setActionError('');
      try {
        const full = await api.vault.get(entryId);
        if (
          !full ||
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          editReqSeqRef.current !== reqSeq
        ) {
          return;
        }
        const cat = full.category === 'note' ? 'note' : 'login';
        setForm({
          editId: undefined,
          title: `${full.title} (Copy)`,
          origin: full.origin,
          username: full.username,
          password: full.password,
          showFormPassword: false,
          notes: full.notes ?? '',
          totpSecret: full.totpSecret ?? '',
          category: cat,
          favorite: Boolean(full.favorite),
          tags: full.tags ?? [],
        });
        setShowForm(true);
        if (cat === 'note') onOpenNotesView();
        else onOpenEntriesView();
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          editReqSeqRef.current === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.duplicateEntry'));
        }
      }
    },
    [api, mountedRef, onOpenEntriesView, onOpenNotesView, setActionError, setForm, setShowForm, tRef, vaultEpochRef]
  );

  const handleToggleFavorite = useCallback(
    async (entry: VaultEntrySummary) => {
      if (favBusyRef.current.has(entry.id)) return;
      const epoch = vaultEpochRef.current;
      favBusyRef.current.add(entry.id);
      setActionError('');
      try {
        const full = await api.vault.get(entry.id);
        if (!full || !mountedRef.current || vaultEpochRef.current !== epoch) return;
        await api.vault.save({
          id: full.id,
          title: full.title,
          origin: full.origin,
          username: full.username,
          password: full.password,
          notes: full.notes,
          totpSecret: full.totpSecret,
          category: full.category,
          favorite: !full.favorite,
          tags: full.tags,
        });
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        await loadVault();
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : tRef.current('common.actionFailed'));
        }
      } finally {
        favBusyRef.current.delete(entry.id);
      }
    },
    [api, loadVault, mountedRef, setActionError, tRef, vaultEpochRef]
  );

  const handleRotatePassword = useCallback(
    async (entryId: string) => {
      const epoch = vaultEpochRef.current;
      const reqSeq = ++editReqSeqRef.current;
      setActionError('');
      try {
        const full = await api.vault.get(entryId);
        if (
          !full ||
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          editReqSeqRef.current !== reqSeq
        ) {
          return;
        }
        const freshPassword = await api.vault.generatePassword(20, {
          length: 20,
          uppercase: true,
          lowercase: true,
          numbers: true,
          symbols: true,
        });
        if (
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          editReqSeqRef.current !== reqSeq
        ) {
          return;
        }
        setSelectedEntryId(full.id);
        setForm({
          editId: full.id,
          title: full.title,
          origin: full.origin,
          username: full.username,
          password: freshPassword,
          showFormPassword: true,
          notes: full.notes ?? '',
          totpSecret: full.totpSecret ?? '',
          category: full.category === 'note' ? 'note' : 'login',
          favorite: Boolean(full.favorite),
          tags: full.tags ?? [],
        });
        setShowForm(true);
        onOpenEntriesView();
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          editReqSeqRef.current === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.editEntry'));
        }
      }
    },
    [api, mountedRef, onOpenEntriesView, setActionError, setForm, setSelectedEntryId, setShowForm, tRef, vaultEpochRef]
  );

  const handleSaveEntry = useCallback(
    async (e: React.FormEvent, overrides?: VaultEntrySaveOverrides) => {
      e.preventDefault();
      if (savingRef.current) return;
      const epoch = vaultEpochRef.current;
      const t = tRef.current;
      const isNote = form.category === 'note';
      const effectiveOrigin = overrides?.origin ?? form.origin;
      const effectiveTags = overrides?.tags ?? form.tags;

      if (!form.title.trim()) {
        setActionError(t('vault.siteTitle'));
        return;
      }
      if (!isNote) {
        if (!form.username.trim()) {
          setActionError(t('vault.username'));
          return;
        }
        if (!form.password) {
          setActionError(t('vault.password'));
          return;
        }
      }
      const normalizedOrigin = isNote ? '' : normalizeVaultOrigin(effectiveOrigin);
      if (normalizedOrigin === null) {
        setActionError(t('vault.origin'));
        return;
      }
      setActionError('');
      const cleanedTotp = isNote
        ? ''
        : /^otpauth:\/\//i.test(form.totpSecret.trim())
          ? form.totpSecret.trim()
          : form.totpSecret.trim().replace(/\s+/g, '');
      const cleanTags = effectiveTags.map((tg) => tg.trim()).filter(Boolean);
      savingRef.current = true;
      try {
        await api.vault.save({
          id: form.editId,
          title: form.title.trim(),
          origin: normalizedOrigin,
          username: isNote ? '' : form.username.trim(),
          password: isNote ? '' : form.password,
          notes: form.notes.trim() || undefined,
          totpSecret: cleanedTotp || undefined,
          category: isNote ? 'note' : 'login',
          favorite: form.favorite,
          tags: cleanTags.length > 0 ? cleanTags : undefined,
        });
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        invalidateBreachReport();
        closeForm();
        await loadVault();
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          showToastRef.current(t('vault.saveEncrypted'), 'success');
        }
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
        }
      } finally {
        savingRef.current = false;
      }
    },
    [api, closeForm, form, invalidateBreachReport, loadVault, mountedRef, setActionError, showToastRef, tRef, vaultEpochRef]
  );

  const handleDeleteEntry = useCallback(
    async (id: string) => {
      if (deletingIdRef.current === id) return;
      const epoch = vaultEpochRef.current;
      deletingIdRef.current = id;
      setActionError('');
      try {
        await api.vault.delete(id);
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        invalidateBreachReport();
        clearRevealedEntry(id);
        if (showFormRef.current && editIdRef.current === id) {
          closeForm();
        }
        setSelectedEntryId((prev) => (prev === id ? null : prev));
        await loadVault();
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          showToastRef.current(tRef.current('common.delete'), 'info');
        }
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
        }
      } finally {
        if (deletingIdRef.current === id) deletingIdRef.current = null;
      }
    },
    [
      api,
      clearRevealedEntry,
      closeForm,
      editIdRef,
      invalidateBreachReport,
      loadVault,
      mountedRef,
      setActionError,
      setSelectedEntryId,
      showFormRef,
      showToastRef,
      tRef,
      vaultEpochRef,
    ]
  );

  const handleSelectCard = useCallback(
    (id: string) => {
      editReqSeqRef.current += 1;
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

  const baseEntries = useMemo(() => {
    if (view === 'all') return entries;
    if (view === 'favorites') return entries.filter((e) => Boolean(e.favorite));
    return loginEntries;
  }, [entries, loginEntries, view]);

  const filtered = useMemo(() => {
    let list = baseEntries;

    if (quickFilter === 'favorites') {
      list = list.filter((e) => Boolean(e.favorite));
    } else if (quickFilter === '2fa') {
      list = list.filter((e) => Boolean(e.hasTotp));
    } else if (quickFilter === 'issues') {
      list = list.filter((e) => e.category !== 'note' && issueEntryIds.has(e.id));
    }

    if (selectedTag) {
      const target = selectedTag.toLowerCase();
      list = list.filter((e) => (e.tags ?? []).some((tg) => tg.toLowerCase() === target));
    }

    const q = search.trim().toLowerCase();
    if (q) {
      list = list.filter(
        (e) =>
          e.title.toLowerCase().includes(q) ||
          e.origin.toLowerCase().includes(q) ||
          e.username.toLowerCase().includes(q) ||
          (e.notes && e.notes.toLowerCase().includes(q)) ||
          (e.tags && e.tags.some((tg) => tg.toLowerCase().includes(q)))
      );
    }

    const sorted = [...list];
    if (sortBy === 'alpha') {
      sorted.sort((a, b) => a.title.localeCompare(b.title));
    } else if (sortBy === 'updated') {
      sorted.sort((a, b) => normalizeTimestampMs(b.updatedAt) - normalizeTimestampMs(a.updatedAt));
    } else {
      sorted.sort((a, b) => {
        const aUsed = normalizeTimestampMs(a.lastUsedAt ?? a.updatedAt);
        const bUsed = normalizeTimestampMs(b.lastUsedAt ?? b.updatedAt);
        return bUsed - aUsed;
      });
    }
    return sorted;
  }, [baseEntries, issueEntryIds, quickFilter, search, selectedTag, sortBy]);

  const selectedEntry = useMemo(() => {
    if (filtered.length === 0) return null;
    return filtered.find((e) => e.id === selectedEntryId) ?? filtered[0] ?? null;
  }, [filtered, selectedEntryId]);

  const useMasterDetail = !compact && (baseEntries.length > 0 || showForm);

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
    loginEntries,
    noteEntries,
    availableTags,
    filtered,
    selectedEntry,
    useMasterDetail,
    compactVirtual,
    masterVirtual,
    activeTotpTargets,
    openEditForm,
    handleDuplicateEntry,
    handleToggleFavorite,
    handleRotatePassword,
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
