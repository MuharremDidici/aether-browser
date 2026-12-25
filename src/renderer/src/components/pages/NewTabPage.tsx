import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Download, Palette, SlidersHorizontal, X } from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { Bookmark, HistoryEntry, NtpWidgetConfig, SearchEngine, Workspace } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useBookmarks,
  useOverlayActions,
  useSettingsCore,
  useTabsActions,
  useTabsList,
  useToast,
  useWorkspaceSummary,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { handoffAiPrompt } from '../../utils/aiPromptHandoff';
import { formatDate, formatTime } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { openUrlInBrowser } from '../../utils/navigation';
import {
  createNotesSaveController,
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
  type NotesStateV2,
} from '../../utils/notesUtils';
import { NtpCustomizer } from './newtab/NtpCustomizer';
import { NtpHeader } from './newtab/NtpHeader';
import { NtpPrivateSummary } from './newtab/NtpPrivateSummary';
import { NtpSearchBar } from './newtab/NtpSearchBar';
import { NtpTelemetryBar } from './newtab/NtpTelemetryBar';
import { NtpBentoGrid } from './newtab/NtpBentoGrid';
import { NtpNotesWidget } from './newtab/NtpWidgetsSection';
import { useNtpBackdropAndDials } from './newtab/useNtpBackdropAndDials';
import { useNtpSearch } from './newtab/useNtpSearch';
import { QuickDialGrid } from './newtab/QuickDialGrid';
import {
  BACKDROPS,
  IMPORT_CTA_DISMISSED_KEY,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
} from './newtab/ntpTypes';
import './NewTabPage.css';

export { validateCustomWallpaperUrl } from './newtab/ntpTypes';

const EMPTY_HISTORY: HistoryEntry[] = [];

