import React from 'react';
import { LayoutGrid } from 'lucide-react';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSidebarState,
  useTunnel,
  useWorkspaceSummary,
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
  const { activeTab, activeTabId } = useActiveTab();
  const { activeWorkspace } = useWorkspaceSummary();
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const { activePopover, setActivePopover } = usePopoverState();
  const { verticalTabsCollapsed } = useSidebarState();
  const { visualSwitcherOpen } = useModalOverlayState();
  const { setVisualSwitcherOpen } = useOverlayActions();
  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
  });

  const wsColor = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : 'var(--aether-accent)';
  const isWorkspaceOpen = activePopover === 'workspace';
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`app-drag aether-aura-caption aether-mica-header relative z-chromeOverlay h-[36px] min-w-0 shrink-0 ps-2.5 pe-0 grid ${
        verticalTabsCollapsed
          ? 'grid-cols-[minmax(max-content,1fr)_minmax(120px,560px)_minmax(max-content,1fr)]'
          : 'grid-cols-[minmax(0,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]'
      } items-center gap-2 select-none overflow-x-clip overflow-y-visible`}
    >
      <div className="flex items-center gap-1.5 min-w-0 justify-self-start">
        {/* Show Workspace & Private pills in CaptionBar ONLY when VerticalTabBar is collapsed to avoid duplication */}
        {verticalTabsCollapsed && activeWorkspace && (
          <button
            type="button"
            aria-label={t('workspace.title')}
            title={t('workspace.title')}
            aria-expanded={isWorkspaceOpen}
            data-popover-trigger="workspace"
            onClick={() => setActivePopover(isWorkspaceOpen ? 'none' : 'workspace')}
            className={`surface-specular inline-flex items-center gap-1.5 h-6 px-2.5 rounded-full border text-micro font-medium shrink-0 leading-none transition-[background-color,border-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.97] ${
              isWorkspaceOpen
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-surface/75 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
            }`}
          >
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColor }}
            />
            <span className="truncate max-w-[56px] sm:max-w-[116px]">
              {getLocalizedWorkspaceName(activeWorkspace, t)}
            </span>
          </button>
        )}
        {verticalTabsCollapsed && isPrivateMode && <PrivateModeBadge className="h-6" />}
      </div>

      <div className="w-full min-w-0 flex items-center justify-center">
        <Omnibox captionInline />
      </div>

      <div className="flex items-center gap-1 h-full shrink-0 justify-self-end">
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            data-tab-overview-trigger="true"
            aria-label={t('shell.tabOverview')}
            title={t('shell.tabOverview')}
            aria-pressed={visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(!visualSwitcherOpen)}
            className={`app-no-drag btn-ghost inline-flex items-center justify-center w-7 h-7 rounded-ae-md shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.96] ${
              visualSwitcherOpen
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft shadow-ae-rest'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <LayoutGrid className="w-3.5 h-3.5 shrink-0" />
          </button>

          <DownloadsBadgeButton size="sm" hideWhenIdle />

          <FocusTimerPill />
          {tunnelActive && (
            <TunnelStatusButton size="sm" compactLabelBreakpoint="2xl" />
          )}

          <ControlCenterPill anchorSource="caption" size="sm" labelBreakpoint="2xl" />
        </div>

        <span aria-hidden="true" className="h-4 w-px bg-[var(--aether-border)] mx-1 shrink-0" />

        <WindowControls iconColorClassName="text-chrome-secondary" />
      </div>

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 inset-x-0 h-[2px] bg-transparent overflow-hidden">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

AuraCaptionBar.displayName = 'AuraCaptionBar';
