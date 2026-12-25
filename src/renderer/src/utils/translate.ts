import type {
  TranslateErrorCode,
  TranslatePageStatus,
  TranslateRenderMode,
  TranslateStatePayload,
} from '@shared/types';
import {
  TRANSLATE_TARGET_LANGUAGES,
  isRtlLocaleCode,
  type TranslateLanguageOption,
} from '../i18n/types';
import { getHostname } from './format';
import { logIgnoredError } from './logIgnoredError';

export const MAX_QUICK_TRANSLATE_CHARS = 5000;
const MAX_RECENT_LANGS = 4;
const RECENT_LANGS_STORAGE_KEY = 'aether.translate.recentLangs';
const PREFERRED_LANG_STORAGE_KEY = 'aether.translate.preferredLang';
const BCP47_CODE_RE = /^[a-zA-Z]{2,3}(?:-[a-zA-Z0-9]{2,8}){0,2}$/;

function isSafeTranslateCode(code?: string | null): boolean {
  if (!code) return false;
  const trimmed = code.trim();
  return trimmed === 'auto' || BCP47_CODE_RE.test(trimmed);
}

/**
 * Only standard HTTP/HTTPS web documents support full-page translation.
 * Rejects `aether://`, `about:`, `data:`, `view-source:`, `file:`, `chrome:`, etc.
 */
export function isTranslatableWebUrl(url?: string | null): boolean {
  if (!url) return false;
  const trimmed = url.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch (err) {
    logIgnoredError('translate.isTranslatableWebUrl', err);
    return false;
  }
}

/**
 * Normalizes a URL for comparing tab navigation vs active translation state
 * while ignoring in-page `#hash` fragment jumps.
 */
export function normalizeTranslateUrlForMatch(url?: string | null): string {
  if (!url) return '';
  const trimmed = url.trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(trimmed);
    parsed.hash = '';
    return parsed.toString();
  } catch (err) {
    logIgnoredError('translate.normalizeUrl', err);
    return trimmed.split('#')[0] ?? trimmed;
  }
}

/**
 * Matches a URL/origin/hostname against configured Forgetful Domains
 * (exact match or subdomain suffix match, trailing dots stripped).
 */
export function matchForgetfulDomain(
  urlOrOrigin?: string | null,
  forgetfulDomains?: readonly string[] | null
): string | null {
  if (!urlOrOrigin || !forgetfulDomains?.length) return null;
  const domain = getHostname(urlOrOrigin).trim().replace(/\.+$/, '').toLowerCase();
  if (!domain || domain.includes('://') || domain.endsWith(':')) return null;

  let exactMatch: string | null = null;
  let suffixMatch: string | null = null;
  for (const raw of forgetfulDomains) {
    const rule = raw.trim().replace(/\.+$/, '').toLowerCase();
    if (!rule) continue;
    if (rule === domain) {
      exactMatch = rule;
      break;
    }
    if (!suffixMatch && domain.endsWith(`.${rule}`)) {
      suffixMatch = rule;
    }
  }
  return exactMatch ?? suffixMatch;
}

export function getTranslateLanguageInfo(code?: string | null): TranslateLanguageOption | null {
  if (!code) return null;
  const cleaned = code.trim().replace(/_/g, '-');
  if (!cleaned || cleaned.toLowerCase() === 'auto') return null;
  const lower = cleaned.toLowerCase();
  const normalizedAlias = lower === 'iw' ? 'he' : lower === 'zh' ? 'zh-cn' : lower;

  const exact = TRANSLATE_TARGET_LANGUAGES.find(
    (l) => l.code.toLowerCase() === normalizedAlias
  );
  if (exact) return exact;

  const primary = normalizedAlias.split('-')[0] ?? '';
  if (!primary) return null;
  return (
    TRANSLATE_TARGET_LANGUAGES.find((l) => l.code.toLowerCase() === primary) ??
    TRANSLATE_TARGET_LANGUAGES.find((l) => l.code.toLowerCase().split('-')[0] === primary) ??
    null
  );
}

export function getTranslateLanguageDisplayName(code?: string | null): string {
  if (!code) return '';
  const info = getTranslateLanguageInfo(code);
  return info ? info.nativeName : code.trim();
}

export function isRtlTranslateLanguage(code?: string | null): boolean {
  const info = getTranslateLanguageInfo(code);
  if (info) return Boolean(info.rtl);
  return isRtlLocaleCode(code);
}

export function filterTranslateLanguages(query: string): TranslateLanguageOption[] {
  const q = query.trim().toLowerCase();
  if (!q) return TRANSLATE_TARGET_LANGUAGES;
  return TRANSLATE_TARGET_LANGUAGES.filter(
    (l) =>
      l.code.toLowerCase().includes(q) ||
      l.name.toLowerCase().includes(q) ||
      l.nativeName.toLowerCase().includes(q) ||
      l.englishName.toLowerCase().includes(q)
  );
}

