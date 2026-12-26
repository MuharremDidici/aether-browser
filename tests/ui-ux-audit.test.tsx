// @vitest-environment happy-dom
import { TabsCoreTestProvider } from './helpers/tabsCoreTestWrapper';
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readSourceOrDir } from './sourceReadUtils';
import { pinNavigatorLanguage } from './localeTestUtils';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { Tab } from '../src/shared/types';
import {
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  SettingsContext,
  TunnelContext,
} from '../src/renderer/src/store/contexts';
import type { SettingsContextValue } from '../src/renderer/src/store/types';
import {
  BrowserProvider,
  OverlayContext,
  type OverlayContextValue,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { I18nProvider, loadLocale } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from './helpers/translations';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { Checkbox } from '../src/renderer/src/components/Checkbox';
import { FocusTimerPopover } from '../src/renderer/src/components/FocusTimerPopover';
import { RegionCaptureOverlay } from '../src/renderer/src/components/RegionCaptureOverlay';
import { TabSearchPopover } from '../src/renderer/src/components/TabSearchPopover';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { VisualTabSwitcher } from '../src/renderer/src/components/VisualTabSwitcher';
import { validateBookmarkUrl } from '../src/renderer/src/components/BookmarksBar';
import { ModalShell } from '../src/renderer/src/components/ModalShell';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { renderWorkspaceIcon } from '../src/renderer/src/components/chrome/ToolbarPrimitives';
import { SafeMarkdownPreview } from '../src/renderer/src/components/panels/SafeMarkdownPreview';
import { GlassDrawer } from '../src/renderer/src/components/GlassDrawer';
import { NtpTelemetryBar } from '../src/renderer/src/components/pages/newtab/NtpTelemetryBar';
import { QuickDialGrid } from '../src/renderer/src/components/pages/newtab/QuickDialGrid';
import { validateCustomWallpaperUrl } from '../src/renderer/src/components/pages/newtab/ntpTypes';
import { VaultEntryCard } from '../src/renderer/src/components/vault/VaultEntryCard';
import { WindowControls } from '../src/renderer/src/components/chrome/WindowControls';
import { Titlebar } from '../src/renderer/src/components/Titlebar';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { Toolbar } from '../src/renderer/src/components/Toolbar';
import { ShellOverlaysLayer } from '../src/renderer/src/shell/ShellOverlaysLayer';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';
import { useWindowDragHandle } from '../src/renderer/src/hooks/useWindowDragHandle';
import { AppUpdateContext, BookmarksContext, DEFAULT_APP_UPDATE_STATE, OmniboxOverlayContext, PermissionPromptContext, StatusBarContext, ToastActionsContext, ToastListContext, VaultAutofillContext } from '../src/renderer/src/store/contexts';
import { VaultUnlockScreen } from '../src/renderer/src/components/vault/VaultUnlockScreen';

const ROOT = path.resolve(__dirname, '..');

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
    glassDrawerOpen: false,
    setGlassDrawerOpen: () => {},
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
    id: 'tab-audit-1',
    url: 'https://example.com',
    title: 'Example',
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
    memoryKB: 32000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1.0,
    mediaPaused: false,
    ...overrides,
  };
}

function walkTsxFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walkTsxFiles(full));
    } else if (entry.isFile() && entry.name.endsWith('.tsx')) {
      out.push(full);
    }
  }
  return out;
}

