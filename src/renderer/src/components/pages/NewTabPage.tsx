import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Command,
  Download,
  Globe,
  Leaf,
  Lock,
  Moon,
  Palette,
  Plus,
  Search,
  Shield,
  SlidersHorizontal,
  StickyNote,
  X,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import type { NtpWidgetConfig } from '@shared/types';
import {
  useMetrics,
  useOverlay,
  useSettings,
  useShieldStats,
  useTabs,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatBytes, formatMB } from '../../utils/format';

interface QuickDial {
  id: string;
  title: string;
  url: string;
  color: string;
  badge?: string;
}

type BackdropId = 'aurora' | 'ocean' | 'emerald' | 'dusk' | 'minimal';

const BACKDROPS: { id: BackdropId; label: string; className: string; swatch: string }[] = [
  { id: 'aurora', label: 'Aurora', className: 'backdrop-aurora', swatch: '#6366f1' },
  { id: 'ocean', label: 'Ocean', className: 'backdrop-ocean', swatch: '#06b6d4' },
  { id: 'emerald', label: 'Emerald', className: 'backdrop-emerald', swatch: '#10b981' },
  { id: 'dusk', label: 'Dusk', className: 'backdrop-dusk', swatch: '#f59e0b' },
  { id: 'minimal', label: 'Minimal', className: 'backdrop-minimal', swatch: '#475569' },
];

const DIAL_COLORS = [
  '#dc2626',
  '#27272a',
  '#4f46e5',
  '#2563eb',
  '#059669',
  '#ea580c',
  '#0d9488',
  '#7c3aed',
];

const QUICK_DIALS_KEY = 'aether.quickDials.v2';
const BACKDROP_KEY = 'aether.newtab.backdrop';
const IMPORT_CTA_DISMISSED_KEY = 'aether.newtab.importCtaDismissed';

const DEFAULT_QUICK_DIALS: QuickDial[] = [
  { id: 'd-yt', title: 'YouTube', url: 'https://www.youtube.com', color: '#dc2626', badge: 'YT' },
  { id: 'd-x', title: 'X', url: 'https://x.com', color: '#27272a', badge: 'X' },
  { id: 'd-gh', title: 'GitHub', url: 'https://github.com', color: '#4f46e5', badge: 'GH' },
  { id: 'd-g', title: 'Google', url: 'https://www.google.com', color: '#2563eb', badge: 'G' },
  { id: 'd-w', title: 'Wikipedia', url: 'https://www.wikipedia.org', color: '#059669', badge: 'W' },
  { id: 'd-r', title: 'Reddit', url: 'https://www.reddit.com', color: '#ea580c', badge: 'R' },
  { id: 'd-gpt', title: 'ChatGPT', url: 'https://chatgpt.com', color: '#0d9488', badge: 'AI' },
  { id: 'd-tw', title: 'Twitch', url: 'https://www.twitch.tv', color: '#7c3aed', badge: 'TV' },
];

function loadQuickDials(): QuickDial[] {
  try {
    const raw = localStorage.getItem(QUICK_DIALS_KEY);
    if (!raw) return DEFAULT_QUICK_DIALS;
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length > 0) return parsed;
  } catch {
    // fallback
  }
  return DEFAULT_QUICK_DIALS;
}

function saveQuickDials(dials: QuickDial[]): void {
  try {
    localStorage.setItem(QUICK_DIALS_KEY, JSON.stringify(dials));
  } catch {
    // ignore
  }
}

function loadBackdrop(): BackdropId {
  try {
    const saved = localStorage.getItem(BACKDROP_KEY) as BackdropId | null;
    if (saved && BACKDROPS.some((b) => b.id === saved)) return saved;
  } catch {
    // ignore
  }
  return 'aurora';
}