export function deriveTranslateStatus(state?: TranslateStatePayload | null): TranslatePageStatus {
  if (!state) return 'idle';
  if (state.status) return state.status;
  return state.translated ? 'translated' : 'idle';
}

export function deriveTranslateMode(state?: TranslateStatePayload | null): TranslateRenderMode {
  return state?.mode === 'bilingual' ? 'bilingual' : 'replace';
}

export function formatTranslateError(
  errorCode: TranslateErrorCode | undefined,
  fallbackError: string | undefined,
  t: (key: string, vars?: Record<string, string | number>) => string
): string {
  switch (errorCode) {
    case 'blocked-private':
      return t('translate.blockedPrivate');
    case 'blocked-forgetful':
      return t('translate.blockedForgetful');
    case 'unsupported-url':
      return t('translate.unsupportedPage');
    case 'same-language':
      return t('translate.errSameLanguage');
    case 'network':
      return t('translate.errNetwork');
    case 'rate-limited':
      return t('translate.errRateLimited');
    case 'timeout':
      return t('translate.errTimeout');
    case 'parse-error':
      return t('translate.errParse');
    case 'empty-page':
      return t('translate.errEmptyPage');
    case 'too-large':
      return t('translate.errTooLarge');
    case 'cancelled':
      return t('translate.errCancelled');
    case 'preview-unavailable':
      return t('translate.errPreview');
    default: {
      const cleaned = (fallbackError ?? '').trim();
      return cleaned || t('common.actionFailed');
    }
  }
}

export function loadRecentTranslateLangs(): string[] {
  try {
    if (typeof localStorage === 'undefined') return [];
    const raw = localStorage.getItem(RECENT_LANGS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const result: string[] = [];
    for (const item of parsed) {
      if (typeof item === 'string' && isSafeTranslateCode(item) && item !== 'auto') {
        const canonical = getTranslateLanguageInfo(item)?.code ?? item.trim();
        if (!result.includes(canonical)) {
          result.push(canonical);
          if (result.length >= MAX_RECENT_LANGS) break;
        }
      }
    }
    return result;
  } catch (err) {
    logIgnoredError('translate.loadRecentLangs', err);
    return [];
  }
}

export function recordRecentTranslateLang(code: string, skipPersist = false): string[] {
  const canonical = getTranslateLanguageInfo(code)?.code ?? code.trim();
  if (!isSafeTranslateCode(canonical) || canonical === 'auto') {
    return loadRecentTranslateLangs();
  }
  const existing = loadRecentTranslateLangs().filter((c) => c !== canonical);
  const next = [canonical, ...existing].slice(0, MAX_RECENT_LANGS);
  if (!skipPersist) {
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(RECENT_LANGS_STORAGE_KEY, JSON.stringify(next));
      }
    } catch (err) {
      logIgnoredError('translate.recordRecentLang', err);
    }
  }
  return next;
}

export function loadPreferredTranslateLang(fallbackLang: string): string {
  try {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem(PREFERRED_LANG_STORAGE_KEY);
      if (saved && isSafeTranslateCode(saved) && saved !== 'auto') {
        return getTranslateLanguageInfo(saved)?.code ?? saved.trim();
      }
    }
  } catch (err) {
    logIgnoredError('translate.loadPreferredLang', err);
  }
  return getTranslateLanguageInfo(fallbackLang)?.code ?? fallbackLang;
}

export function savePreferredTranslateLang(code: string, skipPersist = false): void {
  if (skipPersist) return;
  const canonical = getTranslateLanguageInfo(code)?.code ?? code.trim();
  if (!isSafeTranslateCode(canonical) || canonical === 'auto') return;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(PREFERRED_LANG_STORAGE_KEY, canonical);
    }
  } catch (err) {
    logIgnoredError('translate.savePreferredLang', err);
  }
}

export interface QuickTranslateDraft {
  input: string;
  sourceLang: string;
  targetLang: string;
  result: string;
  detectedSourceLang: string;
  provider: string;
  error: string;
  errorCode?: TranslateErrorCode;
}

let sessionQuickDraft: QuickTranslateDraft | null = null;

export function getQuickTranslateDraft(): QuickTranslateDraft | null {
  return sessionQuickDraft;
}

export function setQuickTranslateDraft(draft: QuickTranslateDraft, isSensitive = false): void {
  if (isSensitive) {
    sessionQuickDraft = null;
    return;
  }
  sessionQuickDraft = draft;
}

export function clearQuickTranslateDraft(): void {
  sessionQuickDraft = null;
}

export function createTranslateRequestId(prefix = 'tr'): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return `${prefix}_${crypto.randomUUID().replace(/-/g, '').slice(0, 16)}`;
  }
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}
