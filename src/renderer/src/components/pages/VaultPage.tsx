import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Copy,
  Edit2,
  Eye,
  EyeOff,
  FileText,
  KeyRound,
  Lock,
  Plus,
  RefreshCw,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  Trash2,
  Unlock,
  X,
} from 'lucide-react';
import type {
  TotpCode,
  VaultEntrySummary,
  VaultHealthReport,
  VaultStatus,
} from '@shared/security-types';
import { useSettings, useTelemetry } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

const MIN_MASTER_PASSWORD_LENGTH = 10;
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

function normalizeTimestampMs(ts?: number | null): number {
  if (!ts || !Number.isFinite(ts)) return 0;
  // Handle either Unix seconds or milliseconds
  return ts < 1_000_000_000_000 ? ts * 1000 : ts;
}

function scorePasswordStrength(pwd: string): {
  level: 0 | 1 | 2 | 3 | 4;
  bits: number;
} {
  if (!pwd) return { level: 0, bits: 0 };
  let pool = 0;
  const hasLower = /[a-z]/.test(pwd);
  const hasUpper = /[A-Z]/.test(pwd);
  const hasDigits = /[0-9]/.test(pwd);
  const hasSymbols = /[^A-Za-z0-9]/.test(pwd);
  if (hasLower) pool += 26;
  if (hasUpper) pool += 26;
  if (hasDigits) pool += 10;
  if (hasSymbols) pool += 24;
  const bits = pool > 0 ? Math.round(pwd.length * Math.log2(pool)) : 0;

  let score = 0;
  if (pwd.length >= MIN_MASTER_PASSWORD_LENGTH) score++;
  if (pwd.length >= 14) score++;
  if (hasLower && hasUpper) score++;
  if (hasDigits && hasSymbols) score++;
  else if ((hasDigits || hasSymbols) && pwd.length >= MIN_MASTER_PASSWORD_LENGTH) score++;

  const level = Math.min(4, Math.max(1, score)) as 1 | 2 | 3 | 4;
  return { level: pwd.length < MIN_MASTER_PASSWORD_LENGTH ? Math.min(level, 1) as 1 : level, bits };
}

function formatTotpDisplay(code: string): string {
  const clean = code.replace(/\s+/g, '');
  if (clean.length === 6) return `${clean.slice(0, 3)} ${clean.slice(3)}`;
  return clean;
}

