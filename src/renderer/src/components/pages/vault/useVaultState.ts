import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  VaultEntrySummary,
  VaultHelloStatus,
  VaultStatus,
} from '@shared/security-types';
import { flushClipboardAutoClear } from '../../../utils/clipboard';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { normalizeTimestampMs } from '../../vault/vaultUtils';
import { useVaultAuth, type VaultAuthController } from './useVaultAuth';
import {
  useVaultAutofillItems,
  type VaultAutofillItemsController,
} from './useVaultAutofillItems';
import { useVaultEntries, type VaultEntriesController } from './useVaultEntries';
import { useVaultHealth, type VaultHealthController } from './useVaultHealth';
import { useVaultSecrets, type VaultSecretsController } from './useVaultSecrets';
import type {
  EntryFormDraft,
  EntryQuickFilter,
  EntrySortOption,
  ShowToastFn,
  TranslateFn,
  VaultView,
} from './vaultTypes';
import { EMPTY_ENTRY_FORM } from './vaultTypes';

interface UseVaultStateParams {
  api: AetherAPI;
  compact: boolean;
  view: VaultView;
  mountedRef: React.RefObject<boolean>;
  showToast: ShowToastFn;
  t: TranslateFn;
  showForm: boolean;
  showFormRef: React.RefObject<boolean>;
  form: EntryFormDraft;
  editIdRef: React.RefObject<string | undefined>;
  setForm: React.Dispatch<React.SetStateAction<EntryFormDraft>>;
  setShowForm: React.Dispatch<React.SetStateAction<boolean>>;
  closeForm: () => void;
  setView: React.Dispatch<React.SetStateAction<VaultView>>;
  settingsAutoLockMinutes: number | undefined;
  setAutoLockMinutes: React.Dispatch<React.SetStateAction<number>>;
  refreshTotpCodes: (list: VaultEntrySummary[]) => Promise<void>;
  pruneTotpForEntries: (list: VaultEntrySummary[]) => void;
  clearTotpState: () => void;
  shouldFetchTotpOnLoad: () => boolean;
}

interface VaultStateController {
  status: VaultStatus | null;
  setStatus: React.Dispatch<React.SetStateAction<VaultStatus | null>>;
  helloStatus: VaultHelloStatus | null;
  setHelloStatus: React.Dispatch<React.SetStateAction<VaultHelloStatus | null>>;
  error: string;
  setError: React.Dispatch<React.SetStateAction<string>>;
  actionError: string;
  setActionError: React.Dispatch<React.SetStateAction<string>>;
  entries: VaultEntrySummary[];
  lockoutSecs: number;
  confirmDeleteId: string | null;
  setConfirmDeleteId: React.Dispatch<React.SetStateAction<string | null>>;
  search: string;
  setSearch: React.Dispatch<React.SetStateAction<string>>;
  quickFilter: EntryQuickFilter;
  setQuickFilter: React.Dispatch<React.SetStateAction<EntryQuickFilter>>;
  sortBy: EntrySortOption;
  setSortBy: React.Dispatch<React.SetStateAction<EntrySortOption>>;
  selectedTag: string | null;
  setSelectedTag: React.Dispatch<React.SetStateAction<string | null>>;
  clearSearch: () => void;
  changeMasterOpen: boolean;
  setChangeMasterOpen: React.Dispatch<React.SetStateAction<boolean>>;
  importExportOpen: boolean;
  setImportExportOpen: React.Dispatch<React.SetStateAction<boolean>>;
  healthSeverityMap: Record<string, 'none' | 'warning' | 'critical'>;
  healthIssuesMap: Record<string, Array<'weak' | 'short' | 'reused' | 'old'>>;
  autofill: VaultAutofillItemsController;
  secrets: VaultSecretsController;
  healthState: VaultHealthController;
  auth: VaultAuthController;
  entriesCtrl: VaultEntriesController;
  openNewForm: () => void;
  openNewNoteForm: () => void;
  loadVault: () => Promise<void>;
  handleModeSwitched: (nextStatus: VaultStatus | undefined, recoveryKey?: string) => Promise<void>;
  applyVaultStatusEvent: (nextStatus: VaultStatus) => void;
}

