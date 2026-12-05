import React, { useRef, useState } from 'react';
import {
  Activity,
  CheckCircle2,
  Globe,
  GlobeLock,
  Lock,
  RefreshCw,
  ShieldCheck,
  ShieldOff,
  Waypoints,
  Wifi,
  X,
  Zap,
} from 'lucide-react';
import type { TunnelMode } from '@shared/security-types';
import {
  useOverlay,
  useSettings,
  useToast,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { ToggleSwitch } from '../ToggleSwitch';

const DOH_QUICK_PROVIDERS: Array<{ id: string; labelKey?: string; fallbackLabel: string }> = [
  { id: 'cloudflare', labelKey: 'doh.cloudflare', fallbackLabel: 'Cloudflare (1.1.1.1)' },
  { id: 'quad9', labelKey: 'doh.quad9', fallbackLabel: 'Quad9 (9.9.9.9)' },
  { id: 'mullvad', fallbackLabel: 'Mullvad DNS' },
  { id: 'nextdns', labelKey: 'doh.nextdns', fallbackLabel: 'NextDNS' },
  { id: 'adguard', labelKey: 'doh.adguard', fallbackLabel: 'AdGuard DNS' },
];

export const TunnelPopover: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlay();
  const {
    tunnelStatus,
    tunnelTesting,
    lastTestResult,
    setTunnelMode,
    quickToggleTunnel,
    newTorCircuit,
    testTunnelConnection,
  } = useTunnel();
  const { t } = useI18n();

  const [switchingMode, setSwitchingMode] = useState<TunnelMode | null>(null);
  const [rotatingCircuit, setRotatingCircuit] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'tunnel', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'tunnel') return null;

  const isEnabled = tunnelStatus.mode !== 'off';
  const isError = tunnelStatus.state === 'error';
  const isConnecting = tunnelStatus.state === 'connecting';
  const isTor = tunnelStatus.mode === 'tor';
  const torPercent = Math.max(0, Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0)));
  const currentDohProvider = settings.shield.dohProvider || tunnelStatus.dohProvider || 'cloudflare';

  const statusBadge = (() => {
    if (isError) {
      return {
        label: t('tunnel.statusError'),
        cls: 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border-rose-500/30',
      };
    }
    if (tunnelStatus.mode === 'off') {
      return {
        label: t('tunnel.statusOff'),
        cls: 'bg-chrome-bg text-chrome-muted border-chrome',
      };
    }
    if (isConnecting) {
      return {
        label: t('tunnel.statusConnecting'),
        cls: 'bg-violet-500/15 text-violet-300 border-violet-500/35',
      };
    }
    return {
      label: t('tunnel.statusConnected'),
      cls: 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] border-emerald-500/35',
    };
  })();

  const handleSelectMode = async (mode: TunnelMode) => {
    if (switchingMode !== null) return;
    setSwitchingMode(mode);
    try {
      await setTunnelMode(mode);
    } finally {
      setSwitchingMode(null);
    }
  };

  const handlePowerToggle = async () => {
    if (switchingMode !== null) return;
    setSwitchingMode(isEnabled ? 'off' : 'fast-dpi');
    try {
      await quickToggleTunnel();
    } finally {
      setSwitchingMode(null);
    }
  };

  const handleNewCircuit = async () => {
    if (rotatingCircuit) return;
    setRotatingCircuit(true);
    try {
      await newTorCircuit();
    } finally {
      setRotatingCircuit(false);
    }
  };

  const handleDohProviderChange = async (provider: string) => {
    try {
      await api.security.updateShieldConfig({ dohProvider: provider });
      showToast(t('tunnel.toastConfigSaved'), 'shield');
    } catch {
      showToast(t('common.actionFailed'), 'error');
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
      activeClass: 'border-accent bg-accent-soft',
    },
    {
      mode: 'fast-dpi',
      title: t('tunnel.modeFastDpi'),
      desc: t('tunnel.modeFastDpiDesc'),
      badge: t('tunnel.recommendedBadge'),
      icon: <Zap className="w-4 h-4 text-[var(--aether-success-fg)]" />,
      activeClass: 'border-emerald-500/50 bg-[var(--aether-success-bg)]',
    },
    {
      mode: 'tor',
      title: t('tunnel.modeTor'),
      desc: t('tunnel.modeTorDesc'),
      icon: <Waypoints className="w-4 h-4 text-violet-400" />,
      activeClass: 'border-violet-500/50 bg-violet-500/12',
    },
  ];

  const sanitizedTorStatusText = (tunnelStatus.torStatusText || '').trim();
  const sanitizedLastError = (tunnelStatus.lastError || '').trim();

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('tunnel.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-20 w-[356px] max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header with Status Badge + 1-click Power Toggle */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <div
              className={`w-8 h-8 rounded-xl flex items-center justify-center shrink-0 border ${
                isError
                  ? 'bg-[var(--aether-danger-bg)] border-rose-500/35 text-[var(--aether-danger-fg)]'
                  : tunnelStatus.mode === 'tor'
                    ? 'bg-violet-500/15 border-violet-500/35 text-violet-400'
                    : tunnelStatus.mode === 'fast-dpi'
                      ? 'bg-[var(--aether-success-bg)] border-emerald-500/35 text-[var(--aether-success-fg)]'
                      : 'bg-chrome-bg border-chrome text-chrome-muted'
              }`}
            >
              <GlobeLock className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <span className="text-[14px] font-semibold leading-tight truncate">
                  {t('tunnel.title')}
                </span>
                <span
                  className={`inline-flex items-center px-1.5 py-0.5 rounded-md border text-[9px] font-semibold shrink-0 ${statusBadge.cls}`}
                >
                  {statusBadge.label}
                </span>
              </div>
              <div className="text-[11px] text-chrome-muted truncate">{t('tunnel.subtitle')}</div>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <ToggleSwitch
              ariaLabel={t('tunnel.powerToggle')}
              checked={isEnabled}
              disabled={switchingMode !== null}
              onChange={() => {
                void handlePowerToggle();
              }}
            />
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActivePopover('none')}
              className="btn-ghost w-7 h-7"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Error banner when tunnel reports an error */}
        {isError && sanitizedLastError && (
          <div className="rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/35 px-3 py-2 text-[11px] text-[var(--aether-danger-fg)] break-words">
            {sanitizedLastError}
          </div>
        )}

        {/* 3 Selectable Mode Cards */}
        <div className="space-y-1.5" role="radiogroup" aria-label={t('tunnel.title')}>
          {modeCards.map((card) => {
            const selected = tunnelStatus.mode === card.mode;
            return (
              <button
                key={card.mode}
                type="button"
                role="radio"
                aria-checked={selected}
                disabled={switchingMode !== null}
                onClick={() => {
                  void handleSelectMode(card.mode);
                }}
                className={`w-full flex items-start gap-2.5 px-3 py-2.5 rounded-xl border text-left transition-colors disabled:opacity-60 ${
                  selected
                    ? card.activeClass
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                <span className="mt-0.5 shrink-0">{card.icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold truncate">{card.title}</span>
                    {card.badge && (
                      <span className="px-1.5 py-0.5 rounded bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[9px] font-semibold shrink-0">
                        {card.badge}
                      </span>
                    )}
                  </div>
                  <div className="text-[10px] text-chrome-muted leading-snug mt-0.5">
                    {card.desc}
                  </div>
                </div>
                <span
                  aria-hidden="true"
                  className={`mt-1 w-3.5 h-3.5 rounded-full border flex items-center justify-center shrink-0 ${
                    selected ? 'border-accent' : 'border-[var(--aether-border-strong)]'
                  }`}
                >
                  {selected && <span className="w-1.5 h-1.5 rounded-full bg-accent" />}
                </span>
              </button>
            );
          })}
        </div>

        {/* Live Tor Bootstrap Progress & Circuit Rotation */}
        {isTor && (
          <div className="rounded-xl bg-chrome-bg border border-violet-500/35 p-3 space-y-2">
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <span className="font-semibold text-violet-300">{t('tunnel.torProgressLabel')}</span>
              <span className="font-mono font-semibold tabular-nums text-violet-300">
                {torPercent}%
              </span>
            </div>
            <div
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={torPercent}
              aria-label={t('tunnel.torProgressLabel')}
              className="w-full h-1.5 rounded-full bg-chrome-elevated overflow-hidden"
            >
              <div
                className="h-full rounded-full bg-violet-400 transition-[width] duration-300"
                style={{ width: `${torPercent}%` }}
              />
            </div>
            {sanitizedTorStatusText && (
              <div className="text-[10px] text-chrome-muted truncate">
                {sanitizedTorStatusText}
              </div>
            )}
            <button
              type="button"
              disabled={rotatingCircuit}
              onClick={() => {
                void handleNewCircuit();
              }}
              className="w-full flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-lg bg-violet-500/15 border border-violet-500/35 text-violet-200 hover:bg-violet-500/25 text-[11px] font-semibold disabled:opacity-50 transition-colors"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${rotatingCircuit ? 'animate-spin' : ''}`} />
              {t('tunnel.newTorCircuit')}
            </button>
          </div>
        )}

        {/* Live DoH Provider Quick Selector */}
        <div className="rounded-xl bg-chrome-bg border border-chrome p-3 space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="tunnel-doh-provider"
              className="text-[11px] font-semibold text-chrome flex items-center gap-1.5"
            >
              <Globe className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
              {t('tunnel.dohQuickLabel')}
            </label>
            <select
              id="tunnel-doh-provider"
              aria-label={t('tunnel.dohQuickLabel')}
              value={currentDohProvider}
              onChange={(e) => {
                void handleDohProviderChange(e.target.value);
              }}
              className="px-2 py-1 rounded-lg bg-chrome-surface border border-chrome text-[11px] text-chrome outline-none focus:border-accent"
            >
              {DOH_QUICK_PROVIDERS.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.labelKey ? t(p.labelKey) : p.fallbackLabel}
                </option>
              ))}
              {currentDohProvider === 'custom' && (
                <option value="custom">{t('doh.custom')}</option>
              )}
            </select>
          </div>
          <p className="text-[10px] text-chrome-muted leading-snug">{t('tunnel.dohLiveNote')}</p>
        </div>

        {/* Connection Test Action & Result */}
        <div className="space-y-2">
          <button
            type="button"
            disabled={tunnelTesting}
            onClick={() => {
              void testTunnelConnection();
            }}
            className="w-full flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-chrome-bg border border-chrome hover:border-accent text-[12px] font-semibold text-chrome disabled:opacity-50 transition-colors"
          >
            <Activity className={`w-3.5 h-3.5 ${tunnelTesting ? 'animate-pulse text-accent' : ''}`} />
            {tunnelTesting ? t('tunnel.testing') : t('tunnel.testConnection')}
          </button>

          {lastTestResult && (
            <div
              className={`rounded-xl border px-3 py-2 text-[11px] space-y-1 ${
                lastTestResult.ok
                  ? 'bg-[var(--aether-success-bg)] border-emerald-500/35 text-[var(--aether-success-fg)]'
                  : 'bg-[var(--aether-danger-bg)] border-rose-500/35 text-[var(--aether-danger-fg)]'
              }`}
            >
              <div className="flex items-center justify-between gap-2 font-semibold">
                <span className="flex items-center gap-1">
                  <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  {lastTestResult.ok
                    ? typeof lastTestResult.latencyMs === 'number'
                      ? t('tunnel.testSuccess', { ms: lastTestResult.latencyMs })
                      : t('tunnel.testSuccessNoMs')
                    : t('tunnel.testFailed')}
                </span>
                <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-black/15">
                  {lastTestResult.dohOk ? t('tunnel.testDohOk') : t('tunnel.testDohFail')}
                </span>
              </div>
              {lastTestResult.message && (
                <div className="text-[10px] opacity-90 break-words">{lastTestResult.message}</div>
              )}
            </div>
          )}
        </div>

        {/* Compact Security Trust Strip */}
        <div className="flex flex-wrap items-center justify-between gap-1.5 pt-1 border-t border-chrome text-[10px] text-chrome-muted">
          <span className="inline-flex items-center gap-1">
            <Wifi className="w-3 h-3 text-[var(--aether-success-fg)]" />
            {t('tunnel.trustLoopback')}
          </span>
          <span className="inline-flex items-center gap-1">
            <ShieldCheck className="w-3 h-3 text-[var(--aether-info-fg)]" />
            {t('tunnel.trustNoAdmin')}
          </span>
          <span className="inline-flex items-center gap-1">
            <Lock className="w-3 h-3 text-violet-400" />
            {t('tunnel.trustFailClosed')}
          </span>
        </div>
      </div>
    </div>
  );
};
