// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_NTP_WIDGETS,
  DEFAULT_SETTINGS,
  DEFAULT_STUDIO_PALETTE,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type { Tab } from '@shared/types';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { VerticalQuickLinks } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalQuickLinks';
import { VerticalRailFooter } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalRailFooter';
import { QUICK_DIALS_KEY } from '../src/renderer/src/components/pages/newtab/ntpTypes';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { ThemePresetsCard } from '../src/renderer/src/components/settings/theme/ThemePresetsCard';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/aetherClient';
import { ShellShortcutController } from '../src/renderer/src/shell/ShellShortcutController';
import {
  ApiContext,
  BrowserProvider,
  DEFAULT_SHIELD_STATS,
  ShieldStatsContext,
  useOverlayCore,
  useTabsCore,
} from '../src/renderer/src/store/useBrowserStore';
import { applyThemeToDocument } from '../src/renderer/src/utils/theme';

const ROOT = path.resolve(__dirname, '..');
const tEn = (key: string): string => en[key] ?? key;

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-overhaul-1',
    url: 'https://example.com/article',
    title: 'Overhaul Regression Tab',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 24_000,
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 3,
    ...overrides,
  };
}

function collectRendererSourceFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectRendererSourceFiles(full));
    } else if (/\.(ts|tsx|css)$/.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

describe('Design Overhaul P0-P2 Regression Suite', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
    document.documentElement.className = '';
    document.documentElement.removeAttribute('style');
    document.documentElement.removeAttribute('data-mica-backdrop');
    document.documentElement.removeAttribute('data-private-mode');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    localStorage.clear();
    document.documentElement.className = '';
    document.documentElement.removeAttribute('style');
    document.documentElement.removeAttribute('data-mica-backdrop');
    document.documentElement.removeAttribute('data-private-mode');
  });

  it('1. applyThemeToDocument(options) preserves studioPalette microGrain, micaBackdrop, and workspaceTintHex', () => {
    const root = document.documentElement;
    applyThemeToDocument({
      theme: 'dark',
      accentId: 'cobalt',
      ecoReducedMotion: false,
      highContrast: false,
      workspaceTintHex: '#10b981',
      micaBackdrop: true,
      studioPalette: {
        ...DEFAULT_STUDIO_PALETTE,
        microGrain: true,
      },
    });

    expect(root.classList.contains('aether-grain-surface')).toBe(true);
    expect(root.style.getPropertyValue('--aether-grain-opacity')).toBe('0.035');
    expect(root.classList.contains('aether-mica')).toBe(true);
    expect(root.getAttribute('data-mica-backdrop')).toBe('true');
    expect(root.style.getPropertyValue('--aether-workspace-tint')).toBe('rgba(16, 185, 129, 0.08)');

    applyThemeToDocument({
      theme: 'dark',
      accentId: 'cobalt',
      ecoReducedMotion: false,
      highContrast: false,
      workspaceTintHex: '#0ea5e9',
      micaBackdrop: false,
      studioPalette: {
        ...DEFAULT_STUDIO_PALETTE,
        microGrain: false,
      },
    });

    expect(root.classList.contains('aether-grain-surface')).toBe(false);
    expect(root.style.getPropertyValue('--aether-grain-opacity')).toBe('0');
    expect(root.classList.contains('aether-mica')).toBe(false);
    expect(root.getAttribute('data-mica-backdrop')).toBeNull();
    expect(root.style.getPropertyValue('--aether-workspace-tint')).toBe('rgba(14, 165, 233, 0.08)');
  });

  it('2. openInternalPage reuses existing singleton settings tab (navigate + activate) and always creates newtab', async () => {
    const base = createPreviewFallbackAPI();
    const wsId = DEFAULT_WORKSPACES[0]!.id;
    const settingsTab = makeTab({
      id: 'tab-settings-1',
      url: 'aether://settings',
      title: 'Settings',
      workspaceId: wsId,
    });
    const webTab = makeTab({
      id: 'tab-web-1',
      url: 'https://example.com',
      workspaceId: wsId,
    });
    const createSpy = vi.fn().mockResolvedValue(makeTab({ id: 'tab-created', url: 'aether://newtab' }));
    const navigateSpy = vi.fn().mockResolvedValue(undefined);
    const activateSpy = vi.fn().mockResolvedValue(undefined);

    const api: AetherAPI = {
      ...base,
      app: {
        ...base.app,
        getSnapshot: vi.fn(async () => {
          const snap = await base.app.getSnapshot();
          return {
            ...snap,
            workspaces: DEFAULT_WORKSPACES,
            activeWorkspaceId: wsId,
            tabs: [webTab, settingsTab],
            activeTabId: webTab.id,
          };
        }),
      },
      tabs: {
        ...base.tabs,
        create: createSpy,
        navigate: navigateSpy,
        activate: activateSpy,
      },
    };

    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    let openPage!: (page: string) => Promise<void>;
    let isReady = false;
    let wsTabCount = 0;
    const Spy: React.FC = () => {
      const { openInternalPage, ready, workspaceTabs } = useTabsCore();
      openPage = openInternalPage;
      isReady = ready;
      wsTabCount = workspaceTabs.length;
      return null;
    };

    await act(async () => {
      render(
        <BrowserProvider>
          <I18nProvider>
            <Spy />
          </I18nProvider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(isReady).toBe(true);
      expect(wsTabCount).toBe(2);
    });

    await act(async () => {
      await openPage('settings?section=ai');
    });
    expect(navigateSpy).toHaveBeenCalledWith('tab-settings-1', 'aether://settings?section=ai');
    expect(activateSpy).toHaveBeenCalledWith('tab-settings-1');
    expect(createSpy).not.toHaveBeenCalled();

    await act(async () => {
      await openPage('newtab');
    });
    expect(createSpy).toHaveBeenCalledTimes(1);
    expect(createSpy).toHaveBeenCalledWith({ url: 'aether://newtab', activate: true });
  });

  it('3. Ctrl+B (view.sidebar) remembers the last opened side panel (notes / reading-list)', async () => {
    const api = createPreviewFallbackAPI();
    let currentPanel = 'none';
    let setPanel!: (panel: 'none' | 'ai' | 'reading-list' | 'notes') => void;
    let isReady = false;

    const Spy: React.FC = () => {
      const { ready } = useTabsCore();
      const { sidebarPanel, setSidebarPanel } = useOverlayCore();
      isReady = ready;
      currentPanel = sidebarPanel;
      setPanel = setSidebarPanel;
      return null;
    };

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <ShellShortcutController />
              <Spy />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    await waitFor(() => expect(isReady).toBe(true));

    await act(async () => {
      setPanel('notes');
    });
    expect(currentPanel).toBe('notes');

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })
      );
    });
    expect(currentPanel).toBe('none');

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })
      );
    });
    expect(currentPanel).toBe('notes');

    await act(async () => {
      setPanel('reading-list');
    });
    expect(currentPanel).toBe('reading-list');

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })
      );
    });
    expect(currentPanel).toBe('none');

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })
      );
    });
    expect(currentPanel).toBe('reading-list');
  });

  it('4. ThemePresetsCard resets custom accent to cobalt; ThemeAppearanceSection uses sm:grid-cols-4 and --mod-radius-scale', async () => {
    const onSelectPresetAccent = vi.fn();
    render(
      <ThemePresetsCard
        compact={false}
        settings={DEFAULT_SETTINGS}
        displayedTheme="dark"
        effectivePreviewAccentId="custom"
        effectivePreviewCustomHex="#ff6b00"
        ecoReduced={false}
        highContrast={false}
        wsThemeOverride={undefined}
        activeWsDisplayName="Work"
        globalAccent={{ id: 'custom', hex: '#ff6b00', isCustom: true }}
        hexInput="#ff6b00"
        hexError=""
        getPolarityLabel={(p) => p}
        onUpdateSetting={vi.fn()}
        onSelectPresetAccent={onSelectPresetAccent}
        onApplyCustomHex={vi.fn()}
        onHexInputChange={vi.fn()}
        onHexErrorChange={vi.fn()}
        t={tEn}
      />
    );

    fireEvent.click(screen.getByRole('button', { name: tEn('settings.customAccentReset') }));
    expect(onSelectPresetAccent).toHaveBeenCalledWith('cobalt');

    cleanup();

    const api = createPreviewFallbackAPI();
    let container!: HTMLElement;
    await act(async () => {
      const rendered = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <ThemeAppearanceSection
                ntpWidgets={{ ...DEFAULT_NTP_WIDGETS }}
                onUpdateNtpWidgets={vi.fn().mockResolvedValue(undefined)}
              />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      container = rendered.container;
      await Promise.resolve();
    });

    const langGrid = container.querySelector('.sm\\:grid-cols-4');
    expect(langGrid).toBeTruthy();
    expect(container.querySelector('.sm\\:grid-cols-5')).toBeNull();
    const tokenKeyInput = screen.getByLabelText(tEn('mods.tokenKeyLabel')) as HTMLInputElement;
    expect(tokenKeyInput.value).toBe('--mod-radius-scale');
  });

  it('5. AuraCaptionBar has single Tab Overview trigger, symmetric grid, Omnibox captionInline uses max-w-[560px] with centered idle URL, VerticalQuickLinks uses w-6 h-6 + framed favicon, VerticalRailFooter shows shield.blockedShort & tabs.sleepShort', async () => {
    const api = createPreviewFallbackAPI();
    let captionContainer!: HTMLElement;
    await act(async () => {
      const rendered = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      captionContainer = rendered.container;
      await Promise.resolve();
    });

    const header = captionContainer.querySelector('header');
    const overviewBtn = captionContainer.querySelector('[data-tab-overview-trigger="true"]');
    const controlCenterBtn = captionContainer.querySelector('[data-control-center-anchor="caption"]');
    const hairlineDivider = captionContainer.querySelector('span[aria-hidden="true"].w-px');
    const minimizeBtn = captionContainer.querySelector(`button[aria-label="${tEn('titlebar.minimize')}"]`);

    expect(header?.className).toContain('grid-cols-[minmax(max-content,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]');
    expect(captionContainer.querySelectorAll('[data-tab-overview-trigger="true"]').length).toBe(1);
    expect(overviewBtn).toBeTruthy();
    expect(controlCenterBtn).toBeTruthy();
    expect(hairlineDivider).toBeTruthy();
    expect(minimizeBtn).toBeTruthy();
    expect(overviewBtn!.compareDocumentPosition(controlCenterBtn!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(controlCenterBtn!.compareDocumentPosition(hairlineDivider!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(hairlineDivider!.compareDocumentPosition(minimizeBtn!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    cleanup();

    const baseSnapshot = await api.app.getSnapshot();
    const webTab = makeTab({ url: 'https://example.com/watch', title: 'Example Video' });
    const webApi: AetherAPI = {
      ...api,
      app: {
        ...api.app,
        getSnapshot: async () => ({
          ...baseSnapshot,
          tabs: [webTab],
          activeTabId: webTab.id,
          activeWorkspaceId: webTab.workspaceId,
        }),
      },
    };
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(webApi);
    let omniboxContainer!: HTMLElement;
    await act(async () => {
      const rendered = render(
        <BrowserProvider>
          <I18nProvider>
            <Omnibox captionInline />
          </I18nProvider>
        </BrowserProvider>
      );
      omniboxContainer = rendered.container;
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(omniboxContainer.querySelector('.max-w-\\[560px\\]')).toBeTruthy();
      expect(omniboxContainer.querySelector('.text-center')).toBeTruthy();
    });

    cleanup();

    localStorage.setItem(
      QUICK_DIALS_KEY,
      JSON.stringify([
        {
          id: 'dial-1',
          title: 'GitHub',
          url: 'https://github.com',
          color: '#2563eb',
          badge: 'GH',
        },
      ])
    );

    let qlContainer!: HTMLElement;
    await act(async () => {
      const rendered = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <VerticalQuickLinks
                activeTab={null}
                verticalTabsCollapsed={false}
                isNarrowWidth={false}
              />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      qlContainer = rendered.container;
      await Promise.resolve();
    });

    const addBtn = screen.getByRole('button', { name: tEn('newtab.addShortcut') });
    expect(addBtn.className).toContain('w-6');
    expect(addBtn.className).toContain('h-6');
    const delBtn = screen.getByRole('button', { name: `${tEn('common.delete')}: GitHub` });
    expect(delBtn.className).toContain('w-6');
    expect(delBtn.className).toContain('h-6');
    expect(qlContainer.querySelector('.aether-favicon-frame')).toBeTruthy();

    cleanup();

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <ShieldStatsContext.Provider
              value={{
                shieldStats: {
                  ...DEFAULT_SHIELD_STATS,
                  totalBlocked: 12,
                  adBlockCount: 8,
                  trackerBlockCount: 4,
                },
                recentBlocked: [],
              }}
            >
              <I18nProvider>
                <VerticalRailFooter
                  verticalTabsCollapsed={false}
                  isNarrowWidth={false}
                  hibernatedCount={1}
                  activePopover="none"
                  onToggleShield={vi.fn()}
                  onOpenSettings={vi.fn()}
                />
              </I18nProvider>
            </ShieldStatsContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    const shieldBtn = screen.getByRole('button', { name: /12/ });
    expect(shieldBtn.textContent).toContain('12');
    expect(shieldBtn.textContent).toContain(tEn('shield.blockedShort'));
    const sleepBtn = screen.getByRole('button', {
      name: `${tEn('tabs.sleepIdle')} (1 ${tEn('tabs.hibernated')})`,
    });
    expect(sleepBtn.textContent).toContain(tEn('tabs.sleepShort'));
  });

  it('6. enforces static design-system hygiene guardrails across src/renderer/src/', () => {
    const rendererSrc = path.join(ROOT, 'src/renderer/src');
    const files = collectRendererSourceFiles(rendererSrc);
    expect(files.length).toBeGreaterThan(50);

    const rules: Array<{ name: string; pattern: RegExp }> = [
      { name: 'bg-[#dc2626]', pattern: /bg-\[#dc2626\]/g },
      { name: 'raw palette amber-400/rose-500/rose-600', pattern: /\b(?:amber-400|rose-500|rose-600)\b/g },
      { name: 'raw z-40', pattern: /\bz-40\b/g },
      { name: 'deprecated rounded-r-*', pattern: /\brounded-r-(?:xs|sm|md|lg|xl|2xl)\b/g },
      { name: 'backdrop-blur', pattern: /backdrop-blur/g },
      { name: 'transition-all', pattern: /\btransition-all\b/g },
      { name: '<Sparkles', pattern: /<Sparkles\b/g },
      { name: '<Brain', pattern: /<Brain\b/g },
      {
        name: 'uppercase + tracking-wider (either order)',
        pattern: /\b(?:uppercase[^\n]*\btracking-wider|tracking-wider[^\n]*\buppercase)\b/g,
      },
    ];

    const violations: string[] = [];
    for (const file of files) {
      const content = fs.readFileSync(file, 'utf8');
      const rel = path.relative(ROOT, file);
      for (const rule of rules) {
        const matches = content.match(rule.pattern);
        if (matches && matches.length > 0) {
          violations.push(`${rule.name}: ${rel} (${matches.length})`);
        }
      }
    }

    const tokenScopeFiles = [
      ...collectRendererSourceFiles(path.join(rendererSrc, 'components')),
      ...collectRendererSourceFiles(path.join(rendererSrc, 'shell')),
    ].filter((file) => /\.(ts|tsx)$/.test(file));
    expect(tokenScopeFiles.length).toBeGreaterThan(150);

    const tokenRules: Array<{ name: string; pattern: RegExp }> = [
      {
        name: 'legacy rounded-(sm|md|lg|xl|2xl|3xl) or rounded-[Npx]',
        pattern:
          /(?<![A-Za-z0-9_-])rounded(?:-(?:t|b|l|r|s|e|tl|tr|bl|br|ss|se|es|ee))?-(?:sm|md|lg|xl|2xl|3xl|\[\d+px\])(?![A-Za-z0-9_-])/g,
      },
      {
        name: 'bare standalone rounded class',
        pattern: /(?<=[\s'"`])rounded(?=[\s'"`}])/g,
      },
      {
        name: 'raw shadow-(sm|md|lg|xl|2xl)',
        pattern: /(?<![A-Za-z0-9_-])shadow-(?:sm|md|lg|xl|2xl)(?![A-Za-z0-9_-])/g,
      },
      {
        name: 'verbose shadow-[var(--aether-shadow-*)]',
        pattern: /shadow-\[var\(--aether-shadow-(?:rest|raised|popover|flyout|modal|bento)\)\]/g,
      },
    ];

    for (const file of tokenScopeFiles) {
      const content = fs.readFileSync(file, 'utf8');
      const rel = path.relative(ROOT, file);
      for (const rule of tokenRules) {
        const matches = content.match(rule.pattern);
        if (matches && matches.length > 0) {
          violations.push(`${rule.name}: ${rel} (${matches.length})`);
        }
      }
    }

    expect(violations).toEqual([]);
  });
});
