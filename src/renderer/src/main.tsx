import React from 'react';
import ReactDOM from 'react-dom/client';
import { DEFAULT_SETTINGS, detectBrowserLanguage } from '@shared/constants';
import type { ThemeMode } from '@shared/types';
import { App } from './App';
import { loadLocale, normalizeLang } from './i18n/localeCache';
import {
  VALID_THEMES,
  applyThemeToDocument,
  getSavedAccentId,
  getSavedCustomAccentHex,
} from './utils/theme';
import './index.css';

function applyInitialTheme(): void {
  try {
    const storedTheme = localStorage.getItem('aether.theme');
    const theme: ThemeMode =
      storedTheme && VALID_THEMES.has(storedTheme as ThemeMode)
        ? (storedTheme as ThemeMode)
        : DEFAULT_SETTINGS.theme;
    const highContrast = localStorage.getItem('aether.highContrast') === 'true';
    applyThemeToDocument(theme, getSavedAccentId(), false, getSavedCustomAccentHex(), highContrast);
  } catch {
    if (window.matchMedia?.('(prefers-color-scheme: dark)').matches) {
      document.documentElement.classList.add('dark');
    }
  }
}

async function bootstrapRenderer(): Promise<void> {
  applyInitialTheme();
  let initialLang = detectBrowserLanguage();
  try {
    const storedLang = localStorage.getItem('aether.language');
    if (storedLang) {
      initialLang = normalizeLang(storedLang);
    }
  } catch {
    // ignore storage errors
  }

  try {
    await loadLocale(initialLang);
  } catch {
    if (initialLang !== 'en') {
      await loadLocale('en').catch(() => {});
    }
  }

  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>
  );
}

void bootstrapRenderer();
