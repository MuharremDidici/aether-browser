import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, Copy } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useActiveTabSummary, useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { hasActiveFocusTrap } from '../../hooks/useFocusTrap';
import { useLatestRef } from '../../hooks/useLatestRef';
import { useI18n } from '../../i18n';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { VaultUnlockScreen } from '../vault/VaultUnlockScreen';
import { VaultRecoveryKeyModal } from '../vault/VaultRecoveryKeyModal';
import { TotpCountdownRing } from '../vault/TotpCountdownRing';
import { formatTotpDisplay } from '../vault/vaultUtils';
import { VaultAddressesTab } from './vault/VaultAddressesTab';
import { VaultAuditSection } from './vault/VaultAuditSection';
import { VaultCardsTab } from './vault/VaultCardsTab';
import { VaultEntriesList } from './vault/VaultEntriesList';
import { VaultHeader } from './vault/VaultHeader';
import { VaultNotesTab } from './vault/VaultNotesTab';
import { VaultPasskeysTab } from './vault/VaultPasskeysTab';
import { VaultSecurityView } from './vault/VaultSecurityView';
import { VaultSidebar } from './vault/VaultSidebar';
import { useVaultState } from './vault/useVaultState';
import {
  EMPTY_ENTRY_FORM,
  getHealthScoreColor,
  pruneRecordByKeySet,
  type EntryFormDraft,
  type VaultView,
} from './vault/vaultTypes';

const VaultChangePasswordModal = lazy(() =>
  import('../vault/VaultChangePasswordModal').then((m) => ({ default: m.VaultChangePasswordModal }))
);
const VaultImportExportModal = lazy(() =>
  import('../vault/VaultImportExportModal').then((m) => ({ default: m.VaultImportExportModal }))
);
const VaultGeneratorDrawer = lazy(() =>
  import('../vault/VaultGeneratorDrawer').then((m) => ({ default: m.VaultGeneratorDrawer }))
);
const VaultEntryForm = lazy(() =>
  import('../vault/VaultEntryForm').then((m) => ({ default: m.VaultEntryForm }))
);

