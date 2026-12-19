import React from 'react';
import { Globe, LayoutGrid } from 'lucide-react';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  useApi,
  useOverlayCore,
  useTabsCore,
  useTunnel,
} from '../store/useBrowserStore';
import { getLocalizedWorkspaceName } from './TabItem';
import { Omnibox } from './Omnibox';
import { ControlCenterPill } from './chrome/ControlCenterPill';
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
} from '../utils/theme';

export const AuraCaptionBar: React.FC = React.memo(() => {
  const { t } = useI18n();
  const api = useApi();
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
  const isWorkspaceOpen = activePopover === 'workspace';
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className="app-drag aether-mica-header relative z-30 h-[36px] min-w-0 shrink-0 ps-2.5 pe-0 flex items-center justify-between gap-2 select-none overflow-x-clip overflow-y-visible"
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
          <TunnelStatusButton size="sm" compactLabelBreakpoint="never" />
        )}
        <DownloadsBadgeButton size="sm" hideWhenIdle />

        <div
          role="group"
          aria-label={t('shell.viewModeAria')}
          className="hidden sm:inline-flex items-center gap-0.5 p-0.5 rounded-r-sm bg-[var(--aether-tonal-surface)] border border-chrome"
        >
          <button
            type="button"
            aria-pressed={!visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(false)}
            title={t('shell.viewActivePage')}
            className={`h-5 px-2 rounded-[5px] text-[11px] font-medium inline-flex items-center gap-1 leading-none transition-[background-color,color] ${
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
            aria-pressed={visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(true)}
            title={t('shell.viewTabManagement')}
            className={`h-5 px-2 rounded-[5px] text-[11px] font-medium inline-flex items-center gap-1 leading-none transition-[background-color,color] ${
              visualSwitcherOpen
                ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome shadow-sm'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <LayoutGrid className="w-3 h-3 shrink-0" />
            <span className="hidden lg:inline">{t('shell.viewTabManagement')}</span>
          </button>
        </div>

        <ControlCenterPill anchorSource="caption" size="sm" labelBreakpoint="md" />

        <WindowControls iconColorClassName="text-chrome-muted" />
      </div>

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 inset-x-0 h-[2px] bg-transparent overflow-hidden z-20">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

AuraCaptionBar.displayName = 'AuraCaptionBar';
