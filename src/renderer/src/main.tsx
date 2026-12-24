import React from 'react';
import ReactDOM from 'react-dom/client';
import { DEFAULT_SETTINGS, detectBrowserLanguage } from '@shared/constants';
import type { ChromeStyleMode, StudioPaletteConfig, ThemeMode } from '@shared/types';
import { App } from './App';
import { loadLocale, normalizeLang } from './i18n/localeCache';
import { getAetherAPI } from './services/aetherClient';
import { prefetchInitialSnapshot } from './store/bootSnapshot';
import {
  VALID_THEMES,
  applyThemeToDocument,
  getSavedAccentId,
  getSavedCustomAccentHex,
  shouldReduceMotionForEco,
} from './utils/theme';
import './index.css';

interface AetherBootPayload {
  theme?: ThemeMode;
  accentId?: string;
  accentColor?: string;
  customAccentHex?: string;
  highContrast?: boolean;
  micaBackdrop?: boolean;
  ecoMode?: string;
  chromeStyle?: ChromeStyleMode;
  studioPalette?: StudioPaletteConfig;
  language?: string;
  isPrivate?: boolean;
}

declare global {
  interface Window {
    __AETHER_BOOT__?: AetherBootPayload;
  }
}

function getBootPayload(): AetherBootPayload | undefined {
  return typeof window !== 'undefined' ? window.__AETHER_BOOT__ : undefined;
}

function applyInitialTheme(): void {
  const boot = getBootPayload();
  try {
    const storedTheme = localStorage.getItem('aether.theme');
    const rawTheme = boot?.theme ?? storedTheme;
    const theme: ThemeMode =
      rawTheme && VALID_THEMES.has(rawTheme as ThemeMode)
        ? (rawTheme as ThemeMode)
        : DEFAULT_SETTINGS.theme;
    const highContrast =
      typeof boot?.highContrast === 'boolean'
        ? boot.highContrast
        : localStorage.getItem('aether.highContrast') === 'true';
    const accentId = boot?.accentId || boot?.accentColor || getSavedAccentId();
    const customAccentHex = boot?.customAccentHex ?? getSavedCustomAccentHex();
    const ecoReduced = shouldReduceMotionForEco(boot?.ecoMode ?? DEFAULT_SETTINGS.eco.mode);
    const micaBackdrop =
      typeof boot?.micaBackdrop === 'boolean'
        ? boot.micaBackdrop
        : localStorage.getItem('aether.micaBackdrop') === 'true';
    applyThemeToDocument({
      theme,
      accentId,
      ecoReducedMotion: ecoReduced,
      customAccentHex,
      highContrast,
      isPrivateMode: boot?.isPrivate,
      micaBackdrop,
      studioPalette: boot?.studioPalette,
    });
  } catch {
    if (window.matchMedia?.('(prefers-color-scheme: dark)').matches) {
      document.documentElement.classList.add('dark');
    }
  }
}

async function bootstrapRenderer(): Promise<void> {
  applyInitialTheme();
  const boot = getBootPayload();
  let initialLang = boot?.language ? normalizeLang(boot.language) : detectBrowserLanguage();
  if (!boot?.language) {
    try {
      const storedLang = localStorage.getItem('aether.language');
      if (storedLang) {
        initialLang = normalizeLang(storedLang);
      }
    } catch {
      // ignore storage errors
    }
  }

  // Kick off initial snapshot IPC in parallel with locale bundle loading to eliminate startup waterfall.
  try {
    const api = getAetherAPI();
    prefetchInitialSnapshot(api);
  } catch {
    // ignore if bridge is unavailable before mount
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
