import React, { Suspense, lazy, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Bot,
  Camera,
  ChevronDown,
  ChevronsRight,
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
  useActiveTab,
  useApi,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarState,
  useTabsList,
  useTunnel,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  getContrastTextColor,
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
  renderProfileAvatar,
  renderWorkspaceIcon,
  ToolbarExtensionStrip,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { WindowControls } from './chrome/WindowControls';

const LazyProfileSwitcherPopover = lazy(() =>
  import('./popovers/ProfileSwitcherPopover').then((m) => ({
    default: m.ProfileSwitcherPopover,
  }))
);

export const UnifiedIslandBar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, workspaces, activeWorkspace, activeWorkspaceId, splitView } = useTabsList();
  const { activeTab } = useActiveTab();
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

  const mediaTabCount = useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused).length,
    [tabs]
  );

  useEffect(() => {
    if (!overflowMenuOpen) return;
    const onResize = () => {
      if (window.innerWidth >= 1080) {
        setOverflowMenuOpen(false);
      }
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [overflowMenuOpen]);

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
    : '#2563eb';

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
      void api.workspaces.switch(next.id);
    }
  };

  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
  });

  const moreToolsLabel = t('toolbar.moreTools');
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';
  const avatarBg = activeProfile?.avatarColor || '#2563eb';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`aether-island-bar relative app-drag flex items-center min-w-0 ps-2 pe-0 select-none shrink-0 gap-1.5 overflow-x-clip overflow-y-visible ${
        isEcoSurface
          ? 'bg-[var(--aether-tonal-surface-low)] border-b border-[var(--aether-tonal-surface-high)]'
          : 'aether-glass border-b border-[var(--aether-tonal-surface-high)]'
      } ${settings.compactMode ? 'h-[38px]' : 'h-[44px]'}`}
    >
      <NavigationCluster />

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
        className={`app-no-drag relative flex items-center gap-1.5 h-7 px-2.5 rounded-ae-lg text-caption font-medium shrink-0 transition-[background-color,color,transform] active:scale-[0.97] focus-visible:outline-none focus-visible:outline-offset-[-2px] focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
          activePopover === 'workspace'
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest'
            : 'bg-tonal-tile text-chrome shadow-ae-rest hover:bg-[var(--aether-tonal-surface-high)]'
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
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {isPrivateMode && <PrivateModeBadge className="relative" />}

      {/* Steady-Width Address Capsule (calibrated for 1280–1366px Island tab headroom) */}
      <div className="w-[clamp(160px,21vw,320px)] min-w-0 shrink">
        <Omnibox compactIsland />
      </div>

      {/* Floating Capsule Tab Strip */}
      <HorizontalTabStrip capsule />

      {/* Decluttered Right Utility Cluster (<= 4 resting buttons + conditional active pills) */}
      <div className="relative flex items-center gap-1 shrink-0">
        <ToolbarExtensionStrip isPrivateMode={isPrivateMode} />
        <FocusTimerPill />
        {mediaTabCount > 0 && (
          <span className="hidden min-[1080px]:inline-flex items-center">
            <button
              type="button"
              aria-label={t('media.title')}
              aria-expanded={activePopover === 'media'}
              title={t('media.title')}
              onClick={() =>
                setActivePopover(activePopover === 'media' ? 'none' : 'media')
              }
              className={`btn-ghost relative w-8 h-8 rounded-ae-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                activePopover === 'media'
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'text-[var(--aether-tonal-teal)]'
              }`}
            >
              <Headphones className="w-4 h-4" />
              <span className="absolute -top-0.5 -end-0.5 min-w-[16px] h-[16px] px-1 rounded-full bg-[var(--aether-tonal-teal)] text-micro font-mono font-bold text-[var(--aether-tonal-on-teal)] flex items-center justify-center tabular-nums">
                {mediaTabCount}
              </span>
            </button>
          </span>
        )}
        {tunnelActive && (
          <span className="hidden min-[1080px]:inline-flex items-center">
            <TunnelStatusButton compactLabelBreakpoint="2xl" />
          </span>
        )}
        <DownloadsBadgeButton hideWhenIdle className="hidden min-[1080px]:inline-flex" />

        <span className="inline-flex min-[1080px]:hidden items-center">
          <button
            ref={overflowBtnRef}
            type="button"
            aria-label={moreToolsLabel}
            aria-expanded={overflowMenuOpen}
            title={moreToolsLabel}
            onClick={() => setOverflowMenuOpen((o) => !o)}
            className={`btn-ghost w-8 h-8 rounded-ae-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
              overflowMenuOpen ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''
            }`}
          >
            <ChevronsRight className="w-4 h-4 rtl:rotate-180" />
          </button>
        </span>

        <ControlCenterPill anchorSource="island" size="md" labelBreakpoint="2xl" />

        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          className="hidden min-[1080px]:inline-flex"
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <PanelRight className="w-4 h-4 rtl:rotate-180" />
        </NavButton>

        {hasMultipleProfiles && (
          <button
            ref={profileBtnRef}
            type="button"
            data-popover-trigger="profiles"
            aria-label={t('profiles.title')}
            aria-expanded={profileMenuOpen}
            title={
              activeProfile ? `${activeProfile.name} · ${t('profiles.title')}` : t('profiles.title')
            }
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('none');
              setProfileMenuOpen((v) => !v);
            }}
            className={`app-no-drag w-7 h-7 rounded-full border border-chrome flex items-center justify-center text-micro font-semibold shrink-0 transition-[border-color,transform] active:scale-[0.96] ${
              profileMenuOpen
                ? 'border-accent ring-2 ring-[var(--aether-accent-ring)]'
                : 'hover:border-chrome-strong'
            }`}
            style={{
              backgroundColor: avatarBg,
              color: getContrastTextColor(avatarBg),
            }}
          >
            {renderProfileAvatar(activeProfile)}
          </button>
        )}

        <NavButton
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          ariaExpanded={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" />
        </NavButton>
      </div>

      <WindowControls />

      {/* Responsive Overflow Popover below 1080px */}
      <AnchoredPopover
        isOpen={overflowMenuOpen}
        onClose={() => setOverflowMenuOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={moreToolsLabel}
      >
        <div className="p-1.5 space-y-0.5 text-caption text-chrome">
          <OverflowItem
            icon={<Search className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />}
            label={t('tabs.searchTabs')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tab-search');
            }}
          />
          {mediaTabCount > 0 && (
            <OverflowItem
              icon={<Headphones className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
              label={`${t('media.title')} (${mediaTabCount})`}
              onClick={() => {
                setOverflowMenuOpen(false);
                setActivePopover('media');
              }}
            />
          )}
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />}
            label={`${t('tunnel.title')}${tunnelStatus.mode !== 'off' ? ` (${tunnelStatus.mode})` : ''}`}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tunnel');
            }}
          />
          <OverflowItem
            icon={<Leaf className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
            label={t('eco.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('eco');
            }}
          />
          <OverflowItem
            icon={<Download className="w-4 h-4" />}
            label={t('toolbar.downloads')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('downloads');
            }}
          />
          <div className="my-1 h-px bg-[var(--aether-tonal-surface-high)]" />
          <OverflowItem
            icon={<Bot className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />}
            label={t('ai.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              toggleSidebarPanel('ai');
            }}
          />
          <OverflowItem
            icon={<Columns2 className="w-4 h-4" />}
            label={splitViewShowing ? t('split.exit') : t('toolbar.splitView')}
            onClick={() => {
              setOverflowMenuOpen(false);
              if (splitViewShowing) {
                void api.splitView.disable();
              } else {
                void api.splitView.enable(activeTab?.id);
              }
            }}
          />
          <OverflowItem
            icon={<Camera className="w-4 h-4" />}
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

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 inset-x-0 h-[2px] bg-transparent overflow-hidden">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

UnifiedIslandBar.displayName = 'UnifiedIslandBar';
