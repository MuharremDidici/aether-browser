import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  KeyRound,
  Lock,
  Plus,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  X,
} from 'lucide-react';
import type {
  TotpCode,
  VaultEntrySummary,
  VaultHealthReport,
  VaultStatus,
} from '@shared/security-types';
import { useSettings, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { VaultUnlockScreen } from '../vault/VaultUnlockScreen';
import { normalizeTimestampMs } from '../vault/vaultUtils';

const VaultHealthPanel = lazy(() =>
  import('../vault/VaultHealthPanel').then((m) => ({ default: m.VaultHealthPanel }))
);
const VaultChangePasswordModal = lazy(() =>
  import('../vault/VaultChangePasswordModal').then((m) => ({
    default: m.VaultChangePasswordModal,
  }))
);
const VaultGeneratorDrawer = lazy(() =>
  import('../vault/VaultGeneratorDrawer').then((m) => ({ default: m.VaultGeneratorDrawer }))
);
const VaultEntryForm = lazy(() =>
  import('../vault/VaultEntryForm').then((m) => ({ default: m.VaultEntryForm }))
);
const VaultEntryCard = lazy(() =>
  import('../vault/VaultEntryCard').then((m) => ({ default: m.VaultEntryCard }))
);

const AUTO_LOCK_STORAGE_KEY = 'aether.vault.autoLockMinutes';
const AUTO_LOCK_OPTIONS = [1, 5, 15, 30, 60] as const;

function loadSavedAutoLockMinutes(fallback = 15): number {
  try {
    const raw = Number(localStorage.getItem(AUTO_LOCK_STORAGE_KEY));
    if (AUTO_LOCK_OPTIONS.includes(raw as (typeof AUTO_LOCK_OPTIONS)[number])) {
      return raw;
    }
  } catch {
    // ignore
  }
  return fallback;
}

type VaultView = 'entries' | 'health';

export const VaultPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [error, setError] = useState('');
  const [actionError, setActionError] = useState('');
  const [busy, setBusy] = useState(false);

  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [health, setHealth] = useState<VaultHealthReport | null>(null);
  const [view, setView] = useState<VaultView>('entries');
  const [search, setSearch] = useState('');
  const [revealed, setRevealed] = useState<Record<string, string>>({});
  const [totpMap, setTotpMap] = useState<Record<string, TotpCode>>({});
  const [lockoutSecs, setLockoutSecs] = useState(0);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [autoLockMinutes, setAutoLockMinutes] = useState<number>(() =>
    settings.vaultAutoLockMinutes ?? loadSavedAutoLockMinutes(15)
  );

  // Add / Edit form state
  const [showForm, setShowForm] = useState(false);
  const [editId, setEditId] = useState<string | undefined>(undefined);
  const [title, setTitle] = useState('');
  const [origin, setOrigin] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [showFormPassword, setShowFormPassword] = useState(false);
  const [notes, setNotes] = useState('');
  const [totpSecret, setTotpSecret] = useState('');

  // Password Generator drawer state
  const [generatorOpen, setGeneratorOpen] = useState(false);
  const [genLength, setGenLength] = useState(20);
  const [genUpper, setGenUpper] = useState(true);
  const [genLower, setGenLower] = useState(true);
  const [genNumbers, setGenNumbers] = useState(true);
  const [genSymbols, setGenSymbols] = useState(true);
  const [generatedPreview, setGeneratedPreview] = useState('');

  // Change Master Password modal state
  const [changeMasterOpen, setChangeMasterOpen] = useState(false);

  const clipboardClearTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (clipboardClearTimerRef.current !== null) {
        window.clearTimeout(clipboardClearTimerRef.current);
        clipboardClearTimerRef.current = null;
      }
    };
  }, []);

  const refreshTotpCodes = useCallback(
    async (list: VaultEntrySummary[]) => {
      const withTotp = list.filter((e) => e.hasTotp);
      if (withTotp.length === 0) {
        setTotpMap({});
        return;
      }
      const results = await Promise.all(
        withTotp.map(async (entry) => {
          try {
            const code = await api.vault.getTotp(entry.id);
            return [entry.id, code] as const;
          } catch {
            return [entry.id, null] as const;
          }
        })
      );
      const next: Record<string, TotpCode> = {};
      for (const [id, code] of results) {
        if (code) next[id] = code;
      }
      setTotpMap(next);
    },
    [api]
  );

  const loadHealth = useCallback(async () => {
    try {
      const report = await api.vault.getHealth();
      setHealth(report);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.healthTitle'));
    }
  }, [api, t]);

  const loadVault = useCallback(async () => {
    try {
      const st = await api.vault.getStatus();
      setStatus(st);
      const configuredAutoLock = settings.vaultAutoLockMinutes;
      if (
        typeof configuredAutoLock === 'number' &&
        configuredAutoLock > 0 &&
        st.autoLockMinutes !== configuredAutoLock
      ) {
        setAutoLockMinutes(configuredAutoLock);
        void api.vault.setAutoLock(configuredAutoLock).then(setStatus).catch(() => {});
      } else if (st.autoLockMinutes > 0) {
        setAutoLockMinutes(st.autoLockMinutes);
      }
      const lockedMs = normalizeTimestampMs(st.lockedUntil);
      const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
      setLockoutSecs(remaining);

      if (st.unlocked) {
        const list = await api.vault.list();
        setEntries(list);
        await Promise.all([
          refreshTotpCodes(list),
          api.vault.getHealth().then(setHealth).catch((err) => {
            showToast(err instanceof Error ? err.message : t('vault.healthTitle'), 'error');
          }),
        ]);
      } else {
        setEntries([]);
        setRevealed({});
        setTotpMap({});
        setHealth(null);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : t('vault.loading'));
    }
  }, [api, refreshTotpCodes, settings.vaultAutoLockMinutes, showToast, t]);

  useEffect(() => {
    loadVault();
  }, [loadVault]);

  // Brute-force lockout countdown (runs ONLY while locked out -> 0% idle CPU)
  useEffect(() => {
    if (lockoutSecs <= 0) return;
    const timer = window.setInterval(() => {
      setLockoutSecs((prev) => {
        if (prev <= 1) {
          window.clearInterval(timer);
          loadVault();
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [lockoutSecs > 0, loadVault]);

  // Live 30s TOTP countdown (runs ONLY when unlocked AND at least one entry has TOTP)
  const hasTotpEntries = useMemo(() => entries.some((e) => e.hasTotp), [entries]);
  useEffect(() => {
    if (!status?.unlocked || !hasTotpEntries) return;
    const timer = window.setInterval(() => {
      let needsRefresh = false;
      setTotpMap((prev) => {
        const next: Record<string, TotpCode> = {};
        for (const [id, item] of Object.entries(prev)) {
          if (item.remainingSecs <= 1) {
            needsRefresh = true;
            next[id] = { ...item, remainingSecs: item.period || 30 };
          } else {
            next[id] = { ...item, remainingSecs: item.remainingSecs - 1 };
          }
        }
        return next;
      });
      if (needsRefresh) {
        refreshTotpCodes(entries);
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [status?.unlocked, hasTotpEntries, entries, refreshTotpCodes]);

  const handleSetup = async (masterPassword: string): Promise<boolean> => {
    setError('');
    setBusy(true);
    try {
      const ok = await api.vault.setup(masterPassword);
      if (ok) {
        await loadVault();
        showToast(t('vault.createdToast'), 'success');
        return true;
      }
      setError(t('vault.createTitle'));
      return false;
    } catch (err) {
      setError(err instanceof Error ? err.message : t('vault.createTitle'));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const applyLockoutError = useCallback(
    async (fallbackMsg: string) => {
      const st = await api.vault.getStatus().catch(() => null);
      if (st) {
        setStatus(st);
        const lockedMs = normalizeTimestampMs(st.lockedUntil);
        const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
        setLockoutSecs(remaining);
        if (remaining > 0) {
          setError(t('vault.lockedOut', { secs: remaining }));
          return;
        }
      }
      setError(fallbackMsg);
    },
    [api, t]
  );

  const handleUnlock = async (masterPassword: string): Promise<boolean> => {
    if (lockoutSecs > 0) return false;
    setError('');
    setBusy(true);
    try {
      const ok = await api.vault.unlock(masterPassword);
      if (ok) {
        await loadVault();
        showToast(t('vault.unlockedToast'), 'success');
        return true;
      }
      await applyLockoutError(t('vault.wrongMaster'));
      return false;
    } catch (err) {
      await applyLockoutError(err instanceof Error ? err.message : t('vault.unlockTitle'));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const handleGenerate = useCallback(
    async (applyToForm = true) => {
      setActionError('');
      try {
        const pwd = await api.vault.generatePassword(genLength, {
          length: genLength,
          uppercase: genUpper,
          lowercase: genLower,
          numbers: genNumbers,
          symbols: genSymbols,
        });
        setGeneratedPreview(pwd);
        if (applyToForm) setPassword(pwd);
      } catch (err) {
        setActionError(err instanceof Error ? err.message : t('vault.generate'));
      }
    },
    [api, genLength, genUpper, genLower, genNumbers, genSymbols, t]
  );

  const openNewForm = () => {
    setActionError('');
    setEditId(undefined);
    setTitle('');
    setOrigin('');
    setUsername('');
    setPassword('');
    setShowFormPassword(false);
    setNotes('');
    setTotpSecret('');
    setShowForm(true);
    setView('entries');
  };

  const openEditForm = async (entryId: string) => {
    setActionError('');
    try {
      const full = await api.vault.get(entryId);
      if (!full) return;
      setEditId(full.id);
      setTitle(full.title);
      setOrigin(full.origin);
      setUsername(full.username);
      setPassword(full.password);
      setShowFormPassword(false);
      setNotes(full.notes ?? '');
      setTotpSecret(full.totpSecret ?? '');
      setShowForm(true);
      setView('entries');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.editEntry'));
    }
  };

  const handleSaveEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim() || !username.trim() || !password) return;
    setActionError('');
    try {
      await api.vault.save({
        id: editId,
        title: title.trim(),
        origin: origin.trim() || 'https://example.com',
        username: username.trim(),
        password,
        notes: notes.trim() || undefined,
        totpSecret: totpSecret.trim().replace(/\s+/g, '') || undefined,
      });
      setShowForm(false);
      setEditId(undefined);
      setTitle('');
      setOrigin('');
      setUsername('');
      setPassword('');
      setNotes('');
      setTotpSecret('');
      await loadVault();
      showToast(t('vault.saveEncrypted'), 'success');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
    }
  };

  const handleDeleteEntry = async (id: string) => {
    setActionError('');
    try {
      await api.vault.delete(id);
      setRevealed((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      await loadVault();
      showToast(t('common.delete'), 'info');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('common.delete'));
    }
  };

  const handleLock = async () => {
    setActionError('');
    try {
      await api.vault.lock();
      await loadVault();
      showToast(t('vault.lockedToast'), 'info');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.lock'));
    }
  };

  useEffect(() => {
    if (!status?.unlocked) return;
    const triggerAutoLock = () => {
      api.vault
        .lock()
        .then(() => loadVault())
        .catch((err) => {
          showToast(err instanceof Error ? err.message : t('vault.lock'), 'error');
        });
    };
    let timer = window.setTimeout(triggerAutoLock, autoLockMinutes * 60_000);
    const resetTimer = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(triggerAutoLock, autoLockMinutes * 60_000);
    };
    window.addEventListener('pointerdown', resetTimer);
    window.addEventListener('keydown', resetTimer);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pointerdown', resetTimer);
      window.removeEventListener('keydown', resetTimer);
    };
  }, [status?.unlocked, autoLockMinutes, api, loadVault, showToast, t]);

  const copySecret = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(`${label} · ${t('common.copy')} (30s)`, 'success');
      if (clipboardClearTimerRef.current !== null) {
        window.clearTimeout(clipboardClearTimerRef.current);
      }
      clipboardClearTimerRef.current = window.setTimeout(() => {
        navigator.clipboard.writeText('').catch(() => {
          showToast(t('common.actionFailed'), 'error');
        });
        clipboardClearTimerRef.current = null;
      }, 30_000);
    } catch {
      setActionError(`${t('common.copy')} — ${label}`);
    }
  };

  const toggleReveal = async (id: string) => {
    if (revealed[id]) {
      setRevealed((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      return;
    }
    setActionError('');
    try {
      const full = await api.vault.get(id);
      if (full) {
        setRevealed((prev) => ({ ...prev, [id]: full.password }));
      }
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.password'));
    }
  };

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

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome-muted text-[13px]">
        {t('vault.loading')}
      </div>
    );
  }

  if (!status.initialized || !status.unlocked) {
    return (
      <VaultUnlockScreen
        isSetup={!status.initialized}
        busy={busy}
        lockoutSecs={lockoutSecs}
        error={error}
        onSetError={setError}
        onSetup={handleSetup}
        onUnlock={handleUnlock}
      />
    );
  }

  const scoreColor =
    (health?.score ?? 100) >= 85
      ? 'text-[var(--aether-success-fg)]'
      : (health?.score ?? 100) >= 60
        ? 'text-[var(--aether-warning-fg)]'
        : 'text-[var(--aether-danger-fg)]';

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 className="text-lg font-bold flex items-center gap-2">
              <ShieldCheck className="w-5 h-5 text-[var(--aether-success-fg)]" />
              {t('vault.title')}
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-[11px] text-chrome-muted tabular-nums">
              <span>
                AES-256-GCM • {entries.length} {t('vault.entriesUnit')}
              </span>
              <span>•</span>
              <label
                className="inline-flex items-center gap-1.5"
                title={t('vault.autoLockBackendNote')}
              >
                <span>{t('vault.autoLock')}:</span>
                <select
                  aria-label={t('vault.autoLock')}
                  value={autoLockMinutes}
                  onChange={async (e) => {
                    const next = Number(e.target.value);
                    setAutoLockMinutes(next);
                    try {
                      localStorage.setItem(AUTO_LOCK_STORAGE_KEY, String(next));
                    } catch {
                      // ignore
                    }
                    try {
                      const updated = await api.vault.setAutoLock(next);
                      setStatus(updated);
                      await api.settings.update({ vaultAutoLockMinutes: next });
                      showToast(`${t('vault.autoLock')}: ${next} ${t('common.min')}`, 'info');
                    } catch {
                      showToast(t('common.actionFailed'), 'error');
                    }
                  }}
                  className="px-1.5 py-0.5 rounded-md bg-chrome-surface border border-chrome text-[11px] text-chrome"
                >
                  {AUTO_LOCK_OPTIONS.map((m) => (
                    <option key={m} value={m}>
                      {m} {t('common.min')}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <p className="text-[10px] text-chrome-muted mt-0.5">{t('vault.autoLockBackendNote')}</p>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                setGeneratorOpen((v) => {
                  const next = !v;
                  if (next && !generatedPreview) {
                    handleGenerate(false);
                  }
                  return next;
                });
              }}
              className={`flex items-center gap-1 px-3 py-1.5 rounded-lg border text-[12px] font-medium ${
                generatorOpen
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'bg-chrome-surface border-chrome hover:bg-chrome-hover'
              }`}
            >
              <Sliders className="w-3.5 h-3.5" />
              {t('vault.generate')}
            </button>
            <button
              type="button"
              onClick={openNewForm}
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium hover:opacity-90"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
            <button
              type="button"
              onClick={() => setChangeMasterOpen(true)}
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('vault.changeMaster')}
            </button>
            <button
              type="button"
              onClick={handleLock}
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
            >
              <Lock className="w-3.5 h-3.5" />
              {t('vault.lock')}
            </button>
          </div>
        </div>

        {/* Error banner */}
        {actionError && (
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/40 text-[var(--aether-danger-fg)] text-[12px]">
            <div className="flex items-center gap-2">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{actionError}</span>
            </div>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActionError('')}
              className="p-0.5 rounded hover:bg-rose-500/20"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* View Switcher: Credentials vs Health Dashboard */}
        <div className="flex items-center gap-1.5 border-b border-chrome pb-2">
          <button
            type="button"
            onClick={() => setView('entries')}
            className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-[12px] font-medium transition-colors ${
              view === 'entries'
                ? 'bg-accent-soft text-accent font-semibold'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <KeyRound className="w-3.5 h-3.5" />
            {t('vault.title')} ({entries.length})
          </button>
          <button
            type="button"
            onClick={() => {
              setView('health');
              loadHealth();
            }}
            className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-[12px] font-medium transition-colors ${
              view === 'health'
                ? 'bg-accent-soft text-accent font-semibold'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <Shield className="w-3.5 h-3.5" />
            {t('vault.healthTitle')}
            {health && (
              <span className={`font-mono font-bold tabular-nums ${scoreColor}`}>
                {health.score}%
              </span>
            )}
          </button>
        </div>

        {generatorOpen && (
          <Suspense fallback={null}>
            <VaultGeneratorDrawer
              genLength={genLength}
              genUpper={genUpper}
              genLower={genLower}
              genNumbers={genNumbers}
              genSymbols={genSymbols}
              generatedPreview={generatedPreview}
              showForm={showForm}
              onChangeLength={setGenLength}
              onChangeUpper={setGenUpper}
              onChangeLower={setGenLower}
              onChangeNumbers={setGenNumbers}
              onChangeSymbols={setGenSymbols}
              onGenerate={handleGenerate}
              onCopy={copySecret}
              onClose={() => setGeneratorOpen(false)}
            />
          </Suspense>
        )}

        {view === 'health' && (
          <Suspense fallback={null}>
            <VaultHealthPanel
              entries={entries}
              health={health}
              scoreColor={scoreColor}
              onEditEntry={openEditForm}
            />
          </Suspense>
        )}

        {view === 'entries' && (
          <>
            <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
              <Search className="w-4 h-4 text-chrome-muted shrink-0" />
              <input
                aria-label={t('vault.searchPlaceholder')}
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('vault.searchPlaceholder')}
                className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
              />
              {search.length > 0 && (
                <button
                  type="button"
                  aria-label={t('common.close')}
                  title={t('common.close')}
                  onClick={() => setSearch('')}
                  className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>

            {showForm && (
              <Suspense fallback={null}>
                <VaultEntryForm
                  editId={editId}
                  title={title}
                  origin={origin}
                  username={username}
                  password={password}
                  showFormPassword={showFormPassword}
                  notes={notes}
                  totpSecret={totpSecret}
                  onChangeTitle={setTitle}
                  onChangeOrigin={setOrigin}
                  onChangeUsername={setUsername}
                  onChangePassword={setPassword}
                  onToggleShowFormPassword={() => setShowFormPassword((v) => !v)}
                  onChangeNotes={setNotes}
                  onChangeTotpSecret={setTotpSecret}
                  onGeneratePassword={() => handleGenerate(true)}
                  onSubmit={handleSaveEntry}
                  onCancel={() => setShowForm(false)}
                />
              </Suspense>
            )}

            <div className="flex-1 overflow-y-auto space-y-2">
              {filtered.length === 0 ? (
                <div className="text-center py-12 text-chrome-muted text-[13px]">
                  {t('vault.empty')}
                </div>
              ) : (
                <Suspense fallback={null}>
                  {filtered.map((entry) => (
                    <VaultEntryCard
                      key={entry.id}
                      entry={entry}
                      totp={totpMap[entry.id]}
                      revealedPassword={revealed[entry.id]}
                      confirmingDelete={confirmDeleteId === entry.id}
                      onCopyUsername={() => copySecret(entry.username, t('vault.userBtn'))}
                      onCopyPassword={async () => {
                        try {
                          const full = await api.vault.get(entry.id);
                          if (full) await copySecret(full.password, t('vault.passBtn'));
                        } catch (err) {
                          setActionError(
                            err instanceof Error ? err.message : t('vault.password')
                          );
                        }
                      }}
                      onCopyTotp={(code) => copySecret(code, t('vault.totpCode'))}
                      onEdit={() => openEditForm(entry.id)}
                      onToggleReveal={() => toggleReveal(entry.id)}
                      onRequestDelete={() => setConfirmDeleteId(entry.id)}
                      onConfirmDelete={async () => {
                        setConfirmDeleteId(null);
                        await handleDeleteEntry(entry.id);
                      }}
                      onCancelDelete={() => setConfirmDeleteId(null)}
                    />
                  ))}
                </Suspense>
              )}
            </div>
          </>
        )}
      </div>

      {changeMasterOpen && (
        <Suspense fallback={null}>
          <VaultChangePasswordModal
            open={changeMasterOpen}
            onClose={() => setChangeMasterOpen(false)}
          />
        </Suspense>
      )}
    </div>
  );
};
