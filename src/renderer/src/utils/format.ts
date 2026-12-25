export { getGroupColorHex } from './theme';

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'] as const;
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx] ?? 'B'}`;
}

export function formatMB(mb: number): string {
  if (!Number.isFinite(mb) || mb <= 0) return '0 MB';
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  return `${Math.round(mb)} MB`;
}

export function formatKB(kb: number): string {
  if (!Number.isFinite(kb) || kb <= 0) return '0 MB';
  return formatMB(kb / 1024);
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0 B/s';
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatCountdown(seconds: number): string {
  const safe = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

const INTL_LOCALE_MAP: Record<string, string> = {
  tr: 'tr-TR',
  en: 'en-US',
  de: 'de-DE',
  fr: 'fr-FR',
  es: 'es-ES',
};

export function resolveIntlLocale(locale?: string): string | undefined {
  if (!locale) return undefined;
  const normalized = locale.trim().toLowerCase();
  return INTL_LOCALE_MAP[normalized] ?? (INTL_LOCALE_MAP[normalized.slice(0, 2)] ?? locale);
}

const INTL_CACHE_LIMIT = 24;
const dateFormatterCache = new Map<string, Intl.DateTimeFormat>();
const timeFormatterCache = new Map<string, Intl.DateTimeFormat>();
const dateTimeFormatterCache = new Map<string, Intl.DateTimeFormat>();
const numberFormatterCache = new Map<string, Intl.NumberFormat>();
const relativeTimeFormatterCache = new Map<string, Intl.RelativeTimeFormat>();

function getCachedFormatter<T>(
  cache: Map<string, T>,
  key: string,
  create: () => T
): T {
  const existing = cache.get(key);
  if (existing) return existing;
  if (cache.size >= INTL_CACHE_LIMIT) {
    const oldestKey = cache.keys().next().value;
    if (oldestKey !== undefined) {
      cache.delete(oldestKey);
    }
  }
  const created = create();
  cache.set(key, created);
  return created;
}

function buildIntlOptionsKey(
  locale: string | undefined,
  options?: Intl.DateTimeFormatOptions
): string {
  const base = locale ?? '__default__';
  if (!options) return base;
  return `${base}:${Object.keys(options)
    .sort()
    .map((k) => `${k}=${String(options[k as keyof Intl.DateTimeFormatOptions])}`)
    .join(',')}`;
}

export function formatDate(
  input: number | Date,
  locale?: string,
  options?: Intl.DateTimeFormatOptions
): string {
  const date = input instanceof Date ? input : new Date(input);
  if (Number.isNaN(date.getTime())) return '';
  const resolved = resolveIntlLocale(locale);
  try {
    return getCachedFormatter(
      dateFormatterCache,
      buildIntlOptionsKey(resolved, options),
      () => new Intl.DateTimeFormat(resolved, options)
    ).format(date);
  } catch {
    try {
      return date.toLocaleDateString('en-US', options);
    } catch {
      return date.toLocaleDateString('en-US');
    }
  }
}

export function formatTime(
  input: number | Date,
  locale?: string,
  options: Intl.DateTimeFormatOptions = { hour: '2-digit', minute: '2-digit' }
): string {
  const date = input instanceof Date ? input : new Date(input);
  if (Number.isNaN(date.getTime())) return '';
  const resolved = resolveIntlLocale(locale);
  try {
    return getCachedFormatter(
      timeFormatterCache,
      buildIntlOptionsKey(resolved, options),
      () => new Intl.DateTimeFormat(resolved, options)
    ).format(date);
  } catch {
    try {
      return date.toLocaleTimeString('en-US', options);
    } catch {
      return date.toLocaleTimeString('en-US');
    }
  }
}

export function formatDateTime(
  input: number | Date,
  locale?: string,
  options?: Intl.DateTimeFormatOptions
): string {
  const date = input instanceof Date ? input : new Date(input);
  if (Number.isNaN(date.getTime())) return '';
  const resolved = resolveIntlLocale(locale);
  try {
    return getCachedFormatter(
      dateTimeFormatterCache,
      buildIntlOptionsKey(resolved, options),
      () => new Intl.DateTimeFormat(resolved, options)
    ).format(date);
  } catch {
    try {
      return date.toLocaleString('en-US', options);
    } catch {
      return date.toLocaleString('en-US');
    }
  }
}

export function formatNumber(value: number, locale?: string): string {
  if (!Number.isFinite(value)) return '0';
  const resolved = resolveIntlLocale(locale);
  try {
    return getCachedFormatter(
      numberFormatterCache,
      resolved ?? '__default__',
      () => new Intl.NumberFormat(resolved)
    ).format(value);
  } catch {
    return value.toLocaleString('en-US');
  }
}

export interface RelativeTimeLabels {
  justNow: string;
  minutesAgo: (count: number) => string;
  hoursAgo: (count: number) => string;
}

export function normalizeTimestampMs(ts: number): number {
  if (typeof ts !== 'number' || !Number.isFinite(ts) || ts <= 0) return 0;
  return ts < 1_000_000_000_000 ? ts * 1000 : ts;
}

function getRelativeTimeFormatter(
  locale: string,
  numeric: 'always' | 'auto'
): Intl.RelativeTimeFormat {
  const resolved = resolveIntlLocale(locale) ?? locale;
  const key = `${resolved}:${numeric}:narrow`;
  return getCachedFormatter(
    relativeTimeFormatterCache,
    key,
    () =>
      new Intl.RelativeTimeFormat(resolved, {
        numeric,
        style: 'narrow',
      })
  );
}

export function formatRelativeTime(
  timestamp: number,
  labels?: RelativeTimeLabels,
  locale?: string
): string {
  if (!Number.isFinite(timestamp)) return '';
  const tsMs = timestamp > 0 ? normalizeTimestampMs(timestamp) : timestamp;
  const diff = Date.now() - tsMs;
  if (diff < 60_000) {
    if (labels) return labels.justNow;
    if (locale) {
      try {
        return getRelativeTimeFormatter(locale, 'auto').format(0, 'second');
      } catch {
        // fallback below
      }
    }
    return 'Just now';
  }
  if (diff < 3_600_000) {
    const mins = Math.floor(diff / 60_000);
    if (labels) return labels.minutesAgo(mins);
    if (locale) {
      try {
        return getRelativeTimeFormatter(locale, 'always').format(-mins, 'minute');
      } catch {
        // fallback below
      }
    }
    return `${mins}m ago`;
  }
  if (diff < 86_400_000) {
    const hours = Math.floor(diff / 3_600_000);
    if (labels) return labels.hoursAgo(hours);
    if (locale) {
      try {
        return getRelativeTimeFormatter(locale, 'always').format(-hours, 'hour');
      } catch {
        // fallback below
      }
    }
    return `${hours}h ago`;
  }
  return formatDate(tsMs, locale);
}

export function getHostname(url: string): string {
  if (!url) return '';
  const trimmed = url.trim();
  const unwrapped = /^view-source:/i.test(trimmed)
    ? trimmed.slice('view-source:'.length).trim()
    : trimmed;
  if (!unwrapped) return '';
  if (/^aether:\/\//i.test(unwrapped)) return unwrapped;
  if (/^about:/i.test(unwrapped)) return unwrapped.split(/[?#]/)[0]!.toLowerCase();
  if (/^data:/i.test(unwrapped)) return 'data:';
  try {
    return new URL(unwrapped).hostname || unwrapped;
  } catch {
    return url;
  }
}

export function getOriginFromUrl(raw?: string | null): string | null {
  if (!raw || typeof raw !== 'string') return null;
  try {
    const parsed = new URL(raw);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.origin.toLowerCase();
    }
    return null;
  } catch {
    return null;
  }
}

export function isInternalUrl(url: string): boolean {
  return typeof url === 'string' && /^aether:\/\//i.test(url.trim());
}

/**
 * Strips ASCII control characters & whitespace before inspecting a URL's scheme
 * so obfuscated payloads like `java\tscript:alert(1)` are still detected.
 */
function normalizeUrlForSchemeCheck(rawUrl: string): string {
  return rawUrl.replace(/[\u0000-\u0020\u007f]+/g, '');
}

const UNSAFE_NAVIGATION_SCHEME_RE =
  /^(javascript|vbscript|jscript|livescript|mocha|tcl|feed|data|file|blob|filesystem):/i;

/**
 * Returns true if the URL explicitly uses an unsafe/executable scheme
 * (including obfuscated control-char/whitespace variants).
 */
export function hasUnsafeUrlScheme(rawUrl?: string | null): boolean {
  if (typeof rawUrl !== 'string') return false;
  const compact = normalizeUrlForSchemeCheck(rawUrl);
  if (!compact) return false;
  if (UNSAFE_NAVIGATION_SCHEME_RE.test(compact)) return true;
  if (/^view-source:/i.test(compact)) {
    const inner = compact.slice('view-source:'.length);
    return !/^https?:/i.test(inner);
  }
  return false;
}

/**
 * Returns true only for safe navigable browser URLs (`http:`, `https:`, `aether:`,
 * `about:blank`, or `view-source:http(s)://...`). Rejects `javascript:`, `vbscript:`,
 * `data:`, `file:`, `blob:`, and control characters.
 */