const NtpSearchContainer: React.FC<{
  api: ReturnType<typeof useApi>;
  bookmarks: Bookmark[];
  resolvedTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  isPrivateMode: boolean;
  activeEngine: SearchEngine;
  allSearchEngines: SearchEngine[];
  engineMenuOpen: boolean;
  searchPlaceholder: string;
  commandPaletteShortcut: string;
  onEngineMenuOpenChange: (open: boolean | ((prev: boolean) => boolean)) => void;
  onSelectEngine: (engineId: string) => void;
  onOpenCommandPalette: () => void;
  openUrl: (url: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}> = React.memo(
  ({
    api,
    bookmarks,
    resolvedTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaces,
    isPrivateMode,
    activeEngine,
    allSearchEngines,
    engineMenuOpen,
    searchPlaceholder,
    commandPaletteShortcut,
    onEngineMenuOpenChange,
    onSelectEngine,
    onOpenCommandPalette,
    openUrl,
    showToast,
    t,
  }) => {
    const { tabs } = useTabsList();
    const {
      query,
      setQuery,
      searchFocused,
      setSearchFocused,
      ntpSuggestions,
      safeSelectedIndex,
      setSelectedIndex,
      hasManualSelectionRef,
      workspaceMap,
      executeNtpSuggestion,
      handleSearch,
    } = useNtpSearch({
      api,
      bookmarks,
      tabs,
      resolvedTabId,
      activeWorkspaceId,
      activeWorkspace,
      workspaces,
      activeEngine,
      allSearchEngines,
      openUrl,
      showToast,
      t,
    });

    const handleManualSelection = useCallback(() => {
      hasManualSelectionRef.current = true;
    }, [hasManualSelectionRef]);

    return (
      <NtpSearchBar
        isPrivateMode={isPrivateMode}
        query={query}
        searchFocused={searchFocused}
        activeEngine={activeEngine}
        allSearchEngines={allSearchEngines}
        engineMenuOpen={engineMenuOpen}
        ntpSuggestions={ntpSuggestions}
        safeSelectedIndex={safeSelectedIndex}
        activeWorkspaceId={activeWorkspaceId}
        workspaceMap={workspaceMap}
        searchPlaceholder={searchPlaceholder}
        commandPaletteShortcut={commandPaletteShortcut}
        onQueryChange={setQuery}
        onSearchFocusedChange={setSearchFocused}
        onEngineMenuOpenChange={onEngineMenuOpenChange}
        onSelectEngine={onSelectEngine}
        onSelectedIndexChange={setSelectedIndex}
        onManualSelection={handleManualSelection}
        onSubmit={(e) => void handleSearch(e)}
        onExecuteSuggestion={(item) => void executeNtpSuggestion(item)}
        onOpenCommandPalette={onOpenCommandPalette}
        t={t}
      />
    );
  }
);
NtpSearchContainer.displayName = 'NtpSearchContainer';

export const NewTabPage: React.FC<{ tabId?: string | null }> = ({ tabId }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { setCommandPaletteOpen, setActivePopover, setSidebarPanel } = useOverlayActions();
  const { workspaces, activeWorkspaceId, activeWorkspace } = useWorkspaceSummary();
  const { activeTab, activeTabId } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { bookmarks } = useBookmarks();
  const { t, lang } = useI18n();

  const resolvedTabId = tabId ?? activeTabId;
  const isPrivateMode = Boolean(
    (resolvedTabId && resolvedTabId === activeTabId ? activeTab?.isPrivate : undefined) ??
      activeWorkspace?.isPrivate
  );
  const widgets: NtpWidgetConfig = useMemo(
    () => ({
      ...DEFAULT_NTP_WIDGETS,
      ...(settings.ntpWidgets ?? {}),
    }),
    [settings.ntpWidgets]
  );
  const widgetsRef = useRef(widgets);
  const newTabPageSettingRef = useRef(settings.newTabPage);
  useEffect(() => {
    widgetsRef.current = widgets;
  }, [widgets]);
  useEffect(() => {
    newTabPageSettingRef.current = settings.newTabPage;
  }, [settings.newTabPage]);

  const allSearchEngines = useMemo(
    () => [...SEARCH_ENGINES, ...(settings.customSearchEngines ?? [])],
    [settings.customSearchEngines]
  );

  const defaultEngine = useMemo(
    () =>
      allSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
      allSearchEngines[0] ??
      SEARCH_ENGINES[0]!,
    [allSearchEngines, settings.defaultSearchEngineId]
  );

  const [selectedEngineId, setSelectedEngineId] = useState<string>(defaultEngine.id);
  const [engineMenuOpen, setEngineMenuOpen] = useState(false);
  useEffect(() => {
    setSelectedEngineId(defaultEngine.id);
  }, [defaultEngine.id]);

  const activeEngine = useMemo(
    () => allSearchEngines.find((e) => e.id === selectedEngineId) ?? defaultEngine,
    [allSearchEngines, selectedEngineId, defaultEngine]
  );

  const commandPaletteShortcut = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides)['view.commandPalette'] || 'Ctrl+K',
    [settings.shortcutOverrides]
  );

  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [now, setNow] = useState(() => new Date());
  const [bentoEditing, setBentoEditing] = useState(false);
  const [importCtaDismissed, setImportCtaDismissed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(IMPORT_CTA_DISMISSED_KEY) === '1';
    } catch {
      return false;
    }
  });

  const [notesState, setNotesState] = useState<NotesStateV2>(() => parseNotesPayload(''));
  const [notesLoaded, setNotesLoaded] = useState(false);
  const notesLoadedRef = useRef(false);
  const notesSeqRef = useRef(0);
  const [noteSaved, setNoteSaved] = useState(false);
  const [recentHistory, setRecentHistory] = useState<HistoryEntry[]>(EMPTY_HISTORY);
  const [closedTabsCount, setClosedTabsCount] = useState(0);
  const bentoDataSeqRef = useRef(0);

  const apiRef = useLatestRef(api);
  const showToastRef = useLatestRef(showToast);
  const tRef = useLatestRef(t);
  const instanceIdRef = useRef(`ntp-${Math.random().toString(36).slice(2)}`);

  useEffect(() => {
    notesLoadedRef.current = notesLoaded;
  }, [notesLoaded]);

  const notesSaverRef = useRef(
    createNotesSaveController(
      async (serialized) => {
        await apiRef.current.notes.save(serialized);
        if (typeof window !== 'undefined') {
          window.dispatchEvent(
            new CustomEvent('aether:notes-updated', {
              detail: { sourceId: instanceIdRef.current, serialized },
            })
          );
        }
      },
      () => setNoteSaved(true),
      () => showToastRef.current(tRef.current('common.actionFailed'), 'error')
    )
  );

  useEffect(() => {
    if (!widgets.showNotes || isPrivateMode) {
      notesSeqRef.current += 1;
      notesLoadedRef.current = false;
      setNotesLoaded(false);
      notesSaverRef.current.cancel();
      return;
    }
    let active = true;
    const initialSeq = ++notesSeqRef.current;
    notesLoadedRef.current = false;
    setNotesLoaded(false);
    api.notes
      .get()
      .then((txt) => {
        if (active && notesSeqRef.current === initialSeq) {
          notesSaverRef.current.cancel();
          setNotesState(parseNotesPayload(txt ?? ''));
          notesLoadedRef.current = true;
          setNotesLoaded(true);
        }
      })
      .catch((err) => {
        logIgnoredError('NewTabPage.loadNotes', err);
        if (active && notesSeqRef.current === initialSeq) {
          showToastRef.current(tRef.current('common.actionFailed'), 'error');
        }
      });

    const onNotesUpdated = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; serialized?: string }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
      const updateSeq = ++notesSeqRef.current;
      notesSaverRef.current.cancel();
      if (typeof detail.serialized === 'string') {
        setNotesState(parseNotesPayload(detail.serialized));
        notesLoadedRef.current = true;
        setNotesLoaded(true);
        return;
      }
      apiRef.current.notes
        .get()
        .then((txt) => {
          if (active && notesSeqRef.current === updateSeq) {
            notesSaverRef.current.cancel();
            setNotesState(parseNotesPayload(txt ?? ''));
            notesLoadedRef.current = true;
            setNotesLoaded(true);
          }
        })
        .catch((err) => logIgnoredError('NewTabPage.refreshNotes', err));
    };

    window.addEventListener('aether:notes-updated', onNotesUpdated);
    return () => {
      active = false;
      notesSeqRef.current += 1;
      window.removeEventListener('aether:notes-updated', onNotesUpdated);
      if (notesLoadedRef.current) {
        void notesSaverRef.current.flush();
      } else {
        notesSaverRef.current.cancel();
      }
    };
  }, [api, apiRef, showToastRef, tRef, widgets.showNotes, isPrivateMode]);

  useEffect(() => {
    if (isPrivateMode) {
      bentoDataSeqRef.current += 1;
      setRecentHistory(EMPTY_HISTORY);
      setClosedTabsCount(0);
      return;
    }
    let active = true;
    const seq = ++bentoDataSeqRef.current;
    const historyPromise = api.history.query('', 6, activeWorkspaceId);
    const closedPromise =
      typeof api.tabs.getClosed === 'function' ? api.tabs.getClosed() : Promise.resolve([]);

    void Promise.allSettled([historyPromise, closedPromise]).then(([historyRes, closedRes]) => {
      if (!active || bentoDataSeqRef.current !== seq) return;
      if (historyRes.status === 'fulfilled' && Array.isArray(historyRes.value)) {
        setRecentHistory(historyRes.value.length > 0 ? historyRes.value : EMPTY_HISTORY);
      } else if (historyRes.status === 'rejected') {
        logIgnoredError('NewTabPage.loadRecentHistory', historyRes.reason);
        setRecentHistory(EMPTY_HISTORY);
      }
      if (closedRes.status === 'fulfilled' && Array.isArray(closedRes.value)) {
        setClosedTabsCount(closedRes.value.length);
      } else if (closedRes.status === 'rejected') {
        logIgnoredError('NewTabPage.loadClosedTabs', closedRes.reason);
        setClosedTabsCount(0);
      }
    });
    return () => {
      active = false;
      bentoDataSeqRef.current += 1;
    };
  }, [api, activeWorkspaceId, isPrivateMode]);

  const openUrl = useCallback(
    (url: string) => {
      void openUrlInBrowser(apiRef.current, url, {
        activeTabId: resolvedTabId,
        onError: () => showToastRef.current(tRef.current('common.actionFailed'), 'error'),
      });
    },
    [apiRef, resolvedTabId, showToastRef, tRef]
  );

  const handleOpenCommandPalette = useCallback(
    () => setCommandPaletteOpen(true),
    [setCommandPaletteOpen]
  );

  const handleToggleBentoEditing = useCallback((next?: boolean) => {
    setBentoEditing((v) => (typeof next === 'boolean' ? next : !v));
  }, []);

  const handleOpenTunnel = useCallback(() => setActivePopover('tunnel'), [setActivePopover]);

  const handleOpenAi = useCallback(
    (prompt?: string) => {
      handoffAiPrompt({
        prompt: prompt ?? '',
        isPrivate: isPrivateMode,
        tabId: resolvedTabId ?? null,
        setSidebarPanel,
      });
    },
    [isPrivateMode, resolvedTabId, setSidebarPanel]
  );

  const handleReopenClosed = useCallback(() => {
    const seq = bentoDataSeqRef.current;
    void apiRef.current.tabs
      .reopenClosed()
      .then(() => {
        if (typeof apiRef.current.tabs.getClosed === 'function') {
          return apiRef.current.tabs.getClosed().then((closed) => {
            if (bentoDataSeqRef.current === seq && Array.isArray(closed)) {
              setClosedTabsCount(closed.length);
            }
          });
        }
        return undefined;
      })
      .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
  }, [apiRef, showToastRef, tRef]);

  useEffect(() => {
    if (!widgets.showClock) return;
    setNow(new Date());
    let intervalId: number | null = null;
    const msUntilNextMinute = Math.max(250, 60_000 - (Date.now() % 60_000));
    const alignTimer = window.setTimeout(() => {
      setNow(new Date());
      intervalId = window.setInterval(() => setNow(new Date()), 60_000);
    }, msUntilNextMinute);
    return () => {
      window.clearTimeout(alignTimer);
      if (intervalId !== null) window.clearInterval(intervalId);
    };
  }, [widgets.showClock]);

  const {
    dials,
    backdrop,
    updateWidgets,
    handleApplyWallpaper,
    handleClearWallpaper,
    handleSelectBackdrop,
    handleChangeDials,
  } = useNtpBackdropAndDials({
    instanceIdRef,
    apiRef,
    widgetsRef,
    newTabPageSettingRef,
    showToastRef,
    tRef,
  });

  const activeNote = useMemo(
    () => notesState.notes.find((n) => n.id === notesState.activeId) ?? notesState.notes[0],
    [notesState]
  );

  const handleNoteChange = (nextText: string) => {
    if (!notesLoadedRef.current) return;
    const updated = updateActiveNoteContent(notesState, nextText);
    setNotesState({ notes: updated.notes, activeId: updated.activeId });
    setNoteSaved(false);
    notesSaverRef.current.schedule(updated.serialized, 350);
  };

  const handleSelectNote = (noteId: string) => {
    if (!notesLoadedRef.current) return;
    void notesSaverRef.current.flush();
    const nextState: NotesStateV2 = { ...notesState, activeId: noteId };
    setNotesState(nextState);
    notesSaverRef.current.schedule(serializeNotesPayload(nextState.notes, noteId), 150);
  };

  const dismissImportCta = () => {
    setImportCtaDismissed(true);
    try {
      localStorage.setItem(IMPORT_CTA_DISMISSED_KEY, '1');
    } catch {
      // ignore
    }
  };

  const hour = now.getHours();
  const greeting =
    hour < 5 || hour >= 22
      ? t('newtab.greetingNight')
      : hour < 12
        ? t('newtab.greetingMorning')
        : hour < 18
          ? t('newtab.greetingAfternoon')
          : t('newtab.greetingEvening');
  const timeStr = formatTime(now, lang, { hour: '2-digit', minute: '2-digit' });
  const dateStr = formatDate(now, lang, {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  });

  const activeBackdrop = BACKDROPS.find((b) => b.id === backdrop) ?? BACKDROPS[BACKDROPS.length - 1]!;
  const ecoModeLabels: Record<string, string> = {
    performance: t('eco.performance'),
    balanced: t('eco.balanced'),
    eco: t('eco.eco'),
    'ultra-eco': t('eco.ultraEco'),
  };
  const ecoLabel = ecoModeLabels[settings.eco.mode] ?? settings.eco.mode;

  const safeWallpaperUrl = useMemo(
    () => validateCustomWallpaperUrl(widgets.customWallpaperUrl) ?? '',
    [widgets.customWallpaperUrl]
  );
  const effectiveWallpaperUrl = isPrivateMode ? '' : safeWallpaperUrl;

  if (settings.newTabPage === 'blank' && !isPrivateMode) {
    return (
      <div className="relative h-full bg-chrome-bg text-chrome flex items-center justify-center">
        <button
          type="button"
          onClick={() => openInternalPage('settings')}
          aria-label={t('settings.title')}
          title={t('settings.title')}
          className="absolute bottom-4 end-4 btn-ghost w-9 h-9 rounded-ae-md"
        >
          <SlidersHorizontal className="w-4 h-4" />
        </button>
      </div>
    );
  }

  const stageBackdropClass = isPrivateMode
    ? 'aether-private-ntp text-chrome'
    : `bg-tonal-surface-lowest text-chrome ${
        effectiveWallpaperUrl || activeBackdrop.backgroundImage
          ? ''
          : activeBackdrop.id === 'minimal'
            ? 'backdrop-minimal'
            : activeBackdrop.id === 'accent-sync'
              ? 'aether-ntp-calm-vignette'
              : activeBackdrop.className
      }`;

  return (
    <div
      data-private-ntp={isPrivateMode ? 'true' : undefined}
      className={`aether-ntp-stage relative h-full overflow-hidden ${stageBackdropClass}`}
      style={
        !isPrivateMode && effectiveWallpaperUrl
          ? {
              backgroundImage: toCssBackgroundImageUrl(effectiveWallpaperUrl),
              backgroundSize: 'cover',
              backgroundPosition: 'center',
              backgroundRepeat: 'no-repeat',
            }
          : !isPrivateMode && activeBackdrop.backgroundImage
            ? { backgroundImage: activeBackdrop.backgroundImage }
            : undefined
      }
    >
      {effectiveWallpaperUrl && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 bg-chrome-bg"
          style={{ opacity: settings.highContrast ? 0.9 : 0.88 }}
        />
      )}

      <div className="relative h-full overflow-y-auto flex flex-col justify-between px-5 sm:px-8 py-3 sm:py-4">
        <div className="max-w-[1160px] w-full mx-auto space-y-5 my-auto py-2">
          <NtpHeader
            isPrivateMode={isPrivateMode}
            hasWallpaper={Boolean(effectiveWallpaperUrl)}
            showClock={widgets.showClock}
            dateStr={dateStr}
            timeStr={timeStr}
            greeting={greeting}
            bentoEditing={bentoEditing}
            onToggleBentoEditing={handleToggleBentoEditing}
            t={t}
          />

          <NtpSearchContainer
            api={api}
            bookmarks={bookmarks}
            resolvedTabId={resolvedTabId}
            activeWorkspaceId={activeWorkspaceId}
            activeWorkspace={activeWorkspace}
            workspaces={workspaces}
            isPrivateMode={isPrivateMode}
            activeEngine={activeEngine}
            allSearchEngines={allSearchEngines}
            engineMenuOpen={engineMenuOpen}
            searchPlaceholder={t('newtab.searchPlaceholder', { engine: activeEngine.name })}
            commandPaletteShortcut={commandPaletteShortcut}
            onEngineMenuOpenChange={setEngineMenuOpen}
            onSelectEngine={setSelectedEngineId}
            onOpenCommandPalette={handleOpenCommandPalette}
            openUrl={openUrl}
            showToast={showToast}
            t={t}
          />

          {isPrivateMode ? (
            <NtpPrivateSummary onOpenTunnel={handleOpenTunnel} t={t} />
          ) : (
            <div className="space-y-6">
              {widgets.showSpeedDial && (
                <QuickDialGrid
                  dials={dials}
                  onChangeDials={handleChangeDials}
                  onOpenUrl={openUrl}
                />
              )}

              <NtpBentoGrid
                isPrivateMode={isPrivateMode}
                recentHistory={recentHistory}
                closedTabsCount={closedTabsCount}
                editing={bentoEditing}
                onToggleEditing={handleToggleBentoEditing}
                hideToolbar
                onOpenUrl={openUrl}
                onReopenClosed={handleReopenClosed}
                onOpenTunnel={handleOpenTunnel}
                onOpenAi={handleOpenAi}
              />

              {widgets.showNotes && activeNote && (
                <NtpNotesWidget
                  notesState={notesState}
                  activeNote={activeNote}
                  notesLoaded={notesLoaded}
                  noteSaved={noteSaved}
                  onSelectNote={handleSelectNote}
                  onNoteChange={handleNoteChange}
                  onBlur={() => {
                    if (notesLoadedRef.current) void notesSaverRef.current.flush();
                  }}
                  t={t}
                />
              )}
            </div>
          )}
        </div>

        <div
          data-ntp-dock="true"
          className={`relative w-full flex items-center justify-between gap-4 ${
            effectiveWallpaperUrl
              ? 'mt-3 px-3.5 py-2 rounded-ae-xl bg-tonal-surface-low'
              : 'pt-3'
          }`}
        >
          <div className="flex flex-wrap items-center gap-3 min-w-0">
            <NtpTelemetryBar
              ecoLabel={ecoLabel}
              showShieldStats={widgets.showShieldStats}
              showEcoStats={widgets.showEcoStats}
              onOpenInternalPage={openInternalPage}
            />

            {bookmarks.length === 0 && !importCtaDismissed && !isPrivateMode && (
              <div className="inline-flex items-center gap-1 text-micro text-chrome-muted">
                <button
                  type="button"
                  onClick={() => openInternalPage('settings?section=import')}
                  className="inline-flex items-center gap-1 hover:text-chrome transition-colors"
                >
                  <Download className="w-3 h-3 text-accent shrink-0" />
                  <span>{t('importer.importBtn')}</span>
                </button>
                <button
                  type="button"
                  aria-label={t('common.dismiss')}
                  title={t('common.dismiss')}
                  onClick={dismissImportCta}
                  className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover hover:text-chrome"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
            )}
          </div>

          {!isPrivateMode && (
            <button
              type="button"
              aria-label={t('newtab.customize')}
              title={t('newtab.customize')}
              aria-expanded={customizeOpen}
              onClick={() => setCustomizeOpen((v) => !v)}
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md text-micro font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors shrink-0"
            >
              <Palette className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">{t('newtab.customize')}</span>
            </button>
          )}
        </div>
      </div>

      {!isPrivateMode && (
        <NtpCustomizer
          open={customizeOpen}
          onOpenChange={setCustomizeOpen}
          widgets={widgets}
          backdrop={backdrop}
          safeWallpaperUrl={safeWallpaperUrl}
          onUpdateWidgets={updateWidgets}
          onSelectBackdrop={handleSelectBackdrop}
          onApplyWallpaper={handleApplyWallpaper}
          onClearWallpaper={handleClearWallpaper}
        />
      )}
    </div>
  );
};
