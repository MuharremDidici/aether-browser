import React, { Suspense, lazy, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Copy,
  CreditCard,
  Edit2,
  Eye,
  EyeOff,
  FileText,
  Fingerprint,
  Globe,
  KeyRound,
  Lock,
  MapPin,
  MoreHorizontal,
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
  VaultAddress,
  VaultAddressInput,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultEntrySummary,
  VaultHealthReport,
  VaultHelloStatus,
  VaultStatus,
} from '@shared/security-types';
import {
  VaultAutofillContext,
  useApi,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { clipboardAutoClear, flushClipboardAutoClear } from '../../utils/clipboard';
import { useVirtualList } from '../../hooks/useVirtualList';
import { VaultUnlockScreen } from '../vault/VaultUnlockScreen';
import { TotpCountdownRing } from '../vault/TotpCountdownRing';
import {
  NEVER_SAVE_CHANGED_EVENT,
  clearNeverSaveOrigins,
  formatTotpDisplay,
  loadNeverSaveOrigins,
  normalizeTimestampMs,
  removeNeverSaveOrigin,
} from '../vault/vaultUtils';

const VAULT_ORIGIN_CTRL_RE = /[\u0000-\u001f\u007f]/;
function normalizeVaultOrigin(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  if (VAULT_ORIGIN_CTRL_RE.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if ((parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || !parsed.hostname) {
      return null;
    }
    return parsed.origin;
  } catch {
    return null;
  }
}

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

type VaultView = 'entries' | 'cards' | 'addresses' | 'health';

function formatCardNumberDisplay(num: string): string {
  const digits = num.replace(/\s+/g, '');
  return digits.replace(/(.{4})/g, '$1 ').trim() || num;
}

function formatExpiry(month: number, year: number): string {
  const mm = String(Math.max(1, Math.min(12, Number(month) || 1))).padStart(2, '0');
  const yyyy = String(Number(year) || '');
  return `${mm}/${yyyy}`;
}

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
        <TotpCountdownRing
          remainingSecs={totp.remainingSecs}
          expiresAtMs={expiresAtMs}
          period={period}
          size={36}
        />
        <div className="min-w-0">
          <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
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
  const vaultAutofillCtx = useContext(VaultAutofillContext);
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

  // Password Generator drawer & Vault Settings menu state
  const [generatorOpen, setGeneratorOpen] = useState(false);
  const [vaultMenuOpen, setVaultMenuOpen] = useState(false);
  const vaultMenuRef = useRef<HTMLDivElement>(null);
  const [genLength, setGenLength] = useState(20);
  const [genUpper, setGenUpper] = useState(true);
  const [genLower, setGenLower] = useState(true);
  const [genNumbers, setGenNumbers] = useState(true);
  const [genSymbols, setGenSymbols] = useState(true);
  const [generatedPreview, setGeneratedPreview] = useState('');

  // Change Master Password modal state
  const [changeMasterOpen, setChangeMasterOpen] = useState(false);

  // Payment Cards & Addresses state (uses VaultAutofillContext when mounted, with direct API fallback)
  const [fallbackCards, setFallbackCards] = useState<VaultCardSummary[]>([]);
  const [fallbackAddresses, setFallbackAddresses] = useState<VaultAddress[]>([]);
  const vaultCards = vaultAutofillCtx ? vaultAutofillCtx.vaultCards : fallbackCards;
  const vaultAddresses = vaultAutofillCtx ? vaultAutofillCtx.vaultAddresses : fallbackAddresses;

  const [revealedCards, setRevealedCards] = useState<Record<string, VaultCard>>({});
  const revealedCardsRef = useRef(revealedCards);
  revealedCardsRef.current = revealedCards;
  const cardRevealTimersRef = useRef<Record<string, number>>({});
  const [confirmDeleteCardId, setConfirmDeleteCardId] = useState<string | null>(null);
  const [showCardForm, setShowCardForm] = useState(false);
  const [cardEditId, setCardEditId] = useState<string | undefined>(undefined);
  const [cardLabel, setCardLabel] = useState('');
  const [cardholderName, setCardholderName] = useState('');
  const [cardNumber, setCardNumber] = useState('');
  const [cardExpMonth, setCardExpMonth] = useState('01');
  const [cardExpYear, setCardExpYear] = useState(String(new Date().getFullYear() + 3));
  const [cardCvc, setCardCvc] = useState('');
  const [showCardNumberInput, setShowCardNumberInput] = useState(false);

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
      for (const timerId of Object.values(cardRevealTimersRef.current)) {
        window.clearTimeout(timerId);
      }
      cardRevealTimersRef.current = {};
    };
  }, []);

  useEffect(() => {
    if (typeof settings.vaultAutoLockMinutes === 'number' && settings.vaultAutoLockMinutes >= 0) {
      setAutoLockMinutes(settings.vaultAutoLockMinutes);
    }
  }, [settings.vaultAutoLockMinutes]);

  useEffect(() => {
    if (!vaultMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (vaultMenuRef.current && !vaultMenuRef.current.contains(e.target as Node)) {
        setVaultMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setVaultMenuOpen(false);
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [vaultMenuOpen]);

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

  const closeCardForm = useCallback(() => {
    setShowCardForm(false);
    setCardEditId(undefined);
    setCardLabel('');
    setCardholderName('');
    setCardNumber('');
    setCardExpMonth('01');
    setCardExpYear(String(new Date().getFullYear() + 3));
    setCardCvc('');
    setShowCardNumberInput(false);
  }, []);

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

  const wipeUnlockedState = useCallback(() => {
    void flushClipboardAutoClear();
    for (const timerId of Object.values(revealTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    revealTimersRef.current = {};
    for (const timerId of Object.values(cardRevealTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    cardRevealTimersRef.current = {};
    setEntries([]);
    setSelectedEntryId(null);
    setRevealed({});
    setRevealedCards({});
    setFallbackCards([]);
    setFallbackAddresses([]);
    setTotpMap({});
    setTotpExpiresAtMap({});
    totpExpiresAtRef.current = {};
    setHealth(null);
    setBreachReport(null);
    setBreachError(false);
    closeForm();
    closeCardForm();
    closeAddressForm();
    setGeneratorOpen(false);
    setConfirmDeleteId(null);
    setConfirmDeleteCardId(null);
    setConfirmDeleteAddressId(null);
    setGeneratedPreview('');
    setChangeMasterOpen(false);
  }, [closeForm, closeCardForm, closeAddressForm]);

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

  const vaultAutofillRef = useRef(vaultAutofillCtx);
  vaultAutofillRef.current = vaultAutofillCtx;

  const refreshCardsAndAddresses = useCallback(async () => {
    const ctx = vaultAutofillRef.current;
    if (ctx) {
      await ctx.refreshVaultCardsAndAddresses();
      return;
    }
    try {
      const [cards, addresses] = await Promise.all([
        typeof api.vault.getCards === 'function'
          ? api.vault.getCards().catch(() => [] as VaultCardSummary[])
          : Promise.resolve([] as VaultCardSummary[]),
        typeof api.vault.getAddresses === 'function'
          ? api.vault.getAddresses().catch(() => [] as VaultAddress[])
          : Promise.resolve([] as VaultAddress[]),
      ]);
      if (mountedRef.current) {
        setFallbackCards(Array.isArray(cards) ? cards : []);
        setFallbackAddresses(Array.isArray(addresses) ? addresses : []);
      }
    } catch {
      // ignore
    }
  }, [api]);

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
            refreshCardsAndAddresses(),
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
  }, [api, refreshCardsAndAddresses, refreshTotpCodes, wipeUnlockedState]);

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

  const getFullVaultCard = useCallback(
    async (id: string): Promise<VaultCard | null> => {
      const ctx = vaultAutofillRef.current;
      if (ctx) {
        return await ctx.getVaultCard(id);
      }
      if (typeof api.vault.getCard === 'function') {
        return await api.vault.getCard(id);
      }
      return null;
    },
    [api]
  );

  const openNewCardForm = useCallback(() => {
    setActionError('');
    closeCardForm();
    setShowCardForm(true);
    setView('cards');
  }, [closeCardForm]);

  const openEditCardForm = useCallback(
    async (id: string) => {
      setActionError('');
      try {
        const full = await getFullVaultCard(id);
        if (!full || !mountedRef.current) return;
        setCardEditId(full.id);
        setCardLabel(full.label);
        setCardholderName(full.cardholderName);
        setCardNumber(full.cardNumber);
        setCardExpMonth(String(full.expMonth).padStart(2, '0'));
        setCardExpYear(String(full.expYear));
        setCardCvc(full.cvc);
        setShowCardNumberInput(false);
        setShowCardForm(true);
        setView('cards');
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.editCard'));
      }
    },
    [getFullVaultCard]
  );

  const handleSaveCard = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanNum = cardNumber.replace(/[\s-]+/g, '');
    if (!cleanNum || cleanNum.length < 4) {
      setActionError(t('vault.cardNumber'));
      return;
    }
    const expM = Math.floor(Number(cardExpMonth));
    const expY = Math.floor(Number(cardExpYear));
    if (!Number.isFinite(expM) || expM < 1 || expM > 12 || !Number.isFinite(expY) || expY < 2000) {
      setActionError(t('vault.cardExpiry'));
      return;
    }
    setActionError('');
    const payload: VaultCardInput = {
      ...(cardEditId ? { id: cardEditId } : {}),
      label: cardLabel.trim() || cardholderName.trim() || `Card •••• ${cleanNum.slice(-4)}`,
      cardholderName: cardholderName.trim(),
      cardNumber: cleanNum,
      expMonth: expM,
      expYear: expY,
      cvc: cardCvc.trim(),
    };
    try {
      const ctx = vaultAutofillRef.current;
      let saved: VaultCardSummary | null = null;
      if (ctx) {
        saved = await ctx.saveVaultCard(payload);
      } else if (typeof api.vault.saveCard === 'function') {
        saved = await api.vault.saveCard(payload);
        await refreshCardsAndAddresses();
      }
      if (!saved) return;
      if (cardEditId) {
        setRevealedCards((prev) => {
          const next = { ...prev };
          delete next[cardEditId];
          return next;
        });
      }
      closeCardForm();
      showToast(t('vault.cardSavedToast'), 'success');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
    }
  };

  const handleDeletePaymentCard = useCallback(
    async (id: string) => {
      setActionError('');
      try {
        const ctx = vaultAutofillRef.current;
        const ok = ctx
          ? await ctx.deleteVaultCard(id)
          : typeof api.vault.deleteCard === 'function'
            ? await api.vault.deleteCard(id)
            : false;
        if (!ctx && ok) {
          await refreshCardsAndAddresses();
        }
        if (ok) {
          if (cardRevealTimersRef.current[id] !== undefined) {
            window.clearTimeout(cardRevealTimersRef.current[id]);
            delete cardRevealTimersRef.current[id];
          }
          setRevealedCards((prev) => {
            const next = { ...prev };
            delete next[id];
            return next;
          });
          if (cardEditId === id) {
            closeCardForm();
          }
          showToastRef.current(tRef.current('vault.cardDeletedToast'), 'info');
        }
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
      }
    },
    [api, cardEditId, closeCardForm, refreshCardsAndAddresses]
  );

  const toggleRevealPaymentCard = useCallback(
    async (id: string) => {
      if (revealedCardsRef.current[id]) {
        if (cardRevealTimersRef.current[id] !== undefined) {
          window.clearTimeout(cardRevealTimersRef.current[id]);
          delete cardRevealTimersRef.current[id];
        }
        setRevealedCards((prev) => {
          const next = { ...prev };
          delete next[id];
          return next;
        });
        return;
      }
      setActionError('');
      try {
        const full = await getFullVaultCard(id);
        if (full && mountedRef.current) {
          setRevealedCards((prev) => ({ ...prev, [id]: full }));
          if (cardRevealTimersRef.current[id] !== undefined) {
            window.clearTimeout(cardRevealTimersRef.current[id]);
          }
          cardRevealTimersRef.current[id] = window.setTimeout(() => {
            delete cardRevealTimersRef.current[id];
            if (!mountedRef.current) return;
            setRevealedCards((prev) => {
              if (!prev[id]) return prev;
              const next = { ...prev };
              delete next[id];
              return next;
            });
          }, 30_000);
        }
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.cardNumber'));
      }
    },
    [getFullVaultCard]
  );

  const openNewAddressForm = useCallback(() => {
    setActionError('');
    closeAddressForm();
    setShowAddressForm(true);
    setView('addresses');
  }, [closeAddressForm]);

  const openEditAddressForm = useCallback((addr: VaultAddress) => {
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
    setView('addresses');
  }, []);

  const handleSaveAddress = async (e: React.FormEvent) => {
    e.preventDefault();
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
    try {
      const ctx = vaultAutofillRef.current;
      let saved: VaultAddress | null = null;
      if (ctx) {
        saved = await ctx.saveVaultAddress(payload);
      } else if (typeof api.vault.saveAddress === 'function') {
        saved = await api.vault.saveAddress(payload);
        await refreshCardsAndAddresses();
      }
      if (!saved) return;
      closeAddressForm();
      showToast(t('vault.addressSavedToast'), 'success');
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
    }
  };

  const handleDeleteAddress = useCallback(
    async (id: string) => {
      setActionError('');
      try {
        const ctx = vaultAutofillRef.current;
        const ok = ctx
          ? await ctx.deleteVaultAddress(id)
          : typeof api.vault.deleteAddress === 'function'
            ? await api.vault.deleteAddress(id)
            : false;
        if (!ctx && ok) {
          await refreshCardsAndAddresses();
        }
        if (ok) {
          if (addressEditId === id) {
            closeAddressForm();
          }
          showToastRef.current(tRef.current('vault.addressDeletedToast'), 'info');
        }
      } catch (err) {
        setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
      }
    },
    [api, addressEditId, closeAddressForm, refreshCardsAndAddresses]
  );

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
    setVaultMenuOpen(false);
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

  const filteredCards = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return vaultCards;
    return vaultCards.filter(
      (c) =>
        c.label.toLowerCase().includes(q) ||
        c.cardholderName.toLowerCase().includes(q) ||
        c.brand.toLowerCase().includes(q) ||
        c.last4.toLowerCase().includes(q)
    );
  }, [vaultCards, search]);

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

  const trFallback = (key: string, fallback: string) => {
    const val = t(key);
    return val === key ? fallback : val;
  };
  const vaultSettingsLabel = trFallback('vault.settingsMenu', 'Vault Settings');
  const scoreColor =
    (health?.score ?? 100) >= 85
      ? 'text-[var(--aether-tonal-teal)]'
      : (health?.score ?? 100) >= 60
        ? 'text-[var(--aether-warning-fg)]'
        : 'text-[var(--aether-danger-fg)]';

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        {/* Header (3 actions: + Add, Lock, ··· Vault Settings menu) */}
        <div className="flex flex-wrap items-center justify-between gap-3 shrink-0">
          <div className="space-y-0.5 min-w-0">
            <h1 className="text-[20px] font-semibold tracking-[-0.02em] flex items-center gap-2.5">
              <div className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
                <ShieldCheck className="w-[18px] h-[18px]" />
              </div>
              <span className="truncate">{t('vault.title')}</span>
            </h1>
            <div className="text-[11.5px] font-mono text-chrome-muted tabular-nums pl-0.5">
              AES-256-GCM · {entries.length} {t('vault.entriesUnit')}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => {
                if (view === 'cards') {
                  openNewCardForm();
                } else if (view === 'addresses') {
                  openNewAddressForm();
                } else {
                  openNewForm();
                }
              }}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{t('common.add')}</span>
            </button>

            <button
              type="button"
              onClick={() => void handleLock()}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors"
            >
              <Lock className="w-3.5 h-3.5" />
              <span>{t('vault.lock')}</span>
            </button>

            <div ref={vaultMenuRef} className="relative">
              <button
                type="button"
                aria-label={vaultSettingsLabel}
                aria-haspopup="menu"
                aria-expanded={vaultMenuOpen}
                title={vaultSettingsLabel}
                onClick={() => setVaultMenuOpen((v) => !v)}
                className={`inline-flex items-center justify-center px-2.5 py-2 rounded-[12px] text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors ${
                  vaultMenuOpen
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                    : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                }`}
              >
                <MoreHorizontal className="w-4 h-4" />
              </button>

              {vaultMenuOpen && (
                <div
                  role="menu"
                  aria-label={vaultSettingsLabel}
                  className="surface-popover aether-pop-in absolute right-0 top-11 z-40 w-64 rounded-[16px] bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-flyout)] divide-y divide-[var(--aether-border)] text-[12px] overflow-hidden"
                >
                  <div className="p-1.5 space-y-0.5">
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setVaultMenuOpen(false);
                        const next = !generatorOpen;
                        setGeneratorOpen(next);
                        if (next && !generatedPreview) {
                          void handleGenerate(false);
                        } else if (!next) {
                          setGeneratedPreview('');
                        }
                      }}
                      className="aether-menu-item rounded-[10px]"
                    >
                      <Sliders className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                      <span className="flex-1 truncate">{t('vault.generate')}</span>
                    </button>

                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setVaultMenuOpen(false);
                        setChangeMasterOpen(true);
                      }}
                      className="aether-menu-item rounded-[10px]"
                    >
                      <KeyRound className="w-4 h-4 text-chrome-muted shrink-0" />
                      <span className="flex-1 truncate">{t('vault.changeMaster')}</span>
                    </button>

                    {helloStatus && (
                      <button
                        type="button"
                        role="menuitem"
                        disabled={!helloStatus.available || helloBusy}
                        title={
                          helloStatus.available
                            ? helloStatus.enabled
                              ? t('vault.helloDisable')
                              : t('vault.helloEnable')
                            : t('vault.helloUnavailableTooltip')
                        }
                        onClick={() => {
                          setVaultMenuOpen(false);
                          void handleToggleHello();
                        }}
                        className="aether-menu-item rounded-[10px]"
                      >
                        <Fingerprint
                          className={`w-4 h-4 shrink-0 ${
                            helloStatus.available && helloStatus.enabled
                              ? 'text-[var(--aether-tonal-teal)]'
                              : 'text-chrome-muted'
                          }`}
                        />
                        <span className="flex-1 truncate">
                          {helloStatus.enabled ? t('vault.helloDisable') : t('vault.helloEnable')}
                        </span>
                      </button>
                    )}
                  </div>

                  <div className="px-3.5 py-2.5 flex items-center justify-between gap-2">
                    <label
                      htmlFor="vault-auto-lock-select"
                      title={t('vault.autoLockBackendNote')}
                      className="text-[11.5px] font-medium text-chrome-secondary truncate"
                    >
                      {t('vault.autoLock')}
                    </label>
                    <select
                      id="vault-auto-lock-select"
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
                      className="px-2 py-1 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-[var(--aether-border)] text-[11.5px] text-chrome shadow-[var(--aether-shadow-rest)]"
                    >
                      {AUTO_LOCK_OPTIONS.map((m) => (
                        <option key={m} value={m}>
                          {m === 0 ? t('common.never') : `${m} ${t('common.min')}`}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>

        {/* Error banner */}
        {actionError && (
          <div className="flex items-center justify-between gap-2 px-3.5 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] shrink-0">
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
        <div className="flex flex-wrap items-center justify-between gap-2.5 shrink-0">
          <div className="inline-flex flex-wrap items-center gap-1 p-1 rounded-[14px] bg-[var(--aether-tonal-surface-low)]">
            <button
              type="button"
              aria-pressed={view === 'entries'}
              onClick={() => setView('entries')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] text-[12px] transition-colors ${
                view === 'entries'
                  ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('vault.tabLogins')}
              <span className="font-mono tabular-nums opacity-75">({entries.length})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'cards'}
              onClick={() => setView('cards')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] text-[12px] transition-colors ${
                view === 'cards'
                  ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <CreditCard className="w-3.5 h-3.5" />
              {t('vault.tabCards')}
              <span className="font-mono tabular-nums opacity-75">({vaultCards.length})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'addresses'}
              onClick={() => setView('addresses')}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] text-[12px] transition-colors ${
                view === 'addresses'
                  ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
              }`}
            >
              <MapPin className="w-3.5 h-3.5" />
              {t('vault.tabAddresses')}
              <span className="font-mono tabular-nums opacity-75">({vaultAddresses.length})</span>
            </button>
            <button
              type="button"
              aria-pressed={view === 'health'}
              onClick={() => {
                setView('health');
                void loadHealth();
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] text-[12px] transition-colors ${
                view === 'health'
                  ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                  : 'text-chrome-muted hover:text-chrome font-medium'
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

          {(view === 'entries' || view === 'cards' || view === 'addresses') && (
            <div className="flex items-center gap-2 h-9 px-3 rounded-[14px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:border-[var(--aether-tonal-indigo)] flex-1 min-w-[200px] max-w-sm">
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
                  className="p-0.5 rounded-full text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] shrink-0"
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

        {view === 'cards' && (
          <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
                <CreditCard className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
                {t('vault.cardsTitle')}
              </h2>
              <button
                type="button"
                onClick={openNewCardForm}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
              >
                <Plus className="w-3.5 h-3.5" />
                {t('vault.newCard')}
              </button>
            </div>

            {showCardForm && (
              <form
                onSubmit={(e) => void handleSaveCard(e)}
                className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-[13.5px] font-semibold text-chrome">
                    {cardEditId ? t('vault.editCard') : t('vault.newCard')}
                  </h3>
                  <button
                    type="button"
                    aria-label={t('common.cancel')}
                    onClick={closeCardForm}
                    className="p-1 rounded-[10px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>

                <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.cardLabel')}
                    </span>
                    <input
                      aria-label={t('vault.cardLabel')}
                      value={cardLabel}
                      onChange={(e) => setCardLabel(e.target.value)}
                      placeholder={t('vault.cardLabelPlaceholder')}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.cardholderName')}
                    </span>
                    <input
                      aria-label={t('vault.cardholderName')}
                      value={cardholderName}
                      onChange={(e) => setCardholderName(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <div className="space-y-1 sm:col-span-2">
                    <label
                      htmlFor="vault-card-number-input"
                      className="text-[11px] font-medium text-chrome-muted block"
                    >
                      {t('vault.cardNumber')}
                    </label>
                    <div className="flex items-center gap-1.5">
                      <input
                        id="vault-card-number-input"
                        type={showCardNumberInput ? 'text' : 'password'}
                        aria-label={t('vault.cardNumber')}
                        value={cardNumber}
                        onChange={(e) => setCardNumber(e.target.value)}
                        autoComplete="off"
                        className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] flex-1"
                      />
                      <button
                        type="button"
                        aria-label={
                          showCardNumberInput ? t('vault.hidePassword') : t('vault.showPassword')
                        }
                        onClick={() => setShowCardNumberInput((v) => !v)}
                        className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome"
                      >
                        {showCardNumberInput ? (
                          <EyeOff className="w-4 h-4" />
                        ) : (
                          <Eye className="w-4 h-4" />
                        )}
                      </button>
                    </div>
                  </div>
                  <div className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted block">
                      {t('vault.cardExpiry')}
                    </span>
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        aria-label="MM"
                        value={cardExpMonth}
                        onChange={(e) => setCardExpMonth(e.target.value)}
                        placeholder="MM"
                        maxLength={2}
                        className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                      />
                      <input
                        aria-label="YYYY"
                        value={cardExpYear}
                        onChange={(e) => setCardExpYear(e.target.value)}
                        placeholder="YYYY"
                        maxLength={4}
                        className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                      />
                    </div>
                  </div>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.cardCvc')}
                    </span>
                    <input
                      type="password"
                      aria-label={t('vault.cardCvc')}
                      value={cardCvc}
                      onChange={(e) => setCardCvc(e.target.value)}
                      maxLength={4}
                      autoComplete="off"
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                </div>

                <div className="flex items-center justify-end gap-2 pt-2 border-t border-[var(--aether-border)]">
                  <button
                    type="button"
                    onClick={closeCardForm}
                    className="px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
                  >
                    <ShieldCheck className="w-3.5 h-3.5" />
                    {t('vault.saveEncrypted')}
                  </button>
                </div>
              </form>
            )}

            {vaultCards.length === 0 ? (
              <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-14 px-6 text-center space-y-3">
                <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                  <CreditCard className="w-6 h-6" />
                </div>
                <div className="text-[14px] font-semibold text-chrome">{t('vault.cardsEmpty')}</div>
                <button
                  type="button"
                  onClick={openNewCardForm}
                  className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
                >
                  <Plus className="w-4 h-4" />
                  {t('vault.newCard')}
                </button>
              </div>
            ) : filteredCards.length === 0 ? (
              <div className="text-center py-10 text-chrome-muted text-[13px] space-y-2">
                <div>{t('vault.noSearchMatches')}</div>
                <button
                  type="button"
                  onClick={() => setSearch('')}
                  className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
                >
                  {t('common.clear')}
                </button>
              </div>
            ) : (
              <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
                {filteredCards.map((card) => {
                  const full = revealedCards[card.id];
                  const isRevealed = Boolean(full);
                  return (
                    <div
                      key={card.id}
                      className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-3"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 space-y-0.5">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-[13.5px] font-semibold text-chrome truncate">
                              {card.label || card.brand || t('vault.tabCards')}
                            </span>
                            {card.brand && (
                              <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10.5px] font-semibold uppercase">
                                {card.brand}
                              </span>
                            )}
                          </div>
                          {card.cardholderName && (
                            <div className="text-[11.5px] text-chrome-muted truncate">
                              {card.cardholderName}
                            </div>
                          )}
                        </div>

                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            aria-pressed={isRevealed}
                            aria-label={`${isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}: ${card.label || card.last4}`}
                            title={isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}
                            onClick={() => void toggleRevealPaymentCard(card.id)}
                            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                          >
                            {isRevealed ? (
                              <EyeOff className="w-3.5 h-3.5" />
                            ) : (
                              <Eye className="w-3.5 h-3.5" />
                            )}
                          </button>
                          <button
                            type="button"
                            aria-label={`${t('common.copy')} ${card.label || card.last4}`}
                            title={t('common.copy')}
                            onClick={() => {
                              void getFullVaultCard(card.id).then((loaded) => {
                                if (loaded) {
                                  void copySecret(loaded.cardNumber, t('vault.cardNumber'));
                                }
                              });
                            }}
                            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={`${t('common.edit')} ${card.label || card.last4}`}
                            title={t('common.edit')}
                            onClick={() => void openEditCardForm(card.id)}
                            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                          >
                            <Edit2 className="w-3.5 h-3.5" />
                          </button>
                          {confirmDeleteCardId === card.id ? (
                            <div className="inline-flex items-center gap-1 ml-1">
                              <button
                                type="button"
                                onClick={async () => {
                                  setConfirmDeleteCardId(null);
                                  await handleDeletePaymentCard(card.id);
                                }}
                                className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                              >
                                {t('vault.confirmDelete')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteCardId(null)}
                                className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]"
                              >
                                {t('common.cancel')}
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              aria-label={`${t('common.delete')} ${card.label || card.last4}`}
                              title={t('common.delete')}
                              onClick={() => setConfirmDeleteCardId(card.id)}
                              className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-2.5 flex items-center justify-between gap-3">
                        <div className="space-y-0.5 min-w-0">
                          <div className="font-mono text-[13px] font-semibold text-chrome tabular-nums break-all select-text">
                            {full ? (
                              <span className="text-[var(--aether-tonal-teal)]">
                                {formatCardNumberDisplay(full.cardNumber)}
                              </span>
                            ) : (
                              <span>•••• {card.last4}</span>
                            )}
                          </div>
                          <div className="text-[10.5px] text-chrome-muted">
                            {t('vault.cardEnding', { last4: card.last4 })}
                          </div>
                        </div>
                        <div className="text-right shrink-0 space-y-0.5">
                          <div className="font-mono text-[12px] text-chrome tabular-nums">
                            {formatExpiry(card.expMonth, card.expYear)}
                          </div>
                          {full?.cvc && (
                            <div className="text-[10.5px] font-mono text-[var(--aether-tonal-teal)] tabular-nums">
                              CVC: {full.cvc}
                            </div>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {view === 'addresses' && (
          <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
                <MapPin className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
                {t('vault.addressesTitle')}
              </h2>
              <button
                type="button"
                onClick={openNewAddressForm}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
              >
                <Plus className="w-3.5 h-3.5" />
                {t('vault.newAddress')}
              </button>
            </div>

            {showAddressForm && (
              <form
                onSubmit={(e) => void handleSaveAddress(e)}
                className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-[13.5px] font-semibold text-chrome">
                    {addressEditId ? t('vault.editAddress') : t('vault.newAddress')}
                  </h3>
                  <button
                    type="button"
                    aria-label={t('common.cancel')}
                    onClick={closeAddressForm}
                    className="p-1 rounded-[10px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>

                <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressLabel')}
                    </span>
                    <input
                      aria-label={t('vault.addressLabel')}
                      value={addrLabel}
                      onChange={(e) => setAddrLabel(e.target.value)}
                      placeholder={t('vault.addressLabelPlaceholder')}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressFullName')}
                    </span>
                    <input
                      aria-label={t('vault.addressFullName')}
                      value={addrFullName}
                      onChange={(e) => setAddrFullName(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressEmail')}
                    </span>
                    <input
                      type="email"
                      aria-label={t('vault.addressEmail')}
                      value={addrEmail}
                      onChange={(e) => setAddrEmail(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressPhone')}
                    </span>
                    <input
                      aria-label={t('vault.addressPhone')}
                      value={addrPhone}
                      onChange={(e) => setAddrPhone(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1 sm:col-span-2">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressLine1')}
                    </span>
                    <input
                      aria-label={t('vault.addressLine1')}
                      value={addrLine1}
                      onChange={(e) => setAddrLine1(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1 sm:col-span-2">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressLine2')}
                    </span>
                    <input
                      aria-label={t('vault.addressLine2')}
                      value={addrLine2}
                      onChange={(e) => setAddrLine2(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressCity')}
                    </span>
                    <input
                      aria-label={t('vault.addressCity')}
                      value={addrCity}
                      onChange={(e) => setAddrCity(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressState')}
                    </span>
                    <input
                      aria-label={t('vault.addressState')}
                      value={addrState}
                      onChange={(e) => setAddrState(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressPostal')}
                    </span>
                    <input
                      aria-label={t('vault.addressPostal')}
                      value={addrPostal}
                      onChange={(e) => setAddrPostal(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] font-medium text-chrome-muted">
                      {t('vault.addressCountry')}
                    </span>
                    <input
                      aria-label={t('vault.addressCountry')}
                      value={addrCountry}
                      onChange={(e) => setAddrCountry(e.target.value)}
                      className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                  </label>
                </div>

                <div className="flex items-center justify-end gap-2 pt-2 border-t border-[var(--aether-border)]">
                  <button
                    type="button"
                    onClick={closeAddressForm}
                    className="px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
                  >
                    <ShieldCheck className="w-3.5 h-3.5" />
                    {t('vault.saveEncrypted')}
                  </button>
                </div>
              </form>
            )}

            {vaultAddresses.length === 0 ? (
              <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-14 px-6 text-center space-y-3">
                <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                  <MapPin className="w-6 h-6" />
                </div>
                <div className="text-[14px] font-semibold text-chrome">
                  {t('vault.addressesEmpty')}
                </div>
                <button
                  type="button"
                  onClick={openNewAddressForm}
                  className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
                >
                  <Plus className="w-4 h-4" />
                  {t('vault.newAddress')}
                </button>
              </div>
            ) : filteredAddresses.length === 0 ? (
              <div className="text-center py-10 text-chrome-muted text-[13px] space-y-2">
                <div>{t('vault.noSearchMatches')}</div>
                <button
                  type="button"
                  onClick={() => setSearch('')}
                  className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
                >
                  {t('common.clear')}
                </button>
              </div>
            ) : (
              <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
                {filteredAddresses.map((addr) => {
                  const formattedSummary = [
                    addr.fullName,
                    addr.line1,
                    addr.line2,
                    [addr.city, addr.state, addr.postalCode].filter(Boolean).join(', '),
                    addr.country,
                    addr.email,
                    addr.phone,
                  ]
                    .filter(Boolean)
                    .join('\n');
                  return (
                    <div
                      key={addr.id}
                      className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="text-[13.5px] font-semibold text-chrome truncate">
                            {addr.label || addr.fullName}
                          </div>
                          {addr.fullName && addr.label !== addr.fullName && (
                            <div className="text-[11.5px] text-chrome-secondary truncate">
                              {addr.fullName}
                            </div>
                          )}
                        </div>
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            aria-label={`${t('common.copy')} ${addr.label || addr.fullName}`}
                            title={t('common.copy')}
                            onClick={() =>
                              void copySecret(formattedSummary, t('vault.tabAddresses'))
                            }
                            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={`${t('common.edit')} ${addr.label || addr.fullName}`}
                            title={t('common.edit')}
                            onClick={() => openEditAddressForm(addr)}
                            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                          >
                            <Edit2 className="w-3.5 h-3.5" />
                          </button>
                          {confirmDeleteAddressId === addr.id ? (
                            <div className="inline-flex items-center gap-1 ml-1">
                              <button
                                type="button"
                                onClick={async () => {
                                  setConfirmDeleteAddressId(null);
                                  await handleDeleteAddress(addr.id);
                                }}
                                className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                              >
                                {t('vault.confirmDelete')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteAddressId(null)}
                                className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]"
                              >
                                {t('common.cancel')}
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              aria-label={`${t('common.delete')} ${addr.label || addr.fullName}`}
                              title={t('common.delete')}
                              onClick={() => setConfirmDeleteAddressId(addr.id)}
                              className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-2.5 text-[11.5px] text-chrome-secondary space-y-0.5 leading-snug">
                        {addr.line1 && <div>{addr.line1}</div>}
                        {addr.line2 && <div>{addr.line2}</div>}
                        {(addr.city || addr.state || addr.postalCode) && (
                          <div>
                            {[addr.city, addr.state, addr.postalCode].filter(Boolean).join(', ')}
                          </div>
                        )}
                        {addr.country && <div>{addr.country}</div>}
                        {(addr.email || addr.phone) && (
                          <div className="pt-1 text-[11px] text-chrome-muted flex flex-wrap gap-x-3 gap-y-0.5">
                            {addr.email && <span>{addr.email}</span>}
                            {addr.phone && <span>{addr.phone}</span>}
                          </div>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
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
                <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5">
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
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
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
                  <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-16 px-6 text-center space-y-3">
                    <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                      <KeyRound className="w-6 h-6" />
                    </div>
                    <div className="text-[14px] font-semibold text-chrome">{t('vault.empty')}</div>
                    <p className="text-[12px] text-chrome-muted max-w-sm mx-auto">
                      {t('vault.desc')}
                    </p>
                    <button
                      type="button"
                      onClick={openNewForm}
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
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
                      className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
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
                          className="space-y-2.5"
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
                  className="lg:col-span-6 xl:col-span-5 flex flex-col gap-2 overflow-y-auto min-h-0 rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-2.5"
                >
                  {filtered.length === 0 ? (
                    <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-center py-12 px-4 text-chrome-muted text-[13px] space-y-2.5">
                      <Search className="w-7 h-7 mx-auto opacity-45" />
                      <div>{t('vault.noSearchMatches')}</div>
                      <button
                        type="button"
                        onClick={() => setSearch('')}
                        className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] text-chrome"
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
                    <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-5">
                      <div className="flex items-start justify-between gap-3 pb-4 border-b border-[var(--aether-border)]">
                        <div className="min-w-0 space-y-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <h2 className="text-[17px] font-bold text-chrome truncate">
                              {selectedEntry.title}
                            </h2>
                            {selectedEntry.hasTotp && (
                              <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold">
                                {t('vault.totpBadge')}
                              </span>
                            )}
                          </div>
                          {selectedEntry.origin && (
                            <div className="inline-flex items-center gap-1.5 text-[12px] font-mono text-[var(--aether-tonal-teal)] break-all">
                              <Globe className="w-3.5 h-3.5 shrink-0" />
                              <span>{selectedEntry.origin}</span>
                            </div>
                          )}
                        </div>
                        <div className="flex items-center gap-1.5 shrink-0">
                          <button
                            type="button"
                            onClick={() => void openEditForm(selectedEntry.id)}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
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
                                className="px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold"
                              >
                                {t('vault.confirmDelete')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteId(null)}
                                className="px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px]"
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
                              className="p-2 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>

                      {/* Credential Fields */}
                      <div className="space-y-3">
                        {/* Username */}
                        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted">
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
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11.5px] font-medium shrink-0"
                          >
                            {detailCopied === 'user' ? (
                              <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                            ) : (
                              <Copy className="w-3.5 h-3.5" />
                            )}
                            {t('common.copy')}
                          </button>
                        </div>

                        {/* Password */}
                        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted">
                              {t('vault.password')}
                            </div>
                            <div className="font-mono text-[13.5px] text-chrome break-all mt-0.5 select-text">
                              {revealed[selectedEntry.id] ? (
                                <span className="text-[var(--aether-tonal-teal)]">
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
                              className="p-2 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome"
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
                              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11.5px] font-semibold"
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
                          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1">
                            <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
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
