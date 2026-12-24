import React, { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  BookOpen,
  Briefcase,
  Code2,
  Compass,
  Download,
  Gamepad2,
  Globe,
  GlobeLock,
  Home,
  Layers,
  Leaf,
  Music,
  Pin,
  PinOff,
  Power,
  Puzzle,
  Shield,
  Timer,
  User,
} from 'lucide-react';
import type { InstalledExtension } from '@shared/types';
import {
  ExtensionsContext,
  useApi,
  useDownloads,
  useFocusTimer,
  useMetrics,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useTunnel,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { computeAggregateDownloadProgress } from '../../utils/downloads';
import { formatCountdown, isSafeChromeImageSrc } from '../../utils/format';
import { shouldReduceMotionForEco } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';

export function renderWorkspaceIcon(icon: string, className = 'w-3.5 h-3.5'): React.ReactNode {
  if (icon === 'briefcase') return <Briefcase className={className} strokeWidth={1.75} />;
  if (icon === 'shield') return <Shield className={className} strokeWidth={1.75} />;
  if (icon === 'book-open') return <BookOpen className={className} strokeWidth={1.75} />;
  if (icon === 'layers') return <Layers className={className} strokeWidth={1.75} />;
  if (icon === 'code') return <Code2 className={className} strokeWidth={1.75} />;
  if (icon === 'home') return <Home className={className} strokeWidth={1.75} />;
  if (icon === 'sparkles') return <Compass className={className} strokeWidth={1.75} />;
  if (icon === 'music') return <Music className={className} strokeWidth={1.75} />;
  if (icon === 'gamepad') return <Gamepad2 className={className} strokeWidth={1.75} />;
  return <Globe className={className} strokeWidth={1.75} />;
}

export const FocusTimerPill: React.FC = () => {
  const { focusTimer } = useFocusTimer();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { t } = useI18n();

  if (!focusTimer.running) return null;

  return (
    <button
      type="button"
      aria-label={t('timer.title')}
      aria-expanded={activePopover === 'focus-timer'}
      title={t('timer.title')}
      onClick={() =>
        setActivePopover(activePopover === 'focus-timer' ? 'none' : 'focus-timer')
      }
      className="app-no-drag flex items-center gap-1 h-7 px-2.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest text-micro font-mono font-semibold tabular-nums shrink-0 transition-colors"
    >
      <Timer className="w-3 h-3" />
      {formatCountdown(focusTimer.secondsLeft)}
    </button>
  );
};

const EcoMetricsTooltipBridge: React.FC<{
  buttonRef: React.RefObject<HTMLButtonElement | null>;
  baseTooltip: string;
  limiterActive: boolean;
  limiterBadge: string;
}> = ({ buttonRef, baseTooltip, limiterActive, limiterBadge }) => {
  const { metrics } = useMetrics();

  useLayoutEffect(() => {
    const el = buttonRef.current;
    if (!el) return;
    const nextTitle = metrics
      ? `${baseTooltip} • ${metrics.totalCpuPercent.toFixed(1)}% CPU • ${Math.round(metrics.totalMemoryMB)} MB RAM${limiterActive ? ` • ${limiterBadge}` : ''}`
      : baseTooltip;
    el.setAttribute('title', nextTitle);
  }, [buttonRef, metrics, baseTooltip, limiterActive, limiterBadge]);

  return null;
};

export const EcoStatusButton: React.FC<{ className?: string }> = React.memo(({ className = '' }) => {
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { t } = useI18n();
  const btnRef = useRef<HTMLButtonElement>(null);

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

  const baseTooltip = `${t('eco.title')} (${settings.eco.mode.toUpperCase()})`;

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        aria-label={t('eco.title')}
        aria-expanded={activePopover === 'eco'}
        title={baseTooltip}
        onClick={() => setActivePopover(activePopover === 'eco' ? 'none' : 'eco')}
        className={`app-no-drag btn-ghost relative w-8 h-8 rounded-ae-md shrink-0 hover:bg-tonal-surface-high transition-colors duration-ae-micro ease-ae-out ${
          activePopover === 'eco'
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
            : 'text-chrome-secondary hover:text-chrome'
        } ${className}`}
      >
        <Leaf className="w-4 h-4" />
        <span
          className={`absolute bottom-1.5 end-1.5 w-1.5 h-1.5 rounded-full ${
            limiterActive
              ? 'bg-[var(--aether-danger-fg)]'
              : ecoDotColors[settings.eco.mode] ?? 'bg-[var(--aether-success-fg)]'
          }`}
        />
      </button>
      <EcoMetricsTooltipBridge
        buttonRef={btnRef}
        baseTooltip={baseTooltip}
        limiterActive={limiterActive}
        limiterBadge={t('limiter.activeBadge')}
      />
    </>
  );
});