const TotpCodeDisplay: React.FC<{
  totp: TotpCode;
  expiresAtMs?: number;
  copied: boolean;
  onCopy: (code: string) => void;
}> = React.memo(({ totp, expiresAtMs, copied, onCopy }) => {
  const { t } = useI18n();
  const period = totp.period || 30;
  return (
    <div className="rounded-ae-lg bg-tonal-surface p-3.5 flex items-center justify-between gap-3">
      <div className="flex items-center gap-3 min-w-0">
        <TotpCountdownRing remainingSecs={totp.remainingSecs} expiresAtMs={expiresAtMs} period={period} size={36} />
        <div className="min-w-0">
          <div className="text-micro font-medium text-tonal-teal">
            {t('vault.totpCode')}
          </div>
          <div className="font-mono text-title font-bold tracking-[0.2em] text-tonal-indigo tabular-nums mt-0.5">
            {formatTotpDisplay(totp.code)}
          </div>
        </div>
      </div>
      <button
        type="button"
        onClick={() => onCopy(totp.code)}
        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-micro font-semibold shrink-0"
      >
        {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
        {t('vault.totpCopy')}
      </button>
    </div>
  );
});
TotpCodeDisplay.displayName = 'TotpCodeDisplay';

export const VaultPage: React.FC<{ compact?: boolean; url?: string }> = ({
  compact = false,
  url: propUrl,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const activeTab = useActiveTabSummary();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [view, setView] = useState<VaultView>('entries');
  const [autoLockMinutes, setAutoLockMinutes] = useState<number>(() => settings.vaultAutoLockMinutes ?? 15);
  const [totpMap, setTotpMap] = useState<Record<string, TotpCode>>({});
  const [totpExpiresAtMap, setTotpExpiresAtMap] = useState<Record<string, number>>({});
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState<EntryFormDraft>(EMPTY_ENTRY_FORM);
  const [passkeysLoadedCount, setPasskeysLoadedCount] = useState<number | null>(null);

  const mountedRef = useRef(true);
  const vaultEpochRef = useRef(0);
  const viewRef = useLatestRef<VaultView>(view);
  const totpMapRef = useLatestRef(totpMap);
  const totpExpiresAtRef = useRef<Record<string, number>>({});
  const totpReqSeqRef = useRef(0);
  const activeTotpTargetsRef = useRef<VaultEntrySummary[]>([]);
  const showFormRef = useLatestRef(showForm);
  const editIdRef = useLatestRef(form.editId);
  const handledActionUrlRef = useRef<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const searchFocusTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      vaultEpochRef.current += 1;
      if (searchFocusTimerRef.current !== null) {
        window.clearTimeout(searchFocusTimerRef.current);
        searchFocusTimerRef.current = null;
      }
    };
  }, []);

  const closeForm = useCallback(() => {
    handledActionUrlRef.current = null;
    setShowForm(false);
    setForm(EMPTY_ENTRY_FORM);
  }, []);

  const isEntryListView = view === 'entries' || view === 'all' || view === 'favorites';

  const shouldFetchTotpOnLoad = useCallback(
    () => viewRef.current === 'entries' || viewRef.current === 'all' || viewRef.current === 'favorites',
    []
  );

  const clearTotpState = useCallback(() => {
    totpReqSeqRef.current += 1;
    setTotpMap({});
    setTotpExpiresAtMap({});
    totpExpiresAtRef.current = {};
  }, []);

  const pruneTotpForEntries = useCallback((list: VaultEntrySummary[]) => {
    const activeTotpIds = new Set(list.filter((e) => e.hasTotp).map((e) => e.id));
    for (const id of Object.keys(totpExpiresAtRef.current)) {
      if (!activeTotpIds.has(id)) delete totpExpiresAtRef.current[id];
    }
    setTotpMap((prev) => pruneRecordByKeySet(prev, activeTotpIds));
    setTotpExpiresAtMap((prev) => pruneRecordByKeySet(prev, activeTotpIds));
  }, []);

  const refreshTotpCodes = useCallback(
    async (list: VaultEntrySummary[]) => {
      const withTotp = list.filter((e) => e.hasTotp);
      if (withTotp.length === 0) return;
      const epoch = vaultEpochRef.current;
      const reqSeq = ++totpReqSeqRef.current;
      const startMs = Date.now();
      for (const entry of withTotp) totpExpiresAtRef.current[entry.id] = startMs + 5000;
      const results = await Promise.all(
        withTotp.map(async (entry) => {
          try {
            return [entry.id, await api.vault.getTotp(entry.id), Date.now()] as const;
          } catch {
            return [entry.id, null, Date.now()] as const;
          }
        })
      );
      if (
        !mountedRef.current ||
        vaultEpochRef.current !== epoch ||
        totpReqSeqRef.current < reqSeq
      ) {
        return;
      }
      for (const [id, code] of results) {
        if (!code) totpExpiresAtRef.current[id] = 0;
      }
      const expiresUpdates: Record<string, number> = {};
      setTotpMap((prev) => {
        const next: Record<string, TotpCode> = { ...prev };
        for (const [id, code, fetchedAt] of results) {
          if (code) {
            next[id] = code;
            const period = code.period || 30;
            const fetchedSec = Math.floor(fetchedAt / 1000);
            const remaining =
              code.remainingSecs > 0 ? code.remainingSecs : period - (fetchedSec % period);
            const expiresAt = fetchedAt + remaining * 1000;
            totpExpiresAtRef.current[id] = expiresAt;
            expiresUpdates[id] = expiresAt;
          }
        }
        return next;
      });
      if (Object.keys(expiresUpdates).length > 0) {
        setTotpExpiresAtMap((prev) => ({ ...prev, ...expiresUpdates }));
      }
    },
    [api]
  );

  const vault = useVaultState({
    api,
    compact,
    view,
    mountedRef,
    vaultEpochRef,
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
    settingsAutoLockMinutes: settings.vaultAutoLockMinutes,
    setAutoLockMinutes,
    refreshTotpCodes,
    pruneTotpForEntries,
    clearTotpState,
    shouldFetchTotpOnLoad,
  });

  const { status, entries, entriesCtrl, autofill, secrets, healthState, auth } = vault;

  useEffect(() => {
    activeTotpTargetsRef.current = entriesCtrl.activeTotpTargets;
  }, [entriesCtrl.activeTotpTargets]);

  // Subscribe to backend auto-lock / status broadcasts (`IPC_EVENTS.VAULT_STATUS`)
  useEffect(() => api.on.vaultStatus(vault.applyVaultStatusEvent), [api, vault.applyVaultStatusEvent]);

  // Global keyboard shortcut: `/` or `Ctrl+K` / `Cmd+K` focuses Vault search
  useEffect(() => {
    if (!status?.unlocked) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inEditable =
        target?.tagName === 'INPUT' ||
        target?.tagName === 'TEXTAREA' ||
        target?.tagName === 'SELECT' ||
        Boolean(target?.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        if (e.defaultPrevented || hasActiveFocusTrap()) return;
        e.preventDefault();
        if (!isEntryListView) setView('entries');
        if (searchFocusTimerRef.current !== null) {
          window.clearTimeout(searchFocusTimerRef.current);
        }
        searchFocusTimerRef.current = window.setTimeout(() => {
          searchFocusTimerRef.current = null;
          searchInputRef.current?.focus();
        }, 0);
        return;
      }
      if (e.key === '/' && !inEditable && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (isEntryListView && searchInputRef.current) {
          e.preventDefault();
          searchInputRef.current.focus();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isEntryListView, status?.unlocked]);

  const hasTotpEntries = useMemo(() => entries.some((e) => e.hasTotp), [entries]);
  useEffect(() => {
    if (!status?.unlocked || !isEntryListView || !hasTotpEntries) return;
    let timer: number | null = null;
    let cancelled = false;
    const scheduleCheck = () => {
      if (cancelled) return;
      const nowMs = Date.now();
      const targets = activeTotpTargetsRef.current.filter((entry) => entry.hasTotp);
      const expired = targets.filter((entry) => (totpExpiresAtRef.current[entry.id] ?? 0) <= nowMs);
      if (expired.length > 0) {
        for (const entry of expired) totpExpiresAtRef.current[entry.id] = nowMs + 2000;
        void refreshTotpCodes(expired);
      }
      let nextExpiry = nowMs + 5000;
      for (const entry of targets) {
        const exp = totpExpiresAtRef.current[entry.id] ?? 0;
        if (exp > nowMs && exp < nextExpiry) nextExpiry = exp;
      }
      timer = window.setTimeout(scheduleCheck, Math.max(250, Math.min(5000, nextExpiry - nowMs + 25)));
    };
    scheduleCheck();
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [status?.unlocked, isEntryListView, hasTotpEntries, refreshTotpCodes]);

  useEffect(() => {
    const targetUrl = propUrl ?? (!compact ? activeTab?.url : undefined);
    if (!status?.unlocked || !targetUrl || !targetUrl.toLowerCase().startsWith('aether://vault')) return;
    const qIdx = targetUrl.indexOf('?');
    if (qIdx === -1) return;
    const params = new URLSearchParams(targetUrl.slice(qIdx + 1).split('#')[0]);
    if (params.get('action') === 'new' && handledActionUrlRef.current !== targetUrl) {
      handledActionUrlRef.current = targetUrl;
      vault.openNewForm();
    }
  }, [compact, propUrl, status?.unlocked, activeTab?.url, vault.openNewForm]);

  useEffect(() => {
    if (!status?.unlocked || !isEntryListView) return;
    const nowMs = Date.now();
    const needed = entriesCtrl.activeTotpTargets.filter(
      (e) => e.hasTotp && (!totpMapRef.current[e.id] || (totpExpiresAtRef.current[e.id] ?? 0) <= nowMs)
    );
    if (needed.length > 0) {
      for (const entry of needed) {
        if ((totpExpiresAtRef.current[entry.id] ?? 0) <= nowMs) {
          totpExpiresAtRef.current[entry.id] = nowMs + 2000;
        }
      }
      void refreshTotpCodes(needed);
    }
  }, [status?.unlocked, isEntryListView, entriesCtrl.activeTotpTargets, refreshTotpCodes]);

  const handleAutoLockChange = useCallback(
    async (next: number) => {
      const prev = autoLockMinutes;
      setAutoLockMinutes(next);
      try {
        const updated = await api.vault.setAutoLock(next);
        vault.setStatus(updated);
        await api.settings.update({ vaultAutoLockMinutes: next });
        showToast(
          `${t('vault.autoLock')}: ${next === 0 ? t('common.never') : `${next} ${t('common.min')}`}`,
          'info'
        );
      } catch {
        setAutoLockMinutes(prev);
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, autoLockMinutes, showToast, t, vault.setStatus]
  );

  const handleOpenSite = useCallback(
    (safeUrl: string) => {
      void api.tabs.create({ url: safeUrl }).catch((err) => {
        logIgnoredError('VaultPage.openSite', err);
        showToast(t('common.actionFailed'), 'error');
      });
    },
    [api, showToast, t]
  );

  const handleSelectView = useCallback(
    (nextView: VaultView) => {
      setView(nextView);
      if (nextView === 'health') void healthState.loadHealth();
    },
    [healthState.loadHealth]
  );

  const handlePasskeysCountsLoaded = useCallback((pkCount: number, sshCount: number) => {
    setPasskeysLoadedCount(pkCount + sshCount);
  }, []);

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-tonal-surface-lowest text-chrome-muted text-body gap-2.5">
        <div className="w-4 h-4 rounded-full border-2 border-[var(--aether-tonal-indigo)] border-t-transparent animate-spin motion-reduce:animate-none" />
        <span>{t('vault.loading')}</span>
      </div>
    );
  }

  if (!status.initialized || !status.unlocked) {
    return (
      <VaultUnlockScreen
        isSetup={!status.initialized}
        busy={auth.busy}
        lockoutSecs={vault.lockoutSecs}
        error={vault.error}
        onSetError={vault.setError}
        onSetup={auth.handleSetup}
        onSetupMode={auth.handleSetupMode}
        onUnlock={auth.handleUnlock}
        onUnlockDevice={auth.handleUnlockDevice}
        helloStatus={vault.helloStatus ?? undefined}
        onUnlockHello={auth.handleUnlockHello}
        protectionMode={status.protectionMode}
      />
    );
  }

  const scoreColor = getHealthScoreColor(healthState.health?.score);
  const selectedEntry = entriesCtrl.selectedEntry;
  const selectedTotp = selectedEntry?.hasTotp ? totpMap[selectedEntry.id] : undefined;
  const favoritesCount = entries.filter((e) => Boolean(e.favorite)).length;
  const passkeysCount = passkeysLoadedCount ?? status.passkeysCount ?? 0;
  const hasMasterPassword =
    status.hasMasterPassword ??
    (status.protectionMode !== 'device-seamless' && status.protectionMode !== 'device-hello');

  const loginEntries = entriesCtrl.loginEntries ?? [];
  const noteEntries = entriesCtrl.noteEntries ?? [];
  const availableTags = entriesCtrl.availableTags ?? [];

  const entryFormSlot = (
    <Suspense fallback={null}>
      <VaultEntryForm
        compact={!entriesCtrl.useMasterDetail && compact}
        editId={form.editId}
        title={form.title}
        origin={form.origin}
        username={form.username}
        password={form.password}
        showFormPassword={form.showFormPassword}
        notes={form.notes}
        totpSecret={form.totpSecret}
        category={form.category}
        favorite={form.favorite}
        tags={form.tags}
        onChangeTitle={(title) => setForm((p) => ({ ...p, title }))}
        onChangeOrigin={(origin) => setForm((p) => ({ ...p, origin }))}
        onChangeUsername={(username) => setForm((p) => ({ ...p, username }))}
        onChangePassword={(password) => setForm((p) => ({ ...p, password }))}
        onToggleShowFormPassword={() => setForm((p) => ({ ...p, showFormPassword: !p.showFormPassword }))}
        onChangeNotes={(notes) => setForm((p) => ({ ...p, notes }))}
        onChangeTotpSecret={(totpSecret) => setForm((p) => ({ ...p, totpSecret }))}
        onChangeCategory={(category) => setForm((p) => ({ ...p, category }))}
        onToggleFavorite={() => setForm((p) => ({ ...p, favorite: !p.favorite }))}
        onChangeTags={(tags) => setForm((p) => ({ ...p, tags }))}
        onGeneratePassword={() => void secrets.handleGenerate(true)}
        onSubmit={(e, overrides) => void entriesCtrl.handleSaveEntry(e, overrides)}
        onCancel={closeForm}
      />
    </Suspense>
  );

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-5 sm:p-7'}`}>
      <a
        href="#vault-main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:start-2 focus:z-toast focus:px-3 focus:py-1.5 focus:rounded-ae-lg focus:bg-[var(--aether-tonal-indigo)] focus:text-[var(--aether-tonal-on-indigo)] focus:text-caption focus:font-semibold focus:shadow-ae-raised"
      >
        {t('common.skipToContent')}
      </a>
      <div className={`${compact ? 'w-full' : 'max-w-[1380px] mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}>
        <VaultHeader
          entriesCount={loginEntries.length}
          protectionMode={status.protectionMode}
          hasMasterPassword={hasMasterPassword}
          actionError={vault.actionError}
          autoLockMinutes={autoLockMinutes}
          helloStatus={vault.helloStatus}
          helloBusy={auth.helloBusy}
          onAdd={() =>
            view === 'cards'
              ? autofill.cards.openNewCardForm()
              : view === 'addresses'
                ? autofill.addresses.openNewAddressForm()
                : view === 'notes'
                  ? vault.openNewNoteForm()
                  : vault.openNewForm()
          }
          onLock={() => void auth.handleLock()}
          onToggleGenerator={secrets.toggleGenerator}
          onOpenChangeMaster={() => vault.setChangeMasterOpen(true)}
          onOpenImportExport={() => vault.setImportExportOpen(true)}
          onOpenSecurity={() => handleSelectView('security')}
          onToggleHello={() => void auth.handleToggleHello()}
          onChangeAutoLock={(next) => void handleAutoLockChange(next)}
          onDismissActionError={() => vault.setActionError('')}
        />

        {secrets.generatorOpen && (
          <Suspense fallback={null}>
            <VaultGeneratorDrawer
              compact={compact}
              genMode={secrets.genMode}
              onChangeMode={secrets.setGenMode}
              genLength={secrets.genLength}
              genUpper={secrets.genUpper}
              genLower={secrets.genLower}
              genNumbers={secrets.genNumbers}
              genSymbols={secrets.genSymbols}
              genExcludeAmbiguous={secrets.genExcludeAmbiguous}
              genWordCount={secrets.genWordCount}
              genSeparator={secrets.genSeparator}
              genCapitalize={secrets.genCapitalize}
              genIncludeNumber={secrets.genIncludeNumber}
              generatedPreview={secrets.generatedPreview}
              showForm={showForm}
              onChangeLength={secrets.setGenLength}
              onChangeUpper={secrets.setGenUpper}
              onChangeLower={secrets.setGenLower}
              onChangeNumbers={secrets.setGenNumbers}
              onChangeSymbols={secrets.setGenSymbols}
              onChangeExcludeAmbiguous={secrets.setGenExcludeAmbiguous}
              onChangeWordCount={secrets.setGenWordCount}
              onChangeSeparator={secrets.setGenSeparator}
              onChangeCapitalize={secrets.setGenCapitalize}
              onChangeIncludeNumber={secrets.setGenIncludeNumber}
              onGenerate={secrets.handleGenerate}
              onUsePassword={(pwd) => {
                secrets.applyPreviewToForm(pwd);
                if (!showForm) setShowForm(true);
              }}
              onCopy={(txt, lbl) => secrets.copySecret(txt, lbl)}
              onClose={secrets.closeGenerator}
            />
          </Suspense>
        )}

        {/* 3-Pane Body: Left Sidebar Rail + Active Workspace */}
        <div className={`flex-1 flex ${compact ? 'flex-col' : 'flex-row'} gap-4 min-h-0 overflow-hidden`}>
          <VaultSidebar
            compact={compact}
            view={view}
            protectionMode={status.protectionMode}
            allCount={entries.length}
            favoritesCount={favoritesCount}
            loginsCount={loginEntries.length}
            notesCount={noteEntries.length}
            cardsCount={autofill.cards.vaultCards.length}
            addressesCount={autofill.addresses.vaultAddresses.length}
            passkeysCount={passkeysCount}
            health={healthState.health}
            scoreColor={scoreColor}
            onSelectView={handleSelectView}
            onToggleGenerator={secrets.toggleGenerator}
            onOpenImportExport={() => vault.setImportExportOpen(true)}
          />

          <div
            id="vault-main-content"
            tabIndex={-1}
            className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden focus:outline-none"
          >
            {view === 'cards' && (
              <VaultCardsTab
                compact={compact}
                cards={autofill.cards}
                onClearSearch={vault.clearSearch}
                onCopySecret={secrets.copySecret}
              />
            )}

            {view === 'addresses' && (
              <VaultAddressesTab
                compact={compact}
                addresses={autofill.addresses}
                onClearSearch={vault.clearSearch}
                onCopySecret={secrets.copySecret}
              />
            )}

            {view === 'notes' && (
              <VaultNotesTab
                compact={compact}
                notes={noteEntries}
                search={vault.search}
                confirmDeleteId={vault.confirmDeleteId}
                onClearSearch={vault.clearSearch}
                onNewNote={vault.openNewNoteForm}
                onEditNote={(id) => void entriesCtrl.openEditForm(id)}
                onToggleFavorite={(entry) => void entriesCtrl.handleToggleFavorite?.(entry)}
                onCopyNote={secrets.copySecret}
                onRequestDelete={entriesCtrl.handleRequestDeleteCard}
                onConfirmDelete={entriesCtrl.handleConfirmDeleteCard}
                onCancelDelete={entriesCtrl.handleCancelDeleteCard}
                showForm={showForm}
                onCloseForm={closeForm}
                entryFormSlot={entryFormSlot}
              />
            )}

            {view === 'passkeys' && (
              <VaultPasskeysTab
                compact={compact}
                onCopySecret={secrets.copySecret}
                onCountsLoaded={handlePasskeysCountsLoaded}
              />
            )}

            {view === 'health' && (
              <VaultAuditSection
                compact={compact}
                entries={loginEntries}
                health={healthState.health}
                scoreColor={scoreColor}
                breachReport={healthState.breachReport}
                checkingBreaches={healthState.checkingBreaches}
                breachError={healthState.breachError}
                neverSaveOrigins={healthState.neverSaveOrigins}
                onCheckBreaches={() => void healthState.handleCheckBreaches()}
                onEditEntry={entriesCtrl.handleEditCard}
                onClearedNeverSave={() => showToast(t('common.clear'), 'info')}
              />
            )}

            {view === 'security' && (
              <VaultSecurityView
                status={status}
                helloStatus={vault.helloStatus}
                helloBusy={auth.helloBusy}
                autoLockMinutes={autoLockMinutes}
                neverSaveOrigins={healthState.neverSaveOrigins}
                onChangeAutoLock={(next) => void handleAutoLockChange(next)}
                onToggleHello={() => void auth.handleToggleHello()}
                onOpenChangeMaster={() => vault.setChangeMasterOpen(true)}
                onOpenImportExport={() => vault.setImportExportOpen(true)}
                onModeSwitched={vault.handleModeSwitched}
                onClearedNeverSave={() => showToast(t('common.clear'), 'info')}
              />
            )}

            {isEntryListView && (
              <VaultEntriesList
                compact={compact}
                entriesCount={
                  view === 'all'
                    ? entries.length
                    : view === 'favorites'
                      ? favoritesCount
                      : loginEntries.length
                }
                showForm={showForm}
                entryFormSlot={entryFormSlot}
                detailTotpSlot={
                  selectedEntry && selectedTotp ? (
                    <TotpCodeDisplay
                      totp={selectedTotp}
                      expiresAtMs={totpExpiresAtMap[selectedEntry.id]}
                      copied={secrets.detailCopied === 'totp'}
                      onCopy={(code) => void secrets.handleCopyTotp(code)}
                    />
                  ) : undefined
                }
                entriesCtrl={entriesCtrl}
                totpMap={totpMap}
                totpExpiresAtMap={totpExpiresAtMap}
                revealed={secrets.revealed}
                confirmDeleteId={vault.confirmDeleteId}
                detailCopied={secrets.detailCopied}
                search={vault.search}
                onChangeSearch={vault.setSearch}
                searchInputRef={searchInputRef}
                quickFilter={vault.quickFilter}
                onChangeQuickFilter={vault.setQuickFilter}
                sortBy={vault.sortBy}
                onChangeSortBy={vault.setSortBy}
                availableTags={availableTags}
                selectedTag={vault.selectedTag}
                onSelectTag={vault.setSelectedTag}
                healthSeverityMap={vault.healthSeverityMap}
                healthIssuesMap={vault.healthIssuesMap}
                onOpenNewForm={vault.openNewForm}
                onClearSearch={vault.clearSearch}
                onCopyPassword={secrets.copyEntryPassword}
                onFlashDetailCopy={secrets.flashDetailCopy}
                onToggleFavorite={(entry) => void entriesCtrl.handleToggleFavorite?.(entry)}
                onDuplicate={(id) => void entriesCtrl.handleDuplicateEntry?.(id)}
                onOpenSite={handleOpenSite}
                onRotatePassword={(id) => void entriesCtrl.handleRotatePassword?.(id)}
              />
            )}
          </div>
        </div>
      </div>

      {/* Recovery Key Modal (shown once after device-hello setup or switch) */}
      <VaultRecoveryKeyModal
        open={Boolean(auth.pendingRecoveryKey)}
        recoveryKey={auth.pendingRecoveryKey ?? ''}
        onConfirm={auth.clearPendingRecoveryKey}
      />

      {vault.importExportOpen && (
        <Suspense fallback={null}>
          <VaultImportExportModal
            open={vault.importExportOpen}
            onClose={() => vault.setImportExportOpen(false)}
            onImported={() => vault.loadVault()}
          />
        </Suspense>
      )}

      {vault.changeMasterOpen && (
        <Suspense fallback={null}>
          <VaultChangePasswordModal
            open={vault.changeMasterOpen}
            onClose={() => vault.setChangeMasterOpen(false)}
            helloEnabled={Boolean(vault.helloStatus?.enabled)}
            onPasswordChanged={() => {
              vault.setHelloStatus((prev) => (prev ? { ...prev, enabled: false } : prev));
            }}
          />
        </Suspense>
      )}
    </div>
  );
};
