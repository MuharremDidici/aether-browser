import { isSafeChromeImageSrc } from '../../../utils/format';

export interface QuickDial {
  id: string;
  title: string;
  url: string;
  color: string;
  badge?: string;
  favicon?: string;
}

export type BackdropId =
  | 'accent-sync'
  | 'aurora'
  | 'ocean'
  | 'emerald'
  | 'dusk'
  | 'mesh-violet'
  | 'mesh-sunset'
  | 'minimal';

export interface BackdropOption {
  id: BackdropId;
  labelKey: string;
  label: string;
  className: string;
  backgroundImage?: string;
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
  {
    id: 'aurora',
    labelKey: 'newtab.backdropAurora',
    label: 'Aurora',
    className: 'backdrop-aurora',
    swatch: '#6366f1',
  },
  {
    id: 'ocean',
    labelKey: 'newtab.backdropOcean',
    label: 'Ocean',
    className: 'backdrop-ocean',
    swatch: '#06b6d4',
  },
  {
    id: 'emerald',
    labelKey: 'newtab.backdropEmerald',
    label: 'Emerald',
    className: 'backdrop-emerald',
    swatch: '#10b981',
  },
  {
    id: 'dusk',
    labelKey: 'newtab.backdropDusk',
    label: 'Dusk',
    className: 'backdrop-dusk',
    swatch: '#f59e0b',
  },
  {
    id: 'mesh-violet',
    labelKey: 'newtab.backdropMeshViolet',
    label: 'Nebula Mesh',
    className: '',
    backgroundImage:
      'radial-gradient(ellipse 65% 48% at 22% 8%, rgba(139, 92, 246, 0.24), transparent 70%), radial-gradient(ellipse 55% 42% at 82% 18%, rgba(236, 72, 153, 0.16), transparent 68%), radial-gradient(ellipse 50% 45% at 50% 92%, rgba(56, 189, 248, 0.12), transparent 70%)',
    swatch: '#a855f7',
  },
  {
    id: 'mesh-sunset',
    labelKey: 'newtab.backdropMeshSunset',
    label: 'Horizon Mesh',
    className: '',
    backgroundImage:
      'radial-gradient(ellipse 68% 50% at 78% 10%, rgba(249, 115, 22, 0.22), transparent 70%), radial-gradient(ellipse 52% 40% at 18% 20%, rgba(244, 63, 94, 0.16), transparent 68%), radial-gradient(ellipse 60% 40% at 50% 95%, rgba(99, 102, 241, 0.12), transparent 70%)',
    swatch: '#f97316',
  },
  {
    id: 'minimal',
    labelKey: 'newtab.backdropMinimal',
    label: 'Minimal',
    className: 'backdrop-minimal',
    swatch: '#475569',
  },
];

export function getBackdropLabel(
  opt: Pick<BackdropOption, 'id' | 'label' | 'labelKey'>,
  t: (key: string) => string
): string {
  return opt.labelKey ? t(opt.labelKey) : opt.label;
}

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
export const MAX_UPLOAD_WALLPAPER_BYTES = 2 * 1024 * 1024;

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
    if (!Array.isArray(parsed)) return DEFAULT_QUICK_DIALS;
    const valid: QuickDial[] = [];
    for (const item of parsed) {
      if (!item || typeof item !== 'object') continue;
      const candidate = item as Record<string, unknown>;
      if (typeof candidate.id !== 'string' || !candidate.id.trim()) continue;
      if (typeof candidate.title !== 'string' || !candidate.title.trim()) continue;
      if (typeof candidate.url !== 'string') continue;
      const safeUrl = normalizeQuickDialUrl(candidate.url);
      if (!safeUrl) continue;
      const rawColor = typeof candidate.color === 'string' ? candidate.color.trim() : '';
      const color = /^#[0-9a-f]{3,8}$/i.test(rawColor)
        ? rawColor
        : (DIAL_COLORS[valid.length % DIAL_COLORS.length] ?? '#4f46e5');
      const title = candidate.title.trim();
      const badge =
        typeof candidate.badge === 'string' && candidate.badge.trim()
          ? candidate.badge.trim().slice(0, 4)
          : title.slice(0, 2).toUpperCase();
      const favicon =
        typeof candidate.favicon === 'string' && isSafeChromeImageSrc(candidate.favicon)
          ? candidate.favicon
          : undefined;
      valid.push({
        id: candidate.id.trim(),
        title,
        url: safeUrl,
        color,
        badge,
        ...(favicon ? { favicon } : {}),
      });
    }
    if (valid.length > 0) {
      return valid;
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

/**
 * Validates and normalizes Quick Dial URLs strictly (`http:`, `https:`, `aether:` only).
 */
export function normalizeQuickDialUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || /[\r\n\0]/.test(trimmed)) return null;
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        return parsed.hostname ? parsed.toString() : null;
      }
      if (parsed.protocol === 'aether:') {
        return parsed.toString();
      }
      return null;
    } catch {
      return null;
    }
  }
  if (/\s/.test(trimmed)) return null;
  try {
    const candidate = new URL(`https://${trimmed}`);
    if (!candidate.hostname || (!candidate.hostname.includes('.') && candidate.hostname !== 'localhost')) {
      return null;
    }
    return candidate.toString();
  } catch {
    return null;
  }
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
