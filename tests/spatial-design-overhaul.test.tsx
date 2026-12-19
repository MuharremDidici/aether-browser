import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { pinNavigatorLanguage } from './localeTestUtils';
import { DEFAULT_SETTINGS } from '../src/shared/constants';
import { BrowserProvider, OverlayContext } from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { TRANSLATIONS, type LanguageCode } from '../src/renderer/src/i18n/translations';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { StudioLayoutButton } from '../src/renderer/src/components/StudioLayoutButton';
import { ZenCommandIsland } from '../src/renderer/src/components/ZenCommandIsland';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import {
  NewTabPage,
  validateCustomWallpaperUrl,
} from '../src/renderer/src/components/pages/NewTabPage';

describe('Aether Spatial Studio Design Overhaul', () => {
  let restoreNavigator: (() => void) | null = null;

  beforeEach(async () => {
    restoreNavigator = pinNavigatorLanguage('tr-TR');
    await loadLocale('tr');
  });

  afterEach(() => {
    restoreNavigator?.();
    restoreNavigator = null;
    resetLocaleCache();
    resetAetherAPICache();
  });

  it('defaults to One-Bar Island chromeStyle and Framed Rounded Stage', () => {
    expect(DEFAULT_SETTINGS.chromeStyle).toBe('island');
    expect(DEFAULT_SETTINGS.framedCanvas).toBe(true);
    expect(DEFAULT_SETTINGS.tabLayout).toBe('horizontal');
    expect(typeof validateCustomWallpaperUrl).toBe('function');
  });

  it('includes all spatial shell, zen 2.0, bento ntp, and switcher i18n keys across all 8 locales', () => {
    const requiredKeys = [
      'shell.title',
      'shell.desc',
      'shell.island',
      'shell.islandDesc',
      'shell.spatial',
      'shell.spatialDesc',
      'shell.classic',
      'shell.classicDesc',
      'shell.framedCanvas',
      'shell.framedCanvasDesc',
      'shell.quickSwitch',
      'shell.workspaceDock',
      'zen.hoverHint',
      'zen.quickSearch',
      'zen.pinIsland',
      'zen.unpinIsland',
      'newtab.modeSearch',
      'newtab.modeAi',
      'newtab.modeCommands',
      'newtab.modeTabs',
      'newtab.jumpBackIn',
      'newtab.recentlyClosed',
      'newtab.quickControls',
      'newtab.openTabsCount',
      'switcher.allWorkspaces',
      'switcher.audibleOnly',
      'switcher.sleepingOnly',
      'switcher.filterPlaceholder',
      'switcher.noMatches',
    ];
    const locales: LanguageCode[] = ['tr', 'en', 'de', 'fr', 'es', 'ar', 'he', 'fa'];
    for (const loc of locales) {
      for (const key of requiredKeys) {
        expect(TRANSLATIONS[loc][key], `Missing ${loc}.${key}`).toBeTruthy();
      }
    }
  });

  it('renders StudioLayoutButton, UnifiedIslandBar, and Bento NewTabPage cleanly via SSR', () => {
    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            React.Fragment,
            null,
            React.createElement(UnifiedIslandBar),
            React.createElement(StudioLayoutButton),
            React.createElement(NewTabPage)
          )
        )
      )
    );

    expect(html).toContain('aether-island-bar');
    expect(html).toContain(TRANSLATIONS.tr['shell.quickSwitch']);
    expect(html).toContain('aether-ntp-stage');
    expect(html).toContain('backdrop-minimal');
    expect(html).not.toContain(TRANSLATIONS.tr['newtab.modeAi']);
    expect(html).not.toContain(TRANSLATIONS.tr['newtab.modeCommands']);
    expect(html).not.toContain(TRANSLATIONS.tr['newtab.quickControls']);
  });

  it('renders ZenCommandIsland at rest with persistent cutout and without interactive focus-stealing lock', () => {
    const zenSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/components/ZenCommandIsland.tsx'),
      'utf8'
    );
    expect(zenSrc).toContain('data-aether-cutout="true"');
    expect(zenSrc).toContain('data-aether-cutout-persistent="true"');
    expect(zenSrc).toContain("data-cutout-interactive={isExpanded ? 'true' : undefined}");
    expect(zenSrc).not.toContain('fixed inset-0');

    const zenOverlayValue = {
      sidebarPanel: 'none' as const,
      setSidebarPanel: () => {},
      toggleSidebarPanel: () => {},
      verticalTabsCollapsed: false,
      setVerticalTabsCollapsed: () => {},
      activePopover: 'none' as const,
      setActivePopover: () => {},
      commandPaletteOpen: false,
      setCommandPaletteOpen: () => {},
      findBarOpen: false,
      setFindBarOpen: () => {},
      clearDataModalOpen: false,
      setClearDataModalOpen: () => {},
      zenMode: true,
      setZenMode: () => {},
      visualSwitcherOpen: false,
      setVisualSwitcherOpen: () => {},
      qrModalOpen: false,
      setQrModalOpen: () => {},
      regionCaptureOpen: false,
      setRegionCaptureOpen: () => {},
      readerContent: null,
      setReaderContent: () => {},
      tabContextMenu: null,
      setTabContextMenu: () => {},
      hasOverlay: false,
      passwordPrompt: null,
      setPasswordPrompt: () => {},
      autofillState: null,
      setAutofillState: () => {},
      lastScreenshot: null,
      setLastScreenshot: () => {},
      focusOmnibox: () => {},
      closeAllOverlays: () => {},
      registerDismissHandler: () => () => {},
      cutoutCacheVersion: 0,
      invalidateCutouts: () => {},
    };

    const zenHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            OverlayContext.Provider,
            { value: zenOverlayValue },
            React.createElement(ZenCommandIsland)
          )
        )
      )
    );

    expect(zenHtml).toContain('data-aether-cutout="true"');
    expect(zenHtml).toContain('data-aether-cutout-persistent="true"');
    expect(zenHtml).not.toContain('data-cutout-interactive="true"');
  });
});
