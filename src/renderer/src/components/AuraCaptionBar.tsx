import React, { useEffect, useRef } from 'react';
import {
  LayoutGrid,
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRight,
} from 'lucide-react';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  useActiveTabMetaSelector,
  useApi,
  useCapabilities,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSidebarState,
  useTunnel,
  useWorkspacesSelector,
  type ExtendedSidebarPanel,
} from '../store/useBrowserStore';
import { Button, ChromeIcon } from './ui';
import { getLocalizedWorkspaceName } from './TabItem';
import { Omnibox } from './Omnibox';
import { ControlCenterPill } from './chrome/ControlCenterPill';
import { NavigationCluster } from './chrome/NavigationCluster';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  ToolbarExtensionStrip,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import { WindowControls } from './chrome/WindowControls';
import {
  getGroupColorVar,
  normalizeHexColor,
} from '../utils/theme';

export const AuraCaptionBar: React.FC = React.memo(() => {
  const { t } = useI18n();
  const api = useApi();
  const capabilities = useCapabilities();
  const { tunnelStatus } = useTunnel();
  const activeTab = useActiveTabMetaSelector();
  const activeTabId = activeTab?.id ?? null;
  const { activeWorkspace } = useWorkspacesSelector();
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const { activePopover, setActivePopover } = usePopoverState();
  const {
    sidebarPanel,
    setSidebarPanel,
    verticalTabsCollapsed,
    setVerticalTabsCollapsed,
  } = useSidebarState();
  const { visualSwitcherOpen } = useModalOverlayState();
  const { setVisualSwitcherOpen } = useOverlayActions();
  const lastNonAiPanelRef = useRef<Exclude<ExtendedSidebarPanel, 'none' | 'ai'>>('reading-list');

  useEffect(() => {
    if (sidebarPanel !== 'none' && sidebarPanel !== 'ai') {
      lastNonAiPanelRef.current = sidebarPanel;
    }
  }, [sidebarPanel]);

  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
  });

  const wsColor = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorVar(activeWorkspace.color)
    : 'var(--aether-accent)';
  const isWorkspaceOpen = activePopover === 'workspace';
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';

  const handleToggleSidebar = () => {
    const defaultPanel: Exclude<ExtendedSidebarPanel, 'none'> =
      capabilities.aiPosture === 'pure' ? lastNonAiPanelRef.current : 'ai';
    setSidebarPanel(sidebarPanel !== 'none' ? 'none' : defaultPanel);
  };

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`app-drag aether-aura-caption aether-mica-header relative z-chromeOverlay h-[var(--aether-aura-caption-h,38px)] min-w-0 shrink-0 ps-2 pe-0 border-b border-chrome grid ${
        verticalTabsCollapsed
          ? 'grid-cols-[minmax(max-content,1fr)_minmax(120px,560px)_minmax(max-content,1fr)]'
          : 'grid-cols-[minmax(max-content,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]'
      } items-center gap-2 select-none overflow-x-clip overflow-y-visible`}
    >
      {/* Column 1: Sidebar Toggle + Full Navigation Cluster + Collapsed Workspace Indicator */}
      <div className="flex items-center gap-1 min-w-0 justify-self-start">
        <Button
          variant="ghost"
          size="icon"
          data-vertical-rail-toggle="true"
          title={verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')}
          aria-label={
            verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')
          }
          aria-expanded={!verticalTabsCollapsed}
          onClick={() => setVerticalTabsCollapsed(!verticalTabsCollapsed)}
          className="app-no-drag btn-ghost text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high active:scale-[0.95]"
        >
          <ChromeIcon
            icon={verticalTabsCollapsed ? PanelLeftOpen : PanelLeftClose}
            className="w-4 h-4 rtl:scale-x-[-1]"
          />
        </Button>

        <NavigationCluster size="sm" />

        {/* Show Workspace & Private pills in CaptionBar ONLY when VerticalTabBar is collapsed */}
        {verticalTabsCollapsed && activeWorkspace && (
          <Button
            variant="pill"
            size="sm"
            active={isWorkspaceOpen}
            aria-label={t('workspace.title')}
            title={t('workspace.title')}
            aria-expanded={isWorkspaceOpen}
            data-popover-trigger="workspace"
            onClick={() => setActivePopover(isWorkspaceOpen ? 'none' : 'workspace')}
            className={`app-no-drag surface-specular rounded-full shrink-0 leading-none ${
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
          </Button>
        )}
        {verticalTabsCollapsed && isPrivateMode && <PrivateModeBadge className="h-7" />}
      </div>

      {/* Column 2: True Window-Centered Omnibox */}
      <div className="w-full min-w-0 flex items-center justify-center">
        <Omnibox captionInline />
      </div>

      {/* Column 3: Uniform h-7 Right Controls + WindowControls */}
      <div className="flex items-center gap-1 h-full shrink-0 justify-self-end">
        <div className="flex items-center gap-1 shrink-0">
          <ToolbarExtensionStrip isPrivateMode={isPrivateMode} />

          <DownloadsBadgeButton size="sm" hideWhenIdle />

          <FocusTimerPill />

          {tunnelActive && (
            <TunnelStatusButton size="sm" compactLabelBreakpoint="2xl" />
          )}

          <Button
            variant="ghost"
            size="icon"
            active={visualSwitcherOpen}
            data-tab-overview-trigger="true"
            aria-label={t('shell.tabOverview')}
            title={t('shell.tabOverview')}
            aria-pressed={visualSwitcherOpen}
            onClick={() => setVisualSwitcherOpen(!visualSwitcherOpen)}
            className={`app-no-drag btn-ghost active:scale-[0.96] ${
              visualSwitcherOpen
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft shadow-ae-rest hover:bg-tonal-teal-soft'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <ChromeIcon icon={LayoutGrid} className="w-4 h-4 shrink-0" />
          </Button>

          <ControlCenterPill anchorSource="caption" size="sm" labelBreakpoint="2xl" />

          <Button
            variant="ghost"
            size="icon"
            active={sidebarPanel !== 'none'}
            aria-label={t('nav.toggleSidebar')}
            title={t('nav.toggleSidebar')}
            aria-expanded={sidebarPanel !== 'none'}
            onClick={handleToggleSidebar}
            className={`app-no-drag btn-ghost active:scale-[0.96] ${
              sidebarPanel !== 'none'
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft hover:bg-tonal-teal-soft'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <ChromeIcon icon={PanelRight} className="w-4 h-4 shrink-0 rtl:rotate-180" />
          </Button>

          <Button
            variant="ghost"
            size="icon"
            active={activePopover === 'menu'}
            data-popover-trigger="menu"
            aria-label={t('nav.openMenu')}
            title={t('nav.openMenu')}
            aria-expanded={activePopover === 'menu'}
            onClick={() => setActivePopover(activePopover === 'menu' ? 'none' : 'menu')}
            className={`app-no-drag btn-ghost active:scale-[0.96] ${
              activePopover === 'menu'
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft hover:bg-tonal-teal-soft'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <ChromeIcon icon={MoreHorizontal} className="w-4 h-4 shrink-0" />
          </Button>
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
