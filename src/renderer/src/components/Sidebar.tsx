import React, { Suspense, lazy, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { BookMarked, Bot, ChevronRight, StickyNote } from 'lucide-react';
import type { AiPosture, SidebarApp } from '@shared/types';
import {
  type ExtendedSidebarPanel,
  useApi,
  useCapabilities,
  useOverlayActions,
  useSettingsCore,
  useSidebarApp,
  useSidebarState,
  useTabsActions,
  useToast,
  WindowStateContext,
  useWorkspaceSummary,
} from '../store/useBrowserStore';
import { createTl, useI18n } from '../i18n';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { logIgnoredError } from '../utils/logIgnoredError';
import { ErrorBoundary } from './ErrorBoundary';
import {
  DockedSidebarAppPanel,
  PureAiDormantState,
  SidebarFallback,
  SidebarPanelHeader,
  SidebarRailButton,
  renderSidebarAppIcon,
  useCoalescedResizeIpc,
  usePointerResize,
} from './SidebarUtilityParts';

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

function clampPanelWidth(width: number): number {
  return Math.max(MIN_SIDEBAR_WIDTH, Math.min(MAX_SIDEBAR_WIDTH, Math.round(width)));
}

function clampDockedAppWidth(width: number): number {
  if (!Number.isFinite(width)) return DEFAULT_SIDEBAR_WIDTH;
  return Math.max(MIN_DOCKED_APP_WIDTH, Math.min(MAX_DOCKED_APP_WIDTH, Math.round(width)));
}

function loadSidebarWidth(): number {
  try {
    const raw = localStorage.getItem(SIDEBAR_WIDTH_KEY);
    if (!raw) return DEFAULT_SIDEBAR_WIDTH;
    const n = Number(raw);
    if (Number.isFinite(n)) return clampPanelWidth(n);
  } catch (err) {
    logIgnoredError('Sidebar.loadSidebarWidth', err);
  }
  return DEFAULT_SIDEBAR_WIDTH;
}

function saveSidebarWidth(width: number): void {
  try {
    localStorage.setItem(SIDEBAR_WIDTH_KEY, String(width));
  } catch (err) {
    logIgnoredError('Sidebar.saveSidebarWidth', err);
  }
}

function loadBoolPref(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === 'true') return true;
    if (raw === 'false') return false;
  } catch (err) {
    logIgnoredError('Sidebar.loadBoolPref', err);
  }
  return fallback;
}

function saveBoolPref(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? 'true' : 'false');
  } catch (err) {
    logIgnoredError('Sidebar.saveBoolPref', err);
  }
}

