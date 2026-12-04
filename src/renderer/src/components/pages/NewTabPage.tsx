import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Command,
  Download,
  Search,
  Shield,
  SlidersHorizontal,
  Sparkles,
  StickyNote,
  X,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import type { NtpWidgetConfig, OmniboxSuggestion } from '@shared/types';
import {
  useBookmarks,
  useMetrics,
  useOverlay,
  useSettings,
  useShieldStats,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { OmniboxSuggestions } from '../omnibox/OmniboxSuggestions';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  shouldFetchRemoteOmniboxSuggestions,
} from '../omnibox/omniboxUtils';
import { NtpCustomizer } from './newtab/NtpCustomizer';
import { NtpTelemetryBar, NtpTelemetryCards } from './newtab/NtpTelemetryBar';
import { QuickDialGrid } from './newtab/QuickDialGrid';
import {
  BACKDROP_KEY,
  BACKDROPS,
  IMPORT_CTA_DISMISSED_KEY,
  ONBOARDING_DISMISSED_KEY,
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

export const NewTabPage: React.FC = () => {
  const { api, settings } = useSettings();
  const { shieldStats } = useShieldStats();
  const { metrics } = useMetrics();
  const { showToast } = useToast();
  const { setCommandPaletteOpen } = useOverlay();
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
  const { t } = useI18n();

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const widgets: NtpWidgetConfig = {
    ...DEFAULT_NTP_WIDGETS,
    ...(settings.ntpWidgets ?? {}),
  };

  const allSearchEngines = useMemo(
    () => [...SEARCH_ENGINES, ...(settings.customSearchEngines ?? [])],
    [settings.customSearchEngines]
  );

  const defaultEngine = useMemo(
    () =>
      allSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
      allSearchEngines[0],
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

  const [query, setQuery] = useState('');
  const [searchFocused, setSearchFocused] = useState(false);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);
  const hasManualSelectionRef = useRef(false);
  const searchBlurTimerRef = useRef<number | null>(null);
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
  const [onboardingDismissed, setOnboardingDismissed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(ONBOARDING_DISMISSED_KEY) === '1';
    } catch {
      return false;
    }
  });

  const [noteText, setNoteText] = useState('');
  const [noteSaved, setNoteSaved] = useState(false);
  const noteSaveTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (!widgets.showNotes) return;
    api.notes
      .get()
      .then((txt) => setNoteText(txt ?? ''))
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  }, [api, widgets.showNotes, showToast, t]);

  useEffect(() => {
    return () => {
      if (noteSaveTimerRef.current !== null) {
        window.clearTimeout(noteSaveTimerRef.current);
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
      activeTabId,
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
    activeTabId,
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
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, [widgets.showClock]);

  useEffect(() => {
    const onBackdropChanged = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail as BackdropId | undefined;
      if (detail && BACKDROPS.some((b) => b.id === detail)) {
        setBackdrop(detail);
      }
    };
    const onStorage = (e: StorageEvent) => {
      if (e.key === BACKDROP_KEY) {
        setBackdrop(loadBackdrop());
      }
    };
    window.addEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
      window.removeEventListener('storage', onStorage);
    };
  }, []);

  const updateWidgets = (patch: Partial<NtpWidgetConfig>) => {
    api.settings
      .update({
        ntpWidgets: { ...widgets, ...patch },
      })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleApplyWallpaper = (validUrl: string) => {
    api.settings
      .update({
        newTabPage: 'custom',
        ntpWidgets: { ...widgets, customWallpaperUrl: validUrl },
      })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleClearWallpaper = () => {
    api.settings
      .update({
        newTabPage: settings.newTabPage === 'custom' ? 'aether' : settings.newTabPage,
        ntpWidgets: { ...widgets, customWallpaperUrl: '' },
      })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleNoteChange = (nextText: string) => {
    setNoteText(nextText);
    setNoteSaved(false);
    if (noteSaveTimerRef.current !== null) {
      window.clearTimeout(noteSaveTimerRef.current);
    }
    noteSaveTimerRef.current = window.setTimeout(() => {
      api.notes
        .save(nextText)
        .then(() => setNoteSaved(true))
        .catch(() => showToast(t('common.actionFailed'), 'error'));
    }, 400);
  };

  const handleSelectBackdrop = (id: BackdropId) => {
    setBackdrop(id);
    try {
      localStorage.setItem(BACKDROP_KEY, id);
    } catch {
      // ignore
    }
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:ntp-backdrop-changed', { detail: id }));
    }
  };

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
  };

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
      await api.tabs.activate(item.tabId);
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
          activeTabId,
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
    if (chosen) {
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

    if (isDirectUrlOrBang(q)) {
      openUrl(q);
      return;
    }

    const kwMatch = q.match(/^[@!]([a-z0-9_-]+)\s+(.+)$/i);
    if (kwMatch) {
      const kw = kwMatch[1].toLowerCase();
      const term = kwMatch[2].trim();
      const matched = allSearchEngines.find((eng) => eng.keyword.toLowerCase() === kw);
      if (matched && term) {
        openUrl(buildSearchUrlForEngine(matched, term));
        return;
      }
    }

    openUrl(buildSearchUrlForEngine(activeEngine, q));
  };

  const handleChangeDials = (next: QuickDial[]) => {
    setDials(next);
    saveQuickDials(next);
  };

  const dismissOnboarding = () => {
    setOnboardingDismissed(true);
    try {
      localStorage.setItem(ONBOARDING_DISMISSED_KEY, '1');
    } catch {
      // ignore
    }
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
    hour < 12
      ? t('newtab.greetingMorning')
      : hour < 18
        ? t('newtab.greetingAfternoon')
        : t('newtab.greetingEvening');
  const timeStr = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const dateStr = now.toLocaleDateString([], {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  });

  const activeBackdrop = BACKDROPS.find((b) => b.id === backdrop) ?? BACKDROPS[0];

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

  if (settings.newTabPage === 'blank') {
    return (
      <div className="relative h-full bg-chrome-bg text-chrome flex items-center justify-center">
        <button
          type="button"
          onClick={() => openInternalPage('settings')}
          aria-label={t('settings.title')}
          title={t('settings.title')}
          className="absolute bottom-4 right-4 surface-specular btn-ghost w-8 h-8 rounded-full bg-chrome-surface border border-chrome flex"
        >
          <SlidersHorizontal className="w-3.5 h-3.5" />
        </button>
      </div>
    );
  }

  return (
    <div
      className={`relative h-full overflow-hidden bg-chrome-bg ${
        safeWallpaperUrl ? '' : activeBackdrop.className
      } text-chrome`}
      style={
        safeWallpaperUrl
          ? {
              backgroundImage: toCssBackgroundImageUrl(safeWallpaperUrl),
              backgroundSize: 'cover',
              backgroundPosition: 'center',
              backgroundRepeat: 'no-repeat',
            }
          : undefined
      }
    >
      {safeWallpaperUrl && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 bg-chrome-bg"
          style={{ opacity: settings.highContrast ? 0.88 : 0.72 }}
        />
      )}

      <div className="relative z-10 h-full overflow-y-auto flex flex-col justify-between px-6 py-5">
        <div className="max-w-3xl w-full mx-auto space-y-5 my-auto">
          {isPrivateMode && (
            <div className="max-w-xl mx-auto flex items-center gap-3 px-4 py-3 rounded-2xl bg-[var(--aether-info-bg)] border border-violet-500/40 text-[var(--aether-info-fg)]">
              <Shield className="w-5 h-5 text-[var(--aether-info-fg)] shrink-0" />
              <div className="min-w-0">
                <div className="text-[13px] font-semibold">{t('newtab.privateBannerTitle')}</div>
                <div className="text-[11px] opacity-90">{t('newtab.privateBannerDesc')}</div>
              </div>
            </div>
          )}

          {widgets.showClock && (
            <div className="text-center space-y-1.5">
              <div className="text-6xl font-light tracking-tight tabular-nums leading-none">
                {timeStr}
              </div>
              <div className="text-[14px] text-chrome-muted font-normal pt-1">
                <span>{greeting}</span>
                <span className="mx-2 opacity-40">·</span>
                <span className="capitalize">{dateStr}</span>
              </div>
            </div>
          )}

          <form onSubmit={handleSearch} className="relative max-w-xl mx-auto">
            <div className="surface-specular flex items-center gap-2 h-12 px-3 rounded-2xl bg-chrome-surface border border-chrome focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-soft)]">
              <select
                aria-label={t('settings.defaultSearch')}
                value={activeEngine.id}
                onChange={(e) => setSelectedEngineId(e.target.value)}
                className="px-2 py-1 rounded-xl bg-chrome-elevated border border-chrome text-[11px] font-medium text-chrome focus:border-accent cursor-pointer max-w-[125px] truncate shrink-0"
              >
                {allSearchEngines.map((eng) => (
                  <option key={eng.id} value={eng.id}>
                    {eng.name}
                  </option>
                ))}
              </select>
              <Search className="w-4 h-4 text-chrome-muted shrink-0" />
              <input
                type="text"
                value={query}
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
                  if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    hasManualSelectionRef.current = true;
                    setSelectedIndex((i) =>
                      Math.min(i + 1, Math.max(0, ntpSuggestions.length - 1))
                    );
                  } else if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    hasManualSelectionRef.current = true;
                    setSelectedIndex((i) => Math.max(i - 1, 0));
                  } else if (e.key === 'Escape') {
                    setSearchFocused(false);
                  }
                }}
                placeholder={t('newtab.searchPlaceholder', { engine: activeEngine.name })}
                className="flex-1 min-w-0 bg-transparent text-[14px] text-chrome outline-none placeholder:text-chrome-muted"
              />
              <button
                type="button"
                onClick={() => setCommandPaletteOpen(true)}
                title={t('menu.commandPalette')}
                className="hidden sm:inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-chrome-elevated border border-chrome text-[10px] font-mono text-chrome-muted hover:text-chrome hover:border-accent shrink-0"
              >
                <Command className="w-3 h-3" />K
              </button>
            </div>
            {searchFocused && query.trim().length > 0 && ntpSuggestions.length > 0 && (
              <OmniboxSuggestions
                topClassName="top-14"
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

          {!onboardingDismissed && (
            <div className="max-w-2xl mx-auto flex flex-wrap items-center justify-center gap-2 px-3.5 py-2 rounded-2xl bg-chrome-surface border border-chrome text-[11px] text-chrome-muted">
              <span className="inline-flex items-center gap-1 font-semibold text-chrome">
                <Sparkles className="w-3.5 h-3.5 text-accent" />
                {t('newtab.onboardingTitle')}
              </span>
              <button
                type="button"
                onClick={() => setCommandPaletteOpen(true)}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome hover:border-accent text-chrome"
              >
                <kbd className="font-mono text-[10px] text-accent">Ctrl+K</kbd>
                <span>{t('menu.commandPalette')}</span>
              </button>
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome">
                <kbd className="font-mono text-[10px] text-accent">!bangs</kbd>
                <span>{t('newtab.onboardingBangs')}</span>
              </span>
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome">
                <kbd className="font-mono text-[10px] text-accent">=calc</kbd>
                <span>{t('newtab.onboardingCalc')}</span>
              </span>
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome">
                <kbd className="font-mono text-[10px] text-accent">Alt+Z</kbd>
                <span>{t('newtab.onboardingZen')}</span>
              </span>
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome">
                <Sparkles className="w-3 h-3 text-accent" />
                <span>{t('newtab.onboardingBoosts')}</span>
              </span>
              <button
                type="button"
                aria-label={t('common.dismiss')}
                title={t('common.dismiss')}
                onClick={dismissOnboarding}
                className="p-1 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )}

          <NtpTelemetryCards
            widgets={widgets}
            shieldStats={shieldStats}
            metrics={metrics}
            ecoLabel={ecoLabel}
            onOpenInternalPage={openInternalPage}
          />

          {bookmarks.length === 0 && !importCtaDismissed && !isPrivateMode && (
            <div className="max-w-2xl mx-auto surface-specular rounded-2xl bg-chrome-surface border border-accent/40 px-4 py-3 flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0 flex-1">
                <div className="w-9 h-9 rounded-xl bg-accent-soft flex items-center justify-center shrink-0">
                  <Download className="w-4 h-4 text-accent" />
                </div>
                <div className="min-w-0">
                  <div className="text-[13px] font-semibold truncate">{t('importer.title')}</div>
                  <div className="text-[11px] text-chrome-muted truncate">{t('importer.desc')}</div>
                </div>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <button
                  type="button"
                  onClick={() => openInternalPage('settings?section=import')}
                  className="px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
                >
                  {t('importer.importBtn')}
                </button>
                <button
                  type="button"
                  aria-label={t('common.close')}
                  onClick={dismissImportCta}
                  title={t('common.close')}
                  className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          )}

          {widgets.showSpeedDial && (
            <QuickDialGrid
              dials={dials}
              onChangeDials={handleChangeDials}
              onOpenUrl={openUrl}
            />
          )}

          {widgets.showNotes && (
            <div className="max-w-2xl mx-auto surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-2">
              <div className="flex items-center justify-between text-[12px]">
                <span className="font-semibold flex items-center gap-1.5">
                  <StickyNote className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
                  {t('notes.title')}
                </span>
                {noteSaved && (
                  <span className="text-[11px] text-[var(--aether-success-fg)]">
                    {t('notes.saved')}
                  </span>
                )}
              </div>
              <textarea
                rows={3}
                value={noteText}
                onChange={(e) => handleNoteChange(e.target.value)}
                placeholder={t('notes.placeholder')}
                className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent resize-y"
              />
            </div>
          )}
        </div>

        <div className="relative z-10 max-w-4xl w-full mx-auto pt-4 pb-1 flex items-center justify-between gap-2">
          <div className="hidden sm:block w-8 shrink-0" />
          <NtpTelemetryBar
            shieldStats={shieldStats}
            metrics={metrics}
            ecoLabel={ecoLabel}
            onOpenInternalPage={openInternalPage}
          />
          <NtpCustomizer
            widgets={widgets}
            backdrop={backdrop}
            safeWallpaperUrl={safeWallpaperUrl}
            onUpdateWidgets={updateWidgets}
            onSelectBackdrop={handleSelectBackdrop}
            onApplyWallpaper={handleApplyWallpaper}
            onClearWallpaper={handleClearWallpaper}
          />
        </div>
      </div>
    </div>
  );
};
