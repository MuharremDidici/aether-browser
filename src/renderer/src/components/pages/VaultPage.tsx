import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, Copy } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useApi, useSettingsCore, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { VaultUnlockScreen } from '../vault/VaultUnlockScreen';
import { TotpCountdownRing } from '../vault/TotpCountdownRing';
import { formatTotpDisplay } from '../vault/vaultUtils';
import { VaultAddressesTab } from './vault/VaultAddressesTab';
import { VaultAuditSection } from './vault/VaultAuditSection';
import { VaultCardsTab } from './vault/VaultCardsTab';
import { VaultEntriesList } from './vault/VaultEntriesList';
import { VaultHeader } from './vault/VaultHeader';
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
    <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
      <div className="flex items-center gap-3 min-w-0">
        <TotpCountdownRing remainingSecs={totp.remainingSecs} expiresAtMs={expiresAtMs} period={period} size={36} />
        <div className="min-w-0">
          <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('vault.totpCode')}
          </div>
          <div className="font-mono text-xl font-bold tracking-[0.2em] text-[var(--aether-tonal-indigo)] tabular-nums mt-0.5">
            {formatTotpDisplay(totp.code)}
          </div>
        </div>
      </div>
      <button
        type="button"
        onClick={() => onCopy(totp.code)}
        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11.5px] font-semibold shrink-0"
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
  const { activeTab } = useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [view, setView] = useState<VaultView>('entries');
  const [autoLockMinutes, setAutoLockMinutes] = useState<number>(() => settings.vaultAutoLockMinutes ?? 15);
  const [totpMap, setTotpMap] = useState<Record<string, TotpCode>>({});
  const [totpExpiresAtMap, setTotpExpiresAtMap] = useState<Record<string, number>>({});
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState<EntryFormDraft>(EMPTY_ENTRY_FORM);

  const mountedRef = useRef(true);
  const viewRef = useRef<VaultView>(view);
  viewRef.current = view;
  const totpMapRef = useRef(totpMap);
  totpMapRef.current = totpMap;
  const totpExpiresAtRef = useRef<Record<string, number>>({});
  const activeTotpTargetsRef = useRef<VaultEntrySummary[]>([]);
  const showFormRef = useRef(showForm);
  showFormRef.current = showForm;
  const editIdRef = useRef(form.editId);
  editIdRef.current = form.editId;
  const handledActionUrlRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const closeForm = useCallback(() => {
    handledActionUrlRef.current = null;
    setShowForm(false);
    setForm(EMPTY_ENTRY_FORM);
  }, []);

  const shouldFetchTotpOnLoad = useCallback(() => viewRef.current === 'entries', []);

  const clearTotpState = useCallback(() => {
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
      if (!mountedRef.current) return;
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
    settingsAutoLockMinutes: settings.vaultAutoLockMinutes,
    setAutoLockMinutes,
    refreshTotpCodes,
    pruneTotpForEntries,
    clearTotpState,
    shouldFetchTotpOnLoad,
  });

  const { status, entries, entriesCtrl, autofill, secrets, healthState, auth } = vault;
  activeTotpTargetsRef.current = entriesCtrl.activeTotpTargets;

  // Subscribe to backend auto-lock / status broadcasts (`IPC_EVENTS.VAULT_STATUS`)
  useEffect(() => api.on.vaultStatus(vault.applyVaultStatusEvent), [api, vault.applyVaultStatusEvent]);

  const hasTotpEntries = useMemo(() => entries.some((e) => e.hasTotp), [entries]);
  useEffect(() => {
    if (!status?.unlocked || view !== 'entries' || !hasTotpEntries) return;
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
  }, [status?.unlocked, view, hasTotpEntries, refreshTotpCodes]);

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
    if (!status?.unlocked || view !== 'entries') return;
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
  }, [status?.unlocked, view, entriesCtrl.activeTotpTargets, refreshTotpCodes]);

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

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted text-[13px] gap-2.5">
        <div className="w-4 h-4 rounded-full border-2 border-[var(--aether-tonal-indigo)] border-t-transparent animate-spin" />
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
        onUnlock={auth.handleUnlock}
        helloStatus={vault.helloStatus ?? undefined}
        onUnlockHello={auth.handleUnlockHello}
      />
    );
  }

  const scoreColor = getHealthScoreColor(healthState.health?.score);
  const selectedEntry = entriesCtrl.selectedEntry;
  const selectedTotp = selectedEntry?.hasTotp ? totpMap[selectedEntry.id] : undefined;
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
        onChangeTitle={(title) => setForm((p) => ({ ...p, title }))}
        onChangeOrigin={(origin) => setForm((p) => ({ ...p, origin }))}
        onChangeUsername={(username) => setForm((p) => ({ ...p, username }))}
        onChangePassword={(password) => setForm((p) => ({ ...p, password }))}
        onToggleShowFormPassword={() => setForm((p) => ({ ...p, showFormPassword: !p.showFormPassword }))}
        onChangeNotes={(notes) => setForm((p) => ({ ...p, notes }))}
        onChangeTotpSecret={(totpSecret) => setForm((p) => ({ ...p, totpSecret }))}
        onGeneratePassword={() => void secrets.handleGenerate(true)}
        onSubmit={(e) => void entriesCtrl.handleSaveEntry(e)}
        onCancel={closeForm}
      />
    </Suspense>
  );

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}>
        <VaultHeader
          view={view}
          entriesCount={entries.length}
          cardsCount={autofill.cards.vaultCards.length}
          addressesCount={autofill.addresses.vaultAddresses.length}
          health={healthState.health}
          scoreColor={scoreColor}
          search={vault.search}
          actionError={vault.actionError}
          autoLockMinutes={autoLockMinutes}
          helloStatus={vault.helloStatus}
          helloBusy={auth.helloBusy}
          onAdd={() =>
            view === 'cards'
              ? autofill.cards.openNewCardForm()
              : view === 'addresses'
                ? autofill.addresses.openNewAddressForm()
                : vault.openNewForm()
          }
          onLock={() => void auth.handleLock()}
          onToggleGenerator={secrets.toggleGenerator}
          onOpenChangeMaster={() => vault.setChangeMasterOpen(true)}
          onToggleHello={() => void auth.handleToggleHello()}
          onChangeAutoLock={(next) => void handleAutoLockChange(next)}
          onDismissActionError={() => vault.setActionError('')}
          onSelectView={(nextView) => {
            setView(nextView);
            if (nextView === 'health') void healthState.loadHealth();
          }}
          onChangeSearch={vault.setSearch}
        />

        {secrets.generatorOpen && (
          <Suspense fallback={null}>
            <VaultGeneratorDrawer
              compact={compact}
              genLength={secrets.genLength}
              genUpper={secrets.genUpper}
              genLower={secrets.genLower}
              genNumbers={secrets.genNumbers}
              genSymbols={secrets.genSymbols}
              generatedPreview={secrets.generatedPreview}
              showForm={showForm}
              onChangeLength={secrets.setGenLength}
              onChangeUpper={secrets.setGenUpper}
              onChangeLower={secrets.setGenLower}
              onChangeNumbers={secrets.setGenNumbers}
              onChangeSymbols={secrets.setGenSymbols}
              onGenerate={secrets.handleGenerate}
              onCopy={(txt, lbl) => void secrets.copySecret(txt, lbl)}
              onClose={secrets.closeGenerator}
            />
          </Suspense>
        )}

        {view === 'cards' && (
          <VaultCardsTab compact={compact} cards={autofill.cards} onClearSearch={vault.clearSearch} onCopySecret={secrets.copySecret} />
        )}

        {view === 'addresses' && (
          <VaultAddressesTab compact={compact} addresses={autofill.addresses} onClearSearch={vault.clearSearch} onCopySecret={secrets.copySecret} />
        )}

        {view === 'health' && (
          <VaultAuditSection
            compact={compact}
            entries={entries}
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

        {view === 'entries' && (
          <VaultEntriesList
            compact={compact}
            entriesCount={entries.length}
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
            onOpenNewForm={vault.openNewForm}
            onClearSearch={vault.clearSearch}
            onCopyPassword={secrets.copyEntryPassword}
            onFlashDetailCopy={secrets.flashDetailCopy}
          />
        )}
      </div>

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
