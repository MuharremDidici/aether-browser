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
  loadLocale,
  normalizeLang,
  resetLocaleCache,
  type LanguageCode,
  type LanguageOption,
};

const LANG_STORAGE_KEY = 'aether.language';

function getSavedLang(): LanguageCode {
  try {
    const stored = localStorage.getItem(LANG_STORAGE_KEY);
    if (stored) return normalizeLang(stored);
  } catch {
    // ignore
  }
  return detectBrowserLanguage();
}

export interface I18nContextValue {
  lang: LanguageCode;
  setLang: (code: LanguageCode) => void;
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
  localLangRef.current = lang;
  const langSeqRef = useRef(0);
  const [localeRevision, setLocaleRevision] = useState(0);

  // Sync when settings.language arrives from native Rust / Electron backend
  useEffect(() => {
    if (hasLoadedSettings && settingsLang) {
      const normalized = normalizeLang(settingsLang);
      langSeqRef.current += 1;
      localLangRef.current = normalized;
      if (settingsDispatch?.langRef) {
        settingsDispatch.langRef.current = normalized;
      }
      setLangState(normalized);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, normalized);
      } catch {
        // ignore
      }
    }
  }, [hasLoadedSettings, settingsLang, settingsDispatch]);

  // Keep <html lang="..."> synchronized with the active locale
  useEffect(() => {
    if (typeof document !== 'undefined' && document.documentElement) {
      document.documentElement.lang = lang;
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
            .catch(() => {});
        }
      });
    return () => {
      active = false;
    };
  }, [lang]);

  const setLang = useCallback(
    (code: LanguageCode) => {
      const seq = ++langSeqRef.current;
      const prevLang = localLangRef.current;
      localLangRef.current = code;
      if (settingsDispatch?.langRef) {
        settingsDispatch.langRef.current = code;
      }
      setLangState(code);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, code);
      } catch {
        // ignore
      }
      api.settings.update({ language: code }).catch((err) => {
        console.warn('[i18n] Failed to persist language setting:', err);
        if (langSeqRef.current !== seq) return;
        localLangRef.current = prevLang;
        if (settingsDispatch?.langRef) {
          settingsDispatch.langRef.current = prevLang;
        }
        setLangState(prevLang);
        try {
          localStorage.setItem(LANG_STORAGE_KEY, prevLang);
        } catch {
          // ignore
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

export function useI18n(): I18nContextValue {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error('useI18n must be used inside I18nProvider');
  return ctx;
}