function isDirectUrlOrBang(raw: string): boolean {
  if (/^(https?|aether|about|view-source):/i.test(raw)) return true;
  if (raw.startsWith('!') || raw.startsWith('=')) return true;
  if (!raw.includes(' ') && /^[a-z0-9-]+(\.[a-z]{2,})(:[0-9]+)?(\/.*)?$/i.test(raw)) return true;
  if (/^localhost(:[0-9]+)?(\/.*)?$/i.test(raw)) return true;
  return false;
}

export const NewTabPage: React.FC = () => {
  const { api, settings } = useSettings();
  const { shieldStats } = useShieldStats();
  const { metrics } = useMetrics();
  const { showToast } = useToast();
  const { setCommandPaletteOpen } = useOverlay();
  const { activeTab, activeTabId, activeWorkspace, bookmarks, openInternalPage } = useTabs();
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
  const [now, setNow] = useState(() => new Date());
  const [dials, setDials] = useState<QuickDial[]>(() => loadQuickDials());
  const [backdrop, setBackdrop] = useState<BackdropId>(() => loadBackdrop());
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [wallpaperInput, setWallpaperInput] = useState(widgets.customWallpaperUrl ?? '');
  const customizerRef = useRef<HTMLDivElement>(null);
  const [addingDial, setAddingDial] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newUrl, setNewUrl] = useState('');
  const [importCtaDismissed, setImportCtaDismissed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(IMPORT_CTA_DISMISSED_KEY) === '1';
    } catch {
      return false;
    }
  });

  // Optional Quick Notes widget state
  const [noteText, setNoteText] = useState('');
  const [noteSaved, setNoteSaved] = useState(false);
  const noteSaveTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (!widgets.showNotes) return;
    api.notes
      .get()
      .then((txt) => setNoteText(txt ?? ''))
      .catch(() => {});
  }, [api, widgets.showNotes]);

  useEffect(() => {
    return () => {
      if (noteSaveTimerRef.current !== null) {
        window.clearTimeout(noteSaveTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    setWallpaperInput(widgets.customWallpaperUrl ?? '');
  }, [widgets.customWallpaperUrl]);

  useEffect(() => {
    if (!customizeOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setCustomizeOpen(false);
      }
    };
    const onPointerDown = (e: MouseEvent) => {
      if (customizerRef.current && !customizerRef.current.contains(e.target as Node)) {
        setCustomizeOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    document.addEventListener('mousedown', onPointerDown);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.removeEventListener('mousedown', onPointerDown);
    };
  }, [customizeOpen]);

  // Low-frequency clock update (every 30s) ONLY when clock widget is visible
  useEffect(() => {
    if (!widgets.showClock) return;
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, [widgets.showClock]);

  const updateWidgets = (patch: Partial<NtpWidgetConfig>) => {
    api.settings
      .update({
        ntpWidgets: { ...widgets, ...patch },
      })
      .catch(() => {});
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
        .catch(() => {});
    }, 400);
  };

  const handleSelectBackdrop = (id: BackdropId) => {
    setBackdrop(id);
    try {
      localStorage.setItem(BACKDROP_KEY, id);
    } catch {
      // ignore
    }
  };

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
  };

  const handleSearch = (e: React.FormEvent) => {
    e.preventDefault();
    const q = query.trim();
    if (!q) return;

    if (isDirectUrlOrBang(q)) {
      openUrl(q);
      return;
    }

    // Check custom search engine keyword prefix (e.g. "!px query" or "@px query")
    const kwMatch = q.match(/^[@!]([a-z0-9_-]+)\s+(.+)$/i);
    if (kwMatch) {
      const kw = kwMatch[1].toLowerCase();
      const term = kwMatch[2].trim();
      const matched = allSearchEngines.find((eng) => eng.keyword.toLowerCase() === kw);
      if (matched && term) {
        const target = matched.searchUrl.includes('{query}')
          ? matched.searchUrl.replace('{query}', encodeURIComponent(term))
          : `${matched.searchUrl}${encodeURIComponent(term)}`;
        openUrl(target);
        return;
      }
    }

    // Route through active engine (supports customSearchEngines & inline switcher!)
    const target = activeEngine.searchUrl.includes('{query}')
      ? activeEngine.searchUrl.replace('{query}', encodeURIComponent(q))
      : `${activeEngine.searchUrl}${encodeURIComponent(q)}`;
    openUrl(target);
  };

  const handleAddDial = (e: React.FormEvent) => {
    e.preventDefault();
    const title = newTitle.trim();
    let url = newUrl.trim();
    if (!title || !url) return;
    if (!/^https?:\/\//i.test(url) && !/^aether:\/\//i.test(url)) {
      url = `https://${url}`;
    }
    const created: QuickDial = {
      id: `d-${Date.now()}`,
      title,
      url,
      color: DIAL_COLORS[dials.length % DIAL_COLORS.length],
    };
    const next = [...dials, created];
    setDials(next);
    saveQuickDials(next);
    setNewTitle('');
    setNewUrl('');
    setAddingDial(false);
    showToast(`${t('newtab.addShortcut')}: ${title}`, 'success');
  };

  const handleRemoveDial = (id: string, title: string) => {
    const next = dials.filter((d) => d.id !== id);
    setDials(next);
    saveQuickDials(next);
    showToast(`${t('common.delete')}: ${title}`, 'info');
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

  const safeWallpaperUrl = useMemo(() => {
    const raw = (widgets.customWallpaperUrl ?? '').trim();
    if (!raw) return '';
    if (/^(https?:\/\/|data:image\/)/i.test(raw)) return raw;
    return '';
  }, [widgets.customWallpaperUrl]);

  const handleSaveWallpaper = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = wallpaperInput.trim();
    if (trimmed && !/^(https?:\/\/|data:image\/)/i.test(trimmed)) {
      return;
    }
    api.settings
      .update({
        newTabPage: trimmed ? 'custom' : settings.newTabPage === 'custom' ? 'aether' : settings.newTabPage,
        ntpWidgets: { ...widgets, customWallpaperUrl: trimmed },
      })
      .catch(() => {});
  };

  // Blank New Tab mode
  if (settings.newTabPage === 'blank') {
    return (
      <div className="relative h-full bg-chrome-bg text-chrome flex items-center justify-center">
        <button
          type="button"
          onClick={() => openInternalPage('settings')}
          title={t('settings.title')}
          className="fixed bottom-4 right-4 surface-specular btn-ghost w-8 h-8 rounded-full bg-chrome-surface border border-chrome flex"
        >
          <SlidersHorizontal className="w-3.5 h-3.5" />
        </button>
      </div>
    );
  }

  return (
    <div
      className={`relative h-full overflow-y-auto bg-chrome-bg ${
        safeWallpaperUrl ? '' : activeBackdrop.className
      } text-chrome flex flex-col justify-between px-6 py-8`}
      style={
        safeWallpaperUrl
          ? {
              backgroundImage: `url("${safeWallpaperUrl.replace(/"/g, '\\"')}")`,
              backgroundSize: 'cover',
              backgroundPosition: 'center',
              backgroundAttachment: 'fixed',
            }
          : undefined
      }
    >
      {safeWallpaperUrl && (
        <div
          aria-hidden="true"
          className="pointer-events-none fixed inset-0 bg-chrome-bg opacity-75"
        />
      )}
      <div className="relative z-10 max-w-3xl w-full mx-auto space-y-8 my-auto">
        {/* Private Mode Banner */}
        {isPrivateMode && (
          <div className="max-w-xl mx-auto flex items-center gap-3 px-4 py-3 rounded-2xl bg-[var(--aether-info-bg)] border border-violet-500/40 text-[var(--aether-info-fg)]">
            <Shield className="w-5 h-5 text-[var(--aether-info-fg)] shrink-0" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold">{t('newtab.privateBannerTitle')}</div>
              <div className="text-[11px] opacity-90">{t('newtab.privateBannerDesc')}</div>
            </div>
          </div>
        )}

        {/* Modular Clock & Greeting Widget */}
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

        {/* Search Capsule with Built-in + Custom Search Engine Switcher */}
        <form onSubmit={handleSearch} className="max-w-xl mx-auto">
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
              onChange={(e) => setQuery(e.target.value)}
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
        </form>

        {/* Modular Telemetry Cards: Privacy Shield Savings + Eco RAM/CPU Saved */}
        {(widgets.showShieldStats || widgets.showEcoStats) && (
          <div
            className={`max-w-2xl mx-auto grid gap-3 ${
              widgets.showShieldStats && widgets.showEcoStats
                ? 'grid-cols-1 sm:grid-cols-2'
                : 'grid-cols-1 max-w-md'
            }`}
          >
            {widgets.showShieldStats && (
              <button
                type="button"
                onClick={() => openInternalPage('settings')}
                className="surface-specular text-left p-4 rounded-2xl bg-chrome-surface border border-chrome hover:border-accent/60 transition-colors space-y-2"
              >
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span className="flex items-center gap-1.5 font-medium">
                    <Shield className="w-3.5 h-3.5 text-emerald-400" />
                    {t('newtab.adsBlocked')}
                  </span>
                  <span className="inline-flex items-center gap-1 text-emerald-400 font-mono">
                    <Lock className="w-3 h-3" />
                    {shieldStats.httpsUpgrades.toLocaleString()}
                  </span>
                </div>
                <div className="text-2xl font-bold tabular-nums">
                  {shieldStats.totalBlocked.toLocaleString()}
                </div>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-chrome-muted">
                  <span>
                    {t('newtab.savedBandwidth', {
                      size: formatBytes(shieldStats.estimatedBytesSaved),
                    })}
                  </span>
                  <span>
                    {t('newtab.paramsStripped', {
                      count: shieldStats.trackingParamsStripped ?? 0,
                    })}
                  </span>
                </div>
              </button>
            )}

            {widgets.showEcoStats && (
              <button
                type="button"
                onClick={() => openInternalPage('performance')}
                className="surface-specular text-left p-4 rounded-2xl bg-chrome-surface border border-chrome hover:border-accent/60 transition-colors space-y-2"
              >
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span className="flex items-center gap-1.5 font-medium">
                    <Moon className="w-3.5 h-3.5 text-amber-400" />
                    {t('newtab.ramSaved')}
                  </span>
                  <span className="inline-flex items-center gap-1 text-emerald-400 font-medium">
                    <Leaf className="w-3 h-3" />
                    {ecoModeLabels[settings.eco.mode] ?? settings.eco.mode}
                  </span>
                </div>
                <div className="text-2xl font-bold tabular-nums">
                  {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
                </div>
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span>
                    {t('newtab.sleepingActive', {
                      sleeping: metrics?.hibernatedTabCount ?? 0,
                      active: metrics?.activeTabCount ?? 1,
                    })}
                  </span>
                  <span>{t('newtab.monitoringActive')}</span>
                </div>
              </button>
            )}
          </div>
        )}

        {/* Quick Import CTA if bookmarks are empty */}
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
                onClick={() => openInternalPage('settings')}
                className="px-3 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
              >
                {t('importer.importBtn')}
              </button>
              <button
                type="button"
                onClick={dismissImportCta}
                title={t('common.close')}
                className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}

        {/* Modular Speed Dial Widget */}
        {widgets.showSpeedDial && (
          <div className="max-w-2xl mx-auto space-y-4">
            {addingDial && (
              <form
                onSubmit={handleAddDial}
                className="surface-specular flex flex-wrap items-center gap-2 p-3 rounded-2xl bg-chrome-surface border border-accent"
              >
                <input
                  autoFocus
                  required
                  value={newTitle}
                  onChange={(e) => setNewTitle(e.target.value)}
                  placeholder={t('newtab.siteNamePlaceholder')}
                  className="flex-1 min-w-[140px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                />
                <input
                  required
                  value={newUrl}
                  onChange={(e) => setNewUrl(e.target.value)}
                  placeholder="https://example.com"
                  className="flex-1 min-w-[180px] px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                />
                <button
                  type="submit"
                  className="px-3.5 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold"
                >
                  {t('newtab.pin')}
                </button>
                <button
                  type="button"
                  onClick={() => setAddingDial(false)}
                  className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px] text-chrome-muted hover:text-chrome"
                >
                  {t('common.cancel')}
                </button>
              </form>
            )}

            <div className="flex flex-wrap items-start justify-center gap-x-6 gap-y-5">
              {dials.map((dial) => (
                <div
                  key={dial.id}
                  role="button"
                  tabIndex={0}
                  onClick={() => openUrl(dial.url)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      if (e.target !== e.currentTarget) return;
                      e.preventDefault();
                      openUrl(dial.url);
                    }
                  }}
                  className="group relative flex flex-col items-center gap-2 w-[72px] cursor-pointer rounded-xl"
                >
                  <div
                    className="surface-specular flex items-center justify-center w-14 h-14 rounded-2xl text-white font-semibold text-[15px] tracking-tight border border-white/10 group-hover:-translate-y-0.5 transition-transform"
                    style={{ backgroundColor: dial.color }}
                  >
                    {dial.badge || dial.title.charAt(0).toUpperCase() || (
                      <Globe className="w-5 h-5" />
                    )}
                  </div>
                  <span className="text-[12px] text-chrome-muted group-hover:text-chrome truncate max-w-full text-center transition-colors">
                    {dial.title}
                  </span>
                  <button
                    type="button"
                    aria-label={`${t('common.delete')} ${dial.title}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      handleRemoveDial(dial.id, dial.title);
                    }}
                    className="absolute -top-1.5 right-0.5 w-5 h-5 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:text-[var(--aether-danger-fg)] transition-opacity"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              ))}

              {/* Add Shortcut Tile */}
              <button
                type="button"
                onClick={() => setAddingDial((v) => !v)}
                className="group flex flex-col items-center gap-2 w-[72px]"
              >
                <div className="flex items-center justify-center w-14 h-14 rounded-2xl bg-chrome-surface border border-dashed border-chrome group-hover:border-accent group-hover:-translate-y-0.5 transition-transform text-chrome-muted group-hover:text-accent">
                  <Plus className="w-5 h-5" />
                </div>
                <span className="text-[12px] text-chrome-muted group-hover:text-chrome truncate max-w-full">
                  {t('common.add')}
                </span>
              </button>
            </div>
          </div>
        )}

        {/* Modular Quick Notes Widget */}
        {widgets.showNotes && (
          <div className="max-w-2xl mx-auto surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-2">
            <div className="flex items-center justify-between text-[12px]">
              <span className="font-semibold flex items-center gap-1.5">
                <StickyNote className="w-3.5 h-3.5 text-amber-400" />
                {t('notes.title')}
              </span>
              {noteSaved && <span className="text-[11px] text-emerald-400">{t('notes.saved')}</span>}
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

      {/* Bottom Floating Telemetry Pill + Modular Widget & Backdrop Customizer */}
      <div className="relative z-10 max-w-4xl w-full mx-auto pt-8 pb-1 flex items-center justify-center">
        <div className="surface-specular inline-flex items-center gap-3 px-4 py-1.5 rounded-full bg-chrome-surface border border-chrome text-[11px] text-chrome-muted">
          <button
            type="button"
            onClick={() => openInternalPage('settings')}
            className="flex items-center gap-1.5 hover:text-chrome transition-colors"
          >
            <Shield className="w-3.5 h-3.5 text-emerald-400" />
            <strong className="text-chrome tabular-nums">
              {shieldStats.totalBlocked.toLocaleString()}
            </strong>
          </button>

          <span className="opacity-30">·</span>

          <button
            type="button"
            onClick={() => openInternalPage('performance')}
            className="flex items-center gap-1.5 hover:text-chrome transition-colors"
          >
            <Moon className="w-3.5 h-3.5 text-amber-400" />
            <strong className="text-chrome tabular-nums">
              {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
            </strong>
          </button>

          <span className="opacity-30">·</span>

          <button
            type="button"
            onClick={() => openInternalPage('performance')}
            className="flex items-center gap-1.5 hover:text-chrome transition-colors"
          >
            <Leaf className="w-3.5 h-3.5 text-emerald-400" />
            <span className="font-medium text-chrome">
              {ecoModeLabels[settings.eco.mode] ?? settings.eco.mode}
            </span>
          </button>
        </div>

        {/* Discreet Bottom-Right Modular Customizer & Backdrop Picker */}
        <div ref={customizerRef} className="fixed bottom-4 right-4 z-20">
          {customizeOpen && (
            <div
              role="dialog"
              aria-label={t('settings.appearance')}
              className="surface-popover mb-2 p-3 rounded-2xl bg-chrome-surface border border-chrome space-y-3 w-64 max-w-[calc(100vw-32px)]"
            >
              {/* Widget Toggles */}
              <div className="space-y-1.5">
                <div className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                  {t('settings.layout')}
                </div>
                {(
                  [
                    { key: 'showClock', label: t('newtab.showClock') },
                    { key: 'showShieldStats', label: t('newtab.adsBlocked') },
                    { key: 'showEcoStats', label: t('newtab.ramSaved') },
                    { key: 'showSpeedDial', label: t('newtab.quickDials') },
                    { key: 'showNotes', label: t('notes.title') },
                  ] as Array<{ key: keyof Omit<NtpWidgetConfig, 'customWallpaperUrl'>; label: string }>
                ).map((item) => (
                  <label
                    key={item.key}
                    className="flex items-center justify-between gap-2 px-1.5 py-1 rounded-lg hover:bg-chrome-hover text-[11px] cursor-pointer"
                  >
                    <span className="truncate">{item.label}</span>
                    <input
                      type="checkbox"
                      checked={Boolean(widgets[item.key])}
                      onChange={(e) => updateWidgets({ [item.key]: e.target.checked })}
                      className="accent-[var(--aether-accent)]"
                    />
                  </label>
                ))}
              </div>

              {/* Ambient Backdrops */}
              <div className="space-y-1 pt-2 border-t border-chrome">
                <div className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                  {t('settings.theme')}
                </div>
                <div className="flex items-center gap-1.5 px-1 pt-0.5">
                  {BACKDROPS.map((b) => (
                    <button
                      key={b.id}
                      type="button"
                      title={b.label}
                      aria-label={b.label}
                      onClick={() => handleSelectBackdrop(b.id)}
                      className={`w-6 h-6 rounded-full border transition-transform ${
                        backdrop === b.id && !safeWallpaperUrl
                          ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-105'
                          : 'border-chrome opacity-80 hover:opacity-100'
                      }`}
                      style={{ backgroundColor: b.swatch }}
                    />
                  ))}
                </div>
              </div>

              {/* Custom Wallpaper URL */}
              <form onSubmit={handleSaveWallpaper} className="space-y-1.5 pt-2 border-t border-chrome">
                <label className="block text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                  {t('newtab.wallpaperUrl')}
                </label>
                <div className="flex items-center gap-1.5">
                  <input
                    type="url"
                    value={wallpaperInput}
                    onChange={(e) => setWallpaperInput(e.target.value)}
                    placeholder={t('newtab.wallpaperPlaceholder')}
                    className="flex-1 min-w-0 px-2 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    className="px-2 py-1 rounded-lg bg-accent text-white text-[11px] font-medium shrink-0"
                  >
                    {t('common.save')}
                  </button>
                </div>
              </form>
            </div>
          )}
          <button
            type="button"
            aria-label={t('settings.appearance')}
            title={t('settings.appearance')}
            onClick={() => setCustomizeOpen((v) => !v)}
            className="surface-specular btn-ghost w-8 h-8 rounded-full bg-chrome-surface border border-chrome ml-auto flex"
          >
            <Palette className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
};
