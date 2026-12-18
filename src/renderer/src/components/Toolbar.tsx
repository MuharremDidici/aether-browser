import React, { Suspense, lazy, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Bot,
  Camera,
  ChevronsRight,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Leaf,
  MoreHorizontal,
  PanelRight,
  SlidersHorizontal,
} from 'lucide-react';
import { isSplitViewShowing } from '@shared/splitView';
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
import { getContrastTextColor, shouldReduceMotionForEco } from '../utils/theme';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
import { NavigationCluster } from './chrome/NavigationCluster';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  getControlCenterDotClass,
  NavButton,
  OverflowItem,
  renderProfileAvatar,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { WindowControls } from './chrome/WindowControls';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

const LazyProfileSwitcherPopover = lazy(() =>
  import('./popovers/ProfileSwitcherPopover').then((m) => ({
    default: m.ProfileSwitcherPopover,
  }))
);

export const Toolbar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, activeTab, activeWorkspace, splitView } = useTabsCore();
  const {
    sidebarPanel,
    setSidebarPanel,
    toggleSidebarPanel,
    activePopover,
    setActivePopover,
    registerDismissHandler,
  } = useOverlayCore();
  const { tunnelStatus } = useTunnel();
  const { t } = useI18n();
  const profilesCtx = useContext(ProfilesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const hasMultipleProfiles = (profilesCtx?.profiles.length ?? 0) > 1;
  const moreToolsLabel = t('toolbar.moreTools');

  const isVerticalLayout = settings.tabLayout === 'vertical';
  const splitViewShowing = isSplitViewShowing(splitView, activeTab?.id ?? null);
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isEcoSurface = shouldReduceMotionForEco(settings.eco?.mode);
  const tunnelActive = tunnelStatus.mode !== 'off' || tunnelStatus.state === 'error';
  const controlDotClass = getControlCenterDotClass(
    settings.shield.enabled,
    tunnelStatus.mode,
    tunnelStatus.state,
    settings.eco?.mode,
    isEcoSurface
  );

  const mediaTabCount = useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused).length,
    [tabs]
  );

  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const profileBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!overflowMenuOpen) return;
    const onResize = () => {
      if (window.innerWidth >= 960) {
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

  const handleUnifiedBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    disabled: !isVerticalLayout,
  });

  const avatarBg = activeProfile?.avatarColor || '#2563eb';

  return (
    <div
      onMouseDown={handleUnifiedBarMouseDown}
      className={`aether-toolbar relative flex items-center min-w-0 shrink-0 select-none gap-1.5 sm:gap-2 overflow-hidden ${
        isVerticalLayout
          ? `app-drag h-[42px] ${isEcoSurface ? 'bg-[var(--aether-tonal-surface-low)]' : 'aether-glass'} border-b border-[var(--aether-tonal-surface-high)] pl-2.5 pr-0`
          : `h-[44px] ${isEcoSurface ? 'bg-[var(--aether-tonal-surface-low)]' : 'aether-glass'} border-b border-[var(--aether-tonal-surface-high)] px-2 sm:px-3`
      }`}
    >
      {/* Left Navigation Ghost Cluster */}
      <NavigationCluster>
        {isVerticalLayout && isPrivateMode && (
          <PrivateModeBadge className="ml-0.5" />
        )}
      </NavigationCluster>

      {/* Centered Omnibox */}
      <div className="flex-1 min-w-0">
        <Omnibox />
      </div>

      {/* Decluttered Right Utility Cluster (<= 4 resting buttons + conditional active pills) */}
      <div className="app-no-drag flex items-center gap-0.5 sm:gap-1 shrink-0">
        <FocusTimerPill />

        {/* Dynamic Media Hub: ONLY when mediaTabCount > 0 */}
        {mediaTabCount > 0 && (
          <span className="hidden min-[960px]:inline-flex items-center">
            <button
              type="button"
              aria-label={t('media.title')}
              aria-expanded={activePopover === 'media'}
              title={t('media.title')}
              onClick={() =>
                setActivePopover(activePopover === 'media' ? 'none' : 'media')
              }
              className={`btn-ghost relative w-8 h-8 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                activePopover === 'media'
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'text-[var(--aether-tonal-teal)]'
              }`}
            >
              <Headphones className="w-4 h-4" />
              <span className="absolute -top-0.5 -right-0.5 min-w-[16px] h-[16px] px-1 rounded-full bg-[var(--aether-tonal-teal)] text-[11px] font-mono font-bold text-[var(--aether-tonal-on-indigo)] flex items-center justify-center tabular-nums">
                {mediaTabCount}
              </span>
            </button>
          </span>
        )}

        {/* Aether Tunnel: ONLY when active or error */}
        {tunnelActive && (
          <span className="hidden min-[960px]:inline-flex items-center">
            <TunnelStatusButton />
          </span>
        )}

        {/* Downloads Button: ONLY when active or unread */}
        <DownloadsBadgeButton hideWhenIdle className="hidden min-[960px]:inline-flex" />

        {/* Responsive >> Overflow Menu below 960px */}
        <span className="inline-flex min-[960px]:hidden items-center">
          <button
            ref={overflowBtnRef}
            type="button"
            aria-label={moreToolsLabel}
            aria-expanded={overflowMenuOpen}
            title={moreToolsLabel}
            onClick={() => setOverflowMenuOpen((o) => !o)}
            className={`btn-ghost w-8 h-8 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
              overflowMenuOpen ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''
            }`}
          >
            <ChevronsRight className="w-4 h-4" />
          </button>
        </span>

        {/* Unified Control Center Pill */}
        <button
          type="button"
          data-control-center-anchor="toolbar"
          aria-label={t('controlCenter.title')}
          aria-expanded={activePopover === 'control-center'}
          title={t('controlCenter.title')}
          onClick={() => {
            if (activePopover !== 'control-center') setControlCenterAnchorSource('toolbar');
            setActivePopover(activePopover === 'control-center' ? 'none' : 'control-center');
          }}
          className={`inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full text-[11px] font-semibold shrink-0 transition-colors ${
            activePopover === 'control-center'
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-[var(--aether-shadow-rest)]'
              : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary shadow-[var(--aether-shadow-rest)] hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          <span
            aria-hidden="true"
            className={`w-1.5 h-1.5 rounded-full shrink-0 ${controlDotClass}`}
          />
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span className="hidden xl:inline">{t('controlCenter.title')}</span>
        </button>

        {/* Right Sidebar Toggle */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <PanelRight className="w-4 h-4" />
        </NavButton>

        {/* Profile Switcher Avatar (only when multiple profiles exist) */}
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
            className={`app-no-drag w-7 h-7 rounded-full border border-chrome flex items-center justify-center text-[11px] font-semibold shrink-0 transition-[border-color,transform] active:scale-[0.96] ${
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

        {/* Main Browser Menu */}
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

      {/* Unified Windows Controls when Titlebar is collapsed in Vertical Tabs Mode */}
      {isVerticalLayout && (
        <WindowControls iconColorClassName="text-chrome-muted" />
      )}

      {/* Responsive Overflow Popover below 960px */}
      <AnchoredPopover
        isOpen={overflowMenuOpen}
        onClose={() => setOverflowMenuOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={moreToolsLabel}
      >
        <div className="p-1.5 space-y-0.5 text-[12px] text-chrome">
          <OverflowItem
            icon={<SlidersHorizontal className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />}
            label={t('controlCenter.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setControlCenterAnchorSource(null);
              setActivePopover('control-center');
            }}
          />
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />}
            label={t('tunnel.title')}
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
              if (splitViewShowing) void api.splitView.disable();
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
      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden z-20">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </div>
  );
});

Toolbar.displayName = 'Toolbar';
