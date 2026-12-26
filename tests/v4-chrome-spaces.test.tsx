// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  CheckpointChallenge,
  InstalledExtension,
  SplitViewState,
  Tab,
  TabFolder,
  Workspace,
} from '@shared/types';
import { DEFAULT_SETTINGS } from '../src/shared/constants';
import { resolveEffectiveShortcuts } from '../src/shared/shortcuts';
import { App } from '../src/renderer/src/App';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  BookmarksContext,
  DEFAULT_SHIELD_STATS,
  ExtensionsContext,
  OmniboxOverlayContext,
  OverlayContext,
  OverlayDispatchContext,
  SettingsCoreContext,
  ShieldStatsContext,
  TabsCoreContext,
  TabsRefContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import type {
  ExtensionsContextValue,
  OmniboxOverlayContextValue,
  OverlayContextValue,
  OverlayInternalDispatch,
  SettingsCoreContextValue,
  TabsCoreContextValue,
} from '../src/renderer/src/store/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from './helpers/translations';
import { ToolbarExtensionStrip } from '../src/renderer/src/components/Toolbar';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { HorizontalTabStrip } from '../src/renderer/src/components/chrome/HorizontalTabStrip';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { WorkspacePopover } from '../src/renderer/src/components/popovers/WorkspacePopover';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { GlanceOverlay } from '../src/renderer/src/components/GlanceOverlay';
import { CheckpointModal } from '../src/renderer/src/components/CheckpointModal';
import { LockedSpaceGate } from '../src/renderer/src/components/LockedSpaceGate';

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function makeWorkspace(overrides: Partial<Workspace> = {}): Workspace {
  return {
    id: 'ws-1',
    name: 'Space One',
    icon: 'globe',
    color: 'indigo',
    partition: 'persist:ws-1',
    isPrivate: false,
    routeMode: 'direct',
    ...overrides,
  };
}

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example Page',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-1',
    memoryKB: 0,
    cpuPercent: 0,
    lastActiveAt: Date.now(),
    lastTouchedAt: Date.now(),
    zoomFactor: 1,
    isPrivate: false,
    ...overrides,
  };
}

function makeSettings(overrides: Partial<BrowserSettings> = {}): BrowserSettings {
  return {
    ...DEFAULT_SETTINGS,
    personaPreset: 'spatial',
    aiPosture: 'assist',
    chromeStyle: 'spatial',
    tabLayout: 'vertical',
    ...overrides,
  };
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
    glance: { open: false, url: null, sourceTabId: null },
    openGlance: async () => {},
    closeGlance: async () => {},
    promoteGlanceToTab: async () => {},
    promoteGlanceToSplit: async () => {},
    closeAllOverlays: () => {},
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: () => {},
    ...overrides,
  };
}

function makeTabsCore(overrides: Partial<TabsCoreContextValue> = {}): TabsCoreContextValue {
  const ws = overrides.workspaces ?? [makeWorkspace()];
  const tabs = overrides.tabs ?? [makeTab({ workspaceId: ws[0]?.id ?? 'ws-1' })];
  const activeWorkspace = overrides.activeWorkspace ?? ws[0] ?? makeWorkspace();
  const activeTab = overrides.activeTab ?? tabs[0] ?? null;
  const splitView: SplitViewState = overrides.splitView ?? {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };
  return {
    ready: true,
    tabs,
    tabGroups: overrides.tabGroups ?? [],
    tabFolders: overrides.tabFolders ?? [],
    workspaces: ws,
    activeWorkspaceId: activeWorkspace.id,
    activeWorkspace,
    essentialsTabs: overrides.essentialsTabs ?? tabs.filter((t: Tab) => t.pinTier === 'essential'),
    workspaceTabs:
      overrides.workspaceTabs ?? tabs.filter((t: Tab) => t.workspaceId === activeWorkspace.id),
    lockedWorkspaceIds: overrides.lockedWorkspaceIds ?? [],
    activeTabId: activeTab?.id ?? null,
    activeTab,
    splitView,
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
    ...overrides,
  };
}

function setControlValue(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  const proto = el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  setter?.call(el, value);
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
}

interface MountedHarness {
  container: HTMLDivElement;
  unmount: () => void;
}

