import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ArrowRight,
  Bookmark,
  Bot,
  Building2,
  Clock,
  Command,
  Cookie,
  Download,
  Eye,
  FileText,
  Globe,
  GlobeLock,
  History,
  KeyRound,
  Layers,
  Lock,
  Palette,
  RotateCcw,
  Search,
  Settings,
  Shield,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  StickyNote,
  VenetianMask,
  Wifi,
  X,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type {
  ChromeStyleMode,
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
  fuzzyMatch,
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
} from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';
import { getGroupColorHex } from '../../utils/theme';
import {
  createNotesSaveController,
  getDisplayNoteTitle,
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
  type NotesStateV2,
} from '../../utils/notesUtils';
import { getLocalizedWorkspaceName } from '../TabItem';
import { OmniboxSuggestions } from '../omnibox/OmniboxSuggestions';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
} from '../omnibox/omniboxUtils';
import { NtpCustomizer } from './newtab/NtpCustomizer';
import { NtpQuickControls } from './newtab/NtpQuickControls';
import { NtpTelemetryBar } from './newtab/NtpTelemetryBar';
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

export { validateCustomWallpaperUrl } from './newtab/ntpTypes';

type NexusMode = 'search' | 'ai' | 'tabs';
const AI_PENDING_PROMPT_KEY = 'aether.ai.pendingPrompt';

