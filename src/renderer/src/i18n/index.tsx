import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { detectBrowserLanguage } from '@shared/constants';
import {
  SUPPORTED_LANGUAGES,
  TRANSLATE_TARGET_LANGUAGES,
  isRtlLocaleCode,
  type LanguageCode,
  type LanguageOption,
} from './types';
import {
  getCachedLocale,
  loadLocale,
  normalizeLang,
  resetLocaleCache,
  translateCached,
} from './localeCache';
import { logIgnoredError } from '../utils/logIgnoredError';
import {
  SettingsContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  useApi,
  useSettingsCore,
} from '../store/useBrowserStore';

export {
  SUPPORTED_LANGUAGES,
  TRANSLATE_TARGET_LANGUAGES,
  getCachedLocale,
  isRtlLocaleCode,
  loadLocale,
  normalizeLang,
  resetLocaleCache,
  translateCached,
  type LanguageCode,
  type LanguageOption,
};

const LANG_STORAGE_KEY = 'aether.language';

function getSavedLang(): LanguageCode {
  if (typeof localStorage === 'undefined') {
    return detectBrowserLanguage();
  }
  try {
    const stored = localStorage.getItem(LANG_STORAGE_KEY);
    if (stored) return normalizeLang(stored);
  } catch (err) {
    logIgnoredError('i18n.readSavedLang', err);
  }
  return detectBrowserLanguage();
}

export interface I18nContextValue {
  lang: LanguageCode;
  setLang: (code: LanguageCode) => Promise<void>;
  t: (key: string, vars?: Record<string, string | number>) => string;
  languages: LanguageOption[];
}

const I18nContext = createContext<I18nContextValue | null>(null);