export function renderProfileAvatar(
  profile?: { name?: string | null; avatarEmoji?: string | null } | null
): React.ReactNode {
  const customEmoji = profile?.avatarEmoji?.trim();
  if (customEmoji && customEmoji !== '🌐') {
    return customEmoji;
  }
  const trimmed = (profile?.name ?? '').trim();
  if (trimmed) {
    const parts = trimmed.split(/\s+/).filter(Boolean);
    const monogram =
      parts.length >= 2
        ? `${parts[0]!.charAt(0)}${parts[1]!.charAt(0)}`.toUpperCase()
        : trimmed.slice(0, 2).toUpperCase();
    return <span className="text-micro font-semibold tracking-tight leading-none">{monogram}</span>;
  }
  return <User className="w-3.5 h-3.5" />;
}

export const TunnelStatusButton: React.FC<{
  className?: string;
  size?: 'sm' | 'md';
  compactLabelBreakpoint?: 'lg' | 'xl' | '2xl' | 'never';
}> = ({ className = '', size = 'md', compactLabelBreakpoint = 'lg' }) => {
  const { tunnelStatus } = useTunnel();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { t } = useI18n();
  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);

  const isOpen = activePopover === 'tunnel';
  const isError = tunnelStatus.state === 'error';
  const isTor = tunnelStatus.mode === 'tor';
  const isProxy = tunnelStatus.mode === 'proxy';
  const isFastDpi = tunnelStatus.mode === 'fast-dpi';
  const isDoh = tunnelStatus.mode === 'doh';
  const isTorConnecting = isTor && tunnelStatus.state === 'connecting';
  const isActive = isError || isTor || isProxy || isFastDpi || isDoh;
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
      : isProxy
        ? t('tunnel.proxyShort')
        : isFastDpi
          ? t('tunnel.fastDpiShort')
          : isDoh
            ? t('tunnel.dohShort')
            : t('tunnel.offShort');

  const tooltip = isError
    ? t('tunnel.tooltipError')
    : isTor
      ? t('tunnel.tooltipTor')
      : isProxy
        ? t('tunnel.tooltipProxy')
        : isFastDpi
          ? t('tunnel.tooltipFastDpi')
          : isDoh
            ? t('tunnel.tooltipDoh')
            : t('tunnel.tooltipOff');

  const pillClasses = isError
    ? 'border-[var(--aether-danger-border)] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] px-2.5'
    : isTor
      ? 'border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)] px-2.5'
      : isProxy
        ? 'border-[var(--aether-warning-border)] bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] px-2.5'
        : isFastDpi
          ? 'border-[var(--aether-success-border)] bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] px-2.5'
          : isDoh
            ? 'border-[var(--aether-info-border)] bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] px-2.5'
            : isOpen
              ? 'border-transparent bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest px-2.5'
              : 'border-transparent bg-tonal-tile text-chrome-secondary shadow-ae-rest hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] px-2.5';

  const dotClasses = isError
    ? 'bg-[var(--aether-danger-fg)]'
    : isTor
      ? `bg-[var(--aether-private-accent)] ${isTorConnecting && !ecoReducedMotion ? 'animate-pulse motion-reduce:animate-none' : ''}`
      : isProxy
        ? 'bg-[var(--aether-warning-fg)]'
        : isFastDpi
          ? 'bg-[var(--aether-success-fg)]'
          : isDoh
            ? 'bg-[var(--aether-info-fg)]'
            : 'bg-chrome-muted/70';

  const showLabelClass =
    compactLabelBreakpoint === 'never'
      ? 'sr-only'
      : compactLabelBreakpoint === '2xl'
        ? 'hidden 2xl:inline tabular-nums leading-none'
        : compactLabelBreakpoint === 'xl'
          ? 'hidden xl:inline tabular-nums leading-none'
          : 'hidden lg:inline tabular-nums leading-none';

  const tunnelAriaLabel = isError
    ? `${t('tunnel.title')}: ${t('tunnel.tooltipError')}`
    : isActive
      ? `${t('tunnel.title')}: ${label}`
      : `${t('tunnel.title')}: ${t('tunnel.tooltipOff')}`;

  return (
    <button
      type="button"
      aria-label={tunnelAriaLabel}
      aria-expanded={isOpen}
      title={tooltip}
      onClick={() => setActivePopover(isOpen ? 'none' : 'tunnel')}
      className={`app-no-drag inline-flex items-center gap-1.5 ${size === 'sm' ? 'h-6' : 'h-7'} rounded-full border text-micro font-semibold transition-[background-color,border-color,color,opacity] duration-ae-state ease-ae-out shrink-0 ${pillClasses} ${className}`}
    >
      <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${dotClasses}`} />
      <GlobeLock className={`w-3.5 h-3.5 shrink-0 ${isTorConnecting && !ecoReducedMotion ? 'animate-pulse motion-reduce:animate-none' : ''}`} />
      {isActive ? (
        <span className={`font-mono ${showLabelClass}`}>{label}</span>
      ) : (
        <span className="sr-only">{label}</span>
      )}
    </button>
  );
};

export const DownloadsBadgeButton: React.FC<{
  className?: string;
  size?: 'sm' | 'md';
  hideWhenIdle?: boolean;
}> = ({ className = '', size = 'md', hideWhenIdle = false }) => {
  const { downloads, hasUnreadDownload, clearUnreadDownload } = useDownloads();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { t } = useI18n();
  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);

  const { activeCount, isIndeterminate, percent } = useMemo(
    () => computeAggregateDownloadProgress(downloads),
    [downloads]
  );
  const hasActive = activeCount > 0;
  const isOpen = activePopover === 'downloads';

  if (hideWhenIdle && !hasActive && !hasUnreadDownload && !isOpen) {
    return null;
  }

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
      className={`app-no-drag btn-ghost relative ${size === 'sm' ? 'h-6' : 'h-8'} rounded-ae-md shrink-0 hover:bg-tonal-surface-high transition-colors duration-ae-micro ease-ae-out ${hasActive ? 'px-1.5 gap-1' : size === 'sm' ? 'w-6' : 'w-8'} ${
        isOpen ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : 'text-chrome-secondary hover:text-chrome'
      } ${className}`}
    >
      <span className="relative flex items-center justify-center w-6 h-6 shrink-0">
        {hasActive && (
          <svg
            className={`absolute inset-0 w-6 h-6 ${
              isIndeterminate ? (ecoReducedMotion ? '' : 'animate-spin') : '-rotate-90'
            }`}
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
                className="transition-[stroke-dashoffset] duration-ae-state ease-ae-out"
              />
            )}
          </svg>
        )}
        <Download className={`w-4 h-4 ${hasActive ? `${ecoReducedMotion ? '' : 'download-pulse '}text-accent` : ''}`} />
      </span>
      {hasActive && (
        <span className="text-micro font-mono font-semibold tabular-nums text-accent">
          {isIndeterminate ? activeCount : `${percent}%`}
        </span>
      )}
      {!hasActive && hasUnreadDownload && (
        <span
          aria-hidden="true"
          className="absolute top-1.5 end-1.5 w-2 h-2 rounded-full bg-[var(--aether-tonal-teal)] ring-2 ring-[var(--aether-tonal-surface-low)]"
        />
      )}
    </button>
  );
};

export const OverflowItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  className?: string;
  onClick: () => void;
}> = ({ icon, label, className = '', onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-ae-md hover:bg-tonal-surface-high text-start transition-colors duration-ae-micro ease-ae-out ${className}`}
  >
    <span className="shrink-0">{icon}</span>
    <span className="truncate">{label}</span>
  </button>
);

