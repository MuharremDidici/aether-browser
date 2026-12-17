import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowRight,
  Bot,
  Building2,
  ChevronDown,
  Cookie,
  Download,
  Eye,
  FileText,
  Globe,
  GlobeLock,
  History,
  Palette,
  Plus,
  RotateCcw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  StickyNote,
  VenetianMask,
  Wifi,
  X,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type {
  ClosedTabEntry,
  HistoryEntry,
  NtpWidgetConfig,
  OmniboxSuggestion,
} from '@shared/types';
import {
  useApi,
  useBookmarks,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import {
  formatDate,
  formatTime,
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
} from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';
import {
  createNotesSaveController,
  getDisplayNoteTitle,
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
  type NotesStateV2,
} from '../../utils/notesUtils';
import { OmniboxSuggestions } from '../omnibox/OmniboxSuggestions';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
} from '../omnibox/omniboxUtils';
import { NtpCustomizer } from './newtab/NtpCustomizer';
import { NtpTelemetryBar } from './newtab/NtpTelemetryBar';
import { NtpBentoGrid } from './newtab/NtpBentoGrid';
import { QuickDialGrid } from './newtab/QuickDialGrid';
import { setPrivatePendingAiPrompt } from '../panels/AiAssistantPanel';
import {
  BACKDROP_KEY,
  BACKDROPS,
  IMPORT_CTA_DISMISSED_KEY,
  QUICK_DIALS_KEY,
  isDirectUrlOrBang,
  loadBackdrop,
  loadQuickDials,
  saveQuickDials,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
  type BackdropId,
  type QuickDial,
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

  const [query, setQuery] = useState('');
  const [searchFocused, setSearchFocused] = useState(false);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [recentHistory, setRecentHistory] = useState<HistoryEntry[]>([]);
  const [closedTabs, setClosedTabs] = useState<ClosedTabEntry[]>([]);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);
  const hasManualSelectionRef = useRef(false);
  const searchBlurTimerRef = useRef<number | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const enginePickerRef = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(() => new Date());
  const [bentoEditing, setBentoEditing] = useState(false);
  const [dials, setDials] = useState<QuickDial[]>(() => loadQuickDials());
  const [backdrop, setBackdrop] = useState<BackdropId>(() => loadBackdrop());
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
    if (!engineMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (enginePickerRef.current && !enginePickerRef.current.contains(e.target as Node)) {
        setEngineMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setEngineMenuOpen(false);
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [engineMenuOpen]);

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
      if (searchBlurTimerRef.current !== null) {
        window.clearTimeout(searchBlurTimerRef.current);
      }
    };
  }, []);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, (typeof workspaces)[number]>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  useEffect(() => {
    const q = query.trim();
    if (!searchFocused || !q || q.startsWith('?')) {
      remoteSuggestSeqRef.current += 1;
      latestRemoteQueryRef.current = '';
      setRemoteSuggestions([]);
      return;
    }
    if (latestRemoteQueryRef.current !== q) {
      setRemoteSuggestions([]);
    }
    const seq = ++remoteSuggestSeqRef.current;
    const timer = window.setTimeout(async () => {
      try {
        const res = await api.omnibox.suggest(q);
        if (remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions(res);
      } catch {
        if (remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions([]);
      }
    }, 35);
    return () => window.clearTimeout(timer);
  }, [api, query, searchFocused, activeWorkspaceId, activeWorkspace?.strictIsolation]);

  const ntpSuggestions = useMemo(() => {
    if (!query.trim()) return [];
    return buildOmniboxSuggestions({
      query,
      bookmarks,
      tabs,
      activeTabId: resolvedTabId,
      activeWorkspaceId,
      activeWorkspace,
      workspaceMap,
      remoteSuggestions,
      defaultSearchEngineId: activeEngine.id,
      customSearchEngines: allSearchEngines,
    });
  }, [
    query,
    bookmarks,
    tabs,
    resolvedTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    remoteSuggestions,
    activeEngine.id,
    allSearchEngines,
  ]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
  }, [ntpSuggestions.length, query]);

  const safeSelectedIndex =
    ntpSuggestions.length > 0 ? Math.min(selectedIndex, ntpSuggestions.length - 1) : 0;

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

  useEffect(() => {
    const onBackdropChanged = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail as BackdropId | undefined;
      if (detail && BACKDROPS.some((b) => b.id === detail)) {
        setBackdrop(detail);
      }
    };
    const onDialsChanged = (e: Event) => {
      const detail = (e as CustomEvent<{ sourceId?: string; dials?: QuickDial[] }>).detail;
      if (!detail || detail.sourceId === instanceIdRef.current) return;
      if (Array.isArray(detail.dials)) {
        setDials(detail.dials);
      }
    };
    const onStorage = (e: StorageEvent) => {
      if (e.key === BACKDROP_KEY) {
        setBackdrop(loadBackdrop());
      } else if (e.key === QUICK_DIALS_KEY) {
        setDials(loadQuickDials());
      }
    };
    window.addEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
    window.addEventListener('aether:quick-dials-changed', onDialsChanged);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
      window.removeEventListener('aether:quick-dials-changed', onDialsChanged);
      window.removeEventListener('storage', onStorage);
    };
  }, []);

  const updateWidgets = useCallback((patch: Partial<NtpWidgetConfig>) => {
    apiRef.current.settings
      .update({
        ntpWidgets: { ...widgetsRef.current, ...patch },
      })
      .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
  }, []);

  const handleApplyWallpaper = useCallback((validUrl: string) => {
    apiRef.current.settings
      .update({
        newTabPage: 'custom',
        ntpWidgets: { ...widgetsRef.current, customWallpaperUrl: validUrl },
      })
      .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
  }, []);

  const handleClearWallpaper = useCallback(() => {
    const currentNewTabPage = newTabPageSettingRef.current;
    apiRef.current.settings
      .update({
        newTabPage: currentNewTabPage === 'custom' ? 'aether' : currentNewTabPage,
        ntpWidgets: { ...widgetsRef.current, customWallpaperUrl: '' },
      })
      .catch(() => showToastRef.current(tRef.current('common.actionFailed'), 'error'));
  }, []);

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

  const handleSelectBackdrop = useCallback(
    (id: BackdropId) => {
      setBackdrop(id);
      try {
        localStorage.setItem(BACKDROP_KEY, id);
      } catch {
        // ignore
      }
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent('aether:ntp-backdrop-changed', { detail: id }));
      }
      if (widgetsRef.current.customWallpaperUrl || newTabPageSettingRef.current === 'custom') {
        handleClearWallpaper();
      }
    },
    [handleClearWallpaper]
  );

  const openUrl = useCallback(
    (url: string) => {
      void openUrlInBrowser(apiRef.current, url, {
        activeTabId: resolvedTabId,
        onError: () => showToastRef.current(tRef.current('common.actionFailed'), 'error'),
      });
    },
    [resolvedTabId]
  );

  const executeNtpSuggestion = async (item: OmniboxSuggestion) => {
    setSearchFocused(false);
    if (item.type === 'calculator') {
      try {
        await navigator.clipboard.writeText(item.url);
        showToast(`${t('common.copy')}: ${item.url}`, 'success');
      } catch {
        showToast(`= ${item.url}`, 'info');
      }
      return;
    }
    if (item.type === 'tab' && item.tabId) {
      try {
        const targetTab = tabs.find((tab) => tab.id === item.tabId);
        if (targetTab && targetTab.workspaceId !== activeWorkspaceId) {
          await api.workspaces.switch(targetTab.workspaceId);
        }
        await api.tabs.activate(item.tabId);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
      return;
    }
    openUrl(item.url);
  };

  const handleSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const q = query.trim();
    if (!q) return;

    let activeSuggestions = ntpSuggestions;
    if (latestRemoteQueryRef.current !== q && shouldFetchRemoteOmniboxSuggestions(q)) {
      const seq = ++remoteSuggestSeqRef.current;
      try {
        const freshRemote = await api.omnibox.suggest(q);
        if (remoteSuggestSeqRef.current === seq) {
          latestRemoteQueryRef.current = q;
          setRemoteSuggestions(freshRemote);
        }
        activeSuggestions = buildOmniboxSuggestions({
          query,
          bookmarks,
          tabs,
          activeTabId: resolvedTabId,
          activeWorkspaceId,
          activeWorkspace,
          workspaceMap,
          remoteSuggestions: freshRemote,
          defaultSearchEngineId: activeEngine.id,
          customSearchEngines: allSearchEngines,
        });
      } catch {
        // Fall back to local suggestions
      }
    }

    const targetIdx = hasManualSelectionRef.current
      ? Math.min(safeSelectedIndex, Math.max(0, activeSuggestions.length - 1))
      : 0;
    const chosen = activeSuggestions[targetIdx];
    if (shouldExecuteOmniboxSuggestion(chosen, hasManualSelectionRef.current, false)) {
      await executeNtpSuggestion(chosen);
      return;
    }

    if (q.startsWith('?')) {
      const forcedTerm = q.slice(1).trim();
      if (forcedTerm) {
        openUrl(buildSearchUrlForEngine(activeEngine, forcedTerm));
      }
      return;
    }

    const kwMatch = q.match(/^[@!]([a-z0-9_-]+)\s+(.+)$/i);
    if (kwMatch && kwMatch[1] && kwMatch[2]) {
      const kw = kwMatch[1].toLowerCase();
      const term = kwMatch[2].trim();
      const matched = allSearchEngines.find((eng) => eng.keyword.toLowerCase() === kw);
      if (matched && term) {
        openUrl(buildSearchUrlForEngine(matched, term));
        return;
      }
    }

    if (isDirectUrlOrBang(q)) {
      openUrl(q);
      return;
    }

    openUrl(buildSearchUrlForEngine(activeEngine, q));
  };

  const handleChangeDials = useCallback((next: QuickDial[]) => {
    setDials(next);
    saveQuickDials(next);
    if (typeof window !== 'undefined') {
      window.dispatchEvent(
        new CustomEvent('aether:quick-dials-changed', {
          detail: { sourceId: instanceIdRef.current, dials: next },
        })
      );
    }
  }, []);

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
          className="absolute bottom-4 right-4 btn-ghost w-9 h-9 rounded-full"
        >
          <SlidersHorizontal className="w-4 h-4" />
        </button>
      </div>
    );
  }

  const searchPlaceholder = t('newtab.searchPlaceholder', { engine: activeEngine.name });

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
          {/* Editorial Greeting Header or Calm Private Shield Hero */}
          {isPrivateMode ? (
            <div className="text-center space-y-2.5 select-none">
              <div className="w-12 h-12 mx-auto rounded-full bg-[var(--aether-private-bg)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] flex items-center justify-center">
                <VenetianMask className="w-6 h-6" />
              </div>
              <div className="space-y-1">
                <h1 className="text-[22px] sm:text-[26px] font-semibold tracking-tight text-chrome">
                  {t('private.ntpTitle')}
                </h1>
                <p className="text-[13px] text-chrome-secondary max-w-lg mx-auto leading-relaxed">
                  {t('private.ntpSubtitle')}
                </p>
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-end justify-between gap-4 select-none">
              {widgets.showClock ? (
                <div className="space-y-1">
                  <div className="font-mono text-[11.5px] font-semibold tracking-wider text-[var(--aether-tonal-teal)] uppercase tabular-nums">
                    {dateStr} · {timeStr}
                  </div>
                  <h1 className="font-display text-[28px] sm:text-[34px] font-bold tracking-[-0.03em] leading-tight text-chrome">
                    {greeting}
                  </h1>
                </div>
              ) : (
                <div />
              )}
              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={() => setBentoEditing((v) => !v)}
                  className={`h-9 px-3.5 rounded-[10px] text-[12.5px] font-medium inline-flex items-center gap-1.5 transition-colors ${
                    bentoEditing
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                      : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
                  }`}
                >
                  <SlidersHorizontal className="w-3.5 h-3.5" />
                  <span>{bentoEditing ? t('bento.doneEditing') : t('bento.customize')}</span>
                </button>
                <button
                  type="button"
                  onClick={() => setCustomizeOpen(true)}
                  className="h-9 px-3.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12.5px] font-semibold inline-flex items-center gap-1.5 transition-opacity"
                >
                  <Plus className="w-3.5 h-3.5" />
                  <span>{t('bento.addWidget')}</span>
                </button>
              </div>
            </div>
          )}

          {/* Single Clean Search Capsule */}
          <div className={isPrivateMode ? 'max-w-xl mx-auto' : 'w-full'}>
            <form onSubmit={handleSearch} className="relative">
              <div
                className={`aether-glass-capsule flex items-center gap-2.5 h-[46px] px-4 rounded-full border transition-[border-color,box-shadow,background-color] ${
                  isPrivateMode
                    ? 'border-[var(--aether-private-border)] focus-within:border-[var(--aether-private-accent,var(--aether-accent))] focus-within:ring-2 focus-within:ring-[var(--aether-accent-ring)]'
                    : '!bg-[var(--aether-tonal-surface-low)] !bg-none border-transparent focus-within:!bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-soft)]'
                }`}
              >
                <div ref={enginePickerRef} className="relative shrink-0">
                  <button
                    type="button"
                    aria-label={`${t('settings.defaultSearch')}: ${activeEngine.name}`}
                    aria-expanded={engineMenuOpen}
                    title={`${t('settings.defaultSearch')}: ${activeEngine.name}`}
                    onClick={() => setEngineMenuOpen((v) => !v)}
                    className="inline-flex items-center gap-1 h-7 px-2 rounded-[8px] text-[11.5px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
                  >
                    <Search className="w-3.5 h-3.5 shrink-0" />
                    <ChevronDown className="w-3 h-3 opacity-70 shrink-0" />
                  </button>

                  {engineMenuOpen && (
                    <div
                      role="menu"
                      aria-label={t('settings.defaultSearch')}
                      className="surface-popover aether-pop-in absolute left-0 top-9 z-40 w-44 rounded-[10px] bg-chrome-elevated border border-chrome-strong py-1 text-[12px]"
                    >
                      {allSearchEngines.map((eng) => {
                        const selected = eng.id === activeEngine.id;
                        return (
                          <button
                            key={eng.id}
                            type="button"
                            role="menuitemradio"
                            aria-checked={selected}
                            onClick={() => {
                              setSelectedEngineId(eng.id);
                              setEngineMenuOpen(false);
                              searchInputRef.current?.focus();
                            }}
                            className={`w-full flex items-center justify-between px-3 py-1.5 text-left transition-colors ${
                              selected
                                ? 'bg-accent-soft text-accent font-semibold'
                                : 'text-chrome hover:bg-chrome-hover'
                            }`}
                          >
                            <span className="truncate">{eng.name}</span>
                            <span className="text-[10.5px] font-mono text-chrome-muted">
                              !{eng.keyword}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>

                <input
                  ref={searchInputRef}
                  type="text"
                  value={query}
                  aria-label={searchPlaceholder}
                  onChange={(e) => {
                    setQuery(e.target.value);
                    setSearchFocused(true);
                  }}
                  onFocus={() => {
                    if (searchBlurTimerRef.current !== null) {
                      window.clearTimeout(searchBlurTimerRef.current);
                      searchBlurTimerRef.current = null;
                    }
                    setSearchFocused(true);
                  }}
                  onBlur={() => {
                    if (searchBlurTimerRef.current !== null) {
                      window.clearTimeout(searchBlurTimerRef.current);
                    }
                    searchBlurTimerRef.current = window.setTimeout(() => {
                      searchBlurTimerRef.current = null;
                      setSearchFocused(false);
                    }, 140);
                  }}
                  onKeyDown={(e) => {
                    const count = ntpSuggestions.length;
                    if (e.key === 'ArrowDown' && count > 0) {
                      e.preventDefault();
                      hasManualSelectionRef.current = true;
                      setSelectedIndex((i) => Math.min(i + 1, count - 1));
                    } else if (e.key === 'ArrowUp' && count > 0) {
                      e.preventDefault();
                      hasManualSelectionRef.current = true;
                      setSelectedIndex((i) => Math.max(i - 1, 0));
                    } else if (e.key === 'Escape') {
                      setSearchFocused(false);
                    }
                  }}
                  placeholder={searchPlaceholder}
                  className="flex-1 min-w-0 bg-transparent text-[13.5px] text-chrome outline-none placeholder:text-chrome-muted"
                />

                {query.length > 0 && (
                  <button
                    type="button"
                    aria-label={t('common.clear')}
                    title={t('common.clear')}
                    onClick={() => setQuery('')}
                    className="btn-ghost w-7 h-7 shrink-0"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                )}

                {query.trim().length > 0 ? (
                  <button
                    type="submit"
                    aria-label={t('common.go')}
                    title={t('common.go')}
                    className="inline-flex items-center justify-center w-7 h-7 rounded-[8px] bg-accent text-[var(--aether-accent-fg)] hover:opacity-90 active:scale-95 transition-[opacity,transform] shrink-0"
                  >
                    <ArrowRight className="w-3.5 h-3.5" />
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => setCommandPaletteOpen(true)}
                    title={`${t('menu.commandPalette')} (${commandPaletteShortcut})`}
                    className="hidden sm:inline-flex items-center aether-kbd hover:text-chrome hover:border-chrome-strong transition-colors shrink-0"
                  >
                    {commandPaletteShortcut}
                  </button>
                )}
              </div>

              {searchFocused && query.trim().length > 0 && ntpSuggestions.length > 0 && (
                <OmniboxSuggestions
                  topClassName="top-[52px]"
                  suggestions={ntpSuggestions}
                  selectedIndex={safeSelectedIndex}
                  inputValue={query}
                  activeWorkspaceId={activeWorkspaceId}
                  workspaceMap={workspaceMap}
                  onSelect={(item) => void executeNtpSuggestion(item)}
                  onHover={(idx) => {
                    hasManualSelectionRef.current = true;
                    setSelectedIndex(idx);
                  }}
                />
              )}
            </form>
          </div>

          {isPrivateMode ? (
            <div className="max-w-2xl mx-auto space-y-4">
              {/* Calm 2-Column Shield Summary (Semantic --aether-private-* / --aether-surface tokens, AAA HC safe) */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <section className="rounded-[12px] border border-chrome bg-chrome-surface p-4 space-y-2.5">
                  <div className="flex items-center gap-2 text-[13px] font-semibold text-chrome">
                    <ShieldCheck className="w-4 h-4 text-[var(--aether-private-fg)] shrink-0" />
                    <span>{t('private.wontSaveTitle')}</span>
                  </div>
                  <ul className="space-y-2 text-[12px] text-chrome-secondary">
                    <li className="flex items-start gap-2.5">
                      <History className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveHistory')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Cookie className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveCookies')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <FileText className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveForms')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Bot className="w-3.5 h-3.5 text-[var(--aether-private-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveAi')}</span>
                    </li>
                  </ul>
                </section>

                <section className="rounded-[12px] border border-chrome bg-chrome-surface p-4 space-y-2.5">
                  <div className="flex items-center gap-2 text-[13px] font-semibold text-chrome">
                    <Eye className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
                    <span>{t('private.stillVisibleTitle')}</span>
                  </div>
                  <ul className="space-y-2 text-[12px] text-chrome-secondary">
                    <li className="flex items-start gap-2.5">
                      <Globe className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.visibleSites')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Building2 className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.visibleNetwork')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Wifi className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0 mt-0.5" />
                      <span>{t('private.visibleIsp')}</span>
                    </li>
                  </ul>
                </section>
              </div>

              {/* Single Clean Tor Tunnel Action */}
              <div className="flex flex-col sm:flex-row items-center justify-between gap-3 px-4 py-3 rounded-[12px] border border-chrome bg-chrome-surface">
                <p className="text-[12px] text-chrome-secondary leading-snug">
                  {t('private.torHint')}
                </p>
                <button
                  type="button"
                  onClick={() => setActivePopover('tunnel')}
                  className="inline-flex items-center gap-1.5 h-8 px-3.5 rounded-[8px] bg-[var(--aether-private-bg)] hover:bg-[var(--aether-private-bg-hover)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] text-[12px] font-semibold transition-colors shrink-0"
                >
                  <GlobeLock className="w-3.5 h-3.5" />
                  <span>{t('private.openTunnel')}</span>
                </button>
              </div>
            </div>
          ) : (
            <div className="space-y-6">
              {/* Frameless Quick Dials directly on canvas */}
              {widgets.showSpeedDial && (
                <QuickDialGrid
                  dials={dials}
                  onChangeDials={handleChangeDials}
                  onOpenUrl={openUrl}
                />
              )}

              {/* Customizable Bento Widget Grid */}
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
                  if (prompt) {
                    setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
                  }
                  setSidebarPanel('ai');
                }}
              />

              {/* Optional Jump Back In Strip (only when ntpWidgets.showRecent === true; default hidden) */}
              {showRecentStrip && (recentHistory.length > 0 || closedTabs.length > 0) && (
                <section className="max-w-2xl mx-auto space-y-2">
                  <div className="flex items-center justify-between gap-2 text-[11.5px] text-chrome-muted px-1">
                    <span className="font-medium">{t('newtab.jumpBackIn')}</span>
                    <div className="flex items-center gap-3">
                      {closedTabs.length > 0 && (
                        <button
                          type="button"
                          onClick={() =>
                            void api.tabs
                              .reopenClosed()
                              .catch(() => showToast(t('common.actionFailed'), 'error'))
                          }
                          className="inline-flex items-center gap-1 text-[11px] font-medium text-accent hover:underline"
                        >
                          <RotateCcw className="w-3 h-3" />
                          {t('newtab.reopen')}
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => openInternalPage('history')}
                        className="text-[11px] font-medium text-accent hover:underline"
                      >
                        {t('menu.history')}
                      </button>
                    </div>
                  </div>
                  <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                    {recentHistory.slice(0, 4).map((entry) => (
                      <button
                        key={entry.id}
                        type="button"
                        onClick={() => openUrl(entry.url)}
                        className="flex items-center gap-2 px-2.5 py-2 rounded-[8px] hover:bg-chrome-hover text-left transition-colors"
                      >
                        {isSafeChromeImageSrc(entry.favicon) && !failedFavicons[`hist-${entry.id}`] ? (
                          <img
                            src={entry.favicon}
                            alt=""
                            onError={() =>
                              setFailedFavicons((prev) => ({
                                ...prev,
                                [`hist-${entry.id}`]: true,
                              }))
                            }
                            className="w-4 h-4 rounded-sm shrink-0 object-contain"
                          />
                        ) : (
                          <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
                        )}
                        <span className="text-[12px] text-chrome-secondary hover:text-chrome truncate">
                          {entry.title || getHostname(entry.url) || entry.url}
                        </span>
                      </button>
                    ))}
                  </div>
                </section>
              )}

              {/* Optional Scratchpad Quick Notes */}
              {widgets.showNotes && activeNote && (
                <section className="max-w-xl mx-auto rounded-[12px] border border-chrome bg-chrome-surface p-3.5 space-y-2">
                  <div className="flex items-center justify-between gap-2 text-[12px]">
                    <span className="font-semibold tracking-tight flex items-center gap-2 text-chrome">
                      <StickyNote className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
                      {t('notes.title')}
                    </span>
                    <div className="flex items-center gap-2">
                      {notesState.notes.length > 1 && (
                        <select
                          aria-label={t('notes.title')}
                          value={activeNote.id}
                          onChange={(e) => handleSelectNote(e.target.value)}
                          className="px-2 py-1 rounded-[6px] bg-chrome-input border border-chrome text-[11px] text-chrome max-w-[160px] truncate focus-visible:outline-none focus-visible:border-accent"
                        >
                          {notesState.notes.map((note) => (
                            <option key={note.id} value={note.id}>
                              {getDisplayNoteTitle(note, t('notes.untitled'))}
                            </option>
                          ))}
                        </select>
                      )}
                      {noteSaved && (
                        <span className="px-2 py-0.5 rounded-full bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10.5px] font-medium">
                          {t('notes.saved')}
                        </span>
                      )}
                    </div>
                  </div>
                  <textarea
                    rows={2}
                    aria-label={t('notes.title')}
                    readOnly={!notesLoaded}
                    value={activeNote.content}
                    onChange={(e) => handleNoteChange(e.target.value)}
                    onBlur={() => {
                      if (notesLoadedRef.current) {
                        void notesSaverRef.current.flush();
                      }
                    }}
                    placeholder={t('notes.placeholder')}
                    className="aether-input w-full text-[12.5px] leading-relaxed resize-y"
                  />
                </section>
              )}
            </div>
          )}
        </div>

        {/* Quiet Bottom Bar: Left Whisper Telemetry + Right Subtle Customize Trigger */}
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
                  className="p-0.5 rounded-[4px] hover:bg-chrome-hover hover:text-chrome"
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
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-[8px] text-[11.5px] font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors shrink-0"
            >
              <Palette className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">{t('newtab.customize')}</span>
            </button>
          )}
        </div>
      </div>

      {/* Slide-over Customizer Drawer */}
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