export function useVaultState({
  api,
  compact,
  view,
  mountedRef,
  showToast,
  t,
  showForm,
  showFormRef,
  form,
  editIdRef,
  setForm,
  setShowForm,
  closeForm,
  setView,
  settingsAutoLockMinutes,
  setAutoLockMinutes,
  refreshTotpCodes,
  pruneTotpForEntries,
  clearTotpState,
  shouldFetchTotpOnLoad,
}: UseVaultStateParams): VaultStateController {
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [helloStatus, setHelloStatus] = useState<VaultHelloStatus | null>(null);
  const [error, setError] = useState('');
  const [actionError, setActionError] = useState('');
  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [selectedEntryId, setSelectedEntryId] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const [quickFilter, setQuickFilter] = useState<EntryQuickFilter>('all');
  const [sortBy, setSortBy] = useState<EntrySortOption>('lastUsed');
  const [selectedTag, setSelectedTag] = useState<string | null>(null);
  const [lockoutSecs, setLockoutSecs] = useState(0);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [changeMasterOpen, setChangeMasterOpen] = useState(false);
  const [importExportOpen, setImportExportOpen] = useState(false);

  const selectedEntryIdRef = useRef<string | null>(selectedEntryId);
  selectedEntryIdRef.current = selectedEntryId;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const tRef = useRef(t);
  tRef.current = t;
  const lockedUntilMsRef = useRef(0);
  const wasUnlockedRef = useRef(false);
  const authTransitioningRef = useRef(false);
  const loadVaultPromiseRef = useRef<Promise<void> | null>(null);

  const clearSearch = useCallback(() => {
    setSearch('');
    setQuickFilter('all');
    setSelectedTag(null);
  }, []);
  const openEntriesView = useCallback(() => setView('entries'), [setView]);
  const openNotesView = useCallback(() => setView('notes'), [setView]);
  const openCardsView = useCallback(() => setView('cards'), [setView]);
  const openAddressesView = useCallback(() => setView('addresses'), [setView]);
  const openNewForm = useCallback(() => {
    setActionError('');
    setForm({ ...EMPTY_ENTRY_FORM, category: 'login' });
    setShowForm(true);
    setView('entries');
  }, [setForm, setShowForm, setView]);
  const openNewNoteForm = useCallback(() => {
    setActionError('');
    setForm({ ...EMPTY_ENTRY_FORM, category: 'note' });
    setShowForm(true);
    setView('notes');
  }, [setForm, setShowForm, setView]);

  const applyGeneratedPassword = useCallback(
    (pwd: string) => {
      setForm((prev) => ({ ...prev, password: pwd }));
    },
    [setForm]
  );

  const autofill = useVaultAutofillItems({
    api,
    search,
    mountedRef,
    setActionError,
    showToastRef,
    tRef,
    onOpenCardsView: openCardsView,
    onOpenAddressesView: openAddressesView,
  });

  const secrets = useVaultSecrets({
    api,
    mountedRef,
    setActionError,
    showToastRef,
    tRef,
    onApplyGeneratedPassword: applyGeneratedPassword,
  });

  const healthState = useVaultHealth({ api, mountedRef, setActionError, tRef });

  const { healthSeverityMap, healthIssuesMap, issueEntryIds } = useMemo(() => {
    const severityMap: Record<string, 'none' | 'warning' | 'critical'> = {};
    const issuesMap: Record<string, Array<'weak' | 'short' | 'reused' | 'old'>> = {};
    const ids = new Set<string>();
    const report = healthState.health;
    if (!report) {
      return { healthSeverityMap: severityMap, healthIssuesMap: issuesMap, issueEntryIds: ids };
    }
    const pushIssue = (id: string, kind: 'weak' | 'short' | 'reused' | 'old') => {
      ids.add(id);
      if (!issuesMap[id]) issuesMap[id] = [];
      if (!issuesMap[id]!.includes(kind)) issuesMap[id]!.push(kind);
      if (kind === 'weak') {
        severityMap[id] = 'critical';
      } else if (severityMap[id] !== 'critical') {
        severityMap[id] = 'warning';
      }
    };
    for (const id of report.weakIds ?? []) pushIssue(id, 'weak');
    for (const id of report.shortIds ?? []) pushIssue(id, 'short');
    for (const id of report.reusedIds ?? []) pushIssue(id, 'reused');
    for (const id of report.oldIds ?? []) pushIssue(id, 'old');
    return { healthSeverityMap: severityMap, healthIssuesMap: issuesMap, issueEntryIds: ids };
  }, [healthState.health]);

  const wipeUnlockedState = useCallback(() => {
    void flushClipboardAutoClear();
    setEntries([]);
    setSelectedEntryId(null);
    clearTotpState();
    setConfirmDeleteId(null);
    setChangeMasterOpen(false);
    setImportExportOpen(false);
    autofill.resetAutofillItems();
    secrets.resetSecretsState();
    healthState.resetHealthState();
    closeForm();
  }, [
    autofill.resetAutofillItems,
    clearTotpState,
    closeForm,
    healthState.resetHealthState,
    secrets.resetSecretsState,
  ]);

  const syncHelloStatus = useCallback(() => {
    if (typeof api.vault.helloStatus !== 'function') return;
    void api.vault
      .helloStatus()
      .then((hs) => {
        if (mountedRef.current) setHelloStatus(hs);
      })
      .catch((err) => logIgnoredError('useVaultState.helloStatus', err));
  }, [api, mountedRef]);

  const loadVault = useCallback(async () => {
    if (loadVaultPromiseRef.current) return loadVaultPromiseRef.current;
    const task = (async () => {
      try {
        const st = await api.vault.getStatus();
        setStatus(st);
        syncHelloStatus();
        wasUnlockedRef.current = Boolean(st.unlocked);
        if (typeof st.autoLockMinutes === 'number' && st.autoLockMinutes >= 0) {
          setAutoLockMinutes(st.autoLockMinutes);
        }
        const lockedMs = normalizeTimestampMs(st.lockedUntil);
        lockedUntilMsRef.current = lockedMs;
        setLockoutSecs(lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0);

        if (st.unlocked) {
          const list = await api.vault.list();
          setEntries(list);
          const prevSelectedId = selectedEntryIdRef.current;
          const nextSelectedId =
            prevSelectedId && list.some((item) => item.id === prevSelectedId)
              ? prevSelectedId
              : (list[0]?.id ?? null);
          setSelectedEntryId((prev) =>
            prev && list.some((item) => item.id === prev) ? prev : (list[0]?.id ?? null)
          );
          pruneTotpForEntries(list);
          const initialVisible = list.slice(0, 14);
          const selectedObj = nextSelectedId
            ? list.find((item) => item.id === nextSelectedId)
            : undefined;
          const initialTotpTargets =
            selectedObj && !initialVisible.some((e) => e.id === selectedObj.id)
              ? [...initialVisible, selectedObj]
              : initialVisible;
          await Promise.all([
            shouldFetchTotpOnLoad() ? refreshTotpCodes(initialTotpTargets) : Promise.resolve(),
            autofill.refreshCardsAndAddresses(),
            api.vault
              .getHealth()
              .then(healthState.setHealth)
              .catch((err) => {
                showToastRef.current(
                  err instanceof Error ? err.message : tRef.current('vault.healthTitle'),
                  'error'
                );
              }),
          ]);
        } else {
          wipeUnlockedState();
        }
      } catch (err) {
        setError(err instanceof Error ? err.message : tRef.current('vault.loading'));
      } finally {
        loadVaultPromiseRef.current = null;
      }
    })();
    loadVaultPromiseRef.current = task;
    return task;
  }, [
    api,
    autofill.refreshCardsAndAddresses,
    healthState.setHealth,
    pruneTotpForEntries,
    refreshTotpCodes,
    setAutoLockMinutes,
    shouldFetchTotpOnLoad,
    syncHelloStatus,
    wipeUnlockedState,
  ]);

  const applyVaultStatusEvent = useCallback(
    (nextStatus: VaultStatus) => {
      setStatus(nextStatus);
      syncHelloStatus();
      if (typeof nextStatus.autoLockMinutes === 'number' && nextStatus.autoLockMinutes >= 0) {
        setAutoLockMinutes(nextStatus.autoLockMinutes);
      }
      const lockedMs = normalizeTimestampMs(nextStatus.lockedUntil);
      lockedUntilMsRef.current = lockedMs;
      setLockoutSecs(lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0);
      if (!nextStatus.unlocked) {
        wasUnlockedRef.current = false;
        wipeUnlockedState();
      } else if (!wasUnlockedRef.current && nextStatus.unlocked) {
        wasUnlockedRef.current = true;
        if (!authTransitioningRef.current) void loadVault();
      }
    },
    [loadVault, setAutoLockMinutes, syncHelloStatus, wipeUnlockedState]
  );

  const auth = useVaultAuth({
    api,
    helloStatus,
    setStatus,
    setHelloStatus,
    lockoutSecs,
    setLockoutSecs,
    lockedUntilMsRef,
    wasUnlockedRef,
    authTransitioningRef,
    loadVault,
    setError,
    setActionError,
    showToast,
    t,
  });

  const handleModeSwitched = useCallback(
    async (nextStatus: VaultStatus | undefined, recoveryKey?: string) => {
      if (recoveryKey) {
        auth.setPendingRecoveryKey(recoveryKey);
      }
      if (nextStatus) {
        setStatus(nextStatus);
      }
      await loadVault();
    },
    [auth, loadVault]
  );

  const entriesCtrl = useVaultEntries({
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
    showForm,
    showFormRef,
    form,
    editIdRef,
    setForm,
    setShowForm,
    setConfirmDeleteId,
    closeForm,
    onOpenEntriesView: openEntriesView,
    onOpenNotesView: openNotesView,
    loadVault,
    invalidateBreachReport: healthState.invalidateBreachReport,
    clearRevealedEntry: secrets.clearRevealedEntry,
    copySecret: secrets.copySecret,
    toggleReveal: secrets.toggleReveal,
    setActionError,
    showToastRef,
    tRef,
  });

  useEffect(() => {
    void loadVault();
  }, [loadVault]);

  useEffect(() => {
    if (typeof settingsAutoLockMinutes === 'number' && settingsAutoLockMinutes >= 0) {
      setAutoLockMinutes(settingsAutoLockMinutes);
    }
  }, [settingsAutoLockMinutes, setAutoLockMinutes]);

  return {
    status,
    setStatus,
    helloStatus,
    setHelloStatus,
    error,
    setError,
    actionError,
    setActionError,
    entries,
    lockoutSecs,
    confirmDeleteId,
    setConfirmDeleteId,
    search,
    setSearch,
    quickFilter,
    setQuickFilter,
    sortBy,
    setSortBy,
    selectedTag,
    setSelectedTag,
    clearSearch,
    changeMasterOpen,
    setChangeMasterOpen,
    importExportOpen,
    setImportExportOpen,
    healthSeverityMap,
    healthIssuesMap,
    autofill,
    secrets,
    healthState,
    auth,
    entriesCtrl,
    openNewForm,
    openNewNoteForm,
    loadVault,
    handleModeSwitched,
    applyVaultStatusEvent,
  };
}
