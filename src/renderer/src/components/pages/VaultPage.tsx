import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Copy,
  Edit2,
  Eye,
  EyeOff,
  FileText,
  Fingerprint,
  Globe,
  KeyRound,
  Lock,
  Plus,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  Trash2,
  X,
} from 'lucide-react';
import type {
  TotpCode,
  VaultBreachReport,
  VaultEntrySummary,
  VaultHealthReport,
  VaultHelloStatus,
  VaultStatus,
} from '@shared/security-types';
import { useApi, useSettingsCore, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { clipboardAutoClear, flushClipboardAutoClear } from '../../utils/clipboard';
import { useVirtualList } from '../../hooks/useVirtualList';
import { VaultUnlockScreen } from '../vault/VaultUnlockScreen';
import { TotpCountdownRing } from '../vault/TotpCountdownRing';
import { normalizeVaultOrigin } from '../vault/VaultEntryForm';
import {
  NEVER_SAVE_CHANGED_EVENT,
  clearNeverSaveOrigins,
  formatTotpDisplay,
  loadNeverSaveOrigins,
  normalizeTimestampMs,
  removeNeverSaveOrigin,
} from '../vault/vaultUtils';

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

const AUTO_LOCK_OPTIONS = [0, 1, 5, 15, 30, 60] as const;

type VaultView = 'entries' | 'health';

const TotpCodeDisplay: React.FC<{
  totp: TotpCode;
  expiresAtMs?: number;
  copied: boolean;
  onCopy: (code: string) => void;
}> = React.memo(({ totp, expiresAtMs, copied, onCopy }) => {
  const { t } = useI18n();
  const period = totp.period || 30;

  return (
    <div className="rounded-xl bg-chrome-bg border border-chrome p-3.5 flex items-center justify-between gap-3">
      <div className="flex items-center gap-3 min-w-0">
        <TotpCountdownRing
          remainingSecs={totp.remainingSecs}
          expiresAtMs={expiresAtMs}
          period={period}
          size={36}
        />
        <div className="min-w-0">
          <div className="text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('vault.totpCode')}
          </div>
          <div className="font-mono text-xl font-bold tracking-[0.2em] text-accent tabular-nums mt-0.5">
            {formatTotpDisplay(totp.code)}
          </div>
        </div>
      </div>
      <button
        type="button"
        onClick={() => onCopy(totp.code)}
        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] hover:opacity-90 text-[11.5px] font-semibold shrink-0"
      >
        {copied ? (
          <Check className="w-3.5 h-3.5" />
        ) : (
          <Copy className="w-3.5 h-3.5" />
        )}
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

  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [helloStatus, setHelloStatus] = useState<VaultHelloStatus | null>(null);
  const [helloBusy, setHelloBusy] = useState(false);
  const [error, setError] = useState('');
  const [actionError, setActionError] = useState('');
  const [busy, setBusy] = useState(false);

  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [selectedEntryId, setSelectedEntryId] = useState<string | null>(null);
  const selectedEntryIdRef = useRef<string | null>(selectedEntryId);
  selectedEntryIdRef.current = selectedEntryId;
  const [health, setHealth] = useState<VaultHealthReport | null>(null);
  const [breachReport, setBreachReport] = useState<VaultBreachReport | null>(null);
  const [checkingBreaches, setCheckingBreaches] = useState(false);
  const [breachError, setBreachError] = useState(false);
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());
  const [view, setView] = useState<VaultView>('entries');
  const [search, setSearch] = useState('');
  const [revealed, setRevealed] = useState<Record<string, string>>({});
  const [totpMap, setTotpMap] = useState<Record<string, TotpCode>>({});
  const [totpExpiresAtMap, setTotpExpiresAtMap] = useState<Record<string, number>>({});
  const [lockoutSecs, setLockoutSecs] = useState(0);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [detailCopied, setDetailCopied] = useState<'user' | 'pass' | 'totp' | null>(null);
  const detailCopyTimerRef = useRef<number | null>(null);
  const [autoLockMinutes, setAutoLockMinutes] = useState<number>(
    () => settings.vaultAutoLockMinutes ?? 15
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

  const entriesRef = useRef<VaultEntrySummary[]>(entries);
  entriesRef.current = entries;
  const viewRef = useRef<VaultView>(view);
  viewRef.current = view;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const tRef = useRef(t);
  tRef.current = t;
  const revealedRef = useRef(revealed);
  revealedRef.current = revealed;
  const totpMapRef = useRef(totpMap);
  totpMapRef.current = totpMap;
  const showFormRef = useRef(showForm);
  showFormRef.current = showForm;
  const editIdRef = useRef(editId);
  editIdRef.current = editId;
  const lockedUntilMsRef = useRef(0);
  const totpExpiresAtRef = useRef<Record<string, number>>({});
  const activeTotpTargetsRef = useRef<VaultEntrySummary[]>([]);
  const revealTimersRef = useRef<Record<string, number>>({});
  const wasUnlockedRef = useRef(false);
  const authTransitioningRef = useRef(false);
  const loadVaultPromiseRef = useRef<Promise<void> | null>(null);
  const mountedRef = useRef(true);
  const handledActionUrlRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    const syncNeverSave = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
    window.addEventListener('storage', syncNeverSave);
    return () => {
      mountedRef.current = false;
      window.removeEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
      window.removeEventListener('storage', syncNeverSave);
      if (detailCopyTimerRef.current !== null) {
        window.clearTimeout(detailCopyTimerRef.current);
      }
      for (const timerId of Object.values(revealTimersRef.current)) {
        window.clearTimeout(timerId);
      }
      revealTimersRef.current = {};
    };
  }, []);

  useEffect(() => {
    if (typeof settings.vaultAutoLockMinutes === 'number' && settings.vaultAutoLockMinutes >= 0) {
      setAutoLockMinutes(settings.vaultAutoLockMinutes);
    }
  }, [settings.vaultAutoLockMinutes]);

  const flashDetailCopy = useCallback((field: 'user' | 'pass' | 'totp') => {
    setDetailCopied(field);
    if (detailCopyTimerRef.current !== null) {
      window.clearTimeout(detailCopyTimerRef.current);
    }
    detailCopyTimerRef.current = window.setTimeout(() => {
      setDetailCopied(null);
      detailCopyTimerRef.current = null;
    }, 1600);
  }, []);

  const closeForm = useCallback(() => {
    handledActionUrlRef.current = null;
    setShowForm(false);
    setShowFormPassword(false);
    setEditId(undefined);
    setTitle('');
    setOrigin('');
    setUsername('');
    setPassword('');
    setNotes('');
    setTotpSecret('');
  }, []);

  const wipeUnlockedState = useCallback(() => {
    void flushClipboardAutoClear();
    for (const timerId of Object.values(revealTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    revealTimersRef.current = {};
    setEntries([]);
    setSelectedEntryId(null);
    setRevealed({});
    setTotpMap({});
    setTotpExpiresAtMap({});
    totpExpiresAtRef.current = {};
    setHealth(null);
    setBreachReport(null);
    setBreachError(false);
    closeForm();
    setGeneratorOpen(false);
    setConfirmDeleteId(null);
    setGeneratedPreview('');
    setChangeMasterOpen(false);
  }, [closeForm]);

  const refreshTotpCodes = useCallback(
    async (list: VaultEntrySummary[]) => {
      const withTotp = list.filter((e) => e.hasTotp);
      if (withTotp.length === 0) {
        return;
      }
      const startMs = Date.now();
      for (const entry of withTotp) {
        totpExpiresAtRef.current[entry.id] = startMs + 5000;
      }
      const results = await Promise.all(
        withTotp.map(async (entry) => {
          try {
            const code = await api.vault.getTotp(entry.id);
            return [entry.id, code, Date.now()] as const;
          } catch {
            return [entry.id, null, Date.now()] as const;
          }
        })
      );
      if (!mountedRef.current) return;
      for (const [id, code] of results) {
        if (!code) {
          totpExpiresAtRef.current[id] = 0;
        }
      }
      const expiresUpdates: Record<string, number> = {};
      setTotpMap((prev) => {
        const next: Record<string, TotpCode> = { ...prev };
        for (const [id, code, fetchedAt] of results) {
          if (code) {
            next[id] = code;
            const period = code.period || 30;
            const fetchedSec = Math.floor(fetchedAt / 1000);
            const remaining = code.remainingSecs > 0 ? code.remainingSecs : period - (fetchedSec % period);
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

  const loadHealth = useCallback(async () => {
    try {
      const report = await api.vault.getHealth();
      setHealth(report);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : tRef.current('vault.healthTitle'));
    }
  }, [api]);

  const loadVault = useCallback(async () => {
    if (loadVaultPromiseRef.current) {
      return loadVaultPromiseRef.current;
    }
    const task = (async () => {
      try {
        const st = await api.vault.getStatus();
        setStatus(st);
        if (typeof api.vault.helloStatus === 'function') {
          void api.vault
            .helloStatus()
            .then((hs) => {
              if (mountedRef.current) setHelloStatus(hs);
            })
            .catch(() => {});
        }
        wasUnlockedRef.current = Boolean(st.unlocked);
        if (typeof st.autoLockMinutes === 'number' && st.autoLockMinutes >= 0) {
          setAutoLockMinutes(st.autoLockMinutes);
        }
        const lockedMs = normalizeTimestampMs(st.lockedUntil);
        lockedUntilMsRef.current = lockedMs;
        const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
        setLockoutSecs(remaining);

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
          const activeTotpIds = new Set(list.filter((e) => e.hasTotp).map((e) => e.id));
          for (const id of Object.keys(totpExpiresAtRef.current)) {
            if (!activeTotpIds.has(id)) {
              delete totpExpiresAtRef.current[id];
            }
          }
          setTotpMap((prev) => {
            const next: Record<string, TotpCode> = {};
            for (const [id, item] of Object.entries(prev)) {
              if (activeTotpIds.has(id)) next[id] = item;
            }
            return next;
          });
          setTotpExpiresAtMap((prev) => {
            const next: Record<string, number> = {};
            for (const [id, exp] of Object.entries(prev)) {
              if (activeTotpIds.has(id)) next[id] = exp;
            }
            return next;
          });
          const initialVisible = list.slice(0, 14);
          const selectedObj = nextSelectedId ? list.find((item) => item.id === nextSelectedId) : undefined;
          const initialTotpTargets = selectedObj && !initialVisible.some((e) => e.id === selectedObj.id)
            ? [...initialVisible, selectedObj]
            : initialVisible;
          await Promise.all([
            viewRef.current === 'entries' ? refreshTotpCodes(initialTotpTargets) : Promise.resolve(),
            api.vault.getHealth().then(setHealth).catch((err) => {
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
  }, [api, refreshTotpCodes, wipeUnlockedState]);

  useEffect(() => {
    void loadVault();
  }, [loadVault]);

  // Subscribe to backend auto-lock / status broadcasts (`IPC_EVENTS.VAULT_STATUS`)
  useEffect(() => {
    return api.on.vaultStatus((nextStatus) => {
      setStatus(nextStatus);
      if (typeof api.vault.helloStatus === 'function') {
        void api.vault
          .helloStatus()
          .then((hs) => {
            if (mountedRef.current) setHelloStatus(hs);
          })
          .catch(() => {});
      }
      if (typeof nextStatus.autoLockMinutes === 'number' && nextStatus.autoLockMinutes >= 0) {
        setAutoLockMinutes(nextStatus.autoLockMinutes);
      }
      const lockedMs = normalizeTimestampMs(nextStatus.lockedUntil);
      lockedUntilMsRef.current = lockedMs;
      const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
      setLockoutSecs(remaining);
      if (!nextStatus.unlocked) {
        wasUnlockedRef.current = false;
        wipeUnlockedState();
      } else if (!wasUnlockedRef.current && nextStatus.unlocked) {
        wasUnlockedRef.current = true;
        if (!authTransitioningRef.current) {
          void loadVault();
        }
      }
    });
  }, [api, loadVault, wipeUnlockedState]);

  // Brute-force lockout countdown (runs ONLY while locked out -> 0% idle CPU)
  useEffect(() => {
    if (lockoutSecs <= 0) return;
    const timer = window.setInterval(() => {
      const remaining =
        lockedUntilMsRef.current > Date.now()
          ? Math.ceil((lockedUntilMsRef.current - Date.now()) / 1000)
          : 0;
      setLockoutSecs(remaining);
      if (remaining <= 0) {
        window.clearInterval(timer);
        void loadVault();
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [lockoutSecs > 0, loadVault]);

  // Background TOTP rollover watcher for visible/selected entries (no root 1s state ticks)
  const hasTotpEntries = useMemo(() => entries.some((e) => e.hasTotp), [entries]);
  useEffect(() => {
    if (!status?.unlocked || view !== 'entries' || !hasTotpEntries) return;
    let timer: number | null = null;
    let cancelled = false;

    const scheduleCheck = () => {
      if (cancelled) return;
      const nowMs = Date.now();
      const targets = activeTotpTargetsRef.current.filter((entry) => entry.hasTotp);
      const expired = targets.filter(
        (entry) => (totpExpiresAtRef.current[entry.id] ?? 0) <= nowMs
      );
      if (expired.length > 0) {
        for (const entry of expired) {
          totpExpiresAtRef.current[entry.id] = nowMs + 2000;
        }
        void refreshTotpCodes(expired);
      }
      let nextExpiry = nowMs + 5000;
      for (const entry of targets) {
        const exp = totpExpiresAtRef.current[entry.id] ?? 0;
        if (exp > nowMs && exp < nextExpiry) {
          nextExpiry = exp;
        }
      }
      const delay = Math.max(250, Math.min(5000, nextExpiry - nowMs + 25));
      timer = window.setTimeout(scheduleCheck, delay);
    };

    scheduleCheck();
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [status?.unlocked, view, hasTotpEntries, refreshTotpCodes]);

  const handleSetup = async (masterPassword: string): Promise<boolean> => {
    setError('');
    setBusy(true);
    authTransitioningRef.current = true;
    try {
      const ok = await api.vault.setup(masterPassword);
      if (ok) {
        wasUnlockedRef.current = true;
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
      authTransitioningRef.current = false;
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
    authTransitioningRef.current = true;
    try {
      const ok = await api.vault.unlock(masterPassword);
      if (ok) {
        wasUnlockedRef.current = true;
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
      authTransitioningRef.current = false;
      setBusy(false);
    }
  };

  const handleUnlockHello = async (): Promise<boolean> => {
    if (lockoutSecs > 0 || typeof api.vault.unlockHello !== 'function') return false;
    setError('');
    setBusy(true);
    authTransitioningRef.current = true;
    try {
      const ok = await api.vault.unlockHello();
      if (ok) {
        wasUnlockedRef.current = true;
        await loadVault();
        showToast(t('vault.unlockedToast'), 'success');
        return true;
      }
      await applyLockoutError(t('vault.helloFailedFallback'));
      return false;
    } catch (err) {
      await applyLockoutError(err instanceof Error ? err.message : t('vault.helloFailedFallback'));
      return false;
    } finally {
      authTransitioningRef.current = false;
      setBusy(false);
    }
  };

  const handleToggleHello = async () => {
    if (helloBusy || !helloStatus?.available) return;
    setActionError('');
    setHelloBusy(true);
    try {
      if (helloStatus.enabled) {
        if (typeof api.vault.helloDisable === 'function') {
          const next = await api.vault.helloDisable();
          setHelloStatus(next);
          showToast(t('vault.helloDisabledToast'), 'info');
        }
      } else if (typeof api.vault.helloEnable === 'function') {
        const next = await api.vault.helloEnable();
        setHelloStatus(next);
        if (next.enabled) {
          showToast(t('vault.helloEnabledToast'), 'success');
        }
      }
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.helloFailedFallback'));
    } finally {
      setHelloBusy(false);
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

  const openNewForm = useCallback(() => {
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
  }, []);

  useEffect(() => {
    const targetUrl = propUrl ?? (!compact ? activeTab?.url : undefined);
    if (!status?.unlocked || !targetUrl) return;
    const url = targetUrl;
    if (!url.toLowerCase().startsWith('aether://vault')) return;
    const qIdx = url.indexOf('?');
    if (qIdx === -1) return;
    const params = new URLSearchParams(url.slice(qIdx + 1).split('#')[0]);
    if (params.get('action') === 'new' && handledActionUrlRef.current !== url) {
      handledActionUrlRef.current = url;
      openNewForm();
    }
  }, [compact, propUrl, status?.unlocked, activeTab?.url, openNewForm]);

  const openEditForm = useCallback(
    async (entryId: string) => {
      setActionError('');
      try {
        const full = await api.vault.get(entryId);
        if (!full) return;
        setSelectedEntryId(full.id);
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
        setActionError(err instanceof Error ? err.message : tRef.current('vault.editEntry'));
      }
    },
    [api]
  );

  const handleSaveEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim()) {
      setActionError(t('vault.siteTitle'));
      return;
    }
    if (!username.trim()) {
      setActionError(t('vault.username'));
      return;
    }
    if (!password) {
      setActionError(t('vault.password'));
      return;
    }
    const normalizedOrigin = normalizeVaultOrigin(origin);
    if (normalizedOrigin === null) {
      setActionError(t('vault.origin'));
      return;
    }
    setActionError('');
    const cleanedTotp = /^otpauth:\/\//i.test(totpSecret.trim())
      ? totpSecret.trim()
      : totpSecret.trim().replace(/\s+/g, '');
    try {
      await api.vault.save({
        id: editId,
        title: title.trim(),
        origin: normalizedOrigin,
        username: username.trim(),
        password,
        notes: notes.trim() || undefined,
        totpSecret: cleanedTotp || undefined,
      });
      setBreachReport(null);
      setBreachError(false);
      closeForm();
      await loadVault();
      showToast(t('vault.saveEncrypted'), 'success');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
    }
  };

  const handleDeleteEntry = useCallback(
    async (id: string) => {
      setActionError('');
      try {
        await api.vault.delete(id);
        setBreachReport(null);
        setBreachError(false);
        if (revealTimersRef.current[id] !== undefined) {
          window.clearTimeout(revealTimersRef.current[id]);
          delete revealTimersRef.current[id];
        }
        setRevealed((prev) => {
          const next = { ...prev };
          delete next[id];
          return next;
        });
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
    [api, closeForm, loadVault]
  );

  const handleLock = async () => {
    setActionError('');
    try {
      await flushClipboardAutoClear();
      await api.vault.lock();
      await loadVault();
      showToast(t('vault.lockedToast'), 'info');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.lock'));
    }
  };

  const copySecret = useCallback(
    async (text: string, label: string): Promise<boolean> => {
      const ok = await clipboardAutoClear(text, 30_000);
      if (ok) {
        showToastRef.current(`${label} · ${tRef.current('common.copy')} (30s)`, 'success');
      } else {
        setActionError(`${tRef.current('common.copy')} — ${label}`);
      }
      return ok;
    },
    []
  );

  const handleCopyTotp = useCallback(
    async (code: string): Promise<boolean> => {
      const ok = await copySecret(code, tRef.current('vault.totpCode'));
      if (ok) flashDetailCopy('totp');
      return ok;
    },
    [copySecret, flashDetailCopy]
  );

  const copyEntryPassword = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const full = await api.vault.get(id);
        if (full) {
          return await copySecret(full.password, tRef.current('vault.passBtn'));
        }
        return false;
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.password'));
        return false;
      }
    },
    [api, copySecret]
  );

  const toggleReveal = useCallback(
    async (id: string) => {
      if (revealedRef.current[id]) {
        if (revealTimersRef.current[id] !== undefined) {
          window.clearTimeout(revealTimersRef.current[id]);
          delete revealTimersRef.current[id];
        }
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
        if (full && mountedRef.current) {
          setRevealed((prev) => ({ ...prev, [id]: full.password }));
          if (revealTimersRef.current[id] !== undefined) {
            window.clearTimeout(revealTimersRef.current[id]);
          }
          revealTimersRef.current[id] = window.setTimeout(() => {
            delete revealTimersRef.current[id];
            if (!mountedRef.current) return;
            setRevealed((prev) => {
              if (!prev[id]) return prev;
              const next = { ...prev };
              delete next[id];
              return next;
            });
          }, 30_000);
        }
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.password'));
      }
    },
    [api]
  );

  const handleCheckBreaches = useCallback(async () => {
    if (checkingBreaches) return;
    setCheckingBreaches(true);
    setBreachError(false);
    try {
      const report = await api.vault.checkBreaches();
      if (!mountedRef.current) return;
      setBreachReport(report);
      if (report.error) {
        setBreachError(true);
      }
    } catch {
      if (mountedRef.current) setBreachError(true);
    } finally {
      if (mountedRef.current) setCheckingBreaches(false);
    }
  }, [api, checkingBreaches]);

  const handleSelectCard = useCallback(
    (id: string) => {
      closeForm();
      setSelectedEntryId(id);
    },
    [closeForm]
  );

  const handleCopyCardUsername = useCallback(
    (uname: string) => copySecret(uname, tRef.current('vault.userBtn')),
    [copySecret]
  );

  const handleCopyCardTotp = useCallback(
    (code: string) => copySecret(code, tRef.current('vault.totpCode')),
    [copySecret]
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

  const handleRequestDeleteCard = useCallback((id: string) => {
    setConfirmDeleteId(id);
  }, []);

  const handleConfirmDeleteCard = useCallback(
    async (id: string) => {
      setConfirmDeleteId(null);
      await handleDeleteEntry(id);
    },
    [handleDeleteEntry]
  );

  const handleCancelDeleteCard = useCallback(() => {
    setConfirmDeleteId(null);
  }, []);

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
    itemHeight: 92,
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

  activeTotpTargetsRef.current = activeTotpTargets;

  useEffect(() => {
    if (!status?.unlocked || view !== 'entries') return;
    const nowMs = Date.now();
    const needed = activeTotpTargets.filter(
      (e) =>
        e.hasTotp &&
        (!totpMapRef.current[e.id] || (totpExpiresAtRef.current[e.id] ?? 0) <= nowMs)
    );
    if (needed.length > 0) {
      for (const entry of needed) {
        if ((totpExpiresAtRef.current[entry.id] ?? 0) <= nowMs) {
          totpExpiresAtRef.current[entry.id] = nowMs + 2000;
        }
      }
      void refreshTotpCodes(needed);
    }
  }, [status?.unlocked, view, activeTotpTargets, refreshTotpCodes]);

  if (!status) {
    return (
      <div className="h-full flex items-center justify-center bg-chrome-bg text-chrome-muted text-[13px] gap-2.5">
        <div className="w-4 h-4 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
        <span>{t('vault.loading')}</span>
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
        helloStatus={helloStatus ?? undefined}
        onUnlockHello={handleUnlockHello}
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
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3 shrink-0">
          <div className="space-y-0.5 min-w-0">
            <h1 className="text-xl font-bold tracking-tight flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-xl bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] flex items-center justify-center shrink-0">
                <ShieldCheck className="w-4 h-4" />
              </div>
              <span className="truncate">{t('vault.title')}</span>
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-[11.5px] text-chrome-muted tabular-nums pl-0.5">
              <span>
                AES-256-GCM · {entries.length} {t('vault.entriesUnit')}
              </span>
              <span className="opacity-40">•</span>
              <label
                className="inline-flex items-center gap-1.5"
                title={t('vault.autoLockBackendNote')}
              >
                <span>{t('vault.autoLock')}:</span>
                <select
                  aria-label={t('vault.autoLock')}
                  value={autoLockMinutes}
                  onChange={async (e) => {
                    const prev = autoLockMinutes;
                    const next = Number(e.target.value);
                    setAutoLockMinutes(next);
                    try {
                      const updated = await api.vault.setAutoLock(next);
                      setStatus(updated);
                      await api.settings.update({ vaultAutoLockMinutes: next });
                      showToast(
                        `${t('vault.autoLock')}: ${
                          next === 0 ? t('common.never') : `${next} ${t('common.min')}`
                        }`,
                        'info'
                      );
                    } catch {
                      setAutoLockMinutes(prev);
                      showToast(t('common.actionFailed'), 'error');
                    }
                  }}
                  className="px-2 py-0.5 rounded-lg bg-chrome-surface border border-chrome text-[11px] text-chrome"
                >
                  {AUTO_LOCK_OPTIONS.map((m) => (
                    <option key={m} value={m}>
                      {m === 0 ? t('common.never') : `${m} ${t('common.min')}`}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              aria-pressed={generatorOpen}
              onClick={() => {
                const next = !generatorOpen;
                setGeneratorOpen(next);
                if (next && !generatedPreview) {
                  void handleGenerate(false);
                } else if (!next) {
                  setGeneratedPreview('');
                }
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border text-[12px] font-medium transition-colors ${
                generatorOpen
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'bg-chrome-surface border-chrome hover:bg-chrome-hover text-chrome'
              }`}
            >
              <Sliders className="w-3.5 h-3.5" />
              {t('vault.generate')}
            </button>
            <button
              type="button"
              onClick={openNewForm}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 shadow-sm"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
            <button
              type="button"
              onClick={() => setChangeMasterOpen(true)}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
            >
              <KeyRound className="w-3.5 h-3.5" />
              {!compact && <span>{t('vault.changeMaster')}</span>}
            </button>
            {helloStatus && (
              <button
                type="button"
                disabled={!helloStatus.available || helloBusy}
                aria-pressed={helloStatus.enabled}
                title={
                  helloStatus.available
                    ? helloStatus.enabled
                      ? t('vault.helloDisable')
                      : t('vault.helloEnable')
                    : t('vault.helloUnavailableTooltip')
                }
                onClick={() => void handleToggleHello()}
                className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border text-[12px] font-medium transition-colors disabled:opacity-45 disabled:cursor-not-allowed ${
                  helloStatus.available && helloStatus.enabled
                    ? 'border-[var(--aether-success-border)] bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                    : 'bg-chrome-surface border-chrome hover:bg-chrome-hover text-chrome'
                }`}
              >
                <Fingerprint className="w-3.5 h-3.5" />
                {!compact && (
                  <span>
                    {helloStatus.enabled ? t('vault.helloDisable') : t('vault.helloEnable')}
                  </span>
                )}
              </button>
            )}
            <button
              type="button"
              onClick={() => void handleLock()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
            >
              <Lock className="w-3.5 h-3.5" />
              {t('vault.lock')}
            </button>
          </div>
        </div>

        {/* Error banner */}
        {actionError && (
          <div className="flex items-center justify-between gap-2 px-3.5 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] shrink-0">
            <div className="flex items-center gap-2">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{actionError}</span>
            </div>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActionError('')}
              className="p-0.5 rounded hover:bg-[var(--aether-danger-bg)]"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* View Switcher + Search Bar Row */}
        <div className="flex flex-wrap items-center justify-between gap-2.5 pb-2 border-b border-chrome shrink-0">
          <div className="inline-flex items-center gap-1 p-1 rounded-xl bg-chrome-surface border border-chrome">
            <button
              type="button"
              aria-pressed={view === 'entries'}
              onClick={() => setView('entries')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-[12px] font-medium transition-colors ${
                view === 'entries'
                  ? 'bg-accent-soft text-accent font-semibold'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('vault.title')}
              <span className="tabular-nums opacity-75">({entries.length})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'health'}
              onClick={() => {
                setView('health');
                void loadHealth();
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-[12px] font-medium transition-colors ${
                view === 'health'
                  ? 'bg-accent-soft text-accent font-semibold'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              <Shield className="w-3.5 h-3.5" />
              {t('vault.healthTitle')}
              {health && entries.length > 0 && (
                <span className={`font-mono font-bold tabular-nums ${scoreColor}`}>
                  {health.score}%
                </span>
              )}
            </button>
          </div>

          {view === 'entries' && (
            <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent flex-1 min-w-[200px] max-w-sm">
              <Search className="w-4 h-4 text-chrome-muted shrink-0" />
              <input
                aria-label={t('vault.searchPlaceholder')}
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('vault.searchPlaceholder')}
                className="flex-1 min-w-0 bg-transparent text-[12.5px] outline-none placeholder:text-chrome-muted"
              />
              {search.length > 0 && (
                <button
                  type="button"
                  aria-label={t('common.clear')}
                  title={t('common.clear')}
                  onClick={() => setSearch('')}
                  className="p-0.5 rounded-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
          )}
        </div>

        {generatorOpen && (
          <Suspense fallback={null}>
            <VaultGeneratorDrawer
              compact={compact}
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
              onCopy={(txt, lbl) => void copySecret(txt, lbl)}
              onClose={() => {
                setGeneratorOpen(false);
                setGeneratedPreview('');
              }}
            />
          </Suspense>
        )}

        {view === 'health' && (
          <Suspense fallback={null}>
            <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
              <VaultHealthPanel
                compact={compact}
                entries={entries}
                health={health}
                scoreColor={scoreColor}
                breachReport={breachReport}
                checkingBreaches={checkingBreaches}
                breachError={breachError}
                onCheckBreaches={() => void handleCheckBreaches()}
                onEditEntry={handleEditCard}
              />
              {neverSaveOrigins.length > 0 && (
                <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <div className="space-y-0.5">
                      <div className="text-[12.5px] font-semibold text-chrome">
                        {t('vault.neverSaveTitle')} ({neverSaveOrigins.length})
                      </div>
                      <p className="text-[11px] text-chrome-muted">{t('vault.neverSaveDesc')}</p>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        clearNeverSaveOrigins();
                        showToast(t('common.clear'), 'info');
                      }}
                      className="text-[11px] font-medium text-[var(--aether-danger-fg)] hover:underline shrink-0"
                    >
                      {t('common.clear')}
                    </button>
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {neverSaveOrigins.map((item) => (
                      <span
                        key={item}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-xl bg-chrome-bg border border-chrome text-[11px] font-mono"
                      >
                        <span className="truncate max-w-[240px]" title={item}>
                          {item}
                        </span>
                        <button
                          type="button"
                          aria-label={`${t('vault.neverSaveRemove')}: ${item}`}
                          title={t('vault.neverSaveRemove')}
                          onClick={() => removeNeverSaveOrigin(item)}
                          className="p-0.5 rounded text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </span>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </Suspense>
        )}

        {view === 'entries' && (
          <>
            {!useMasterDetail ? (
              <div className="flex-1 overflow-y-auto space-y-3 min-h-0">
                {showForm && (
                  <Suspense fallback={null}>
                    <VaultEntryForm
                      compact={compact}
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
                      onGeneratePassword={() => void handleGenerate(true)}
                      onSubmit={(e) => void handleSaveEntry(e)}
                      onCancel={closeForm}
                    />
                  </Suspense>
                )}

                {entries.length === 0 ? (
                  <div className="aether-card rounded-2xl py-16 px-6 text-center space-y-3">
                    <div className="w-12 h-12 mx-auto rounded-2xl bg-accent-soft text-accent flex items-center justify-center">
                      <KeyRound className="w-6 h-6" />
                    </div>
                    <div className="text-[14px] font-semibold text-chrome">{t('vault.empty')}</div>
                    <p className="text-[12px] text-chrome-muted max-w-sm mx-auto">
                      {t('vault.desc')}
                    </p>
                    <button
                      type="button"
                      onClick={openNewForm}
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12.5px] font-semibold hover:opacity-90"
                    >
                      <Plus className="w-4 h-4" />
                      {t('vault.newEntry')}
                    </button>
                  </div>
                ) : filtered.length === 0 ? (
                  <div className="text-center py-12 text-chrome-muted text-[13px] space-y-2.5">
                    <Search className="w-7 h-7 mx-auto opacity-45" />
                    <div>{t('vault.noSearchMatches')}</div>
                    <button
                      type="button"
                      onClick={() => setSearch('')}
                      className="px-3 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] text-chrome"
                    >
                      {t('common.clear')}
                    </button>
                  </div>
                ) : (
                  <Suspense fallback={null}>
                    <div
                      ref={compactVirtual.containerRef}
                      onScroll={compactVirtual.onScroll}
                      className="flex-1 overflow-y-auto min-h-0"
                    >
                      <div style={{ height: compactVirtual.totalHeight, position: 'relative' }}>
                        <div
                          style={{ transform: `translateY(${compactVirtual.offsetY}px)` }}
                          className="space-y-2"
                        >
                          {compactVirtual.visibleItems.map(({ item: entry }) => {
                            const entryTotp = totpMap[entry.id];
                            return (
                              <VaultEntryCard
                                key={entry.id}
                                compact={compact}
                                entry={entry}
                                totp={entryTotp}
                                totpRemainingSecs={entryTotp?.remainingSecs}
                                totpExpiresAtMs={totpExpiresAtMap[entry.id]}
                                revealedPassword={revealed[entry.id]}
                                confirmingDelete={confirmDeleteId === entry.id}
                                onCopyUsername={handleCopyCardUsername}
                                onCopyPassword={copyEntryPassword}
                                onCopyTotp={handleCopyCardTotp}
                                onEdit={handleEditCard}
                                onToggleReveal={handleToggleRevealCard}
                                onRequestDelete={handleRequestDeleteCard}
                                onConfirmDelete={handleConfirmDeleteCard}
                                onCancelDelete={handleCancelDeleteCard}
                              />
                            );
                          })}
                        </div>
                      </div>
                    </div>
                  </Suspense>
                )}
              </div>
            ) : (
              /* Full-page 1Password/Bitwarden Master-Detail Workspace */
              <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-4">
                {/* Left Column: Searchable Entry List */}
                <div
                  ref={masterVirtual.containerRef}
                  onScroll={masterVirtual.onScroll}
                  className="lg:col-span-6 xl:col-span-5 flex flex-col gap-2 overflow-y-auto min-h-0 pr-0.5"
                >
                  {filtered.length === 0 ? (
                    <div className="aether-card rounded-2xl text-center py-12 px-4 text-chrome-muted text-[13px] space-y-2.5">
                      <Search className="w-7 h-7 mx-auto opacity-45" />
                      <div>{t('vault.noSearchMatches')}</div>
                      <button
                        type="button"
                        onClick={() => setSearch('')}
                        className="px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] text-chrome"
                      >
                        {t('common.clear')}
                      </button>
                    </div>
                  ) : (
                    <Suspense fallback={null}>
                      <div style={{ height: masterVirtual.totalHeight, position: 'relative' }}>
                        <div
                          style={{ transform: `translateY(${masterVirtual.offsetY}px)` }}
                          className="space-y-2"
                        >
                          {masterVirtual.visibleItems.map(({ item: entry }) => {
                            const entryTotp = totpMap[entry.id];
                            return (
                              <VaultEntryCard
                                key={entry.id}
                                compact={false}
                                selected={!showForm && selectedEntry?.id === entry.id}
                                entry={entry}
                                totp={entryTotp}
                                totpRemainingSecs={entryTotp?.remainingSecs}
                                totpExpiresAtMs={totpExpiresAtMap[entry.id]}
                                revealedPassword={revealed[entry.id]}
                                confirmingDelete={confirmDeleteId === entry.id}
                                onSelect={handleSelectCard}
                                onCopyUsername={handleCopyCardUsername}
                                onCopyPassword={copyEntryPassword}
                                onCopyTotp={handleCopyCardTotp}
                                onEdit={handleEditCard}
                                onToggleReveal={handleToggleRevealCard}
                                onRequestDelete={handleRequestDeleteCard}
                                onConfirmDelete={handleConfirmDeleteCard}
                                onCancelDelete={handleCancelDeleteCard}
                              />
                            );
                          })}
                        </div>
                      </div>
                    </Suspense>
                  )}
                </div>

                {/* Right Column: Detail Inspector or Create/Edit Form */}
                <div className="lg:col-span-6 xl:col-span-7 overflow-y-auto min-h-0">
                  {showForm ? (
                    <Suspense fallback={null}>
                      <VaultEntryForm
                        compact={false}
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
                        onGeneratePassword={() => void handleGenerate(true)}
                        onSubmit={(e) => void handleSaveEntry(e)}
                        onCancel={closeForm}
                      />
                    </Suspense>
                  ) : selectedEntry ? (
                    <div className="aether-card rounded-2xl p-5 space-y-5">
                      <div className="flex items-start justify-between gap-3 pb-4 border-b border-chrome">
                        <div className="min-w-0 space-y-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <h2 className="text-[17px] font-bold text-chrome truncate">
                              {selectedEntry.title}
                            </h2>
                            {selectedEntry.hasTotp && (
                              <span className="px-2 py-0.5 rounded-md bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[11px] font-semibold">
                                {t('vault.totpBadge')}
                              </span>
                            )}
                          </div>
                          {selectedEntry.origin && (
                            <div className="inline-flex items-center gap-1.5 text-[12px] font-mono text-chrome-muted break-all">
                              <Globe className="w-3.5 h-3.5 shrink-0 text-accent" />
                              <span>{selectedEntry.origin}</span>
                            </div>
                          )}
                        </div>
                        <div className="flex items-center gap-1.5 shrink-0">
                          <button
                            type="button"
                            onClick={() => void openEditForm(selectedEntry.id)}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
                          >
                            <Edit2 className="w-3.5 h-3.5" />
                            {t('common.edit')}
                          </button>
                          {confirmDeleteId === selectedEntry.id ? (
                            <div className="inline-flex items-center gap-1">
                              <button
                                type="button"
                                onClick={async () => {
                                  setConfirmDeleteId(null);
                                  await handleDeleteEntry(selectedEntry.id);
                                }}
                                className="px-2.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold"
                              >
                                {t('vault.confirmDelete')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteId(null)}
                                className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px]"
                              >
                                {t('common.cancel')}
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              aria-label={t('common.delete')}
                              title={t('common.delete')}
                              onClick={() => setConfirmDeleteId(selectedEntry.id)}
                              className="p-2 rounded-xl bg-chrome-bg border border-chrome hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>

                      {/* Credential Fields */}
                      <div className="space-y-3">
                        {/* Username */}
                        <div className="rounded-xl bg-chrome-bg border border-chrome p-3.5 flex items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <div className="text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted">
                              {t('vault.username')}
                            </div>
                            <div className="text-[13.5px] font-medium text-chrome truncate mt-0.5 select-text">
                              {selectedEntry.username}
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={async () => {
                              const ok = await copySecret(selectedEntry.username, t('vault.userBtn'));
                              if (ok) flashDetailCopy('user');
                            }}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11.5px] font-medium shrink-0"
                          >
                            {detailCopied === 'user' ? (
                              <Check className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                            ) : (
                              <Copy className="w-3.5 h-3.5" />
                            )}
                            {t('common.copy')}
                          </button>
                        </div>

                        {/* Password */}
                        <div className="rounded-xl bg-chrome-bg border border-chrome p-3.5 flex items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <div className="text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted">
                              {t('vault.password')}
                            </div>
                            <div className="font-mono text-[13.5px] text-chrome break-all mt-0.5 select-text">
                              {revealed[selectedEntry.id] ? (
                                <span className="text-[var(--aether-success-fg)]">
                                  {revealed[selectedEntry.id]}
                                </span>
                              ) : (
                                <span className="tracking-widest text-chrome-muted">
                                  ••••••••••••••
                                </span>
                              )}
                            </div>
                          </div>
                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              onClick={() => void toggleReveal(selectedEntry.id)}
                              aria-pressed={Boolean(revealed[selectedEntry.id])}
                              aria-label={
                                revealed[selectedEntry.id]
                                  ? t('vault.hidePassword')
                                  : t('vault.showPassword')
                              }
                              title={
                                revealed[selectedEntry.id]
                                  ? t('vault.hidePassword')
                                  : t('vault.showPassword')
                              }
                              className="p-2 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                            >
                              {revealed[selectedEntry.id] ? (
                                <EyeOff className="w-3.5 h-3.5" />
                              ) : (
                                <Eye className="w-3.5 h-3.5" />
                              )}
                            </button>
                            <button
                              type="button"
                              onClick={async () => {
                                const ok = await copyEntryPassword(selectedEntry.id);
                                if (ok) flashDetailCopy('pass');
                              }}
                              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] hover:opacity-90 text-[11.5px] font-semibold"
                            >
                              {detailCopied === 'pass' ? (
                                <Check className="w-3.5 h-3.5" />
                              ) : (
                                <Copy className="w-3.5 h-3.5" />
                              )}
                              {t('common.copy')}
                            </button>
                          </div>
                        </div>

                        {/* Live TOTP Authenticator Panel */}
                        {selectedEntry.hasTotp && totpMap[selectedEntry.id] && (
                          <TotpCodeDisplay
                            totp={totpMap[selectedEntry.id]!}
                            expiresAtMs={totpExpiresAtMap[selectedEntry.id]}
                            copied={detailCopied === 'totp'}
                            onCopy={(code) => void handleCopyTotp(code)}
                          />
                        )}

                        {/* Notes */}
                        {selectedEntry.notes && (
                          <div className="rounded-xl bg-chrome-bg border border-chrome p-3.5 space-y-1">
                            <div className="text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
                              <FileText className="w-3 h-3" />
                              {t('notes.title')}
                            </div>
                            <p className="text-[12.5px] text-chrome-secondary whitespace-pre-wrap break-words leading-relaxed">
                              {selectedEntry.notes}
                            </p>
                          </div>
                        )}
                      </div>
                    </div>
                  ) : null}
                </div>
              </div>
            )}
          </>
        )}
      </div>

      {changeMasterOpen && (
        <Suspense fallback={null}>
          <VaultChangePasswordModal
            open={changeMasterOpen}
            onClose={() => setChangeMasterOpen(false)}
            helloEnabled={Boolean(helloStatus?.enabled)}
            onPasswordChanged={() => {
              setHelloStatus((prev) => (prev ? { ...prev, enabled: false } : prev));
            }}
          />
        </Suspense>
      )}
    </div>
  );
};
