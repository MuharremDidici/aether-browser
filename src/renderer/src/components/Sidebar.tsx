import React, { Suspense, lazy, useEffect, useRef, useState } from 'react';
import {
  Activity,
  Bookmark,
  BookMarked,
  Bot,
  ChevronRight,
  Clock,
  Download,
  Gamepad2,
  Globe,
  Headphones,
  KeyRound,
  MessageCircle,
  Pin,
  PinOff,
  Send,
  Settings,
  Sparkles,
  StickyNote,
  X,
} from 'lucide-react';
import type { SidebarApp } from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  type ExtendedSidebarPanel,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';

const BookmarksPage = lazy(() =>
  import('./pages/BookmarksPage').then((m) => ({ default: m.BookmarksPage }))
);
const HistoryPage = lazy(() =>
  import('./pages/HistoryPage').then((m) => ({ default: m.HistoryPage }))
);
const DownloadsPage = lazy(() =>
  import('./pages/DownloadsPage').then((m) => ({ default: m.DownloadsPage }))
);
const PerformancePage = lazy(() =>
  import('./pages/PerformancePage').then((m) => ({ default: m.PerformancePage }))
);
const VaultPage = lazy(() => import('./pages/VaultPage').then((m) => ({ default: m.VaultPage })));
const SettingsPage = lazy(() =>
  import('./pages/SettingsPage').then((m) => ({ default: m.SettingsPage }))
);
const ReadingListPanel = lazy(() =>
  import('./panels/ReadingListPanel').then((m) => ({ default: m.ReadingListPanel }))
);
const QuickNotesPanel = lazy(() =>
  import('./panels/QuickNotesPanel').then((m) => ({ default: m.QuickNotesPanel }))
);
const AiAssistantPanel = lazy(() =>
  import('./panels/AiAssistantPanel').then((m) => ({ default: m.AiAssistantPanel }))
);

const SIDEBAR_WIDTH_KEY = 'aether.sidebarWidth';
const SIDEBAR_RAIL_PINNED_KEY = 'aether.sidebarRailPinned';
const SIDEBAR_RAIL_COLLAPSED_KEY = 'aether.sidebarRailCollapsed';
const DEFAULT_SIDEBAR_WIDTH = 360;
const MIN_SIDEBAR_WIDTH = 280;
const MAX_SIDEBAR_WIDTH = 560;

function loadSidebarWidth(): number {
  try {
    const raw = localStorage.getItem(SIDEBAR_WIDTH_KEY);
    if (!raw) return DEFAULT_SIDEBAR_WIDTH;
    const n = Number(raw);
    if (Number.isFinite(n)) {
      return Math.max(MIN_SIDEBAR_WIDTH, Math.min(MAX_SIDEBAR_WIDTH, Math.round(n)));
    }
  } catch {
    // ignore storage errors
  }
  return DEFAULT_SIDEBAR_WIDTH;
}

function loadBoolPref(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === 'true') return true;
    if (raw === 'false') return false;
  } catch {
    // ignore
  }
  return fallback;
}

function saveBoolPref(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? 'true' : 'false');
  } catch {
    // ignore
  }
}

const SidebarFallback: React.FC = () => (
  <div className="flex items-center justify-center w-full h-full">
    <div className="w-4 h-4 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
  </div>
);

function renderAppIcon(icon: string): React.ReactNode {
  switch (icon) {
    case 'message-circle':
      return <MessageCircle className="w-4 h-4 text-[var(--aether-success-fg)]" />;
    case 'send':
      return <Send className="w-4 h-4 text-[var(--aether-info-fg)]" />;
    case 'headphones':
      return <Headphones className="w-4 h-4 text-accent" />;
    case 'gamepad':
    case 'gamepad-2':
      return <Gamepad2 className="w-4 h-4 text-accent" />;
    case 'sparkles':
      return <Sparkles className="w-4 h-4 text-[var(--aether-success-fg)]" />;
    case 'bot':
      return <Bot className="w-4 h-4 text-[var(--aether-warning-fg)]" />;
    default:
      return <Globe className="w-4 h-4 text-chrome-muted" />;
  }
}