export const NavButton: React.FC<{
  buttonRef?: React.RefObject<HTMLButtonElement | null>;
  label: string;
  disabled?: boolean;
  active?: boolean;
  ariaExpanded?: boolean;
  ariaPressed?: boolean;
  className?: string;
  onClick: (e: React.MouseEvent<HTMLButtonElement>) => void;
  onMouseDown?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  onAuxClick?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  onPointerDown?: (e: React.PointerEvent<HTMLButtonElement>) => void;
  onPointerUp?: (e: React.PointerEvent<HTMLButtonElement>) => void;
  onPointerLeave?: (e: React.PointerEvent<HTMLButtonElement>) => void;
  onPointerCancel?: (e: React.PointerEvent<HTMLButtonElement>) => void;
  onContextMenu?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  children: React.ReactNode;
}> = ({
  buttonRef,
  label,
  disabled,
  active,
  ariaExpanded,
  ariaPressed,
  className = '',
  onClick,
  onMouseDown,
  onAuxClick,
  onPointerDown,
  onPointerUp,
  onPointerLeave,
  onPointerCancel,
  onContextMenu,
  children,
}) => (
  <button
    ref={buttonRef}
    type="button"
    aria-label={label}
    aria-expanded={ariaExpanded}
    aria-pressed={ariaPressed}
    title={label}
    disabled={disabled}
    onClick={onClick}
    onMouseDown={onMouseDown}
    onAuxClick={onAuxClick}
    onPointerDown={onPointerDown}
    onPointerUp={onPointerUp}
    onPointerLeave={onPointerLeave}
    onPointerCancel={onPointerCancel}
    onContextMenu={onContextMenu}
    className={`btn-ghost w-8 h-8 rounded-ae-md transition-colors duration-ae-micro ease-ae-out ${className} ${
      disabled
        ? 'opacity-30 cursor-not-allowed'
        : active
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
    }`}
  >
    {children}
  </button>
);

