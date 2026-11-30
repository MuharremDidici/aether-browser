import React, { useEffect, useState } from 'react';
import {
  Command,
  Globe,
  Leaf,
  Moon,
  Palette,
  Plus,
  Search,
  Shield,
  X,
} from 'lucide-react';
import { SEARCH_ENGINES } from '@shared/constants';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatMB } from '../../utils/format';

interface QuickDial {
  id: string;
  title: string;
  url: string;
  color: string;
  badge?: string;
}

type BackdropId = 'aurora' | 'ocean' | 'emerald' | 'dusk' | 'minimal';

const BACKDROPS: { id: BackdropId; label: string; className: string; swatch: string }[] = [
  { id: 'aurora', label: 'Obsidian Aurora', className: 'backdrop-aurora', swatch: '#6366f1' },
  { id: 'ocean', label: 'Deep Ocean', className: 'backdrop-ocean', swatch: '#06b6d4' },
  { id: 'emerald', label: 'Midnight Emerald', className: 'backdrop-emerald', swatch: '#10b981' },
  { id: 'dusk', label: 'Warm Dusk', className: 'backdrop-dusk', swatch: '#f59e0b' },
  { id: 'minimal', label: 'Pure Minimal', className: 'backdrop-minimal', swatch: '#475569' },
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

export const NewTabPage: React.FC = () => {
  const {
    api,
    activeTab,
    activeTabId,
    activeWorkspace,
    settings,
    shieldStats,
    metrics,
    setCommandPaletteOpen,
    openInternalPage,
    showToast,
  } = useBrowser();
  const { t } = useI18n();
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const [query, setQuery] = useState('');
  const [now, setNow] = useState(() => new Date());
  const [dials, setDials] = useState<QuickDial[]>(() => loadQuickDials());
  const [backdrop, setBackdrop] = useState<BackdropId>(() => loadBackdrop());
  const [paletteMenuOpen, setPaletteMenuOpen] = useState(false);
  const [addingDial, setAddingDial] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newUrl, setNewUrl] = useState('');

  // Low-frequency clock update (every 30s) to keep idle CPU near 0%
  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  const engine =
    SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ?? SEARCH_ENGINES[0];

  const handleSelectBackdrop = (id: BackdropId) => {
    setBackdrop(id);
    setPaletteMenuOpen(false);
    try {
      localStorage.setItem(BACKDROP_KEY, id);
    } catch {
      // ignore
    }
  };

  const handleSearch = (e: React.FormEvent) => {
    e.preventDefault();
    const q = query.trim();
    if (!q) return;
    if (activeTabId) api.tabs.navigate(activeTabId, q);
    else api.tabs.create({ url: q, activate: true });
  };

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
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

  return (
    <div
      className={`relative h-full overflow-y-auto bg-chrome-bg ${activeBackdrop.className} text-chrome flex flex-col justify-between px-6 py-8`}
    >
      <div className="max-w-3xl w-full mx-auto space-y-10 my-auto">
        {/* Private Mode Banner */}
        {isPrivateMode && (
          <div className="max-w-xl mx-auto flex items-center gap-3 px-4 py-3 rounded-2xl bg-violet-500/15 border border-violet-500/40 text-violet-200">
            <Shield className="w-5 h-5 text-violet-400 shrink-0" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold">{t('newtab.privateBannerTitle')}</div>
              <div className="text-[11px] opacity-80">{t('newtab.privateBannerDesc')}</div>
            </div>
          </div>
        )}

        {/* Serene Editorial Clock & Greeting */}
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

        {/* Sculptural Centered Search Capsule */}
        <form onSubmit={handleSearch} className="max-w-xl mx-auto">
          <div className="surface-specular flex items-center h-12 px-4 rounded-2xl bg-chrome-surface border border-chrome focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-soft)]">
            <Search className="w-4 h-4 text-chrome-muted mr-3 shrink-0" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t('newtab.searchPlaceholder', { engine: engine.name })}
              className="flex-1 bg-transparent text-[14px] text-chrome outline-none placeholder:text-chrome-muted"
            />
            <button
              type="button"
              onClick={() => setCommandPaletteOpen(true)}
              title={t('menu.commandPalette')}
              className="hidden sm:inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-chrome-elevated border border-chrome text-[10px] font-mono text-chrome-muted hover:text-chrome hover:border-accent"
            >
              <Command className="w-3 h-3" />K
            </button>
          </div>
        </form>

        {/* Minimalist App-Tile Quick Dials (Safari / Arc style) */}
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
                onClick={() => openUrl(dial.url)}
                className="group relative flex flex-col items-center gap-2 w-[72px] cursor-pointer"
              >
                <div
                  className="surface-specular flex items-center justify-center w-14 h-14 rounded-2xl text-white font-semibold text-[15px] tracking-tight border border-white/10 group-hover:-translate-y-0.5 transition-transform"
                  style={{ backgroundColor: dial.color }}
                >
                  {dial.badge || dial.title.charAt(0).toUpperCase() || <Globe className="w-5 h-5" />}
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
                  className="absolute -top-1.5 right-0.5 w-5 h-5 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center opacity-0 group-hover:opacity-100 hover:text-rose-400 transition-opacity"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
            ))}

            {/* Minimalist "+" Add Tile */}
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
      </div>

      {/* Whisper-Quiet Bottom Floating Telemetry Pill + Backdrop Picker */}
      <div className="max-w-4xl w-full mx-auto pt-8 pb-1 flex items-center justify-center relative">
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
            <span className="capitalize font-medium text-chrome">{settings.eco.mode}</span>
          </button>
        </div>

        {/* Discreet Bottom-Right Ambient Backdrop Picker */}
        <div className="fixed bottom-4 right-4 z-20">
          {paletteMenuOpen && (
            <div className="surface-popover mb-2 p-2 rounded-2xl bg-chrome-surface border border-chrome space-y-1 w-44">
              {BACKDROPS.map((b) => (
                <button
                  key={b.id}
                  type="button"
                  onClick={() => handleSelectBackdrop(b.id)}
                  className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-xl text-[11px] text-left transition-colors ${
                    backdrop === b.id
                      ? 'bg-accent-soft text-accent font-semibold'
                      : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                  }`}
                >
                  <span
                    className="w-3 h-3 rounded-full shrink-0"
                    style={{ backgroundColor: b.swatch }}
                  />
                  <span className="truncate">{b.label}</span>
                </button>
              ))}
            </div>
          )}
          <button
            type="button"
            aria-label="Change ambient backdrop"
            title={activeBackdrop.label}
            onClick={() => setPaletteMenuOpen((v) => !v)}
            className="surface-specular btn-ghost w-8 h-8 rounded-full bg-chrome-surface border border-chrome ml-auto flex"
          >
            <Palette className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
};