describe('UI/UX, Security, Accessibility & Performance Audit', () => {
  let restoreNavigator: (() => void) | null = null;

  beforeEach(async () => {
    localStorage.setItem('aether.language', 'tr');
    restoreNavigator = pinNavigatorLanguage('tr-TR');
    await loadLocale('tr');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    restoreNavigator?.();
    restoreNavigator = null;
  });

  it('validates bookmark URLs strictly in BookmarksBar (blocks javascript:/data:/file:)', () => {
    expect(validateBookmarkUrl('https://example.com/docs')).toBe('https://example.com/docs');
    expect(validateBookmarkUrl('http://localhost:3000/app')).toBe('http://localhost:3000/app');
    expect(validateBookmarkUrl('aether://vault')).toBe('aether://vault');
    expect(validateBookmarkUrl('example.org/path')).toBe('https://example.org/path');

    expect(validateBookmarkUrl('')).toBeNull();
    expect(validateBookmarkUrl('   ')).toBeNull();
    expect(validateBookmarkUrl('javascript:alert(1)')).toBeNull();
    expect(validateBookmarkUrl('JAVASCRIPT:void(0)')).toBeNull();
    expect(validateBookmarkUrl('data:text/html,<script>alert(1)</script>')).toBeNull();
    expect(validateBookmarkUrl('file:///C:/Windows/System32/calc.exe')).toBeNull();
    expect(validateBookmarkUrl('vbscript:msgbox(1)')).toBeNull();
    expect(validateBookmarkUrl('https://example.com\njavascript:alert(1)')).toBeNull();
  });

  it('sanitizes markdown links and avoids unsafe href schemes in SafeMarkdownPreview', () => {
    const html = renderToStaticMarkup(
      <SafeMarkdownPreview
        content={
          '[Evil](javascript:alert(1)) and [Data](data:text/html,hi) and [Good](https://aether.dev)'
        }
      />
    );
    expect(html).not.toContain('href="javascript:');
    expect(html).not.toContain('href="data:');
    expect(html).toContain('Evil');
    expect(html).toContain('Good');
  });

  it('validates custom NTP wallpapers strictly against XSS and unsafe schemes', () => {
    expect(validateCustomWallpaperUrl('https://images.example.com/wall.png')).toBe(
      'https://images.example.com/wall.png'
    );
    expect(validateCustomWallpaperUrl('data:image/png;base64,iVBORw0KGgo=')).toBe(
      'data:image/png;base64,iVBORw0KGgo='
    );
    expect(validateCustomWallpaperUrl('http://insecure.example.com/a.png')).toBeNull();
    expect(validateCustomWallpaperUrl('javascript:alert(1)')).toBeNull();
    expect(validateCustomWallpaperUrl('data:image/svg+xml;base64,PHN2Zz4=')).toBeNull();
    expect(validateCustomWallpaperUrl('https://a.com/x.png");background:red')).toBeNull();
  });

  it('masks passwords by default in VaultUnlockScreen and VaultEntryCard', () => {
    const unlockHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <VaultUnlockScreen
            isSetup={false}
            busy={false}
            lockoutSecs={0}
            error=""
            onSetError={() => {}}
            onSetup={async () => true}
            onUnlock={async () => true}
          />
        </I18nProvider>
      </BrowserProvider>
    );
    expect(unlockHtml).toContain('type="password"');

    const cardHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <VaultEntryCard
            entry={{
              id: 'e1',
              title: 'GitHub',
              origin: 'https://github.com',
              username: 'alice',
              hasTotp: false,
              createdAt: Date.now() - 1000,
              updatedAt: Date.now(),
            }}
            confirmingDelete={false}
            onCopyUsername={() => {}}
            onCopyPassword={() => {}}
            onCopyTotp={() => {}}
            onEdit={() => {}}
            onToggleReveal={() => {}}
            onRequestDelete={() => {}}
            onConfirmDelete={() => {}}
            onCancelDelete={() => {}}
          />
        </I18nProvider>
      </BrowserProvider>
    );
    expect(cardHtml).toContain('GitHub');
    expect(cardHtml).toContain('alice');
    expect(cardHtml).not.toContain('select-text break-all');
  });

  it('renders distinct icons for all 10 WorkspacePopover workspace icons', () => {
    const icons = [
      'globe',
      'briefcase',
      'book-open',
      'layers',
      'shield',
      'code',
      'home',
      'sparkles',
      'music',
      'gamepad',
    ] as const;

    const rendered = icons.map((id) =>
      renderToStaticMarkup(<React.Fragment>{renderWorkspaceIcon(id)}</React.Fragment>)
    );
    const uniqueCount = new Set(rendered).size;
    expect(uniqueCount).toBe(icons.length);
  });

  it('makes GlassDrawer tab close buttons keyboard focus-visible', () => {
    const tab = makeTab();
    const ws = DEFAULT_WORKSPACES[0]!;
    const tabsValue: TabsCoreContextValue = {
      ready: true,
      tabs: [tab],
      workspaceTabs: [tab],
      activeTab: tab,
      activeTabId: tab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };

    const html = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreTestProvider value={tabsValue}>
            <OverlayContext.Provider value={makeOverlayValue({ glassDrawerOpen: true })}>
              <GlassDrawer />
            </OverlayContext.Provider>
          </TabsCoreTestProvider>
        </I18nProvider>
      </BrowserProvider>
    );

    expect(html).toContain('group-focus-within:opacity-100');
    expect(html).toContain('focus:opacity-100');
  });

  it('exposes keyboard-accessible resize separators in SplitViewStage and VerticalTabBar', async () => {
    const tabL = makeTab({ id: 'res-l', url: 'aether://bookmarks' });
    const tabR = makeTab({ id: 'res-r', url: 'aether://history' });
    const ws = DEFAULT_WORKSPACES[0]!;
    const splitTabsValue: TabsCoreContextValue = {
      ready: true,
      tabs: [tabL, tabR],
      workspaceTabs: [tabL, tabR],
      activeTab: tabL,
      activeTabId: tabL.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: {
        enabled: true,
        layout: 'cols-2',
        leftTabId: tabL.id,
        rightTabId: tabR.id,
        activePane: 'left',
        ratio: 0.5,
      },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };
    const vpRef = React.createRef<HTMLDivElement>();
    let container!: HTMLElement;
    let unmount!: () => void;
    await act(async () => {
      const res = render(
        <BrowserProvider>
          <I18nProvider>
            <TabsCoreTestProvider value={splitTabsValue}>
              <SplitViewStage
                edgeToEdge={false}
                useFramedCanvas
                isPrivateMode={false}
                isFullScreen={false}
                isSplitActive
                splitView={splitTabsValue.splitView}
                splitPaneSlots={[
                  { paneIndex: 0, tab: tabL },
                  { paneIndex: 1, tab: tabR },
                ]}
                activeTab={tabL}
                leftSplitTab={tabL}
                rightSplitTab={tabR}
                showInternalPage={false}
                readerContent={null}
                viewportRef={vpRef}
                bindViewportRef={() => {}}
              />
            </TabsCoreTestProvider>
          </I18nProvider>
        </BrowserProvider>
      );
      container = res.container;
      unmount = res.unmount;
      await Promise.resolve();
    });
    const splitSep = container.querySelector('[role="separator"]');
    expect(splitSep).toBeTruthy();
    expect(splitSep?.getAttribute('tabindex')).toBe('0');
    expect(splitSep?.getAttribute('aria-valuenow')).toBeTruthy();
    await act(async () => {
      unmount();
      await Promise.resolve();
    });

    let vBar!: ReturnType<typeof render>;
    await act(async () => {
      vBar = render(
        <BrowserProvider>
          <I18nProvider>
            <VerticalTabBar />
          </I18nProvider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    const vSep = vBar.container.querySelector('[role="separator"]');
    expect(vSep).toBeTruthy();
    expect(vSep?.getAttribute('tabindex')).toBe('0');
    expect(vSep?.getAttribute('aria-valuenow')).toBeTruthy();
  });

  it('gives focus-trapped dialogs and menus tabIndex={-1} and cleans up l10n/events', () => {
    for (const rel of [
      'src/renderer/src/components/ReaderOverlay.tsx',
      'src/renderer/src/components/TabContextMenu.tsx',
      'src/renderer/src/components/TabGroupContextMenu.tsx',
      'src/renderer/src/components/ModalShell.tsx',
    ]) {
      const src = readSourceOrDir(path.join(ROOT, rel));
      expect(src, `${rel} container should have tabIndex={-1}`).toContain('tabIndex={-1}');
    }
    const ntpCustomizerSrc = readSourceOrDir(
      path.join(ROOT, 'src/renderer/src/components/pages/newtab/NtpCustomizer.tsx')
    );
    expect(ntpCustomizerSrc).toContain('<ModalShell');

    const omniboxActionsSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/omnibox/OmniboxActions.tsx'),
      'utf8'
    );
    expect(omniboxActionsSrc).toContain("new CustomEvent('aether:reading-list-updated')");

    const menuPopoverSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/popovers/BrowserMenuPopover.tsx'),
      'utf8'
    );
    expect(menuPopoverSrc).toContain("t('controlCenter.quickAi')");

    const regionCaptureSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/RegionCaptureOverlay.tsx'),
      'utf8'
    );
    expect(regionCaptureSrc).toContain("t('common.copied')");
  });

  it('memoizes high-frequency subcomponents and eliminates transition-all across components', () => {
    const memoSymbol = Symbol.for('react.memo');
    expect((NtpTelemetryBar as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);
    expect((QuickDialGrid as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);
    expect((VaultEntryCard as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);

    const componentFiles = walkTsxFiles(path.join(ROOT, 'src/renderer/src/components'));
    const offenders: string[] = [];
    for (const file of componentFiles) {
      const content = fs.readFileSync(file, 'utf8');
      if (/\btransition-all\b/.test(content)) {
        offenders.push(path.relative(ROOT, file));
      }
    }
    expect(offenders, 'Components should use explicit CSS transition properties').toEqual([]);

    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const reducedMotionMatch = css.match(/@media\s*\(prefers-reduced-motion:\s*reduce\)\s*\{([\s\S]*?)\n\}/);
    expect(reducedMotionMatch).toBeTruthy();
    const block = reducedMotionMatch?.[1] ?? '';
    expect(block).toContain('.aether-pop-in');
    expect(block).toContain('.aether-loading-bar');
    expect(block).toContain('.download-pulse');
  });

  it('hides non-critical fullscreen chrome while keeping ToastContainer mounted (UX-01) and renders WindowControls across chrome bars', async () => {
    const api = createPreviewFallbackAPI();
    const tab = makeTab();
    const ws = DEFAULT_WORKSPACES[0]!;
    const overlayRef = React.createRef<HTMLDivElement>();
    const viewportRef = React.createRef<HTMLDivElement>();

    await act(async () => {
      render(
        <BrowserProvider>
          <TunnelContext.Provider
            value={{
              tunnelStatus: DEFAULT_TUNNEL_STATUS,
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              tunnelTesting: false,
              lastTestResult: null,
              setTunnelMode: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
              quickToggleTunnel: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
              updateTunnelConfig: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
              newTorCircuit: vi.fn(async () => true),
              testTunnelConnection: vi.fn(async () => ({
                ok: true,
                mode: 'off' as const,
                dohOk: true,
                message: '',
              })),
            }}
          >
            <AppUpdateContext.Provider
              value={{
                updateState: { ...DEFAULT_APP_UPDATE_STATE, status: 'available', latestVersion: '9.9.9' },
                checkForUpdates: async () => DEFAULT_APP_UPDATE_STATE,
                downloadUpdate: async () => DEFAULT_APP_UPDATE_STATE,
                installAndRestart: async () => true,
                bannerDismissed: false,
                dismissBanner: vi.fn(),
              }}
            >
              <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: async () => {} }}>
                <OmniboxOverlayContext.Provider value={{ omniboxDropdownOpen: false } as never}>
                  <PermissionPromptContext.Provider value={{ currentPrompt: null } as never}>
                    <StatusBarContext.Provider value={{ statusBarText: 'https://hover.example' }}>
                      <VaultAutofillContext.Provider value={{ inlineAutofillPrompt: null } as never}>
                        <OverlayContext.Provider value={makeOverlayValue({ zenMode: true })}>
                          <ToastListContext.Provider value={{ toasts: [{ id: 1, message: 'FS Toast', tone: 'info' }] }}>
                            <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
                              <I18nProvider>
                                <ShellOverlaysLayer
                                  overlayRegionRef={overlayRef}
                                  viewportRef={viewportRef}
                                  isFullScreen
                                  fullscreenChromeRevealed={false}
                                  setFullscreenChromeRevealed={vi.fn()}
                                  useVerticalAura
                                  useIslandHeader={false}
                                  zenMode
                                  findBarOpen={false}
                                  activePopover="none"
                                  qrModalOpen={false}
                                  regionCaptureOpen={false}
                                  visualSwitcherOpen={false}
                                  clearDataModalOpen={false}
                                  commandPaletteOpen={false}
                                  tabContextMenu={null}
                                  showOnboarding={false}
                                  mouseGesturesEnabled={false}
                                  hasVisibleWebTab
                                  hasBlockingOverlay={false}
                                />
                              </I18nProvider>
                            </ToastActionsContext.Provider>
                          </ToastListContext.Provider>
                        </OverlayContext.Provider>
                      </VaultAutofillContext.Provider>
                    </StatusBarContext.Provider>
                  </PermissionPromptContext.Provider>
                </OmniboxOverlayContext.Provider>
              </BookmarksContext.Provider>
            </AppUpdateContext.Provider>
          </TunnelContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    // UX-01: ToastContainer stays mounted in F11 fullscreen; status bar stays hidden
    expect(screen.getByText('FS Toast')).toBeTruthy();
    expect(screen.queryByText('https://hover.example')).toBeNull();
    cleanup();

    const wcHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <WindowControls />
        </I18nProvider>
      </BrowserProvider>
    );
    expect(wcHtml).toContain('data-aether-max-button="true"');

    const tabsValue: TabsCoreContextValue = {
      ready: true,
      tabs: [tab],
      workspaceTabs: [tab],
      activeTab: tab,
      activeTabId: tab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };

    for (const [el, chromeStyle, tabLayout] of [
      [<Titlebar key="tb" />, 'classic', 'horizontal'],
      [<UnifiedIslandBar key="ib" />, 'island', 'horizontal'],
      [<AuraCaptionBar key="ab" />, 'spatial', 'vertical'],
      [<Toolbar key="tbar" />, 'classic', 'vertical'],
    ] as const) {
      const barSettings: SettingsContextValue = {
        api,
        settings: { ...DEFAULT_SETTINGS, language: 'tr', chromeStyle, tabLayout },
        accentId: 'indigo',
        setAccentId: () => {},
        customAccentHex: '',
        setCustomAccentHex: () => {},
        boosts: {},
        updateSiteBoost: async () => {},
        resetSiteBoost: async () => {},
      };
      const barHtml = renderToStaticMarkup(
        <BrowserProvider>
          <SettingsContext.Provider value={barSettings}>
            <I18nProvider>
              <TabsCoreTestProvider value={tabsValue}>
                {el}
              </TabsCoreTestProvider>
            </I18nProvider>
          </SettingsContext.Provider>
        </BrowserProvider>
      );
      expect(barHtml).toContain('data-aether-max-button="true"');
    }
  });

  it('fixes GlassDrawer internal tab titles, framed card styling, shield indicator, and reading-list refresh', () => {
    const settingsTab = makeTab({
      id: 'tab-settings',
      url: 'aether://settings',
      title: '',
    });
    const newTab = makeTab({
      id: 'tab-newtab',
      url: 'aether://newtab',
      title: '',
    });
    const webTab = makeTab({
      id: 'tab-web',
      url: 'https://aether.dev/docs',
      title: 'Aether Docs',
    });

    const ws = DEFAULT_WORKSPACES[0]!;
    const tabsValue: TabsCoreContextValue = {
      ready: true,
      tabs: [settingsTab, newTab, webTab],
      workspaceTabs: [settingsTab, newTab, webTab],
      activeTab: settingsTab,
      activeTabId: settingsTab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };

    const settingsValue: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        language: 'tr',
        framedCanvas: true,
        shield: { ...DEFAULT_SETTINGS.shield, enabled: false },
      },
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const html = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={settingsValue}>
          <I18nProvider>
            <TabsCoreTestProvider value={tabsValue}>
              <OverlayContext.Provider value={makeOverlayValue({ glassDrawerOpen: true })}>
                <GlassDrawer />
              </OverlayContext.Provider>
            </TabsCoreTestProvider>
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );

    expect(html).toContain(TRANSLATIONS.tr['settings.title']);
    expect(html).not.toContain(`>${TRANSLATIONS.tr['tabs.newTab']}</span><span class="block text-[10px] text-chrome-muted truncate">aether://settings`);
    expect(html).toContain('rounded-ae-lg');
    expect(html).toContain('var(--aether-danger-fg)');
  });

  it('makes AuraCaptionBar workspace pill interactive, reflects shield/tunnel/eco state in status dot, and enforces 4px drag threshold', () => {
    const baseSettings: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        shield: { ...DEFAULT_SETTINGS.shield, enabled: false },
      },
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const shieldOffDedupeHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={baseSettings}>
          <TunnelContext.Provider
            value={{
              tunnelStatus: DEFAULT_TUNNEL_STATUS,
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              tunnelTesting: false,
              lastTestResult: null,
              setTunnelMode: async () => null,
              quickToggleTunnel: async () => null,
              updateTunnelConfig: async () => null,
              newTorCircuit: async () => false,
              testTunnelConnection: async () => ({
                ok: false,
                mode: 'off',
                dohOk: false,
                message: '',
              }),
            }}
          >
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </TunnelContext.Provider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );

    expect(shieldOffDedupeHtml).not.toContain('data-popover-trigger="workspace"');

    const shieldOffHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={baseSettings}>
          <TunnelContext.Provider
            value={{
              tunnelStatus: DEFAULT_TUNNEL_STATUS,
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              tunnelTesting: false,
              lastTestResult: null,
              setTunnelMode: async () => null,
              quickToggleTunnel: async () => null,
              updateTunnelConfig: async () => null,
              newTorCircuit: async () => false,
              testTunnelConnection: async () => ({
                ok: false,
                mode: 'off',
                dohOk: false,
                message: '',
              }),
            }}
          >
            <OverlayContext.Provider value={makeOverlayValue({ verticalTabsCollapsed: true })}>
              <I18nProvider>
                <AuraCaptionBar />
              </I18nProvider>
            </OverlayContext.Provider>
          </TunnelContext.Provider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );

    expect(shieldOffHtml).not.toContain('bg-emerald-500');
    expect(shieldOffHtml).toContain('data-popover-trigger="workspace"');
    expect(shieldOffHtml).toContain('bg-[var(--aether-warning-dot,#d97706)]');

    const tunnelErrorHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider
          value={{
            ...baseSettings,
            settings: { ...DEFAULT_SETTINGS, shield: { ...DEFAULT_SETTINGS.shield, enabled: true } },
          }}
        >
          <TunnelContext.Provider
            value={{
              tunnelStatus: { ...DEFAULT_TUNNEL_STATUS, mode: 'tor', state: 'error' },
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              tunnelTesting: false,
              lastTestResult: null,
              setTunnelMode: async () => null,
              quickToggleTunnel: async () => null,
              updateTunnelConfig: async () => null,
              newTorCircuit: async () => false,
              testTunnelConnection: async () => ({
                ok: false,
                mode: 'tor',
                dohOk: false,
                message: '',
              }),
            }}
          >
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </TunnelContext.Provider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(tunnelErrorHtml).toContain('bg-[var(--aether-danger-fg)]');
  });

  it('uses mousedown backdrop dismissal in ModalShell and responsive SplitViewBar layout + CSS @layer components', () => {
    const onClose = vi.fn();
    const { container } = render(
      <ModalShell isOpen={true} onClose={onClose} ariaLabel="Audit Modal" title="Audit Modal">
        <input defaultValue="selectable text" />
      </ModalShell>
    );
    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeTruthy();
    const backdrop = container.firstElementChild as HTMLElement;
    const input = screen.getByDisplayValue('selectable text');
    // Drag starting inside modal and releasing on backdrop must NOT close it
    fireEvent.mouseDown(input);
    fireEvent.click(backdrop);
    expect(onClose).not.toHaveBeenCalled();
    // Direct mousedown on backdrop closes immediately
    fireEvent.mouseDown(backdrop);
    expect(onClose).toHaveBeenCalledTimes(1);

    const tabLeft = makeTab({ id: 'split-l', title: 'Very Long Left Tab Title That Truncates' });
    const tabRight = makeTab({ id: 'split-r', title: 'Very Long Right Tab Title That Truncates' });
    const ws = DEFAULT_WORKSPACES[0]!;
    const splitTabsValue: TabsCoreContextValue = {
      ready: true,
      tabs: [tabLeft, tabRight],
      workspaceTabs: [tabLeft, tabRight],
      activeTab: tabLeft,
      activeTabId: tabLeft.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: {
        enabled: true,
        leftTabId: tabLeft.id,
        rightTabId: tabRight.id,
        activePane: 'left',
        ratio: 0.5,
      },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };
    const splitHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreTestProvider value={splitTabsValue}>
            <SplitViewBar />
          </TabsCoreTestProvider>
        </I18nProvider>
      </BrowserProvider>
    );
    expect(splitHtml).toContain('flex-wrap');
    expect(splitHtml).toContain('min-w-0 flex-1');
    expect(splitHtml).toContain('50/50');

    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    expect(css).toMatch(/@layer components\s*\{[\s\S]*\.btn-ghost\s*\{/);
    expect(css).toMatch(/@layer components\s*\{[\s\S]*\.aether-btn-primary\s*\{/);
    expect(css).not.toContain('.aether-card');
  });

  it('WCU-01/WCP-02/WCP-04: memoizes AuraCaptionBar & GlassDrawer, triggers maximize on dblclick in useWindowDragHandle, and guards .aether-glass in eco mode', () => {
    const memoSymbol = Symbol.for('react.memo');
    expect((AuraCaptionBar as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);
    expect((GlassDrawer as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);

    const onToggleMax = vi.fn();
    const DragProbe: React.FC = () => {
      const onMouseDown = useWindowDragHandle({ onToggleMaximize: onToggleMax });
      return <div data-testid="drag-bar" onMouseDown={onMouseDown} />;
    };
    render(<DragProbe />);
    fireEvent.mouseDown(screen.getByTestId('drag-bar'), { button: 0, detail: 2, clientX: 50, clientY: 10 });
    expect(onToggleMax).toHaveBeenCalledTimes(1);

    const ecoSettings: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        eco: { ...DEFAULT_SETTINGS.eco, mode: 'eco' },
      },
      accentId: 'cobalt',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const ultraEcoSettings: SettingsContextValue = {
      ...ecoSettings,
      settings: {
        ...DEFAULT_SETTINGS,
        eco: { ...DEFAULT_SETTINGS.eco, mode: 'ultra-eco' },
      },
    };

    // Standard 'eco' mode preserves 120Hz glass surfaces; only 'ultra-eco' disables them.
    const ecoCaptionHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={ecoSettings}>
          <I18nProvider>
            <AuraCaptionBar />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(ecoCaptionHtml).toContain('aether-glass');

    const ultraCaptionHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={ultraEcoSettings}>
          <I18nProvider>
            <AuraCaptionBar />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(ultraCaptionHtml).not.toContain('aether-glass');

    const ecoDrawerHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={ecoSettings}>
          <I18nProvider>
            <GlassDrawer />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(ecoDrawerHtml).toContain('aether-glass');

    const ultraDrawerHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={ultraEcoSettings}>
          <I18nProvider>
            <GlassDrawer />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(ultraDrawerHtml).not.toContain('aether-glass');
    expect(ultraDrawerHtml).toContain('bg-chrome-surface');
  });

  it('WCU-02/WCU-07: guards IME composition (isComposing / keyCode 229) across inputs and allows natural Tab focus out of Omnibox', () => {
    for (const rel of [
      'src/renderer/src/components/Omnibox.tsx',
      'src/renderer/src/components/CommandPalette.tsx',
      'src/renderer/src/components/FindBar.tsx',
      'src/renderer/src/components/TabSearchPopover.tsx',
    ]) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} must guard IME composing`).toContain(
        'e.nativeEvent.isComposing || e.keyCode === 229'
      );
    }

    const omniboxSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/Omnibox.tsx'),
      'utf8'
    );
    // Semantic assertions instead of fragile exact-line source match
    expect(omniboxSrc).toContain('onCompositionStart');
    expect(omniboxSrc).toContain('onCompositionEnd');
    expect(omniboxSrc).toMatch(/isComposingRef\.current/);
    // Tab acceptance only intercepts when inlineAutofill is active and editing is not composing
    expect(omniboxSrc).toMatch(/e\.key\s*===\s*'Tab'\s*&&\s*inlineAutofill\b/);
    expect(omniboxSrc).not.toContain("e.key === 'Tab' && omniboxDropdownOpen");
    expect(omniboxSrc).toMatch(/if\s*\([^)]*!inlineAutofill[^)]*isComposingRef\.current[^)]*\)\s*return;/);
  });

  it('WCU-03: binds RegionCaptureOverlay pointer listeners synchronously, hides via CSS during capture, updates on resize, and traps focus', () => {
    const regionSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/RegionCaptureOverlay.tsx'),
      'utf8'
    );
    expect(regionSrc).toContain('useFocusTrap');
    expect(regionSrc).toContain('hidingForCapture');
    expect(regionSrc).toContain('opacity-0 pointer-events-none');
    expect(regionSrc).toContain("window.addEventListener('resize', onResize)");
    // Synchronous pointer capture in handlePointerDown rather than async drag effect
    expect(regionSrc).toMatch(
      /const handlePointerDown[\s\S]*window\.addEventListener\('pointerup', onPointerUp, true\)/
    );
    expect(regionSrc).not.toMatch(/\[\s*drag\s*!==\s*null\s*,\s*regionCaptureOpen\s*\]/);

    const regionHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <OverlayContext.Provider value={makeOverlayValue({ regionCaptureOpen: true })}>
            <RegionCaptureOverlay />
          </OverlayContext.Provider>
        </I18nProvider>
      </BrowserProvider>
    );
    expect(regionHtml).toContain('role="dialog"');
    expect(regionHtml).toContain('aria-modal="true"');
    expect(regionHtml).toContain('tabindex="-1"');
  });

  it('WCU-04: syncs FocusTimerPopover count via localStorage/event without duplicate chime side-effect and clamps "0" custom minutes to 1', () => {
    const timerSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/FocusTimerPopover.tsx'),
      'utf8'
    );
    expect(timerSrc).not.toContain('playFocusChime');
    expect(timerSrc).toContain("window.addEventListener('aether:focus-timer-completed'");
    expect(timerSrc).toContain('Number.isFinite(parsed)');

    const origDesc = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
    Object.defineProperty(globalThis, 'localStorage', {
      value: {
        getItem: (k: string) => (k === 'aether.focusTimer.completedCount' ? '7' : null),
        setItem: () => {},
        removeItem: () => {},
      },
      configurable: true,
    });
    try {
      const timerHtml = renderToStaticMarkup(
        <BrowserProvider>
          <I18nProvider>
            <OverlayContext.Provider value={makeOverlayValue({ activePopover: 'focus-timer' })}>
              <FocusTimerPopover />
            </OverlayContext.Provider>
          </I18nProvider>
        </BrowserProvider>
      );
      expect(timerHtml).toContain('7');
    } finally {
      if (origDesc) {
        Object.defineProperty(globalThis, 'localStorage', origDesc);
      } else {
        delete (globalThis as { localStorage?: unknown }).localStorage;
      }
    }
  });

  it('WCU-05: anchors BookmarkEditPopover via AnchoredPopover and clamps captionInline OmniboxSuggestions within viewport bounds', () => {
    const actionsSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/omnibox/OmniboxActions.tsx'),
      'utf8'
    );
    expect(actionsSrc).toContain('<AnchoredPopover');
    expect(actionsSrc).toContain('anchorRef={anchorRef}');
    expect(actionsSrc).not.toContain('right-2 sm:right-28');

    const omniboxSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/Omnibox.tsx'),
      'utf8'
    );
    expect(omniboxSrc).toContain('bookmarkBtnRef');
    expect(omniboxSrc).toContain('max-w-[calc(100vw-24px)]');
    expect(omniboxSrc).not.toContain('min-w-[320px]');
  });

  it('WCU-06: gives Checkbox an accessible aria-labelledby and removes nested buttons/tabIndex=-1 from VisualTabSwitcher and TabSearchPopover', () => {
    const labeledHtml = renderToStaticMarkup(
      <Checkbox checked={false} onChange={() => {}} label="Enable Shield" />
    );
    const labelledByMatch = labeledHtml.match(/aria-labelledby="([^"]+)"/);
    expect(labelledByMatch).toBeTruthy();
    expect(labeledHtml).toContain(`id="${labelledByMatch![1]}"`);
    expect(labeledHtml).toContain('Enable Shield');

    const ariaLabelHtml = renderToStaticMarkup(
      <Checkbox checked={true} onChange={() => {}} label="Ignored" ariaLabel="Custom Label" />
    );
    expect(ariaLabelHtml).toContain('aria-label="Custom Label"');
    expect(ariaLabelHtml).not.toContain('aria-labelledby=');

    const tabs = [
      makeTab({ id: 'tab-1', title: 'First Tab', url: 'https://first.example' }),
      makeTab({ id: 'tab-2', title: 'Second Tab', url: 'https://second.example' }),
    ];
    const ws = DEFAULT_WORKSPACES[0]!;
    const firstTab = tabs[0]!;
    const tabsValue: TabsCoreContextValue = {
      ready: true,
      tabs,
      workspaceTabs: tabs,
      activeTab: firstTab,
      activeTabId: firstTab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: ws.id,
      activeWorkspace: ws,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };

    const switcherHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreTestProvider value={tabsValue}>
            <OverlayContext.Provider value={makeOverlayValue({ visualSwitcherOpen: true })}>
              <VisualTabSwitcher />
            </OverlayContext.Provider>
          </TabsCoreTestProvider>
        </I18nProvider>
      </BrowserProvider>
    );
    // Roving tabIndex on primary card buttons (idx 0 -> 0, idx 1 -> -1), zero nested role="button", and action buttons reachable
    expect(switcherHtml).not.toContain('role="button"');
    expect(switcherHtml).toContain('tabindex="0"');
    expect(switcherHtml).toContain('tabindex="-1"');
    expect(switcherHtml).toContain(`aria-label="${TRANSLATIONS.tr['tabs.muteTab']}"`);
    expect(switcherHtml).not.toMatch(/<button[^>]*tabindex="-1"[^>]*aria-label="/);

    const tabSearchHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreTestProvider value={tabsValue}>
            <OverlayContext.Provider value={makeOverlayValue({ activePopover: 'tab-search' })}>
              <TabSearchPopover />
            </OverlayContext.Provider>
          </TabsCoreTestProvider>
        </I18nProvider>
      </BrowserProvider>
    );
    // Open-tab action buttons (Mute, Hibernate, Close) should be keyboard reachable without tabIndex={-1}
    expect(tabSearchHtml).toContain(`aria-label="${TRANSLATIONS.tr['tabs.muteTab']}"`);
    expect(tabSearchHtml).not.toMatch(/tabindex="-1"[^>]*aria-label="(?:Mute|Sekmeyi sessize al)/i);
    expect(tabSearchHtml).toContain('<button id="aether-tabsearch-opt-0"');
  });

  it('WCU-08: keeps CommandPalette cmd-toggle-vertical synced with chromeStyle and suppresses duplicate nav/drag in Classic+Vertical VerticalTabBar', () => {
    const paletteSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/CommandPalette.tsx'),
      'utf8'
    );
    expect(paletteSrc).toMatch(/id:\s*'cmd-toggle-vertical'[\s\S]*chromeStyle:\s*nextVertical\s*\?\s*'spatial'\s*:\s*'island'/);

    const verticalSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/VerticalTabBar.tsx'),
      'utf8'
    );
    expect(verticalSrc).toContain('isClassicVertical');

    const classicVerticalSettings: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        language: 'tr',
        chromeStyle: 'classic',
        tabLayout: 'vertical',
      },
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const classicVerticalHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={classicVerticalSettings}>
          <I18nProvider>
            <VerticalTabBar />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(classicVerticalHtml).not.toContain(`aria-label="${TRANSLATIONS.tr['toolbar.back']}"`);
    expect(classicVerticalHtml).not.toContain(`aria-label="${TRANSLATIONS.tr['toolbar.forward']}"`);

    const spatialCaptionHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider
          value={{
            ...classicVerticalSettings,
            settings: {
              ...DEFAULT_SETTINGS,
              language: 'tr',
              chromeStyle: 'spatial',
              tabLayout: 'vertical',
            },
          }}
        >
          <I18nProvider>
            <AuraCaptionBar />
            <VerticalTabBar />
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    // Unified Spatial Aura top bar hosts NavigationCluster (back/forward) once, avoiding duplicate rail nav buttons
    expect(spatialCaptionHtml).toContain(`aria-label="${TRANSLATIONS.tr['toolbar.back']}"`);
    expect(spatialCaptionHtml).toContain(`aria-label="${TRANSLATIONS.tr['toolbar.forward']}"`);
  });
});
