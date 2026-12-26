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
  useActiveTab,
  useApi,
  useCapabilities,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSidebarState,
  useTunnel,
  useWorkspaceSummary,
  type ExtendedSidebarPanel,
} from '../store/useBrowserStore';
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
  getGroupColorHex,
  normalizeHexColor,
} from '../utils/theme';

export const AuraCaptionBar: React.FC = React.memo(() => {
  const { t } = useI18n();
  const api = useApi();
  const capabilities = useCapabilities();
  const { tunnelStatus } = useTunnel();
  const { activeTab, activeTabId } = useActiveTab();
  const { activeWorkspace } = useWorkspaceSummary();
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
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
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
          : 'grid-cols-[minmax(0,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]'
      } items-center gap-2 select-none overflow-x-clip overflow-y-visible`}
    >
      {/* Column 1: Sidebar Toggle + Full Navigation Cluster + Collapsed Workspace Indicator */}
      <div className="flex items-center gap-1 min-w-0 justify-self-start">
        <button
          type="button"
          data-vertical-rail-toggle="true"
          title={verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')}
          aria-label={
            verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')
          }
          aria-expanded={!verticalTabsCollapsed}
          onClick={() => setVerticalTabsCollapsed(!verticalTabsCollapsed)}
          className="app-no-drag btn-ghost inline-flex items-center justify-center w-7 h-7 rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.95]"
        >
          {verticalTabsCollapsed ? (
            <PanelLeftOpen className="w-4 h-4 rtl:scale-x-[-1]" strokeWidth={1.75} />
          ) : (
            <PanelLeftClose className="w-4 h-4 rtl:scale-x-[-1]" strokeWidth={1.75} />
          )}
        </button>

        <NavigationCluster size="sm" />

        {/* Show Workspace & Private pills in CaptionBar ONLY when VerticalTabBar is collapsed */}
        {verticalTabsCollapsed && activeWorkspace && (
          <button
            type="button"
            aria-label={t('workspace.title')}
            title={t('workspace.title')}
            aria-expanded={isWorkspaceOpen}
            data-popover-trigger="workspace"
            onClick={() => setActivePopover(isWorkspaceOpen ? 'none' : 'workspace')}
            className={`app-no-drag surface-specular inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full border text-caption font-medium shrink-0 leading-none transition-[background-color,border-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.97] ${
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
            <LayoutGrid className="w-4 h-4 shrink-0" strokeWidth={1.75} />
          </button>

          <ControlCenterPill anchorSource="caption" size="sm" labelBreakpoint="2xl" />

          <button
            type="button"
            aria-label={t('toolbar.sidebar')}
            title={t('toolbar.sidebar')}
            aria-expanded={sidebarPanel !== 'none'}
            onClick={handleToggleSidebar}
            className={`app-no-drag btn-ghost inline-flex items-center justify-center w-7 h-7 rounded-ae-md shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.96] ${
              sidebarPanel !== 'none'
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <PanelRight className="w-4 h-4 shrink-0 rtl:rotate-180" strokeWidth={1.75} />
          </button>

          <button
            type="button"
            data-popover-trigger="menu"
            aria-label={t('toolbar.menu')}
            title={t('toolbar.menu')}
            aria-expanded={activePopover === 'menu'}
            onClick={() => setActivePopover(activePopover === 'menu' ? 'none' : 'menu')}
            className={`app-no-drag btn-ghost inline-flex items-center justify-center w-7 h-7 rounded-ae-md shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.96] ${
              activePopover === 'menu'
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high'
            }`}
          >
            <MoreHorizontal className="w-4 h-4 shrink-0" strokeWidth={1.75} />
          </button>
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
