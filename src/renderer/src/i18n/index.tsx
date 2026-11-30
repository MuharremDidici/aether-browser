import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { BrowserSettings } from '@shared/types';
import {
  SUPPORTED_LANGUAGES,
  TRANSLATIONS,
  type LanguageCode,
  type LanguageOption,
} from './translations';
import { useBrowser } from '../store/useBrowserStore';

const LANG_STORAGE_KEY = 'aether.language';

function normalizeLang(raw?: unknown): LanguageCode {
  if (typeof raw === 'string') {
    const code = raw.toLowerCase().slice(0, 2);
    if (code === 'tr' || code === 'en' || code === 'de' || code === 'fr' || code === 'es') {
      return code;
    }
  }
  return 'tr';
}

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
  const { api, settings } = useBrowser();
  const settingsLang = (settings as BrowserSettings & { language?: string }).language;
  const [lang, setLangState] = useState<LanguageCode>(() =>
    settingsLang ? normalizeLang(settingsLang) : getSavedLang()
  );

  // Sync when settings.language arrives from native Rust / Electron backend
  useEffect(() => {
    if (settingsLang) {
      const normalized = normalizeLang(settingsLang);
      setLangState(normalized);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, normalized);
      } catch {
        // ignore
      }
    }
  }, [settingsLang]);

  const setLang = useCallback(
    (code: LanguageCode) => {
      setLangState(code);
      try {
        localStorage.setItem(LANG_STORAGE_KEY, code);
      } catch {
        // ignore
      }
      api.settings
        .update({ language: code } as Partial<BrowserSettings>)
        .catch(() => {});
    },
    [api]
  );

  const t = useCallback(
    (key: string, vars?: Record<string, string | number>): string => {
      const dict = TRANSLATIONS[lang] ?? TRANSLATIONS.en;
      let text = dict[key] ?? TRANSLATIONS.en[key] ?? key;
      if (vars) {
        for (const [k, v] of Object.entries(vars)) {
          text = text.replace(`{${k}}`, String(v));
        }
      }
      return text;
    },
    [lang]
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