export const I18nProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useApi();
  const { settings, hydrated } = useSettingsCore();
  const legacySettings = useContext(SettingsContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const hasLoadedSettings = Boolean(legacySettings) || Boolean(hydrated);
  const settingsLang = settings.language;
  const [lang, setLangState] = useState<LanguageCode>(() =>
    hasLoadedSettings && settingsLang ? normalizeLang(settingsLang) : getSavedLang()
  );
  const localLangRef = useRef<LanguageCode>(lang);
  useEffect(() => {
    localLangRef.current = lang;
  }, [lang]);
  const langSeqRef = useRef(0);
  const [localeRevision, setLocaleRevision] = useState(0);

  // Sync when settings.language arrives from native Rust / Electron backend
  useEffect(() => {
    if (hasLoadedSettings && settingsLang) {
      const normalized = normalizeLang(settingsLang);
      const seq = ++langSeqRef.current;
      localLangRef.current = normalized;
      if (settingsDispatch?.langRef) {
        settingsDispatch.langRef.current = normalized;
      }
      if (typeof localStorage !== 'undefined') {
        try {
          localStorage.setItem(LANG_STORAGE_KEY, normalized);
        } catch (err) {
          logIgnoredError('i18n.persistSavedLang', err);
        }
      }
      if (getCachedLocale(normalized)) {
        setLangState(normalized);
      } else {
        let cancelled = false;
        void loadLocale(normalized)
          .catch((err) => {
            logIgnoredError('i18n.loadLocale', err);
            if (normalized !== 'en' && !getCachedLocale('en')) {
              return loadLocale('en').catch((fallbackErr) => {
                logIgnoredError('i18n.loadFallbackEn', fallbackErr);
                return undefined;
              });
            }
            return undefined;
          })
          .finally(() => {
            if (!cancelled && langSeqRef.current === seq) {
              setLangState(normalized);
              setLocaleRevision((v) => v + 1);
            }
          });
        return () => {
          cancelled = true;
        };
      }
    }
    return undefined;
  }, [hasLoadedSettings, settingsLang, settingsDispatch]);

  // Keep <html lang="..." dir="..."> synchronized with the active locale
  useEffect(() => {
    if (typeof document !== 'undefined' && document.documentElement) {
      document.documentElement.lang = lang;
      document.documentElement.dir = isRtlLocaleCode(lang) ? 'rtl' : 'ltr';
    }
  }, [lang]);

  // Dynamically load active locale on demand and cache it (with en fallback)
  useEffect(() => {
    if (getCachedLocale(lang)) return;
    let active = true;
    loadLocale(lang)
      .then(() => {
        if (active) setLocaleRevision((v) => v + 1);
      })
      .catch(() => {
        if (lang !== 'en' && !getCachedLocale('en')) {
          void loadLocale('en')
            .then(() => {
              if (active) setLocaleRevision((v) => v + 1);
            })
            .catch((err) => {
              logIgnoredError('i18n.fallbackLoadEn', err);
            });
        }
      });
    return () => {
      active = false;
    };
  }, [lang]);

  const setLang = useCallback(
    async (code: LanguageCode): Promise<void> => {
      const seq = ++langSeqRef.current;
      const prevLang = localLangRef.current;
      localLangRef.current = code;
      if (settingsDispatch?.langRef) {
        settingsDispatch.langRef.current = code;
      }
      if (typeof localStorage !== 'undefined') {
        try {
          localStorage.setItem(LANG_STORAGE_KEY, code);
        } catch (err) {
          logIgnoredError('i18n.persistSavedLang', err);
        }
      }
      if (!getCachedLocale(code)) {
        try {
          await loadLocale(code);
        } catch {
          if (code !== 'en' && !getCachedLocale('en')) {
            await loadLocale('en').catch((err) => {
              logIgnoredError('i18n.setLangFallbackEn', err);
            });
          }
        }
      }
      if (langSeqRef.current === seq) {
        setLangState(code);
        setLocaleRevision((v) => v + 1);
      }
      api.settings.update({ language: code }).catch((err) => {
        console.warn('[i18n] Failed to persist language setting:', err);
        if (langSeqRef.current !== seq) return;
        localLangRef.current = prevLang;
        if (settingsDispatch?.langRef) {
          settingsDispatch.langRef.current = prevLang;
        }
        setLangState(prevLang);
        if (typeof localStorage !== 'undefined') {
          try {
            localStorage.setItem(LANG_STORAGE_KEY, prevLang);
          } catch {
            // ignore
          }
        }
        telemetryDispatch?.showToast(
          translateCached(prevLang, 'common.actionFailed'),
          'error'
        );
      });
    },
    [api, settingsDispatch, telemetryDispatch]
  );

  const t = useCallback(
    (key: string, vars?: Record<string, string | number>): string => {
      void localeRevision;
      return translateCached(lang, key, vars);
    },
    [lang, localeRevision]
  );

  const value = useMemo<I18nContextValue>(
    () => ({
      lang,
      setLang,
      t,
      languages: SUPPORTED_LANGUAGES,
    }),
    [lang, setLang, t]
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
};

export function createTl(
  t: (key: string, vars?: Record<string, string | number>) => string
): (key: string, fallback: string, vars?: Record<string, string | number>) => string {
  return (key, fallback, vars) => {
    const translated = t(key, vars);
    if (translated !== key) return translated;
    if (!vars) return fallback;
    return fallback.replace(/\{(\w+)\}/g, (_, k: string) =>
      vars[k] !== undefined ? String(vars[k]) : `{${k}}`
    );
  };
}

export function tl(
  t: (key: string, vars?: Record<string, string | number>) => string,
  key: string,
  fallback: string,
  vars?: Record<string, string | number>
): string {
  const translated = t(key, vars);
  if (translated !== key) return translated;
  if (!vars) return fallback;
  return fallback.replace(/\{(\w+)\}/g, (_, k: string) =>
    vars[k] !== undefined ? String(vars[k]) : `{${k}}`
  );
}

export function useI18n(): I18nContextValue {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error('useI18n must be used inside I18nProvider');
  return ctx;
}

export function useOptionalI18n(): I18nContextValue | null {
  return useContext(I18nContext);
}