export const Sidebar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel, invalidateCutouts } = useOverlayCore();
  const { tabs, activeTab, activeWorkspaceId, activeWorkspace, openInternalPage } = useTabsCore();
  const { t } = useI18n();

  const [railPinned, setRailPinned] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_PINNED_KEY, true)
  );
  const [railCollapsed, setRailCollapsed] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_COLLAPSED_KEY, false)
  );
  const [panelWidth, setPanelWidth] = useState<number>(() => loadSidebarWidth());
  const sidebarContainerRef = useRef<HTMLDivElement>(null);
  const tablistRef = useRef<HTMLDivElement>(null);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const isResizingRef = useRef(false);

  const enabledApps = (settings.sidebarApps ?? []).filter((a) => a.enabled);
  const showRail = !railCollapsed && (railPinned || enabledApps.length > 0);
  const isPanelOpen = sidebarPanel !== 'none';
  const activeInternalHost = (() => {
    const raw = activeTab?.url ?? '';
    if (!raw.toLowerCase().startsWith('aether://')) return '';
    return (raw.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
  })();

  useEffect(() => {
    return () => {
      resizeCleanupRef.current?.();
    };
  }, []);

  // Keep ToastContainer right offset & WebView2 cutouts synchronized with sidebar dimensions
  useEffect(() => {
    if (typeof document === 'undefined') return;
    const syncSidebarOffset = () => {
      const panelW = isPanelOpen ? Math.min(panelWidth, Math.round(window.innerWidth * 0.85)) : 0;
      const railW = showRail ? 44 : 0;
      document.documentElement.style.setProperty('--aether-sidebar-offset', `${panelW + railW}px`);
    };
    syncSidebarOffset();
    const ro =
      typeof ResizeObserver !== 'undefined' && sidebarContainerRef.current
        ? new ResizeObserver(syncSidebarOffset)
        : null;
    if (ro && sidebarContainerRef.current) {
      ro.observe(sidebarContainerRef.current);
    }
    window.addEventListener('resize', syncSidebarOffset);
    if (!isResizingRef.current) {
      invalidateCutouts?.();
    }
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', syncSidebarOffset);
      document.documentElement.style.setProperty('--aether-sidebar-offset', '0px');
    };
  }, [isPanelOpen, showRail, panelWidth, invalidateCutouts]);

  const toggleRailPin = () => {
    const nextPinned = !railPinned;
    setRailPinned(nextPinned);
    saveBoolPref(SIDEBAR_RAIL_PINNED_KEY, nextPinned);
    if (nextPinned && railCollapsed) {
      setRailCollapsed(false);
      saveBoolPref(SIDEBAR_RAIL_COLLAPSED_KEY, false);
    }
  };

  const collapseRail = () => {
    setRailPinned(false);
    setRailCollapsed(true);
    saveBoolPref(SIDEBAR_RAIL_PINNED_KEY, false);
    saveBoolPref(SIDEBAR_RAIL_COLLAPSED_KEY, true);
  };

  const openSidebarApp = async (app: SidebarApp) => {
    const isCurrentPrivate = Boolean(activeWorkspace?.isPrivate);
    const existing = tabs.find((tab) => {
      if (tab.workspaceId !== activeWorkspaceId) return false;
      if (Boolean(tab.isPrivate) !== isCurrentPrivate) return false;
      try {
        return new URL(tab.url).hostname === new URL(app.url).hostname;
      } catch {
        return tab.url.startsWith(app.url);
      }
    });
    if (existing) {
      await api.tabs.activate(existing.id);
    } else {
      await api.tabs.create({
        url: app.url,
        workspaceId: activeWorkspaceId,
        isPrivate: isCurrentPrivate,
        activate: true,
      });
    }
  };

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !isPanelOpen) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    isResizingRef.current = true;
    const startX = e.clientX;
    const startW = panelWidth;
    const targetEl = e.currentTarget;
    const pointerId = e.pointerId;
    try {
      targetEl.setPointerCapture(pointerId);
    } catch {
      // ignore
    }
    let latestW = startW;
    let rafId: number | null = null;
    const onMove = (ev: PointerEvent) => {
      const next = Math.max(
        MIN_SIDEBAR_WIDTH,
        Math.min(MAX_SIDEBAR_WIDTH, Math.round(startW + (startX - ev.clientX)))
      );
      latestW = next;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(() => {
          rafId = null;
          setPanelWidth(latestW);
        });
      }
    };
    const cleanup = () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      isResizingRef.current = false;
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', onUp, true);
      window.removeEventListener('blur', onUp);
      try {
        if (targetEl.hasPointerCapture?.(pointerId)) {
          targetEl.releasePointerCapture(pointerId);
        }
      } catch {
        // ignore
      }
      if (resizeCleanupRef.current === cleanup) {
        resizeCleanupRef.current = null;
      }
    };
    const onUp = () => {
      cleanup();
      setPanelWidth(latestW);
      try {
        localStorage.setItem(SIDEBAR_WIDTH_KEY, String(latestW));
      } catch {
        // ignore
      }
      invalidateCutouts?.();
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('blur', onUp);
  };

  const panelTabs: {
    id: Exclude<ExtendedSidebarPanel, 'none' | 'shield'>;
    label: string;
    icon: React.ReactNode;
  }[] = [
    { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" /> },
    { id: 'reading-list', label: t('menu.readingList'), icon: <BookMarked className="w-4 h-4" /> },
    { id: 'notes', label: t('menu.quickNotes'), icon: <StickyNote className="w-4 h-4" /> },
  ];

  const framedCanvas = settings.framedCanvas ?? true;

  // 0px width when both expanded panel and Sidebar Apps rail are hidden
  if (!isPanelOpen && !showRail) {
    return null;
  }

  const hasActivePanelTab = panelTabs.some((pt) => pt.id === sidebarPanel);

  return (
    <div ref={sidebarContainerRef} className={`flex h-full shrink-0 ${framedCanvas ? 'gap-2' : ''}`}>
      {/* Expanded Right Panel with Left-Edge Drag Resize */}
      {isPanelOpen && (
        <aside
          aria-label={t('toolbar.sidebar')}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation();
              setSidebarPanel('none');
            }
          }}
          style={{ width: `min(${panelWidth}px, 85vw)` }}
          className={`relative flex flex-col bg-chrome-surface shrink-0 overflow-hidden ${
            framedCanvas ? 'aether-rail-card' : 'border-t border-l border-chrome'
          }`}
        >
          <div
            role="separator"
            tabIndex={0}
            aria-orientation="vertical"
            aria-label={t('split.dragToResize')}
            aria-valuenow={panelWidth}
            aria-valuemin={MIN_SIDEBAR_WIDTH}
            aria-valuemax={MAX_SIDEBAR_WIDTH}
            onKeyDown={(e) => {
              let nextWidth: number | null = null;
              if (e.key === 'ArrowLeft') nextWidth = Math.min(MAX_SIDEBAR_WIDTH, panelWidth + 16);
              else if (e.key === 'ArrowRight') nextWidth = Math.max(MIN_SIDEBAR_WIDTH, panelWidth - 16);
              else if (e.key === 'Home') nextWidth = MIN_SIDEBAR_WIDTH;
              else if (e.key === 'End') nextWidth = MAX_SIDEBAR_WIDTH;
              if (nextWidth === null) return;
              e.preventDefault();
              setPanelWidth(nextWidth);
              try {
                localStorage.setItem(SIDEBAR_WIDTH_KEY, String(nextWidth));
              } catch {
                // ignore
              }
            }}
            onDoubleClick={() => {
              setPanelWidth(DEFAULT_SIDEBAR_WIDTH);
              try {
                localStorage.setItem(SIDEBAR_WIDTH_KEY, String(DEFAULT_SIDEBAR_WIDTH));
              } catch {
                // ignore
              }
            }}
            onPointerDown={handleResizePointerDown}
            className="absolute top-0 bottom-0 left-0 w-[5px] cursor-col-resize z-20 hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/55 transition-colors"
          />

          <div className="flex items-center justify-between px-2 h-10 border-b border-chrome shrink-0">
            <div
              ref={tablistRef}
              role="tablist"
              aria-label={t('toolbar.sidebar')}
              onKeyDown={(e) => {
                if (
                  e.key !== 'ArrowLeft' &&
                  e.key !== 'ArrowRight' &&
                  e.key !== 'Home' &&
                  e.key !== 'End'
                ) {
                  return;
                }
                const list = tablistRef.current;
                if (!list) return;
                const tabEls = Array.from(list.querySelectorAll<HTMLElement>('[role="tab"]'));
                if (tabEls.length === 0) return;
                const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
                const idx = current ? tabEls.indexOf(current) : -1;
                if (idx === -1) return;
                e.preventDefault();
                let nextIdx = idx;
                if (e.key === 'ArrowRight') nextIdx = (idx + 1) % tabEls.length;
                else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + tabEls.length) % tabEls.length;
                else if (e.key === 'Home') nextIdx = 0;
                else if (e.key === 'End') nextIdx = tabEls.length - 1;
                tabEls[nextIdx]?.focus();
              }}
              className="flex items-center gap-0.5 overflow-x-auto no-scrollbar"
            >
              {panelTabs.map((pt, idx) => (
                <button
                  key={pt.id}
                  id={`aether-sidebar-tab-${pt.id}`}
                  type="button"
                  role="tab"
                  tabIndex={sidebarPanel === pt.id || (!hasActivePanelTab && idx === 0) ? 0 : -1}
                  aria-selected={sidebarPanel === pt.id}
                  aria-controls="aether-sidebar-tabpanel"
                  title={pt.label}
                  aria-label={pt.label}
                  onClick={() => setSidebarPanel(pt.id)}
                  className={`p-1.5 rounded-lg transition-colors shrink-0 ${
                    sidebarPanel === pt.id
                      ? 'bg-accent-soft text-accent'
                      : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                  }`}
                >
                  {pt.icon}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-0.5 shrink-0">
              <button
                type="button"
                aria-label={t('sidebarApps.title')}
                title={t('sidebarApps.title')}
                aria-pressed={showRail}
                onClick={toggleRailPin}
                className={`p-1.5 rounded-lg transition-colors shrink-0 ${
                  showRail
                    ? 'bg-accent-soft text-accent'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                {showRail ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
              </button>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={() => setSidebarPanel('none')}
                className="p-1.5 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          </div>

          <div
            id="aether-sidebar-tabpanel"
            role="tabpanel"
            aria-labelledby={hasActivePanelTab ? `aether-sidebar-tab-${sidebarPanel}` : undefined}
            aria-label={!hasActivePanelTab ? t('toolbar.sidebar') : undefined}
            className="flex-1 min-h-0 flex flex-col overflow-hidden"
          >
            <Suspense fallback={<SidebarFallback />}>
              {sidebarPanel === 'ai' && <AiAssistantPanel />}
              {sidebarPanel === 'bookmarks' && <BookmarksPage compact />}
              {sidebarPanel === 'reading-list' && <ReadingListPanel />}
              {sidebarPanel === 'notes' && <QuickNotesPanel />}
              {sidebarPanel === 'history' && <HistoryPage compact />}
              {sidebarPanel === 'downloads' && <DownloadsPage compact />}
              {sidebarPanel === 'performance' && <PerformancePage compact />}
              {sidebarPanel === 'vault' && <VaultPage compact />}
              {sidebarPanel === 'settings' && <SettingsPage compact />}
            </Suspense>
          </div>
        </aside>
      )}

      {/* Opera-grade Sidebar Utility Rail */}
      {showRail && (
        <nav
          aria-label={t('sidebarApps.title')}
          className={`w-11 flex flex-col items-center py-2.5 gap-1.5 bg-chrome-surface shrink-0 select-none overflow-y-auto no-scrollbar ${
            framedCanvas ? 'aether-rail-card' : 'border-t border-l border-chrome'
          }`}
        >
          {/* Aether AI Quick Launch */}
          <SidebarRailButton
            title={t('ai.title')}
            active={sidebarPanel === 'ai'}
            accentTone="emerald"
            onClick={() => toggleSidebarPanel('ai')}
          >
            <Bot className="w-4 h-4" />
          </SidebarRailButton>

          {enabledApps.length > 0 && (
            <>
              <div className="w-5 h-px bg-[var(--aether-border)] my-0.5" />
              {/* Pinned Web Apps (WhatsApp, Telegram, Discord, ChatGPT, Claude, etc.) */}
              {enabledApps.map((app) => {
                const isActiveApp = Boolean(
                  activeTab?.url &&
                    activeTab.workspaceId === activeWorkspaceId &&
                    (() => {
                      try {
                        return new URL(activeTab.url).hostname === new URL(app.url).hostname;
                      } catch {
                        return false;
                      }
                    })()
                );
                return (
                  <SidebarRailButton
                    key={app.id}
                    title={app.name}
                    active={isActiveApp}
                    onClick={() => void openSidebarApp(app)}
                  >
                    {renderAppIcon(app.icon)}
                  </SidebarRailButton>
                );
              })}
            </>
          )}

          <div className="w-5 h-px bg-[var(--aether-border)] my-0.5" />

          {/* Companion Side Panels */}
          <SidebarRailButton
            title={t('menu.readingList')}
            active={sidebarPanel === 'reading-list'}
            onClick={() => toggleSidebarPanel('reading-list')}
          >
            <BookMarked className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.quickNotes')}
            active={sidebarPanel === 'notes'}
            onClick={() => toggleSidebarPanel('notes')}
          >
            <StickyNote className="w-4 h-4" />
          </SidebarRailButton>

          <div className="w-5 h-px bg-[var(--aether-border)] my-0.5" />

          {/* Full-Tab Browser Pages (open cleanly as dedicated tabs, never obscuring the current page) */}
          <SidebarRailButton
            title={t('menu.bookmarks')}
            active={activeInternalHost === 'bookmarks' || sidebarPanel === 'bookmarks'}
            onClick={() => void openInternalPage('bookmarks')}
          >
            <Bookmark className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.history')}
            active={activeInternalHost === 'history' || sidebarPanel === 'history'}
            onClick={() => void openInternalPage('history')}
          >
            <Clock className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.downloads')}
            active={activeInternalHost === 'downloads' || sidebarPanel === 'downloads'}
            onClick={() => void openInternalPage('downloads')}
          >
            <Download className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.vault')}
            active={activeInternalHost === 'vault' || sidebarPanel === 'vault'}
            onClick={() => void openInternalPage('vault')}
          >
            <KeyRound className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.performance')}
            active={activeInternalHost === 'performance' || sidebarPanel === 'performance'}
            onClick={() => void openInternalPage('performance')}
          >
            <Activity className="w-4 h-4" />
          </SidebarRailButton>

          <div className="flex-1" />

          <SidebarRailButton
            title={t('menu.settings')}
            active={activeInternalHost === 'settings' || sidebarPanel === 'settings'}
            onClick={() => void openInternalPage('settings')}
          >
            <Settings className="w-4 h-4" />
          </SidebarRailButton>

          <button
            type="button"
            title={t('common.close')}
            aria-label={t('common.close')}
            aria-expanded={true}
            onClick={collapseRail}
            className="btn-ghost w-8 h-8 text-chrome-muted hover:text-chrome"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        </nav>
      )}
    </div>
  );
});

const SidebarRailButton: React.FC<{
  title: string;
  active: boolean;
  accentTone?: 'accent' | 'emerald';
  onClick: () => void;
  children: React.ReactNode;
}> = ({ title, active, accentTone = 'accent', onClick, children }) => (
  <button
    type="button"
    title={title}
    aria-label={title}
    aria-pressed={active}
    onClick={onClick}
    className={`relative w-8 h-8 rounded-xl flex items-center justify-center transition-[background-color,color,opacity] ${
      active
        ? accentTone === 'emerald'
          ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] border border-[var(--aether-success-border)]'
          : 'bg-accent-soft text-accent'
        : accentTone === 'emerald'
          ? 'text-[var(--aether-success-fg)] hover:bg-chrome-hover'
          : 'text-chrome-secondary hover:text-chrome hover:bg-chrome-hover'
    }`}
  >
    {active && (
      <span
        aria-hidden="true"
        className={`absolute -right-[6px] top-1/2 -translate-y-1/2 w-[3px] h-4 rounded-l-full ${
          accentTone === 'emerald' ? 'bg-[var(--aether-success-fg)]' : 'bg-accent'
        }`}
      />
    )}
    {children}
  </button>
);

Sidebar.displayName = 'Sidebar';
