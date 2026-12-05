import React, { useMemo } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Camera,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Leaf,
  MoreHorizontal,
  PanelLeft,
  PanelRight,
  RotateCw,
  Sparkles,
  Timer,
  X,
} from 'lucide-react';
import {
  useDownloads,
  useFocusTimer,
  useMetrics,
  useOverlay,
  useSettings,
  useTabsCore,
  useTunnel,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { Omnibox } from './Omnibox';
import { computeAggregateDownloadProgress } from '../utils/downloads';
import { formatCountdown } from '../utils/format';

const FocusTimerPill: React.FC = () => {
  const { focusTimer } = useFocusTimer();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  if (!focusTimer.running) return null;

  return (
    <button
      type="button"
      aria-label={t('timer.title')}
      title={t('timer.title')}
      onClick={() =>
        setActivePopover(activePopover === 'focus-timer' ? 'none' : 'focus-timer')
      }
      className="flex items-center gap-1 h-7 px-2 rounded-full bg-accent-soft text-accent text-[11px] font-mono font-semibold tabular-nums"
    >
      <Timer className="w-3 h-3" />
      {formatCountdown(focusTimer.secondsLeft)}
    </button>
  );
};

const EcoStatusButton: React.FC = () => {
  const { metrics } = useMetrics();
  const { settings } = useSettings();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  const ecoDotColors: Record<string, string> = {
    performance: 'bg-[var(--aether-info-fg)]',
    balanced: 'bg-accent',
    eco: 'bg-[var(--aether-success-fg)]',
    'ultra-eco': 'bg-[var(--aether-warning-fg)]',
  };

  const limiterActive =
    settings.resourceLimiter.cpuLimitEnabled ||
    settings.resourceLimiter.ramLimitEnabled ||
    settings.resourceLimiter.networkLimitEnabled;

  const ecoTooltip = metrics
    ? `${t('eco.title')} (${settings.eco.mode.toUpperCase()}) • ${metrics.totalCpuPercent.toFixed(1)}% CPU • ${Math.round(metrics.totalMemoryMB)} MB RAM${limiterActive ? ` • ${t('limiter.activeBadge')}` : ''}`
    : `${t('eco.title')} (${settings.eco.mode.toUpperCase()})`;

  return (
    <button
      type="button"
      aria-label={t('eco.title')}
      title={ecoTooltip}
      onClick={() => setActivePopover(activePopover === 'eco' ? 'none' : 'eco')}
      className={`btn-ghost relative w-8 h-8 ${
        activePopover === 'eco' ? 'bg-accent-soft text-accent' : ''
      }`}
    >
      <Leaf className="w-4 h-4" />
      <span
        className={`absolute bottom-1.5 right-1.5 w-1.5 h-1.5 rounded-full ${
          limiterActive
            ? 'bg-[var(--aether-danger-fg)]'
            : ecoDotColors[settings.eco.mode] ?? 'bg-[var(--aether-success-fg)]'
        }`}
      />
    </button>
  );
};

const TunnelStatusButton: React.FC = () => {
  const { tunnelStatus } = useTunnel();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  const isOpen = activePopover === 'tunnel';
  const isError = tunnelStatus.state === 'error';
  const isTor = tunnelStatus.mode === 'tor';
  const isFastDpi = tunnelStatus.mode === 'fast-dpi';
  const isTorConnecting = isTor && tunnelStatus.state === 'connecting';
  const torPercent = Math.max(
    0,
    Math.min(100, Math.round(tunnelStatus.torBootstrapPercent ?? 0))
  );

  const label = isError
    ? t('tunnel.errorShort')
    : isTor
      ? isTorConnecting
        ? t('tunnel.torConnectingShort', { percent: torPercent })
        : t('tunnel.torShort')
      : isFastDpi
        ? t('tunnel.fastDpiShort')
        : t('tunnel.offShort');

  const tooltip = isError
    ? t('tunnel.tooltipError')
    : isTor
      ? t('tunnel.tooltipTor')
      : isFastDpi
        ? t('tunnel.tooltipFastDpi')
        : t('tunnel.tooltipOff');

  const pillClasses = isError
    ? 'border-rose-500/45 bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
    : isTor
      ? 'border-violet-500/45 bg-violet-500/15 text-violet-300'
      : isFastDpi
        ? 'border-emerald-500/40 bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
        : isOpen
          ? 'border-accent bg-accent-soft text-accent'
          : 'border-chrome bg-chrome-bg text-chrome-muted hover:text-chrome hover:bg-chrome-hover';

  const dotClasses = isError
    ? 'bg-[var(--aether-danger-fg)]'
    : isTor
      ? `bg-violet-400 ${isTorConnecting ? 'animate-pulse' : ''}`
      : isFastDpi
        ? 'bg-[var(--aether-success-fg)]'
        : 'bg-chrome-muted/50';

  return (
    <button
      type="button"
      aria-label={t('tunnel.title')}
      aria-expanded={isOpen}
      title={tooltip}
      onClick={() => setActivePopover(isOpen ? 'none' : 'tunnel')}
      className={`inline-flex items-center gap-1.5 h-7 px-2 rounded-full border text-[11px] font-medium transition-colors shrink-0 ${pillClasses}`}
    >
      <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${dotClasses}`} />
      <GlobeLock className={`w-3.5 h-3.5 shrink-0 ${isTorConnecting ? 'animate-pulse' : ''}`} />
      <span className="hidden lg:inline tabular-nums leading-none">{label}</span>
    </button>
  );
};

const DownloadsBadgeButton: React.FC = () => {
  const { downloads, hasUnreadDownload, clearUnreadDownload } = useDownloads();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  const { activeCount, isIndeterminate, percent } = useMemo(
    () => computeAggregateDownloadProgress(downloads),
    [downloads]
  );
  const hasActive = activeCount > 0;
  const isOpen = activePopover === 'downloads';

  const tooltip = hasActive
    ? isIndeterminate
      ? `${t('toolbar.downloads')} (${t('downloads.activeCount', { count: activeCount })})`
      : `${t('toolbar.downloads')} (${percent}%)`
    : t('toolbar.downloads');

  return (
    <button
      type="button"
      aria-label={t('toolbar.downloads')}
      aria-expanded={isOpen}
      title={tooltip}
      onClick={() => {
        clearUnreadDownload();
        setActivePopover(isOpen ? 'none' : 'downloads');
      }}
      className={`btn-ghost relative h-8 ${hasActive ? 'px-1.5 gap-1' : 'w-8'} ${
        isOpen ? 'bg-accent-soft text-accent' : ''
      }`}
    >
      <span className="relative flex items-center justify-center w-6 h-6 shrink-0">
        {hasActive && (
          <svg
            className={`absolute inset-0 w-6 h-6 ${isIndeterminate ? 'animate-spin' : '-rotate-90'}`}
            viewBox="0 0 24 24"
          >
            <circle
              cx="12"
              cy="12"
              r="10"
              fill="none"
              stroke="currentColor"
              strokeOpacity="0.2"
              strokeWidth="2"
            />
            {isIndeterminate ? (
              <circle
                cx="12"
                cy="12"
                r="10"
                fill="none"
                stroke="var(--aether-accent)"
                strokeWidth="2"
                strokeLinecap="round"
                strokeDasharray="20 44"
              />
            ) : (
              <circle
                cx="12"
                cy="12"
                r="10"
                fill="none"
                stroke="var(--aether-accent)"
                strokeWidth="2"
                strokeLinecap="round"
                strokeDasharray={62.83}
                strokeDashoffset={62.83 - (62.83 * percent) / 100}
                className="transition-[stroke-dashoffset] duration-200"
              />
            )}
          </svg>
        )}
        <Download className={`w-4 h-4 ${hasActive ? 'download-pulse text-accent' : ''}`} />
      </span>
      {hasActive && (
        <span className="text-[10px] font-mono font-semibold tabular-nums text-accent">
          {isIndeterminate ? activeCount : `${percent}%`}
        </span>
      )}
      {!hasActive && hasUnreadDownload && (
        <span
          aria-hidden="true"
          className="absolute top-1.5 right-1.5 w-2 h-2 rounded-full bg-[var(--aether-success-fg)] ring-2 ring-[var(--aether-surface)]"
        />
      )}
    </button>
  );
};

export const Toolbar: React.FC = React.memo(() => {
  const { api, settings } = useSettings();
  const { tabs, activeTab, activeTabId, activeWorkspace, splitView } = useTabsCore();
  const { sidebarPanel, toggleSidebarPanel, activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const mediaTabCount = useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted).length,
    [tabs]
  );

  return (
    <div
      className={`aether-toolbar relative flex items-center h-[44px] px-1.5 sm:px-2.5 gap-1 sm:gap-2 bg-chrome-surface border-b shrink-0 select-none ${
        isPrivateMode ? 'border-[var(--aether-info-fg)]' : 'border-chrome'
      }`}
    >
      {/* Left Navigation Ghost Cluster */}
      <div className="flex items-center gap-0.5 shrink-0">
        <NavButton
          label={t('toolbar.back')}
          disabled={!activeTab?.canGoBack}
          onClick={() => activeTabId && api.tabs.goBack(activeTabId)}
        >
          <ArrowLeft className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={t('toolbar.forward')}
          disabled={!activeTab?.canGoForward}
          onClick={() => activeTabId && api.tabs.goForward(activeTabId)}
        >
          <ArrowRight className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
          onClick={(e) => {
            if (!activeTabId) return;
            if (activeTab?.isLoading) api.tabs.stop(activeTabId);
            else api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
          }}
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onAuxClick={(e) => {
            if (e.button === 1 && activeTabId) {
              e.preventDefault();
              void api.tabs.duplicate(activeTabId);
            }
          }}
        >
          {activeTab?.isLoading ? (
            <X className="w-4 h-4" />
          ) : (
            <RotateCw className="w-3.5 h-3.5" />
          )}
        </NavButton>
        <NavButton
          label={
            settings.tabLayout === 'vertical'
              ? t('toolbar.horizontalTabs')
              : t('toolbar.verticalTabs')
          }
          active={settings.tabLayout === 'vertical'}
          onClick={() =>
            api.settings.update({
              tabLayout: settings.tabLayout === 'vertical' ? 'horizontal' : 'vertical',
            })
          }
        >
          <PanelLeft className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Centered Omnibox */}
      <Omnibox />

      {/* Right Utility Ghost Cluster */}
      <div className="flex items-center gap-0.5 sm:gap-1 shrink-0">
        <FocusTimerPill />

        {/* Global Media & PiP Hub */}
        <button
          type="button"
          aria-label={t('media.title')}
          title={t('media.title')}
          onClick={() =>
            setActivePopover(activePopover === 'media' ? 'none' : 'media')
          }
          className={`hidden sm:inline-flex btn-ghost relative w-8 h-8 ${
            activePopover === 'media'
              ? 'bg-accent-soft text-accent'
              : mediaTabCount > 0
                ? 'text-[var(--aether-success-fg)]'
                : ''
          }`}
        >
          <Headphones className="w-4 h-4" />
          {mediaTabCount > 0 && (
            <span className="absolute -top-0.5 -right-0.5 min-w-[14px] h-[14px] px-0.5 rounded-full bg-[var(--aether-success-fg)] text-[9px] font-bold text-[var(--aether-bg)] flex items-center justify-center tabular-nums">
              {mediaTabCount}
            </span>
          )}
        </button>

        {/* Page Snapshot / Screenshot Studio */}
        <NavButton
          label={`${t('screenshot.title')} (Ctrl+Shift+S)`}
          active={activePopover === 'screenshot'}
          className="hidden md:inline-flex"
          onClick={() =>
            setActivePopover(activePopover === 'screenshot' ? 'none' : 'screenshot')
          }
        >
          <Camera className="w-4 h-4" />
        </NavButton>

        {/* Aether Tunnel (Fast DPI / Tor) */}
        <TunnelStatusButton />

        {/* Eco & Resource Limiter */}
        <EcoStatusButton />

        {/* Split View */}
        <NavButton
          label={t('toolbar.splitView')}
          active={splitView.enabled}
          className="hidden md:inline-flex"
          onClick={() => {
            if (splitView.enabled) api.splitView.disable();
            else api.splitView.enable();
          }}
        >
          <Columns2 className="w-4 h-4" />
        </NavButton>

        {/* Downloads Button with Progress Ring */}
        <DownloadsBadgeButton />

        {/* Privacy-First AI Assistant Toggle */}
        <NavButton
          label={t('ai.title')}
          active={sidebarPanel === 'ai'}
          onClick={() => toggleSidebarPanel('ai')}
        >
          <Sparkles className="w-4 h-4" />
        </NavButton>

        {/* Right Sidebar Toggle */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none' && sidebarPanel !== 'ai'}
          onClick={() => toggleSidebarPanel('bookmarks')}
        >
          <PanelRight className="w-4 h-4" />
        </NavButton>

        {/* Main Browser Menu */}
        <NavButton
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Hairline 2px Accent Loading Bar (GPU-friendly transform animation) */}
      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </div>
  );
});

Toolbar.displayName = 'Toolbar';

const NavButton: React.FC<{
  label: string;
  disabled?: boolean;
  active?: boolean;
  className?: string;
  onClick: (e: React.MouseEvent<HTMLButtonElement>) => void;
  onMouseDown?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  onAuxClick?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  children: React.ReactNode;
}> = ({ label, disabled, active, className = '', onClick, onMouseDown, onAuxClick, children }) => (
  <button
    type="button"
    aria-label={label}
    title={label}
    disabled={disabled}
    onClick={onClick}
    onMouseDown={onMouseDown}
    onAuxClick={onAuxClick}
    className={`btn-ghost w-8 h-8 ${className} ${
      disabled
        ? 'opacity-30 cursor-not-allowed'
        : active
          ? 'bg-accent-soft text-accent'
          : ''
    }`}
  >
    {children}
  </button>
);
