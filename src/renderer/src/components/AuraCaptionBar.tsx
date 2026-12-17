import React from 'react';
import { Globe, LayoutGrid, SlidersHorizontal } from 'lucide-react';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useTunnel,
} from '../store/useBrowserStore';
import { getLocalizedWorkspaceName } from './TabItem';
import { Omnibox } from './Omnibox';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import { WindowControls } from './chrome/WindowControls';
import {
  getGroupColorHex,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

export const AuraCaptionBar: React.FC = React.memo(() => {
  const { t } = useI18n();
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tunnelStatus } = useTunnel();
  const { activeTab, activeTabId, activeWorkspace } = useTabsCore();
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const {
    activePopover,
    setActivePopover,
    verticalTabsCollapsed,
    visualSwitcherOpen,
    setVisualSwitcherOpen,
  } = useOverlayCore();
  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
  });

  const wsColor = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#2563eb';
  const isControlOpen = activePopover === 'control-center';
  const isWorkspaceOpen = activePopover === 'workspace';
  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);
  const isEcoSurface = ecoReducedMotion;
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';
  const controlDotClass =
    tunnelStatus.state === 'error'
      ? 'bg-[var(--aether-danger-fg)]'
      : !settings.shield.enabled
        ? 'bg-[var(--aether-warning-fg)]'
        : tunnelStatus.mode !== 'off'
          ? tunnelStatus.state === 'connecting'
            ? `bg-[var(--aether-warning-fg)] ${ecoReducedMotion ? '' : 'animate-pulse'}`
            : 'bg-[var(--aether-info-fg)]'
          : settings.eco.mode === 'ultra-eco'
            ? 'bg-[var(--aether-warning-fg)]'
            : 'bg-[var(--aether-success-fg)]';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className="app-drag aether-mica-header relative z-30 h-[36px] min-w-0 shrink-0 pl-2.5 pr-0 flex items-center justify-between gap-2 select-none overflow-hidden"
    >
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        {/* Show Workspace & Private pills in CaptionBar ONLY when VerticalTabBar is collapsed to avoid duplication */}
        {verticalTabsCollapsed && activeWorkspace && (
          <button
            type="button"
            aria-label={t('workspace.title')}
            title={t('workspace.title')}
            aria-expanded={isWorkspaceOpen}
            data-popover-trigger="workspace"
            onClick={() => setActivePopover(isWorkspaceOpen ? 'none' : 'workspace')}
            className={`surface-specular inline-flex items-center gap-1.5 h-6 px-2.5 rounded-full border text-[11px] font-medium shrink-0 leading-none transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
              isWorkspaceOpen
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-surface/75 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
            }`}
          >
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColor }}
            />
            <span className="truncate max-w-[76px] sm:max-w-[116px]">
              {getLocalizedWorkspaceName(activeWorkspace, t)}
            </span>
          </button>
        )}
        {verticalTabsCollapsed && isPrivateMode && <PrivateModeBadge className="h-6" />}
        <div className="flex-1 min-w-0 flex items-center">
          <Omnibox captionInline />
        </div>
      </div>

      <div className="flex items-center gap-1.5 h-full shrink-0">
        <FocusTimerPill />
        {tunnelActive && (
          <TunnelStatusButton compactLabelBreakpoint="never" className="!h-6" />
        )}
        <DownloadsBadgeButton hideWhenIdle className="!h-6" />

        <div
          role="tablist"
          aria-label={t('shell.viewModeAria')}
          className="hidden sm:inline-flex items-center gap-0.5 p-0.5 rounded-md bg-[var(--aether-tonal-surface)] border border-chrome"
        >
          <button
            type="button"
            role="tab"
            aria-selected={!visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(false)}
            title={t('shell.viewActivePage')}
            className={`h-5 px-2 rounded-[5px] text-[10.5px] font-medium inline-flex items-center gap-1 leading-none transition-[background-color,color] ${
              !visualSwitcherOpen
                ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome shadow-sm'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <Globe className="w-3 h-3 shrink-0" />
            <span className="hidden lg:inline">{t('shell.viewActivePage')}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(true)}
            title={t('shell.viewTabManagement')}
            className={`h-5 px-2 rounded-[5px] text-[10.5px] font-medium inline-flex items-center gap-1 leading-none transition-[background-color,color] ${
              visualSwitcherOpen
                ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome shadow-sm'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <LayoutGrid className="w-3 h-3 shrink-0" />
            <span className="hidden lg:inline">{t('shell.viewTabManagement')}</span>
          </button>
        </div>

        <button
          type="button"
          data-control-center-anchor="caption"
          onClick={() => {
            if (!isControlOpen) setControlCenterAnchorSource('caption');
            setActivePopover(isControlOpen ? 'none' : 'control-center');
          }}
          aria-label={t('controlCenter.title')}
          title={t('controlCenter.title')}
          aria-expanded={isControlOpen}
          className={`h-6 px-2 md:px-2.5 rounded-full border text-[11px] font-medium inline-flex items-center gap-1.5 leading-none transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
            isControlOpen
              ? 'bg-accent-soft border-accent/50 text-accent'
              : `${isEcoSurface ? 'bg-chrome-surface' : 'aether-glass'} border-chrome text-chrome-muted hover:text-chrome hover:border-chrome-strong`
          }`}
        >
          <span aria-hidden="true" className={`w-1.5 h-1.5 rounded-full shrink-0 ${controlDotClass}`} />
          <SlidersHorizontal className="w-3 h-3 shrink-0" />
          <span className="hidden md:inline">{t('controlCenter.title')}</span>
        </button>

        <WindowControls iconColorClassName="text-chrome-muted" />
      </div>

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden z-20">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

AuraCaptionBar.displayName = 'AuraCaptionBar';
