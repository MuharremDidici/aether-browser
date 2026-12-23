import React, { Suspense, lazy, useEffect, useRef, useState } from 'react';
import {
  Activity,
  Bookmark,
  BookMarked,
  Bot,
  ChevronRight,
  Clock,
  Cpu,
  Download,
  ExternalLink,
  Gamepad2,
  Globe,
  Headphones,
  KeyRound,
  MessageCircle,
  Pin,
  PinOff,
  RotateCw,
  Send,
  Settings,
  ShieldOff,
  StickyNote,
  Wand2,
  X,
} from 'lucide-react';
import type { AiPosture, SidebarApp } from '@shared/types';
import {
  useApi,
  useCapabilities,
  useOverlayCore,
  useSettingsCore,
  useSidebarApp,
  useTabsCore,
  useToast,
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
const MIN_DOCKED_APP_WIDTH = 260;
const MAX_DOCKED_APP_WIDTH = 640;

function clampDockedAppWidth(width: number): number {
  if (!Number.isFinite(width)) return DEFAULT_SIDEBAR_WIDTH;
  return Math.max(MIN_DOCKED_APP_WIDTH, Math.min(MAX_DOCKED_APP_WIDTH, Math.round(width)));
}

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

const SidebarFallback: React.FC<{ label?: string }> = ({ label = 'Loading...' }) => (
  <div
    role="status"
    aria-live="polite"
    className="flex items-center justify-center w-full h-full"
  >
    <div
      aria-hidden="true"
      className="w-4 h-4 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin"
    />
    <span className="sr-only">{label}</span>
  </div>
);

function renderAppIcon(icon: string): React.ReactNode {
  switch (icon) {
    case 'message-circle':
      return <MessageCircle className="w-4 h-4 text-[var(--aether-tonal-teal)]" />;
    case 'send':
      return <Send className="w-4 h-4 text-[var(--aether-info-fg)]" />;
    case 'headphones':
      return <Headphones className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />;
    case 'gamepad':
    case 'gamepad-2':
      return <Gamepad2 className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />;
    case 'sparkles':
      return <Wand2 className="w-4 h-4 text-[var(--aether-tonal-teal)]" />;
    case 'bot':
      return <Bot className="w-4 h-4 text-[var(--aether-warning-fg)]" />;
    default:
      return <Globe className="w-4 h-4 text-chrome-muted" />;
  }
}

export const Sidebar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel, invalidateCutouts } = useOverlayCore();
  const { activeTab, activeWorkspaceId, activeWorkspace, openInternalPage } = useTabsCore();
  const {
    sidebarAppState,
    openSidebarApp: openDockedSidebarApp,
    closeSidebarApp,
    resizeSidebarApp,
    navigateSidebarApp,
  } = useSidebarApp();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [railPinned, setRailPinned] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_PINNED_KEY, false)
  );
  const [railCollapsed, setRailCollapsed] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_COLLAPSED_KEY, false)
  );
  const [panelWidth, setPanelWidth] = useState<number>(() => loadSidebarWidth());
  const [dockedDragWidth, setDockedDragWidth] = useState<number | null>(null);
  const [dockedUrlInput, setDockedUrlInput] = useState<string>(sidebarAppState.url ?? '');
  const [enablingPosture, setEnablingPosture] = useState<Exclude<AiPosture, 'pure'> | null>(null);
  const sidebarContainerRef = useRef<HTMLDivElement>(null);
  const tablistRef = useRef<HTMLDivElement>(null);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const isResizingRef = useRef(false);
  const hasSyncedCutoutsOnceRef = useRef(false);

  const enabledApps = (settings.sidebarApps ?? []).filter((a) => a.enabled);
  const showRail = !railCollapsed && (railPinned || enabledApps.length > 0);
  const isPanelOpen = sidebarPanel !== 'none';
  const isDockedAppOpen = Boolean(sidebarAppState.open) && !isPanelOpen;
  const clampedDockedWidth = clampDockedAppWidth(sidebarAppState.width);
  const effectiveDockedWidth = dockedDragWidth ?? clampedDockedWidth;
  const activeDockedApp =
    (settings.sidebarApps ?? []).find((a) => a.id === sidebarAppState.appId) ?? null;

  useEffect(() => {
    setDockedUrlInput(sidebarAppState.url ?? '');
  }, [sidebarAppState.url]);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(new Event('aether:sync-insets'));
  }, [isDockedAppOpen, effectiveDockedWidth, sidebarAppState.appId, showRail]);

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
      const panelW = isPanelOpen
        ? Math.min(panelWidth, Math.round(window.innerWidth * 0.85))
        : isDockedAppOpen
          ? Math.min(effectiveDockedWidth, Math.round(window.innerWidth * 0.85))
          : 0;
      const railW = showRail ? 44 : 0;
      document.documentElement.style.setProperty('--aether-sidebar-offset', `${panelW + railW}px`);
      window.dispatchEvent(new Event('aether:sidebar-offset-changed'));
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
    if (hasSyncedCutoutsOnceRef.current) {
      if (!isResizingRef.current) {
        invalidateCutouts?.();
      }
    } else {
      hasSyncedCutoutsOnceRef.current = true;
    }
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', syncSidebarOffset);
      document.documentElement.style.setProperty('--aether-sidebar-offset', '0px');
      window.dispatchEvent(new Event('aether:sidebar-offset-changed'));
    };
  }, [isPanelOpen, isDockedAppOpen, showRail, panelWidth, effectiveDockedWidth, invalidateCutouts]);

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
    if (sidebarAppState.open && sidebarAppState.appId === app.id) {
      await closeSidebarApp();
      return;
    }
    if (sidebarPanel !== 'none') {
      setSidebarPanel('none');
    }
    await openDockedSidebarApp(app.id, app.url);
  };

  const handleToggleCompanionPanel = (panel: Exclude<ExtendedSidebarPanel, 'none'>) => {
    if (sidebarAppState.open) {
      void closeSidebarApp();
    }
    toggleSidebarPanel(panel);
  };

  const handleEnableAiPosture = async (mode: Exclude<AiPosture, 'pure'>) => {
    if (enablingPosture) return;
    setEnablingPosture(mode);
    try {
      await api.pilot?.setPosture(mode);
      await api.settings.update({ aiPosture: mode });
      showToast(t('settings.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setEnablingPosture(null);
    }
  };

  const handleDockedUrlSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = dockedUrlInput.trim();
    if (!raw) return;
    const candidate = /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw) ? raw : `https://${raw}`;
    try {
      const parsed = new URL(candidate);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        showToast(t('sidebarPanel.invalidUrl'), 'error');
        return;
      }
      await navigateSidebarApp(parsed.toString());
    } catch {
      showToast(t('sidebarPanel.invalidUrl'), 'error');
    }
  };

  const handleDockedResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !isDockedAppOpen) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    isResizingRef.current = true;
    const startX = e.clientX;
    const startW = effectiveDockedWidth;
    const targetEl = e.currentTarget;
    const pointerId = e.pointerId;
    try {
      targetEl.setPointerCapture(pointerId);
    } catch {
      // ignore
    }
    let latestW = startW;
    let lastSentW = startW;
    let rafId: number | null = null;
    const onMove = (ev: PointerEvent) => {
      const next = clampDockedAppWidth(startW + (startX - ev.clientX));
      latestW = next;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(() => {
          rafId = null;
          setDockedDragWidth(latestW);
          if (latestW !== lastSentW) {
            lastSentW = latestW;
            void resizeSidebarApp(latestW);
          }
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
      setDockedDragWidth(null);
      void resizeSidebarApp(latestW);
      invalidateCutouts?.();
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('blur', onUp);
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

  // 0px width when expanded panel, docked sidebar app, and Sidebar Apps rail are all hidden
  if (!isPanelOpen && !isDockedAppOpen && !showRail) {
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
          className={`relative flex flex-col bg-[var(--aether-tonal-surface-lowest)] shrink-0 overflow-hidden ${
            framedCanvas ? 'aether-rail-card rounded-r-xl' : 'border-t border-s border-[var(--aether-border)]'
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
            className="absolute top-0 bottom-0 start-0 w-[5px] cursor-col-resize z-20 hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/55 transition-colors"
          />

          <div className="flex items-center justify-between px-2.5 h-11 border-b border-[var(--aether-border)] bg-[var(--aether-tonal-surface-low)] shrink-0">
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
              className="flex items-center gap-1 overflow-x-auto no-scrollbar"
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
                  className={`p-1.5 rounded-r-md transition-colors shrink-0 ${
                    sidebarPanel === pt.id
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
                      : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                  }`}
                >
                  {pt.icon}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                aria-label={t('sidebarApps.title')}
                title={t('sidebarApps.title')}
                aria-pressed={showRail}
                onClick={toggleRailPin}
                className={`p-1.5 rounded-r-md transition-colors shrink-0 ${
                  showRail
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                {showRail ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
              </button>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={() => setSidebarPanel('none')}
                className="p-1.5 rounded-r-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] shrink-0"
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
            <Suspense fallback={<SidebarFallback label={t('common.loading')} />}>
              {sidebarPanel === 'ai' &&
                (capabilities.aiPosture === 'pure' ? (
                  <PureAiDormantState
                    isTr={lang === 'tr'}
                    busyPosture={enablingPosture}
                    onEnablePosture={(mode) => void handleEnableAiPosture(mode)}
                    onOpenSettings={() => void openInternalPage('settings')}
                  />
                ) : (
                  <AiAssistantPanel />
                ))}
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

      {/* Docked Right Sidebar Web App Panel (over/above real docked Rust AetherWebView) */}
      {isDockedAppOpen && (
        <aside
          data-aether-sidebar-app="true"
          aria-label={activeDockedApp?.name || t('sidebarPanel.title')}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation();
              void closeSidebarApp();
            }
          }}
          style={{ width: `${effectiveDockedWidth}px`, maxWidth: '85vw' }}
          className={`relative flex flex-col bg-[var(--aether-tonal-surface-lowest)] shrink-0 overflow-hidden ${
            framedCanvas ? 'aether-rail-card rounded-r-xl' : 'border-t border-s border-[var(--aether-border)]'
          }`}
        >
          <div
            role="separator"
            tabIndex={0}
            aria-orientation="vertical"
            aria-label={t('sidebarPanel.resizeHint')}
            aria-valuenow={effectiveDockedWidth}
            aria-valuemin={MIN_DOCKED_APP_WIDTH}
            aria-valuemax={MAX_DOCKED_APP_WIDTH}
            title={t('sidebarPanel.resizeHint')}
            onKeyDown={(e) => {
              let nextWidth: number | null = null;
              if (e.key === 'ArrowLeft') {
                nextWidth = clampDockedAppWidth(effectiveDockedWidth + 16);
              } else if (e.key === 'ArrowRight') {
                nextWidth = clampDockedAppWidth(effectiveDockedWidth - 16);
              } else if (e.key === 'Home') {
                nextWidth = MIN_DOCKED_APP_WIDTH;
              } else if (e.key === 'End') {
                nextWidth = MAX_DOCKED_APP_WIDTH;
              }
              if (nextWidth === null) return;
              e.preventDefault();
              void resizeSidebarApp(nextWidth);
            }}
            onDoubleClick={() => void resizeSidebarApp(DEFAULT_SIDEBAR_WIDTH)}
            onPointerDown={handleDockedResizePointerDown}
            className="absolute top-0 bottom-0 start-0 w-[5px] cursor-col-resize z-20 hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/55 transition-colors"
          />

          <div className="relative z-10 flex items-center gap-1.5 px-2.5 h-11 border-b border-[var(--aether-border)] shrink-0 bg-[var(--aether-tonal-surface-low)]">
            <span className="w-6 h-6 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] flex items-center justify-center shrink-0">
              {renderAppIcon(activeDockedApp?.icon ?? 'globe')}
            </span>

            <form onSubmit={(e) => void handleDockedUrlSubmit(e)} className="flex-1 min-w-0">
              <input
                type="text"
                aria-label={t('sidebarPanel.urlPlaceholder')}
                value={dockedUrlInput}
                onChange={(e) => setDockedUrlInput(e.target.value)}
                placeholder={t('sidebarPanel.urlPlaceholder')}
                className="w-full h-7 px-2.5 py-0.5 rounded-r-md bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11.5px] font-mono text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-[var(--aether-shadow-rest)]"
              />
            </form>

            <button
              type="button"
              aria-label={t('sidebarPanel.reload')}
              title={t('sidebarPanel.reload')}
              onClick={() => {
                if (sidebarAppState.url) {
                  void navigateSidebarApp(sidebarAppState.url);
                }
              }}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <RotateCw className="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              aria-label={t('sidebarPanel.openExternal')}
              title={t('sidebarPanel.openExternal')}
              onClick={() => {
                if (!sidebarAppState.url) return;
                void api.tabs.create({
                  url: sidebarAppState.url,
                  workspaceId: activeWorkspaceId,
                  isPrivate: Boolean(activeWorkspace?.isPrivate),
                  activate: true,
                });
              }}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <ExternalLink className="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              aria-label={t('sidebarPanel.closeApp')}
              title={t('sidebarPanel.closeApp')}
              onClick={() => void closeSidebarApp()}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {/* Clear canvas area where native Rust positions the docked AetherWebView */}
          <div className="flex-1 min-h-0 flex ps-[5px] bg-transparent">
            <div
              data-aether-sidebar-app-stage="true"
              className="flex-1 min-w-0 min-h-0 bg-transparent"
            />
          </div>
        </aside>
      )}

      {/* Opera-grade Sidebar Utility Rail */}
      {showRail && (
        <nav
          aria-label={t('sidebarApps.title')}
          className={`relative z-10 w-11 flex flex-col items-center py-2.5 gap-1.5 bg-[var(--aether-tonal-surface-lowest)] shrink-0 select-none overflow-y-auto no-scrollbar ${
            framedCanvas ? 'aether-rail-card rounded-r-xl' : 'border-t border-s border-[var(--aether-border)]'
          }`}
        >
          {/* Aether AI Quick Launch */}
          <SidebarRailButton
            title={t('ai.title')}
            active={sidebarPanel === 'ai'}
            accentTone="emerald"
            onClick={() => handleToggleCompanionPanel('ai')}
          >
            <Bot className="w-4 h-4" />
          </SidebarRailButton>

          {enabledApps.length > 0 && (
            <>
              <div className="w-5 h-px bg-[var(--aether-border)] my-0.5" />
              {/* Pinned Web Apps (WhatsApp, Telegram, Discord, ChatGPT, Claude, etc.) */}
              {enabledApps.map((app) => {
                const isActiveApp = Boolean(
                  sidebarAppState.open && sidebarAppState.appId === app.id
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
            onClick={() => handleToggleCompanionPanel('reading-list')}
          >
            <BookMarked className="w-4 h-4" />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.quickNotes')}
            active={sidebarPanel === 'notes'}
            onClick={() => handleToggleCompanionPanel('notes')}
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
    className={`relative w-8 h-8 rounded-r-md flex items-center justify-center transition-[background-color,color,opacity] ${
      active
        ? accentTone === 'emerald'
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-[var(--aether-shadow-rest)]'
          : 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-[var(--aether-shadow-rest)]'
        : accentTone === 'emerald'
          ? 'text-[var(--aether-tonal-teal)] hover:bg-[var(--aether-tonal-surface)]'
          : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
    }`}
  >
    {active && (
      <span
        aria-hidden="true"
        className={`absolute -end-[6px] top-1/2 -translate-y-1/2 w-[3px] h-4 rounded-s-full ${
          accentTone === 'emerald' ? 'bg-[var(--aether-tonal-teal)]' : 'bg-[var(--aether-tonal-indigo)]'
        }`}
      />
    )}
    {children}
  </button>
);

const PureAiDormantState: React.FC<{
  isTr: boolean;
  busyPosture: Exclude<AiPosture, 'pure'> | null;
  onEnablePosture: (mode: Exclude<AiPosture, 'pure'>) => void;
  onOpenSettings: () => void;
}> = ({ isTr, busyPosture, onEnablePosture, onOpenSettings }) => {
  const heading = isTr ? 'Saf Mod — AI Uyku Durumunda' : 'Pure Mode — AI is Dormant';
  const description = isTr
    ? 'AI bileşenleri Saf modda devre dışıdır (0 iş parçacığı, 0 RAM, 0 ağ soketi). Devam etmek için Assist veya Pilot modunu etkinleştirin.'
    : 'AI is dormant in Pure mode (0 threads, 0 RAM, 0 network sockets). Switch to Assist or Pilot to continue.';

  return (
    <div
      role="region"
      aria-label={heading}
      data-ai-dormant="true"
      className="flex-1 min-h-0 flex flex-col items-center justify-center p-5 text-center gap-4 overflow-y-auto"
    >
      <div className="w-11 h-11 rounded-r-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] flex items-center justify-center text-chrome-muted shrink-0">
        <ShieldOff className="w-5 h-5" />
      </div>

      <div className="flex flex-col gap-1.5 max-w-[260px]">
        <h2 className="text-[13.5px] font-semibold text-chrome">{heading}</h2>
        <p className="text-[12px] text-chrome-muted leading-relaxed">{description}</p>
      </div>

      <div className="w-full max-w-[260px] flex flex-col gap-2">
        <button
          type="button"
          data-ai-posture="assist"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('assist')}
          className="w-full flex items-center gap-2.5 p-3 rounded-r-lg bg-tonal-tile border border-[var(--aether-border)] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <div className="min-w-0">
            <div className="text-[12px] font-semibold text-chrome">
              {isTr ? 'Assist moduna geç' : 'Switch to Assist'}
            </div>
            <div className="text-[11px] text-chrome-muted leading-snug">
              {isTr ? 'İsteğe bağlı sohbet ve özetleme' : 'On-demand chat & summaries'}
            </div>
          </div>
        </button>

        <button
          type="button"
          data-ai-posture="pilot"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('pilot')}
          className="w-full flex items-center gap-2.5 p-3 rounded-r-lg bg-tonal-tile border border-[var(--aether-tonal-indigo)]/40 hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Cpu className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
          <div className="min-w-0">
            <div className="text-[12px] font-semibold text-[var(--aether-tonal-indigo)]">
              {isTr ? 'Pilot moduna geç' : 'Switch to Pilot'}
            </div>
            <div className="text-[11px] text-chrome-muted leading-snug">
              {isTr ? 'Sekme düzenleme, bellek ve yerel ajanlar' : 'Tab tidy, memory & local agents'}
            </div>
          </div>
        </button>
      </div>

      <button
        type="button"
        onClick={onOpenSettings}
        className="btn-ghost px-3 py-1.5 rounded-r-md inline-flex items-center gap-1.5 text-[12px] text-chrome-muted hover:text-chrome"
      >
        <Settings className="w-3.5 h-3.5 shrink-0" />
        <span>{isTr ? 'AI Ayarlarını Aç' : 'Open AI Settings'}</span>
      </button>
    </div>
  );
};

Sidebar.displayName = 'Sidebar';
