import React, { useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Camera,
  ChevronDown,
  ChevronsRight,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Layers,
  Leaf,
  Moon,
  MoreHorizontal,
  PanelLeft,
  Search,
  SlidersHorizontal,
  Sparkles,
  Sun,
} from 'lucide-react';
import {
  ProfilesContext,
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useTunnel,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  getContrastTextColor,
  getGroupColorHex,
  normalizeHexColor,
  resolveThemePolarity,
} from '../utils/theme';
import { AnchoredPopover } from './AnchoredPopover';
import { ProfileSwitcherPopover } from './popovers/ProfileSwitcherPopover';
import { Omnibox } from './Omnibox';
import { getLocalizedWorkspaceName } from './TabItem';
import { HorizontalTabStrip } from './chrome/HorizontalTabStrip';
import { NavigationCluster } from './chrome/NavigationCluster';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DownloadsBadgeButton,
  EcoStatusButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
  renderWorkspaceIcon,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { WindowControls } from './chrome/WindowControls';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

export const UnifiedIslandBar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const {
    tabs,
    activeTab,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
  } = useTabsCore();
  const {
    sidebarPanel,
    setSidebarPanel,
    toggleSidebarPanel,
    activePopover,
    setActivePopover,
    registerDismissHandler,
    glassDrawerOpen,
    setGlassDrawerOpen,
  } = useOverlayCore();
  const { tunnelStatus } = useTunnel();
  const profilesCtx = useContext(ProfilesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const { t } = useI18n();

  const isEcoSurface = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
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
    : '#6366f1';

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
  const isDarkTheme = resolveThemePolarity(settings.theme) === 'dark';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`aether-island-bar relative app-drag flex items-center min-w-0 pl-2 pr-0 select-none shrink-0 gap-1.5 overflow-hidden ${
        isEcoSurface ? 'bg-chrome-bg' : 'aether-glass border-b border-chrome'
      } ${settings.compactMode ? 'h-[44px]' : 'h-[50px]'}`}
    >
      <NavigationCluster />

      <button
        type="button"
        aria-label={t('controlCenter.glassDrawer')}
        aria-expanded={Boolean(glassDrawerOpen)}
        aria-pressed={Boolean(glassDrawerOpen)}
        title={t('controlCenter.glassDrawer')}
        onClick={() => setGlassDrawerOpen?.(!glassDrawerOpen)}
        className={`app-no-drag relative z-10 hidden min-[1080px]:inline-flex items-center gap-1.5 h-8 px-2.5 rounded-xl border text-[11.5px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
          glassDrawerOpen
            ? 'bg-accent-soft border-accent text-accent surface-specular'
            : 'bg-chrome-surface/80 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong hover:bg-chrome-elevated'
        }`}
      >
        <Layers className="w-3.5 h-3.5 shrink-0" />
        <span className="hidden 2xl:inline">{t('controlCenter.glassDrawer')}</span>
      </button>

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
        className={`app-no-drag relative z-10 flex items-center gap-1.5 h-8 px-2.5 rounded-xl border text-[12px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
          activePopover === 'workspace'
            ? 'bg-accent-soft border-accent text-accent surface-specular'
            : 'bg-chrome-surface/80 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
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

      {isPrivateMode && <PrivateModeBadge className="relative z-10" />}

      {/* Morphing Smart Address Capsule */}
      <div className="flex-1 min-w-[180px] sm:min-w-[200px] max-w-[320px] xl:max-w-[360px] 2xl:max-w-[440px]">
        <Omnibox compactIsland />
      </div>

      {/* Floating Capsule Tab Strip */}
      <HorizontalTabStrip capsule />

      {/* Decluttered Right Utility Cluster (<= 4 primary buttons below 2xl) */}
      <div className="relative z-10 flex items-center gap-1 shrink-0">
        <FocusTimerPill />
        <button
          type="button"
          data-tab-search-trigger="true"
          aria-label={t('tabs.searchTabs')}
          aria-expanded={activePopover === 'tab-search'}
          title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
          onClick={() =>
            setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
          }
          className={`hidden 2xl:inline-flex btn-ghost w-8 h-8 shrink-0 ${
            activePopover === 'tab-search'
              ? 'bg-accent-soft text-accent'
              : 'text-chrome-secondary hover:text-chrome'
          }`}
        >
          <Search className="w-4 h-4" />
        </button>
        {mediaTabCount > 0 && (
          <span className="hidden 2xl:inline-flex items-center">
            <button
              type="button"
              aria-label={t('media.title')}
              aria-expanded={activePopover === 'media'}
              title={t('media.title')}
              onClick={() =>
                setActivePopover(activePopover === 'media' ? 'none' : 'media')
              }
              className={`btn-ghost relative w-8 h-8 shrink-0 ${
                activePopover === 'media'
                  ? 'bg-accent-soft text-accent'
                  : 'text-[var(--aether-success-fg)]'
              }`}
            >
              <Headphones className="w-4 h-4" />
              <span className="absolute -top-0.5 -right-0.5 min-w-[14px] h-[14px] px-0.5 rounded-full bg-[var(--aether-success-fg)] text-[9px] font-bold text-[var(--aether-bg)] flex items-center justify-center tabular-nums">
                {mediaTabCount}
              </span>
            </button>
          </span>
        )}
        <span className="hidden 2xl:inline-flex items-center">
          <TunnelStatusButton compactLabelBreakpoint="2xl" />
        </span>
        <span className="hidden 2xl:inline-flex items-center">
          <EcoStatusButton />
        </span>
        <DownloadsBadgeButton className="hidden min-[1080px]:inline-flex" />

        <span className="hidden 2xl:inline-flex items-center">
          <NavButton
            label={splitView.enabled ? t('split.exit') : t('toolbar.splitView')}
            active={splitView.enabled}
            ariaPressed={splitView.enabled}
            onClick={() => {
              if (splitView.enabled) void api.splitView.disable();
              else void api.splitView.enable();
            }}
          >
            <Columns2 className="w-4 h-4" />
          </NavButton>
        </span>

        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          className="hidden min-[1080px]:inline-flex"
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <Sparkles className="w-4 h-4" />
        </NavButton>

        <span className="inline-flex min-[1080px]:hidden items-center">
          <button
            ref={overflowBtnRef}
            type="button"
            data-tab-search-trigger="true"
            aria-label={moreToolsLabel}
            aria-expanded={overflowMenuOpen}
            title={moreToolsLabel}
            onClick={() => setOverflowMenuOpen((o) => !o)}
            className={`btn-ghost w-8 h-8 shrink-0 ${
              overflowMenuOpen ? 'bg-accent-soft text-accent' : ''
            }`}
          >
            <ChevronsRight className="w-4 h-4" />
          </button>
        </span>

        <button
          type="button"
          data-control-center-anchor="island"
          aria-label={t('controlCenter.title')}
          aria-expanded={activePopover === 'control-center'}
          title={t('controlCenter.title')}
          onClick={() => {
            if (activePopover !== 'control-center') setControlCenterAnchorSource('island');
            setActivePopover(activePopover === 'control-center' ? 'none' : 'control-center');
          }}
          className={`inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full border text-[11px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
            activePopover === 'control-center'
              ? 'bg-accent-soft border-accent text-accent surface-specular'
              : 'bg-chrome-surface/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong hover:bg-chrome-elevated'
          }`}
        >
          <span
            aria-hidden="true"
            className={`w-1.5 h-1.5 rounded-full ${
              settings.shield.enabled ? 'bg-[var(--aether-success-fg)]' : 'bg-[var(--aether-warning-fg)]'
            }`}
          />
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span className="hidden 2xl:inline">{t('controlCenter.title')}</span>
        </button>

        <NavButton
          label={t('controlCenter.switchToVertical')}
          className="hidden 2xl:inline-flex"
          onClick={() =>
            void api.settings.update({
              tabLayout: 'vertical',
              chromeStyle: 'spatial',
            })
          }
        >
          <PanelLeft className="w-4 h-4" />
        </NavButton>

        <NavButton
          label={t('controlCenter.toggleTheme')}
          className="hidden 2xl:inline-flex"
          onClick={() =>
            void api.settings.update({
              theme: isDarkTheme ? 'light' : 'dark',
            })
          }
        >
          {isDarkTheme ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
        </NavButton>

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
          className={`app-no-drag w-7 h-7 rounded-full border flex items-center justify-center text-[13px] font-bold shrink-0 transition-[border-color,transform] active:scale-[0.96] ${
            profileMenuOpen
              ? 'border-accent ring-2 ring-[var(--aether-accent-ring)]'
              : 'border-chrome hover:border-chrome-strong'
          }`}
          style={{
            backgroundColor: activeProfile?.avatarColor || '#6366f1',
            color: getContrastTextColor(activeProfile?.avatarColor || '#6366f1'),
          }}
        >
          {activeProfile?.avatarEmoji || activeProfile?.name?.charAt(0).toUpperCase() || '🌐'}
        </button>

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

      <WindowControls buttonClassName="w-10 h-full" />

      {/* Responsive Overflow Popover below 1080px */}
      <AnchoredPopover
        isOpen={overflowMenuOpen}
        onClose={() => setOverflowMenuOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={moreToolsLabel}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          <OverflowItem
            icon={<Search className="w-4 h-4 text-accent" />}
            label={t('tabs.searchTabs')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tab-search');
            }}
          />
          <OverflowItem
            icon={<Layers className="w-4 h-4 text-accent" />}
            label={t('controlCenter.glassDrawer')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setGlassDrawerOpen?.(!glassDrawerOpen);
            }}
          />
          {mediaTabCount > 0 && (
            <OverflowItem
              icon={<Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={`${t('media.title')} (${mediaTabCount})`}
              onClick={() => {
                setOverflowMenuOpen(false);
                setActivePopover('media');
              }}
            />
          )}
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-accent" />}
            label={`${t('tunnel.title')}${tunnelStatus.mode !== 'off' ? ` (${tunnelStatus.mode})` : ''}`}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tunnel');
            }}
          />
          <OverflowItem
            icon={<Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />}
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
          <div className="my-1 border-t border-chrome" />
          <OverflowItem
            icon={<Sparkles className="w-4 h-4 text-accent" />}
            label={t('ai.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              toggleSidebarPanel('ai');
            }}
          />
          <OverflowItem
            icon={<Columns2 className="w-4 h-4" />}
            label={splitView.enabled ? t('split.exit') : t('toolbar.splitView')}
            onClick={() => {
              setOverflowMenuOpen(false);
              if (splitView.enabled) void api.splitView.disable();
              else void api.splitView.enable();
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
          <OverflowItem
            icon={<PanelLeft className="w-4 h-4" />}
            label={t('controlCenter.switchToVertical')}
            onClick={() => {
              setOverflowMenuOpen(false);
              void api.settings.update({
                tabLayout: 'vertical',
                chromeStyle: 'spatial',
              });
            }}
          />
          <OverflowItem
            icon={isDarkTheme ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            label={t('controlCenter.toggleTheme')}
            onClick={() => {
              setOverflowMenuOpen(false);
              void api.settings.update({
                theme: isDarkTheme ? 'light' : 'dark',
              });
            }}
          />
        </div>
      </AnchoredPopover>

      {profileMenuOpen && profilesCtx && (
        <ProfileSwitcherPopover
          isOpen={profileMenuOpen}
          onClose={() => setProfileMenuOpen(false)}
          anchorRef={profileBtnRef}
        />
      )}

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden z-20">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

UnifiedIslandBar.displayName = 'UnifiedIslandBar';
