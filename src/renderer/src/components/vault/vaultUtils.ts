export const MIN_MASTER_PASSWORD_LENGTH = 10;
export const NEVER_SAVE_STORAGE_KEY = 'aether.vault.neverSaveOrigins';
export const NEVER_SAVE_CHANGED_EVENT = 'aether:vault-never-save-changed';
export const CLIPBOARD_TIMEOUT_STORAGE_KEY = 'aether_vault_clipboard_secs';
export const CLIPBOARD_TIMEOUT_OPTIONS = [15, 30, 60, 120] as const;
export const DEFAULT_CLIPBOARD_TIMEOUT_SECS = 30;

const VAULT_CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;
const EXPLICIT_SCHEME_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:/;
const BARE_HOST_RE =
  /^(localhost|\[[0-9a-fA-F:]+\]|[a-zA-Z0-9](?:[a-zA-Z0-9-]*[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]*[a-zA-Z0-9])?)+)(:\d{1,5})?(?:[/?#].*)?$/;
const LOCALHOST_PORT_RE = /^localhost:\d{1,5}(?:[/?#].*)?$/i;

/**
 * Validates and normalizes a vault entry origin to a strict `http:` or `https:` origin.
 * Auto-prepends `https://` for bare domains (e.g. `github.com`), returns `''` for empty input,
 * or `null` for unsafe schemes (`javascript:`, `data:`, `file:`, `vbscript:`, `about:`, `blob:`),
 * control characters, or malformed hosts.
 */
export function normalizeVaultOrigin(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  if (VAULT_CONTROL_CHAR_RE.test(trimmed)) return null;

  let candidate = trimmed;
  if (EXPLICIT_SCHEME_RE.test(trimmed)) {
    const lower = trimmed.toLowerCase();
    if (lower.startsWith('http://') || lower.startsWith('https://')) {
      candidate = trimmed;
    } else if (LOCALHOST_PORT_RE.test(trimmed)) {
      candidate = `http://${trimmed}`;
    } else {
      return null;
    }
  } else {
    if (trimmed.startsWith('//') || !BARE_HOST_RE.test(trimmed)) {
      return null;
    }
    candidate = `https://${trimmed}`;
  }

  try {
    const parsed = new URL(candidate);
    if ((parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || !parsed.hostname) {
      return null;
    }
    return parsed.origin;
  } catch {
    return null;
  }
}

/**
 * Returns a strict `http:` or `https:` URL string safe for opening in a browser tab,
 * or `null` if invalid/unsafe.
 */
export function isSafeHttpUrl(raw?: string | null): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || VAULT_CONTROL_CHAR_RE.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if ((parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || !parsed.hostname) {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

export function loadClipboardTimeoutSecs(): number {
  try {
    const raw = localStorage.getItem(CLIPBOARD_TIMEOUT_STORAGE_KEY);
    if (!raw) return DEFAULT_CLIPBOARD_TIMEOUT_SECS;
    const parsed = Number(raw);
    if (!Number.isFinite(parsed)) return DEFAULT_CLIPBOARD_TIMEOUT_SECS;
    return Math.min(120, Math.max(15, Math.round(parsed)));
  } catch {
    return DEFAULT_CLIPBOARD_TIMEOUT_SECS;
  }
}

export function saveClipboardTimeoutSecs(secs: number): number {
  const clamped = Math.min(120, Math.max(15, Math.round(Number(secs) || DEFAULT_CLIPBOARD_TIMEOUT_SECS)));
  try {
    localStorage.setItem(CLIPBOARD_TIMEOUT_STORAGE_KEY, String(clamped));
  } catch {
    // ignore storage errors
  }
  return clamped;
}

export function getAgeDays(ts?: number | null, nowMs = Date.now()): number | null {
  const ms = normalizeTimestampMs(ts);
  if (!ms) return null;
  const diff = Math.max(0, nowMs - ms);
  return Math.floor(diff / 86_400_000);
}

export function formatRelativeDays(
  ts: number | undefined | null,
  t: (key: string, vars?: Record<string, string | number>) => string,
  nowMs = Date.now()
): string {
  const days = getAgeDays(ts, nowMs);
  if (days === null) return t('vault.metaNeverUsed');
  if (days === 0) return t('vault.today');
  return t('vault.daysAgo', { days });
}

export type CardBrandKey = 'visa' | 'mastercard' | 'amex' | 'discover' | 'generic';

export function detectCardBrand(brand?: string | null): CardBrandKey {
  const normalized = (brand ?? '').trim().toLowerCase();
  if (normalized.includes('visa')) return 'visa';
  if (normalized.includes('master')) return 'mastercard';
  if (normalized.includes('amex') || normalized.includes('american')) return 'amex';
  if (normalized.includes('discover')) return 'discover';
  return 'generic';
}

export function estimatePassphraseEntropy(
  wordCount: number,
  includeNumber: boolean,
  capitalize: boolean
): number {
  const count = Math.max(1, Math.round(wordCount));
  // Conservative estimate assuming a ~2,048-word EFF-style dictionary (11 bits/word)
  return count * 11 + (includeNumber ? 10 : 0) + (capitalize ? count : 0);
}

export function loadNeverSaveOrigins(): string[] {
  try {
    const raw = localStorage.getItem(NEVER_SAVE_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed)
      ? parsed.filter((x): x is string => typeof x === 'string' && x.trim().length > 0)
      : [];
  } catch {
    return [];
  }
}

function saveNeverSaveOrigins(origins: string[]): void {
  try {
    localStorage.setItem(NEVER_SAVE_STORAGE_KEY, JSON.stringify(origins.slice(-200)));
    window.dispatchEvent(new Event(NEVER_SAVE_CHANGED_EVENT));
  } catch {
    // ignore storage errors
  }
}

export function addNeverSaveOrigin(origin: string): void {
  const trimmed = origin.trim();
  if (!trimmed) return;
  const list = loadNeverSaveOrigins();
  if (!list.includes(trimmed)) {
    saveNeverSaveOrigins([...list, trimmed]);
  }
}

export function removeNeverSaveOrigin(origin: string): void {
  const list = loadNeverSaveOrigins();
  const next = list.filter((item) => item !== origin);
  if (next.length !== list.length) {
    saveNeverSaveOrigins(next);
  }
}

export function clearNeverSaveOrigins(): void {
  saveNeverSaveOrigins([]);
}

export function normalizeTimestampMs(ts?: number | null): number {
  if (!ts || !Number.isFinite(ts)) return 0;
  // Handle either Unix seconds or milliseconds
  return ts < 1_000_000_000_000 ? ts * 1000 : ts;
}

function hasSequentialRun(chars: string[]): boolean {
  if (chars.length < 4) return false;
  let asc = 1;
  let desc = 1;
  for (let i = 1; i < chars.length; i++) {
    const prev = chars[i - 1]!.codePointAt(0) ?? 0;
    const curr = chars[i]!.codePointAt(0) ?? 0;
    if (curr === prev + 1) {
      asc++;
      desc = 1;
    } else if (curr === prev - 1) {
      desc++;
      asc = 1;
    } else {
      asc = 1;
      desc = 1;
    }
    if (asc >= 4 || desc >= 4) return true;
  }
  return false;
}

export function scorePasswordStrength(pwd: string): {
  level: 0 | 1 | 2 | 3 | 4;
  bits: number;
} {
  if (!pwd) return { level: 0, bits: 0 };
  const chars = Array.from(pwd);
  const len = chars.length;
  const hasLower = /[a-z]/u.test(pwd) || /\p{Ll}/u.test(pwd);
  const hasUpper = /[A-Z]/u.test(pwd) || /\p{Lu}/u.test(pwd);
  const hasDigits = /[0-9]/u.test(pwd) || /\p{Nd}/u.test(pwd);
  const hasSymbols = /[^\p{L}\p{N}]/u.test(pwd);
  const hasNonAscii = /[^\x00-\x7F]/u.test(pwd);

  let pool = 0;
  if (hasLower) pool += 26;
  if (hasUpper) pool += 26;
  if (hasDigits) pool += 10;
  if (hasSymbols) pool += 23;
  if (hasNonAscii && !hasLower && !hasUpper && !hasDigits && !hasSymbols) pool += 32;

  const uniqueCount = new Set(chars).size;
  const uniqueRatio = len > 0 ? uniqueCount / len : 0;
  const hasRepeatRun = /(.)\1{2,}/u.test(pwd);
  const hasSeq = hasSequentialRun(chars);

  let effectiveLen = len;
  if (uniqueCount <= 1) {
    effectiveLen = 1;
  } else if (uniqueRatio < 0.5) {
    effectiveLen = Math.max(uniqueCount, len * uniqueRatio * 1.4);
  }
  if (hasRepeatRun && effectiveLen > 2) {
    effectiveLen = Math.max(2, effectiveLen * 0.8);
  }

  const bits = pool > 0 ? Math.round(effectiveLen * Math.log2(pool)) : 0;

  let score = 0;
  if (len >= MIN_MASTER_PASSWORD_LENGTH) score++;
  if (len >= 14) score++;
  if (hasLower && hasUpper) score++;
  if (hasDigits && hasSymbols) score++;
  else if ((hasDigits || hasSymbols || hasNonAscii) && len >= MIN_MASTER_PASSWORD_LENGTH) score++;

  const classCount =
    Number(hasLower) + Number(hasUpper) + Number(hasDigits) + Number(hasSymbols);

  if (uniqueCount <= 2 || uniqueRatio < 0.35) {
    score = Math.min(score, 1);
  } else if (uniqueRatio < 0.55 || hasRepeatRun || (hasSeq && classCount < 3)) {
    score = Math.max(1, score - 1);
  }

  const level = Math.min(4, Math.max(1, score)) as 1 | 2 | 3 | 4;
  return {
    level: len < MIN_MASTER_PASSWORD_LENGTH ? (Math.min(level, 1) as 1) : level,
    bits,
  };
}

export function formatTotpDisplay(code: string): string {
  const clean = code.replace(/\s+/g, '');
  if (clean.length === 6) return `${clean.slice(0, 3)} ${clean.slice(3)}`;
  return clean;
}