export const NewTabPage: React.FC<{ tabId?: string | null }> = ({ tabId }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { setCommandPaletteOpen, setSidebarPanel, setActivePopover, setZenMode } = useOverlayCore();
  const {
    tabs,
    workspaceTabs,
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
  const widgets: NtpWidgetConfig = useMemo(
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

  const [nexusMode, setNexusMode] = useState<NexusMode>('search');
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
  const [now, setNow] = useState(() => new Date());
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
    if (isPrivateMode) return;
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
        if (unique.length >= 6) break;
      }
      setRecentHistory(unique);
      setClosedTabs(closed.slice(0, 2));
    });
    return () => {
      active = false;
    };
  }, [api, isPrivateMode, activeWorkspace?.strictIsolation, activeWorkspaceId]);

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
    if (nexusMode !== 'search' || !searchFocused || !q || q.startsWith('?')) {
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
  }, [api, query, searchFocused, nexusMode, activeWorkspaceId, activeWorkspace?.strictIsolation]);

  const ntpSuggestions = useMemo(() => {
    if (nexusMode !== 'search' || !query.trim()) return [];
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
    nexusMode,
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

  const matchingTabs = useMemo(() => {
    if (nexusMode !== 'tabs') return [];
    const q = query.trim();
    const candidates = tabs.filter((tab) => tab.id !== resolvedTabId);
    if (!q) return candidates.slice(0, 6);
    return candidates
      .map((tab) => ({
        tab,
        score: Math.max(fuzzyMatch(q, tab.title || ''), fuzzyMatch(q, tab.url) * 0.8),
      }))
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 6)
      .map((x) => x.tab);
  }, [nexusMode, query, tabs, resolvedTabId]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
  }, [ntpSuggestions.length, matchingTabs.length, query, nexusMode]);

  const safeSelectedIndex =
    nexusMode === 'tabs'
      ? matchingTabs.length > 0
        ? Math.min(selectedIndex, matchingTabs.length - 1)
        : 0
      : ntpSuggestions.length > 0
        ? Math.min(selectedIndex, ntpSuggestions.length - 1)
        : 0;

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

    if (nexusMode === 'ai') {
      if (q) {
        if (isPrivateMode) {
          setPrivatePendingAiPrompt(q);
        } else {
          try {
            sessionStorage.setItem(AI_PENDING_PROMPT_KEY, q);
          } catch {
            // ignore
          }
        }
        if (typeof window !== 'undefined') {
          window.dispatchEvent(new CustomEvent('aether:ai-prefill', { detail: q }));
        }
      }
      setQuery('');
      setSidebarPanel('ai');
      return;
    }

    if (nexusMode === 'tabs') {
      const target = matchingTabs[safeSelectedIndex] ?? matchingTabs[0];
      if (target) {
        try {
          if (target.workspaceId !== activeWorkspaceId) {
            await api.workspaces.switch(target.workspaceId);
          }
          await api.tabs.activate(target.id);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      }
      return;
    }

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

  const switchShellLayout = (mode: ChromeStyleMode) => {
    const tabLayout = mode === 'spatial' ? 'vertical' : 'horizontal';
    void api.settings
      .update({ chromeStyle: mode, tabLayout })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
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

  const activeBackdrop = BACKDROPS.find((b) => b.id === backdrop) ?? BACKDROPS[0]!;
  const wsColorHex = activeWorkspace ? getGroupColorHex(activeWorkspace.color) : '#6366f1';
  const currentShellMode: ChromeStyleMode =
    settings.tabLayout === 'vertical'
      ? 'spatial'
      : settings.chromeStyle === 'classic'
        ? 'classic'
        : 'island';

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
          className="absolute bottom-4 right-4 surface-specular btn-ghost w-9 h-9 rounded-full bg-chrome-surface border border-chrome flex"
        >
          <SlidersHorizontal className="w-4 h-4" />
        </button>
      </div>
    );
  }

  const nexusPlaceholder =
    nexusMode === 'ai'
      ? t('newtab.aiPromptPlaceholder')
      : nexusMode === 'tabs'
        ? t('newtab.tabsPlaceholder')
        : t('newtab.searchPlaceholder', { engine: activeEngine.name });

  const showTelemetryCard = widgets.showShieldStats || widgets.showEcoStats;

  return (
    <div
      data-private-ntp={isPrivateMode ? 'true' : undefined}
      className={`aether-ntp-stage relative h-full overflow-hidden ${
        isPrivateMode
          ? 'aether-private-ntp text-slate-100'
          : `bg-chrome-bg ${
              effectiveWallpaperUrl || activeBackdrop.backgroundImage
                ? ''
                : activeBackdrop.id === 'aurora' || activeBackdrop.id === 'accent-sync'
                  ? 'aether-ntp-glass-bg'
                  : activeBackdrop.className
            } text-chrome`
      }`}
      style={
        isPrivateMode
          ? {
              background:
                'radial-gradient(ellipse 80% 55% at 50% 0%, rgba(124, 58, 237, 0.24), transparent 70%), radial-gradient(ellipse 60% 45% at 85% 95%, rgba(91, 33, 182, 0.16), transparent 65%), #0c0a14',
            }
          : effectiveWallpaperUrl
            ? {
                backgroundImage: toCssBackgroundImageUrl(effectiveWallpaperUrl),
                backgroundSize: 'cover',
                backgroundPosition: 'center',
                backgroundRepeat: 'no-repeat',
              }
            : activeBackdrop.backgroundImage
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

      <div className="relative z-10 h-full overflow-y-auto flex flex-col justify-between px-5 sm:px-8 py-3 sm:py-4">
        <div className="max-w-4xl w-full mx-auto space-y-3.5 sm:space-y-4 my-auto py-1">
          {/* Top Floating Shell Switcher & Workspace Pill */}
          <div className="flex flex-wrap items-center justify-center gap-2 select-none">
            <button
              type="button"
              onClick={() => setActivePopover('workspace')}
              className="aether-ntp-surface inline-flex items-center gap-2 h-8 px-3 rounded-full border border-chrome text-[11.5px] font-semibold text-chrome hover:border-chrome-strong transition-[background-color,border-color,color,transform] active:scale-[0.98]"
            >
              <span
                className="w-2 h-2 rounded-full shrink-0"
                style={{ backgroundColor: wsColorHex }}
              />
              <span>{getLocalizedWorkspaceName(activeWorkspace, t)}</span>
              <span className="text-chrome-muted font-normal tabular-nums">
                · {t('newtab.openTabsCount', { count: workspaceTabs.length })}
              </span>
            </button>

            <div className="aether-ntp-surface hidden sm:inline-flex items-center p-0.5 gap-0.5 rounded-full border border-chrome text-[11px]">
              {(
                [
                  { id: 'island', label: t('controlCenter.layoutTopGlass') },
                  { id: 'classic', label: t('shell.classic') },
                  { id: 'spatial', label: t('controlCenter.layoutVertical') },
                ] as const
              ).map((mode) => {
                const active = currentShellMode === mode.id;
                return (
                  <button
                    key={mode.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => switchShellLayout(mode.id)}
                    className={`px-3 py-1 rounded-full font-medium transition-[background-color,color,transform] active:scale-[0.97] ${
                      active
                        ? 'bg-accent text-[var(--aether-accent-fg)] font-semibold shadow-sm'
                        : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                    }`}
                  >
                    {mode.label}
                  </button>
                );
              })}
              <button
                type="button"
                onClick={() => setZenMode(true)}
                className="px-3 py-1 rounded-full font-medium text-chrome-muted hover:text-accent hover:bg-chrome-hover transition-[background-color,color,transform] active:scale-[0.97]"
              >
                {t('menu.zenShort')}
              </button>
            </div>
          </div>

          {/* Centered Incognito Hero or Liquid Glass Clock & Greeting Hero */}
          {isPrivateMode ? (
            <div className="text-center space-y-2.5 select-none">
              <div className="w-14 h-14 mx-auto rounded-full bg-violet-500/20 border border-violet-400/40 text-violet-200 flex items-center justify-center shadow-[0_0_40px_rgba(139,92,246,0.28)]">
                <VenetianMask className="w-7 h-7 text-violet-200" />
              </div>
              <div className="space-y-1">
                <h1 className="text-2xl sm:text-3xl font-bold tracking-tight text-white">
                  {t('private.ntpTitle')}
                </h1>
                <p className="text-[13.5px] text-violet-200/80 max-w-xl mx-auto leading-relaxed">
                  {t('private.ntpSubtitle')}
                </p>
              </div>
            </div>
          ) : (
            widgets.showClock && (
              <div className="text-center space-y-1 select-none">
                <div className="text-5xl sm:text-6xl font-extralight tracking-[-0.04em] tabular-nums leading-none text-chrome">
                  {timeStr}
                </div>
                <div className="inline-flex items-center justify-center gap-2 text-[13px] text-chrome-secondary font-medium tracking-tight">
                  <span>{greeting}</span>
                  <span aria-hidden="true" className="opacity-45">
                    ·
                  </span>
                  <span className="capitalize">{dateStr}</span>
                </div>
              </div>
            )
          )}

          {/* Centered Multi-Mode Command Nexus */}
          <div className="max-w-2xl mx-auto space-y-2">
            <div className="flex items-center justify-center gap-1.5 flex-wrap">
              {(
                [
                  {
                    id: 'search',
                    label: t('newtab.modeSearch'),
                    icon: <Search className="w-3.5 h-3.5" />,
                  },
                  {
                    id: 'ai',
                    label: t('newtab.modeAi'),
                    icon: <Bot className="w-3.5 h-3.5" />,
                  },
                  {
                    id: 'commands',
                    label: t('newtab.modeCommands'),
                    icon: <Command className="w-3.5 h-3.5" />,
                  },
                  {
                    id: 'tabs',
                    label: `${t('newtab.modeTabs')} (${tabs.length})`,
                    icon: <Layers className="w-3.5 h-3.5" />,
                  },
                ] as const
              ).map((m) => {
                const active = m.id !== 'commands' && nexusMode === m.id;
                return (
                  <button
                    key={m.id}
                    type="button"
                    aria-pressed={m.id === 'commands' ? undefined : active}
                    onClick={() => {
                      if (m.id === 'commands') {
                        setCommandPaletteOpen(true);
                      } else {
                        setNexusMode(m.id);
                        if (m.id === 'tabs') {
                          setSearchFocused(true);
                          window.requestAnimationFrame(() => searchInputRef.current?.focus());
                        }
                      }
                    }}
                    className={`inline-flex items-center gap-1.5 h-7 px-3 rounded-full border text-[11.5px] font-medium transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
                      active
                        ? 'bg-accent-soft border-accent text-accent font-semibold'
                        : 'aether-ntp-surface border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
                    }`}
                  >
                    {m.icon}
                    <span>{m.label}</span>
                  </button>
                );
              })}
            </div>

            <form onSubmit={handleSearch} className="relative">
              <div
                className={`aether-glass-capsule flex items-center gap-2 h-[50px] px-4 rounded-2xl border transition-[border-color,box-shadow,background-color] ${
                  isPrivateMode
                    ? 'border-violet-400/35 bg-violet-950/35 focus-within:border-violet-400 focus-within:ring-2 focus-within:ring-violet-500/30'
                    : 'border-chrome-strong focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-soft)]'
                }`}
              >
                {nexusMode === 'search' ? (
                  <>
                    <select
                      aria-label={t('settings.defaultSearch')}
                      value={activeEngine.id}
                      onChange={(e) => setSelectedEngineId(e.target.value)}
                      className="h-8 px-2.5 rounded-xl bg-chrome-surface/80 border border-chrome text-[11.5px] font-semibold text-chrome focus:border-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)] cursor-pointer max-w-[128px] truncate shrink-0 hover:bg-chrome-hover transition-colors"
                    >
                      {allSearchEngines.map((eng) => (
                        <option key={eng.id} value={eng.id}>
                          {eng.name}
                        </option>
                      ))}
                    </select>
                    <span
                      aria-hidden="true"
                      className="w-px h-5 bg-[var(--aether-border-strong)] shrink-0"
                    />
                    <Search className="w-4 h-4 text-chrome-muted shrink-0 ml-0.5" />
                  </>
                ) : nexusMode === 'ai' ? (
                  <span className="flex items-center justify-center w-8 h-8 rounded-xl bg-accent-soft text-accent shrink-0">
                    <Sparkles className="w-4 h-4" />
                  </span>
                ) : (
                  <span className="flex items-center justify-center w-8 h-8 rounded-xl bg-accent-soft text-accent shrink-0">
                    <Layers className="w-4 h-4" />
                  </span>
                )}

                <input
                  ref={searchInputRef}
                  type="text"
                  value={query}
                  aria-label={nexusPlaceholder}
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
                    const count =
                      nexusMode === 'tabs' ? matchingTabs.length : ntpSuggestions.length;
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
                  placeholder={nexusPlaceholder}
                  className="flex-1 min-w-0 bg-transparent text-[14px] text-chrome outline-none placeholder:text-chrome-muted"
                />

                {query.length > 0 && (
                  <button
                    type="button"
                    aria-label={t('common.clear')}
                    title={t('common.clear')}
                    onClick={() => setQuery('')}
                    className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome shrink-0"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                )}

                {query.trim().length > 0 || nexusMode === 'ai' ? (
                  <button
                    type="submit"
                    aria-label={t('common.go')}
                    title={t('common.go')}
                    className={`inline-flex items-center justify-center w-8 h-8 rounded-xl hover:opacity-90 active:scale-95 transition-[opacity,transform] shrink-0 ${
                      isPrivateMode
                        ? 'bg-violet-500 text-white'
                        : 'bg-accent text-[var(--aether-accent-fg)]'
                    }`}
                  >
                    <ArrowRight className="w-4 h-4" />
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => setCommandPaletteOpen(true)}
                    title={`${t('menu.commandPalette')} (${commandPaletteShortcut})`}
                    className="hidden sm:inline-flex items-center px-2 py-1 rounded-lg bg-chrome-surface/80 border border-chrome text-[11px] font-mono text-chrome-muted hover:text-chrome hover:border-accent active:scale-95 transition-[background-color,border-color,color,transform] shrink-0"
                  >
                    {commandPaletteShortcut}
                  </button>
                )}
              </div>

              {nexusMode === 'search' &&
                searchFocused &&
                query.trim().length > 0 &&
                ntpSuggestions.length > 0 && (
                  <OmniboxSuggestions
                    topClassName="top-[56px]"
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

              {nexusMode === 'tabs' && searchFocused && (
                <div
                  onKeyDown={(e) => {
                    if (e.key === 'Escape') {
                      setSearchFocused(false);
                    }
                  }}
                  className="aether-glass-popover mt-2 rounded-2xl border border-chrome p-1.5 space-y-0.5"
                >
                  {matchingTabs.length === 0 ? (
                    <div className="py-4 text-center text-[12px] text-chrome-muted">
                      {t('switcher.noMatches')}
                    </div>
                  ) : (
                    matchingTabs.map((tab, idx) => {
                      const ws = workspaceMap.get(tab.workspaceId);
                      const wsHex = ws ? getGroupColorHex(ws.color) : '#6366f1';
                      const selected = idx === safeSelectedIndex;
                      return (
                        <button
                          key={tab.id}
                          type="button"
                          onMouseDown={(e) => e.preventDefault()}
                          onClick={async () => {
                            setSearchFocused(false);
                            try {
                              if (tab.workspaceId !== activeWorkspaceId) {
                                await api.workspaces.switch(tab.workspaceId);
                              }
                              await api.tabs.activate(tab.id);
                            } catch {
                              showToast(t('common.actionFailed'), 'error');
                            }
                          }}
                          className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-left transition-colors ${
                            selected ? 'bg-accent-soft text-chrome' : 'hover:bg-chrome-hover'
                          }`}
                        >
                          {isSafeChromeImageSrc(tab.favicon) && !failedFavicons[`tab-${tab.id}`] ? (
                            <img
                              src={tab.favicon}
                              alt=""
                              onError={() =>
                                setFailedFavicons((prev) => ({ ...prev, [`tab-${tab.id}`]: true }))
                              }
                              className="w-4 h-4 rounded-sm shrink-0 object-contain"
                            />
                          ) : (
                            <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
                          )}
                          <div className="min-w-0 flex-1">
                            <div className="text-[12.5px] font-medium truncate">
                              {tab.title || tab.url}
                            </div>
                            <div className="text-[10.5px] text-chrome-muted truncate">
                              {getHostname(tab.url) || tab.url}
                            </div>
                          </div>
                          {ws && (
                            <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome text-[10px] text-chrome-muted shrink-0">
                              <span
                                className="w-1.5 h-1.5 rounded-full"
                                style={{ backgroundColor: wsHex }}
                              />
                              {getLocalizedWorkspaceName(ws, t)}
                            </span>
                          )}
                        </button>
                      );
                    })
                  )}
                </div>
              )}
            </form>
          </div>

          {isPrivateMode ? (
            <div className="max-w-3xl mx-auto space-y-3">
              {/* 2-Column Private Browsing Transparency Card */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <section className="rounded-2xl border border-violet-400/25 bg-violet-950/35 p-4 space-y-2.5">
                  <div className="flex items-center gap-2 text-[13px] font-semibold text-violet-100">
                    <ShieldCheck className="w-4 h-4 text-violet-300 shrink-0" />
                    <span>{t('private.wontSaveTitle')}</span>
                  </div>
                  <ul className="space-y-2.5 text-[12px] text-violet-100/85">
                    <li className="flex items-start gap-2.5">
                      <History className="w-3.5 h-3.5 text-violet-300 shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveHistory')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Cookie className="w-3.5 h-3.5 text-violet-300 shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveCookies')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <FileText className="w-3.5 h-3.5 text-violet-300 shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveForms')}</span>
                    </li>
                    <li className="flex items-start gap-2.5">
                      <Bot className="w-3.5 h-3.5 text-violet-300 shrink-0 mt-0.5" />
                      <span>{t('private.wontSaveAi')}</span>
                    </li>
                  </ul>
                </section>

                <section className="rounded-2xl border border-violet-400/25 bg-violet-950/35 p-4 flex flex-col justify-between gap-2.5">
                  <div className="space-y-2.5">
                    <div className="flex items-center gap-2 text-[13px] font-semibold text-violet-100">
                      <Eye className="w-4 h-4 text-amber-300 shrink-0" />
                      <span>{t('private.stillVisibleTitle')}</span>
                    </div>
                    <ul className="space-y-2.5 text-[12px] text-violet-100/85">
                      <li className="flex items-start gap-2.5">
                        <Globe className="w-3.5 h-3.5 text-amber-300/90 shrink-0 mt-0.5" />
                        <span>{t('private.visibleSites')}</span>
                      </li>
                      <li className="flex items-start gap-2.5">
                        <Building2 className="w-3.5 h-3.5 text-amber-300/90 shrink-0 mt-0.5" />
                        <span>{t('private.visibleNetwork')}</span>
                      </li>
                      <li className="flex items-start gap-2.5">
                        <Wifi className="w-3.5 h-3.5 text-amber-300/90 shrink-0 mt-0.5" />
                        <span>{t('private.visibleIsp')}</span>
                      </li>
                    </ul>
                  </div>

                  <div className="pt-3 border-t border-violet-400/20 space-y-2.5">
                    <p className="text-[11.5px] text-violet-200/75 leading-relaxed">
                      {t('private.torHint')}
                    </p>
                    <button
                      type="button"
                      onClick={() => setActivePopover('tunnel')}
                      className="inline-flex items-center gap-1.5 h-8 px-3 rounded-xl bg-violet-500/20 hover:bg-violet-500/30 border border-violet-400/35 text-violet-100 text-[12px] font-semibold transition-colors"
                    >
                      <GlobeLock className="w-3.5 h-3.5 text-violet-300" />
                      <span>{t('private.openTunnel')}</span>
                    </button>
                  </div>
                </section>
              </div>

              {/* Integrated Ephemeral Session & Active Shield Bar */}
              <div className="rounded-2xl border border-violet-400/20 bg-violet-950/25 px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-[13px] font-bold text-white">
                      {t('newtab.privateBannerTitle')}
                    </span>
                    <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-violet-500/20 text-violet-200 border border-violet-400/30 text-[11px] font-semibold">
                      <Lock className="w-3 h-3" />
                      {t('containers.ephemeralBadge')}
                    </span>
                  </div>
                  <p className="text-[11.5px] text-violet-200/75 leading-relaxed">
                    {t('newtab.privateBannerDesc')}
                  </p>
                </div>
                <div className="flex items-center gap-2 flex-wrap shrink-0 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-violet-950/50 border border-violet-400/25 font-medium text-violet-100">
                    <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                    <span>{t('shield.active')}</span>
                  </span>
                  <span className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-violet-950/50 border border-violet-400/25 font-medium text-violet-100">
                    <Lock className="w-3.5 h-3.5 text-violet-300 shrink-0" />
                    <span>{t('shield.block3pCookies')}</span>
                  </span>
                </div>
              </div>
            </div>
          ) : (
            <div className="space-y-3">
              {/* Centered Quick Dials */}
              {widgets.showSpeedDial && (
                <section className="aether-ntp-surface rounded-2xl border border-chrome p-3.5 sm:p-4">
                  <QuickDialGrid
                    dials={dials}
                    onChangeDials={handleChangeDials}
                    onOpenUrl={openUrl}
                  />
                </section>
              )}

              {/* 3-Column Jump Back In Cards */}
              <section className="aether-ntp-surface rounded-2xl border border-chrome p-3.5 sm:p-4 space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-2 text-[12.5px] font-semibold tracking-tight text-chrome">
                    <History className="w-3.5 h-3.5 text-accent" />
                    {t('newtab.jumpBackIn')}
                  </span>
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

                {recentHistory.length === 0 ? (
                  <p className="text-[11.5px] text-chrome-muted py-1">
                    {t('newtab.noRecentHistory')}
                  </p>
                ) : (
                  <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2">
                    {recentHistory.slice(0, 6).map((entry) => (
                      <button
                        key={entry.id}
                        type="button"
                        onClick={() => openUrl(entry.url)}
                        className="surface-specular flex items-center gap-2.5 px-3 py-2 rounded-xl bg-chrome-surface/70 hover:bg-chrome-hover hover:border-chrome-strong border border-chrome text-left transition-[background-color,border-color,transform] active:scale-[0.985]"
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
                        <div className="min-w-0 flex-1">
                          <div className="text-[12px] font-medium text-chrome truncate">
                            {entry.title || getHostname(entry.url) || entry.url}
                          </div>
                          <div className="text-[10.5px] text-chrome-muted truncate">
                            {getHostname(entry.url)}
                          </div>
                        </div>
                      </button>
                    ))}
                  </div>
                )}
              </section>

              {/* Single-Row Studio Pulse Bar */}
              {showTelemetryCard && <NtpQuickControls />}

              {/* Scratchpad Quick Notes Card */}
              {widgets.showNotes && activeNote && (
                <section className="aether-ntp-surface rounded-2xl border border-chrome p-3.5 sm:p-4 space-y-2">
                  <div className="flex items-center justify-between gap-2 text-[12.5px]">
                    <span className="font-semibold tracking-tight flex items-center gap-2 text-chrome">
                      <StickyNote className="w-4 h-4 text-[var(--aether-warning-fg)]" />
                      {t('notes.title')}
                    </span>
                    <div className="flex items-center gap-2">
                      {notesState.notes.length > 1 && (
                        <select
                          aria-label={t('notes.title')}
                          value={activeNote.id}
                          onChange={(e) => handleSelectNote(e.target.value)}
                          className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] text-chrome max-w-[170px] truncate focus-visible:outline-none focus-visible:border-accent"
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
                    className="w-full px-3.5 py-2.5 rounded-xl bg-chrome-surface/65 border border-chrome text-[12.5px] leading-relaxed outline-none focus:border-accent focus:bg-chrome-surface/85 focus:ring-2 focus:ring-[var(--aether-accent-ring)] transition-[border-color,background-color,box-shadow] resize-y"
                  />
                </section>
              )}
            </div>
          )}
        </div>

        {/* Unified Bottom Dock: Quick Pages + Telemetry + Customizer */}
        <div
          data-ntp-dock="true"
          className="relative z-10 max-w-4xl w-full mx-auto pt-2.5 pb-0.5 flex flex-wrap items-center justify-center gap-2"
        >
          {!isPrivateMode && (
            <div className="aether-ntp-surface inline-flex items-center gap-0.5 px-1.5 h-8 rounded-full border border-chrome">
              {(
                [
                  { id: 'bookmarks', label: t('menu.bookmarks'), icon: <Bookmark className="w-3.5 h-3.5" /> },
                  { id: 'history', label: t('menu.history'), icon: <Clock className="w-3.5 h-3.5" /> },
                  { id: 'downloads', label: t('menu.downloads'), icon: <Download className="w-3.5 h-3.5" /> },
                  { id: 'vault', label: t('menu.vault'), icon: <KeyRound className="w-3.5 h-3.5" /> },
                  { id: 'performance', label: t('menu.performance'), icon: <Activity className="w-3.5 h-3.5" /> },
                  { id: 'settings', label: t('menu.settings'), icon: <Settings className="w-3.5 h-3.5" /> },
                ] as const
              ).map((nav) => (
                <button
                  key={nav.id}
                  type="button"
                  title={nav.label}
                  aria-label={nav.label}
                  onClick={() => void openInternalPage(nav.id)}
                  className="btn-ghost w-7 h-7 rounded-full"
                >
                  {nav.icon}
                </button>
              ))}
            </div>
          )}

          {bookmarks.length === 0 && !importCtaDismissed && !isPrivateMode && (
            <div className="surface-specular inline-flex items-center gap-1.5 pl-3 pr-1.5 h-8 rounded-full bg-chrome-surface/90 border border-chrome text-[11.5px] text-chrome-muted">
              <button
                type="button"
                onClick={() => openInternalPage('settings?section=import')}
                className="inline-flex items-center gap-1.5 hover:text-chrome transition-colors font-medium"
              >
                <Download className="w-3.5 h-3.5 text-accent shrink-0" />
                <span>{t('importer.importBtn')}</span>
              </button>
              <button
                type="button"
                aria-label={t('common.dismiss')}
                title={t('common.dismiss')}
                onClick={dismissImportCta}
                className="p-1 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )}

          <NtpTelemetryBar
            ecoLabel={ecoLabel}
            showShieldStats={widgets.showShieldStats}
            showEcoStats={widgets.showEcoStats}
            onOpenInternalPage={openInternalPage}
          />

          {!isPrivateMode && (
            <button
              type="button"
              aria-label={t('newtab.customize')}
              title={t('newtab.customize')}
              aria-expanded={customizeOpen}
              onClick={() => setCustomizeOpen((v) => !v)}
              className="surface-specular inline-flex items-center gap-1.5 h-8 px-3 rounded-full bg-chrome-surface/90 border border-chrome hover:border-chrome-strong hover:bg-chrome-hover text-[11.5px] font-medium text-chrome-secondary hover:text-chrome transition-colors shrink-0"
            >
              <Palette className="w-3.5 h-3.5 text-accent" />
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