export function getControlCenterDotClass(
  shieldEnabled: boolean,
  tunnelMode: string,
  tunnelState: string,
  ecoMode: string | undefined,
  reducedMotion: boolean
): string {
  if (tunnelState === 'error') return 'bg-[var(--aether-danger-fg)]';
  if (!shieldEnabled) return 'bg-[var(--aether-warning-fg)]';
  if (tunnelMode !== 'off') {
    if (tunnelState === 'connecting') {
      return `bg-[var(--aether-warning-fg)] ${reducedMotion ? '' : 'animate-pulse motion-reduce:animate-none'}`;
    }
    return 'bg-[var(--aether-info-fg)]';
  }
  if (ecoMode === 'ultra-eco') return 'bg-[var(--aether-warning-fg)]';
  return 'bg-[var(--aether-tonal-teal)]';
}

export function formatTooltipWithShortcut(label: string, shortcut?: string | null): string {
  const clean = shortcut?.trim();
  return clean ? `${label} (${clean})` : label;
}

const PinnedExtensionActionButton: React.FC<{
  ext: InstalledExtension;
  isPrivateMode: boolean;
  onToggle: (id: string, enabled: boolean) => Promise<boolean>;
  onUnpin: (id: string) => Promise<void>;
  onManage: () => void;
}> = ({ ext, isPrivateMode, onToggle, onUnpin, onManage }) => {
  const { t } = useI18n();
  const [menuOpen, setMenuOpen] = useState(false);
  const [imgFailed, setImgFailed] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    setImgFailed(false);
  }, [ext.iconUrl]);

  const showImg = isSafeChromeImageSrc(ext.iconUrl) && !imgFailed;

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        aria-label={ext.name}
        aria-expanded={menuOpen}
        title={`${ext.name} · ${ext.enabled ? t('extensions.enabled') : t('extensions.disabled')}`}
        onClick={() => setMenuOpen((v) => !v)}
        className={`app-no-drag btn-ghost relative w-7 h-7 rounded-ae-sm shrink-0 hover:bg-tonal-surface-high transition-colors duration-ae-micro ease-ae-out ${
          menuOpen ? 'bg-tonal-teal-soft text-tonal-on-teal-soft' : ''
        } ${!ext.enabled || isPrivateMode ? 'opacity-50' : ''}`}
      >
        {showImg ? (
          <img
            src={ext.iconUrl}
            alt=""
            className="w-4 h-4 rounded-ae-xs object-contain"
            onError={() => setImgFailed(true)}
          />
        ) : (
          <Puzzle className="w-3.5 h-3.5" />
        )}
        <span
          aria-hidden="true"
          className={`absolute bottom-1 end-1 w-1.5 h-1.5 rounded-full ${
            ext.enabled && !isPrivateMode
              ? 'bg-[var(--aether-success-fg)]'
              : 'bg-chrome-muted/60'
          }`}
        />
      </button>
      <AnchoredPopover
        isOpen={menuOpen}
        onClose={() => setMenuOpen(false)}
        anchorRef={btnRef}
        align="end"
        widthClassName="w-56 max-w-[calc(100vw-16px)]"
        ariaLabel={ext.name}
      >
        <div className="p-2 space-y-1.5 text-caption text-chrome">
          <div className="flex items-center justify-between gap-2 px-1.5 py-1 border-b border-chrome">
            <span className="font-semibold truncate">{ext.name}</span>
            <span className="text-micro font-mono text-chrome-muted shrink-0">
              {t('extensions.version', { version: ext.version })}
            </span>
          </div>
          {isPrivateMode && (
            <p className="px-1.5 text-micro text-chrome-muted">{t('extensions.privateNotice')}</p>
          )}
          <OverflowItem
            icon={
              <Power
                className={`w-3.5 h-3.5 ${
                  ext.enabled ? 'text-[var(--aether-success-fg)]' : 'text-chrome-muted'
                }`}
              />
            }
            label={ext.enabled ? t('extensions.disabled') : t('extensions.enabled')}
            onClick={() => {
              setMenuOpen(false);
              void onToggle(ext.id, !ext.enabled);
            }}
          />
          <OverflowItem
            icon={ext.pinnedToToolbar ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
            label={ext.pinnedToToolbar ? t('tabs.unpin') : t('tabs.pin')}
            onClick={() => {
              setMenuOpen(false);
              void onUnpin(ext.id);
            }}
          />
          <OverflowItem
            icon={<Puzzle className="w-3.5 h-3.5 text-accent" />}
            label={t('extensions.title')}
            onClick={() => {
              setMenuOpen(false);
              onManage();
            }}
          />
        </div>
      </AnchoredPopover>
    </>
  );
};

