import fs from 'node:fs';
import { TabsCoreTestProvider } from './helpers/tabsCoreTestWrapper';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { pinNavigatorLanguage } from './localeTestUtils';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { BrowserSettings, Tab } from '../src/shared/types';
import type {
  VaultEntrySummary,
  VaultHealthIssue,
  VaultHealthReport,
} from '../src/shared/security-types';
import {
  BrowserProvider,
  DEFAULT_SHIELD_STATS,
  OverlayContext,
  SettingsContext,
  ShieldStatsContext,
  TabsRefContext,
  type OverlayContextValue,
  type SettingsContextValue,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from './helpers/translations';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { ControlCenterPopover } from '../src/renderer/src/components/popovers/ControlCenterPopover';
import { ShieldPopover } from '../src/renderer/src/components/popovers/ShieldPopover';
import { SiteInfoPopover } from '../src/renderer/src/components/popovers/SiteInfoPopover';
import { ariaLabelButtonSelector } from '../src/renderer/src/components/popovers/usePopoverAnchor';
import { VaultEntryCard } from '../src/renderer/src/components/vault/VaultEntryCard';
import { VaultHealthPanel } from '../src/renderer/src/components/vault/VaultHealthPanel';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';

const ROOT = path.resolve(__dirname, '..');

function readComponent(relPath: string): string {
  return fs.readFileSync(path.join(ROOT, 'src', 'renderer', 'src', 'components', relPath), 'utf8');
}

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
    activePopover: 'none',
    setActivePopover: () => {},
    focusOmnibox: () => {},
    commandPaletteOpen: false,
    setCommandPaletteOpen: () => {},
    findBarOpen: false,
    setFindBarOpen: () => {},
    clearDataModalOpen: false,
    setClearDataModalOpen: () => {},
    zenMode: false,
    setZenMode: () => {},
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: () => {},
    qrModalOpen: false,
    setQrModalOpen: () => {},
    regionCaptureOpen: false,
    setRegionCaptureOpen: () => {},
    lastScreenshot: null,
    setLastScreenshot: () => {},
    readerContent: null,
    setReaderContent: () => {},
    tabContextMenu: null,
    setTabContextMenu: () => {},
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: () => {},
    autofillState: null,
    setAutofillState: () => {},
    closeAllOverlays: () => {},
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: () => {},
    ...overrides,
  };
}

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com/article',
    title: 'Example Article',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-personal',
    memoryKB: 42000,
    cpuPercent: 0.4,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1.0,
    mediaPaused: false,
    blockedCount: 0,
    ...overrides,
  };
}

