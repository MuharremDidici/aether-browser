import React, { Suspense, lazy, useContext, useEffect, useRef, useState } from 'react';
import {
  Bot,
  Camera,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Leaf,
  MoreHorizontal,
  PanelRight,
  SlidersHorizontal,
} from 'lucide-react';
import {
  ProfilesContext,
  useActiveTabMetaSelector,
  useApi,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarState,
  useSplitViewSelector,
  useTabSelector,
  useTunnel,
  useWorkspacesSelector,
  type TabSelectorState,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { shouldReduceMotionForEco } from '../utils/theme';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
import { ControlCenterPill } from './chrome/ControlCenterPill';
import { NavigationCluster } from './chrome/NavigationCluster';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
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
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

export { ToolbarExtensionStrip };

const LazyProfileSwitcherPopover = lazy(() =>
  import('./popovers/ProfileSwitcherPopover').then((m) => ({
    default: m.ProfileSwitcherPopover,
  }))
);

const selectMediaTabCount = (state: TabSelectorState): number => {
  let count = 0;
  for (let i = 0; i < state.tabs.length; i += 1) {
    const tab = state.tabs[i]!;
    if (tab.isAudible || tab.isMuted || tab.mediaPaused) count += 1;
  }
  return count;
};

export const Toolbar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activeWorkspace } = useWorkspacesSelector();
  const splitView = useSplitViewSelector();
  const activeTab = useActiveTabMetaSelector();
  const mediaTabCount = useTabSelector(selectMediaTabCount);
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel } = useSidebarState();
  const { activePopover, setActivePopover } = usePopoverState();
  const { registerDismissHandler } = useOverlayActions();
  const { tunnelStatus } = useTunnel();
  const { t } = useI18n();
  const profilesCtx = useContext(ProfilesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const hasMultipleProfiles = (profilesCtx?.profiles.length ?? 0) > 1;
  const moreToolsLabel = t('toolbar.moreTools');

  const isVerticalLayout = settings.tabLayout === 'vertical';
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? null);
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isEcoSurface = shouldReduceMotionForEco(settings.eco?.mode);
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';

  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const profileBtnRef = useRef<HTMLButtonElement>(null);

  useResponsiveOverflowDismiss(overflowMenuOpen, 960, setOverflowMenuOpen);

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

  const handleUnifiedBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    disabled: !isVerticalLayout,
  });

  return (
    <div
      onMouseDown={handleUnifiedBarMouseDown}
      className={`aether-toolbar relative flex items-center min-w-0 shrink-0 select-none gap-1.5 sm:gap-2 overflow-x-clip overflow-y-visible ${
        isVerticalLayout
          ? `app-drag h-[42px] ${isEcoSurface ? 'bg-tonal-surface-low' : 'aether-glass'} border-b border-chrome ps-2.5 pe-0`
          : `h-[44px] ${isEcoSurface ? 'bg-tonal-surface-low' : 'aether-glass'} border-b border-chrome px-2 sm:px-3`
      }`}
    >
      {/* Left Navigation Ghost Cluster */}
      <NavigationCluster>
        {isVerticalLayout && isPrivateMode && (
          <PrivateModeBadge className="ms-0.5" />
        )}
      </NavigationCluster>

      {/* Centered Omnibox */}
      <div className="flex-1 min-w-0">
        <Omnibox />
      </div>

      {/* Decluttered Right Utility Cluster (<= 4 resting buttons + conditional active pills) */}
      <div className="app-no-drag flex items-center gap-0.5 sm:gap-1 shrink-0">
        <ToolbarExtensionStrip isPrivateMode={isPrivateMode} />
        <FocusTimerPill />

        {/* Dynamic Media Hub: ONLY when mediaTabCount > 0 */}
        <MediaHubToolbarButton
          mediaTabCount={mediaTabCount}
          label={t('media.title')}
          activePopover={activePopover}
          onToggle={() => setActivePopover(activePopover === 'media' ? 'none' : 'media')}
          wrapperClassName="hidden min-[960px]:inline-flex items-center"
        />

        {/* Aether Tunnel: ONLY when active or error */}
        {tunnelActive && (
          <span className="hidden min-[960px]:inline-flex items-center">
            <TunnelStatusButton />
          </span>
        )}

        {/* Downloads Button: ONLY when active or unread */}
        <DownloadsBadgeButton hideWhenIdle className="hidden min-[960px]:inline-flex" />

        {/* Responsive >> Overflow Menu below 960px */}
        <ToolbarOverflowButton
          buttonRef={overflowBtnRef}
          label={moreToolsLabel}
          open={overflowMenuOpen}
          onToggle={() => setOverflowMenuOpen((o) => !o)}
          wrapperClassName="inline-flex min-[960px]:hidden items-center"
        />

        {/* Unified Control Center Pill */}
        <ControlCenterPill anchorSource="toolbar" size="md" labelBreakpoint="xl" />

        {/* Right Sidebar Toggle */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <PanelRight className="w-4 h-4 rtl:rotate-180" strokeWidth={1.75} />
        </NavButton>

        {/* Profile Switcher Avatar (only when multiple profiles exist) */}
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

        {/* Main Browser Menu */}
        <NavButton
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

      {/* Unified Windows Controls when Titlebar is collapsed in Vertical Tabs Mode */}
      {isVerticalLayout && (
        <WindowControls iconColorClassName="text-chrome-secondary" />
      )}

      {/* Responsive Overflow Popover below 960px */}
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
            icon={<SlidersHorizontal className="w-4 h-4 text-[var(--aether-tonal-indigo)]" strokeWidth={1.75} />}
            label={t('controlCenter.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setControlCenterAnchorSource(null);
              setActivePopover('control-center');
            }}
          />
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-[var(--aether-tonal-indigo)]" strokeWidth={1.75} />}
            label={t('tunnel.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tunnel');
            }}
          />
          <OverflowItem
            icon={<Leaf className="w-4 h-4 text-[var(--aether-tonal-teal)]" strokeWidth={1.75} />}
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
          {mediaTabCount > 0 && (
            <OverflowItem
              icon={<Headphones className="w-4 h-4 text-[var(--aether-tonal-teal)]" strokeWidth={1.75} />}
              label={`${t('media.title')} (${mediaTabCount})`}
              onClick={() => {
                setOverflowMenuOpen(false);
                setActivePopover('media');
              }}
            />
          )}
          <div className="my-1 h-px bg-tonal-surface-high" />
          <OverflowItem
            icon={<Bot className="w-4 h-4 text-[var(--aether-tonal-indigo)]" strokeWidth={1.75} />}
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
                fireAndForgetIpc(api.splitView.disable(), { label: 'Toolbar.splitDisable' });
              } else {
                fireAndForgetIpc(api.splitView.enable(activeTab?.id), {
                  label: 'Toolbar.splitEnable',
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

      {/* Hairline 2px Accent Loading Bar (GPU-friendly transform animation) */}
      <ToolbarLoadingBar isLoading={activeTab?.isLoading} />
    </div>
  );
});

Toolbar.displayName = 'Toolbar';