export const ToolbarExtensionStrip: React.FC<{ isPrivateMode: boolean }> = React.memo(
  ({ isPrivateMode }) => {
    const api = useApi();
    const { settings } = useSettingsCore();
    const { openInternalPage } = useTabsCore();
    const extensionsCtx = useContext(ExtensionsContext);
    const { t } = useI18n();

    if (settings.extensionsEnabled === false || !extensionsCtx) return null;

    const pinned = extensionsCtx.extensions.filter((ext) => Boolean(ext.pinnedToToolbar));
    if (pinned.length === 0) return null;

    return (
      <div
        role="group"
        aria-label={t('extensions.toolbarGroup', { count: extensionsCtx.extensions.length })}
        data-aether-extensions-strip="true"
        className="app-no-drag flex items-center gap-0.5 px-1 border-e border-chrome me-0.5 shrink-0"
      >
        {pinned.map((ext) => (
          <PinnedExtensionActionButton
            key={ext.id}
            ext={ext}
            isPrivateMode={isPrivateMode}
            onToggle={extensionsCtx.toggleExtension}
            onUnpin={async (id) => {
              await api.extensions.pin?.(id, false);
              await extensionsCtx.refreshExtensions();
            }}
            onManage={() => void openInternalPage('extensions')}
          />
        ))}
      </div>
    );
  }
);
ToolbarExtensionStrip.displayName = 'ToolbarExtensionStrip';
