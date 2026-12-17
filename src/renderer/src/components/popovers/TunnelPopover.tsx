import React, { useEffect, useMemo, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Globe,
  GlobeLock,
  RefreshCw,
  Server,
  ShieldOff,
  SlidersHorizontal,
  Waypoints,
  Zap,
} from 'lucide-react';
import { TOR_EXIT_COUNTRIES } from '@shared/constants';
import type { TunnelMode, TunnelStatus } from '@shared/security-types';

type ExtendedTunnelStatus = TunnelStatus & {
  onionSupported?: boolean;
  firstPartyIsolation?: boolean;
  torBridges?: string[];
  torEphemeralPrivate?: boolean;
  quicDirect?: boolean;
};
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import {
  formatBytes,
  formatNumber,
  isInternalUrl,
  isValidCustomProxyUrl,
  resolveIntlLocale,
} from '../../utils/format';
import { AnchoredPopover } from '../AnchoredPopover';
import { ToggleSwitch } from '../ToggleSwitch';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

const DOH_PROVIDERS: Array<{ id: string; labelKey: string }> = [
  { id: 'cloudflare', labelKey: 'doh.cloudflare' },
  { id: 'quad9', labelKey: 'doh.quad9' },
  { id: 'google', labelKey: 'doh.google' },
  { id: 'mullvad', labelKey: 'doh.mullvad' },
  { id: 'nextdns', labelKey: 'doh.nextdns' },
  { id: 'adguard', labelKey: 'doh.adguard' },
  { id: 'custom', labelKey: 'doh.custom' },
];

function isValidCustomDohUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'https:' && Boolean(parsed.hostname) && parsed.hostname.includes('.');
  } catch {
    return false;
  }
}

