/// <reference types="vite/client" />
import { INTERNAL_NEW_TAB_URL, SEARCH_ENGINES } from '@shared/constants';
import type { BrowserSettings } from '@shared/types';
import type { TunnelConfig, TunnelMode } from '@shared/security-types';
import { getHostname, hasUnsafeUrlScheme, isSafeNavigationUrl } from '../../utils/format';

export const BOOSTS_STORAGE_KEY = 'aether.siteBoosts';
export const SESSIONS_STORAGE_KEY = 'aether.savedSessions';
export const READING_LIST_KEY = 'aether.readingList';
export const NOTES_KEY = 'aether.quickNotes';

export function logPreviewDebug(scope: string, err: unknown): void {
  if (typeof import.meta !== 'undefined' && import.meta.env?.DEV) {
    console.debug('[previewFallback]', scope, err);
  }
}

export function readStorageJson<T>(key: string, fallback: T): T {
  try {
    if (typeof localStorage === 'undefined') return fallback;
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch (err) {
    logPreviewDebug('localStorage.readJson', err);
    return fallback;
  }
}

export function writeStorageJson(key: string, value: unknown): void {
  try {
    if (typeof localStorage === 'undefined') return;
    localStorage.setItem(key, JSON.stringify(value));
  } catch (err) {
    logPreviewDebug('localStorage.writeJson', err);
  }
}

export function normalizeForgetfulDomain(input: string): string {
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return '';
  try {
    const candidate = trimmed.includes('://') ? trimmed : `https://${trimmed}`;
    return new URL(candidate).hostname.toLowerCase();
  } catch {
    return trimmed.split('/')[0]?.split(':')[0] ?? '';
  }
}

export function resolveNavigationTarget(input: string, settings: BrowserSettings): string {
  const trimmed = input.trim();
  if (!trimmed) return INTERNAL_NEW_TAB_URL;
  if (hasUnsafeUrlScheme(trimmed)) {
    return INTERNAL_NEW_TAB_URL;
  }
  if (isSafeNavigationUrl(trimmed)) {
    return trimmed;
  }
  if (
    !/\s/.test(trimmed) &&
    (/^localhost(:\d+)?(\/.*)?$/i.test(trimmed) ||
      /^\d{1,3}(\.\d{1,3}){3}(:\d+)?(\/.*)?$/.test(trimmed) ||
      /^[a-z0-9-]+(\.[a-z0-9-]+)+(:[0-9]+)?(\/.*)?$/i.test(trimmed))
  ) {
    return `https://${trimmed}`;
  }
  const engine =
    settings.customSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
    SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ??
    SEARCH_ENGINES[0];
  if (!engine) return `https://duckduckgo.com/?q=${encodeURIComponent(trimmed)}`;
  const encoded = encodeURIComponent(trimmed);
  return engine.searchUrl.includes('{query}')
    ? engine.searchUrl.replace('{query}', encoded)
    : `${engine.searchUrl}${encoded}`;
}

export function clamp(val: number, min: number, max: number): number {
  if (!Number.isFinite(val)) return min;
  return Math.min(max, Math.max(min, val));
}

export function normalizeTunnelMode(mode: unknown): TunnelMode {
  if (mode === 'doh' || mode === 'fast-dpi' || mode === 'tor' || mode === 'proxy' || mode === 'off') {
    return mode;
  }
  return 'off';
}

export function sanitizeCustomProxyUrl(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512 || /[\r\n\0\s]/.test(trimmed)) return '';
  try {
    const parsed = new URL(trimmed);
    const scheme = parsed.protocol.replace(/:$/, '').toLowerCase();
    if (!['socks5', 'socks5h', 'http', 'https'].includes(scheme)) return '';
    if (!parsed.hostname) return '';
    if (parsed.port === '0') return '';
    return trimmed;
  } catch {
    return '';
  }
}

export function formatRedactedProxyDisplay(raw: string): string {
  const clean = sanitizeCustomProxyUrl(raw);
  if (!clean) return '';
  try {
    const parsed = new URL(clean);
    const scheme =
      parsed.protocol.replace(/:$/, '').toLowerCase() === 'socks5h'
        ? 'socks5'
        : parsed.protocol.replace(/:$/, '').toLowerCase();
    const defaultPort = scheme === 'socks5' ? '1080' : scheme === 'https' ? '443' : '8080';
    return `${scheme}://${parsed.hostname}:${parsed.port || defaultPort}`;
  } catch {
    return '';
  }
}

export function detectCardBrand(cardNumber: string): string {
  const digits = cardNumber.replace(/\D/g, '');
  if (digits.startsWith('4')) return 'Visa';
  if (digits.startsWith('34') || digits.startsWith('37')) return 'Amex';
  if (digits.startsWith('6011') || digits.startsWith('65')) return 'Discover';
  const two = Number(digits.slice(0, 2));
  const four = Number(digits.slice(0, 4));
  if ((two >= 51 && two <= 55) || (four >= 2221 && four <= 2720)) return 'Mastercard';
  return 'Card';
}

export function sanitizeTorBridges(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((v): v is string => typeof v === 'string')
    .map((s) => s.trim())
    .filter((s) => s.length > 0 && s.length <= 512 && !/[\r\n\0]/.test(s))
    .slice(0, 64);
}

export function sanitizeTunnelConfig(cfg: TunnelConfig): TunnelConfig {
  const cc = typeof cfg.torExitCountry === 'string' ? cfg.torExitCountry.trim().toUpperCase() : '';
  return {
    mode: normalizeTunnelMode(cfg.mode),
    autoConnectOnStart: Boolean(cfg.autoConnectOnStart),
    dpiSplitSni: Boolean(cfg.dpiSplitSni),
    dpiChunkSize: Math.round(clamp(Number(cfg.dpiChunkSize), 1, 32)),
    blockLanInTor: Boolean(cfg.blockLanInTor),
    torExitCountry: /^[A-Z]{2}$/.test(cc) ? cc : '',
    customProxyUrl: sanitizeCustomProxyUrl(cfg.customProxyUrl),
    ...(cfg.torBridges !== undefined ? { torBridges: sanitizeTorBridges(cfg.torBridges) } : {}),
    ...(cfg.torEphemeralPrivate !== undefined
      ? { torEphemeralPrivate: Boolean(cfg.torEphemeralPrivate) }
      : {}),
  };
}

export function previewInternalTitle(url: string): string {
  const route = (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
  if (route === 'settings') return 'Settings';
  if (route === 'bookmarks') return 'Bookmarks';
  if (route === 'history') return 'History';
  if (route === 'downloads') return 'Downloads';
  if (route === 'vault') return 'Password Vault';
  if (route === 'performance') return 'Performance';
  if (route === 'extensions') return 'Extensions';
  if (route === 'profiles') return 'Profiles';
  if (route === 'work') return 'Aether Work';
  if (route === 'error') return 'Page Error';
  return 'New Tab';
}

export function previewTitleForUrl(url: string): string {
  if (url.startsWith('aether://')) return previewInternalTitle(url);
  return getHostname(url) || url;
}
