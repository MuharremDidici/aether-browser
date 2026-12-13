import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Camera,
  ChevronsRight,
  Clock,
  Columns2,
  Copy,
  Download,
  Globe,
  GlobeLock,
  Headphones,
  Leaf,
  Minus,
  MoreHorizontal,
  PanelLeft,
  PanelRight,
  RotateCw,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Square,
  X,
} from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useWindowState,
} from '../store/useBrowserStore';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
import { StudioLayoutButton } from './StudioLayoutButton';
import {
  DownloadsBadgeButton,
  EcoStatusButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { isSafeChromeImageSrc } from '../utils/format';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

export const Toolbar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, activeTab, activeTabId, activeWorkspace, activeWorkspaceId, splitView } = useTabsCore();
  const { windowState } = useWindowState();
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

  // Back / Forward long-press & right-click history dropdown
  const [navHistoryMenu, setNavHistoryMenu] = useState<'back' | 'forward' | null>(null);
  const [navHistoryItems, setNavHistoryItems] = useState<HistoryEntry[]>([]);
  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const backBtnRef = useRef<HTMLButtonElement>(null);
  const forwardBtnRef = useRef<HTMLButtonElement>(null);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const longPressTimerRef = useRef<number | null>(null);
  const longPressTriggeredRef = useRef(false);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  const clearLongPress = useCallback(() => {
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    return () => {
      clearLongPress();
      dragCleanupRef.current?.();
    };
  }, [clearLongPress]);

  useEffect(() => {
    if (!overflowMenuOpen) return;
    const onResize = () => {
      if (window.innerWidth >= 920) {
        setOverflowMenuOpen(false);
      }
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [overflowMenuOpen]);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      setNavHistoryMenu(null);
      setOverflowMenuOpen(false);
    });
  }, [registerDismissHandler]);

  const openNavHistoryMenu = useCallback(
    async (dir: 'back' | 'forward') => {
      setNavHistoryMenu(dir);
      try {
        let items: HistoryEntry[] = [];
        if (activeTabId && api.tabs.getNavHistory) {
          items = await api.tabs.getNavHistory(activeTabId, dir);
        }
        if (items.length === 0) {
          const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
          items = await api.history.query('', 12, wsFilter);
        }
        setNavHistoryItems(items);
      } catch {
        setNavHistoryItems([]);
      }
    },
    [api, activeTabId, activeWorkspace?.strictIsolation, activeWorkspaceId]
  );

  const startLongPress = (dir: 'back' | 'forward', disabled: boolean) => {
    if (disabled) return;
    clearLongPress();
    longPressTriggeredRef.current = false;
    longPressTimerRef.current = window.setTimeout(() => {
      longPressTimerRef.current = null;
      longPressTriggeredRef.current = true;
      void openNavHistoryMenu(dir);
    }, 450);
  };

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
      className={`aether-toolbar relative flex items-center shrink-0 select-none gap-1.5 sm:gap-2 ${
        isVerticalLayout
          ? `app-drag h-[42px] ${ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass border-b border-chrome'} pl-2.5 pr-0`
          : `h-[44px] ${ecoReducedMotion ? 'bg-chrome-surface' : 'aether-glass border-b border-chrome'} px-2 sm:px-3`
      }`}
    >
      {/* Left Navigation Ghost Cluster */}
      <div className="app-no-drag flex items-center gap-0.5 shrink-0">
        <NavButton
          buttonRef={backBtnRef}
          label={t('toolbar.back')}
          disabled={!activeTab?.canGoBack}
          onPointerDown={(e) => {
            if (e.button === 0) startLongPress('back', !activeTab?.canGoBack);
          }}
          onPointerUp={clearLongPress}
          onPointerLeave={clearLongPress}
          onPointerCancel={clearLongPress}
          onContextMenu={(e) => {
            if (!activeTab?.canGoBack) return;
            e.preventDefault();
            void openNavHistoryMenu('back');
          }}
          onClick={() => {
            if (longPressTriggeredRef.current) {
              longPressTriggeredRef.current = false;
              return;
            }
            if (activeTabId) void api.tabs.goBack(activeTabId);
          }}
        >
          <ArrowLeft className="w-4 h-4" />
        </NavButton>
        <NavButton
          buttonRef={forwardBtnRef}
          label={t('toolbar.forward')}
          disabled={!activeTab?.canGoForward}
          onPointerDown={(e) => {
            if (e.button === 0) startLongPress('forward', !activeTab?.canGoForward);
          }}
          onPointerUp={clearLongPress}
          onPointerLeave={clearLongPress}
          onPointerCancel={clearLongPress}
          onContextMenu={(e) => {
            if (!activeTab?.canGoForward) return;
            e.preventDefault();
            void openNavHistoryMenu('forward');
          }}
          onClick={() => {
            if (longPressTriggeredRef.current) {
              longPressTriggeredRef.current = false;
              return;
            }
            if (activeTabId) void api.tabs.goForward(activeTabId);
          }}
        >
          <ArrowRight className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
          onClick={(e) => {
            if (!activeTabId) return;
            if (activeTab?.isLoading) api.tabs.stop(activeTabId);
            else api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
          }}
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onAuxClick={(e) => {
            if (e.button === 1 && activeTabId) {
              e.preventDefault();
              void api.tabs.duplicate(activeTabId);
            }
          }}
        >
          {activeTab?.isLoading ? (
            <X className="w-4 h-4" />
          ) : (
            <RotateCw className="w-3.5 h-3.5" />
          )}
        </NavButton>
        <NavButton
          label={
            isVerticalLayout
              ? t('toolbar.horizontalTabs')
              : t('toolbar.verticalTabs')
          }
          active={isVerticalLayout}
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
          <span className="hidden sm:inline-flex items-center gap-1 h-5 px-2 ml-0.5 rounded-full bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border border-violet-500/40 text-[10px] font-semibold shrink-0">
            <Shield className="w-3 h-3" />
            {t('tabs.privateBadge')}
          </span>
        )}
      </div>

      {/* Centered Omnibox */}
      <div className="flex-1 min-w-0">
        <Omnibox />
      </div>

      {/* Curated Right Utility Cluster */}
      <div className="app-no-drag flex items-center gap-0.5 sm:gap-1 shrink-0">
        <FocusTimerPill />

        {/* Dynamic Media Hub: ONLY when mediaTabCount > 0 */}
        {mediaTabCount > 0 && (
          <span className="hidden min-[920px]:inline-flex items-center">
            <button
              type="button"
              aria-label={t('media.title')}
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

        {/* Aether Tunnel (compact icon+dot when off) */}
        <span className="hidden min-[920px]:inline-flex items-center">
          <TunnelStatusButton />
        </span>

        {/* Eco & Resource Limiter */}
        <span className="hidden min-[920px]:inline-flex items-center">
          <EcoStatusButton />
        </span>

        {/* Downloads Button with Progress Ring */}
        <span className="hidden min-[920px]:inline-flex items-center">
          <DownloadsBadgeButton />
        </span>

        {/* Responsive >> Overflow Menu below 920px */}
        <span className="inline-flex min-[920px]:hidden items-center">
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
          className="hidden min-[920px]:block w-px h-4 bg-[var(--aether-border-strong)] mx-0.5 shrink-0 opacity-70"
        />

        {/* Quick Split View Toggle */}
        <span className="hidden min-[920px]:inline-flex items-center">
          <NavButton
            label={splitView.enabled ? t('split.exit') : t('toolbar.splitView')}
            active={splitView.enabled}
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

        {/* Right Sidebar Toggle: 1 click closes ANY open sidebar panel */}
        <NavButton
          label={t('toolbar.sidebar')}
          active={sidebarPanel !== 'none'}
          onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
        >
          <PanelRight className="w-4 h-4" />
        </NavButton>

        {/* Main Browser Menu */}
        <NavButton
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Unified Windows Controls when Titlebar is collapsed in Vertical Tabs Mode */}
      {isVerticalLayout && (
        <div className="app-no-drag flex items-center h-full shrink-0 ml-0.5">
          <button
            type="button"
            aria-label={t('titlebar.minimize')}
            title={t('titlebar.minimize')}
            onClick={() => api.window.minimize()}
            className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            data-aether-max-button="true"
            aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
            title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
            onClick={() => api.window.toggleMaximize()}
            className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
          >
            {windowState.isMaximized ? (
              <Copy className="w-3 h-3" />
            ) : (
              <Square className="w-3 h-3" />
            )}
          </button>
          <button
            type="button"
            aria-label={t('common.close')}
            title={t('common.close')}
            onClick={() => api.window.close()}
            className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-white hover:bg-rose-600 transition-colors"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}

      {/* Back / Forward Long-Press & Right-Click History Dropdown */}
      <AnchoredPopover
        isOpen={navHistoryMenu !== null}
        onClose={() => setNavHistoryMenu(null)}
        anchorRef={navHistoryMenu === 'forward' ? forwardBtnRef : backBtnRef}
        align="start"
        widthClassName="w-72 max-w-[calc(100vw-16px)]"
        ariaLabel={t('history.title')}
        title={t('history.title')}
        icon={<Clock className="w-3.5 h-3.5 text-accent" />}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          {navHistoryItems.length === 0 ? (
            <div className="px-3 py-3 text-chrome-muted text-[11px]">{t('history.empty')}</div>
          ) : (
            navHistoryItems.map((entry) => (
              <button
                key={entry.id}
                type="button"
                onClick={(e) => {
                  setNavHistoryMenu(null);
                  if (e.ctrlKey || e.metaKey) {
                    void api.tabs.create({ url: entry.url, activate: false });
                  } else if (activeTabId) {
                    void api.tabs.navigate(activeTabId, entry.url);
                  } else {
                    void api.tabs.create({ url: entry.url, activate: true });
                  }
                }}
                onMouseDown={(e) => {
                  if (e.button === 1) e.preventDefault();
                }}
                onAuxClick={(e) => {
                  if (e.button === 1) {
                    e.preventDefault();
                    setNavHistoryMenu(null);
                    void api.tabs.create({ url: entry.url, activate: false });
                  }
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
              >
                {isSafeChromeImageSrc(entry.favicon) ? (
                  <img
                    src={entry.favicon}
                    alt=""
                    className="w-3.5 h-3.5 rounded-sm shrink-0 object-contain"
                    onError={(e) => {
                      e.currentTarget.style.display = 'none';
                    }}
                  />
                ) : (
                  <Globe className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                )}
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium">{entry.title || entry.url}</div>
                  <div className="truncate text-[10px] text-chrome-muted">{entry.url}</div>
                </div>
              </button>
            ))
          )}
        </div>
      </AnchoredPopover>

      {/* Responsive Overflow Popover below 920px */}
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