export function isSafeNavigationUrl(rawUrl?: string | null): rawUrl is string {
  if (typeof rawUrl !== 'string') return false;
  const trimmed = rawUrl.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return false;
  if (hasUnsafeUrlScheme(trimmed)) return false;
  if (/^about:blank$/i.test(trimmed)) return true;
  if (/^aether:\/\/[a-z0-9-]+(?:[/?#].*)?$/i.test(trimmed)) return true;
  if (/^view-source:(https?:\/\/.+)$/i.test(trimmed)) {
    try {
      const inner = new URL(trimmed.slice('view-source:'.length));
      return inner.protocol === 'http:' || inner.protocol === 'https:';
    } catch {
      return false;
    }
  }
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

/**
 * Only renders chrome UI images with schemes permitted by CHROME_CSP:
 * same-origin paths (`/...`), `data:image/*`, `blob:`, `aether://`,
 * `aether-chrome://localhost/(favicon|thumb)/`, and `https://aether-chrome.localhost/(favicon|thumb)/`.
 * Rejects arbitrary `http(s):`, non-image `data:` URLs, protocol-relative URLs (`//...`, `/\...`), and control characters.
 */
export function isSafeChromeImageSrc(src?: string | null): src is string {
  if (typeof src !== 'string') return false;
  const trimmed = src.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return false;
  return /^(data:image\/|blob:|aether:\/\/|aether-chrome:\/\/localhost\/(?:favicon|thumb)\/|https:\/\/aether-chrome\.localhost\/(?:favicon|thumb)\/|\/(?![/\\]))/i.test(
    trimmed
  );
}

const INTERNAL_PAGE_TITLE_KEYS: Record<string, string> = {
  newtab: 'tabs.newTab',
  settings: 'settings.title',
  bookmarks: 'bookmarks.title',
  history: 'history.title',
  downloads: 'downloads.title',
  vault: 'vault.title',
  performance: 'perf.title',
  extensions: 'extensions.title',
  profiles: 'profiles.title',
  work: 'work.title',
  error: 'error.pageTitle',
};

function getInternalPageTitleKey(url: string): string | null {
  if (!isInternalUrl(url)) return null;
  const host = (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
  return INTERNAL_PAGE_TITLE_KEYS[host || 'newtab'] ?? null;
}

export function getDisplayTabTitle(
  tab: { url: string; title: string },
  t: (key: string) => string
): string {
  const internalKey = getInternalPageTitleKey(tab.url);
  if (internalKey) return t(internalKey);
  return tab.title || tab.url || t('tabs.newTab');
}

/**
 * Safe, sandboxed arithmetic evaluator for Omnibox inline calculator (e.g. `= (128 * 4) / 16`).
 * Accepts only digits, decimals, parentheses, whitespace, and + - * / % ^ operators.
 */
export function evaluateSafeMath(raw: string): string | null {
  const expr = raw.trim().replace(/^=\s*/, '');
  if (!expr || expr.length > 80) return null;
  if (!/^[0-9+\-*/().%\s^]+$/.test(expr)) return null;
  if (!/[0-9]/.test(expr)) return null;

  try {
    const tokens = tokenizeMath(expr);
    if (!tokens || tokens.length === 0) return null;
    const state = { pos: 0 };
    const result = parseAddSub(tokens, state);
    if (state.pos !== tokens.length || !Number.isFinite(result)) return null;
    const rounded = Math.round(result * 1e10) / 1e10;
    return String(rounded);
  } catch {
    return null;
  }
}

type MathToken = { type: 'num'; val: number } | { type: 'op'; val: string };

function tokenizeMath(expr: string): MathToken[] | null {
  const tokens: MathToken[] = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr.charAt(i);
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (/[0-9.]/.test(ch)) {
      let numStr = '';
      while (i < expr.length && /[0-9.]/.test(expr.charAt(i))) {
        numStr += expr.charAt(i++);
      }
      const val = Number(numStr);
      if (Number.isNaN(val)) return null;
      tokens.push({ type: 'num', val });
      continue;
    }
    if ('+-*/%^()'.includes(ch)) {
      tokens.push({ type: 'op', val: ch });
      i++;
      continue;
    }
    return null;
  }
  return tokens;
}

function parseAddSub(tokens: MathToken[], s: { pos: number }): number {
  let left = parseMulDiv(tokens, s);
  while (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t && t.type === 'op' && (t.val === '+' || t.val === '-')) {
      s.pos++;
      const right = parseMulDiv(tokens, s);
      left = t.val === '+' ? left + right : left - right;
    } else {
      break;
    }
  }
  return left;
}

function parseMulDiv(tokens: MathToken[], s: { pos: number }): number {
  let left = parseUnary(tokens, s);
  while (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t && t.type === 'op' && (t.val === '*' || t.val === '/' || t.val === '%')) {
      s.pos++;
      const right = parseUnary(tokens, s);
      if (t.val === '*') left *= right;
      else if (t.val === '/') {
        if (right === 0) throw new Error('div0');
        left /= right;
      } else left %= right;
    } else {
      break;
    }
  }
  return left;
}

function parseUnary(tokens: MathToken[], s: { pos: number }): number {
  const t = tokens[s.pos];
  if (t && t.type === 'op' && (t.val === '+' || t.val === '-')) {
    s.pos++;
    const val = parseUnary(tokens, s);
    return t.val === '-' ? -val : val;
  }
  return parsePow(tokens, s);
}

function parsePow(tokens: MathToken[], s: { pos: number }): number {
  let base = parsePrimary(tokens, s);
  if (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t && t.type === 'op' && t.val === '^') {
      s.pos++;
      const exp = parseUnary(tokens, s);
      base = Math.pow(base, exp);
    }
  }
  return base;
}

function parsePrimary(tokens: MathToken[], s: { pos: number }): number {
  const t = tokens[s.pos];
  if (!t) throw new Error('eof');
  if (t.type === 'num') {
    s.pos++;
    return t.val;
  }
  if (t.type === 'op' && t.val === '(') {
    s.pos++;
    const val = parseAddSub(tokens, s);
    const close = tokens[s.pos];
    if (!close || close.type !== 'op' || close.val !== ')') throw new Error('paren');
    s.pos++;
    return val;
  }
  throw new Error('unexpected');
}

export function fuzzyMatch(query: string, text: string): number {
  const q = query.trim().toLowerCase();
  const t = text.toLowerCase();
  if (!q) return 1;
  if (t === q) return 100;
  if (t.startsWith(q)) return 85;
  const idx = t.indexOf(q);
  if (idx !== -1) return 70 - Math.min(idx, 30);

  let qi = 0;
  let score = 0;
  for (let ti = 0; ti < t.length && qi < q.length; ti++) {
    if (t[ti] === q[qi]) {
      qi++;
      score += 5;
    }
  }
  return qi === q.length ? score : 0;
}

export function isValidCustomProxyUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512 || /[\r\n\0\s]/.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    const scheme = parsed.protocol.replace(/:$/, '').toLowerCase();
    if (!['socks5', 'socks5h', 'http', 'https'].includes(scheme)) return false;
    if (!parsed.hostname) return false;
    if (parsed.port === '0') return false;
    return true;
  } catch {
    return false;
  }
}
