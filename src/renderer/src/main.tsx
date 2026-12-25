import React from 'react';
import ReactDOM from 'react-dom/client';
import { DEFAULT_SETTINGS, detectBrowserLanguage } from '@shared/constants';
import type { ChromeStyleMode, StudioPaletteConfig, ThemeMode } from '@shared/types';
import { App } from './App';
import { loadLocale, normalizeLang } from './i18n/localeCache';
import { getAetherAPI } from './services/aetherClient';
import { prefetchInitialSnapshot } from './store/bootSnapshot';
import { logIgnoredError } from './utils/logIgnoredError';
import {
  VALID_THEMES,
  applyLocaleDirectionToDocument,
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
  eco?: { mode?: string };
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

function getSavedStudioPalette(): StudioPaletteConfig | undefined {
  try {
    const raw = localStorage.getItem('aether.studioPalette');
    if (!raw) return undefined;
    const parsed = JSON.parse(raw) as Partial<StudioPaletteConfig> | null;
    if (
      parsed &&
      typeof parsed === 'object' &&
      typeof parsed.customOklch === 'boolean' &&
      typeof parsed.hue === 'number' &&
      typeof parsed.chroma === 'number' &&
      typeof parsed.luminance === 'number' &&
      typeof parsed.microGrain === 'boolean' &&
      (parsed.wcagLevel === 'AA' || parsed.wcagLevel === 'AAA')
    ) {
      return parsed as StudioPaletteConfig;
    }
  } catch {
    // ignore malformed persisted studioPalette
  }
  return undefined;
}

function resolveBootAccent(boot: AetherBootPayload | undefined): {
  accentId: string;
  customAccentHex: string;
} {
  const savedCustom = getSavedCustomAccentHex();
  const bootAccentId = boot?.accentId?.trim();
  const bootCustomHex = boot?.customAccentHex?.trim();
  const bootAccentColor = boot?.accentColor?.trim();

  if (bootAccentId) {
    return {
      accentId: bootAccentId,
      customAccentHex: boot?.customAccentHex !== undefined ? (bootCustomHex ?? '') : savedCustom,
    };
  }
  if (bootAccentColor) {
    if (bootAccentColor.startsWith('#')) {
      return {
        accentId: 'custom',
        customAccentHex: bootCustomHex || bootAccentColor,
      };
    }
    return {
      accentId: bootAccentColor,
      customAccentHex: boot?.customAccentHex !== undefined ? (bootCustomHex ?? '') : savedCustom,
    };
  }
  return {
    accentId: getSavedAccentId(),
    customAccentHex: boot?.customAccentHex !== undefined ? (bootCustomHex ?? '') : savedCustom,
  };
}

function resolveBootLanguage(boot: AetherBootPayload | undefined) {
  const bootLang = boot?.language?.trim();
  if (bootLang) {
    return normalizeLang(bootLang);
  }
  try {
    const storedLang = localStorage.getItem('aether.language')?.trim();
    if (storedLang) {
      return normalizeLang(storedLang);
    }
  } catch {
    // ignore storage errors
  }
  return detectBrowserLanguage();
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
    const { accentId, customAccentHex } = resolveBootAccent(boot);
    const bootEcoMode = boot?.ecoMode ?? boot?.eco?.mode;
    const ecoReduced = shouldReduceMotionForEco(bootEcoMode ?? DEFAULT_SETTINGS.eco.mode);
    const micaBackdrop =
      typeof boot?.micaBackdrop === 'boolean'
        ? boot.micaBackdrop
        : localStorage.getItem('aether.micaBackdrop') === 'true';
    const studioPalette = boot?.studioPalette ?? getSavedStudioPalette();
    applyThemeToDocument({
      theme,
      accentId,
      ecoReducedMotion: ecoReduced,
      customAccentHex,
      highContrast,
      isPrivateMode: boot?.isPrivate,
      micaBackdrop,
      studioPalette,
    });
  } catch {
    if (window.matchMedia?.('(prefers-color-scheme: dark)').matches) {
      document.documentElement.classList.add('dark');
    }
  }
}

async function bootstrapRenderer(): Promise<void> {
  const boot = getBootPayload();
  applyInitialTheme();
  const initialLang = resolveBootLanguage(boot);
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = initialLang;
    applyLocaleDirectionToDocument(initialLang);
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
  } catch (err) {
    logIgnoredError('main.loadInitialLocale', err);
    if (initialLang !== 'en') {
      await loadLocale('en').catch((fallbackErr) => {
        logIgnoredError('main.loadFallbackLocale', fallbackErr);
      });
    }
  }

  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>
  );
}

void bootstrapRenderer();