function renderWithContexts(
  node: React.ReactNode,
  opts: {
    api?: AetherAPI;
    settings?: BrowserSettings;
    tabsCore?: TabsCoreContextValue;
    overlay?: OverlayContextValue;
    extensions?: InstalledExtension[];
  } = {}
): MountedHarness {
  const container = document.createElement('div');
  document.body.appendChild(container);
  let floatingLayer = document.getElementById('aether-floating-layer');
  if (!floatingLayer) {
    floatingLayer = document.createElement('div');
    floatingLayer.id = 'aether-floating-layer';
    document.body.appendChild(floatingLayer);
  }

  const api = opts.api ?? createPreviewFallbackAPI();
  const settings = opts.settings ?? makeSettings();
  const tabsCore = opts.tabsCore ?? makeTabsCore();
  const overlay = opts.overlay ?? makeOverlayValue();
  const settingsCore: SettingsCoreContextValue = {
    settings,
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    hydrated: true,
  };

  const extList = opts.extensions ?? [];
  const extensionsCtx: ExtensionsContextValue = {
    extensions: extList,
    extensionsLoading: false,
    refreshExtensions: async () => extList,
    installUnpackedExtension: async () => null,
    installArchiveExtension: async () => null,
    toggleExtension: async (id: string, enabled: boolean) => {
      await api.extensions.toggle(id, enabled);
      return true;
    },
    removeExtension: async () => true,
  };

  const omniboxCtx: OmniboxOverlayContextValue = {
    omniboxDropdownOpen: false,
    setOmniboxDropdownOpen: () => {},
    omniboxFocusTrigger: 0,
    focusOmnibox: () => {},
  };

  const overlayDispatch: OverlayInternalDispatch = {
    setActivePopover: overlay.setActivePopover as React.Dispatch<
      React.SetStateAction<OverlayContextValue['activePopover']>
    >,
    setCommandPaletteOpen: overlay.setCommandPaletteOpen as React.Dispatch<
      React.SetStateAction<boolean>
    >,
    setReaderContent: overlay.setReaderContent as React.Dispatch<
      React.SetStateAction<OverlayContextValue['readerContent']>
    >,
    setAutofillState: overlay.setAutofillState as React.Dispatch<
      React.SetStateAction<OverlayContextValue['autofillState']>
    >,
    readerContentRef: { current: null },
  };

  let root: Root | null = null;
  act(() => {
    root = createRoot(container);
    root.render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider value={settingsCore}>
          <I18nProvider>
            <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
              <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: async () => {} }}>
                <ShieldStatsContext.Provider value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}>
                  <ExtensionsContext.Provider value={extensionsCtx}>
                    <OmniboxOverlayContext.Provider value={omniboxCtx}>
                      <OverlayContext.Provider value={overlay}>
                        <OverlayDispatchContext.Provider value={overlayDispatch}>
                          <TabsRefContext.Provider value={{ current: tabsCore.tabs }}>
                            <TabsCoreContext.Provider value={tabsCore}>
                              {node}
                            </TabsCoreContext.Provider>
                          </TabsRefContext.Provider>
                        </OverlayDispatchContext.Provider>
                      </OverlayContext.Provider>
                    </OmniboxOverlayContext.Provider>
                  </ExtensionsContext.Provider>
                </ShieldStatsContext.Provider>
              </BookmarksContext.Provider>
            </ToastActionsContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
  });

  return {
    container,
    unmount: () => {
      act(() => {
        root?.unmount();
      });
      container.remove();
    },
  };
}