export const VaultPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api } = useSettings();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [masterPassword, setMasterPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showMaster, setShowMaster] = useState(false);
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
    loadSavedAutoLockMinutes(15)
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

  const clipboardClearTimerRef = useRef<number | null>(null);

  // Clean up pending clipboard auto-clear timeout on unmount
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
      const lockedMs = normalizeTimestampMs(st.lockedUntil);
      const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
      setLockoutSecs(remaining);

      if (st.unlocked) {
        const list = await api.vault.list();
        setEntries(list);
        await Promise.all([
          refreshTotpCodes(list),
          api.vault
            .getHealth()
            .then(setHealth)
            .catch(() => {}),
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
  }, [api, refreshTotpCodes, t]);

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

  const masterStrength = useMemo(() => scorePasswordStrength(masterPassword), [masterPassword]);

  const genEntropyBits = useMemo(() => {
    let pool = 0;
    if (genLower) pool += 26;
    if (genUpper) pool += 26;
    if (genNumbers) pool += 10;
    if (genSymbols) pool += 22;
    if (pool === 0) pool = 26;
    return Math.round(genLength * Math.log2(pool));
  }, [genLength, genLower, genUpper, genNumbers, genSymbols]);

  const handleSetup = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    if (masterPassword.length < MIN_MASTER_PASSWORD_LENGTH) {
      setError(`≥ ${MIN_MASTER_PASSWORD_LENGTH} (${masterPassword.length}/${MIN_MASTER_PASSWORD_LENGTH})`);
      return;
    }
    if (masterPassword !== confirmPassword) {
      setError(`${t('vault.masterPlaceholder')} ≠ ${t('vault.confirmPlaceholder')}`);
      return;
    }
    setBusy(true);
    try {
      const ok = await api.vault.setup(masterPassword);
      if (ok) {
        setMasterPassword('');
        setConfirmPassword('');
        await loadVault();
        showToast(t('vault.title'), 'success');
      } else {
        setError(t('vault.createTitle'));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : t('vault.createTitle'));
    } finally {
      setBusy(false);
    }
  };

  const handleUnlock = async (e: React.FormEvent) => {
    e.preventDefault();
    if (lockoutSecs > 0) return;
    setError('');
    setBusy(true);
    try {
      const ok = await api.vault.unlock(masterPassword);
      if (ok) {
        setMasterPassword('');
        await loadVault();
      } else {
        const st = await api.vault.getStatus().catch(() => null);
        if (st) {
          setStatus(st);
          const lockedMs = normalizeTimestampMs(st.lockedUntil);
          const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
          setLockoutSecs(remaining);
          if (remaining > 0) {
            setError(t('vault.lockedOut', { secs: remaining }));
          } else {
            setError(t('vault.unlockTitle'));
          }
        } else {
          setError(t('vault.unlockTitle'));
        }
      }
    } catch (err) {
      const st = await api.vault.getStatus().catch(() => null);
      if (st) {
        setStatus(st);
        const lockedMs = normalizeTimestampMs(st.lockedUntil);
        const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
        setLockoutSecs(remaining);
        if (remaining > 0) {
          setError(t('vault.lockedOut', { secs: remaining }));
        } else {
          setError(err instanceof Error ? err.message : t('vault.unlockTitle'));
        }
      } else {
        setError(err instanceof Error ? err.message : t('vault.unlockTitle'));
      }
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
      showToast(t('vault.lock'), 'info');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.lock'));
    }
  };

  useEffect(() => {
    if (!status?.unlocked) return;
    let timer = window.setTimeout(() => {
      api.vault.lock().then(() => loadVault()).catch(() => {});
    }, autoLockMinutes * 60_000);
    const resetTimer = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        api.vault.lock().then(() => loadVault()).catch(() => {});
      }, autoLockMinutes * 60_000);
    };
    window.addEventListener('pointerdown', resetTimer);
    window.addEventListener('keydown', resetTimer);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pointerdown', resetTimer);
      window.removeEventListener('keydown', resetTimer);
    };
  }, [status?.unlocked, autoLockMinutes, api, loadVault]);

  const copySecret = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(`${label} · ${t('common.copy')} (30s)`, 'success');
      if (clipboardClearTimerRef.current !== null) {
        window.clearTimeout(clipboardClearTimerRef.current);
      }
      clipboardClearTimerRef.current = window.setTimeout(() => {
        navigator.clipboard.writeText('').catch(() => {});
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

  // Build deduplicated list of entries needing attention for the Health tab
  const healthIssueItems = useMemo(() => {
    if (!health) return [];
    const weakSet = new Set(health.weakIds ?? []);
    const reusedSet = new Set(health.reusedIds ?? []);
    const oldSet = new Set(health.oldIds ?? []);
    return entries
      .map((entry) => {
        const tags: Array<{ key: string; tone: string }> = [];
        if (weakSet.has(entry.id)) tags.push({ key: 'vault.healthWeak', tone: 'rose' });
        if (reusedSet.has(entry.id)) tags.push({ key: 'vault.healthReused', tone: 'amber' });
        if (oldSet.has(entry.id)) tags.push({ key: 'vault.healthOld', tone: 'orange' });
        if (!entry.hasTotp) tags.push({ key: 'vault.healthMissingTotp', tone: 'cyan' });
        return { entry, tags };
      })
      .filter((item) => item.tags.length > 0);
  }, [entries, health]);

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome-muted text-[13px]">
        {t('vault.loading')}
      </div>
    );
  }

  // Setup or Unlock screen
  if (!status.initialized || !status.unlocked) {
    const isSetup = !status.initialized;
    const strengthColors = [
      'bg-chrome-elevated',
      'bg-rose-500',
      'bg-amber-400',
      'bg-cyan-400',
      'bg-emerald-400',
    ];
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome p-6 overflow-y-auto">
        <div className="surface-popover w-full max-w-sm rounded-2xl bg-chrome-surface border border-chrome p-6 space-y-4">
          <div className="flex flex-col items-center text-center space-y-2">
            <div className="w-12 h-12 rounded-2xl bg-accent-soft flex items-center justify-center">
              <KeyRound className="w-6 h-6 text-accent" />
            </div>
            <h1 className="text-lg font-bold">
              {isSetup ? t('vault.createTitle') : t('vault.unlockTitle')}
            </h1>
            <p className="text-[12px] text-chrome-muted">{t('vault.desc')}</p>
          </div>

          {lockoutSecs > 0 && (
            <div className="flex items-center gap-2 px-3 py-2.5 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/40 text-[var(--aether-danger-fg)] text-[12px]">
              <AlertTriangle className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span className="tabular-nums">{t('vault.lockedOut', { secs: lockoutSecs })}</span>
            </div>
          )}

          <form onSubmit={isSetup ? handleSetup : handleUnlock} className="space-y-3">
            <div className="relative">
              <input
                type={showMaster ? 'text' : 'password'}
                autoFocus
                required
                disabled={busy || lockoutSecs > 0}
                value={masterPassword}
                onChange={(e) => setMasterPassword(e.target.value)}
                placeholder={t('vault.masterPlaceholder')}
                className="w-full px-3 py-2 pr-9 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent disabled:opacity-50"
              />
              <button
                type="button"
                onClick={() => setShowMaster((v) => !v)}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
              >
                {showMaster ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
              </button>
            </div>

            {isSetup && (
              <>
                {/* Live Strength Indicator & 10+ char counter */}
                <div className="space-y-1.5">
                  <div className="grid grid-cols-4 gap-1">
                    {[1, 2, 3, 4].map((seg) => (
                      <div
                        key={seg}
                        className={`h-1.5 rounded-full transition-colors ${
                          masterStrength.level >= seg
                            ? strengthColors[masterStrength.level]
                            : 'bg-chrome-elevated'
                        }`}
                      />
                    ))}
                  </div>
                  <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                    <span
                      className={
                        masterPassword.length >= MIN_MASTER_PASSWORD_LENGTH
                          ? 'text-emerald-400'
                          : 'text-amber-400'
                      }
                    >
                      {masterPassword.length} / {MIN_MASTER_PASSWORD_LENGTH}+
                    </span>
                    <span className="font-mono">{masterStrength.bits} bits</span>
                  </div>
                </div>

                <input
                  type={showMaster ? 'text' : 'password'}
                  required
                  disabled={busy}
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder={t('vault.confirmPlaceholder')}
                  className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
                />
              </>
            )}

            {error && (
              <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/30 text-[12px] text-[var(--aether-danger-fg)]">
                <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
                <span>{error}</span>
              </div>
            )}

            <button
              type="submit"
              disabled={
                busy ||
                lockoutSecs > 0 ||
                (isSetup && masterPassword.length < MIN_MASTER_PASSWORD_LENGTH)
              }
              className="w-full flex items-center justify-center gap-2 py-2.5 rounded-xl bg-accent text-white text-[13px] font-semibold hover:opacity-90 disabled:opacity-50"
            >
              <Unlock className="w-4 h-4" />
              {isSetup ? t('vault.initBtn') : t('vault.unlockBtn')}
            </button>
          </form>
        </div>
      </div>
    );
  }

  const scoreColor =
    (health?.score ?? 100) >= 85
      ? 'text-emerald-400'
      : (health?.score ?? 100) >= 60
        ? 'text-amber-400'
        : 'text-rose-400';

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 className="text-lg font-bold flex items-center gap-2">
              <ShieldCheck className="w-5 h-5 text-emerald-400" />
              {t('vault.title')}
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-[11px] text-chrome-muted tabular-nums">
              <span>
                AES-256-GCM • {entries.length}
              </span>
              <span>•</span>
              <label className="inline-flex items-center gap-1.5">
                <span>{t('vault.autoLock')}:</span>
                <select
                  aria-label={t('vault.autoLock')}
                  value={autoLockMinutes}
                  onChange={(e) => {
                    const next = Number(e.target.value);
                    setAutoLockMinutes(next);
                    try {
                      localStorage.setItem(AUTO_LOCK_STORAGE_KEY, String(next));
                    } catch {
                      // ignore
                    }
                    showToast(`${t('vault.autoLock')}: ${next} ${t('common.min')}`, 'info');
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
              className="flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium hover:opacity-90"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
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

        {/* Password Generator Drawer */}
        {generatorOpen && (
          <div className="surface-popover rounded-2xl bg-chrome-surface border border-accent/60 p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[13px] font-semibold">
                <Sliders className="w-4 h-4 text-accent" />
                <span>{t('vault.generate')}</span>
                <span
                  className={`px-2 py-0.5 rounded-full text-[10px] font-mono font-semibold ${
                    genEntropyBits >= 80
                      ? 'bg-emerald-500/15 text-emerald-400'
                      : genEntropyBits >= 55
                        ? 'bg-amber-500/15 text-amber-400'
                        : 'bg-rose-500/15 text-rose-400'
                  }`}
                >
                  {genEntropyBits} bits
                </span>
              </div>
              <button
                type="button"
                onClick={() => setGeneratorOpen(false)}
                className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex items-center gap-2">
              <div className="flex-1 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome font-mono text-[13px] select-all truncate">
                {generatedPreview || '—'}
              </div>
              <button
                type="button"
                onClick={() => handleGenerate(showForm)}
                className="inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 text-[12px] font-semibold shrink-0"
              >
                <RefreshCw className="w-3.5 h-3.5" />
                {t('vault.generate')}
              </button>
              {generatedPreview && (
                <button
                  type="button"
                  onClick={() => copySecret(generatedPreview, t('vault.password'))}
                  className="inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-accent text-white text-[12px] font-semibold shrink-0"
                >
                  <Copy className="w-3.5 h-3.5" />
                  {t('common.copy')}
                </button>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-4 text-[11px] text-chrome-muted">
              <label className="flex items-center gap-2">
                <span>
                  {t('vault.length')}: <strong className="text-chrome tabular-nums">{genLength}</strong>
                </span>
                <input
                  type="range"
                  min={8}
                  max={64}
                  value={genLength}
                  onChange={(e) => setGenLength(Number(e.target.value))}
                  className="accent-[var(--aether-accent)]"
                />
              </label>
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genUpper}
                  onChange={(e) => setGenUpper(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                A–Z
              </label>
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genLower}
                  onChange={(e) => setGenLower(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                a–z
              </label>
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genNumbers}
                  onChange={(e) => setGenNumbers(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                {t('vault.numbers')} (0–9)
              </label>
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={genSymbols}
                  onChange={(e) => setGenSymbols(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                {t('vault.symbols')} (!@#)
              </label>
            </div>
          </div>
        )}

        {/* Password Health Dashboard Tab */}
        {view === 'health' && (
          <div className="flex-1 overflow-y-auto space-y-4">
            <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-5 space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-4">
                <div>
                  <div className="text-[11px] uppercase tracking-wider text-chrome-muted">
                    {t('vault.healthScore')}
                  </div>
                  <div className={`text-4xl font-bold tabular-nums ${scoreColor}`}>
                    {health ? `${health.score}/100` : '—'}
                  </div>
                </div>
                <div className="flex-1 min-w-[200px] max-w-md space-y-1.5">
                  <div className="h-2.5 rounded-full bg-chrome-bg overflow-hidden border border-chrome">
                    <div
                      className={`h-full transition-[width] duration-150 ${
                        (health?.score ?? 100) >= 85
                          ? 'bg-emerald-400'
                          : (health?.score ?? 100) >= 60
                            ? 'bg-amber-400'
                            : 'bg-rose-500'
                      }`}
                      style={{ width: `${health?.score ?? 0}%` }}
                    />
                  </div>
                  <div className="text-[11px] text-chrome-muted">
                    {health && health.score >= 95 && healthIssueItems.length === 0
                      ? t('vault.healthClean')
                      : `${entries.length} · ${health?.totpEnabledCount ?? entries.filter((e) => e.hasTotp).length} ${t('vault.totpBadge')}`}
                  </div>
                </div>
              </div>

              <div className="grid grid-cols-2 sm:grid-cols-5 gap-2.5">
                <HealthStat
                  label={t('vault.healthWeak')}
                  count={health?.weakCount ?? 0}
                  tone="rose"
                />
                <HealthStat
                  label={t('vault.healthShort')}
                  count={health?.shortCount ?? 0}
                  tone="amber"
                />
                <HealthStat
                  label={t('vault.healthReused')}
                  count={health?.reusedCount ?? 0}
                  tone="orange"
                />
                <HealthStat
                  label={t('vault.healthOld')}
                  count={health?.oldCount ?? 0}
                  tone="amber"
                />
                <HealthStat
                  label={t('vault.healthMissingTotp')}
                  count={health?.missingTotpCount ?? 0}
                  tone="cyan"
                />
              </div>
            </div>

            {healthIssueItems.length === 0 ? (
              <div className="surface-specular rounded-2xl bg-[var(--aether-success-bg)] border border-emerald-500/30 p-6 flex items-center gap-3 text-[var(--aether-success-fg)]">
                <CheckCircle2 className="w-6 h-6 text-emerald-400 shrink-0" />
                <div className="text-[13px] font-medium">{t('vault.healthClean')}</div>
              </div>
            ) : (
              <div className="space-y-2">
                {healthIssueItems.map(({ entry, tags }) => (
                  <div
                    key={entry.id}
                    className="p-3.5 rounded-xl bg-chrome-surface border border-chrome flex flex-wrap items-center justify-between gap-3"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="text-[13px] font-semibold truncate">{entry.title}</div>
                      <div className="text-[11px] text-chrome-muted truncate">
                        {entry.username} • {entry.origin}
                      </div>
                      <div className="flex flex-wrap gap-1.5 mt-1.5">
                        {tags.map((tag) => (
                          <span
                            key={tag.key}
                            className={`px-2 py-0.5 rounded-md text-[10px] font-semibold ${
                              tag.tone === 'rose'
                                ? 'bg-rose-500/15 text-rose-400'
                                : tag.tone === 'cyan'
                                  ? 'bg-cyan-500/15 text-cyan-400'
                                  : 'bg-amber-500/15 text-amber-400'
                            }`}
                          >
                            {t(tag.key)}
                          </span>
                        ))}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => openEditForm(entry.id)}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[12px] font-medium shrink-0"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                      {t('common.edit')}
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {/* Credentials Tab */}
        {view === 'entries' && (
          <>
            {/* Search */}
            <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
              <Search className="w-4 h-4 text-chrome-muted" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('vault.searchPlaceholder')}
                className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
              />
            </div>

            {/* Add/Edit Form with Notes, TOTP Secret & Password Generator */}
            {showForm && (
              <form
                onSubmit={handleSaveEntry}
                className="surface-specular p-4 rounded-2xl bg-chrome-surface border border-accent space-y-3"
              >
                <div className="flex items-center justify-between">
                  <div className="text-[13px] font-semibold">
                    {editId ? t('vault.editEntry') : t('vault.newEntry')}
                  </div>
                  <button
                    type="button"
                    onClick={() => setShowForm(false)}
                    className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <input
                    required
                    value={title}
                    onChange={(e) => setTitle(e.target.value)}
                    placeholder={t('vault.siteTitle')}
                    className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <input
                    value={origin}
                    onChange={(e) => setOrigin(e.target.value)}
                    placeholder={t('vault.origin')}
                    className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <input
                    required
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    placeholder={t('vault.username')}
                    className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <div className="flex gap-1.5">
                    <div className="relative flex-1">
                      <input
                        required
                        type={showFormPassword ? 'text' : 'password'}
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        placeholder={t('vault.password')}
                        className="w-full px-3 py-1.5 pr-8 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                      />
                      <button
                        type="button"
                        onClick={() => setShowFormPassword((v) => !v)}
                        className="absolute right-2 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
                      >
                        {showFormPassword ? (
                          <EyeOff className="w-3.5 h-3.5" />
                        ) : (
                          <Eye className="w-3.5 h-3.5" />
                        )}
                      </button>
                    </div>
                    <button
                      type="button"
                      onClick={() => handleGenerate(true)}
                      title={t('vault.generate')}
                      className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 text-[11px] font-medium shrink-0"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      {t('vault.generate')}
                    </button>
                  </div>
                </div>

                {/* Optional TOTP 2FA Secret & Notes */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <input
                    value={totpSecret}
                    onChange={(e) => setTotpSecret(e.target.value)}
                    placeholder={t('vault.totpSecret')}
                    className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                  />
                  <input
                    value={notes}
                    onChange={(e) => setNotes(e.target.value)}
                    placeholder={t('notes.title')}
                    className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                </div>

                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setShowForm(false)}
                    className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="submit"
                    className="px-3.5 py-1.5 rounded-lg bg-accent text-white text-[12px] font-semibold"
                  >
                    {t('vault.saveEncrypted')}
                  </button>
                </div>
              </form>
            )}

            {/* Credentials List */}
            <div className="flex-1 overflow-y-auto space-y-2">
              {filtered.length === 0 ? (
                <div className="text-center py-12 text-chrome-muted text-[13px]">
                  {t('vault.empty')}
                </div>
              ) : (
                filtered.map((entry) => {
                  const totp = totpMap[entry.id];
                  const totpPeriod = totp?.period || 30;
                  const totpPct = totp
                    ? Math.max(0, Math.min(100, (totp.remainingSecs / totpPeriod) * 100))
                    : 0;

                  return (
                    <div
                      key={entry.id}
                      className="p-3.5 rounded-xl bg-chrome-surface border border-chrome space-y-2.5"
                    >
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="text-[13px] font-semibold truncate">
                              {entry.title}
                            </span>
                            {entry.hasTotp && (
                              <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-400 text-[10px] font-semibold shrink-0">
                                {t('vault.totpBadge')}
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] text-chrome-muted truncate">
                            {entry.username} • {entry.origin}
                          </div>
                          {entry.notes && (
                            <div className="mt-1 flex items-center gap-1 text-[11px] text-chrome-muted truncate">
                              <FileText className="w-3 h-3 shrink-0 opacity-70" />
                              <span className="truncate">{entry.notes}</span>
                            </div>
                          )}
                          {revealed[entry.id] && (
                            <div className="mt-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome font-mono text-[12px] text-emerald-400 select-text inline-block">
                              {revealed[entry.id]}
                            </div>
                          )}
                        </div>

                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            title={`${t('common.copy')} ${t('vault.userBtn')}`}
                            onClick={() => copySecret(entry.username, t('vault.userBtn'))}
                            className="px-2 py-1 rounded-lg bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[11px]"
                          >
                            {t('vault.userBtn')}
                          </button>
                          <button
                            type="button"
                            title={`${t('common.copy')} ${t('vault.passBtn')}`}
                            onClick={async () => {
                              try {
                                const full = await api.vault.get(entry.id);
                                if (full) await copySecret(full.password, t('vault.passBtn'));
                              } catch (err) {
                                setActionError(
                                  err instanceof Error ? err.message : t('vault.password')
                                );
                              }
                            }}
                            className="flex items-center gap-1 px-2 py-1 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
                          >
                            <Copy className="w-3 h-3" />
                            {t('vault.passBtn')}
                          </button>
                          <button
                            type="button"
                            title={t('common.edit')}
                            onClick={() => openEditForm(entry.id)}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Edit2 className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title={t('vault.password')}
                            onClick={() => toggleReveal(entry.id)}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            {revealed[entry.id] ? (
                              <EyeOff className="w-3.5 h-3.5" />
                            ) : (
                              <Eye className="w-3.5 h-3.5" />
                            )}
                          </button>
                          {confirmDeleteId === entry.id ? (
                            <div className="inline-flex items-center gap-1 ml-1">
                              <button
                                type="button"
                                onClick={async () => {
                                  setConfirmDeleteId(null);
                                  await handleDeleteEntry(entry.id);
                                }}
                                className="px-2 py-1 rounded-lg bg-rose-600 text-white hover:bg-rose-500 text-[11px] font-semibold"
                              >
                                {t('vault.confirmDelete')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteId(null)}
                                className="px-2 py-1 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[11px]"
                              >
                                {t('common.cancel')}
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              aria-label={t('common.delete')}
                              title={t('common.delete')}
                              onClick={() => setConfirmDeleteId(entry.id)}
                              className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>

                      {/* Live 6-digit TOTP 2FA bar */}
                      {entry.hasTotp && totp && (
                        <div className="flex items-center justify-between gap-3 pt-2 border-t border-chrome">
                          <div className="flex items-center gap-3 min-w-0 flex-1">
                            <span className="text-[11px] text-chrome-muted shrink-0">
                              {t('vault.totpCode')}
                            </span>
                            <span className="font-mono text-[15px] font-bold tracking-widest text-accent tabular-nums">
                              {formatTotpDisplay(totp.code)}
                            </span>
                            <div className="flex-1 max-w-[140px] space-y-0.5">
                              <div className="h-1.5 rounded-full bg-chrome-bg overflow-hidden">
                                <div
                                  className={`h-full transition-[width] duration-300 ${
                                    totp.remainingSecs <= 5 ? 'bg-rose-400' : 'bg-emerald-400'
                                  }`}
                                  style={{ width: `${totpPct}%` }}
                                />
                              </div>
                            </div>
                            <span className="inline-flex items-center gap-1 text-[10px] font-mono text-chrome-muted tabular-nums shrink-0">
                              <Clock className="w-3 h-3" />
                              {t('vault.totpExpires', { secs: totp.remainingSecs })}
                            </span>
                          </div>
                          <button
                            type="button"
                            onClick={() => copySecret(totp.code, t('vault.totpCode'))}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 text-[11px] font-medium shrink-0"
                          >
                            <Copy className="w-3 h-3" />
                            {t('vault.totpCopy')}
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
};

const HealthStat: React.FC<{
  label: string;
  count: number;
  tone: 'rose' | 'amber' | 'orange' | 'cyan';
}> = ({ label, count, tone }) => {
  const toneClass =
    count === 0
      ? 'text-emerald-400'
      : tone === 'rose'
        ? 'text-rose-400'
        : tone === 'cyan'
          ? 'text-cyan-400'
          : tone === 'orange'
            ? 'text-orange-400'
            : 'text-amber-400';

  return (
    <div className="p-3 rounded-xl bg-chrome-bg border border-chrome space-y-1">
      <div className={`text-lg font-bold tabular-nums ${toneClass}`}>{count}</div>
      <div className="text-[11px] text-chrome-muted leading-tight">{label}</div>
    </div>
  );
};
