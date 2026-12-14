import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Camera,
  ChevronsRight,
  Columns2,
  Download,
  GlobeLock,
  Headphones,
  Leaf,
  MoreHorizontal,
  PanelLeft,
  PanelRight,
  SlidersHorizontal,
  Sparkles,
} from 'lucide-react';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
} from '../store/useBrowserStore';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
import { StudioLayoutButton } from './StudioLayoutButton';
import { NavigationCluster } from './chrome/NavigationCluster';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DownloadsBadgeButton,
  EcoStatusButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { WindowControls } from './chrome/WindowControls';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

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
  const { t } = useI18n();
  const moreToolsLabel = t('toolbar.moreTools');

  const isVerticalLayout = settings.tabLayout === 'vertical';
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';

  const mediaTabCount = useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused).length,
    [tabs]
  );

  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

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
    return registerDismissHandler(() => setOverflowMenuOpen(false));
  }, [registerDismissHandler]);

  const handleUnifiedBarMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!isVerticalLayout || e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, a, form, .app-no-drag')) return;

    if (e.detail === 2) {
      e.preventDefault();
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      void api.window.toggleMaximize();
      return;
    }

    const startX = e.clientX;
    const startY = e.clientY;
    dragCleanupRef.current?.();

    const cleanup = () => {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', cleanup);
      window.removeEventListener('blur', cleanup);
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onMouseMove = (ev: MouseEvent) => {
      if ((ev.buttons & 1) !== 1) {
        cleanup();
        return;
      }
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
        cleanup();
        startWindowDrag();
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', cleanup);
    window.addEventListener('blur', cleanup);
  };

  return (
    <div
      onMouseDown={handleUnifiedBarMouseDown}
      className={`aether-toolbar relative flex items-center min-w-0 shrink-0 select-none gap-1.5 sm:gap-2 overflow-hidden ${
        isVerticalLayout
          ? `app-drag h-[42px] ${ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass border-b border-chrome'} pl-2.5 pr-0`
          : `h-[44px] ${ecoReducedMotion ? 'bg-chrome-surface' : 'aether-glass border-b border-chrome'} px-2 sm:px-3`
      }`}
    >
      {/* Left Navigation Ghost Cluster */}
      <NavigationCluster>
        <NavButton
          label={
            isVerticalLayout
              ? t('toolbar.horizontalTabs')
              : t('toolbar.verticalTabs')
          }
          active={isVerticalLayout}
          ariaPressed={isVerticalLayout}
          onClick={() =>
            api.settings.update({
              tabLayout: isVerticalLayout ? 'horizontal' : 'vertical',
              chromeStyle: isVerticalLayout ? 'island' : 'spatial',
            })
          }
        >
          <PanelLeft className="w-4 h-4" />
        </NavButton>
        {isVerticalLayout && isPrivateMode && (
          <PrivateModeBadge className="ml-0.5" />
        )}
      </NavigationCluster>

      {/* Centered Omnibox */}
      <div className="flex-1 min-w-0">
        <Omnibox />
      </div>

      {/* Curated Right Utility Cluster */}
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

        {/* Aether Tunnel */}
        <span className="hidden min-[960px]:inline-flex items-center">
          <TunnelStatusButton />
        </span>

        {/* Eco & Resource Limiter */}
        <span className="hidden min-[960px]:inline-flex items-center">
          <EcoStatusButton />
        </span>

        {/* Downloads Button with Progress Ring */}
        <span className="hidden min-[960px]:inline-flex items-center">
          <DownloadsBadgeButton />
        </span>

        {/* Responsive >> Overflow Menu below 960px */}
        <span className="inline-flex min-[960px]:hidden items-center">
          <button
            ref={overflowBtnRef}
            type="button"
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

        {/* Subtle divider between status/utility cluster and chrome controls */}
        <span
          aria-hidden="true"
          className="hidden min-[960px]:block w-px h-4 bg-[var(--aether-border-strong)] mx-0.5 shrink-0 opacity-70"
        />

        {/* Quick Split View Toggle */}
        <span className="hidden min-[960px]:inline-flex items-center">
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
          className={`inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full border text-[11px] font-semibold shrink-0 transition-colors ${
            activePopover === 'control-center'
              ? 'bg-accent-soft border-accent text-accent'
              : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
          }`}
        >
          <span
            aria-hidden="true"
            className={`w-1.5 h-1.5 rounded-full ${
              settings.shield.enabled ? 'bg-[var(--aether-success-fg)]' : 'bg-[var(--aether-warning-fg)]'
            }`}
          />
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span className="hidden xl:inline">{t('controlCenter.title')}</span>
        </button>

        {/* Studio Layout Switcher */}
        <StudioLayoutButton />

        {/* Right Sidebar Toggle */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          ariaExpanded={sidebarPanel !== 'none'}
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <PanelRight className="w-4 h-4" />
        </NavButton>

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
        <WindowControls buttonClassName="w-11 h-full" iconColorClassName="text-chrome-muted" />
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
        <div className="py-1.5 text-[12px] text-chrome">
          <OverflowItem
            icon={<SlidersHorizontal className="w-4 h-4 text-accent" />}
            label={t('controlCenter.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setControlCenterAnchorSource(null);
              setActivePopover('control-center');
            }}
          />
          <OverflowItem
            icon={<GlobeLock className="w-4 h-4 text-accent" />}
            label={t('tunnel.title')}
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
        </div>
      </AnchoredPopover>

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