export const Sidebar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const windowStateCtx = useContext(WindowStateContext);
  const windowState = windowStateCtx?.windowState;
  const capabilities = useCapabilities();
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel } = useSidebarState();
  const { invalidateCutouts } = useOverlayActions();
  const { activeWorkspaceId, activeWorkspace } = useWorkspaceSummary();
  const { openInternalPage } = useTabsActions();
  const {
    sidebarAppState,
    openSidebarApp: openDockedSidebarApp,
    closeSidebarApp,
    resizeSidebarApp,
    navigateSidebarApp,
  } = useSidebarApp();
  const { showToast } = useToast();
  const { t } = useI18n();
  const tl = useMemo(() => createTl(t), [t]);

  const [railPinned, setRailPinned] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_PINNED_KEY, false)
  );
  const [railCollapsed, setRailCollapsed] = useState<boolean>(() =>
    loadBoolPref(SIDEBAR_RAIL_COLLAPSED_KEY, false)
  );
  const [panelWidth, setPanelWidth] = useState<number>(() => loadSidebarWidth());
  const [dockedDragWidth, setDockedDragWidth] = useState<number | null>(null);
  const [pendingDockedCommit, setPendingDockedCommit] = useState<number | null>(null);
  const [dockedUrlInput, setDockedUrlInput] = useState<string>(sidebarAppState.url ?? '');
  const [enablingPosture, setEnablingPosture] = useState<Exclude<AiPosture, 'pure'> | null>(null);
  const sidebarContainerRef = useRef<HTMLDivElement>(null);
  const tablistRef = useRef<HTMLDivElement>(null);
  const isResizingRef = useRef(false);
  const hasSyncedCutoutsOnceRef = useRef(false);
  const lastNonAiPanelRef = useRef<Exclude<ExtendedSidebarPanel, 'none' | 'ai'>>('reading-list');
  const prevSidebarPanelRef = useRef<ExtendedSidebarPanel>(sidebarPanel);
  const explicitAiRequestRef = useRef(false);

  useEffect(() => {
    if (sidebarPanel !== 'none' && sidebarPanel !== 'ai') {
      lastNonAiPanelRef.current = sidebarPanel;
    }
  }, [sidebarPanel]);

  // When opening the sidebar from closed in Pure posture (e.g. generic toggle shortcut),
  // default to the last non-AI panel instead of presenting the dormant AI gate.
  const openedFromClosedToAiInPure =
    prevSidebarPanelRef.current === 'none' &&
    sidebarPanel === 'ai' &&
    capabilities.aiPosture === 'pure' &&
    !explicitAiRequestRef.current;

  useEffect(() => {
    prevSidebarPanelRef.current = sidebarPanel;
    if (sidebarPanel === 'ai') {
      explicitAiRequestRef.current = false;
    }
    if (openedFromClosedToAiInPure) {
      setSidebarPanel(lastNonAiPanelRef.current);
    }
  }, [openedFromClosedToAiInPure, setSidebarPanel, sidebarPanel]);

  const startPointerResize = usePointerResize(isResizingRef);
  const { scheduleResize: scheduleDockedResize, commitResize: commitDockedResize } =
    useCoalescedResizeIpc(resizeSidebarApp);

  const enabledApps = (settings.sidebarApps ?? []).filter((a) => a.enabled);
  const isPanelOpen = sidebarPanel !== 'none';
  const showRail = !railCollapsed && (railPinned || isPanelOpen || sidebarAppState.appId !== null);
  const isDockedAppOpen = Boolean(sidebarAppState.open) && !isPanelOpen;
  const clampedDockedWidth = clampDockedAppWidth(sidebarAppState.width);
  const effectiveDockedWidth = dockedDragWidth ?? clampedDockedWidth;
  const activeDockedApp =
    (settings.sidebarApps ?? []).find((a) => a.id === sidebarAppState.appId) ?? null;

  useEffect(() => {
    setDockedUrlInput(sidebarAppState.url ?? '');
  }, [sidebarAppState.url]);

  // Only clear dockedDragWidth once sidebarAppState.width catches up after commit (no snap-back).
  useEffect(() => {
    if (pendingDockedCommit === null) return;
    if (clampedDockedWidth === pendingDockedCommit) {
      setPendingDockedCommit(null);
      setDockedDragWidth(null);
    }
  }, [clampedDockedWidth, pendingDockedCommit]);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(new Event('aether:sync-insets'));
  }, [isDockedAppOpen, effectiveDockedWidth, sidebarAppState.appId, showRail]);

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
    if (panel === 'ai' && sidebarPanel === 'none') {
      explicitAiRequestRef.current = true;
    }
    if (sidebarAppState.open) {
      fireAndForgetIpc(closeSidebarApp(), { label: 'Sidebar.closeDockedApp' });
    }
    toggleSidebarPanel(panel);
  };

  const handleEnableAiPosture = async (mode: Exclude<AiPosture, 'pure'>) => {
    if (enablingPosture) return;
    const prevPosture: AiPosture = settings.aiPosture ?? 'pure';
    setEnablingPosture(mode);
    let postureUpdated = false;
    try {
      if (api.pilot?.setPosture) {
        await api.pilot.setPosture(mode);
        postureUpdated = true;
      }
      await api.settings.update({ aiPosture: mode });
      showToast(t('settings.savedToast'), 'success');
    } catch {
      if (postureUpdated && api.pilot?.setPosture) {
        await api.pilot
          .setPosture(prevPosture)
          .catch((err) => logIgnoredError('Sidebar.revertPosture', err));
      }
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
    startPointerResize(e, {
      enabled: isDockedAppOpen,
      startWidth: effectiveDockedWidth,
      clamp: clampDockedAppWidth,
      onDragWidth: (nextW) => {
        setPendingDockedCommit(null);
        setDockedDragWidth(nextW);
        scheduleDockedResize(nextW);
      },
      onCommit: async (finalW) => {
        setDockedDragWidth(finalW);
        setPendingDockedCommit(finalW);
        await commitDockedResize(finalW);
        setPendingDockedCommit((cur) => (cur === finalW ? null : cur));
        setDockedDragWidth((cur) => (cur === finalW ? null : cur));
        invalidateCutouts?.();
      },
    });
  };

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    startPointerResize(e, {
      enabled: isPanelOpen,
      startWidth: panelWidth,
      clamp: clampPanelWidth,
      onDragWidth: setPanelWidth,
      onCommit: (finalW) => {
        setPanelWidth(finalW);
        saveSidebarWidth(finalW);
        invalidateCutouts?.();
      },
    });
  };

  const panelTabs: {
    id: Exclude<ExtendedSidebarPanel, 'none' | 'shield'>;
    label: string;
    icon: React.ReactNode;
  }[] =
    capabilities.aiPosture === 'pure'
      ? [
          { id: 'reading-list', label: t('menu.readingList'), icon: <BookMarked className="w-4 h-4" strokeWidth={1.75} /> },
          { id: 'notes', label: t('menu.quickNotes'), icon: <StickyNote className="w-4 h-4" strokeWidth={1.75} /> },
          { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" strokeWidth={1.75} /> },
        ]
      : [
          { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" strokeWidth={1.75} /> },
          { id: 'reading-list', label: t('menu.readingList'), icon: <BookMarked className="w-4 h-4" strokeWidth={1.75} /> },
          { id: 'notes', label: t('menu.quickNotes'), icon: <StickyNote className="w-4 h-4" strokeWidth={1.75} /> },
        ];

  const useFramedCanvas =
    (settings.framedCanvas ?? true) && !windowState?.isMaximized && !windowState?.isFullScreen;

  if (!isPanelOpen && !isDockedAppOpen && !showRail) {
    return null;
  }

  const effectivePanel: ExtendedSidebarPanel = openedFromClosedToAiInPure
    ? lastNonAiPanelRef.current
    : sidebarPanel;
  const hasActivePanelTab = panelTabs.some((pt) => pt.id === effectivePanel);

  return (
    <div
      ref={sidebarContainerRef}
      className={`isolate flex h-full shrink-0 ${useFramedCanvas ? 'gap-2' : ''}`}
    >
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
          className={`relative flex flex-col bg-tonal-surface-lowest shrink-0 overflow-hidden ${
            useFramedCanvas ? 'aether-rail-card rounded-ae-lg' : 'border-s border-chrome'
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
              const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
              const delta = isRtl ? -16 : 16;
              let nextWidth: number | null = null;
              if (e.key === 'ArrowLeft') nextWidth = clampPanelWidth(panelWidth + delta);
              else if (e.key === 'ArrowRight') nextWidth = clampPanelWidth(panelWidth - delta);
              else if (e.key === 'Home') nextWidth = MIN_SIDEBAR_WIDTH;
              else if (e.key === 'End') nextWidth = MAX_SIDEBAR_WIDTH;
              if (nextWidth === null) return;
              e.preventDefault();
              setPanelWidth(nextWidth);
              saveSidebarWidth(nextWidth);
            }}
            onDoubleClick={() => {
              setPanelWidth(DEFAULT_SIDEBAR_WIDTH);
              saveSidebarWidth(DEFAULT_SIDEBAR_WIDTH);
            }}
            onPointerDown={handleResizePointerDown}
            className="absolute top-0 bottom-0 start-0 w-[5px] cursor-col-resize z-20 hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/55 transition-colors"
          />

          <SidebarPanelHeader
            tablistRef={tablistRef}
            panelTabs={panelTabs}
            activePanelId={effectivePanel}
            hasActivePanelTab={hasActivePanelTab}
            showRail={showRail}
            railPinned={railPinned}
            onSelectPanel={(id) => setSidebarPanel(id as ExtendedSidebarPanel)}
            onToggleRailPin={toggleRailPin}
            onClose={() => setSidebarPanel('none')}
            t={t}
          />

          <div
            id="aether-sidebar-tabpanel"
            role="tabpanel"
            aria-labelledby={hasActivePanelTab ? `aether-sidebar-tab-${effectivePanel}` : undefined}
            aria-label={!hasActivePanelTab ? t('toolbar.sidebar') : undefined}
            className="flex-1 min-h-0 flex flex-col overflow-hidden"
          >
            <ErrorBoundary
              key={effectivePanel}
              title={t('error.genericTitle')}
              description={t('common.actionFailed')}
              reloadLabel={t('error.retry')}
              onReset={() => {}}
            >
              <Suspense fallback={<SidebarFallback label={t('common.loading')} />}>
                {effectivePanel === 'ai' &&
                  (capabilities.aiPosture === 'pure' ? (
                    <PureAiDormantState
                      tl={tl}
                      busyPosture={enablingPosture}
                      onEnablePosture={(mode) => void handleEnableAiPosture(mode)}
                      onOpenSettings={() => void openInternalPage('settings')}
                    />
                  ) : (
                    <AiAssistantPanel />
                  ))}
                {effectivePanel === 'bookmarks' && <BookmarksPage compact />}
                {effectivePanel === 'reading-list' && <ReadingListPanel />}
                {effectivePanel === 'notes' && <QuickNotesPanel />}
                {effectivePanel === 'history' && <HistoryPage compact />}
                {effectivePanel === 'downloads' && <DownloadsPage compact />}
                {effectivePanel === 'performance' && <PerformancePage compact />}
                {effectivePanel === 'vault' && <VaultPage compact />}
                {effectivePanel === 'settings' && <SettingsPage compact />}
              </Suspense>
            </ErrorBoundary>
          </div>
        </aside>
      )}

      {isDockedAppOpen && (
        <DockedSidebarAppPanel
          ariaLabel={activeDockedApp?.name || t('sidebarPanel.title')}
          framedCanvas={useFramedCanvas}
          effectiveWidth={effectiveDockedWidth}
          minWidth={MIN_DOCKED_APP_WIDTH}
          maxWidth={MAX_DOCKED_APP_WIDTH}
          defaultWidth={DEFAULT_SIDEBAR_WIDTH}
          icon={activeDockedApp?.icon ?? 'globe'}
          url={sidebarAppState.url}
          urlInput={dockedUrlInput}
          onChangeUrlInput={setDockedUrlInput}
          onSubmitUrl={(e) => void handleDockedUrlSubmit(e)}
          onReload={() => {
            if (sidebarAppState.url) void navigateSidebarApp(sidebarAppState.url);
          }}
          onOpenExternal={() => {
            if (!sidebarAppState.url) return;
            fireAndForgetIpc(
              api.tabs.create({
                url: sidebarAppState.url,
                workspaceId: activeWorkspaceId,
                isPrivate: Boolean(activeWorkspace?.isPrivate),
                activate: true,
              }),
              {
                label: 'Sidebar.openDockedExternal',
                notify: (msg, tone) => showToast(msg, tone),
                errorMessage: t('common.actionFailed'),
              }
            );
          }}
          onClose={() => void closeSidebarApp()}
          onResizeWidth={(w) => void resizeSidebarApp(w)}
          onResizePointerDown={handleDockedResizePointerDown}
          clampWidth={clampDockedAppWidth}
          t={t}
        />
      )}

      {showRail && (
        <nav
          aria-label={t('sidebarApps.title')}
          className={`relative z-10 w-11 flex flex-col items-center py-2.5 gap-1.5 bg-tonal-surface-lowest shrink-0 select-none overflow-y-auto no-scrollbar ${
            useFramedCanvas ? 'aether-rail-card rounded-ae-lg' : 'border-s border-chrome'
          }`}
        >
          <SidebarRailButton
            title={t('ai.title')}
            active={effectivePanel === 'ai'}
            accentTone="emerald"
            onClick={() => handleToggleCompanionPanel('ai')}
          >
            <Bot className="w-4 h-4" strokeWidth={1.75} />
          </SidebarRailButton>

          {enabledApps.length > 0 && (
            <>
              <div className="w-5 h-px bg-tonal-surface-high my-0.5" />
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
                    {renderSidebarAppIcon(app.icon)}
                  </SidebarRailButton>
                );
              })}
            </>
          )}

          <div className="w-5 h-px bg-[var(--aether-border)] my-0.5" />

          <SidebarRailButton
            title={t('menu.readingList')}
            active={effectivePanel === 'reading-list'}
            onClick={() => handleToggleCompanionPanel('reading-list')}
          >
            <BookMarked className="w-4 h-4" strokeWidth={1.75} />
          </SidebarRailButton>
          <SidebarRailButton
            title={t('menu.quickNotes')}
            active={effectivePanel === 'notes'}
            onClick={() => handleToggleCompanionPanel('notes')}
          >
            <StickyNote className="w-4 h-4" strokeWidth={1.75} />
          </SidebarRailButton>

          <div className="flex-1" />

          <button
            type="button"
            title={t('common.close')}
            aria-label={t('common.close')}
            aria-expanded={true}
            onClick={collapseRail}
            className="btn-ghost w-8 h-8 rounded-ae-md text-chrome-muted hover:text-chrome transition-colors duration-ae-micro ease-ae-out"
          >
            <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" strokeWidth={1.75} />
          </button>
        </nav>
      )}
    </div>
  );
});

Sidebar.displayName = 'Sidebar';
