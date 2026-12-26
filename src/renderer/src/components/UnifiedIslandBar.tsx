import React, { Suspense, lazy, useContext, useEffect, useRef, useState } from 'react';
import {
  Bot,
  Camera,
  ChevronDown,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Leaf,
  MoreHorizontal,
  PanelRight,
  Search,
} from 'lucide-react';
import {
  ProfilesContext,
  useActiveTabMetaSelector,
  useApi,
  useCapabilities,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarState,
  useSplitViewSelector,
  useTabSelector,
  useTunnel,
  useWorkspacesSelector,
  type ExtendedSidebarPanel,
  type TabSelectorState,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import {
  SHARED_DIAL_COLORS,
  getGroupColorHex,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
import { getLocalizedWorkspaceName } from './TabItem';
import { ControlCenterPill } from './chrome/ControlCenterPill';
import { HorizontalTabStrip } from './chrome/HorizontalTabStrip';
import { NavigationCluster } from './chrome/NavigationCluster';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
  renderWorkspaceIcon,
  ToolbarExtensionStrip,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import {
  MediaHubToolbarButton,
  ToolbarLoadingBar,
  ToolbarOverflowButton,
  ToolbarProfileAvatarButton,
  useResponsiveOverflowDismiss,
} from './chrome/ToolbarShared';
import { WindowControls } from './chrome/WindowControls';

const LazyProfileSwitcherPopover = lazy(() =>
  import('./popovers/ProfileSwitcherPopover').then((m) => ({
    default: m.ProfileSwitcherPopover,
  }))
);

const selectIslandMediaTabCount = (state: TabSelectorState): number => {
  let count = 0;
  for (let i = 0; i < state.tabs.length; i += 1) {
    const tab = state.tabs[i]!;
    if (tab.isAudible || tab.isMuted || tab.mediaPaused) count += 1;
  }
  return count;
};

export const UnifiedIslandBar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const { workspaces, activeWorkspace, activeWorkspaceId } = useWorkspacesSelector();
  const splitView = useSplitViewSelector();
  const activeTab = useActiveTabMetaSelector();
  const mediaTabCount = useTabSelector(selectIslandMediaTabCount);
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel } = useSidebarState();
  const { activePopover, setActivePopover } = usePopoverState();
  const { registerDismissHandler } = useOverlayActions();
  const { tunnelStatus } = useTunnel();
  const profilesCtx = useContext(ProfilesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const hasMultipleProfiles = (profilesCtx?.profiles.length ?? 0) > 1;
  const { t } = useI18n();

  const isEcoSurface = shouldReduceMotionForEco(settings.eco?.mode);
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? null);
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const profileBtnRef = useRef<HTMLButtonElement>(null);
  const lastWheelWorkspaceSwitchRef = useRef<number>(0);
  const lastNonAiPanelRef = useRef<Exclude<ExtendedSidebarPanel, 'none' | 'ai'>>('reading-list');

  useEffect(() => {
    if (sidebarPanel !== 'none' && sidebarPanel !== 'ai') {
      lastNonAiPanelRef.current = sidebarPanel;
    }
  }, [sidebarPanel]);

  useResponsiveOverflowDismiss(overflowMenuOpen, 1080, setOverflowMenuOpen);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      setOverflowMenuOpen(false);
      setProfileMenuOpen(false);
    });
  }, [registerDismissHandler]);

  useEffect(() => {
    if (activePopover !== 'none') {
      setProfileMenuOpen(false);
    }
  }, [activePopover]);

  const workspaceColorHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : SHARED_DIAL_COLORS[0];

  const cycleWorkspaceByWheel = (e: React.WheelEvent<HTMLButtonElement>) => {
    if (workspaces.length < 2) return;
    const now = Date.now();
    if (now - lastWheelWorkspaceSwitchRef.current < 180) return;
    lastWheelWorkspaceSwitchRef.current = now;
    const idx = workspaces.findIndex((w) => w.id === activeWorkspaceId);
    if (idx === -1) return;
    const delta = e.deltaY > 0 ? 1 : -1;
    const next = workspaces[(idx + delta + workspaces.length) % workspaces.length];
    if (next && next.id !== activeWorkspaceId) {
      fireAndForgetIpc(api.workspaces.switch(next.id), {
        label: 'UnifiedIslandBar.cycleWorkspace',
      });
    }
  };

  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
  });

  const moreToolsLabel = t('toolbar.moreTools');
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`aether-island-bar relative app-drag flex items-center min-w-0 ps-2 pe-0 select-none shrink-0 gap-1 overflow-x-clip overflow-y-visible ${
        isEcoSurface
          ? 'bg-tonal-surface-low border-b border-chrome'
          : 'aether-glass border-b border-chrome'
      } ${settings.compactMode ? 'h-[38px]' : 'h-[44px]'}`}
    >
      <NavigationCluster size="sm" />

      {/* Workspace Orb Pill (scroll wheel cycles workspaces) */}
      <button
        type="button"
        aria-label={t('workspace.title')}
        aria-expanded={activePopover === 'workspace'}
        title={`${getLocalizedWorkspaceName(activeWorkspace, t)} · ${t('workspace.title')}`}
        onWheel={cycleWorkspaceByWheel}
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className={`app-no-drag relative flex items-center gap-1 h-7 px-2 rounded-ae-lg text-caption font-medium shrink-0 transition-[background-color,color,transform] active:scale-[0.97] focus-visible:outline-none focus-visible:outline-offset-[-2px] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
          activePopover === 'workspace'
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft shadow-ae-rest'
            : 'bg-tonal-tile text-chrome shadow-ae-rest hover:bg-tonal-surface-high'
        }`}
      >
        <span
          className="w-2 h-2 rounded-full shrink-0"
          style={{ backgroundColor: workspaceColorHex }}
        />
        <span className="text-chrome-secondary">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="hidden 2xl:inline max-w-[84px] truncate">
          {getLocalizedWorkspaceName(activeWorkspace, t)}
        </span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" strokeWidth={1.75} />
      </button>

      {isPrivateMode && <PrivateModeBadge className="relative" />}

      {/* Steady-Width Address Capsule (calibrated for 1280px horizontal tab headroom) */}
      <div className="w-[clamp(144px,18vw,280px)] min-w-0 shrink">
        <Omnibox compactIsland />
      </div>

      {/* Floating Capsule Tab Strip */}
      <HorizontalTabStrip capsule />

      {/* Decluttered Right Utility Cluster (<= 4 resting buttons + conditional active pills) */}
      <div className="relative flex items-center gap-0.5 shrink-0">
        <ToolbarExtensionStrip isPrivateMode={isPrivateMode} />
        <FocusTimerPill />
        <MediaHubToolbarButton
          mediaTabCount={mediaTabCount}
          label={t('media.title')}
          activePopover={activePopover}
          onToggle={() => setActivePopover(activePopover === 'media' ? 'none' : 'media')}
          wrapperClassName="hidden min-[1080px]:inline-flex items-center"
        />
        {tunnelActive && (
          <span className="hidden min-[1080px]:inline-flex items-center">
            <TunnelStatusButton compactLabelBreakpoint="2xl" />
          </span>
        )}
        <DownloadsBadgeButton size="sm" hideWhenIdle className="hidden min-[1080px]:inline-flex" />

        <ToolbarOverflowButton
          buttonRef={overflowBtnRef}
          label={moreToolsLabel}
          open={overflowMenuOpen}
          onToggle={() => setOverflowMenuOpen((o) => !o)}
          wrapperClassName="inline-flex min-[1080px]:hidden items-center"
        />

        <ControlCenterPill anchorSource="island" size="md" labelBreakpoint="2xl" />

        <NavButton
          size="sm"
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          className="hidden min-[1080px]:inline-flex"
          onClick={() => {
            const defaultPanel: Exclude<ExtendedSidebarPanel, 'none'> =
              capabilities.aiPosture === 'pure' ? lastNonAiPanelRef.current : 'ai';
            setSidebarPanel(sidebarPanel !== 'none' ? 'none' : defaultPanel);
          }}
        >
          <PanelRight className="w-4 h-4 rtl:rotate-180" strokeWidth={1.75} />
        </NavButton>

        {hasMultipleProfiles && (
          <ToolbarProfileAvatarButton
            buttonRef={profileBtnRef}
            activeProfile={activeProfile}
            label={t('profiles.title')}
            open={profileMenuOpen}
            onToggle={() => {
              setOverflowMenuOpen(false);
              setActivePopover('none');
              setProfileMenuOpen((v) => !v);
            }}
          />
        )}

        <NavButton
          size="sm"
          dataPopoverTrigger="menu"
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          ariaExpanded={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" strokeWidth={1.75} />
        </NavButton>
      </div>

      <WindowControls />

      {/* Responsive Overflow Popover below 1080px */}
      <AnchoredPopover
        isOpen={overflowMenuOpen}
        onClose={() => setOverflowMenuOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        size="sm"
        ariaLabel={moreToolsLabel}
      >
        <div className="p-1.5 space-y-0.5 text-caption text-chrome">
          <OverflowItem
            icon={<Search className="w-4 h-4 text-tonal-indigo" strokeWidth={1.75} />}
            label={t('tabs.searchTabs')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tab-search');
            }}
          />
          {mediaTabCount > 0 && (
            <OverflowItem
              icon={<Headphones className="w-4 h-4 text-tonal-teal" strokeWidth={1.75} />}
              label={`${t('media.title')} (${mediaTabCount})`}
              onClick={() => {
                setOverflowMenuOpen(false);
                setActivePopover('media');
              }}
            />
          )}
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-tonal-indigo" strokeWidth={1.75} />}
            label={`${t('tunnel.title')}${tunnelStatus.mode !== 'off' ? ` (${tunnelStatus.mode})` : ''}`}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tunnel');
            }}
          />
          <OverflowItem
            icon={<Leaf className="w-4 h-4 text-tonal-teal" strokeWidth={1.75} />}
            label={t('eco.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('eco');
            }}
          />
          <OverflowItem
            icon={<Download className="w-4 h-4" strokeWidth={1.75} />}
            label={t('toolbar.downloads')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('downloads');
            }}
          />
          <div className="my-1 h-px bg-tonal-surface-high" />
          <OverflowItem
            icon={<Bot className="w-4 h-4 text-tonal-indigo" strokeWidth={1.75} />}
            label={t('ai.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              toggleSidebarPanel('ai');
            }}
          />
          <OverflowItem
            icon={<Columns2 className="w-4 h-4" strokeWidth={1.75} />}
            label={splitViewShowing ? t('split.exit') : t('toolbar.splitView')}
            onClick={() => {
              setOverflowMenuOpen(false);
              if (splitViewShowing) {
                fireAndForgetIpc(api.splitView.disable(), {
                  label: 'UnifiedIslandBar.splitDisable',
                });
              } else {
                fireAndForgetIpc(api.splitView.enable(activeTab?.id), {
                  label: 'UnifiedIslandBar.splitEnable',
                });
              }
            }}
          />
          <OverflowItem
            icon={<Camera className="w-4 h-4" strokeWidth={1.75} />}
            label={t('screenshot.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('screenshot');
            }}
          />
        </div>
      </AnchoredPopover>

      {profileMenuOpen && profilesCtx && (
        <Suspense fallback={null}>
          <LazyProfileSwitcherPopover
            isOpen={profileMenuOpen}
            onClose={() => setProfileMenuOpen(false)}
            anchorRef={profileBtnRef}
          />
        </Suspense>
      )}

      <ToolbarLoadingBar isLoading={activeTab?.isLoading} />
    </header>
  );
});

UnifiedIslandBar.displayName = 'UnifiedIslandBar';
