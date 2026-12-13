import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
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
  TabsCoreContext,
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
  return 'tr';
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
  const { settings } = useSettingsCore();
  const tabsCore = useContext(TabsCoreContext);
  const legacySettings = useContext(SettingsContext);
  const hasLoadedSettings = Boolean(legacySettings) || Boolean(tabsCore?.ready);
  const settingsLang = settings.language;
  const [lang, setLangState] = useState<LanguageCode>(() =>
    hasLoadedSettings && settingsLang ? normalizeLang(settingsLang) : getSavedLang()
  );
  const [localeRevision, setLocaleRevision] = useState(0);

  // Sync when settings.language arrives from native Rust / Electron backend
  useEffect(() => {
    if (hasLoadedSettings && settingsLang) {
      const normalized = normalizeLang(settingsLang);
      setLangState(normalized);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, normalized);
      } catch {
        // ignore
      }
    }
  }, [hasLoadedSettings, settingsLang]);

  // Dynamically load active non-English locale on demand and cache it
  useEffect(() => {
    if (getCachedLocale(lang)) return;
    let active = true;
    loadLocale(lang)
      .then(() => {
        if (active) setLocaleRevision((v) => v + 1);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [lang]);

  const setLang = useCallback(
    (code: LanguageCode) => {
      setLangState(code);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, code);
      } catch {
        // ignore
      }
      api.settings
        .update({ language: code })
        .catch(() => {});
    },
    [api]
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