function makeTabsCoreValue(tabs: Tab[]): TabsCoreContextValue {
  const ws = DEFAULT_WORKSPACES[0]!;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

function makeSettingsValue(
  settingsOverrides: Partial<BrowserSettings> = {}
): SettingsContextValue {
  return {
    api: createPreviewFallbackAPI(),
    settings: {
      ...DEFAULT_SETTINGS,
      ...settingsOverrides,
    },
    accentId: 'cyan',
    setAccentId: () => {},
    customAccentHex: '#22d3ee',
    setCustomAccentHex: () => {},
    boosts: {},
    updateSiteBoost: async () => {},
    resetSiteBoost: async () => {},
  };
}

describe('Pages, Popovers, Panels & Modals Audit Regressions', () => {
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

  it('renders live media controls and PiP active-state bindings on ControlCenterPopover', () => {
    const audibleTab = makeTab({
      id: 'tab-audio',
      url: 'https://www.youtube.com/watch?v=xyz',
      title: 'Live Music',
      isAudible: true,
    });

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsRefContext.Provider,
            { value: { current: [audibleTab] } },
            React.createElement(
              TabsCoreTestProvider,
              { value: makeTabsCoreValue([audibleTab]) },
              React.createElement(
                OverlayContext.Provider,
                { value: makeOverlayValue({ activePopover: 'control-center' }) },
                React.createElement(ControlCenterPopover)
              )
            )
          )
        )
      )
    );
    expect(html).toContain('Live Music');
    expect(html).toContain(`aria-label="${TRANSLATIONS.tr['media.pipEnter']}"`);
    expect(html).toContain(`aria-pressed="false"`);

    const ccSrc = readComponent(path.join('popovers', 'ControlCenterPopover.tsx'));
    expect(ccSrc).toContain('aria-pressed={Boolean(primaryMedia.isPip)}');
    expect(ccSrc).toContain("primaryMedia.isPip ? t('media.pipExit') : t('media.pipEnter')");
    expect(ccSrc).toMatch(/primaryMedia\.isPip\s*\?\s*'bg-accent/);
  });

  it('shows per-tab blockedCount on web tabs and totalBlocked on internal pages in ControlCenterPopover', () => {
    const webTab = makeTab({
      url: 'https://news.ycombinator.com/',
      blockedCount: 3,
    });
    const internalTab = makeTab({
      url: 'AETHER://newtab',
      blockedCount: 0,
    });
    const shieldStatsValue = {
      shieldStats: {
        ...DEFAULT_SHIELD_STATS,
        totalBlocked: 42,
      },
      recentBlocked: [],
    };

    const webHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            ShieldStatsContext.Provider,
            { value: shieldStatsValue },
            React.createElement(
              TabsCoreTestProvider,
              { value: makeTabsCoreValue([webTab]) },
              React.createElement(
                OverlayContext.Provider,
                { value: makeOverlayValue({ activePopover: 'control-center' }) },
                React.createElement(ControlCenterPopover)
              )
            )
          )
        )
      )
    );
    expect(webHtml).toContain((TRANSLATIONS.tr['controlCenter.blockedShort'] ?? '').replace('{count}', '3'));
    expect(webHtml).not.toContain(
      (TRANSLATIONS.tr['controlCenter.blockedShort'] ?? '').replace('{count}', '42')
    );

    const internalHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            ShieldStatsContext.Provider,
            { value: shieldStatsValue },
            React.createElement(
              TabsCoreTestProvider,
              { value: makeTabsCoreValue([internalTab]) },
              React.createElement(
                OverlayContext.Provider,
                { value: makeOverlayValue({ activePopover: 'control-center' }) },
                React.createElement(ControlCenterPopover)
              )
            )
          )
        )
      )
    );
    expect(internalHtml).toContain(
      (TRANSLATIONS.tr['controlCenter.blockedShort'] ?? '').replace('{count}', '42')
    );
  });

  it('treats case-insensitive AETHER:// internal URLs consistently in ShieldPopover and SiteInfoPopover', () => {
    const internalTab = makeTab({
      url: 'AETHER://settings',
      title: 'Settings',
    });

    const shieldHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreTestProvider,
            { value: makeTabsCoreValue([internalTab]) },
            React.createElement(
              OverlayContext.Provider,
              { value: makeOverlayValue({ activePopover: 'shield' }) },
              React.createElement(ShieldPopover)
            )
          )
        )
      )
    );
    expect(shieldHtml).not.toContain(TRANSLATIONS.tr['shield.blockedThisSite']);
    expect(shieldHtml).not.toContain('aether://settings');

    const siteHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreTestProvider,
            { value: makeTabsCoreValue([internalTab]) },
            React.createElement(
              OverlayContext.Provider,
              { value: makeOverlayValue({ activePopover: 'site-info' }) },
              React.createElement(SiteInfoPopover)
            )
          )
        )
      )
    );
    expect(siteHtml).toContain(TRANSLATIONS.tr['siteInfo.internal']);
    expect(siteHtml).not.toContain(TRANSLATIONS.tr['siteInfo.certVerified']);
  });

  it('adds keyboard accessibility (tabIndex=0) only when VaultEntryCard is selectable', () => {
    const entry: VaultEntrySummary = {
      id: 'v-1',
      origin: 'https://github.com',
      title: 'GitHub',
      username: 'ada@example.com',
      createdAt: 1000,
      updatedAt: 2000,
      hasTotp: false,
    };

    const selectableHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(VaultEntryCard, {
            entry,
            confirmingDelete: false,
            onSelect: () => {},
            onCopyUsername: () => {},
            onCopyPassword: () => {},
            onCopyTotp: () => {},
            onEdit: () => {},
            onToggleReveal: () => {},
            onRequestDelete: () => {},
            onConfirmDelete: () => {},
            onCancelDelete: () => {},
          })
        )
      )
    );
    expect(selectableHtml).toContain('tabindex="0"');

    const staticHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(VaultEntryCard, {
            entry,
            confirmingDelete: false,
            onCopyUsername: () => {},
            onCopyPassword: () => {},
            onCopyTotp: () => {},
            onEdit: () => {},
            onToggleReveal: () => {},
            onRequestDelete: () => {},
            onConfirmDelete: () => {},
            onCancelDelete: () => {},
          })
        )
      )
    );
    expect(staticHtml).not.toContain('tabindex="0"');
  });

  it('renders the custom provider label instead of Ollama in AiAssistantPanel', () => {
    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            SettingsContext.Provider,
            { value: makeSettingsValue({ personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'custom' }) },
            React.createElement(
              OverlayContext.Provider,
              { value: makeOverlayValue({ sidebarPanel: 'ai' }) },
              React.createElement(AiAssistantPanel)
            )
          )
        )
      )
    );
    expect(html).toContain(TRANSLATIONS.tr['doh.custom']);
    expect(html).not.toContain(TRANSLATIONS.tr['ai.providerOllama']);
  });

  it('renders CommandPalette cleanly and guards page-only commands (PiP/PDF/Translate) on internal pages', () => {
    const internalTab = makeTab({ url: 'aether://newtab', title: 'New Tab' });
    const internalHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreTestProvider,
            { value: makeTabsCoreValue([internalTab]) },
            React.createElement(
              OverlayContext.Provider,
              { value: makeOverlayValue({ commandPaletteOpen: true }) },
              React.createElement(CommandPalette)
            )
          )
        )
      )
    );
    expect(internalHtml).toContain(`aria-label="${TRANSLATIONS.tr['menu.commandPalette']}"`);
    expect(internalHtml).not.toContain(TRANSLATIONS.tr['menu.savePdf']);
    expect(internalHtml).not.toContain(TRANSLATIONS.tr['menu.pip']);

    const paletteSrc = readComponent('CommandPalette.tsx');
    expect(paletteSrc).toContain('activeTab && !isInternalUrl(activeTab.url)');
    expect(paletteSrc).toContain('themeScheduleEnabled: false');
    expect(paletteSrc).toContain('tab.workspaceId && tab.workspaceId !== activeWorkspaceId');
  });

  it('escapes special characters cleanly in ariaLabelButtonSelector', () => {
    expect(ariaLabelButtonSelector('Control Center')).toBe('button[aria-label="Control Center"]');
    expect(ariaLabelButtonSelector('Quote "Test"')).toBe('button[aria-label="Quote \\"Test\\""]');
  });

  it('maintains interval stability, [] media response handling, and cross-layout anchors in popovers', () => {
    const mediaHookSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/hooks/useMediaSessions.ts'),
      'utf8'
    );
    expect(mediaHookSrc).toContain('tabsRef.current = tabs;');
    expect(mediaHookSrc).toContain('if (Array.isArray(remote))');

    const ccSrc = readComponent(path.join('popovers', 'ControlCenterPopover.tsx'));
    expect(ccSrc).toContain('useMediaSessions(');
    expect(ccSrc).toContain('themeScheduleEnabled: false');

    const mhSrc = readComponent(path.join('popovers', 'MediaHubPopover.tsx'));
    expect(mhSrc).toContain('useMediaSessions(');
    expect(mhSrc).toContain("t('controlCenter.title')");

    const tabSearchSrc = readComponent('TabSearchPopover.tsx');
    expect(tabSearchSrc).toContain('usePopoverAnchorRect');
    expect(tabSearchSrc).toContain('api.workspaces.switch(openTab.workspaceId)');

    for (const rel of [
      path.join('popovers', 'DownloadsPopover.tsx'),
      path.join('popovers', 'TunnelPopover.tsx'),
      path.join('popovers', 'EcoPopover.tsx'),
      'FocusTimerPopover.tsx',
    ]) {
      const src = readComponent(rel);
      expect(src).toContain('controlCenter.title');
    }
    const screenshotSrc = readComponent(path.join('popovers', 'ScreenshotPopover.tsx'));
    expect(screenshotSrc).toContain('toolbar.moreTools');
    expect(screenshotSrc).toContain('toolbar.menu');

    const pwdSrc =
      readComponent(path.join('popovers', 'PasswordPopover.tsx')) +
      readComponent(path.join('popovers', 'PasswordPopoverAutofillEntries.tsx'));
    expect(pwdSrc).toContain("aria-label={`${t('vault.copy2fa')}:");

    const siteSrc = readComponent(path.join('popovers', 'SiteInfoPopover.tsx'));
    expect(siteSrc).toContain('normalizeCertTimestampMs');
  });

  it('preserves workspace-switching, error handling, TTS guards, and async unmount safety across owned pages/panels/modals', () => {
    const readerSrc = readComponent('ReaderOverlay.tsx');
    expect(readerSrc).toContain("typeof SpeechSynthesisUtterance === 'undefined'");

    const switcherSrc = readComponent('VisualTabSwitcher.tsx');
    expect(switcherSrc).toContain('workspaceId !== activeWorkspaceId');
    expect(switcherSrc).toContain("showToast(t('common.actionFailed'), 'error')");

    const vaultSrc = readComponent(path.join('pages', 'VaultPage.tsx'));
    expect(vaultSrc).toContain("params.get('action') === 'new'");
    expect(vaultSrc).toContain('mountedRef');
    expect(vaultSrc).toContain('setAutoLockMinutes(prev)');

    const bookmarksSrc = readComponent(path.join('pages', 'BookmarksPage.tsx'));
    expect(bookmarksSrc).toContain('Promise.allSettled');
    expect(bookmarksSrc).toContain('setTimeout(() => URL.revokeObjectURL(url), 1000)');

    const readingListSrc = readComponent(path.join('panels', 'ReadingListPanel.tsx'));
    expect(readingListSrc).toContain('mountedRef');
    expect(readingListSrc).toContain('created?.id');

    const aiImportSrc = readComponent(path.join('settings', 'AiImportSection.tsx'));
    expect(aiImportSrc).toContain("window.addEventListener('focus'");
  });

  it('WPP-01: attaches short tags independently of weakIds and filters short strictly by shortIdSet in VaultHealthPanel', () => {
    const entries: VaultEntrySummary[] = [
      {
        id: 'e-short-only',
        title: 'Short Only Entry',
        origin: 'https://short.example',
        username: 'short@example.com',
        hasTotp: true,
        createdAt: 1000,
        updatedAt: 2000,
      },
      {
        id: 'e-weak-only',
        title: 'Weak Only Entry',
        origin: 'https://weak.example',
        username: 'weak@example.com',
        hasTotp: true,
        createdAt: 1000,
        updatedAt: 2000,
      },
    ];
    const health: VaultHealthReport = {
      score: 60,
      totalEntries: 2,
      weakCount: 1,
      shortCount: 1,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: ['e-weak-only'],
      reusedIds: [],
      oldIds: [],
      totpEnabledCount: 2,
      issues: [
        {
          entryId: 'e-short-only',
          title: 'Short Only Entry',
          origin: 'https://short.example',
          username: 'short@example.com',
          issue: 'short' as VaultHealthIssue['issue'],
          detail: 'Password is shorter than 8 chars',
        },
        {
          entryId: 'e-weak-only',
          title: 'Weak Only Entry',
          origin: 'https://weak.example',
          username: 'weak@example.com',
          issue: 'weak',
          detail: 'Common password',
        },
      ],
    };

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(VaultHealthPanel, {
            entries,
            health,
            scoreColor: 'text-amber-400',
            onEditEntry: () => {},
          })
        )
      )
    );

    expect(html).toContain('Short Only Entry');
    expect(html).toContain(TRANSLATIONS.tr['vault.healthShort']);

    const healthSrc = readComponent(path.join('vault', 'VaultHealthPanel.tsx'));
    expect(healthSrc).toContain("=== 'short'");
    expect(healthSrc).toContain("issue.issue === 'weak' && issue.detail?.toLowerCase().includes('short')");
    expect(healthSrc).toContain("return healthIssueItems.filter((item) => shortIdSet.has(item.entry.id));");
    expect(healthSrc).not.toContain("shortIdSet.size === 0 && item.tags.some((tag) => tag.kind === 'weak')");
  });

  it('WPP-03: isolates 1s TOTP countdown into memoized VaultTotpCodeDisplay, tracks per-entry expiration, and pauses polling off entries view', () => {
    const vaultSrc = readComponent(path.join('pages', 'VaultPage.tsx'));
    const totpSrc = readComponent(path.join('pages', 'vault', 'VaultTotpCodeDisplay.tsx'));
    // Semantic checks rather than brittle single-line source matching
    expect(totpSrc).toMatch(/export const\s+VaultTotpCodeDisplay[\s\S]*?React\.memo\(/);
    expect(totpSrc).toContain('totpExpiresAtRef');
    expect(totpSrc).toMatch(/fetchedAt\s*\+\s*remaining\s*\*\s*1000/);
    expect(vaultSrc).toContain('useVaultTotp');
    const entryViewCheck = vaultSrc.match(/const\s+isEntryListView\s*=([^;]+);/);
    expect(entryViewCheck).not.toBeNull();
    const expr = entryViewCheck?.[1] ?? '';
    for (const v of ["'entries'", "'all'", "'favorites'"]) {
      expect(expr).toContain(v);
    }
    expect(vaultSrc).toMatch(/if\s*\(\s*!status\?\.unlocked\s*\|\|\s*!isEntryListView\s*\|\|\s*!hasTotpEntries\s*\)\s*return;/);
    expect(vaultSrc).not.toContain('Math.floor(nowSec / 30)');
    expect(totpSrc).not.toContain('Math.floor(nowSec / 30)');
  });

  it('WPP-04: clears VaultPage form secrets on cancel/close, caps & clears CSV import in AiImportSection, and validates sessionStorage in AiAssistantPanel', () => {
    const vaultSrc = readComponent(path.join('pages', 'VaultPage.tsx'));
    expect(vaultSrc).toContain('const closeForm = useCallback(() => {');
    expect(vaultSrc).toContain('onCancel={closeForm}');
    expect(vaultSrc).not.toContain('onCancel={() => setShowForm(false)}');

    const aiImportSrc = readComponent(path.join('settings', 'AiImportSection.tsx'));
    expect(aiImportSrc).toContain('10 * 1024 * 1024');
    expect(aiImportSrc).toContain('file.size > MAX_CSV_FILE_BYTES');
    expect(aiImportSrc).toMatch(/if\s*\(vaultLockedForCsv\)\s*\{\s*setPasswordsCsvText\(''\)/);
    expect(aiImportSrc).toMatch(/if\s*\(csvOnly\)\s*\{\s*setPasswordsCsvText\(''\)/);
    expect(aiImportSrc).toMatch(/if\s*\(!checked\)\s*\{\s*setPasswordsCsvText\(''\)/);

    const origStorage = (globalThis as { sessionStorage?: Storage }).sessionStorage;
    const store = new Map<string, string>();
    store.set(
      'aether.ai.chatHistory',
      JSON.stringify([
        null,
        123,
        { role: 'assistant' },
        { role: 'user', content: 999 },
        { role: 'system', content: 'should be filtered' },
        { role: 'assistant', content: 'bad ts', timestamp: 'not-a-number' },
        { role: 'user', content: 'valid user prompt' },
        { role: 'assistant', content: '**valid assistant markdown**', timestamp: 1700000000000 },
      ])
    );
    Object.defineProperty(globalThis, 'sessionStorage', {
      configurable: true,
      value: {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => {
          store.set(k, v);
        },
        removeItem: (k: string) => {
          store.delete(k);
        },
        clear: () => {
          store.clear();
        },
      },
    });
    try {
      const html = renderToStaticMarkup(
        React.createElement(
          BrowserProvider,
          null,
          React.createElement(
            I18nProvider,
            null,
            React.createElement(
              SettingsContext.Provider,
              { value: makeSettingsValue({ personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'ollama' }) },
              React.createElement(
                OverlayContext.Provider,
                { value: makeOverlayValue({ sidebarPanel: 'ai' }) },
                React.createElement(AiAssistantPanel)
              )
            )
          )
        )
      );
      expect(html).toContain('valid user prompt');
      expect(html).toContain('valid assistant markdown');
      expect(html).not.toContain('should be filtered');
      expect(html).not.toContain('bad ts');
    } finally {
      if (origStorage === undefined) {
        delete (globalThis as { sessionStorage?: Storage }).sessionStorage;
      } else {
        Object.defineProperty(globalThis, 'sessionStorage', {
          configurable: true,
          value: origStorage,
        });
      }
    }
  });

  it('WPP-05: cancels shortcut recording on unmodified Tab before preventDefault in ShortcutsSection', () => {
    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            SettingsContext.Provider,
            { value: makeSettingsValue() },
            React.createElement(ShortcutsSection)
          )
        )
      )
    );
    expect(html).toContain(TRANSLATIONS.tr['settings.shortcuts']);

    const shortcutsSrc = readComponent(path.join('settings', 'ShortcutsSection.tsx'));
    const tabIdx = shortcutsSrc.indexOf("e.key === 'Tab' && !e.ctrlKey && !e.metaKey && !e.altKey");
    const preventIdx = shortcutsSrc.indexOf('e.preventDefault();', tabIdx);
    expect(tabIdx).toBeGreaterThan(-1);
    expect(preventIdx).toBeGreaterThan(tabIdx);
    const tabBlock = shortcutsSrc.slice(tabIdx, preventIdx);
    expect(tabBlock).toContain('setRecordingId(null)');
    expect(tabBlock).toContain('api.shortcuts?.setRecording?.(false)');
    expect(tabBlock).toContain('return;');
  });
});