describe('Stage 2B UI Chrome & Spaces v2', () => {
  const cleanups: Array<() => void> = [];
  const tr = (key: keyof typeof TRANSLATIONS.en): string => TRANSLATIONS.en[key] ?? String(key);

  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    while (cleanups.length > 0) {
      cleanups.pop()?.();
    }
    const floating = document.getElementById('aether-floating-layer');
    floating?.remove();
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('1. App.tsx routes shortcuts cleanly through shortcuts.ts and enforces 0px opacity-only auto-hide + N-pane split', () => {
    const readShell = (rel: string) => fs.readFileSync(path.resolve(process.cwd(), rel), 'utf8');
    const appSrc = readShell('src/renderer/src/App.tsx');
    const regionsSrc = readShell('src/renderer/src/shell/ShellRegions.tsx');
    const overlaysSrc = readShell('src/renderer/src/shell/ShellOverlaysLayer.tsx');
    const shellSrc = [
      appSrc,
      readShell('src/renderer/src/shell/ShellShortcutController.tsx'),
      readShell('src/renderer/src/shell/shortcutRunner.ts'),
      overlaysSrc,
      regionsSrc,
      readShell('src/renderer/src/shell/SplitViewStage.tsx'),
    ].join('\n');

    // No hardcoded legacy Alt+1..4 / Ctrl+1..9 shortcut branches
    expect(shellSrc).not.toMatch(/Alt\+1|Alt\+2|Alt\+3|Alt\+4|Ctrl\+1|Ctrl\+2|Ctrl\+9/);
    expect(shellSrc).toContain('resolveEffectiveShortcuts');
    expect(shellSrc).toContain("case 'workspace.next'");
    expect(shellSrc).toContain("case 'workspace.prev'");
    expect(shellSrc).toContain("case 'workspace.lock'");
    expect(shellSrc).toContain("case 'view.compactSidebar'");
    expect(shellSrc).toContain("case 'view.glance'");
    expect(shellSrc).toContain("case 'view.splitCycleLayout'");
    expect(shellSrc).toContain("case 'tab.pinEssential'");
    expect(shellSrc).toContain("case 'tools.globalLauncher'");
    expect(shellSrc).toContain("startsWith('workspace.select-')");
    expect(shellSrc).toContain("startsWith('tab.select-')");

    // Effective shortcuts map exposes all 1..9 workspace/tab actions + v2 toggles
    const resolved = resolveEffectiveShortcuts(undefined);
    expect(Boolean(resolved['workspace.select-5'])).toBe(true);
    expect(Boolean(resolved['tab.select-9'])).toBe(true);
    expect(Boolean(resolved['view.compactSidebar'])).toBe(true);
    expect(Boolean(resolved['view.glance'])).toBe(true);
    expect(Boolean(resolved['view.splitCycleLayout'])).toBe(true);

    // 0px Auto-Hide Compact Mode uses strict opacity transitions with ZERO CSS transform
    expect(appSrc).toContain('data-compact-autohide');
    expect(appSrc).toContain('data-aether-cutout-suppress');
    expect(appSrc).toMatch(/opacity-100 pointer-events-auto[\s\S]*opacity-0 pointer-events-none/);
    expect(appSrc).not.toMatch(/translateX\(|translate3d\(|scale\(/);

    // CapabilityGate wraps GlanceOverlay (gated on glanceOpen), CheckpointModalRegion (lazy — no cold-start getStatus), and LockedSpaceGate
    expect(overlaysSrc).toContain('{glanceOpen && (');
    expect(shellSrc).toContain('<CapabilityGate feature="glanceEnabled">');
    expect(overlaysSrc).toContain('<CheckpointModalRegion />');
    expect(regionsSrc).toContain('<CheckpointModal');
    const regionsCodeOnly = regionsSrc
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/\/\/.*$/gm, '');
    expect(regionsCodeOnly).not.toMatch(/\.getStatus\s*\(/);
    expect(shellSrc).toContain('<LockedSpaceGate />');
    // Multi-pane split layout uses real buildMultiPaneLayout boxes & interactive separator gutters
    expect(shellSrc).toContain('buildMultiPaneLayout');
    expect(shellSrc).toContain('multiPaneGeometry?.boxes.map');
    expect(shellSrc).toContain('multiPaneGeometry?.gutters.map');
    expect(shellSrc).toContain('data-split-gutter={gutter.id}');
    expect(shellSrc).toContain('role="separator"');
  });

  it('2. VerticalTabBar removes the 3-space cap, supports wheel cycling, Essentials dock, Workspace Pinned, Nested & Live folders, Today drawer, Unified 3px rail, and Auto-Hide toggle', () => {
    const spaces: Workspace[] = Array.from({ length: 6 }, (_, i) =>
      makeWorkspace({
        id: `ws-${i + 1}`,
        name: `Space ${i + 1}`,
        color: i === 1 ? 'emerald' : i === 2 ? 'violet' : 'indigo',
        isPrivate: i === 5,
      })
    );
    const tabs: Tab[] = [
      makeTab({ id: 'ess-1', title: 'Essential Mail', url: 'https://mail.test', workspaceId: 'ws-1', pinTier: 'essential', isPinned: true }),
      makeTab({ id: 'wp-1', title: 'Pinned Docs', url: 'https://docs.test', workspaceId: 'ws-1', pinTier: 'workspace' }),
      makeTab({ id: 'reg-1', title: 'Active Work', url: 'https://work.test', workspaceId: 'ws-1', lastTouchedAt: Date.now() }),
      makeTab({ id: 'other-1', title: 'Other Space Tab', url: 'https://other.test', workspaceId: 'ws-2', lastTouchedAt: Date.now() }),
      makeTab({ id: 'priv-1', title: 'Private Secret', url: 'https://secret.test', workspaceId: 'ws-6', isPrivate: true }),
    ];
    const folders: TabFolder[] = [
      { id: 'f-root', name: 'Engineering', workspaceId: 'ws-1', collapsed: false, order: 0 },
      { id: 'f-child', name: 'Rust Core', workspaceId: 'ws-1', parentFolderId: 'f-root', collapsed: false, order: 1 },
      {
        id: 'f-feed',
        name: 'Release RSS',
        workspaceId: 'ws-1',
        collapsed: false,
        order: 2,
        liveConfig: {
          sourceType: 'rss',
          feedUrl: 'https://releases.test/rss',
          pollIntervalSecs: 300,
          lastPolledAt: 0,
          maxItems: 20,
          enabled: true,
        },
      },
    ];

    const api = createPreviewFallbackAPI();
    const switchSpy = vi.fn(async () => {});
    const archiveSpy = vi.fn(async () => 1);
    const settingsSpy = vi.fn(async () => makeSettings());
    api.workspaces.switch = switchSpy;
    api.tabs.archiveToday = archiveSpy;
    api.settings.update = settingsSpy;

    const h = renderWithContexts(<VerticalTabBar />, {
      api,
      settings: makeSettings({ tabStripScope: 'unified', sidebarAutoHide: false }),
      tabsCore: makeTabsCore({
        workspaces: spaces,
        activeWorkspace: spaces[0],
        tabs,
        workspaceTabs: tabs.filter((t) => t.workspaceId === 'ws-1'),
        essentialsTabs: [tabs[0]!],
        tabFolders: folders,
      }),
    });
    cleanups.push(h.unmount);

    // Renders all 6 workspaces without slicing to 3 (5+ spaces buttons plus popover button)
    const rail = h.container.querySelector(`[aria-label="${tr('spaces.switchHint')}"]`) ??
      h.container.querySelector(`button[aria-label="${tr('workspace.switch')}"]`)?.parentElement;
    expect(rail).not.toBeNull();
    const spaceButtons = Array.from(h.container.querySelectorAll('button')).filter((b) =>
      b.getAttribute('aria-label')?.startsWith('Space ')
    );
    expect(spaceButtons.length).toBe(6);

    // Wheel cycling on Space switcher container cycles to ws-2
    act(() => {
      spaceButtons[0]!.parentElement!.dispatchEvent(new WheelEvent('wheel', { deltaY: 80, bubbles: true }));
    });
    expect(switchSpy).toHaveBeenCalledWith('ws-2');

    // Global Essentials 4-col dock & Workspace Pinned section (favorite tiles expose full title via aria-label/title)
    expect(h.container.querySelector('[aria-label*="Essential Mail"], [title*="Essential Mail"]')).not.toBeNull();
    expect(h.container.querySelector('[aria-label*="Pinned Docs"], [title*="Pinned Docs"]')).not.toBeNull();

    // Nested & Live folder tree rendered
    expect(h.container.textContent).toContain('Engineering');
    expect(h.container.textContent).toContain('Rust Core');
    expect(h.container.textContent).toContain('Release RSS');

    // Unified Strip shows unlocked Space 2 tab with 3px left container rail, excludes Space 6 private tab
    expect(h.container.textContent).toContain('Other Space Tab');
    expect(h.container.textContent).not.toContain('Private Secret');
    expect(h.container.querySelector('[data-tab-container-rail="true"]')).not.toBeNull();

    // Auto-hide toggle button triggers sidebarAutoHide setting
    const autoHideBtn = Array.from(h.container.querySelectorAll('button')).find(
      (b) => b.getAttribute('aria-label') === tr('compact.autoHideSidebar')
    );
    expect(autoHideBtn).toBeDefined();
    act(() => {
      autoHideBtn?.click();
    });
    expect(settingsSpy).toHaveBeenCalledWith({ sidebarAutoHide: true });

    // Archive Today button triggers api.tabs.archiveToday
    const archiveBtn = Array.from(h.container.querySelectorAll('button')).find(
      (b) => b.getAttribute('aria-label') === tr('spaces.archiveToday') || b.getAttribute('title') === tr('spaces.archiveToday')
    );
    expect(archiveBtn).toBeDefined();
    act(() => {
      archiveBtn?.click();
    });
    expect(archiveSpy).toHaveBeenCalled();
  });

  it('3. ToolbarExtensionStrip renders pinned extensions with iconUrl/fallback and quick toggle/pin, and Unified HorizontalTabStrip adds 2px bottom container underline', async () => {
    const extensions: InstalledExtension[] = [
      {
        id: 'ext-1',
        name: 'Dark Reader',
        version: '4.9',
        description: 'Dark mode',
        enabled: true,
        manifestVersion: 3,
        installPath: '/ext/1',
        installedAt: 1,
        permissions: [],
        pinnedToToolbar: true,
        iconUrl: 'data:image/png;base64,iVBORw0KGgo=',
      },
      {
        id: 'ext-2',
        name: 'Dev Helper',
        version: '1.0',
        description: 'Helper',
        enabled: false,
        manifestVersion: 3,
        installPath: '/ext/2',
        installedAt: 1,
        permissions: [],
        pinnedToToolbar: true,
        iconUrl: 'https://blocked-by-csp.test/ext.png',
      },
    ];
    const api = createPreviewFallbackAPI();
    const toggleExtSpy = vi.fn(async () => ({ extensions }));
    const pinExtSpy = vi.fn(async () => ({ extensions }));
    api.extensions.toggle = toggleExtSpy;
    api.extensions.pin = pinExtSpy;

    const h1 = renderWithContexts(<ToolbarExtensionStrip isPrivateMode={false} />, {
      api,
      settings: makeSettings({ extensionsEnabled: true }),
      extensions,
    });
    cleanups.push(h1.unmount);

    const ext1Btn = h1.container.querySelector('button[aria-label="Dark Reader"]') as HTMLButtonElement | null;
    const ext2Btn = h1.container.querySelector('button[aria-label="Dev Helper"]') as HTMLButtonElement | null;
    expect(ext1Btn).not.toBeNull();
    expect(ext2Btn).not.toBeNull();
    expect(h1.container.querySelector('img[src="data:image/png;base64,iVBORw0KGgo="]')).not.toBeNull();
    expect(ext2Btn?.querySelector('img')).toBeNull();

    // Clicking extension opens quick popover with toggle & unpin controls
    act(() => {
      ext1Btn?.click();
    });
    const floating = document.getElementById('aether-floating-layer')!;
    const toggleBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('extensions.disabled'))
    );
    expect(toggleBtn).toBeDefined();
    await act(async () => {
      toggleBtn?.click();
    });
    expect(toggleExtSpy).toHaveBeenCalledWith('ext-1', false);

    // Re-open popover and unpin
    act(() => {
      ext1Btn?.click();
    });
    const unpinBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('tabs.unpin'))
    );
    expect(unpinBtn).toBeDefined();
    await act(async () => {
      unpinBtn?.click();
    });
    expect(pinExtSpy).toHaveBeenCalledWith('ext-1', false);

    // Unified HorizontalTabStrip + TabItem 2px bottom underline
    const spaces = [
      makeWorkspace({ id: 'ws-1', color: 'indigo' }),
      makeWorkspace({ id: 'ws-2', color: 'emerald' }),
      makeWorkspace({ id: 'ws-3', color: 'rose', strictIsolation: true }),
    ];
    const t1 = makeTab({ id: 't1', title: 'Tab One', workspaceId: 'ws-1' });
    const t2 = makeTab({ id: 't2', title: 'Tab Two', workspaceId: 'ws-2' });
    const t3 = makeTab({ id: 't3', title: 'Strict Secret', workspaceId: 'ws-3' });
    const tabs = [t1, t2, t3];

    const h2 = renderWithContexts(<HorizontalTabStrip />, {
      settings: makeSettings({ tabLayout: 'horizontal', chromeStyle: 'classic', tabStripScope: 'unified' }),
      tabsCore: makeTabsCore({
        workspaces: spaces,
        activeWorkspace: spaces[0],
        tabs,
        activeTab: t1,
      }),
    });
    cleanups.push(h2.unmount);

    expect(h2.container.textContent).toContain('Tab Two');
    expect(h2.container.textContent).not.toContain('Strict Secret');
    expect(h2.container.querySelector('[data-tab-container-underline="true"]')).not.toBeNull();

    // Direct TabItem unit check with unifiedMode
    const h3 = renderWithContexts(
      <TabItem
        tab={t2}
        isActive={false}
        isInSplit={false}
        variant="horizontal"
        unifiedMode={true}
        workspaceColorHex="#10b981"
        onActivate={() => {}}
        onClose={() => {}}
        onToggleMute={() => {}}
        onContextMenu={() => {}}
      />
    );
    cleanups.push(h3.unmount);
    const underline = h3.container.querySelector('[data-tab-container-underline="true"]') as HTMLElement | null;
    expect(underline).not.toBeNull();
    expect(underline?.className).toContain('h-[2px]');
    expect(underline?.style.backgroundColor).toBeTruthy();
  });

  it('4. SplitViewBar renders N-pane layout presets, Cross-Space dots, and disables cloud AI synthesis for private/strict panes and hides in Pure mode', async () => {
    const spaces = [
      makeWorkspace({ id: 'ws-1', name: 'Work', color: 'indigo', isPrivate: false }),
      makeWorkspace({ id: 'ws-2', name: 'Bank', color: 'rose', strictIsolation: true }),
    ];
    const tabs = [
      makeTab({ id: 't1', title: 'Doc A', workspaceId: 'ws-1' }),
      makeTab({ id: 't2', title: 'Bank Ledger', workspaceId: 'ws-2' }),
    ];
    const api = createPreviewFallbackAPI();
    const setLayoutSpy = vi.fn(async () => ({
      enabled: true,
      leftTabId: 't1',
      rightTabId: 't2',
      activePane: 'left' as const,
      ratio: 0.5,
      layout: 'grid-4' as const,
    }));
    const setPanesSpy = vi.fn(async () => ({
      enabled: true,
      leftTabId: 't1',
      rightTabId: 't2',
      activePane: 'left' as const,
      ratio: 0.5,
      layout: 'grid-4' as const,
    }));
    api.splitView.setLayout = setLayoutSpy;
    api.splitView.setPanes = setPanesSpy;

    const h = renderWithContexts(<SplitViewBar />, {
      api,
      settings: makeSettings({ personaPreset: 'ai-studio', aiPosture: 'assist' }),
      tabsCore: makeTabsCore({
        workspaces: spaces,
        activeWorkspace: spaces[0],
        tabs,
        splitView: {
          enabled: true,
          leftTabId: 't1',
          rightTabId: 't2',
          activePane: 'left',
          ratio: 0.5,
          layout: 'cols-2',
          panes: [
            { tabId: 't1', workspaceId: 'ws-1' },
            { tabId: 't2', workspaceId: 'ws-2' },
          ],
        },
      }),
    });
    cleanups.push(h.unmount);

    // Shows Cross-Space badge & per-pane workspace dots
    expect(h.container.querySelector('[data-split-cross-workspace="true"]')).not.toBeNull();
    expect(h.container.querySelectorAll('[data-pane-space-dot="true"]').length).toBeGreaterThanOrEqual(2);

    // Layout switcher exposes 2/3/4 pane presets including grid-4
    const gridBtn = h.container.querySelector(`button[aria-label="${tr('split.layoutGrid4')}"]`) as HTMLButtonElement | null;
    expect(gridBtn).not.toBeNull();
    await act(async () => {
      gridBtn?.click();
    });
    expect(setLayoutSpy).toHaveBeenCalledWith('grid-4');

    // Cloud AI synthesis button is disabled because ws-2 has strictIsolation
    const aiSynthBtn = Array.from(h.container.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('split.synthesize'))
    ) as HTMLButtonElement | undefined;
    expect(aiSynthBtn).toBeDefined();
    expect(aiSynthBtn?.disabled).toBe(true);

    // In aiPosture: 'pure', AI synthesis control is completely absent & 4-pane preset is hidden
    const hPure = renderWithContexts(<SplitViewBar />, {
      settings: makeSettings({ personaPreset: 'minimal', aiPosture: 'pure' }),
      tabsCore: makeTabsCore({
        workspaces: spaces,
        tabs,
        splitView: {
          enabled: true,
          leftTabId: 't1',
          rightTabId: 't2',
          activePane: 'left',
          ratio: 0.5,
          layout: 'cols-2',
        },
      }),
    });
    cleanups.push(hPure.unmount);
    const pureAiBtn = Array.from(hPure.container.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('split.synthesize'))
    );
    expect(pureAiBtn).toBeUndefined();
    expect(hPure.container.querySelector(`button[aria-label="${tr('split.layoutGrid4')}"]`)).toBeNull();
  });

  it('5. WorkspacePopover exposes Auto-Route Rules + live tester, Route Mode selector, Biometric Lock & blur toggles, and tabStripScope toggle', async () => {
    const ws = makeWorkspace({
      id: 'ws-1',
      name: 'Research',
      routeMode: 'doh3-only',
      lockedByBiometric: false,
      biometricLockOnBlur: false,
      routingRules: [],
    });
    const api = createPreviewFallbackAPI();
    const updateWsSpy = vi.fn(async () => ws);
    const setRulesSpy = vi.fn(async () => ws);
    const testRouteSpy = vi.fn(async () => ({
      action: 'route' as const,
      targetWorkspaceId: 'ws-1',
      behavior: 'switch-and-open' as const,
      matchType: 'domain' as const,
    }));
    const lockSpy = vi.fn(async () => ({ ok: true, locked: true }));
    const updateSettingsSpy = vi.fn(async () => makeSettings());
    api.workspaces.update = updateWsSpy;
    api.workspaces.setRoutingRules = setRulesSpy;
    api.workspaces.testRoute = testRouteSpy;
    api.workspaces.lock = lockSpy;
    api.settings.update = updateSettingsSpy;

    const trigger = document.createElement('button');
    trigger.setAttribute('data-popover-trigger', 'workspace');
    document.body.appendChild(trigger);

    const h = renderWithContexts(<WorkspacePopover />, {
      api,
      settings: makeSettings({ personaPreset: 'spatial', tabStripScope: 'workspace' }),
      tabsCore: makeTabsCore({ workspaces: [ws], activeWorkspace: ws }),
      overlay: makeOverlayValue({ activePopover: 'workspace' }),
    });
    cleanups.push(h.unmount);

    const floating = document.getElementById('aether-floating-layer')!;

    // tabStripScope unified toggle
    const unifiedBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent === tr('spaces.scopeUnified')
    );
    expect(unifiedBtn).toBeDefined();
    act(() => {
      unifiedBtn?.click();
    });
    expect(updateSettingsSpy).toHaveBeenCalledWith({ tabStripScope: 'unified' });

    // Route mode <select>
    const routeSelect = floating.querySelector(
      `select[aria-label="${tr('spaces.routeModeLabel')}"]`
    ) as HTMLSelectElement | null;
    expect(routeSelect).not.toBeNull();
    act(() => {
      if (routeSelect) setControlValue(routeSelect, 'tor');
    });
    expect(updateWsSpy).toHaveBeenCalledWith('ws-1', { routeMode: 'tor' });

    // Biometric Lock Now button
    const lockNowBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('spaces.biometricLock'))
    );
    expect(lockNowBtn).toBeDefined();
    act(() => {
      lockNowBtn?.click();
    });
    expect(lockSpy).toHaveBeenCalledWith('ws-1');

    // Expand Auto-Route Rules section, add rule, and test live route
    const routerToggle = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('router.title'))
    );
    expect(routerToggle).toBeDefined();
    act(() => {
      routerToggle?.click();
    });

    const patternInput = floating.querySelector(
      `input[aria-label="${tr('router.patternPlaceholder')}"]`
    ) as HTMLInputElement | null;
    const addRuleBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('router.addRule'))
    ) as HTMLButtonElement | undefined;
    expect(patternInput).not.toBeNull();
    expect(addRuleBtn).toBeDefined();
    act(() => {
      if (patternInput) setControlValue(patternInput, 'arxiv.org');
    });
    await act(async () => {
      addRuleBtn?.closest('form')?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(setRulesSpy).toHaveBeenCalled();

    const testInput = floating.querySelector(
      `input[aria-label="${tr('router.testUrl')}"]`
    ) as HTMLInputElement | null;
    const testBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent === tr('router.testUrl')
    ) as HTMLButtonElement | undefined;
    expect(testInput).not.toBeNull();
    expect(testBtn).toBeDefined();
    act(() => {
      if (testInput) setControlValue(testInput, 'https://arxiv.org/abs/1');
    });
    await act(async () => {
      testBtn?.closest('form')?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(testRouteSpy).toHaveBeenCalledWith('https://arxiv.org/abs/1', 'ws-1');
  });

  it('6. CommandPalette supports v2 prefixes, hides AI chip/actions in Pure mode, and provides Split & Glance quick actions', async () => {
    // Pure mode: hides AI filter chip and AI commands
    let hPure!: MountedHarness;
    await act(async () => {
      hPure = renderWithContexts(<CommandPalette />, {
        settings: makeSettings({ personaPreset: 'minimal', aiPosture: 'pure' }),
        overlay: makeOverlayValue({ commandPaletteOpen: true }),
      });
      await Promise.resolve();
    });
    cleanups.push(hPure.unmount);

    const floatingPure = document.getElementById('aether-floating-layer')!;
    const tabChips = Array.from(floatingPure.querySelectorAll('[role="tab"]')).map((el) => el.textContent);
    expect(tabChips.some((txt) => txt?.toLowerCase() === 'ai')).toBe(false);
    expect(floatingPure.textContent).not.toContain('Ask AI');
    hPure.unmount();

    // Assist/Spatial mode: AI chip present, Split/Glance actions callable
    const api = createPreviewFallbackAPI();
    const setLayoutSpy = vi.fn(async () => ({
      enabled: true,
      leftTabId: 'tab-1',
      rightTabId: null,
      activePane: 'left' as const,
      ratio: 0.5,
      layout: 'rows-2' as const,
    }));
    api.splitView.setLayout = setLayoutSpy;
    const openGlanceSpy = vi.fn(async () => {});

    let hSpatial!: MountedHarness;
    await act(async () => {
      hSpatial = renderWithContexts(<CommandPalette />, {
        api,
        settings: makeSettings({ personaPreset: 'spatial', aiPosture: 'assist' }),
        overlay: makeOverlayValue({ commandPaletteOpen: true, openGlance: openGlanceSpy }),
        tabsCore: makeTabsCore({
          splitView: {
            enabled: true,
            leftTabId: 'tab-1',
            rightTabId: 'tab-2',
            activePane: 'left',
            ratio: 0.5,
            layout: 'cols-2',
          },
          tabs: [
            makeTab({ id: 'tab-1', url: 'https://news.test' }),
            makeTab({ id: 'tab-2', url: 'https://docs.test' }),
          ],
        }),
      });
      await Promise.resolve();
    });
    cleanups.push(hSpatial.unmount);

    const floatingSpatial = document.getElementById('aether-floating-layer')!;
    const spatialChips = Array.from(floatingSpatial.querySelectorAll('[role="tab"]')).map((el) => el.textContent);
    expect(spatialChips.some((txt) => txt === tr('palette.filterAi'))).toBe(true);

    // Filter with `>` prefix reveals action commands including Split Layout & Glance
    const input = floatingSpatial.querySelector('input') as HTMLInputElement;
    await act(async () => {
      setControlValue(input, `>${tr('split.cycleLayout')}`);
    });

    const splitOpt = Array.from(floatingSpatial.querySelectorAll('[role="option"]')).find((el) =>
      el.textContent?.includes(tr('split.cycleLayout'))
    ) as HTMLElement | undefined;
    expect(splitOpt).toBeDefined();
    await act(async () => {
      splitOpt?.click();
      await Promise.resolve();
    });
    expect(setLayoutSpy).toHaveBeenCalledWith('rows-2');
  });

  it('7. Renders GlanceOverlay, CheckpointModal (with Pure-mode null guard), and LockedSpaceGate cleanly', async () => {
    const promoteTab = vi.fn(async () => {});
    const promoteSplit = vi.fn(async () => {});
    const closeGlance = vi.fn(async () => {});
    const api = createPreviewFallbackAPI();
    const cleanCopySpy = vi.fn(async () => 'https://example.com');
    api.tabs.copyCleanUrl = cleanCopySpy;

    const hGlance = renderWithContexts(<GlanceOverlay />, {
      api,
      overlay: makeOverlayValue({
        glance: { open: true, url: 'https://example.com/article?utm_source=x', title: 'Deep Dive', sourceTabId: 'tab-1' },
        promoteGlanceToTab: promoteTab,
        promoteGlanceToSplit: promoteSplit,
        closeGlance,
      }),
    });
    cleanups.push(hGlance.unmount);

    const floating = document.getElementById('aether-floating-layer')!;
    expect(floating.textContent).toContain('Deep Dive');

    await act(async () => {
      (floating.querySelector(`button[aria-label="${tr('glance.expandToTab')}"]`) as HTMLButtonElement | null)?.click();
    });
    expect(promoteTab).toHaveBeenCalled();

    await act(async () => {
      (floating.querySelector(`button[aria-label="${tr('glance.openInSplit')}"]`) as HTMLButtonElement | null)?.click();
    });
    expect(promoteSplit).toHaveBeenCalled();

    await act(async () => {
      (floating.querySelector(`button[aria-label="${tr('qr.copyClean')}"]`) as HTMLButtonElement | null)?.click();
    });
    expect(cleanCopySpy).toHaveBeenCalled();
    hGlance.unmount();

    // CheckpointModal: Tier-3 challenge in Pilot mode, null in Pure mode
    const challenge: CheckpointChallenge = {
      id: 'chk-1',
      tabId: 'tab-1',
      origin: 'https://checkout.test',
      actionKind: 'PaymentCheckout',
      riskTier: 3,
      summary: 'Confirm purchase of Pro Plan ($19)',
      createdAt: Date.now(),
      expiresAt: Date.now() + 60_000,
    };
    const approveSpy = vi.fn(async () => ({ ok: true }));
    const rejectSpy = vi.fn(async () => ({ ok: true }));
    if (api.pilot) {
      api.pilot.checkpointApprove = approveSpy;
      api.pilot.checkpointReject = rejectSpy;
    }

    const hChkPure = renderWithContexts(<CheckpointModal challenge={challenge} />, {
      api,
      settings: makeSettings({ personaPreset: 'minimal', aiPosture: 'pure' }),
    });
    cleanups.push(hChkPure.unmount);
    expect(floating.textContent).not.toContain('Confirm purchase of Pro Plan');
    hChkPure.unmount();

    const hChkPilot = renderWithContexts(<CheckpointModal challenge={challenge} />, {
      api,
      settings: makeSettings({ personaPreset: 'ai-studio', aiPosture: 'pilot' }),
    });
    cleanups.push(hChkPilot.unmount);
    expect(floating.textContent).toContain('Confirm purchase of Pro Plan ($19)');
    expect(floating.textContent).toContain('PaymentCheckout');

    const approveBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('pilot.checkpointApprove'))
    );
    expect(approveBtn).toBeDefined();
    await act(async () => {
      approveBtn?.click();
    });
    expect(approveSpy).toHaveBeenCalledWith('chk-1');
    hChkPilot.unmount();

    const hChkReject = renderWithContexts(<CheckpointModal challenge={{ ...challenge, id: 'chk-2' }} />, {
      api,
      settings: makeSettings({ personaPreset: 'ai-studio', aiPosture: 'pilot' }),
    });
    cleanups.push(hChkReject.unmount);
    const rejectBtn = Array.from(floating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('pilot.checkpointReject'))
    );
    expect(rejectBtn).toBeDefined();
    await act(async () => {
      rejectBtn?.click();
    });
    expect(rejectSpy).toHaveBeenCalledWith('chk-2');

    // LockedSpaceGate
    const lockedWs = makeWorkspace({ id: 'ws-lock', name: 'Vault Space', lockedByBiometric: true });
    const unlockedWs = makeWorkspace({ id: 'ws-open', name: 'General', lockedByBiometric: false });
    const unlockSpy = vi.fn(async () => ({ ok: true, locked: false }));
    const switchWsSpy = vi.fn(async () => {});
    api.workspaces.unlock = unlockSpy;
    api.workspaces.switch = switchWsSpy;

    const hLock = renderWithContexts(<LockedSpaceGate />, {
      api,
      tabsCore: makeTabsCore({
        workspaces: [lockedWs, unlockedWs],
        activeWorkspace: lockedWs,
        lockedWorkspaceIds: ['ws-lock'],
      }),
    });
    cleanups.push(hLock.unmount);

    const lockFloating = document.getElementById('aether-floating-layer') ?? document.body;
    const unlockBtn = Array.from(lockFloating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes(tr('spaces.biometricUnlock'))
    );
    expect(unlockBtn).toBeDefined();
    await act(async () => {
      unlockBtn?.click();
    });
    expect(unlockSpy).toHaveBeenCalledWith('ws-lock');

    const switchBtn = Array.from(lockFloating.querySelectorAll('button')).find(
      (b) => b.textContent?.includes('General')
    );
    expect(switchBtn).toBeDefined();
    await act(async () => {
      switchBtn?.click();
    });
    expect(switchWsSpy).toHaveBeenCalledWith('ws-open');
  });

  it('8. Spatial auto-hide sidebar carves persistent trigger cutout while hidden and interactive sidebar cutout when revealed', async () => {
    const appSrc = fs.readFileSync(path.resolve(process.cwd(), 'src/renderer/src/App.tsx'), 'utf8');
    // Single stable verticalRegionRef wraps both auto-hide trigger and revealed sidebar
    const regionIdx = appSrc.indexOf('<div ref={verticalRegionRef} className="contents">');
    expect(regionIdx).toBeGreaterThan(-1);
    const triggerIdx = appSrc.indexOf('data-compact-autohide-trigger="true"');
    const panelIdx = appSrc.indexOf('data-compact-autohide="true"');
    expect(triggerIdx).toBeGreaterThan(regionIdx);
    expect(panelIdx).toBeGreaterThan(triggerIdx);

    const dismissHandlers = new Set<(payload?: { keepPersistent?: boolean }) => void>();
    const base = createPreviewFallbackAPI();
    const setOverlayCutouts = vi.fn<AetherAPI['window']['setOverlayCutouts']>(async () => {});
    const liveTab = makeTab({
      id: 'tab-live-kick',
      url: 'https://kick.com/example',
      title: 'Kick Live',
    });
    const autoHideSettings = makeSettings({
      tabLayout: 'vertical',
      chromeStyle: 'spatial',
      sidebarAutoHide: true,
      framedCanvas: true,
      onboardingCompleted: true,
    });
    const api: AetherAPI = {
      ...base,
      app: {
        ...base.app,
        getSnapshot: vi.fn(async () => ({
          tabs: [liveTab],
          activeTabId: liveTab.id,
          tabGroups: [],
          workspaces: [makeWorkspace({ id: 'ws-1', name: 'Personal' })],
          activeWorkspaceId: 'ws-1',
          splitView: {
            enabled: false,
            leftTabId: null,
            rightTabId: null,
            ratio: 0.5,
            activePane: 'left' as const,
          },
          settings: autoHideSettings,
          windowState: {
            isMaximized: false,
            isMinimized: false,
            isFullScreen: false,
            isFocused: true,
            width: 1280,
            height: 800,
          },
          shieldStats: { ...DEFAULT_SHIELD_STATS },
          bookmarks: [],
          downloads: [],
          boosts: {},
          uncleanShutdown: false,
        })),
      },
      settings: {
        ...base.settings,
        get: vi.fn(async () => autoHideSettings),
      },
      window: {
        ...base.window,
        setOverlayCutouts,
      },
      on: {
        ...base.on,
        dismissOverlays: (cb) => {
          dismissHandlers.add(cb);
          return () => {
            dismissHandlers.delete(cb);
          };
        },
      },
    };
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.dataset?.compactAutohideTrigger === 'true') {
        return { left: 0, top: 8, width: 6, height: 784, right: 6, bottom: 792, x: 0, y: 8, toJSON: () => ({}) } as DOMRect;
      }
      if (this.dataset?.compactAutohide === 'true') {
        return { left: 0, top: 8, width: 252, height: 784, right: 252, bottom: 792, x: 0, y: 8, toJSON: () => ({}) } as DOMRect;
      }
      if (this.tagName === 'MAIN' || this.closest('main')) {
        return { left: 8, top: 44, width: 1264, height: 748, right: 1272, bottom: 792, x: 8, y: 44, toJSON: () => ({}) } as DOMRect;
      }
      return { left: 0, top: 0, width: 0, height: 0, right: 0, bottom: 0, x: 0, y: 0, toJSON: () => ({}) } as DOMRect;
    });

    const host = document.createElement('div');
    document.body.appendChild(host);
    const root: Root = createRoot(host);
    cleanups.push(() => {
      act(() => root.unmount());
      host.remove();
    });

    await act(async () => {
      root.render(<App />);
      await new Promise((r) => setTimeout(r, 80));
    });

    // Hidden state: trigger is persistent non-interactive cutout; sidebar panel is suppressed
    const trigger = host.querySelector<HTMLButtonElement>('[data-compact-autohide-trigger="true"]');
    const panel = host.querySelector<HTMLDivElement>('[data-compact-autohide="true"]');
    expect(trigger).not.toBeNull();
    expect(panel).not.toBeNull();
    expect(trigger?.dataset.aetherCutout).toBe('true');
    expect(trigger?.dataset.aetherCutoutPersistent).toBe('true');
    expect(trigger?.dataset.cutoutInteractive).toBeUndefined();
    expect(panel?.dataset.aetherCutoutSuppress).toBe('true');
    expect(panel?.dataset.aetherCutout).toBeUndefined();

    // Flush sync check for resting trigger cutout
    await act(async () => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
      await new Promise((r) => setTimeout(r, 30));
    });
    const lastHiddenCall = setOverlayCutouts.mock.calls.at(-1);
    expect(lastHiddenCall).toBeDefined();
    expect(lastHiddenCall![0]).toEqual([
      { x: 0, y: 8, width: 6, height: 784, radius: 0, persistent: true, kind: 'persistent' },
    ]);
    expect(lastHiddenCall![1]).toBe(false);

    // Hovering left-edge trigger reveals sidebar with interactive cutout and drops suppress
    await act(async () => {
      trigger!.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(panel?.dataset.compactAutohideOpen).toBe('true');
    expect(panel?.dataset.aetherCutout).toBe('true');
    expect(panel?.dataset.cutoutInteractive).toBe('true');
    expect(panel?.dataset.aetherCutoutSuppress).toBeUndefined();

    const lastRevealedCall = setOverlayCutouts.mock.calls.at(-1);
    expect(lastRevealedCall).toBeDefined();
    expect(lastRevealedCall![0]).toEqual([
      expect.objectContaining({ x: 0, y: 8, width: 252, height: 784 }),
    ]);
    expect(lastRevealedCall![1]).toBe(true);
    expect(lastRevealedCall![2]).toBe(true);

    // Mouse leave collapses sidebar when no popover/context menu is open
    await act(async () => {
      panel!.dispatchEvent(new MouseEvent('mouseout', { bubbles: true }));
      await new Promise((r) => setTimeout(r, 30));
    });
    expect(panel?.dataset.compactAutohideOpen).toBe('false');
    expect(panel?.dataset.aetherCutoutSuppress).toBe('true');

    // Re-open sidebar, open workspace popover -> mouse leave must KEEP sidebar open
    const triggerAgain = host.querySelector<HTMLButtonElement>('[data-compact-autohide-trigger="true"]');
    expect(triggerAgain).not.toBeNull();
    await act(async () => {
      triggerAgain!.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
      await new Promise((r) => setTimeout(r, 40));
    });
    const wsBtn = host.querySelector<HTMLButtonElement>('[data-popover-trigger="workspace"]');
    expect(wsBtn).not.toBeNull();
    await act(async () => {
      wsBtn!.click();
      await new Promise((r) => setTimeout(r, 30));
    });
    await act(async () => {
      panel!.dispatchEvent(new MouseEvent('mouseout', { bubbles: true }));
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(panel?.dataset.compactAutohideOpen).toBe('true');

    // Clicking live WebView2 triggers dismissOverlays -> collapses sidebar
    expect(dismissHandlers.size).toBeGreaterThan(0);
    await act(async () => {
      for (const cb of dismissHandlers) cb({ keepPersistent: true });
      await new Promise((r) => setTimeout(r, 30));
    });
    expect(panel?.dataset.compactAutohideOpen).toBe('false');
  });
});
