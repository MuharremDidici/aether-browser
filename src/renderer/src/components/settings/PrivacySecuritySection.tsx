import React, { useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  Check,
  CheckCircle2,
  Flame,
  Globe,
  KeyRound,
  Loader2,
  Lock,
  Plus,
  Puzzle,
  RefreshCw,
  Server,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
  Zap,
} from 'lucide-react';
import { INTERNAL_EXTENSIONS_URL, TOR_EXIT_COUNTRIES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { FilterListInfo, FilterListsStatus, UserAgentPreset } from '@shared/types';
import type { SecurityAuditSummary, ShieldConfig, TunnelMode } from '@shared/security-types';

type ExtendedShieldConfig = ShieldConfig & {
  smartscreenEnabled?: boolean;
  strictOriginIsolation?: boolean;
  strictTrackingPrevention?: boolean;
};

type ExtendedSecurityAudit = SecurityAuditSummary & {
  smartscreenEnabled?: boolean;
  strictTrackingPrevention?: boolean;
  strictOriginIsolation?: boolean;
  ed25519KeyConfigured?: boolean;
  authenticodeSigned?: boolean;
  helloHardwareBacked?: boolean;
};
import {
  TabsCoreContext,
  useApi,
  useOverlayCore,
  usePermissionPrompt,
  useSettingsCore,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import {
  formatDate,
  formatNumber,
  isValidCustomProxyUrl,
  resolveIntlLocale,
} from '../../utils/format';
import {
  NEVER_SAVE_CHANGED_EVENT,
  clearNeverSaveOrigins,
  loadNeverSaveOrigins,
  normalizeTimestampMs,
  removeNeverSaveOrigin,
} from '../vault/vaultUtils';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

function normalizeDomainInput(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const withScheme = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)
      ? trimmed
      : `https://${trimmed}`;
    return new URL(withScheme).hostname.replace(/\.+$/, '').toLowerCase();
  } catch {
    const hostPart = (trimmed.replace(/^https?:\/\//i, '').split('/')[0] ?? '').split(':')[0] ?? '';
    return hostPart.replace(/\.+$/, '').toLowerCase();
  }
}

function isValidHttpsUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!/^https:\/\//i.test(trimmed)) return false;
  try {
    const u = new URL(trimmed);
    return u.protocol === 'https:' && u.hostname.length > 0;
  } catch {
    return false;
  }
}

export const PrivacySecuritySection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const tabsCore = useContext(TabsCoreContext);
  const { showToast } = useToast();
  const { setClearDataModalOpen } = useOverlayCore();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const {
    tunnelStatus,
    tunnelConfig,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    updateTunnelConfig,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { t, lang } = useI18n();

  const userAgentPreset: UserAgentPreset = settings.userAgentPreset ?? 'default';
  const forgetfulDomains: string[] = settings.shield.forgetfulDomains ?? [];
  const disabledFilterLists: string[] = settings.shield.disabledFilterLists ?? [];
  const customFilterUrls: string[] = settings.shield.customFilterUrls ?? [];
  const shieldMasterEnabled = Boolean(settings.shield.enabled);
  const extShield = settings.shield as ExtendedShieldConfig;

  const [customRule, setCustomRule] = useState('');
  const [forgetfulInput, setForgetfulInput] = useState('');
  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);
  const [pendingListIds, setPendingListIds] = useState<Record<string, boolean>>({});
  const [customFilterBusy, setCustomFilterBusy] = useState(false);
  const [dohCustomUrl, setDohCustomUrl] = useState(settings.shield.dohCustomUrl ?? '');
  const [dohError, setDohError] = useState('');
  const [customProxyDraft, setCustomProxyDraft] = useState(tunnelConfig.customProxyUrl ?? '');
  const [customProxyError, setCustomProxyError] = useState('');
  const [confirmProxySwitch, setConfirmProxySwitch] = useState(false);
  const [panicConfirm, setPanicConfirm] = useState(false);
  const [burning, setBurning] = useState(false);
  const [customFilterUrlInput, setCustomFilterUrlInput] = useState('');
  const [blockRuleError, setBlockRuleError] = useState('');
  const [forgetfulError, setForgetfulError] = useState('');
  const [switchingMode, setSwitchingMode] = useState(false);
  const [rotatingCircuit, setRotatingCircuit] = useState(false);
  const [chunkSizeDraft, setChunkSizeDraft] = useState<number>(tunnelConfig.dpiChunkSize ?? 2);
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());
  const [securityAudit, setSecurityAudit] = useState<ExtendedSecurityAudit | null>(null);
  const chunkTimerRef = useRef<number | null>(null);
  const pendingChunkSizeRef = useRef<number | null>(null);
  const updateTunnelConfigRef = useRef(updateTunnelConfig);
  updateTunnelConfigRef.current = updateTunnelConfig;

  const clearDataShortcut = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides)['privacy.clear-data'],
    [settings.shortcutOverrides]
  );

  const regionNames = useMemo(() => {
    try {
      return new Intl.DisplayNames([resolveIntlLocale(lang) ?? lang], { type: 'region' });
    } catch {
      return null;
    }
  }, [lang]);

  useEffect(() => {
    setChunkSizeDraft(tunnelConfig.dpiChunkSize ?? 2);
  }, [tunnelConfig.dpiChunkSize]);

  useEffect(() => {
    setDohCustomUrl(settings.shield.dohCustomUrl ?? '');
    setDohError('');
  }, [settings.shield.dohCustomUrl]);

  useEffect(() => {
    setCustomProxyDraft(tunnelConfig.customProxyUrl ?? '');
    setCustomProxyError('');
    setConfirmProxySwitch(false);
  }, [tunnelConfig.customProxyUrl]);

  useEffect(() => {
    if (tunnelStatus.mode === 'proxy') {
      setConfirmProxySwitch(false);
    }
  }, [tunnelStatus.mode]);

  useEffect(() => {
    let active = true;
    const syncNeverSave = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
    window.addEventListener('storage', syncNeverSave);
    api.security
      .getFilterLists()
      .then((res) => {
        if (active) setFilterStatus(res);
      })
      .catch((err) => {
        if (active) {
          showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
        }
      });
    if (typeof api.security.getAudit === 'function') {
      api.security
        .getAudit()
        .then((audit) => {
          if (active) setSecurityAudit(audit as ExtendedSecurityAudit);
        })
        .catch(() => {});
    }
    return () => {
      active = false;
      window.removeEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
      window.removeEventListener('storage', syncNeverSave);
    };
  }, [api, showToast, t]);

  useEffect(() => {
    return () => {
      if (chunkTimerRef.current !== null) {
        window.clearTimeout(chunkTimerRef.current);
        chunkTimerRef.current = null;
        if (pendingChunkSizeRef.current !== null) {
          const pending = pendingChunkSizeRef.current;
          pendingChunkSizeRef.current = null;
          void updateTunnelConfigRef.current({ dpiChunkSize: pending });
        }
      }
    };
  }, []);

  const updateShieldSafe = async (patch: Partial<ExtendedShieldConfig>) => {
    try {
      await api.security.updateShieldConfig(patch as Partial<ShieldConfig>);
      onSettingSaved?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const handleSelectTunnelMode = async (mode: TunnelMode) => {
    if (switchingMode) return;
    setSwitchingMode(true);
    try {
      await setTunnelMode(mode);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSwitchingMode(false);
    }
  };

  const handleTorAction = async () => {
    if (rotatingCircuit) return;
    setRotatingCircuit(true);
    try {
      if (tunnelStatus.state === 'error') {
        await setTunnelMode('tor');
      } else {
        await newTorCircuit();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setRotatingCircuit(false);
    }
  };

  const handleUpdateFilterLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: formatNumber(total, lang) }), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
    } finally {
      setUpdatingLists(false);
    }
  };

  const handleToggleFilterList = async (fl: FilterListInfo, enabled: boolean) => {
    setPendingListIds((prev) => ({ ...prev, [fl.id]: true }));
    try {
      const res = await api.security.setFilterListEnabled?.(fl.id, enabled);
      if (!res || res.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      if (res && Array.isArray(res.lists)) {
        setFilterStatus({ totalRules: res.totalRules ?? 0, lists: res.lists });
      } else {
        const fresh = await api.security.getFilterLists();
        setFilterStatus(fresh);
      }
      onSettingSaved?.();
      showToast(`${fl.name}: ${enabled ? t('common.active') : t('common.disabled')}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setPendingListIds((prev) => {
        const next = { ...prev };
        delete next[fl.id];
        return next;
      });
    }
  };

  const handleAddCustomFilterUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customFilterUrlInput.trim();
    if (!isValidHttpsUrl(trimmed)) {
      showToast(t('filters.invalidFilterUrl'), 'error');
      return;
    }
    if (customFilterUrls.includes(trimmed)) {
      setCustomFilterUrlInput('');
      return;
    }
    setCustomFilterBusy(true);
    try {
      const res = await api.security.addCustomFilterUrl?.(trimmed);
      if (!res || res.ok === false) {
        showToast(t('filters.invalidFilterUrl'), 'error');
        return;
      }
      setCustomFilterUrlInput('');
      if (res && Array.isArray(res.lists)) {
        setFilterStatus({ totalRules: res.totalRules ?? 0, lists: res.lists });
      } else {
        const fresh = await api.security.getFilterLists();
        setFilterStatus(fresh);
      }
      onSettingSaved?.();
      showToast(`${t('filters.title')}: ${trimmed}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCustomFilterBusy(false);
    }
  };

  const handleRemoveCustomFilterUrl = async (url: string) => {
    setCustomFilterBusy(true);
    try {
      const res = await api.security.removeCustomFilterUrl?.(url);
      if (!res || res.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      if (res && Array.isArray(res.lists)) {
        setFilterStatus({ totalRules: res.totalRules ?? 0, lists: res.lists });
      } else {
        const fresh = await api.security.getFilterLists();
        setFilterStatus(fresh);
      }
      onSettingSaved?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCustomFilterBusy(false);
    }
  };

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      setPanicConfirm(false);
      showToast(t('panic.doneToast'), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('panic.title'), 'error');
    } finally {
      setBurning(false);
    }
  };

  const handleAddBlockRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const rule = customRule.trim();
    if (!rule) {
      setBlockRuleError(t('settings.customBlocklist'));
      return;
    }
    setBlockRuleError('');
    if (settings.shield.customBlocklist.includes(rule)) return;
    try {
      await api.security.updateShieldConfig({
        customBlocklist: [...settings.shield.customBlocklist, rule],
      });
      setCustomRule('');
      onSettingSaved?.();
      showToast(`${t('settings.addRule')}: ${rule}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const handleAddForgetfulDomain = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeDomainInput(forgetfulInput);
    if (!normalized) {
      setForgetfulError(t('privacy.forgetfulPlaceholder'));
      return;
    }
    setForgetfulError('');
    if (forgetfulDomains.some((d) => d.trim().replace(/\.+$/, '').toLowerCase() === normalized)) {
      setForgetfulInput('');
      return;
    }
    try {
      const res = await toggleForgetfulDomain(normalized);
      setForgetfulInput('');
      if (res.enabled) {
        onSettingSaved?.();
        showToast(`${t('privacy.forgetfulTitle')}: ${res.domain || normalized}`, 'shield');
      }
    } catch {
      showToast(t('privacy.forgetfulTitle'), 'error');
    }
  };

  const handleSaveCustomDoh = async () => {
    const trimmed = dohCustomUrl.trim();
    if (!isValidHttpsUrl(trimmed)) {
      const msg = t('privacy.invalidDohUrl');
      setDohError(msg);
      showToast(msg, 'error');
      return;
    }
    setDohError('');
    try {
      await api.security.updateShieldConfig({
        dohCustomUrl: trimmed,
      });
      onSettingSaved?.();
      showToast(t('doh.title'), 'shield');
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('common.actionFailed');
      setDohError(msg);
      showToast(msg, 'error');
    }
  };

  const handleSaveCustomProxy = async (skipConfirm = false) => {
    const trimmed = customProxyDraft.trim();
    if (!trimmed) {
      setCustomProxyError('');
      setConfirmProxySwitch(false);
      if (!tunnelConfig.customProxyUrl) {
        return;
      }
      try {
        await updateTunnelConfig({
          customProxyUrl: '',
          ...(tunnelStatus.mode === 'proxy' ? { mode: 'off' as const } : {}),
        });
        onSettingSaved?.();
        showToast(t('tunnel.saveCustomProxy'), 'shield');
      } catch (err) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
      return;
    }
    if (!isValidCustomProxyUrl(trimmed)) {
      const msg = t('tunnel.invalidProxyUrl');
      setCustomProxyError(msg);
      setConfirmProxySwitch(false);
      showToast(msg, 'error');
      return;
    }
    setCustomProxyError('');
    if (!skipConfirm && tunnelStatus.mode !== 'proxy') {
      setConfirmProxySwitch(true);
      return;
    }
    setConfirmProxySwitch(false);
    try {
      await updateTunnelConfig({ mode: 'proxy', customProxyUrl: trimmed });
      onSettingSaved?.();
      showToast(t('tunnel.saveCustomProxy'), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const tunnelStatusBadge = (() => {
    if (tunnelStatus.state === 'connected') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[10.5px] font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-tonal-teal)]" />
          {t('tunnel.statusConnected')}
        </span>
      );
    }
    if (tunnelStatus.state === 'connecting') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] font-mono text-[10.5px] font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-warning-fg)] animate-pulse" />
          {t('tunnel.statusConnecting')}
        </span>
      );
    }
    if (tunnelStatus.state === 'error') {
      return (
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] font-mono text-[10.5px] font-semibold">
          <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-danger-fg)]" />
          {t('tunnel.statusError')}
        </span>
      );
    }
    return (
      <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono text-[10.5px] font-medium">
        {t('tunnel.statusOff')}
      </span>
    );
  })();

  const tunnelModeOptions: Array<{
    id: TunnelMode;
    label: string;
    desc: string;
    icon: React.ReactNode;
    recommended?: boolean;
  }> = [
    {
      id: 'off',
      label: t('tunnel.modeOff'),
      desc: t('tunnel.modeOffDesc'),
      icon: <Globe className="w-3.5 h-3.5 text-chrome-muted" />,
    },
    {
      id: 'doh',
      label: t('tunnel.modeDoh'),
      desc: t('tunnel.modeDohDesc'),
      icon: <Shield className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />,
    },
    {
      id: 'fast-dpi',
      label: t('tunnel.modeFastDpi'),
      desc: t('tunnel.modeFastDpiDesc'),
      icon: <Zap className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />,
      recommended: true,
    },
    {
      id: 'proxy',
      label: t('tunnel.modeProxy'),
      desc: t('tunnel.modeProxyDesc'),
      icon: <Server className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />,
    },
    {
      id: 'tor',
      label: t('tunnel.modeTor'),
      desc: t('tunnel.modeTorDesc'),
      icon: <Lock className="w-3.5 h-3.5 text-accent" />,
    },
  ];

  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));

  return (
    <>
      <SectionTitle title={t('settings.privacy')} desc={t('settings.privacyDesc')} />

      {/* Aether Tunnel (Zero-Restart Local Switchboard: Off / DoH / Fast DPI / Embedded Tor) */}
      <SettingCard
        title={t('tunnel.settingsTitle')}
        description={t('tunnel.settingsDesc')}
        badge={tunnelStatusBadge}
        headerAction={
          <button
            type="button"
            disabled={tunnelTesting}
            onClick={() => void testTunnelConnection()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11.5px] font-medium text-chrome disabled:opacity-50"
          >
            {tunnelTesting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--aether-tonal-indigo)]" />
            ) : (
              <Activity className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            )}
            {tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}
          </button>
        }
      >
        {/* 4-Mode Switchboard Grid */}
        <div
          role="radiogroup"
          aria-label={t('tunnel.settingsTitle')}
          className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}
        >
          {tunnelModeOptions.map((opt) => {
            const active = tunnelStatus.mode === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={active}
                disabled={switchingMode}
                onClick={() => void handleSelectTunnelMode(opt.id)}
                className={`p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-left transition-[background-color,opacity] space-y-1 disabled:opacity-60 ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-[12.5px] font-semibold text-chrome">
                    {opt.icon}
                    <span>{opt.label}</span>
                  </span>
                  {opt.recommended && (
                    <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10px] font-semibold shrink-0">
                      {t('tunnel.recommendedBadge')}
                    </span>
                  )}
                </div>
                <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        {/* Live Tor Bootstrap / Circuit Bar */}
        {tunnelStatus.mode === 'tor' && (
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[11.5px] flex-wrap">
                <span className="font-semibold text-chrome">{t('tunnel.torProgressLabel')}</span>
                <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-chrome-muted text-[10.5px] font-mono">
                  {t('tunnel.torEngineLabel')}
                </span>
                {typeof tunnelStatus.torCircuitGeneration === 'number' &&
                  tunnelStatus.torCircuitGeneration > 0 && (
                    <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10.5px] font-mono tabular-nums">
                      {t('tunnel.circuitGen', { gen: tunnelStatus.torCircuitGeneration })}
                    </span>
                  )}
              </div>
              <button
                type="button"
                disabled={rotatingCircuit}
                onClick={() => void handleTorAction()}
                className="inline-flex items-center gap-1.5 px-3 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11px] font-semibold disabled:opacity-50"
              >
                <RefreshCw className={`w-3 h-3 ${rotatingCircuit ? 'animate-spin' : ''}`} />
                {tunnelStatus.state === 'error'
                  ? t('tunnel.torRetry')
                  : t('tunnel.newTorCircuit')}
              </button>
            </div>
            {tunnelStatus.state === 'connecting' && (
              <div className="space-y-1">
                <div
                  role="progressbar"
                  aria-label={t('tunnel.torProgressLabel')}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={torPercent}
                  className="h-1.5 rounded-full bg-[var(--aether-tonal-surface)] overflow-hidden"
                >
                  <div
                    className="h-full w-full bg-[var(--aether-tonal-teal)] origin-left transition-transform duration-300"
                    style={{ transform: `scaleX(${Math.max(0, Math.min(1, torPercent / 100))})` }}
                  />
                </div>
                <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                  <span className="truncate">{tunnelStatus.torStatusText}</span>
                  <span className="font-mono font-semibold text-chrome">{torPercent}%</span>
                </div>
              </div>
            )}
          </div>
        )}

        {/* Live Telemetry & Diagnostics Strip */}
        {(tunnelStatus.proxyPort > 0 ||
          (tunnelStatus.dohQueriesTotal ?? 0) > 0 ||
          (tunnelStatus.blockedLeaks ?? 0) > 0) && (
          <div className="flex flex-wrap items-center gap-2 text-[11px] text-chrome-muted tabular-nums">
            {tunnelStatus.proxyPort > 0 && (
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] font-mono">
                {t('tunnel.localProxy')}: 127.0.0.1:{tunnelStatus.proxyPort}
              </span>
            )}
            {typeof tunnelStatus.dohQueriesTotal === 'number' && tunnelStatus.mode !== 'off' && (
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
                {t('tunnel.dohQueries')}:{' '}
                <strong className="font-mono text-[var(--aether-tonal-teal)]">{tunnelStatus.dohQueriesTotal}</strong>
                {typeof tunnelStatus.dohCacheHits === 'number' && (
                  <span className="opacity-75">
                    ({t('tunnel.cacheHits')}: {tunnelStatus.dohCacheHits})
                  </span>
                )}
              </span>
            )}
            {typeof tunnelStatus.blockedLeaks === 'number' && tunnelStatus.blockedLeaks > 0 && (
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                <ShieldCheck className="w-3 h-3" />
                {t('tunnel.blockedLeaks')}: {tunnelStatus.blockedLeaks}
              </span>
            )}
            {tunnelStatus.dpiActive && (
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                {t('tunnel.dpiActive')}
              </span>
            )}
          </div>
        )}

        {/* Tunnel Test Result Banner */}
        {lastTestResult && (
          <div
            className={`flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl border text-[11.5px] ${
              lastTestResult.ok
                ? 'bg-[var(--aether-success-bg)] border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
                : 'bg-[var(--aether-danger-bg)] border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
            }`}
          >
            <div className="flex items-center gap-2 min-w-0">
              {lastTestResult.ok ? (
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
              ) : (
                <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
              )}
              <span className="truncate font-medium">{lastTestResult.message}</span>
            </div>
            <div className="flex items-center gap-2 font-mono text-[11px] tabular-nums shrink-0">
              <span>{lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}</span>
              {typeof lastTestResult.latencyMs === 'number' && (
                <span>{lastTestResult.latencyMs} ms</span>
              )}
            </div>
          </div>
        )}

        {/* Tunnel Error Callout */}
        {tunnelStatus.lastError && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11.5px]">
            <ShieldAlert className="w-4 h-4 shrink-0" />
            <span className="break-words">{tunnelStatus.lastError}</span>
          </div>
        )}

        {/* Tunnel Fine Configuration Toggles */}
        <div className="space-y-1 pt-2 border-t border-[var(--aether-border)]">
          <SettingRow
            label={t('tunnel.autoConnectOnStart')}
            description={t('tunnel.autoConnectOnStartDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('tunnel.autoConnectOnStart')}
              checked={Boolean(tunnelConfig.autoConnectOnStart)}
              onChange={(v) => {
                void updateTunnelConfig({ autoConnectOnStart: v })
                  .then(() => onSettingSaved?.())
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
            />
          </SettingRow>

          <SettingRow
            label={t('tunnel.dpiSplitSni')}
            description={t('tunnel.dpiSplitSniDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('tunnel.dpiSplitSni')}
              checked={Boolean(tunnelConfig.dpiSplitSni)}
              onChange={(v) => {
                void updateTunnelConfig({ dpiSplitSni: v })
                  .then(() => onSettingSaved?.())
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
            />
          </SettingRow>

          {tunnelConfig.dpiSplitSni && (
            <div className="flex flex-wrap items-center justify-between gap-3 py-1.5 pl-3 border-l-2 border-accent/40 text-[12px]">
              <span className="text-chrome-secondary">
                {t('tunnel.sniChunkSize')}:{' '}
                <strong className="font-mono text-chrome tabular-nums">{chunkSizeDraft} B</strong>
              </span>
              <div className="flex items-center gap-2">
                <span className="text-[10.5px] text-chrome-muted tabular-nums">1</span>
                <input
                  type="range"
                  min={1}
                  max={32}
                  step={1}
                  aria-label={t('tunnel.sniChunkSize')}
                  value={chunkSizeDraft}
                  onChange={(e) => {
                    const nextVal = Number(e.target.value);
                    setChunkSizeDraft(nextVal);
                    pendingChunkSizeRef.current = nextVal;
                    if (chunkTimerRef.current !== null) {
                      window.clearTimeout(chunkTimerRef.current);
                    }
                    chunkTimerRef.current = window.setTimeout(() => {
                      chunkTimerRef.current = null;
                      pendingChunkSizeRef.current = null;
                      void updateTunnelConfigRef.current({ dpiChunkSize: nextVal });
                    }, 180);
                  }}
                  className="w-32 accent-[var(--aether-accent)]"
                />
                <span className="text-[10.5px] text-chrome-muted tabular-nums">32</span>
              </div>
            </div>
          )}

          <SettingRow
            label={t('tunnel.exitCountry')}
            description={t('tunnel.exitCountryHint')}
          >
            <select
              aria-label={t('tunnel.exitCountry')}
              value={tunnelConfig.torExitCountry || ''}
              onChange={(e) => {
                void updateTunnelConfig({ torExitCountry: e.target.value })
                  .then(() => onSettingSaved?.())
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
            >
              <option value="">{t('tunnel.exitCountryAuto')}</option>
              {TOR_EXIT_COUNTRIES.map((c) => {
                const code = c.code.toUpperCase();
                let localized: string | undefined;
                try {
                  localized = regionNames?.of(code);
                } catch {
                  localized = undefined;
                }
                return (
                  <option key={c.code} value={c.code}>
                    {localized ? `${localized} (${code})` : c.label}
                  </option>
                );
              })}
            </select>
          </SettingRow>

          <SettingRow
            label={t('tunnel.blockLanInTor')}
            description={t('tunnel.blockLanInTorDesc')}
          >
            <ToggleSwitch
              ariaLabel={t('tunnel.blockLanInTor')}
              checked={Boolean(tunnelConfig.blockLanInTor)}
              onChange={(v) => {
                void updateTunnelConfig({ blockLanInTor: v })
                  .then(() => onSettingSaved?.())
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
            />
          </SettingRow>

          <SettingRow
            label={t('tunnel.customProxyLabel')}
            description={t('tunnel.customProxyHint')}
          >
            <div className="flex flex-col items-end gap-1 max-w-xs w-full">
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleSaveCustomProxy(false);
                }}
                className="flex items-center gap-1.5 w-full"
              >
                <input
                  type="text"
                  value={customProxyDraft}
                  onChange={(e) => {
                    setCustomProxyDraft(e.target.value);
                    if (customProxyError) setCustomProxyError('');
                    if (confirmProxySwitch) setConfirmProxySwitch(false);
                  }}
                  placeholder={t('tunnel.customProxyPlaceholder')}
                  aria-label={t('tunnel.customProxyLabel')}
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono text-chrome outline-none"
                />
                <button
                  type="submit"
                  disabled={!customProxyDraft.trim() && !tunnelConfig.customProxyUrl}
                  className="inline-flex items-center gap-1 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold hover:opacity-95 disabled:opacity-50 shrink-0"
                >
                  <Check className="w-3 h-3" />
                  {t('tunnel.saveCustomProxy')}
                </button>
              </form>
              {confirmProxySwitch && (
                <div className="w-full rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] p-2.5 space-y-2 text-[11px]">
                  <p className="text-[var(--aether-warning-fg)] leading-snug font-medium">
                    {t('tunnel.confirmSwitchToProxy')}
                  </p>
                  <div className="flex items-center justify-end gap-1.5">
                    <button
                      type="button"
                      onClick={() => setConfirmProxySwitch(false)}
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome"
                    >
                      {t('common.cancel')}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleSaveCustomProxy(true)}
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold hover:opacity-95"
                    >
                      {t('common.confirm')}
                    </button>
                  </div>
                </div>
              )}
              {customProxyError && (
                <span className="text-[11px] text-[var(--aether-danger-fg)]">{customProxyError}</span>
              )}
              {tunnelStatus.customProxyDisplay && (
                <span className="text-[10.5px] font-mono text-chrome-muted">
                  {tunnelStatus.customProxyDisplay}
                </span>
              )}
            </div>
          </SettingRow>
        </div>

        <p className="text-[11px] text-[var(--aether-tonal-on-teal-soft)] bg-[var(--aether-tonal-teal-soft)] rounded-[12px] px-3.5 py-2.5">
          {t('tunnel.settingsLiveDohNote')}
        </p>
      </SettingCard>

      {/* DNS-over-HTTPS (DoH) */}
      <SettingCard title={t('doh.title')} description={t('doh.desc')}>
        <p className="text-[11px] text-chrome-muted bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] rounded-[12px] px-3.5 py-2.5 leading-snug">
          {t('tunnel.dohScopeNote')}
        </p>
        <SettingRow label={t('doh.title')}>
          <ToggleSwitch
            ariaLabel={t('doh.title')}
            checked={Boolean(settings.shield.dohEnabled)}
            onChange={(v) => void updateShieldSafe({ dohEnabled: v })}
          />
        </SettingRow>
        {settings.shield.dohEnabled && (
          <div className="space-y-2.5 pt-2 border-t border-[var(--aether-border)]">
            <SettingRow label={t('doh.provider')}>
              <select
                aria-label={t('doh.provider')}
                value={settings.shield.dohProvider || 'cloudflare'}
                onChange={(e) => void updateShieldSafe({ dohProvider: e.target.value })}
                className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
              >
                <option value="cloudflare">{t('doh.cloudflare')}</option>
                <option value="quad9">{t('doh.quad9')}</option>
                <option value="google">{t('doh.google')}</option>
                <option value="mullvad">{t('doh.mullvad')}</option>
                <option value="nextdns">{t('doh.nextdns')}</option>
                <option value="adguard">{t('doh.adguard')}</option>
                <option value="custom">{t('doh.custom')}</option>
              </select>
            </SettingRow>
            {settings.shield.dohProvider === 'custom' && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleSaveCustomDoh();
                }}
                className="space-y-1.5"
              >
                <label className="block text-[11px] text-chrome-muted">
                  {t('tunnel.customDohLabel')}
                </label>
                <div className="flex gap-2">
                  <input
                    value={dohCustomUrl}
                    onChange={(e) => {
                      setDohCustomUrl(e.target.value);
                      if (dohError) setDohError('');
                    }}
                    placeholder={t('doh.customUrlPlaceholder')}
                    aria-label={t('doh.custom')}
                    className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
                  />
                  <button
                    type="submit"
                    className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
                  >
                    {t('common.save')}
                  </button>
                </div>
                {dohError && (
                  <p className="text-[11px] text-[var(--aether-danger-fg)]">{dohError}</p>
                )}
              </form>
            )}
          </div>
        )}
      </SettingCard>

      {/* Shield Pro Protections */}
      <SettingCard title={t('settings.shieldProtections')}>
        <SettingRow label={t('settings.enableShield')}>
          <ToggleSwitch
            ariaLabel={t('settings.enableShield')}
            checked={shieldMasterEnabled}
            onChange={(v) => void updateShieldSafe({ enabled: v })}
          />
        </SettingRow>
        <div
          className={`space-y-3 pt-2 border-t border-chrome transition-opacity ${
            shieldMasterEnabled ? '' : 'opacity-45 pointer-events-none'
          }`}
        >
          <div className="space-y-1">
            <SettingRow label={t('settings.blockAds')}>
              <ToggleSwitch
                ariaLabel={t('settings.blockAds')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.blockAds}
                onChange={(v) => void updateShieldSafe({ blockAds: v })}
              />
            </SettingRow>
            <SettingRow label={t('settings.blockTrackers')}>
              <ToggleSwitch
                ariaLabel={t('settings.blockTrackers')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.blockTrackers}
                onChange={(v) => void updateShieldSafe({ blockTrackers: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.blockAnnoyances')}>
              <ToggleSwitch
                ariaLabel={t('shield.blockAnnoyances')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(settings.shield.blockAnnoyances)}
                onChange={(v) => void updateShieldSafe({ blockAnnoyances: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.blockCookieBanners')}>
              <ToggleSwitch
                ariaLabel={t('shield.blockCookieBanners')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(settings.shield.blockCookieBanners)}
                onChange={(v) => void updateShieldSafe({ blockCookieBanners: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.blockPopups')}>
              <ToggleSwitch
                ariaLabel={t('shield.blockPopups')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(settings.shield.blockPopups)}
                onChange={(v) => void updateShieldSafe({ blockPopups: v })}
              />
            </SettingRow>
          </div>

          <div className="space-y-1 pt-2 border-t border-chrome">
            <SettingRow label={t('shield.safeBrowsing')}>
              <ToggleSwitch
                ariaLabel={t('shield.safeBrowsing')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(settings.shield.safeBrowsing)}
                onChange={(v) => void updateShieldSafe({ safeBrowsing: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.blockMiners')}>
              <ToggleSwitch
                ariaLabel={t('shield.blockMiners')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.blockCryptominers}
                onChange={(v) => void updateShieldSafe({ blockCryptominers: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.httpsOnly')}>
              <ToggleSwitch
                ariaLabel={t('shield.httpsOnly')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.httpsOnly}
                onChange={(v) => void updateShieldSafe({ httpsOnly: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.antiFingerprint')}>
              <ToggleSwitch
                ariaLabel={t('shield.antiFingerprint')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.antiFingerprint}
                onChange={(v) => void updateShieldSafe({ antiFingerprint: v })}
              />
            </SettingRow>
            <SettingRow label={t('shield.block3pCookies')}>
              <ToggleSwitch
                ariaLabel={t('shield.block3pCookies')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.blockThirdPartyCookies}
                onChange={(v) => void updateShieldSafe({ blockThirdPartyCookies: v })}
              />
            </SettingRow>
            <SettingRow label={t('settings.stripTracking')}>
              <ToggleSwitch
                ariaLabel={t('settings.stripTracking')}
                disabled={!shieldMasterEnabled}
                checked={settings.shield.stripTrackingParams}
                onChange={(v) => void updateShieldSafe({ stripTrackingParams: v })}
              />
            </SettingRow>
            <SettingRow
              label={t('settings.smartscreenLabel')}
              description={t('settings.smartscreenDesc')}
            >
              <ToggleSwitch
                ariaLabel={t('settings.smartscreenLabel')}
                disabled={!shieldMasterEnabled}
                checked={extShield.smartscreenEnabled ?? true}
                onChange={(v) => void updateShieldSafe({ smartscreenEnabled: v })}
              />
            </SettingRow>
            <SettingRow
              label={t('settings.strictTrackingLabel')}
              description={t('settings.strictTrackingDesc')}
            >
              <ToggleSwitch
                ariaLabel={t('settings.strictTrackingLabel')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(extShield.strictTrackingPrevention)}
                onChange={(v) => void updateShieldSafe({ strictTrackingPrevention: v })}
              />
            </SettingRow>
            <SettingRow
              label={t('settings.strictOriginIsolationLabel')}
              description={t('settings.strictOriginIsolationDesc')}
            >
              <ToggleSwitch
                ariaLabel={t('settings.strictOriginIsolationLabel')}
                disabled={!shieldMasterEnabled}
                checked={Boolean(extShield.strictOriginIsolation)}
                onChange={(v) => void updateShieldSafe({ strictOriginIsolation: v })}
              />
            </SettingRow>
          </div>
        </div>
      </SettingCard>

      {/* Honest Security & Binary Verification Audit */}
      <SettingCard title={t('error.securitySettings')}>
        <div className="space-y-1">
          {(
            [
              {
                label: t('settings.auditEd25519'),
                ok: Boolean(securityAudit?.ed25519KeyConfigured),
                okLabel: t('settings.auditConfigured'),
                noLabel: t('settings.auditUnconfigured'),
              },
              {
                label: t('settings.auditAuthenticode'),
                ok: Boolean(securityAudit?.authenticodeSigned),
                okLabel: t('settings.auditConfigured'),
                noLabel: t('settings.auditUnsigned'),
              },
              {
                label: t('settings.auditHelloHardware'),
                ok: Boolean(securityAudit?.helloHardwareBacked),
                okLabel: t('settings.auditConfigured'),
                noLabel: t('settings.auditUnconfigured'),
              },
            ] as const
          ).map((item) => (
            <SettingRow key={item.label} label={item.label}>
              <span
                className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold ${
                  securityAudit === null
                    ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
                    : item.ok
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
                }`}
              >
                {securityAudit === null ? (
                  '—'
                ) : (
                  <>
                    {item.ok ? (
                      <ShieldCheck className="w-3 h-3 shrink-0" />
                    ) : (
                      <ShieldAlert className="w-3 h-3 shrink-0" />
                    )}
                    <span>{item.ok ? item.okLabel : item.noLabel}</span>
                  </>
                )}
              </span>
            </SettingRow>
          ))}
        </div>
      </SettingCard>

      {/* Chrome / MV3 Extensions */}
      <SettingCard title={t('settings.extensionsSection')}>
        <SettingRow
          label={t('extensions.globalToggle')}
          description={t('extensions.globalToggleDesc')}
        >
          <ToggleSwitch
            ariaLabel={t('extensions.globalToggle')}
            checked={settings.extensionsEnabled ?? true}
            onChange={async (v) => {
              try {
                await api.settings.update({ extensionsEnabled: v });
                onSettingSaved?.();
                showToast(t('settings.savedToast'), 'shield');
              } catch (err) {
                showToast(
                  err instanceof Error ? err.message : t('common.actionFailed'),
                  'error'
                );
              }
            }}
          />
        </SettingRow>
        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-3">
          <span className="text-[11.5px] text-chrome-muted">{t('extensions.subtitle')}</span>
          <button
            type="button"
            onClick={() => {
              if (tabsCore?.openInternalPage) {
                void tabsCore.openInternalPage('extensions');
              } else {
                void api.tabs.create({ url: INTERNAL_EXTENSIONS_URL, activate: true });
              }
            }}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome shrink-0"
          >
            <Puzzle className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
            <span>{t('extensions.title')}</span>
          </button>
        </div>
      </SettingCard>

      {/* User-Agent Preset */}
      <SettingCard title={t('settings.userAgent')}>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {(
            [
              { id: 'default', label: t('settings.uaDefault') },
              { id: 'chrome-win', label: t('settings.uaChromeWin') },
              { id: 'chrome-mac', label: t('settings.uaChromeMac') },
              { id: 'mobile-ios', label: t('settings.uaMobileIos') },
            ] as { id: UserAgentPreset; label: string }[]
          ).map((ua) => (
            <button
              key={ua.id}
              type="button"
              aria-pressed={userAgentPreset === ua.id}
              onClick={async () => {
                try {
                  await api.settings.update({
                    userAgentPreset: ua.id,
                  });
                  onSettingSaved?.();
                  showToast(`${t('settings.userAgent')}: ${ua.label}`, 'shield');
                } catch (err) {
                  showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
                }
              }}
              className={`py-2.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium transition-colors ${
                userAgentPreset === ua.id
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
              }`}
            >
              {ua.label}
            </button>
          ))}
        </div>
      </SettingCard>

      {/* Clear Data & Panic Burn */}
      <SettingCard title={t('settings.clearDataTitle')}>
        <div className="flex items-center justify-between gap-3">
          {clearDataShortcut ? <kbd className="aether-kbd">{clearDataShortcut}</kbd> : <span />}
          <button
            type="button"
            onClick={() => setClearDataModalOpen(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('settings.clearDataBtn')}
          </button>
        </div>

        <div className="pt-3 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="text-[12.5px] font-semibold text-[var(--aether-danger-fg)] flex items-center gap-1.5">
              <Flame className="w-3.5 h-3.5" />
              {t('panic.title')}
            </div>
            <p className="text-[11.5px] text-chrome-muted mt-0.5">{t('panic.confirmDesc')}</p>
          </div>
          {panicConfirm ? (
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => setPanicConfirm(false)}
                className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px]"
              >
                {t('common.cancel')}
              </button>
              <button
                type="button"
                disabled={burning}
                onClick={() => void handlePanicBurn()}
                className="px-3 py-1.5 rounded-xl bg-[#dc2626] text-white hover:bg-[#b91c1c] text-[12px] font-semibold disabled:opacity-50"
              >
                {burning ? t('panic.burning') : t('panic.button')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setPanicConfirm(true)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
            >
              <Flame className="w-3.5 h-3.5" />
              {t('panic.button')}
            </button>
          )}
        </div>
      </SettingCard>

      {/* Community Filter Lists */}
      <SettingCard title={t('filters.title')}>
        <div className="flex flex-wrap items-center justify-between gap-2 pb-1">
          <span className="font-mono text-[12px] font-semibold text-[var(--aether-tonal-teal)] tabular-nums">
            {filterStatus
              ? t('filters.rulesActive', { count: formatNumber(filterStatus.totalRules, lang) })
              : '—'}
          </span>
          <button
            type="button"
            disabled={updatingLists}
            onClick={() => void handleUpdateFilterLists()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${updatingLists ? 'animate-spin' : ''}`} />
            {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
          </button>
        </div>
        {filterStatus && filterStatus.lists.length > 0 && (
          <div className="divide-y divide-[var(--aether-border)] rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] overflow-hidden">
            {filterStatus.lists.map((fl) => {
              const isEnabled = fl.enabled ?? !disabledFilterLists.includes(fl.id);
              const updatedMs = normalizeTimestampMs(fl.updatedAt);
              return (
                <div
                  key={fl.id}
                  className="flex items-center justify-between gap-2 px-3.5 py-2.5 text-[12px]"
                >
                  <div className="min-w-0 flex-1">
                    <div className={`font-medium truncate ${isEnabled ? '' : 'opacity-50'}`}>
                      {fl.name}
                    </div>
                    <div className="text-[11px] font-mono text-chrome-muted tabular-nums">
                      {fl.ruleCount > 0 ? formatNumber(fl.ruleCount, lang) : t('common.active')}
                      {updatedMs > 0 ? ` · ${formatDate(updatedMs, lang)}` : ''}
                    </div>
                  </div>
                  <ToggleSwitch
                    size="sm"
                    disabled={Boolean(pendingListIds[fl.id])}
                    ariaLabel={fl.name}
                    checked={isEnabled}
                    onChange={(v) => void handleToggleFilterList(fl, v)}
                  />
                </div>
              );
            })}
          </div>
        )}

        <form
          onSubmit={(e) => void handleAddCustomFilterUrl(e)}
          className="pt-2 space-y-2 border-t border-[var(--aether-border)]"
        >
          <label
            htmlFor="settings-custom-filter-url"
            className="block text-[11px] font-medium text-chrome-muted"
          >
            {t('filters.customListUrlLabel')}
          </label>
          <div className="flex gap-2">
            <input
              id="settings-custom-filter-url"
              aria-label={t('filters.customListUrlLabel')}
              value={customFilterUrlInput}
              onChange={(e) => setCustomFilterUrlInput(e.target.value)}
              disabled={customFilterBusy}
              placeholder={t('filters.customListPlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="submit"
              disabled={customFilterBusy}
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0 disabled:opacity-50"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
          </div>
          {customFilterUrls.length > 0 && (
            <div className="space-y-1.5">
              {customFilterUrls.map((url) => (
                <div
                  key={url}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
                >
                  <span className="truncate">{url}</span>
                  <button
                    type="button"
                    disabled={customFilterBusy}
                    aria-label={`${t('common.delete')} ${url}`}
                    onClick={() => void handleRemoveCustomFilterUrl(url)}
                    className="p-1 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0 disabled:opacity-50"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </form>
      </SettingCard>

      {/* Forgetful Browsing (Auto-Burn Domains) */}
      <SettingCard title={t('privacy.forgetfulTitle')} description={t('privacy.forgetfulDesc')}>
        <form onSubmit={handleAddForgetfulDomain} className="space-y-1.5">
          <div className="flex gap-2">
            <input
              aria-label={t('privacy.forgetfulTitle')}
              value={forgetfulInput}
              onChange={(e) => {
                setForgetfulInput(e.target.value);
                if (forgetfulError) setForgetfulError('');
              }}
              placeholder={t('privacy.forgetfulPlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="submit"
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
          </div>
          {forgetfulError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{forgetfulError}</p>
          )}
        </form>
        {forgetfulDomains.length === 0 ? (
          <p className="text-[11px] text-chrome-muted pt-1">{t('privacy.forgetfulEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {forgetfulDomains.map((domain) => (
              <span
                key={domain}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                <Flame className="w-3 h-3 text-[var(--aether-warning-fg)] shrink-0" />
                <span>{domain}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${domain}`}
                  onClick={() => {
                    void toggleForgetfulDomain(domain)
                      .then(() => onSettingSaved?.())
                      .catch(() => {
                        showToast(t('common.actionFailed'), 'error');
                      });
                  }}
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ml-0.5"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      {/* Custom Blocklist */}
      <SettingCard title={t('settings.customBlocklist')}>
        <form onSubmit={handleAddBlockRule} className="space-y-1.5">
          <div className="flex gap-2">
            <input
              aria-label={t('settings.customBlocklist')}
              value={customRule}
              onChange={(e) => {
                setCustomRule(e.target.value);
                if (blockRuleError) setBlockRuleError('');
              }}
              placeholder="ads.example.com"
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
            />
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0"
            >
              {t('settings.addRule')}
            </button>
          </div>
          {blockRuleError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{blockRuleError}</p>
          )}
        </form>
        {settings.shield.customBlocklist.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {settings.shield.customBlocklist.map((r) => (
              <span
                key={r}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                {r}
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${r}`}
                  onClick={() =>
                    void updateShieldSafe({
                      customBlocklist: settings.shield.customBlocklist.filter((x) => x !== r),
                    })
                  }
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      {/* Vault Never-Save Password Origins */}
      <SettingCard
        title={t('vault.neverSaveTitle')}
        description={t('vault.neverSaveDesc')}
        headerAction={
          neverSaveOrigins.length > 0 ? (
            <button
              type="button"
              onClick={() => {
                clearNeverSaveOrigins();
                onSettingSaved?.();
                showToast(t('common.clear'), 'info');
              }}
              className="text-[11px] font-medium text-[var(--aether-danger-fg)] hover:underline"
            >
              {t('common.clear')}
            </button>
          ) : undefined
        }
      >
        {neverSaveOrigins.length === 0 ? (
          <p className="text-[11px] text-chrome-muted">{t('vault.neverSaveEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {neverSaveOrigins.map((originItem) => (
              <span
                key={originItem}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                <KeyRound className="w-3 h-3 text-chrome-muted shrink-0" />
                <span className="truncate max-w-[240px]" title={originItem}>
                  {originItem}
                </span>
                <button
                  type="button"
                  aria-label={`${t('vault.neverSaveRemove')}: ${originItem}`}
                  title={t('vault.neverSaveRemove')}
                  onClick={() => {
                    removeNeverSaveOrigin(originItem);
                    onSettingSaved?.();
                  }}
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ml-0.5"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>
    </>
  );
};
