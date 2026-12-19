import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Download, Palette, SlidersHorizontal, X } from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { ClosedTabEntry, HistoryEntry, NtpWidgetConfig } from '@shared/types';
import {
  useApi,
  useBookmarks,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatDate, formatTime, getHostname, isInternalUrl } from '../../utils/format';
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
import { NtpNotesWidget, NtpRecentStrip } from './newtab/NtpWidgetsSection';
import { useNtpBackdropAndDials } from './newtab/useNtpBackdropAndDials';
import { useNtpSearch } from './newtab/useNtpSearch';
import { QuickDialGrid } from './newtab/QuickDialGrid';
import { setPrivatePendingAiPrompt } from '../../utils/pendingAiPrompt';
import {
  BACKDROPS,
  IMPORT_CTA_DISMISSED_KEY,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
} from './newtab/ntpTypes';
import './NewTabPage.css';

export { validateCustomWallpaperUrl } from './newtab/ntpTypes';

type NtpWidgetConfigExtended = NtpWidgetConfig & { showRecent?: boolean };

export const NewTabPage: React.FC<{ tabId?: string | null }> = ({ tabId }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { setCommandPaletteOpen, setActivePopover, setSidebarPanel } = useOverlayCore();
  const {
    tabs,
    activeTab,
    activeTabId,
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    openInternalPage,
  } = useTabsCore();
  const { bookmarks } = useBookmarks();
  const { t, lang } = useI18n();

  const resolvedTabId = tabId ?? activeTabId;
  const resolvedTab = useMemo(
    () => (resolvedTabId ? tabs.find((tab) => tab.id === resolvedTabId) : undefined) ?? activeTab,
    [tabs, resolvedTabId, activeTab]
  );
  const isPrivateMode = Boolean(resolvedTab?.isPrivate || activeWorkspace?.isPrivate);
  const widgets: NtpWidgetConfigExtended = useMemo(
    () => ({
      ...DEFAULT_NTP_WIDGETS,
      ...(settings.ntpWidgets ?? {}),
    }),
    [settings.ntpWidgets]
  );
  const widgetsRef = useRef(widgets);
  widgetsRef.current = widgets;
  const newTabPageSettingRef = useRef(settings.newTabPage);
  newTabPageSettingRef.current = settings.newTabPage;

  const showRecentStrip = widgets.showRecent === true;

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
  const [recentHistory, setRecentHistory] = useState<HistoryEntry[]>([]);
  const [closedTabs, setClosedTabs] = useState<ClosedTabEntry[]>([]);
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
  notesLoadedRef.current = notesLoaded;
  const [noteSaved, setNoteSaved] = useState(false);
  const [failedFavicons, setFailedFavicons] = useState<Record<string, boolean>>({});

  const apiRef = useRef(api);
  apiRef.current = api;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const tRef = useRef(t);
  tRef.current = t;
  const instanceIdRef = useRef(`ntp-${Math.random().toString(36).slice(2)}`);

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
      notesLoadedRef.current = false;
      setNotesLoaded(false);
      return;
    }
    let active = true;
    notesLoadedRef.current = false;
    setNotesLoaded(false);
    api.notes
      .get()
      .then((txt) => {
        if (active) {
          notesSaverRef.current.cancel();
          setNotesState(parseNotesPayload(txt ?? ''));
          notesLoadedRef.current = true;
          setNotesLoaded(true);
        }
      })
      .catch(() => {
        if (active) {
          showToastRef.current(tRef.current('common.actionFailed'), 'error');
        }
      });

    const onNotesUpdated = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; serialized?: string }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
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
          if (active) {
            notesSaverRef.current.cancel();
            setNotesState(parseNotesPayload(txt ?? ''));
            notesLoadedRef.current = true;
            setNotesLoaded(true);
          }
        })
        .catch(() => {});
    };

    window.addEventListener('aether:notes-updated', onNotesUpdated);
    return () => {
      active = false;
      window.removeEventListener('aether:notes-updated', onNotesUpdated);
      if (notesLoadedRef.current) {
        void notesSaverRef.current.flush();
      }
    };
  }, [api, widgets.showNotes, isPrivateMode]);

  useEffect(() => {
    if (isPrivateMode || !showRecentStrip) return;
    let active = true;
    const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
    Promise.all([
      api.history.query('', 40, wsFilter).catch(() => [] as HistoryEntry[]),
      api.tabs.getClosed().catch(() => [] as ClosedTabEntry[]),
    ]).then(([hist, closed]) => {
      if (!active) return;
      const unique: HistoryEntry[] = [];
      const seenHosts = new Set<string>();
      for (const h of hist) {
        if (isInternalUrl(h.url)) continue;
        const host = getHostname(h.url) || h.url;
        if (seenHosts.has(host)) continue;
        seenHosts.add(host);
        unique.push(h);
        if (unique.length >= 4) break;
      }
      setRecentHistory(unique);
      setClosedTabs(closed.slice(0, 2));
    });
    return () => {
      active = false;
    };
  }, [api, isPrivateMode, showRecentStrip, activeWorkspace?.strictIsolation, activeWorkspaceId]);

  useEffect(() => {
    return () => {
      if (notesLoadedRef.current) {
        void notesSaverRef.current.flush();
      } else {
        notesSaverRef.current.cancel();
      }
    };
  }, []);

  const openUrl = useCallback(
    (url: string) => {
      void openUrlInBrowser(apiRef.current, url, {
        activeTabId: resolvedTabId,
        onError: () => showToastRef.current(tRef.current('common.actionFailed'), 'error'),
      });
    },
    [resolvedTabId]
  );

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
          className="absolute bottom-4 end-4 btn-ghost w-9 h-9 rounded-full"
        >
          <SlidersHorizontal className="w-4 h-4" />
        </button>
      </div>
    );
  }

  const stageBackdropClass = isPrivateMode
    ? 'aether-private-ntp text-chrome'
    : `bg-[var(--aether-tonal-surface-lowest)] text-chrome ${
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
          style={{ opacity: settings.highContrast ? 0.88 : 0.72 }}
        />
      )}

      <div className="relative z-10 h-full overflow-y-auto flex flex-col justify-between px-6 sm:px-10 py-4 sm:py-5">
        <div className="max-w-5xl w-full mx-auto space-y-7 my-auto py-3">
          <NtpHeader
            isPrivateMode={isPrivateMode}
            showClock={widgets.showClock}
            dateStr={dateStr}
            timeStr={timeStr}
            greeting={greeting}
            bentoEditing={bentoEditing}
            onToggleBentoEditing={() => setBentoEditing((v) => !v)}
            onOpenCustomize={() => setCustomizeOpen(true)}
            t={t}
          />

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
            searchPlaceholder={t('newtab.searchPlaceholder', { engine: activeEngine.name })}
            commandPaletteShortcut={commandPaletteShortcut}
            onQueryChange={setQuery}
            onSearchFocusedChange={setSearchFocused}
            onEngineMenuOpenChange={setEngineMenuOpen}
            onSelectEngine={setSelectedEngineId}
            onSelectedIndexChange={setSelectedIndex}
            onManualSelection={() => {
              hasManualSelectionRef.current = true;
            }}
            onSubmit={(e) => void handleSearch(e)}
            onExecuteSuggestion={(item) => void executeNtpSuggestion(item)}
            onOpenCommandPalette={() => setCommandPaletteOpen(true)}
            t={t}
          />

          {isPrivateMode ? (
            <NtpPrivateSummary onOpenTunnel={() => setActivePopover('tunnel')} t={t} />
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
                closedTabsCount={closedTabs.length}
                editing={bentoEditing}
                onToggleEditing={() => setBentoEditing((v) => !v)}
                hideToolbar
                onOpenUrl={openUrl}
                onReopenClosed={() =>
                  void api.tabs
                    .reopenClosed()
                    .catch(() => showToast(t('common.actionFailed'), 'error'))
                }
                onOpenTunnel={() => setActivePopover('tunnel')}
                onOpenAi={(prompt) => {
                  if (prompt) setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
                  setSidebarPanel('ai');
                }}
              />

              {showRecentStrip && (recentHistory.length > 0 || closedTabs.length > 0) && (
                <NtpRecentStrip
                  recentHistory={recentHistory}
                  closedTabs={closedTabs}
                  failedFavicons={failedFavicons}
                  onOpenUrl={openUrl}
                  onReopenClosed={() =>
                    void api.tabs
                      .reopenClosed()
                      .catch(() => showToast(t('common.actionFailed'), 'error'))
                  }
                  onOpenHistory={() => openInternalPage('history')}
                  onFaviconError={(id) =>
                    setFailedFavicons((prev) => ({ ...prev, [`hist-${id}`]: true }))
                  }
                  t={t}
                />
              )}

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
          className="relative z-10 w-full pt-3 flex items-center justify-between gap-4"
        >
          <div className="flex flex-wrap items-center gap-3 min-w-0">
            <NtpTelemetryBar
              ecoLabel={ecoLabel}
              showShieldStats={widgets.showShieldStats}
              showEcoStats={widgets.showEcoStats}
              onOpenInternalPage={openInternalPage}
            />

            {bookmarks.length === 0 && !importCtaDismissed && !isPrivateMode && (
              <div className="inline-flex items-center gap-1 text-[11px] text-chrome-muted">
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
                  className="p-0.5 rounded-r-xs hover:bg-chrome-hover hover:text-chrome"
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
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md text-[11.5px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors shrink-0"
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