export const TunnelPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activeTab, openInternalPage } = useTabsCore();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlayCore();
  const {
    tunnelStatus,
    tunnelConfig,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    quickToggleTunnel,
    updateTunnelConfig,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { t, lang } = useI18n();

  const [switchingMode, setSwitchingMode] = useState<TunnelMode | null>(null);
  const [rotatingCircuit, setRotatingCircuit] = useState(false);
  const [customDohDraft, setCustomDohDraft] = useState(
    () => settings.shield.dohCustomUrl || tunnelStatus.dohCustomUrl || ''
  );
  const [savingCustomDoh, setSavingCustomDoh] = useState(false);
  const [customDohError, setCustomDohError] = useState('');
  const [customProxyDraft, setCustomProxyDraft] = useState(
    () => tunnelConfig.customProxyUrl || ''
  );
  const [savingCustomProxy, setSavingCustomProxy] = useState(false);
  const [customProxyError, setCustomProxyError] = useState('');
  const [bridgesDraft, setBridgesDraft] = useState(
    () => (tunnelConfig.torBridges ?? []).join('\n')
  );
  const [savingBridges, setSavingBridges] = useState(false);
  const [torAdvancedOpen, setTorAdvancedOpen] = useState(false);
  const [proxyExpanded, setProxyExpanded] = useState(() => tunnelStatus.mode === 'proxy');

  const isOpen = activePopover === 'tunnel';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('tunnel'),
    ariaLabelButtonSelector(t('tunnel.title')),
    ariaLabelButtonSelector(t('controlCenter.title')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
  ]);

  const regionNames = useMemo(() => {
    try {
      return new Intl.DisplayNames([resolveIntlLocale(lang) ?? lang], { type: 'region' });
    } catch {
      return null;
    }
  }, [lang]);

  useEffect(() => {
    setCustomDohDraft(settings.shield.dohCustomUrl || tunnelStatus.dohCustomUrl || '');
    setCustomDohError('');
  }, [settings.shield.dohCustomUrl, tunnelStatus.dohCustomUrl, isOpen]);

  useEffect(() => {
    setCustomProxyDraft(tunnelConfig.customProxyUrl || '');
    setCustomProxyError('');
  }, [tunnelConfig.customProxyUrl, isOpen]);

  useEffect(() => {
    setBridgesDraft((tunnelConfig.torBridges ?? []).join('\n'));
  }, [tunnelConfig.torBridges, isOpen]);

  useEffect(() => {
    if (tunnelStatus.mode === 'proxy') {
      setProxyExpanded(true);
    }
    if (!isOpen) {
      setTorAdvancedOpen(false);
    }
  }, [tunnelStatus.mode, isOpen]);

  if (!isOpen) return null;

  const trFallback = (key: string, fallback: string) => {
    const val = t(key);
    return val === key ? fallback : val;
  };

  const extTunnelStatus = tunnelStatus as ExtendedTunnelStatus;
  const isEnabled = tunnelStatus.mode !== 'off';
  const isError = tunnelStatus.state === 'error';
  const isConnecting = tunnelStatus.state === 'connecting';
  const isTor = tunnelStatus.mode === 'tor';
  const isProxy = tunnelStatus.mode === 'proxy';
  const isDohMode = tunnelStatus.mode === 'doh';
  const isFastDpi = tunnelStatus.mode === 'fast-dpi';
  const isDohTunnelActive = isDohMode || isFastDpi;
  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));
  const currentDohProvider = settings.shield.dohProvider || tunnelStatus.dohProvider || 'cloudflare';
  const isCustomDoh = currentDohProvider === 'custom';

  const statusBadge = (() => {
    if (isError) {
      return {
        label: t('tunnel.statusError'),
        cls: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]',
      };
    }
    if (tunnelStatus.mode === 'off') {
      return {
        label: t('tunnel.statusOff'),
        cls: 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted',
      };
    }
    if (isConnecting) {
      return {
        label: t('tunnel.statusConnecting'),
        cls: 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]',
      };
    }
    return {
      label: t('tunnel.statusConnected'),
      cls: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]',
    };
  })();

  const handleSelectMode = async (mode: TunnelMode) => {
    if (switchingMode !== null) return;
    setSwitchingMode(mode);
    try {
      await setTunnelMode(mode);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSwitchingMode(null);
    }
  };

  const handlePowerToggle = async () => {
    if (switchingMode !== null) return;
    setSwitchingMode(isEnabled ? 'off' : 'fast-dpi');
    try {
      await quickToggleTunnel();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSwitchingMode(null);
    }
  };

  const handleNewCircuit = async () => {
    if (rotatingCircuit) return;
    setRotatingCircuit(true);
    try {
      const ok = await newTorCircuit();
      if (ok && activeTab && !isInternalUrl(activeTab.url)) {
        api.tabs.reload(activeTab.id, true).catch(() => {});
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setRotatingCircuit(false);
    }
  };

  const handleDohProviderChange = async (provider: string) => {
    setCustomDohError('');
    try {
      await api.security.updateShieldConfig({
        dohEnabled: true,
        dohProvider: provider,
      });
      if (provider !== 'custom') {
        showToast(t('tunnel.toastConfigSaved'), 'shield');
      }
    } catch (err) {
      const msg = err instanceof Error && err.message ? err.message : t('common.actionFailed');
      showToast(msg, 'error');
    }
  };

  const handleSaveCustomDoh = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customDohDraft.trim();
    if (!isValidCustomDohUrl(trimmed)) {
      setCustomDohError(t('privacy.invalidDohUrl'));
      return;
    }
    setCustomDohError('');
    setSavingCustomDoh(true);
    try {
      await api.security.updateShieldConfig({
        dohEnabled: true,
        dohProvider: 'custom',
        dohCustomUrl: trimmed,
      });
      showToast(t('tunnel.toastConfigSaved'), 'shield');
    } catch (err) {
      const msg = err instanceof Error && err.message ? err.message : t('privacy.invalidDohUrl');
      setCustomDohError(msg);
      showToast(msg, 'error');
    } finally {
      setSavingCustomDoh(false);
    }
  };

  const handleSaveCustomProxy = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customProxyDraft.trim();
    if (!isValidCustomProxyUrl(trimmed)) {
      setCustomProxyError(t('tunnel.invalidProxyUrl'));
      return;
    }
    setCustomProxyError('');
    setSavingCustomProxy(true);
    try {
      const next = await updateTunnelConfig({ mode: 'proxy', customProxyUrl: trimmed });
      if (next && activeTab && !isInternalUrl(activeTab.url)) {
        api.tabs.reload(activeTab.id, true).catch(() => {});
      }
    } catch {
      setCustomProxyError(t('tunnel.invalidProxyUrl'));
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSavingCustomProxy(false);
    }
  };

  const handleSaveBridges = async () => {
    if (savingBridges) return;
    setSavingBridges(true);
    try {
      const lines = bridgesDraft
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter(Boolean);
      await updateTunnelConfig({ torBridges: lines });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSavingBridges(false);
    }
  };

  const modeCards: Array<{
    mode: TunnelMode;
    title: string;
    desc: string;
    badge?: string;
    icon: React.ReactNode;
    activeClass: string;
  }> = [
    {
      mode: 'off',
      title: t('tunnel.modeOff'),
      desc: t('tunnel.modeOffDesc'),
      icon: <ShieldOff className="w-4 h-4 text-chrome-muted" />,
      activeClass: 'bg-[var(--aether-tonal-surface-high)] ring-1 ring-[var(--aether-border-strong)]',
    },
    {
      mode: 'doh',
      title: t('tunnel.modeDoh'),
      desc: t('tunnel.modeDohDesc'),
      icon: <Globe className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
      activeClass: 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-1 ring-[var(--aether-tonal-indigo)]/50',
    },
    {
      mode: 'fast-dpi',
      title: t('tunnel.modeFastDpi'),
      desc: t('tunnel.modeFastDpiDesc'),
      badge: t('tunnel.recommendedBadge'),
      icon: <Zap className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
      activeClass: 'bg-[var(--aether-tonal-teal-soft)]/35 ring-1 ring-[var(--aether-tonal-teal)]/50',
    },
    {
      mode: 'tor',
      title: t('tunnel.modeTor'),
      desc: t('tunnel.modeTorDesc'),
      icon: <Waypoints className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
      activeClass: 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-1 ring-[var(--aether-tonal-indigo)]/50',
    },
  ];

  const rawTorStatus = (tunnelStatus.torStatusText || '').trim();
  const sanitizedTorStatusText =
    rawTorStatus && !rawTorStatus.includes('(preview)') ? rawTorStatus : '';
  const sanitizedLastError = (tunnelStatus.lastError || '').trim();

  const headerIconClass = isError
    ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
    : isTor
      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
      : isProxy
        ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
        : isFastDpi || isDohMode
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted';

  const hasTelemetry = isEnabled && tunnelStatus.proxyPort > 0;
  const dohQueriesTotal = tunnelStatus.dohQueriesTotal ?? 0;
  const blockedLeaks = tunnelStatus.blockedLeaks ?? 0;
  const torCircuitGen = tunnelStatus.torCircuitGeneration ?? 0;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('tunnel.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[356px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className={`w-8 h-8 rounded-[10px] flex items-center justify-center ${headerIconClass}`}>
          <GlobeLock className="w-4 h-4" />
        </div>
      }
      title={
        <span className="flex items-center gap-1.5 min-w-0">
          <span className="truncate">{t('tunnel.title')}</span>
          <span
            className={`inline-flex items-center px-1.5 py-0.5 rounded-[6px] text-[10.5px] font-semibold shrink-0 ${statusBadge.cls}`}
          >
            {statusBadge.label}
          </span>
        </span>
      }
      subtitle={t('tunnel.subtitle')}
      headerExtra={
        <ToggleSwitch
          ariaLabel={t('tunnel.powerToggle')}
          checked={isEnabled}
          disabled={switchingMode !== null}
          onChange={() => {
            void handlePowerToggle();
          }}
        />
      }
      footer={
        <div className="space-y-2">
          <div className="text-center text-[10.5px] text-chrome-muted truncate">
            {t('tunnel.trustLoopback')} · {t('tunnel.trustNoAdmin')} · {t('tunnel.trustFailClosed')}
          </div>

          <button
            type="button"
            onClick={() => void openInternalPage('settings?section=privacy')}
            className="w-full flex items-center justify-center gap-1.5 py-1 rounded-[6px] text-[11px] font-medium text-chrome-muted hover:text-accent hover:bg-chrome-hover transition-colors"
          >
            <SlidersHorizontal className="w-3 h-3" />
            <span>{t('tunnel.openSettings')}</span>
          </button>
        </div>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {/* Actionable Error Banner */}
        {isError && sanitizedLastError && (
          <div className="p-3 rounded-[12px] bg-[var(--aether-danger-bg)] text-[11px] text-[var(--aether-danger-fg)] space-y-2 shadow-[var(--aether-shadow-rest)]">
            <div className="flex items-start gap-2">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span className="break-words leading-snug">{sanitizedLastError}</span>
            </div>
            {isTor && (
              <button
                type="button"
                disabled={switchingMode !== null}
                onClick={() => void handleSelectMode('tor')}
                className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-danger-fg)] text-[11px] font-semibold shadow-[var(--aether-shadow-rest)] hover:opacity-90 disabled:opacity-50"
              >
                <RefreshCw className={`w-3 h-3 ${switchingMode === 'tor' ? 'animate-spin' : ''}`} />
                {t('tunnel.torRetry')}
              </button>
            )}
          </div>
        )}

        {/* 4 Selectable Primary Tunnel Modes (Off, DoH, Fast DPI, Tor) */}
        <div
          className="space-y-1.5"
          role="radiogroup"
          aria-label={t('tunnel.title')}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (
              e.key !== 'ArrowDown' &&
              e.key !== 'ArrowRight' &&
              e.key !== 'ArrowUp' &&
              e.key !== 'ArrowLeft' &&
              e.key !== 'Home' &&
              e.key !== 'End'
            ) {
              return;
            }
            const radios = Array.from(
              e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]:not([disabled])')
            );
            if (radios.length === 0) return;
            const currentEl = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[role="radio"]');
            const currentIdx = currentEl ? radios.indexOf(currentEl) : -1;
            e.preventDefault();
            let nextIdx = 0;
            if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
              nextIdx = currentIdx >= 0 ? (currentIdx + 1) % radios.length : 0;
            } else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
              nextIdx = currentIdx >= 0 ? (currentIdx - 1 + radios.length) % radios.length : radios.length - 1;
            } else if (e.key === 'Home') {
              nextIdx = 0;
            } else if (e.key === 'End') {
              nextIdx = radios.length - 1;
            }
            const nextBtn = radios[nextIdx];
            const nextMode = nextBtn?.dataset.tunnelMode as (typeof modeCards)[number]['mode'] | undefined;
            nextBtn?.focus();
            if (nextMode && switchingMode === null) {
              void handleSelectMode(nextMode);
            }
          }}
        >
          {modeCards.map((card, cardIdx) => {
            const selected = tunnelStatus.mode === card.mode;
            const hasSelected = modeCards.some((c) => c.mode === tunnelStatus.mode);
            const radioTabIndex = selected || (!hasSelected && cardIdx === 0) ? 0 : -1;
            return (
              <button
                key={card.mode}
                type="button"
                role="radio"
                data-tunnel-mode={card.mode}
                tabIndex={radioTabIndex}
                aria-checked={selected}
                disabled={switchingMode !== null}
                onClick={() => {
                  void handleSelectMode(card.mode);
                }}
                className={`w-full flex items-center gap-2.5 px-3 py-2.5 rounded-[12px] shadow-[var(--aether-shadow-rest)] text-left transition-colors disabled:opacity-60 ${
                  selected
                    ? card.activeClass
                    : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <span className="shrink-0">{card.icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5 min-w-0">
                    <span className="text-[12px] font-semibold text-chrome truncate">
                      {card.title}
                    </span>
                    {card.badge && (
                      <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
                        {card.badge}
                      </span>
                    )}
                  </div>
                  <div className="text-[10.5px] text-chrome-muted truncate mt-0.5">
                    {card.desc}
                  </div>
                </div>
                <span
                  aria-hidden="true"
                  className={`w-3.5 h-3.5 rounded-full border flex items-center justify-center shrink-0 ${
                    selected ? 'border-[var(--aether-tonal-indigo)]' : 'border-[var(--aether-border-strong)]'
                  }`}
                >
                  {selected && <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />}
                </span>
              </button>
            );
          })}
        </div>

        {/* Compact Custom Proxy Toggle + Inline Editor */}
        <div className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2">
          <div className="flex items-center justify-between gap-2">
            <button
              type="button"
              onClick={() => setProxyExpanded((v) => !v)}
              className="flex items-center gap-2 min-w-0 text-left text-[12px] font-medium text-chrome hover:text-[var(--aether-tonal-indigo)] transition-colors"
            >
              <Server className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
              <span className="truncate">{t('tunnel.modeProxy')}</span>
              {tunnelStatus.customProxyDisplay && (
                <span className="text-[10.5px] font-mono tabular-nums text-chrome-muted truncate max-w-[120px]">
                  {tunnelStatus.customProxyDisplay}
                </span>
              )}
            </button>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('tunnel.modeProxy')}
              checked={isProxy}
              disabled={switchingMode !== null}
              onChange={(checked) => {
                if (checked) {
                  setProxyExpanded(true);
                  if (isValidCustomProxyUrl(customProxyDraft.trim())) {
                    void handleSelectMode('proxy');
                  }
                } else if (isProxy) {
                  void handleSelectMode('off');
                }
              }}
            />
          </div>

          {(isProxy || proxyExpanded) && (
            <form onSubmit={(e) => void handleSaveCustomProxy(e)} className="space-y-1.5 pt-1">
              <div className="flex items-center gap-1.5">
                <input
                  id="tunnel-custom-proxy-url"
                  type="text"
                  value={customProxyDraft}
                  onChange={(e) => {
                    setCustomProxyDraft(e.target.value);
                    if (customProxyError) setCustomProxyError('');
                  }}
                  placeholder={t('tunnel.customProxyPlaceholder')}
                  aria-label={t('tunnel.customProxyLabel')}
                  className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[11px] font-mono"
                />
                <button
                  type="submit"
                  disabled={savingCustomProxy || !customProxyDraft.trim()}
                  className="inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 disabled:opacity-45 shrink-0"
                >
                  <Check className="w-3 h-3" />
                  {t('tunnel.saveCustomProxy')}
                </button>
              </div>
              {customProxyError && (
                <p className="text-[10.5px] text-[var(--aether-danger-fg)] leading-snug">
                  {customProxyError}
                </p>
              )}
              <p className="text-[10px] text-chrome-muted leading-snug">
                {t('tunnel.customProxyHint')}
              </p>
            </form>
          )}
        </div>

        {/* Live Tor Bootstrap Progress + Circuit Action + Collapsible Advanced Tor Settings */}
        {isTor && (
          <div className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2.5">
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="font-semibold text-[var(--aether-tonal-indigo)] truncate">
                  {t('tunnel.torProgressLabel')}
                </span>
                <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
                  {t('tunnel.torEngineLabel')}
                </span>
              </div>
              <span className="font-mono font-bold tabular-nums text-[var(--aether-tonal-teal)] shrink-0">
                {torPercent}%
              </span>
            </div>

            <div
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={torPercent}
              aria-label={t('tunnel.torProgressLabel')}
              className="w-full h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
            >
              <div
                className="h-full w-full rounded-full bg-[var(--aether-tonal-indigo)] origin-left transition-transform duration-300"
                style={{ transform: `scaleX(${Math.max(0, Math.min(1, torPercent / 100))})` }}
              />
            </div>

            {(sanitizedTorStatusText || torCircuitGen > 0) && (
              <div className="flex items-center justify-between gap-2 text-[10.5px] text-chrome-muted">
                <span className="truncate">{sanitizedTorStatusText}</span>
                {torCircuitGen > 0 && (
                  <span className="font-mono shrink-0 tabular-nums text-chrome-secondary">
                    {t('tunnel.circuitGen', { gen: torCircuitGen })}
                  </span>
                )}
              </div>
            )}

            <button
              type="button"
              disabled={rotatingCircuit}
              onClick={() => {
                void handleNewCircuit();
              }}
              className="w-full flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11.5px] font-semibold disabled:opacity-50 transition-opacity"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${rotatingCircuit ? 'animate-spin' : ''}`} />
              {isError ? t('tunnel.torRetry') : t('tunnel.newTorCircuit')}
            </button>

            {/* Collapsible Advanced Tor Settings */}
            <div className="pt-1 border-t border-[var(--aether-border)]/70">
              <button
                type="button"
                aria-expanded={torAdvancedOpen}
                onClick={() => setTorAdvancedOpen((v) => !v)}
                className="w-full flex items-center justify-between py-1.5 text-[11.5px] font-semibold text-chrome-secondary hover:text-chrome transition-colors"
              >
                <span>{trFallback('tunnel.advancedTor', 'Advanced Tor Settings')}</span>
                {torAdvancedOpen ? (
                  <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5 text-chrome-muted" />
                )}
              </button>

              {torAdvancedOpen && (
                <div className="pt-2 space-y-3">
                  <div className="space-y-1.5">
                    <label
                      htmlFor="tunnel-tor-exit-country"
                      className="block text-[11px] font-semibold text-chrome"
                    >
                      {t('tunnel.exitCountry')}
                    </label>
                    <select
                      id="tunnel-tor-exit-country"
                      aria-label={t('tunnel.exitCountry')}
                      value={tunnelConfig.torExitCountry || ''}
                      onChange={(e) => {
                        const next = e.target.value;
                        void updateTunnelConfig({ torExitCountry: next })
                          .then((res) => {
                            if (res && activeTab && !isInternalUrl(activeTab.url)) {
                              api.tabs.reload(activeTab.id, true).catch(() => {});
                            }
                          })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                      className="aether-input w-full px-2.5 py-1.5 text-[11.5px]"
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
                        const displayLabel = localized ? `${localized} (${code})` : c.label;
                        return (
                          <option key={c.code} value={c.code}>
                            {displayLabel}
                          </option>
                        );
                      })}
                    </select>
                    <p className="text-[10px] text-chrome-muted leading-snug">
                      {t('tunnel.exitCountryHint')}
                    </p>
                    <p className="text-[10px] text-[var(--aether-warning-fg)] leading-snug">
                      {t('tunnel.torCloudflareHint')}
                    </p>
                  </div>

                  {/* Ephemeral Private Isolation in Tor */}
                  <div className="pt-2 border-t border-[var(--aether-border)]/70 flex items-center justify-between gap-3">
                    <div className="min-w-0">
                      <div className="text-[11px] font-semibold text-chrome">
                        {t('tunnel.torEphemeralPrivate')}
                      </div>
                      <p className="text-[10px] text-chrome-muted leading-snug">
                        {t('tunnel.torEphemeralPrivateDesc')}
                      </p>
                    </div>
                    <ToggleSwitch
                      size="sm"
                      ariaLabel={t('tunnel.torEphemeralPrivate')}
                      checked={Boolean(
                        tunnelConfig.torEphemeralPrivate ?? extTunnelStatus.torEphemeralPrivate
                      )}
                      onChange={(v) => {
                        void updateTunnelConfig({ torEphemeralPrivate: v }).catch(() =>
                          showToast(t('common.actionFailed'), 'error')
                        );
                      }}
                    />
                  </div>

                  {/* Pluggable Transport Bridges Editor */}
                  <div className="pt-2 border-t border-[var(--aether-border)]/70 space-y-1.5">
                    <div className="flex items-center justify-between gap-2">
                      <label
                        htmlFor="tunnel-tor-bridges"
                        className="text-[11px] font-semibold text-chrome"
                      >
                        {t('tunnel.torBridgesLabel')}
                      </label>
                      <button
                        type="button"
                        disabled={savingBridges}
                        onClick={() => void handleSaveBridges()}
                        className="inline-flex items-center justify-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[10.5px] font-semibold hover:opacity-95 disabled:opacity-45 shrink-0"
                      >
                        <Check className="w-3 h-3" />
                        {t('common.save')}
                      </button>
                    </div>
                    <textarea
                      id="tunnel-tor-bridges"
                      aria-label={t('tunnel.torBridgesLabel')}
                      rows={2}
                      value={bridgesDraft}
                      onChange={(e) => setBridgesDraft(e.target.value)}
                      placeholder={t('tunnel.torBridgesPlaceholder')}
                      className="aether-input w-full px-2.5 py-1.5 text-[10.5px] font-mono resize-y"
                    />
                    <p className="text-[10px] text-chrome-muted leading-snug">
                      {t('tunnel.torBridgesHint')}
                    </p>
                  </div>

                  {/* Tor & .onion notices tucked inside disclosure */}
                  <div className="space-y-1.5 pt-2 border-t border-[var(--aether-border)]/70 text-[10.5px] text-chrome-muted leading-snug">
                    <p>{t('tunnel.torNotice')}</p>
                    {extTunnelStatus.onionSupported ? (
                      <p className="text-[var(--aether-tonal-teal)] flex items-center gap-1 font-medium">
                        <CheckCircle2 className="w-3 h-3 shrink-0" />
                        <span>{t('tunnel.onionSupportedBadge')}</span>
                      </p>
                    ) : (
                      <p className="text-[var(--aether-warning-fg)] flex items-center gap-1">
                        <AlertTriangle className="w-3 h-3 shrink-0" />
                        <span>{t('tunnel.torOnionUnsupported')}</span>
                      </p>
                    )}
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        {/* Compact DoH Provider Selector */}
        <div className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="tunnel-doh-provider"
              className="text-[11.5px] font-semibold text-chrome flex items-center gap-1.5 min-w-0"
            >
              <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
              <span className="truncate">{t('tunnel.dohQuickLabel')}</span>
            </label>
            <div className="flex items-center gap-1.5 shrink-0">
              {typeof tunnelStatus.dohLastLatencyMs === 'number' &&
                tunnelStatus.dohLastLatencyMs > 0 && (
                  <span className="text-[10.5px] font-mono text-[var(--aether-tonal-teal)] tabular-nums">
                    {tunnelStatus.dohLastLatencyMs} ms
                  </span>
                )}
              <span
                className={`aether-badge shrink-0 ${
                  isDohTunnelActive
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted'
                }`}
              >
                {isDohTunnelActive ? t('tunnel.dohActiveBadge') : t('tunnel.dohInactiveBadge')}
              </span>
            </div>
          </div>

          <select
            id="tunnel-doh-provider"
            aria-label={t('tunnel.dohQuickLabel')}
            value={currentDohProvider}
            onChange={(e) => {
              void handleDohProviderChange(e.target.value);
            }}
            className="aether-input w-full px-2.5 py-1.5 text-[11.5px]"
          >
            {DOH_PROVIDERS.map((p) => (
              <option key={p.id} value={p.id}>
                {t(p.labelKey)}
              </option>
            ))}
          </select>

          {isCustomDoh && (
            <form onSubmit={(e) => void handleSaveCustomDoh(e)} className="space-y-1.5">
              <div className="flex items-center gap-1.5">
                <input
                  type="url"
                  value={customDohDraft}
                  onChange={(e) => {
                    setCustomDohDraft(e.target.value);
                    if (customDohError) setCustomDohError('');
                  }}
                  placeholder={t('doh.customUrlPlaceholder')}
                  aria-label={t('tunnel.customDohLabel')}
                  className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-[11px] font-mono"
                />
                <button
                  type="submit"
                  disabled={savingCustomDoh || !customDohDraft.trim()}
                  className="inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 disabled:opacity-45 shrink-0"
                >
                  <Check className="w-3 h-3" />
                  {t('tunnel.saveCustomDoh')}
                </button>
              </div>
              {customDohError && (
                <p className="text-[10.5px] text-[var(--aether-danger-fg)] leading-snug">
                  {customDohError}
                </p>
              )}
            </form>
          )}
        </div>

        {/* Status / Telemetry & Connection Test Line */}
        <div className="space-y-2">
          {hasTelemetry && (
            <div className="grid grid-cols-3 gap-1.5 text-center">
              <div className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
                <div className="text-[11.5px] font-mono font-semibold text-chrome tabular-nums truncate">
                  :{tunnelStatus.proxyPort}
                </div>
                <div className="text-[10px] text-chrome-muted truncate">
                  {t('tunnel.localProxy')}
                </div>
              </div>
              <div className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
                <div className="text-[11.5px] font-mono font-semibold text-chrome tabular-nums truncate">
                  {dohQueriesTotal > 0
                    ? formatNumber(dohQueriesTotal, lang)
                    : formatBytes(tunnelStatus.bytesProxied)}
                </div>
                <div className="text-[10px] text-chrome-muted truncate">
                  {dohQueriesTotal > 0
                    ? t('tunnel.dohQueries')
                    : t('tunnel.activeConns', { count: tunnelStatus.activeConnections })}
                </div>
              </div>
              <div className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
                <div className="text-[11.5px] font-mono font-semibold text-[var(--aether-tonal-teal)] tabular-nums truncate">
                  {isTor || blockedLeaks > 0
                    ? formatNumber(blockedLeaks, lang)
                    : tunnelStatus.dpiActive
                      ? 'SNI'
                      : 'DoH'}
                </div>
                <div className="text-[10px] text-chrome-muted truncate">
                  {isTor || blockedLeaks > 0
                    ? t('tunnel.blockedLeaks')
                    : tunnelStatus.dpiActive
                      ? t('tunnel.dpiActive')
                      : t('tunnel.trustZeroDnsLeak')}
                </div>
              </div>
            </div>
          )}

          <button
            type="button"
            disabled={tunnelTesting}
            onClick={() => {
              void testTunnelConnection();
            }}
            className="w-full flex items-center justify-center gap-1.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-semibold text-chrome disabled:opacity-50 transition-colors"
          >
            <Activity className={`w-3.5 h-3.5 ${tunnelTesting ? 'animate-pulse text-[var(--aether-tonal-teal)]' : 'text-[var(--aether-tonal-teal)]'}`} />
            {tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}
          </button>

          {lastTestResult && (
            <div
              className={`rounded-[12px] px-3 py-2 text-[11px] space-y-0.5 shadow-[var(--aether-shadow-rest)] ${
                lastTestResult.ok
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
              }`}
            >
              <div className="flex items-center justify-between gap-2 font-semibold">
                <span className="flex items-center gap-1.5 min-w-0">
                  {lastTestResult.ok ? (
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  ) : (
                    <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate font-mono tabular-nums">
                    {lastTestResult.ok
                      ? typeof lastTestResult.latencyMs === 'number'
                        ? t('tunnel.testSuccess', { ms: lastTestResult.latencyMs })
                        : t('tunnel.testSuccessNoMs')
                      : t('tunnel.testFailed')}
                  </span>
                </span>
                <span className="text-[10.5px] font-mono tabular-nums px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome shrink-0">
                  {lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}
                </span>
              </div>
              {lastTestResult.message && !lastTestResult.message.includes('(preview)') && (
                <div className="text-[10.5px] opacity-90 break-words leading-snug">
                  {lastTestResult.message}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </AnchoredPopover>
  );
};
