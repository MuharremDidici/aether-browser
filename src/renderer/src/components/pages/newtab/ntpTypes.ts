export interface QuickDial {
  id: string;
  title: string;
  url: string;
  color: string;
  badge?: string;
}

export type BackdropId = 'accent-sync' | 'aurora' | 'ocean' | 'emerald' | 'dusk' | 'minimal';

export interface BackdropOption {
  id: BackdropId;
  labelKey?: string;
  label: string;
  className: string;
  swatch: string;
}

export const BACKDROPS: BackdropOption[] = [
  {
    id: 'accent-sync',
    labelKey: 'settings.backdropSync',
    label: 'Accent Sync',
    className: 'backdrop-accent-sync',
    swatch: 'var(--aether-accent)',
  },
  { id: 'aurora', label: 'Aurora', className: 'backdrop-aurora', swatch: '#6366f1' },
  { id: 'ocean', label: 'Ocean', className: 'backdrop-ocean', swatch: '#06b6d4' },
  { id: 'emerald', label: 'Emerald', className: 'backdrop-emerald', swatch: '#10b981' },
  { id: 'dusk', label: 'Dusk', className: 'backdrop-dusk', swatch: '#f59e0b' },
  { id: 'minimal', label: 'Minimal', className: 'backdrop-minimal', swatch: '#475569' },
];

export const DIAL_COLORS = [
  '#dc2626',
  '#27272a',
  '#4f46e5',
  '#2563eb',
  '#059669',
  '#ea580c',
  '#0d9488',
  '#7c3aed',
];

export const QUICK_DIALS_KEY = 'aether.quickDials.v2';
export const BACKDROP_KEY = 'aether.newtab.backdrop';
export const IMPORT_CTA_DISMISSED_KEY = 'aether.newtab.importCtaDismissed';
export const ONBOARDING_DISMISSED_KEY = 'aether.onboarding.dismissed';

export const DEFAULT_QUICK_DIALS: QuickDial[] = [
  { id: 'd-yt', title: 'YouTube', url: 'https://www.youtube.com', color: '#dc2626', badge: 'YT' },
  { id: 'd-x', title: 'X', url: 'https://x.com', color: '#27272a', badge: 'X' },
  { id: 'd-gh', title: 'GitHub', url: 'https://github.com', color: '#4f46e5', badge: 'GH' },
  { id: 'd-g', title: 'Google', url: 'https://www.google.com', color: '#2563eb', badge: 'G' },
  { id: 'd-w', title: 'Wikipedia', url: 'https://www.wikipedia.org', color: '#059669', badge: 'W' },
  { id: 'd-r', title: 'Reddit', url: 'https://www.reddit.com', color: '#ea580c', badge: 'R' },
  { id: 'd-gpt', title: 'ChatGPT', url: 'https://chatgpt.com', color: '#0d9488', badge: 'AI' },
  { id: 'd-tw', title: 'Twitch', url: 'https://www.twitch.tv', color: '#7c3aed', badge: 'TV' },
];

export function loadQuickDials(): QuickDial[] {
  try {
    const raw = localStorage.getItem(QUICK_DIALS_KEY);
    if (!raw) return DEFAULT_QUICK_DIALS;
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length > 0) {
      return parsed as QuickDial[];
    }
  } catch {
    // fallback
  }
  return DEFAULT_QUICK_DIALS;
}

export function saveQuickDials(dials: QuickDial[]): void {
  try {
    localStorage.setItem(QUICK_DIALS_KEY, JSON.stringify(dials));
  } catch {
    // ignore
  }
}

export function loadBackdrop(): BackdropId {
  try {
    const saved = localStorage.getItem(BACKDROP_KEY) as BackdropId | null;
    if (saved && BACKDROPS.some((b) => b.id === saved)) return saved;
  } catch {
    // ignore
  }
  return 'aurora';
}

export function isDirectUrlOrBang(raw: string): boolean {
  if (/^(https?|aether|about|view-source):/i.test(raw)) return true;
  if (raw.startsWith('!') || raw.startsWith('=')) return true;
  if (!raw.includes(' ') && /^[a-z0-9-]+(\.[a-z]{2,})(:[0-9]+)?(\/.*)?$/i.test(raw)) return true;
  if (/^localhost(:[0-9]+)?(\/.*)?$/i.test(raw)) return true;
  return false;
}

const SAFE_DATA_IMAGE_WALLPAPER_RE =
  /^data:image\/(png|jpeg|webp|gif);(?:charset=[a-z0-9-]+;)?base64,[A-Za-z0-9+/=]+$/i;

/**
 * Validates custom NTP wallpaper URLs strictly:
 * allows `https://` URLs with a valid host or safe `data:image/(png|jpeg|webp|gif);...;base64,...` URIs.
 */
export function validateCustomWallpaperUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || /[\r\n\0<>"]/.test(trimmed)) return null;

  if (/^https:\/\//i.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === 'https:' && parsed.hostname.length > 0) {
        return parsed.toString();
      }
    } catch {
      return null;
    }
    return null;
  }

  if (SAFE_DATA_IMAGE_WALLPAPER_RE.test(trimmed)) {
    return trimmed;
  }

  return null;
}

export function toCssBackgroundImageUrl(safeUrl: string): string {
  return `url("${safeUrl.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}")`;
}
